import test from 'node:test';
import assert from 'node:assert/strict';
import { tabMark, topMark } from '../../src/tabMark.ts';

test('a "!" hides every other mark', () => {
  for (const state of ['running', 'failed', 'waiting', 'success', 'idle'])
    assert.equal(tabMark(true, state), 'attention');
  assert.equal(tabMark(true, undefined), 'attention');
});

test('attention while the check is showing shows the "!"', () => {
  assert.equal(tabMark(false, 'waiting'), 'waiting');
  assert.equal(tabMark(true, 'waiting'), 'attention');
});

test('a finished shell command plus an attention signal shows "!" only', () => {
  assert.equal(tabMark(false, 'success'), 'success');
  assert.equal(tabMark(true, 'success'), 'attention');
});

test('attention, input, active, idle ends with the check', () => {
  const steps = [
    [true, 'running', 'attention'],
    [false, 'running', 'running'],
    [false, 'waiting', 'waiting'],
  ];
  for (const [asked, state, want] of steps)
    assert.equal(tabMark(asked, state), want);
  assert.equal(tabMark(false, 'idle'), null);
  assert.equal(tabMark(false, undefined), null);
});

test('a group shows one mark: ! > busy > failed > check > none', () => {
  assert.equal(topMark([]), null);
  assert.equal(topMark([null, 'success']), 'success');
  assert.equal(topMark(['success', 'failed']), 'failed');
  assert.equal(topMark(['failed', 'running', 'waiting']), 'running');
  assert.equal(topMark(['running', 'attention', 'failed']), 'attention');
});
