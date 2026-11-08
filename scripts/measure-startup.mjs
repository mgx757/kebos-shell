// The 1.0 targets, on an optimized build with its own data folder, so it never
// touches the user's workspace and can run beside their open copy. Build it first:
//   npx tauri build --no-bundle --features isolated-data
// Each run measures, in one launch of the app:
// - start-up: launching the executable until the first PowerShell prompt is drawn.
//   One launch first creates the WebView2 profile (the first start after install,
//   reported as coldStartMs); every run then starts on that profile, as a normal
//   start does.
// - memory: working set after the idle time, app process and whole tree
// - flood: the sessions all print at once. Each shell stamps a file every MiB, so
//   a session that stalls shows up without adding load to the app.
// Usage: node scripts/measure-startup.mjs [--runs 3] [--idle 60] [--sessions 10]
//          [--mib 10] [--out docs/bench/file.json]
import { chromium } from '@playwright/test';
import { execFileSync, spawn } from 'node:child_process';
import { mkdir, readFile, readdir, writeFile } from 'node:fs/promises';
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
const idleSeconds = Number(option('idle', '60'));
const sessions = Number(option('sessions', '10'));
const mib = Number(option('mib', '10'));
const out = option('out', null);
// `--no-gpu` keeps the DOM renderer for the flood too, for a before-and-after.
const noGpu = args.includes('--no-gpu');
// `--profile file.json` records the page's CPU during every run's flood and, for
// a run whose longest frame gap is over the limit, saves it (as file-run-N.json)
// and prints where the main-thread time went.
const profileOut = option('profile', null);
// A session whose stamps stop moving for this long ends the run as stalled.
const stallSeconds = Number(option('stall', '60'));
const basePort = 9339;
const executable = path.join(
  root,
  'src-tauri',
  'target',
  'release',
  'oluza-shell.exe',
);
const LIMITS = { startupMs: 1500, appIdleMiB: 150, frameGapMs: 200 };

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
async function waitFor(check, what, timeoutMs = 30000, everyMs = 25) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const value = await Promise.resolve()
      .then(check)
      .catch(() => null);
    if (value) return value;
    await sleep(everyMs);
  }
  throw new Error(`Timed out waiting for ${what}`);
}

const VISIBLE_ROWS = '.terminal-slot:not(.slot-hidden) .xterm-rows';
const promptDrawn = (view) =>
  view.evaluate(
    (selector) =>
      /PS [A-Z]:\\.*>/.test(
        document.querySelector(selector)?.textContent ?? '',
      ),
    VISIBLE_ROWS,
  );
const invokeBootstrap = (view) =>
  view.evaluate(() => window.__TAURI_INTERNALS__.invoke('bootstrap'));

function memoryOf(pid) {
  const script = `
$root = ${pid}
$all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, Name, WorkingSetSize
$tree = @($root); $i = 0
while ($i -lt $tree.Count) { $tree += @($all | Where-Object { $_.ParentProcessId -eq $tree[$i] } | ForEach-Object { $_.ProcessId }); $i++ }
$members = $all | Where-Object { $tree -contains $_.ProcessId }
[pscustomobject]@{
  app = ($members | Where-Object { $_.ProcessId -eq $root }).WorkingSetSize
  tree = ($members | Measure-Object WorkingSetSize -Sum).Sum
  processes = @($members | ForEach-Object { "$($_.Name) $([math]::Round($_.WorkingSetSize / 1MB, 1)) MiB" })
} | ConvertTo-Json -Compress`;
  return JSON.parse(
    execFileSync('powershell.exe', ['-NoProfile', '-Command', script], {
      encoding: 'utf8',
    }),
  );
}

const webview = (browser) =>
  waitFor(
    () =>
      browser
        .contexts()
        .flatMap((c) => c.pages())
        .find((p) => p.url().includes('tauri.localhost')),
    'OLUZA webview',
  );

/** Opens the extra sessions and waits until every shell is at its prompt. */
async function openSessions(view) {
  for (let count = 2; count <= sessions; count++) {
    // The back end lists a new session before the page has finished creating
    // it, and the page ignores Ctrl+Shift+T until then. So a press that came
    // too early is repeated, rather than waiting 30 s for a session that was
    // never asked for. (The prompt check reads the first visible terminal, so
    // it doesn't wait for the new one.)
    const opened = async () =>
      (await invokeBootstrap(view)).sessions.length >= count;
    for (let attempt = 1; ; attempt++) {
      await view.keyboard.press('Control+Shift+T');
      try {
        await waitFor(opened, `session ${count}`, 5000);
        break;
      } catch (error) {
        if (attempt === 6) throw error;
      }
    }
    await waitFor(() => promptDrawn(view), `prompt of session ${count}`);
  }
  return (await invokeBootstrap(view)).sessions.map((s) => s.id);
}

async function flood(view, ids, folder) {
  await mkdir(folder, { recursive: true });
  const blocks = Math.round((mib * 1024) / 64);
  const stampFile = (index) => path.join(folder, `session-${index}.txt`);
  const commands = ids.map((id, index) => ({
    id,
    data: `$p = '${stampFile(index)}'; $line = 'x' * 1022; $block = ($line + "\`r\`n") * 64; $out = [Console]::Out; for ($i = 0; $i -lt ${blocks}; $i++) { $out.Write($block); if ($i % 16 -eq 15) { [IO.File]::AppendAllText($p, "$([DateTimeOffset]::Now.ToUnixTimeMilliseconds())\`n") } }; [IO.File]::AppendAllText($p, "$([DateTimeOffset]::Now.ToUnixTimeMilliseconds())\`n"); $out.WriteLine('OLUZA_BENCH_' + 'DONE')\r`,
  }));
  const startedAt = await view.evaluate(async (commands) => {
    const probe = (window.__oluzaBench = {
      maxGap: 0,
      frames: 0,
      stop: false,
      t0: performance.now(),
    });
    let last = performance.now();
    const frame = (now) => {
      if (now - last > probe.maxGap) {
        probe.maxGap = now - last;
        probe.maxGapAt = last;
      }
      probe.frames++;
      last = now;
      if (!probe.stop) requestAnimationFrame(frame);
    };
    requestAnimationFrame(frame);
    const wall = Date.now();
    await Promise.all(
      commands.map(({ id, data }) =>
        window.__TAURI_INTERNALS__.invoke('write_terminal', { id, data }),
      ),
    );
    return wall;
  }, commands);
  // One stamp per 16 blocks, and a last one after the final block.
  const expected = Math.floor(blocks / 16) + 1;
  const stamps = () =>
    Promise.all(
      ids.map((_, index) =>
        readFile(stampFile(index), 'utf8')
          .then((text) => text.trim().split(/\r?\n/).map(Number))
          .catch(() => []),
      ),
    );
  let progress = '',
    movedAt = Date.now();
  for (;;) {
    const all = await stamps();
    if (all.every((s) => s.length >= expected)) break;
    const now = all.map((s) => s.length).join(',');
    if (now !== progress) {
      progress = now;
      movedAt = Date.now();
    } else if (Date.now() - movedAt > stallSeconds * 1000) {
      const stuck = all
        .map((s, index) =>
          s.length < expected ? `${index}:${s.length}` : null,
        )
        .filter(Boolean);
      throw new Error(
        `stalled: no stamp for ${stallSeconds} s (session:MiB ${stuck.join(' ')})`,
      );
    }
    await sleep(250);
  }
  // Only the end of each session's output is left to arrive now.
  await waitFor(
    () =>
      view.evaluate(async (ids) => {
        for (const id of ids) {
          const output = await window.__TAURI_INTERNALS__.invoke('get_output', {
            id,
          });
          const text = new TextDecoder().decode(new Uint8Array(output, 8));
          if (!text.includes('OLUZA_BENCH_DONE')) return false;
        }
        return true;
      }, ids),
    'every end marker',
    60000,
    250,
  );
  const probe = await view.evaluate(() => {
    window.__oluzaBench.stop = true;
    window.__oluzaBench.t1 = performance.now();
    return window.__oluzaBench;
  });
  const all = await stamps();
  const finish = all.map((s) => s[s.length - 1] - startedAt);
  const stall = all.map((s) =>
    Math.max(...s.map((at, i) => at - (i ? s[i - 1] : startedAt))),
  );
  return {
    floodSessions: ids.length,
    floodMiBEach: mib,
    floodFrameGapMs: probe.maxGap,
    floodFrameGapAt: probe.maxGapAt,
    floodFrames: probe.frames,
    floodFps: probe.frames / ((probe.t1 - probe.t0) / 1000),
    fastestSessionMs: Math.min(...finish),
    slowestSessionMs: Math.max(...finish),
    longestSessionStallMs: Math.max(...stall),
  };
}

/**
 * Self time by where the code lives: the xterm chunk, the app chunk (React, the
 * IPC channel and the app), scripts Tauri evaluates to deliver channel messages
 * (no URL), and the engine's own entries (GC, idle).
 */
function profileSummary(profile, window = null) {
  const nodes = new Map(profile.nodes.map((n) => [n.id, n]));
  const self = new Map();
  // `window` is [from, to] in µs after the profile started: only those samples.
  let at = 0;
  profile.samples.forEach((id, i) => {
    at += profile.timeDeltas[i] ?? 0;
    if (window && (at < window[0] || at > window[1])) return;
    self.set(id, (self.get(id) ?? 0) + (profile.timeDeltas[i] ?? 0));
  });
  const groups = {};
  const functions = {};
  for (const [id, us] of self) {
    const { callFrame: f } = nodes.get(id);
    const file = f.url.split('/').pop() ?? '';
    const group = f.url
      ? file.startsWith('terminal-')
        ? 'xterm'
        : file.startsWith('index-')
          ? 'app (React, IPC, app code)'
          : file
      : f.functionName.startsWith('(')
        ? f.functionName
        : 'no URL (Tauri message delivery)';
    groups[group] = (groups[group] ?? 0) + us / 1000;
    const key = `${group} | ${f.functionName || '(anonymous)'}:${f.lineNumber}:${f.columnNumber}`;
    functions[key] = (functions[key] ?? 0) + us / 1000;
  }
  const total = Object.values(groups).reduce((a, b) => a + b, 0);
  const top = (o, n) =>
    Object.entries(o)
      .sort((a, b) => b[1] - a[1])
      .slice(0, n)
      .map(
        ([k, ms]) =>
          `${(ms / 1000).toFixed(2)} s ${((100 * ms) / total).toFixed(1)}% ${k}`,
      );
  return {
    totalS: total / 1000,
    groups: top(groups, 12),
    functions: top(functions, 25),
  };
}

async function once(run, profile, prime = false) {
  const port = basePort + run;
  const result = path.join(root, 'test-results', `targets-${Date.now()}`);
  const data = path.join(result, 'appdata');
  await mkdir(data, { recursive: true });
  // The prompt checks above read text from the DOM renderer's rows, which WebGL
  // does not fill. So the app starts with GPU rendering off, and the flood turns
  // it on (unless --no-gpu) once the sessions are open.
  await writeFile(
    path.join(data, 'settings.json'),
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
  const started = performance.now();
  const app = spawn(executable, [], {
    cwd: root,
    windowsHide: true,
    stdio: 'ignore',
    env: {
      ...process.env,
      APPDATA: data,
      OLUZA_SHELL_TEST_DATA_DIR: data,
      // English, so the accessible names the checks use stay the same.
      OLUZA_SHELL_LANG: 'en',
      WEBVIEW2_USER_DATA_FOLDER: profile,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
    },
  });
  let browser;
  try {
    await waitFor(async () => {
      if (app.exitCode !== null)
        throw new Error('the app exited; was it built with isolated-data?');
      return (await fetch(`http://127.0.0.1:${port}/json/version`)).ok;
    }, 'WebView2 debug endpoint');
    browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
    const endpointMs = performance.now() - started;
    let view = await webview(browser);
    await waitFor(() => promptDrawn(view), 'first prompt');
    const startupMs = performance.now() - started;
    const page = await view.evaluate(() => {
      const [nav] = performance.getEntriesByType('navigation');
      return {
        pageAgeMs: performance.now(),
        domReadyMs: nav.domContentLoadedEventEnd,
      };
    });
    const timeline = {
      endpointMs,
      pageStartMs: startupMs - page.pageAgeMs,
      domReadyMs: startupMs - page.pageAgeMs + page.domReadyMs,
    };
    if (!(await readdir(data)).length)
      throw new Error(
        'The app ignored its data folder. Build it with --features isolated-data.',
      );
    await browser.close();
    browser = null;
    if (prime) {
      app.kill();
      return startupMs;
    }
    await sleep(idleSeconds * 1000);
    const memory = memoryOf(app.pid);
    browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
    view = await webview(browser);
    const ids = await openSessions(view);
    await sleep(1000);
    if (!noGpu) {
      // Through the page, since a direct save_settings call leaves the page's
      // copy of the settings as it was and WebGL would never load.
      await view
        .getByRole('button', { name: 'Settings & Security', exact: true })
        .click();
      await view
        .getByRole('switch', { name: 'GPU-accelerated rendering', exact: true })
        .click();
      await view.getByRole('button', { name: 'Terminal', exact: true }).click();
      await waitFor(
        () =>
          view.evaluate(
            () =>
              !!document.querySelector(
                '.terminal-slot:not(.slot-hidden) canvas',
              ),
          ),
        'WebGL canvas',
      );
      await sleep(1000);
    }
    const pageErrors = [];
    view.on('pageerror', (error) =>
      pageErrors.push(String(error.stack ?? error).slice(0, 600)),
    );
    view.on('console', (message) => {
      if (message.type() === 'error')
        pageErrors.push(`console: ${message.text().slice(0, 600)}`);
    });
    const cdp = profileOut ? await view.context().newCDPSession(view) : null;
    if (cdp) {
      await cdp.send('Profiler.enable');
      await cdp.send('Profiler.setSamplingInterval', { interval: 500 });
      await cdp.send('Profiler.start');
    }
    // The page's clock when the profile started, to find the gap in it.
    const profiledAt = cdp ? await view.evaluate(() => performance.now()) : 0;
    let flooded;
    try {
      flooded = await flood(view, ids, path.join(result, 'flood'));
    } catch (error) {
      if (pageErrors.length)
        console.log(`  run ${run} page errors:\n${pageErrors.join('\n')}`);
      throw error;
    }
    if (cdp) {
      const { profile } = await cdp.send('Profiler.stop');
      if (flooded.floodFrameGapMs > LIMITS.frameGapMs) {
        const file = path
          .resolve(root, profileOut)
          .replace(/\.json$/, `-run-${run}.json`);
        await writeFile(file, JSON.stringify(profile));
        console.log(
          `  run ${run}: frame gap ${Math.round(flooded.floodFrameGapMs)} ms, profile ${file}`,
        );
        const from = (flooded.floodFrameGapAt - profiledAt) * 1000;
        console.log(
          JSON.stringify(
            {
              gap: profileSummary(profile, [
                from,
                from + flooded.floodFrameGapMs * 1000,
              ]),
              flood: profileSummary(profile),
            },
            null,
            2,
          ),
        );
      }
    }
    if (pageErrors.length) flooded.pageErrors = pageErrors;
    const sample = {
      bench: 'targets',
      startupMs,
      ...timeline,
      idleSeconds,
      appIdleMiB: memory.app / 2 ** 20,
      treeIdleMiB: memory.tree / 2 ** 20,
      processes: memory.processes,
      ...flooded,
    };
    console.log(
      `  run ${run}: ${JSON.stringify({ ...sample, processes: undefined })}`,
    );
    await view
      .getByRole('button', { name: 'Close window', exact: true })
      .click();
    await view
      .getByRole('dialog', { name: 'Close your workspace?' })
      .getByRole('button', { name: 'Close workspace', exact: true })
      .click({ timeout: 3000 })
      .catch(() => {});
    await waitFor(() => app.exitCode !== null, 'app exit', 20000).catch(
      () => {},
    );
    return sample;
  } finally {
    await browser?.close().catch(() => {});
    if (app.exitCode === null) app.kill();
    // Let the old WebView2 go away before the next run starts.
    await waitFor(
      async () =>
        !(await fetch(`http://127.0.0.1:${port}/json/version`).catch(
          () => null,
        )),
      'old WebView2 to exit',
      15000,
      250,
    ).catch(() => {});
  }
}

const orphans = execFileSync(
  'powershell.exe',
  [
    '-NoProfile',
    '-ExecutionPolicy',
    'Bypass',
    '-File',
    path.join(root, 'scripts', 'end-orphan-consoles.ps1'),
  ],
  { encoding: 'utf8' },
).trim();
console.log(orphans);

const profile = path.join(
  root,
  'test-results',
  `targets-webview-${Date.now()}`,
);
const coldStartMs = await once(0, profile, true);
await sleep(2000);
const samples = [];
const failures = [];
for (let run = 1; run <= runs; run++) {
  try {
    samples.push(await once(run, profile));
  } catch (error) {
    console.log(`  run ${run} failed: ${error.message}`);
    failures.push({ run, error: error.message });
  }
}
if (!samples.length) throw new Error('every run failed');
console.log(`failed runs: ${failures.length} of ${runs}`);
const summary = summarize(samples.map(({ pageErrors, ...s }) => s));
summary.failures = failures;
summary.coldStartMs = coldStartMs;
summary.orphansEndedBefore = Number(orphans.match(/hosts: (\d+)/)?.[1] ?? 0);
console.log(
  JSON.stringify(
    {
      coldStartMs,
      startupMs: summary.startupMs,
      endpointMs: summary.endpointMs,
      pageStartMs: summary.pageStartMs,
      domReadyMs: summary.domReadyMs,
      appIdleMiB: summary.appIdleMiB,
      treeIdleMiB: summary.treeIdleMiB,
      floodFrameGapMs: summary.floodFrameGapMs,
      worstFrameGapMs: Math.max(...samples.map((s) => s.floodFrameGapMs)),
      fastestSessionMs: summary.fastestSessionMs,
      slowestSessionMs: summary.slowestSessionMs,
      longestSessionStallMs: summary.longestSessionStallMs,
      met: {
        startup: summary.startupMs < LIMITS.startupMs,
        idleMemory: summary.appIdleMiB < LIMITS.appIdleMiB,
        floodFrameGap: summary.floodFrameGapMs < LIMITS.frameGapMs,
      },
    },
    null,
    2,
  ),
);
if (out) {
  const file = path.resolve(root, out);
  await mkdir(path.dirname(file), { recursive: true });
  const existing = await readFile(file, 'utf8')
    .then(JSON.parse)
    .catch(() => ({}));
  await writeFile(
    file,
    `${JSON.stringify({ ...existing, targets: summary }, null, 2)}\n`,
  );
}
