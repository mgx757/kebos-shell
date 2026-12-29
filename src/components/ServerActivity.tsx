import { t } from '../i18n';
import type { ServerActivity as Data } from '../types';
import { PartView } from './serverParts';
import { Badge } from './ui';

/** The listening ports and the busiest processes. */
export default function ServerActivity({ data }: { data: Data }) {
  return (
    <div className="server-stack">
      <section>
        <h2 className="block-title">{t('server.activity.ports')}</h2>
        <PartView part={data.ports} empty={t('server.activity.noPorts')}>
          {(ports) => (
            <div className="table-card">
              <table className="session-table server-table">
                <thead>
                  <tr>
                    <th>{t('server.activity.port')}</th>
                    <th>{t('server.activity.program')}</th>
                    <th>{t('server.activity.reach')}</th>
                    <th>{t('server.activity.address')}</th>
                  </tr>
                </thead>
                <tbody>
                  {ports.map((p) => (
                    <tr key={p.port}>
                      <td className="cell-mono">{p.port}</td>
                      <td>
                        <bdi>{p.process ?? '—'}</bdi>
                      </td>
                      <td>
                        <Badge tone={p.open ? 'accent' : 'neutral'}>
                          {p.open
                            ? t('server.activity.open')
                            : t('server.activity.local')}
                        </Badge>
                      </td>
                      <td>
                        <span className="cell-sub">
                          <bdi dir="ltr">{p.addresses.join('  ')}</bdi>
                        </span>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </PartView>
        <p className="server-note">{t('server.activity.openNote')}</p>
      </section>
      <section>
        <h2 className="block-title">{t('server.activity.processes')}</h2>
        <PartView part={data.processes} empty="">
          {(processes) => (
            <div className="table-card">
              <table className="session-table server-table">
                <thead>
                  <tr>
                    <th>{t('server.activity.program')}</th>
                    <th>{t('server.activity.user')}</th>
                    <th>{t('server.activity.cpu')}</th>
                    <th>{t('server.activity.memory')}</th>
                    <th>{t('server.activity.age')}</th>
                    <th>PID</th>
                  </tr>
                </thead>
                <tbody>
                  {processes.map((p) => (
                    <tr key={p.pid}>
                      <td>
                        <bdi>{p.command}</bdi>
                      </td>
                      <td>
                        <bdi>{p.user}</bdi>
                      </td>
                      <td className="cell-mono">{p.cpu.toFixed(1)}%</td>
                      <td className="cell-mono">{p.memory.toFixed(1)}%</td>
                      <td className="cell-mono">
                        <bdi dir="ltr">{p.elapsed}</bdi>
                      </td>
                      <td className="cell-mono">{p.pid}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </PartView>
      </section>
    </div>
  );
}
