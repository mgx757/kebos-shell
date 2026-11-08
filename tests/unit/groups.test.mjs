// Tab groups in split layouts: `npm run test:unit`.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  clampGroup,
  closeTab,
  groupCount,
  groupOf,
  groupPanes,
  groupsOf,
  placeNew,
  swapTabs,
} from '../../src/groups.ts';

const tabs = (n) => Array.from({ length: n }, (_, i) => `s${i + 1}`);

test('four panels: tabs 1-4 are group 1, tabs 5-8 group 2', () => {
  assert.equal(groupCount(8, 4), 2);
  assert.equal(groupCount(9, 4), 3);
  assert.equal(groupOf(3, 4), 0);
  assert.equal(groupOf(4, 4), 1);
  assert.deepEqual(groupPanes(tabs(8), 1, 4), ['s5', 's6', 's7', 's8']);
  assert.deepEqual(groupPanes(tabs(6), 1, 4), ['s5', 's6', null, null]);
  assert.deepEqual(
    groupsOf(tabs(6), 4).map((g) => g.length),
    [4, 2],
  );
});

test('two panels: groups of two; one panel has no groups', () => {
  assert.equal(groupCount(5, 2), 3);
  assert.equal(groupOf(4, 2), 2);
  assert.deepEqual(groupPanes(tabs(5), 1, 2), ['s3', 's4', null, null]);
  assert.deepEqual(groupPanes(tabs(5), 2, 2), ['s5', null, null, null]);
  assert.equal(groupCount(5, 1), 0);
  assert.equal(clampGroup(7, 5, 2), 2);
  assert.equal(clampGroup(1, 0, 4), 0);
});

test('a new session takes the shown group free slot', () => {
  assert.deepEqual(placeNew(6, 1, 4), { index: 6, group: 1 });
  assert.deepEqual(placeNew(0, 0, 2), { index: 0, group: 0 });
});

test('a new session goes last, in a new group, when the group is full', () => {
  assert.deepEqual(placeNew(8, 1, 4), { index: 8, group: 2 });
  // Group 1 is shown and full; the new tab opens group 3.
  assert.deepEqual(placeNew(8, 0, 4), { index: 8, group: 2 });
  assert.deepEqual(placeNew(4, 1, 2), { index: 4, group: 2 });
});

test('closing a tab shifts the later ones, keeping groups full', () => {
  const closed = closeTab(tabs(8), 's2', 's6');
  assert.deepEqual(closed.tabs, ['s1', 's3', 's4', 's5', 's6', 's7', 's8']);
  assert.equal(closed.focus, 's6');
  assert.deepEqual(groupPanes(closed.tabs, 0, 4), ['s1', 's3', 's4', 's5']);
  assert.deepEqual(groupPanes(closed.tabs, 1, 4), ['s6', 's7', 's8', null]);
  // The focused tab closes: the next one takes its place.
  assert.equal(closeTab(tabs(8), 's6', 's6').focus, 's7');
  // The last tab closes: the one before it is focused, in the group before.
  const last = closeTab(tabs(5), 's5', 's5');
  assert.equal(last.focus, 's4');
  assert.equal(groupOf(last.tabs.indexOf(last.focus), 4), 0);
  assert.deepEqual(closeTab(['s1'], 's1', 's1'), { tabs: [], focus: null });
});

test('the panel dropdown swaps two tabs, keeping the order rule', () => {
  // Group 2 is shown; panel 1 picks s2 from group 1.
  const order = swapTabs(tabs(8), 's2', 's5');
  assert.deepEqual(order, ['s1', 's5', 's3', 's4', 's2', 's6', 's7', 's8']);
  assert.deepEqual(groupPanes(order, 1, 4), ['s2', 's6', 's7', 's8']);
  assert.deepEqual(groupPanes(order, 0, 4), ['s1', 's5', 's3', 's4']);
  assert.deepEqual(swapTabs(tabs(3), 's1', 'missing'), tabs(3));
});
