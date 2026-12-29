import { Channel, invoke, isTauri } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type {
  FreedMemory,
  HealthDay,
  HealthNow,
  HealthReport,
  CommandSuggestion,
  ImportedVar,
  AttachedOutput,
  Bootstrap,
  HistorySample,
  Project,
  ProjectLogContents,
  ProjectLogRun,
  Resources,
  RestoredLayout,
  PinMode,
  PinResult,
  Session,
  SessionArrangement,
  Settings,
  Shell,
  SystemUsage,
  ShellEntry,
  Permission,
  Stack,
  StackStatus,
  CommandStateEvent,
  UpdateInfo,
  BranchInfo,
  Changes,
  Checkpoint,
  FileDiff,
  Restored,
  PortRow,
  StopPlan,
  Notice,
  Host,
  HostCheck,
  ServerActionCommand,
  ServerActionResult,
  ServerActivity,
  ServerContainer,
  ServerDetail,
  ServerEvent,
  ServerLive,
  ServerPart,
  ServerService,
  ServerTarget,
  ServerVerb,
  SftpListing,
  HostInput,
  ConfigImport,
  ImportedHost,
  DisconnectEvent,
  AttentionEvent,
  AgentStatus,
  McpCall,
  PhoneInvite,
  PhoneStatus,
  McpPrompt,
  BoardTask,
  SavedCommand,
  TaskGroup,
  LineTarget,
  NewAgentTask,
  TaskPreparation,
  TaskReview,
} from './types';
import { errorMessage as plainMessage, toAppError } from './errors';
import { currentLanguage, t, type Language } from './i18n';

export { AppError } from './errors';

/**
 * The text to show for an error. In English it is the back end's message, the
 * most specific one; in another language, the text for its error code. The
 * English message stays the fallback for a code the frontend doesn't know.
 */
export function errorMessage(error: unknown): string {
  return plainMessage(error, (code) =>
    currentLanguage() === 'en' ? undefined : t(`errors.codes.${code}`),
  );
}
export type { ErrorCode } from './errors';

export const desktop = isTauri();

function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  if (!desktop) return Promise.reject(new Error(t('errors.desktopOnly')));
  // The back end rejects with { code, message }; callers get an AppError.
  return invoke<T>(command, args).catch((error: unknown) => {
    throw toAppError(error);
  });
}

export const api = {
  bootstrap: () => call<Bootstrap>('bootstrap'),
  getProjectHistory: (projectId: string) =>
    call<HistorySample[]>('get_project_history', { projectId }),
  refreshShells: () => call<ShellEntry[]>('refresh_shells'),
  getSettings: () => call<Settings>('get_settings'),
  getLanguage: () => call<Language>('get_language'),
  isDevBuild: () => call<boolean>('is_dev_build'),
  saveSettings: (settings: Settings) =>
    call<Settings>('save_settings', { settings }),
  createSession: (shell: Shell, permission: Permission = 'user') =>
    call<Session>('create_session', {
      shell,
      permission,
      directory: null,
    }),
  listProjectTasks: (projectId: string) =>
    call<TaskGroup[]>('list_project_tasks', { projectId }),
  listSavedCommands: () => call<SavedCommand[]>('list_saved_commands'),
  saveCommand: (command: SavedCommand) =>
    call<SavedCommand[]>('save_command', { command }),
  removeSavedCommand: (id: string) =>
    call<SavedCommand[]>('remove_saved_command', { id }),
  runLineHere: (session: string, line: string) =>
    call<boolean>('run_line_here', { session, line }),
  runLineInTab: (target: LineTarget, name: string, line: string) =>
    call<Session>('run_line_in_tab', { target, name, line }),
  listHosts: () => call<Host[]>('list_hosts'),
  addHost: (host: HostInput) => call<Host[]>('add_host', { host }),
  updateHost: (host: Host) => call<Host[]>('update_host', { host }),
  sshCheckHost: (id: string) => call<HostCheck>('ssh_check_host', { id }),
  serverDetail: (id: string, target: ServerTarget) =>
    call<ServerDetail>('server_detail', { id, target }),
  serverServices: (id: string) =>
    call<ServerPart<ServerService>>('server_services', { id }),
  serverContainers: (id: string) =>
    call<ServerPart<ServerContainer>>('server_containers', { id }),
  serverActivity: (id: string) =>
    call<ServerActivity>('server_activity', { id }),
  serverActionCommand: (id: string, target: ServerTarget, verb: ServerVerb) =>
    call<ServerActionCommand>('server_action_command', { id, target, verb }),
  serverAction: (id: string, target: ServerTarget, verb: ServerVerb) =>
    call<ServerActionResult>('server_action', { id, target, verb }),
  setHostControl: (id: string, on: boolean) =>
    call<Host[]>('set_host_control', { id, on }),
  sftpList: (id: string, path: string) =>
    call<SftpListing>('sftp_list', { id, path }),
  sftpDownload: (id: string, remote: string, local: string) =>
    call<void>('sftp_download', { id, remote, local }),
  sftpExisting: (id: string, folder: string, names: string[]) =>
    call<string[]>('sftp_existing', { id, folder, names }),
  sftpUpload: (id: string, local: string, remoteFolder: string) =>
    call<void>('sftp_upload', { id, local, remoteFolder }),
  sshTrustHost: (id: string, keyType: string, key: string) =>
    call<void>('ssh_trust_host', { id, keyType, key }),
  sshGenerateKey: (id: string) => call<string>('ssh_generate_key', { id }),
  sshInstallKeyCommand: (id: string, publicKeyFile: string) =>
    call<string>('ssh_install_key_command', { id, publicKeyFile }),
  removeHost: (id: string) => call<Host[]>('remove_host', { id }),
  importSshConfig: () => call<ConfigImport>('import_ssh_config'),
  addImportedHosts: (entries: ImportedHost[]) =>
    call<Host[]>('add_imported_hosts', { entries }),
  hostPublicKey: (identityFile: string) =>
    call<string>('host_public_key', { identityFile }),
  /** Returns a new session; the caller moves the tab onto its id. */
  reconnectSession: (id: string) => call<Session>('reconnect_session', { id }),
  closeSession: (id: string) => call<void>('close_session', { id }),
  pinSession: (id: string, pinned: boolean, mode: PinMode = 'auto') =>
    call<PinResult>('pin_session', { id, pinned, mode }),
  createPinnedSession: (shell: Shell) =>
    call<Session>('create_pinned_session', { shell }),
  listPinnedSessions: () => call<Session[]>('list_pinned_sessions'),
  stopPinnedSessions: () => call<void>('stop_pinned_sessions'),
  renameSession: (id: string, name: string) =>
    call<Session>('rename_session', { id, name }),
  updateSessionLayout: (layout: SessionArrangement) =>
    call<void>('update_session_layout', { layout }),
  restoreSessions: () => call<RestoredLayout>('restore_sessions'),
  clearSavedOutput: () => call<void>('clear_saved_output'),
  saveOutput: (path: string, contents: string) =>
    call<void>('save_output', { path, contents }),
  getHealth: () => call<HealthReport>('get_health'),
  freeMemory: () => call<FreedMemory>('free_memory'),
  exportHealthCsv: (path: string) => call<void>('export_health_csv', { path }),
  clearHealthHistory: () => call<HealthReport>('clear_health_history'),
  getHealthReports: () => call<HealthDay[]>('get_health_reports'),
  exportHealthReports: (path: string) =>
    call<void>('export_health_reports', { path }),
  write: (id: string, data: string) =>
    call<void>('write_terminal', { id, data }),
  setFocusedSession: (id: string | null) =>
    call<void>('set_focused_session', { id }),
  resize: (id: string, cols: number, rows: number) =>
    call<void>('resize_terminal', { id, cols, rows }),
  detectProjectCommands: (dir: string) =>
    call<CommandSuggestion[]>('detect_project_commands', { dir }),
  listEnvFiles: (dir: string) => call<string[]>('list_env_files', { dir }),
  readEnvFile: (path: string) => call<ImportedVar[]>('read_env_file', { path }),
  saveProject: (project: Project) =>
    call<Project[]>('save_project', { project }),
  removeProject: (id: string) => call<Project[]>('remove_project', { id }),
  startProject: (id: string) => call<Session>('start_project', { id }),
  stopProject: (id: string) => call<void>('stop_project', { id }),
  restartProject: (id: string) => call<Session>('restart_project', { id }),
  saveStack: (stack: Stack) => call<Stack[]>('save_stack', { stack }),
  removeStack: (id: string) => call<Stack[]>('remove_stack', { id }),
  /** Resolves once the first member is on its way; progress comes as events. */
  startStack: (id: string) => call<StackStatus>('start_stack', { id }),
  stopStack: (id: string) => call<StackStatus>('stop_stack', { id }),
  restartStack: (id: string) => call<StackStatus>('restart_stack', { id }),
  listProjectLogs: (projectId: string) =>
    call<ProjectLogRun[]>('list_project_logs', { projectId }),
  readProjectLog: (projectId: string, logId: string) =>
    call<ProjectLogContents>('read_project_log', { projectId, logId }),
  openProjectLogFolder: (projectId: string) =>
    call<void>('open_project_log_folder', { projectId }),
  openDiagnosticsFolder: () => call<void>('open_diagnostics_folder'),
  logRendererFallback: (reason: string) =>
    call<void>('log_renderer_fallback', { reason }),
  logTerminalStall: (pageError: string | null) =>
    call<void>('log_terminal_stall', { pageError }),
  openUrl: (url: string) => call<void>('open_url', { url }),
  /** The file a reference names, or null when it is not a real local file. */
  checkFileLink: (reference: string, cwd: string | null) =>
    call<{ path: string } | null>('check_file_link', { reference, cwd }),
  openFileLink: (
    reference: string,
    cwd: string | null,
    line: number | null,
    col: number | null,
  ) => call<void>('open_file_link', { reference, cwd, line, col }),
  gitBranch: (directory: string, withDirty: boolean) =>
    call<BranchInfo | null>('git_branch', { directory, withDirty }),
  gitChanges: (directory: string) =>
    call<Changes>('git_changes', { directory }),
  gitFileDiff: (
    directory: string,
    path: string,
    from: string | null,
    untracked: boolean,
  ) =>
    call<FileDiff | null>('git_file_diff', {
      directory,
      path,
      from,
      untracked,
    }),
  gitCheckpoints: (directory: string) =>
    call<Checkpoint[]>('git_checkpoints', { directory }),
  gitCheckpointCreate: (directory: string, label: string) =>
    call<Checkpoint>('git_checkpoint_create', { directory, label }),
  gitCheckpointRestore: (directory: string, id: string, beforeLabel: string) =>
    call<Restored>('git_checkpoint_restore', { directory, id, beforeLabel }),
  agentTasks: () => call<BoardTask[]>('agent_tasks'),
  agentTaskPrepare: (directory: string) =>
    call<TaskPreparation>('agent_task_prepare', { directory }),
  agentTaskCreate: (task: NewAgentTask) =>
    call<BoardTask[]>('agent_task_create', { task }),
  agentTaskResume: (id: string) => call<BoardTask>('agent_task_resume', { id }),
  agentTaskReview: (id: string) =>
    call<TaskReview>('agent_task_review', { id }),
  agentTaskDiff: (
    id: string,
    result: string,
    path: string,
    from: string | null,
  ) => call<FileDiff>('agent_task_diff', { id, result, path, from }),
  agentTaskMerge: (id: string, result: string, message: string) =>
    call<BoardTask>('agent_task_merge', { id, result, message }),
  agentTaskDiscard: (id: string) =>
    call<BoardTask>('agent_task_discard', { id }),
  agentTaskRestore: (id: string) =>
    call<BoardTask>('agent_task_restore', { id }),
  /** Leaves an agent's own question to its tab. */
  agentQuestionToTab: (id: number) =>
    call<boolean>('agent_question_to_tab', { id }),
  mcpPendingApproval: () => call<McpPrompt | null>('mcp_pending_approval'),
  answerMcpApproval: (
    id: number,
    allow: boolean,
    remember?: 'tenMinutes' | 'always',
  ) =>
    call<boolean>('answer_mcp_approval', {
      id,
      allow,
      remember: remember ?? null,
    }),
  mcpRecentCalls: () => call<McpCall[]>('mcp_recent_calls'),
  phoneStatus: () => call<PhoneStatus>('phone_status'),
  phoneOpenPairing: () => call<PhoneInvite>('phone_open_pairing'),
  phoneClosePairing: () => call<void>('phone_close_pairing'),
  phoneAllow: () => call<void>('phone_allow'),
  phoneDeny: () => call<void>('phone_deny'),
  phoneRevoke: (id: string) => call<boolean>('phone_revoke', { id }),
  phoneSetTerminalView: (id: string, allowed: boolean) =>
    call<boolean>('phone_set_terminal_view', { id, allowed }),
  phoneSetTerminalWrite: (id: string, allowed: boolean) =>
    call<boolean>('phone_set_terminal_write', { id, allowed }),
  phoneSetTerminalCreate: (id: string, allowed: boolean) =>
    call<boolean>('phone_set_terminal_create', { id, allowed }),
  phoneSetApprovals: (id: string, allowed: boolean) =>
    call<boolean>('phone_set_approvals', { id, allowed }),
  phoneSetActions: (id: string, allowed: boolean) =>
    call<boolean>('phone_set_actions', { id, allowed }),
  disconnectMcpAgents: () => call<void>('disconnect_mcp_agents'),
  mcpBridgePath: () => call<string>('mcp_bridge_path'),
  mcpConnectAgent: (agent: 'claude' | 'codex') =>
    call<string>('mcp_connect_agent', { agent }),
  listPorts: () => call<PortRow[]>('list_ports'),
  planStopPort: (pid: number) => call<StopPlan>('plan_stop_port', { pid }),
  stopPortProcess: (pid: number, port: number) =>
    call<void>('stop_port_process', { pid, port }),
  checkForUpdates: () => call<UpdateInfo | null>('check_for_updates'),
  pendingUpdate: () => call<UpdateInfo | null>('pending_update'),
  lastUpdateCheck: () => call<number | null>('last_update_check'),
  downloadUpdate: () => call<void>('download_update'),
  installUpdate: () => call<void>('install_update'),
  agentStatus: () => call<AgentStatus>('agent_status'),
  configureClaude: () => call<AgentStatus>('configure_claude'),
  configureCodex: () => call<AgentStatus>('configure_codex'),
};

/** One output frame: the sequence number of its newest chunk and raw bytes. */
export type OutputFrame = (seq: number, data: Uint8Array) => void;

export interface OutputAttachment {
  /** Earlier output was trimmed from the session's in-memory history. */
  truncated: boolean;
  /** Tells the back end every frame up to `seq` has been written into xterm. */
  ack: (seq: number) => void;
  detach: () => void;
}

/**
 * Streams a session's output: its history arrives as the first frame, then new
 * output in batches. Each message is an ArrayBuffer that starts with an 8-byte
 * little-endian sequence number. Frames can arrive before this resolves.
 */
export async function attachOutput(
  id: string,
  onFrame: OutputFrame,
): Promise<OutputAttachment> {
  let attached = true;
  const channel = new Channel<ArrayBuffer>((buffer) => {
    if (!attached || buffer.byteLength < 8) return;
    const seq = Number(new DataView(buffer).getBigUint64(0, true));
    onFrame(seq, new Uint8Array(buffer, 8));
  });
  const { subscription, truncated } = await call<AttachedOutput>(
    'attach_output',
    { id, channel },
  );
  return {
    truncated,
    ack: (seq) => {
      if (attached) void call<void>('ack_output', { id, seq }).catch(() => {});
    },
    detach: () => {
      if (!attached) return;
      attached = false;
      void call<void>('detach_output', { id, subscription }).catch(() => {});
    },
  };
}

export async function connectEvents(
  onSession: (session: Session) => void,
  onResources: (resources: Resources) => void,
  onShells: (shells: ShellEntry[]) => void,
  onNotice: (notice: Notice) => void,
  onOpenProjects: () => void,
  onUpdate: (update: UpdateInfo) => void,
  onSystem: (usage: SystemUsage) => void,
  onStack: (status: StackStatus) => void,
  onCommand: (event: CommandStateEvent) => void,
  onDisconnected: (event: DisconnectEvent) => void,
  onAttention: (event: AttentionEvent) => void,
  onFocusSession: (id: string) => void,
  onOpenHealth: () => void,
) {
  const subscriptions = await Promise.allSettled([
    listen<Session>('session-changed', ({ payload }) => onSession(payload)),
    listen<Resources>('resources', ({ payload }) => onResources(payload)),
    listen<ShellEntry[]>('shells-changed', ({ payload }) => onShells(payload)),
    listen<Notice>('notice', ({ payload }) => onNotice(payload)),
    listen<null>('open-projects', () => onOpenProjects()),
    listen<UpdateInfo>('update-available', ({ payload }) => onUpdate(payload)),
    listen<SystemUsage>('system-usage', ({ payload }) => onSystem(payload)),
    listen<StackStatus>('stack-changed', ({ payload }) => onStack(payload)),
    listen<CommandStateEvent>('session-command-state', ({ payload }) =>
      onCommand(payload),
    ),
    listen<DisconnectEvent>('session-disconnected', ({ payload }) =>
      onDisconnected(payload),
    ),
    listen<AttentionEvent>('session-attention', ({ payload }) =>
      onAttention(payload),
    ),
    listen<string>('focus-session', ({ payload }) => onFocusSession(payload)),
    listen<null>('open-health', () => onOpenHealth()),
  ]);
  // The back end samples projects every 2 s and global CPU and memory every
  // 1 s while the window is visible, and every 10 s while it is hidden.
  const reportVisibility = () =>
    void call<void>('set_monitor_active', {
      active: document.visibilityState === 'visible',
    }).catch(() => {});
  document.addEventListener('visibilitychange', reportVisibility);
  reportVisibility();
  const stopVisibility = () =>
    document.removeEventListener('visibilitychange', reportVisibility);
  if (subscriptions.some((s) => s.status === 'rejected')) {
    stopVisibility();
    subscriptions.forEach((s) => {
      if (s.status === 'fulfilled') s.value();
    });
    throw new Error(t('errors.events'));
  }
  return () => {
    stopVisibility();
    subscriptions.forEach((s) => {
      if (s.status === 'fulfilled') s.value();
    });
  };
}

/** New Health figures, once a minute. Returns the unsubscribe function. */
export function onHealth(handler: (now: HealthNow) => void) {
  if (!desktop) return () => {};
  const stop = listen<HealthNow>('health', ({ payload }) => handler(payload));
  return () => void stop.then((unlisten) => unlisten());
}

/** The agent action waiting for the user changes: shown, or gone (null). */
export function onMcpApproval(handler: (prompt: McpPrompt | null) => void) {
  if (!desktop) return () => {};
  const stop = listen<McpPrompt | null>('mcp-approval', ({ payload }) =>
    handler(payload),
  );
  return () => void stop.then((unlisten) => unlisten());
}

/** Files dropped on the window, as paths. Returns the unsubscribe function. */
export function onFilesDropped(handler: (paths: string[]) => void) {
  if (!desktop) return () => {};
  const stop = listen<{ paths: string[] }>('tauri://drag-drop', ({ payload }) =>
    handler(payload.paths ?? []),
  );
  return () => void stop.then((unlisten) => unlisten());
}

let opening: Promise<unknown> = Promise.resolve();

/**
 * Keeps reading a server into `onEvent` until the returned function is
 * called. The back end keeps one view open: a new one ends the one before.
 * One that is no longer `wanted` when its turn comes never opens.
 */
export async function watchServer(
  id: string,
  live: ServerLive,
  onEvent: (event: ServerEvent) => void,
  wanted: () => boolean,
): Promise<() => void> {
  let open = true;
  const channel = new Channel<ServerEvent>((event) => {
    if (open) onEvent(event);
  });
  // One after another: the back end keeps only the view that opened last.
  const opened = opening.then(() =>
    wanted() ? call<number>('server_watch', { id, live, channel }) : null,
  );
  opening = opened.catch(() => {});
  const watch = await opened;
  if (watch === null) return () => {};
  return () => {
    if (!open) return;
    open = false;
    void call<void>('server_unwatch', { watch }).catch(() => {});
  };
}
