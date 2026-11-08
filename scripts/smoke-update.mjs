// `npm run test:update`: the debug app against a fake 1.0.1 on a local server. It
// must find the update, verify it and offer it, and refuse a tampered file, a file
// signed for another version and a file signed by another key. Nothing is
// installed: `install_update` is never called. Signs with throwaway keys.
import { chromium } from '@playwright/test';
import { execFileSync, spawn } from 'node:child_process';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import assert from 'node:assert/strict';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const executable = path.join(
  root,
  'src-tauri',
  'target',
  'debug',
  'oluza-shell.exe',
);
const result = path.join(root, 'test-results', `update-${Date.now()}`);
const data = path.join(result, 'appdata');
await mkdir(data, { recursive: true });
const PASSWORD = 'throwaway-test-key';
const port = 9337;

function tauri(...args) {
  const quoted = args.map((arg) => `"${arg}"`).join(' ');
  return execFileSync(`npx tauri ${quoted}`, {
    cwd: root,
    encoding: 'utf8',
    shell: true,
    stdio: ['ignore', 'pipe', 'ignore'],
  });
}

function newKey(name) {
  const file = path.join(result, name);
  tauri('signer', 'generate', '-w', file, '-p', PASSWORD, '--ci', '-f');
  return file;
}

async function signed(key, file, version) {
  tauri(
    'signer',
    'sign',
    '-f',
    key,
    '-p',
    PASSWORD,
    '--app-version',
    version,
    file,
  );
  return (await readFile(`${file}.sig`, 'utf8')).trim();
}

const key = newKey('update.key');
const otherKey = newKey('other.key');
const payload = path.join(result, 'update.exe');
await writeFile(
  payload,
  Buffer.from('MZ not a real installer, never run '.repeat(64)),
);
const good = await signed(key, payload, '1.0.1');
const wrongKey = await signed(otherKey, payload, '1.0.1');
const wrongVersion = await signed(key, payload, '1.0.0');
const bytes = await readFile(payload);
const tampered = Buffer.from(bytes);
tampered[tampered.length >> 1] ^= 1;

let serving = { bytes, signature: good, version: '1.0.1' };
let manifestRequests = 0;
const server = createServer((request, response) => {
  if (request.url === '/latest.json') {
    manifestRequests += 1;
    response.setHeader('content-type', 'application/json');
    response.end(
      JSON.stringify({
        version: serving.version,
        notes: 'Fixes from the test server.',
        pub_date: '2026-11-06T10:00:00Z',
        platforms: {
          'windows-x86_64': {
            signature: serving.signature,
            url: `http://127.0.0.1:${server.address().port}/update.exe`,
          },
        },
      }),
    );
  } else if (request.url === '/update.exe') {
    response.end(serving.bytes);
  } else {
    response.statusCode = 404;
    response.end();
  }
});
await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));

const appEnv = {
  ...process.env,
  APPDATA: data,
  OLUZA_SHELL_TEST_DATA_DIR: data,
  // English, so the accessible names the checks use stay the same.
  OLUZA_SHELL_LANG: 'en',
  OLUZA_SHELL_UPDATE_URL: `http://127.0.0.1:${server.address().port}/latest.json`,
  OLUZA_SHELL_UPDATE_PUBKEY: (await readFile(`${key}.pub`, 'utf8')).trim(),
  WEBVIEW2_USER_DATA_FOLDER: path.join(result, 'webview'),
  WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
};

async function waitFor(fn, label, timeout = 30000) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    try {
      const value = await fn();
      if (value) return value;
    } catch {
      /* retry until deadline */
    }
    await new Promise((resolve) => setTimeout(resolve, 150));
  }
  throw new Error(`Timed out: ${label}`);
}

// A debug build loads the page from Vite, so this test brings its own.
execFileSync('cargo build --manifest-path src-tauri/Cargo.toml', {
  cwd: root,
  shell: true,
  stdio: 'ignore',
});
const vite = spawn('npm run dev', {
  cwd: root,
  shell: true,
  windowsHide: true,
  stdio: 'ignore',
});
await waitFor(
  async () => (await fetch('http://127.0.0.1:1420/')).ok,
  'the Vite server',
);

let app, browser;
async function launch() {
  app = spawn(executable, [], {
    cwd: root,
    env: appEnv,
    windowsHide: true,
    stdio: 'ignore',
  });
  await waitFor(
    async () => (await fetch(`http://127.0.0.1:${port}/json/version`)).ok,
    'WebView2 debug endpoint',
  );
  browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
  const page = await waitFor(
    () =>
      browser
        .contexts()
        .flatMap((c) => c.pages())
        .find((p) => !p.url().startsWith('devtools')),
    'OLUZA webview',
  );
  await page.getByRole('tab').first().waitFor({ timeout: 90000 });
  return page;
}
async function quit() {
  await browser?.close().catch(() => {});
  app?.kill();
  await waitFor(
    async () => {
      await fetch(`http://127.0.0.1:${port}/json/version`);
      return false;
    },
    'app exit',
    1000,
  ).catch(() => {});
}
const invoke = (page, command) =>
  page.evaluate((name) => window.__TAURI_INTERNALS__.invoke(name), command);
/** The rejection's message, or null if the command succeeded. */
const refusal = (page, command) =>
  page.evaluate(
    (name) =>
      window.__TAURI_INTERNALS__.invoke(name).then(
        () => null,
        (error) => error.message,
      ),
    command,
  );

const checks = [];
function pass(name) {
  checks.push(name);
  console.log(`ok - ${name}`);
}

try {
  // Nothing in the data folder: the check at start-up is due.
  let page = await launch();
  await page
    .getByText('1.0.1 is available', { exact: false })
    .first()
    .waitFor({ timeout: 40000 });
  assert.equal(manifestRequests, 1);
  pass('the check 15 s after start finds 1.0.1 and says so');
  await page
    .getByText('OLUZA Shell 1.0.1 is available', { exact: true })
    .waitFor();
  await page.getByRole('button', { name: 'Update now' }).waitFor();
  await page.getByRole('button', { name: 'What’s new' }).waitFor();
  await page.getByRole('img', { name: 'An update is available' }).waitFor();
  await page.getByRole('button', { name: 'Later' }).click();
  assert.equal(
    await page.getByRole('button', { name: 'Update now' }).count(),
    0,
  );
  await page.getByRole('img', { name: 'An update is available' }).waitFor();
  pass(
    'the banner and the rail dot appear; Later hides the banner, not the dot',
  );

  await page.getByRole('button', { name: 'About & Updates' }).first().click();
  await page.getByRole('heading', { name: 'Updates' }).waitFor();
  await page.getByText('Version 1.0.1 is available').waitFor();
  await page.getByText('Fixes from the test server.').waitFor();
  pass('About & Updates shows the new version and its notes');

  assert.equal(await refusal(page, 'download_update'), null);
  pass('a correctly signed update downloads and verifies');

  // A session is running, so the confirmation has something to list.
  await page.getByRole('button', { name: 'Install and restart' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByText('will stop').first().waitFor();
  assert.ok((await dialog.getByRole('listitem').count()) >= 1);
  await dialog.getByRole('button', { name: 'Keep working' }).click();
  assert.equal(await page.getByRole('dialog').count(), 0);
  pass(
    'installing with a session running lists what will stop, and can be declined',
  );

  for (const [name, bad] of [
    ['a tampered file', { ...serving, bytes: tampered }],
    ['a file signed by another key', { ...serving, signature: wrongKey }],
    [
      'a signature for another version',
      { ...serving, signature: wrongVersion },
    ],
  ]) {
    serving = bad;
    assert.ok(await invoke(page, 'check_for_updates'));
    const message = await refusal(page, 'download_update');
    assert.match(message ?? 'it was accepted', /signature/, name);
    assert.match(
      await refusal(page, 'install_update'),
      /Download the update first/,
      name,
    );
    pass(`${name} is refused and can't be installed`);
  }

  serving = { bytes, signature: good, version: '0.0.1' };
  assert.equal(await invoke(page, 'check_for_updates'), null);
  pass('an older version is not offered');

  await quit();
  const before = manifestRequests;
  page = await launch();
  await page.getByRole('button', { name: 'About & Updates' }).first().click();
  await page.getByRole('switch', { name: 'Automatic update checks' }).click();
  await waitFor(async () => {
    const file = JSON.parse(
      await readFile(path.join(data, 'settings.json'), 'utf8'),
    );
    return file.settings.automaticUpdates === false;
  }, 'the switch to be saved');
  await quit();
  page = await launch();
  await new Promise((resolve) => setTimeout(resolve, 20000));
  assert.equal(manifestRequests, before);
  pass('the switch turns automatic checks off');

  // The button doesn't depend on the switch.
  await page.getByRole('button', { name: 'About & Updates' }).first().click();
  serving = { bytes, signature: good, version: '1.0.1' };
  await page.getByRole('button', { name: 'Check for updates' }).click();
  await page.getByText('Version 1.0.1 is available').waitFor();
  assert.equal(manifestRequests, before + 1);
  pass('Check for updates works with the switch off');
  await writeFile(
    path.join(result, 'report.json'),
    JSON.stringify({ checks }, null, 2),
  );
  console.log(`${checks.length} checks passed.`);
} finally {
  await quit();
  server.close();
  execFileSync(`taskkill /pid ${vite.pid} /t /f`, {
    shell: true,
    stdio: 'ignore',
  });
}
process.exit(0);
