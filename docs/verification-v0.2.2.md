# Windows verification: OLUZA Shell 0.2.2

Verified on 31 October 2026 on Windows 11 x64 (10.0.26200), Rust 1.95 MSVC (toolchain on D:, `CARGO_HOME=D:\dev\.cargo`, `RUSTUP_HOME=D:\dev\.rustup`), Node 24, 6 logical CPUs, 24 GB RAM. WezTerm is installed, and `C:\Program Files\WezTerm` is on `PATH`.

0.2.2 has no user-facing features. Every message text and accessible name is unchanged.

## What changed

1. **Benchmarks first** (`238d962`). `npm run bench:core` runs engine benches marked `#[ignore]` (100 MiB throughput, 20 spawns, 50 quick open/close cycles) and `npm run bench:ui` floods the visible terminal of the debug app. The v0.2.1 baseline was recorded before any other change. The legacy containment step was instrumented to record how long the shell had been running when it joined its job, using the kernel creation stamp from `GetProcessTimes`.
2. **Own pseudo-console layer** (`902d7c8`). `src-tauri/src/pty/` holds the `PtyBackend` trait (spawn, reader, writer, resize, PID, close by drop), the default `WinPty`, and the 0.2.1 portable-pty code moved unchanged into `LegacyPty` (`OLUZA_SHELL_PTY=legacy`, `TODO(0.3)` to remove). WinPty imports `CreatePseudoConsole`, `ResizePseudoConsole` and `ClosePseudoConsole` from kernel32, and starts the shell with `CreateProcessW` + `STARTUPINFOEXW`, holding `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE` and `PROC_THREAD_ATTRIBUTE_JOB_LIST`. If the job list is refused, it falls back to `CREATE_SUSPENDED`, assign, then `ResumeThread`. The ToolHelp adoption step remains in the legacy backend only. The command line and environment block are built explicitly. CI runs the core tests on both backends.
3. **Wait without polling** (`40868b5`). The wait thread blocks in `WaitForMultipleObjects(INFINITE)` on its own duplicate of the process handle and on a wake event that the session sets when it is dropped.
4. **Raw-byte output channels** (`4ea3b05`). `attach_output(id, channel)` sends the history, then coalesced frames: an 8-byte little-endian sequence number, then raw bytes. Frames are flushed 8 ms after the first waiting byte, or at 64 KiB. While a channel is attached, the frontend acknowledges every ~256 KiB from xterm's write callback, and the reader stops reading the pseudo console above 1 MiB unacknowledged until it falls under 256 KiB. The global `terminal-output` event and the `number[]` types are gone. `get_output` returns a raw frame too.
5. **Lighter monitor** (`c34a86a`). Each sample refreshes only PIDs in running project jobs plus global CPU and memory, and counts processes with `K32EnumProcesses`. It samples every 2 s while visible and every 10 s while hidden (`set_monitor_active`, driven by `visibilitychange`).
6. **Test fix** (`35b3275`). See [Test edits](#test-edits-and-why).

## Release targets

| Target | Result |
| --- | --- |
| Zero orphaned console hosts after 50 sessions | **Met.** 0 in each of 3 runs (baseline: 1 per run, plus 2–3 from the 20-session bench). `winpty_leaves_no_console_host_after_50_quick_sessions` asserts it in every `test:core` run |
| Zero time outside the job at start-up | **Met.** Every session in the spawn bench reports 0 (`start=JobList`; baseline: mean 2.45 ms, worst 9.42 ms). `the_job_list_makes_a_process_a_member_before_its_first_instruction` checks membership while the process is still suspended, before its first instruction |
| 100 MiB print faster than the baseline | **Met.** Engine: 23.2 s → 19.4 s (**16% faster**). UI, to the last rendered byte: 48.9 s → 23.0 s (**53% faster**) |
| Longest UI frame gap during the flood under 200 ms | **Met.** 18.8 ms (baseline median 53.9 ms, worst baseline run 224.7 ms) |

## Benchmarks (median of 3 runs; details in [docs/bench](bench/README.md))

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

The monitor uses 0.13% of the machine with 10 projects running (debug build); the 0.4 target is under 2%. Refreshing every process at the same rate, as 0.2.1 did, measured 0.17%.

## Verification

| Check | Result and evidence |
| --- | --- |
| `npm run build`, `npm run check` | Passed on the final sources (0.2.2) |
| `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` | Passed. No new `#[allow]`; `unwrap`/`expect` appear only in test modules |
| `npm run test:core` on WinPty | **76 passed**, 0 failed, 3 consecutive runs (59 s each) after the test fix. Before the fix, one of 3 runs failed in the new flow-control test (see below) |
| `npm run test:core` with `OLUZA_SHELL_PTY=legacy` | 76 passed (105 s). As expected, the run left 6 WezTerm `OpenConsole.exe` orphans, which were then ended |
| `npm run test:unit` | 5 passed |
| Native UI smoke (`test:desktop`) | Passed on WinPty, including the new check that a 5 MiB burst shows its last line in the visible terminal ([report](native-smoke-report-v0.2.2.json)). The run was on the final code before the version bump and the test-only fix |
| Screenshot inspection | Inspected by eye: four panels ([burst end visible](screenshots/terminal-burst-v0.2.2.png)), project card with whole-tree metrics and a process count of 360, logs replay of a past run, and Settings all render as in 0.2.1. In both 0.2.1 and 0.2.2 screenshots, PowerShell 03 shows only a cursor because the screenshot is taken before its first prompt |
| `npm run release` | Passed; `OLUZA Shell_0.2.2_x64-setup.exe` (2.06 MiB) |
| Packaged app smoke (`test:release`) | Passed with Vite stopped; the status bar reads v0.2.2 ([report](release-smoke-report-v0.2.2.json), [screenshot](screenshots/release-terminal-v0.2.2.png)) |
| `bench:core`, `bench:ui` | Baseline and 0.2.2, 3 runs each ([baseline](bench/baseline-v0.2.1.json), [0.2.2](bench/v0.2.2.json)) |

## Proved on this machine (not taken from memory)

- **`PROC_THREAD_ATTRIBUTE_JOB_LIST` works on 10.0.26200** together with the pseudo console. A process created suspended with the attribute is already a member of the job (`IsProcessInJob`) before its first instruction. The diagnostics log shows `start=JobList outside_job_us=0` for every session. The suspended fallback is forced and tested too.
- **`PSEUDOCONSOLE_INHERIT_CURSOR` is not needed.** Without it, neither PowerShell nor cmd ever receives a cursor query (`ESC[6n`), so the `StartupCursor` reply now runs only for the legacy backend, which passes the flag.
- **Surprising:** even with no flags, the in-box pseudo console sends `ESC[?9001h` (win32-input-mode request) and `ESC[?1004h` (focus reporting) at start-up. xterm.js ignores the first. For the second, the console host consumes the focus sequences that xterm then sends. Typing, pasting and the smoke tests behave as before.
- **Invalid standard handles are still needed.** With `STARTF_USESTDHANDLES` and `INVALID_HANDLE_VALUE` handles (as portable-pty does), the shell uses the pseudo console even when the app's own stdio is redirected, as it is under `cargo test`.
- **No `conpty.dll` is ever loaded.** `a_conpty_dll_on_path_is_never_used` copies WezTerm's `conpty.dll` and `OpenConsole.exe` into a folder at the front of `PATH`. The session still works, `GetModuleHandleW("conpty.dll")` is null, and the only console host child is `conhost.exe`.
- **The console host goes away with the app.** The hard-kill test (TerminateProcess on a helper copy of the test binary) now asserts that no `conhost.exe` outlives it on WinPty; on 0.2.1 it could only report them.
- **Orphans need a quick close.** Under portable-pty, sessions closed after their first prompt left nothing behind; sessions closed within a few hundred ms of starting sometimes left WezTerm's `OpenConsole.exe`. Three existing tests do exactly that, which is why every 0.2.1 `test:core` run left orphans.
- **PIDs are reused fast enough to hide orphans.** The first orphan counter treated a host as owned when a process with its parent's PID was alive. The counter now compares creation times.

## Decisions this release made

- **Containment field.** The IPC `containment` value stays `job` / `best-effort` (it is pinned by a test and drives the "Best-effort cleanup" label). Which start path ran is recorded in the diagnostics log as `start=JobList | Suspended | AssignedAfterStart | Uncontained`, together with `outside_job_us`, rather than as a new IPC value.
- **If the suspended shell cannot be assigned to its job**, it is resumed with best-effort cleanup (shown as such in the UI), the same as 0.2.1 when a job could not be created, rather than failing the session.
- **The cmd.exe command line is now correct for quotes.** The text after `/s /c` is wrapped in one pair of quotes and never escaped. portable-pty escaped embedded quotes as `\"`, so a cmd project command such as `echo "a b"` printed `\"a b\"`. This is a behavior change for cmd projects whose command contains `"`; PowerShell command lines are byte-for-byte the same as before.
- **The elevated host always uses WinPty** and ignores `OLUZA_SHELL_PTY`. Its environment comes from the unelevated user, and the legacy backend would load a `conpty.dll` from that user's `PATH` into an elevated process.
- **`unsafe` placement.** All new pseudo-console unsafe code is in `pty/win.rs`. The new process helpers (creation time, the cheap process count, `IsProcessInJob`, thread CPU time for the bench) went into `job.rs`, which already held the containment unsafe code. The existing blocks in `admin.rs`, `security.rs` and `lib.rs` are unchanged. So "one module" holds for this release's new layer, not for the whole crate.
- **The wait thread** duplicates the process handle, so it never keeps a session alive. If duplication fails, it falls back to the old 150 ms poll.
- **Flow control applies to local sessions.** Output of elevated sessions arrives through the elevated host's pipe and is batched and streamed the same way, but it does not pause the elevated host's reader.
- **Benchmarks use debug builds,** the configuration the tests and the smoke test use, and both sides of every comparison are the same configuration.

## Test edits and why

- **Engine tests, hard-kill test.** On WinPty it now asserts that no console host outlives the killed app (it still only reports them on legacy).
- **`diagnostics/tests.rs`, `smoke-desktop.mjs`, `smoke-release.mjs`, `smoke-admin.mjs`, `measure-startup.mjs`.** `get_output` now returns one raw frame (8-byte sequence number, then the bytes) instead of a JSON list of chunks. These read the frame, decoding it inside the page where an `ArrayBuffer` cannot leave it. The checks themselves are unchanged.
- **`the_reader_pauses_at_the_high_watermark_and_resumes_on_ack`** (new in this release) failed once in its first 3 full runs, and once in 10 isolated runs. It compared the streamed and published byte counts while the shell could still print its exit sequence, so it saw 16 bytes in flight. It now waits for the shell to exit and for both counts to stay equal. 20 isolated runs and 3 full runs then passed.

New tests: quoting of awkward arguments through `CommandLineToArgvW`; the cmd `/s /c` rule; environment block order and overrides; backend selection; job membership before the first instruction; a child started on the shell's first line is in the job; the suspended fallback; a `conpty.dll` on `PATH`; no cursor query; resize reported by `$Host.UI.RawUI.WindowSize`; directories and arguments with spaces, quotes, `&|<>^%`, 项目 and Arabic on both shells; zero console hosts after 50 quick sessions; the waiter ends on close and sees exits at once; frames without gap or duplicate across attach, detach and re-attach; pause and resume at the watermarks; no throttling when detached; monitor pacing; the cheap process count.

## Not run / limits

- **`npm run test:admin` was not run.** It opens real UAC prompts and needs a human. The elevated host now runs on WinPty, so elevated sessions on the new layer are **untested end to end**. The broker's refusal to use the legacy backend is covered only by reading the code.
- **The legacy backend's `conpty.dll` behavior is unchanged on purpose.** With `OLUZA_SHELL_PTY=legacy`, orphans still appear on machines with WezTerm on `PATH`.
- **The suspended fallback runs on this machine only when forced by a test.** No Windows version that refuses `PROC_THREAD_ATTRIBUTE_JOB_LIST` was available.
- **Flow control was measured with the debug app.** Its thresholds (1 MiB / 256 KiB, 8 ms / 64 KiB) were not tuned beyond meeting the targets.
- **The single-instance focus and a real upgrade of the user's own data** were not driven by an automated test; nothing in 0.2.2 changes either.
- The installer was built, not installed. Executable and installer are unsigned.
- No independent security audit. A Job Object is cleanup, not a sandbox.

## Evidence

- [Native UI report](native-smoke-report-v0.2.2.json) · [Packaged release report](release-smoke-report-v0.2.2.json) · [Benchmarks](bench/README.md)
- SHA-256 hashes of the distribution files are in `release/SHA256SUMS.txt` (not committed; `release/` is ignored).
