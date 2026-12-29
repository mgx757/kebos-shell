# OLUZA Shell

> The visual design has moved on from the "Classic Dark" section of [the v0.1 specification](docs/specification-v0.1.md), which is kept unchanged as a historical document. The current look is the "Ink" design described below.

A Windows desktop terminal and local development project manager by OLUZA Digital. Built with Rust, Tauri 2, React, TypeScript, and xterm.js. The English interface uses the "Ink" design: near-black ink surfaces, warm paper-white text, and a single amber accent that marks the one focused panel and primary actions. Headings use the bundled Space Grotesk font (SIL OFL, no network fetch), and each OS page carries a striped monogram numeral. Administrator sessions are marked with a striped amber tag.

## Run on Windows

Requirements: Windows 10 1809 or later / Windows 11, Node.js 22.12+, Rust stable **MSVC**, Visual Studio C++ Build Tools with a Windows SDK, and Microsoft Edge WebView2 Runtime.

```powershell
cd oluza-shell
npm ci
npm run desktop
```

Or run `./start-dev.ps1` from PowerShell. This script checks the basic tools, installs locked dependencies if needed, and starts Tauri.

## Build a Windows installer

```powershell
$env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = '...'
npm run release -- --notes "What changed"
```

`npm run release` needs the update-signing key at `%USERPROFILE%\.oluza\keys\oluza-shell-updater.key` (or the path in `OLUZA_SHELL_UPDATER_KEY`) and its password in `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. Without `--notes` it takes the version's section from `CHANGELOG.md`. To build an installer without signing an update, use `npx tauri build`.

The Windows executable is written to `src-tauri/target/release/oluza-shell.exe`. The current-user NSIS installer is written to `src-tauri/target/release/bundle/nsis/`. `release\` receives the installer, its `.sig` and `latest.json`, ready to publish in [oluza-shell-releases](https://github.com/mgx757/oluza-shell-releases). The installer has no Windows code signature. It installs WebView2 using the official bootstrapper if the runtime is missing (network access is required in that case).

### Code signing

The build runs `scripts/sign.ps1` on each file through `bundle.windows.signCommand`. With no certificate it prints "unsigned build" and succeeds. To sign, install the certificate in your user store and set, before `npm run release`:

```powershell
$env:OLUZA_SIGN_THUMBPRINT = '<certificate SHA-1 thumbprint>'
$env:OLUZA_SIGN_TIMESTAMP_URL = 'http://timestamp.digicert.com'   # optional
```

It uses `signtool` (from the Windows SDK) with SHA-256 and an RFC 3161 timestamp. The update signature (minisign key) is separate and is always required.

## Features

- Independent sessions on the Windows pseudo console, driven directly from kernel32 (see [Pseudo console](#pseudo-console)): Windows PowerShell 5.1, CMD and, when installed, PowerShell 7, Git Bash and WSL distributions. Shells are detected from the registry and file system without starting anything; a missing one shows "Not installed". WSL sessions are ended on a best-effort basis (`wsl-best-effort`) and show no CPU or memory.
- Versioned `settings.json` with a Terminal section: font size, scrollback, default shell, default directory, PowerShell profile switch and restore sessions.
- Per-project environment variables, with optional secrets kept in Windows Credential Manager. `projects.json`, logs and IPC never hold a secret value, and saved logs mask secret values of 6 or more characters.
- Sessions follow their folder (OSC 9;9), rename on double-click, reorder by dragging or Ctrl+Shift+PageUp/PageDown, and come back after a restart with their tabs, names, shells, folders and panels. Administrator sessions are never saved and projects never start by themselves.
- Terminal search (Ctrl+Shift+F), Ctrl+click links (http and https only) and a command palette (Ctrl+Shift+P).
- Session tabs, individual close, and single/two/four-pane layouts. Use the **+ menu** for all layout choices. Panel selectors can assign existing sessions; selecting a session already in another panel swaps assignments.
- Interactive input, ANSI color, scrolling, copy/paste, and resize. xterm instances remain mounted across navigation and tab changes; background processes keep running.
- A Sessions directory with process IDs, shell, actual permission status, and open/close controls.
- Add, edit, start, stop, restart, inspect logs (current and saved runs), and remove local projects. Definitions are saved in `%APPDATA%\com.oluza.shell\projects.json`. The exact location appears in Settings & Security.
- Each running project shows its listening TCP ports as `localhost:<port>` links (opened through the default browser) and a Starting or Ready badge. Ready means the first port appeared. Ports of WSL projects show "—". Starting a project whose last ports are held by another program shows a warning and starts anyway. Ports are remembered in memory only.
- Each running project card shows a 10-minute CPU and memory sparkline (kept in memory, cleared when the project stops; hover for the value and the peak).
- Optional Windows notifications per project (Alerts section of the project dialog): an unexpected exit (on by default), CPU above a percentage for 30 s, memory above a limit. Each rule fires once and again only after usage stays under 80% of the limit for 30 s. A global Notifications switch in Settings turns them all off. Clicking a notification opens the Projects page.
- Native directory picker and validation of project paths, names, and commands.
- System CPU, RAM, total RAM and process count, sampled every two seconds while the window is visible and every ten seconds while it is hidden or minimized. Each sample refreshes only the processes in running project trees. Project metrics cover the **whole process tree** in the project's Job Object: CPU is the change in the job's CPU time divided by wall time and logical CPUs, memory is the sum over every process in the job, and the card shows the process count. Sessions without a job (including elevated ones, whose job lives in the elevated host) fall back to measuring the main shell process only.
- Live project logs, including stdout and stderr, displayed through the same ANSI terminal renderer, plus saved runs: every project run is written to disk with rotation and can be replayed from the Logs dialog (see below).
- Every session runs in a Windows Job Object **from its shell's first instruction**, so Stop, closing a session, closing the app and even a crash end the whole process tree.
- Heavy output stays responsive: output reaches the terminal as raw bytes in batches, and a program that prints faster than the terminal can draw is slowed down instead of filling memory.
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
| Ctrl+Shift+F | Search the focused terminal                       |
| Ctrl+Shift+P | Open the command palette                          |
| Ctrl+Shift+PageUp/PageDown | Move the active tab left or right   |

## Permissions and lifecycle boundaries

**Administrator sessions are available in v0.1.1.** Open **+ → Permission Mode → Administrator → Create administrator session**, then approve Windows UAC. Only the new terminal host and its child shell are elevated; the main app keeps its existing token. Declining UAC creates no session. Restricted/sandbox sessions remain unavailable. If the whole app was launched as administrator, ordinary child sessions are accurately marked **inherited administrator**.

The elevated host runs from the same executable as the main app. It connects over a random, local-only named pipe restricted to the current Windows SID and SYSTEM. The main app verifies the process handle returned by Windows, pipe peer PID, executable path, account SID, protocol nonce/version, and actual elevated shell token before exposing an Administrator session. The helper verifies the live parent handle, pipe server PID, executable path and account. The client uses identification-only security quality of service, so the main app cannot impersonate the elevated token. Frames are length-prefixed and capped at 2 MiB. Closing a session or losing its parent connection makes the helper stop its owned process tree.

The UAC account must be the **same Windows account** as the main app and must have administrator rights. Elevation with another user's credentials is rejected. Windows decides whether to show a consent or credentials prompt according to its UAC policy; OLUZA Shell never changes that policy.

A working directory does not restrict filesystem access. Shell commands are intentional, user-supplied executable code and run with their session's Windows permissions. No cloud account or server is required.

The frontend has a restrictive Content Security Policy. Its local Tauri capability grants event subscriptions, the directory picker, and the specific window controls used by this application. It has no general filesystem, HTTP, or shell plugin permission.

On Windows every session (terminal or project) is placed in its own Job Object with `KILL_ON_JOB_CLOSE`. **Closing or stopping a session ends everything that was started from it**, including detached or hidden grandchildren, and so does closing the app, crashing it, or ending `oluza-shell.exe` in Task Manager. Stop terminates the job and waits up to 5 seconds; `taskkill /T /F` is only a fallback, and the session output gets a dim line saying which path was taken. If a process cannot be placed in a job, the panel footer and Sessions table show "Best-effort cleanup" next to the PID.

**Containment from the first instruction (0.2.2).** The shell is created by `CreateProcessW` with an attribute list that holds both its pseudo console and its Job Object (`PROC_THREAD_ATTRIBUTE_JOB_LIST`), so it is a member of the job before any of its code runs, and so is every process it starts. If a Windows version refuses that attribute, the shell is created suspended, assigned to the job, then resumed; either way nothing runs outside the job. The diagnostics log records which path ran (`start=JobList` or `start=Suspended`). Until 0.2.1 the shell ran for 2–10 ms before it joined its job, and a process-table snapshot adopted any child that slipped through. A Job Object is process cleanup, not a sandbox or security boundary. The pseudo-console host (`conhost.exe`) is not in the job; it exits when its session closes or the app dies, which the tests check after 50 quick open-and-close cycles and after a hard kill of the app. Elevated sessions are contained by the elevated host with the same mechanism (confirm with `npm run test:admin`).

### Pseudo console

OLUZA Shell has its own thin layer over the Windows pseudo console (`src-tauri/src/pty/`). It uses `CreatePseudoConsole`, `ResizePseudoConsole` and `ClosePseudoConsole` from kernel32 only, so the console host is always the system's `conhost.exe`.

**The WezTerm finding.** Until 0.2.1 sessions ran on `portable-pty`, which prefers any `conpty.dll` it finds on the DLL search path. WezTerm puts `C:\Program Files\WezTerm` (with its own `conpty.dll` and `OpenConsole.exe`) on `PATH`, so on such a machine every session ran on WezTerm's console host. A session closed within a few hundred milliseconds of starting sometimes left that `OpenConsole.exe` running after its parent was gone, using a full CPU core until it was ended in Task Manager. The benchmark in `docs/bench/` counted 1 such orphan per 50 quick sessions; every `test:core` run left 4–7. The kernel32 layer never loads a `conpty.dll`. A test puts one on `PATH` and checks that the session still works, that the module is not loaded and that no `OpenConsole.exe` starts. The benchmark now counts zero orphans.


Terminal output history is limited to 512 KiB per process in Rust and 5,000 scrollback lines in xterm. History is held in memory, trimmed when full, and replayed using sequence numbers to avoid duplicate or missed startup output. Restarting a project starts a new in-memory history. Terminal sessions are not restored after application exit. Project definitions persist. Writes use a temporary file and rename; malformed saved JSON is preserved and further writes are blocked until it is repaired.

**Projects file version.** Since 0.2.1, `projects.json` is `{ "schemaVersion": 2, "projects": [...] }`; 0.2.0 and older wrote a bare list (version 1). The first time 0.2.1 opens a version 1 file it copies it, unchanged, to `projects.v1.bak.json` next to it (an existing backup is never replaced) and then rewrites the file as version 2. **Once opened by 0.2.1, `projects.json` can no longer be read by 0.2.0 or older; the `projects.v1.bak.json` copy can** (rename it to `projects.json` to go back). A file written by a newer version of OLUZA Shell is treated like a damaged one: it is preserved, never written, and the app says it was "created by a newer version of OLUZA Shell". Each saved run's `.json` metadata now also has `"schemaVersion": 1`; files without it are read as version 1.

**One running copy.** OLUZA Shell runs once per Windows account: opening it again brings the existing window to the front (and restores it if minimized) instead of starting a second copy that would write the same `projects.json` and logs. The elevated terminal host is not affected, and debug or measurement builds started with `OLUZA_SHELL_TEST_DATA_DIR` skip the check so the smoke tests can run beside your own copy.

**Saved project logs.** Every project run is also written to `<app data>\logs\<projectId>\<UTC time>-<sessionId>.log` (raw output, including ANSI codes) with a same-name `.json` file holding `startedAt`, `endedAt`, `exitCode`, `bytes`, `truncated`, `command` and `shell`. Interactive terminal sessions are **never** written to disk. The output reader never waits for the disk: it hands bytes to a bounded queue read by one writer thread per run, which flushes about every 500 ms; if the disk cannot keep up, the dropped bytes are counted and a `[OLUZA: N bytes not saved — disk too slow]` line is written once there is room again. A run stops being saved at 20 MiB (and is marked `truncated`); each project keeps its 20 newest runs and at most 200 MiB, applied when a run ends and at app start. A run whose metadata has no `endedAt` when the app starts again (for example after `oluza-shell.exe` was ended in Task Manager) is shown as "Interrupted". The Logs dialog has a run picker ("Current run" and past runs), replays past runs in the same read-only terminal (last 2 MiB), and an "Open log folder" button that opens only that project's folder in Explorer. Removing a project deletes its log folder.

**Restart policy.** Each project has a "Restart" setting: "Never" (default) or "If it fails". A run has failed when it exits with a non-zero code and nobody stopped it: Stop, Restart, removing the project and closing the app are recorded explicitly as stop requests, so they never trigger a restart whatever exit code the terminated process reports, and an exit code of 0 never restarts. A failed run is started again after 1 s, then 2 s, then 4 s; after three failed restarts the project stays stopped and the card says "Stopped after 3 failed restarts" with the last exit code. A run that stayed up for 60 s starts the count again. Each restart writes a dim `[OLUZA: restarted after exit code N — attempt K of 3]` line into the new run's output (and its saved log). Restarts take the same operation lock as the Start/Stop buttons, and Stop, editing, removing the project or closing the app cancels a pending one; the card shows "Restarting in Ns" while waiting. Projects saved by 0.1.x have no restart setting and load as "Never".

**Diagnostics log.** The app writes its own events to `<app data>\diagnostics\oluza-shell-YYYY-MM-DD.log` (one file per UTC day; the newest 7 are kept). **Settings & Security → Open diagnostics folder** opens that folder, and only that folder. Release builds log at `info`, debug builds at `debug`; set `OLUZA_SHELL_LOG=debug` (or `trace`, `warn`, `error`) to change it. Logged: app start (version, Windows build, whether elevated); session create, exit and close with ID, shell, permission, containment, exit code and which stop path ran; project start, stop, restart, removal and automatic restarts by project ID; the UAC result; the `projects.json` upgrade; deleted old run logs; the command name and error code of every error a command returns; and every panic with its location. **The log never contains terminal input or output, project commands, environment variables, error message text or paths of your projects** (a folder name can hold your user name); sessions and projects appear only by ID. A panic in a background thread is written to the log, ends only the session it belongs to (with a dim note in its output), and leaves the rest of the app running.

**Errors.** Every command that fails returns `{ "code", "message" }`. The message is the English text shown in the toast; the code lets the interface tell errors apart: `not_found`, `already_running`, `must_stop_first`, `limit_reached`, `invalid_input`, `permission_unavailable`, `uac_declined`, `storage`, `shutting_down`, `busy` (a second Stop of a session that is already stopping) and `io` (any other operating-system failure).

PowerShell sessions use `-NoProfile` for predictable startup. Set up any preferred environment in the shell or project command. Project commands run as a single noninteractive shell invocation and exit with the command's exit code.

## Updates

OLUZA Shell looks for a new version at most once a day when it starts. **Settings & Security → Updates** has a "Check for updates" button and a switch that turns the automatic check off. A new version shows with its notes, and nothing is installed until you choose "Install and restart". If anything is running, the app first lists what will stop.

Every update is verified against a public key built into the app, and its signature must name the version it claims to be. See [the threat model](docs/security/threat-model.md).

## User guide

**Install.** Run `OLUZA Shell_<version>_x64-setup.exe`. It installs for the current user and needs no administrator rights. Windows may show SmartScreen while the installer is unsigned: choose "More info", then "Run anyway".

**Shells.** The **+ menu** lists the shells found on the machine: Windows PowerShell 5.1, CMD and, when installed, PowerShell 7, Git Bash and WSL distributions. Choose User or Administrator (Administrator asks Windows UAC each time and is never restored after a restart). Settings → Terminal sets the default shell and folder.

**Projects.** Projects → Add: a name, a folder, a command, optional environment variables and restart on failure. Start, Stop, Restart and Logs are on the card, with listening ports and a Ready badge. Closing the app asks first if anything is running.

**Secrets.** Mark an environment variable as secret and its value goes to Windows Credential Manager. It never appears in `projects.json`, logs or the interface after saving.

**Alerts.** The Alerts section of a project turns on Windows notifications for an unexpected exit, high CPU or high memory. Settings has a switch for all of them.

**SSH hosts.** Saved hosts connect with Windows' own `ssh.exe`. The first time, the app reads the host's key and shows its SHA256 fingerprint to compare and trust; a key that changed is a red warning, never trusted from the app. The key button makes an ed25519 key pair for a host and copies the line that installs it on the server. In a host's form, **Keep the session on the server (tmux)** opens or joins a named tmux session (a plain shell where tmux isn't installed), so work survives a dropped connection and Reconnect brings you back; **Port forwards** make a port on this computer (127.0.0.1 only) reach one on the server's side while the tab is connected. A dead connection is noticed within 45 seconds. The files button opens a host's folders over SFTP (Windows' own `sftp.exe`, with a key; it never sends a password): open folders, download a file to a place you choose, and upload files with the button or by dropping them on the window.

**Server page.** **Manage** on a host's card opens a page that reads a Linux server over SSH: overview, services, Docker, processes and ports, and logs. The overview lists problems first and charts CPU, memory and network over the last ten minutes. It and the logs stay live over one open `ssh.exe` connection, which closes with the page, on another tab and while the window is hidden. The other tabs, and the details of a service or container, are read when they open or on Refresh. It needs a key. It only looks until that server's control switch is on; then it can start, stop and restart services and containers, each after a confirmation that shows the command. `sudo` runs with `-n`, so it never asks: when it needs a password, the command is copied to finish in a terminal. SSH, network, VPN and firewall services are never changed from the page.

**Agents board.** Hidden since 1.17.0; `SHOW_AGENTS_BOARD` in `src/features.ts` brings it back. The Agents page gives Claude Code or Codex tasks, each in its own Git worktree, branch and tab, so several can work on one repository at once. It shows which agent needs you, what each one changed and whether that conflicts with newer work. Merge adds a task's work as one commit to the branch it started from; Discard keeps it for 7 days. Merging needs Git 2.38 or newer. Nothing is pushed, and agents can't merge or discard through MCP. With **Settings → Agent notifications → Answer agents' questions outside their tab**, what Claude Code or Codex asks by itself in these tabs also opens in a dialog and on a phone that may answer agents: allow once, deny, or answer in the tab. Without an answer in 10 minutes, the agent asks in its tab.

**Saved commands.** The Commands page keeps commands under a name, for one project or for any folder, and the command palette runs them by name. `{port}` in a command asks for a value each time, `{port=3000}` suggests one, and `{{port}}` stays as plain braces; values go in exactly as typed. A project's command runs in a tab in the project's folder with its shell and variables, without its secret ones. Any other command runs in the tab in view if its shell waits at an empty prompt, or in a new tab. In an SSH tab it is typed and not entered. They are plain text in `commands.json`, so keep passwords out of them.

**Project tasks.** The tasks button on a project's card lists the scripts of its `package.json`, Cargo's usual commands and the targets of its Makefile, read from the project's own folder. One press runs a task in a tab there, and the command palette lists the tasks of every project. Names with characters a shell could read as more than a name are left out.

**Quick text tools.** Right-click a selected text to format it as JSON, read it as a JWT, decode it from Base64 or convert it from Unix time; the menu names the tool that fits. The same window opens empty from the command palette. The text never leaves the app, and a JWT's signature is not checked.

**AI agents (MCP).** Claude Code and Codex, running in your tabs, can see your sessions, projects and ports and read output. They can also wait for a line to appear in a tab (`wait_for_output`, for example a dev server's "ready", for up to 2 minutes), read the Git changes of a local tab's folder and a file's diff (`git_changes`), and list its checkpoints (`list_checkpoints`). Turn on Settings → AI agents (MCP) → "Allow AI agents to connect (MCP)", then click **Connect Claude Code** (it runs `claude mcp add --scope user oluza -- "<path to oluza-shell.exe>" --mcp` for you) or **Connect Codex** (it writes the `[mcp_servers.oluza]` table into `~/.codex/config.toml` and keeps the old file as `config.toml.before-oluza`). You can also copy the setup and run it yourself. To let agents act, also turn on "Allow actions (with approval)": an agent can then ask to run a command in an idle tab, start or stop a project, free a port, or save a checkpoint of a local tab's repository before risky changes (`create_checkpoint`; restoring stays yours, in the Changes panel). Each request opens a dialog with the exact command. **Allow once** runs it; **Allow for 10 minutes** lets the same agent do the same action on the same tab, project or port without asking until it disconnects (for a command, exactly that command); **Always allow here** (commands only) lets any agent run exactly that command in that folder, listed under "Always-allowed commands" where you can remove it. **Deny**, Esc or no answer in 60 seconds refuses it, and Enter never approves. Administrator and SSH tabs never take an agent's command. "Recent calls" lists the last 200 calls, marks those allowed without asking, filters them and copies them as CSV, and **Disconnect agents** ends every connection. A paired phone with **Let … answer AI agents** on (Settings → Phone, off by default) shows the same request while iShell is open, and can allow it once or deny it with Face ID. Output an agent reads can contain instructions planted by others, so deny anything you didn't ask for.

**Updates.** See [Updates](#updates).

**Shortcuts.** See [Shortcuts](#shortcuts); Ctrl+Shift+P opens the command palette.

**Limits.** Windows only (64-bit; Windows 10 1809 or later). WSL processes can outlive a crash of the app. WSL projects show no ports. Administrator sessions are not restored. The installer is not yet code-signed.

## Development checks

```powershell
npm run build
npm run check
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
npm run test:core
npm run test:unit
cargo fmt --manifest-path src-tauri/Cargo.toml --check
```

**Benchmarks.** `npm run bench:core` (engine, no UI) and `npm run bench:ui` (the debug app, prerequisites as for the smoke test; it starts Vite if needed) run each benchmark 3 times and print the medians; add `--out docs/bench/<file>.json` to save them. See [docs/bench/README.md](docs/bench/README.md) for what each one measures and the before-and-after table.

**Soak test.** `npm run soak -- --hours N` loops 10 projects (starting, stopping, restarting, some failing on purpose) and interactive sessions with output bursts, with the monitor and alerts running. About once a minute it records the process's handles, threads and private bytes to `test-results/soak-<time>.csv`. Past a 30-minute warm-up (`--warmup-minutes`) it fits a line to each and fails if the growth is over 30 handles, 2 threads or 4 MiB an hour. A run that leaves fewer than 10 samples after the warm-up also fails, because it can't show a trend. Only the summary is printed.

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

The smoke test launches the debug app with an isolated project store (`OLUZA_SHELL_TEST_DATA_DIR`, supported in debug builds and in optimized builds made with the `isolated-data` feature, never in shipped ones) and WebView profile, attaches through a localhost-only development debugging endpoint, and exercises the real UI and Tauri IPC. It checks layouts, sessions, keyboard shortcuts, project lifecycle, child process cleanup, resource monitoring (including the Processes count on the project card), the Logs dialog replaying a past run after a restart, security status, persistence across app restart, and edit/remove behavior. It saves a report and screenshots under `test-results/`. Debugging is enabled only for the test process; it is not part of the shipped configuration.

`node scripts/capture-screenshots.mjs <outDir> <suffix>` (same prerequisites as the smoke test) regenerates the documentation screenshots from the real app.

`npm run dev` alone is a browser preview. Native actions remain unavailable there and a preview banner explains how to launch the desktop runtime.

`npm run test:update` runs the debug app against a fake 1.0.1 on a local server (`OLUZA_SHELL_UPDATE_URL` and `OLUZA_SHELL_UPDATE_PUBKEY`, in debug builds only) and signs with throwaway keys. It checks that the update is found, verified and offered, that a tampered file and wrong signatures are refused, and that the daily limit and the switch work. It never installs anything.

After `npm run release`, `npm run test:release` checks the packaged executable without Vite. It opens the normal project store read-only, executes a harmless output command in its own session, captures the interface, and closes its test window. It never launches saved projects or changes their definitions.

## Releases

### Publishing from GitHub

The **Release** workflow (Actions > Release > Run workflow) builds, signs and publishes the version in `package.json`, with no machine of ours holding the key. Before it builds, it checks that `package.json`, `Cargo.toml` and `tauri.conf.json` give the same version, that `CHANGELOG.md` has a section for it, and that it isn't released yet. Then it runs every CI check. It uploads the installer, its `.sig` and `latest.json` to a new release in `mgx757/oluza-shell-releases`, where the app looks for updates, and tags this repository. With **publish** off, it only builds, and the files are kept on the workflow run.

It needs three repository secrets (Settings > Secrets and variables > Actions):

- `TAURI_SIGNING_PRIVATE_KEY`: the contents of the update-signing key file
- `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`: its password
- `RELEASES_TOKEN`: a fine-grained token with Contents read and write on `oluza-shell-releases`

The job runs in the `release` environment, so a required reviewer can be added there to approve each release.

The latest release is 1.0.0: speed, security, stability and updates, with no new features. See [the changelog](CHANGELOG.md) and [the v1.0.0 verification record](docs/verification-v1.0.0.md). The previous release, 0.4.0, was smarter monitoring. Each running project shows the ports it listens on as links and a Starting then Ready badge, a 10-minute CPU and memory sparkline, and optional Windows notifications for crashes and for CPU or memory above a limit. Tool-owned WSL distributions are hidden from the shell lists by default. The monitor uses about 0.08% of the machine with 10 projects, each holding a port. Engine throughput is about 8% below 0.3.0 (4.9 against 5.4 MiB/s); the cause is not established, see [the v0.4.0 verification record](docs/verification-v0.4.0.md) and [the benchmarks](docs/bench/README.md).

Older records: [the v0.3.0 verification record](docs/verification-v0.3.0.md), [the v0.2.2 verification record](docs/verification-v0.2.2.md), [the v0.2.1 verification record](docs/verification-v0.2.1.md), [the v0.2.0 verification record](docs/verification-v0.2.0.md), [the v0.1.2 verification record](docs/verification-v0.1.2.md), [the v0.1.1 verification record](docs/verification-v0.1.1.md) and [the original v0.1.0 verification record](docs/verification.md) for the checks completed on this machine. Distribution files are collected in `release/`.

## Source map

```text
src/
  App.tsx                  Window chrome, sidebar and terminal workspace
  api.ts                   Typed IPC, output channels (attach, ack, detach) and events
  errors.ts                AppError (code + message) and errorMessage()
  workspace.ts             Session/project state and pane assignments
  types.ts                 Frontend data contracts (unions mirror the Rust enums)
  components/
    TerminalView.tsx        Persistent xterm, output attachment and acks, replay, input, resize
    NewSessionMenu.tsx      Shell, permission status, and layout choices
    SessionsPage.tsx        Session directory
    ProjectsPage.tsx        Projects, resource cards, forms and logs
    SettingsPage.tsx        Permission boundaries and app information
src-tauri/src/
  lib.rs                   Tauri commands (thin), app setup, single instance, lock order
  app.rs                   AppState and the work behind each command; per-project locks
  app/soak.rs              Soak test (npm run soak)
  engine/mod.rs            Engine: the process map and the public session API
  engine/process.rs        A session's pseudo console, child, stop paths and helper threads
  engine/output.rs         Bounded output history and the output stream (batching, flow
                           control)
  engine/bench.rs          Engine benchmarks (npm run bench:core)
  engine/shells.rs         PowerShell and CMD programs and arguments
  pty/mod.rs               PtyBackend trait, command-line quoting,
                           environment block
  pty/win.rs               Kernel32 pseudo console and job-list process start (all of
                           this layer's unsafe code)
  error.rs                 AppError and its closed list of codes
  diagnostics.rs           Daily diagnostics log, retention and panic hook
  threads.rs               Background threads whose panics are caught and reported
  job.rs                   Windows Job Object wrapper (all containment unsafe code)
  logs.rs                  Saved project run logs: writer thread, rotation, reads
  restart.rs               Restart-on-failure supervisor and backoff policy
  storage.rs               Project validation, versioned projects.json and migration
  monitor.rs               System and whole-project-tree resource samples, adaptive rate
  security.rs              Windows elevation detection and permission checks
  updates.rs               Signed update check, download and install
  admin.rs                 UAC host, authenticated named pipe, remote terminal transport
  models.rs                Serialized IPC data contracts (typed status, permission, ...)
```

Commands that can block (start, stop, restart, close, the elevated spawn, disk access) run on Tauri's blocking pool, never on the async runtime. Each project has its own operation lock, shared with the restart supervisor, so work on one project never waits for another. Lock order: a project's lock, then the project store, then engine internals. Shared state uses `parking_lot` locks, which do not poison.

Deferred: sandbox isolation, session restoration, GPU, WSL, SSH, AI, and cloud sync.
