// Stalled xterm write queue: `npm run test:unit`.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createWriteWatchdog, STALL_MS } from '../../src/watchdog.ts';

/** A terminal whose write callbacks never run, as after xterm's queue dies. */
const deadTerminal = () => ({
  written: [],
  write(data, _callback) {
    this.written.push(data);
  },
});

/** A terminal that runs each write callback at once. */
const liveTerminal = () => ({
  write(_data, callback) {
    callback();
  },
});

function setup(term, { visible = true } = {}) {
  let clock = 0;
  const acks = [];
  const stalls = [];
  const page = { visible };
  const watchdog = createWriteWatchdog({
    ack: (seq) => acks.push(seq),
    onStall: () => stalls.push(clock),
    visible: () => page.visible,
    now: () => clock,
    every: () => () => {},
  });
  const write = (seq, data) => {
    if (watchdog.queued(seq)) term.write(data, () => watchdog.written(seq));
  };
  const advance = (ms) => {
    for (let t = 0; t < ms; t += 1000) {
      clock += 1000;
      watchdog.check();
    }
  };
  return { watchdog, write, advance, acks, stalls, page };
}

test('a dead write queue is acknowledged and reported once after 5 s', () => {
  const term = deadTerminal();
  const { watchdog, write, advance, acks, stalls } = setup(term);
  write(1, 'a');
  write(2, 'b');
  advance(STALL_MS - 1000);
  assert.deepEqual(acks, []);
  assert.equal(watchdog.stalled, false);
  advance(1000);
  assert.deepEqual(acks, [2]);
  assert.deepEqual(stalls, [STALL_MS]);
  advance(20000);
  assert.equal(stalls.length, 1);
});

test('after a stall each new frame is acknowledged and not written', () => {
  const term = deadTerminal();
  const { write, advance, acks } = setup(term);
  write(1, 'a');
  advance(STALL_MS);
  write(2, 'b');
  write(3, 'c');
  assert.deepEqual(acks, [1, 2, 3]);
  assert.deepEqual(term.written, ['a']);
});

test('a hidden page does not count towards a stall', () => {
  const term = deadTerminal();
  const { write, advance, stalls, page } = setup(term, { visible: false });
  write(1, 'a');
  advance(60000);
  assert.deepEqual(stalls, []);
  page.visible = true;
  advance(STALL_MS - 1000);
  assert.deepEqual(stalls, []);
  advance(1000);
  assert.equal(stalls.length, 1);
});

test('a working terminal never stalls, idle or busy', () => {
  const { write, advance, acks, stalls } = setup(liveTerminal());
  for (let seq = 1; seq <= 50; seq++) {
    write(seq, 'x');
    advance(1000);
  }
  advance(60000);
  assert.deepEqual(stalls, []);
  assert.deepEqual(acks, []);
});

test('slow callbacks that keep coming are not a stall', () => {
  const callbacks = [];
  const term = {
    write(_d, callback) {
      callbacks.push(callback);
    },
  };
  const { write, advance, stalls } = setup(term);
  for (let seq = 1; seq <= 10; seq++) write(seq, 'x');
  for (const callback of callbacks) {
    advance(STALL_MS - 1000);
    callback();
  }
  assert.deepEqual(stalls, []);
});
