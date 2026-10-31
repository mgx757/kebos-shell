import {
  CheckCircle2,
  FileText,
  FolderOpen,
  HardDrive,
  Info,
  LockKeyhole,
  ShieldOff,
} from 'lucide-react';
import { api, desktop, errorMessage } from '../api';
import { useWorkspace, workspace } from '../workspace';
import { Badge, BrandMark } from './ui';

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
        </section>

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
