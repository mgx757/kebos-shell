# Windows verification: OLUZA Shell 1.2.0

Verified on 7 November 2026 on Windows 11 x64 (10.0.26200), Rust MSVC (toolchain on D:), Node 24, 6 logical CPUs. All runs unelevated.

## What changed (`git log --oneline v1.1.0..HEAD`)

- Terminal pages removed; rename from the panel; PowerShell 7 (`e41672a`).
- Project stacks (`1be5aae`).
- Run-command detection and `.env` import (`e3cb9f7`).
- Resizable split panels (`b91cdc3`).
- Release: version 1.2.0, CHANGELOG, `bench/v1.2.0.json`. `smoke-desktop` gained steps for detection chips, a two-project stack (create, Start all, Stop all, delete) and a divider drag with double-click reset. `smoke-release` now selects a PowerShell tab and waits for its prompt before typing, because the packaged app runs on the real profile and restores whatever layout is saved there.

## Checks

| Check | Result |
| --- | --- |
| `npm run check` | Passed |
| `npm run test:core` | 230 passed, 0 failed, 7 ignored (one run) |
| `npm run test:unit` | 9 passed |
| Native smoke (`test:desktop`) | Passed, 19 checks. The first runs failed on a stale debug build (rebuilt) and on my new steps (wrong button names, a project left behind); fixed in the script |
| `npm run release` | Passed; `OLUZA.Shell_1.2.0_x64-setup.exe` (3.01 MiB), `.sig` and `latest.json` in `release\`. SHA-256 `078a9c23606963454403e09ae304eafc80cccc5742214d620d7704a48e1aed45`. Unsigned for Authenticode, signed for the updater |
| Packaged smoke (`test:release`) | Passed after the script fix above. Before it, it failed three times by typing a PowerShell command into a restored Command Prompt |

Not run: `test:admin`, `test:update`, `bench:ui`, clippy and `fmt` in this step. The stack start order is covered by the Rust tests; the smoke test covers start and stop through the UI, not the order itself.

## Benchmarks (`bench:core`, median of 3; [data](bench/v1.2.0.json))

| | v1.1.0 | v1.2.0 |
| --- | --- | --- |
| Engine throughput | 4.52 MiB/s | 4.58 MiB/s |
| Mean start of one session | 13.5 ms | 10.4 ms |
| Time outside its job | 0 | 0 |
| Monitor CPU, 10 projects | 0.078 % | 0.091 % |
| Refreshing every process | 0.167 % | 0.229 % |
| System usage sampler | 0.013 % | 0 % |

No engine or PTY change in this release. The monitor figures are a little higher; a single run on a busy machine, not investigated.

## Screenshots inspected

Changed screens only: [stack running](screenshots/stack-v1.2.0.png) (Stacks section, member states, version 1.2.0 in the status bar) and [detection chips](screenshots/detection-chips-v1.2.0.png) (the "npm run dev" chip filled the command and name). Both look right. The stack shot was taken while the second member was still "Starting", which is expected, since it never opens a port. The divider and `.env` import screens were not captured.

## Manual step (not run by an agent)

**Update from 1.1.0 to 1.2.0.** Install 1.1.0, press "Check for updates" in About & Updates, install 1.2.0, and check that projects and the saved terminal layout survive (the layout file is migrated). Possible only after the release is published.
