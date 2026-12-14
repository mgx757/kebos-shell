import { useCallback, useEffect, useRef, useState } from 'react';
import { ArrowLeft, RefreshCw, X } from 'lucide-react';
import { api } from '../api';
import { t } from '../i18n';
import type {
  ChangedFile,
  Changes,
  FileDiff,
  FileStatus,
  Session,
} from '../types';
import { isSsh, isWsl } from '../types';
import { useWorkspace } from '../workspace';
import { IconButton } from './ui';
import { diffLines, splitPath } from '../changes';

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

function FileRow({
  file,
  onOpen,
}: {
  file: ChangedFile;
  onOpen: (file: ChangedFile) => void;
}) {
  const [folder, name] = splitPath(file.path);
  return (
    <li>
      <button
        type="button"
        className="changes-file"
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

function DiffView({ diff }: { diff: FileDiff }) {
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

/**
 * Files changed in the active tab's repository, over the top right of the
 * terminal. Read from git, so it shows the work of any agent or command.
 */
export default function ChangesPanel({
  session,
  onHide,
}: {
  session: Session | null;
  onHide: () => void;
}) {
  const { commandStates } = useWorkspace();
  const [changes, setChanges] = useState<Changes | null>(null);
  const [open, setOpen] = useState<ChangedFile | null>(null);
  const [diff, setDiff] = useState<FileDiff | null | 'loading'>(null);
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

  // A new folder starts from the list.
  useEffect(() => {
    setChanges(null);
    setOpen(null);
  }, [directory]);

  useEffect(() => {
    void refresh();
    const timer = window.setInterval(() => {
      if (document.visibilityState === 'visible') void refresh();
    }, CHANGES_EVERY_MS);
    return () => window.clearInterval(timer);
  }, [refresh, command]);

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

  const repo = changes?.kind === 'repo' ? changes : null;
  return (
    <aside className="changes-panel" aria-label={t('changes.title')}>
      <header className="changes-head">
        {open ? (
          <IconButton label={t('changes.back')} onClick={() => setOpen(null)}>
            <ArrowLeft size={14} className="flip-rtl" />
          </IconButton>
        ) : null}
        <div className="changes-title">
          {open ? (
            <bdi dir="ltr">{open.path}</bdi>
          ) : (
            <>
              <strong>{t('changes.title')}</strong>
              {repo ? (
                <small>
                  <bdi dir="ltr">{repo.branch}</bdi>
                  {' · '}
                  {t('changes.files', {
                    count: repo.files.length + repo.more,
                  })}
                </small>
              ) : null}
            </>
          )}
        </div>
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
