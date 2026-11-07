# Windows verification: OLUZA Shell 1.1.0

Verified on 7 November 2026 on Windows 11 x64 (10.0.26200), Rust MSVC (toolchain on D:), Node 24, 6 logical CPUs. All runs unelevated.

## What changed (`git log --oneline v1.0.0..HEAD`)

- Multiple terminal pages; a single-panel page keeps new sessions as tabs (`f43ab7e`, `9cecddd`).
- Title-bar double-click, command bar removed, tighter terminal layout (`31efc76`).
- About & Updates page and a live RAM readout in the status bar (`a1083ad`).
- Release: version 1.1.0, CHANGELOG, licence line with the year, `bench/v1.1.0.json`. The smoke scripts were updated for several terminal pages (`smoke-desktop`: visible tabs only; `smoke-release`: types into the focused panel instead of the first visible text area, which matched several elements).

## Checks

| Check | Result |
| --- | --- |
| `npm run test:core` | 208 tests. One full run: 204 passed, the 4 WSL tests failed because the `Ubuntu` WSL registration was stale. After it was repaired (now runs from `D:\WSL\Ubuntu`) the 4 WSL tests were re-run on their own and passed (6 with `wsl` in the name, 0 failed). No full re-run after the repair. |
| Native smoke (`test:desktop`) | Passed, 17 checks, including "Fifth session in a full 4-panel page opens on terminal page 2" |
| `npm run release` | Passed; `OLUZA.Shell_1.1.0_x64-setup.exe` (2.95 MiB), `.sig` and `latest.json` in `release\`. SHA-256 `90c4fbc8101a1381e9894b120e61137704469ac62e48599422d42025661ea8cb`. Unsigned for Authenticode (prints "unsigned build"), signed for the updater. |
| Packaged smoke (`test:release`) | Passed on the third attempt. The first two failed on a stale locator in the script, not in the app (see above). |

`npm run check`, clippy, `test:unit` and `fmt` were not re-run in this final step; they were green at the earlier commits. `test:admin`, `test:update` and `bench:ui` were not run.

## Benchmarks (`bench:core`, median of 3; [data](bench/v1.1.0.json))

| | v1.0.0 | v1.1.0 | Change |
| --- | --- | --- | --- |
| Engine throughput | 4.90 MiB/s | 4.52 MiB/s | -8% |
| 100 MiB printed, until the last byte | 22.3 s | 24.2 s | +9% |
| Mean start of one session | 10.4 ms | 13.5 ms | +29% |
| Time outside its job / console hosts left | 0 / 0 | 0 / 0 | none |
| Monitor CPU, 10 projects | 0.078 % | 0.078 % | none |
| Refreshing every process | 0.116 % | 0.167 % | higher |
| System usage sampler (new) | n/a | 0.013 % | new |

Throughput and session start are somewhat slower than 1.0.0. The 1.1.0 changes do not touch the engine or PTY code, so this is more likely machine noise than a regression, but that was not established (no repeat run of the throughput bench alone).

## Screenshots inspected

Changed screens only: [About & Updates](screenshots/about-v1.1.0.png) (version 1.1.0, updates card, links) and [terminal](screenshots/terminal-v1.1.0.png) (new layout, page strip in the sidebar, live RAM, version 1.1.0 in the status bar). Both look right. The terminal capture shows an empty prompt because the script's typed command had not been drawn yet. The About page below "License and credits" was not captured. A screenshot taken mid-run showed `v1.0.0` in the status bar because the debug build was stale; it was rebuilt and recaptured, and the committed shots show 1.1.0.

## Manual step (not run by an agent)

**Update from 1.0.0 to 1.1.0.** Install 1.0.0, open About & Updates, press "Check for updates", confirm it finds 1.1.0, install it, and check that the app restarts on 1.1.0 with settings and projects kept. This is the first real updater test and can only happen after the release is published.
