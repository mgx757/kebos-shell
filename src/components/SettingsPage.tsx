import { useEffect, useRef, useState } from 'react';
import { open } from '@tauri-apps/plugin-dialog';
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
import type { Settings, Shell } from '../types';
import { shellChoices } from '../types';
import { useWorkspace, workspace } from '../workspace';
import { Badge, Switch } from './ui';
import { t } from '../i18n';
import {
  activeScheme,
  builtInSchemeIds,
  parseWindowsTerminalScheme,
} from '../theme';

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
        title: t('settings.terminal.chooseDirectory'),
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
      <h2 className="block-title">{t('settings.terminal.title')}</h2>
      <div className="settings-list">
        <div className="settings-row settings-control">
          <div>
            <h3>
              <label htmlFor="setting-font-size">
                {t('settings.terminal.fontSize')}
              </label>
            </h3>
            <p>{t('settings.terminal.fontSizeNote')}</p>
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
              <label htmlFor="setting-scrollback">
                {t('settings.terminal.scrollback')}
              </label>
            </h3>
            <p>{t('settings.terminal.scrollbackNote')}</p>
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
              <label htmlFor="setting-shell">
                {t('settings.terminal.defaultShell')}
              </label>
            </h3>
            <p>{t('settings.terminal.defaultShellNote')}</p>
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
                  : t('settings.terminal.notInstalled', { shell: shell.label })}
              </option>
            ))}
          </select>
        </div>
        <div className="settings-row settings-control settings-stacked">
          <div>
            <h3>
              <label htmlFor="setting-directory">
                {t('settings.terminal.defaultDirectory')}
              </label>
            </h3>
            <p>{t('settings.terminal.defaultDirectoryNote')}</p>
          </div>
          <div className="input-with-button">
            <input
              id="setting-directory"
              className="mono"
              dir="ltr"
              value={directory}
              onChange={(event) => setDirectory(event.target.value)}
              onBlur={() => {
                if (directory.trim() !== settings.defaultDirectory)
                  save({ defaultDirectory: directory.trim() });
              }}
              placeholder={t('settings.terminal.homeFolder')}
            />
            <button
              className="button button-secondary"
              type="button"
              disabled={!desktop}
              onClick={() => void browse()}
            >
              <FolderOpen size={15} />
              {t('common.browse')}
            </button>
          </div>
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3>{t('settings.terminal.loadProfile')}</h3>
            <p>{t('settings.terminal.loadProfileNote')}</p>
          </div>
          <Switch
            label={t('settings.terminal.loadProfile')}
            checked={settings.loadPowershellProfile}
            onChange={(loadPowershellProfile) =>
              save({ loadPowershellProfile })
            }
          />
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3>{t('settings.terminal.restore')}</h3>
            <p>{t('settings.terminal.restoreNote')}</p>
          </div>
          <Switch
            label={t('settings.terminal.restore')}
            checked={settings.restoreSessions}
            onChange={(restoreSessions) => save({ restoreSessions })}
          />
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3>{t('settings.terminal.toolDistributions')}</h3>
            <p>{t('settings.terminal.toolDistributionsNote')}</p>
          </div>
          <Switch
            label={t('settings.terminal.toolDistributions')}
            checked={settings.showToolWslDistributions}
            onChange={(showToolWslDistributions) =>
              save({ showToolWslDistributions })
            }
          />
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3>{t('settings.terminal.notifications')}</h3>
            <p>{t('settings.terminal.notificationsNote')}</p>
          </div>
          <Switch
            label={t('settings.terminal.notifications')}
            checked={settings.notifications}
            onChange={(notifications) => save({ notifications })}
          />
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3 className="settings-heading-badge">
              {t('settings.terminal.gpu')}
              <Badge tone="warning">
                {t('settings.terminal.experimental')}
              </Badge>
            </h3>
            <p>{t('settings.terminal.gpuNote')}</p>
          </div>
          <Switch
            label={t('settings.terminal.gpu')}
            checked={settings.gpuRendering}
            onChange={(gpuRendering) => save({ gpuRendering })}
          />
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3>{t('settings.terminal.colouredPrompt')}</h3>
            <p>{t('settings.terminal.colouredPromptNote')}</p>
          </div>
          <Switch
            label={t('settings.terminal.colouredPrompt')}
            checked={settings.colouredPrompt}
            onChange={(colouredPrompt) => save({ colouredPrompt })}
          />
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3>{t('settings.terminal.commandStatus')}</h3>
            <p>{t('settings.terminal.commandStatusNote')}</p>
          </div>
          <Switch
            label={t('settings.terminal.commandStatus')}
            checked={settings.commandStatus}
            onChange={(commandStatus) => save({ commandStatus })}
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

function KecodeSettingsBlock() {
  const { settings } = useWorkspace();
  const kecode = settings.kecode;
  const [error, setError] = useState<string | null>(null);
  const [folder, setFolder] = useState(kecode.folder);
  const [url, setUrl] = useState(kecode.url);
  const [detected, setDetected] = useState<string | null>(null);
  useEffect(() => {
    if (!desktop) return;
    let live = true;
    api
      .detectKecodeFolder()
      .then((found) => live && setDetected(found))
      .catch(() => {});
    return () => {
      live = false;
    };
  }, []);
  function save(patch: Partial<Settings['kecode']>) {
    setError(null);
    workspace
      .saveSettings({ kecode: { ...kecode, ...patch } })
      .catch((e) => setError(errorMessage(e)));
  }
  async function browse() {
    try {
      const selected = await open({
        directory: true,
        multiple: false,
        title: t('settings.kecode.chooseFolder'),
      });
      if (typeof selected === 'string') {
        setFolder(selected);
        save({ folder: selected });
      }
    } catch (e) {
      setError(errorMessage(e));
    }
  }
  return (
    <section className="settings-block">
      <h2 className="block-title">{t('settings.kecode.title')}</h2>
      <div className="settings-list">
        <div className="settings-row settings-control settings-stacked">
          <div>
            <h3>
              <label htmlFor="setting-kecode-folder">
                {t('settings.kecode.folder')}
              </label>
            </h3>
            <p>
              {detected
                ? t('settings.kecode.folderDetected', { folder: detected })
                : t('settings.kecode.folderNote')}
            </p>
          </div>
          <div className="input-with-button">
            <input
              id="setting-kecode-folder"
              className="mono"
              dir="ltr"
              value={folder}
              onChange={(event) => setFolder(event.target.value)}
              onBlur={() => {
                if (folder.trim() !== kecode.folder)
                  save({ folder: folder.trim() });
              }}
              placeholder={detected ?? t('settings.kecode.notFound')}
            />
            <button
              className="button button-secondary"
              type="button"
              disabled={!desktop}
              onClick={() => void browse()}
            >
              <FolderOpen size={15} />
              {t('common.browse')}
            </button>
          </div>
        </div>
        <div className="settings-row settings-control settings-stacked">
          <div>
            <h3>
              <label htmlFor="setting-kecode-url">
                {t('settings.kecode.url')}
              </label>
            </h3>
            <p>{t('settings.kecode.urlNote')}</p>
          </div>
          <input
            id="setting-kecode-url"
            className="mono"
            dir="ltr"
            value={url}
            onChange={(event) => setUrl(event.target.value)}
            onBlur={() => {
              if (url.trim() !== kecode.url) save({ url: url.trim() });
            }}
          />
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3>{t('settings.kecode.startWithApp')}</h3>
            <p>{t('settings.kecode.startWithAppNote')}</p>
          </div>
          <Switch
            label={t('settings.kecode.startWithApp')}
            checked={kecode.startWithApp}
            onChange={(startWithApp) => save({ startWithApp })}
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

function LanguageSettings() {
  const { settings } = useWorkspace();
  const [error, setError] = useState<string | null>(null);
  return (
    <section className="settings-block">
      <h2 className="block-title">{t('settings.language.title')}</h2>
      <div className="settings-list">
        <div className="settings-row settings-control">
          <div>
            <h3>
              <label htmlFor="setting-language">
                {t('settings.language.label')}
              </label>
            </h3>
            <p>{t('settings.language.note')}</p>
            {error && (
              <div className="inline-error" role="alert">
                {error}
              </div>
            )}
          </div>
          <select
            id="setting-language"
            className="setting-select"
            value={settings.language}
            onChange={(event) => {
              setError(null);
              workspace
                .saveSettings({
                  language: event.target.value as Settings['language'],
                })
                .catch((e) => setError(errorMessage(e)));
            }}
          >
            <option value="system">{t('settings.language.system')}</option>
            <option value="en">{t('settings.language.en')}</option>
            <option value="ar">{t('settings.language.ar')}</option>
          </select>
        </div>
      </div>
    </section>
  );
}

function SchemePreview({ settings }: { settings: Settings }) {
  const scheme = activeScheme(settings);
  return (
    <div
      className="scheme-preview"
      dir="ltr"
      role="img"
      aria-label={t('settings.appearance.previewLabel')}
      style={{ background: scheme.background, color: scheme.foreground }}
    >
      <div>
        <span style={{ color: scheme.ansi[2] }}>PS C:\work&gt;</span> git status
      </div>
      <div>
        <span style={{ color: scheme.ansi[1] }}>error</span>{' '}
        <span style={{ color: scheme.ansi[3] }}>warning</span>{' '}
        <span style={{ color: scheme.ansi[4] }}>info</span>{' '}
        <span style={{ color: scheme.ansi[5] }}>debug</span>{' '}
        <span style={{ color: scheme.ansi[6] }}>trace</span>
      </div>
      <div className="scheme-swatches">
        {scheme.ansi.map((colour, index) => (
          <span key={index} style={{ background: colour }} />
        ))}
      </div>
      <div>
        <span style={{ background: scheme.selection }}>
          {t('settings.appearance.previewSelected')}
        </span>{' '}
        <span className="scheme-cursor" style={{ background: scheme.cursor }} />
      </div>
    </div>
  );
}

function AppearanceSettings() {
  const { settings } = useWorkspace();
  const [error, setError] = useState<string | null>(null);
  const file = useRef<HTMLInputElement>(null);
  function save(patch: Partial<Settings>) {
    setError(null);
    workspace.saveSettings(patch).catch((e) => setError(errorMessage(e)));
  }
  async function importScheme(chosen: File | undefined) {
    if (!chosen) return;
    setError(null);
    const parsed =
      chosen.size > 64 * 1024
        ? null
        : parseWindowsTerminalScheme(await chosen.text());
    if (!parsed) {
      setError(t('settings.appearance.importInvalid'));
      return;
    }
    save({ customScheme: parsed, terminalScheme: 'custom' });
  }
  return (
    <section className="settings-block">
      <h2 className="block-title">{t('settings.appearance.title')}</h2>
      <div className="settings-list">
        <div className="settings-row settings-control">
          <div>
            <h3>
              <label htmlFor="setting-theme">
                {t('settings.appearance.theme')}
              </label>
            </h3>
            <p>{t('settings.appearance.themeNote')}</p>
          </div>
          <select
            id="setting-theme"
            className="setting-select"
            value={settings.theme}
            onChange={(event) =>
              save({ theme: event.target.value as Settings['theme'] })
            }
          >
            <option value="system">{t('settings.appearance.system')}</option>
            <option value="dark">{t('settings.appearance.dark')}</option>
            <option value="light">{t('settings.appearance.light')}</option>
          </select>
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3>
              <label htmlFor="setting-scheme">
                {t('settings.appearance.scheme')}
              </label>
            </h3>
            <p>{t('settings.appearance.schemeNote')}</p>
          </div>
          <select
            id="setting-scheme"
            className="setting-select"
            value={settings.terminalScheme}
            onChange={(event) => save({ terminalScheme: event.target.value })}
          >
            {builtInSchemeIds.map((id) => (
              <option key={id} value={id}>
                {t(`settings.appearance.schemes.${id}`)}
              </option>
            ))}
            {settings.customScheme && (
              <option value="custom">{settings.customScheme.name}</option>
            )}
          </select>
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3>{t('settings.appearance.import')}</h3>
            <p>{t('settings.appearance.importNote')}</p>
          </div>
          <button
            type="button"
            className="button button-secondary"
            onClick={() => file.current?.click()}
          >
            {t('settings.appearance.importButton')}
          </button>
          <input
            ref={file}
            type="file"
            accept=".json,application/json"
            hidden
            aria-label={t('settings.appearance.importButton')}
            onChange={(event) => {
              const chosen = event.target.files?.[0];
              event.target.value = '';
              void importScheme(chosen);
            }}
          />
        </div>
        <div className="settings-row">
          <SchemePreview settings={settings} />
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

export default function SettingsPage() {
  const { info } = useWorkspace();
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
              <h1>{t('settings.title')}</h1>
              <p>{t('settings.intro')}</p>
            </div>
          </div>
        </header>

        <LanguageSettings />

        <AppearanceSettings />

        <TerminalSettings />

        <KecodeSettingsBlock />

        <section className="settings-block">
          <h2 className="block-title">{t('settings.permissions.title')}</h2>
          <div className="settings-list">
            <div className="settings-row">
              <span className="setting-icon ok">
                <CheckCircle2 size={18} />
              </span>
              <div>
                <h3>
                  {info?.elevated
                    ? t('settings.permissions.inheritedTitle')
                    : t('settings.permissions.standardTitle')}
                </h3>
                <p>
                  {info?.elevated
                    ? t('settings.permissions.inheritedNote')
                    : t('settings.permissions.standardNote')}
                </p>
              </div>
              <Badge tone={info?.elevated ? 'warning' : 'success'}>
                {info?.elevated
                  ? t('settings.permissions.elevatedBadge')
                  : t('settings.permissions.activeBadge')}
              </Badge>
            </div>
            <div className="settings-row">
              <span className="setting-icon">
                <LockKeyhole size={18} />
              </span>
              <div>
                <h3>{t('settings.permissions.adminTitle')}</h3>
                <p>{t('settings.permissions.adminNote')}</p>
              </div>
              <Badge tone="accent">
                {t('settings.permissions.adminBadge')}
              </Badge>
            </div>
            <div className="settings-row">
              <span className="setting-icon muted">
                <ShieldOff size={18} />
              </span>
              <div>
                <h3>{t('settings.permissions.sandboxTitle')}</h3>
                <p>{t('settings.permissions.sandboxNote')}</p>
              </div>
              <Badge>{t('settings.permissions.notAvailable')}</Badge>
            </div>
          </div>
          <div className="callout">
            <Info size={18} />
            <p>{t('settings.permissions.callout')}</p>
          </div>
        </section>

        <section className="settings-block">
          <h2 className="block-title">{t('settings.storage.title')}</h2>
          <div className="storage-card">
            <HardDrive size={20} />
            <div>
              <strong>{t('settings.storage.projects')}</strong>
              <p>{t('settings.storage.projectsNote')}</p>
              <code dir="ltr">
                {info?.storagePath ??
                  '%APPDATA%\\com.oluza.shell\\projects.json'}
              </code>
            </div>
          </div>
          <div className="storage-card">
            <HardDrive size={20} />
            <div>
              <strong>{t('settings.storage.logs')}</strong>
              <p>{t('settings.storage.logsNote')}</p>
            </div>
          </div>
          <div className="storage-card">
            <FileText size={20} />
            <div>
              <strong>{t('settings.storage.diagnostics')}</strong>
              <p>{t('settings.storage.diagnosticsNote')}</p>
              <button
                className="button button-secondary"
                disabled={!desktop}
                onClick={() => void openDiagnostics()}
              >
                <FolderOpen size={14} />
                {t('settings.storage.openDiagnostics')}
              </button>
            </div>
          </div>
          <p className="page-note">{t('settings.storage.note')}</p>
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
      </div>
    </div>
  );
}
