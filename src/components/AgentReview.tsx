import { useCallback, useEffect, useRef, useState } from 'react';
import { GitMerge, RefreshCw, Reply, Trash2, X } from 'lucide-react';
import { api, AppError, errorMessage } from '../api';
import { t } from '../i18n';
import { terminalOf } from '../terminalRegistry';
import type { BoardTask, ChangedFile, FileDiff, TaskReview } from '../types';
import { workspace } from '../workspace';
import { DiffView, FileRow } from './ChangesPanel';
import { AGENT_NAMES } from './NewAgentTask';
import { IconButton } from './ui';

/** Keeps a branch name left to right inside an Arabic sentence. */
const isolated = (branch: string) => `\u2068${branch}\u2069`;

/**
 * Types `text` in the agent's tab and sends it. An agent that isn't reading
 * input gets nothing: the text is copied instead.
 */
async function tell(task: BoardTask, text: string) {
  const term = task.sessionId ? terminalOf(task.sessionId) : null;
  // Without bracketed paste, each line break would press Enter.
  if (task.sessionId && term?.modes.bracketedPasteMode) {
    const id = task.sessionId;
    term.paste(text);
    // Enter on its own, after the paste, so it isn't taken as part of it.
    window.setTimeout(() => {
      api.write(id, '\r').catch((e) => workspace.notify(errorMessage(e), true));
    }, 150);
    workspace.notify(
      t('board.reviewPanel.sent', { agent: AGENT_NAMES[task.agent] }),
    );
  } else {
    await navigator.clipboard.writeText(text);
    workspace.notify(t('board.reviewPanel.copied'));
  }
}

/** What one agent changed, with merge, ask for a change and discard. */
export default function AgentReview({
  task,
  working,
  onReview,
  onEnded,
  onClose,
}: {
  task: BoardTask;
  /** Its agent is still at work. */
  working: boolean;
  onReview: (id: string, review: TaskReview) => void;
  onEnded: () => void;
  onClose: () => void;
}) {
  const [review, setReview] = useState<TaskReview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [file, setFile] = useState<ChangedFile | null>(null);
  const [diff, setDiff] = useState<FileDiff | null>(null);
  const [message, setMessage] = useState(task.title);
  const [asking, setAsking] = useState(false);
  const [request, setRequest] = useState('');
  const [discarding, setDiscarding] = useState(false);
  const [busy, setBusy] = useState(false);
  const { id } = task;
  const branch = isolated(task.branch);
  const onReviewRef = useRef(onReview);
  onReviewRef.current = onReview;

  const read = useCallback(async () => {
    try {
      const next = await api.agentTaskReview(id);
      setReview(next);
      setError(null);
      setFile(
        (now) =>
          next.files.find((f) => f.path === now?.path) ?? next.files[0] ?? null,
      );
      onReviewRef.current(id, next);
    } catch (e) {
      setError(errorMessage(e));
    }
  }, [id]);
  // Read again when the agent starts or stops working.
  useEffect(() => void read(), [read, working]);

  const result = review?.result;
  useEffect(() => {
    setDiff(null);
    if (!file || !result) return;
    let current = true;
    api
      .agentTaskDiff(id, result, file.path, file.from)
      .then((next) => current && setDiff(next))
      .catch((e) => current && setError(errorMessage(e)));
    return () => {
      current = false;
    };
  }, [id, result, file]);

  async function run(work: () => Promise<void>) {
    setBusy(true);
    setNotice(null);
    setError(null);
    try {
      await work();
    } catch (e) {
      if (e instanceof AppError && e.code === 'review_outdated') {
        await read();
        setNotice(t('board.reviewPanel.outdated'));
      } else setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }
  const merge = () =>
    run(async () => {
      if (!review) return;
      await api.agentTaskMerge(id, review.result, message);
      workspace.notify(t('board.reviewPanel.merged', { branch }));
      onEnded();
    });
  const discard = () =>
    run(async () => {
      await api.agentTaskDiscard(id);
      workspace.notify(t('board.reviewPanel.discarded'));
      onEnded();
    });
  const send = (text: string) =>
    run(async () => {
      await tell(task, text);
      setAsking(false);
      setRequest('');
    });

  const check = review?.merge;
  return (
    <aside className="agent-review" aria-label={task.title}>
      <header className="agent-review-head">
        <div>
          <h2 dir="auto">{task.title}</h2>
          <p>
            {AGENT_NAMES[task.agent]} · {t('board.from', { branch })}
          </p>
        </div>
        <IconButton
          label={t('board.reviewPanel.refresh')}
          onClick={() => void read()}
        >
          <RefreshCw size={15} />
        </IconButton>
        <IconButton label={t('board.reviewPanel.close')} onClick={onClose}>
          <X size={16} />
        </IconButton>
      </header>
      {!review && !error ? (
        <p className="changes-note">{t('board.reviewPanel.loading')}</p>
      ) : null}
      {review?.files.length ? (
        <>
          <ul className="changes-files agent-review-files">
            {review.files.map((f) => (
              <FileRow
                key={f.path}
                file={f}
                open={f.path === file?.path}
                onOpen={setFile}
              />
            ))}
            {review.more > 0 ? (
              <li className="changes-note">
                {t('changes.more', { count: review.more })}
              </li>
            ) : null}
          </ul>
          <div className="agent-review-diff">
            {diff ? <DiffView diff={diff} /> : null}
          </div>
        </>
      ) : (
        <div className="agent-review-diff" />
      )}
      <footer className="agent-review-foot">
        {notice ? <p className="board-warning">{notice}</p> : null}
        {error ? (
          <p className="field-error" role="alert">
            {error}
          </p>
        ) : null}
        {working ? (
          <p className="board-warning">{t('board.reviewPanel.working')}</p>
        ) : null}
        {check?.kind === 'clean' ? (
          <p>{t('board.reviewPanel.clean', { branch })}</p>
        ) : null}
        {check?.kind === 'nothing' ? (
          <p>{t('board.reviewPanel.nothing')}</p>
        ) : null}
        {check?.kind === 'otherBranch' ? (
          <p className="board-warning">
            {t('board.reviewPanel.otherBranch', { branch })}
          </p>
        ) : null}
        {check?.kind === 'conflicts' ? (
          <div className="agent-review-conflicts">
            <p className="field-error">
              {t('board.reviewPanel.conflicts', { branch })}{' '}
              <bdi dir="ltr">{check.files.join(', ')}</bdi>
            </p>
            <button
              type="button"
              className="button button-secondary small"
              disabled={busy}
              onClick={() =>
                void send(
                  t('board.reviewPanel.conflictPrompt', {
                    branch: task.branch,
                  }),
                )
              }
            >
              {t('board.reviewPanel.askAgent')}
            </button>
          </div>
        ) : null}
        {asking ? (
          <div className="agent-review-ask">
            <label htmlFor="agent-review-request">
              {t('board.reviewPanel.changeLabel')}
            </label>
            <textarea
              id="agent-review-request"
              rows={3}
              dir={request ? 'auto' : undefined}
              autoFocus
              value={request}
              onChange={(e) => setRequest(e.target.value)}
            />
            <div className="agent-review-actions">
              <button
                type="button"
                className="button button-primary"
                disabled={busy || !request.trim()}
                onClick={() => void send(request.trim())}
              >
                {t('board.reviewPanel.send')}
              </button>
              <button
                type="button"
                className="button button-quiet"
                onClick={() => setAsking(false)}
              >
                {t('board.reviewPanel.cancel')}
              </button>
            </div>
          </div>
        ) : discarding ? (
          <div className="agent-review-ask" role="group">
            <p>{t('board.reviewPanel.discardConfirm')}</p>
            <div className="agent-review-actions">
              <button
                type="button"
                className="button button-danger"
                disabled={busy}
                onClick={() => void discard()}
              >
                {t('board.reviewPanel.discard')}
              </button>
              <button
                type="button"
                className="button button-quiet"
                autoFocus
                onClick={() => setDiscarding(false)}
              >
                {t('board.reviewPanel.cancel')}
              </button>
            </div>
          </div>
        ) : (
          <>
            {check?.kind === 'clean' ? (
              <div className="agent-review-ask">
                <label htmlFor="agent-review-message">
                  {t('board.reviewPanel.message')}
                </label>
                <input
                  id="agent-review-message"
                  dir="auto"
                  value={message}
                  onChange={(e) => setMessage(e.target.value)}
                />
              </div>
            ) : null}
            <div className="agent-review-actions">
              <button
                type="button"
                className="button button-primary"
                disabled={busy || check?.kind !== 'clean' || !message.trim()}
                onClick={() => void merge()}
              >
                <GitMerge size={15} />
                {t('board.reviewPanel.merge', { branch })}
              </button>
              <button
                type="button"
                className="button button-secondary"
                disabled={busy}
                onClick={() => setAsking(true)}
              >
                <Reply size={15} />
                {t('board.reviewPanel.change')}
              </button>
              <button
                type="button"
                className="button button-quiet agent-review-discard"
                disabled={busy}
                onClick={() => setDiscarding(true)}
              >
                <Trash2 size={15} />
                {t('board.reviewPanel.discard')}
              </button>
            </div>
          </>
        )}
      </footer>
    </aside>
  );
}
