import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type MouseEvent,
} from 'react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import {
  AlertCircle,
  CheckCircle2,
  ChevronDown,
  ChevronsLeft,
  CircleQuestionMark,
  FolderKanban,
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
import { desktop, errorMessage } from './api';
import type { Layout, Page } from './types';
import { workspace, useRailCollapsed, useWorkspace } from './workspace';
import CommandPalette from './components/CommandPalette';
import NewSessionMenu from './components/NewSessionMenu';
import ProjectsPage from './components/ProjectsPage';
import AboutPage from './components/AboutPage';
import SessionsPage from './components/SessionsPage';
import SplitDividers from './components/SplitDividers';
import SessionTab from './components/SessionTab';
import SettingsPage from './components/SettingsPage';
import TerminalView from './components/TerminalView';
import {
  BrandMark,
  IconButton,
  Kbd,
  Modal,
  ShellIcon,
  StripeMeter,
} from './components/ui';
import { formatMemory } from './types';
import { t, useLanguage } from './i18n';
import { applyTheme } from './theme';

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
  const collapsed = useRailCollapsed();
  const railRef = useRef<HTMLElement>(null);
  const wasCollapsed = useRef(collapsed);
  // The page grid jumps to the new width at once, so the terminals refit a
  // single time; only the rail itself animates between the two widths.
  useLayoutEffect(() => {
    const rail = railRef.current;
    const before = wasCollapsed.current;
    wasCollapsed.current = collapsed;
    if (!rail || before === collapsed) return;
    if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
    const wide = 'var(--rail-wide)';
    const narrow = 'var(--rail-narrow)';
    const animation = rail.animate(
      [
        { width: before ? narrow : wide },
        { width: collapsed ? narrow : wide },
      ],
      { duration: 150, easing: 'ease-out' },
    );
    return () => animation.cancel();
  }, [collapsed]);
  const closePalette = useCallback(() => setPaletteOpen(false), []);
  const closeMenu = useCallback(() => setMenuOpen(false), []);
  const toggleMenu = () => setMenuOpen((open) => !open);
  const sessions = state.sessions.filter((s) => !s.projectId);
  const running = state.sessions.filter((s) => s.status === 'running').length;
  const runningShells = sessions.filter((s) => s.status === 'running').length;
  const activeId = state.panes[state.focusedPane];
  const onTerminal = state.page === 'terminal';
  const defaultShell = state.settings.defaultShell;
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
        !event.ctrlKey ||
        !event.shiftKey ||
        document.querySelector('[aria-modal="true"]')
      )
        return;
      if (event.code === 'KeyT') {
        event.preventDefault();
        void workspace.createSession(defaultShell);
      }
      if (event.code === 'KeyP') {
        event.preventDefault();
        setPaletteOpen(true);
      }
      if (event.code === 'KeyB') {
        event.preventDefault();
        workspace.toggleRail();
      }
      if (event.code === 'KeyF') {
        event.preventDefault();
        workspace.openSearch();
      }
      if (event.code === 'KeyW' && activeId) {
        event.preventDefault();
        void workspace.closeSession(activeId);
      }
      if (activeId && (event.code === 'PageUp' || event.code === 'PageDown')) {
        event.preventDefault();
        workspace.moveSession(activeId, event.code === 'PageUp' ? -1 : 1);
      }
    };
    document.addEventListener('keydown', key);
    return () => document.removeEventListener('keydown', key);
  }, [activeId, defaultShell]);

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
    { page: 'projects', label: t('rail.projects'), icon: FolderKanban },
  ];
  return (
    <div className={`application ${collapsed ? 'rail-collapsed' : ''}`}>
      {paletteOpen ? <CommandPalette onClose={closePalette} /> : null}
      <header className="titlebar" onDoubleClick={titlebarDoubleClick}>
        <div className="brand" data-tauri-drag-region>
          <BrandMark size={26} />
          <span className="brand-name" data-tauri-drag-region>
            OLUZA <b>Shell</b>
          </span>
        </div>
        <div
          className="top-tabs"
          role="tablist"
          aria-label={t('app.sessionTabs')}
        >
          {sessions.map((session) => (
            <SessionTab
              key={session.id}
              session={session}
              selected={session.id === activeId && onTerminal}
              inView={
                onTerminal &&
                state.panes.slice(0, state.layout).includes(session.id)
              }
            />
          ))}
        </div>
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
        <div className="titlebar-drag" data-tauri-drag-region />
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

      <div className="application-body">
        <nav ref={railRef} className="rail" aria-label={t('rail.label')}>
          <div className="rail-group">
            <button
              title={collapsed ? t('rail.expand') : t('rail.collapse')}
              aria-label={collapsed ? t('rail.expand') : t('rail.collapse')}
              aria-expanded={!collapsed}
              className="rail-toggle"
              onClick={() => workspace.toggleRail()}
            >
              <ChevronsLeft size={18} strokeWidth={1.75} />
            </button>
            {navItems.map((item) => (
              <button
                key={item.page}
                title={item.label}
                aria-label={item.label}
                aria-current={state.page === item.page ? 'page' : undefined}
                className={`rail-item ${state.page === item.page ? 'active' : ''}`}
                onClick={() => {
                  workspace.navigate(item.page);
                  setMenuOpen(false);
                }}
              >
                <item.icon size={20} strokeWidth={1.75} />
                <span aria-hidden="true">{item.label}</span>
                {item.page === 'sessions' && sessions.length ? (
                  <em className="rail-count">{sessions.length}</em>
                ) : null}
                {item.page === 'projects' &&
                state.sessions.some(
                  (s) => s.projectId && s.status === 'running',
                ) ? (
                  <em className="rail-live" />
                ) : null}
              </button>
            ))}
          </div>
          <div className="rail-group">
            <button
              title={t('rail.aboutLabel')}
              aria-label={t('rail.aboutLabel')}
              aria-current={state.page === 'about' ? 'page' : undefined}
              className={`rail-item ${state.page === 'about' ? 'active' : ''}`}
              onClick={() => workspace.navigate('about')}
            >
              <CircleQuestionMark size={20} strokeWidth={1.75} />
              <span aria-hidden="true">{t('rail.about')}</span>
            </button>
            <button
              title={t('rail.settingsLabel')}
              aria-label={t('rail.settingsLabel')}
              aria-current={state.page === 'settings' ? 'page' : undefined}
              className={`rail-item ${state.page === 'settings' ? 'active' : ''}`}
              onClick={() => workspace.navigate('settings')}
            >
              <Settings size={20} strokeWidth={1.75} />
              <span aria-hidden="true">{t('rail.settings')}</span>
            </button>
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
                <div
                  className={`terminal-stage layout-${state.layout}`}
                  style={stageTracks(state.layout, state.colSplit, state.rowSplit)}
                >
                  {sessions.map((session) => {
                    const pane = state.panes.indexOf(session.id);
                    const shown = pane >= 0 && pane < state.layout;
                    return (
                      <div
                        key={session.id}
                        className={`terminal-slot ${!shown ? 'slot-hidden' : ''}`}
                        style={shown ? paneArea(state.layout, pane) : undefined}
                      >
                        <TerminalView
                          session={session}
                          sessions={sessions}
                          pane={pane}
                          closable={state.layout > 1}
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
                            aria-label={t('emptyPanel.assign', { panel: pane + 1 })}
                            defaultValue=""
                            onChange={(e) => {
                              if (e.target.value)
                                workspace.selectSession(e.target.value, pane);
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
                              <Kbd>Ctrl Shift T</Kbd>
                              {t('emptyPanel.newSession')}
                            </span>
                            <span>
                              <Kbd>Ctrl Shift W</Kbd>
                              {t('emptyPanel.closeSession')}
                            </span>
                            <span>
                              <Kbd>Ctrl Shift C</Kbd>
                              <Kbd>V</Kbd>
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
          <span className="status-item" title={t('status.systemCpu')}>
            {t('status.cpu')}
            <StripeMeter
              value={measured ? state.resources.cpu : 0}
              label={t('status.systemCpu')}
            />
            <b>{measured ? `${state.resources.cpu.toFixed(0)}%` : '—'}</b>
          </span>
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
          <IconButton
            label={t('app.dismiss')}
            onClick={workspace.dismissToast}
          >
            <X size={14} />
          </IconButton>
        </div>
      ) : null}
      {quitOpen ? (
        <Modal
          title={t('quit.title')}
          subtitle={t('quit.subtitle', { count: running })}
          onClose={() => setQuitOpen(false)}
        >
          <div className="confirm-body">
            <p>
              {t('quit.body')}
            </p>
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
