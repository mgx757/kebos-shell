# Windows verification — OLUZA Shell 0.2.0

Verified on 27 October 2026 on Windows 11 x64 (10.0.26200), Rust 1.95 MSVC, Node 22, 6 logical CPUs.

## What changed

1. **Job Objects.** Every session runs in its own Job Object (`KILL_ON_JOB_CLOSE`), held inside the engine's `Process`. Stop terminates the job and waits up to 5 s; `taskkill /T` is only a fallback and the path taken is written as a dim line in the output. All `unsafe` is in `src-tauri/src/job.rs` with `OwnedHandle` RAII.
2. **Whole-tree metrics.** CPU (change in job CPU time over wall time and logical CPUs), memory (sum over the job's PIDs) and a Processes count per project.
3. **Saved project logs.** `logs/<projectId>/<UTC>-<sessionId>.log` + `.json`, bounded queue and one writer thread per run, 20 MiB per run, 20 runs / 200 MiB per project, interrupted-run recovery at start, three new commands, run picker and replay in the Logs dialog. Interactive terminals are never saved.
4. **Restart on failure.** `Project.restart` (`never` | `on-failure`), explicit stop reason, 1/2/4 s backoff, give up after three, cards show "Restarting in Ns" / "Stopped after 3 failed restarts".

Bugs found by the new tests and fixed during the work: a pseudo-console close that could wait on itself (stalls of 60–99 s; `Process::drop` now ends the job and closes the console on its own thread, the reader keeps draining, and `shutdown()` waits for pending closes); a sampling-order bug that counted a new child but not its memory; and saved runs closed by Restart showing no exit code.

## Verification

| Check                             | Result and evidence                                                                                                                                                                  |
| --------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `npm run build`, `npm run check`  | Passed on the 0.2.0 sources                                                                                                                                                          |
| `cargo clippy -- -D warnings`     | Passed (`--all-targets`), zero `#[allow]` attributes in `src-tauri/src`                                                                                                              |
| `npm run test:core`               | 39 passed, 0 failed, in 3 consecutive runs after the last code change (about 20 s each when the machine was idle). See "Flakiness" below                                              |
| Native UI smoke (`test:desktop`)  | Passed on the final build. New checks: Processes count on the card, past run picked and replayed after a restart, log folder removed with the project, restart waiting and gave-up ([report](native-smoke-report-v0.2.0.json)) |
| Screenshot inspection             | [Project card](screenshots/projects-v0.2.0.png), [saved run replay](screenshots/project-logs-past-v0.2.0.png), [restart waiting](screenshots/restart-waiting-v0.2.0.png), [gave up](screenshots/restart-gave-up-v0.2.0.png) viewed by eye; text legible, nothing clipped. "Processes" wraps to a second row of the facts on the narrow card |
| `npm run release`                 | Passed; `OLUZA Shell_0.2.0_x64-setup.exe` (1.96 MiB)                                                                                                                                 |
| Packaged app smoke (`test:release`) | Passed with Vite stopped ([report](release-smoke-report-v0.2.0.json))                                                                                                              |

## Crash containment

Test `killing_the_app_process_ends_shell_and_grandchild`. The test binary starts a copy of itself that runs a real `Engine` with a project whose PowerShell starts a hidden detached PowerShell grandchild. The parent waits until both PIDs exist, then calls `TerminateProcess` on the copy: no `Drop`, no `shutdown()`, no cleanup code runs. It asserts that the shell and the grandchild are both gone within 8 s. Passed in every run. This simulates a crash or End Task; a real fault in the Tauri app was not induced. Related tests: Stop ends a detached grandchild; dropping the Engine without `shutdown()` ends it; an already-exited grandchild does not make Stop fail; normal sessions report `containment == "job"`.

## Start-up race window

portable-pty cannot create a child suspended, so the shell can run briefly before it joins the job; a descendant snapshot adopts anything it started in that gap. Measured as the worst of 5 whole `spawn()` calls including openpty, process creation and containment: 34 ms, 83 ms, 50 ms and 80 ms in four separate runs (machine load varied). The unprotected gap is a small part of that and could not be isolated. A child created and orphaned inside the snapshot gap itself could still escape; that was not observed.

## Flakiness and an environmental finding

- `powershell_interactive_conpty_lifecycle` failed once and a full run took 93 s while the machine was at 100% CPU. The cause was about ten orphaned `OpenConsole.exe` processes (see below) each using about one core. It passed 3/3 after they were ended.
- **Not fixed:** on this machine portable-pty loads WezTerm's `conpty.dll`/`OpenConsole.exe` from `PATH`. Closing a session within about a second of starting it (four tests do this) left an `OpenConsole.exe` with a dead parent, busy at about one core. Identified by PID and parent before ending; the shell and its descendants were gone each time. A hard kill of the app (the crash test) left none. The host is not in the shell's job. Orphans from earlier in the session (09:41–13:47) were also ended after confirming their parents were dead.

## Not run / limits

- **`npm run test:admin` was not run.** It opens real UAC prompts. Containment of elevated sessions rests on the broker using the same `Engine::spawn`, so each elevated session gets its own job there; this is unverified. The app side cannot query an elevated session's job, so elevated project metrics (not offered today) would fall back to the main process.
- **"Interrupted" was not seen in the UI.** Marking at start-up is unit tested (`startup_marks_unfinished_runs_interrupted`) and `endedAt: null` handling is in the dialog, but no real app was killed during a project run. Manual step: end `oluza-shell.exe` in Task Manager while a project runs, restart the app and open Logs.
- CPU% was not cross-checked against Task Manager. Elevated and non-job sessions fall back to main-process metrics.
- The installer was built, not installed. Executable and installer are unsigned. No remote exists, so CI has not run.
- No independent security audit; a Job Object is cleanup, not a sandbox.

## Evidence

- [Native UI report](native-smoke-report-v0.2.0.json) · [Packaged release report](release-smoke-report-v0.2.0.json)
- SHA-256 hashes of the distribution files are in `release/SHA256SUMS.txt` (not committed; `release/` is ignored).
