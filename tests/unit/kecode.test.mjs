import { test } from 'node:test';
import assert from 'node:assert/strict';
import { kecodeFolder, parseKecodeAttention } from '../../src/kecode.ts';

test('only the exact kecode:attention shape is accepted', () => {
  assert.deepEqual(
    parseKecodeAttention({
      type: 'kecode:attention',
      pending: 2,
      working: true,
    }),
    { pending: 2, working: true },
  );
  for (const bad of [
    null,
    'kecode:attention',
    [],
    {},
    { type: 'kecode:attention', pending: 1 },
    { type: 'kecode:attention', pending: 1, working: false, path: 'secret' },
    { type: 'other', pending: 1, working: false },
    { type: 'kecode:attention', pending: -1, working: false },
    { type: 'kecode:attention', pending: 1.5, working: false },
    { type: 'kecode:attention', pending: '1', working: false },
    { type: 'kecode:attention', pending: 1, working: 'yes' },
  ])
    assert.equal(parseKecodeAttention(bad), null, JSON.stringify(bad));
});

test('Open in kecode uses the current folder, never for SSH or WSL', () => {
  const base = { directory: 'C:/Users/a' };
  assert.equal(kecodeFolder({ ...base, shell: 'pwsh' }), 'C:/Users/a');
  assert.equal(
    kecodeFolder({ ...base, shell: 'cmd', cwd: 'D:/work' }),
    'D:/work',
  );
  assert.equal(kecodeFolder({ ...base, shell: 'ssh:host' }), null);
  assert.equal(
    kecodeFolder({ ...base, shell: 'wsl:Ubuntu', cwd: '/home/a' }),
    null,
  );
  assert.equal(kecodeFolder({ ...base, shell: 'cmd', cwd: '/mnt/c' }), null);
});
