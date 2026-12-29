import { useCallback, useEffect, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import {
  AlertTriangle,
  ArrowLeft,
  Cpu,
  HardDrive,
  KeyRound,
  LoaderCircle,
  Lock,
  MemoryStick,
  Play,
  RefreshCw,
  RotateCw,
  ScrollText,
  Search,
  ShieldCheck,
  Square,
  SquareTerminal,
} from 'lucide-react';
import { api, errorMessage } from '../api';
import { AppError, toAppError } from '../errors';
import { formatDateTime, t } from '../i18n';
import {
  containerHealth,
  filterServices,
  serviceHealth,
  shortUnit,
  uptimeParts,
} from '../serverView';
import type { Health, ServiceFilter } from '../serverView';
import { humanSize } from '../sftpPaths';
import type {
  Host,
  LogPriority,
  ServerActionCommand,
  ServerActivity,
  ServerContainer,
  ServerOverview,
  ServerPart,
  ServerService,
  ServerTarget,
  ServerVerb,
} from '../types';
import { useWorkspace, workspace } from '../workspace';
import { Badge, IconButton, Modal, StripeMeter, Switch } from './ui';

const TABS = ['overview', 'services', 'docker', 'activity', 'logs'] as const;
type Tab = (typeof TABS)[number];
const LOG_LINES = 300;

/** What each tab last read from the server. */
interface Data {
  overview?: ServerOverview;
  services?: ServerPart<ServerService>;
  docker?: ServerPart<ServerContainer>;
  activity?: ServerActivity;
  logs?: ServerPart<string>;
}

interface Pending {
  target: ServerTarget;
  verb: ServerVerb;
  command: ServerActionCommand;
}

const TONES = {
  running: 'success',
  failed: 'danger',
  busy: 'warning',
  stopped: 'neutral',
} as const;

const size = (bytes?: number | null) =>
  bytes === undefined || bytes === null ? '—' : humanSize(bytes);

const targetName = (target: ServerTarget) =>
  target.kind === 'service' ? shortUnit(target.name) : target.name;

function State({ health, detail }: { health: Health; detail?: string }) {
  return (
    <span title={detail}>
      <Badge tone={TONES[health]}>
        <i />
        {t(`server.state.${health}`)}
      </Badge>
    </span>
  );
}

/** A table, a note that it is empty, or why this server doesn't have it. */
function PartView<T>({
  part,
  empty,
  children,
}: {
  part: ServerPart<T>;
  empty: string;
  children: (items: T[]) => ReactNode;
}) {
  if (part.status === 'unavailable')
    return (
      <div className="empty-state compact">
        <h2>{t('server.unavailable')}</h2>
        {part.reason ? (
          <p>
            <bdi dir="ltr">{part.reason}</bdi>
          </p>
        ) : null}
      </div>
    );
  if (!part.items.length) return <p className="server-empty">{empty}</p>;
  return <>{children(part.items)}</>;
}

function Overview({
  data,
  onFailed,
}: {
  data: ServerOverview;
  onFailed: () => void;
}) {
  const memory =
    data.memoryTotal && data.memoryUsed !== null
      ? (data.memoryUsed / data.memoryTotal) * 100
      : null;
  const disk = data.disks.find((d) => d.mount === '/') ?? data.disks[0];
  const uptime =
    data.uptimeSeconds === null ? null : uptimeParts(data.uptimeSeconds);
  const facts: [string, string][] = [
    [t('server.overview.name'), data.hostName],
    [t('server.overview.os'), data.os],
    [t('server.overview.kernel'), data.kernel],
    [t('server.overview.cores'), data.cores?.toString() ?? ''],
    [t('server.overview.load'), data.load.join('  ')],
    [
      t('server.overview.swap'),
      data.swapTotal
        ? `${size(data.swapUsed)} / ${size(data.swapTotal)}`
        : t('server.overview.noSwap'),
    ],
    [
      t('server.overview.network'),
      data.received === null || data.sent === null
        ? ''
        : `↓ ${humanSize(data.received)}/s   ↑ ${humanSize(data.sent)}/s`,
    ],
  ];
  return (
    <>
      {data.failedServices ? (
        <button type="button" className="server-alert" onClick={onFailed}>
          <AlertTriangle size={15} />
          {t('server.overview.failed', { count: data.failedServices })}
        </button>
      ) : null}
      {data.rebootNeeded ? (
        <p className="server-alert">
          <RotateCw size={15} />
          {t('server.overview.reboot')}
        </p>
      ) : null}
      <section className="system-strip server-strip">
        <div className="sys-cell">
          <span className="sys-label">
            <Cpu size={14} />
            {t('server.overview.cpu')}
          </span>
          <span className="sys-value">
            {data.cpu === null ? '—' : data.cpu.toFixed(0)}
            <small>%</small>
          </span>
          <StripeMeter
            value={data.cpu ?? 0}
            segments={36}
            label={t('server.overview.cpu')}
          />
        </div>
        <div className="sys-cell">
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
        </div>
        <div className="sys-cell">
          <span className="sys-label">
            <HardDrive size={14} />
            {t('server.overview.disk')}
          </span>
          <span className="sys-value">
            <bdi dir="ltr">{size(disk?.used)}</bdi>
            <small>
              {t('server.overview.of', { total: size(disk?.total) })}
            </small>
          </span>
          <StripeMeter
            value={disk?.percent ?? 0}
            segments={36}
            label={t('server.overview.disk')}
          />
        </div>
      </section>
      <div className="server-columns">
        <section>
          <h2 className="block-title">{t('server.overview.machine')}</h2>
          <dl className="server-facts">
            {uptime ? (
              <div>
                <dt>{t('server.overview.uptime')}</dt>
                <dd>{t('server.overview.uptimeValue', uptime)}</dd>
              </div>
            ) : null}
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
          {data.logins.length ? (
            <>
              <h2 className="block-title">{t('server.overview.logins')}</h2>
              <pre className="server-logins" dir="ltr">
                {data.logins.join('\n')}
              </pre>
            </>
          ) : null}
        </section>
      </div>
    </>
  );
}

/** Start or stop, restart, and the log of one service or container. */
function RowActions({
  target,
  on,
  control,
  guarded = false,
  busy,
  onAct,
  onLog,
}: {
  target: ServerTarget;
  on: boolean;
  control: boolean;
  guarded?: boolean;
  busy: boolean;
  onAct: (target: ServerTarget, verb: ServerVerb) => void;
  onLog: (target: ServerTarget) => void;
}) {
  const name = targetName(target);
  const button = (verb: ServerVerb, icon: ReactNode) => (
    <IconButton
      label={t(`server.act.${verb}`, { name })}
      disabled={busy}
      onClick={() => onAct(target, verb)}
    >
      {icon}
    </IconButton>
  );
  return (
    <div className="row-actions">
      {guarded ? (
        <span className="server-guarded" title={t('server.guarded')}>
          <Lock size={14} role="img" aria-label={t('server.guarded')} />
        </span>
      ) : control ? (
        <>
          {on ? (
            <>
              {button('restart', <RotateCw size={15} />)}
              {button('stop', <Square size={14} />)}
            </>
          ) : (
            button('start', <Play size={15} />)
          )}
        </>
      ) : null}
      <IconButton
        label={t('server.showLog', { name })}
        onClick={() => onLog(target)}
      >
        <ScrollText size={15} />
      </IconButton>
    </div>
  );
}

function Activity({ data }: { data: ServerActivity }) {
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

/** The newest lines at the bottom, in view. */
function LogLines({ lines }: { lines: string[] }) {
  const ref = useRef<HTMLPreElement>(null);
  useEffect(() => {
    if (ref.current) ref.current.scrollTop = ref.current.scrollHeight;
  }, [lines]);
  return (
    <pre className="server-log" dir="ltr" tabIndex={0} ref={ref}>
      {lines.join('\n')}
    </pre>
  );
}

/**
 * One saved server, read over SSH each time a tab opens or Refresh is
 * pressed. Looks only, until the server's control switch is on; then
 * services and containers can be started, stopped and restarted, each after
 * a confirmation that shows the command.
 */
export default function ServerPage({
  host,
  onBack,
  onKeys,
}: {
  host: Host;
  onBack: () => void;
  onKeys: () => void;
}) {
  const { hostCheck } = useWorkspace();
  const [tab, setTab] = useState<Tab>('overview');
  const [data, setData] = useState<Data>({});
  const [readAt, setReadAt] = useState<Date | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<{ code?: string; text: string } | null>(
    null,
  );
  const [filter, setFilter] = useState<ServiceFilter>('all');
  const [query, setQuery] = useState('');
  const [logTarget, setLogTarget] = useState<ServerTarget | null>(null);
  const [priority, setPriority] = useState<LogPriority>('all');
  const [pending, setPending] = useState<Pending | null>(null);
  const [acting, setActing] = useState(false);
  const [failure, setFailure] = useState<{
    title: string;
    output: string;
    /** To finish in a terminal, where sudo can ask. */
    terminal?: string;
  } | null>(null);
  const control = host.control ?? false;
  /** Only the newest read may show its answer. */
  const turn = useRef(0);

  const load = useCallback(async () => {
    const mine = ++turn.current;
    setLoading(true);
    setError(null);
    try {
      const part: Data =
        tab === 'overview'
          ? { overview: await api.serverOverview(host.id) }
          : tab === 'services'
            ? { services: await api.serverServices(host.id) }
            : tab === 'docker'
              ? { docker: await api.serverContainers(host.id) }
              : tab === 'activity'
                ? { activity: await api.serverActivity(host.id) }
                : {
                    logs: await api.serverLogs(
                      host.id,
                      logTarget,
                      priority,
                      LOG_LINES,
                    ),
                  };
      if (mine !== turn.current) return;
      setData((old) => ({ ...old, ...part }));
      setReadAt(new Date());
    } catch (e) {
      if (mine !== turn.current) return;
      const known = toAppError(e);
      setError({
        code: known instanceof AppError ? known.code : undefined,
        text: errorMessage(e),
      });
    } finally {
      if (mine === turn.current) setLoading(false);
    }
  }, [host.id, tab, logTarget, priority]);

  useEffect(() => {
    void load();
    return () => {
      turn.current += 1;
    };
  }, [load]);

  // The key dialog closed: try again with what was decided there.
  const checking = hostCheck?.hostId === host.id;
  const wasChecking = useRef(false);
  useEffect(() => {
    if (wasChecking.current && !checking) void load();
    wasChecking.current = checking;
  }, [checking, load]);

  function open(next: Tab) {
    setReadAt(null);
    setFailure(null);
    // A log of something else must not stand under the new name.
    if (next === 'logs') setData((old) => ({ ...old, logs: undefined }));
    setTab(next);
  }

  function showLog(target: ServerTarget | null) {
    setPriority('all');
    setLogTarget(target);
    open('logs');
  }

  async function ask(target: ServerTarget, verb: ServerVerb) {
    try {
      const command = await api.serverActionCommand(host.id, target, verb);
      setPending({ target, verb, command });
    } catch (e) {
      workspace.notify(errorMessage(e), true);
    }
  }

  async function act() {
    if (!pending) return;
    const { target, verb, command } = pending;
    const name = targetName(target);
    setActing(true);
    setFailure(null);
    const title = t(`server.failed.${verb}`, { name });
    try {
      const result = await api.serverAction(host.id, target, verb);
      if (result.ok) workspace.notify(t(`server.done.${verb}`, { name }));
      else
        setFailure({
          title,
          output: result.output,
          terminal: result.needsTerminal ? command.terminal : undefined,
        });
    } catch (e) {
      setFailure({ title, output: errorMessage(e) });
    } finally {
      setActing(false);
      setPending(null);
      void load();
    }
  }

  async function finishInTerminal(command: string) {
    try {
      await navigator.clipboard.writeText(command);
    } catch (e) {
      workspace.notify(errorMessage(e), true);
      return;
    }
    setFailure(null);
    workspace.navigate('terminal');
    await workspace.connectHost(host.id);
    workspace.notify(t('server.terminalCopied'));
  }

  async function setControl(on: boolean) {
    try {
      await workspace.setHostControl(host.id, on);
    } catch (e) {
      workspace.notify(errorMessage(e), true);
    }
  }

  const shown =
    data[tab] !== undefined &&
    // Nothing old is shown as if it were still so.
    error === null;
  const busy = loading || acting;

  return (
    <>
      <header className="page-head server-head">
        <div className="page-title">
          <IconButton
            className="server-back"
            label={t('server.back')}
            onClick={onBack}
          >
            <ArrowLeft size={18} />
          </IconButton>
          <div>
            <h1>
              <bdi>{host.name}</bdi>
            </h1>
            <p>
              <bdi dir="ltr">
                {host.user}@{host.host}:{host.port}
              </bdi>
            </p>
          </div>
        </div>
        <div className="page-actions">
          <button
            type="button"
            className="button button-secondary"
            onClick={() => {
              workspace.navigate('terminal');
              void workspace.connectHost(host.id);
            }}
          >
            <SquareTerminal size={15} />
            {t('server.terminal')}
          </button>
          <button
            type="button"
            className="button button-secondary"
            disabled={busy}
            onClick={() => void load()}
          >
            <RefreshCw size={14} className={loading ? 'spin' : ''} />
            {t('server.refresh')}
          </button>
        </div>
      </header>

      <div className="server-control">
        <Switch
          label={t('server.control')}
          checked={control}
          onChange={(on) => void setControl(on)}
        />
        <div>
          <strong>
            {control ? t('server.control') : t('server.watchOnly')}
          </strong>
          <p>{control ? t('server.controlNote') : t('server.watchNote')}</p>
        </div>
      </div>

      <div className="server-tabs">
        <div
          className="segmented"
          role="group"
          aria-label={t('server.sections')}
        >
          {TABS.map((id) => (
            <button
              key={id}
              type="button"
              className={tab === id ? 'selected' : ''}
              aria-pressed={tab === id}
              onClick={() => (id === 'logs' ? showLog(null) : open(id))}
            >
              {t(`server.tab.${id}`)}
            </button>
          ))}
        </div>
        <span className="server-read" role="status">
          {loading ? (
            <>
              <LoaderCircle size={13} className="spin" />
              {t('server.reading')}
            </>
          ) : readAt && !error ? (
            t('server.readAt', { time: formatDateTime(readAt) })
          ) : null}
        </span>
      </div>

      {failure ? (
        <div className="server-failure" role="alert">
          <strong>{failure.title}</strong>
          {failure.terminal ? <p>{t('server.needsTerminal')}</p> : null}
          {failure.output ? <pre dir="auto">{failure.output}</pre> : null}
          <div className="server-failure-actions">
            {failure.terminal ? (
              <button
                type="button"
                className="button button-primary"
                onClick={() => void finishInTerminal(failure.terminal ?? '')}
              >
                <SquareTerminal size={14} />
                {t('server.copyAndOpen')}
              </button>
            ) : null}
            <button
              type="button"
              className="button button-secondary"
              onClick={() => setFailure(null)}
            >
              {t('server.dismiss')}
            </button>
          </div>
        </div>
      ) : null}

      {error ? (
        <div className="empty-state compact" role="alert">
          <AlertTriangle size={24} />
          <h2>{t('server.noAnswer')}</h2>
          <p>{error.text}</p>
          <div className="page-actions">
            {error.code === 'ssh_key_needed' ? (
              <button
                type="button"
                className="button button-primary"
                onClick={onKeys}
              >
                <KeyRound size={14} />
                {t('server.setUpKey')}
              </button>
            ) : null}
            {error.code === 'ssh_host_key' ? (
              <button
                type="button"
                className="button button-primary"
                onClick={() => void workspace.checkHostKey(host.id)}
              >
                <ShieldCheck size={14} />
                {t('server.checkKey')}
              </button>
            ) : null}
            <button
              type="button"
              className="button button-secondary"
              onClick={() => void load()}
            >
              {t('server.retry')}
            </button>
          </div>
        </div>
      ) : null}

      {tab === 'services' && shown ? (
        <div className="server-toolbar">
          <div
            className="segmented compact"
            role="group"
            aria-label={t('server.services.filter')}
          >
            {(['all', 'running', 'failed'] as const).map((id) => (
              <button
                key={id}
                type="button"
                className={filter === id ? 'selected' : ''}
                aria-pressed={filter === id}
                onClick={() => setFilter(id)}
              >
                {t(`server.services.${id}`)}
              </button>
            ))}
          </div>
          <label className="server-search">
            <Search size={14} />
            <input
              type="search"
              dir="auto"
              value={query}
              placeholder={t('server.services.search')}
              aria-label={t('server.services.search')}
              onChange={(e) => setQuery(e.target.value)}
            />
          </label>
        </div>
      ) : null}
      {tab === 'logs' && !error ? (
        <div className="server-toolbar">
          <h2 className="block-title">
            {logTarget ? (
              <bdi>{targetName(logTarget)}</bdi>
            ) : (
              t('server.logs.system')
            )}
          </h2>
          {logTarget?.kind === 'container' ? null : (
            <div
              className="segmented compact"
              role="group"
              aria-label={t('server.logs.level')}
            >
              {(['all', 'warning', 'error'] as const).map((id) => (
                <button
                  key={id}
                  type="button"
                  className={priority === id ? 'selected' : ''}
                  aria-pressed={priority === id}
                  onClick={() => setPriority(id)}
                >
                  {t(`server.logs.${id}`)}
                </button>
              ))}
            </div>
          )}
          {logTarget ? (
            <button
              type="button"
              className="button button-quiet"
              onClick={() => showLog(null)}
            >
              {t('server.logs.showSystem')}
            </button>
          ) : null}
        </div>
      ) : null}

      {!shown && !error ? (
        <p className="server-empty">
          <LoaderCircle size={14} className="spin" /> {t('server.connecting')}
        </p>
      ) : null}

      {shown && tab === 'overview' && data.overview ? (
        <Overview
          data={data.overview}
          onFailed={() => {
            setFilter('failed');
            open('services');
          }}
        />
      ) : null}

      {shown && tab === 'services' && data.services ? (
        <PartView part={data.services} empty={t('server.services.none')}>
          {(services) => {
            const rows = filterServices(services, filter, query);
            if (!rows.length)
              return (
                <p className="server-empty">{t('server.services.noMatch')}</p>
              );
            return (
              <div className="table-card">
                <table className="session-table server-table">
                  <thead>
                    <tr>
                      <th>{t('server.services.name')}</th>
                      <th>{t('server.status')}</th>
                      <th aria-label={t('server.actions')} />
                    </tr>
                  </thead>
                  <tbody>
                    {rows.map((s) => (
                      <tr key={s.name}>
                        <td>
                          <span className="cell-main">
                            <bdi>{shortUnit(s.name)}</bdi>
                          </span>
                          <span className="cell-sub">
                            <bdi>{s.description}</bdi>
                          </span>
                        </td>
                        <td>
                          <State
                            health={serviceHealth(s)}
                            detail={`${s.active} (${s.sub})`}
                          />
                        </td>
                        <td>
                          <RowActions
                            target={{ kind: 'service', name: s.name }}
                            on={s.active === 'active'}
                            control={control}
                            guarded={s.guarded}
                            busy={busy}
                            onAct={(target, verb) => void ask(target, verb)}
                            onLog={showLog}
                          />
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            );
          }}
        </PartView>
      ) : null}

      {shown && tab === 'docker' && data.docker ? (
        <PartView part={data.docker} empty={t('server.docker.none')}>
          {(containers) => (
            <div className="table-card">
              <table className="session-table server-table">
                <thead>
                  <tr>
                    <th>{t('server.docker.name')}</th>
                    <th>{t('server.status')}</th>
                    <th>{t('server.docker.ports')}</th>
                    <th aria-label={t('server.actions')} />
                  </tr>
                </thead>
                <tbody>
                  {containers.map((c) => (
                    <tr key={c.id}>
                      <td>
                        <span className="cell-main">
                          <bdi>{c.name}</bdi>
                        </span>
                        <span className="cell-sub">
                          <bdi>{c.image}</bdi>
                        </span>
                      </td>
                      <td>
                        <State health={containerHealth(c.state)} />
                        <span className="cell-sub">
                          <bdi>{c.status}</bdi>
                        </span>
                      </td>
                      <td>
                        <span className="cell-sub" title={c.ports}>
                          <bdi dir="ltr">{c.ports || '—'}</bdi>
                        </span>
                      </td>
                      <td>
                        <RowActions
                          target={{ kind: 'container', name: c.name }}
                          on={c.state === 'running'}
                          control={control}
                          busy={busy}
                          onAct={(target, verb) => void ask(target, verb)}
                          onLog={showLog}
                        />
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </PartView>
      ) : null}
      {tab === 'docker' && !error ? (
        <p className="server-note">{t('server.docker.rootNote')}</p>
      ) : null}

      {shown && tab === 'activity' && data.activity ? (
        <Activity data={data.activity} />
      ) : null}

      {shown && tab === 'logs' && data.logs ? (
        <PartView part={data.logs} empty={t('server.logs.none')}>
          {(lines) => <LogLines lines={lines} />}
        </PartView>
      ) : null}

      {pending ? (
        <Modal
          title={t(`server.confirm.${pending.verb}`, {
            name: targetName(pending.target),
          })}
          subtitle={t('server.confirm.on', { host: host.name })}
          onClose={() => {
            if (!acting) setPending(null);
          }}
        >
          <div className="confirm-body">
            <p>{t(`server.confirm.${pending.verb}Note`)}</p>
            <pre className="server-command" dir="ltr">
              {pending.command.command}
            </pre>
          </div>
          <div className="form-footer">
            <button
              type="button"
              className="button button-secondary"
              disabled={acting}
              onClick={() => setPending(null)}
            >
              {t('common.cancel')}
            </button>
            <button
              type="button"
              className={`button ${pending.verb === 'stop' ? 'button-danger' : 'button-primary'}`}
              disabled={acting}
              onClick={() => void act()}
            >
              {acting ? <LoaderCircle size={14} className="spin" /> : null}
              {t(`server.verb.${pending.verb}`)}
            </button>
          </div>
        </Modal>
      ) : null}
    </>
  );
}
