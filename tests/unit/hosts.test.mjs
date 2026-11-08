// SSH host form checks: `npm run test:unit`.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { hostProblems, importable, validJump } from '../../src/hosts.ts';

const good = {
  name: 'web',
  host: 'example.com',
  port: '22',
  user: 'deploy',
  identity: '',
  jump: '',
};

test('a normal host has no problems', () => {
  assert.deepEqual(hostProblems(good), {});
  assert.deepEqual(hostProblems({ ...good, host: '[::1]', jump: 'me@gw:2222' }), {});
});

test('values that could pass as options are refused', () => {
  assert.ok(hostProblems({ ...good, host: '-oProxyCommand=x' }).host);
  assert.ok(hostProblems({ ...good, user: '-l' }).user);
  assert.ok(hostProblems({ ...good, jump: '-oFoo=1' }).jump);
  assert.ok(hostProblems({ ...good, port: '0' }).port);
  assert.ok(hostProblems({ ...good, port: '70000' }).port);
  assert.ok(hostProblems({ ...good, identity: 'id_ed25519' }).identity);
  assert.equal(validJump('user@host:22'), true);
  assert.equal(validJump('a b@host'), false);
});

test('imported entries with a problem are never sent', () => {
  const ok = { alias: 'a', hostName: 'a.com', problem: null };
  const bad = { alias: 'b', hostName: 'b', problem: 'The user is not valid.' };
  assert.deepEqual(importable([ok, bad]), [ok]);
});
