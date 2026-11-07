// Terminal pages: each has its own layout and panels, and every terminal
// session belongs to exactly one. Pure functions, so they can be tested alone.
import type { Layout } from './types';

export const MAX_PAGES = 6;

export interface TerminalPage {
  /** Stable while the page exists; its number is its place in the list. */
  id: number;
  layout: Layout;
  /** Session ids, one per panel (4, whatever the layout). */
  panes: (string | null)[];
  focusedPane: number;
}

export interface Pages {
  pages: TerminalPage[];
  /** Index of the page on screen. */
  current: number;
  /** Session id to page id. */
  pageOf: Record<string, number>;
}

export function newPage(id: number, layout: Layout = 1): TerminalPage {
  return { id, layout, panes: [null, null, null, null], focusedPane: 0 };
}

export const initialPages = (): Pages => ({
  pages: [newPage(1)],
  current: 0,
  pageOf: {},
});

const nextId = (m: Pages) => Math.max(0, ...m.pages.map((p) => p.id)) + 1;

/** The first empty panel the page's layout shows, or -1. */
export function freePane(page: TerminalPage) {
  return page.panes.slice(0, page.layout).findIndex((id) => !id);
}

/** The page index a session is on, or -1. */
export function pageIndexOf(m: Pages, id: string) {
  return m.pages.findIndex((p) => p.id === m.pageOf[id]);
}

/** The sessions of a page, in tab order. */
export function sessionsOn(m: Pages, index: number, order: string[]) {
  const page = m.pages[index];
  return page ? order.filter((id) => m.pageOf[id] === page.id) : [];
}

function withPage(
  m: Pages,
  index: number,
  patch: Partial<TerminalPage>,
): Pages {
  const pages = m.pages.map((p, i) => (i === index ? { ...p, ...patch } : p));
  return { ...m, pages };
}

/** Puts a session on a page: in `pane`, else the first free panel, else the focused one. */
function putOn(m: Pages, id: string, index: number, pane?: number): Pages {
  const page = m.pages[index];
  const free = freePane(page);
  const target = pane ?? (free >= 0 ? free : page.focusedPane);
  const panes = [...page.panes];
  const before = panes.indexOf(id);
  if (before >= 0 && before !== target) panes[before] = panes[target];
  panes[target] = id;
  const placed = withPage(m, index, { panes, focusedPane: target });
  return {
    ...placed,
    current: index,
    pageOf: { ...m.pageOf, [id]: page.id },
  };
}

/**
 * Where a new session goes: on a single-panel page, always that page (as a
 * tab). Otherwise the first free panel of the current page, else the next page
 * with one, else a new page. With every page full and no room for
 * another, it takes the current page's focused panel and the session it shows
 * stays a tab there. The app shows the page it landed on.
 */
export function placeSession(m: Pages, id: string): Pages {
  // A single-panel page keeps new sessions as tabs, with no limit.
  if (m.pages[m.current].layout === 1) return putOn(m, id, m.current);
  const count = m.pages.length;
  for (let step = 0; step < count; step++) {
    const index = (m.current + step) % count;
    if (freePane(m.pages[index]) >= 0) return putOn(m, id, index);
  }
  if (count < MAX_PAGES) return putOn(addPage(m), id, count);
  return putOn(m, id, m.current);
}

/** Adds an empty page with the current page's layout and shows it. */
export function addPage(m: Pages): Pages {
  if (m.pages.length >= MAX_PAGES) return m;
  const layout = m.pages[m.current]?.layout ?? 1;
  return {
    ...m,
    pages: [...m.pages, newPage(nextId(m), layout)],
    current: m.pages.length,
  };
}

/** Fills the page's empty visible panels with its own sessions not yet shown. */
export function fillPanes(m: Pages, index: number, order: string[]): Pages {
  const page = m.pages[index];
  if (!page) return m;
  const panes = [...page.panes];
  const visible = panes.slice(0, page.layout);
  const spare = sessionsOn(m, index, order).filter(
    (id) => !visible.includes(id),
  );
  for (let pane = 0; pane < page.layout; pane++) {
    if (panes[pane]) continue;
    const id = spare.shift();
    if (!id) break;
    // One kept in a panel the layout hides comes out of it.
    const hidden = panes.indexOf(id);
    if (hidden >= 0) panes[hidden] = null;
    panes[pane] = id;
  }
  return withPage(m, index, { panes });
}

/**
 * The pages `restore_sessions` gave back, with the tabs that came back. Empty
 * panels are filled from the page's other tabs, and a page with no tab left
 * (they couldn't start) goes.
 */
export function fromRestored(restored: {
  sessions: { id: string }[];
  sessionPages: number[];
  pages: { panes: (string | null)[]; layout: Layout; focusedPane: number }[];
  currentPage: number;
}): Pages {
  if (!restored.pages.length) return initialPages();
  const pages: TerminalPage[] = restored.pages
    .slice(0, MAX_PAGES)
    .map((p, i) => ({
      id: i + 1,
      layout: p.layout,
      panes: [...p.panes],
      focusedPane: p.focusedPane,
    }));
  const pageOf: Record<string, number> = {};
  restored.sessions.forEach((s, i) => {
    const index = restored.sessionPages[i] ?? 0;
    pageOf[s.id] = index < pages.length ? index + 1 : 1;
  });
  for (const page of pages)
    page.panes = page.panes.map((id) =>
      id && pageOf[id] === page.id ? id : null,
    );
  const order = restored.sessions.map((s) => s.id);
  let m: Pages = {
    pages,
    current: Math.min(Math.max(0, restored.currentPage), pages.length - 1),
    pageOf,
  };
  for (let i = 0; i < pages.length; i++) m = fillPanes(m, i, order);
  return prunePages(m, order);
}

/**
 * Removes the pages, other than the first, that have no sessions. With `only`,
 * just that page is considered: an empty page the user just added stays.
 */
export function prunePages(m: Pages, order: string[], only?: number): Pages {
  const shown = m.pages[m.current];
  const pages = m.pages.filter(
    (p, i) =>
      i === 0 ||
      (only !== undefined && p.id !== only) ||
      order.some((id) => m.pageOf[id] === p.id),
  );
  if (pages.length === m.pages.length) return m;
  let current = pages.indexOf(shown);
  if (current < 0) {
    // The page on screen went: show the one before it.
    const before = m.pages.slice(0, m.current).filter((p) => pages.includes(p));
    current = Math.max(0, pages.indexOf(before[before.length - 1]));
  }
  return { ...m, pages, current };
}

/**
 * Takes a session off its page. Its panel shows another session of that page,
 * and a page left empty goes, unless it is page 1. `order` is every terminal
 * session in tab order, the removed one included or not.
 */
export function dropSession(m: Pages, id: string, order: string[]): Pages {
  const index = pageIndexOf(m, id);
  const pageOf = { ...m.pageOf };
  delete pageOf[id];
  const remaining = order.filter((s) => s !== id);
  if (index < 0) return { ...m, pageOf };
  const page = m.pages[index];
  let next = withPage({ ...m, pageOf }, index, {
    panes: page.panes.map((p) => (p === id ? null : p)),
  });
  next = fillPanes(next, index, remaining);
  return prunePages(next, remaining, page.id);
}

/**
 * Moves a session to the page at `target`; one past the last page makes a new
 * page. The session gets a free panel, or the focused one, and its page is shown.
 */
export function moveToPage(
  m: Pages,
  id: string,
  target: number,
  order: string[],
): Pages {
  const from = pageIndexOf(m, id);
  if (target === from || target < 0 || target > m.pages.length) return m;
  let next = m;
  if (target === m.pages.length) {
    if (target >= MAX_PAGES) return m;
    next = addPage(m);
  }
  const targetId = next.pages[target].id;
  // Leaving can remove the old page, which moves the target's index.
  next = dropSession(next, id, order);
  const index = next.pages.findIndex((p) => p.id === targetId);
  return putOn(next, id, index);
}

/**
 * Shows a session. With a panel, it goes there on the current page, coming over
 * from its own page if need be; without one, its page is shown and the session
 * is put in that page's focused panel unless a panel already shows it.
 */
export function showSession(
  m: Pages,
  id: string,
  order: string[],
  pane?: number,
): Pages {
  const index = pageIndexOf(m, id);
  if (pane !== undefined) {
    if (index === m.current || index < 0) return putOn(m, id, m.current, pane);
    const shownId = m.pages[m.current].id;
    const left = dropSession(m, id, order);
    const current = left.pages.findIndex((p) => p.id === shownId);
    return putOn({ ...left, current }, id, current, pane);
  }
  if (index < 0) return putOn(m, id, m.current);
  const page = m.pages[index];
  const shown = page.panes.slice(0, page.layout).indexOf(id);
  return putOn(m, id, index, shown >= 0 ? shown : page.focusedPane);
}

/** Changes the current page's layout and fills the panels it opens. */
export function setLayout(m: Pages, layout: Layout, order: string[]): Pages {
  const page = m.pages[m.current];
  const next = withPage(m, m.current, {
    layout,
    focusedPane: Math.min(page.focusedPane, layout - 1),
  });
  return fillPanes(next, m.current, order);
}

export function focusPane(m: Pages, focusedPane: number): Pages {
  return withPage(m, m.current, { focusedPane });
}

export function goToPage(m: Pages, index: number): Pages {
  return index >= 0 && index < m.pages.length && index !== m.current
    ? { ...m, current: index }
    : m;
}

/** Sessions that have no page yet (open before a reload) join the first page. */
export function adopt(m: Pages, order: string[]): Pages {
  const known = new Set(m.pages.map((p) => p.id));
  const orphans = order.filter((id) => !known.has(m.pageOf[id]));
  if (!orphans.length) return m;
  const pageOf = { ...m.pageOf };
  for (const id of orphans) pageOf[id] = m.pages[0].id;
  return fillPanes({ ...m, pageOf }, 0, order);
}
