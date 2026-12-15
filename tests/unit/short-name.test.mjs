import test from 'node:test';
import assert from 'node:assert/strict';
import { shortTabName } from '../../src/shortName.ts';

test('the app’s own session names are shortened', () => {
  assert.equal(shortTabName('PowerShell 04', 'powershell'), 'PS 04');
  assert.equal(shortTabName('PowerShell 7 02', 'pwsh'), 'PS7 02');
  assert.equal(shortTabName('Command Prompt 01', 'cmd'), 'CMD 01');
  assert.equal(shortTabName('Git Bash 03', 'git-bash'), 'Bash 03');
  assert.equal(shortTabName('Ubuntu 01', 'wsl:Ubuntu'), 'WSL 01');
  assert.equal(shortTabName('Ubuntu-22.04 12', 'wsl:Ubuntu-22.04'), 'WSL 12');
  assert.equal(
    shortTabName('PowerShell 05 · Admin', 'powershell'),
    'PS 05 · Admin',
  );
});

test('names the user chose, and SSH hosts, stay as they are', () => {
  assert.equal(shortTabName('Server logs', 'powershell'), 'Server logs');
  assert.equal(shortTabName('PowerShell', 'powershell'), 'PowerShell');
  assert.equal(shortTabName('PowerShell 4', 'powershell'), 'PowerShell 4');
  assert.equal(
    shortTabName('PowerShell 04 x', 'powershell'),
    'PowerShell 04 x',
  );
  assert.equal(
    shortTabName('Command Prompt 01', 'powershell'),
    'Command Prompt 01',
  );
  assert.equal(shortTabName('SSH 01', 'ssh:abc'), 'SSH 01');
});
