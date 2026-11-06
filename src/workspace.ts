import { useSyncExternalStore } from 'react';
import { api, connectEvents, desktop, errorMessage } from './api';
import type {
  AppInfo,
  Layout,
  Page,
  Project,
  Resources,
  Session,
  Settings,
  Shell,
  ShellEntry,
  Permission,
} from './types';
import { defaultSettings } from './types';

interface WorkspaceState {
  ready: boolean;
  fatalError: string | null;
  info: AppInfo | null;
  projects: Project[];
  sessions: Session[];
  settings: Settings;
  shells: ShellEntry[];
  resources: Resources;
  page: Page;
  layout: Layout;
  panes: (string | null)[];
  focusedPane: number;
  creating: boolean;
  busyProjects: string[];
  toast: { message: string; error: boolean } | null;
}

let state: WorkspaceState = {
  ready: false,
  fatalError: null,
  info: null,
  projects: [],
  sessions: [],
  settings: defaultSettings,
  shells: [
    { id: 'powershell', label: 'PowerShell', available: true },
    { id: 'cmd', label: 'Command Prompt', available: true },
  ],
  resources: {
    cpu: 0,
    usedMemory: 0,
    totalMemory: 0,
    processCount: 0,
    projects: [],
    sampledAt: 0,
  },
  page: 'terminal',
  layout: 1,
  panes: [null, null, null, null],
  focusedPane: 0,
  creating: false,
  busyProjects: [],
  toast: null,
};
const listeners = new Set<() => void>();
const latestSessions = new Map<string, Session>();
let initialized = false;
let toastTimeout: ReturnType<typeof setTimeout> | undefined;
/** Saves run one at a time, so the last change made is the one that sticks. */
let settingsChain: Promise<unknown> = Promise.resolve();
let scanned = false;
function update(patch: Partial<WorkspaceState>) {
  state = { ...state, ...patch };
  listeners.forEach((fn) => fn());
}
function message(error: unknown) {
  return errorMessage(error);
}
function upsertSession(session: Session) {
  const latest = latestSessions.get(session.id) ?? session;
  const sessions = session.projectId
    ? state.sessions.filter((s) => s.projectId !== session.projectId)
    : state.sessions.filter((s) => s.id !== session.id);
  update({ sessions: [...sessions, latest] });
}

export const workspace = {
  async initialize() {
    if (initialized) return;
    initialized = true;
    if (!desktop) {
      update({ ready: true });
      return;
    }
    try {
      await connectEvents(
        (session) => {
          latestSessions.set(session.id, session);
          if (state.sessions.some((s) => s.id === session.id))
            update({
              sessions: state.sessions.map((s) =>
                s.id === session.id ? session : s,
              ),
            });
          else if (session.projectId) {
            // An automatic restart creates a new session for a project we know.
            // A newer start time keeps late events of an already replaced run out.
            const current = state.sessions.find(
              (s) => s.projectId === session.projectId,
            );
            if (current && session.startedAt > current.startedAt)
              upsertSession(session);
          }
        },
        (resources) => update({ resources }),
        (shells) => {
          scanned = true;
          update({ shells });
        },
      );
      const [data, settings] = await Promise.all([
        api.bootstrap(),
        api.getSettings(),
      ]);
      const sessions = data.sessions.map((s) => latestSessions.get(s.id) ?? s);
      update({
        ...data,
        // The scan may have finished, and its event arrived, before this reply.
        shells: scanned ? state.shells : data.shells,
        settings,
        sessions,
        ready: true,
        panes: [
          sessions.find((s) => !s.projectId)?.id ?? null,
          null,
          null,
          null,
        ],
      });
      if (data.info.storageError)
        workspace.notify(data.info.storageError, true);
      else if (data.info.settingsError)
        workspace.notify(data.info.settingsError, true);
      if (!sessions.some((s) => !s.projectId))
        await workspace.createSession(settings.defaultShell);
    } catch (error) {
      update({ ready: true, fatalError: message(error) });
    }
  },
  /** Looks for shells again, quietly: the list on screen stays valid if it fails. */
  refreshShells() {
    if (!desktop) return;
    api
      .refreshShells()
      .then((shells) => update({ shells }))
      .catch(() => {});
  },
  navigate(page: Page) {
    update({ page });
  },
  focusPane(focusedPane: number) {
    if (focusedPane !== state.focusedPane) update({ focusedPane });
  },
  setLayout(layout: Layout) {
    const available = state.sessions.filter((s) => !s.projectId);
    const panes = [...state.panes];
    for (let i = 0; i < layout; i++) {
      if (!panes[i])
        panes[i] = available.find((s) => !panes.includes(s.id))?.id ?? null;
    }
    update({
      layout,
      panes,
      focusedPane: Math.min(state.focusedPane, layout - 1),
      page: 'terminal',
    });
  },
  selectSession(id: string, pane = state.focusedPane) {
    const panes = [...state.panes];
    const otherPane = panes.indexOf(id);
    if (otherPane >= 0 && otherPane !== pane) panes[otherPane] = panes[pane];
    panes[pane] = id;
    update({ panes, focusedPane: pane, page: 'terminal' });
  },
  async createSession(
    shell: Shell,
    pane?: number,
    permission: Permission = 'user',
  ) {
    if (state.creating) return;
    const emptyPane = state.panes.slice(0, state.layout).findIndex((id) => !id);
    const targetPane = pane ?? (emptyPane >= 0 ? emptyPane : state.focusedPane);
    update({ creating: true });
    try {
      const session = await api.createSession(shell, permission);
      upsertSession(session);
      workspace.selectSession(session.id, targetPane);
    } catch (error) {
      workspace.notify(message(error), true);
    } finally {
      update({ creating: false });
    }
  },
  async closeSession(id: string) {
    try {
      await api.closeSession(id);
      const sessions = state.sessions.filter((s) => s.id !== id);
      const panes = state.panes.map((p) => (p === id ? null : p));
      const index = state.panes.indexOf(id);
      if (index >= 0)
        panes[index] =
          sessions.find((s) => !s.projectId && !panes.includes(s.id))?.id ??
          null;
      latestSessions.delete(id);
      update({ sessions, panes });
    } catch (error) {
      workspace.notify(message(error), true);
    }
  },
  /** Saves one change; rejects with the back end's message if it is refused. */
  saveSettings(patch: Partial<Settings>) {
    const saved = settingsChain.then(async () => {
      const settings = await api.saveSettings({ ...state.settings, ...patch });
      update({ settings });
    });
    settingsChain = saved.catch(() => {});
    return saved;
  },
  async saveProject(project: Project) {
    const projects = await api.saveProject(project);
    update({ projects });
    workspace.notify('Project saved. Ready when you are.');
  },
  async removeProject(id: string) {
    const projects = await api.removeProject(id);
    update({
      projects,
      sessions: state.sessions.filter((s) => s.projectId !== id),
    });
    workspace.notify('Project removed. Your files are untouched.');
  },
  async projectAction(id: string, action: 'start' | 'stop' | 'restart') {
    if (state.busyProjects.includes(id)) return;
    update({ busyProjects: [...state.busyProjects, id] });
    try {
      if (action === 'stop') await api.stopProject(id);
      else
        upsertSession(
          await (action === 'start'
            ? api.startProject(id)
            : api.restartProject(id)),
        );
    } catch (error) {
      workspace.notify(message(error), true);
    } finally {
      update({ busyProjects: state.busyProjects.filter((p) => p !== id) });
    }
  },
  notify(text: string, error = false) {
    clearTimeout(toastTimeout);
    update({ toast: { message: text, error } });
    toastTimeout = setTimeout(
      () => update({ toast: null }),
      error ? 9000 : 4000,
    );
  },
  dismissToast() {
    update({ toast: null });
  },
};

/** The state right now, for code that runs outside a render. */
export const currentSettings = () => state.settings;

export function useWorkspace() {
  return useSyncExternalStore(
    (callback) => {
      listeners.add(callback);
      return () => listeners.delete(callback);
    },
    () => state,
  );
}
