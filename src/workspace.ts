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
  UpdateInfo,
} from './types';
import { defaultSettings } from './types';
import * as model from './pages';
import type { Pages, TerminalPage } from './pages';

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
  /** Terminal pages; `layout`, `panes` and `focusedPane` are the current one's. */
  pages: TerminalPage[];
  currentPage: number;
  /** Session id to the id of its terminal page. */
  pageOf: Record<string, number>;
  layout: Layout;
  panes: (string | null)[];
  focusedPane: number;
  creating: boolean;
  /** The session whose search bar is open. */
  searching: string | null;
  busyProjects: string[];
  toast: { message: string; error: boolean } | null;
  /** A newer release the last check found. */
  update: UpdateInfo | null;
}

function announceUpdate(found: UpdateInfo) {
  update({ update: found });
  workspace.notify(
    `OLUZA Shell ${found.version} is available. Open Settings to install it.`,
  );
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
  pages: model.initialPages().pages,
  currentPage: 0,
  pageOf: {},
  layout: 1,
  panes: [null, null, null, null],
  focusedPane: 0,
  creating: false,
  searching: null,
  busyProjects: [],
  toast: null,
  update: null,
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
  const tabs = terminalOrder();
  const arrangement = {
    tabs,
    tabPages: tabs.map((id) =>
      Math.max(
        0,
        state.pages.findIndex((p) => p.id === state.pageOf[id]),
      ),
    ),
    pages: state.pages.map(({ panes, layout, focusedPane }) => ({
      panes,
      layout,
      focusedPane,
    })),
    currentPage: state.currentPage,
  };
  const text = JSON.stringify(arrangement);
  if (text === reported) return;
  reported = text;
  void api.updateSessionLayout(arrangement).catch(() => {});
}
function update(patch: Partial<WorkspaceState>) {
  const next = { ...state, ...patch };
  const page = next.pages[next.currentPage] ?? next.pages[0];
  state = {
    ...next,
    layout: page.layout,
    panes: page.panes,
    focusedPane: page.focusedPane,
  };
  listeners.forEach((fn) => fn());
  reportArrangement();
}
/** Terminal session ids, in tab order. */
function terminalOrder(sessions = state.sessions) {
  return sessions.filter((s) => !s.projectId).map((s) => s.id);
}
function pagesNow(): Pages {
  return {
    pages: state.pages,
    current: state.currentPage,
    pageOf: state.pageOf,
  };
}
function applyPages(m: Pages, patch: Partial<WorkspaceState> = {}) {
  update({
    ...patch,
    pages: m.pages,
    currentPage: m.current,
    pageOf: m.pageOf,
  });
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

/** Brings the saved tabs back and says, once, what could not come back. */
async function restoreSessions() {
  const restored = await api.restoreSessions();
  if (restored.sessions.length)
    applyPages(model.fromRestored(restored), {
      sessions: [...state.sessions, ...restored.sessions],
    });
  const notes = [];
  if (restored.administratorSessions)
    notes.push(
      `${restored.administratorSessions} administrator ${restored.administratorSessions === 1 ? 'session was' : 'sessions were'} not restored.`,
    );
  if (restored.failed)
    notes.push(
      `${restored.failed} ${restored.failed === 1 ? 'session' : 'sessions'} could not be started.`,
    );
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
            // An automatic restart creates a new session for a project we know.
            // A newer start time keeps late events of an already replaced run out.
            const current = state.sessions.find(
              (s) => s.projectId === session.projectId,
            );
            if (current && session.startedAt > current.startedAt)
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
        (notice) => workspace.notify(notice, true),
        () => update({ page: 'projects' }),
        announceUpdate,
        (usage) => {
          liveSystemAt = Date.now();
          update({ resources: { ...state.resources, ...usage } });
        },
      );
      void api.pendingUpdate().then((found) => {
        if (found) announceUpdate(found);
      });
      const [data, settings] = await Promise.all([
        api.bootstrap(),
        api.getSettings(),
      ]);
      const sessions = data.sessions.map((s) => latestSessions.get(s.id) ?? s);
      // Open before a reload of the window: they all go on the first page.
      const adopted = model.adopt(
        model.initialPages(),
        terminalOrder(sessions),
      );
      update({
        ...data,
        // The scan may have finished, and its event arrived, before this reply.
        shells: scanned ? state.shells : data.shells,
        settings,
        sessions,
        ready: true,
        pages: adopted.pages,
        currentPage: adopted.current,
        pageOf: adopted.pageOf,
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
  closeSearch() {
    update({ searching: null });
  },
  navigate(page: Page) {
    update({ page });
  },
  focusPane(focusedPane: number) {
    if (focusedPane !== state.focusedPane)
      applyPages(model.focusPane(pagesNow(), focusedPane));
  },
  setLayout(layout: Layout) {
    applyPages(model.setLayout(pagesNow(), layout, terminalOrder()), {
      page: 'terminal',
    });
  },
  /**
   * Shows a session: on its own page or, given a panel, in that panel of the
   * page on screen.
   */
  selectSession(id: string, pane?: number) {
    applyPages(model.showSession(pagesNow(), id, terminalOrder(), pane), {
      page: 'terminal',
    });
  },
  /** Shows terminal page `index` (0-based). */
  goToPage(index: number) {
    applyPages(model.goToPage(pagesNow(), index), { page: 'terminal' });
  },
  addPage() {
    applyPages(model.addPage(pagesNow()), { page: 'terminal' });
  },
  /** Moves a session to page `index`; one past the last makes a new page. */
  moveToPage(id: string, index: number) {
    applyPages(model.moveToPage(pagesNow(), id, index, terminalOrder()), {
      page: 'terminal',
    });
  },
  async createSession(
    shell: Shell,
    pane?: number,
    permission: Permission = 'user',
  ) {
    if (state.creating) return;
    update({ creating: true });
    try {
      const session = await api.createSession(shell, permission);
      upsertSession(session);
      const now = pagesNow();
      applyPages(
        pane === undefined
          ? model.placeSession(now, session.id)
          : model.showSession(now, session.id, terminalOrder(), pane),
        { page: 'terminal' },
      );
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
  /** Moves a tab one place among the tabs of its page. */
  moveSession(id: string, step: -1 | 1) {
    const now = pagesNow();
    const tabs = model.sessionsOn(
      now,
      model.pageIndexOf(now, id),
      terminalOrder(),
    );
    const neighbour = tabs[tabs.indexOf(id) + step];
    if (neighbour) workspace.moveSessionTo(id, neighbour);
  },
  async closeSession(id: string) {
    try {
      await api.closeSession(id);
      const sessions = state.sessions.filter((s) => s.id !== id);
      latestSessions.delete(id);
      applyPages(model.dropSession(pagesNow(), id, terminalOrder(sessions)), {
        sessions,
      });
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
