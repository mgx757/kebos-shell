import { useState } from 'react';
import { open } from '@tauri-apps/plugin-dialog';
import {
  CheckCircle2,
  FileText,
  FolderOpen,
  HardDrive,
  Info,
  LockKeyhole,
  RefreshCw,
  ShieldOff,
} from 'lucide-react';
import { api, desktop, errorMessage } from '../api';
import type { Settings, Shell } from '../types';
import { shellChoices } from '../types';
import { useWorkspace, workspace } from '../workspace';
import { Badge, BrandMark, Modal, Switch } from './ui';

/** A number that saves as soon as it is in range, so changes apply live. */
function NumberSetting({
  id,
  value,
  min,
  max,
  step,
  onSave,
}: {
  id: string;
  value: number;
  min: number;
  max: number;
  step: number;
  onSave: (value: number) => void;
}) {
  const [draft, setDraft] = useState(String(value));
  const [editing, setEditing] = useState(false);
  return (
    <input
      id={id}
      className="setting-number"
      type="number"
      inputMode="numeric"
      min={min}
      max={max}
      step={step}
      value={editing ? draft : value}
      onFocus={() => {
        setDraft(String(value));
        setEditing(true);
      }}
      onChange={(event) => {
        setDraft(event.target.value);
        const next = Number(event.target.value);
        if (Number.isInteger(next) && next >= min && next <= max) onSave(next);
      }}
      onBlur={() => {
        setEditing(false);
        const next = Number(draft);
        // Out of range: the back end's message says what is allowed.
        if (draft !== '' && !(next >= min && next <= max)) onSave(next);
      }}
    />
  );
}

function TerminalSettings() {
  const { settings, shells } = useWorkspace();
  const [error, setError] = useState<string | null>(null);
  const [directory, setDirectory] = useState(settings.defaultDirectory);
  function save(patch: Partial<Settings>) {
    setError(null);
    workspace.saveSettings(patch).catch((e) => setError(errorMessage(e)));
  }
  async function browse() {
    try {
      const selected = await open({
        directory: true,
        multiple: false,
        title: 'Choose default directory',
      });
      if (typeof selected === 'string') {
        setDirectory(selected);
        save({ defaultDirectory: selected });
      }
    } catch (e) {
      setError(errorMessage(e));
    }
  }
  return (
    <section className="settings-block">
      <h2 className="block-title">Terminal</h2>
      <div className="settings-list">
        <div className="settings-row settings-control">
          <div>
            <h3>
              <label htmlFor="setting-font-size">Font size</label>
            </h3>
            <p>10 to 24. Applies to open terminals right away.</p>
          </div>
          <NumberSetting
            id="setting-font-size"
            value={settings.fontSize}
            min={10}
            max={24}
            step={1}
            onSave={(fontSize) => save({ fontSize })}
          />
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3>
              <label htmlFor="setting-scrollback">Scrollback</label>
            </h3>
            <p>1,000 to 100,000 lines. Applies to open terminals right away.</p>
          </div>
          <NumberSetting
            id="setting-scrollback"
            value={settings.scrollback}
            min={1000}
            max={100000}
            step={1000}
            onSave={(scrollback) => save({ scrollback })}
          />
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3>
              <label htmlFor="setting-shell">Default shell</label>
            </h3>
            <p>
              Opened at start-up and by Ctrl Shift T. Applies to new sessions.
            </p>
          </div>
          <select
            id="setting-shell"
            className="setting-select"
            value={settings.defaultShell}
            onChange={(event) =>
              save({ defaultShell: event.target.value as Shell })
            }
          >
            {shellChoices(shells, settings.defaultShell).map((shell) => (
              <option
                key={shell.id}
                value={shell.id}
                disabled={!shell.available}
              >
                {shell.available
                  ? shell.label
                  : `${shell.label} (Not installed)`}
              </option>
            ))}
          </select>
        </div>
        <div className="settings-row settings-control settings-stacked">
          <div>
            <h3>
              <label htmlFor="setting-directory">Default directory</label>
            </h3>
            <p>Where new sessions start. Leave empty for your home folder.</p>
          </div>
          <div className="input-with-button">
            <input
              id="setting-directory"
              className="mono"
              value={directory}
              onChange={(event) => setDirectory(event.target.value)}
              onBlur={() => {
                if (directory.trim() !== settings.defaultDirectory)
                  save({ defaultDirectory: directory.trim() });
              }}
              placeholder="Home folder"
            />
            <button
              className="button button-secondary"
              type="button"
              disabled={!desktop}
              onClick={() => void browse()}
            >
              <FolderOpen size={15} />
              Browse
            </button>
          </div>
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3>Load PowerShell profile</h3>
            <p>Run your profile script in new PowerShell sessions.</p>
          </div>
          <Switch
            label="Load PowerShell profile"
            checked={settings.loadPowershellProfile}
            onChange={(loadPowershellProfile) =>
              save({ loadPowershellProfile })
            }
          />
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3>Restore sessions</h3>
            <p>Reopen your tabs and layout the next time the app starts.</p>
          </div>
          <Switch
            label="Restore sessions"
            checked={settings.restoreSessions}
            onChange={(restoreSessions) => save({ restoreSessions })}
          />
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3>Show tool WSL distributions</h3>
            <p>
              Also list distributions that Podman, Docker Desktop and Rancher
              Desktop create for themselves.
            </p>
          </div>
          <Switch
            label="Show tool WSL distributions"
            checked={settings.showToolWslDistributions}
            onChange={(showToolWslDistributions) =>
              save({ showToolWslDistributions })
            }
          />
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3>Notifications</h3>
            <p>
              Show Windows notifications for project alerts. Each project sets
              its own rules.
            </p>
          </div>
          <Switch
            label="Notifications"
            checked={settings.notifications}
            onChange={(notifications) => save({ notifications })}
          />
        </div>
      </div>
      {error ? (
        <div className="inline-error settings-error" role="alert">
          {error}
        </div>
      ) : null}
    </section>
  );
}

/** Finds, shows and installs a signed update. Nothing installs without a click. */
function UpdateSettings() {
  const { settings, sessions, update, info } = useWorkspace();
  const [status, setStatus] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [confirming, setConfirming] = useState(false);
  const running = sessions.filter((s) => s.status === 'running');
  async function check() {
    setBusy(true);
    setError(null);
    setStatus('Checking…');
    try {
      const found = await api.checkForUpdates();
      workspace.setUpdate(found);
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

export default function SettingsPage() {
  const { info } = useWorkspace();
  const version = info?.version ?? '0.1.0';
  async function openDiagnostics() {
    try {
      await api.openDiagnosticsFolder();
    } catch (error) {
      workspace.notify(errorMessage(error), true);
    }
  }
  return (
    <div className="page-scroll">
      <div className="page-container settings-container">
        <header className="page-head">
          <div className="page-title">
            <div>
              <h1>Settings &amp; Security</h1>
              <p>
                What your shells are allowed to do, and where OLUZA Shell keeps
                its data.
              </p>
            </div>
          </div>
        </header>

        <TerminalSettings />

        <section className="settings-block">
          <h2 className="block-title">Session permissions</h2>
          <div className="settings-list">
            <div className="settings-row">
              <span className="setting-icon ok">
                <CheckCircle2 size={18} />
              </span>
              <div>
                <h3>
                  {info?.elevated
                    ? 'Inherited administrator privileges'
                    : 'Standard user'}
                </h3>
                <p>
                  {info?.elevated
                    ? 'This app was launched elevated. Child processes inherit its administrator token.'
                    : 'Sessions inherit the current Windows account token. Nothing is elevated automatically.'}
                </p>
              </div>
              <Badge tone={info?.elevated ? 'warning' : 'success'}>
                {info?.elevated ? 'Elevated app' : 'Active'}
              </Badge>
            </div>
            <div className="settings-row">
              <span className="setting-icon">
                <LockKeyhole size={18} />
              </span>
              <div>
                <h3>Administrator sessions</h3>
                <p>
                  Choose “Administrator” in the new session menu. Each one asks
                  for Windows UAC approval and its process token is verified.
                </p>
              </div>
              <Badge tone="accent">Available with UAC</Badge>
            </div>
            <div className="settings-row">
              <span className="setting-icon muted">
                <ShieldOff size={18} />
              </span>
              <div>
                <h3>Sandbox &amp; process isolation</h3>
                <p>
                  AppContainer and restricted tokens are not implemented yet.
                  Every session runs in a Windows Job Object, so closing or
                  stopping it ends everything it started; this is cleanup, not a
                  security boundary.
                </p>
              </div>
              <Badge>Not available</Badge>
            </div>
          </div>
          <div className="callout">
            <Info size={18} />
            <p>
              A working directory sets where a shell starts — it doesn’t limit
              which files a command can reach. Commands run with the permissions
              of their Windows process, and administrator sessions run in a
              separate elevated host. Only run commands and projects you trust.
            </p>
          </div>
        </section>

        <section className="settings-block">
          <h2 className="block-title">Local storage</h2>
          <div className="storage-card">
            <HardDrive size={20} />
            <div>
              <strong>Project definitions</strong>
              <p>Saved on this device, in your Windows app data folder.</p>
              <code>
                {info?.storagePath ??
                  '%APPDATA%\\com.oluza.shell\\projects.json'}
              </code>
            </div>
          </div>
          <div className="storage-card">
            <HardDrive size={20} />
            <div>
              <strong>Saved project logs</strong>
              <p>
                Project runs are saved next to the project definitions, in a
                logs folder per project: the last 20 runs, up to 20 MiB each and
                200 MiB per project. Removing a project deletes its logs.
                Interactive terminal sessions are never written to disk.
              </p>
            </div>
          </div>
          <div className="storage-card">
            <FileText size={20} />
            <div>
              <strong>Diagnostics log</strong>
              <p>
                App events and errors, one file per day for the last 7 days, to
                help find what went wrong. It never contains terminal input or
                output, project commands or environment variables.
              </p>
              <button
                className="button button-secondary"
                disabled={!desktop}
                onClick={() => void openDiagnostics()}
              >
                <FolderOpen size={14} />
                Open diagnostics folder
              </button>
            </div>
          </div>
          <p className="page-note">
            Each process also keeps up to 512 KiB of output in memory. Running
            sessions and terminal output are cleared when the app closes;
            project definitions and saved project logs are kept.
          </p>
          {info?.storageError ? (
            <div className="inline-error" role="alert">
              {info.storageError}
            </div>
          ) : null}
          {info?.settingsError ? (
            <div className="inline-error" role="alert">
              {info.settingsError}
            </div>
          ) : null}
        </section>

        <UpdateSettings />

        <section className="settings-block">
          <h2 className="block-title">About</h2>
          <div className="about-card">
            <BrandMark size={64} striped />
            <div className="about-name">
              <strong>OLUZA Shell</strong>
              <span>by OLUZA Digital</span>
            </div>
            <dl className="about-facts">
              <div>
                <dt>Version</dt>
                <dd>{version}</dd>
              </div>
              <div>
                <dt>Terminal engine</dt>
                <dd>Windows ConPTY, Rust and xterm.js</dd>
              </div>
              <div>
                <dt>Appearance</dt>
                <dd>Ink</dd>
              </div>
              <div>
                <dt>Language</dt>
                <dd>English</dd>
              </div>
            </dl>
          </div>
        </section>
      </div>
    </div>
  );
}
