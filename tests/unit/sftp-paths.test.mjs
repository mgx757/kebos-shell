import test from 'node:test';
import assert from 'node:assert/strict';
import {
  baseName,
  humanSize,
  joinRemote,
  parentRemote,
} from '../../src/sftpPaths.ts';

test('remote paths join and go up', () => {
  assert.equal(joinRemote('/home/me', 'src'), '/home/me/src');
  assert.equal(joinRemote('/', 'etc'), '/etc');
  assert.equal(joinRemote('', 'a'), 'a');
  assert.equal(parentRemote('/home/me/src'), '/home/me');
  assert.equal(parentRemote('/home/'), '/');
  assert.equal(parentRemote('/'), '/');
  assert.equal(parentRemote('relative'), '.');
});

test('base names and sizes', () => {
  assert.equal(baseName('C:\\Users\\me\\ملف.txt'), 'ملف.txt');
  assert.equal(baseName('/var/log/app.log'), 'app.log');
  assert.equal(humanSize(512), '512 B');
  assert.equal(humanSize(1536), '1.5 KB');
  assert.equal(humanSize(10 * 1024 * 1024), '10.0 MB');
});
