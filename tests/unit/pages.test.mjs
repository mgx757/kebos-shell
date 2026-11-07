// Terminal pages: placement, removal and restore. `npm run test:unit`.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  MAX_PAGES,
  addPage,
  dropSession,
  fromRestored,
  initialPages,
  moveToPage,
  placeSession,
  setLayout,
  showSession,
} from '../../src/pages.ts';

/** Opens `ids` one after another, as Ctrl+Shift+T would. */
function open(m, ids) {
  return ids.reduce((acc, id) => placeSession(acc, id), m);
}
const fourPanels = (ids = []) => setLayout(open(initialPages(), ids), 4, ids);

test('a new session takes the first free panel of the current page', () => {
  const m = open(fourPanels(['a']), ['b', 'c']);
  assert.equal(m.pages.length, 1);
  assert.deepEqual(m.pages[0].panes, ['a', 'b', 'c', null]);
  assert.equal(m.pages[0].focusedPane, 2);
});

test('with the current page full, a new page is made with its layout and shown', () => {
  const m = open(fourPanels(), ['a', 'b', 'c', 'd', 'e']);
  assert.equal(m.pages.length, 2);
  assert.equal(m.current, 1);
  assert.equal(m.pages[1].layout, 4);
  assert.deepEqual(m.pages[1].panes, ['e', null, null, null]);
  assert.equal(m.pageOf.e, m.pages[1].id);
});

test('with the current page full, the next page with a free panel is used', () => {
  let m = open(fourPanels(), ['a', 'b', 'c', 'd', 'e']);
  m = { ...m, current: 0 };
  m = placeSession(m, 'f');
  assert.equal(m.pages.length, 2);
  assert.equal(m.current, 1);
  assert.deepEqual(m.pages[1].panes, ['e', 'f', null, null]);
});

test('on a single-panel page new sessions stay as tabs, with no limit', () => {
  const ids = Array.from({ length: 12 }, (_, i) => `s${i}`);
  const m = open(initialPages(), ids);
  assert.equal(m.pages.length, 1);
  assert.equal(m.current, 0);
  assert.equal(m.pages[0].panes[0], 's11');
  assert.ok(ids.every((id) => m.pageOf[id] === m.pages[0].id));
});

test('with every page full and no room for another, the focused panel is taken', () => {
  const ids = Array.from({ length: MAX_PAGES * 4 }, (_, i) => `s${i}`);
  let m = open(fourPanels(), ids);
  assert.equal(m.pages.length, MAX_PAGES);
  m = placeSession(m, 'extra');
  assert.equal(m.pages.length, MAX_PAGES);
  const page = m.pages[m.current];
  assert.equal(page.panes[page.focusedPane], 'extra');
  assert.equal(m.pageOf.extra, page.id);
});

test('a page left with no sessions is removed, and the one before is shown', () => {
  const ids = ['a', 'b', 'c', 'd', 'e'];
  let m = open(fourPanels(), ids);
  m = dropSession(m, 'e', ids);
  assert.equal(m.pages.length, 1);
  assert.equal(m.current, 0);
});

test('page 1 stays when it empties', () => {
  const ids = ['a', 'b', 'c', 'd', 'e'];
  let m = { ...open(fourPanels(), ids), current: 0 };
  let left = ids;
  for (const id of ['a', 'b', 'c', 'd']) {
    m = dropSession(m, id, left);
    left = left.filter((s) => s !== id);
  }
  assert.equal(m.pages.length, 2);
  assert.deepEqual(m.pages[0].panes, [null, null, null, null]);
});

test('an empty page the user added stays when another page changes', () => {
  let m = addPage(open(fourPanels(), ['a', 'b', 'c', 'd']));
  m = { ...m, current: 0 };
  m = placeSession(m, 'e');
  // Page 1 had no free panel: the empty page 2 took it.
  assert.equal(m.pageOf.e, m.pages[1].id);
  m = addPage(m);
  m = dropSession(m, 'e', ['a', 'b', 'c', 'd', 'e']);
  // Page 2 emptied and went; the added page 3 is now page 2, still there.
  assert.equal(m.pages.length, 2);
});

test('a closed panel shows another session of the same page', () => {
  const ids = ['a', 'b'];
  let m = open(initialPages(), ['a']);
  m = showSession(m, 'b', ids, 0);
  assert.deepEqual(m.pages[0].panes[0], 'b');
  m = dropSession(m, 'b', ids);
  assert.equal(m.pages[0].panes[0], 'a');
});

test('moving a session to another page, and to a new one', () => {
  const ids = ['a', 'b'];
  let m = open(setLayout(initialPages(), 2, []), ids);
  m = moveToPage(m, 'b', 1, ids);
  assert.equal(m.pages.length, 2);
  assert.equal(m.current, 1);
  assert.deepEqual(m.pages[0].panes.slice(0, 2), ['a', null]);
  assert.deepEqual(m.pages[1].panes[0], 'b');
  // Back again: page 2 empties and goes.
  m = moveToPage(m, 'b', 0, ids);
  assert.equal(m.pages.length, 1);
  assert.deepEqual(m.pages[0].panes.slice(0, 2), ['a', 'b']);
});

test('showing a session from another page switches to that page', () => {
  const ids = ['a', 'b', 'c', 'd', 'e'];
  let m = { ...open(fourPanels(), ids), current: 0 };
  m = showSession(m, 'e', ids);
  assert.equal(m.current, 1);
  assert.equal(m.pages[1].focusedPane, 0);
});

test('restore with 2 pages keeps each session on its page', () => {
  const m = fromRestored({
    sessions: [{ id: 'a' }, { id: 'b' }, { id: 'c' }],
    sessionPages: [0, 1, 1],
    pages: [
      { panes: ['a', null, null, null], layout: 1, focusedPane: 0 },
      // Panel 2 lost its tab, which could not start.
      { panes: ['b', null, null, null], layout: 2, focusedPane: 1 },
    ],
    currentPage: 1,
  });
  assert.equal(m.pages.length, 2);
  assert.equal(m.current, 1);
  assert.equal(m.pageOf.a, m.pages[0].id);
  assert.equal(m.pageOf.c, m.pages[1].id);
  // The empty panel is filled with the page's other tab.
  assert.deepEqual(m.pages[1].panes.slice(0, 2), ['b', 'c']);
});

test('restore drops a page whose tabs all failed to start', () => {
  const m = fromRestored({
    sessions: [{ id: 'a' }],
    sessionPages: [0],
    pages: [
      { panes: ['a', null, null, null], layout: 1, focusedPane: 0 },
      { panes: [null, null, null, null], layout: 4, focusedPane: 0 },
    ],
    currentPage: 1,
  });
  assert.equal(m.pages.length, 1);
  assert.equal(m.current, 0);
});
