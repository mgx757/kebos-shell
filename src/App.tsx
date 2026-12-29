import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type MouseEvent,
} from 'react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import {
  BotMessageSquare,
  AlertCircle,
  Bookmark,
  CheckCircle2,
  ChevronDown,
  CircleQuestionMark,
  FolderKanban,
  Gauge,
  Server,
  LoaderCircle,
  Minus,
  Plus,
  Rows3,
  Settings,
  ShieldCheck,
  Copy,
  Square,
  SquareTerminal,
  X,
} from 'lucide-react';
import { api, desktop, errorMessage } from './api';
import type { Layout, Page } from './types';
import { tabKey, workspace, useWorkspace } from './workspace';
import UpdateBanner from './components/UpdateBanner';
import CommandPalette from './components/CommandPalette';
import NewSessionMenu from './components/NewSessionMenu';
import ProjectsPage from './components/ProjectsPage';
import AboutPage from './components/AboutPage';
import HealthPage from './components/HealthPage';
import SessionsPage from './components/SessionsPage';
import CommandsPage from './components/CommandsPage';
import QuickTools from './components/QuickTools';
import CommandDialogs from './components/CommandDialogs';
import HostsPage from './components/HostsPage';
import SplitDividers from './components/SplitDividers';
import TabBar from './components/TabBar';
import SettingsPage from './components/SettingsPage';
import SearchAll from './components/SearchAll';
import ChangesPanel, {
  ChangesButton,
  changesKey,
  useRepoChanges,
} from './components/ChangesPanel';
import AgentsMenu from './components/AgentsMenu';
import AgentsPage from './components/AgentsPage';
import HostKeyDialog from './components/HostKeyDialog';
import McpApproval from './components/McpApproval';
import TerminalView from './components/TerminalView';
import {
  BrandMark,
  IconButton,
  Kbd,
  Modal,
  ShellIcon,
  StripeMeter,
} from './components/ui';
import { formatMemory, keptRunning } from './types';
import { FreePortDialog, StopPortDialog } from './components/FreePort';
import { t, useLanguage } from './i18n';
import { applyTheme } from './theme';
import { SHOW_AGENTS_BOARD } from './features';
import { hintKeys, keysFor, matchesAction } from './keybindings';

/** Column and row sizes; `minmax(0, …)` lets a panel shrink below its content. */
const stageTracks = (layout: Layout, col: number, row: number) =>
  layout === 1
    ? undefined
    : {
        gridTemplateColumns: `minmax(0, ${col}fr) minmax(0, ${1000 - col}fr)`,
        gridTemplateRows:
          layout === 4
            ? `minmax(0, ${row}fr) minmax(0, ${1000 - row}fr)`
            : '1fr',
      };

const paneArea = (layout: Layout, pane: number) => ({
  gridColumn: layout === 1 ? 1 : (pane % 2) + 1,
  gridRow: layout === 4 ? Math.floor(pane / 2) + 1 : 1,
});

export default function App() {
  const state = useWorkspace();
  // Re-renders the whole interface when the language changes.
  useLanguage();
  // The app theme applies at once; `system` follows Windows.
  const theme = state.settings.theme;
  useEffect(() => applyTheme(theme), [theme]);
  const [menuOpen, setMenuOpen] = useState(false);
  const [quitOpen, setQuitOpen] = useState(false);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [maximized, setMaximized] = useState(false);
  const [railOpen, setRailOpen] = useState(false);
  const [dev, setDev] = useState(false);
  useEffect(() => {
    api.isDevBuild().then(setDev, () => {});
  }, []);
  const railTimer = useRef<number | undefined>(undefined);
  // Hovering the rail for a moment opens it over the content; leaving closes it
  // a little later. Focus inside it keeps it open too.
  const openRailSoon = (delay: number) => {
    window.clearTimeout(railTimer.current);
    railTimer.current = window.setTimeout(() => setRailOpen(true), delay);
  };
  const closeRailSoon = (delay: number) => {
    window.clearTimeout(railTimer.current);
    railTimer.current = window.setTimeout(() => setRailOpen(false), delay);
  };
  useEffect(() => () => window.clearTimeout(railTimer.current), []);
  const closePalette = useCallback(() => setPaletteOpen(false), []);
  const closeMenu = useCallback(() => setMenuOpen(false), []);
  const toggleMenu = () => setMenuOpen((open) => !open);
  const sessions = state.sessions.filter((s) => !s.projectId);
  // Pinned sessions in the host keep running; closing doesn't stop them.
  const running = state.sessions.filter(
    (s) => s.status === 'running' && !keptRunning(s),
  ).length;
  const pinnedRunning = state.sessions.filter(keptRunning).length;
  const runningShells = sessions.filter((s) => s.status === 'running').length;
  const activeId = state.panes[state.focusedPane];
  const onTerminal = state.page === 'terminal';
  const activeSession = sessions.find((s) => s.id === activeId) ?? null;
  // The changes panel opens by itself when the active tab's repository has
  // changes, and closes when it has none. Closed by hand, it stays closed
  // until the changes differ; the button opens it any time.
  const repo = useRepoChanges(activeSession, onTerminal);
  const key = changesKey(repo.changes);
  const [changesOpened, setChangesOpened] = useState(false);
  const [dismissedKey, setDismissedKey] = useState<string | null>(null);
  const changesShown =
    onTerminal && (changesOpened || (key !== '' && key !== dismissedKey));
  const hideChanges = () => {
    setChangesOpened(false);
    setDismissedKey(key);
  };
  const defaultShell = state.settings.defaultShell;
  const bindings = state.settings.keybindings;
  const measured = state.resources.totalMemory > 0;
  const memoryPercent = state.resources.totalMemory
    ? (state.resources.usedMemory / state.resources.totalMemory) * 100
    : 0;

  useEffect(() => {
    if (!desktop) return;
    const win = getCurrentWindow();
    let alive = true;
    const sync = () =>
      void win
        .isMaximized()
        .then((value) => alive && setMaximized(value))
        .catch(() => undefined);
    sync();
    const subscription = win.onResized(sync);
    return () => {
      alive = false;
      void subscription.then((off) => off()).catch(() => undefined);
    };
  }, []);
  useEffect(() => {
    void workspace.initialize();
  }, []);
  useEffect(() => {
    if (!desktop) return;
    const subscription = getCurrentWindow().onCloseRequested((event) => {
      if (running > 0) {
        event.preventDefault();
        setQuitOpen(true);
      }
    });
    return () => {
      void subscription.then((unlisten) => unlisten());
    };
  }, [running]);
  useEffect(() => {
    const key = (event: KeyboardEvent) => {
      if (
        (!event.ctrlKey && !event.altKey && !/^F\d+$/.test(event.code)) ||
        document.querySelector('[aria-modal="true"]')
      )
        return;
      const is = (id: Parameters<typeof matchesAction>[1]) =>
        matchesAction(event, id, bindings);
      if (is('newSession')) {
        event.preventDefault();
        void workspace.createSession(defaultShell);
      } else if (is('palette')) {
        event.preventDefault();
        setPaletteOpen(true);
      } else if (is('searchAll')) {
        event.preventDefault();
        workspace.openSearchAll();
      } else if (is('closeSession') && activeId) {
        event.preventDefault();
        void workspace.closeSession(activeId);
      } else if (activeId && (is('moveTabBack') || is('moveTabForward'))) {
        event.preventDefault();
        workspace.moveSession(activeId, is('moveTabBack') ? -1 : 1);
      }
    };
    document.addEventListener('keydown', key);
    return () => document.removeEventListener('keydown', key);
  }, [activeId, defaultShell, bindings]);

  async function windowAction(action: 'minimize' | 'maximize' | 'close') {
    if (!desktop) return;
    try {
      const window = getCurrentWindow();
      if (action === 'minimize') await window.minimize();
      else if (action === 'maximize') await window.toggleMaximize();
      else if (running) setQuitOpen(true);
      else await window.close();
    } catch (error) {
      workspace.notify(errorMessage(error), true);
    }
  }
  function titlebarDoubleClick(event: MouseEvent<HTMLElement>) {
    const target = event.target as HTMLElement;
    // Bare drag regions are already handled by Tauri itself.
    if (target.hasAttribute('data-tauri-drag-region')) return;
    if (
      target.closest('button, [role="tab"], .session-add, .window-controls')
    ) {
      return;
    }
    void windowAction('maximize');
  }
  async function quit() {
    // Destroy avoids a second close-request event after the user has confirmed.
    // The Rust run loop receives Exit and performs process cleanup.
    try {
      await getCurrentWindow().destroy();
    } catch (error) {
      workspace.notify(errorMessage(error), true);
    }
  }

  const navItems: {
    page: Page;
    label: string;
    icon: typeof SquareTerminal;
  }[] = [
    { page: 'terminal', label: t('rail.terminal'), icon: SquareTerminal },
    { page: 'sessions', label: t('rail.sessions'), icon: Rows3 },
    { page: 'hosts', label: t('rail.hosts'), icon: Server },
    { page: 'projects', label: t('rail.projects'), icon: FolderKanban },
    { page: 'commands', label: t('rail.commands'), icon: Bookmark },
    ...(SHOW_AGENTS_BOARD
      ? [
          {
            page: 'agents' as const,
            label: t('rail.agents'),
            icon: BotMessageSquare,
          },
        ]
      : []),
  ];
  return (
    <div className="application">
      {paletteOpen ? <CommandPalette onClose={closePalette} /> : null}
      <header className="titlebar" onDoubleClick={titlebarDoubleClick}>
        <div className="brand" data-tauri-drag-region>
          <BrandMark size={26} />
          <span className="brand-name" data-tauri-drag-region>
            OLUZA <b>Shell</b>
          </span>
        </div>
        <TabBar
          sessions={sessions}
          activeId={activeId ?? null}
          onTerminal={onTerminal}
          panes={state.panes}
          layout={state.layout}
          group={state.group}
        />
        <div className="session-add">
          <button
            className={`add-tab ${menuOpen ? 'active' : ''}`}
            title={t('app.newSessionTitle')}
            aria-label={t('app.newSessionMenu')}
            aria-expanded={menuOpen}
            data-session-toggle
            onClick={toggleMenu}
          >
            <Plus size={16} />
            <ChevronDown size={12} />
          </button>
          {menuOpen ? <NewSessionMenu onClose={closeMenu} /> : null}
        </div>
        {dev ? (
          <span
            className="dev-badge"
            title="Debug build: separate data from the installed app"
          >
            DEV
          </span>
        ) : null}
        <div className="titlebar-drag" data-tauri-drag-region />
        {SHOW_AGENTS_BOARD && onTerminal ? <AgentsMenu /> : null}
        {onTerminal ? (
          <ChangesButton
            changes={repo.changes}
            shown={changesShown}
            onClick={() =>
              changesShown ? hideChanges() : setChangesOpened(true)
            }
          />
        ) : null}
        <div className="window-controls">
          <IconButton
            label={t('app.minimize')}
            disabled={!desktop}
            onClick={() => void windowAction('minimize')}
          >
            <Minus size={15} />
          </IconButton>
          <IconButton
            label={t('app.maximize')}
            disabled={!desktop}
            onClick={() => void windowAction('maximize')}
          >
            {maximized ? <Copy size={12} /> : <Square size={12} />}
          </IconButton>
          <IconButton
            className="window-close"
            label={t('app.close')}
            disabled={!desktop}
            onClick={() => void windowAction('close')}
          >
            <X size={16} />
          </IconButton>
        </div>
      </header>
      <UpdateBanner />

      <div className="application-body">
        <nav className="rail" aria-label={t('rail.label')}>
          <div
            className={`rail-panel ${railOpen ? 'open' : ''}`}
            onPointerEnter={() => openRailSoon(120)}
            onPointerLeave={() => closeRailSoon(200)}
            onFocus={() => openRailSoon(0)}
            onBlur={(event) => {
              if (!event.currentTarget.contains(event.relatedTarget))
                closeRailSoon(0);
            }}
          >
            <div className="rail-group">
              {navItems.map((item) => (
                <button
                  key={item.page}
                  title={railOpen ? undefined : item.label}
                  aria-label={item.label}
                  aria-current={state.page === item.page ? 'page' : undefined}
                  className={`rail-item ${state.page === item.page ? 'active' : ''}`}
                  onClick={() => {
                    workspace.navigate(item.page);
                    setMenuOpen(false);
                  }}
                >
                  <i className="rail-icon">
                    <item.icon size={20} strokeWidth={1.75} />
                    {item.page === 'sessions' && sessions.length ? (
                      <em className="rail-count">{sessions.length}</em>
                    ) : null}
                    {item.page === 'projects' &&
                    state.sessions.some(
                      (s) => s.projectId && s.status === 'running',
                    ) ? (
                      <em className="rail-live" />
                    ) : null}
                  </i>
                  <span aria-hidden="true">{item.label}</span>
                </button>
              ))}
            </div>
            <div className="rail-group">
              <button
                title={railOpen ? undefined : t('rail.aboutLabel')}
                aria-label={t('rail.aboutLabel')}
                aria-current={state.page === 'about' ? 'page' : undefined}
                className={`rail-item ${state.page === 'about' ? 'active' : ''}`}
                onClick={() => workspace.navigate('about')}
              >
                <i className="rail-icon">
                  <CircleQuestionMark size={20} strokeWidth={1.75} />
                  {state.update ? (
                    <em
                      className="rail-dot"
                      role="img"
                      aria-label={t('rail.updateDot')}
                    />
                  ) : null}
                </i>
                <span aria-hidden="true">{t('rail.about')}</span>
              </button>
              <button
                title={railOpen ? undefined : t('rail.healthLabel')}
                aria-label={t('rail.healthLabel')}
                aria-current={state.page === 'health' ? 'page' : undefined}
                className={`rail-item ${state.page === 'health' ? 'active' : ''}`}
                onClick={() => workspace.navigate('health')}
              >
                <Gauge size={20} strokeWidth={1.75} />
                <span aria-hidden="true">{t('rail.health')}</span>
              </button>
              <button
                title={railOpen ? undefined : t('rail.settingsLabel')}
                aria-label={t('rail.settingsLabel')}
                aria-current={state.page === 'settings' ? 'page' : undefined}
                className={`rail-item ${state.page === 'settings' ? 'active' : ''}`}
                onClick={() => workspace.navigate('settings')}
              >
                <Settings size={20} strokeWidth={1.75} />
                <span aria-hidden="true">{t('rail.settings')}</span>
              </button>
            </div>
          </div>
        </nav>

        <main className="main-workspace">
          {!desktop ? (
            <div className="preview-banner">
              <i />
              <strong>{t('app.browserPreview')}</strong>
              <span>{t('app.browserPreviewNote')}</span>
              <code>npm run desktop</code>
            </div>
          ) : null}
          {!state.ready ? (
            <div className="loading-state">
              <BrandMark size={56} striped />
              <p>{t('app.opening')}</p>
            </div>
          ) : state.fatalError ? (
            <div className="empty-state">
              <AlertCircle size={30} />
              <h1>{t('app.openFailed')}</h1>
              <p>{state.fatalError}</p>
              <button
                className="button button-primary"
                onClick={() => location.reload()}
              >
                {t('app.tryAgain')}
              </button>
            </div>
          ) : (
            <>
              <div
                className={`terminal-page ${!onTerminal ? 'page-hidden' : ''}`}
                aria-hidden={!onTerminal}
              >
                {state.searchingAll && onTerminal ? <SearchAll /> : null}
                <div
                  className={`terminal-stage layout-${state.layout}`}
                  style={stageTracks(
                    state.layout,
                    state.colSplit,
                    state.rowSplit,
                  )}
                >
                  {sessions.map((session) => {
                    const pane = state.panes.indexOf(session.id);
                    const shown = pane >= 0 && pane < state.layout;
                    return (
                      <div
                        key={tabKey(session.id)}
                        className={`terminal-slot ${!shown ? 'slot-hidden' : ''}`}
                        style={shown ? paneArea(state.layout, pane) : undefined}
                      >
                        <TerminalView
                          session={session}
                          pane={pane}
                          shown={shown && onTerminal}
                          focused={pane === state.focusedPane && onTerminal}
                        />
                      </div>
                    );
                  })}
                  <SplitDividers
                    layout={state.layout}
                    colSplit={state.colSplit}
                    rowSplit={state.rowSplit}
                  />
                  {changesShown ? (
                    <ChangesPanel
                      session={activeSession}
                      repo={repo}
                      onHide={hideChanges}
                    />
                  ) : null}
                  {Array.from({ length: state.layout }, (_, pane) =>
                    !state.panes[pane] ? (
                      <div
                        className="empty-pane"
                        key={`empty-${pane}`}
                        style={paneArea(state.layout, pane)}
                      >
                        <BrandMark
                          size={state.layout === 4 ? 52 : 84}
                          striped
                          tile={false}
                        />
                        <h2>
                          {state.layout === 1
                            ? t('emptyPanel.singleTitle')
                            : t('emptyPanel.freeTitle', { panel: pane + 1 })}
                        </h2>
                        <p>
                          {state.layout === 1
                            ? t('emptyPanel.singleBody')
                            : t('emptyPanel.freeBody')}
                        </p>
                        <div className="empty-actions">
                          <button
                            className="button button-primary"
                            disabled={state.creating || !desktop}
                            onClick={() =>
                              void workspace.createSession('powershell', pane)
                            }
                          >
                            {state.creating ? (
                              <LoaderCircle size={15} className="spin" />
                            ) : (
                              <ShellIcon small />
                            )}
                            {t('emptyPanel.newPowershell')}
                          </button>
                          <button
                            className="button button-secondary"
                            disabled={state.creating || !desktop}
                            onClick={() =>
                              void workspace.createSession('cmd', pane)
                            }
                          >
                            {t('emptyPanel.openCmd')}
                          </button>
                        </div>
                        {sessions.some((s) => !state.panes.includes(s.id)) ? (
                          <select
                            aria-label={t('emptyPanel.assign', {
                              panel: pane + 1,
                            })}
                            defaultValue=""
                            onChange={(e) => {
                              if (e.target.value)
                                workspace.assignSession(e.target.value, pane);
                            }}
                          >
                            <option value="" disabled>
                              {t('emptyPanel.moveHere')}
                            </option>
                            {sessions
                              .filter((s) => !state.panes.includes(s.id))
                              .map((s) => (
                                <option key={s.id} value={s.id}>
                                  {s.name}
                                </option>
                              ))}
                          </select>
                        ) : null}
                        {state.layout === 1 ? (
                          <div
                            className="shortcut-row"
                            aria-label={t('emptyPanel.shortcuts')}
                          >
                            <span>
                              <Kbd>
                                {hintKeys(keysFor('newSession', bindings))}
                              </Kbd>
                              {t('emptyPanel.newSession')}
                            </span>
                            <span>
                              <Kbd>
                                {hintKeys(keysFor('closeSession', bindings))}
                              </Kbd>
                              {t('emptyPanel.closeSession')}
                            </span>
                            <span>
                              <Kbd>{hintKeys(keysFor('copy', bindings))}</Kbd>
                              <Kbd>{hintKeys(keysFor('paste', bindings))}</Kbd>
                              {t('emptyPanel.copyPaste')}
                            </span>
                          </div>
                        ) : null}
                      </div>
                    ) : null,
                  )}
                </div>
              </div>
              {state.page === 'sessions' ? (
                <SessionsPage onNew={() => setMenuOpen(true)} />
              ) : null}
              {state.page === 'projects' ? <ProjectsPage /> : null}
              {state.page === 'hosts' ? <HostsPage /> : null}
              {state.page === 'commands' ? <CommandsPage /> : null}
              {SHOW_AGENTS_BOARD && state.page === 'agents' ? (
                <AgentsPage />
              ) : null}
              {state.page === 'health' ? <HealthPage /> : null}
              {state.page === 'settings' ? <SettingsPage /> : null}
              {state.page === 'about' ? <AboutPage /> : null}
            </>
          )}
        </main>
      </div>

      <footer className="statusbar">
        <div className="status-group">
          <span className="status-item">
            <i className={desktop ? 'status-dot' : 'status-dot offline'} />
            {desktop ? t('status.localWorkspace') : t('app.browserPreview')}
          </span>
          <span className="status-item">
            {t('status.shellsRunning', { count: runningShells })}
          </span>
        </div>
        <div className="status-group">
          {state.settings.showTerminalUsage ? (
            <>
              <span className="status-item" title={t('status.systemCpu')}>
                {t('status.cpu')}
                <StripeMeter
                  value={measured ? state.resources.cpu : 0}
                  label={t('status.systemCpu')}
                />
                <b>{measured ? `${state.resources.cpu.toFixed(0)}%` : '—'}</b>
              </span>
              {state.gpu && (
                <span
                  className="status-item"
                  title={[
                    state.gpu.name,
                    `${t('status.gpuMemory')}: ${formatMemory(state.gpu.usedMemory)} / ${formatMemory(state.gpu.totalMemory)}`,
                    ...(state.gpu.otherAdapters.length
                      ? [
                          t('status.gpuOthers', {
                            names: state.gpu.otherAdapters.join(', '),
                          }),
                        ]
                      : []),
                  ].join('\n')}
                >
                  {t('status.gpu')}
                  <StripeMeter
                    value={state.gpu.utilization}
                    label={t('status.systemGpu')}
                  />
                  <b className="status-wide" dir="ltr">
                    {`${state.gpu.utilization.toFixed(0)}% · ${formatMemory(state.gpu.usedMemory)}`}
                  </b>
                </span>
              )}
              <span className="status-item" title={t('status.systemMemory')}>
                {t('status.ram')}
                <StripeMeter
                  value={measured ? memoryPercent : 0}
                  label={t('status.systemMemory')}
                />
                <b className="status-wide" dir="ltr">
                  {measured
                    ? `${formatMemory(state.resources.usedMemory)} · ${memoryPercent.toFixed(0)}%`
                    : '—'}
                </b>
              </span>
            </>
          ) : null}
          <span className={`status-item ${state.info?.elevated ? 'warn' : ''}`}>
            <ShieldCheck size={12} />
            {state.info?.elevated
              ? t('permission.inherited')
              : t('status.standard')}
          </span>
          <span className="status-item muted" dir="ltr">
            v{state.info?.version ?? '0.1.0'}
          </span>
        </div>
      </footer>

      {state.toast ? (
        <div
          className={`toast ${state.toast.error ? 'toast-error' : ''}`}
          role={state.toast.error ? 'alert' : 'status'}
        >
          {state.toast.error ? (
            <AlertCircle size={17} />
          ) : (
            <CheckCircle2 size={17} />
          )}
          <span>{state.toast.message}</span>
          {state.toast.action ? (
            <button
              type="button"
              className="button button-secondary toast-action"
              onClick={() => {
                const action = state.toast?.action;
                workspace.dismissToast();
                action?.run();
              }}
            >
              {state.toast.action.label}
            </button>
          ) : null}
          <IconButton label={t('app.dismiss')} onClick={workspace.dismissToast}>
            <X size={14} />
          </IconButton>
        </div>
      ) : null}
      <CommandDialogs />
      <QuickTools />
      <StopPortDialog />
      <FreePortDialog />
      <McpApproval />
      <HostKeyDialog />
      {state.pinChoice ? (
        <Modal
          title={t('pinned.busyTitle')}
          onClose={workspace.cancelPinChoice}
        >
          <div className="confirm-body">
            <p>{t('pinned.busyBody')}</p>
          </div>
          <div className="form-footer">
            <button
              className="button button-secondary"
              onClick={() =>
                void workspace.pinSession(
                  state.pinChoice ?? '',
                  true,
                  'onNextStart',
                )
              }
            >
              {t('pinned.pinLater')}
            </button>
            <button
              className="button button-danger"
              onClick={() =>
                void workspace.pinSession(
                  state.pinChoice ?? '',
                  true,
                  'restartNow',
                )
              }
            >
              {t('pinned.restartNow')}
            </button>
          </div>
        </Modal>
      ) : null}
      {state.pinnedNotice ? (
        <Modal
          title={t('pinned.noticeTitle')}
          onClose={() => workspace.closePinnedNotice(false)}
        >
          <div className="confirm-body">
            <p>{t('pinned.noticeBody')}</p>
          </div>
          <div className="form-footer">
            <button
              className="button button-secondary"
              onClick={() => workspace.closePinnedNotice(true)}
            >
              {t('pinned.noticeDismiss')}
            </button>
            <button
              className="button button-primary"
              onClick={() => workspace.closePinnedNotice(false)}
            >
              {t('pinned.noticeOk')}
            </button>
          </div>
        </Modal>
      ) : null}
      {quitOpen ? (
        <Modal
          title={t('quit.title')}
          subtitle={t('quit.subtitle', { count: running })}
          onClose={() => setQuitOpen(false)}
        >
          <div className="confirm-body">
            <p>{t('quit.body')}</p>
            {pinnedRunning ? (
              <p>{t('quit.pinned', { count: pinnedRunning })}</p>
            ) : null}
          </div>
          <div className="form-footer">
            <button
              className="button button-secondary"
              onClick={() => setQuitOpen(false)}
            >
              {t('quit.keep')}
            </button>
            <button
              className="button button-danger"
              onClick={() => void quit()}
            >
              {t('quit.confirm')}
            </button>
          </div>
        </Modal>
      ) : null}
    </div>
  );
}
