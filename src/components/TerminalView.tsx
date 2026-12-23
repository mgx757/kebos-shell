import { useCallback, useEffect, useRef, useState } from 'react';
import { Terminal } from '@xterm/xterm';
import { FitAddon } from '@xterm/addon-fit';
import { SearchAddon } from '@xterm/addon-search';
import {
  Bookmark,
  Check,
  Copy,
  Eraser,
  FolderOpen,
  LoaderCircle,
  Plug,
  RotateCcw,
  RotateCw,
  FileCode,
  Save,
  Sparkles,
  SquareTerminal,
  TextSelect,
} from 'lucide-react';
import '@xterm/xterm/css/xterm.css';
import { api, attachOutput, errorMessage } from '../api';
import type { OutputAttachment } from '../api';
import { currentSettings, useWorkspace, workspace } from '../workspace';
import type { Session } from '../types';
import {
  containmentLabel,
  containmentNote,
  isNotConnected,
  isSsh,
  isWsl,
} from '../types';

/** Acknowledge written output about this often (flow control, see api.ts). */
const ACK_EVERY_BYTES = 256 * 1024;
/** The private OSC that ends restored output; `RESTORE_MARK` in scrollback.rs. */
const RESTORE_MARK = 7701;
import SearchBar from './SearchBar';
import ActionMenu from './ActionMenu';
import { IconButton } from './ui';
import { t } from '../i18n';
import { activeScheme, xtermTheme } from '../theme';
import { enableWebgl } from '../renderer';
import { createWriteWatchdog, lastPageError } from '../watchdog';
import { registerTerminal, terminalOf } from '../terminalRegistry';
import { exportOutput } from '../exportOutput';
import { linkProvider } from '../smartLinks';
import { BLOCK_ACTIONS, isAppShortcut, matchesAction } from '../keybindings';
import type { ActionId } from '../keybindings';
import { BlockView, blockViewOf, registerBlockView } from '../blockView';
import { suggestTool } from '../quickTools';
import { suggestName } from '../savedCommands';
import { agentOf, blockMarkdown, fixPrompt, pickAgentTab } from '../askAgent';
import { RtlLayer } from '../rtl';
import type { BlockToolbar } from '../blockView';

interface Props {
  session: Session;
  shown: boolean;
  focused?: boolean;
  pane?: number;
  readOnly?: boolean;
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
  readOnly = false,
  replay,
  note,
}: Props) {
  const {
    settings,
    searching,
    disconnects,
    sshMissing,
    reconnecting,
    sessions,
  } = useWorkspace();
  const sessionsRef = useRef(sessions);
  sessionsRef.current = sessions;
  const {
    fontSize,
    scrollback,
    terminalScheme,
    customScheme,
    gpuRendering,
    commandBlocks,
  } = settings;
  const blocksRef = useRef<BlockView | null>(null);
  const [toolbar, setToolbar] = useState<BlockToolbar | null>(null);
  // Blocks are for live sessions; Logs and replays have no prompt to rerun at.
  const withBlocks = !readOnly && replay === undefined;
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
  const sessionRef = useRef(session);
  sessionRef.current = session;
  const bindRef = useRef<((sessionId: string) => () => void) | null>(null);
  const runningRef = useRef(session.status === 'running');
  runningRef.current = session.status === 'running';
  const [menu, setMenu] = useState<{
    x: number;
    y: number;
    selection: string;
  } | null>(null);
  const closeMenu = useCallback(() => setMenu(null), []);
  const pasteClipboard = useCallback(() => {
    const term = terminalRef.current;
    if (!term) return;
    navigator.clipboard
      .readText()
      .then((text) => {
        term.paste(text);
        term.focus();
      })
      .catch(() => workspace.notify(t('terminal.clipboardDenied'), true));
  }, []);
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
    container.style.backgroundColor = term.options.theme?.background ?? '';
    const fit = new FitAddon();
    term.loadAddon(fit);
    const searchAddon = new SearchAddon();
    term.loadAddon(searchAddon);
    setSearch(searchAddon);
    // Ctrl+click, so that a click in a terminal never leaves the app by accident.
    // URLs open in the browser; file references that exist open in an editor.
    const failed = (error: unknown) =>
      workspace.notify(errorMessage(error), true);
    term.registerLinkProvider(
      linkProvider(
        term,
        {
          cwd: () => sessionRef.current.cwd ?? sessionRef.current.directory,
          files: () => !isSsh(sessionRef.current.shell),
          exists: async (path, cwd) =>
            (await api.checkFileLink(path, cwd ?? null)) !== null,
          openUrl: (url) => void api.openUrl(url).catch(failed),
          openFile: (link) =>
            void api
              .openFileLink(
                link.path,
                sessionRef.current.cwd ?? sessionRef.current.directory,
                link.line ?? null,
                link.col ?? null,
              )
              .catch(failed),
          hint: (text) => {
            container.title = text ?? '';
          },
        },
        t('terminal.ctrlClickToOpen'),
      ),
    );
    // Restored output ends with RESTORE_MARK, and ConPTY starts the new shell
    // with ESC[2J. Only that first clear pushes the screen into scrollback, so
    // the restored output stays above the prompt; later clears erase as usual.
    let keepNextClear = false;
    term.parser.registerOscHandler(RESTORE_MARK, () => {
      keepNextClear = true;
      return true;
    });
    term.parser.registerCsiHandler({ final: 'J' }, (params) => {
      const mode = typeof params[0] === 'number' ? params[0] : 0;
      blocksRef.current?.erased(mode, mode === 2 && keepNextClear);
      if (mode === 2) {
        if (term.options.scrollOnEraseInDisplay !== keepNextClear)
          term.options.scrollOnEraseInDisplay = keepNextClear;
        keepNextClear = false;
      }
      return false;
    });
    let disposed = false;
    let inputChain = Promise.resolve();
    const send = (data: string) => {
      inputChain = inputChain
        .then(() => api.write(idRef.current, data))
        .catch((error) => {
          if (!disposed && runningRef.current)
            workspace.notify(errorMessage(error), true);
        });
    };
    const blocks = withBlocks
      ? new BlockView(term, {
          live: () => runningRef.current,
          write: send,
          started: (command) => {
            // An agent about to edit files: save a checkpoint to go back to.
            const agent = agentOf(command);
            const current = sessionRef.current;
            if (!agent || isSsh(current.shell) || isWsl(current.shell)) return;
            const folder = current.cwd ?? current.directory;
            if (!folder) return;
            api
              .gitCheckpointCreate(
                folder,
                t('checkpoints.beforeAgent', { agent, command }),
              )
              .then(() =>
                workspace.notify(t('checkpoints.savedBeforeAgent', { agent })),
              )
              // Not a repository, or git is missing: nothing to save.
              .catch(() => undefined);
          },
        })
      : null;
    term.open(container);
    terminalRef.current = term;
    const rtl = new RtlLayer(term);
    rtl.attach();
    blocks?.attach();
    blocks?.setEnabled(currentSettings().commandBlocks);
    blocksRef.current = blocks;
    const unsubscribe = blocks?.subscribe(setToolbar);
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
      send(data);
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
      const keys = currentSettings().keybindings;
      if (matchesAction(event, 'copy', keys)) {
        if (event.type === 'keydown') {
          event.preventDefault();
          void copy();
        }
        return false;
      }
      if (matchesAction(event, 'paste', keys)) {
        if (event.type === 'keydown' && !readOnly) {
          event.preventDefault();
          navigator.clipboard
            .readText()
            .then((text) => term.paste(text))
            .catch(() => workspace.notify(t('terminal.clipboardDenied'), true));
        }
        return false;
      }
      const plain = event.ctrlKey && !event.shiftKey && !event.altKey;
      if (plain && currentSettings().ctrlCopyPaste) {
        if (event.code === 'KeyC' && term.hasSelection()) {
          if (event.type === 'keydown') {
            event.preventDefault();
            void copy();
          }
          return false;
        }
        if (event.code === 'KeyV' && !readOnly) {
          if (event.type === 'keydown') {
            event.preventDefault();
            navigator.clipboard
              .readText()
              .then((text) => term.paste(text))
              .catch(() =>
                workspace.notify(t('terminal.clipboardDenied'), true),
              );
          }
          return false;
        }
      }
      if (currentSettings().zoomKeys) {
        const step = matchesAction(event, 'zoomIn', keys)
          ? 1
          : matchesAction(event, 'zoomOut', keys)
            ? -1
            : matchesAction(event, 'zoomReset', keys)
              ? 'reset'
              : null;
        if (step !== null) {
          if (event.type === 'keydown') {
            event.preventDefault();
            workspace.zoomFont(step);
          }
          return false;
        }
      }
      // With zoom keys off, the program in the terminal gets them.
      if (
        !currentSettings().zoomKeys &&
        (matchesAction(event, 'zoomIn', keys) ||
          matchesAction(event, 'zoomOut', keys) ||
          matchesAction(event, 'zoomReset', keys))
      )
        return true;
      const blockAction = BLOCK_ACTIONS.find((action) =>
        matchesAction(event, action, keys),
      );
      if (blockAction) {
        // Full-screen programs and shells without blocks keep these keys.
        if (
          !blocks ||
          !currentSettings().commandBlocks ||
          term.buffer.active.type !== 'normal'
        )
          return true;
        if (event.type === 'keydown') {
          event.preventDefault();
          runBlockAction(blocks, blockAction);
        }
        return false;
      }
      // Every other app shortcut belongs to the app, not to the program here.
      if (isAppShortcut(event, keys)) return false;
      return true;
    });
    const wheel = (event: WheelEvent) => {
      if (!event.ctrlKey || !currentSettings().zoomKeys || event.deltaY === 0)
        return;
      event.preventDefault();
      workspace.zoomFont(event.deltaY < 0 ? 1 : -1);
    };
    container.addEventListener('wheel', wheel, { passive: false });
    fitTerminal();
    return () => {
      container.removeEventListener('wheel', wheel);
      disposed = true;
      bindRef.current = null;
      unsubscribe?.();
      blocks?.dispose();
      rtl.dispose();
      blocksRef.current = null;
      setToolbar(null);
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
  }, [readOnly, copy, replay, generation, withBlocks]);

  // Search and export read this terminal's buffer by session id.
  useEffect(() => {
    if (readOnly || replay !== undefined) return;
    const unregister = registerTerminal(id, () => terminalRef.current);
    const unregisterBlocks = registerBlockView(id, () => blocksRef.current);
    return () => {
      unregister();
      unregisterBlocks();
    };
  }, [id, readOnly, replay]);

  useEffect(() => {
    blocksRef.current?.setEnabled(commandBlocks);
  }, [commandBlocks, generation]);

  const copyText = async (text: string, done: string) => {
    try {
      await navigator.clipboard.writeText(text);
      workspace.notify(done);
    } catch {
      workspace.notify(t('terminal.clipboardFailed'), true);
    }
  };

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
    if (term) {
      const theme = xtermTheme(activeScheme({ terminalScheme, customScheme }));
      term.options.theme = theme;
      // The inner padding shows the terminal's own background.
      if (containerRef.current) {
        containerRef.current.style.backgroundColor = theme.background ?? '';
        // The floating buttons' backdrop.
        containerRef.current.parentElement?.style.setProperty(
          '--term-bg',
          theme.background ?? '',
        );
      }
    }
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

  const running = session.status === 'running';
  const ssh = !readOnly && isSsh(session.shell);
  const neverConnected = ssh && isNotConnected(session);
  const dropped = ssh && !running && !neverConnected;
  const busy = reconnecting.includes(id);

  return (
    <section
      className={`terminal-panel ${focused ? 'panel-focused' : ''} ${readOnly ? 'log-terminal' : ''}`}
      onFocusCapture={() => {
        if (!readOnly) workspace.focusPane(pane);
      }}
      onMouseDown={() => {
        if (!readOnly) workspace.focusPane(pane);
      }}
      data-session-id={session.id}
      aria-label={
        readOnly
          ? t('terminal.logsLabel', { name: session.name })
          : t('terminal.panelLabel', { panel: pane + 1 })
      }
    >
      <div
        className="terminal-well"
        onMouseMove={(event) => {
          const blocks = blocksRef.current;
          if (!blocks) return;
          // Over the toolbar, the block it belongs to stays.
          if ((event.target as Element).closest('.block-toolbar')) return;
          if (!containerRef.current?.contains(event.target as Node)) {
            blocks.hover(null);
            return;
          }
          blocks.hover(event.clientY);
        }}
        onMouseLeave={() => blocksRef.current?.hover(null)}
      >
        <div
          className="terminal-content"
          dir="ltr"
          ref={containerRef}
          onContextMenu={(event) => {
            // Copy and paste live here, so Ctrl+C and Ctrl+V reach the shell.
            event.preventDefault();
            const selection = terminalRef.current?.getSelection() ?? '';
            if (!selection && readOnly) return;
            setMenu({ x: event.clientX, y: event.clientY, selection });
          }}
        />
        {menu ? (
          <ActionMenu
            at={menu}
            onClose={closeMenu}
            items={[
              ...(menu.selection
                ? [
                    {
                      label: t('terminal.menuCopy'),
                      run: () => {
                        const text = menu.selection;
                        navigator.clipboard
                          .writeText(text)
                          .then(() => {
                            workspace.notify(t('terminal.copied'));
                            terminalRef.current?.focus();
                          })
                          .catch(() =>
                            workspace.notify(
                              t('terminal.clipboardFailed'),
                              true,
                            ),
                          );
                      },
                    },
                    {
                      label: toolLabel(menu.selection),
                      run: () => workspace.openTools(menu.selection),
                    },
                  ]
                : []),
              ...(readOnly
                ? []
                : [{ label: t('terminal.menuPaste'), run: pasteClipboard }]),
            ]}
          />
        ) : null}
        {toolbar && commandBlocks ? (
          <BlockBar
            toolbar={toolbar}
            onCopyCommand={() => {
              const command = blocksRef.current?.command(toolbar.id);
              if (command) void copyText(command, t('blocks.commandCopied'));
            }}
            onCopyOutput={() => {
              const text = blocksRef.current?.outputText(toolbar.id);
              if (text === null || text === undefined)
                workspace.notify(t('blocks.noOutput'));
              else void copyText(text, t('blocks.outputCopied'));
            }}
            onSave={() => {
              const rows = blocksRef.current?.outputRange(toolbar.id);
              if (!rows) workspace.notify(t('blocks.noOutput'));
              else void exportOutput(id, session.name, rows);
            }}
            onRerun={() => {
              if (blocksRef.current?.rerun(toolbar.id))
                terminalRef.current?.focus();
            }}
            onSelect={() => blocksRef.current?.selectBlock(toolbar.id)}
            onSaveCommand={() => {
              const command = blocksRef.current?.command(toolbar.id) ?? '';
              if (command.includes('\n'))
                workspace.notify(t('commands.oneLine'), true);
              else if (command)
                workspace.editCommand({ command, name: suggestName(command) });
            }}
            onMarkdown={() => {
              const view = blocksRef.current;
              if (!view) return;
              void copyText(
                blockMarkdown(
                  view.command(toolbar.id),
                  view.outputText(toolbar.id),
                ),
                t('blocks.markdownCopied'),
              );
            }}
            onAskAgent={() => {
              const view = blocksRef.current;
              if (!view) return;
              const folder = session.cwd ?? session.directory ?? null;
              const command = view.command(toolbar.id);
              const prompt = fixPrompt(
                {
                  command,
                  output: view.outputText(toolbar.id),
                  exitCode: toolbar.exitCode,
                  folder,
                  shell: session.shell,
                },
                {
                  intro: t('blocks.agentIntro', {
                    shell: session.shell,
                    folder: folder ?? '?',
                    code: toolbar.exitCode ?? '?',
                  }),
                  outputHeading: t('blocks.agentOutput'),
                  outputCut: t('blocks.agentOutputCut'),
                  noOutput: t('blocks.agentNoOutput'),
                  ask: t('blocks.agentAsk'),
                },
              );
              const tabs = sessionsRef.current.flatMap((s) => {
                if (s.id === id || s.status !== 'running') return [];
                const agent = agentOf(
                  blockViewOf(s.id)?.runningCommand() ?? '',
                );
                return agent
                  ? [{ id: s.id, agent, folder: s.cwd ?? s.directory }]
                  : [];
              });
              const target = pickAgentTab(tabs, folder);
              const term = target ? terminalOf(target.id) : null;
              // Without bracketed paste, each line break would press Enter.
              if (target && term?.modes.bracketedPasteMode) {
                term.paste(prompt);
                workspace.selectSession(target.id);
                window.setTimeout(() => term.focus(), 60);
                workspace.notify(
                  t('blocks.sentToAgent', { agent: target.agent }),
                );
              } else {
                void copyText(prompt, t('blocks.agentPromptCopied'));
              }
            }}
          />
        ) : null}
        {!readOnly ? (
          <div className="terminal-tools">
            <IconButton label={t('terminal.copy')} onClick={() => void copy()}>
              <Copy size={14} />
            </IconButton>
            <IconButton
              label={t('terminal.clear')}
              onClick={() => terminalRef.current?.clear()}
            >
              <Eraser size={14} />
            </IconButton>
            <IconButton
              label={t('exportOutput.menu')}
              onClick={() => void exportOutput(id, session.name)}
            >
              <Save size={14} />
            </IconButton>
          </div>
        ) : null}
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

/** Names the tool that fits the selected text, or all of them. */
function toolLabel(selection: string) {
  const tool = suggestTool(selection);
  return tool ? t(`tools.menu.${tool}`) : t('tools.menu.any');
}

function runBlockAction(blocks: BlockView, action: ActionId) {
  if (action === 'previousPrompt') blocks.previousPrompt();
  else if (action === 'nextPrompt') blocks.nextPrompt();
  else if (action === 'selectPreviousBlock') blocks.selectPreviousOutput();
}

const statusLabel = (toolbar: BlockToolbar) =>
  toolbar.status === 'failed'
    ? t('blocks.status.failed', { code: toolbar.exitCode ?? '' })
    : t(`blocks.status.${toolbar.status}`);

/** The toolbar of the block under the pointer, or of the selected block. */
function BlockBar({
  toolbar,
  onCopyCommand,
  onCopyOutput,
  onSave,
  onRerun,
  onSelect,
  onSaveCommand,
  onMarkdown,
  onAskAgent,
}: {
  toolbar: BlockToolbar;
  onCopyCommand: () => void;
  onCopyOutput: () => void;
  onSave: () => void;
  onRerun: () => void;
  onSelect: () => void;
  onSaveCommand: () => void;
  onMarkdown: () => void;
  onAskAgent: () => void;
}) {
  return (
    <div
      className="block-toolbar"
      role="toolbar"
      aria-label={t('blocks.toolbar')}
      style={{ top: toolbar.top }}
      onMouseDown={(event) => event.preventDefault()}
    >
      <span
        className={`block-status block-${toolbar.status}`}
        role="img"
        aria-label={statusLabel(toolbar)}
        title={statusLabel(toolbar)}
      />
      {toolbar.status === 'failed' ? (
        <IconButton
          className="block-ask-agent"
          label={t('blocks.askAgent')}
          onClick={onAskAgent}
        >
          <Sparkles size={14} />
        </IconButton>
      ) : null}
      <IconButton label={t('blocks.copyCommand')} onClick={onCopyCommand}>
        <SquareTerminal size={14} />
      </IconButton>
      <IconButton
        label={t('blocks.copyOutput')}
        onClick={onCopyOutput}
        disabled={!toolbar.hasOutput}
      >
        <Copy size={14} />
      </IconButton>
      <IconButton
        label={t('blocks.saveOutput')}
        onClick={onSave}
        disabled={!toolbar.hasOutput}
      >
        <Save size={14} />
      </IconButton>
      <IconButton
        label={t('blocks.rerun')}
        title={toolbar.canRerun ? t('blocks.rerun') : t('blocks.rerunBusy')}
        aria-disabled={!toolbar.canRerun}
        className={toolbar.canRerun ? '' : 'is-disabled'}
        onClick={() => {
          if (toolbar.canRerun) onRerun();
        }}
      >
        <RotateCw size={14} />
      </IconButton>
      <IconButton
        label={t('blocks.copyMarkdown')}
        onClick={onMarkdown}
        disabled={toolbar.status === 'running'}
      >
        <FileCode size={14} />
      </IconButton>
      <IconButton label={t('blocks.saveCommand')} onClick={onSaveCommand}>
        <Bookmark size={14} />
      </IconButton>
      <IconButton label={t('blocks.select')} onClick={onSelect}>
        <TextSelect size={14} />
      </IconButton>
    </div>
  );
}
