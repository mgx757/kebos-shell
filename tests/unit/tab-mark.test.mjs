import test from 'node:test';
import assert from 'node:assert/strict';
import { tabDot, topDot } from '../../src/tabMark.ts';

test('red hides every other dot', () => {
  for (const state of ['running', 'waiting', 'success', 'failed', 'idle'])
    assert.equal(tabDot(true, state, true), 'attention');
  assert.equal(tabDot(true, undefined, false), 'attention');
});

test('running is orange; idle, finished and failed are green', () => {
  assert.equal(tabDot(false, 'running', false), 'working');
  for (const state of ['idle', 'success', 'failed', undefined])
    assert.equal(tabDot(false, state, false), 'idle');
});

test('a long run that ended out of sight gets the ring', () => {
  assert.equal(tabDot(false, 'waiting', true), 'finished');
  // Seen, or typed in: no ring.
  assert.equal(tabDot(false, 'waiting', false), 'idle');
  assert.equal(tabDot(false, 'idle', true), 'idle');
});

test('a group shows one dot: red > orange > ring > green', () => {
  assert.equal(topDot([]), 'idle');
  assert.equal(topDot(['idle', 'finished']), 'finished');
  assert.equal(topDot(['finished', 'working', 'idle']), 'working');
  assert.equal(topDot(['working', 'attention', 'finished']), 'attention');
});
