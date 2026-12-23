import test from 'node:test';
import assert from 'node:assert/strict';
import { cachedCheck, findLinks, usableLinks } from '../../src/smartLinks.ts';

const files = (text) => findLinks(text).filter((l) => l.kind === 'file');
const urls = (text) => findLinks(text).filter((l) => l.kind === 'url');

test('http and https URLs are links, and trailing punctuation is not part of them', () => {
  assert.deepEqual(
    urls(
      'see https://example.com/a?b=c#d. Then http://localhost:3000/x, ok',
    ).map((l) => l.text),
    ['https://example.com/a?b=c#d', 'http://localhost:3000/x'],
  );
  assert.deepEqual(
    urls('(https://a.dev/path)').map((l) => l.text),
    ['https://a.dev/path'],
  );
  assert.deepEqual(
    urls('https://en.wikipedia.org/wiki/Rust_(language)').map((l) => l.text),
    ['https://en.wikipedia.org/wiki/Rust_(language)'],
  );
  const [link] = urls('x https://a.dev y');
  assert.deepEqual([link.start, link.end], [2, 15]);
});

test('other schemes are not links', () => {
  for (const text of [
    'file:///C:/Windows/System32/calc.exe',
    'ftp://example.com/x',
    'javascript:alert(1)',
    'ms-settings:privacy',
    'mailto:a@b.c',
    'http://',
  ]) {
    assert.deepEqual(urls(text), [], text);
  }
});

test('absolute Windows paths, with and without a location', () => {
  assert.deepEqual(
    files(String.raw`error in C:\work\app\src\main.ts:12:5 now`).map((l) => [
      l.path,
      l.line,
      l.col,
    ]),
    [[String.raw`C:\work\app\src\main.ts`, 12, 5]],
  );
  const [plain] = files(String.raw`open D:\notes\todo.md`);
  assert.equal(plain.path, String.raw`D:\notes\todo.md`);
  assert.equal(plain.line, undefined);
  const [slashes] = files('C:/work/app/a.rs:7');
  assert.deepEqual(
    [slashes.path, slashes.line, slashes.col],
    ['C:/work/app/a.rs', 7, undefined],
  );
});

test('relative paths in every form', () => {
  const cases = [
    ['src/main.rs', 'src/main.rs', undefined, undefined],
    ['src/main.rs:10', 'src/main.rs', 10, undefined],
    ['src/main.rs:10:3', 'src/main.rs', 10, 3],
    [String.raw`.\src\lib.rs:4`, String.raw`.\src\lib.rs`, 4, undefined],
    ['../other/x.py:9:1', '../other/x.py', 9, 1],
    ['main.rs:10:5', 'main.rs', 10, 5],
    ['src/app.ts(10,5)', 'src/app.ts', 10, 5],
    [String.raw`src\Program.cs(42,13)`, String.raw`src\Program.cs`, 42, 13],
  ];
  for (const [text, path, line, col] of cases) {
    const found = files(`prefix ${text} suffix`);
    assert.equal(found.length, 1, text);
    assert.deepEqual(
      [found[0].path, found[0].line, found[0].col],
      [path, line, col],
      text,
    );
    assert.equal(found[0].text, text);
  }
});

test('TypeScript, MSBuild and Rust compiler output', () => {
  const ts = files(
    'src/app.ts(10,5): error TS2322: Type string is not assignable',
  );
  assert.deepEqual([ts[0].path, ts[0].line, ts[0].col], ['src/app.ts', 10, 5]);
  const msbuild = files(
    String.raw`C:\p\Program.cs(42,13): error CS1002: ; expected [C:\p\app.csproj]`,
  );
  assert.deepEqual(
    [msbuild[0].path, msbuild[0].line, msbuild[0].col],
    [String.raw`C:\p\Program.cs`, 42, 13],
  );
  const rust = files(' --> src/engine/mod.rs:314:9');
  assert.deepEqual(
    [rust[0].path, rust[0].line, rust[0].col],
    ['src/engine/mod.rs', 314, 9],
  );
  assert.equal(rust[0].text, 'src/engine/mod.rs:314:9');
});

test('prose, versions and bare names without a location are not references', () => {
  for (const text of [
    'e.g. something',
    'version 1.2.3 is out',
    'i.e. like this',
    'see main.rs for details',
    'Cargo.toml',
    'time 12:30:45',
  ]) {
    assert.deepEqual(files(text), [], text);
  }
});

test('a URL is one link, and its path is not found a second time as a file', () => {
  const found = findLinks(
    'https://example.com/docs/index.html:80 and src/a.ts:1',
  );
  assert.deepEqual(
    found.map((l) => [l.kind, l.text]),
    [
      ['url', 'https://example.com/docs/index.html:80'],
      ['file', 'src/a.ts:1'],
    ],
  );
});

test('a very long line is not searched', () => {
  assert.deepEqual(findLinks('a/b.ts:1 '.repeat(1000)), []);
  const started = Date.now();
  findLinks('a.'.repeat(1500) + '/');
  assert.ok(Date.now() - started < 500);
});

test('links to missing files are dropped, URLs stay', async () => {
  const asked = [];
  const exists = async (path, cwd) => {
    asked.push([path, cwd]);
    return path === 'src/here.rs';
  };
  const links = await usableLinks(
    'https://a.dev src/here.rs:3 src/gone.rs:4',
    String.raw`C:\proj`,
    exists,
  );
  assert.deepEqual(
    links.map((l) => l.text),
    ['https://a.dev', 'src/here.rs:3'],
  );
  assert.deepEqual(asked, [
    ['src/here.rs', String.raw`C:\proj`],
    ['src/gone.rs', String.raw`C:\proj`],
  ]);
});

test('answers are remembered per folder and a failed check is "no"', async () => {
  let calls = 0;
  const check = cachedCheck(async (path) => {
    calls += 1;
    if (path === 'boom') throw new Error('ipc');
    return true;
  });
  assert.equal(await check('a.ts', 'C:\\x'), true);
  assert.equal(await check('a.ts', 'C:\\x'), true);
  assert.equal(calls, 1);
  assert.equal(await check('a.ts', 'C:\\y'), true);
  assert.equal(calls, 2);
  assert.equal(await check('boom', 'C:\\x'), false);
});

test('quotes, pipes and redirects around a path are not part of it', () => {
  const paths = (text) => files(text).map((l) => [l.path, l.line, l.col]);
  assert.deepEqual(paths(`cat "src/a.ts"|grep x>out/b.txt 2>&1`), [
    ['src/a.ts', undefined, undefined],
    ['out/b.txt', undefined, undefined],
  ]);
  assert.deepEqual(paths(`'src/main.rs:3:9' \`./x/y.py:7\` <lib/z.c(4,2)>`), [
    ['src/main.rs', 3, 9],
    ['./x/y.py', 7, undefined],
    ['lib/z.c', 4, 2],
  ]);
  assert.deepEqual(
    paths(String.raw`echo "it's \"C:\w\a.rs:1\"" && type C:\w\b.rs`),
    [
      [String.raw`C:\w\a.rs`, 1, undefined],
      [String.raw`C:\w\b.rs`, undefined, undefined],
    ],
  );
  // JSON output escapes the quote that ends the path.
  assert.deepEqual(
    paths(String.raw`{"file":\"src/a.ts\",\"at\":\"C:\w\b.rs(3,4)\"}`),
    [
      ['src/a.ts', undefined, undefined],
      [String.raw`C:\w\b.rs`, 3, 4],
    ],
  );
  // A longer path is still not cut short.
  assert.deepEqual(paths(String.raw`C:\w\a.rs\more`), []);
});

test('Arabic and other non-ASCII names are paths', () => {
  const paths = (text) => files(text).map((l) => [l.path, l.line]);
  assert.deepEqual(paths(String.raw`خطأ في C:\مشاريع\تطبيق\ملف.ts:12 الآن`), [
    [String.raw`C:\مشاريع\تطبيق\ملف.ts`, 12],
  ]);
  assert.deepEqual(paths('./مجلد/项目/fichier-é.rs:5، ثم src/ملف.py'), [
    ['./مجلد/项目/fichier-é.rs', 5],
    ['src/ملف.py', undefined],
  ]);
  const [link] = files('🙂 src/a.ts:1');
  assert.equal('🙂 src/a.ts:1'.slice(link.start, link.end), 'src/a.ts:1');
});

test('a very long line is searched quickly or not at all', () => {
  assert.deepEqual(findLinks(`${'x'.repeat(4000)} src/a.ts:1`), []);
  for (const filler of ['a', 'م', '#', 'a/', 'a.', 'a:1 ', '"', 'http://']) {
    const line =
      filler.repeat(Math.floor(3980 / filler.length)) + ' src/a.ts:1';
    const started = performance.now();
    const found = findLinks(line);
    const took = performance.now() - started;
    assert.ok(took < 500, `${JSON.stringify(filler)} took ${took} ms`);
    assert.equal(found.at(-1).text, 'src/a.ts:1', filler);
  }
});
