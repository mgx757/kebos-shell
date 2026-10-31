# OLUZA Shell

> The visual design has moved on from the "Classic Dark" section of [the v0.1 specification](docs/specification-v0.1.md), which is kept unchanged as a historical document. The current look is the "Ink" design described below.

A Windows desktop terminal and local development project manager by OLUZA Digital. Built with Rust, Tauri 2, React, TypeScript, and xterm.js. The English interface uses the "Ink" design: near-black ink surfaces, warm paper-white text, and a single amber accent that marks the one focused panel and primary actions. Headings use the bundled Space Grotesk font (SIL OFL, no network fetch), and each OS page carries a striped monogram numeral. Administrator sessions are marked with a striped amber tag.

## Run on Windows

Requirements: Windows 10 1809 or later / Windows 11, Node.js 22.12+, Rust stable **MSVC**, Visual Studio C++ Build Tools with a Windows SDK, and Microsoft Edge WebView2 Runtime.

```powershell
cd D:\myprojects2\oluza-shell
npm ci
npm run desktop
```

Or run `./start-dev.ps1` from PowerShell. This script checks the basic tools, installs locked dependencies if needed, and starts Tauri.

This implementation lives in the assigned `D:\myprojects2\oluza-shell` workspace. The separate `D:\myprojects2\oluza-shell-v0.1` folder referenced by the specification already contains an earlier source copy, which has been preserved.

## Build a Windows installer

```powershell
npm run release
```

The Windows executable is written to `src-tauri/target/release/oluza-shell.exe`. The current-user NSIS installer is written to `src-tauri/target/release/bundle/nsis/`. The installer is unsigned. It installs WebView2 using the official bootstrapper if the runtime is missing (network access is required in that case).

## Features

- Independent Windows PowerShell 5.1 and CMD sessions on native Windows ConPTY, through `portable-pty`.
- Session tabs, individual close, and single/two/four-pane layouts. Use the **+ menu** for all layout choices. Panel selectors can assign existing sessions; selecting a session already in another panel swaps assignments.
- Interactive input, ANSI color, scrolling, copy/paste, and resize. xterm instances remain mounted across navigation and tab changes; background processes keep running.
- A Sessions directory with process IDs, shell, actual permission status, and open/close controls.
- Add, edit, start, stop, restart, inspect logs (current and saved runs), and remove local projects. Definitions are saved in `%APPDATA%\com.oluza.shell\projects.json`. The exact location appears in Settings & Security.
- Native directory picker and validation of project paths, names, and commands.
- System CPU, RAM, total RAM and process count, sampled approximately every two seconds on Projects. Project metrics cover the **whole process tree** in the project's Job Object: CPU is the change in the job's CPU time divided by wall time and logical CPUs, memory is the sum over every process in the job, and the card shows the process count. Sessions without a job (including elevated ones, whose job lives in the elevated host) fall back to measuring the main shell process only.
- Live project logs, including stdout and stderr, displayed through the same ANSI terminal renderer, plus saved runs: every project run is written to disk with rotation and can be replayed from the Logs dialog (see below).
- Every session runs in a Windows Job Object, so Stop, closing a session, closing the app and even a crash end the whole process tree.
- Optional "restart if it fails" for each project, with 1 s / 2 s / 4 s backoff and a limit of three restarts.
- Explicit app-close confirmation while processes are running, followed by process cleanup.
- Per-session Administrator mode for PowerShell and CMD through actual Windows UAC.

The initial workspace opens one real PowerShell session in the current user's home folder. No sample projects or fabricated process metrics are inserted.

## Shortcuts

| Shortcut     | Action                                            |
| ------------ | ------------------------------------------------- |
| Ctrl+Shift+T | New PowerShell session in the focused panel       |
| Ctrl+Shift+W | Close the focused terminal session                |
| Ctrl+Shift+C | Copy selected terminal text                       |
| Ctrl+Shift+V | Paste into the terminal                           |
| Ctrl+C       | Pass interrupt to the foreground terminal process |

## Permissions and lifecycle boundaries

**Administrator sessions are available in v0.1.1.** Open **+ → Permission Mode → Administrator → Create administrator session**, then approve Windows UAC. Only the new terminal host and its child shell are elevated; the main app keeps its existing token. Declining UAC creates no session. Restricted/sandbox sessions remain unavailable. If the whole app was launched as administrator, ordinary child sessions are accurately marked **inherited administrator**.

The elevated host runs from the same executable as the main app. It connects over a random, local-only named pipe restricted to the current Windows SID and SYSTEM. The main app verifies the process handle returned by Windows, pipe peer PID, executable path, account SID, protocol nonce/version, and actual elevated shell token before exposing an Administrator session. The helper verifies the live parent handle, pipe server PID, executable path and account. The client uses identification-only security quality of service, so the main app cannot impersonate the elevated token. Frames are length-prefixed and capped at 2 MiB. Closing a session or losing its parent connection makes the helper stop its owned process tree.

The UAC account must be the **same Windows account** as the main app and must have administrator rights. Elevation with another user's credentials is rejected. Windows decides whether to show a consent or credentials prompt according to its UAC policy; OLUZA Shell never changes that policy.

A working directory does not restrict filesystem access. Shell commands are intentional, user-supplied executable code and run with their session's Windows permissions. No cloud account or server is required.

The frontend has a restrictive Content Security Policy. Its local Tauri capability grants event subscriptions, the directory picker, and the specific window controls used by this application. It has no general filesystem, HTTP, or shell plugin permission.

On Windows every session (terminal or project) is placed in its own Job Object with `KILL_ON_JOB_CLOSE`. **Closing or stopping a session ends everything that was started from it**, including detached or hidden grandchildren, and so does closing the app, crashing it, or ending `oluza-shell.exe` in Task Manager. Stop terminates the job and waits up to 5 seconds; `taskkill /T /F` is only a fallback, and the session output gets a dim line saying which path was taken. If a process cannot be placed in a job, the panel footer and Sessions table show "Best-effort cleanup" next to the PID. portable-pty cannot create a shell suspended, so a shell could start a child in the instant between spawn and joining the job; right after the shell is assigned, a process-table snapshot adopts any descendant that slipped through (the whole spawn including containment took 34-83 ms in the runs recorded in the verification record; the real unprotected gap is a part of that). A Job Object is process cleanup, not a sandbox or security boundary. Known limit: the pseudo-console host that portable-pty starts (`conhost.exe`, or an `OpenConsole.exe` when a third-party `conpty.dll` such as WezTerm's is on `PATH`) is not a member of the shell's job; closing a session within about a second of starting it was seen to leave such an `OpenConsole.exe` running on a machine with WezTerm on `PATH`, using about one CPU core each until ended. The shell and everything it started are gone; only that console host remains, and it can be ended in Task Manager (its parent process no longer exists). Elevated sessions are contained by the elevated host with the same mechanism (confirm with `npm run test:admin`).

Terminal output history is limited to 512 KiB per process in Rust and 5,000 scrollback lines in xterm. History is held in memory, trimmed when full, and replayed using sequence numbers to avoid duplicate or missed startup output. Restarting a project starts a new in-memory history. Terminal sessions are not restored after application exit. Project definitions persist. Writes use a temporary file and rename; malformed saved JSON is preserved and further writes are blocked until it is repaired.

**Projects file version.** Since 0.2.1, `projects.json` is `{ "schemaVersion": 2, "projects": [...] }`; 0.2.0 and older wrote a bare list (version 1). The first time 0.2.1 opens a version 1 file it copies it, unchanged, to `projects.v1.bak.json` next to it (an existing backup is never replaced) and then rewrites the file as version 2. **Once opened by 0.2.1, `projects.json` can no longer be read by 0.2.0 or older; the `projects.v1.bak.json` copy can** (rename it to `projects.json` to go back). A file written by a newer version of OLUZA Shell is treated like a damaged one: it is preserved, never written, and the app says it was "created by a newer version of OLUZA Shell". Each saved run's `.json` metadata now also has `"schemaVersion": 1`; files without it are read as version 1.

**One running copy.** OLUZA Shell runs once per Windows account: opening it again brings the existing window to the front (and restores it if minimized) instead of starting a second copy that would write the same `projects.json` and logs. The elevated terminal host is not affected, and debug builds started with `OLUZA_SHELL_TEST_DATA_DIR` skip the check so the smoke tests can run beside your own copy.

**Saved project logs.** Every project run is also written to `<app data>\logs\<projectId>\<UTC time>-<sessionId>.log` (raw output, including ANSI codes) with a same-name `.json` file holding `startedAt`, `endedAt`, `exitCode`, `bytes`, `truncated`, `command` and `shell`. Interactive terminal sessions are **never** written to disk. The output reader never waits for the disk: it hands bytes to a bounded queue read by one writer thread per run, which flushes about every 500 ms; if the disk cannot keep up, the dropped bytes are counted and a `[OLUZA: N bytes not saved — disk too slow]` line is written once there is room again. A run stops being saved at 20 MiB (and is marked `truncated`); each project keeps its 20 newest runs and at most 200 MiB, applied when a run ends and at app start. A run whose metadata has no `endedAt` when the app starts again (for example after `oluza-shell.exe` was ended in Task Manager) is shown as "Interrupted". The Logs dialog has a run picker ("Current run" and past runs), replays past runs in the same read-only terminal (last 2 MiB), and an "Open log folder" button that opens only that project's folder in Explorer. Removing a project deletes its log folder.

**Restart policy.** Each project has a "Restart" setting: "Never" (default) or "If it fails". A run has failed when it exits with a non-zero code and nobody stopped it: Stop, Restart, removing the project and closing the app are recorded explicitly as stop requests, so they never trigger a restart whatever exit code the terminated process reports, and an exit code of 0 never restarts. A failed run is started again after 1 s, then 2 s, then 4 s; after three failed restarts the project stays stopped and the card says "Stopped after 3 failed restarts" with the last exit code. A run that stayed up for 60 s starts the count again. Each restart writes a dim `[OLUZA: restarted after exit code N — attempt K of 3]` line into the new run's output (and its saved log). Restarts take the same operation lock as the Start/Stop buttons, and Stop, editing, removing the project or closing the app cancels a pending one; the card shows "Restarting in Ns" while waiting. Projects saved by 0.1.x have no restart setting and load as "Never".

**Diagnostics log.** The app writes its own events to `<app data>\diagnostics\oluza-shell-YYYY-MM-DD.log` (one file per UTC day; the newest 7 are kept). **Settings & Security → Open diagnostics folder** opens that folder, and only that folder. Release builds log at `info`, debug builds at `debug`; set `OLUZA_SHELL_LOG=debug` (or `trace`, `warn`, `error`) to change it. Logged: app start (version, Windows build, whether elevated); session create, exit and close with ID, shell, permission, containment, exit code and which stop path ran; project start, stop, restart, removal and automatic restarts by project ID; the UAC result; the `projects.json` upgrade; deleted old run logs; the command name and error code of every error a command returns; and every panic with its location. **The log never contains terminal input or output, project commands, environment variables, error message text or paths of your projects** (a folder name can hold your user name); sessions and projects appear only by ID. A panic in a background thread is written to the log, ends only the session it belongs to (with a dim note in its output), and leaves the rest of the app running.

**Errors.** Every command that fails returns `{ "code", "message" }`. The message is the English text shown in the toast; the code lets the interface tell errors apart: `not_found`, `already_running`, `must_stop_first`, `limit_reached`, `invalid_input`, `permission_unavailable`, `uac_declined`, `storage`, `shutting_down`, `busy` (a second Stop of a session that is already stopping) and `io` (any other operating-system failure).

PowerShell sessions use `-NoProfile` for predictable startup. Set up any preferred environment in the shell or project command. Project commands run as a single noninteractive shell invocation and exit with the command's exit code.

## Development checks

```powershell
npm run build
npm run check
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
npm run test:core
npm run test:unit
```

`npm run test:unit` runs the frontend unit tests (error handling) with Node's built-in test runner; no extra packages are needed. The back end denies `unwrap()` and `expect()` outside tests through clippy (`clippy::unwrap_used`, `clippy::expect_used`; tests are exempted in `src-tauri/clippy.toml`).

Core tests use actual PowerShell/CMD ConPTY processes on Windows. Since 0.2.1 they also cover every command's error code, the per-project locks (a slow Stop of one project does not delay another, two simultaneous Starts start once), a forced panic in one session's reader thread, the `projects.json` upgrade (a real 0.2.0 file, a current file left untouched, a file from a newer version refused), and the diagnostics log (a panic reaches the day's file; typed input, project commands and project paths never do). They cover interactive input, output, resize, exit, Unicode output, process stop, project storage persistence (including loading a 0.1.2-shaped `projects.json`), preservation of project files, corrupt storage, and rejected permission modes; Job Object containment (Stop and Engine drop end a hidden grandchild, and a hard-killed app process takes its shell and grandchild with it); whole-tree metrics; saved logs (caps, retention, a full queue, path-traversal rejection, project removal, interrupted runs); and the restart policy (1+3 runs then gave-up, Stop cancels, "Never" and exit 0 never restart).

`npm run test:admin` is an opt-in integration test against the debug app. It opens real Windows UAC requests for PowerShell and CMD; a human must respond to Windows. It verifies elevated tokens through the pipe and shell output, keyboard input, resize and shutdown, and confirms the parent app's token is unchanged. This test is deliberately separate from the unattended smoke test. Protocol frame limits and token identity checks are also covered by the eight core tests.

For the native WebView2 integration smoke test, first compile the debug executable and start Vite in a separate terminal:

```powershell
cargo build --manifest-path src-tauri/Cargo.toml
npm run dev
# In another terminal:
node scripts/smoke-desktop.mjs
```

The smoke test launches the debug app with an isolated project store (`OLUZA_SHELL_TEST_DATA_DIR`, supported in debug builds only) and WebView profile, attaches through a localhost-only development debugging endpoint, and exercises the real UI and Tauri IPC. It checks layouts, sessions, keyboard shortcuts, project lifecycle, child process cleanup, resource monitoring (including the Processes count on the project card), the Logs dialog replaying a past run after a restart, security status, persistence across app restart, and edit/remove behavior. It saves a report and screenshots under `test-results/`. Debugging is enabled only for the test process; it is not part of the shipped configuration.

`node scripts/capture-screenshots.mjs <outDir> <suffix>` (same prerequisites as the smoke test) regenerates the documentation screenshots from the real app.

`npm run dev` alone is a browser preview. Native actions remain unavailable there and a preview banner explains how to launch the desktop runtime.

After `npm run release`, `npm run test:release` checks the packaged executable without Vite. It opens the normal project store read-only, executes a harmless output command in its own session, captures the interface, and closes its test window. It never launches saved projects or changes their definitions.

## Releases

The latest release is 0.2.1 (back-end hardening: structured error codes, no `unwrap`, per-project locks, one running copy, versioned `projects.json` and a diagnostics log; the only visible change is the diagnostics folder button). See [the v0.2.1 verification record](docs/verification-v0.2.1.md) for exactly which checks were run and which were not, and for the start-up and memory baseline. Screenshots: [Settings](docs/screenshots/settings-v0.2.1.png), [project card](docs/screenshots/projects-v0.2.1.png).

Older records: [the v0.2.0 verification record](docs/verification-v0.2.0.md), [the v0.1.2 verification record](docs/verification-v0.1.2.md), [the v0.1.1 verification record](docs/verification-v0.1.1.md) and [the original v0.1.0 verification record](docs/verification.md) for the checks completed on this machine. Distribution files are collected in `release/`.

## Source map

```text
src/
  App.tsx                  Window chrome, sidebar and terminal workspace
  api.ts                   Typed IPC and shared output event subscriptions
  errors.ts                AppError (code + message) and errorMessage()
  workspace.ts             Session/project state and pane assignments
  types.ts                 Frontend data contracts (unions mirror the Rust enums)
  components/
    TerminalView.tsx        Persistent xterm, replay, input and resize
    NewSessionMenu.tsx      Shell, permission status, and layout choices
    SessionsPage.tsx        Session directory
    ProjectsPage.tsx        Projects, resource cards, forms and logs
    SettingsPage.tsx        Permission boundaries and app information
src-tauri/src/
  lib.rs                   Tauri commands (thin), app setup, single instance, lock order
  app.rs                   AppState and the work behind each command; per-project locks
  engine/mod.rs            Engine: the process map and the public session API
  engine/process.rs        A session's pseudo console, child, stop paths and helper threads
  engine/output.rs         Bounded output history and the start-up cursor reply
  engine/shells.rs         PowerShell and CMD command lines
  error.rs                 AppError and its closed list of codes
  diagnostics.rs           Daily diagnostics log, retention and panic hook
  threads.rs               Background threads whose panics are caught and reported
  job.rs                   Windows Job Object wrapper (all containment unsafe code)
  logs.rs                  Saved project run logs: writer thread, rotation, reads
  restart.rs               Restart-on-failure supervisor and backoff policy
  storage.rs               Project validation, versioned projects.json and migration
  monitor.rs               System and whole-project-tree resource samples
  security.rs              Windows elevation detection and permission checks
  admin.rs                 UAC host, authenticated named pipe, remote terminal transport
  models.rs                Serialized IPC data contracts (typed status, permission, ...)
```

Commands that can block (start, stop, restart, close, the elevated spawn, disk access) run on Tauri's blocking pool, never on the async runtime. Each project has its own operation lock, shared with the restart supervisor, so work on one project never waits for another. Lock order: a project's lock, then the project store, then engine internals. Shared state uses `parking_lot` locks, which do not poison.

Deferred: sandbox isolation, session restoration, GPU, WSL, SSH, AI, and cloud sync.
