// Native integration smoke test. Connects Playwright to our own WebView2 process.
// No mock IPC, simulated terminals, or user project data are used.
import { chromium } from '@playwright/test';
import { spawn } from 'node:child_process';
import { access, mkdir, readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const result = path.join(root, 'test-results', `native-${Date.now()}`);
const executable = path.join(
  root,
  'src-tauri',
  'target',
  'debug',
  'oluza-shell.exe',
);
const port = 9337;
await mkdir(result, { recursive: true });
await mkdir(path.join(result, 'appdata'), { recursive: true });
const fixture = path.join(result, 'sample project');
await mkdir(fixture, { recursive: true });
await writeFile(
  path.join(fixture, 'keep.txt'),
  'Project removal must preserve this file.',
);
await writeFile(
  path.join(fixture, 'server.cjs'),
  `const fs = require('fs'); fs.writeFileSync('server.pid', String(process.pid)); console.log('OLUZA_PROJECT_STARTED'); console.error('OLUZA_STDERR_OK'); setInterval(() => console.log('heartbeat'), 1000);`,
);
let app, browser;
const failures = [],
  checks = [];
const appEnv = {
  ...process.env,
  APPDATA: path.join(result, 'appdata'),
  OLUZA_SHELL_TEST_DATA_DIR: path.join(result, 'appdata'),
  WEBVIEW2_USER_DATA_FOLDER: path.join(result, 'webview'),
  WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
};

async function waitFor(fn, label, timeout = 15000) {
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
async function launch() {
  app = spawn(executable, [], {
    cwd: root,
    env: appEnv,
    windowsHide: true,
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  app.stdout.on('data', (data) => process.stdout.write(data));
  app.stderr.on('data', (data) => process.stderr.write(data));
  await waitFor(
    async () => (await fetch(`http://127.0.0.1:${port}/json/version`)).ok,
    'WebView2 debug endpoint',
    30000,
  );
  browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
  const page = await waitFor(
    () =>
      browser
        .contexts()
        .flatMap((c) => c.pages())
        .find(
          (p) =>
            p.url().includes('1420') || p.url().includes('tauri.localhost'),
        ),
    'OLUZA webview',
  );
  page.on('pageerror', (error) => failures.push(String(error)));
  await page
    .getByRole('tab', { name: /PowerShell/ })
    .first()
    .waitFor();
  await page.waitForSelector('.xterm-screen');
  return page;
}
async function ipc(page, command, args = {}) {
  return page.evaluate(
    async ({ command, args }) => {
      const { invoke } = await import('/node_modules/@tauri-apps/api/core.js');
      return invoke(command, args);
    },
    { command, args },
  );
}
// get_output returns a raw frame (8-byte sequence number, then the bytes),
// which is decoded in the page because an ArrayBuffer cannot leave it.
async function getText(page, id) {
  return page.evaluate(async (id) => {
    const { invoke } = await import('/node_modules/@tauri-apps/api/core.js');
    const frame = await invoke('get_output', { id });
    return new TextDecoder().decode(new Uint8Array(frame, 8));
  }, id);
}
async function closeGracefully(page) {
  await page.getByRole('button', { name: 'Close window', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: 'Close your workspace?' });
  if (await dialog.isVisible())
    await dialog
      .getByRole('button', { name: 'Close workspace', exact: true })
      .click();
  await waitFor(() => app.exitCode !== null, 'app exit', 15000);
  await browser.close().catch(() => {});
  browser = null;
}
try {
  let page = await launch();
  let data = await ipc(page, 'bootstrap');
  const first = data.sessions.find((s) => !s.projectId);
  assert(first && first.status === 'running');
  await ipc(page, 'write_terminal', {
    id: first.id,
    data: "Write-Output 'OLUZA_UI_TERMINAL_OK'\r",
  });
  await waitFor(
    async () =>
      (await getText(page, first.id)).includes('OLUZA_UI_TERMINAL_OK\r\n'),
    'PowerShell rendered command result',
  );
  await page
    .locator('.terminal-slot:not(.slot-hidden) .xterm-helper-textarea')
    .focus();
  await page.keyboard.type("Write-Output 'OLUZA_KEYBOARD_OK'");
  await page.keyboard.press('Enter');
  await waitFor(
    async () =>
      (await getText(page, first.id)).includes('OLUZA_KEYBOARD_OK\r\n'),
    'xterm keyboard input result',
  );
  checks.push(
    'Native PowerShell input/output through Tauri IPC and xterm keyboard',
  );
  // A 5 MiB burst streams through the output channel and its last line shows
  // in the visible terminal.
  await ipc(page, 'write_terminal', {
    id: first.id,
    data: "$line = 'y' * 1022; $block = ($line + \"`r`n\") * 64; $out = [Console]::Out; for ($i = 0; $i -lt 80; $i++) { $out.Write($block) }; $out.WriteLine('OLUZA_BURST_' + 'END')\r",
  });
  await waitFor(
    () =>
      page.evaluate(() =>
        document
          .querySelector('.terminal-slot:not(.slot-hidden) .xterm-rows')
          ?.textContent?.includes('OLUZA_BURST_END'),
      ),
    '5 MiB burst rendered to its last line',
    60000,
  );
  checks.push('5 MiB burst shows its last line in the visible terminal');
  await page
    .getByRole('button', { name: 'New session menu', exact: true })
    .click();
  await page
    .getByRole('button', { name: /Command Prompt Windows command processor/ })
    .click();
  await page.getByRole('button', { name: 'Split 4', exact: true }).click();
  await page
    .getByRole('button', { name: 'Create session', exact: true })
    .click();
  await page.getByRole('tab', { name: /Command Prompt/ }).waitFor();
  assert.equal(await page.locator('.terminal-stage .empty-pane').count(), 2);
  await page
    .getByRole('button', { name: 'New PowerShell session', exact: true })
    .first()
    .click();
  await waitFor(
    async () =>
      (await page.locator('.terminal-stage .empty-pane').count()) === 1,
    'third pane',
  );
  await page
    .getByRole('button', { name: 'Open Command Prompt', exact: true })
    .click();
  await waitFor(
    async () =>
      (await page.locator('.terminal-slot:not(.slot-hidden)').count()) === 4,
    'four independent panes',
  );
  data = await ipc(page, 'bootstrap');
  assert.equal(data.sessions.filter((s) => !s.projectId).length, 4);
  const cmd = data.sessions.find((s) => s.shell === 'cmd');
  await ipc(page, 'write_terminal', {
    id: cmd.id,
    data: 'echo OLUZA_CMD_OK\r',
  });
  await waitFor(
    async () => (await getText(page, cmd.id)).includes('OLUZA_CMD_OK\r\n'),
    'CMD result',
  );
  await page.screenshot({
    path: path.join(result, 'terminal-four-panels.png'),
  });
  checks.push(
    'Create PowerShell/CMD sessions, split four, assign independent PTYs',
  );
  await page
    .locator('.terminal-slot:not(.slot-hidden) .xterm-helper-textarea')
    .last()
    .focus();
  await page.keyboard.press('Control+Shift+T');
  await waitFor(
    async () =>
      (await ipc(page, 'bootstrap')).sessions.filter((s) => !s.projectId)
        .length === 5,
    'new-session shortcut',
  );
  await page.keyboard.press('Control+Shift+W');
  await waitFor(
    async () =>
      (await ipc(page, 'bootstrap')).sessions.filter((s) => !s.projectId)
        .length === 4,
    'close-session shortcut',
  );
  assert.equal(await page.getByRole('tab').count(), 4);
  checks.push('Keyboard new/close shortcuts and individual process cleanup');
  await page.getByRole('button', { name: 'Sessions', exact: true }).click();
  assert.equal(await page.locator('.session-table tbody tr').count(), 4);
  await page.getByRole('button', { name: 'Open', exact: true }).first().click();
  await page.locator('.workspace-commandbar').waitFor();
  assert.equal(await page.locator('.terminal-page-heading').count(), 0);
  await page
    .getByRole('button', { name: 'New session menu', exact: true })
    .click();
  await page.getByRole('button', { name: 'Split 2', exact: true }).click();
  await page.keyboard.press('Escape');
  assert.equal(
    await page.locator('.terminal-slot:not(.slot-hidden)').count(),
    2,
  );
  await page
    .getByRole('button', { name: 'New session menu', exact: true })
    .click();
  await page.getByRole('button', { name: 'Single panel', exact: true }).click();
  await page.keyboard.press('Escape');
  assert.equal(
    await page.locator('.terminal-slot:not(.slot-hidden)').count(),
    1,
  );
  checks.push('Session directory, open session, and layouts 1/2/4');
  await page.getByRole('button', { name: 'Projects', exact: true }).click();
  await page.getByRole('button', { name: 'Add project', exact: true }).click();
  await page.getByLabel('Project name', { exact: true }).fill('Smoke project');
  await page.getByLabel('Project directory', { exact: true }).fill(fixture);
  await page
    .getByLabel('Launch command', { exact: true })
    .fill('node server.cjs');
  await page
    .getByRole('dialog')
    .getByRole('button', { name: 'Add project', exact: true })
    .click();
  await page
    .getByRole('heading', { name: 'Smoke project', exact: true })
    .waitFor();
  data = await ipc(page, 'bootstrap');
  const project = data.projects.find((p) => p.name === 'Smoke project');
  assert(project);
  assert(data.info.storagePath.startsWith(path.join(result, 'appdata')));
  assert(
    (await readFile(data.info.storagePath, 'utf8')).includes('Smoke project'),
  );
  await page.getByRole('button', { name: 'Start', exact: true }).click();
  await waitFor(
    async () =>
      (await ipc(page, 'bootstrap')).sessions.some(
        (s) => s.projectId === project.id && s.status === 'running',
      ),
    'project start',
  );
  await page.getByRole('button', { name: 'Logs', exact: true }).click();
  const logs = page.getByRole('dialog', { name: 'Smoke project · Logs' });
  await logs.waitFor();
  data = await ipc(page, 'bootstrap');
  let run = data.sessions.find((s) => s.projectId === project.id);
  await waitFor(
    async () => (await getText(page, run.id)).includes('OLUZA_STDERR_OK'),
    'project stdout/stderr logs',
  );
  const childPid = Number(
    await readFile(path.join(fixture, 'server.pid'), 'utf8'),
  );
  await page.screenshot({ path: path.join(result, 'project-logs.png') });
  await logs.getByRole('button', { name: 'Close dialog' }).click();
  await waitFor(async () => {
    const { resources } = await ipc(page, 'bootstrap');
    return (
      resources.totalMemory > 0 &&
      resources.projects.some((p) => p.projectId === project.id)
    );
  }, 'system and project resource sample');
  data = await ipc(page, 'bootstrap');
  assert(
    data.resources.processCount > 0 &&
      data.resources.projects.some((p) => p.projectId === project.id),
  );
  assert.equal(run.containment, 'job', 'project run is not Job-contained');
  // The card counts every process in the project's Job Object (shell + node).
  const projectCard = page.locator('article.project-card', {
    hasText: 'Smoke project',
  });
  const processesFact = projectCard.locator('dl.project-facts > div', {
    has: page.locator('dt', { hasText: /^Processes$/ }),
  });
  await waitFor(async () => {
    const shown = Number(await processesFact.locator('dd').innerText());
    return shown >= 2;
  }, 'Processes count on the project card');
  const measured = (await ipc(page, 'bootstrap')).resources.projects.find(
    (p) => p.projectId === project.id,
  );
  assert(measured.processCount >= 2, `processCount ${measured.processCount}`);
  checks.push(
    `Project card shows Processes (${measured.processCount}) for the whole job tree`,
  );
  await page.screenshot({ path: path.join(result, 'projects-running.png') });
  await page
    .getByRole('button', { name: 'Restart Smoke project', exact: true })
    .click();
  await waitFor(async () => {
    const s = (await ipc(page, 'bootstrap')).sessions.find(
      (s) => s.projectId === project.id,
    );
    if (s?.id !== run.id && s?.status === 'running') {
      run = s;
      return true;
    }
    return false;
  }, 'project restart');
  await waitFor(
    async () => (await getText(page, run.id)).includes('OLUZA_PROJECT_STARTED'),
    'restarted project logs',
  );
  try {
    process.kill(childPid, 0);
    throw new Error('Previous project child survived restart');
  } catch (e) {
    if (e.message === 'Previous project child survived restart') throw e;
  }
  // The first run was closed by the restart; it is now a saved past run.
  const logFolder = path.join(result, 'appdata', 'logs', project.id);
  await waitFor(async () => {
    const runs = await ipc(page, 'list_project_logs', {
      projectId: project.id,
    });
    return runs.some((r) => r.endedAt !== null);
  }, 'saved metadata of the first run');
  await page.getByRole('button', { name: 'Logs', exact: true }).click();
  const pastLogs = page.getByRole('dialog', { name: 'Smoke project · Logs' });
  await pastLogs.waitFor();
  const picker = pastLogs.getByLabel('Run', { exact: true });
  await waitFor(
    async () => (await picker.locator('option').count()) >= 2,
    'past run in the run picker',
  );
  const options = await picker.locator('option').allInnerTexts();
  assert.equal(options[0], 'Current run');
  assert(/exit \d+|Interrupted/.test(options[1]), options[1]);
  await picker.selectOption({ index: 1 });
  await waitFor(
    async () =>
      (await pastLogs.locator('.xterm-rows').innerText()).includes(
        'OLUZA_PROJECT_STARTED',
      ),
    'past run output replayed in the read-only terminal',
  );
  assert(
    (await pastLogs.locator('.log-exit').innerText()).includes('Saved log'),
  );
  await page.screenshot({ path: path.join(result, 'project-logs-past.png') });
  await pastLogs.getByRole('button', { name: 'Close dialog' }).click();
  checks.push(
    'Logs dialog: past run picked after a restart and its saved output replayed',
  );
  await page.getByRole('button', { name: 'Stop', exact: true }).click();
  await waitFor(
    async () =>
      (await ipc(page, 'bootstrap')).sessions.find((s) => s.id === run.id)
        ?.status === 'exited',
    'project stop',
  );
  const stoppedChild = Number(
    await readFile(path.join(fixture, 'server.pid'), 'utf8'),
  );
  try {
    process.kill(stoppedChild, 0);
    throw new Error('Project child survived stop');
  } catch (e) {
    if (e.message === 'Project child survived stop') throw e;
  }
  checks.push(
    'Project add/save/start/restart/stop, real stdout+stderr, descendant cleanup, CPU/RAM metrics',
  );
  // Restart on failure, through the real dialog: exit 3 is restarted three times, then given up.
  await page.getByRole('button', { name: 'Add project', exact: true }).click();
  await page
    .getByLabel('Project name', { exact: true })
    .fill('Failing project');
  await page.getByLabel('Project directory', { exact: true }).fill(fixture);
  await page.getByLabel('Launch command', { exact: true }).fill('exit 3');
  await page.getByRole('button', { name: 'If it fails', exact: true }).click();
  await page
    .getByRole('dialog')
    .getByRole('button', { name: 'Add project', exact: true })
    .click();
  await page
    .getByRole('heading', { name: 'Failing project', exact: true })
    .waitFor();
  data = await ipc(page, 'bootstrap');
  assert.equal(
    data.projects.find((p) => p.name === 'Failing project').restart,
    'on-failure',
  );
  const failing = page.locator('article.project-card', {
    hasText: 'Failing project',
  });
  await failing.getByRole('button', { name: 'Start', exact: true }).click();
  await failing.getByText(/Restarting in \d+s/).waitFor({ timeout: 30000 });
  await page.screenshot({ path: path.join(result, 'restart-waiting.png') });
  await failing
    .getByText(/Stopped after 3 failed restarts/)
    .waitFor({ timeout: 60000 });
  assert(
    (await failing.locator('.restart-gave-up').innerText()).includes(
      'last exit code 3',
    ),
  );
  await page.screenshot({ path: path.join(result, 'restart-gave-up.png') });
  await failing
    .getByRole('button', { name: 'Remove Failing project', exact: true })
    .click();
  await page
    .getByRole('dialog')
    .getByRole('button', { name: 'Remove project', exact: true })
    .click();
  await page
    .getByRole('heading', { name: 'Failing project', exact: true })
    .waitFor({ state: 'detached' });
  checks.push(
    'Restart "If it fails": waiting countdown shown, gave up after 3 failed restarts with the last exit code',
  );
  const rejected = await page.evaluate(async () => {
    const { invoke } = await import('/node_modules/@tauri-apps/api/core.js');
    try {
      await invoke('create_session', {
        shell: 'powershell',
        permission: 'restricted',
        directory: null,
      });
      return false;
    } catch (e) {
      // Since 0.2.1 commands reject with { code, message }.
      return (
        e.code === 'permission_unavailable' &&
        String(e.message).includes('unavailable')
      );
    }
  });
  assert(rejected);
  await page
    .getByRole('button', { name: 'Settings & Security', exact: true })
    .click();
  await page
    .getByRole('heading', { name: 'Sandbox & process isolation', exact: true })
    .waitFor();
  await page.screenshot({ path: path.join(result, 'settings.png') });
  checks.push(
    'Restricted permission rejected; Administrator UAC availability and security status rendered',
  );
  await closeGracefully(page);
  page = await launch();
  await page.getByRole('button', { name: 'Projects', exact: true }).click();
  await page
    .getByRole('heading', { name: 'Smoke project', exact: true })
    .waitFor();
  data = await ipc(page, 'bootstrap');
  assert(data.projects.some((p) => p.id === project.id));
  assert.equal(data.sessions.filter((s) => !s.projectId).length, 1);
  assert(!data.sessions.some((s) => s.projectId));
  await page
    .getByRole('button', { name: 'Edit Smoke project', exact: true })
    .click();
  await page
    .getByLabel('Project name', { exact: true })
    .fill('Edited smoke project');
  await page.getByRole('button', { name: 'Save changes', exact: true }).click();
  await page
    .getByRole('heading', { name: 'Edited smoke project', exact: true })
    .waitFor();
  await page
    .getByRole('button', { name: 'Remove Edited smoke project', exact: true })
    .click();
  await page
    .getByRole('dialog')
    .getByRole('button', { name: 'Remove project', exact: true })
    .click();
  await page
    .getByRole('heading', { name: 'A home for every project.' })
    .waitFor();
  assert.equal(
    await readFile(path.join(fixture, 'keep.txt'), 'utf8'),
    'Project removal must preserve this file.',
  );
  await access(logFolder).then(
    () => assert.fail('Removing the project left its log folder behind'),
    () => {},
  );
  checks.push(
    'Graceful app cleanup, restart persistence, edit, remove without deleting files',
  );
  assert.deepEqual(
    failures,
    [],
    `Uncaught frontend errors: ${failures.join('\n')}`,
  );
  await closeGracefully(page);
  const report = {
    passed: true,
    date: new Date().toISOString(),
    checks,
    artifacts: result,
  };
  await writeFile(
    path.join(result, 'report.json'),
    JSON.stringify(report, null, 2),
  );
  console.log(JSON.stringify(report, null, 2));
} catch (error) {
  const page = browser
    ?.contexts()
    .flatMap((c) => c.pages())
    .find((p) => !p.isClosed());
  await page
    ?.screenshot({ path: path.join(result, 'failure.png') })
    .catch(() => {});
  console.error(error);
  await writeFile(
    path.join(result, 'report.json'),
    JSON.stringify(
      { passed: false, checks, error: String(error), failures },
      null,
      2,
    ),
  );
  process.exitCode = 1;
} finally {
  await browser?.close().catch(() => {});
  if (app?.exitCode === null) app.kill();
}
