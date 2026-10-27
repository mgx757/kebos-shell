# Windows verification — OLUZA Shell 0.1.0

Verified on **26 October 2026** on Windows 11 x64 (build 26200.8875), with Node 22.22.1 and Rust 1.95.0 MSVC. The current development workspace is `D:\myprojects2\oluza-shell`.

## Build and checks

| Check                                                                            | Result                                                      |
| -------------------------------------------------------------------------------- | ----------------------------------------------------------- |
| `npm run build`                                                                  | Passed: TypeScript and Vite production assets               |
| `cargo check --manifest-path src-tauri/Cargo.toml`                               | Passed                                                      |
| `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings` | Passed without warnings                                     |
| `npm run test:core`                                                              | 6 passed, 0 failed; actual Windows processes                |
| `npm run test:desktop`                                                           | Passed against the actual debug WebView2 application        |
| `npm run release`                                                                | Passed; executable and current-user NSIS installer produced |
| `npm run test:release`                                                           | Passed against packaged assets with Vite stopped            |

The installer was built and its payload executable was tested. The installer itself was **not installed**, and the build is **unsigned**. There has been no separate Windows 10, clean-VM, long-duration, or performance certification run.

## MVP acceptance evidence

| Specification criterion                         | Evidence                                                                                                            |
| ----------------------------------------------- | ------------------------------------------------------------------------------------------------------------------- |
| Windows application and English Classic Dark UI | Actual debug and release windows launched; screenshots inspected                                                    |
| Multiple PowerShell and CMD sessions            | Four independent native ConPTY sessions exercised                                                                   |
| Interactive commands and colors                 | Real PowerShell command entered using xterm keyboard events; output received through Rust IPC                       |
| Stable tabs and session close                   | Session directory/open navigation, Ctrl+Shift+T/W, and individual close verified                                    |
| Single, two, and four panels                    | All layouts exercised; independent pane assignments and empty pane creation verified                                |
| Sessions management                             | Four-session table and open controls verified                                                                       |
| Save project                                    | Created a definition through the UI; verified the JSON file contents                                                |
| Start, stop, restart                            | Real Node fixture launched through PowerShell; restart generated a new run; child PIDs did not survive stop/restart |
| Logs                                            | Actual stdout and stderr rendered in the live viewer                                                                |
| CPU/RAM monitoring                              | Nonzero system memory/process samples and project PID/main-process metrics verified                                 |
| Administrator boundary                          | Direct IPC request for `administrator` rejected by Rust                                                             |
| Honest isolation status                         | Settings displays administrator/sandbox support as unavailable; working-directory limitations explained             |
| Reopen and restore project definitions          | Application closed gracefully and reopened; saved definition restored, old processes/sessions not restored          |
| Edit/remove project                             | Definition edited and removed via UI; project fixture's `keep.txt` remained intact                                  |
| Installer build                                 | `OLUZA Shell_0.1.0_x64-setup.exe`, 1,831,017 bytes                                                                  |

## Issues found and fixed during verification

- **ConPTY initial cursor query:** Windows requests the initial cursor position when `portable-pty` creates a pseudoconsole. Rust now consumes and answers that startup request, allowing background projects to start without opening an xterm/log viewer. Later terminal queries remain handled by xterm.
- **New sessions in split layouts:** Creation now selects the first empty visible pane before replacing a focused session.
- **Escape in the new-session menu:** The menu handles Escape in the capture phase, even when a terminal receives focus after a layout change.
- **Form labels:** Project directory and command labels are separate from the browse button and help text, giving them unambiguous accessible names.
- **Test storage isolation:** Windows known-folder resolution ignores a plain APPDATA environment override. Debug builds now support an explicit test-data directory. The temporary definition written before this was discovered was removed while preserving all other definitions and project files. The test override is absent from release builds.

## Evidence files

- [Native integration report](native-smoke-report.json)
- [Packaged-release report](release-smoke-report.json)
- [Four native terminal panels](screenshots/terminal.png)
- [Project and live system metrics](screenshots/projects.png)
- [Settings and permission status](screenshots/settings.png)
- [Packaged release terminal](screenshots/release-terminal.png)

Raw logs, fixtures, and WebView test profiles remain in the ignored `test-results/` folder. The tests use local fixtures; no user projects are launched. Future capabilities listed in the supplied specification remain deferred as documented in the README.
