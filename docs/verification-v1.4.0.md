# Windows verification: OLUZA Shell 1.4.0

Verified on 8 November 2026 on Windows 11 x64 (10.0.26200), Rust MSVC (toolchain on D:), Node 24, 6 logical CPUs. All runs unelevated.

## What changed (`git log --oneline v1.3.0..HEAD`)

- Update notice, hover rail, coloured prompt (`e0b04db`); GPU usage in the status bar (`906b319`); tab groups (`0a27719`, collapse in `3f41f17`); English by default (`3f41f17`).
- Flood-stall findings (`7264397`) and the terminal stall watchdog with its "Reset terminal" bar (`0b58c32`).
- Release: version 1.4.0, bilingual CHANGELOG and `latest.json`, `release/notes-1.4.0.md`, the fixes below.

## Checks

| Check | Result |
| --- | --- |
| `npm run check`, clippy (all targets), `cargo fmt --check` | Passed, no warnings. `cargo fmt` first reformatted `diagnostics.rs`, `gpu.rs`, `settings.rs` |
| `npm run test:core` | 269 passed, 0 failed, 8 ignored (one run) |
| `npm run test:unit` | 28 passed |
| Native smoke (`test:desktop`) | Passed, English and Arabic passes. New step: GPU value in the status bar (or hidden) |
| `npm run release` | Passed; `OLUZA.Shell_1.4.0_x64-setup.exe` (3.21 MiB), `.sig` and `latest.json` in `release\`. SHA-256 `aa47c368877fae09c95f409329d4be3d47a92fd6f9e2d66122f984688f14fd3a`. Unsigned for Authenticode, signed for the updater |

Fixes found while running the checks:

- `smoke-desktop.mjs` did not parse at HEAD (two `const chips`, two `const before`). Renamed.
- Its tab-group steps counted rendered tabs, which collapsed groups no longer render; they now use the back end's session list (group contents compared as sets). The rail step waits for the panel to finish sliding open before measuring its width.
- The "Output stopped" bar had near-invisible note text in the light theme (dark text on a translucent amber over the dark terminal). It now has an opaque themed background (`src/styles.css`).

Not run: `test:release` (packaged smoke), `test:admin`, `test:update`, the soak test, the 10-session flood bench.

## Terminal stall bar, checked in the running app

The app has no stall test hook, so a one-off script swallowed the page's 0 ms timers (xterm's write queue then never runs a callback) and printed 200 lines. After about 5 s the bar appeared: "Output stopped", its note, and **Reset terminal**. Clicking Reset removed the bar. The note text was unreadable in the light theme, which is the CSS fix above; it was **not re-checked after the fix**.

## Benchmarks ([core](bench/v1.4.0-core.json), [ui](bench/v1.4.0-ui.json))

Core: throughput 4.65 MiB/s (v1.3.0 4.77), 20 sessions in 213 ms (205), 0 ms outside the job, 0 console hosts left; the core bench has no other change worth listing.

UI, 100 MiB flood, DOM renderer: frame gaps 33.1, 17.3 and **401.6 ms** (median 33.1 ms); render time 27.3, 32.9 and **61.7 s**. Run 3 was slower and had a 402 ms gap; not investigated, so the 200 ms target is met by the median but not by every run.

## Screenshots inspected

[Tab groups](screenshots/tab-groups-v1.4.0.png) (two chips, group 2 expanded, GPU in the status bar) and [Arabic terminal](screenshots/arabic-terminal-v1.4.0.png) (mirrored, GPU value left-to-right) read correctly. The captured [rail-open](screenshots/rail-open-v1.4.0.png) was not looked at. They show "v1.3.0" because the debug build was not rebuilt.

## Manual steps (not run by an agent)

Update from 1.3.0 to 1.4.0 after the release is published, and the in-app update banner against a real newer version.
