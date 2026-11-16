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
import { Badge, Kbd, Switch } from './ui';
import {
  ACTIONS,
  checkBinding,
  displayKeys,
  eventKeys,
  keysFor,
  withBinding,
  type ActionId,
  type Check,
} from '../keybindings';
import AgentSettings from './AgentSettings';
import { t } from '../i18n';
import {
  activeScheme,
  builtInSchemeIds,
  contrastRatio,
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

const promptNames = {
  amber: 'settings.terminal.promptColours.amber',
  green: 'settings.terminal.promptColours.green',
  cyan: 'settings.terminal.promptColours.cyan',
  blue: 'settings.terminal.promptColours.blue',
  magenta: 'settings.terminal.promptColours.magenta',
  white: 'settings.terminal.promptColours.white',
} as const;
const promptPresets: { id: keyof typeof promptNames; colour: string }[] = [
  { id: 'amber', colour: '#ffb000' },
  { id: 'green', colour: '#4ade80' },
  { id: 'cyan', colour: '#22d3ee' },
  { id: 'blue', colour: '#60a5fa' },
  { id: 'magenta', colour: '#e879f9' },
  { id: 'white', colour: '#ffffff' },
];
const HEX = /^#[0-9a-fA-F]{6}$/;

/** The prompt's colour: presets, a custom #rrggbb, a live preview and a contrast warning. */
function PromptColour({ save }: { save: (patch: Partial<Settings>) => void }) {
  const { settings } = useWorkspace();
  const [custom, setCustom] = useState(settings.promptColour);
  const scheme = activeScheme(settings);
  const ratio = contrastRatio(settings.promptColour, scheme.background);
  const choose = (colour: string) => {
    setCustom(colour);
    save({ promptColour: colour.toLowerCase() });
  };
  return (
    <div className="settings-row prompt-colour">
      <div>
        <h3>{t('settings.terminal.promptColour')}</h3>
        <p>{t('settings.terminal.promptColourNote')}</p>
      </div>
      <div
        className="prompt-swatches"
        role="group"
        aria-label={t('settings.terminal.promptColour')}
      >
        {promptPresets.map((p) => (
          <button
            key={p.id}
            type="button"
            className={`prompt-swatch ${settings.promptColour === p.colour ? 'selected' : ''}`}
            style={{ background: p.colour }}
            aria-label={t(promptNames[p.id])}
            aria-pressed={settings.promptColour === p.colour}
            title={t(promptNames[p.id])}
            onClick={() => choose(p.colour)}
          />
        ))}
        <input
          dir="ltr"
          className="prompt-hex"
          value={custom}
          maxLength={7}
          spellCheck={false}
          aria-label={t('settings.terminal.promptCustom')}
          aria-invalid={!HEX.test(custom)}
          onChange={(event) => {
            setCustom(event.target.value);
            if (HEX.test(event.target.value)) choose(event.target.value);
          }}
        />
      </div>
      <div
        className="prompt-preview"
        dir="ltr"
        style={{ background: scheme.background, color: scheme.foreground }}
        aria-label={t('settings.terminal.promptPreview')}
      >
        <span style={{ color: scheme.ansi[8] }}>PS</span>{' '}
        <span style={{ color: settings.promptColour }}>
          C:\Users\you\project
        </span>
        &gt;{' '}
      </div>
      {ratio < 4.5 ? (
        <div className="inline-error" role="status">
          {t('settings.terminal.promptContrast', { ratio: ratio.toFixed(1) })}
        </div>
      ) : null}
    </div>
  );
}

function TerminalSettings() {
  const { settings, shells } = useWorkspace();
  const [error, setError] = useState<string | null>(null);
  const [directory, setDirectory] = useState(settings.defaultDirectory);
  // "Another editor" can be chosen before its command is typed; it is saved
  // once there is a command.
  const [editorDraft, setEditorDraft] = useState(settings.editorCommand);
  const [customChosen, setCustomChosen] = useState(
    settings.openFilesWith === 'custom',
  );
  function pickEditor(choice: Settings['openFilesWith']) {
    setCustomChosen(choice === 'custom');
    if (choice !== 'custom') save({ openFilesWith: choice });
    else if (editorDraft.trim())
      save({ openFilesWith: 'custom', editorCommand: editorDraft.trim() });
  }
  function save(patch: Partial<Settings>) {
    setError(null);
    workspace.saveSettings(patch).catch((e) => setError(errorMessage(e)));
  }
  async function clearSavedOutput() {
    try {
      await api.clearSavedOutput();
      workspace.notify(t('settings.terminal.savedOutputCleared'));
    } catch (error) {
      workspace.notify(errorMessage(error), true);
    }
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
            <h3>{t('settings.terminal.keepOutput')}</h3>
            <p>{t('settings.terminal.keepOutputNote')}</p>
          </div>
          <div className="input-with-button">
            <button
              className="button button-secondary"
              type="button"
              disabled={!desktop}
              onClick={() => void clearSavedOutput()}
            >
              {t('settings.terminal.clearSavedOutput')}
            </button>
            <Switch
              label={t('settings.terminal.keepOutput')}
              checked={settings.keepOutput}
              onChange={(keepOutput) => save({ keepOutput })}
            />
          </div>
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3>{t('settings.terminal.reduceMemory')}</h3>
            <p>{t('settings.terminal.reduceMemoryNote')}</p>
          </div>
          <Switch
            label={t('settings.terminal.reduceMemory')}
            checked={settings.reduceMemoryWhileMinimized}
            onChange={(reduceMemoryWhileMinimized) =>
              save({ reduceMemoryWhileMinimized })
            }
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
        {settings.colouredPrompt ? <PromptColour save={save} /> : null}
        <div className="settings-row settings-control">
          <div>
            <h3>{t('settings.terminal.copyPaste')}</h3>
            <p>{t('settings.terminal.copyPasteNote')}</p>
          </div>
          <Switch
            label={t('settings.terminal.copyPaste')}
            checked={settings.ctrlCopyPaste}
            onChange={(ctrlCopyPaste) => save({ ctrlCopyPaste })}
          />
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3>{t('settings.terminal.zoomKeys')}</h3>
            <p>{t('settings.terminal.zoomKeysNote')}</p>
          </div>
          <Switch
            label={t('settings.terminal.zoomKeys')}
            checked={settings.zoomKeys}
            onChange={(zoomKeys) => save({ zoomKeys })}
          />
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3>{t('settings.terminal.terminalUsage')}</h3>
            <p>{t('settings.terminal.terminalUsageNote')}</p>
          </div>
          <Switch
            label={t('settings.terminal.terminalUsage')}
            checked={settings.showTerminalUsage}
            onChange={(showTerminalUsage) => save({ showTerminalUsage })}
          />
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3>{t('settings.terminal.projectsUsage')}</h3>
            <p>{t('settings.terminal.projectsUsageNote')}</p>
          </div>
          <Switch
            label={t('settings.terminal.projectsUsage')}
            checked={settings.showProjectsUsage}
            onChange={(showProjectsUsage) => save({ showProjectsUsage })}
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
        <div className="settings-row settings-control">
          <div>
            <h3>{t('settings.terminal.commandBlocks')}</h3>
            <p>{t('settings.terminal.commandBlocksNote')}</p>
          </div>
          <Switch
            label={t('settings.terminal.commandBlocks')}
            checked={settings.commandBlocks}
            onChange={(commandBlocks) => save({ commandBlocks })}
          />
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3>
              <label htmlFor="setting-open-files">
                {t('settings.terminal.openFilesWith')}
              </label>
            </h3>
            <p>{t('settings.terminal.openFilesWithNote')}</p>
          </div>
          <select
            id="setting-open-files"
            className="setting-select"
            value={customChosen ? 'custom' : settings.openFilesWith}
            onChange={(event) =>
              pickEditor(event.target.value as Settings['openFilesWith'])
            }
          >
            <option value="vscode">{t('settings.terminal.openVscode')}</option>
            <option value="custom">{t('settings.terminal.openCustom')}</option>
            <option value="system">{t('settings.terminal.openSystem')}</option>
          </select>
        </div>
        {customChosen ? (
          <div className="settings-row settings-control">
            <div>
              <h3>
                <label htmlFor="setting-editor-command">
                  {t('settings.terminal.editorCommand')}
                </label>
              </h3>
            </div>
            <input
              id="setting-editor-command"
              className="setting-select mono"
              dir="ltr"
              spellCheck={false}
              value={editorDraft}
              placeholder={t('settings.terminal.editorCommandPlaceholder')}
              onChange={(event) => setEditorDraft(event.target.value)}
              onBlur={() => {
                if (editorDraft.trim() && editorDraft.trim() !== settings.editorCommand)
                  save({
                    openFilesWith: 'custom',
                    editorCommand: editorDraft.trim(),
                  });
              }}
            />
          </div>
        ) : null}
        <div className="settings-row settings-control">
          <div>
            <h3>{t('settings.terminal.showGitBranch')}</h3>
            <p>{t('settings.terminal.showGitBranchNote')}</p>
          </div>
          <Switch
            label={t('settings.terminal.showGitBranch')}
            checked={settings.showGitBranch}
            onChange={(showGitBranch) => save({ showGitBranch })}
          />
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3>{t('settings.terminal.mcpEnabled')}</h3>
            <p>{t('settings.terminal.mcpEnabledNote')}</p>
          </div>
          <Switch
            label={t('settings.terminal.mcpEnabled')}
            checked={settings.mcpEnabled}
            onChange={(mcpEnabled) => save({ mcpEnabled })}
          />
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3>{t('settings.terminal.mcpReadSsh')}</h3>
            <p>{t('settings.terminal.mcpReadSshNote')}</p>
          </div>
          <Switch
            label={t('settings.terminal.mcpReadSsh')}
            checked={settings.mcpReadSsh}
            onChange={(mcpReadSsh) => save({ mcpReadSsh })}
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

type Capture =
  | { id: ActionId; phase: 'listening' }
  | { id: ActionId; phase: 'problem'; keys: string; check: Check };

/** Every app action with a shortcut: change its keys, or put the default back. */
function ShortcutSettings() {
  const { settings } = useWorkspace();
  const bindings = settings.keybindings;
  const [capture, setCapture] = useState<Capture | null>(null);

  function store(next: Record<string, string>) {
    workspace
      .saveSettings({ keybindings: next })
      .catch((e) => workspace.notify(errorMessage(e), true));
  }
  function assign(id: ActionId, keys: string) {
    setCapture(null);
    store(withBinding(bindings, id, keys));
  }
  const listening = capture?.phase === 'listening' ? capture.id : null;
  useEffect(() => {
    if (!listening) return;
    // Before the app's own shortcuts see the press, so that it can't run one.
    const key = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopImmediatePropagation();
      if (event.key === 'Escape') {
        setCapture(null);
        return;
      }
      const keys = eventKeys(event);
      if (!keys) return;
      const check = checkBinding(listening, keys, bindings);
      if (check.kind === 'ok') assign(listening, keys);
      else setCapture({ id: listening, phase: 'problem', keys, check });
    };
    window.addEventListener('keydown', key, true);
    return () => window.removeEventListener('keydown', key, true);
    // `assign` only reads `bindings`, which is listed.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [listening, bindings]);

  const name = (id: ActionId) =>
    t(ACTIONS.find((a) => a.id === id)?.label as 'shortcuts.actions.copy');
  return (
    <section className="settings-block shortcut-settings">
      <h2 className="block-title">{t('shortcuts.title')}</h2>
      <p>{t('shortcuts.note')}</p>
      <div className="settings-list">
        {ACTIONS.map((action) => {
          const mine = capture?.id === action.id ? capture : null;
          const changed = bindings[action.id] !== undefined;
          return (
            <div className="settings-row" key={action.id}>
              <div className="shortcut-line">
                <span>{name(action.id)}</span>
                {mine?.phase === 'listening' ? (
                  <span className="shortcut-listening" role="status">
                    {t('shortcuts.listening')}
                  </span>
                ) : (
                  <Kbd>{displayKeys(keysFor(action.id, bindings))}</Kbd>
                )}
                <button
                  type="button"
                  className="button button-secondary"
                  aria-label={t('shortcuts.changeLabel', {
                    action: name(action.id),
                  })}
                  onClick={() =>
                    setCapture(
                      mine ? null : { id: action.id, phase: 'listening' },
                    )
                  }
                >
                  {mine ? t('shortcuts.cancel') : t('shortcuts.change')}
                </button>
                <button
                  type="button"
                  className="button button-secondary"
                  disabled={!changed}
                  aria-label={t('shortcuts.resetLabel', {
                    action: name(action.id),
                  })}
                  onClick={() => {
                    setCapture(null);
                    store(withBinding(bindings, action.id, action.keys));
                  }}
                >
                  {t('shortcuts.reset')}
                </button>
              </div>
              {mine?.phase === 'problem' ? (
                <p
                  className={`shortcut-message ${mine.check.kind === 'terminal' ? '' : 'blocked'}`}
                  role="alert"
                >
                  {mine.check.kind === 'conflict'
                    ? t('shortcuts.conflict', { action: name(mine.check.with) })
                    : mine.check.kind === 'terminal'
                      ? t('shortcuts.terminalKeys', {
                          keys: displayKeys(mine.keys),
                        })
                      : t('shortcuts.needsModifier')}{' '}
                  {mine.check.kind === 'terminal' ? (
                    <button
                      type="button"
                      className="button button-secondary"
                      onClick={() => assign(action.id, mine.keys)}
                    >
                      {t('shortcuts.useAnyway')}
                    </button>
                  ) : null}
                </p>
              ) : null}
            </div>
          );
        })}
      </div>
      <div className="settings-actions">
        <button
          type="button"
          className="button button-secondary"
          disabled={Object.keys(bindings).length === 0}
          onClick={() => {
            setCapture(null);
            store({});
          }}
        >
          {t('shortcuts.resetAll')}
        </button>
      </div>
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

        <ShortcutSettings />

        <AgentSettings />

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
