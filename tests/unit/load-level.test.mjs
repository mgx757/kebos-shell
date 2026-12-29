import test from 'node:test';
import assert from 'node:assert/strict';
import { loadLevel } from '../../src/loadLevel.ts';

test('a meter is white, orange from 70% and red only above 90%', () => {
  for (const value of [0, 35, 69.9]) assert.equal(loadLevel(value), 'normal');
  for (const value of [70, 85, 90]) assert.equal(loadLevel(value), 'high');
  for (const value of [90.1, 100]) assert.equal(loadLevel(value), 'critical');
});
