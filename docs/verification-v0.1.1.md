# Windows verification — OLUZA Shell 0.1.1

Verified on 26 October 2026 on Windows 11 x64, Node 22.22.1, Rust 1.95.0 MSVC.

## Requested changes

- Removed the complete terminal workspace heading row: LOCAL WORKSPACE, Terminal, the subtitle, and the Standard user badge. The terminal now uses the freed vertical space.
- Enabled User/Administrator selection in the new-session menu.
- Implemented per-session UAC elevation for both PowerShell and CMD through a separate headless host, with actual process-token verification before marking a session Administrator.
- Updated terminal/session permission labels and Settings & Security.

## Verification

| Check                          | Evidence                                                                                                                                   |
| ------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------ |
| Frontend build                 | TypeScript and Vite production build passed                                                                                                |
| Rust checks                    | Cargo check and Clippy with warnings denied passed                                                                                         |
| Core tests                     | Eight passed: native PowerShell/CMD, project lifecycle, storage, permission validation, bounded elevation protocol, Windows token identity |
| Native UI regression           | Sessions, keyboard shortcuts, layouts 1/2/4, project start/stop/restart/logs, metrics, persistence and removal passed                      |
| Heading removed                | Actual DOM assertion and inspected native screenshots                                                                                      |
| Real PowerShell Administrator  | UAC launch returned a verified elevated host; shell reported `OLUZA_ADMIN_TOKEN=True` and a PID matching the backend                       |
| Real CMD Administrator         | UAC launch returned a verified elevated host; shell reported High Mandatory Level (`S-1-16-12288`)                                         |
| Interactive elevated transport | Keyboard input, ANSI output, resize and individual session shutdown passed for both shells                                                 |
| Parent permissions             | Application token unchanged by creating administrator sessions                                                                             |
| Fail-closed broker             | Direct broker invocation without the approved parent/elevation failed with exit code 1                                                     |

The UAC integration test was explicitly invoked and used the real Windows elevation mechanism. It is separate from unattended regression tests. No elevated user project was launched and no Windows security settings were changed.

## Scope and limits

The final elevation transport also passed a pressure check: 800 lines of PowerShell output streamed while a 16 KiB input paste completed. Input, output, commands and parent-lifetime monitoring run independently, so a blocked paste cannot prevent output drainage or receipt of Stop. An active elevated CMD session was also stopped when the parent app closed.

The current Windows account must have administrator rights; a different credential account is rejected. Restricted/sandbox sessions and Job Objects are still unavailable. The IPC has bounded frames, same-account DACLs, local-only pipes, live process-handle checks, executable identity checks, and a per-launch nonce/version handshake. This implementation has functional tests, not an independent security audit or broad Windows compatibility certification.

The application and installer remain unsigned. The installer is built; installation itself is not automated. The already-open older executable is preserved, and the updated standalone distribution has its own versioned filename.

## Evidence

The final `npm run release` build completed successfully and produced `OLUZA Shell_0.1.1_x64-setup.exe`. The packaged executable passed `npm run test:release` with Vite stopped, including native keyboard input, absence of the removed heading, the enabled/selectable Administrator option, and graceful app shutdown. The standalone copy is `release/oluza-shell-0.1.1.exe`.

- [Native UI report](native-smoke-report-v0.1.1.json)
- [Administrator integration report](administrator-smoke-report-v0.1.1.json)
- [Packaged release report](release-smoke-report-v0.1.1.json)
- [Administrator PowerShell and updated terminal layout](screenshots/administrator-v0.1.1.png)
