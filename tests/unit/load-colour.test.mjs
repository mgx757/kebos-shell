import test from 'node:test';
import assert from 'node:assert/strict';
import { loadColour } from '../../src/loadColour.ts';

const mix = (from, to, share) =>
  `color-mix(in oklab, var(--load-${to}) ${share}%, var(--load-${from}))`;

test('a meter runs from white through orange to red at 95%', () => {
  assert.equal(loadColour(0), mix('low', 'middle', 0));
  assert.equal(loadColour(35), mix('low', 'middle', 50));
  assert.equal(loadColour(70), mix('low', 'middle', 100));
  assert.equal(loadColour(82.5), mix('middle', 'high', 50));
  assert.equal(loadColour(95), mix('middle', 'high', 100));
});

test('values outside the scale keep the end colours', () => {
  assert.equal(loadColour(-5), loadColour(0));
  assert.equal(loadColour(100), loadColour(95));
});
