import { useState } from 'react';
import {
  Bot,
  ExternalLink,
  FileText,
  LoaderCircle,
  Play,
  RotateCw,
} from 'lucide-react';
import { api, desktop, errorMessage } from '../api';
import { KECODE_SERVICE_ID } from '../types';
import type { KecodeState, Project } from '../types';
import { useWorkspace, workspace } from '../workspace';
import { t } from '../i18n';
import { LogsDialog } from './ProjectsPage';

const DOT: Record<KecodeState, string> = {
  stopped: 'offline',
  starting: 'starting',
  ready: '',
  failed: 'failed',
};

/** The kecode page. It stays mounted once opened, hidden while another page
 * shows, so kecode's messages (the badge) keep arriving. */
export default function KecodePage({ shown }: { shown: boolean }) {
  const state = useWorkspace();
  const status = state.kecode;
  const [busy, setBusy] = useState(false);
  const [logs, setLogs] = useState(false);
  const session = state.sessions.find((s) => s.projectId === KECODE_SERVICE_ID);

  async function run(action: () => Promise<unknown>) {
    setBusy(true);
    try {
      await action();
    } catch (error) {
      workspace.notify(errorMessage(error), true);
    } finally {
      setBusy(false);
    }
  }

  function openSettings() {
    workspace.navigate('settings');
    setTimeout(
      () =>
        document
          .getElementById('setting-kecode-folder')
          ?.scrollIntoView({ block: 'center' }),
      80,
    );
  }

  const current = status?.state ?? 'stopped';
  const origin = status?.url ?? state.settings.kecode.url;
  const frameUrl = state.kecodeUrl ?? `${origin}/`;
  const logProject: Project = {
    id: KECODE_SERVICE_ID,
    name: 'kecode',
    directory: status?.folder ?? '',
    command: 'node scripts/dev.mjs',
    shell: 'cmd',
    restart: 'on-failure',
    env: [],
    loadProfile: false,
    alertOnCrash: false,
    alertCpuPercent: null,
    alertMemoryMb: null,
  };

  let body;
  if (status && !status.configured) {
    body = (
      <div className="empty-state">
        <Bot size={28} aria-hidden="true" />
        <h2>{t('kecode.notSetUpTitle')}</h2>
        <p>{t('kecode.notSetUpBody')}</p>
        <button className="button" onClick={openSettings}>
          {t('kecode.openSettings')}
        </button>
      </div>
    );
  } else if (current === 'ready') {
    body = (
      <iframe
        key={state.kecodeOpens}
        className="kecode-frame"
        title={t('kecode.frameTitle')}
        src={frameUrl}
        sandbox="allow-scripts allow-same-origin allow-forms allow-popups"
        allow=""
        referrerPolicy="no-referrer"
      />
    );
  } else if (current === 'starting') {
    body = (
      <div className="empty-state" role="status">
        <LoaderCircle size={28} className="spin" aria-hidden="true" />
        <h2>{t('kecode.startingTitle')}</h2>
        <p>{t('kecode.startingBody')}</p>
      </div>
    );
  } else {
    body = (
      <div className="empty-state">
        <Bot size={28} aria-hidden="true" />
        <h2>
          {current === 'failed'
            ? t('kecode.failedTitle')
            : t('kecode.stoppedTitle')}
        </h2>
        <p>{status?.lastError ?? t('kecode.stoppedBody')}</p>
        <p className="kecode-status-line">
          <i className={`status-dot ${DOT[current]}`} aria-hidden="true" />
          {t(`kecode.status.${current}`)}
        </p>
        <button
          className="button button-start"
          disabled={busy || !desktop}
          onClick={() => void run(() => api.startKecode())}
        >
          {busy ? (
            <LoaderCircle size={13} className="spin" />
          ) : (
            <Play size={12} fill="currentColor" />
          )}
          {t('kecode.start')}
        </button>
      </div>
    );
  }

  return (
    <div
      className={`kecode-page ${!shown ? 'page-hidden' : ''}`}
      aria-hidden={!shown}
    >
      {status?.configured ? (
        <div
          className="kecode-bar"
          role="toolbar"
          aria-label={t('kecode.barLabel')}
        >
          <span className="kecode-status">
            <i className={`status-dot ${DOT[current]}`} aria-hidden="true" />
            {t(`kecode.status.${current}`)}
          </span>
          <span className="spacer" />
          <button
            className="button button-quiet"
            disabled={busy || !desktop}
            onClick={() => void run(() => api.restartKecode())}
          >
            <RotateCw size={14} />
            {t('kecode.restart')}
          </button>
          <button
            className="button button-quiet"
            disabled={!desktop || current !== 'ready'}
            onClick={() =>
              void api
                .openUrl(origin)
                .catch((error) => workspace.notify(errorMessage(error), true))
            }
          >
            <ExternalLink size={14} />
            {t('kecode.openInBrowser')}
          </button>
          <button className="button button-quiet" onClick={() => setLogs(true)}>
            <FileText size={14} />
            {t('kecode.logs')}
          </button>
        </div>
      ) : null}
      <div className="kecode-body">{body}</div>
      {logs ? (
        <LogsDialog
          project={logProject}
          session={session}
          onClose={() => setLogs(false)}
        />
      ) : null}
    </div>
  );
}

/** The kecode rail icon's marks: approvals waiting (amber badge), the activity
 * spinner while it works, and the "Waiting for you" dot when approvals arrived
 * while its page was out of sight. */
export function KecodeRailMark({
  pending,
  working,
  waiting,
}: {
  pending: number;
  working: boolean;
  waiting: boolean;
}) {
  return (
    <>
      {pending > 0 ? (
        <em
          className="rail-count rail-count-attention"
          role="img"
          aria-label={t('rail.kecodePending', { count: pending })}
        >
          {pending > 99 ? '99+' : pending}
        </em>
      ) : null}
      {working ? (
        <i
          className="rail-working command-running"
          role="img"
          aria-label={t('rail.kecodeWorking')}
        />
      ) : null}
      {waiting ? (
        <em
          className="rail-dot rail-dot-waiting"
          role="img"
          aria-label={t('command.waiting')}
        />
      ) : null}
    </>
  );
}
