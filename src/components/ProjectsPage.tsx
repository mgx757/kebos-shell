import { useEffect, useState } from 'react';
import { open } from '@tauri-apps/plugin-dialog';
import {
  Check,
  Copy,
  Cpu,
  FileText,
  FolderOpen,
  HardDrive,
  LoaderCircle,
  MemoryStick,
  Pencil,
  Play,
  Plus,
  RotateCw,
  Search,
  Square,
  Trash2,
  X,
} from 'lucide-react';
import type { FormEvent } from 'react';
import { api, desktop, errorMessage } from '../api';
import {
  formatMemory,
  loadsProfile,
  shellChoices,
  shellLabel,
  shellPrompt,
} from '../types';
import type {
  CommandSuggestion,
  HistorySample,
  ImportedVar,
  EnvVar,
  Project,
  ProjectLogRun,
  Restart,
  Session,
  Shell,
} from '../types';
import { workspace, useWorkspace } from '../workspace';
import { Badge, IconButton, Modal, ShellIcon, StripeMeter, Switch } from './ui';
import TerminalView from './TerminalView';
import StacksSection from './StacksSection';
import { formatDateTime, t } from '../i18n';

/** A row of the Environment section; `key` survives renames while typing. */
type EnvRow = EnvVar & { key: string; replacing: boolean };

function EnvironmentRow({
  row,
  disabled,
  onChange,
  onRemove,
}: {
  row: EnvRow;
  disabled: boolean;
  onChange: (patch: Partial<EnvRow>) => void;
  onRemove: () => void;
}) {
  const label = row.name.trim() || t('env.variable');
  const stored = row.secret && row.isSet && !row.replacing;
  return (
    <div className="env-row">
      <input
        aria-label={t('env.name')}
        className="mono"
        dir="ltr"
        value={row.name}
        maxLength={255}
        spellCheck={false}
        placeholder="NAME"
        disabled={disabled}
        onChange={(event) => onChange({ name: event.target.value })}
      />
      {stored ? (
        <div className="env-stored">
          <span>•••••• {t('env.set')}</span>
          <button
            type="button"
            className="link-button"
            disabled={disabled}
            onClick={() => onChange({ replacing: true, value: '' })}
          >
            {t('env.replace')}
          </button>
        </div>
      ) : (
        <input
          aria-label={t('env.value', { name: label })}
          className="mono"
          dir="ltr"
          type={row.secret ? 'password' : 'text'}
          autoComplete="off"
          spellCheck={false}
          value={row.value ?? ''}
          placeholder={t('env.valuePlaceholder')}
          disabled={disabled}
          onChange={(event) => onChange({ value: event.target.value })}
        />
      )}
      <Switch
        label={t('env.secret', { name: label })}
        checked={row.secret}
        disabled={disabled}
        onChange={(secret) =>
          // A stored value can't be shown, so turning it off starts empty.
          onChange({
            secret,
            value: row.isSet ? '' : row.value,
            replacing: false,
          })
        }
      />
      <IconButton
        label={t('env.remove', { name: label })}
        type="button"
        disabled={disabled}
        onClick={onRemove}
      >
        <X size={14} />
      </IconButton>
    </div>
  );
}

/** The Import .env panel: the files found, then a preview with checkboxes. */
interface EnvImport {
  files: string[] | null;
  items: (ImportedVar & { checked: boolean })[] | null;
}

function joinPath(directory: string, file: string): string {
  return `${directory.replace(/[\\/]+$/, '')}\\${file}`;
}

/** Imported variables replace rows of the same name and are added otherwise. */
function mergeImported(rows: EnvRow[], items: ImportedVar[]): EnvRow[] {
  const next = [...rows];
  for (const item of items) {
    const at = next.findIndex(
      (row) => row.name.trim().toUpperCase() === item.name.toUpperCase(),
    );
    const row: EnvRow = {
      key: at >= 0 ? next[at].key : crypto.randomUUID(),
      name: item.name,
      value: item.value,
      secret: item.secret,
      isSet: at >= 0 && next[at].isSet,
      replacing: item.secret,
    };
    if (at >= 0) next[at] = row;
    else if (next.length < 100) next.push(row);
  }
  return next;
}

function EnvImportPanel({
  directory,
  state,
  onChange,
  onApply,
}: {
  directory: string;
  state: EnvImport;
  onChange: (state: EnvImport | null) => void;
  onApply: (items: ImportedVar[]) => void;
}) {
  const [error, setError] = useState<string | null>(null);
  // Looked up once, when the panel opens.
  useEffect(() => {
    if (!desktop || !directory) {
      onChange({ files: [], items: null });
      return;
    }
    let current = true;
    api
      .listEnvFiles(directory)
      .then((files) => current && onChange({ files, items: null }))
      .catch(() => current && onChange({ files: [], items: null }));
    return () => {
      current = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  async function load(path: string) {
    try {
      const items = await api.readEnvFile(path);
      setError(null);
      onChange({
        files: state.files,
        items: items.map((item) => ({ ...item, checked: true })),
      });
    } catch (e) {
      setError(errorMessage(e));
    }
  }
  async function choose() {
    try {
      const selected = await open({
        multiple: false,
        title: t('env.chooseFileTitle'),
        defaultPath: directory || undefined,
      });
      if (typeof selected === 'string') await load(selected);
    } catch (e) {
      setError(errorMessage(e));
    }
  }
  const patch = (
    name: string,
    change: Partial<ImportedVar & { checked: boolean }>,
  ) =>
    onChange({
      ...state,
      items: (state.items ?? []).map((item) =>
        item.name === name ? { ...item, ...change } : item,
      ),
    });
  const picked = (state.items ?? []).filter((item) => item.checked);
  return (
    <div className="env-import" role="group" aria-label={t('env.import')}>
      {state.items ? (
        <>
          {state.items.length ? (
            <ul className="env-import-list">
              {state.items.map((item) => (
                <li key={item.name}>
                  <label>
                    <input
                      type="checkbox"
                      checked={item.checked}
                      onChange={(event) =>
                        patch(item.name, { checked: event.target.checked })
                      }
                    />
                    <span className="mono" dir="ltr">
                      {item.name}
                    </span>
                  </label>
                  <Switch
                    label={t('env.secret', { name: item.name })}
                    checked={item.secret}
                    onChange={(secret) => patch(item.name, { secret })}
                  />
                </li>
              ))}
            </ul>
          ) : (
            <small>{t('env.noVariables')}</small>
          )}
          <small>{t('env.secretsNote')}</small>
          <div className="env-import-actions">
            <button
              type="button"
              className="button button-primary"
              disabled={!picked.length}
              onClick={() => onApply(picked)}
            >
              {t('env.importCount', { count: picked.length })}
            </button>
            <button
              type="button"
              className="button button-secondary"
              onClick={() => onChange(null)}
            >
              {t('common.cancel')}
            </button>
          </div>
        </>
      ) : (
        <>
          {state.files === null ? (
            <small>{t('env.looking')}</small>
          ) : state.files.length ? (
            <div className="chip-row">
              {state.files.map((file) => (
                <button
                  type="button"
                  key={file}
                  className="chip mono"
                  dir="ltr"
                  onClick={() => void load(joinPath(directory, file))}
                >
                  {file}
                </button>
              ))}
            </div>
          ) : (
            <small>{t('env.noFiles')}</small>
          )}
          <div className="env-import-actions">
            <button
              type="button"
              className="button button-secondary"
              disabled={!desktop}
              onClick={() => void choose()}
            >
              <FolderOpen size={14} />
              {t('env.chooseFile')}
            </button>
            <button
              type="button"
              className="button button-secondary"
              onClick={() => onChange(null)}
            >
              {t('common.cancel')}
            </button>
          </div>
        </>
      )}
      {error ? (
        <div className="inline-error" role="alert">
          {error}
        </div>
      ) : null}
    </div>
  );
}

function ProjectDialog({
  project,
  onClose,
}: {
  project: Project | null;
  onClose: () => void;
}) {
  const { shells, settings } = useWorkspace();
  const [name, setName] = useState(project?.name ?? '');
  const [directory, setDirectory] = useState(project?.directory ?? '');
  const [command, setCommand] = useState(project?.command ?? '');
  const [shell, setShell] = useState<Shell>(project?.shell ?? 'powershell');
  const [restart, setRestart] = useState<Restart>(project?.restart ?? 'never');
  const [loadProfile, setLoadProfile] = useState(project?.loadProfile ?? false);
  const [alertOnCrash, setAlertOnCrash] = useState(
    project?.alertOnCrash ?? true,
  );
  const [alertCpu, setAlertCpu] = useState(
    project?.alertCpuPercent?.toString() ?? '',
  );
  const [alertMemory, setAlertMemory] = useState(
    project?.alertMemoryMb?.toString() ?? '',
  );
  const [env, setEnv] = useState<EnvRow[]>(
    (project?.env ?? []).map((variable) => ({
      ...variable,
      key: crypto.randomUUID(),
      replacing: false,
    })),
  );
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [suggestions, setSuggestions] = useState<CommandSuggestion[]>([]);
  const [importer, setImporter] = useState<EnvImport | null>(null);
  // Suggestions follow the folder, whether it was picked or typed.
  useEffect(() => {
    setSuggestions([]);
    const folder = directory.trim();
    if (!desktop || !/^[a-zA-Z]:[\\/]/.test(folder)) return;
    let current = true;
    const timer = setTimeout(() => {
      api
        .detectProjectCommands(folder)
        .then((found) => current && setSuggestions(found))
        .catch(() => undefined);
    }, 300);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [directory]);
  const changeRow = (key: string, patch: Partial<EnvRow>) =>
    setEnv((rows) =>
      rows.map((row) => (row.key === key ? { ...row, ...patch } : row)),
    );
  async function browse() {
    try {
      const selected = await open({
        directory: true,
        multiple: false,
        title: t('projects.form.chooseDirectory'),
      });
      if (typeof selected === 'string') {
        setDirectory(selected);
        if (!name.trim())
          setName(selected.split(/[\\/]/).filter(Boolean).pop() ?? '');
      }
    } catch (e) {
      setError(errorMessage(e));
    }
  }
  async function submit(event: FormEvent) {
    event.preventDefault();
    // An empty value would reach the program as no variable at all.
    const empty = env.find(
      (row) => row.name.trim() && !row.secret && !(row.value ?? ''),
    );
    if (empty) {
      setError(t('projects.form.emptyVariable', { name: empty.name.trim() }));
      return;
    }
    setSaving(true);
    setError(null);
    try {
      await workspace.saveProject({
        id: project?.id ?? crypto.randomUUID(),
        name: name.trim(),
        directory: directory.trim(),
        command: command.trim(),
        shell,
        restart,
        // Blank rows are ones the user added and left. A stored secret goes with
        // no value, which keeps it.
        env: env
          .filter((row) => row.name.trim())
          .map(({ name, value, secret }) => ({
            name: name.trim(),
            value: secret && !value ? undefined : (value ?? ''),
            secret,
            isSet: false,
          })),
        loadProfile: loadsProfile(shell) && loadProfile,
        alertOnCrash,
        alertCpuPercent: alertCpu.trim() ? Number(alertCpu) : null,
        alertMemoryMb: alertMemory.trim() ? Number(alertMemory) : null,
      });
      onClose();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setSaving(false);
    }
  }
  return (
    <Modal
      title={
        project ? t('projects.form.editTitle') : t('projects.form.addTitle')
      }
      subtitle={t('projects.form.subtitle')}
      onClose={() => {
        if (!saving) onClose();
      }}
    >
      <form onSubmit={(event) => void submit(event)} className="project-form">
        <div className="form-field">
          <label htmlFor="project-name">{t('projects.form.name')}</label>
          <input
            id="project-name"
            autoFocus
            required
            maxLength={100}
            value={name}
            onChange={(event) => setName(event.target.value)}
            placeholder="OLUZA NetDoctor"
            disabled={saving}
          />
        </div>
        <div className="form-field">
          <label htmlFor="project-directory">
            {t('projects.form.directory')}
          </label>
          <div className="input-with-button">
            <input
              id="project-directory"
              required
              value={directory}
              onChange={(event) => setDirectory(event.target.value)}
              placeholder="D:\myprojects2\my-project"
              disabled={saving}
              className="mono"
              dir="ltr"
            />
            <button
              className="button button-secondary"
              type="button"
              disabled={saving || !desktop}
              onClick={() => void browse()}
            >
              <FolderOpen size={15} />
              {t('common.browse')}
            </button>
          </div>
        </div>
        <div className="form-field">
          <label htmlFor="project-command">{t('projects.form.command')}</label>
          <div className="command-input" dir="ltr">
            <span aria-hidden="true">{shellPrompt(shell)}</span>
            <textarea
              id="project-command"
              aria-describedby="command-help"
              required
              maxLength={8191}
              rows={2}
              value={command}
              onChange={(event) => setCommand(event.target.value)}
              placeholder="npm run dev"
              disabled={saving}
            />
          </div>
          <small id="command-help">{t('projects.form.commandHelp')}</small>
          {suggestions.length ? (
            <div
              className="chip-row"
              role="group"
              aria-label={t('projects.form.suggested')}
            >
              {suggestions.map((item) => (
                <button
                  type="button"
                  key={item.command}
                  className="chip"
                  dir="ltr"
                  disabled={saving}
                  onClick={() => {
                    setCommand(item.command);
                    if (!name.trim()) setName(item.name);
                  }}
                >
                  {item.label}
                </button>
              ))}
            </div>
          ) : null}
        </div>
        <fieldset>
          <legend>{t('newSession.shell')}</legend>
          <div className="segmented">
            {shellChoices(
              shells,
              project?.shell,
              settings.showToolWslDistributions,
            ).map((item) => (
              <button
                type="button"
                key={item.id}
                className={shell === item.id ? 'selected' : ''}
                disabled={saving || !item.available}
                onClick={() => setShell(item.id)}
                aria-pressed={shell === item.id}
              >
                <ShellIcon small shell={item.id} />
                {item.label}
                {item.available ? null : (
                  <small>{t('newSession.notInstalled')}</small>
                )}
                {shell === item.id ? <Check size={14} /> : null}
              </button>
            ))}
          </div>
        </fieldset>
        <fieldset>
          <legend>{t('projects.form.restart')}</legend>
          <div className="segmented">
            {(
              [
                ['never', t('projects.form.restartNever')],
                ['on-failure', t('projects.form.restartOnFailure')],
              ] as [Restart, string][]
            ).map(([value, label]) => (
              <button
                type="button"
                key={value}
                className={restart === value ? 'selected' : ''}
                disabled={saving}
                onClick={() => setRestart(value)}
                aria-pressed={restart === value}
              >
                {label}
                {restart === value ? <Check size={14} /> : null}
              </button>
            ))}
          </div>
          <small>
            {restart === 'on-failure'
              ? t('projects.form.restartOnFailureNote')
              : t('projects.form.restartNeverNote')}
          </small>
        </fieldset>
        {loadsProfile(shell) ? (
          <fieldset>
            <legend>{t('projects.form.profile')}</legend>
            <div className="switch-row">
              <Switch
                label={t('settings.terminal.loadProfile')}
                checked={loadProfile}
                disabled={saving}
                onChange={setLoadProfile}
              />
              <small>
                {loadProfile
                  ? t('projects.form.profileOn')
                  : t('projects.form.profileOff')}
              </small>
            </div>
          </fieldset>
        ) : null}
        <fieldset>
          <legend>{t('projects.form.alerts')}</legend>
          <div className="switch-row">
            <Switch
              label={t('projects.form.alertCrash')}
              checked={alertOnCrash}
              disabled={saving}
              onChange={setAlertOnCrash}
            />
            <small>{t('projects.form.alertCrashNote')}</small>
          </div>
          <div className="form-field">
            <label htmlFor="alert-cpu">{t('projects.form.alertCpu')}</label>
            <input
              id="alert-cpu"
              type="number"
              min={1}
              max={100}
              step={1}
              inputMode="numeric"
              value={alertCpu}
              onChange={(event) => setAlertCpu(event.target.value)}
              placeholder={t('projects.form.off')}
              disabled={saving}
            />
            <small>{t('projects.form.alertCpuNote')}</small>
          </div>
          <div className="form-field">
            <label htmlFor="alert-memory">
              {t('projects.form.alertMemory')}
            </label>
            <input
              id="alert-memory"
              type="number"
              min={1}
              max={65536}
              step={1}
              inputMode="numeric"
              value={alertMemory}
              onChange={(event) => setAlertMemory(event.target.value)}
              placeholder={t('projects.form.off')}
              disabled={saving}
            />
            <small>{t('projects.form.alertMemoryNote')}</small>
          </div>
        </fieldset>
        <fieldset>
          <legend>{t('projects.form.environment')}</legend>
          {env.length ? (
            <div className="env-list">
              {env.map((row) => (
                <EnvironmentRow
                  key={row.key}
                  row={row}
                  disabled={saving}
                  onChange={(patch) => changeRow(row.key, patch)}
                  onRemove={() =>
                    setEnv((rows) => rows.filter((r) => r.key !== row.key))
                  }
                />
              ))}
            </div>
          ) : null}
          <button
            type="button"
            className="button button-secondary env-add"
            disabled={saving || env.length >= 100}
            onClick={() =>
              setEnv((rows) => [
                ...rows,
                {
                  key: crypto.randomUUID(),
                  name: '',
                  value: '',
                  secret: false,
                  isSet: false,
                  replacing: false,
                },
              ])
            }
          >
            <Plus size={14} />
            {t('env.add')}
          </button>
          <button
            type="button"
            className="button button-secondary env-add"
            disabled={saving || env.length >= 100}
            onClick={() => setImporter({ files: null, items: null })}
          >
            <FileText size={14} />
            {t('env.import')}
          </button>
          {importer ? (
            <EnvImportPanel
              directory={directory.trim()}
              state={importer}
              onChange={setImporter}
              onApply={(items) => {
                setEnv((rows) => mergeImported(rows, items));
                setImporter(null);
              }}
            />
          ) : null}
          <small>{t('env.note')}</small>
        </fieldset>
        {error ? (
          <div className="inline-error" role="alert">
            {error}
          </div>
        ) : null}
        <div className="form-footer">
          <button
            type="button"
            className="button button-secondary"
            disabled={saving}
            onClick={onClose}
          >
            {t('common.cancel')}
          </button>
          <button
            className="button button-primary"
            type="submit"
            disabled={saving || !desktop}
          >
            {saving ? (
              <LoaderCircle size={15} className="spin" />
            ) : (
              <Plus size={15} />
            )}
            {project ? t('projects.form.save') : t('projects.form.add')}
          </button>
        </div>
      </form>
    </Modal>
  );
}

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

const HISTORY_W = 120;
const HISTORY_H = 28;

function linePoints(values: number[], max: number): string {
  const step = HISTORY_W / Math.max(values.length - 1, 1);
  return values
    .map((v, i) => {
      const y = HISTORY_H - 2 - (max > 0 ? (v / max) * (HISTORY_H - 4) : 0);
      return `${(i * step).toFixed(1)},${y.toFixed(1)}`;
    })
    .join(' ');
}

/** CPU and memory of the last 10 minutes; hovering shows the value there. */
function UsageSparkline({
  projectId,
  sampledAt,
}: {
  projectId: string;
  sampledAt: number;
}) {
  const [samples, setSamples] = useState<HistorySample[]>([]);
  const [hover, setHover] = useState<number | null>(null);
  useEffect(() => {
    let current = true;
    api
      .getProjectHistory(projectId)
      .then((history) => current && setSamples(history))
      .catch(() => {});
    return () => {
      current = false;
    };
  }, [projectId, sampledAt]);
  if (samples.length < 2) return null;
  const cpu = samples.map((s) => s.cpu);
  const memory = samples.map((s) => s.memory);
  const cpuPeak = Math.max(...cpu);
  const memoryPeak = Math.max(...memory);
  const at = hover === null ? samples.length - 1 : hover;
  const point = samples[at];
  const secondsAgo = (samples.length - 1 - at) * 2;
  const x = (at * HISTORY_W) / Math.max(samples.length - 1, 1);
  const label = t('usage.readout', {
    when:
      secondsAgo === 0
        ? t('usage.now')
        : t('usage.secondsAgo', { seconds: secondsAgo }),
    cpu: point.cpu.toFixed(1),
    memory: formatMemory(point.memory),
    cpuPeak: cpuPeak.toFixed(1),
    memoryPeak: formatMemory(memoryPeak),
  });
  return (
    <div className="usage-history" title={label}>
      <svg
        viewBox={`0 0 ${HISTORY_W} ${HISTORY_H}`}
        width={HISTORY_W}
        height={HISTORY_H}
        role="img"
        aria-label={t('usage.label', { readout: label })}
        onMouseMove={(event) => {
          const box = event.currentTarget.getBoundingClientRect();
          // The chart stays left to right, oldest first, in every language.
          const ratio = (event.clientX - box.left) / box.width;
          setHover(
            Math.min(
              samples.length - 1,
              Math.max(0, Math.round(ratio * (samples.length - 1))),
            ),
          );
        }}
        onMouseLeave={() => setHover(null)}
      >
        <polyline
          className="spark-memory"
          points={linePoints(memory, memoryPeak)}
        />
        <polyline
          className="spark-cpu"
          points={linePoints(cpu, Math.max(cpuPeak, 1))}
        />
        {hover === null ? null : (
          <line className="spark-cursor" x1={x} x2={x} y1={0} y2={HISTORY_H} />
        )}
      </svg>
      <span className="usage-readout">{label}</span>
    </div>
  );
}

/** A button, not a link: with no `href`, a middle click or the context menu
 * can't make the WebView open the address itself. */
function PortLink({ port }: { port: number }) {
  const url = `http://localhost:${port}`;
  return (
    <button
      type="button"
      className="link-button"
      dir="ltr"
      title={url}
      onClick={() => {
        api
          .openUrl(url)
          .catch((error) => workspace.notify(errorMessage(error), true));
      }}
    >
      localhost:{port}
    </button>
  );
}

function RestartNotice({ session }: { session: Session }) {
  const [now, setNow] = useState(() => Date.now());
  const waiting = session.restartState === 'waiting';
  useEffect(() => {
    if (!waiting) return;
    const timer = setInterval(() => setNow(Date.now()), 250);
    return () => clearInterval(timer);
  }, [waiting]);
  if (waiting) {
    const seconds = Math.max(
      0,
      Math.ceil(((session.restartAt ?? now) - now) / 1000),
    );
    return (
      <div className="restart-note restart-waiting" role="status">
        <RotateCw size={13} />
        {t('restart.waiting', { seconds })}
        {session.exitCode != null
          ? t('restart.exited', { code: session.exitCode })
          : ''}
      </div>
    );
  }
  if (session.restartState === 'gave-up')
    return (
      <div className="restart-note restart-gave-up" role="status">
        <X size={13} />
        {t('restart.gaveUp', { count: session.restartCount })}
        {session.exitCode != null
          ? t('restart.lastCode', { code: session.exitCode })
          : ''}
      </div>
    );
  if (session.restartCount > 0 && session.status === 'running')
    return (
      <div className="restart-note">
        <RotateCw size={13} />
        {t('restart.restarted', { attempt: session.restartCount, of: 3 })}
      </div>
    );
  return null;
}

function LogsDialog({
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

export default function ProjectsPage() {
  const {
    projects,
    stacks,
    sessions,
    resources,
    busyProjects,
    info,
    settings,
  } = useWorkspace();
  const [dialog, setDialog] = useState<Project | 'new' | null>(null);
  const [remove, setRemove] = useState<Project | null>(null);
  const [removing, setRemoving] = useState(false);
  const [logs, setLogs] = useState<Project | null>(null);
  const [query, setQuery] = useState('');
  const [filter, setFilter] = useState<'all' | 'running' | 'stopped'>('all');
  const projectSessions = new Map(
    sessions.filter((s) => s.projectId).map((s) => [s.projectId, s]),
  );
  const running = projects.filter(
    (p) => projectSessions.get(p.id)?.status === 'running',
  ).length;
  const filtered = projects.filter(
    (p) =>
      `${p.name} ${p.directory}`.toLowerCase().includes(query.toLowerCase()) &&
      (filter === 'all' ||
        (projectSessions.get(p.id)?.status === 'running') ===
          (filter === 'running')),
  );
  const measured = resources.sampledAt > 0;
  const memoryPercent = resources.totalMemory
    ? (resources.usedMemory / resources.totalMemory) * 100
    : 0;
  async function confirmRemove() {
    if (!remove) return;
    setRemoving(true);
    try {
      await workspace.removeProject(remove.id);
      setRemove(null);
    } catch (e) {
      workspace.notify(errorMessage(e), true);
    } finally {
      setRemoving(false);
    }
  }
  return (
    <div className="page-scroll">
      <div className="page-container">
        <header className="page-head">
          <div className="page-title">
            <span className="display-count" aria-hidden="true">
              {projects.length.toString().padStart(2, '0')}
            </span>
            <div>
              <h1>{t('projects.title')}</h1>
              <p>
                {projects.length
                  ? t('projects.summary', { running, count: projects.length })
                  : t('projects.summaryEmpty')}
              </p>
            </div>
          </div>
          <button
            className="button button-primary"
            onClick={() => setDialog('new')}
          >
            <Plus size={16} />
            {t('projects.form.add')}
          </button>
        </header>

        {settings.showProjectsUsage ? (
          <section
            className="system-strip"
            aria-label={t('projects.system.label')}
          >
            <div className="sys-cell">
              <span className="sys-label">
                <Cpu size={14} />
                {t('status.cpu')}
              </span>
              <span className="sys-value">
                {measured ? resources.cpu.toFixed(1) : '—'}
                <small>%</small>
              </span>
              <StripeMeter
                value={measured ? resources.cpu : 0}
                segments={44}
                label={t('projects.system.cpuUsage')}
              />
            </div>
            <div className="sys-cell">
              <span className="sys-label">
                <MemoryStick size={14} />
                {t('projects.system.memory')}
              </span>
              <span className="sys-value">
                {measured ? formatMemory(resources.usedMemory) : '—'}
                <small>
                  {t('projects.system.of', {
                    total: measured ? formatMemory(resources.totalMemory) : '—',
                  })}
                </small>
              </span>
              <StripeMeter
                value={measured ? memoryPercent : 0}
                segments={44}
                label={t('projects.system.memoryUsage')}
              />
            </div>
            <div className="sys-cell">
              <span className="sys-label">
                <HardDrive size={14} />
                {t('projects.system.processes')}
              </span>
              <span className="sys-value">
                {measured ? resources.processCount : '—'}
              </span>
              <span className="sys-foot">
                {measured
                  ? t('projects.system.sampled')
                  : t('projects.system.waiting')}
              </span>
            </div>
          </section>
        ) : null}

        <StacksSection />

        <div className="project-toolbar">
          <div
            className="filter-tabs"
            role="group"
            aria-label={t('projects.filters.label')}
          >
            {(['all', 'running', 'stopped'] as const).map((value) => (
              <button
                key={value}
                className={filter === value ? 'active' : ''}
                aria-pressed={filter === value}
                onClick={() => setFilter(value)}
              >
                {value === 'all'
                  ? t('projects.filters.all')
                  : value === 'running'
                    ? t('status.running')
                    : t('status.stopped')}
                <span>
                  {value === 'all'
                    ? projects.length
                    : value === 'running'
                      ? running
                      : projects.length - running}
                </span>
              </button>
            ))}
          </div>
          <div className="search-input">
            <Search size={15} />
            <input
              aria-label={t('projects.filters.search')}
              placeholder={t('projects.filters.searchPlaceholder')}
              value={query}
              onChange={(event) => setQuery(event.target.value)}
            />
            {query ? (
              <IconButton
                label={t('projects.filters.clearSearch')}
                onClick={() => setQuery('')}
              >
                <X size={13} />
              </IconButton>
            ) : null}
          </div>
        </div>

        {filtered.length ? (
          <div className="project-grid">
            {filtered.map((project) => {
              const session = projectSessions.get(project.id);
              const isRunning = session?.status === 'running';
              const isWaiting = session?.restartState === 'waiting';
              const busy = busyProjects.includes(project.id);
              const metric = isRunning
                ? resources.projects.find((p) => p.projectId === project.id)
                : undefined;
              return (
                <article
                  className={`project-card ${isRunning ? 'project-running' : ''}`}
                  key={project.id}
                >
                  <header className="project-card-head">
                    <div>
                      <h3>{project.name}</h3>
                      <div
                        className="project-path"
                        dir="ltr"
                        title={project.directory}
                      >
                        {project.directory}
                      </div>
                    </div>
                    <span className="project-badges">
                      {isRunning && session?.readiness ? (
                        <Badge
                          tone={
                            session.readiness === 'ready'
                              ? 'success'
                              : 'warning'
                          }
                        >
                          {session.readiness === 'ready'
                            ? t('status.ready')
                            : t('status.starting')}
                        </Badge>
                      ) : null}
                      <Badge
                        tone={
                          isRunning
                            ? 'success'
                            : isWaiting
                              ? 'warning'
                              : 'neutral'
                        }
                      >
                        <i />
                        {isRunning
                          ? t('status.running')
                          : isWaiting
                            ? t('status.restarting')
                            : t('status.stopped')}
                      </Badge>
                    </span>
                  </header>
                  <div className="project-command" dir="ltr">
                    <span className="command-prefix">
                      {shellPrompt(project.shell)}
                    </span>
                    <code title={project.command}>{project.command}</code>
                    <IconButton
                      label={t('projects.copyCommand', { name: project.name })}
                      onClick={() => {
                        navigator.clipboard
                          .writeText(project.command)
                          .then(() =>
                            workspace.notify(t('projects.commandCopied')),
                          )
                          .catch(() =>
                            workspace.notify(
                              t('terminal.clipboardDenied'),
                              true,
                            ),
                          );
                      }}
                    >
                      <Copy size={13} />
                    </IconButton>
                  </div>
                  <dl className="project-facts">
                    <div>
                      <dt>{t('newSession.shell')}</dt>
                      <dd>{shellLabel(project.shell)}</dd>
                    </div>
                    <div>
                      <dt>
                        {isRunning
                          ? t('projects.facts.process')
                          : t('projects.facts.lastRun')}
                      </dt>
                      <dd>
                        {isRunning
                          ? `${t('sessions.pid', { pid: session.pid ?? '—' })}${session.containment !== 'job' ? ` · ${t('containment.label')}` : ''}`
                          : session?.exitCode != null
                            ? t('terminal.exited', { code: session.exitCode })
                            : t('projects.facts.never')}
                      </dd>
                    </div>
                    {settings.showProjectsUsage ? (
                      <>
                        <div>
                          <dt>{t('status.cpu')}</dt>
                          <dd>
                            {isRunning
                              ? metric
                                ? `${metric.cpu.toFixed(1)}%`
                                : t('projects.facts.sampling')
                              : '—'}
                          </dd>
                        </div>
                        <div>
                          <dt>{t('projects.system.memory')}</dt>
                          <dd>
                            {isRunning && metric
                              ? formatMemory(metric.memory)
                              : '—'}
                          </dd>
                        </div>
                      </>
                    ) : null}
                    {isRunning ? (
                      <div>
                        <dt>{t('projects.system.processes')}</dt>
                        <dd>{metric ? metric.processCount : '—'}</dd>
                      </div>
                    ) : null}
                    {isRunning ? (
                      <div className="project-ports">
                        <dt>{t('projects.facts.ports')}</dt>
                        <dd>
                          {metric?.ports.length
                            ? metric.ports.map((port) => (
                                <PortLink port={port} key={port} />
                              ))
                            : '—'}
                        </dd>
                      </div>
                    ) : null}
                  </dl>
                  {settings.showProjectsUsage && isRunning && metric ? (
                    <UsageSparkline
                      projectId={project.id}
                      sampledAt={resources.sampledAt}
                    />
                  ) : null}
                  {session ? <RestartNotice session={session} /> : null}
                  <div className="project-actions">
                    {isWaiting ? (
                      <button
                        className="button button-stop"
                        disabled={busy}
                        onClick={() =>
                          void workspace.projectAction(project.id, 'stop')
                        }
                      >
                        {busy ? (
                          <LoaderCircle size={13} className="spin" />
                        ) : (
                          <Square size={11} fill="currentColor" />
                        )}
                        {t('projects.stop')}
                      </button>
                    ) : isRunning ? (
                      <>
                        <button
                          className="button button-stop"
                          disabled={busy}
                          onClick={() =>
                            void workspace.projectAction(project.id, 'stop')
                          }
                        >
                          {busy ? (
                            <LoaderCircle size={13} className="spin" />
                          ) : (
                            <Square size={11} fill="currentColor" />
                          )}
                          {t('projects.stop')}
                        </button>
                        <IconButton
                          label={t('projects.restart', { name: project.name })}
                          disabled={busy}
                          onClick={() =>
                            void workspace.projectAction(project.id, 'restart')
                          }
                        >
                          <RotateCw size={15} />
                        </IconButton>
                      </>
                    ) : (
                      <button
                        className="button button-start"
                        disabled={busy || !desktop}
                        onClick={() =>
                          void workspace.projectAction(project.id, 'start')
                        }
                      >
                        {busy ? (
                          <LoaderCircle size={13} className="spin" />
                        ) : (
                          <Play size={12} fill="currentColor" />
                        )}
                        {t('projects.startShort')}
                      </button>
                    )}
                    <button
                      className="button button-quiet"
                      onClick={() => setLogs(project)}
                    >
                      <FileText size={14} />
                      {t('projects.logs')}
                    </button>
                    <span className="spacer" />
                    <IconButton
                      label={t('projects.edit', { name: project.name })}
                      disabled={busy || isRunning}
                      onClick={() => setDialog(project)}
                    >
                      <Pencil size={14} />
                    </IconButton>
                    <IconButton
                      label={t('projects.remove', { name: project.name })}
                      disabled={busy || isRunning}
                      onClick={() => setRemove(project)}
                    >
                      <Trash2 size={14} />
                    </IconButton>
                  </div>
                </article>
              );
            })}
          </div>
        ) : projects.length ? (
          <div className="empty-state">
            <Search size={26} />
            <h2>{t('projects.noMatchTitle')}</h2>
            <p>{t('projects.noMatchBody')}</p>
            <button
              className="button button-secondary"
              onClick={() => {
                setQuery('');
                setFilter('all');
              }}
            >
              {t('projects.clearFilters')}
            </button>
          </div>
        ) : (
          <div className="empty-state projects-empty">
            <div className="empty-prompt" dir="ltr" aria-hidden="true">
              <span>&gt;</span> npm run dev
              <i />
            </div>
            <h2>{t('projects.emptyTitle')}</h2>
            <p>{t('projects.emptyBody')}</p>
            <button
              className="button button-primary"
              onClick={() => setDialog('new')}
            >
              <Plus size={16} />
              {t('projects.addFirst')}
            </button>
          </div>
        )}
        <p className="page-note">
          {t('projects.note')}{' '}
          <button
            className="text-link"
            onClick={() => workspace.navigate('settings')}
          >
            {t('projects.storageLink')}
          </button>
        </p>
        {info?.storageError ? (
          <div className="inline-error">{info.storageError}</div>
        ) : null}
        {dialog ? (
          <ProjectDialog
            project={dialog === 'new' ? null : dialog}
            onClose={() => setDialog(null)}
          />
        ) : null}
        {logs ? (
          <LogsDialog
            project={logs}
            session={projectSessions.get(logs.id)}
            onClose={() => setLogs(null)}
          />
        ) : null}
        {remove ? (
          <Modal
            title={t('projects.removeTitle')}
            subtitle={t('projects.removeSubtitle', { name: remove.name })}
            onClose={() => {
              if (!removing) setRemove(null);
            }}
          >
            <div className="confirm-body">
              <p>{t('projects.removeBody')}</p>
              {stacks.some((s) =>
                s.members.some((m) => m.projectId === remove.id),
              ) ? (
                <p>
                  {t('projects.removeStacks', {
                    stacks: stacks
                      .filter((s) =>
                        s.members.some((m) => m.projectId === remove.id),
                      )
                      .map((s) => s.name)
                      .join(t('common.listSeparator')),
                  })}
                </p>
              ) : null}
            </div>
            <div className="form-footer">
              <button
                className="button button-secondary"
                disabled={removing}
                onClick={() => setRemove(null)}
              >
                {t('common.cancel')}
              </button>
              <button
                className="button button-danger"
                disabled={removing}
                onClick={() => void confirmRemove()}
              >
                {removing ? (
                  <LoaderCircle size={14} className="spin" />
                ) : (
                  <Trash2 size={14} />
                )}
                {t('projects.removeConfirm')}
              </button>
            </div>
          </Modal>
        ) : null}
      </div>
    </div>
  );
}
