// Start-up and idle-memory baseline of the release build (npm run release first).
// Start-up: from launching the executable to the first terminal showing its
// PowerShell prompt. Memory: working set after 60 s idle, for the app process
// alone and for the whole tree (WebView2 processes and the first shell included).
// Usage: node scripts/measure-startup.mjs [idleSeconds]
import { chromium } from '@playwright/test';
import { execFileSync, spawn } from 'node:child_process';
import { mkdir, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const idleSeconds = Number(process.argv[2] ?? 60);
const output = path.join(root, 'test-results', `baseline-${Date.now()}`);
await mkdir(output, { recursive: true });
const running = execFileSync(
  'tasklist',
  ['/FI', 'IMAGENAME eq oluza-shell.exe', '/FO', 'CSV', '/NH'],
  { encoding: 'utf8' },
);
if (running.toLowerCase().includes('"oluza-shell.exe"')) {
  console.error('Close every OLUZA Shell window first.');
  process.exit(1);
}

const started = performance.now();
const app = spawn(
  path.join(root, 'src-tauri', 'target', 'release', 'oluza-shell.exe'),
  [],
  {
    cwd: root,
    windowsHide: true,
    env: {
      ...process.env,
      WEBVIEW2_USER_DATA_FOLDER: path.join(output, 'webview'),
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: '--remote-debugging-port=9339',
    },
  },
);
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
let browser;
try {
  for (let i = 0; i < 300; i++) {
    try {
      if ((await fetch('http://127.0.0.1:9339/json/version')).ok) break;
    } catch {}
    await sleep(50);
  }
  browser = await chromium.connectOverCDP('http://127.0.0.1:9339');
  let page;
  for (let i = 0; i < 300 && !page; i++) {
    page = browser
      .contexts()
      .flatMap((c) => c.pages())
      .find((p) => p.url().includes('tauri.localhost'));
    if (!page) await sleep(50);
  }
  let usableMs;
  for (let i = 0; i < 600; i++) {
    const ready = await page
      .evaluate(async () => {
        const invoke = window.__TAURI_INTERNALS__.invoke;
        const data = await invoke('bootstrap');
        const first = data.sessions.find((s) => !s.projectId);
        if (!first) return false;
        // A raw frame: 8-byte sequence number, then the bytes.
        const out = await invoke('get_output', { id: first.id });
        const text = new TextDecoder().decode(new Uint8Array(out, 8));
        return /PS [A-Z]:\\.*>/.test(text);
      })
      .catch(() => false);
    if (ready) {
      usableMs = Math.round(performance.now() - started);
      break;
    }
    await sleep(25);
  }
  await browser.close();
  browser = null;
  await sleep(idleSeconds * 1000);
  const script = `
$root = ${app.pid}
$all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, Name, WorkingSetSize
$tree = @($root); $i = 0
while ($i -lt $tree.Count) { $tree += @($all | Where-Object { $_.ParentProcessId -eq $tree[$i] } | ForEach-Object { $_.ProcessId }); $i++ }
$members = $all | Where-Object { $tree -contains $_.ProcessId }
[pscustomobject]@{
  app = ($members | Where-Object { $_.ProcessId -eq $root }).WorkingSetSize
  tree = ($members | Measure-Object WorkingSetSize -Sum).Sum
  processes = @($members | ForEach-Object { "$($_.Name) $([math]::Round($_.WorkingSetSize / 1MB, 1)) MiB" })
} | ConvertTo-Json -Compress`;
  const memory = JSON.parse(
    execFileSync('powershell.exe', ['-NoProfile', '-Command', script], {
      encoding: 'utf8',
    }),
  );
  const report = {
    date: new Date().toISOString(),
    startupToFirstPromptMs: usableMs ?? null,
    idleSeconds,
    appWorkingSetMiB: +(memory.app / 2 ** 20).toFixed(1),
    treeWorkingSetMiB: +(memory.tree / 2 ** 20).toFixed(1),
    processes: memory.processes,
    note: 'Measured with the WebView2 remote-debugging port open; one run.',
  };
  await writeFile(
    path.join(output, 'baseline.json'),
    JSON.stringify(report, null, 2),
  );
  console.log(JSON.stringify(report, null, 2));
} finally {
  await browser?.close().catch(() => {});
  if (app.exitCode === null) app.kill();
}
