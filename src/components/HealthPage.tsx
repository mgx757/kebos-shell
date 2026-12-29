import { useEffect, useMemo, useState, type PointerEvent } from 'react';
import { save } from '@tauri-apps/plugin-dialog';
import { AlertTriangle, Archive, Download, Eraser, Gauge } from 'lucide-react';
import { api, desktop, errorMessage, onHealth } from '../api';
import {
  formatMemory,
  type FreedMemory,
  type HealthDay,
  type HealthPoint,
  type HealthReport,
} from '../types';
import { workspace } from '../workspace';
import { formatDateTime, t } from '../i18n';
import PortsSection from './PortsSection';
import SystemStrip from './SystemStrip';

const RANGES = { hour: 3600, day: 86_400, week: 604_800 } as const;
type Range = keyof typeof RANGES;
/** Five-minute points; a longer silence (the app was closed) breaks the line. */
const GAP = 600;
const SERIES = [
  { key: 'app', label: 'health.app', className: 'health-app' },
  {
    key: 'interface',
    label: 'health.interface',
    className: 'health-interface',
  },
  { key: 'tabs', label: 'health.tabs', className: 'health-tabs' },
] as const;

const W = 640;
const H = 180;

function at(seconds: number) {
  return formatDateTime(new Date(seconds * 1000));
}

function MemoryChart({
  points,
  range,
}: {
  points: HealthPoint[];
  range: Range;
}) {
  const [hover, setHover] = useState<number | null>(null);
  const end = Date.now() / 1000;
  const start = end - RANGES[range];
  const shown = points.filter((p) => p.at + 300 >= start);
  if (!shown.length)
    return <p className="health-empty">{t('health.chartEmpty')}</p>;
  const max =
    Math.max(1, ...shown.flatMap((p) => [p.app, p.interface, p.tabs])) * 1.1;
  const x = (seconds: number) =>
    Math.min(W, Math.max(0, ((seconds - start) / (end - start)) * W));
  const y = (bytes: number) => H - (bytes / max) * H;
  const path = (key: (typeof SERIES)[number]['key']) =>
    shown
      .map((p, i) => {
        const jump = i === 0 || p.at - shown[i - 1].at > GAP ? 'M' : 'L';
        return `${jump}${x(p.at).toFixed(1)},${y(p[key]).toFixed(1)}`;
      })
      .join(' ');
  const onMove = (event: PointerEvent<SVGSVGElement>) => {
    const box = event.currentTarget.getBoundingClientRect();
    const time =
      start + ((event.clientX - box.left) / box.width) * (end - start);
    let nearest = 0;
    shown.forEach((p, i) => {
      if (Math.abs(p.at - time) < Math.abs(shown[nearest].at - time))
        nearest = i;
    });
    setHover(nearest);
  };
  const point = hover === null ? null : shown[hover];
  return (
    <div className="health-chart" dir="ltr">
      <div className="health-readout" aria-live="polite">
        {point ? (
          <>
            <span>{at(point.at)}</span>
            {SERIES.map((s) => (
              <span key={s.key} className={s.className}>
                <i />
                {t(s.label)} {formatMemory(point[s.key])}
              </span>
            ))}
          </>
        ) : (
          SERIES.map((s) => (
            <span key={s.key} className={s.className}>
              <i />
              {t(s.label)}
            </span>
          ))
        )}
      </div>
      <div className="health-plot">
        <span className="health-axis-top">{formatMemory(max)}</span>
        <svg
          viewBox={`0 0 ${W} ${H}`}
          preserveAspectRatio="none"
          role="img"
          aria-label={t('health.chartLabel')}
          onPointerMove={onMove}
          onPointerLeave={() => setHover(null)}
        >
          {[0.25, 0.5, 0.75].map((f) => (
            <line
              key={f}
              className="health-grid"
              x1={0}
              x2={W}
              y1={H * f}
              y2={H * f}
            />
          ))}
          {SERIES.map((s) => (
            <path
              key={s.key}
              className={`health-line ${s.className}`}
              d={path(s.key)}
            />
          ))}
          {point ? (
            <line
              className="health-guide"
              x1={x(point.at)}
              x2={x(point.at)}
              y1={0}
              y2={H}
            />
          ) : null}
        </svg>
      </div>
      <div className="health-axis-x">
        <span>{at(start)}</span>
        <span>{at(end)}</span>
      </div>
    </div>
  );
}

/** Seconds as `5 h 12 min`. */
function formatUptime(seconds: number) {
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  return hours
    ? t('health.hoursMinutes', { hours, minutes })
    : t('health.minutes', { minutes });
}

/** One row per day from `health/reports`, newest first. */
function DailyReports() {
  const [days, setDays] = useState<HealthDay[] | null>(null);

  useEffect(() => {
    if (!desktop) return;
    const load = () =>
      void api.getHealthReports().then(setDays, () => undefined);
    load();
    return onHealth(load);
  }, []);

  async function exportAll() {
    try {
      const path = await save({
        title: t('health.exportReports'),
        defaultPath: `oluza-shell-reports-${new Date().toISOString().slice(0, 10)}.zip`,
        filters: [{ name: t('health.zipFilter'), extensions: ['zip'] }],
      });
      if (!path) return;
      await api.exportHealthReports(path);
      workspace.notify(t('health.reportsExported'));
    } catch (error) {
      workspace.notify(errorMessage(error), true);
    }
  }

  return (
    <section className="settings-block">
      <div className="health-chart-head">
        <h2 className="block-title">{t('health.reports')}</h2>
        <button
          type="button"
          className="button button-secondary"
          disabled={!desktop || !days?.length}
          onClick={() => void exportAll()}
        >
          <Archive size={16} />
          {t('health.exportReports')}
        </button>
      </div>
      <p className="health-note">{t('health.reportsIntro')}</p>
      {days?.length ? (
        <div className="table-card">
          <table className="session-table health-reports">
            <thead>
              <tr>
                <th>{t('health.reportDay')}</th>
                <th>{t('health.uptime')}</th>
                <th>{t('health.starts')}</th>
                <th>{t('health.appPeak')}</th>
                <th>{t('health.interfacePeak')}</th>
                <th>{t('health.sessions')}</th>
                <th>{t('health.problems')}</th>
              </tr>
            </thead>
            <tbody>
              {days.map((day) => (
                <tr key={day.date}>
                  <td dir="ltr">{day.date}</td>
                  <td>{formatUptime(day.uptimeSecs)}</td>
                  <td>{day.starts}</td>
                  <td dir="ltr">{formatMemory(day.appPeak)}</td>
                  <td dir="ltr">{formatMemory(day.interfacePeak)}</td>
                  <td>
                    {t('health.sessionCounts', {
                      peak: day.peakSessions,
                      opened: day.sessionsOpened,
                    })}
                  </td>
                  <td>
                    {day.flagged ? (
                      <span className="health-flag">
                        <AlertTriangle
                          size={14}
                          role="img"
                          aria-label={t('health.flagged')}
                        />
                        {t('health.problemCounts', {
                          panics: day.panics,
                          stalls: day.stalls,
                          leaks: day.leakWarnings,
                        })}
                      </span>
                    ) : (
                      t('health.noProblems')
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : (
        <p className="health-empty">{t('health.noReports')}</p>
      )}
    </section>
  );
}

export default function HealthPage() {
  const [report, setReport] = useState<HealthReport | null>(null);
  const [range, setRange] = useState<Range>('day');
  const [busy, setBusy] = useState(false);
  const [freed, setFreed] = useState<FreedMemory | null>(null);

  useEffect(() => {
    if (!desktop) return;
    const load = () => void api.getHealth().then(setReport, () => undefined);
    load();
    return onHealth(load);
  }, []);

  const now = report?.now ?? null;
  const tabs = useMemo(() => now?.tabs ?? [], [now]);

  async function freeMemory() {
    setBusy(true);
    setFreed(null);
    try {
      setFreed(await api.freeMemory());
      setReport(await api.getHealth());
    } catch (error) {
      workspace.notify(errorMessage(error), true);
    } finally {
      setBusy(false);
    }
  }

  async function exportCsv() {
    try {
      const path = await save({
        title: t('health.export'),
        defaultPath: `oluza-shell-memory-${new Date().toISOString().slice(0, 10)}.csv`,
        filters: [{ name: t('health.csvFilter'), extensions: ['csv'] }],
      });
      if (!path) return;
      await api.exportHealthCsv(path);
      workspace.notify(t('health.exported'));
    } catch (error) {
      workspace.notify(errorMessage(error), true);
    }
  }

  async function clearHistory() {
    try {
      setReport(await api.clearHealthHistory());
      workspace.notify(t('health.cleared'));
    } catch (error) {
      workspace.notify(errorMessage(error), true);
    }
  }

  const leak = report?.leak;
  const rate = (bytes: number | null | undefined) => formatMemory(bytes ?? 0);

  return (
    <div className="page-scroll">
      <div className="page-container settings-container">
        <header className="page-head">
          <div className="page-title">
            <div>
              <h1>{t('health.title')}</h1>
              <p>{t('health.intro')}</p>
            </div>
          </div>
        </header>

        <SystemStrip />

        {leak?.growing ? (
          <div className="health-leak" role="status">
            <strong>{t('health.leak')}</strong>
            <span>
              {t('health.leakRate', {
                app: rate(leak.appPerHour),
                interface: rate(leak.interfacePerHour),
              })}
            </span>
          </div>
        ) : null}

        <section className="settings-block">
          <h2 className="block-title">{t('health.ownMemory')}</h2>
          {now ? (
            <>
              <div className="health-figures">
                <div className="health-figure health-app">
                  <span>{t('health.app')}</span>
                  <strong>{formatMemory(now.app)}</strong>
                </div>
                <div className="health-figure health-interface">
                  <span>{t('health.interface')}</span>
                  <strong>{formatMemory(now.interface.total)}</strong>
                  <small>
                    {t('health.roles', {
                      browser: formatMemory(now.interface.browser),
                      renderer: formatMemory(now.interface.renderer),
                      gpu: formatMemory(now.interface.gpu),
                      utility: formatMemory(now.interface.utility),
                    })}
                  </small>
                </div>
                <div className="health-figure health-tabs">
                  <span>{t('health.tabs')}</span>
                  <strong>{formatMemory(now.tabsTotal)}</strong>
                </div>
              </div>
              <dl className="health-counts">
                <div>
                  <dt>{t('health.handles')}</dt>
                  <dd>{now.handles.toLocaleString('en')}</dd>
                </div>
                <div>
                  <dt>{t('health.threads')}</dt>
                  <dd>{now.threads.toLocaleString('en')}</dd>
                </div>
              </dl>
            </>
          ) : (
            <p className="health-empty">{t('health.waiting')}</p>
          )}
          <div className="health-actions">
            <button
              type="button"
              className="button button-secondary"
              disabled={!desktop || busy}
              title={t('health.freeNote')}
              onClick={() => void freeMemory()}
            >
              <Gauge size={16} />
              {busy ? t('health.freeing') : t('health.free')}
            </button>
            <button
              type="button"
              className="button button-secondary"
              disabled={!desktop}
              onClick={() => void exportCsv()}
            >
              <Download size={16} />
              {t('health.export')}
            </button>
            <button
              type="button"
              className="button button-secondary"
              disabled={!desktop}
              onClick={() => void clearHistory()}
            >
              <Eraser size={16} />
              {t('health.clear')}
            </button>
          </div>
          {freed ? (
            <ul className="health-freed" role="status">
              <li>
                {t('health.freed', {
                  label: t('health.app'),
                  before: formatMemory(freed.before.app),
                  after: formatMemory(freed.after.app),
                })}
              </li>
              <li>
                {t('health.freed', {
                  label: t('health.interface'),
                  before: formatMemory(freed.before.interface.total),
                  after: formatMemory(freed.after.interface.total),
                })}
              </li>
            </ul>
          ) : null}
        </section>

        <section className="settings-block">
          <div className="health-chart-head">
            <h2 className="block-title">{t('health.chart')}</h2>
            <div
              className="segmented compact"
              role="group"
              aria-label={t('health.rangeLabel')}
            >
              {(Object.keys(RANGES) as Range[]).map((key) => (
                <button
                  key={key}
                  type="button"
                  className={range === key ? 'selected' : ''}
                  aria-pressed={range === key}
                  onClick={() => setRange(key)}
                >
                  {t(`health.${key}`)}
                </button>
              ))}
            </div>
          </div>
          <MemoryChart points={report?.history ?? []} range={range} />
        </section>

        <section className="settings-block">
          <h2 className="block-title">{t('health.perTab')}</h2>
          {tabs.length ? (
            <div className="table-card">
              <table className="session-table health-table">
                <thead>
                  <tr>
                    <th>{t('health.tab')}</th>
                    <th>{t('health.memory')}</th>
                    <th>{t('health.processes')}</th>
                    <th>{t('health.topProcess')}</th>
                  </tr>
                </thead>
                <tbody>
                  {tabs.map((tab) => (
                    <tr
                      key={tab.id}
                      onClick={() => workspace.selectSession(tab.id)}
                    >
                      <td>
                        <button
                          type="button"
                          className="health-tab-link"
                          aria-label={t('health.switchTo', { name: tab.name })}
                          onClick={(event) => {
                            event.stopPropagation();
                            workspace.selectSession(tab.id);
                          }}
                        >
                          {tab.name}
                        </button>
                      </td>
                      <td dir="ltr">{formatMemory(tab.privateBytes)}</td>
                      <td>{tab.processes}</td>
                      <td dir="ltr">{tab.topProcess ?? '—'}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          ) : (
            <p className="health-empty">{t('health.noTabs')}</p>
          )}
        </section>

        <PortsSection />

        <DailyReports />
      </div>
    </div>
  );
}
