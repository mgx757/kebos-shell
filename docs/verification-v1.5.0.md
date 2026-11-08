# Windows verification: OLUZA Shell 1.5.0

Verified on 9 November 2026 on Windows 11 x64 (10.0.26200), Rust MSVC (toolchain on D:), Node 24, 6 logical CPUs. All runs unelevated.

## What changed (`git log --oneline v1.4.0..HEAD`)

- SSH hosts and sessions, all of `docs/prompts/12-m1.5-ssh.md`: back end (`3d3ebf0`) and the Hosts page, dialog and bars (`67dcd61`).
- Status marks follow activity for interactive programs, with "Waiting for you" (`92a0123`).
- Debug builds isolated from the installed app (`1d00ea6`).
- Rail badges move with their icons (`4aa7e32`).
- Release: version 1.5.0, bilingual CHANGELOG, `latest.json`, `release/notes-1.5.0.md`, and three new steps in `smoke-desktop.mjs`.

## Checks

| Check | Result |
| --- | --- |
| `npm run check`, clippy (all targets, `-D warnings`), `cargo fmt --check` | Passed, no warnings |
| `npm run test:core` | 293 passed, 0 failed, 8 ignored (one run) |
| `npm run test:unit` | 31 passed |
| Native smoke (`test:desktop`) | Passed, English and Arabic passes. New steps, once per language: Add host rejects the user name "bad user!" inline; the Hosts page lists the saved host; Connect (a fake `ssh.exe` through `OLUZA_SHELL_SSH_PATH`) shows the Disconnected bar with the last error; a busy command gone quiet while on another page shows the waiting dot. It needs the Vite dev server on port 1420, as before |
| `npm run release` | Passed; `OLUZA.Shell_1.5.0_x64-setup.exe` (3.27 MiB), `.sig` and `latest.json` in `release\`. SHA-256 `2ac0122be100a5d8c9e83bdc10c713fe42ccce0db0ec5d44869b505027978deb`. Unsigned for Authenticode, signed for the updater |

**Not run, on purpose:** `test:release` (packaged smoke) and `bench:ui`. The installed OLUZA Shell is running, and both need the machine and its WebView2 port to themselves. The user will check the installed update by hand. Also not run: `test:admin`, `test:update`, the soak test, and any test against a real SSH server (only the fake `ssh.exe`).

## Benchmark ([core](bench/v1.5.0-core.json), summary only)

Throughput about 4.4 MiB/s over 100 MiB (v1.4.0 4.65); 20 sessions spawned in about 232 ms (213); 0 ms outside the job, 0 console hosts left, 0 orphans after 50 sessions. The throughput drop of about 5% was not investigated.

## Screenshots inspected

Hosts page ([en](screenshots/hosts-en-v1.5.0.png), [ar](screenshots/hosts-ar-v1.5.0.png)), host dialog with the user-name error ([en](screenshots/host-dialog-en-v1.5.0.png), [ar](screenshots/host-dialog-ar-v1.5.0.png)), the Disconnected bar ([en](screenshots/disconnected-en-v1.5.0.png), [ar](screenshots/disconnected-ar-v1.5.0.png)) and the waiting dot ([en](screenshots/waiting-en-v1.5.0.png), [ar](screenshots/waiting-ar-v1.5.0.png)). I looked at hosts-ar, waiting-en, host-dialog-ar and disconnected-en; the other four were not opened. The Arabic dialog has tight spacing between labels and fields; it is readable and was left alone. The Arabic hosts page shows two "Build box" cards because the English pass saved one first (same data folder).

## Manual steps (not run by an agent)

Update the installed 1.4.0 to 1.5.0 after the release is published, and connect to a real SSH server (key, password prompt, host-key question, a dropped connection and Reconnect).
