import { useSyncExternalStore } from 'react';
import { api, connectEvents, desktop, errorMessage } from './api';
import type {
  AppInfo,
  Layout,
  Page,
  Project,
  Resources,
  RestoredLayout,
  Session,
  Settings,
  Shell,
  ShellEntry,
  Permission,
  Stack,
  StackStatus,
  UpdateInfo,
  CommandState,
  CommandStateEvent,
} from './types';
import {
  SPLIT_EQUAL,
  SPLIT_MAX,
  SPLIT_MIN,
  defaultSettings,
  noticeText,
} from './types';
import { setLanguage, t } from './i18n';

interface WorkspaceState {
  ready: boolean;
  fatalError: string | null;
  info: AppInfo | null;
  projects: Project[];
  stacks: Stack[];
  /** What each stack started or stopped since the app opened is doing. */
  stackStatuses: Record<string, StackStatus>;
  busyStacks: string[];
  sessions: Session[];
  settings: Settings;
  shells: ShellEntry[];
  resources: Resources;
  page: Page;
  layout: Layout;
  panes: (string | null)[];
  focusedPane: number;
  colSplit: number;
  rowSplit: number;
  creating: boolean;
  /** The session whose search bar is open. */
  searching: string | null;
  /** The session being renamed inline, and where its field is. */
  renaming: { id: string; where: 'tab' | 'panel' } | null;
  busyProjects: string[];
  toast: { message: string; error: boolean } | null;
  /** A newer release the last check found. */
  update: UpdateInfo | null;
  /** The command mark each session shows; a session with none is idle. */
  commandStates: Record<string, CommandState>;
}

/** Running marks wait this long, so quick commands like `ls` don't flicker.
 * The back end leaves out the end mark of a command shorter than this. */
const RUNNING_SHOWN_AFTER = 300;
const runningTimers = new Map<string, ReturnType<typeof setTimeout>>();

function setCommandMark(id: string, mark: CommandState | null) {
  const { [id]: _previous, ...rest } = state.commandStates;
  update({ commandStates: mark ? { ...rest, [id]: mark } : rest });
}

/** A mark stays until the next command starts. */
function setCommandState({ id, ...mark }: CommandStateEvent) {
  clearTimeout(runningTimers.get(id));
  runningTimers.delete(id);
  if (mark.state === 'running') {
    if (state.commandStates[id]) setCommandMark(id, null);
    runningTimers.set(
      id,
      setTimeout(() => {
        runningTimers.delete(id);
        setCommandMark(id, mark);
      }, RUNNING_SHOWN_AFTER),
    );
  } else {
    setCommandMark(id, mark.state === 'idle' ? null : mark);
  }
}

function announceUpdate(found: UpdateInfo) {
  update({ update: found });
  workspace.notify(t('updates.available', { version: found.version }));
}

let state: WorkspaceState = {
  ready: false,
  fatalError: null,
  info: null,
  projects: [],
  stacks: [],
  stackStatuses: {},
  busyStacks: [],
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
  colSplit: SPLIT_EQUAL,
  rowSplit: SPLIT_EQUAL,
  creating: false,
  searching: null,
  renaming: null,
  busyProjects: [],
  toast: null,
  update: null,
  commandStates: {},
};
const listeners = new Set<() => void>();
const latestSessions = new Map<string, Session>();
let initialized = false;
let toastTimeout: ReturnType<typeof setTimeout> | undefined;
/** Saves run one at a time, so the last change made is the one that sticks. */
let settingsChain: Promise<unknown> = Promise.resolve();
let scanned = false;
/** When the last 1 s system sample arrived. */
let liveSystemAt = 0;
/** Set once the start-up tabs exist, so nothing saves over the last layout. */
let reporting = false;
let reported = '';
/** Tells the back end when the tabs or panels change; it does the saving. */
function reportArrangement() {
  if (!reporting) return;
  const arrangement = {
    tabs: state.sessions.filter((s) => !s.projectId).map((s) => s.id),
    panes: state.panes,
    layout: state.layout,
    focusedPane: state.focusedPane,
    colSplit: state.colSplit,
    rowSplit: state.rowSplit,
  };
  const text = JSON.stringify(arrangement);
  if (text === reported) return;
  reported = text;
  void api.updateSessionLayout(arrangement).catch(() => {});
}
function update(patch: Partial<WorkspaceState>) {
  state = { ...state, ...patch };
  listeners.forEach((fn) => fn());
  reportArrangement();
}
const NARROW = '(max-width: 899px)';

/** Whether the side rail is icons-only: by choice, or in a narrow window. */
export function collapsedRail(rail: Settings['rail']) {
  if (rail !== 'auto') return rail === 'collapsed';
  return typeof matchMedia === 'function' && matchMedia(NARROW).matches;
}

/** The rail state, kept current as the window crosses the 900 px line. */
export function useRailCollapsed() {
  const rail = useWorkspace().settings.rail;
  return useSyncExternalStore(
    (listen) => {
      if (typeof matchMedia !== 'function') return () => undefined;
      const query = matchMedia(NARROW);
      query.addEventListener('change', listen);
      return () => query.removeEventListener('change', listen);
    },
    () => collapsedRail(rail),
  );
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

/**
 * A panel left empty next to tabs that are in hidden panels (or lost theirs to a
 * tab that couldn't start) would greet the user with nothing to look at.
 */
function visiblePanes({ panes, layout, sessions }: RestoredLayout) {
  const filled = [...panes];
  for (let pane = 0; pane < layout; pane++) {
    if (filled[pane]) continue;
    const shown = filled.slice(0, layout);
    const spare = sessions.find((s) => !shown.includes(s.id));
    if (!spare) break;
    const hidden = filled.indexOf(spare.id);
    if (hidden >= 0) filled[hidden] = null;
    filled[pane] = spare.id;
  }
  return filled;
}

/** A stack's progress, from its `stack-changed` events. */
function setStackStatus(status: StackStatus) {
  update({
    stackStatuses: { ...state.stackStatuses, [status.stackId]: status },
  });
}

/** Brings the saved tabs back and says, once, what could not come back. */
async function restoreSessions() {
  const restored = await api.restoreSessions();
  if (restored.sessions.length)
    update({
      sessions: [...state.sessions, ...restored.sessions],
      panes: visiblePanes(restored),
      layout: restored.layout,
      focusedPane: restored.focusedPane,
      colSplit: restored.colSplit,
      rowSplit: restored.rowSplit,
    });
  const notes = [];
  if (restored.administratorSessions)
    notes.push(
      t('restore.administrator', { count: restored.administratorSessions }),
    );
  if (restored.failed)
    notes.push(t('restore.failed', { count: restored.failed }));
  if (notes.length) workspace.notify(notes.join(' '));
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
            // An automatic restart, or a stack, creates a new session for a
            // project we know. A newer start time keeps late events of an
            // already replaced run out.
            const current = state.sessions.find(
              (s) => s.projectId === session.projectId,
            );
            const known = state.projects.some(
              (p) => p.id === session.projectId,
            );
            if (current ? session.startedAt > current.startedAt : known)
              upsertSession(session);
          }
        },
        (resources) =>
          // A live system sample from the last 3 s is newer than the 2 s one.
          update({
            resources:
              Date.now() - liveSystemAt < 3000
                ? {
                    ...resources,
                    cpu: state.resources.cpu,
                    usedMemory: state.resources.usedMemory,
                    totalMemory: state.resources.totalMemory,
                  }
                : resources,
          }),
        (shells) => {
          scanned = true;
          update({ shells });
        },
        (notice) => workspace.notify(noticeText(notice), true),
        () => update({ page: 'projects' }),
        announceUpdate,
        (usage) => {
          liveSystemAt = Date.now();
          update({ resources: { ...state.resources, ...usage } });
        },
        setStackStatus,
        setCommandState,
      );
      void api.pendingUpdate().then((found) => {
        if (found) announceUpdate(found);
      });
      const [data, settings] = await Promise.all([
        api.bootstrap(),
        api.getSettings(),
      ]);
      await setLanguage(data.info.language);
      const sessions = data.sessions.map((s) => latestSessions.get(s.id) ?? s);
      const { stackStatuses, ...rest } = data;
      update({
        ...rest,
        stackStatuses: {
          ...Object.fromEntries(stackStatuses.map((s) => [s.stackId, s])),
          ...state.stackStatuses,
        },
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
      if (!sessions.some((s) => !s.projectId)) {
        if (settings.restoreSessions) await restoreSessions();
        if (!state.sessions.some((s) => !s.projectId))
          await workspace.createSession(settings.defaultShell);
      }
      reporting = true;
      reportArrangement();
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
  /** Opens the search bar of the terminal in the focused panel. */
  openSearch() {
    const session = state.panes[state.focusedPane];
    if (session) update({ searching: session, page: 'terminal' });
  },
  startRename(id: string, where: 'tab' | 'panel') {
    update({ renaming: { id, where } });
  },
  stopRename() {
    if (state.renaming) update({ renaming: null });
  },
  closeSearch() {
    update({ searching: null });
  },
  navigate(page: Page) {
    update({ page });
  },
  focusPane(focusedPane: number) {
    if (focusedPane !== state.focusedPane) update({ focusedPane });
  },
  /** Moves a divider; `value` is in thousandths and is kept within 15-85%. */
  setSplit(axis: 'col' | 'row', value: number) {
    const next = Math.round(Math.min(SPLIT_MAX, Math.max(SPLIT_MIN, value)));
    if (axis === 'col') {
      if (next !== state.colSplit) update({ colSplit: next });
    } else if (next !== state.rowSplit) update({ rowSplit: next });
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
  async renameSession(id: string, name: string) {
    try {
      const session = await api.renameSession(id, name);
      update({
        sessions: state.sessions.map((s) => (s.id === id ? session : s)),
      });
    } catch (error) {
      workspace.notify(message(error), true);
    }
  },
  /** Puts a tab where another one is. */
  moveSessionTo(id: string, target: string) {
    if (id === target) return;
    const sessions = state.sessions.filter((s) => s.id !== id);
    const moved = state.sessions.find((s) => s.id === id);
    const to = state.sessions.findIndex((s) => s.id === target);
    if (!moved || to < 0) return;
    // Removing the tab shifts everything after it, so this lands past the target
    // when moving right and before it when moving left.
    sessions.splice(to, 0, moved);
    update({ sessions });
  },
  /** Moves a tab one place, past any project sessions, which have no tab. */
  moveSession(id: string, step: -1 | 1) {
    const tabs = state.sessions.filter((s) => !s.projectId);
    const neighbour = tabs[tabs.findIndex((s) => s.id === id) + step];
    if (neighbour) workspace.moveSessionTo(id, neighbour.id);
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
  setUpdate(found: UpdateInfo | null) {
    update({ update: found });
  },
  saveSettings(patch: Partial<Settings>) {
    const saved = settingsChain.then(async () => {
      const settings = await api.saveSettings({ ...state.settings, ...patch });
      if (patch.language) await setLanguage(await api.getLanguage());
      update({ settings });
    });
    settingsChain = saved.catch(() => {});
    return saved;
  },
  /** Collapses or expands the side rail, and remembers the choice. */
  toggleRail() {
    const rail = collapsedRail(state.settings.rail) ? 'expanded' : 'collapsed';
    void workspace
      .saveSettings({ rail })
      .catch((error) => workspace.notify(message(error), true));
  },
  async saveProject(project: Project) {
    const projects = await api.saveProject(project);
    update({ projects });
    workspace.notify(t('projects.saved'));
  },
  async removeProject(id: string) {
    const projects = await api.removeProject(id);
    update({
      projects,
      // The back end took the project out of its stacks too.
      stacks: state.stacks.map((stack) => ({
        ...stack,
        members: stack.members.filter((m) => m.projectId !== id),
      })),
      sessions: state.sessions.filter((s) => s.projectId !== id),
    });
    workspace.notify(t('projects.removed'));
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
  /** Saves one stack; rejects with the back end's message if it is refused. */
  async saveStack(stack: Stack) {
    const stacks = await api.saveStack(stack);
    const { [stack.id]: _old, ...stackStatuses } = state.stackStatuses;
    update({ stacks, stackStatuses });
    workspace.notify(t('stacks.saved'));
  },
  async removeStack(id: string) {
    const stacks = await api.removeStack(id);
    const { [id]: _old, ...stackStatuses } = state.stackStatuses;
    update({ stacks, stackStatuses });
    workspace.notify(t('stacks.deleted'));
  },
  async stackAction(id: string, action: 'start' | 'stop' | 'restart') {
    if (state.busyStacks.includes(id)) return;
    update({ busyStacks: [...state.busyStacks, id] });
    try {
      // Every change also arrives as an event, in order; a reply can be older
      // than the events that came before it, so it isn't applied.
      await (action === 'start'
        ? api.startStack(id)
        : action === 'stop'
          ? api.stopStack(id)
          : api.restartStack(id));
    } catch (error) {
      workspace.notify(message(error), true);
    } finally {
      update({ busyStacks: state.busyStacks.filter((s) => s !== id) });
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
