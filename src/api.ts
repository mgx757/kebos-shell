import { invoke, isTauri } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type {
  Bootstrap,
  OutputEvent,
  OutputSnapshot,
  Project,
  ProjectLogContents,
  ProjectLogRun,
  Resources,
  Session,
  Shell,
  Permission,
} from './types';
import { toAppError } from './errors';

export { AppError, errorMessage } from './errors';
export type { ErrorCode } from './errors';

export const desktop = isTauri();

function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  if (!desktop)
    return Promise.reject(
      new Error(
        'Open the Windows desktop app to use this feature. Run npm run desktop.',
      ),
    );
  // The back end rejects with { code, message }; callers get an AppError.
  return invoke<T>(command, args).catch((error: unknown) => {
    throw toAppError(error);
  });
}

export const api = {
  bootstrap: () => call<Bootstrap>('bootstrap'),
  createSession: (shell: Shell, permission: Permission = 'user') =>
    call<Session>('create_session', {
      shell,
      permission,
      directory: null,
    }),
  closeSession: (id: string) => call<void>('close_session', { id }),
  write: (id: string, data: string) =>
    call<void>('write_terminal', { id, data }),
  resize: (id: string, cols: number, rows: number) =>
    call<void>('resize_terminal', { id, cols, rows }),
  output: (id: string) => call<OutputSnapshot>('get_output', { id }),
  saveProject: (project: Project) =>
    call<Project[]>('save_project', { project }),
  removeProject: (id: string) => call<Project[]>('remove_project', { id }),
  startProject: (id: string) => call<Session>('start_project', { id }),
  stopProject: (id: string) => call<void>('stop_project', { id }),
  restartProject: (id: string) => call<Session>('restart_project', { id }),
  listProjectLogs: (projectId: string) =>
    call<ProjectLogRun[]>('list_project_logs', { projectId }),
  readProjectLog: (projectId: string, logId: string) =>
    call<ProjectLogContents>('read_project_log', { projectId, logId }),
  openProjectLogFolder: (projectId: string) =>
    call<void>('open_project_log_folder', { projectId }),
  openDiagnosticsFolder: () => call<void>('open_diagnostics_folder'),
};

type OutputListener = (chunk: OutputEvent['chunk']) => void;
const outputListeners = new Map<string, Set<OutputListener>>();

export function subscribeOutput(id: string, listener: OutputListener) {
  const listeners = outputListeners.get(id) ?? new Set<OutputListener>();
  listeners.add(listener);
  outputListeners.set(id, listeners);
  return () => {
    listeners.delete(listener);
    if (!listeners.size) outputListeners.delete(id);
  };
}

export async function connectEvents(
  onSession: (session: Session) => void,
  onResources: (resources: Resources) => void,
) {
  const subscriptions = await Promise.allSettled([
    listen<OutputEvent>('terminal-output', ({ payload }) =>
      outputListeners.get(payload.id)?.forEach((fn) => fn(payload.chunk)),
    ),
    listen<Session>('session-changed', ({ payload }) => onSession(payload)),
    listen<Resources>('resources', ({ payload }) => onResources(payload)),
  ]);
  if (subscriptions.some((s) => s.status === 'rejected')) {
    subscriptions.forEach((s) => {
      if (s.status === 'fulfilled') s.value();
    });
    throw new Error('Could not connect to desktop events. Restart the app.');
  }
  return () =>
    subscriptions.forEach((s) => {
      if (s.status === 'fulfilled') s.value();
    });
}
