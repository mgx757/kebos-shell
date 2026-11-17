import { useEffect, useState } from 'react';
import { RefreshCw } from 'lucide-react';
import { api, desktop, errorMessage } from '../api';
import type { Session } from '../types';
import { about } from '../about';
import { useWorkspace, workspace } from '../workspace';
import { BrandMark, Modal, Switch } from './ui';
import { formatDateTime, t } from '../i18n';

/** Opens `url` in the default browser. A button, not a link: with no `href`,
 * a middle click or the context menu can't make the WebView open it itself. */
function ExternalLink({ url, children }: { url: string; children: string }) {
  return (
    <button
      type="button"
      className="link-button"
      title={url}
      onClick={() => {
        api
          .openUrl(url)
          .catch((error) => workspace.notify(errorMessage(error), true));
      }}
    >
      {children}
    </button>
  );
}

/** Finds, shows and installs a signed update. Nothing installs without a click. */
function UpdateSection() {
  const { settings, sessions, update, info, updateRequested } = useWorkspace();
  const [status, setStatus] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [confirming, setConfirming] = useState(false);
  const [lastCheck, setLastCheck] = useState<number | null>(null);
  /** Pinned sessions to stop first: their host locks the app's files. */
  const [pinned, setPinned] = useState<Session[]>([]);
  useEffect(() => {
    api.lastUpdateCheck().then(setLastCheck, () => undefined);
  }, []);
  const running = sessions.filter(
    (s) => s.status === 'running' && !pinned.some((p) => p.id === s.id),
  );
  /** Asks first whenever anything would stop, pinned sessions above all. */
  async function askFirst() {
    const found = desktop
      ? await api.listPinnedSessions().catch((): Session[] => [])
      : [];
    setPinned(found);
    const others = sessions.filter(
      (s) => s.status === 'running' && !found.some((p) => p.id === s.id),
    );
    if (found.length || others.length) setConfirming(true);
    else void install([]);
  }
  // The banner's Update now: the same path as the button, confirmation included.
  useEffect(() => {
    if (!updateRequested) return;
    workspace.clearUpdateRequest();
    if (update) void askFirst();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [updateRequested]);
  async function check() {
    setBusy(true);
    setError(null);
    setStatus(t('updates.checking'));
    try {
      const found = await api.checkForUpdates();
      workspace.setUpdate(found);
      void api.lastUpdateCheck().then(setLastCheck, () => undefined);
      setStatus(
        found ? null : t('updates.latest', { version: info?.version ?? '' }),
      );
    } catch (e) {
      setStatus(null);
      setError(errorMessage(e));
    }
    setBusy(false);
  }
  async function install(stop: Session[]) {
    setConfirming(false);
    setBusy(true);
    setError(null);
    setStatus(t('updates.downloading'));
    try {
      await api.downloadUpdate();
      // Only the pinned sessions the user just agreed to stop.
      if (stop.length) {
        setStatus(t('updates.stoppingPinned'));
        await api.stopPinnedSessions();
      }
      setStatus(t('updates.installing'));
      await api.installUpdate();
    } catch (e) {
      setStatus(null);
      setError(errorMessage(e));
      setBusy(false);
    }
  }
  return (
    <section className="settings-block">
      <h2 className="block-title">{t('updates.title')}</h2>
      <div className="settings-list">
        <div className="settings-row settings-control">
          <div>
            <h3>{t('updates.automatic')}</h3>
            <p>{t('updates.automaticNote')}</p>
          </div>
          <Switch
            label={t('updates.automatic')}
            checked={settings.automaticUpdates}
            onChange={(automaticUpdates) => {
              setError(null);
              workspace
                .saveSettings({ automaticUpdates })
                .catch((e) => setError(errorMessage(e)));
            }}
          />
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3>
              {update
                ? t('updates.versionAvailable', { version: update.version })
                : t('updates.version')}
            </h3>
            <p role="status">
              {status ??
                (update
                  ? ''
                  : t('updates.thisVersion', { version: info?.version ?? '' }))}
            </p>
            <p>
              {lastCheck
                ? t('updates.lastChecked', {
                    when: formatDateTime(new Date(lastCheck * 1000)),
                  })
                : t('updates.notChecked')}
            </p>
            {update?.notes ? (
              <pre className="update-notes" dir="auto">
                {update.notes}
              </pre>
            ) : null}
          </div>
          {update ? (
            <button
              className="button button-primary"
              disabled={busy}
              onClick={() => void askFirst()}
            >
              {t('updates.install')}
            </button>
          ) : (
            <button
              className="button button-secondary"
              disabled={!desktop || busy}
              onClick={() => void check()}
            >
              <RefreshCw size={14} />
              {t('updates.check')}
            </button>
          )}
        </div>
      </div>
      {error ? (
        <div className="inline-error settings-error" role="alert">
          {error}
        </div>
      ) : null}
      {confirming ? (
        <Modal
          title={t('updates.confirmTitle')}
          subtitle={t('updates.confirmSubtitle', {
            count: running.length + pinned.length,
          })}
          onClose={() => setConfirming(false)}
        >
          <div className="confirm-body">
            {running.length ? (
              <>
                <p>{t('updates.confirmBody')}</p>
                <ul className="update-stops">
                  {running.map((session) => (
                    <li key={session.id}>{session.name}</li>
                  ))}
                </ul>
              </>
            ) : null}
            {pinned.length ? (
              <>
                <p>{t('updates.pinnedBody')}</p>
                <ul className="update-stops">
                  {pinned.map((session) => (
                    <li key={session.id}>{session.name}</li>
                  ))}
                </ul>
              </>
            ) : null}
          </div>
          <div className="form-footer">
            <button
              className="button button-secondary"
              onClick={() => setConfirming(false)}
            >
              {t('quit.keep')}
            </button>
            <button
              className="button button-danger"
              onClick={() => void install(pinned)}
            >
              {t('updates.install')}
            </button>
          </div>
        </Modal>
      ) : null}
    </section>
  );
}

/** The bundled third-party notices, loaded when first opened. */
function NoticesModal({ onClose }: { onClose: () => void }) {
  const [text, setText] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    import('../THIRD-PARTY-NOTICES.txt?raw')
      .then((module) => live && setText(module.default))
      .catch(() => live && setText(t('about.thirdPartyFailed')));
    return () => {
      live = false;
    };
  }, []);
  return (
    <Modal wide title={t('about.thirdParty')} onClose={onClose}>
      <pre className="notices-text" dir="ltr" tabIndex={0}>
        {text ?? '…'}
      </pre>
    </Modal>
  );
}

export default function AboutPage() {
  const { info } = useWorkspace();
  const version = info?.version ?? '0.1.0';
  const [notices, setNotices] = useState(false);
  return (
    <div className="page-scroll">
      {notices ? <NoticesModal onClose={() => setNotices(false)} /> : null}
      <div className="page-container settings-container">
        <header className="page-head">
          <div className="page-title">
            <div>
              <h1>{t('about.title')}</h1>
              <p>{t('about.intro', { app: about.appName })}</p>
            </div>
          </div>
        </header>

        <section className="settings-block">
          <h2 className="block-title">{t('about.section')}</h2>
          <div className="about-card">
            <BrandMark size={64} striped />
            <div className="about-name">
              <strong>{about.appName}</strong>
              <span>{t('about.by', { company: about.company })}</span>
            </div>
            <dl className="about-facts">
              <div>
                <dt>{t('updates.version')}</dt>
                <dd dir="ltr">{version}</dd>
              </div>
              <div>
                <dt>{t('about.developer')}</dt>
                <dd>{about.developer}</dd>
              </div>
              <div>
                <dt>{t('about.company')}</dt>
                <dd>{about.company}</dd>
              </div>
            </dl>
          </div>
        </section>

        <UpdateSection />

        <section className="settings-block">
          <h2 className="block-title">{t('about.links')}</h2>
          <ul className="about-links">
            <li>
              <ExternalLink url={about.releasesUrl}>
                {t('about.releases')}
              </ExternalLink>
              <span dir="ltr">{about.releasesUrl}</span>
            </li>
            <li>
              <ExternalLink url={about.securityUrl}>
                {t('about.security')}
              </ExternalLink>
              <span dir="ltr">{about.securityUrl}</span>
            </li>
          </ul>
        </section>

        <section className="settings-block">
          <h2 className="block-title">{t('about.license')}</h2>
          <p className="about-text">
            {t('about.copyright', { company: about.company })}
          </p>
          <p className="about-text">
            {t('about.licenseNote', { app: about.appName })}
          </p>
          <p className="about-text">
            <button
              type="button"
              className="link-button"
              onClick={() => setNotices(true)}
            >
              {t('about.thirdParty')}
            </button>
          </p>
          <ul className="about-credits">
            {about.credits.map((credit) => (
              <li key={credit.name}>
                <strong>{credit.name}</strong>
                <span>{t(credit.detail)}</span>
              </li>
            ))}
          </ul>
        </section>
      </div>
    </div>
  );
}
