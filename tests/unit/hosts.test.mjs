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
  assert.deepEqual(
    hostProblems({ ...good, host: '[::1]', jump: 'me@gw:2222' }),
    {},
  );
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

test('tmux names and port forwards follow the back end’s rules', async () => {
  const { validTmux, forwardsValid, hostProblems } =
    await import('../../src/hosts.ts');
  assert.ok(validTmux('oluza') && validTmux('work_2-a'));
  for (const bad of ['', 'a b', 'a;b', '$(x)', '-x', 'x'.repeat(33)])
    assert.ok(!validTmux(bad), bad);
  const row = (local, remoteHost, remote) => ({ local, remoteHost, remote });
  assert.ok(
    forwardsValid([
      row('5432', 'localhost', '5432'),
      row('8080', '[::1]', '80'),
    ]),
  );
  assert.ok(!forwardsValid([row('0', 'localhost', '1')]));
  assert.ok(!forwardsValid([row('1', '-oProxyCommand=x', '2')]));
  assert.ok(!forwardsValid([row('1', 'a', '2'), row('1', 'b', '3')]));
  assert.ok(
    !forwardsValid(
      Array.from({ length: 11 }, (_, i) => row(String(i + 1), 'a', '1')),
    ),
  );
  const base = {
    name: 'A',
    host: 'a',
    port: '22',
    user: 'u',
    identity: '',
    jump: '',
  };
  assert.equal(hostProblems({ ...base, tmux: 'bad name' }).tmux, 'tmux');
  assert.equal(hostProblems({ ...base, tmux: null }).tmux, undefined);
  assert.equal(
    hostProblems({ ...base, forwards: [row('x', 'a', '1')] }).forwards,
    'forwards',
  );
});
