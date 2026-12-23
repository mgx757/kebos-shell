import assert from 'node:assert/strict';
import { test } from 'node:test';
import { columnOf, daysLeft, siblings, totals } from '../../src/agentBoard.ts';

const task = (over = {}) => ({
  id: 'a',
  group: 'g',
  state: 'open',
  sessionId: 's',
  ...over,
});

test('a task stands where its agent does', () => {
  assert.equal(columnOf(task(), true, 'running'), 'needs');
  assert.equal(columnOf(task(), false, 'running'), 'working');
  assert.equal(columnOf(task(), false, 'idle'), 'working');
  assert.equal(columnOf(task(), false, undefined), 'working');
  for (const state of ['waiting', 'success', 'failed'])
    assert.equal(columnOf(task(), false, state), 'ready');
  // Its tab is closed: nothing asks and nothing works.
  assert.equal(columnOf(task({ sessionId: null }), true, 'running'), 'ready');
});

test('line counts skip binary files', () => {
  const files = [
    { added: 3, removed: 1 },
    { added: null, removed: null },
    { added: 2, removed: 0 },
  ];
  assert.deepEqual(totals(files), [5, 1]);
});

test('siblings are the other open tasks of the same group', () => {
  const all = [
    task(),
    task({ id: 'b' }),
    task({ id: 'c', state: 'discarded' }),
    task({ id: 'd', group: 'h' }),
  ];
  assert.deepEqual(
    siblings(all[0], all).map((t) => t.id),
    ['b'],
  );
});

test('the days left to restore round up and end at one', () => {
  const now = 1_800_000_000;
  assert.equal(daysLeft(now, now * 1000), 7);
  assert.equal(daysLeft(now - 6.5 * 86400, now * 1000), 1);
  assert.equal(daysLeft(now - 9 * 86400, now * 1000), 1);
});
