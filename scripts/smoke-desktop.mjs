// Native integration smoke test. Connects Playwright to our own WebView2 process.
// No mock IPC, simulated terminals, or user project data are used.
import { chromium } from '@playwright/test';
import { spawn, spawnSync } from 'node:child_process';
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
// A stand-in for ssh.exe (debug builds read OLUZA_SHELL_SSH_PATH): it fails
// like an unreachable server, which shows the Disconnected bar.
const fakeSsh = path.join(result, 'fake-ssh.cmd');
await writeFile(
  fakeSsh,
  '@echo off\r\necho ssh: connect to host build.example.com port 22: Connection refused\r\nexit /b 255\r\n',
);
let app, browser;
const failures = [],
  checks = [];
const appEnv = {
  ...process.env,
  APPDATA: path.join(result, 'appdata'),
  OLUZA_SHELL_TEST_DATA_DIR: path.join(result, 'appdata'),
  // English, so the accessible names the checks use stay the same.
  OLUZA_SHELL_LANG: 'en',
  OLUZA_SHELL_SSH_PATH: fakeSsh,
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
  // Restored tabs have any name, and a hidden one can be first in the document.
  await page.locator('[role="tab"]:visible').first().waitFor();
  await page.waitForSelector('.terminal-slot:not(.slot-hidden) .xterm-screen');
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
    // The prompt's folder report can land between the CR and LF before it; it
    // draws nothing, so the text is compared as a terminal would show it.
    return new TextDecoder()
      .decode(new Uint8Array(frame, 8))
      .replace(/\x1b\]9;9;[^\x07\x1b]*(\x07|\x1b\\)/g, '');
  }, id);
}
async function closeGracefully(page) {
  const ar = appEnv.OLUZA_SHELL_LANG === 'ar';
  await page
    .getByRole('button', {
      name: ar ? 'إغلاق النافذة' : 'Close window',
      exact: true,
    })
    .click();
  const dialog = page.getByRole('dialog', {
    name: ar ? 'إغلاق مساحة العمل؟' : 'Close your workspace?',
  });
  if (await dialog.isVisible())
    await dialog
      .getByRole('button', {
        name: ar ? 'إغلاق مساحة العمل' : 'Close workspace',
        exact: true,
      })
      .click();
  await waitFor(() => app.exitCode !== null, 'app exit', 15000);
  await browser.close().catch(() => {});
  browser = null;
}
// After a restart the saved output sits above the new prompt: search all
// sessions finds it, and scrolling up shows it with its divider.
async function restoredOutputCheck(page, tag, marker, divider) {
  await page.waitForSelector('.terminal-slot:not(.slot-hidden) .xterm-screen');
  await page
    .locator('.terminal-slot:not(.slot-hidden) .xterm-helper-textarea')
    .first()
    .focus();
  await page.keyboard.press('Control+Shift+F');
  const box = page.locator('.search-all input').first();
  await box.fill(divider);
  await waitFor(
    async () => /\d/.test(await page.locator('.search-all').innerText()),
    `${tag}: search all finds the restored-output divider`,
  );
  await box.fill(marker);
  await waitFor(
    async () => /\d/.test(await page.locator('.search-all').innerText()),
    `${tag}: search all finds the restored marker`,
  );
  await page.keyboard.press('Escape');
  const rows = page
    .locator('.terminal-slot:not(.slot-hidden) .xterm-rows')
    .first();
  await waitFor(async () => {
    await page
      .locator('.terminal-slot:not(.slot-hidden) .xterm-screen')
      .first()
      .hover();
    await page.mouse.wheel(0, -400);
    return (await rows.innerText()).includes(divider);
  }, `${tag}: scrolling up shows the restored output and its divider`);
  checks.push(
    `${tag}: restored output is searchable and sits above the new prompt`,
  );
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
  // The tab's one dot: orange while Start-Sleep runs, then green.
  const tabDot = (dot) =>
    page.locator(`[data-tab-id="${first.id}"] .tab-status[data-dot="${dot}"]`);
  await ipc(page, 'write_terminal', { id: first.id, data: 'Start-Sleep 2\r' });
  await waitFor(
    async () => (await tabDot('working').count()) === 1,
    'orange working dot on the tab',
  );
  await waitFor(
    async () =>
      (await tabDot('idle')
        .getAttribute('aria-label')
        .catch(() => '')) === 'Idle',
    'green idle dot on the tab',
  );
  checks.push('The tab dot is orange while a command runs, then green');
  // An agent's command: the real `--mcp` bridge asks, the dialog shows it
  // word for word, Enter on Allow does nothing, a click approves, and the
  // command's output appears in the tab.
  {
    const settings = await ipc(page, 'get_settings');
    await ipc(page, 'save_settings', {
      settings: { ...settings, mcpEnabled: true, mcpActions: true },
    });
    const bridge = spawn(executable, ['--mcp'], {
      env: appEnv,
      windowsHide: true,
      stdio: ['pipe', 'pipe', 'ignore'],
    });
    let buffered = '';
    const replies = new Map();
    bridge.stdout.on('data', (chunk) => {
      buffered += chunk;
      let end;
      while ((end = buffered.indexOf('\n')) >= 0) {
        const reply = JSON.parse(buffered.slice(0, end));
        buffered = buffered.slice(end + 1);
        replies.set(reply.id, reply);
      }
    });
    let next = 1;
    const ask = async (method, params, timeout = 15000) => {
      const id = next++;
      bridge.stdin.write(
        `${JSON.stringify({ jsonrpc: '2.0', id, method, params })}\n`,
      );
      return waitFor(() => replies.get(id), `MCP ${method}`, timeout);
    };
    await ask('initialize', { protocolVersion: '2025-06-18' });
    const sessions = await waitFor(async () => {
      const reply = await ask('tools/call', {
        name: 'list_sessions',
        arguments: {},
      });
      return reply.result.isError
        ? null
        : JSON.parse(reply.result.content[0].text);
    }, 'MCP list_sessions');
    assert(sessions.some((s) => s.id === first.id && s.state === 'idle'));
    const running = ask(
      'tools/call',
      {
        name: 'run_command',
        arguments: { session_id: first.id, command: 'echo mcp-ok' },
      },
      60000,
    );
    const dialog = page.getByRole('dialog', {
      name: 'An AI agent asks for approval',
    });
    await dialog.waitFor();
    assert.equal(
      await dialog.getByLabel('Exactly what will run').textContent(),
      'echo mcp-ok',
    );
    const allow = dialog.getByRole('button', {
      name: 'Allow once',
      exact: true,
    });
    await allow.focus();
    await page.keyboard.press('Enter');
    await new Promise((resolve) => setTimeout(resolve, 1000));
    assert(await dialog.isVisible(), 'Enter must not approve');
    await allow.click();
    const reply = await running;
    assert.equal(reply.result.isError, false, JSON.stringify(reply));
    await waitFor(
      // The output line, not the echoed command line.
      async () => /\nmcp-ok\r\n/.test(await getText(page, first.id)),
      'the approved command ran',
    );
    bridge.stdin.end();
    await ipc(page, 'save_settings', { settings });
    checks.push('An approved agent command runs; Enter does not approve');
  }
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
  await page.locator('.terminal-stage').waitFor();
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

  // Tab groups: in four panels, eight sessions make two groups.
  await page
    .getByRole('button', { name: 'New session menu', exact: true })
    .click();
  await page.getByRole('button', { name: 'Split 4', exact: true }).click();
  await page.keyboard.press('Escape');
  for (let open = 4; open < 8; open++) {
    await page
      .locator('.terminal-slot:not(.slot-hidden) .xterm-helper-textarea')
      .first()
      .focus();
    await page.keyboard.press('Control+Shift+T');
    await waitFor(
      async () =>
        (await ipc(page, 'bootstrap')).sessions.filter((s) => !s.projectId)
          .length ===
        open + 1,
      `session ${open + 1} for the groups`,
    );
  }
  const groupChips = page.locator('[data-group-chip]');
  assert.equal(await groupChips.count(), 2);
  // Only the shown group is expanded: group 2 is a bare chip with its count.
  await page
    .getByRole('button', { name: 'Show tab group 1', exact: true })
    .click();
  await waitFor(
    async () => (await page.locator('.tab-group.shown .top-tab').count()) === 4,
    'group 1 expanded',
  );
  assert.equal(
    await page.locator('.tab-group:not(.shown) .top-tab').count(),
    0,
    'a collapsed group shows no tabs',
  );
  assert.equal(
    await page
      .getByRole('button', { name: 'Show tab group 2', exact: true })
      .getAttribute('title'),
    'Group 2 · 4 sessions',
  );
  await page
    .getByRole('button', { name: 'Show tab group 2', exact: true })
    .click();
  await waitFor(
    async () =>
      (await page.locator('.tab-group.shown .top-tab').count()) === 4 &&
      (await page.locator('.tab-group:not(.shown) .top-tab').count()) === 0,
    'clicking chip 2 expands group 2 and collapses group 1',
  );
  // Collapsed groups render no tabs, so the order comes from the back end.
  const tabIds = async () =>
    (await ipc(page, 'bootstrap')).sessions
      .filter((s) => !s.projectId)
      .map((s) => s.id);
  const shownPanels = () =>
    page
      .locator('.terminal-slot:not(.slot-hidden) .terminal-panel')
      .evaluateAll((panels) =>
        panels
          .map((s) => [s.getAttribute('aria-label'), s.dataset.sessionId])
          .sort(([a], [b]) => a.localeCompare(b))
          .map(([, value]) => value),
      );
  await page
    .getByRole('button', { name: 'Show tab group 1', exact: true })
    .click();
  await waitFor(
    async () =>
      JSON.stringify((await shownPanels()).sort()) ===
      JSON.stringify((await tabIds()).slice(0, 4).sort()),
    'group 1 shows sessions 1-4',
  );
  await page
    .getByRole('button', { name: 'Show tab group 2', exact: true })
    .click();
  await waitFor(
    async () =>
      JSON.stringify((await shownPanels()).sort()) ===
      JSON.stringify((await tabIds()).slice(4, 8).sort()),
    'group 2 shows sessions 5-8',
  );
  await page.screenshot({ path: path.join(result, 'tab-groups.png') });
  for (let open = 8; open > 4; open--) {
    await page
      .getByRole('tab')
      .last()
      .getByRole('button', { name: /^Close .* tab$/ })
      .click();
    await waitFor(
      async () => (await tabIds()).length === open - 1,
      'an extra group tab closes',
    );
  }
  await page
    .getByRole('button', { name: 'New session menu', exact: true })
    .click();
  await page.getByRole('button', { name: 'Single panel', exact: true }).click();
  await page.keyboard.press('Escape');
  checks.push('Four panels with eight sessions make two tab groups');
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
  // v1.2: detection chips, stack start/stop order, and a divider drag.
  const detectDir = path.join(result, 'detect project');
  await mkdir(detectDir, { recursive: true });
  await writeFile(
    path.join(detectDir, 'package.json'),
    JSON.stringify({ name: 'detect-me', scripts: { dev: 'node -v' } }),
  );
  await page.getByRole('button', { name: 'Add project', exact: true }).click();
  await page.getByLabel('Project directory', { exact: true }).fill(detectDir);
  const chips = page.getByRole('group', { name: 'Suggested commands' });
  await chips.waitFor();
  await chips.getByRole('button').first().click();
  assert.match(
    await page.getByLabel('Launch command', { exact: true }).inputValue(),
    /dev/,
  );
  assert(
    (await page.getByLabel('Project name', { exact: true }).inputValue())
      .length,
  );
  await page.screenshot({ path: path.join(result, 'detection-chips.png') });
  await page
    .getByRole('dialog')
    .getByRole('button', { name: 'Cancel' })
    .click();
  checks.push(
    'Choosing a folder shows detected command chips that fill the form',
  );

  await page.getByRole('button', { name: 'Add project', exact: true }).click();
  await page.getByLabel('Project name', { exact: true }).fill('Second project');
  await page.getByLabel('Project directory', { exact: true }).fill(fixture);
  await page
    .getByLabel('Launch command', { exact: true })
    .fill('node -e "setTimeout(() => {}, 60000)"');
  await page
    .getByRole('dialog')
    .getByRole('button', { name: 'Add project', exact: true })
    .click();
  await page
    .getByRole('heading', { name: 'Second project', exact: true })
    .waitFor();
  await page.getByRole('button', { name: 'New stack', exact: true }).click();
  await page.getByLabel('Stack name', { exact: true }).fill('Smoke stack');
  for (const name of ['Smoke project', 'Second project']) {
    await page
      .getByLabel('Project to add', { exact: true })
      .selectOption({ label: name });
  }
  await page
    .getByLabel('What to wait for after Smoke project', { exact: true })
    .selectOption('started');
  await page.getByRole('button', { name: 'Save stack', exact: true }).click();
  const stackCard = page
    .getByRole('group', { name: 'Stack Smoke stack' })
    .or(page.locator('[aria-label="Stack Smoke stack"]'));
  await stackCard
    .getByRole('button', { name: 'Start all', exact: true })
    .click();
  await waitFor(
    async () => {
      const d = await ipc(page, 'bootstrap');
      return ['Smoke project', 'Second project'].every((n) => {
        const p = d.projects.find((x) => x.name === n);
        return d.sessions.some(
          (x) => x.projectId === p.id && x.status === 'running',
        );
      });
    },
    'stack members running',
    60000,
  );
  await page.screenshot({ path: path.join(result, 'stack-running.png') });
  await stackCard
    .getByRole('button', { name: 'Stop all', exact: true })
    .click();
  await waitFor(
    async () => {
      const d = await ipc(page, 'bootstrap');
      return !d.sessions.some((x) => x.projectId && x.status === 'running');
    },
    'stack members stopped',
    60000,
  );
  await page
    .getByRole('button', { name: 'Edit stack Smoke stack', exact: true })
    .click();
  await page.getByRole('button', { name: 'Delete stack', exact: true }).click();
  await page
    .getByRole('button', { name: 'Delete this stack', exact: true })
    .click();
  await page
    .getByRole('button', { name: 'Remove Second project', exact: true })
    .click();
  await page
    .getByRole('dialog')
    .getByRole('button', { name: 'Remove project', exact: true })
    .click();
  await page
    .getByRole('heading', { name: 'Second project', exact: true })
    .waitFor({ state: 'detached' });
  checks.push(
    'Stack created through the editor; Start all runs both members, Stop all stops them',
  );

  await page.getByRole('button', { name: 'Terminal', exact: true }).click();
  await page
    .getByRole('button', { name: 'New session menu', exact: true })
    .click();
  await page.getByRole('button', { name: 'Split 2', exact: true }).click();
  await page.keyboard.press('Escape');
  const divider = page.getByRole('separator', { name: 'Resize columns' });
  await divider.waitFor();
  const before = await divider.getAttribute('aria-valuenow');
  const dividerBox = await divider.boundingBox();
  await page.mouse.move(
    dividerBox.x + dividerBox.width / 2,
    dividerBox.y + dividerBox.height / 2,
  );
  await page.mouse.down();
  await page.mouse.move(
    dividerBox.x + dividerBox.width / 2 + 120,
    dividerBox.y + dividerBox.height / 2,
    {
      steps: 6,
    },
  );
  await page.mouse.up();
  const after = await divider.getAttribute('aria-valuenow');
  assert.notEqual(after, before);
  await divider.dblclick();
  assert.equal(await divider.getAttribute('aria-valuenow'), '50');
  await page
    .getByRole('button', { name: 'New session menu', exact: true })
    .click();
  await page.getByRole('button', { name: 'Single panel', exact: true }).click();
  await page.keyboard.press('Escape');
  checks.push(
    'Dragging a split divider changes its size; double-click resets to 50%',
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
  const tabsBefore = (await ipc(page, 'bootstrap')).sessions
    .filter((s) => !s.projectId && s.status === 'running')
    .map((s) => s.name)
    .sort();
  await closeGracefully(page);
  page = await launch();
  await page.getByRole('button', { name: 'Projects', exact: true }).click();
  await page
    .getByRole('heading', { name: 'Smoke project', exact: true })
    .waitFor();
  data = await ipc(page, 'bootstrap');
  assert(data.projects.some((p) => p.id === project.id));
  // The same tabs came back; projects never start by themselves.
  assert.deepEqual(
    data.sessions
      .filter((s) => !s.projectId)
      .map((s) => s.name)
      .sort(),
    tabsBefore,
  );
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
  // Sessions that come back: two named sessions in a split, in their folders.
  await page.getByRole('button', { name: 'Terminal', exact: true }).click();
  for (let open = await page.getByRole('tab').count(); open > 0; open--) {
    await page
      .getByRole('tab')
      .first()
      .getByRole('button', { name: /^Close .* tab$/ })
      .click();
    await waitFor(
      async () => (await page.getByRole('tab').count()) === open - 1,
      'the closed tab disappears',
    );
  }
  await page
    .getByRole('button', { name: 'New PowerShell session', exact: true })
    .click();
  await page.locator('[role="tab"]:visible').first().waitFor();
  await page.waitForSelector('.terminal-slot:not(.slot-hidden) .xterm-screen');
  const renameTab = async (from, to) => {
    await page.getByRole('tab', { name: from }).first().dblclick();
    const input = page.getByLabel(/^Rename /);
    await input.fill(to);
    await input.press('Enter');
    await page.getByRole('tab', { name: new RegExp(`^${to}`) }).waitFor();
  };
  const firstTab = await page.getByRole('tab').first().textContent();
  await renameTab(firstTab, 'Named one');
  await page
    .getByRole('button', { name: 'New session menu', exact: true })
    .click();
  // The menu stays open while a layout is picked.
  await page.getByRole('button', { name: 'Split 2', exact: true }).click();
  await page
    .getByRole('button', { name: /Command Prompt Windows command processor/ })
    .click();
  await page
    .getByRole('button', { name: 'Create session', exact: true })
    .click();
  await page.getByRole('tab', { name: /Command Prompt/ }).waitFor();
  await renameTab('Command Prompt', 'Named two');
  const named = (await ipc(page, 'bootstrap')).sessions.find(
    (s) => s.name === 'Named two',
  );
  await ipc(page, 'write_terminal', { id: named.id, data: 'cd ..\r' });
  const moved = path.dirname(named.directory);
  await waitFor(
    async () =>
      (await ipc(page, 'bootstrap')).sessions.find((s) => s.id === named.id)
        .cwd === moved,
    'cwd reported through OSC 9;9',
  );
  await page.locator('.panel-path', { hasText: moved }).first().waitFor();
  // Tabs move with the keyboard and by dragging.
  const tabOrder = async () =>
    (await ipc(page, 'bootstrap')).sessions &&
    page
      .getByRole('tab')
      .evaluateAll((tabs) =>
        tabs.map((tab) => tab.querySelector('.tab-name')?.textContent),
      );
  await page.getByRole('tab', { name: /^Named two/ }).click();
  await page.keyboard.press('Control+Shift+PageUp');
  await waitFor(
    async () => (await tabOrder())[0] === 'Named two',
    'Ctrl+Shift+PageUp moves the tab',
  );
  const box = async (name) => page.getByRole('tab', { name }).boundingBox();
  const from = await box(/^Named two/);
  const to = await box(/^Named one/);
  await page.mouse.move(from.x + 20, from.y + from.height / 2);
  await page.mouse.down();
  await page.mouse.move(to.x + 30, to.y + to.height / 2, { steps: 8 });
  await page.mouse.up();
  await waitFor(
    async () => (await tabOrder())[0] === 'Named one',
    'dragging moves the tab',
  );
  for (const session of (await ipc(page, 'bootstrap')).sessions)
    await ipc(page, 'write_terminal', {
      id: session.id,
      data: "Write-Output 'OLUZA_KEPT_MARK'\r",
    });
  await new Promise((r) => setTimeout(r, 1500));
  await closeGracefully(page);
  page = await launch();
  await page.getByRole('tab', { name: /^Named one/ }).waitFor();
  await page.getByRole('tab', { name: /^Named two/ }).waitFor();
  assert.deepEqual(await tabOrder(), ['Named one', 'Named two']);
  data = await ipc(page, 'bootstrap');
  assert.equal(data.sessions.length, 2);
  assert.equal(
    data.sessions.find((s) => s.name === 'Named two').directory,
    moved,
  );
  await waitFor(
    async () =>
      (await page.locator('.terminal-slot:not(.slot-hidden)').count()) === 2,
    'the split layout came back',
  );
  await page.screenshot({ path: path.join(result, 'restored-split.png') });
  await restoredOutputCheck(
    page,
    'en',
    'OLUZA_KEPT_MARK',
    'Restored output from',
  );
  checks.push(
    'Rename, reorder by keyboard and drag, cwd tracking; two named sessions come back in a split after a restart',
  );
  // Search finds a printed marker, in the terminal that is on screen.
  const shownSession = data.sessions.find((s) => s.name === 'Named one');
  await page.getByRole('tab', { name: /^Named one/ }).click();
  await ipc(page, 'write_terminal', {
    id: shownSession.id,
    data: "'OLUZA_FIND_ME one'; 'oluza_find_me two'; 'OLUZA_FIND_ME three'\r",
  });
  await waitFor(
    async () => (await getText(page, shownSession.id)).includes('three\r\n'),
    'the search marker was printed',
  );
  // Ctrl+Shift+F now searches every session; the one-terminal find opens from
  // the palette ("Search terminal" is listed before "Search all sessions").
  await page.keyboard.press('Control+Shift+P');
  await page.keyboard.type('Search terminal');
  await page.keyboard.press('Enter');
  const searchBox = page.getByLabel('Search terminal', { exact: true });
  await searchBox.fill('OLUZA_FIND_ME');
  const count = page.locator('.search-count');
  // The command line itself holds three more of them, in the same row.
  await waitFor(
    async () => / of [1-9]/.test((await count.textContent()) ?? ''),
    'search counts its matches',
  );
  const anyCase = Number((await count.textContent()).split(' of ')[1]);
  await page.getByRole('button', { name: 'Next match', exact: true }).click();
  await page.getByRole('button', { name: 'Match case', exact: true }).click();
  await waitFor(
    async () => Number((await count.textContent()).split(' of ')[1]) < anyCase,
    'Match case narrows the matches',
  );
  await page.screenshot({ path: path.join(result, 'search.png') });
  await searchBox.fill('OLUZA_NOT_THERE');
  await waitFor(
    async () => (await count.textContent()) === 'No matches',
    'a search with no match says so',
  );
  await searchBox.press('Escape');
  await page.getByLabel('Search terminal', { exact: true }).waitFor({
    state: 'detached',
  });
  checks.push(
    'Search terminal from the palette finds a printed marker, counts and narrows by case',
  );
  // Command blocks: a failed command gets a red gutter, and the block's
  // "Copy command" puts exactly the command on the clipboard.
  await ipc(page, 'write_terminal', {
    id: shownSession.id,
    data: 'cmd /c exit 2\r',
  });
  const blockPanel = page.locator(
    `.terminal-panel[data-session-id="${shownSession.id}"]`,
  );
  const redBar = blockPanel.locator('.block-bar.block-failed:not([hidden])');
  await waitFor(async () => (await redBar.count()) > 0, 'a red block gutter');
  const barBox = await redBar.last().boundingBox();
  await page.mouse.move(barBox.x + 60, barBox.y + barBox.height / 2);
  await blockPanel
    .getByRole('toolbar', { name: 'Command block', exact: true })
    .getByRole('button', { name: 'Copy command', exact: true })
    .click();
  await page.getByText('Command copied.').first().waitFor();
  const clipboard = spawnSync(
    'powershell.exe',
    ['-NoProfile', '-Command', 'Get-Clipboard'],
    { encoding: 'utf8' },
  ).stdout.trim();
  assert.equal(clipboard, 'cmd /c exit 2');
  await page.screenshot({ path: path.join(result, 'command-block.png') });
  checks.push(
    'Command blocks: cmd /c exit 2 gets a red gutter and Copy command copies it',
  );

  // The palette is enough to start and stop a project: no mouse from here on.
  const paletteProject = {
    id: crypto.randomUUID(),
    name: 'Palette project',
    directory: fixture,
    command: 'node server.cjs',
    shell: 'powershell',
    restart: 'never',
    env: [],
    loadProfile: false,
  };
  await ipc(page, 'save_project', { project: paletteProject });
  await page.reload();
  await page.locator('[role="tab"]:visible').first().waitFor();
  await page.waitForSelector('.terminal-slot:not(.slot-hidden) .xterm-screen');
  const palette = async (text) => {
    await page.keyboard.press('Control+Shift+P');
    await page.keyboard.type(text);
    await page.screenshot({ path: path.join(result, 'palette.png') });
    await page.keyboard.press('Enter');
    await page
      .getByRole('dialog', { name: 'Command palette' })
      .waitFor({ state: 'detached' });
  };
  const projectRunning = async () =>
    (await ipc(page, 'bootstrap')).sessions.some(
      (s) => s.projectId === paletteProject.id && s.status === 'running',
    );
  await palette('start palette');
  await waitFor(projectRunning, 'the palette started the project');
  await palette('stop palette');
  await waitFor(
    async () => !(await projectRunning()),
    'the palette stopped the project',
  );
  await ipc(page, 'remove_project', { id: paletteProject.id });
  checks.push('Command palette starts and stops a project from the keyboard');

  // A project that listens shows its port and turns Ready.
  await writeFile(
    path.join(fixture, 'listen.cjs'),
    `const s = require('net').createServer().listen(0, '127.0.0.1', () => { require('fs').writeFileSync('listen.port', String(s.address().port)); console.log('OLUZA_LISTENING'); });`,
  );
  const listener = {
    ...paletteProject,
    id: crypto.randomUUID(),
    name: 'Listening project',
    command: 'node listen.cjs',
  };
  await ipc(page, 'save_project', { project: listener });
  await page.reload();
  await page.locator('[role="tab"]:visible').first().waitFor();
  await page.getByRole('button', { name: 'Projects', exact: true }).click();
  const card = page
    .locator('.project-card')
    .filter({ hasText: 'Listening project' });
  await card.getByRole('button', { name: 'Start', exact: true }).click();
  await waitFor(
    async () => (await card.getByText('Ready', { exact: true }).count()) > 0,
    'a listening project turns Ready',
    20000,
  );
  const listenPort = (
    await readFile(path.join(fixture, 'listen.port'), 'utf8')
  ).trim();
  await card.getByText(`localhost:${listenPort}`, { exact: true }).waitFor();
  await page.screenshot({ path: path.join(result, 'ports-ready.png') });
  await card.getByRole('button', { name: 'Stop', exact: true }).click();
  await waitFor(
    async () =>
      !(await ipc(page, 'bootstrap')).sessions.some(
        (s) => s.projectId === listener.id && s.status === 'running',
      ),
    'the listening project stopped',
  );
  await ipc(page, 'remove_project', { id: listener.id });
  checks.push('A project with a TcpListener shows its port and turns Ready');

  // Links leave the app only as http or https.
  for (const url of ['file:///C:/Windows/System32/calc.exe', 'ms-settings:']) {
    const refused = await page.evaluate(async (url) => {
      const { invoke } = await import('/node_modules/@tauri-apps/api/core.js');
      try {
        await invoke('open_url', { url });
        return null;
      } catch (error) {
        return error.code;
      }
    }, url);
    assert.equal(refused, 'invalid_input', url);
  }
  checks.push('open_url refuses file: and every other non-web scheme');
  // Side rail: icons only until hovered, then it opens over the content.
  const rail = page.getByRole('navigation', { name: 'Main navigation' });
  const railWidth = () =>
    rail.evaluate((el) => el.getBoundingClientRect().width);
  const railBefore = await railWidth();
  await page.getByRole('button', { name: 'Settings & Security' }).hover();
  await page.waitForFunction(() =>
    document.querySelector('.rail-panel')?.classList.contains('open'),
  );
  assert.equal(
    await railWidth(),
    railBefore,
    'the rail does not push the layout',
  );
  // The panel slides open, so wait for it to settle.
  await waitFor(
    async () =>
      (await page
        .locator('.rail-panel')
        .evaluate((el) => el.getBoundingClientRect().width)) >= 72,
    'the open rail reaches its width',
  );
  const panelWidth = await page
    .locator('.rail-panel')
    .evaluate((el) => el.getBoundingClientRect().width);
  assert.ok(
    panelWidth >= 72 && panelWidth <= 80,
    `the open rail is 72-80 px wide (${panelWidth})`,
  );
  assert.equal(
    await page
      .locator('.rail-panel.open .rail-item span')
      .first()
      .evaluate((el) => {
        const icon = el.parentElement
          .querySelector('svg')
          .getBoundingClientRect();
        return el.getBoundingClientRect().top >= icon.bottom - 1;
      }),
    true,
    'the name sits under the icon',
  );
  await page.screenshot({ path: path.join(result, 'rail-open.png') });
  await page.mouse.move(600, 400);
  await page.waitForFunction(
    () => !document.querySelector('.rail-panel')?.classList.contains('open'),
  );
  checks.push('Side rail opens on hover without moving the layout');

  // GPU in the status bar: a value like "12% · 1.4 GB", or no item at all
  // when the machine reports no adapter.
  const gpuItem = page.locator('.status-item', { hasText: /^GPU/ });
  if ((await gpuItem.count()) === 0) {
    checks.push('GPU status item hidden (no adapter reported)');
  } else {
    await waitFor(
      async () => /\d+% · [\d.,]+ [KMG]?i?B/.test(await gpuItem.innerText()),
      'GPU value in the status bar',
    );
    checks.push('GPU usage shown in the status bar');
  }

  // Hosts, the Add host dialog, the Disconnected bar and the waiting dot, once
  // per language. A command that is busy for a while and then goes quiet,
  // while the user is on another page, earns the waiting dot.
  async function hostsPass(page, tag, text) {
    await page.getByRole('button', { name: text.newMenu, exact: true }).click();
    await page.getByRole('button', { name: text.create, exact: true }).click();
    await page.waitForSelector(
      '.terminal-slot:not(.slot-hidden) .xterm-helper-textarea',
      { state: 'attached' },
    );
    await page
      .locator('.terminal-slot:not(.slot-hidden) .xterm-helper-textarea')
      .focus();
    await page.keyboard.type(
      "1..8 | ForEach-Object { 'busy'; Start-Sleep -Milliseconds 500 }; Start-Sleep 60",
    );
    await page.keyboard.press('Enter');
    // The floating buttons in the terminal's corner: Copy and Clear work
    // without errors, and Save output is there; the old panel bar is gone.
    const tools = page.locator(
      '.terminal-slot:not(.slot-hidden) .terminal-tools',
    );
    await tools.waitFor();
    assert.equal(
      await page.locator('.terminal-slot:not(.slot-hidden) .panel-bar').count(),
      0,
    );
    await tools.getByRole('button', { name: text.copy, exact: true }).click();
    await tools.getByRole('button', { name: text.clear, exact: true }).click();
    await tools
      .getByRole('button', { name: text.saveOutput, exact: true })
      .waitFor();
    await page.waitForSelector(
      '.terminal-slot:not(.slot-hidden) .xterm-screen',
    );
    await page.screenshot({
      path: path.join(result, `terminal-tools-${tag}.png`),
    });
    checks.push(
      `${tag}: the floating Copy, Clear and Save output buttons work`,
    );
    await page
      .getByRole('navigation', { name: text.nav, exact: true })
      .getByRole('button', { name: text.hosts, exact: true })
      .click();
    await page
      .getByRole('button', { name: text.add, exact: true })
      .first()
      .click();
    await page.locator('#host-name').fill('Build box');
    await page.locator('#host-host').fill('build.example.com');
    await page.locator('#host-user').fill('bad user!');
    await page.locator('#host-user').blur();
    const error = page.locator('#host-user-error');
    await error.waitFor();
    assert.equal(await error.innerText(), text.userError);
    await page.screenshot({
      path: path.join(result, `host-dialog-${tag}.png`),
    });
    checks.push(`${tag}: Add host rejects a bad user name inline`);
    await page.locator('#host-user').fill('deploy');
    await page.locator('#host-user').blur();
    await page.locator('#host-user-error').waitFor({ state: 'detached' });
    await page.locator('form button[type=submit]').click();
    await page.locator('.host-card, [class*="host-card"]').first().waitFor();
    await page.screenshot({ path: path.join(result, `hosts-${tag}.png`) });
    checks.push(`${tag}: the Hosts page opens and lists the saved host`);
    await page.getByRole('button', { name: text.connect }).first().click();
    await page
      .locator('.ssh-bar', { hasText: 'Connection refused' })
      .first()
      .waitFor({ timeout: 20000 });
    await waitFor(
      async () =>
        (await page.locator('.ssh-bar').allInnerTexts()).some((t) =>
          t.includes('Connection refused'),
        ),
      'the Disconnected bar with the last error',
      20000,
    );
    await page.screenshot({
      path: path.join(result, `disconnected-${tag}.png`),
    });
    checks.push(`${tag}: a failed connection shows the Disconnected bar`);
    await page
      .getByRole('navigation', { name: text.nav, exact: true })
      .getByRole('button', { name: text.hosts, exact: true })
      .click();
    await page
      .locator('.tab-status[data-dot="finished"]')
      .first()
      .waitFor({ timeout: 20000 });
    await page.screenshot({ path: path.join(result, `waiting-${tag}.png`) });
    checks.push(
      `${tag}: a quiet busy command in another tab shows the green ring dot`,
    );
    // A program asking for approval (OSC 9) puts a "!" on its tab while the
    // user is on another page.
    await page.getByRole('button', { name: text.newMenu, exact: true }).click();
    await page.getByRole('button', { name: text.create, exact: true }).click();
    await page
      .locator('.terminal-slot:not(.slot-hidden) .xterm-helper-textarea')
      .focus();
    await page.keyboard.type(
      'Start-Sleep 3; Write-Host -NoNewline "$([char]27)]9;Claude needs your permission to use Bash$([char]7)"; Start-Sleep 60',
    );
    await page.keyboard.press('Enter');
    await page
      .getByRole('navigation', { name: text.nav, exact: true })
      .getByRole('button', { name: text.hosts, exact: true })
      .click();
    await page
      .locator(
        '.tab-status[data-dot="attention"][title*="Claude needs your permission to use Bash"]',
      )
      .first()
      .waitFor({ timeout: 20000 });
    await page.screenshot({ path: path.join(result, `attention-${tag}.png`) });
    checks.push(
      `${tag}: a permission request in an unfocused tab shows the red dot`,
    );
  }
  await hostsPass(page, 'en', {
    nav: 'Main navigation',
    newMenu: 'New session menu',
    create: 'Create session',
    hosts: 'Hosts',
    add: 'Add host',
    connect: 'Connect',
    copy: 'Copy selection',
    clear: 'Clear terminal display',
    saveOutput: 'Save output…',
    userError: "Use letters, digits, . _ - only, and don't start with -.",
  });
  // Health page: three non-zero numbers, the Reports list, and the export
  // (the native save dialog can't be driven, so the command is called with a
  // path; the archive must hold at least one .json).
  async function healthPass(page, tag, text) {
    await page
      .getByRole('navigation', { name: text.nav, exact: true })
      .getByRole('button', { name: text.health, exact: true })
      .click();
    await waitFor(
      () =>
        page.evaluate(() => {
          const nums = [
            ...document.querySelectorAll('.health-figure strong'),
          ].map((el) => parseFloat(el.textContent.replace(/[^\d.]/g, '')));
          return nums.length === 3 && nums.every((n) => n > 0);
        }),
      `${tag}: Health shows three non-zero numbers`,
      120000,
    );
    checks.push(
      `${tag}: the Health page opens and shows three non-zero numbers`,
    );
    await page.locator('table.health-reports tbody tr').first().waitFor({
      timeout: 120000,
    });
    checks.push(`${tag}: the Reports list renders`);
    await page.screenshot({ path: path.join(result, `health-${tag}.png`) });
    const zip = path.join(result, `reports-${tag}.zip`);
    await page.getByRole('button', { name: text.exportReports }).waitFor();
    await ipc(page, 'export_health_reports', { path: zip });
    const listing = spawnSync(
      path.join(process.env.SystemRoot ?? 'C:/Windows', 'System32', 'tar.exe'),
      ['-tf', zip],
      { encoding: 'utf8' },
    );
    assert.equal(listing.status, 0, `tar could not read ${zip}`);
    assert.ok(
      listing.stdout.split(/\r?\n/).some((name) => name.endsWith('.json')),
      'the reports archive holds a .json',
    );
    checks.push(`${tag}: Export all reports writes a .zip with a .json inside`);
  }
  await healthPass(page, 'en', {
    nav: 'Main navigation',
    health: 'Performance & memory',
    exportReports: 'Export all reports',
  });
  // Arabic pass: relaunch with the language forced to Arabic (the English
  // override would win over the setting), then check dir="rtl", a translated
  // rail label, and that a terminal path stays left-to-right.
  assert.deepEqual(
    failures,
    [],
    `Uncaught frontend errors: ${failures.join('\n')}`,
  );
  // One pinned session outlives the window: pin it, close the window, and it
  // is still running (and listed as pinned) after the next launch.
  const target = (await ipc(page, 'bootstrap')).sessions.find(
    (s) => s.status === 'running' && !s.pinned && !s.projectId,
  );
  assert(target, 'a running session to pin');
  const pinResult = await page.evaluate(async (id) => {
    const { invoke } = await import('/node_modules/@tauri-apps/api/core.js');
    return invoke('pin_session', {
      id,
      pinned: true,
      mode: 'restartNow',
    }).catch((e) => ({ error: JSON.stringify(e) }));
  }, target.id);
  assert(!pinResult?.error, `pin_session failed: ${pinResult?.error}`);
  await waitFor(
    async () => (await ipc(page, 'list_pinned_sessions')).length === 1,
    'one pinned session',
  );
  const pinnedId = (await ipc(page, 'list_pinned_sessions'))[0].id;
  await page.getByRole('button', { name: 'Close window', exact: true }).click();
  for (const name of ['OK', 'Close workspace']) {
    const b = page.getByRole('button', { name, exact: true });
    if (await b.isVisible().catch(() => false)) await b.click().catch(() => {});
  }
  await waitFor(() => app.exitCode !== null, 'app exit', 15000);
  await browser.close().catch(() => {});
  browser = null;
  appEnv.OLUZA_SHELL_LANG = 'ar';
  page = await launch();
  const kept = await ipc(page, 'list_pinned_sessions');
  assert.equal(kept.length, 1);
  assert.equal(kept[0].id, pinnedId);
  assert.equal(kept[0].status, 'running');
  checks.push('one pinned session keeps running after the window closes');
  await ipc(page, 'stop_pinned_sessions');
  assert.equal(await page.evaluate(() => document.documentElement.dir), 'rtl');
  assert.equal(await page.evaluate(() => document.documentElement.lang), 'ar');
  await page
    .getByRole('navigation', { name: 'التنقل الرئيسي', exact: true })
    .waitFor();
  const pathDir = await page
    .locator('.panel-path bdi')
    .first()
    .evaluate((el) => getComputedStyle(el).direction);
  assert.equal(pathDir, 'ltr');
  await page.screenshot({ path: path.join(result, 'arabic-terminal.png') });
  // Output kept across a restart, in Arabic too.
  for (const session of (await ipc(page, 'bootstrap')).sessions.filter(
    (x) => x.status === 'running' && !x.pinned,
  ))
    await ipc(page, 'write_terminal', {
      id: session.id,
      data: "Write-Output 'OLUZA_KEPT_MARK'\r",
    });
  await new Promise((r) => setTimeout(r, 1500));
  await closeGracefully(page);
  page = await launch();
  await restoredOutputCheck(
    page,
    'ar',
    'OLUZA_KEPT_MARK',
    'Restored output from',
  );
  await hostsPass(page, 'ar', {
    nav: 'التنقل الرئيسي',
    newMenu: 'قائمة الجلسة الجديدة',
    create: 'إنشاء جلسة',
    hosts: 'الخوادم',
    add: 'إضافة خادم',
    connect: 'اتصال',
    copy: 'نسخ التحديد',
    clear: 'مسح عرض الطرفية',
    saveOutput: 'حفظ الإخراج…',
    userError: 'استخدم الحروف والأرقام و . _ - فقط، ولا تبدأ بـ -.',
  });
  await healthPass(page, 'ar', {
    nav: 'التنقل الرئيسي',
    health: 'الأداء والذاكرة',
    exportReports: 'تصدير كل التقارير',
  });
  checks.push(
    'Arabic: dir="rtl", translated rail label, terminal path stays LTR',
  );
  assert.deepEqual(
    failures,
    [],
    `Uncaught frontend errors: ${failures.join('\n')}`,
  );
  // The window's buttons are Arabic now, so end the app directly.
  app.kill();
  await waitFor(
    () => app.exitCode !== null || app.signalCode !== null,
    'app exit',
    15000,
  );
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
