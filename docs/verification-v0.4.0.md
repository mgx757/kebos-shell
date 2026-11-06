# Windows verification: OLUZA Shell 0.4.0

Verified on 6 November 2026 on Windows 11 x64 (10.0.26200), Rust MSVC (toolchain on D:), Node 22, 6 logical CPUs. All runs unelevated.

## What changed (`git log --oneline v0.3.0..HEAD`)

- Tool WSL distributions hidden by default, palette spacing, environment section screenshot (`296777d`).
- Listening ports per project and a Ready state (`102c3d7`).
- 10-minute usage history and sparkline (`8154398`).
- Windows notifications for crashes and resource limits; projects schema 4 (`412bf0b`).
- Release: the monitor benchmark now includes the 1 s port check and gives every project a listening port; the smoke test checks a `TcpListener` project; the screenshot script captures the Alerts section and a running project.

## Checks

| Check | Result |
| --- | --- |
| `npm run check`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` | Passed |
| `npm run test:unit` | 5 passed |
| `npm run test:core` | 158 passed, 0 failed, 5 ignored (benches), one run (89 s) |
| Native smoke (`test:desktop`) | Passed, 16 checks, including "a project with a TcpListener shows its port and turns Ready" ([report](native-smoke-report-v0.4.0.json)) |
| `npm run release` | Passed; `OLUZA Shell_0.4.0_x64-setup.exe` (2.16 MiB) |
| Packaged smoke (`test:release`) | Passed ([report](release-smoke-report-v0.4.0.json), [screenshot](screenshots/release-terminal-v0.4.0.png)) |

`prettier --check` still reports line-ending warnings in files that already had them in 0.3.0; no new files are affected.

## Monitor CPU (target: under 2%)

10 projects, each holding a listening port, measured through the monitor's real loop: a 1 s tick that takes a full sample every 2 s and the port check in between. Debug build, 6 CPUs.

| | Share of the machine |
| --- | --- |
| Monitor, full sample + 1 s port check | 0.078 % median (runs: 0.078, 0.078, 0.065) |
| Refreshing every process, as 0.2.1 did | 0.142 % median (runs: 0.103, 0.142, 0.142) |

## Benchmarks (`bench:core`, median of 3; [data](bench/v0.4.0.json))

| Median of 3 runs | v0.3.0 | v0.4.0 | Change |
| --- | --- | --- | --- |
| Engine: 100 MiB printed, until the last byte | 20.3 s | 22.2 s | +9% |
| Engine: throughput | 5.39 MiB/s | 4.94 MiB/s | -8% |
| 20 sessions started in a row | 192 ms | 203 ms | +6% |
| Time a shell ran outside its job (mean / worst) | 0 / 0 ms | 0 / 0 ms | — |
| Console hosts left (20 starts / 50 quick sessions) | 0 / 0 | 0 / 0 | — |
| Monitor CPU, 10 projects (now with ports and the port check) | 0.06 % | 0.08 % | +20% (0.02 points) |

**Throughput is about 8% below 0.3.0, and the cause is not established.** A second run of the throughput bench alone gave 4.82, 4.89 and 4.85 MiB/s, so it is not one noisy run (0.3.0's own three runs ranged 5.27–5.68). The diff of `engine/` and the output path since 0.3.0 touches only exit hooks, port memory and readiness, none of it on the byte path, so a machine difference between sessions is possible. The 0.3.0 build was not re-run side by side. Treat this as an open item for 0.4.1.

`bench:ui` was not run.

## Screenshots inspected

Only new screens: [ports, Ready and the sparkline on a running card](screenshots/project-running-v0.4.0.png) and [the Alerts section](screenshots/project-alerts-v0.4.0.png). Both look right. The sparkline's tooltip appears only on hover and was not captured.

## Toast identity in the installed app

Notifications use the app's own identity when run from an install and PowerShell's identity from a build under `target\`. The identity of an installed copy is the AppUserModelID `com.oluza.shell`. The Tauri NSIS template sets it on the Start Menu shortcut (and the desktop shortcut) through its `SetLnkAppUserModelId` macro, from the bundle identifier. The generated `installer.nsi` for 0.4.0 has `BUNDLEID "com.oluza.shell"` and calls the macro right after `CreateShortcut`. No installer change was needed. This was read from the generated installer, not observed on an installed copy; step 1 below confirms it.

## Manual steps (not run by an agent)

1. **Install 0.4.0 and trigger a crash alert.** Run `release\OLUZA Shell_0.4.0_x64-setup.exe` (per user). Start OLUZA Shell from the Start Menu. Add a project with the command `exit 1`, restart "Never", and "Alerts" on (the default). Start it. Expect a Windows toast titled with the project's name, shown under the name OLUZA Shell (not Windows PowerShell), and a click on it brings the window to the Projects page. Stop and Restart must send nothing. In PowerShell, `Get-StartApps | Where-Object Name -like 'OLUZA*'` should list the app with the ID `com.oluza.shell`.
2. If the toast is missing, check Settings → Notifications is on, Windows Focus Assist is off, and the app's notifications are allowed in Windows Settings.
3. With a project listening on a port already used by another program, start it and check the "Port … is in use by …" toast in the app.

## Limits

- WSL processes can outlive a crash of the app (`wsl-best-effort`).
- Administrator sessions are not restored.
- WSL projects show "—" for ports and are never Ready.
- Notifications were not observed on an installed copy (see above).
- Engine throughput is below 0.3.0 for a reason not found (see Benchmarks).

SHA-256 hashes are in `release/SHA256SUMS.txt` (not committed; `release/` is ignored).
