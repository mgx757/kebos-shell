import { chromium } from '@playwright/test';
import { execFileSync, spawn } from 'node:child_process';
import { mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import assert from 'node:assert/strict';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
// Since 0.2.1 the release app allows one running copy: launching it while
// another copy is open only focuses that window. Refuse to run instead of
// driving the user's own window.
const running = execFileSync(
  'tasklist',
  ['/FI', 'IMAGENAME eq oluza-shell.exe', '/FO', 'CSV', '/NH'],
  { encoding: 'utf8' },
);
if (running.toLowerCase().includes('"oluza-shell.exe"')) {
  console.error(
    'OLUZA Shell is already running (oluza-shell.exe). The release app allows one running copy, so this test would only focus that window. Close every OLUZA Shell window, then run npm run test:release again.',
  );
  process.exit(1);
}
const output = path.join(root, 'test-results', `release-${Date.now()}`);
await mkdir(output, { recursive: true });
// The shipped app reads the real settings and ignores OLUZA_SHELL_LANG, and the
// test looks for English names. So the language is set to "en" in settings.json
// before launch, and the file is put back exactly as it was in `finally`.
// GPU rendering is turned off too: the test reads the terminal text from the DOM.
const settingsFile = path.join(
  process.env.APPDATA ?? '',
  'com.oluza.shell',
  'settings.json',
);
let originalSettings = null; // null: there was no file
try {
  originalSettings = await readFile(settingsFile);
} catch {}
{
  let next;
  if (originalSettings === null) {
    next = {
      schemaVersion: 5,
      settings: {
        fontSize: 13,
        scrollback: 5000,
        defaultShell: 'powershell',
        defaultDirectory: '',
        loadPowershellProfile: false,
        restoreSessions: true,
        showToolWslDistributions: false,
        notifications: true,
        automaticUpdates: true,
        language: 'en',
        gpuRendering: false,
      },
    };
  } else {
    const current = JSON.parse(originalSettings.toString('utf8'));
    assert(
      current.schemaVersion <= 10 && current.settings,
      'settings.json is from a newer version; the test will not change it',
    );
    next = {
      ...current,
      settings: { ...current.settings, language: 'en', gpuRendering: false },
    };
  }
  await mkdir(path.dirname(settingsFile), { recursive: true });
  await writeFile(settingsFile, JSON.stringify(next, null, 2));
}
const app = spawn(
  path.join(root, 'src-tauri', 'target', 'release', 'oluza-shell.exe'),
  [],
  {
    cwd: root,
    windowsHide: true,
    env: {
      ...process.env,
      WEBVIEW2_USER_DATA_FOLDER: path.join(output, 'webview'),
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: '--remote-debugging-port=9338',
    },
  },
);
let browser;
const errors = [];
const deadline = Date.now() + 30000;
try {
  while (Date.now() < deadline) {
    try {
      if ((await fetch('http://127.0.0.1:9338/json/version')).ok) break;
    } catch {}
    assert.equal(
      app.exitCode,
      null,
      'The release app exited at once; another copy of OLUZA Shell is probably running.',
    );
    await new Promise((resolve) => setTimeout(resolve, 200));
  }
  browser = await chromium.connectOverCDP('http://127.0.0.1:9338');
  let page;
  for (let attempt = 0; attempt < 150; attempt++) {
    page = browser
      .contexts()
      .flatMap((context) => context.pages())
      .find(
        (p) =>
          p.url().includes('tauri.localhost') || p.url().startsWith('tauri://'),
      );
    if (page) break;
    await new Promise((resolve) => setTimeout(resolve, 200));
  }
  assert(page, 'Release must serve packaged assets, independent of Vite');
  page.on('pageerror', (error) => errors.push(String(error)));
  await page
    .getByRole('tab', { name: /PowerShell/ })
    .first()
    .waitFor();
  assert.equal(await page.locator('.preview-banner').count(), 0);
  assert.equal(await page.locator('.terminal-page-heading').count(), 0);
  const data = await page.evaluate(() =>
    window.__TAURI_INTERNALS__.invoke('bootstrap'),
  );
  assert.equal(
    data.info.version,
    JSON.parse(await readFile(path.join(root, 'package.json'), 'utf8')).version,
  );
  // The profile may restore a layout focused on another shell: use PowerShell.
  await page
    .locator('[role="tab"]:visible')
    .filter({ hasText: /PowerShell/ })
    .first()
    .click();
  const id = await page.locator('.top-tab.active').getAttribute('data-tab-id');
  // Typing before the shell has drawn its prompt loses keys: wait for it.
  await page.waitForFunction(
    () =>
      /PS [^\n]*>/.test(
        document.querySelector('.terminal-slot:not(.slot-hidden) .xterm-rows')
          ?.textContent ?? '',
      ),
    null,
    { timeout: 30000 },
  );
  await page
    .locator('.terminal-panel.panel-focused .xterm-helper-textarea')
    .first()
    .focus();
  await page.keyboard.type("Write-Output 'OLUZA_RELEASE_OK'");
  await page.keyboard.press('Enter');
  let found = false;
  for (let attempt = 0; attempt < 60; attempt++) {
    // A raw frame: 8-byte sequence number, then the bytes.
    const text = await page.evaluate(async (id) => {
      const frame = await window.__TAURI_INTERNALS__.invoke('get_output', {
        id,
      });
      // The prompt's folder report can land between the CR and LF before it; it
      // draws nothing, so the text is compared as a terminal would show it.
      return new TextDecoder()
        .decode(new Uint8Array(frame, 8))
        .replace(/\x1b\]9;9;[^\x07\x1b]*(\x07|\x1b\\)/g, '');
    }, id);
    if (text.includes('OLUZA_RELEASE_OK\r\n')) {
      found = true;
      break;
    }
    await new Promise((resolve) => setTimeout(resolve, 150));
  }
  if (!found)
    await page.screenshot({
      path: path.join(output, 'release-typing-failed.png'),
    });
  assert(found, 'Packaged terminal must execute keyboard input');
  await page.screenshot({ path: path.join(output, 'release-terminal.png') });
  await page
    .getByRole('button', { name: 'New session menu', exact: true })
    .click();
  const adminChoice = page.getByRole('button', {
    name: /Administrator Windows UAC approval required/,
  });
  assert(await adminChoice.isEnabled());
  await adminChoice.click();
  assert.equal(await adminChoice.getAttribute('aria-pressed'), 'true');
  await page.screenshot({
    path: path.join(output, 'release-administrator-menu.png'),
  });
  await page.keyboard.press('Escape');
  await page.getByRole('button', { name: 'Projects', exact: true }).click();
  await page.getByRole('heading', { name: /^Projects/ }).waitFor();
  await page.screenshot({ path: path.join(output, 'release-projects.png') });
  await page.getByRole('button', { name: 'Close window', exact: true }).click();
  await page
    .getByRole('button', { name: 'Close workspace', exact: true })
    .click();
  for (let attempt = 0; attempt < 100 && app.exitCode === null; attempt++)
    await new Promise((resolve) => setTimeout(resolve, 150));
  assert.notEqual(app.exitCode, null, 'Release must shut down');
  assert.deepEqual(errors, []);
  const report = {
    passed: true,
    date: new Date().toISOString(),
    packagedAssets: true,
    nativeKeyboard: true,
    gracefulShutdown: true,
    artifacts: output,
  };
  await writeFile(
    path.join(output, 'report.json'),
    JSON.stringify(report, null, 2),
  );
  console.log(JSON.stringify(report, null, 2));
} finally {
  await browser?.close().catch(() => {});
  if (app.exitCode === null) app.kill();
  await new Promise((resolve) =>
    app.exitCode !== null ? resolve() : app.once('exit', resolve),
  );
  if (originalSettings === null) await rm(settingsFile, { force: true });
  else await writeFile(settingsFile, originalSettings);
}
