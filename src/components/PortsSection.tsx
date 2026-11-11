import { useCallback, useEffect, useState } from 'react';
import { RefreshCw } from 'lucide-react';
import { api, desktop, errorMessage } from '../api';
import type { PortRow } from '../types';
import { useWorkspace, workspace } from '../workspace';
import { refusalText } from './FreePort';
import { t } from '../i18n';

/** Listening TCP ports on the Health page, each with Stop process. */
export default function PortsSection() {
  const { sessions, projects, stopPort } = useWorkspace();
  const [rows, setRows] = useState<PortRow[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    setBusy(true);
    try {
      setRows(await api.listPorts());
      setProblem(null);
    } catch (error) {
      setProblem(`${t('ports.loadFailed')} ${errorMessage(error)}`);
    } finally {
      setBusy(false);
    }
  }, []);
  // Read on opening, and again once a stop dialog closes: that is when the
  // list has most likely changed.
  const stopping = stopPort !== null;
  useEffect(() => {
    if (desktop && !stopping) void load();
  }, [load, stopping]);

  const owner = (row: PortRow) => {
    const session = sessions.find((s) => s.id === row.sessionId);
    const project = projects.find((p) => p.id === row.projectId);
    if (project) return t('ports.ownerProject', { name: project.name });
    if (session) return t('ports.ownerTab', { name: session.name });
    return t('ports.noOwner');
  };

  return (
    <section className="settings-block">
      <div className="block-head">
        <h2 className="block-title">{t('ports.title')}</h2>
        <button
          type="button"
          className="button button-secondary"
          disabled={busy}
          onClick={() => void load()}
        >
          <RefreshCw size={14} aria-hidden="true" /> {t('ports.refresh')}
        </button>
      </div>
      <p className="health-empty">{t('ports.intro')}</p>
      {problem ? (
        <div className="inline-error" role="alert">
          {problem}
        </div>
      ) : null}
      {rows && rows.length === 0 && !problem ? (
        <p className="health-empty">{t('ports.empty')}</p>
      ) : null}
      {rows && rows.length ? (
        <div className="table-card">
          <table className="session-table ports-table">
            <thead>
              <tr>
                <th>{t('ports.port')}</th>
                <th>{t('ports.process')}</th>
                <th>{t('ports.pid')}</th>
                <th>{t('ports.owner')}</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {rows.map((row) => (
                <tr
                  key={`${row.port}-${row.pid}`}
                  className={row.refusal ? 'ports-refused' : undefined}
                >
                  <td className="num" dir="ltr">
                    {row.port}
                  </td>
                  <td dir="ltr">{row.process ?? t('ports.unknownProcess')}</td>
                  <td className="num" dir="ltr">
                    {row.pid}
                  </td>
                  <td>{owner(row)}</td>
                  <td>
                    <button
                      type="button"
                      className="button button-secondary"
                      title={row.refusal ? refusalText(row.refusal) : undefined}
                      aria-label={t('ports.stopFor', {
                        process: row.process ?? t('ports.unknownProcess'),
                        pid: row.pid,
                        port: row.port,
                      })}
                      onClick={() =>
                        void workspace.askStopPort(row.pid, row.port)
                      }
                    >
                      {t('ports.stop')}
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : null}
    </section>
  );
}
