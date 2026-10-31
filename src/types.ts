export type Shell = 'powershell' | 'cmd';
export type Restart = 'never' | 'on-failure';
/** A permission mode the UI can request (`create_session`). */
export type Permission = 'user' | 'administrator';
// The unions below mirror the Rust enums in src-tauri/src/models.rs exactly.
export type SessionPermission = Permission | 'inherited-administrator';
export type SessionStatus = 'starting' | 'running' | 'exited';
export type Containment = 'job' | 'best-effort';
export type RestartState = 'idle' | 'waiting' | 'gave-up';
export type Page = 'terminal' | 'sessions' | 'projects' | 'settings';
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
}

export interface Project {
  id: string;
  name: string;
  directory: string;
  command: string;
  shell: Shell;
  restart: Restart;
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
}
export interface Resources {
  cpu: number;
  usedMemory: number;
  totalMemory: number;
  processCount: number;
  projects: ProjectResource[];
  sampledAt: number;
}
export interface AppInfo {
  version: string;
  storagePath: string;
  homeDirectory: string;
  elevated: boolean;
  platform: string;
  storageError: string | null;
}
export interface Bootstrap {
  info: AppInfo;
  projects: Project[];
  sessions: Session[];
  resources: Resources;
}
export interface OutputChunk {
  seq: number;
  data: number[];
}
export interface OutputEvent {
  id: string;
  chunk: OutputChunk;
}
export interface OutputSnapshot {
  chunks: OutputChunk[];
  truncated: boolean;
}

export const shellLabel = (shell: Shell) =>
  shell === 'powershell' ? 'PowerShell' : 'Command Prompt';
export const formatMemory = (bytes: number) => {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 MB';
  return bytes >= 1024 ** 3
    ? `${(bytes / 1024 ** 3).toFixed(1)} GB`
    : `${(bytes / 1024 ** 2).toFixed(0)} MB`;
};
