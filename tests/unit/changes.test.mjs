import test from 'node:test';
import assert from 'node:assert/strict';
import { diffLines, splitPath, timeAgo } from '../../src/changes.ts';

test('a path splits into its folder and file name', () => {
  assert.deepEqual(splitPath('src/components/A.tsx'), [
    'src/components/',
    'A.tsx',
  ]);
  assert.deepEqual(splitPath('README.md'), ['', 'README.md']);
  assert.deepEqual(splitPath('مجلد/ملف.txt'), ['مجلد/', 'ملف.txt']);
});

test('diff lines get their kind, and the header is meta', () => {
  const text = [
    'diff --git a/x b/x',
    'index 1..2 100644',
    '--- a/x',
    '+++ b/x',
    '@@ -1,2 +1,2 @@',
    ' same',
    '-old',
    '+جديد',
    '\\ No newline at end of file',
    '',
  ].join('\n');
  assert.deepEqual(
    diffLines(text).map((l) => l.kind),
    ['meta', 'meta', 'meta', 'meta', 'hunk', 'context', 'del', 'add', 'meta'],
  );
});

test('a second file in one diff starts a new header', () => {
  const text =
    '@@ -1 +1 @@\n+a\ndiff --git a/y b/y\n--- a/y\n+++ b/y\n@@ -1 +1 @@\n-b\n';
  assert.deepEqual(
    diffLines(text).map((l) => l.kind),
    ['hunk', 'add', 'meta', 'meta', 'meta', 'hunk', 'del'],
  );
});

test('an added-file diff made from an untracked file reads as added lines', () => {
  const text = '--- /dev/null\n+++ b/n.txt\n@@ -0,0 +1,2 @@\n+one\n+سطر\n';
  assert.deepEqual(
    diffLines(text).map((l) => l.kind),
    ['meta', 'meta', 'hunk', 'add', 'add'],
  );
});

test('checkpoint times read as time ago, in the app language', () => {
  const now = 1_800_000_000_000;
  const at = (s) => now / 1000 - s;
  assert.equal(timeAgo(at(5), now, 'en'), '5 seconds ago');
  assert.equal(timeAgo(at(0), now, 'en'), 'now');
  assert.equal(timeAgo(at(180), now, 'en'), '3 minutes ago');
  assert.equal(timeAgo(at(7200), now, 'en'), '2 hours ago');
  assert.equal(timeAgo(at(86400), now, 'en'), 'yesterday');
  assert.ok(timeAgo(at(180), now, 'ar').includes('دقائق'));
});
