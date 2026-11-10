# Benchmarks

Measured on the development machine: Windows 11 x64 (10.0.26200), 6 logical CPUs, 24 GB RAM, Rust 1.95 MSVC debug builds, Node 24. Every figure is the median of 3 runs. The raw samples are in the JSON files next to this one.

- `npm run bench:core` runs the `#[ignore]` tests in `src-tauri/src/engine/bench.rs` (no UI):
  - **throughput**: a project session runs PowerShell, which writes 100 MiB as 1 KiB lines (1,600 writes of 64 lines) and then an end marker. The time runs from `Engine::spawn` until the marker has gone through the engine's output path (output buffer and event sink). The engine receives about 109 MiB, because the console adds VT sequences.
  - **spawn**: 20 interactive PowerShell sessions started one after another. *Outside the job* is the shell's age (from its kernel creation stamp, `GetProcessTimes`) at the moment it joined its Job Object. This is how long it could run uncontained.
  - **orphans**: a helper copy of the test binary opens and closes 50 sessions, each closed 0–900 ms after it started, then exits normally. Afterwards the bench counts every `conhost.exe` / `OpenConsole.exe` that is still a child of the helper or whose parent is gone. A parent created after the host counts as gone, because PIDs are reused. Leftovers are counted, then ended. The spawn bench counts its own leftovers the same way.
- `npm run bench:ui` starts the debug app the way `smoke-desktop.mjs` does: isolated data folder, WebView2 debugging endpoint, and Vite started if it is not running. It then types the same 100 MiB command into the visible terminal. An injected `requestAnimationFrame` probe records the longest gap between frames, and the time when the end marker first appears in xterm's rows. A PowerShell sampler reads the working set and CPU time of the app process and of its whole tree (WebView2, shell, console host) every 250 ms.

Run either one with `--out docs/bench/<file>.json` to record results, and use `node scripts/bench-table.mjs <before.json> [<after.json>]` to print the table below.

## Baseline: v0.2.1 (portable-pty, JSON number-array events)

| Median of 3 runs | baseline-v0.2.1 |
| --- | --- |
| Engine: 100 MiB printed, until the last byte | 23.2 s |
| Engine: throughput | 4.73 MiB/s |
| 20 sessions started in a row | 512 ms |
| Mean time a shell ran outside its job | 2.45 ms |
| Worst time a shell ran outside its job | 9.42 ms |
| Console hosts left by the 20-session start | 3 |
| Console hosts left after 50 quick sessions | 1 |
| UI: 100 MiB printed, until the last byte is rendered | 48.9 s |
| UI: longest gap between animation frames | 53.9 ms |
| UI: app process peak working set | 502 MiB |
| UI: whole tree peak working set | 2,639 MiB |
| UI: app process CPU (share of the machine) | 28.3 % |
| UI: whole tree CPU (share of the machine) | 80.3 % |

Notes on the baseline:

- **Orphans need a quick close.** Sessions closed after their first prompt leave nothing behind. Sessions closed within a few hundred milliseconds of starting sometimes leave a WezTerm `OpenConsole.exe` (portable-pty loads `C:\Program Files\WezTerm\conpty.dll` from PATH). Each one keeps using a full core after its parent exits. Three `test:core` tests do exactly this (`normal_sessions_are_contained_in_a_job`, `closing_a_running_project_still_records_an_exit_code_in_its_log`, `two_starts_of_the_same_project_at_once_start_it_exactly_once`), which is why every test run left orphans behind.
- **Leftovers distort every other number.** The first attempts ran with 5–8 orphans on the machine, and the engine throughput then took 38–45 s instead of 23 s. The UI flood of 5 MiB took 157 s instead of 6 s. The benches now end their own leftovers, and the runs above were taken with none on the machine.
- One of the three UI runs had a 225 ms frame gap; the median is 54 ms.

## v0.2.2 against the baseline

Same machine, same commands. v0.2.2 runs sessions on the kernel32 pseudo console, starts shells inside their job, and streams output as raw bytes through per-session channels with batching and flow control. The baseline has no monitor figure, because the bench was added in 0.2.2.

| Median of 3 runs | baseline-v0.2.1 | v0.2.2 | Change |
| --- | --- | --- | --- |
| Engine: 100 MiB printed, until the last byte | 23.2 s | 19.4 s | -16% |
| Engine: throughput | 4.73 MiB/s | 5.65 MiB/s | +20% |
| 20 sessions started in a row | 512 ms | 191 ms | -63% |
| Mean time a shell ran outside its job | 2.45 ms | 0 ms | -100% |
| Worst time a shell ran outside its job | 9.42 ms | 0 ms | -100% |
| Console hosts left by the 20-session start | 3 | 0 | -100% |
| Console hosts left after 50 quick sessions | 1 | 0 | -100% |
| UI: 100 MiB printed, until the last byte is rendered | 48.9 s | 23 s | -53% |
| UI: longest gap between animation frames | 53.9 ms | 18.8 ms | -65% |
| UI: app process peak working set | 502 MiB | 39.6 MiB | -92% |
| UI: whole tree peak working set | 2,639 MiB | 845 MiB | -68% |
| UI: app process CPU (share of the machine) | 28.3 % | 10.3 % | -63% |
| UI: whole tree CPU (share of the machine) | 80.3 % | 42.5 % | -47% |
| Monitor CPU with 10 projects (share of the machine) | — | 0.13 % | — |

- **Release targets.** Zero console hosts left after 50 sessions (0 in each of the 3 runs). Zero time outside the job at start-up: shells are members from creation (`PROC_THREAD_ATTRIBUTE_JOB_LIST`). The 100 MiB print is faster: 16% in the engine, and 53% to the last rendered byte in the UI. The longest frame gap during the flood is 18.8 ms, against a limit of 200 ms.
- **Monitor.** With 10 projects running (each a PowerShell plus a `ping` child), sampling every 2 s takes 0.13% of the machine's CPU. Refreshing every process in the system at the same rate, as 0.2.1 did, takes 0.17%. The 0.4 target is under 2%. These are debug builds.
- **Monitor in 0.4.0.** The bench now runs the monitor's real loop, a tick every second that takes a full sample every 2 s and the port check in between, with every project holding a listening port: 0.065–0.078% of the machine ([data](v0.4.0.json)).
- In the UI flood the frontend now keeps up with the shell, and the engine pauses the shell when xterm falls more than 1 MiB behind. So the app process stays at about 40 MiB instead of queuing the whole flood in memory (502 MiB) and in WebView2 (2.6 GiB tree).

## The 0.4.0 throughput drop was noise

The recorded medians fell 8% from v0.3.0 to v0.4.0 (5.39 to 4.94 MiB/s). Those runs were made at different times, so the test binaries of both tags were built with the same toolchain and run in turn on the same machine, on an idle system with no orphans. Each did 10 runs, half with v0.3.0 first in each pair and half with v0.4.0 first.

| Throughput bench, debug build, 10 runs | Median | Lowest | Highest |
| --- | --- | --- | --- |
| v0.3.0 | 4.78 MiB/s | 4.52 | 5.02 |
| v0.4.0 | 4.87 MiB/s | 4.59 | 5.02 |

- **No regression, so nothing to bisect.** The endpoints don't differ, and v0.4.0 has the higher median. The intermediate commits were not run.
- **The code agrees.** `engine/output.rs` and `engine/process.rs` are unchanged between the tags, and this bench doesn't start the monitor, ports or alerts added in 0.4.0.
- **Read small changes with care.** The same binary varies by about 10% between runs, and the first of a pair tends to run faster. A difference under 10% between two recorded files means nothing unless the builds are alternated like this. Figures from different days aren't comparable either: v0.3.0 measures 4.78 MiB/s here against its recorded 5.39.

## The 1.8.0 spawn time was noise

The 1.8.0 release recorded 20 sessions spawning in 599 ms ([data](v1.8.0-core.json)), against 204 ms for v1.7.0 ([data](v1.7.0-core.json)). The spawn bench was run again on 2026-11-10, three times at the `v1.8.0` tag and three times at part A of milestone 1.9 (dabe1db), each time as `bench:core --filter bench_spawn` with 3 runs, on an idle machine.

| Spawn bench, 20 sessions | Run 1 | Run 2 | Run 3 |
| --- | --- | --- | --- |
| v1.7.0 (recorded) | 204 ms | | |
| v1.8.0 | 188 ms | 192 ms | 195 ms |
| 1.9 part A | 203 ms | 195 ms | 199 ms |

- **No regression, so nothing to bisect.** Every run is within 10% of v1.7.0, and v1.8.0 is the faster of the two. The 599 ms figure was noise: its slowest single session took 117 ms against 21 ms for v1.7.0, so something else on the machine held up that release run.
- **Single runs still vary.** One run of 3 reached 238 ms, so compare medians of several runs, as above.

## 1.0 targets

`npm run bench:targets` (`scripts/measure-startup.mjs`) measures an optimized build after ending orphaned console hosts with `scripts/end-orphan-consoles.ps1`. Build it first with `npx tauri build --no-bundle --features isolated-data`: that feature lets an optimized build use `OLUZA_SHELL_TEST_DATA_DIR`, so the run keeps away from the user's data and can sit beside their open copy. Shipped builds don't have it, and `npm run release` rebuilds without it. Every figure is the median of 3 runs ([data](v1.0-targets.json)), with no orphans on the machine.

| Target | Limit | Result | Met |
| --- | --- | --- | --- |
| Start to first usable prompt | under 1.5 s | 1.19 s (1.11–1.37) | Yes |
| App process working set after 60 s idle | under 150 MiB | 31.7 MiB | Yes |
| 10 sessions flooding at once: longest UI frame gap | under 200 ms | 167 ms (worst run 184 ms) | Yes |
| 10 sessions flooding at once: no session starves | every session finishes, none far behind | all finished; slowest 15.1 s, fastest 12.4 s | Yes |

- **Start-up** runs from launching the executable until the prompt is drawn in the visible terminal. The WebView page starts at about 490 ms, and its DOM is ready at about 590 ms. The rest is mostly the session and shell starting. The first launch on a new WebView2 profile took 1.18 s. A 1.86 s launch was seen once, in a trial right after a build, so a cold disk cache can miss the limit.
- **Whole tree after 60 s idle:** 473 MiB, with WebView2 and the first shell included. This has no limit.
- **The flood** prints 10 MiB per session, 100 MiB in all. Each shell stamps a file after every MiB, so measuring adds no IPC load. The longest gap between two stamps of any session was 3.4 s (worst run 3.6 s), about twice the average of 1.4 s per MiB.
- **The UI is slow during the flood, though within the limit.** The worst run came within 16 ms of the frame-gap limit, and the page drew about 180 frames in 15 s, or 12 per second.
- **Conditions.** The WebView2 debugging port was open, as every run needs it. This PowerShell has no user profile, so a slow profile adds its own time to the start-up figure. No fix was needed, because no target was missed.

## 1.3: frame rate of the 10-session flood

The 1.3 target is 30 frames per second on average during the 10-session flood. It is **not met**: 29.2 fps on average over 3 runs (30.9, 32.4, 24.2), up from 10.6. The longest frame gap was 117 ms in two runs and 1.43 s once.

- **WebGL was never on in the earlier flood runs.** The bench turned it on with a direct `save_settings` call. That call doesn't tell the page, so the page kept the DOM renderer. The bench now switches it on in Settings and waits for the WebGL canvas. `--profile file.json` records the page's CPU during the first run's flood.
- **Cause: hidden panels.** A profile of the flood showed 26% of the main thread in the DOM renderer's character measurement, all from sessions in hidden panels. Every scroll makes xterm refresh the selection, and that redraws every row, even while the panel is hidden. Hidden slots used `display: none`, where a character measures 0 px. A width of 0 is never cached, so each cell forced the page to lay out again.
- **Fix:** hidden slots now use `content-visibility: hidden`. They are still unpainted, can't take focus and are left out of the accessibility tree, but characters measure normally and the widths are cached. That cut xterm's share of the flood from 7.9 s to 2.9 s.
- **Larger output frames:** the engine sends a batch at 256 KiB instead of 64 KiB, because every frame costs the page an IPC round trip. Delivering the channel messages was 20% of the main thread.
- **The flood stall comes with WebGL.** Three runs of each setup, with stamps per session: WebGL on with 256 KiB frames stalled one session for 16.9 s and 7 s in two of three runs, with one frame gap of 550 ms. WebGL on with 64 KiB frames left one session that never wrote its first MiB, so the run timed out after 10 minutes. WebGL off had no stall in six runs, three of them with the same Settings round trip the WebGL runs make: the longest stamp gap was 4.4 s and the longest frame gap 183 ms. The frame size made no difference. The stalls hit a different session each time, always in the first 2 MiB, while the page kept drawing, so the shell was held back and not the page. The exact path from WebGL to the held session isn't found yet.
- **Fix:** WebGL is off by default. Settings version 8 turns it off in older files, and it can still be turned on in Settings. WebGL off reached 34–40 fps in the 3 runs without the round trip, and 13–37 fps in the 3 with it. Frame rate varies widely between runs on this machine, with any setup.
- **Tried and dropped:** holding a hidden session's output and writing it in 1 MiB pieces when the page is idle. The frame rate didn't change (30.4 fps on average with it, 29.2 without, both within run-to-run spread), and the sessions finished later (slowest 15–18 s against 14–14.5 s).
- **What's left:** Tauri's channel delivery and the browser's own work ("program" in the profile) now take most of the main thread, and xterm takes only 13%. Getting above 30 fps reliably needs fewer IPC messages, for example one channel shared by all sessions.

## 1.4: flood stalls

The same 10-session flood of 100 MiB, after the 1.4 tab groups, with `--idle 1`. `--profile` now records every run and keeps the profile of any run with a frame gap over 200 ms, with a summary of only the samples inside the longest gap. Page errors are recorded, and a session whose stamps don't move for 60 s (`--stall`) ends that run as stalled instead of waiting 10 minutes ([data](v1.4-flood.json)).

| Run | WebGL off: frame gap | fps | slowest session | longest stamp gap | WebGL on: frame gap | fps | slowest session | longest stamp gap |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | **2034 ms** | 31.8 | 24.2 s | 5.0 s | 117 ms | 43.5 | 18.4 s | 2.9 s |
| 2 | 117 ms | 43.2 | 25.6 s | 4.1 s | 117 ms | 39.0 | 17.8 s | 2.6 s |
| 3 | 133 ms | 36.0 | 25.2 s | 4.2 s | 133 ms | 47.7 | 15.1 s | 6.5 s |
| 4 | (no flood) | | | | 117 ms | 37.0 | 17.1 s | 4.0 s |
| 5 | 119 ms | 35.3 | 19.4 s | 2.9 s | **1233 ms** | 39.7 | 16.6 s | 5.9 s |
| 6 | | | | | 117 ms | 39.3 | 17.2 s | 6.1 s |

- **WebGL off, the 2 s gap is outside the app.** The profile has one sample that covers 3.07 s, longer than the gap itself. The sampler never ran in that time, so the whole page process was not scheduled; a page busy with its own work, even native work or GC, is still sampled. The rest of the gap was garbage collection (0.5 s), and the app and xterm together took under 2%. Nothing in the app causes it, so nothing was changed.
- **WebGL on, the 1.2 s gap is mostly garbage collection** (0.78 s, 63%), plus a 372 ms hole in the samples like the one above, Tauri's message delivery (15%) and xterm (7%).
- **WebGL on had no stall in 6 runs.** Every session finished, the slowest in 18.4 s. No page errors were recorded. In 1.3, two of three runs stalled a session for 7–17 s or for good. No change in this part targeted the stall, and the exact cause was never found, so it is not known which 1.4 change, if any, removed it. WebGL stays off by default and marked experimental, and its Settings note says it may stop output under heavy load.
- **A risk that stays:** in xterm 6.0.0, if parsing one written chunk throws, the write queue stops for good. Later writes don't restart it, so their callbacks never run, the page never acknowledges, and the engine holds the shell at the 1 MiB high watermark. That would look exactly like the 1.3 stall. It didn't happen in these runs. **Safety net (1.4.0):** a per-terminal watchdog (`src/watchdog.ts`) acknowledges the queued output when writes wait 5 s of visible time with no callback, so the shell is never held; it logs the stall once to diagnostics with the last page error, and offers "Output stopped — Reset terminal", which makes a new xterm from the session's history.
- **WebGL off run 4 never flooded:** the fourth `Ctrl+Shift+T` didn't open a session within 30 s. The bench now records such a run as failed and carries on. **Cause: the bench.** Its prompt check reads the first visible terminal, which already shows a prompt, so it pressed again as soon as the back end listed the new session, while the page was still finishing it and ignoring the shortcut. The bench now presses again if no session appears within 5 s.
