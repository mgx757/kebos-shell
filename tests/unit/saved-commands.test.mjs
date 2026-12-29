import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  commandMatches,
  fillCommand,
  placeholders,
  suggestName,
} from '../../src/savedCommands.ts';

test('a command asks for each name once, with its default', () => {
  assert.deepEqual(placeholders('npm run dev -- --port {port=3000}'), [
    { name: 'port', value: '3000' },
  ]);
  assert.deepEqual(placeholders('scp {file} {host}:{file} {host=web}'), [
    { name: 'file', value: '' },
    { name: 'host', value: 'web' },
  ]);
  assert.deepEqual(placeholders('echo {اسم}'), [{ name: 'اسم', value: '' }]);
  assert.deepEqual(placeholders('npm test'), []);
});

test('braces that belong to the shell are left alone', () => {
  for (const command of [
    'echo ${HOME}',
    'docker ps --format "{{.Names}}"',
    'docker inspect -f "{{json .State}}"',
    'Get-Process | Where-Object { $_.CPU -gt 5 }',
    'New-Object psobject -Property @{name=1}',
    'curl -d {"port":1}',
    'echo {1..5} {a,b}',
    'git stash show stash@{0}',
  ]) {
    assert.deepEqual(placeholders(command), [], command);
    assert.equal(fillCommand(command, { name: 'x', HOME: 'x' }), command);
  }
});

test('double braces keep one pair and ask nothing', () => {
  const command = "awk '{{print}}' {file}";
  assert.deepEqual(placeholders(command), [{ name: 'file', value: '' }]);
  assert.equal(fillCommand(command, { file: 'a.txt' }), "awk '{print}' a.txt");
});

test('values go in as typed', () => {
  assert.equal(
    fillCommand('echo {a} {a=1} {b}', { a: '$& "x y"', b: '{a}' }),
    'echo $& "x y" $& "x y" {a}',
  );
  assert.equal(fillCommand('echo {toString}', {}), 'echo {toString}');
});

test('search looks in the name, the text and the project', () => {
  const command = { id: '1', name: 'Serve', command: 'npm run dev' };
  assert.ok(commandMatches(command, 'Shop', 'shop DEV'));
  assert.ok(commandMatches(command, undefined, ''));
  assert.ok(!commandMatches(command, undefined, 'shop'));
});

test('a name is offered from the first words', () => {
  assert.equal(
    suggestName('  docker compose  logs -f web'),
    'docker compose logs',
  );
  assert.equal(suggestName('x'.repeat(90)).length, 60);
});
