import { useCallback, useEffect, useRef, useState } from 'react';
import {
  ArrowLeft,
  FileDiff as FileDiffIcon,
  History,
  RefreshCw,
  Save,
  X,
} from 'lucide-react';
import { api } from '../api';
import { currentLanguage, t } from '../i18n';
import type {
  ChangedFile,
  Changes,
  Checkpoint,
  FileDiff,
  FileStatus,
  Session,
} from '../types';
import { isSsh, isWsl } from '../types';
import { useWorkspace, workspace } from '../workspace';
import { errorMessage } from '../api';
import { IconButton } from './ui';
import { diffLines, splitPath, timeAgo } from '../changes';

/** How often the list is read again while the panel is open: agents edit
 * files without a command ending, so a finished command is not enough. */
export const CHANGES_EVERY_MS = 4000;

const STATUS_LETTER: Record<FileStatus, string> = {
  modified: 'M',
  added: 'A',
  deleted: 'D',
  renamed: 'R',
  untracked: 'U',
  conflicted: '!',
};

export function FileRow({
  file,
  onOpen,
  open = false,
}: {
  file: ChangedFile;
  open?: boolean;
  onOpen: (file: ChangedFile) => void;
}) {
  const [folder, name] = splitPath(file.path);
  return (
    <li>
      <button
        type="button"
        className={`changes-file ${open ? 'open' : ''}`}
        aria-current={open || undefined}
        onClick={() => onOpen(file)}
        title={file.from ? `${file.from} → ${file.path}` : file.path}
      >
        <span
          className={`changes-status status-${file.status}`}
          aria-label={t(`changes.status.${file.status}` as const)}
        >
          {STATUS_LETTER[file.status]}
        </span>
        <bdi className="changes-path" dir="ltr">
          <span className="changes-name">{name}</span>
          {folder ? <span className="changes-folder">{folder}</span> : null}
        </bdi>
        {file.added !== null || file.removed !== null ? (
          <span className="changes-count" dir="ltr">
            {file.added ? <b className="plus">+{file.added}</b> : null}
            {file.removed ? <b className="minus">−{file.removed}</b> : null}
          </span>
        ) : null}
      </button>
    </li>
  );
}

export function DiffView({ diff }: { diff: FileDiff }) {
  if (diff.binary) return <p className="changes-note">{t('changes.binary')}</p>;
  if (!diff.text.trim())
    return <p className="changes-note">{t('changes.noDiff')}</p>;
  return (
    <div className="changes-diff" dir="ltr">
      {diffLines(diff.text).map(({ line, kind }, i) => (
        <div key={i} className={`diff-line diff-${kind}`}>
          {kind === 'add' || kind === 'del' || kind === 'context' ? (
            <>
              <span className="diff-sign">{line.slice(0, 1) || ' '}</span>
              <code>{line.slice(1)}</code>
            </>
          ) : (
            <code>{line}</code>
          )}
        </div>
      ))}
      {diff.truncated ? (
        <p className="changes-note">{t('changes.truncated')}</p>
      ) : null}
    </div>
  );
}

function Checkpoints({
  directory,
  onRestored,
}: {
  directory: string;
  onRestored: () => void;
}) {
  const [list, setList] = useState<Checkpoint[] | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const [confirming, setConfirming] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const load = useCallback(() => {
    api
      .gitCheckpoints(directory)
      .then((next) => {
        setList(next);
        setFailed(null);
      })
      .catch((error) => setFailed(errorMessage(error)));
  }, [directory]);
  useEffect(load, [load]);

  const save = async () => {
    setBusy(true);
    try {
      await api.gitCheckpointCreate(directory, t('checkpoints.manualLabel'));
      workspace.notify(t('checkpoints.saved'));
      load();
    } catch (error) {
      workspace.notify(errorMessage(error), true);
    } finally {
      setBusy(false);
    }
  };
  const restore = async (cp: Checkpoint) => {
    setBusy(true);
    setConfirming(null);
    try {
      const done = await api.gitCheckpointRestore(
        directory,
        cp.id,
        t('checkpoints.beforeRestoreLabel', { label: cp.label }),
      );
      workspace.notify(t('checkpoints.restored', { count: done.removed }));
      load();
      onRestored();
    } catch (error) {
      workspace.notify(errorMessage(error), true);
    } finally {
      setBusy(false);
    }
  };

  if (failed) return <p className="changes-note">{failed}</p>;
  if (!list) return <p className="changes-note">{t('changes.loading')}</p>;
  const now = Date.now();
  return (
    <div className="checkpoints">
      <div className="checkpoints-bar">
        <p>{t('checkpoints.note')}</p>
        <button
          type="button"
          className="button button-quiet"
          disabled={busy}
          onClick={() => void save()}
        >
          <Save size={13} />
          {t('checkpoints.save')}
        </button>
      </div>
      {list.length === 0 ? (
        <p className="changes-note">{t('checkpoints.none')}</p>
      ) : (
        <ul className="checkpoint-list">
          {list.map((cp) => (
            <li key={cp.id} className="checkpoint">
              <div className="checkpoint-text">
                <bdi>{cp.label}</bdi>
                <small title={new Date(cp.at * 1000).toLocaleString()}>
                  {timeAgo(cp.at, now, currentLanguage())}
                </small>
              </div>
              {confirming === cp.id ? (
                <div className="checkpoint-confirm" role="group">
                  <span>{t('checkpoints.confirm')}</span>
                  <button
                    type="button"
                    className="button button-primary"
                    disabled={busy}
                    onClick={() => void restore(cp)}
                  >
                    {t('checkpoints.restore')}
                  </button>
                  <button
                    type="button"
                    className="button button-quiet"
                    onClick={() => setConfirming(null)}
                  >
                    {t('checkpoints.cancel')}
                  </button>
                </div>
              ) : (
                <button
                  type="button"
                  className="button button-quiet"
                  disabled={busy}
                  onClick={() => setConfirming(cp.id)}
                >
                  {t('checkpoints.restore')}
                </button>
              )}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

export interface RepoChanges {
  changes: Changes | null;
  directory: string | null;
  remote: boolean;
  refresh: () => Promise<void>;
}

/**
 * The changes of the active tab's repository, read every few seconds while
 * the terminal is in view and when a command ends: the panel opens by itself
 * when there are some, so they are read even while it is closed.
 */
export function useRepoChanges(
  session: Session | null,
  active: boolean,
): RepoChanges {
  const { commandStates } = useWorkspace();
  const [changes, setChanges] = useState<Changes | null>(null);
  const reading = useRef(false);
  const remote = session ? isSsh(session.shell) || isWsl(session.shell) : false;
  const directory = session ? (session.cwd ?? session.directory) : null;
  const command = session ? commandStates[session.id]?.state : undefined;

  const refresh = useCallback(async () => {
    if (!directory || remote || reading.current) return;
    reading.current = true;
    try {
      setChanges(await api.gitChanges(directory));
    } catch {
      setChanges({ kind: 'unavailable' });
    } finally {
      reading.current = false;
    }
  }, [directory, remote]);

  // A new folder starts empty.
  useEffect(() => setChanges(null), [directory]);

  useEffect(() => {
    if (!active) return;
    void refresh();
    const timer = window.setInterval(() => {
      if (document.visibilityState === 'visible') void refresh();
    }, CHANGES_EVERY_MS);
    return () => window.clearInterval(timer);
  }, [refresh, command, active]);

  return { changes, directory, remote, refresh };
}

/** What the changed files are now: the panel opens again when it differs
 * from what was dismissed. Empty when there are none. */
export function changesKey(changes: Changes | null): string {
  if (changes?.kind !== 'repo' || changes.files.length === 0) return '';
  return `${changes.root}\n${changes.files
    .map((f) => `${f.status}:${f.path}:${f.added ?? ''}:${f.removed ?? ''}`)
    .join('\n')}`;
}

/** The title-bar button: how many files changed, and opens the panel. */
export function ChangesButton({
  changes,
  shown,
  onClick,
}: {
  changes: Changes | null;
  shown: boolean;
  onClick: () => void;
}) {
  const count =
    changes?.kind === 'repo' ? changes.files.length + changes.more : 0;
  return (
    <button
      type="button"
      className={`title-pill changes-toggle ${shown ? 'pressed' : ''} ${count ? 'has-count' : ''}`}
      aria-pressed={shown}
      aria-label={shown ? t('changes.hide') : t('changes.show')}
      title={
        count
          ? `${t('changes.title')} · ${t('changes.files', { count })}`
          : shown
            ? t('changes.hide')
            : t('changes.show')
      }
      onClick={onClick}
    >
      <FileDiffIcon size={16} strokeWidth={1.8} />
      <span>{t('changes.title')}</span>
      {count ? <span className="title-pill-count">{count}</span> : null}
    </button>
  );
}

/**
 * Files changed in the active tab's repository, over the top right of the
 * terminal. Read from git, so it shows the work of any agent or command.
 */
export default function ChangesPanel({
  session,
  repo,
  onHide,
}: {
  session: Session | null;
  repo: RepoChanges;
  onHide: () => void;
}) {
  const { changes, directory, remote, refresh } = repo;
  const [open, setOpen] = useState<ChangedFile | null>(null);
  const [diff, setDiff] = useState<FileDiff | null | 'loading'>(null);
  const [history, setHistory] = useState(false);

  // A new folder starts from the list.
  useEffect(() => setOpen(null), [directory]);

  // The open file's diff follows the list.
  useEffect(() => {
    if (!open || !directory) {
      setDiff(null);
      return;
    }
    let current = true;
    setDiff((previous) => previous ?? 'loading');
    api
      .gitFileDiff(directory, open.path, open.from, open.status === 'untracked')
      .then((next) => current && setDiff(next))
      .catch(() => current && setDiff(null));
    return () => {
      current = false;
    };
  }, [open, directory, changes]);

  // The open file left the list: it was committed or reverted.
  useEffect(() => {
    if (open && changes?.kind === 'repo') {
      if (!changes.files.some((f) => f.path === open.path)) setOpen(null);
    }
  }, [changes, open]);

  let body;
  if (!session) {
    body = <p className="changes-note">{t('changes.noSession')}</p>;
  } else if (remote) {
    body = <p className="changes-note">{t('changes.remote')}</p>;
  } else if (!changes) {
    body = <p className="changes-note">{t('changes.loading')}</p>;
  } else if (changes.kind === 'notRepo') {
    body = <p className="changes-note">{t('changes.notRepo')}</p>;
  } else if (changes.kind === 'elevated') {
    body = <p className="changes-note">{t('changes.elevated')}</p>;
  } else if (changes.kind === 'unavailable') {
    body = <p className="changes-note">{t('changes.unavailable')}</p>;
  } else if (history && directory) {
    body = (
      <Checkpoints
        directory={directory}
        onRestored={() => {
          setOpen(null);
          void refresh();
        }}
      />
    );
  } else if (open) {
    body =
      diff === 'loading' ? (
        <p className="changes-note">{t('changes.loading')}</p>
      ) : diff ? (
        <DiffView diff={diff} />
      ) : (
        <p className="changes-note">{t('changes.unavailable')}</p>
      );
  } else if (changes.files.length === 0) {
    body = <p className="changes-note">{t('changes.clean')}</p>;
  } else {
    body = (
      <>
        <ul className="changes-files">
          {changes.files.map((file) => (
            <FileRow
              key={file.path}
              file={file}
              onOpen={(f) => {
                setDiff(null);
                setOpen(f);
              }}
            />
          ))}
        </ul>
        {changes.more > 0 ? (
          <p className="changes-note">
            {t('changes.more', { count: changes.more })}
          </p>
        ) : null}
      </>
    );
  }

  const listed = changes?.kind === 'repo' ? changes : null;
  return (
    <aside className="changes-panel" aria-label={t('changes.title')}>
      <header className="changes-head">
        {open && !history ? (
          <IconButton label={t('changes.back')} onClick={() => setOpen(null)}>
            <ArrowLeft size={14} className="flip-rtl" />
          </IconButton>
        ) : null}
        <div className="changes-title">
          {history ? (
            <strong>{t('checkpoints.title')}</strong>
          ) : open ? (
            <bdi dir="ltr">{open.path}</bdi>
          ) : (
            <>
              <strong>{t('changes.title')}</strong>
              {listed ? (
                <small>
                  <bdi dir="ltr">{listed.branch}</bdi>
                  {' · '}
                  {t('changes.files', {
                    count: listed.files.length + listed.more,
                  })}
                </small>
              ) : null}
            </>
          )}
        </div>
        {listed ? (
          <IconButton
            className={history ? 'pressed' : ''}
            label={history ? t('changes.title') : t('checkpoints.title')}
            aria-pressed={history}
            onClick={() => setHistory((h) => !h)}
          >
            <History size={14} />
          </IconButton>
        ) : null}
        <IconButton label={t('changes.refresh')} onClick={() => void refresh()}>
          <RefreshCw size={13} />
        </IconButton>
        <IconButton label={t('changes.hide')} onClick={onHide}>
          <X size={14} />
        </IconButton>
      </header>
      <div className="changes-body">{body}</div>
    </aside>
  );
}
