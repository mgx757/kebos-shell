# Windows verification — OLUZA Shell 0.2.1

Verified on 31 October 2026 on Windows 11 x64 (10.0.26200), Rust 1.95 MSVC (toolchain on D:, `CARGO_HOME=D:\dev\.cargo`, `RUSTUP_HOME=D:\dev\.rustup`), Node 24, 6 logical CPUs.

0.2.1 is a back-end hardening release. Nothing user-visible changes except the **Open diagnostics folder** button in Settings & Security, and every message text the user sees is unchanged.

## What changed

1. **Engine split into modules** (`e1f83ad`). `engine.rs` became `engine/{mod,process,output,shells}.rs`; tests moved to `engine/tests.rs` and `logs/tests.rs` with their module paths unchanged. No behavior change.
2. **Typed models** (`99e010d`). `SessionStatus`, `Permission`, `Containment` and `RestartState` replace the strings compared across the back end. Their serde names keep the IPC JSON byte-for-byte identical to 0.2.0, and a test pins every variant. `types.ts` gains the missing `'starting'` status.
3. **Structured errors** (`ba4ef8a`). Commands reject with `{ code, message }` (`not_found`, `already_running`, `must_stop_first`, `limit_reached`, `invalid_input`, `permission_unavailable`, `uac_declined`, `storage`, `shutting_down`, `busy`, `io`). Command logic moved to `app.rs`, free of Tauri types, so every error path is tested directly. On the frontend, `errorMessage()` replaces `String(error)`; toasts show the same text as before.
4. **No unwrap, no poisoning** (`999d98b`). `parking_lot` locks replace std ones. `clippy::unwrap_used` and `clippy::expect_used` are denied at the crate root, and tests are exempted in `src-tauri/clippy.toml`. Background threads run through `threads.rs`, which catches a panic and reports it. A panicking reader or watcher ends only its own session, with a dim note in that session's output. A failed start-up shows a native message box and exits with code 1.
5. **Commands never block the async runtime; per-project locks** (`cd0075f`). Every command that can block runs on Tauri's blocking pool. Each project has its own lock, which the restart supervisor shares. Lock order: project, then store, then engine (documented at the top of `lib.rs`).
6. **Single instance and versioned storage** (`ceec46d`). A second launch focuses the existing window. `projects.json` is `{ schemaVersion: 2, projects }`; a version 1 file is first copied to `projects.v1.bak.json` (an existing backup is never replaced). A file from a newer version is preserved and never written. Run metadata gains `schemaVersion: 1`.
7. **Diagnostics log** (`5df3846`). `<app data>\diagnostics\oluza-shell-YYYY-MM-DD.log`, the newest 7 days, plus a panic hook. The log never contains terminal input or output, project commands, environment variables, error message text or project paths; a test enforces this.
8. **CI** (`084ea09`). The workflow adds `cargo fmt --check`, clippy on all targets with `-D warnings`, `cargo audit` (via `taiki-e/install-action`), `npm audit --omit=dev --audit-level=high` and the frontend unit tests. **It has never run: the repo has no remote.**

## Verification

| Check | Result and evidence |
| --- | --- |
| `npm run build`, `npm run check` | Passed on the final sources |
| `cargo clippy --all-targets -- -D warnings` | Passed; zero `#[allow]` attributes in `src-tauri/src` |
| `npm run test:core` | **58 passed**, 0 failed, in 3 consecutive runs (72 s, 28 s, 32 s; the machine was under load, see below). In 0.2.0 there were 39 tests |
| `npm run test:unit` | 5 passed (frontend error handling, `node --test`) |
| Native UI smoke (`test:desktop`) | Passed ([report](native-smoke-report-v0.2.1.json)) |
| Screenshot inspection | Compared by eye with the 0.2.0 run: four-panel terminal, project card, logs replay, restart gave-up and Settings look the same apart from live CPU/RAM figures. The new diagnostics button sits below the fold of [settings](screenshots/settings-v0.2.1.png), so this screenshot does not show it. Also [project card](screenshots/projects-v0.2.1.png), [gave up](screenshots/restart-gave-up-v0.2.1.png) |
| `npm run release` | Passed; `OLUZA Shell_0.2.1_x64-setup.exe` (2.03 MiB) |
| Packaged app smoke (`test:release`) | Passed with Vite stopped; the status bar reads v0.2.1 ([report](release-smoke-report-v0.2.1.json), [screenshot](screenshots/release-terminal-v0.2.1.png)) |

## Test edits and why

Existing tests were changed only where 0.2.1 changed a contract on purpose:

- **Engine, restart and logs tests:** comparisons such as `status == "running"`, `containment == "job"` and `restart_state == "gave-up"` now compare the new enums (`SessionStatus::Running`, ...). The serialized JSON is unchanged and pinned by a new test.
- **`scripts/smoke-desktop.mjs`:** the rejected-permission check used `String(e).includes('unavailable')`. A rejection is now an object, so the check reads `e.code === 'permission_unavailable'` and still checks that the message contains "unavailable".
- **`scripts/smoke-release.mjs`:** because the release app now allows one running copy, the test refuses to start if `oluza-shell.exe` is already running. It also fails fast if the app exits at once, instead of driving or waiting on the user's own window.
- **Storage tests:** they moved to `storage/tests.rs` and read and write through the versioned format. `a_0_1_2_projects_file_loads_with_restart_defaulting_to_never` still loads a bare 0.1.2 list.

New tests cover every command's error code, the per-project locks, a forced reader panic, the `projects.json` upgrade (a real 0.2.0 file, a current file left untouched, a newer file refused) and the diagnostics log's privacy rules.

## Start-up and memory baseline (targets for 1.0)

Measured with `scripts/measure-startup.mjs` on the release build: from launching `oluza-shell.exe` to the first terminal showing its PowerShell prompt, then working set after 60 s idle. Each figure is from a single run, with the WebView2 remote-debugging port open. Nothing was optimized for these numbers.

| Condition | Start-up to first prompt | App process (working set) | Whole tree (app + WebView2 + first shell) |
| --- | --- | --- | --- |
| Machine without the orphans (about 27% CPU from other desktop apps) | **1,290 ms** | **32.0 MiB** | **488.8 MiB** |
| About 5 of 6 cores busy (orphaned consoles, see below) | 3,025 ms | 31.8 MiB | 494.5 MiB |

The first row is the baseline. Most of the tree is WebView2 (about 353 MiB across six processes); the first PowerShell is 89 MiB and its `OpenConsole.exe` 14.4 MiB. The tree held six `msedgewebview2.exe` processes, one `OpenConsole.exe` and one `powershell.exe`.

## Environmental finding (unchanged from 0.2.0)

The test runs again left five WezTerm `OpenConsole.exe` processes whose parents had exited (four from `test:core`, one from the desktop smoke). Each used about one core, so the build, test and smoke timings above were taken with the machine near 90% CPU. The user ended them before the idle baseline was measured. 0.2.2 replaces `portable-pty` to remove this.

## Not run / limits

- **`npm run test:admin` was not run.** It opens real UAC prompts and needs a human. The `uac_declined` code and the elevated spawn on the blocking pool are therefore untested end to end, and no automated test produces `uac_declined`.
- **CI has never run.** The repo has no Git remote, and the GitHub CLI is not installed on this machine.
- **The single-instance focus was not driven by an automated test.** Debug smoke runs skip the plugin by design, and `test:release` only checks that it refuses to run beside an open copy. Manual step: open the installed app twice and confirm that the first window comes to the front.
- **A real 0.2.0 → 0.2.1 upgrade of the user's own `projects.json` was not done.** It is covered by a test using a real 0.2.0 file.
- The installer was built, not installed. Executable and installer are unsigned.
- No independent security audit. A Job Object is cleanup, not a sandbox.

## Evidence

- [Native UI report](native-smoke-report-v0.2.1.json) · [Packaged release report](release-smoke-report-v0.2.1.json)
- SHA-256 hashes of the distribution files are in `release/SHA256SUMS.txt` (not committed; `release/` is ignored).
