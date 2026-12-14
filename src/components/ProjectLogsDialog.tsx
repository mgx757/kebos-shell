import { useEffect, useState } from 'react';
import { FileText, FolderOpen, LoaderCircle, Play } from 'lucide-react';
import { api, desktop, errorMessage } from '../api';
import { shellLabel } from '../types';
import type { Project, ProjectLogRun, Session } from '../types';
import { workspace } from '../workspace';
import { Badge, Modal, ShellIcon } from './ui';
import TerminalView from './TerminalView';
import { formatDateTime, t } from '../i18n';

function formatDuration(seconds: number) {
  if (seconds < 60) return t('time.seconds', { seconds });
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60)
    return t('time.minutesSeconds', {
      minutes,
      seconds: String(seconds % 60).padStart(2, '0'),
    });
  return t('time.hoursMinutesShort', {
    hours: Math.floor(minutes / 60),
    minutes: String(minutes % 60).padStart(2, '0'),
  });
}

function runLabel(run: ProjectLogRun) {
  const started = formatDateTime(new Date(run.startedAt * 1000));
  if (run.interrupted) return t('logs.runInterrupted', { started });
  if (run.endedAt === null) return t('logs.runInProgress', { started });
  return t('logs.runEnded', {
    started,
    duration: formatDuration(Math.max(0, run.endedAt - run.startedAt)),
    code: run.exitCode ?? '—',
  });
}

function runNote(run: ProjectLogRun) {
  if (run.interrupted) return t('logs.interruptedNote');
  const code = t('logs.savedNote', {
    code: run.exitCode ?? t('terminal.unknownCode'),
  });
  return run.truncated ? t('logs.truncatedNote', { note: code }) : code;
}

export function LogsDialog({
  project,
  session,
  onClose,
}: {
  project: Project;
  session: Session | undefined;
  onClose: () => void;
}) {
  const [runs, setRuns] = useState<ProjectLogRun[]>([]);
  const [choice, setChoice] = useState('current');
  const [saved, setSaved] = useState<{
    logId: string;
    text: string;
    error?: string;
  } | null>(null);
  const sessionId = session?.id;
  const status = session?.status;
  useEffect(() => {
    let cancelled = false;
    const load = () =>
      api
        .listProjectLogs(project.id)
        .then((list) => {
          if (!cancelled) setRuns(list);
        })
        .catch(() => {});
    void load();
    // A run's metadata is finished a moment after its process exits.
    const retry = setTimeout(() => void load(), 900);
    return () => {
      cancelled = true;
      clearTimeout(retry);
    };
  }, [project.id, sessionId, status]);
  // The current run is shown live, not from its file.
  const past = runs.filter(
    (run) => !sessionId || !run.logId.endsWith(sessionId),
  );
  const selected =
    choice === 'current' && session
      ? 'current'
      : past.some((run) => run.logId === choice)
        ? choice
        : session
          ? 'current'
          : (past[0]?.logId ?? null);
  const selectedRun = past.find((run) => run.logId === selected);
  const selectedLogId = selectedRun?.logId;
  useEffect(() => {
    if (!selectedLogId) return;
    let cancelled = false;
    api
      .readProjectLog(project.id, selectedLogId)
      .then((contents) => {
        if (cancelled) return;
        setSaved({
          logId: selectedLogId,
          text: contents.truncatedHead
            ? `\x1b[90m[${t('logs.tail')}]\x1b[0m\r\n${contents.text}`
            : contents.text,
        });
      })
      .catch((error) => {
        if (!cancelled)
          setSaved({
            logId: selectedLogId,
            text: '',
            error: errorMessage(error),
          });
      });
    return () => {
      cancelled = true;
    };
  }, [project.id, selectedLogId]);
  const replaySession: Session | null = selectedRun
    ? {
        id: selectedRun.logId,
        name: project.name,
        shell: selectedRun.shell,
        directory: project.directory,
        permission: 'user',
        status: 'exited',
        pid: null,
        projectId: project.id,
        startedAt: selectedRun.startedAt,
        exitCode: selectedRun.exitCode,
        containment: 'job',
        restartCount: 0,
        restartState: 'idle',
        restartAt: null,
      }
    : null;
  async function openFolder() {
    try {
      await api.openProjectLogFolder(project.id);
    } catch (error) {
      workspace.notify(errorMessage(error), true);
    }
  }
  return (
    <Modal
      wide
      title={t('logs.title', { name: project.name })}
      subtitle={project.command}
      onClose={onClose}
    >
      <div className="log-toolbar">
        <span>
          <ShellIcon small shell={project.shell} />
          {shellLabel(project.shell)}
          {session || past.length ? (
            <select
              className="log-picker"
              aria-label={t('logs.run')}
              value={selected ?? ''}
              onChange={(event) => setChoice(event.target.value)}
            >
              {session ? (
                <option value="current">{t('logs.current')}</option>
              ) : null}
              {past.map((run) => (
                <option value={run.logId} key={run.logId}>
                  {runLabel(run)}
                </option>
              ))}
            </select>
          ) : null}
        </span>
        <span>
          {session ? (
            <Badge tone={session.status === 'running' ? 'success' : 'neutral'}>
              <i />
              {session.status === 'running'
                ? t('status.running')
                : t('status.stopped')}
            </Badge>
          ) : (
            <Badge>{t('logs.noRuns')}</Badge>
          )}
          <button
            className="button button-secondary"
            disabled={!desktop}
            onClick={() => void openFolder()}
          >
            <FolderOpen size={14} />
            {t('logs.openFolder')}
          </button>
        </span>
      </div>
      <div className="logs-container">
        {selected === 'current' && session ? (
          <TerminalView key={session.id} session={session} shown readOnly />
        ) : selectedRun && replaySession ? (
          saved?.logId === selectedRun.logId ? (
            saved.error ? (
              <div className="empty-state compact">
                <FileText size={28} />
                <h2>{t('logs.openFailed')}</h2>
                <p>{saved.error}</p>
              </div>
            ) : (
              <TerminalView
                key={selectedRun.logId}
                session={replaySession}
                shown
                readOnly
                replay={saved.text}
                note={runNote(selectedRun)}
              />
            )
          ) : (
            <div className="empty-state compact">
              <LoaderCircle size={22} className="spin" />
              <p>{t('logs.loading')}</p>
            </div>
          )
        ) : (
          <div className="empty-state compact">
            <FileText size={28} />
            <h2>{t('logs.emptyTitle')}</h2>
            <p>{t('logs.emptyBody')}</p>
            <button
              className="button button-primary"
              disabled={!desktop}
              onClick={() => void workspace.projectAction(project.id, 'start')}
            >
              <Play size={14} />
              {t('projects.start')}
            </button>
          </div>
        )}
      </div>
      <div className="modal-note">{t('logs.note')}</div>
    </Modal>
  );
}
