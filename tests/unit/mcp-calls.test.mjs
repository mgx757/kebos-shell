import test from 'node:test';
import assert from 'node:assert/strict';
import { callsCsv, filterCalls } from '../../src/mcpCalls.ts';

const calls = [
  {
    at: 0,
    tool: 'list_sessions',
    session: null,
    allowed: true,
    granted: false,
  },
  {
    at: 1000,
    tool: 'run_command',
    session: 's1',
    allowed: true,
    granted: true,
  },
  {
    at: 2000,
    tool: 'run_command',
    session: 's1',
    allowed: false,
    granted: false,
  },
  { at: 3000, tool: 'free_port', session: null, allowed: true, granted: false },
];

test('filters pick refused, allowed without asking, and actions', () => {
  assert.equal(filterCalls(calls, 'all').length, 4);
  assert.deepEqual(
    filterCalls(calls, 'refused').map((c) => c.at),
    [2000],
  );
  assert.deepEqual(
    filterCalls(calls, 'granted').map((c) => c.at),
    [1000],
  );
  assert.deepEqual(
    filterCalls(calls, 'actions').map((c) => c.at),
    [1000, 2000, 3000],
  );
});

test('the CSV has a header, one row per call, and safe cells', () => {
  const csv = callsCsv(calls).split('\r\n');
  assert.equal(csv[0], 'time,tool,session,result,without_asking');
  assert.equal(csv[2], '1970-01-01T00:00:01.000Z,run_command,s1,allowed,yes');
  const odd = callsCsv([
    { at: 0, tool: '=cmd', session: 'a,"b"', allowed: false, granted: false },
  ]).split('\r\n')[1];
  assert.equal(odd, `1970-01-01T00:00:00.000Z,'=cmd,"a,""b""",refused,no`);
});
