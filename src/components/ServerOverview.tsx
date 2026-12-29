import { useState } from 'react';
import type { KeyboardEvent, PointerEvent, ReactNode } from 'react';
import {
  AlertTriangle,
  Box,
  CheckCircle2,
  Clock,
  Cog,
  Cpu,
  Gauge,
  HardDrive,
  MemoryStick,
  Network,
  RotateCw,
} from 'lucide-react';
import { locale, t } from '../i18n';
import {
  chartPath,
  chartSpan,
  memoryPercent,
  problems,
  roundUp,
  shortUnit,
  uptimeParts,
} from '../serverView';
import type { Measure, Point, Problem } from '../serverView';
import { humanSize } from '../sftpPaths';
import type { ServerOverview as Data, ServerTarget } from '../types';
import { StripeMeter } from './ui';

const W = 320;
const H = 72;

const size = (bytes: number | null | undefined) =>
  bytes === undefined || bytes === null ? '—' : humanSize(bytes);
const speed = (bytes: number | null) =>
  bytes === null ? '—' : `${humanSize(bytes)}/s`;
const percent = (value: number | null) =>
  value === null ? '—' : `${value.toFixed(0)}%`;

/** The last minutes of one or two measures that share a scale. */
function Chart({
  label,
  points,
  series,
  max,
  format,
}: {
  label: string;
  points: Point[];
  series: { key: Measure; name: string }[];
  max: number;
  format: (value: number | null) => string;
}) {
  const [hover, setHover] = useState<number | null>(null);
  const { start, end } = chartSpan(points);
  const onMove = (event: PointerEvent<SVGSVGElement>) => {
    const box = event.currentTarget.getBoundingClientRect();
    const time =
      start + ((event.clientX - box.left) / box.width) * (end - start);
    setHover(
      points.reduce(
        (best, p) =>
          Math.abs(p.at - time) < Math.abs(best - time) ? p.at : best,
        points[0]?.at ?? 0,
      ),
    );
  };
  const onKeyDown = (event: KeyboardEvent) => {
    const from = points.findIndex((p) => p.at === hover);
    const now = from < 0 ? points.length : from;
    const to = {
      ArrowLeft: now - 1,
      ArrowRight: now + 1,
      Home: 0,
      End: points.length - 1,
    }[event.key];
    if (to === undefined) return;
    event.preventDefault();
    const next = points[Math.min(Math.max(to, 0), points.length - 1)];
    if (next) setHover(next.at);
  };
  const point = hover === null ? undefined : points.find((p) => p.at === hover);
  const shown = point ?? points[points.length - 1];
  const x = point ? ((point.at - start) / (end - start)) * W : 0;
  return (
    <div className="server-chart" dir="ltr">
      <svg
        viewBox={`0 0 ${W} ${H}`}
        preserveAspectRatio="none"
        role="slider"
        tabIndex={0}
        aria-label={label}
        aria-valuemin={start}
        aria-valuemax={end}
        aria-valuenow={shown?.at ?? end}
        aria-valuetext={
          shown
            ? [
                new Date(shown.at).toLocaleTimeString(locale()),
                ...series.map((s) => `${s.name} ${format(shown[s.key])}`),
              ].join(', ')
            : undefined
        }
        onKeyDown={onKeyDown}
        onBlur={() => setHover(null)}
        onPointerMove={onMove}
        onPointerLeave={() => setHover(null)}
      >
        <line className="health-grid" x1={0} x2={W} y1={H / 2} y2={H / 2} />
        {series.map((s, i) => (
          <path
            key={s.key}
            className={`server-line server-series-${i + 1}`}
            d={chartPath(points, s.key, max, W, H)}
          />
        ))}
        {point && x >= 0 ? (
          <line className="health-guide" x1={x} x2={x} y1={0} y2={H} />
        ) : null}
      </svg>
      <div className="server-chart-foot">
        {point ? (
          <>
            <span>{new Date(point.at).toLocaleTimeString(locale())}</span>
            <span>
              {series.map((s) => (
                <span key={s.key}>
                  {series.length > 1 ? `${s.name} ` : ''}
                  {format(point[s.key])}
                </span>
              ))}
            </span>
          </>
        ) : (
          <>
            <span>
              {t('server.overview.ago', {
                minutes: Math.round((end - start) / 60_000),
              })}
            </span>
            <span>{t('server.overview.now')}</span>
          </>
        )}
      </div>
    </div>
  );
}

function problemText(problem: Problem) {
  switch (problem.kind) {
    case 'service':
      return t('server.problem.service', { name: shortUnit(problem.name) });
    case 'container':
      return t('server.problem.container', { name: problem.name });
    case 'disk':
      return t('server.problem.disk', {
        name: problem.name,
        percent: problem.percent,
      });
    case 'memory':
      return t('server.problem.memory', { percent: problem.percent });
    default:
      return t(`server.problem.${problem.kind}`);
  }
}

function Tile({
  icon,
  label,
  value,
  note,
  onClick,
}: {
  icon: ReactNode;
  label: string;
  value: ReactNode;
  note?: string;
  onClick?: () => void;
}) {
  const body = (
    <>
      <span className="sys-label">
        {icon}
        {label}
      </span>
      <strong>{value}</strong>
      <small>{note}</small>
    </>
  );
  return onClick ? (
    <button type="button" className="server-tile" onClick={onClick}>
      {body}
    </button>
  ) : (
    <div className="server-tile">{body}</div>
  );
}

/** Problems first, then the last minutes, then the machine. */
export default function ServerOverview({
  data,
  points,
  onOpen,
  onServices,
  onDocker,
}: {
  data: Data;
  points: Point[];
  onOpen: (target: ServerTarget) => void;
  onServices: () => void;
  onDocker: () => void;
}) {
  const found = problems(data);
  const memory = memoryPercent(data);
  const traffic = roundUp(
    Math.max(0, ...points.map((p) => Math.max(p.received ?? 0, p.sent ?? 0))),
  );
  const uptime =
    data.uptimeSeconds === null ? null : uptimeParts(data.uptimeSeconds);
  const down = t('server.overview.received');
  const up = t('server.overview.sent');
  const facts: [string, string][] = [
    [t('server.overview.name'), data.hostName],
    [t('server.overview.os'), data.os],
    [t('server.overview.kernel'), data.kernel],
    [
      t('server.overview.swap'),
      data.swapTotal
        ? `${size(data.swapUsed)} / ${size(data.swapTotal)}`
        : t('server.overview.noSwap'),
    ],
  ];
  return (
    <div className="server-stack">
      {found.length ? (
        <section className="server-problems">
          <h2>
            <AlertTriangle size={16} />
            {t('server.problem.title', { count: found.length })}
          </h2>
          <ul>
            {found.map((problem) => (
              <li key={problemText(problem)}>
                {problem.kind === 'reboot' ? (
                  <RotateCw size={14} />
                ) : problem.kind === 'disk' ? (
                  <HardDrive size={14} />
                ) : problem.kind === 'container' ? (
                  <Box size={14} />
                ) : problem.kind === 'service' ? (
                  <Cog size={14} />
                ) : (
                  <Gauge size={14} />
                )}
                <span>{problemText(problem)}</span>
                {problem.kind === 'service' || problem.kind === 'container' ? (
                  <button
                    type="button"
                    className="button button-secondary small"
                    onClick={() =>
                      onOpen({ kind: problem.kind, name: problem.name })
                    }
                  >
                    {t('server.problem.look')}
                  </button>
                ) : null}
              </li>
            ))}
          </ul>
        </section>
      ) : (
        <p className="server-fine">
          <CheckCircle2 size={16} />
          {t('server.problem.none')}
        </p>
      )}

      <section
        className="server-live"
        aria-label={t('server.overview.lastMinutes')}
      >
        <div className="server-card">
          <span className="sys-label">
            <Cpu size={14} />
            {t('server.overview.cpu')}
          </span>
          <span className="sys-value">
            <bdi dir="ltr">{percent(data.cpu)}</bdi>
          </span>
          <StripeMeter
            value={data.cpu ?? 0}
            segments={36}
            label={t('server.overview.cpu')}
          />
          <Chart
            label={t('server.overview.cpuChart')}
            points={points}
            series={[{ key: 'cpu', name: t('server.overview.cpu') }]}
            max={100}
            format={percent}
          />
        </div>
        <div className="server-card">
          <span className="sys-label">
            <MemoryStick size={14} />
            {t('server.overview.memory')}
          </span>
          <span className="sys-value">
            <bdi dir="ltr">{size(data.memoryUsed)}</bdi>
            <small>
              {t('server.overview.of', { total: size(data.memoryTotal) })}
            </small>
          </span>
          <StripeMeter
            value={memory ?? 0}
            segments={36}
            label={t('server.overview.memory')}
          />
          <Chart
            label={t('server.overview.memoryChart')}
            points={points}
            series={[{ key: 'memory', name: t('server.overview.memory') }]}
            max={100}
            format={percent}
          />
        </div>
        <div className="server-card">
          <span className="sys-label">
            <Network size={14} />
            {t('server.overview.network')}
          </span>
          <span className="server-traffic">
            <span className="server-series-1">
              <i />
              {down} <bdi dir="ltr">{speed(data.received)}</bdi>
            </span>
            <span className="server-series-2">
              <i />
              {up} <bdi dir="ltr">{speed(data.sent)}</bdi>
            </span>
          </span>
          <Chart
            label={t('server.overview.networkChart')}
            points={points}
            series={[
              { key: 'received', name: '↓' },
              { key: 'sent', name: '↑' },
            ]}
            max={traffic}
            format={speed}
          />
        </div>
      </section>

      <section className="server-tiles">
        <Tile
          icon={<Clock size={14} />}
          label={t('server.overview.uptime')}
          value={
            uptime
              ? uptime.days
                ? t('server.overview.daysHours', uptime)
                : t('server.overview.hoursMinutes', uptime)
              : '—'
          }
        />
        <Tile
          icon={<Gauge size={14} />}
          label={t('server.overview.load')}
          value={<bdi dir="ltr">{data.load[0]?.toFixed(2) ?? '—'}</bdi>}
          note={
            data.cores
              ? t('server.overview.coresNote', { count: data.cores })
              : undefined
          }
        />
        <Tile
          icon={<Cog size={14} />}
          label={t('server.tab.services')}
          value={data.runningServices ?? '—'}
          note={
            data.failedServices
              ? data.failedServices.length
                ? t('server.overview.failedCount', {
                    count: data.failedServices.length,
                  })
                : t('server.overview.noneFailed')
              : t('server.unavailable')
          }
          onClick={onServices}
        />
        <Tile
          icon={<Box size={14} />}
          label={t('server.tab.docker')}
          value={data.containers?.running ?? '—'}
          note={
            data.containers
              ? t('server.overview.ofContainers', {
                  count: data.containers.total,
                })
              : t('server.unavailable')
          }
          onClick={onDocker}
        />
      </section>

      <div className="server-columns">
        <section>
          <h2 className="block-title">{t('server.overview.disks')}</h2>
          <ul className="server-disks">
            {data.disks.map((d) => (
              <li key={d.mount}>
                <div>
                  <bdi dir="ltr" title={d.device}>
                    {d.mount}
                  </bdi>
                  <span dir="ltr">
                    {humanSize(d.used)} / {humanSize(d.total)} ·{' '}
                    {Math.ceil(d.percent)}%
                  </span>
                </div>
                <StripeMeter value={d.percent} segments={48} label={d.mount} />
              </li>
            ))}
          </ul>
        </section>
        <section>
          <h2 className="block-title">{t('server.overview.machine')}</h2>
          <dl className="server-facts">
            {facts
              .filter(([, value]) => value)
              .map(([label, value]) => (
                <div key={label}>
                  <dt>{label}</dt>
                  <dd>
                    <bdi>{value}</bdi>
                  </dd>
                </div>
              ))}
          </dl>
        </section>
      </div>
      {data.logins.length ? (
        <section>
          <h2 className="block-title">{t('server.overview.logins')}</h2>
          <pre className="server-logins" dir="ltr">
            {data.logins.join('\n')}
          </pre>
        </section>
      ) : null}
    </div>
  );
}
