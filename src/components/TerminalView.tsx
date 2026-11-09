import { useCallback, useEffect, useRef, useState } from 'react';
import { Terminal } from '@xterm/xterm';
import { FitAddon } from '@xterm/addon-fit';
import { SearchAddon } from '@xterm/addon-search';
import { WebLinksAddon } from '@xterm/addon-web-links';
import {
  Check,
  Copy,
  Eraser,
  FolderOpen,
  LoaderCircle,
  Plug,
  RotateCcw,
  X,
} from 'lucide-react';
import '@xterm/xterm/css/xterm.css';
import { api, attachOutput, errorMessage } from '../api';
import type { OutputAttachment } from '../api';
import { currentSettings, useWorkspace, workspace } from '../workspace';
import type { Session } from '../types';
import {
  containmentLabel,
  containmentNote,
  hostIdOf,
  isNotConnected,
  isSsh,
} from '../types';

/** Acknowledge written output about this often (flow control, see api.ts). */
const ACK_EVERY_BYTES = 256 * 1024;
import { RenameInput, SessionMenu } from './RenameInput';
import { kecodeFolder } from '../kecode';
import SearchBar from './SearchBar';
import { IconButton, ShellIcon } from './ui';
import CommandMark from './CommandMark';
import { t } from '../i18n';
import { activeScheme, xtermTheme } from '../theme';
import { enableWebgl } from '../renderer';
import { createWriteWatchdog, lastPageError } from '../watchdog';

interface Props {
  session: Session;
  shown: boolean;
  focused?: boolean;
  pane?: number;
  sessions?: Session[];
  readOnly?: boolean;
  closable?: boolean;
  /** Saved output to show instead of the live session (past runs in Logs). */
  replay?: string;
  /** Replaces the "Process exited" line under a read-only terminal. */
  note?: string;
}

const permissionLabel = (p: Session['permission']) =>
  p === 'user'
    ? t('permission.user')
    : p === 'administrator'
      ? t('permission.administrator')
      : t('permission.inherited');

export default function TerminalView({
  session,
  shown,
  focused = false,
  pane = 0,
  sessions = [],
  readOnly = false,
  closable = false,
  replay,
  note,
}: Props) {
  const { settings, searching, hosts, disconnects, sshMissing, reconnecting } =
    useWorkspace();
  const { fontSize, scrollback, terminalScheme, customScheme, gpuRendering } =
    settings;
  const [search, setSearch] = useState<SearchAddon | null>(null);
  // A reset makes a new xterm for the same session; the session keeps running.
  const [generation, setGeneration] = useState(0);
  const [stalled, setStalled] = useState(false);
  const resetTerminal = () => {
    setStalled(false);
    setGeneration((g) => g + 1);
  };
  const containerRef = useRef<HTMLDivElement>(null);
  const terminalRef = useRef<Terminal | null>(null);
  const fitRef = useRef<(() => void) | null>(null);
  const id = session.id;
  // A reconnected SSH tab keeps this terminal and gets a new session id.
  const idRef = useRef(id);
  idRef.current = id;
  const bindRef = useRef<((sessionId: string) => () => void) | null>(null);
  const runningRef = useRef(session.status === 'running');
  runningRef.current = session.status === 'running';
  const copy = useCallback(async () => {
    const selection = terminalRef.current?.getSelection();
    if (!selection) {
      workspace.notify(t('terminal.selectToCopy'));
      return;
    }
    try {
      await navigator.clipboard.writeText(selection);
      workspace.notify(t('terminal.copied'));
    } catch {
      workspace.notify(t('terminal.clipboardFailed'), true);
    }
  }, []);

  useEffect(() => {
    const container = containerRef.current;
    if (!container) return;
    setStalled(false);
    const term = new Terminal({
      cursorBlink: true,
      cursorStyle: 'bar',
      cursorWidth: 2,
      fontFamily: '"Cascadia Code", "Cascadia Mono", Consolas, monospace',
      fontSize: currentSettings().fontSize,
      lineHeight: 1.35,
      letterSpacing: 0,
      scrollback: currentSettings().scrollback,
      // Search counts its matches through decorations, a proposed API.
      allowProposedApi: true,
      disableStdin: readOnly,
      theme: xtermTheme(activeScheme(currentSettings())),
    });
    const fit = new FitAddon();
    term.loadAddon(fit);
    const searchAddon = new SearchAddon();
    term.loadAddon(searchAddon);
    setSearch(searchAddon);
    // Ctrl+click, so that a click in a terminal never leaves the app by accident.
    term.loadAddon(
      new WebLinksAddon((event, url) => {
        if (event.ctrlKey)
          api.openUrl(url).catch((error) => {
            workspace.notify(errorMessage(error), true);
          });
      }),
    );
    term.open(container);
    terminalRef.current = term;
    let disposed = false;
    let inputChain = Promise.resolve();
    // Shows the output of one session in this terminal; the terminal itself
    // outlives a reconnect, so the scrollback stays. Returns the unbind.
    const bind = (sessionId: string) => {
      let live = false,
        lastSeq = 0,
        unacked = 0,
        bound = true;
      let attachment: OutputAttachment | null = null;
      let pending: [number, Uint8Array][] = [];
      // If xterm's write queue dies, the shell is released and a reset offered.
      const watchdog = createWriteWatchdog({
        ack: (seq) => attachment?.ack(seq),
        visible: () => document.visibilityState === 'visible',
        onStall: () => {
          if (disposed) return;
          setStalled(true);
          api.logTerminalStall(lastPageError()).catch(() => {});
        },
      });
      // Frames are dropped unless newer than the last one written, so the
      // history frame and live frames never overlap.
      const write = (seq: number, data: Uint8Array) => {
        if (disposed || !bound || seq <= lastSeq) return;
        lastSeq = seq;
        if (!watchdog.queued(seq)) return;
        term.write(data, () => {
          watchdog.written(seq);
          unacked += data.length;
          if (unacked >= ACK_EVERY_BYTES) {
            unacked = 0;
            attachment?.ack(seq);
          }
        });
      };
      attachOutput(sessionId, (seq, data) => {
        if (live) write(seq, data);
        else pending.push([seq, data]);
      })
        .then((attached) => {
          if (disposed || !bound) {
            attached.detach();
            return;
          }
          attachment = attached;
          if (attached.truncated)
            term.writeln(`[90m[${t('terminal.trimmed')}][0m`);
          // The history frame comes first; frames are in order on the channel.
          pending.forEach(([seq, data]) => write(seq, data));
          pending = [];
          live = true;
        })
        .catch((error) => {
          if (!disposed && bound) {
            term.writeln(
              `[31m${t('terminal.loadFailed', { error: errorMessage(error) })}[0m`,
            );
            pending = [];
          }
        });
      return () => {
        bound = false;
        watchdog.dispose();
        attachment?.detach();
        attachment = null;
        pending = [];
      };
    };
    bindRef.current = bind;
    // A replay shows saved text and has no live process behind it.
    if (replay !== undefined) term.write(replay);
    const input = term.onData((data) => {
      if (!runningRef.current) return;
      inputChain = inputChain
        .then(() => api.write(idRef.current, data))
        .catch((error) => {
          if (!disposed && runningRef.current)
            workspace.notify(errorMessage(error), true);
        });
    });
    let fitFrame = 0,
      resizeTimeout: ReturnType<typeof setTimeout> | undefined;
    const resize = term.onResize(({ cols, rows }) => {
      clearTimeout(resizeTimeout);
      resizeTimeout = setTimeout(() => {
        if (runningRef.current)
          api.resize(idRef.current, cols, rows).catch((error) => {
            if (!disposed) workspace.notify(errorMessage(error), true);
          });
      }, 60);
    });
    const fitTerminal = () => {
      cancelAnimationFrame(fitFrame);
      fitFrame = requestAnimationFrame(() => {
        if (
          !disposed &&
          container.clientWidth > 0 &&
          container.clientHeight > 0
        )
          fit.fit();
      });
    };
    fitRef.current = fitTerminal;
    const observer = new ResizeObserver(fitTerminal);
    observer.observe(container);
    term.attachCustomKeyEventHandler((event) => {
      if (event.ctrlKey && event.shiftKey && event.code === 'KeyC') {
        if (event.type === 'keydown') {
          event.preventDefault();
          void copy();
        }
        return false;
      }
      if (event.ctrlKey && event.shiftKey && event.code === 'KeyV') {
        if (event.type === 'keydown' && !readOnly) {
          event.preventDefault();
          navigator.clipboard
            .readText()
            .then((text) => term.paste(text))
            .catch(() => workspace.notify(t('terminal.clipboardDenied'), true));
        }
        return false;
      }
      if (
        event.ctrlKey &&
        event.shiftKey &&
        ['KeyT', 'KeyW', 'KeyF', 'KeyP', 'KeyB', 'PageUp', 'PageDown'].includes(
          event.code,
        )
      )
        return false;
      return true;
    });
    fitTerminal();
    return () => {
      disposed = true;
      bindRef.current = null;
      input.dispose();
      resize.dispose();
      observer.disconnect();
      clearTimeout(resizeTimeout);
      cancelAnimationFrame(fitFrame);
      terminalRef.current = null;
      fitRef.current = null;
      setSearch(null);
      term.dispose();
    };
  }, [readOnly, copy, replay, generation]);

  // Follows the session: a new id (after a reconnect) is attached to the same
  // terminal without clearing it.
  useEffect(() => {
    if (replay !== undefined) return;
    return bindRef.current?.(id);
  }, [id, readOnly, copy, replay, generation]);

  // Both apply to open terminals at once. A new font size changes how many cells
  // fit, so the terminal is measured again.
  // A new colour scheme applies to every open terminal at once.
  useEffect(() => {
    const term = terminalRef.current;
    if (term)
      term.options.theme = xtermTheme(
        activeScheme({ terminalScheme, customScheme }),
      );
  }, [terminalScheme, customScheme]);

  useEffect(() => {
    const term = terminalRef.current;
    if (!term) return;
    term.options.fontSize = fontSize;
    term.options.scrollback = scrollback;
    fitRef.current?.();
  }, [fontSize, scrollback]);

  // WebGL only while the panel is visible, so hidden sessions hold no context.
  useEffect(() => {
    const term = terminalRef.current;
    if (!term || !shown || !gpuRendering) return;
    return enableWebgl(term) ?? undefined;
  }, [shown, gpuRendering, readOnly, copy, replay, generation]);

  useEffect(() => {
    if (shown) {
      fitRef.current?.();
      if (focused && !readOnly) terminalRef.current?.focus();
    }
  }, [shown, focused, readOnly]);

  const renaming = useWorkspace().renaming;
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  const renamingHere = renaming?.id === id && renaming.where === 'panel';
  const running = session.status === 'running';
  const elevated = session.permission !== 'user';
  const ssh = !readOnly && isSsh(session.shell);
  const tint = ssh
    ? hosts.find((h) => h.id === hostIdOf(session.shell))?.groupColor
    : undefined;
  const neverConnected = ssh && isNotConnected(session);
  const dropped = ssh && !running && !neverConnected;
  const busy = reconnecting.includes(id);

  return (
    <section
      className={`terminal-panel ${focused ? 'panel-focused' : ''} ${readOnly ? 'log-terminal' : ''} ${elevated ? 'panel-elevated' : ''}`}
      onFocusCapture={() => {
        if (!readOnly) workspace.focusPane(pane);
      }}
      onMouseDown={() => {
        if (!readOnly) workspace.focusPane(pane);
      }}
      aria-label={
        readOnly
          ? t('terminal.logsLabel', { name: session.name })
          : t('terminal.panelLabel', { panel: pane + 1 })
      }
    >
      {!readOnly ? (
        <header className="panel-bar">
          <div
            className="panel-session"
            onDoubleClick={() => workspace.startRename(id, 'panel')}
            onContextMenu={(event) => {
              event.preventDefault();
              setMenu({ x: event.clientX, y: event.clientY });
            }}
          >
            <ShellIcon small shell={session.shell} tint={tint} />
            <CommandMark session={session} />
            {renamingHere ? (
              <RenameInput session={session} className="panel-rename" />
            ) : (
              <select
                aria-label={t('terminal.sessionInPanel', { panel: pane + 1 })}
                value={id}
                onChange={(event) =>
                  workspace.assignSession(event.target.value, pane)
                }
              >
                {sessions.map((s) => (
                  <option value={s.id} key={s.id}>
                    {s.name}
                  </option>
                ))}
              </select>
            )}
            {elevated ? (
              <span className="elevated-tag">
                {permissionLabel(session.permission)}
              </span>
            ) : null}
          </div>
          <div className="panel-tools">
            <span className={`live-state ${running ? 'is-running' : ''}`}>
              <i />
              {running
                ? t('terminal.connected')
                : t('terminal.exited', { code: session.exitCode ?? '—' })}
            </span>
            <IconButton label={t('terminal.copy')} onClick={() => void copy()}>
              <Copy size={14} />
            </IconButton>
            <IconButton
              label={t('terminal.clear')}
              onClick={() => terminalRef.current?.clear()}
            >
              <Eraser size={14} />
            </IconButton>
            {closable ? (
              <IconButton
                label={t('terminal.closeInPanel', {
                  name: session.name,
                  panel: pane + 1,
                })}
                onClick={() => void workspace.closeSession(session.id)}
              >
                <X size={14} />
              </IconButton>
            ) : null}
          </div>
          {menu ? (
            <SessionMenu
              at={menu}
              onClose={() => setMenu(null)}
              onRename={() => workspace.startRename(id, 'panel')}
              onOpenInKecode={
                kecodeFolder(session)
                  ? () =>
                      void workspace.openInKecode(kecodeFolder(session) ?? '')
                  : undefined
              }
            />
          ) : null}
        </header>
      ) : null}
      <div className="terminal-well">
        <div className="terminal-content" dir="ltr" ref={containerRef} />
        {stalled ? (
          <div className="terminal-stalled" role="alert">
            <span>
              <strong>{t('terminal.stalled')}</strong>{' '}
              {t('terminal.stalledNote')}
            </span>
            <button
              type="button"
              className="button button-secondary"
              onClick={() => {
                resetTerminal();
                if (!readOnly) workspace.focusPane(pane);
              }}
            >
              <RotateCcw size={13} />
              {t('terminal.reset')}
            </button>
          </div>
        ) : null}
        {neverConnected || dropped ? (
          <div className="ssh-bar" role="status">
            <Plug size={14} aria-hidden="true" />
            <span>
              {neverConnected ? (
                t('hosts.bar.notConnected')
              ) : session.exitCode === 255 ? (
                disconnects[id] ? (
                  <>
                    {t('hosts.bar.disconnected')}:{' '}
                    <bdi dir="ltr">{disconnects[id]}</bdi>
                  </>
                ) : (
                  t('hosts.bar.disconnected')
                )
              ) : (
                t('hosts.bar.ended')
              )}
              {' — '}
            </span>
            <button
              type="button"
              className="button button-secondary"
              disabled={busy}
              onClick={() => void workspace.reconnectSession(id)}
            >
              {busy ? <LoaderCircle size={13} className="spin" /> : null}
              {neverConnected
                ? t('hosts.bar.connect')
                : t('hosts.bar.reconnect')}
            </button>
            {sshMissing ? (
              <span className="ssh-bar-guide">{t('hosts.sshMissing')}</span>
            ) : null}
          </div>
        ) : null}
        {search && searching === id && !readOnly ? (
          <SearchBar
            search={search}
            onClose={() => {
              workspace.closeSearch();
              terminalRef.current?.focus();
            }}
          />
        ) : null}
      </div>
      {!readOnly ? (
        <footer className="panel-foot">
          <span className="panel-path" title={session.cwd ?? session.directory}>
            <FolderOpen size={12} />
            <bdi dir="ltr">{session.cwd ?? session.directory}</bdi>
          </span>
          <span className="panel-meta">
            <span>
              {session.pid
                ? t('sessions.pid', { pid: session.pid })
                : t('terminal.processExited')}
            </span>
            {session.pid && session.containment !== 'job' ? (
              <span title={containmentNote(session.containment)}>
                {containmentLabel(session.containment)}
              </span>
            ) : null}
            <span>{permissionLabel(session.permission)}</span>
          </span>
        </footer>
      ) : null}
      {readOnly && (note || session.status === 'exited') ? (
        <div className="log-exit">
          <Check size={13} />
          {note ??
            t('terminal.exitedWithCode', {
              code: session.exitCode ?? t('terminal.unknownCode'),
            })}
        </div>
      ) : null}
    </section>
  );
}
