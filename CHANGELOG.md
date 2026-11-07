# Changelog

Built from the verification records in `docs/`. Newest first.

## 1.2.0

Start a whole setup at once, and a simpler terminal.

- **Stacks.** Group projects into a stack, such as an API and then the web app, and start them in order. Each project can wait for its port to open, for a setup step to exit with code 0, for a delay, or for nothing. If one fails, the rest are not started and you can stop the ones that did. Stop all runs in reverse order. Stacks have their own section above the projects and commands in the palette.
- **Detected commands.** Choosing a project folder suggests how to run it (npm, pnpm, yarn, bun, Cargo, Docker or Podman Compose, Python, Go, .NET, Make). Click a suggestion to fill the command.
- **Import .env.** Bring variables in from a `.env` file with a preview. Names that look like keys, tokens or passwords are stored as secrets in Credential Manager. Values are never logged.
- **Resizable panels.** Drag the dividers in 2- and 4-panel layouts. Double-click a divider to reset it; use the arrow keys when it is focused. Sizes are remembered.
- **Rename from the panel.** Double-click a session name, or use the right-click menu or the palette.
- **Terminal pages removed.** Back to one terminal view; extra sessions stay as tabs. Your pages are merged into one list on upgrade.

## 1.1.0

A roomier terminal and a clearer picture of your machine.

- **Several terminal pages.** Keep separate groups of terminals and switch between them. A page with one panel keeps new sessions as tabs.
- **About & Updates page.** See your version, check for updates, read what is new, and find the licence and the open-source credits in one place.
- **Live memory use.** The status bar now updates once a second and shows memory as, for example, `11.4 GB · 36%`.
- **Cleaner window.** Double-clicking the title bar maximises or restores the window, the old command bar is gone, and the terminal uses more of the space.

## 1.0.0

No new features. This release is about speed, security, stability and updates.

- **Signed automatic updates.** A daily check at start-up (can be turned off), notes shown before anything is installed, a list of what will stop, and verification against a public key built into the app.
- **Security review.** A written [threat model](docs/security/threat-model.md), property tests for the validators, a review of the IPC surface, and `cargo audit` (a yanked `async-executor` was updated).
- **Soak test.** `npm run soak` loops 10 projects and interactive sessions, and fails on growth in handles, threads or private bytes. Its first run found a leak: the monitor kept one handle open for every project process that ended. Fixed. A 1-hour run shows +0 handles/h, +0 threads/h and +1.6 MiB/h.
- **Performance targets met on a release build:** start to first prompt 1.19 s (limit 1.5 s), working set after 60 s idle 31.7 MiB (limit 150 MiB), longest UI frame gap with 10 sessions flooding 167 ms (limit 200 ms). The 0.4.0 throughput drop was not a regression; see `docs/bench/README.md`.
- **Ready for code signing.** `scripts/sign.ps1` signs with `signtool` when `OLUZA_SIGN_THUMBPRINT` is set. Until then the installer is unsigned.
- A Windows Sandbox config (`scripts/clean-install.wsb`) for clean-install tests.

## 0.4.0

Smarter monitoring.

- Each running project shows its listening TCP ports as links, and a Starting then Ready badge.
- A 10-minute CPU and memory sparkline on each running project.
- Optional Windows notifications per project: an unexpected exit, CPU above a limit for 30 s, memory above a limit. A global switch in Settings. Projects schema 4.
- Tool-owned WSL distributions are hidden from the shell lists by default.
- The monitor uses about 0.08% of the machine with 10 projects.

## 0.3.0

- Versioned `settings.json` and a Terminal section (font size, scrollback, default shell and folder, PowerShell profile switch, restore sessions).
- Detected shells: PowerShell 7, Git Bash and WSL distributions.
- Project environment variables, with secrets kept in Windows Credential Manager. Projects schema 3.
- Sessions follow their folder, rename by double-click, reorder, and come back after a restart.
- Terminal search, Ctrl+click links and a command palette.
- The legacy portable-pty backend was removed.

## 0.2.2

- An own pseudo-console layer on kernel32; each shell starts inside its Job Object, so none runs outside it.
- Waiting on process exit without polling.
- Raw-byte output channels with acknowledgements, so fast output is slowed instead of filling memory. A 100 MiB print is 16% faster in the engine and 53% faster to the last rendered byte; the longest UI frame gap fell to 18.8 ms.
- A lighter monitor that refreshes only the processes in running projects. No console hosts are left behind after 50 sessions.

## 0.2.1

- The engine was split into modules, and models are typed.
- Commands fail with `{ code, message }` errors.
- No `unwrap` or `expect` outside tests; a panic in one thread ends only its own session.
- Commands never block the async runtime, and each project has its own lock.
- A second launch focuses the existing window. `projects.json` is versioned (schema 2) with a backup of the old file.
- A diagnostics log that never holds input, output, commands or paths.
- CI with fmt, clippy, `cargo audit` and `npm audit`.

## 0.2.0

- Every session runs in its own Job Object; Stop, closing the app and even a crash end the whole process tree.
- Whole-tree CPU and memory per project, and a process count.
- Saved project logs with rotation, a run picker and replay.
- Restart on failure with 1 s / 2 s / 4 s backoff and a limit of three.

## 0.1.2

- The frontend was redesigned ("Ink"). The project became a Git repository.
- The smoke test reads the expected version from `package.json`; a screenshot script was added.

## 0.1.1

- The terminal uses the vertical space freed by removing the workspace heading row.
- Per-session Administrator mode for PowerShell and CMD through real UAC, with the process token checked before a session is marked Administrator.
