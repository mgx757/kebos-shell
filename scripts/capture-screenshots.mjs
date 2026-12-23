// Captures documentation screenshots from the real native app (debug build + Vite).
// Usage: node scripts/capture-screenshots.mjs [outDir] [suffix]
import { chromium } from '@playwright/test';
import { spawn } from 'node:child_process';
import { mkdir, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const out = path.resolve(
  process.argv[2] ?? path.join(root, 'test-results', `shots-${Date.now()}`),
);
const suffix = process.argv[3] ?? '';
const data = path.join(out, 'appdata');
await mkdir(data, { recursive: true });
const port = 9338;
const app = spawn(
  path.join(root, 'src-tauri', 'target', 'debug', 'oluza-shell.exe'),
  [],
  {
    cwd: root,
    windowsHide: true,
    stdio: 'ignore',
    env: {
      ...process.env,
      APPDATA: data,
      OLUZA_SHELL_TEST_DATA_DIR: data,
      // English, so the accessible names the checks use stay the same.
      OLUZA_SHELL_LANG: 'en',
      WEBVIEW2_USER_DATA_FOLDER: path.join(out, 'webview'),
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
    },
  },
);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let browser;
try {
  for (let i = 0; i < 200; i++) {
    try {
      if ((await fetch(`http://127.0.0.1:${port}/json/version`)).ok) break;
    } catch {}
    await sleep(150);
  }
  browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
  let page;
  for (let i = 0; i < 100 && !page; i++) {
    page = browser
      .contexts()
      .flatMap((c) => c.pages())
      .find(
        (p) => p.url().includes('1420') || p.url().includes('tauri.localhost'),
      );
    await sleep(150);
  }
  await page
    .getByRole('tab', { name: /PowerShell/ })
    .first()
    .waitFor();
  await page.waitForSelector('.xterm-screen');
  const shot = async (name) => {
    await sleep(500);
    await page.screenshot({ path: path.join(out, `${name}${suffix}.png`) });
  };
  const menu = () =>
    page.getByRole('button', { name: 'New session menu', exact: true });

  await page
    .locator('.terminal-slot:not(.slot-hidden) .xterm-helper-textarea')
    .focus();
  await page.keyboard.type('Write-Output "Hello from OLUZA Shell"; Get-Date');
  await page.keyboard.press('Enter');
  await shot('terminal');

  await menu().click();
  await shot('new-session-menu');
  await page
    .getByRole('button', { name: /Command Prompt Windows command processor/ })
    .click();
  await page.getByRole('button', { name: 'Split 2', exact: true }).click();
  await page
    .getByRole('button', { name: 'Create session', exact: true })
    .click();
  await page.getByRole('tab', { name: /Command Prompt/ }).waitFor();
  await sleep(800);
  await shot('split-layout');
  await page.setViewportSize({ width: 860, height: 600 });
  await shot('min-size-split');

  await page.getByRole('button', { name: 'Sessions', exact: true }).click();
  await shot('min-size-sessions');
  await page.setViewportSize({ width: 1340, height: 850 });
  await shot('sessions');

  await page.getByRole('button', { name: 'Projects', exact: true }).click();
  await shot('projects-empty');
  await page.setViewportSize({ width: 860, height: 600 });
  await shot('min-size-projects');
  await page.setViewportSize({ width: 1340, height: 850 });
  await page.keyboard.press('Control+Shift+P');
  await page.getByRole('combobox', { name: 'Search commands' }).waitFor();
  await shot('palette');
  await page.keyboard.press('Escape');

  await page
    .getByRole('button', { name: 'Add project', exact: true })
    .first()
    .click();
  await page.getByLabel('Project name').fill('Environment demo');
  await page.getByLabel('Launch command').fill('npm run dev');
  for (const [name, value, secret] of [
    ['NODE_ENV', 'development', false],
    ['API_TOKEN', 'not-a-real-secret', true],
  ]) {
    await page.getByRole('button', { name: 'Add variable' }).click();
    await page.getByLabel('Variable name').last().fill(name);
    if (secret)
      await page.getByRole('switch', { name: `Secret ${name}` }).click();
    await page.getByLabel(`Value of ${name}`).fill(value);
  }
  await page
    .getByRole('group', { name: 'Environment' })
    .scrollIntoViewIfNeeded();
  await shot('project-environment');
  await page.getByRole('group', { name: 'Alerts' }).scrollIntoViewIfNeeded();
  await shot('project-alerts');
  await page.keyboard.press('Escape');

  // A running project that listens: ports, the Ready badge and the sparkline.
  await writeFile(
    path.join(out, 'listen.cjs'),
    "require('net').createServer().listen(0, '127.0.0.1'); setInterval(() => { for (let i = 0; i < 2e6; i++) Math.sqrt(i); }, 200);",
  );
  await page.evaluate(async (directory) => {
    const { invoke } = await import('/node_modules/@tauri-apps/api/core.js');
    await invoke('save_project', {
      project: {
        id: crypto.randomUUID(),
        name: 'Dev server',
        directory,
        command: 'node listen.cjs',
        shell: 'powershell',
        restart: 'never',
        env: [],
        loadProfile: false,
      },
    });
  }, out);
  await page.reload();
  await page.getByRole('button', { name: 'Projects', exact: true }).click();
  const card = page.locator('.project-card').filter({ hasText: 'Dev server' });
  await card.getByRole('button', { name: 'Start', exact: true }).click();
  await card.getByText('Ready', { exact: true }).waitFor({ timeout: 20000 });
  await sleep(12000);
  await shot('project-running');

  await page
    .getByRole('button', { name: 'Settings & Security', exact: true })
    .click();
  await shot('settings');
  await page.setViewportSize({ width: 860, height: 600 });
  await shot('min-size-settings');
  await page.setViewportSize({ width: 1340, height: 850 });
  console.log('done', out);
} finally {
  await browser?.close().catch(() => {});
  app.kill();
  spawn('taskkill', ['/PID', String(app.pid), '/T', '/F'], { stdio: 'ignore' });
}
