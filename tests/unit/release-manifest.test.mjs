import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  assetName,
  manifest,
  notesFrom,
} from '../../scripts/release-manifest.mjs';

test('the manifest has the shape the updater reads', () => {
  const file = manifest({
    version: '1.0.1',
    notes: 'Fixes.',
    signature: 'c2ln',
    date: new Date('2026-11-06T10:00:00Z'),
  });
  assert.equal(file.version, '1.0.1');
  assert.equal(file.pub_date, '2026-11-06T10:00:00.000Z');
  assert.deepEqual(Object.keys(file.platforms), ['windows-x86_64']);
  const { url, signature } = file.platforms['windows-x86_64'];
  assert.equal(signature, 'c2ln');
  assert.equal(
    url,
    'https://github.com/saleh0x1/oluza-shell-releases/releases/download/v1.0.1/OLUZA.Shell_1.0.1_x64-setup.exe',
  );
});

test('an asset name needs no URL encoding', () => {
  assert.equal(encodeURIComponent(assetName('1.0.0')), assetName('1.0.0'));
});

test('a version that is not a plain release is refused', () => {
  for (const version of ['1.0', '1.0.0-rc.1', 'v1.0.0', ''])
    assert.throws(() =>
      manifest({ version, notes: '', signature: '', date: new Date() }),
    );
});

test('notes come from the version section of the changelog only', () => {
  const changelog =
    '# Changelog\r\n\r\n## 1.0.1\r\n\r\n- One\r\n- Two\r\n\r\n## [1.0.0] - 2026\r\n\r\n- First\r\n';
  assert.equal(notesFrom(changelog, '1.0.1'), '- One\n- Two');
  assert.equal(notesFrom(changelog, '1.0.0'), '- First');
  assert.equal(notesFrom(changelog, '1.0.2'), null);
  assert.equal(notesFrom(changelog, '1.0'), null);
  assert.equal(notesFrom('## 2.0.0\n\n## 1.0.0\n- x', '2.0.0'), null);
});
