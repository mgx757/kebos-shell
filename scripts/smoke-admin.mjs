// Opt-in native UAC test. A human must approve the Windows consent prompt.
import { chromium } from '@playwright/test';
import { spawn, spawnSync } from 'node:child_process';
import { mkdir, writeFile } from 'node:fs/promises';
import { randomUUID } from 'node:crypto';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import assert from 'node:assert/strict';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const output = path.join(root, 'test-results', `administrator-${Date.now()}`);
const executable = path.join(root, 'src-tauri/target/debug/oluza-shell.exe');
await mkdir(output, { recursive: true });
// A broker started directly without UAC must fail closed, without a window.
const rejected = spawnSync(
  executable,
  ['--oluza-elevated-broker', randomUUID(), String(process.pid)],
  { windowsHide: true, timeout: 10000 },
);
assert.equal(rejected.status, 1);
const app = spawn(executable, [], {
  cwd: root,
  windowsHide: true,
  env: {
    ...process.env,
    OLUZA_SHELL_TEST_DATA_DIR: path.join(output, 'data'),
    // English, so the accessible names the checks use stay the same.
    OLUZA_SHELL_LANG: 'en',
    WEBVIEW2_USER_DATA_FOLDER: path.join(output, 'webview'),
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: '--remote-debugging-port=9339',
  },
});
let browser, page;
const checks = [];
let closingPid = null;
async function waitFor(fn, label, timeout = 20000) {
  const until = Date.now() + timeout;
  while (Date.now() < until) {
    const value = await fn();
    if (value) return value;
    await new Promise((resolve) => setTimeout(resolve, 200));
  }
  throw new Error(`Timed out: ${label}`);
}
async function ipc(command, args = {}) {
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
async function outputText(id) {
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
try {
  await waitFor(async () => {
    try {
      return (await fetch('http://127.0.0.1:9339/json/version')).ok;
    } catch {
      return false;
    }
  }, 'WebView startup');
  browser = await chromium.connectOverCDP('http://127.0.0.1:9339');
  page = await waitFor(
    () =>
      browser
        .contexts()
        .flatMap((c) => c.pages())
        .find((p) => p.url().includes('1420')),
    'debug app page',
  );
  await page.getByRole('tab', { name: /PowerShell/ }).waitFor();
  assert.equal(await page.locator('.terminal-page-heading').count(), 0);
  const initial = await ipc('bootstrap');
  for (const shell of ['powershell', 'cmd']) {
    await page
      .getByRole('button', { name: 'New session menu', exact: true })
      .click();
    if (shell === 'cmd')
      await page
        .getByRole('button', {
          name: /Command Prompt Windows command processor/,
        })
        .click();
    await page
      .getByRole('button', {
        name: /Administrator Windows UAC approval required/,
      })
      .click();
    console.log(`Waiting for human approval in Windows UAC: ${shell}`);
    await page
      .getByRole('button', {
        name: 'Create administrator session',
        exact: true,
      })
      .click();
    const session = await waitFor(
      async () => {
        const error = (await page.locator('.toast-error').count())
          ? await page.locator('.toast-error').textContent()
          : null;
        if (error) throw new Error(error);
        return (await ipc('bootstrap')).sessions.find(
          (s) =>
            s.permission === 'administrator' &&
            s.shell === shell &&
            s.status === 'running',
        );
      },
      `${shell} Windows UAC approval and verified shell`,
      180000,
    );
    assert.equal(
      (await ipc('bootstrap')).info.elevated,
      initial.info.elevated,
      'Parent application token must not change',
    );
    assert(session.pid > 0);
    const command =
      shell === 'powershell'
        ? "Write-Output ('OLUZA_ADMIN_TOKEN=' + ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)); Write-Output ('OLUZA_ADMIN_PID=' + $PID)"
        : 'whoami /groups & echo OLUZA_ADMIN_CMD_OK';
    await page
      .locator('.terminal-slot:not(.slot-hidden) .xterm-helper-textarea')
      .focus();
    await page.keyboard.type(command);
    await page.keyboard.press('Enter');
    await waitFor(async () => {
      const text = await outputText(session.id);
      return shell === 'powershell'
        ? text.includes('OLUZA_ADMIN_TOKEN=True') &&
            text.includes(`OLUZA_ADMIN_PID=${session.pid}`)
        : text.includes('S-1-16-12288') &&
            text.includes('OLUZA_ADMIN_CMD_OK\r\n');
    }, `${shell} actual administrator token in interactive PTY`);
    await ipc('resize_terminal', { id: session.id, cols: 90, rows: 28 });
    await page.screenshot({
      path: path.join(output, `administrator-${shell}.png`),
    });
    checks.push(
      `${shell}: real UAC, verified elevated process, interactive output, resize`,
    );
    if (shell === 'cmd') {
      closingPid = session.pid;
      continue;
    }
    await ipc('write_terminal', {
      id: session.id,
      data: "1..800 | ForEach-Object { Write-Output ('OLUZA_STREAM_' + $_) }\r",
    });
    await ipc('write_terminal', {
      id: session.id,
      data: '#' + 'x'.repeat(16384) + "\rWrite-Output 'OLUZA_DUPLEX_OK'\r",
    });
    await waitFor(
      async () =>
        (await outputText(session.id)).includes('OLUZA_DUPLEX_OK\r\n'),
      'large paste during concurrent terminal output',
      45000,
    );
    checks.push(
      'Elevated transport: concurrent output and a 16 KiB paste remain responsive',
    );
    await page
      .getByRole('button', { name: `Close ${session.name} tab`, exact: true })
      .click();
    await waitFor(
      async () =>
        !(await ipc('bootstrap')).sessions.some((s) => s.id === session.id),
      'elevated session cleanup',
    );
    try {
      process.kill(session.pid, 0);
      throw new Error('Elevated shell survived Close');
    } catch (e) {
      if (e.message === 'Elevated shell survived Close') throw e;
    }
  }
  await page.getByRole('button', { name: 'Close window', exact: true }).click();
  await page
    .getByRole('button', { name: 'Close workspace', exact: true })
    .click();
  await waitFor(() => app.exitCode !== null, 'application exit');
  if (closingPid) {
    try {
      process.kill(closingPid, 0);
      throw new Error('Elevated CMD survived app shutdown');
    } catch (e) {
      if (e.message === 'Elevated CMD survived app shutdown') throw e;
    }
  }
  checks.push(
    'No elevation of parent app; both elevated shells closed; direct unapproved broker rejected',
  );
  const report = {
    passed: true,
    date: new Date().toISOString(),
    checks,
    artifacts: output,
  };
  await writeFile(
    path.join(output, 'report.json'),
    JSON.stringify(report, null, 2),
  );
  console.log(JSON.stringify(report, null, 2));
} catch (error) {
  await page
    ?.screenshot({ path: path.join(output, 'failure.png') })
    .catch(() => {});
  await writeFile(
    path.join(output, 'report.json'),
    JSON.stringify({ passed: false, checks, error: String(error) }, null, 2),
  );
  console.error(error);
  process.exitCode = 1;
} finally {
  await browser?.close().catch(() => {});
  if (app.exitCode === null) app.kill();
}
