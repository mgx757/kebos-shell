import { useSyncExternalStore } from 'react';
import { AppError, api, connectEvents, desktop, errorMessage } from './api';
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
  PinMode,
  Stack,
  StackStatus,
  UpdateInfo,
  CommandState,
  CommandStateEvent,
  DisconnectEvent,
  AttentionEvent,
  Host,
  HostCheck,
  HostInput,
  ImportedHost,
  SavedCommand,
  StopPlan,
} from './types';
import { playChime } from './chime';
import {
  SPLIT_EQUAL,
  SPLIT_MAX,
  SPLIT_MIN,
  defaultSettings,
  noticeText,
} from './types';
import { setLanguage, t } from './i18n';
import { fillCommand, placeholders } from './savedCommands';
import { terminalOf } from './terminalRegistry';
import {
  clampGroup,
  closeTab,
  groupOf,
  groupPanes,
  placeNew,
  swapTabs,
} from './groups';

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
  gpu: import('./types').GpuUsage | null;
  page: Page;
  layout: Layout;
  panes: (string | null)[];
  focusedPane: number;
  /** The tab group the 2 or 4 panels show; it follows from the panels. */
  group: number;
  colSplit: number;
  rowSplit: number;
  creating: boolean;
  /** The session whose search bar is open. */
  searching: string | null;
  /** The "Search all sessions" box is open. */
  searchingAll: boolean;
  /** The session being renamed inline, and where its field is. */
  renaming: { id: string; where: 'tab' } | null;
  busyProjects: string[];
  toast: {
    message: string;
    error: boolean;
    /** A button on the toast, such as "Stop it". */
    action?: { label: string; run: () => void };
  } | null;
  /** The confirmation for stopping the process that holds a port. */
  stopPort: {
    pid: number;
    port: number;
    plan: StopPlan | null;
    busy: boolean;
  } | null;
  /** The "Free a port…" box is open. */
  freePort: boolean;
  /** A newer release the last check found. */
  update: UpdateInfo | null;
  /** The version whose banner was dismissed with Later, until the next start. */
  dismissedUpdate: string | null;
  /** Set by the banner's Update now; the update page takes it up. */
  updateRequested: boolean;
  /** The command mark each session shows; a session with none is idle. */
  commandStates: Record<string, CommandState>;
  /** Sessions that finished a long run out of sight: the tab's green ring,
   * until the tab is shown or gets input. */
  finishedUnseen: Record<string, true>;
  /** Sessions whose program asked for approval: the "!" mark and its text. */
  attention: Record<string, string>;
  hosts: Host[];
  savedCommands: SavedCommand[];
  /** Why `commands.json` could not be read; nothing can be saved then. */
  commandsError: string | null;
  /** The command being added or edited, wherever the form was opened from. */
  commandForm: SavedCommand | null;
  /** The text the quick tools are open with; null while they are closed. */
  toolsText: string | null;
  /** A command that waits for the values of its placeholders. */
  commandValues: SavedCommand | null;
  /** The last error line of each SSH session that dropped (`session-disconnected`). */
  disconnects: Record<string, string>;
  /** `ssh.exe` was not found the last time a connection was tried. */
  sshMissing: boolean;
  /** A host's key waits for the user's trust before the first connection. */
  hostCheck: { hostId: string; check: HostCheck; connect: boolean } | null;
  /** SSH tabs being reconnected. */
  reconnecting: string[];
  /** The first-time notice that pinned sessions keep running is open. */
  pinnedNotice: boolean;
  /** A session the user asked to pin while it runs a command: restart or wait? */
  pinChoice: string | null;
}

/**
 * What a terminal and a tab are keyed by. A reconnect gives the session a new
 * id; the tab keeps the key of the id it had, so its terminal (and scrollback)
 * isn't rebuilt and nothing jumps.
 */
const tabKeys = new Map<string, string>();
export const tabKey = (id: string) => tabKeys.get(id) ?? id;

/** Running marks wait this long, so quick commands like `ls` don't flicker.
 * The back end leaves out the end mark of a command shorter than this. */
const RUNNING_SHOWN_AFTER = 300;
const runningTimers = new Map<string, ReturnType<typeof setTimeout>>();

function setCommandMark(id: string, mark: CommandState | null) {
  const { [id]: _previous, ...rest } = state.commandStates;
  const { [id]: _unseen, ...others } = state.finishedUnseen;
  // The ring starts when a long run ends while the tab is out of sight.
  const ring = mark?.state === 'waiting' && !inView(id);
  update({
    commandStates: mark ? { ...rest, [id]: mark } : rest,
    finishedUnseen: ring ? { ...others, [id]: true } : others,
  });
}

/** A mark stays until the next command starts. */
function setCommandState({ id, ...mark }: CommandStateEvent) {
  clearTimeout(runningTimers.get(id));
  runningTimers.delete(id);
  if (mark.state === 'running') {
    // Busy again after finishing: the ring replaces the check at once.
    if (state.commandStates[id]?.state === 'waiting') {
      setCommandMark(id, mark);
      return;
    }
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

/** A program asked for the user: the "!" mark (until the user types in the
 * focused tab) and a chime. "Done" shows as the green ✓, from the back end. A new "!" replaces
 * a ✓ or ✕ at once: it is not shown again once the "!" clears. */
function setAttention({ id, kind, text }: AttentionEvent) {
  const { [id]: _previous, ...rest } = state.attention;
  if (kind === 'cleared') {
    if (id in state.attention) update({ attention: rest });
    return;
  }
  if (kind === 'attention') {
    const { [id]: shown, ...commands } = state.commandStates;
    update({
      attention: { ...rest, [id]: text || t('attention.bell') },
      commandStates:
        shown && shown.state !== 'running' ? commands : state.commandStates,
    });
  }
  if (
    kind === 'attention'
      ? state.settings.attentionSound
      : state.settings.doneSound
  )
    playChime();
}

function announceUpdate(found: UpdateInfo) {
  // The back end looks every hour, so the same version arrives again and again.
  const known = state.update?.version === found.version;
  update({ update: found });
  if (!known)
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
  gpu: null,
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
  group: 0,
  colSplit: SPLIT_EQUAL,
  rowSplit: SPLIT_EQUAL,
  creating: false,
  searching: null,
  searchingAll: false,
  renaming: null,
  busyProjects: [],
  toast: null,
  stopPort: null,
  freePort: false,
  update: null,
  dismissedUpdate: null,
  updateRequested: false,
  commandStates: {},
  finishedUnseen: {},
  attention: {},
  hosts: [],
  savedCommands: [],
  commandsError: null,
  commandForm: null,
  commandValues: null,
  toolsText: null,
  disconnects: {},
  sshMissing: false,
  hostCheck: null,
  reconnecting: [],
  pinnedNotice: false,
  pinChoice: null,
};
const listeners = new Set<() => void>();
const latestSessions = new Map<string, Session>();
let initialized = false;
let toastTimeout: ReturnType<typeof setTimeout> | undefined;
/** Saves run one at a time, so the last change made is the one that sticks. */
let zoomTarget: number | null = null;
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
let reportedFocus: string | null | undefined;
/** Tells the back end which tab the user looks at: the focused panel's, while
 * the window has focus and shows the terminals. A long command that falls idle
 * anywhere else is marked "waiting for you". */
function reportFocus() {
  if (!reporting) return;
  const id =
    state.page === 'terminal' && document.hasFocus()
      ? (state.panes[state.focusedPane] ?? null)
      : null;
  if (id === reportedFocus) return;
  reportedFocus = id;
  void api.setFocusedSession(id).catch(() => {});
}
/** Whether a session is shown in a panel of the terminal page. */
function inView(id: string): boolean {
  return (
    state.page === 'terminal' && state.panes.slice(0, state.layout).includes(id)
  );
}
function update(patch: Partial<WorkspaceState>) {
  state = { ...state, ...patch };
  // Showing a tab ends its green ring.
  const seen = Object.keys(state.finishedUnseen).filter(inView);
  if (seen.length > 0) {
    const rest = { ...state.finishedUnseen };
    for (const id of seen) delete rest[id];
    state = { ...state, finishedUnseen: rest };
  }
  listeners.forEach((fn) => fn());
  reportArrangement();
  reportFocus();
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

/** The tabs, in order; project sessions have none. */
const tabIds = (sessions: Session[]) =>
  sessions.filter((s) => !s.projectId).map((s) => s.id);

/** Puts the tabs in `order`, leaving project sessions where they are. */
function withTabOrder(sessions: Session[], order: string[]) {
  const byId = new Map(sessions.map((s) => [s.id, s]));
  let next = 0;
  return sessions.map((s) =>
    s.projectId ? s : (byId.get(order[next++] ?? '') ?? s),
  );
}

/**
 * Moves a tab onto a new session that replaced its old one (a reconnect, or a
 * restart as pinned): the tab keeps its place, its group and its terminal, so
 * the old output stays above the new.
 */
function replaceTab(oldId: string, fresh: Session) {
  const next = latestSessions.get(fresh.id) ?? fresh;
  latestSessions.delete(oldId);
  latestSessions.set(next.id, next);
  tabKeys.set(next.id, tabKey(oldId));
  tabKeys.delete(oldId);
  const swap = (id: string | null) => (id === oldId ? next.id : id);
  const { [oldId]: _gone, ...disconnects } = state.disconnects;
  const { [oldId]: _mark, ...commandStates } = state.commandStates;
  const { [oldId]: _asked, ...attention } = state.attention;
  update({
    attention,
    sessions: state.sessions.map((s) => (s.id === oldId ? next : s)),
    panes: state.panes.map(swap),
    searching: swap(state.searching),
    renaming:
      state.renaming?.id === oldId
        ? { ...state.renaming, id: next.id }
        : state.renaming,
    disconnects,
    commandStates,
  });
}

/** Pinned tabs first, each part in its own order. */
function pinnedFirst(sessions: Session[]) {
  const tabs = sessions.filter((s) => !s.projectId);
  const order = [
    ...tabs.filter((s) => s.pinned),
    ...tabs.filter((s) => !s.pinned),
  ].map((s) => s.id);
  return withTabOrder(sessions, order);
}

/**
 * In 2 and 4 panels the panels show one tab group: the group of `focus`, which
 * is then focused, or else `group`, kept within the groups that exist.
 */
function arranged(
  sessions: Session[],
  layout: Layout,
  focus: string | null,
  group = state.group,
): Partial<WorkspaceState> {
  if (layout === 1) return {};
  const tabs = tabIds(sessions);
  const at = focus ? tabs.indexOf(focus) : -1;
  const shown =
    at >= 0 ? groupOf(at, layout) : clampGroup(group, tabs.length, layout);
  return {
    group: shown,
    panes: groupPanes(tabs, shown, layout),
    focusedPane:
      at >= 0 ? at % layout : Math.min(state.focusedPane, layout - 1),
  };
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
  if (restored.sessions.length) {
    const sessions = pinnedFirst([...state.sessions, ...restored.sessions]);
    // A layout saved before groups existed may show any tabs; the group of
    // the focused one is shown.
    const focus =
      restored.panes[restored.focusedPane] ??
      restored.panes.find((p) => p) ??
      null;
    update({
      sessions,
      panes: visiblePanes(restored),
      layout: restored.layout,
      focusedPane: restored.focusedPane,
      colSplit: restored.colSplit,
      rowSplit: restored.rowSplit,
      ...arranged(sessions, restored.layout, focus, 0),
    });
  }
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
        (notice) => {
          // Only a process that may be stopped gets the button; the dialog
          // explains any refusal.
          const first = notice.holders[0];
          workspace.notify(
            noticeText(notice),
            true,
            first
              ? {
                  label: t('ports.stopIt'),
                  run: () => void workspace.askStopPort(first.pid, first.port),
                }
              : undefined,
          );
        },
        () => update({ page: 'projects' }),
        announceUpdate,
        (usage) => {
          liveSystemAt = Date.now();
          const { gpu, ...resources } = usage;
          update({ gpu, resources: { ...state.resources, ...resources } });
        },
        setStackStatus,
        setCommandState,
        ({ id, message }: DisconnectEvent) =>
          update({ disconnects: { ...state.disconnects, [id]: message } }),
        setAttention,
        (id) => {
          if (state.sessions.some((s) => s.id === id && !s.projectId))
            workspace.selectSession(id);
        },
        () => update({ page: 'health' }),
      );
      void api.pendingUpdate().then((found) => {
        if (found) announceUpdate(found);
      });
      const [data, settings, hosts] = await Promise.all([
        api.bootstrap(),
        api.getSettings(),
        api.listHosts().catch((): Host[] => []),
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
        hosts,
        sessions,
        ready: true,
        panes: [
          sessions.find((s) => !s.projectId)?.id ?? null,
          null,
          null,
          null,
        ],
      });
      void workspace.loadCommands();
      if (data.info.storageError)
        workspace.notify(data.info.storageError, true);
      else if (data.info.settingsError)
        workspace.notify(data.info.settingsError, true);
      if (!sessions.some((s) => !s.projectId)) {
        // Pinned sessions come back even when restoring is off.
        await restoreSessions();
        if (!state.sessions.some((s) => !s.projectId))
          await workspace.createSession(settings.defaultShell);
      }
      reporting = true;
      reportArrangement();
      window.addEventListener('focus', reportFocus);
      window.addEventListener('blur', reportFocus);
      reportFocus();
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
  startRename(id: string, where: 'tab') {
    update({ renaming: { id, where } });
  },
  stopRename() {
    if (state.renaming) update({ renaming: null });
  },
  closeSearch() {
    update({ searching: null });
  },
  /** Opens the box that searches every session's output. */
  openSearchAll() {
    update({ searchingAll: true, searching: null, page: 'terminal' });
  },
  closeSearchAll() {
    if (state.searchingAll) update({ searchingAll: false });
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
    const active = state.panes[state.focusedPane] ?? null;
    if (layout === 1)
      update({
        layout,
        panes: [active ?? tabIds(state.sessions)[0] ?? null, null, null, null],
        focusedPane: 0,
        page: 'terminal',
      });
    else
      update({
        layout,
        ...arranged(state.sessions, layout, active),
        page: 'terminal',
      });
  },
  /** Shows a tab: in split layouts, its whole group. */
  selectSession(id: string, pane = state.focusedPane) {
    if (state.layout > 1) {
      update({
        ...arranged(state.sessions, state.layout, id),
        page: 'terminal',
      });
      return;
    }
    const panes = [...state.panes];
    const otherPane = panes.indexOf(id);
    if (otherPane >= 0 && otherPane !== pane) panes[otherPane] = panes[pane];
    panes[pane] = id;
    update({ panes, focusedPane: pane, page: 'terminal' });
  },
  /**
   * Puts a session in a panel, from a panel's dropdown. In split layouts the
   * two tabs swap places, since a panel shows the tab at its place in the group;
   * an empty panel takes the session as the last tab.
   */
  assignSession(id: string, pane: number) {
    if (state.layout === 1) {
      workspace.selectSession(id, pane);
      return;
    }
    const tabs = tabIds(state.sessions);
    const there = tabs[state.group * state.layout + pane];
    const order = there
      ? swapTabs(tabs, id, there)
      : [...tabs.filter((tab) => tab !== id), id];
    const sessions = withTabOrder(state.sessions, order);
    update({
      sessions,
      ...arranged(sessions, state.layout, id),
      page: 'terminal',
    });
  },
  /** Shows tab group `group` (from 0) and focuses its first tab. */
  showGroup(group: number) {
    if (state.layout === 1) return;
    const first = tabIds(state.sessions)[group * state.layout];
    if (first) workspace.selectSession(first);
  },
  async createSession(
    shell: Shell,
    pane?: number,
    permission: Permission = 'user',
    pinned = false,
  ) {
    if (state.creating) return;
    const emptyPane = state.panes.slice(0, state.layout).findIndex((id) => !id);
    const targetPane = pane ?? (emptyPane >= 0 ? emptyPane : state.focusedPane);
    update({ creating: true });
    try {
      const session = pinned
        ? await api.createPinnedSession(shell)
        : await api.createSession(shell, permission);
      if (state.layout > 1) {
        // The new tab goes last: the shown group's free slot, or a new group.
        const { group } = placeNew(
          tabIds(state.sessions).length,
          state.group,
          state.layout,
        );
        upsertSession(session);
        update({
          ...arranged(state.sessions, state.layout, session.id, group),
          page: 'terminal',
        });
      } else {
        upsertSession(session);
        workspace.selectSession(session.id, targetPane);
      }
    } catch (error) {
      if (error instanceof AppError && error.code === 'ssh_not_installed')
        update({ sshMissing: true });
      workspace.notify(message(error), true);
    } finally {
      update({ creating: false });
    }
  },
  openTools(text = '') {
    update({ toolsText: text });
  },
  closeTools() {
    update({ toolsText: null });
  },
  async loadCommands() {
    try {
      update({
        savedCommands: await api.listSavedCommands(),
        commandsError: null,
      });
    } catch (error) {
      update({ commandsError: message(error) });
    }
  },
  /** Opens the form for a new command, or for a saved one. */
  editCommand(command: Partial<SavedCommand> = {}) {
    update({ commandForm: { id: '', name: '', command: '', ...command } });
  },
  closeCommandForm() {
    update({ commandForm: null });
  },
  async saveCommand(command: SavedCommand) {
    update({ savedCommands: await api.saveCommand(command) });
    workspace.notify(t('commands.saved', { name: command.name.trim() }));
  },
  async removeCommand(id: string) {
    update({ savedCommands: await api.removeSavedCommand(id) });
    workspace.notify(t('commands.removed'));
  },
  /** Runs a saved command, after asking for its placeholders' values. */
  runCommand(command: SavedCommand) {
    if (placeholders(command.command).length)
      update({ commandValues: command });
    else void workspace.runCommandWith(command, {});
  },
  closeCommandValues() {
    update({ commandValues: null });
  },
  /** False when it did not run; the reason has been shown. */
  async runCommandWith(
    command: SavedCommand,
    values: Readonly<Record<string, string>>,
  ): Promise<boolean> {
    return workspace.runLine(
      command.projectId ?? null,
      command.name,
      fillCommand(command.command, values),
    );
  },
  /**
   * Runs one line for the user. A project's line gets a tab in the project's
   * folder. Any other runs in the tab in view if its shell waits at an empty
   * prompt; an SSH tab, whose prompt can't be seen from here, gets the line
   * typed and not entered; otherwise a tab opens beside it.
   */
  async runLine(
    projectId: string | null,
    name: string,
    line: string,
  ): Promise<boolean> {
    // A second press while the first is on its way would run it twice.
    if (state.creating) return false;
    update({ creating: true });
    const id = state.panes[state.focusedPane] ?? null;
    const active = state.sessions.find(
      (s) => s.id === id && !s.projectId && s.status === 'running',
    );
    try {
      if (!projectId && active) {
        if (active.shell.startsWith('ssh:')) {
          const term = terminalOf(active.id);
          if (!term || term.buffer.active.type !== 'normal') {
            workspace.notify(t('commands.sshBusy'), true);
            return false;
          }
          workspace.selectSession(active.id);
          term.paste(line);
          workspace.notify(t('commands.typed'));
          setTimeout(() => term.focus(), 60);
          return true;
        }
        if (await api.runLineHere(active.id, line)) {
          workspace.selectSession(active.id);
          setTimeout(() => terminalOf(active.id)?.focus(), 60);
          return true;
        }
      }
      const session = await api.runLineInTab(
        { projectId, beside: active?.id ?? null },
        name,
        line,
      );
      workspace.showSession(session);
      return true;
    } catch (error) {
      workspace.notify(message(error), true);
      return false;
    } finally {
      update({ creating: false });
    }
  },
  /** Shows a session the back end opened as a tab, or one that is a tab. */
  showSession(session: Session) {
    if (state.sessions.some((s) => s.id === session.id)) {
      workspace.selectSession(session.id);
      return;
    }
    const free = state.panes.slice(0, state.layout).findIndex((id) => !id);
    const { group } = placeNew(
      tabIds(state.sessions).length,
      state.group,
      state.layout,
    );
    upsertSession(session);
    if (state.layout > 1)
      update({
        ...arranged(state.sessions, state.layout, session.id, group),
        page: 'terminal',
      });
    else
      workspace.selectSession(session.id, free >= 0 ? free : state.focusedPane);
  },
  /** Opens a new SSH tab for a host. A host whose key isn't known yet, or
   * has changed, is shown first (HostKeyDialog); one that can't be checked
   * here is left to ssh, as before. */
  async connectHost(hostId: string) {
    let check: HostCheck = { status: 'skipped' };
    if (desktop) {
      try {
        check = await api.sshCheckHost(hostId);
      } catch {
        // Checking is a help, not a gate: ssh still asks itself.
      }
    }
    if (check.status === 'unknown' || check.status === 'changed') {
      update({ hostCheck: { hostId, check, connect: true } });
      return;
    }
    await workspace.createSession(`ssh:${hostId}`);
  },
  /** Shows the host's key to trust, for the server page: no tab opens. One
   * that can't be checked here goes to a tab, where ssh asks itself. Returns
   * whether the key turned out to be trusted already. */
  async checkHostKey(hostId: string): Promise<boolean> {
    let check: HostCheck = { status: 'skipped' };
    try {
      check = await api.sshCheckHost(hostId);
    } catch {
      // As for a key that can't be checked.
    }
    if (check.status === 'unknown' || check.status === 'changed') {
      update({ hostCheck: { hostId, check, connect: false } });
      return false;
    }
    if (check.status === 'known') return true;
    workspace.navigate('terminal');
    await workspace.createSession(`ssh:${hostId}`);
    return false;
  },
  /** The user trusted `key` in HostKeyDialog: it goes to known_hosts, then
   * the tab opens, unless the server page asked. */
  async trustHostAndConnect(hostId: string, keyType: string, key: string) {
    // Read first: closing the dialog meanwhile must not open a tab.
    const connect = state.hostCheck?.connect ?? false;
    try {
      await api.sshTrustHost(hostId, keyType, key);
    } catch (error) {
      workspace.notify(message(error), true);
      return;
    }
    update({ hostCheck: null });
    workspace.notify(t('hosts.trust.trusted'));
    if (connect) await workspace.createSession(`ssh:${hostId}`);
  },
  dismissHostCheck() {
    update({ hostCheck: null });
  },
  /**
   * Connects a disconnected or never-connected SSH tab again. The back end
   * returns a new session id; the tab, its place, its group and its terminal
   * move onto it.
   */
  async reconnectSession(oldId: string) {
    if (state.reconnecting.includes(oldId)) return;
    update({ reconnecting: [...state.reconnecting, oldId] });
    try {
      const fresh = await api.reconnectSession(oldId);
      // In place, so the tab keeps its position and with it its group.
      replaceTab(oldId, fresh);
      update({ sshMissing: false });
    } catch (error) {
      if (error instanceof AppError && error.code === 'ssh_not_installed')
        update({ sshMissing: true });
      workspace.notify(message(error), true);
    } finally {
      update({
        reconnecting: state.reconnecting.filter((id) => id !== oldId),
      });
    }
  },
  async saveHost(host: HostInput, id?: string) {
    const hosts = id
      ? await api.updateHost({ ...host, id })
      : await api.addHost(host);
    update({ hosts });
  },
  async setHostControl(id: string, on: boolean) {
    update({ hosts: await api.setHostControl(id, on) });
  },
  async removeHost(id: string) {
    update({ hosts: await api.removeHost(id) });
    workspace.notify(t('hosts.removed'));
  },
  /** Adds the ticked entries. Entries with a problem never go to the back end. */
  async addImportedHosts(entries: ImportedHost[]) {
    const usable = entries.filter((entry) => !entry.problem);
    if (!usable.length) return;
    update({ hosts: await api.addImportedHosts(usable) });
    workspace.notify(t('hosts.imported', { count: usable.length }));
  },
  clearSshMissing() {
    update({ sshMissing: false });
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
    // when moving right and before it when moving left. Pinned tabs stay first.
    sessions.splice(to, 0, moved);
    const ordered = pinnedFirst(sessions);
    if (ordered.every((s, index) => s === state.sessions[index])) return;
    // The order makes the groups; the focused tab stays in view.
    update({
      sessions: ordered,
      ...arranged(
        ordered,
        state.layout,
        state.panes[state.focusedPane] ?? null,
      ),
    });
  },
  /** A new session that runs in the background from the start. */
  async createPinnedSession(shell: Shell) {
    await workspace.createSession(shell, undefined, 'user', true);
    const created = state.sessions.at(-1);
    if (created?.pinned) {
      const sessions = pinnedFirst(state.sessions);
      update({
        sessions,
        ...arranged(sessions, state.layout, created.id),
      });
      if (!state.settings.pinnedNoticeDismissed) update({ pinnedNotice: true });
    }
  },
  /**
   * Keeps a session running after the window closes, or stops doing so. A
   * session that runs in this window is restarted in the background at once
   * when it idles at its prompt; while a command runs, the user chooses.
   */
  async pinSession(id: string, pinned: boolean, mode: PinMode = 'auto') {
    update({ pinChoice: null });
    try {
      const result = await api.pinSession(id, pinned, mode);
      if (result.busy || !result.session) {
        update({ pinChoice: id });
        return;
      }
      const session = result.session;
      if (result.replaced) replaceTab(result.replaced, session);
      else latestSessions.set(session.id, session);
      const sessions = pinnedFirst(
        state.sessions.map((s) => (s.id === session.id ? session : s)),
      );
      update({
        sessions,
        ...arranged(
          sessions,
          state.layout,
          state.panes[state.focusedPane] ?? null,
        ),
      });
      if (pinned && !session.hosted) workspace.notify(t('tab.pinOnRestart'));
      if (pinned && !state.settings.pinnedNoticeDismissed)
        update({ pinnedNotice: true });
    } catch (error) {
      workspace.notify(message(error), true);
    }
  },
  /** Closes the "a command is running" question without pinning. */
  cancelPinChoice() {
    update({ pinChoice: null });
  },
  /** Closes the first-time notice; `forGood` keeps it from showing again. */
  closePinnedNotice(forGood: boolean) {
    update({ pinnedNotice: false });
    if (forGood)
      workspace.saveSettings({ pinnedNoticeDismissed: true }).catch(() => {});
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
      latestSessions.delete(id);
      tabKeys.delete(id);
      if (state.layout > 1) {
        // Later tabs shift left, so the groups stay full from the left.
        const { focus } = closeTab(
          tabIds(state.sessions),
          id,
          state.panes[state.focusedPane] ?? null,
        );
        update({ sessions, ...arranged(sessions, state.layout, focus) });
        return;
      }
      const panes = state.panes.map((p) => (p === id ? null : p));
      const index = state.panes.indexOf(id);
      if (index >= 0)
        panes[index] =
          sessions.find((s) => !s.projectId && !panes.includes(s.id))?.id ??
          null;
      update({ sessions, panes });
    } catch (error) {
      workspace.notify(message(error), true);
    }
  },
  /** Saves one change; rejects with the back end's message if it is refused. */
  setUpdate(found: UpdateInfo | null) {
    update({ update: found });
  },
  /** Ctrl + / Ctrl − / Ctrl 0: the global terminal font, within its limits. */
  zoomFont(step: number | 'reset') {
    const base = zoomTarget ?? state.settings.fontSize;
    const next =
      step === 'reset'
        ? defaultSettings.fontSize
        : Math.min(24, Math.max(10, base + step));
    if (next === base) return;
    zoomTarget = next;
    void this.saveSettings({ fontSize: next })
      .catch(() => {})
      .finally(() => {
        if (zoomTarget === next) zoomTarget = null;
      });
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
  /** Hides the update banner for this version until the next start. */
  dismissUpdateBanner() {
    if (state.update) update({ dismissedUpdate: state.update.version });
  },
  /** Opens the update page, which starts the install as if its button was pressed. */
  requestUpdate() {
    update({ page: 'about', updateRequested: true });
  },
  clearUpdateRequest() {
    update({ updateRequested: false });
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
      // Its saved commands stay, as commands of no project.
      savedCommands: state.savedCommands.map((c) =>
        c.projectId === id ? { ...c, projectId: undefined } : c,
      ),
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
  notify(
    text: string,
    error = false,
    action?: { label: string; run: () => void },
  ) {
    clearTimeout(toastTimeout);
    update({ toast: { message: text, error, action } });
    toastTimeout = setTimeout(
      () => update({ toast: null }),
      error ? 9000 : 4000,
    );
  },
  dismissToast() {
    update({ toast: null });
  },
  /** Opens the confirmation for stopping what holds `port` (process `pid`). */
  async askStopPort(pid: number, port: number) {
    update({
      stopPort: { pid, port, plan: null, busy: false },
      freePort: false,
    });
    try {
      const plan = await api.planStopPort(pid);
      if (state.stopPort?.pid === pid)
        update({ stopPort: { pid, port, plan, busy: false } });
    } catch (error) {
      update({ stopPort: null });
      workspace.notify(message(error), true);
    }
  },
  cancelStopPort() {
    update({ stopPort: null });
  },
  async confirmStopPort() {
    const asked = state.stopPort;
    if (!asked?.plan || asked.busy || asked.plan.refusal) return;
    update({ stopPort: { ...asked, busy: true } });
    try {
      await api.stopPortProcess(asked.pid, asked.port);
      update({ stopPort: null });
      workspace.notify(
        t('ports.stopped', {
          port: asked.port,
          process: asked.plan.process ?? t('ports.unknownProcess'),
        }),
      );
    } catch (error) {
      update({ stopPort: null });
      workspace.notify(message(error), true);
    }
  },
  openFreePort() {
    update({ freePort: true });
  },
  closeFreePort() {
    update({ freePort: false });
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
