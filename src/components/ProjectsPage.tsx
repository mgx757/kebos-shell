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
  const label = row.name.trim() || 'variable';
  const stored = row.secret && row.isSet && !row.replacing;
  return (
    <div className="env-row">
      <input
        aria-label="Variable name"
        className="mono"
        value={row.name}
        maxLength={255}
        spellCheck={false}
        placeholder="NAME"
        disabled={disabled}
        onChange={(event) => onChange({ name: event.target.value })}
      />
      {stored ? (
        <div className="env-stored">
          <span>•••••• Set</span>
          <button
            type="button"
            className="link-button"
            disabled={disabled}
            onClick={() => onChange({ replacing: true, value: '' })}
          >
            Replace
          </button>
        </div>
      ) : (
        <input
          aria-label={`Value of ${label}`}
          className="mono"
          type={row.secret ? 'password' : 'text'}
          autoComplete="off"
          spellCheck={false}
          value={row.value ?? ''}
          placeholder="Value"
          disabled={disabled}
          onChange={(event) => onChange({ value: event.target.value })}
        />
      )}
      <Switch
        label={`Secret ${label}`}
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
        label={`Remove ${label}`}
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
        title: 'Choose a .env file',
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
    <div className="env-import" role="group" aria-label="Import .env">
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
                    <span className="mono">{item.name}</span>
                  </label>
                  <Switch
                    label={`Secret ${item.name}`}
                    checked={item.secret}
                    onChange={(secret) => patch(item.name, { secret })}
                  />
                </li>
              ))}
            </ul>
          ) : (
            <small>No variables found in this file.</small>
          )}
          <small>
            Secrets go to Windows Credential Manager when you save the project.
          </small>
          <div className="env-import-actions">
            <button
              type="button"
              className="button button-primary"
              disabled={!picked.length}
              onClick={() => onApply(picked)}
            >
              Import {picked.length} variable{picked.length === 1 ? '' : 's'}
            </button>
            <button
              type="button"
              className="button button-secondary"
              onClick={() => onChange(null)}
            >
              Cancel
            </button>
          </div>
        </>
      ) : (
        <>
          {state.files === null ? (
            <small>Looking for .env files…</small>
          ) : state.files.length ? (
            <div className="chip-row">
              {state.files.map((file) => (
                <button
                  type="button"
                  key={file}
                  className="chip mono"
                  onClick={() => void load(joinPath(directory, file))}
                >
                  {file}
                </button>
              ))}
            </div>
          ) : (
            <small>No .env files in the project folder.</small>
          )}
          <div className="env-import-actions">
            <button
              type="button"
              className="button button-secondary"
              disabled={!desktop}
              onClick={() => void choose()}
            >
              <FolderOpen size={14} />
              Choose file…
            </button>
            <button
              type="button"
              className="button button-secondary"
              onClick={() => onChange(null)}
            >
              Cancel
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
        title: 'Choose project directory',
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
      title={project ? 'Edit project' : 'Add a project'}
      subtitle="Point OLUZA Shell at a folder and the command you use to run it."
      onClose={() => {
        if (!saving) onClose();
      }}
    >
      <form onSubmit={(event) => void submit(event)} className="project-form">
        <div className="form-field">
          <label htmlFor="project-name">Project name</label>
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
          <label htmlFor="project-directory">Project directory</label>
          <div className="input-with-button">
            <input
              id="project-directory"
              required
              value={directory}
              onChange={(event) => setDirectory(event.target.value)}
              placeholder="D:\myprojects2\my-project"
              disabled={saving}
              className="mono"
            />
            <button
              className="button button-secondary"
              type="button"
              disabled={saving || !desktop}
              onClick={() => void browse()}
            >
              <FolderOpen size={15} />
              Browse
            </button>
          </div>
        </div>
        <div className="form-field">
          <label htmlFor="project-command">Launch command</label>
          <div className="command-input">
            <span aria-hidden="true">{shellPrompt(shell)}</span>
            <textarea
              id="project-command"
              aria-describedby="command-help"
              required
              maxLength={8192}
              rows={2}
              value={command}
              onChange={(event) => setCommand(event.target.value)}
              placeholder="npm run dev"
              disabled={saving}
            />
          </div>
          <small id="command-help">
            The command you normally run in this project’s folder.
          </small>
          {suggestions.length ? (
            <div
              className="chip-row"
              role="group"
              aria-label="Suggested commands"
            >
              {suggestions.map((item) => (
                <button
                  type="button"
                  key={item.command}
                  className="chip"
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
          <legend>Shell</legend>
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
                {item.available ? null : <small>Not installed</small>}
                {shell === item.id ? <Check size={14} /> : null}
              </button>
            ))}
          </div>
        </fieldset>
        <fieldset>
          <legend>Restart</legend>
          <div className="segmented">
            {(
              [
                ['never', 'Never'],
                ['on-failure', 'If it fails'],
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
              ? 'A run that exits with an error is started again after 1, 2 and 4 seconds, then it stops trying. Stop and Restart never trigger this.'
              : 'A run that exits stays stopped until you start it.'}
          </small>
        </fieldset>
        {loadsProfile(shell) ? (
          <fieldset>
            <legend>PowerShell profile</legend>
            <div className="switch-row">
              <Switch
                label="Load PowerShell profile"
                checked={loadProfile}
                disabled={saving}
                onChange={setLoadProfile}
              />
              <small>
                {loadProfile
                  ? 'Your profile script runs before the launch command.'
                  : 'The launch command runs without your profile script.'}
              </small>
            </div>
          </fieldset>
        ) : null}
        <fieldset>
          <legend>Alerts</legend>
          <div className="switch-row">
            <Switch
              label="Alert when it stops unexpectedly"
              checked={alertOnCrash}
              disabled={saving}
              onChange={setAlertOnCrash}
            />
            <small>
              A Windows notification when a run exits with an error. Stop and
              Restart never alert.
            </small>
          </div>
          <div className="form-field">
            <label htmlFor="alert-cpu">CPU alert (%)</label>
            <input
              id="alert-cpu"
              type="number"
              min={1}
              max={100}
              step={1}
              inputMode="numeric"
              value={alertCpu}
              onChange={(event) => setAlertCpu(event.target.value)}
              placeholder="Off"
              disabled={saving}
            />
            <small>
              Share of the whole machine, held for 30 seconds. Empty is off.
            </small>
          </div>
          <div className="form-field">
            <label htmlFor="alert-memory">Memory alert (MB)</label>
            <input
              id="alert-memory"
              type="number"
              min={1}
              max={65536}
              step={1}
              inputMode="numeric"
              value={alertMemory}
              onChange={(event) => setAlertMemory(event.target.value)}
              placeholder="Off"
              disabled={saving}
            />
            <small>
              An alert fires once, and again only after usage stays under 80% of
              the limit for 30 seconds.
            </small>
          </div>
        </fieldset>
        <fieldset>
          <legend>Environment</legend>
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
            Add variable
          </button>
          <button
            type="button"
            className="button button-secondary env-add"
            disabled={saving || env.length >= 100}
            onClick={() => setImporter({ files: null, items: null })}
          >
            <FileText size={14} />
            Import .env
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
          <small>
            Added to the environment this project inherits. Secrets are kept in
            Windows Credential Manager and masked in saved logs, not in the live
            terminal.
          </small>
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
            Cancel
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
            {project ? 'Save changes' : 'Add project'}
          </button>
        </div>
      </form>
    </Modal>
  );
}

function formatDuration(seconds: number) {
  if (seconds < 60) return `${seconds}s`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60)
    return `${minutes}m ${String(seconds % 60).padStart(2, '0')}s`;
  return `${Math.floor(minutes / 60)}h ${String(minutes % 60).padStart(2, '0')}m`;
}

function runLabel(run: ProjectLogRun) {
  const started = new Date(run.startedAt * 1000).toLocaleString();
  if (run.interrupted) return `${started} · Interrupted`;
  if (run.endedAt === null) return `${started} · In progress`;
  return `${started} · ${formatDuration(Math.max(0, run.endedAt - run.startedAt))} · exit ${run.exitCode ?? '—'}`;
}

function runNote(run: ProjectLogRun) {
  if (run.interrupted)
    return 'Interrupted: the app closed before this run ended.';
  const code = `Saved log · exit code ${run.exitCode ?? 'unknown'}`;
  return run.truncated
    ? `${code} · output stopped at the size limit and the rest was not saved`
    : code;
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
  const label = `${secondsAgo === 0 ? 'Now' : `${secondsAgo} s ago`}: CPU ${point.cpu.toFixed(1)}%, memory ${formatMemory(point.memory)}. 10-minute peak: CPU ${cpuPeak.toFixed(1)}%, memory ${formatMemory(memoryPeak)}`;
  return (
    <div className="usage-history" title={label}>
      <svg
        viewBox={`0 0 ${HISTORY_W} ${HISTORY_H}`}
        width={HISTORY_W}
        height={HISTORY_H}
        role="img"
        aria-label={`Usage over the last 10 minutes. ${label}`}
        onMouseMove={(event) => {
          const box = event.currentTarget.getBoundingClientRect();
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

function PortLink({ port }: { port: number }) {
  const url = `http://localhost:${port}`;
  return (
    <a
      className="link-button"
      href={url}
      onClick={(event) => {
        event.preventDefault();
        api
          .openUrl(url)
          .catch((error) => workspace.notify(errorMessage(error), true));
      }}
    >
      localhost:{port}
    </a>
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
        Restarting in {seconds}s
        {session.exitCode != null ? ` · exited ${session.exitCode}` : ''}
      </div>
    );
  }
  if (session.restartState === 'gave-up')
    return (
      <div className="restart-note restart-gave-up" role="status">
        <X size={13} />
        Stopped after {session.restartCount} failed restart
        {session.restartCount === 1 ? '' : 's'}
        {session.exitCode != null
          ? ` · last exit code ${session.exitCode}`
          : ''}
      </div>
    );
  if (session.restartCount > 0 && session.status === 'running')
    return (
      <div className="restart-note">
        <RotateCw size={13} />
        Restarted after a failure · attempt {session.restartCount} of 3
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
            ? `\x1b[90m[Showing only the last 2 MiB of this log.]\x1b[0m\r\n${contents.text}`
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
      title={`${project.name} · Logs`}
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
              aria-label="Run"
              value={selected ?? ''}
              onChange={(event) => setChoice(event.target.value)}
            >
              {session ? <option value="current">Current run</option> : null}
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
              {session.status === 'running' ? 'Running' : 'Stopped'}
            </Badge>
          ) : (
            <Badge>No runs yet</Badge>
          )}
          <button
            className="button button-secondary"
            disabled={!desktop}
            onClick={() => void openFolder()}
          >
            <FolderOpen size={14} />
            Open log folder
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
                <h2>Could not open this log</h2>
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
              <p>Loading saved log…</p>
            </div>
          )
        ) : (
          <div className="empty-state compact">
            <FileText size={28} />
            <h2>No output yet</h2>
            <p>Start this project and its output appears here live.</p>
            <button
              className="button button-primary"
              disabled={!desktop}
              onClick={() => void workspace.projectAction(project.id, 'start')}
            >
              <Play size={14} />
              Start project
            </button>
          </div>
        )}
      </div>
      <div className="modal-note">
        Select text and press Ctrl+Shift+C to copy. Project runs are saved to
        disk (the last 20 runs, up to 200 MiB per project). Interactive
        terminals are never saved.
      </div>
    </Modal>
  );
}

export default function ProjectsPage() {
  const { projects, stacks, sessions, resources, busyProjects, info } =
    useWorkspace();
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
              <h1>Projects</h1>
              <p>
                {projects.length
                  ? `${running} of ${projects.length} running. Start, stop and follow each one from here.`
                  : 'Save a folder and its launch command, then run it with one click.'}
              </p>
            </div>
          </div>
          <button
            className="button button-primary"
            onClick={() => setDialog('new')}
          >
            <Plus size={16} />
            Add project
          </button>
        </header>

        <section className="system-strip" aria-label="System overview">
          <div className="sys-cell">
            <span className="sys-label">
              <Cpu size={14} />
              CPU
            </span>
            <span className="sys-value">
              {measured ? resources.cpu.toFixed(1) : '—'}
              <small>%</small>
            </span>
            <StripeMeter
              value={measured ? resources.cpu : 0}
              segments={44}
              label="CPU usage"
            />
          </div>
          <div className="sys-cell">
            <span className="sys-label">
              <MemoryStick size={14} />
              Memory
            </span>
            <span className="sys-value">
              {measured ? formatMemory(resources.usedMemory) : '—'}
              <small>
                of {measured ? formatMemory(resources.totalMemory) : '—'}
              </small>
            </span>
            <StripeMeter
              value={measured ? memoryPercent : 0}
              segments={44}
              label="Memory usage"
            />
          </div>
          <div className="sys-cell">
            <span className="sys-label">
              <HardDrive size={14} />
              Processes
            </span>
            <span className="sys-value">
              {measured ? resources.processCount : '—'}
            </span>
            <span className="sys-foot">
              {measured
                ? 'Sampled every 2 seconds'
                : 'Waiting for the desktop app'}
            </span>
          </div>
        </section>

        <StacksSection />

        <div className="project-toolbar">
          <div
            className="filter-tabs"
            role="group"
            aria-label="Project filters"
          >
            {(['all', 'running', 'stopped'] as const).map((value) => (
              <button
                key={value}
                className={filter === value ? 'active' : ''}
                aria-pressed={filter === value}
                onClick={() => setFilter(value)}
              >
                {value === 'all'
                  ? 'All projects'
                  : value === 'running'
                    ? 'Running'
                    : 'Stopped'}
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
              aria-label="Search projects"
              placeholder="Search by name or folder"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
            />
            {query ? (
              <IconButton label="Clear search" onClick={() => setQuery('')}>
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
                      <div className="project-path" title={project.directory}>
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
                          {session.readiness === 'ready' ? 'Ready' : 'Starting'}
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
                          ? 'Running'
                          : isWaiting
                            ? 'Restarting'
                            : 'Stopped'}
                      </Badge>
                    </span>
                  </header>
                  <div className="project-command">
                    <span className="command-prefix">
                      {shellPrompt(project.shell)}
                    </span>
                    <code title={project.command}>{project.command}</code>
                    <IconButton
                      label={`Copy ${project.name} launch command`}
                      onClick={() => {
                        navigator.clipboard
                          .writeText(project.command)
                          .then(() =>
                            workspace.notify('Launch command copied.'),
                          )
                          .catch(() =>
                            workspace.notify(
                              'Clipboard access was denied.',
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
                      <dt>Shell</dt>
                      <dd>{shellLabel(project.shell)}</dd>
                    </div>
                    <div>
                      <dt>{isRunning ? 'Process' : 'Last run'}</dt>
                      <dd>
                        {isRunning
                          ? `PID ${session.pid}${session.containment !== 'job' ? ' · Best-effort cleanup' : ''}`
                          : session?.exitCode != null
                            ? `Exited ${session.exitCode}`
                            : 'Never'}
                      </dd>
                    </div>
                    <div>
                      <dt>CPU</dt>
                      <dd>
                        {isRunning
                          ? metric
                            ? `${metric.cpu.toFixed(1)}%`
                            : 'Sampling…'
                          : '—'}
                      </dd>
                    </div>
                    <div>
                      <dt>Memory</dt>
                      <dd>
                        {isRunning && metric
                          ? formatMemory(metric.memory)
                          : '—'}
                      </dd>
                    </div>
                    {isRunning ? (
                      <div>
                        <dt>Processes</dt>
                        <dd>{metric ? metric.processCount : '—'}</dd>
                      </div>
                    ) : null}
                    {isRunning ? (
                      <div className="project-ports">
                        <dt>Ports</dt>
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
                  {isRunning && metric ? (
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
                        Stop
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
                          Stop
                        </button>
                        <IconButton
                          label={`Restart ${project.name}`}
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
                        Start
                      </button>
                    )}
                    <button
                      className="button button-quiet"
                      onClick={() => setLogs(project)}
                    >
                      <FileText size={14} />
                      Logs
                    </button>
                    <span className="spacer" />
                    <IconButton
                      label={`Edit ${project.name}`}
                      disabled={busy || isRunning}
                      onClick={() => setDialog(project)}
                    >
                      <Pencil size={14} />
                    </IconButton>
                    <IconButton
                      label={`Remove ${project.name}`}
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
            <h2>Nothing matches</h2>
            <p>Try another name or folder, or show all projects.</p>
            <button
              className="button button-secondary"
              onClick={() => {
                setQuery('');
                setFilter('all');
              }}
            >
              Clear filters
            </button>
          </div>
        ) : (
          <div className="empty-state projects-empty">
            <div className="empty-prompt" aria-hidden="true">
              <span>&gt;</span> npm run dev
              <i />
            </div>
            <h2>A home for every project.</h2>
            <p>
              Add a local folder and the command that starts it. Your files stay
              exactly where they are.
            </p>
            <button
              className="button button-primary"
              onClick={() => setDialog('new')}
            >
              <Plus size={16} />
              Add your first project
            </button>
          </div>
        )}
        <p className="page-note">
          CPU, memory and process count per project cover the whole process tree
          started from it.{' '}
          <button
            className="text-link"
            onClick={() => workspace.navigate('settings')}
          >
            Storage and security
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
            title="Remove project?"
            subtitle={`${remove.name} will be removed from OLUZA Shell.`}
            onClose={() => {
              if (!removing) setRemove(null);
            }}
          >
            <div className="confirm-body">
              <p>
                The folder and its files stay on disk. The project’s saved run
                logs are deleted. You can add the project again at any time.
              </p>
              {stacks.some((s) =>
                s.members.some((m) => m.projectId === remove.id),
              ) ? (
                <p>
                  It is also taken out of{' '}
                  {stacks
                    .filter((s) =>
                      s.members.some((m) => m.projectId === remove.id),
                    )
                    .map((s) => s.name)
                    .join(', ')}
                  .
                </p>
              ) : null}
            </div>
            <div className="form-footer">
              <button
                className="button button-secondary"
                disabled={removing}
                onClick={() => setRemove(null)}
              >
                Cancel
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
                Remove project
              </button>
            </div>
          </Modal>
        ) : null}
      </div>
    </div>
  );
}
