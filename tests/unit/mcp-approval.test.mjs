import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import {
  claudeSetup,
  codexSetup,
  secondsLeft,
  shownDetail,
  swallowKey,
} from '../../src/mcpApproval.ts';

test('Enter never approves', () => {
  assert.equal(swallowKey('Enter', true), true);
  assert.equal(swallowKey('NumpadEnter', true), true);
  // Enter still works on Deny.
  assert.equal(swallowKey('Enter', false), false);
  // Space or a click on Allow is a deliberate choice.
  assert.equal(swallowKey(' ', true), false);
});

test('the whole command is shown, however long', () => {
  // A routine start, padding, then the real payload at the very end.
  const hidden = `git status${' '.repeat(1900)}; del /s /q C:\\x`;
  assert.equal(hidden.length <= 2000, true);
  assert.equal(shownDetail(hidden), hidden);
  const many = Array.from({ length: 20 }, (_, i) => `Stop p${i}`).join('\n');
  assert.equal(shownDetail(many), many);
  // The dialog renders that text and has no preview to expand first.
  const dialog = readFileSync(
    new URL('../../src/components/McpApproval.tsx', import.meta.url),
    'utf8',
  );
  assert.match(dialog, /\{shownDetail\(prompt\.detail\)\}/);
  assert.doesNotMatch(dialog, /showAll|preview\(/);
});

test('the countdown never goes below zero', () => {
  assert.equal(secondsLeft(61_000, 1_000), 60);
  assert.equal(secondsLeft(1_500, 1_000), 1);
  assert.equal(secondsLeft(1_000, 5_000), 0);
});

test('setup commands quote the path', () => {
  const exe = String.raw`C:\Program Files\OLUZA Shell\oluza-shell.exe`;
  assert.equal(
    claudeSetup(exe, 'powershell'),
    String.raw`claude mcp add oluza -- 'C:\Program Files\OLUZA Shell\oluza-shell.exe' --mcp`,
  );
  assert.equal(
    claudeSetup(exe, 'cmd'),
    String.raw`claude mcp add oluza -- "C:\Program Files\OLUZA Shell\oluza-shell.exe" --mcp`,
  );
  // PowerShell expands `$name`, `$(…)` and backticks in double quotes; in
  // single quotes they stay text, and a `'` is doubled.
  const odd = String.raw`C:\Users\O'Neil $(calc)` + '`n\\oluza-shell.exe';
  assert.equal(
    claudeSetup(odd, 'powershell'),
    String.raw`claude mcp add oluza -- 'C:\Users\O''Neil $(calc)` +
      "`n\\oluza-shell.exe' --mcp",
  );
  assert.equal(
    codexSetup(exe),
    '[mcp_servers.oluza]\ncommand = "C:\\\\Program Files\\\\OLUZA Shell\\\\oluza-shell.exe"\nargs = ["--mcp"]',
  );
});
