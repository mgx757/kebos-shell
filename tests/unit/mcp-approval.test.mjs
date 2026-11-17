import test from 'node:test';
import assert from 'node:assert/strict';
import {
  PREVIEW_CHARS,
  claudeSetup,
  codexSetup,
  needsShowAll,
  preview,
  secondsLeft,
  swallowKey,
} from '../../src/mcpApproval.ts';

test('Enter never approves', () => {
  assert.equal(swallowKey('Enter', true), true);
  assert.equal(swallowKey('NumpadEnter', true), true);
  // Enter still works on Deny and Show all.
  assert.equal(swallowKey('Enter', false), false);
  // Space or a click on Allow is a deliberate choice.
  assert.equal(swallowKey(' ', true), false);
});

test('a long command is cut only behind Show all', () => {
  const short = 'npm test';
  assert.equal(needsShowAll(short), false);
  assert.equal(preview(short), short);
  const long = 'x'.repeat(PREVIEW_CHARS + 50);
  assert.equal(needsShowAll(long), true);
  assert.ok(preview(long).endsWith('…'));
  assert.ok(preview(long).length < long.length);
  const many = Array.from({ length: 20 }, (_, i) => `Stop p${i}`).join('\n');
  assert.equal(needsShowAll(many), true);
});

test('the countdown never goes below zero', () => {
  assert.equal(secondsLeft(61_000, 1_000), 60);
  assert.equal(secondsLeft(1_500, 1_000), 1);
  assert.equal(secondsLeft(1_000, 5_000), 0);
});

test('setup commands quote the path', () => {
  const exe = String.raw`C:\Program Files\OLUZA Shell\oluza-shell.exe`;
  assert.equal(
    claudeSetup(exe),
    String.raw`claude mcp add oluza -- "C:\Program Files\OLUZA Shell\oluza-shell.exe" --mcp`,
  );
  assert.equal(
    codexSetup(exe),
    '[mcp_servers.oluza]\ncommand = "C:\\\\Program Files\\\\OLUZA Shell\\\\oluza-shell.exe"\nargs = ["--mcp"]',
  );
});
