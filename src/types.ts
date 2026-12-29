import { t, type Language } from './i18n';
import type { CustomScheme } from './theme';

/** A shell id (`Shell` in src-tauri/src/models.rs). */
export type Shell =
  | 'powershell'
  | 'cmd'
  | 'pwsh'
  | 'git-bash'
  | `wsl:${string}`
  | `ssh:${string}`;
export type Restart = 'never' | 'on-failure';
/** A permission mode the UI can request (`create_session`). */
export type Permission = 'user' | 'administrator';
// The unions below mirror the Rust enums in src-tauri/src/models.rs exactly.
export type SessionPermission = Permission | 'inherited-administrator';
export type SessionStatus = 'starting' | 'running' | 'exited';
export type Containment = 'job' | 'best-effort' | 'wsl-best-effort';
export type RestartState = 'idle' | 'waiting' | 'gave-up';
export type Page =
  | 'terminal'
  | 'sessions'
  | 'hosts'
  | 'projects'
  | 'commands'
  | 'agents'
  | 'health'
  | 'settings'
  | 'about';
export type Layout = 1 | 2 | 4;

export interface Session {
  id: string;
  name: string;
  shell: Shell;
  directory: string;
  permission: SessionPermission;
  status: SessionStatus;
  pid: number | null;
  projectId: string | null;
  startedAt: number;
  exitCode: number | null;
  containment: Containment;
  /** Automatic restarts that led to this run. */
  restartCount: number;
  restartState: RestartState;
  /** When a waiting restart fires, in milliseconds since the Unix epoch. */
  restartAt: number | null;
  /** The folder the shell last reported; absent until it reports one. */
  cwd?: string;
  /** Absent for interactive and WSL sessions. */
  readiness?: 'starting' | 'ready';
  /** Kept running after the window closes. Absent means no. */
  pinned?: boolean;
  /** Runs in the pinned-session host; a pinned session that doesn't yet moves
   * there the next time it starts. */
  hosted?: boolean;
}

/** The tabs and panels, as `update_session_layout` receives them. */
export interface SessionArrangement {
  tabs: string[];
  panes: (string | null)[];
  layout: Layout;
  focusedPane: number;
  colSplit: number;
  rowSplit: number;
}

/** Divider positions are the first column's or row's share, in thousandths. */
export const SPLIT_MIN = 150;
export const SPLIT_MAX = 850;
export const SPLIT_EQUAL = 500;

export interface RestoredLayout {
  sessions: Session[];
  panes: (string | null)[];
  layout: Layout;
  focusedPane: number;
  colSplit: number;
  rowSplit: number;
  /** Open when the app last closed, and never brought back. */
  administratorSessions: number;
  /** Saved tabs that could not be started. */
  failed: number;
}

export interface Project {
  id: string;
  name: string;
  directory: string;
  command: string;
  shell: Shell;
  restart: Restart;
  env: EnvVar[];
  /** Run the PowerShell profile (PowerShell and PowerShell 7 only). */
  loadProfile: boolean;
  /** Notify when a run ends unexpectedly. */
  alertOnCrash: boolean;
  /** Notify at or above this CPU share (1–100) for 30 s; null is off. */
  alertCpuPercent: number | null;
  /** Notify at or above this many MB (1–65,536); null is off. */
  alertMemoryMb: number | null;
}

/** `ready`: a port opened · `started`: go on at once · `exit0`: a setup step that must exit 0 · `delay:N`: N seconds. */
export type WaitFor = 'ready' | 'started' | 'exit0' | `delay:${number}`;

export interface StackMember {
  projectId: string;
  waitFor: WaitFor;
  /** How long `ready` and `exit0` may take, in seconds (1–3,600). */
  timeoutSec: number;
}

/** Projects started in order and stopped in reverse. */
export interface Stack {
  id: string;
  name: string;
  members: StackMember[];
}

export type MemberState =
  'idle' | 'waiting' | 'starting' | 'ready' | 'failed' | 'stopping';
export type StackPhase =
  'idle' | 'starting' | 'started' | 'failed' | 'stopping';

export interface StackStatus {
  stackId: string;
  phase: StackPhase;
  members: { projectId: string; state: MemberState; message?: string }[];
}

/**
 * One project variable. A secret's value only ever travels to the back end:
 * what comes back has `isSet` and no `value`. Sending a secret without a value
 * keeps the stored one.
 */
export interface EnvVar {
  name: string;
  value?: string;
  secret: boolean;
  isSet: boolean;
}

/** A launch command a folder seems to be run with (`detect_project_commands`). */
export interface CommandSuggestion {
  label: string;
  command: string;
  name: string;
}

/** One variable read from a `.env` file, for the import preview. */
export interface ImportedVar {
  name: string;
  value: string;
  secret: boolean;
}

/** One saved run of a project (`list_project_logs`). Times are Unix seconds. */
export interface ProjectLogRun {
  logId: string;
  /** Version of the run's metadata file; 1 for files without the field. */
  schemaVersion: number;
  startedAt: number;
  endedAt: number | null;
  exitCode: number | null;
  bytes: number;
  truncated: boolean;
  command: string;
  shell: Shell;
  interrupted: boolean;
}

export interface ProjectLogContents {
  text: string;
  truncatedHead: boolean;
}

export interface ProjectResource {
  projectId: string;
  pid: number;
  cpu: number;
  memory: number;
  processCount: number;
  ports: number[];
}
export interface HistorySample {
  cpu: number;
  memory: number;
  processCount: number;
}
export interface Resources {
  cpu: number;
  usedMemory: number;
  totalMemory: number;
  processCount: number;
  projects: ProjectResource[];
  sampledAt: number;
}
/** Global CPU and memory, sent every second in their own event. */
export type GpuUsage = {
  name: string;
  utilization: number;
  usedMemory: number;
  totalMemory: number;
  otherAdapters: string[];
};
export type SystemUsage = Pick<
  Resources,
  'cpu' | 'usedMemory' | 'totalMemory'
> & { gpu: GpuUsage | null };
/** A notice from the back end: a code and its values, worded by `noticeText`. */
export type Notice = {
  code: 'port_in_use';
  holders: { port: number; pid: number; process: string | null }[];
};

export function noticeText(notice: Notice) {
  return notice.holders
    .map((holder) =>
      t('notices.portInUse', {
        port: holder.port,
        pid: holder.pid,
        owner: holder.process ?? t('notices.anotherProcess'),
      }),
    )
    .join(t('notices.separator'));
}

/** The Git branch of a session's folder. */
export interface BranchInfo {
  branch: string;
  detached: boolean;
  root: string;
  /** Uncommitted changes; null when not asked for or unknown. */
  dirty: boolean | null;
}

export type FileStatus =
  'modified' | 'added' | 'deleted' | 'renamed' | 'untracked' | 'conflicted';

/** A file that differs from HEAD (`git_changes.rs`). */
export interface ChangedFile {
  path: string;
  from: string | null;
  status: FileStatus;
  added: number | null;
  removed: number | null;
}

export type Changes =
  | { kind: 'notRepo' }
  | { kind: 'elevated' }
  | { kind: 'unavailable' }
  | {
      kind: 'repo';
      root: string;
      branch: string;
      files: ChangedFile[];
      more: number;
    };

/** A snapshot of a repository's files (`git_checkpoints.rs`). */
export interface Checkpoint {
  id: string;
  commit: string;
  /** Seconds since the Unix epoch. */
  at: number;
  label: string;
}

export interface Restored {
  before: Checkpoint;
  removed: number;
}

export interface FileDiff {
  text: string;
  binary: boolean;
  truncated: boolean;
}

export type AgentKind = 'claude' | 'codex';

/** A task on the agents board (`agent_tasks.rs`), with its agent's tab. */
export interface BoardTask {
  id: string;
  /** Shared by the agents given the same task together. */
  group: string;
  title: string;
  prompt: string;
  agent: AgentKind;
  repository: string;
  /** The branch it started from and merges into. */
  branch: string;
  base: string;
  copyBranch: string;
  folder: string;
  envFiles: string[];
  state: 'open' | 'merged' | 'discarded';
  /** Seconds since the Unix epoch. */
  createdAt: number;
  endedAt: number | null;
  sessionId: string | null;
}

export interface TaskPreparation {
  repository: string;
  branch: string;
  uncommitted: number;
  envFiles: string[];
  copyEnv: boolean | null;
}

export interface NewAgentTask {
  directory: string;
  title: string;
  prompt: string;
  agents: AgentKind[];
  copyEnv: boolean | null;
}

export type MergeCheck =
  | { kind: 'clean' }
  | { kind: 'conflicts'; files: string[] }
  | { kind: 'otherBranch'; current: string | null }
  | { kind: 'nothing' };

export interface TaskReview {
  /** The commit this review read; a merge names it. */
  result: string;
  files: ChangedFile[];
  more: number;
  merge: MergeCheck;
}

export type PortRefusal = 'system' | 'service' | 'access_denied' | 'this_app';

/** One listening TCP port, from `list_ports`. */
export interface PortRow {
  port: number;
  pid: number;
  process: string | null;
  sessionId: string | null;
  projectId: string | null;
  refusal: PortRefusal | null;
}

/** What stopping a process would end, from `plan_stop_port`. */
export interface StopPlan {
  pid: number;
  process: string | null;
  children: { pid: number; name: string }[];
  refusal: PortRefusal | null;
}

export interface AppInfo {
  version: string;
  storagePath: string;
  homeDirectory: string;
  elevated: boolean;
  platform: string;
  storageError: string | null;
  settingsError: string | null;
  /** The language the interface is shown in, from the `language` setting. */
  language: Language;
}
/** `settings.json`; ranges are enforced by the back end. */
export interface Settings {
  fontSize: number;
  scrollback: number;
  defaultShell: Shell;
  defaultDirectory: string;
  loadPowershellProfile: boolean;
  restoreSessions: boolean;
  showToolWslDistributions: boolean;
  /** Windows notifications for project alerts. */
  notifications: boolean;
  /** Look for an update at most once a day, at start-up. */
  automaticUpdates: boolean;
  /** `system` is Arabic when the Windows display language is Arabic. */
  language: 'system' | Language;
  /** `system` follows the Windows light or dark setting. */
  theme: 'system' | 'dark' | 'light';
  /** A built-in scheme id, or `custom` for the imported one. */
  terminalScheme: string;
  customScheme: CustomScheme | null;
  gpuRendering: boolean;
  /** Mark tabs with their command's status, through shell integration. */
  commandStatus: boolean;
  /** Colour the default prompt of new PowerShell and cmd sessions. */
  colouredPrompt: boolean;
  /** The prompt's colour, `#rrggbb`. */
  promptColour: string;
  /** Ctrl+C copies a selection, Ctrl+V pastes. */
  ctrlCopyPaste: boolean;
  /** Ctrl + / − / 0 and Ctrl+wheel zoom the terminal font. */
  zoomKeys: boolean;
  showTerminalUsage: boolean;
  showProjectsUsage: boolean;
  /** The notice that pinned sessions keep running was dismissed for good. */
  pinnedNoticeDismissed: boolean;
  /** A chime when a program in a tab asks for approval. */
  attentionSound: boolean;
  /** A chime when a program in a tab says it finished. */
  doneSound: boolean;
  /** Ordinary tabs keep their recent output, encrypted, across a restart. */
  keepOutput: boolean;
  /** Shortcuts the user changed: action id → keys. Defaults are not stored. */
  keybindings: Record<string, string>;
  /** WebView2 uses less memory after two minutes minimized or hidden. */
  reduceMemoryWhileMinimized: boolean;
  /** Each command and its output form a block with a gutter and a toolbar. */
  commandBlocks: boolean;
  /** What a file link in terminal output opens. */
  openFilesWith: 'vscode' | 'custom' | 'system';
  /** The editor program for `custom`. */
  editorCommand: string;
  /** Tabs show the Git branch of the session's folder. */
  showGitBranch: boolean;
  mcpEnabled: boolean;
  /** Agents may list and read SSH sessions. */
  mcpReadSsh: boolean;
  /** Agents may ask to take actions, each needing the user's approval. */
  mcpActions: boolean;
  /** Commands an agent may run in a folder without asking. */
  mcpRules: McpRule[];
  /** The app listens for paired phones on the local network. */
  phoneAccess: boolean;
  phonePort: number;
  /** How many agents of the agents board run at once (1 to 8). */
  maxAgents: number;
  /** What a board agent asks in its tab is shown in a dialog and on a phone. */
  agentQuestions: boolean;
}
/** An agent's action waiting for the user, from `mcp-approval`. */
/** A file or folder on an SSH host (`sftp.rs`). */
export interface SftpEntry {
  name: string;
  folder: boolean;
  link: boolean;
  size: number;
  modified: string;
  permissions: string;
}

export interface SftpListing {
  path: string;
  entries: SftpEntry[];
  more: number;
}

/** A key an SSH host offers (`ssh_trust.rs`). */
export interface HostKey {
  keyType: string;
  key: string;
  /** `SHA256:…`, as ssh shows it. */
  fingerprint: string;
}

export type HostCheck =
  | { status: 'known' }
  | { status: 'unknown'; keys: HostKey[] }
  | { status: 'changed'; keys: HostKey[] }
  | { status: 'skipped' };

/** A command the user always allows an agent to run in one folder. */
export interface McpRule {
  command: string;
  folder: string;
}

export interface McpPrompt {
  id: number;
  /** The tab the agent runs in; null when it runs outside OLUZA Shell. */
  tab: string | null;
  tool:
    | 'run_command'
    | 'start_project'
    | 'stop_project'
    | 'free_port'
    | 'create_checkpoint'
    | 'agent_command'
    | 'agent_edit'
    | 'agent_tool';
  /** The tab, project or port the action works on; a file or the agent's own
   * tool for its own question. */
  target: string;
  /** The folder a command would run in, when "Always allow" is offered; the
   * agent's folder for its own question. */
  folder: string | null;
  /** The agent's tab, when Claude Code or Codex asks this by itself: it can
   * be answered there too, and is allowed once only. */
  session: string | null;
  /** The exact command, or what the action does. */
  detail: string;
  /** Unix milliseconds by which it is denied. */
  deadline: number;
}
/** One call in "Recent calls". */
export interface McpCall {
  at: number;
  tool: string;
  session: string | null;
  allowed: boolean;
  /** Allowed without a dialog: "Allow for 10 minutes" or "Always allow". */
  granted: boolean;
}
/** A newer release, found by the back end. */
export interface UpdateInfo {
  version: string;
  notes: string;
}
export const defaultSettings: Settings = {
  fontSize: 13,
  scrollback: 5000,
  defaultShell: 'powershell',
  defaultDirectory: '',
  loadPowershellProfile: false,
  restoreSessions: true,
  showToolWslDistributions: false,
  notifications: true,
  automaticUpdates: true,
  language: 'en',
  theme: 'system',
  terminalScheme: 'ink',
  customScheme: null,
  gpuRendering: false,
  commandStatus: true,
  colouredPrompt: true,
  promptColour: '#ffb000',
  ctrlCopyPaste: false,
  zoomKeys: true,
  showTerminalUsage: true,
  showProjectsUsage: true,
  pinnedNoticeDismissed: false,
  attentionSound: true,
  doneSound: true,
  keepOutput: true,
  keybindings: {},
  reduceMemoryWhileMinimized: true,
  commandBlocks: true,
  openFilesWith: 'vscode',
  editorCommand: '',
  showGitBranch: true,
  mcpEnabled: false,
  mcpReadSsh: false,
  mcpActions: false,
  mcpRules: [],
  phoneAccess: false,
  phonePort: 47821,
  maxAgents: 4,
  agentQuestions: false,
};
/** A session's command, from `session-command-state`. `code` is missing in
 * shells that can't report one (cmd). */
export type CommandState =
  | { state: 'idle' }
  | { state: 'running' }
  | { state: 'waiting' }
  | { state: 'success'; code: number | null }
  | { state: 'failed'; code: number };
export type CommandStateEvent = CommandState & { id: string };
/** A program in a tab asked for the user (`session-attention`): `attention`
 * for an approval, `done` when it finished, `cleared` once the user typed in
 * the focused tab. `text` is empty for a bare bell. */
export interface AttentionEvent {
  id: string;
  kind: 'attention' | 'done' | 'cleared';
  text: string;
  name: string;
}
/** Whether Claude Code and Codex are set up to send those requests. */
export interface AgentToolStatus {
  configured: boolean;
  found: boolean;
  file: string;
}
export interface AgentStatus {
  claude: AgentToolStatus;
  codex: AgentToolStatus;
}
/** One shell the back end looked for. */
export interface ShellEntry {
  id: Shell;
  label: string;
  available: boolean;
}
export interface Bootstrap {
  info: AppInfo;
  projects: Project[];
  stacks: Stack[];
  stackStatuses: StackStatus[];
  sessions: Session[];
  resources: Resources;
  shells: ShellEntry[];
}
/** The result of `attach_output`; the output itself arrives as raw frames. */
export interface AttachedOutput {
  subscription: number;
  truncated: boolean;
}

export const containmentLabel = (containment: Containment) =>
  containment === 'wsl-best-effort'
    ? t('containment.wslLabel')
    : t('containment.label');
export const containmentNote = (containment: Containment) =>
  containment === 'wsl-best-effort'
    ? t('containment.wslNote')
    : t('containment.note');
export const loadsProfile = (shell: Shell) =>
  shell === 'powershell' || shell === 'pwsh';
export const isWsl = (shell: Shell) => shell.startsWith('wsl:');
export const isSsh = (shell: Shell) => shell.startsWith('ssh:');

/** How "Pin session" treats a session that runs in the window. */
export type PinMode = 'auto' | 'restartNow' | 'onNextStart';

/** What `pin_session` did. */
export interface PinResult {
  /** Absent when a command runs and the user has to choose first. */
  session: Session | null;
  /** The session the new one replaced in its tab, after a restart. */
  replaced: string | null;
  busy: boolean;
}

/** Administrator, SSH and project sessions can't be pinned (yet). */
export const canPin = (session: Session) =>
  session.permission === 'user' && !isSsh(session.shell) && !session.projectId;

/** A pinned session the window can close without stopping. */
export const keptRunning = (session: Session) =>
  Boolean(session.pinned && session.hosted) && session.status === 'running';
/** The host id of an `ssh:<id>` shell. */
export const hostIdOf = (shell: Shell) => shell.slice('ssh:'.length);

/** A saved SSH host (`Host` in src-tauri/src/ssh.rs). */
/** A command saved to run again (`commands.json`). */
export interface SavedCommand {
  /** Empty for one that is being added. */
  id: string;
  name: string;
  command: string;
  /** The project it runs in; none for one that runs anywhere. */
  projectId?: string;
}
/** A script or target of a project (`project_tasks.rs`). */
export interface ProjectTask {
  name: string;
  command: string;
  /** What it runs, or its comment; may be empty. */
  detail: string;
}
export interface TaskGroup {
  /** The file that lists them, such as `package.json`. */
  source: string;
  tasks: ProjectTask[];
}
/** Where a new tab for a line opens (`LineTarget` in the back end). */
export interface LineTarget {
  projectId: string | null;
  /** The session whose shell and folder it takes. */
  beside: string | null;
}
export interface Host {
  id: string;
  name: string;
  host: string;
  port: number;
  user: string;
  identityFile?: string;
  jumpHost?: string;
  /** One of the 6 group tints (0–5). */
  groupColor?: number;
  /** The tmux session opened or joined on connect; none for a plain shell. */
  tmux?: string;
  /** Local ports forwarded to the host while connected. */
  forwards?: Forward[];
  /** The server page may start, stop and restart things there. */
  control?: boolean;
}

// The server page, mirroring src-tauri/src/server.rs. Sizes are in bytes.
export interface ServerOverview {
  hostName: string;
  os: string;
  kernel: string;
  uptimeSeconds: number | null;
  load: number[];
  cores: number | null;
  cpu: number | null;
  memoryTotal: number | null;
  memoryUsed: number | null;
  swapTotal: number | null;
  swapUsed: number | null;
  received: number | null;
  sent: number | null;
  disks: {
    device: string;
    mount: string;
    total: number;
    used: number;
    percent: number;
  }[];
  logins: string[];
  /** Unit names; null without systemd. */
  failedServices: string[] | null;
  runningServices: number | null;
  /** Null where Docker can't be asked. */
  containers: { running: number; total: number; troubled: string[] } | null;
  rebootNeeded: boolean;
}
export type ServerPart<T> =
  { status: 'ready'; items: T[] } | { status: 'unavailable'; reason: string };
export interface ServerService {
  name: string;
  active: string;
  sub: string;
  description: string;
  /** Keeps the server reachable: changed only from a terminal. */
  guarded: boolean;
}
export interface ServerContainer {
  id: string;
  name: string;
  image: string;
  state: string;
  status: string;
  ports: string;
}
export interface ServerActivity {
  processes: ServerPart<{
    pid: number;
    user: string;
    cpu: number;
    memory: number;
    elapsed: string;
    command: string;
  }>;
  ports: ServerPart<{
    port: number;
    addresses: string[];
    process: string | null;
    open: boolean;
  }>;
}
export interface ServerTarget {
  kind: 'service' | 'container';
  name: string;
}
export type ServerVerb = 'start' | 'stop' | 'restart';
export type LogPriority = 'all' | 'warning' | 'error';
/** What the page keeps reading over one open connection. */
export type ServerLive =
  | { view: 'overview' }
  | { view: 'logs'; target: ServerTarget | null; priority: LogPriority };
export type ServerEvent =
  | { event: 'overview'; overview: ServerOverview }
  | { event: 'lines'; lines: string[] }
  | { event: 'ended'; code: string; message: string };
export type ServerFactKey =
  | 'state'
  | 'result'
  | 'health'
  | 'exitCode'
  | 'since'
  | 'pid'
  | 'cpu'
  | 'memory'
  | 'memoryUse'
  | 'traffic'
  | 'tasks'
  | 'restarts'
  | 'restartPolicy'
  | 'boot'
  | 'image'
  | 'networks'
  | 'mounts'
  | 'created'
  | 'file';
export interface ServerDetail {
  guarded: boolean;
  facts: ServerPart<{ key: ServerFactKey; value: string }>;
  logs: ServerPart<string>;
}
export interface ServerActionCommand {
  command: string;
  terminal: string;
}
export interface ServerActionResult {
  ok: boolean;
  needsTerminal: boolean;
  output: string;
}
/** `127.0.0.1:localPort` here reaches `remoteHost:remotePort` on the host. */
export interface Forward {
  localPort: number;
  remoteHost: string;
  remotePort: number;
}
export type HostInput = Omit<Host, 'id'>;

/** A `Host` entry of ~/.ssh/config (`ImportedHost` in ssh.rs). */
export interface ImportedHost {
  alias: string;
  hostName: string;
  user: string | null;
  port: number | null;
  identityFile: string | null;
  proxyJump: string | null;
  /** Why it can't be added as it is; such an entry is shown but never sent. */
  problem: string | null;
}
export interface ConfigImport {
  hosts: ImportedHost[];
  notes: string[];
}
/** `session-disconnected`: an SSH session ended with exit code 255. */
export interface DisconnectEvent {
  id: string;
  message: string;
}
/** An SSH tab that was restored and never connected. */
export const isNotConnected = (s: Session) =>
  isSsh(s.shell) && s.status === 'exited' && s.exitCode === null;
export const shellLabel = (shell: Shell) => {
  if (shell === 'powershell') return 'PowerShell';
  if (shell === 'cmd') return 'Command Prompt';
  if (shell === 'pwsh') return 'PowerShell 7';
  if (shell === 'git-bash') return 'Git Bash';
  if (isSsh(shell)) return 'SSH';
  return shell.slice('wsl:'.length);
};
export const shellDetail = (shell: Shell) => {
  if (shell === 'powershell') return 'Windows PowerShell 5.1';
  if (shell === 'cmd') return t('shells.cmd');
  if (shell === 'pwsh') return t('shells.pwsh');
  if (shell === 'git-bash') return t('shells.gitBash');
  if (isSsh(shell)) return 'ssh.exe';
  return t('shells.wsl');
};
/** What the prompt of a command looks like in this shell. */
export const shellPrompt = (shell: Shell) =>
  shell === 'powershell' || shell === 'pwsh' ? '>' : '$';
/** WSL distributions that a tool owns (podman, Docker Desktop, Rancher Desktop). */
export const isToolDistribution = (shell: Shell) =>
  /^wsl:(podman-machine|docker-desktop|rancher-desktop)/i.test(shell);
/**
 * Shells to choose from: the detected list, minus tool distributions unless
 * `showTool` is on, plus `keep` (a shell already in use) if it is not on it.
 */
export const shellChoices = (
  shells: ShellEntry[],
  keep?: Shell,
  showTool = false,
) => {
  const shown = shells.filter(
    (s) => showTool || s.id === keep || !isToolDistribution(s.id),
  );
  return !keep || shown.some((s) => s.id === keep)
    ? shown
    : [...shown, { id: keep, label: shellLabel(keep), available: false }];
};
// The LTR isolate keeps "262 MB" in that order inside Arabic text.
const ltr = (text: string) => `⁦${text}⁩`;

export const formatMemory = (bytes: number) => {
  if (!Number.isFinite(bytes) || bytes <= 0)
    return ltr(t('units.mb', { value: 0 }));
  return ltr(
    bytes >= 1024 ** 3
      ? t('units.gb', { value: (bytes / 1024 ** 3).toFixed(1) })
      : t('units.mb', { value: (bytes / 1024 ** 2).toFixed(0) }),
  );
};

// The Health page, mirroring src-tauri/src/health.rs. Memory is in bytes.
export interface HealthInterface {
  total: number;
  browser: number;
  renderer: number;
  gpu: number;
  utility: number;
  other: number;
  processes: number;
}
export interface TabMemory {
  id: string;
  name: string;
  privateBytes: number;
  processes: number;
  topProcess: string | null;
}
export interface HealthNow {
  /** Unix seconds. */
  at: number;
  app: number;
  appWorkingSet: number;
  handles: number;
  threads: number;
  interface: HealthInterface;
  tabsTotal: number;
  /** Every open session, tabs and project commands. */
  sessions: number;
  /** Largest first. */
  tabs: TabMemory[];
}
/** Five minutes: the average and the peak of each total. */
export interface HealthPoint {
  /** Unix seconds at the start of the five minutes. */
  at: number;
  app: number;
  appPeak: number;
  interface: number;
  interfacePeak: number;
  tabs: number;
  tabsPeak: number;
  handles: number;
  threads: number;
}
export interface HealthLeak {
  appPerHour: number | null;
  interfacePerHour: number | null;
  growing: boolean;
}
export interface HealthReport {
  now: HealthNow | null;
  history: HealthPoint[];
  leak: HealthLeak;
}
/** One day's report (`health/reports/YYYY-MM-DD.json`), in brief. */
export interface HealthDay {
  date: string;
  uptimeSecs: number;
  starts: number;
  appPeak: number;
  appAverage: number;
  interfacePeak: number;
  tabsPeak: number;
  peakSessions: number;
  sessionsOpened: number;
  panics: number;
  stalls: number;
  leakWarnings: number;
  sshDisconnects: number;
  mcpCalls: number;
  mcpRefusals: number;
  /** A crash, a stall or a leak warning. */
  flagged: boolean;
}
export interface FreedMemory {
  before: HealthNow;
  after: HealthNow;
}

/** A paired phone, from `phone_status`. Times are Unix seconds. */
export interface PhoneDevice {
  id: string;
  name: string;
  tiers: string[];
  pairedAt: number;
  lastSeen: number | null;
}
/** The listener and the phones, from `phone_status`. */
export interface PhoneStatus {
  running: boolean;
  port: number | null;
  fingerprint: string | null;
  devices: PhoneDevice[];
  /** `devices.json` is from a newer app or damaged, and is left alone. */
  devicesLocked: boolean;
  /** Unix seconds until which the pairing QR code works. */
  pairingUntil: number | null;
  request: { name: string; code: string } | null;
}
/** What the phone scans, from `phone_open_pairing`. */
export interface PhoneInvite {
  payload: string;
  svg: string;
  until: number;
}
