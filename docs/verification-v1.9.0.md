# Windows verification: OLUZA Shell 1.9.0

Verified on 11 November 2026 on Windows 11 x64 (10.0.26200), Rust MSVC (toolchain on D:), Node 24, 6 logical CPUs. All runs unelevated, with the installed OLUZA Shell closed.

## What changed (`git log --oneline v1.8.0..HEAD`)

Milestone 1.9: the Health page (memory now, chart over 1 h / 24 h / 7 days, per-tab table, Free memory, CSV export, Clear history, leak watch), daily reports kept for 90 days with **Export all reports** (.zip of .json files), the "Reduce memory while minimized" setting, the platform refactor (all Windows APIs behind traits; internal groundwork for Linux), restored output kept above the new shell with `cls` behaving normally, and the always-English divider.

**Found and fixed during this verification:**

- The Health range toggle wrapped ("7 days") in English and overlapped in Arabic. Fixed with `white-space: nowrap` in `src/styles.css`; checked in a new screenshot.
- `test:desktop` expected an Arabic restored-output divider, but the divider is always English now. The Arabic step searches for `Restored output from`.

## Checks

| Check | Result |
| --- | --- |
| `npm run check`, clippy (all targets, `-D warnings`), `cargo fmt --check` | Passed, no warnings |
| `npm run test:core` | 374 passed, 0 failed, 9 ignored |
| `npm run test:unit` | 48 passed |
| Native smoke (`test:desktop`), English and Arabic | Passed (45 checks). New steps, in both languages: the Health page opens and shows three non-zero numbers; the Reports list renders; **Export all reports** writes a .zip that holds at least one .json (the native save dialog can't be driven, so the step calls `export_health_reports` with a path and lists the archive with `tar -tf`) |
| `npm run test:release` (packaged app) | Passed. As in 1.8.0, the shipped app reads the real data folder, whose layout has custom tab names, so `restoreSessions` was set to false for the run; `settings.json` and `session-layout.json` were restored byte for byte (SHA-256 checked) |
| `npm run release` | Rebuilt after the Arabic figure fix; built and signed (`.sig` made). Not signed for Authenticode; the notes explain the SmartScreen warning and the SHA-256 check |

Not run: `test:admin`, `test:update`, the soak test.

## Benchmarks (summary only, [core](bench/v1.9.0-core.json), [ui](bench/v1.9.0-ui.json); compared with v1.8.0)

| | v1.8.0 | v1.9.0 |
| --- | --- | --- |
| Core throughput, 100 MiB | 4.9 MiB/s | 5.1 MiB/s |
| 20 sessions spawned | 599 ms total (mean 30 ms, max 117 ms) | 198 ms total (mean 9.9 ms, max 19 ms) |
| Outside the job / leaked hosts / orphans after 50 sessions | 0 / 0 / 0 | 0 / 0 / 0 |
| UI flood, 100 MiB: render time | 25.3 s | 26.0 s |
| UI flood: max frame gap (median of 3 runs) | 17 ms | 17 ms (re-run after release: 17, 17, 17 ms) |
| UI flood: app peak working set | 47 MiB | 47 MiB |

**Re-checked:** the 417 ms and 1.6 s gaps did not repeat. With the Health sampler on, off, and forced to every 3 s, the worst gap was 16.8–17 ms in all 9 runs, so the sampler is not the cause (it already runs on its own thread). The earlier spikes are put down to machine load during that run. The installer was rebuilt for the Arabic memory-figure fix (LTR isolate around number and unit); its SHA-256 is in the notes.

## Screenshots inspected

Health page: [en](screenshots/health-en-v1.9.0.png), [ar](screenshots/health-ar-v1.9.0.png). I opened both, before and after the toggle fix, and the second ar one after. In Arabic the memory figures show the unit before the number ("MB 262"), because the number and unit are shown as one right-to-left run; it is readable, and not changed in this release.

## Manual steps (not run by an agent)

Update the installed 1.8.0 to 1.9.0 after the release is published. Leave the app running for a day and check that Health shows a daily report and that **Export all reports** saves a .zip through the real save dialog.
