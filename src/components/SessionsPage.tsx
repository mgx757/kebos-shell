import { ArrowUpRight, Pin, Plus, X } from 'lucide-react';
import { desktop } from '../api';
import { containmentLabel, shellLabel } from '../types';
import { workspace, useWorkspace } from '../workspace';
import { Badge, BrandMark, IconButton, ShellIcon } from './ui';
import { t } from '../i18n';

function since(startedAt: number) {
  if (!startedAt) return '—';
  const ms = startedAt < 1e12 ? startedAt * 1000 : startedAt;
  const minutes = Math.max(0, Math.round((Date.now() - ms) / 60000));
  if (minutes < 1) return t('time.justNow');
  if (minutes < 60) return t('time.minutes', { minutes });
  const hours = Math.floor(minutes / 60);
  return t('time.hoursMinutes', { hours, minutes: minutes % 60 });
}

export default function SessionsPage({ onNew }: { onNew: () => void }) {
  const state = useWorkspace();
  const sessions = state.sessions.filter((s) => !s.projectId);
  const running = sessions.filter((s) => s.status === 'running').length;
  const visible = state.panes.slice(0, state.layout);
  return (
    <div className="page-scroll">
      <div className="page-container">
        <header className="page-head">
          <div className="page-title">
            <span className="display-count" aria-hidden="true">
              {sessions.length.toString().padStart(2, '0')}
            </span>
            <div>
              <h1>{t('sessions.title')}</h1>
              <p>
                {t('sessions.summary', {
                  running,
                  exited: sessions.length - running,
                })}
              </p>
            </div>
          </div>
          <button className="button button-primary" onClick={onNew}>
            <Plus size={16} />
            {t('sessions.new')}
          </button>
        </header>
        {sessions.length ? (
          <div className="table-card">
            <table className="session-table">
              <thead>
                <tr>
                  <th>{t('sessions.columns.session')}</th>
                  <th>{t('sessions.columns.shell')}</th>
                  <th>{t('sessions.columns.runAs')}</th>
                  <th>{t('sessions.columns.uptime')}</th>
                  <th>{t('sessions.columns.status')}</th>
                  <th aria-label={t('sessions.columns.actions')} />
                </tr>
              </thead>
              <tbody>
                {sessions.map((session) => {
                  const pane = visible.indexOf(session.id);
                  return (
                    <tr key={session.id}>
                      <td>
                        <div className="session-cell">
                          <ShellIcon shell={session.shell} />
                          <div>
                            <strong>
                              {session.name}
                              {session.pinned ? (
                                <span
                                  className="pinned-mark"
                                  title={
                                    session.hosted
                                      ? t('tab.pinned')
                                      : t('tab.pinWaiting')
                                  }
                                >
                                  <Pin size={11} aria-hidden="true" />
                                  {t('sessions.pinned')}
                                </span>
                              ) : null}
                            </strong>
                            <span
                              dir="ltr"
                              title={session.cwd ?? session.directory}
                            >
                              {session.cwd ?? session.directory}
                            </span>
                          </div>
                        </div>
                      </td>
                      <td>
                        <span className="cell-main">
                          {shellLabel(session.shell)}
                        </span>
                        <span className="cell-sub">
                          {session.pid
                            ? t('sessions.pid', { pid: session.pid })
                            : t('sessions.noProcess')}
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
                            ? t('permission.user')
                            : session.permission === 'administrator'
                              ? t('permission.administrator')
                              : t('permission.inheritedShort')}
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
                              ? t('sessions.runningInPanel', {
                                  panel: pane + 1,
                                })
                              : t('status.running')
                            : t('sessions.exited', {
                                code: session.exitCode ?? '—',
                              })}
                        </Badge>
                      </td>
                      <td>
                        <div className="row-actions">
                          <button
                            className="button button-quiet"
                            onClick={() => workspace.selectSession(session.id)}
                          >
                            {t('sessions.open')}
                            <ArrowUpRight size={14} className="flip-rtl" />
                          </button>
                          <IconButton
                            label={t('sessions.close', { name: session.name })}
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
            <h2>{t('sessions.emptyTitle')}</h2>
            <p>{t('sessions.emptyBody')}</p>
            <button
              disabled={!desktop}
              className="button button-primary"
              onClick={onNew}
            >
              <Plus size={16} />
              {t('sessions.createFirst')}
            </button>
          </div>
        )}
        <p className="page-note">{t('sessions.note')}</p>
      </div>
    </div>
  );
}
