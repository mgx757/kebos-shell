import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  compileMatcher,
  runSearch,
  snippet,
  MAX_RESULTS,
} from '../../src/searchAll.ts';

const source = (count, text) => ({ id: text, count, line: () => text });

test('text search ignores case and finds the first match', () => {
  const m = compileMatcher('error', false);
  assert(m.ok);
  assert.deepEqual(m.find('Build ERROR: x'), [6, 11]);
  assert.equal(m.find('all fine'), null);
});

test('regex search is case-insensitive; special characters are text when it is off', () => {
  const on = compileMatcher('a+b', true);
  assert(on.ok);
  assert.deepEqual(on.find('xAAB'), [1, 4]);
  const off = compileMatcher('a+b', false);
  assert(off.ok);
  assert.equal(off.find('aab'), null);
  assert.deepEqual(off.find('xa+b'), [1, 4]);
});

test('a broken regex gives an error, and an empty match matches nothing', () => {
  const bad = compileMatcher('(', true);
  assert(!bad.ok && bad.error.length > 0);
  const empty = compileMatcher('a*', true);
  assert(empty.ok);
  assert.equal(empty.find('bbb'), null);
  assert.equal(compileMatcher('', false).ok, false);
});

test('snippet trims long lines around the match', () => {
  const text = 'x'.repeat(100) + 'NEEDLE' + 'y'.repeat(300);
  const s = snippet(text, 100, 106);
  assert.equal(s.match, 'NEEDLE');
  assert(s.head.startsWith('…') && s.tail.endsWith('…'));
  assert(s.head.length < 50 && s.tail.length < 130);
});

test('runSearch works in steps and stops at the result limit', () => {
  const queue = [];
  let last;
  let calls = 0;
  const m = compileMatcher('a', false);
  runSearch(
    [source(300, 'a'), source(300, 'b'), source(300, 'a')],
    m,
    (hits, done) => {
      calls++;
      last = { hits, done };
    },
    (work) => queue.push(work),
    -1,
  );
  while (queue.length && !last?.done) queue.shift()();
  assert(calls > 2, 'it ran in several steps');
  assert.equal(last.hits.length, MAX_RESULTS);
  assert(last.done);
});

test('a small search finishes in one step with every hit', () => {
  const q = [];
  let end;
  runSearch(
    [source(3, 'a'), source(2, 'b')],
    compileMatcher('a', false),
    (hits, done) => (end = { hits, done }),
    (work) => q.push(work),
  );
  q.shift()();
  assert.equal(end.hits.length, 3);
  assert(end.done);
});

test('a cancelled search reports nothing more', () => {
  const q = [];
  let calls = 0;
  const cancel = runSearch(
    [source(10, 'a')],
    compileMatcher('a', false),
    () => calls++,
    (work) => q.push(work),
  );
  cancel();
  q.shift()();
  assert.equal(calls, 0);
});
