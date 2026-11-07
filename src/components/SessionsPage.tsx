import { ArrowUpRight, Plus, X } from 'lucide-react';
import { desktop } from '../api';
import { containmentLabel, shellLabel } from '../types';
import { workspace, useWorkspace } from '../workspace';
import { Badge, BrandMark, IconButton, ShellIcon } from './ui';

function since(startedAt: number) {
  if (!startedAt) return '—';
  const ms = startedAt < 1e12 ? startedAt * 1000 : startedAt;
  const minutes = Math.max(0, Math.round((Date.now() - ms) / 60000));
  if (minutes < 1) return 'Just now';
  if (minutes < 60) return `${minutes} min`;
  const hours = Math.floor(minutes / 60);
  return `${hours} h ${minutes % 60} min`;
}

export default function SessionsPage({ onNew }: { onNew: () => void }) {
  const state = useWorkspace();
  const sessions = state.sessions.filter((s) => !s.projectId);
  const running = sessions.filter((s) => s.status === 'running').length;
  const pageNumber = (id: string) =>
    state.pages.findIndex((p) => p.id === state.pageOf[id]) + 1;
  /** The panel showing a session on its own page, or -1. */
  const panelOf = (id: string) => {
    const page = state.pages.find((p) => p.id === state.pageOf[id]);
    return page ? page.panes.slice(0, page.layout).indexOf(id) : -1;
  };
  return (
    <div className="page-scroll">
      <div className="page-container">
        <header className="page-head">
          <div className="page-title">
            <span className="display-count" aria-hidden="true">
              {sessions.length.toString().padStart(2, '0')}
            </span>
            <div>
              <h1>Sessions</h1>
              <p>
                {running} running, {sessions.length - running} exited. Every
                shell stays alive while you move around the app.
              </p>
            </div>
          </div>
          <button className="button button-primary" onClick={onNew}>
            <Plus size={16} />
            New session
          </button>
        </header>
        {sessions.length ? (
          <div className="table-card">
            <table className="session-table">
              <thead>
                <tr>
                  <th>Session</th>
                  <th>Page</th>
                  <th>Shell</th>
                  <th>Run as</th>
                  <th>Uptime</th>
                  <th>Status</th>
                  <th aria-label="Actions" />
                </tr>
              </thead>
              <tbody>
                {sessions.map((session) => {
                  const pane = panelOf(session.id);
                  const page = pageNumber(session.id);
                  return (
                    <tr key={session.id}>
                      <td>
                        <div className="session-cell">
                          <ShellIcon shell={session.shell} />
                          <div>
                            <strong>{session.name}</strong>
                            <span title={session.cwd ?? session.directory}>
                              {session.cwd ?? session.directory}
                            </span>
                          </div>
                        </div>
                      </td>
                      <td className="cell-mono">{page > 0 ? page : '—'}</td>
                      <td>
                        <span className="cell-main">
                          {shellLabel(session.shell)}
                        </span>
                        <span className="cell-sub">
                          {session.pid ? `PID ${session.pid}` : 'No process'}
                          {session.pid && session.containment !== 'job'
                            ? ` · ${containmentLabel(session.containment)}`
                            : ''}
                        </span>
                      </td>
                      <td>
                        <Badge
                          tone={
                            session.permission === 'user'
                              ? 'neutral'
                              : 'warning'
                          }
                        >
                          {session.permission === 'user'
                            ? 'User'
                            : session.permission === 'administrator'
                              ? 'Administrator'
                              : 'Inherited admin'}
                        </Badge>
                      </td>
                      <td className="cell-mono">
                        {session.status === 'running'
                          ? since(session.startedAt)
                          : '—'}
                      </td>
                      <td>
                        <Badge
                          tone={
                            session.status === 'running' ? 'success' : 'neutral'
                          }
                        >
                          <i />
                          {session.status === 'running'
                            ? pane >= 0
                              ? `Running in panel ${pane + 1}`
                              : 'Running'
                            : `Exited (${session.exitCode ?? '—'})`}
                        </Badge>
                      </td>
                      <td>
                        <div className="row-actions">
                          <button
                            className="button button-quiet"
                            onClick={() => workspace.selectSession(session.id)}
                          >
                            Open
                            <ArrowUpRight size={14} />
                          </button>
                          <IconButton
                            label={`Close ${session.name}`}
                            onClick={() =>
                              void workspace.closeSession(session.id)
                            }
                          >
                            <X size={15} />
                          </IconButton>
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        ) : (
          <div className="empty-state">
            <BrandMark size={72} striped tile={false} />
            <h2>No shells open</h2>
            <p>
              Start a PowerShell or Command Prompt session. It keeps running
              while you work in other pages.
            </p>
            <button
              disabled={!desktop}
              className="button button-primary"
              onClick={onNew}
            >
              <Plus size={16} />
              Create your first session
            </button>
          </div>
        )}
        <p className="page-note">
          Closing a session ends its process. Sessions aren’t restored after
          the app exits.
        </p>
      </div>
    </div>
  );
}
