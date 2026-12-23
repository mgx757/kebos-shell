import { useCallback, useEffect, useState } from 'react';
import { Plus } from 'lucide-react';
import { api, desktop, errorMessage } from '../api';
import { columnOf, daysLeft, siblings, totals } from '../agentBoard';
import type { Column } from '../agentBoard';
import { timeAgo } from '../changes';
import { locale, t } from '../i18n';
import type { AgentStatus, BoardTask, TaskReview } from '../types';
import { useWorkspace, workspace } from '../workspace';
import AgentReview from './AgentReview';
import NewAgentTask, { AGENT_NAMES } from './NewAgentTask';

const COLUMNS: Column[] = ['needs', 'working', 'ready'];
const DOT: Record<Column, string> = {
  needs: 'attention',
  working: 'working',
  ready: 'finished',
};
/** How often the cards' change counts are read again while agents work. */
const COUNTS_EVERY_MS = 20_000;

function Card({
  task,
  column,
  asked,
  review,
  same,
  open,
  onReview,
  onTab,
}: {
  task: BoardTask;
  column: Column;
  asked: string | undefined;
  review: TaskReview | undefined;
  same: boolean;
  open: boolean;
  onReview: () => void;
  onTab: () => void;
}) {
  const [added, removed] = totals(review?.files ?? []);
  const count = (review?.files.length ?? 0) + (review?.more ?? 0);
  const tab = (
    <button
      type="button"
      className={`button small ${column === 'needs' ? 'button-primary' : 'button-secondary'}`}
      onClick={onTab}
    >
      {t(task.sessionId ? 'board.openTab' : 'board.resume')}
    </button>
  );
  return (
    <article className={`agent-card ${open ? 'open' : ''}`}>
      <h3 dir="auto">{task.title}</h3>
      <p className="agent-card-meta">
        <b>{AGENT_NAMES[task.agent]}</b>
        <span>{timeAgo(task.createdAt, Date.now(), locale() ?? 'en')}</span>
        {!task.sessionId ? <span>{t('board.stopped')}</span> : null}
      </p>
      {column === 'needs' ? (
        <p className="agent-card-asks">
          {asked ? t('board.asks', { text: asked }) : t('board.asksPlain')}
        </p>
      ) : null}
      {same ? <p className="agent-card-note">{t('board.sameTask')}</p> : null}
      <footer>
        {count ? (
          <>
            <span>{t('changes.files', { count })}</span>
            <span className="changes-count" dir="ltr">
              <b className="plus">+{added}</b>
              <b className="minus">−{removed}</b>
            </span>
          </>
        ) : (
          <span>{t('board.noChanges')}</span>
        )}
        <span className="agent-card-actions">
          {tab}
          {column === 'ready' || count ? (
            <button
              type="button"
              className="button button-secondary small"
              aria-pressed={open}
              onClick={onReview}
            >
              {t('board.review')}
            </button>
          ) : null}
        </span>
      </footer>
    </article>
  );
}

export default function AgentsPage() {
  const { sessions, attention, commandStates } = useWorkspace();
  const [tasks, setTasks] = useState<BoardTask[] | null>(null);
  const [reviews, setReviews] = useState<Record<string, TaskReview>>({});
  const [error, setError] = useState<string | null>(null);
  const [creating, setCreating] = useState(false);
  const [opened, setOpened] = useState<string | null>(null);
  const [status, setStatus] = useState<AgentStatus | null>(null);

  const load = useCallback(() => {
    if (!desktop) return setTasks([]);
    api
      .agentTasks()
      .then((next) => {
        setTasks(next);
        setError(null);
      })
      .catch((e) => setError(errorMessage(e)));
  }, []);
  // A tab that opened or ended changes which tasks run.
  const running = sessions
    .filter((s) => s.status === 'running')
    .map((s) => s.id)
    .join();
  useEffect(load, [load, running]);
  useEffect(() => {
    if (desktop)
      void api
        .agentStatus()
        .then(setStatus)
        .catch(() => undefined);
  }, []);

  const live = (tasks ?? []).filter((task) => task.state === 'open');
  const placed = live.map((task) => {
    const id = task.sessionId ?? '';
    return {
      task,
      asked: attention[id],
      column: columnOf(
        task,
        attention[id] !== undefined,
        commandStates[id]?.state,
      ),
    };
  });
  const noteReview = useCallback(
    (id: string, review: TaskReview) =>
      setReviews((all) => ({ ...all, [id]: review })),
    [],
  );
  // The cards' counts: read when a task moves, and now and then while any
  // agent works. One at a time, since each reads a whole working tree.
  const places = placed.map((p) => `${p.task.id}:${p.column}`).join();
  useEffect(() => {
    let current = true;
    let reading = false;
    const readAll = async (only?: Column) => {
      if (reading) return;
      reading = true;
      for (const place of places ? places.split(',') : []) {
        const [id, column] = place.split(':');
        if (!current) break;
        if (only && column !== only) continue;
        await api
          .agentTaskReview(id)
          .then((review) => current && noteReview(id, review))
          .catch(() => undefined);
      }
      reading = false;
    };
    void readAll();
    const timer = window.setInterval(() => {
      if (document.visibilityState === 'visible') void readAll('working');
    }, COUNTS_EVERY_MS);
    return () => {
      current = false;
      window.clearInterval(timer);
    };
  }, [places, noteReview]);

  const openTab = async (task: BoardTask) => {
    try {
      const next = task.sessionId ? task : await api.agentTaskResume(task.id);
      load();
      if (next.sessionId) workspace.selectSession(next.sessionId);
    } catch (e) {
      workspace.notify(errorMessage(e), true);
    }
  };
  const restore = async (task: BoardTask) => {
    try {
      await api.agentTaskRestore(task.id);
      workspace.notify(t('board.restored'));
      load();
    } catch (e) {
      workspace.notify(errorMessage(e), true);
    }
  };
  const ended = (tasks ?? []).filter((task) => task.state !== 'open');
  const shown = placed.find((p) => p.task.id === opened);
  // Without these, an agent that asks looks like one that finished.
  const silent =
    status &&
    live.some(
      (task) => task.sessionId !== null && !status[task.agent].configured,
    );
  return (
    <div className={`agents-page ${shown ? 'reviewing' : ''}`}>
      <div className="page-scroll">
        <div className="page-container">
          <header className="page-head">
            <div className="page-title">
              <div>
                <h1>{t('board.title')}</h1>
                <p>{t('board.intro')}</p>
              </div>
            </div>
            <button
              type="button"
              className="button button-primary"
              disabled={!tasks}
              onClick={() => setCreating(true)}
            >
              <Plus size={16} />
              {t('board.newTask')}
            </button>
          </header>
          {error ? (
            <p className="field-error" role="alert">
              {error}
            </p>
          ) : null}
          {silent ? (
            <p className="agent-signals">
              {t('board.signals')}{' '}
              <button
                type="button"
                className="text-link"
                onClick={() => workspace.navigate('settings')}
              >
                {t('board.openSettings')}
              </button>
            </p>
          ) : null}
          {tasks && !live.length ? (
            <div className="empty-state compact">
              <h2>{t('board.empty')}</h2>
              <p>{t('board.emptyNote')}</p>
            </div>
          ) : null}
          {live.length ? (
            <div className="agent-columns">
              {COLUMNS.map((column) => {
                const cards = placed.filter((p) => p.column === column);
                return (
                  <section
                    key={column}
                    aria-label={t(`board.columns.${column}`)}
                  >
                    <h2>
                      <i className="tab-status on" data-dot={DOT[column]} />
                      {t(`board.columns.${column}`)}
                      <small>{cards.length}</small>
                    </h2>
                    {cards.length ? (
                      cards.map(({ task, asked }) => (
                        <Card
                          key={task.id}
                          task={task}
                          column={column}
                          asked={asked}
                          review={reviews[task.id]}
                          same={siblings(task, live).length > 0}
                          open={task.id === opened}
                          onReview={() => setOpened(task.id)}
                          onTab={() => void openTab(task)}
                        />
                      ))
                    ) : (
                      <p className="agent-column-empty">
                        {t('board.columnEmpty')}
                      </p>
                    )}
                  </section>
                );
              })}
            </div>
          ) : null}
          {ended.length ? (
            <section className="agent-ended">
              <h2>{t('board.ended')}</h2>
              <ul>
                {ended.map((task) => (
                  <li key={task.id}>
                    <bdi>{task.title}</bdi>
                    <span>{AGENT_NAMES[task.agent]}</span>
                    <span>
                      {task.state === 'merged'
                        ? t('board.merged')
                        : `${t('board.discarded')} · ${t('board.daysLeft', {
                            count: daysLeft(task.endedAt ?? 0, Date.now()),
                          })}`}
                    </span>
                    {task.state === 'discarded' ? (
                      <button
                        type="button"
                        className="button button-quiet small"
                        onClick={() => void restore(task)}
                      >
                        {t('board.restore')}
                      </button>
                    ) : null}
                  </li>
                ))}
              </ul>
            </section>
          ) : null}
        </div>
      </div>
      {shown ? (
        <AgentReview
          key={shown.task.id}
          task={shown.task}
          working={shown.column === 'working'}
          onReview={noteReview}
          onEnded={() => {
            setOpened(null);
            load();
          }}
          onClose={() => setOpened(null)}
        />
      ) : null}
      {creating ? (
        <NewAgentTask
          onClose={() => setCreating(false)}
          onStarted={() => {
            setCreating(false);
            load();
          }}
        />
      ) : null}
    </div>
  );
}
