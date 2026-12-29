import { useCallback, useEffect, useRef, useState } from 'react';
import {
  AlertTriangle,
  ArrowLeft,
  KeyRound,
  LoaderCircle,
  Pause,
  Play,
  RefreshCw,
  Search,
  ShieldCheck,
  SquareTerminal,
} from 'lucide-react';
import { api, errorMessage } from '../api';
import { AppError, toAppError } from '../errors';
import { formatDateTime, t } from '../i18n';
import {
  addPoint,
  containerHealth,
  filterServices,
  serviceHealth,
  shortUnit,
} from '../serverView';
import type { Point, ServiceFilter } from '../serverView';
import type {
  Host,
  LogPriority,
  ServerActionCommand,
  ServerActivity as ActivityData,
  ServerContainer,
  ServerDetail as DetailData,
  ServerLive,
  ServerOverview as OverviewData,
  ServerPart,
  ServerService,
  ServerTarget,
  ServerVerb,
} from '../types';
import { useServerWatch } from '../useServerWatch';
import { useWorkspace, workspace } from '../workspace';
import ServerActivity from './ServerActivity';
import ServerDetail from './ServerDetail';
import { LogLines } from './ServerLog';
import ServerOverview from './ServerOverview';
import { PartView, RowActions, State, targetName } from './serverParts';
import { IconButton, Modal, Switch } from './ui';

const TABS = ['overview', 'services', 'docker', 'activity', 'logs'] as const;
type Tab = (typeof TABS)[number];
const MAX_LINES = 2000;

/** What each view last read from the server. */
interface Data {
  overview?: OverviewData;
  services?: ServerPart<ServerService>;
  docker?: ServerPart<ServerContainer>;
  activity?: ActivityData;
  detail?: DetailData;
}

interface Pending {
  target: ServerTarget;
  verb: ServerVerb;
  command: ServerActionCommand;
}

/**
 * One saved server over SSH. The overview and the logs stay live over one
 * open connection while they are in view; the other views are read when they
 * open, on Refresh and after an action. Looks only, until the server's
 * control switch is on; then services and containers can be started, stopped
 * and restarted, each after a confirmation that shows the command.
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
  /** Shown in place of its list. */
  const [detail, setDetail] = useState<ServerTarget | null>(null);
  const [points, setPoints] = useState<Point[]>([]);
  const [lines, setLines] = useState<string[]>([]);
  const [switching, setSwitching] = useState(false);
  const [paused, setPaused] = useState(false);
  const [again, setAgain] = useState(0);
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

  /** The view that stays live, if this one does. */
  const live: ServerLive | null =
    tab === 'overview'
      ? { view: 'overview' }
      : tab === 'logs' && !paused
        ? { view: 'logs', target: logTarget, priority }
        : null;
  const { flowing, ended } = useServerWatch(
    host.id,
    live,
    (event) => {
      if (event.event === 'overview') {
        const at = Date.now();
        setData((old) => ({ ...old, overview: event.overview }));
        setPoints((old) => addPoint(old, event.overview, at));
      } else setLines((old) => [...old, ...event.lines].slice(-MAX_LINES));
    },
    // A log starts with its last lines again.
    () => setLines([]),
    again,
  );

  const load = useCallback(async () => {
    const mine = ++turn.current;
    setError(null);
    setLoading(false);
    if (tab === 'overview' || tab === 'logs') return;
    setLoading(true);
    try {
      const part: Data = detail
        ? { detail: await api.serverDetail(host.id, detail) }
        : tab === 'services'
          ? { services: await api.serverServices(host.id) }
          : tab === 'docker'
            ? { docker: await api.serverContainers(host.id) }
            : { activity: await api.serverActivity(host.id) };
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
  }, [host.id, tab, detail]);

  useEffect(() => {
    void load();
    return () => {
      turn.current += 1;
    };
  }, [load]);

  const refresh = useCallback(() => {
    setAgain((n) => n + 1);
    setPaused(false);
    void load();
  }, [load]);

  // The key dialog closed: try again with what was decided there.
  const checking = hostCheck?.hostId === host.id;
  const wasChecking = useRef(false);
  useEffect(() => {
    if (wasChecking.current && !checking) refresh();
    wasChecking.current = checking;
  }, [checking, refresh]);

  function open(next: Tab, target: ServerTarget | null = null) {
    setReadAt(null);
    setFailure(null);
    // Facts of something else must not stand under the new name.
    setData((old) => ({ ...old, detail: undefined }));
    setDetail(target);
    setTab(next);
  }

  function openDetail(target: ServerTarget) {
    open(target.kind === 'service' ? 'services' : 'docker', target);
  }

  function showLog(target: ServerTarget | null) {
    setPriority('all');
    setQuery('');
    setPaused(false);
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
      const known = toAppError(e);
      setFailure(
        known instanceof AppError && known.code === 'server_timeout'
          ? {
              title: t('server.unsure', { name }),
              output: t('server.unsureNote'),
            }
          : { title, output: errorMessage(e) },
      );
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
    setSwitching(true);
    try {
      await workspace.setHostControl(host.id, on);
    } catch (e) {
      workspace.notify(errorMessage(e), true);
    } finally {
      setSwitching(false);
    }
  }

  const streams = tab === 'overview' || tab === 'logs';
  const known = tab === 'overview' ? data.overview !== undefined : false;
  // A live view that ended keeps what it showed, with a note; without any,
  // the reason takes its place. A log that ended by itself is no failure.
  // One whose command failed says why in its own lines.
  const logFailed = tab === 'logs' && ended?.code === 'io' && lines.length > 0;
  const logEnded = logFailed || (tab === 'logs' && ended?.code === 'not_found');
  const problem = streams
    ? ended && !known && !lines.length && !logEnded
      ? { code: ended.code as string, text: errorMessage(ended) }
      : null
    : error;
  const view = detail ? 'detail' : tab;
  // Nothing old is shown as if it were still so.
  const shown =
    !problem &&
    (view === 'logs'
      ? lines.length > 0 || logEnded || flowing || paused
      : data[view] !== undefined);
  const busy = loading || acting;
  const logQuery = query.trim().toLowerCase();
  const found = logQuery
    ? lines.filter((line) => line.toLowerCase().includes(logQuery))
    : lines;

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
            onClick={refresh}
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
          disabled={switching}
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
              onClick={() => {
                setQuery('');
                if (id === 'logs') showLog(null);
                else open(id);
              }}
            >
              {t(`server.tab.${id}`)}
            </button>
          ))}
        </div>
        <span className="server-read" role="status">
          {streams ? (
            flowing ? (
              <span className="server-is-live">
                <i />
                {t('server.live')}
              </span>
            ) : ended && !logEnded && !problem ? (
              t('server.liveEnded')
            ) : null
          ) : loading ? (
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

      {problem ? (
        <div className="empty-state compact" role="alert">
          <AlertTriangle size={24} />
          <h2>{t('server.noAnswer')}</h2>
          <p>{problem.text}</p>
          <div className="page-actions">
            {problem.code === 'ssh_key_needed' ? (
              <button
                type="button"
                className="button button-primary"
                onClick={onKeys}
              >
                <KeyRound size={14} />
                {t('server.setUpKey')}
              </button>
            ) : null}
            {problem.code === 'ssh_host_key' ? (
              <button
                type="button"
                className="button button-primary"
                onClick={() =>
                  void workspace
                    .checkHostKey(host.id)
                    .then((trusted) => trusted && refresh())
                }
              >
                <ShieldCheck size={14} />
                {t('server.checkKey')}
              </button>
            ) : null}
            <button
              type="button"
              className="button button-secondary"
              onClick={refresh}
            >
              {t('server.retry')}
            </button>
          </div>
        </div>
      ) : null}

      {view === 'services' && shown ? (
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
      {tab === 'logs' && !problem ? (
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
          <label className="server-search">
            <Search size={14} />
            <input
              type="search"
              dir="auto"
              value={query}
              placeholder={t('server.logs.search')}
              aria-label={t('server.logs.search')}
              onChange={(e) => setQuery(e.target.value)}
            />
          </label>
          <button
            type="button"
            className="button button-secondary"
            disabled={logEnded}
            onClick={() => setPaused(!paused)}
          >
            {paused ? <Play size={14} /> : <Pause size={14} />}
            {paused ? t('server.logs.resume') : t('server.logs.pause')}
          </button>
        </div>
      ) : null}

      {!shown && !problem ? (
        <p className="server-empty">
          <LoaderCircle size={14} className="spin" /> {t('server.connecting')}
        </p>
      ) : null}

      {shown && view === 'overview' && data.overview ? (
        <ServerOverview
          data={data.overview}
          points={points}
          onOpen={openDetail}
          onServices={() => {
            setFilter('all');
            setQuery('');
            open('services');
          }}
          onDocker={() => open('docker')}
        />
      ) : null}

      {shown && detail && data.detail ? (
        <ServerDetail
          target={detail}
          data={data.detail}
          control={control}
          busy={busy}
          onBack={() => open(tab)}
          onAct={(target, verb) => void ask(target, verb)}
          onLog={showLog}
        />
      ) : null}

      {shown && view === 'services' && data.services ? (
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
                            onOpen={openDetail}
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

      {shown && view === 'docker' && data.docker ? (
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
                          onOpen={openDetail}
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
      {view === 'docker' && !error ? (
        <p className="server-note">{t('server.docker.rootNote')}</p>
      ) : null}

      {shown && view === 'activity' && data.activity ? (
        <ServerActivity data={data.activity} />
      ) : null}

      {shown && tab === 'logs' ? (
        <>
          {found.length ? (
            <LogLines lines={found} />
          ) : (
            <p className="server-empty">
              {logQuery ? t('server.logs.noMatch') : t('server.logs.none')}
            </p>
          )}
          {logEnded ? (
            <p className="server-note">
              {logFailed ? t('server.logs.failed') : t('server.logs.ended')}
            </p>
          ) : null}
        </>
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
