// UI benchmark: prints 100 MiB in the visible terminal panel of the debug app
// (isolated data folder and WebView2 debugging endpoint, as in smoke-desktop.mjs)
// and measures time to the last rendered byte, peak working set, CPU and the
// longest gap between animation frames. Runs 3 times and keeps the medians.
//   node scripts/bench-ui.mjs [--out docs/bench/file.json] [--runs 3] [--mib 100]
import { chromium } from '@playwright/test';
import { spawn, spawnSync } from 'node:child_process';
import { access, mkdir, readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { summarize } from './bench-stats.mjs';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const args = process.argv.slice(2);
const option = (name, fallback) => {
  const index = args.indexOf(`--${name}`);
  return index >= 0 ? args[index + 1] : fallback;
};
const runs = Number(option('runs', '3'));
const out = option('out', null);
const mib = Number(option('mib', '100'));
// `--no-gpu` starts the app with GPU-accelerated rendering off (the DOM renderer).
const noGpu = args.includes('--no-gpu');
const timeoutMs = Number(option('timeout', String(20 * 60 * 1000)));
const executable = path.join(
  root,
  'src-tauri',
  'target',
  'debug',
  'oluza-shell.exe',
);
const basePort = 9340;
const CPUS = Number(process.env.NUMBER_OF_PROCESSORS) || 1;
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function waitFor(fn, label, timeout = 30000) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    try {
      const value = await fn();
      if (value) return value;
    } catch {
      /* retry until deadline */
    }
    await sleep(150);
  }
  throw new Error(`Timed out: ${label}`);
}

async function viteUp() {
  return (await fetch('http://127.0.0.1:1420/').catch(() => null))?.ok;
}

/** Process IDs of `pid` and all its descendants (one CIM query). */
function tree(pid) {
  const result = spawnSync(
    'powershell.exe',
    [
      '-NoProfile',
      '-Command',
      'Get-CimInstance Win32_Process | ForEach-Object { "$($_.ProcessId) $($_.ParentProcessId)" }',
    ],
    { encoding: 'utf8' },
  );
  const rows = result.stdout
    .split(/\r?\n/)
    .map((line) => line.trim().split(' ').map(Number))
    .filter((row) => row.length === 2);
  const found = [pid];
  for (let i = 0; i < found.length; i++)
    for (const [child, parent] of rows)
      if (parent === found[i] && !found.includes(child)) found.push(child);
  return found;
}

/** Samples working set and CPU time of the given PIDs every 250 ms. */
function sampler(appPid, pids) {
  const script = `
$app = ${appPid}; $ids = @(${pids.join(',')})
while ($true) {
  $ps = Get-Process -Id $ids -ErrorAction SilentlyContinue
  $a = $ps | Where-Object Id -eq $app
  $ws = ($ps | Measure-Object WorkingSet64 -Sum).Sum
  $cpu = ($ps | ForEach-Object { $_.TotalProcessorTime.TotalMilliseconds } | Measure-Object -Sum).Sum
  Write-Output ("{0} {1} {2} {3} {4}" -f [DateTimeOffset]::Now.ToUnixTimeMilliseconds(), $a.WorkingSet64, $a.TotalProcessorTime.TotalMilliseconds, $ws, $cpu)
  Start-Sleep -Milliseconds 250
}`;
  const child = spawn('powershell.exe', ['-NoProfile', '-Command', script], {
    windowsHide: true,
  });
  const samples = [];
  let buffer = '';
  child.stdout.on('data', (data) => {
    buffer += data;
    const lines = buffer.split(/\r?\n/);
    buffer = lines.pop();
    for (const line of lines) {
      const [at, appWs, appCpu, treeWs, treeCpu] = line
        .trim()
        .split(' ')
        .map(Number);
      if (Number.isFinite(at))
        samples.push({ at, appWs, appCpu, treeWs, treeCpu });
    }
  });
  return { samples, stop: () => child.kill() };
}

/** CPU used between two instants as a share of the whole machine, in percent. */
function cpuShare(samples, from, to, key) {
  const inside = samples.filter((s) => s.at >= from && s.at <= to);
  if (inside.length < 2) return null;
  const [first, last] = [inside[0], inside[inside.length - 1]];
  return ((last[key] - first[key]) / (last.at - first.at) / CPUS) * 100;
}

async function once(run) {
  const port = basePort + run;
  const result = path.join(root, 'test-results', `bench-ui-${Date.now()}`);
  await mkdir(path.join(result, 'appdata'), { recursive: true });
  if (noGpu)
    await writeFile(
      path.join(result, 'appdata', 'settings.json'),
      JSON.stringify({
        schemaVersion: 7,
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
          theme: 'system',
          terminalScheme: 'ink',
          customScheme: null,
          gpuRendering: false,
        },
      }),
    );
  const app = spawn(executable, [], {
    cwd: root,
    env: {
      ...process.env,
      APPDATA: path.join(result, 'appdata'),
      OLUZA_SHELL_TEST_DATA_DIR: path.join(result, 'appdata'),
      // English, so the accessible names the checks use stay the same.
      OLUZA_SHELL_LANG: 'en',
      WEBVIEW2_USER_DATA_FOLDER: path.join(result, 'webview'),
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
    },
    windowsHide: true,
    stdio: 'ignore',
  });
  let browser, monitor;
  try {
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
          .find(
            (p) =>
              p.url().includes('1420') || p.url().includes('tauri.localhost'),
          ),
      'OLUZA webview',
    );
    await page.waitForSelector('.terminal-slot:not(.slot-hidden) .xterm-rows');
    const id = await page.evaluate(async () => {
      const { invoke } = await import('/node_modules/@tauri-apps/api/core.js');
      const data = await invoke('bootstrap');
      return data.sessions.find((s) => !s.projectId && s.status === 'running')
        .id;
    });
    // Wait for the first prompt so the shell is idle when the flood starts.
    await waitFor(
      () =>
        page.evaluate(() =>
          /PS [A-Z]:\\/.test(
            document.querySelector(
              '.terminal-slot:not(.slot-hidden) .xterm-rows',
            )?.textContent ?? '',
          ),
        ),
      'first PowerShell prompt',
    );
    await sleep(1000);
    monitor = sampler(app.pid, tree(app.pid));
    await sleep(600);
    const blocks = Math.round((mib * 1024) / 64);
    // With WebGL the rows are a canvas with no text to read, so the shell marks the
    // end with a file. Output is acknowledged only after it is written to the
    // terminal, so the shell finishes when the terminal has taken the last byte.
    const marker = path.join(result, 'flood-done');
    const command = `$line = 'x' * 1022; $block = ($line + "\`r\`n") * 64; $out = [Console]::Out; for ($i = 0; $i -lt ${blocks}; $i++) { $out.Write($block) }; $out.WriteLine('OLUZA_BENCH_' + 'DONE'); [IO.File]::WriteAllText('${marker.replaceAll("'", "''")}', '1')\r`;
    // The probe runs in the page: it records the longest gap between animation
    // frames, and when the end marker first shows in the visible terminal.
    const startedAt = await page.evaluate(
      async ({ id, command }) => {
        const { invoke } =
          await import('/node_modules/@tauri-apps/api/core.js');
        const probe = (window.__oluzaBench = {
          maxGap: 0,
          frames: 0,
          done: null,
        });
        let last = performance.now();
        const frame = (now) => {
          probe.maxGap = Math.max(probe.maxGap, now - last);
          probe.frames++;
          last = now;
          if (probe.done === null) requestAnimationFrame(frame);
        };
        requestAnimationFrame(frame);
        probe.started = performance.now();
        probe.wallStarted = Date.now();
        await invoke('write_terminal', { id, data: command });
        return probe.wallStarted;
      },
      { id, command },
    );
    await waitFor(
      () =>
        access(marker).then(
          () => true,
          () => false,
        ),
      'end marker written',
      timeoutMs,
    );
    const probe = await page.evaluate(() => {
      window.__oluzaBench.done = performance.now();
      return { ...window.__oluzaBench };
    });
    const finishedAt = probe.wallStarted + (probe.done - probe.started);
    await sleep(600);
    monitor.stop();
    const flood = monitor.samples.filter(
      (s) => s.at >= startedAt - 300 && s.at <= finishedAt + 300,
    );
    const sample = {
      bench: 'ui-flood',
      payloadMiB: mib,
      renderMs: probe.done - probe.started,
      maxFrameGapMs: probe.maxGap,
      frames: probe.frames,
      appPeakWorkingSetMiB: Math.max(...flood.map((s) => s.appWs)) / 1048576,
      treePeakWorkingSetMiB: Math.max(...flood.map((s) => s.treeWs)) / 1048576,
      appCpuPercent: cpuShare(monitor.samples, startedAt, finishedAt, 'appCpu'),
      treeCpuPercent: cpuShare(
        monitor.samples,
        startedAt,
        finishedAt,
        'treeCpu',
      ),
      cpus: CPUS,
    };
    console.log(`  run ${run}: ${JSON.stringify(sample)}`);
    // Close the window the way a user does, so the app shuts its sessions down.
    await page
      .getByRole('button', { name: 'Close window', exact: true })
      .click();
    const dialog = page.getByRole('dialog', { name: 'Close your workspace?' });
    if (await dialog.isVisible().catch(() => false))
      await dialog
        .getByRole('button', { name: 'Close workspace', exact: true })
        .click();
    await waitFor(() => app.exitCode !== null, 'app exit', 20000).catch(
      () => {},
    );
    return sample;
  } finally {
    monitor?.stop();
    await browser?.close().catch(() => {});
    if (app.exitCode === null) app.kill();
    // Let the old WebView2 go away before the next run starts.
    await waitFor(
      async () =>
        !(
          await fetch(`http://127.0.0.1:${port}/json/version`).catch(() => null)
        )?.ok,
      'previous WebView2 to exit',
    ).catch(() => {});
    await sleep(2000);
  }
}

let vite;
if (!(await viteUp())) {
  vite = spawn('npm', ['run', 'dev'], {
    cwd: root,
    shell: true,
    stdio: 'ignore',
    windowsHide: true,
  });
  await waitFor(viteUp, 'Vite dev server', 60000);
}
try {
  const samples = [];
  for (let run = 1; run <= runs; run++) samples.push(await once(run));
  const summary = summarize(samples);
  if (out) {
    const file = path.resolve(root, out);
    await mkdir(path.dirname(file), { recursive: true });
    const existing = await readFile(file, 'utf8')
      .then(JSON.parse)
      .catch(() => ({}));
    existing.ui = { date: new Date().toISOString(), ...summary };
    await writeFile(file, JSON.stringify(existing, null, 2) + '\n');
    console.log(`wrote ${out}`);
  } else console.log(JSON.stringify(summary, null, 2));
} finally {
  if (vite) spawnSync('taskkill', ['/PID', String(vite.pid), '/T', '/F']);
}
