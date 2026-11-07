import { useEffect, useState } from 'react';
import { RefreshCw } from 'lucide-react';
import { api, desktop, errorMessage } from '../api';
import { about, openSourceLibraries } from '../about';
import { useWorkspace, workspace } from '../workspace';
import { BrandMark, Modal, Switch } from './ui';

function ExternalLink({ url, children }: { url: string; children: string }) {
  return (
    <a
      href={url}
      onClick={(event) => {
        event.preventDefault();
        api
          .openUrl(url)
          .catch((error) => workspace.notify(errorMessage(error), true));
      }}
    >
      {children}
    </a>
  );
}

/** Finds, shows and installs a signed update. Nothing installs without a click. */
function UpdateSection() {
  const { settings, sessions, update, info } = useWorkspace();
  const [status, setStatus] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [confirming, setConfirming] = useState(false);
  const [lastCheck, setLastCheck] = useState<number | null>(null);
  useEffect(() => {
    api.lastUpdateCheck().then(setLastCheck, () => undefined);
  }, []);
  const running = sessions.filter((s) => s.status === 'running');
  async function check() {
    setBusy(true);
    setError(null);
    setStatus('Checking…');
    try {
      const found = await api.checkForUpdates();
      workspace.setUpdate(found);
      void api.lastUpdateCheck().then(setLastCheck, () => undefined);
      setStatus(
        found ? null : `You have the latest version, ${info?.version}.`,
      );
    } catch (e) {
      setStatus(null);
      setError(errorMessage(e));
    }
    setBusy(false);
  }
  async function install() {
    setConfirming(false);
    setBusy(true);
    setError(null);
    setStatus('Downloading and verifying the update…');
    try {
      await api.downloadUpdate();
      setStatus('Starting the installer…');
      await api.installUpdate();
    } catch (e) {
      setStatus(null);
      setError(errorMessage(e));
      setBusy(false);
    }
  }
  return (
    <section className="settings-block">
      <h2 className="block-title">Updates</h2>
      <div className="settings-list">
        <div className="settings-row settings-control">
          <div>
            <h3>Automatic update checks</h3>
            <p>
              Look for a new version once a day when the app starts. Updates are
              never installed without asking you.
            </p>
          </div>
          <Switch
            label="Automatic update checks"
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
              {update ? `Version ${update.version} is available` : 'Version'}
            </h3>
            <p role="status">
              {status ?? (update ? '' : `This is version ${info?.version}.`)}
            </p>
            <p>
              {lastCheck
                ? `Last checked ${new Date(lastCheck * 1000).toLocaleString()}.`
                : 'Not checked yet.'}
            </p>
            {update?.notes ? (
              <pre className="update-notes">{update.notes}</pre>
            ) : null}
          </div>
          {update ? (
            <button
              className="button button-primary"
              disabled={busy}
              onClick={() =>
                running.length ? setConfirming(true) : void install()
              }
            >
              Install and restart
            </button>
          ) : (
            <button
              className="button button-secondary"
              disabled={!desktop || busy}
              onClick={() => void check()}
            >
              <RefreshCw size={14} />
              Check for updates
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
          title="Install the update?"
          subtitle={`${running.length} active ${running.length === 1 ? 'process' : 'processes'} will stop.`}
          onClose={() => setConfirming(false)}
        >
          <div className="confirm-body">
            <p>These will stop, and OLUZA Shell will restart:</p>
            <ul className="update-stops">
              {running.map((session) => (
                <li key={session.id}>{session.name}</li>
              ))}
            </ul>
          </div>
          <div className="form-footer">
            <button
              className="button button-secondary"
              onClick={() => setConfirming(false)}
            >
              Keep working
            </button>
            <button
              className="button button-danger"
              onClick={() => void install()}
            >
              Install and restart
            </button>
          </div>
        </Modal>
      ) : null}
    </section>
  );
}

export default function AboutPage() {
  const { info } = useWorkspace();
  const version = info?.version ?? '0.1.0';
  return (
    <div className="page-scroll">
      <div className="page-container settings-container">
        <header className="page-head">
          <div className="page-title">
            <div>
              <h1>About &amp; Updates</h1>
              <p>
                The version you run, how to update it, and who makes{' '}
                {about.appName}.
              </p>
            </div>
          </div>
        </header>

        <section className="settings-block">
          <h2 className="block-title">About</h2>
          <div className="about-card">
            <BrandMark size={64} striped />
            <div className="about-name">
              <strong>{about.appName}</strong>
              <span>by {about.company}</span>
            </div>
            <dl className="about-facts">
              <div>
                <dt>Version</dt>
                <dd>{version}</dd>
              </div>
              <div>
                <dt>Developer</dt>
                <dd>{about.developer}</dd>
              </div>
              <div>
                <dt>Company</dt>
                <dd>{about.company}</dd>
              </div>
              <div>
                <dt>Terminal engine</dt>
                <dd>Windows ConPTY, Rust and xterm.js</dd>
              </div>
            </dl>
          </div>
        </section>

        <UpdateSection />

        <section className="settings-block">
          <h2 className="block-title">Links</h2>
          <ul className="about-links">
            <li>
              <ExternalLink url={about.releasesUrl}>Releases</ExternalLink>
              <span>{about.releasesUrl}</span>
            </li>
            <li>
              <ExternalLink url={about.securityUrl}>
                Report a security issue
              </ExternalLink>
              <span>{about.securityUrl}</span>
            </li>
          </ul>
        </section>

        <section className="settings-block">
          <h2 className="block-title">License and credits</h2>
          <p className="about-text">{about.license}</p>
          <p className="about-text">{about.licenseNote}</p>
          <ul className="about-credits">
            {about.credits.map((credit) => (
              <li key={credit.name}>
                <strong>{credit.name}</strong>
                <span>{credit.detail}</span>
              </li>
            ))}
          </ul>
        </section>

        <section className="settings-block">
          <h2 className="block-title">Open-source libraries</h2>
          <ul className="about-libraries" aria-label="Open-source libraries">
            {openSourceLibraries.map((library) => (
              <li key={`${library.kind}-${library.name}`}>
                <strong>{library.name}</strong>
                <span>{library.version}</span>
                <em>{library.license}</em>
              </li>
            ))}
          </ul>
        </section>
      </div>
    </div>
  );
}
