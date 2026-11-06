import { useCallback, useEffect, useState } from 'react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import {
  AlertCircle,
  CheckCircle2,
  ChevronDown,
  Columns2,
  FolderKanban,
  Grid2X2,
  LoaderCircle,
  Minus,
  PanelTop,
  Plus,
  Rows3,
  Settings,
  Shield,
  ShieldCheck,
  Square,
  SquareTerminal,
  X,
} from 'lucide-react';
import { desktop, errorMessage } from './api';
import type { Layout, Page } from './types';
import { workspace, useWorkspace } from './workspace';
import NewSessionMenu from './components/NewSessionMenu';
import ProjectsPage from './components/ProjectsPage';
import SessionsPage from './components/SessionsPage';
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

const paneArea = (layout: Layout, pane: number) => ({
  gridColumn: layout === 1 ? 1 : (pane % 2) + 1,
  gridRow: layout === 4 ? Math.floor(pane / 2) + 1 : 1,
});

export default function App() {
  const state = useWorkspace();
  const [menuOpen, setMenuOpen] = useState(false);
  const [quitOpen, setQuitOpen] = useState(false);
  const closeMenu = useCallback(() => setMenuOpen(false), []);
  const toggleMenu = () => setMenuOpen((open) => !open);
  const sessions = state.sessions.filter((s) => !s.projectId);
  const running = state.sessions.filter((s) => s.status === 'running').length;
  const runningShells = sessions.filter((s) => s.status === 'running').length;
  const activeId = state.panes[state.focusedPane];
  const activeSession = sessions.find((s) => s.id === activeId);
  const onTerminal = state.page === 'terminal';
  const defaultShell = state.settings.defaultShell;
  const measured = state.resources.sampledAt > 0;
  const memoryPercent = state.resources.totalMemory
    ? (state.resources.usedMemory / state.resources.totalMemory) * 100
    : 0;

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
      if (event.code === 'KeyW' && activeId) {
        event.preventDefault();
        void workspace.closeSession(activeId);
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
    short: string;
    icon: typeof SquareTerminal;
  }[] = [
    { page: 'terminal', label: 'Terminal', short: 'Terminal', icon: SquareTerminal },
    { page: 'sessions', label: 'Sessions', short: 'Sessions', icon: Rows3 },
    { page: 'projects', label: 'Projects', short: 'Projects', icon: FolderKanban },
  ];
  const layoutChoices: { value: Layout; label: string; icon: typeof PanelTop }[] =
    [
      { value: 1, label: 'Show one panel', icon: PanelTop },
      { value: 2, label: 'Show two panels', icon: Columns2 },
      { value: 4, label: 'Show four panels', icon: Grid2X2 },
    ];

  return (
    <div className="application">
      <header className="titlebar">
        <div className="brand" data-tauri-drag-region>
          <BrandMark size={26} />
          <span className="brand-name" data-tauri-drag-region>
            OLUZA <b>Shell</b>
          </span>
        </div>
        <div className="top-tabs" role="tablist" aria-label="Terminal sessions">
          {sessions.map((session) => {
            const selected = session.id === activeId && onTerminal;
            const inView = state.panes
              .slice(0, state.layout)
              .includes(session.id);
            return (
              <div
                role="tab"
                tabIndex={0}
                aria-selected={selected}
                key={session.id}
                className={`top-tab ${selected ? 'active' : ''} ${inView && !selected && onTerminal ? 'in-view' : ''} ${session.permission !== 'user' ? 'elevated' : ''}`}
                onClick={() => workspace.selectSession(session.id)}
                onKeyDown={(event) => {
                  if (
                    event.target === event.currentTarget &&
                    (event.key === 'Enter' || event.key === ' ')
                  ) {
                    event.preventDefault();
                    workspace.selectSession(session.id);
                  }
                }}
              >
                <ShellIcon small cmd={session.shell === 'cmd'} />
                <span className="tab-name">{session.name}</span>
                {session.permission !== 'user' ? (
                  <Shield size={12} className="tab-shield" aria-hidden="true" />
                ) : null}
                <i
                  className={`tab-status ${session.status === 'running' ? 'on' : ''}`}
                  aria-hidden="true"
                />
                <button
                  type="button"
                  aria-label={`Close ${session.name} tab`}
                  title="Close session"
                  onClick={(event) => {
                    event.stopPropagation();
                    void workspace.closeSession(session.id);
                  }}
                >
                  <X size={12} />
                </button>
              </div>
            );
          })}
        </div>
        <div className="session-add">
          <button
            className={`add-tab ${menuOpen ? 'active' : ''}`}
            title="New session and layout"
            aria-label="New session menu"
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
            label="Minimize window"
            disabled={!desktop}
            onClick={() => void windowAction('minimize')}
          >
            <Minus size={15} />
          </IconButton>
          <IconButton
            label="Maximize or restore window"
            disabled={!desktop}
            onClick={() => void windowAction('maximize')}
          >
            <Square size={12} />
          </IconButton>
          <IconButton
            className="window-close"
            label="Close window"
            disabled={!desktop}
            onClick={() => void windowAction('close')}
          >
            <X size={16} />
          </IconButton>
        </div>
      </header>

      <div className="application-body">
        <nav className="rail" aria-label="Main navigation">
          <div className="rail-group">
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
                <span aria-hidden="true">{item.short}</span>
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
              title="Settings & Security"
              aria-label="Settings & Security"
              aria-current={state.page === 'settings' ? 'page' : undefined}
              className={`rail-item ${state.page === 'settings' ? 'active' : ''}`}
              onClick={() => workspace.navigate('settings')}
            >
              <Settings size={20} strokeWidth={1.75} />
              <span aria-hidden="true">Settings</span>
            </button>
          </div>
        </nav>

        <main className="main-workspace">
          {!desktop ? (
            <div className="preview-banner">
              <i />
              <strong>Browser preview</strong>
              <span>
                Terminals and project controls work in the desktop app.
              </span>
              <code>npm run desktop</code>
            </div>
          ) : null}
          {!state.ready ? (
            <div className="loading-state">
              <BrandMark size={56} striped />
              <p>Opening your workspace…</p>
            </div>
          ) : state.fatalError ? (
            <div className="empty-state">
              <AlertCircle size={30} />
              <h1>Your workspace didn’t open</h1>
              <p>{state.fatalError}</p>
              <button
                className="button button-primary"
                onClick={() => location.reload()}
              >
                Try again
              </button>
            </div>
          ) : (
            <>
              <div
                className={`terminal-page ${!onTerminal ? 'page-hidden' : ''}`}
                aria-hidden={!onTerminal}
              >
                <div className="workspace-commandbar">
                  <div className="crumbs">
                    <strong>Terminal</strong>
                    <span>
                      {state.layout === 1
                        ? 'One panel'
                        : state.layout === 2
                          ? 'Two panels side by side'
                          : 'Four panels'}
                      {activeSession && state.layout > 1
                        ? `, typing into ${activeSession.name}`
                        : ''}
                    </span>
                  </div>
                  <div className="commandbar-tools">
                    <div className="segmented compact" role="group" aria-label="Panel layout">
                      {layoutChoices.map((item) => (
                        <button
                          key={item.value}
                          aria-label={item.label}
                          title={item.label}
                          aria-pressed={state.layout === item.value}
                          className={state.layout === item.value ? 'selected' : ''}
                          onClick={() => workspace.setLayout(item.value)}
                        >
                          <item.icon size={15} />
                        </button>
                      ))}
                    </div>
                    <button
                      className="button button-secondary small"
                      data-session-toggle
                      onClick={toggleMenu}
                    >
                      <Plus size={14} />
                      New session
                      <Kbd>Ctrl Shift T</Kbd>
                    </button>
                  </div>
                </div>
                <div className={`terminal-stage layout-${state.layout}`}>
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
                  {Array.from({ length: state.layout }, (_, pane) =>
                    !state.panes[pane] ? (
                      <div
                        className="empty-pane"
                        key={`empty-${pane}`}
                        style={paneArea(state.layout, pane)}
                      >
                        <BrandMark size={state.layout === 4 ? 52 : 84} striped tile={false} />
                        <h2>
                          {state.layout === 1
                            ? 'Start with a command line'
                            : `Panel ${pane + 1} is free`}
                        </h2>
                        <p>
                          {state.layout === 1
                            ? 'Open a shell to begin. It keeps running while you switch pages.'
                            : 'Open an independent shell here, or move an existing one in.'}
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
                            New PowerShell session
                          </button>
                          <button
                            className="button button-secondary"
                            disabled={state.creating || !desktop}
                            onClick={() =>
                              void workspace.createSession('cmd', pane)
                            }
                          >
                            Open Command Prompt
                          </button>
                        </div>
                        {sessions.some((s) => !state.panes.includes(s.id)) ? (
                          <select
                            aria-label={`Assign an existing session to panel ${pane + 1}`}
                            defaultValue=""
                            onChange={(e) => {
                              if (e.target.value)
                                workspace.selectSession(e.target.value, pane);
                            }}
                          >
                            <option value="" disabled>
                              Move an open session here…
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
                          <div className="shortcut-row" aria-label="Keyboard shortcuts">
                            <span>
                              <Kbd>Ctrl Shift T</Kbd>New session
                            </span>
                            <span>
                              <Kbd>Ctrl Shift W</Kbd>Close session
                            </span>
                            <span>
                              <Kbd>Ctrl Shift C</Kbd>
                              <Kbd>V</Kbd>Copy, paste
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
            </>
          )}
        </main>
      </div>

      <footer className="statusbar">
        <div className="status-group">
          <span className="status-item">
            <i className={desktop ? 'status-dot' : 'status-dot offline'} />
            {desktop ? 'Local workspace' : 'Browser preview'}
          </span>
          <span className="status-item">
            {runningShells} {runningShells === 1 ? 'shell' : 'shells'} running
          </span>
        </div>
        <div className="status-group">
          <span className="status-item" title="System CPU">
            CPU
            <StripeMeter value={measured ? state.resources.cpu : 0} label="System CPU" />
            <b>{measured ? `${state.resources.cpu.toFixed(0)}%` : '—'}</b>
          </span>
          <span className="status-item" title="System memory">
            RAM
            <StripeMeter value={measured ? memoryPercent : 0} label="System memory" />
            <b>{measured ? formatMemory(state.resources.usedMemory) : '—'}</b>
          </span>
          <span className={`status-item ${state.info?.elevated ? 'warn' : ''}`}>
            <ShieldCheck size={12} />
            {state.info?.elevated ? 'Inherited administrator' : 'Standard permissions'}
          </span>
          <span className="status-item muted">v{state.info?.version ?? '0.1.0'}</span>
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
          <IconButton label="Dismiss notification" onClick={workspace.dismissToast}>
            <X size={14} />
          </IconButton>
        </div>
      ) : null}
      {quitOpen ? (
        <Modal
          title="Close your workspace?"
          subtitle={`${running} active ${running === 1 ? 'process' : 'processes'} will be stopped.`}
          onClose={() => setQuitOpen(false)}
        >
          <div className="confirm-body">
            <p>
              Terminal sessions and project processes will end. Your project
              list is kept for next time.
            </p>
          </div>
          <div className="form-footer">
            <button
              className="button button-secondary"
              onClick={() => setQuitOpen(false)}
            >
              Keep working
            </button>
            <button className="button button-danger" onClick={() => void quit()}>
              Close workspace
            </button>
          </div>
        </Modal>
      ) : null}
    </div>
  );
}
