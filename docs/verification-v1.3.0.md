# Windows verification: OLUZA Shell 1.3.0

Verified on 8 November 2026 on Windows 11 x64 (10.0.26200), Rust MSVC (toolchain on D:), Node 24, 6 logical CPUs. All runs unelevated.

## What changed (`git log --oneline v1.2.0..HEAD`)

- Translation infrastructure and language setting (`bb80afa`); Arabic interface with RTL (`52fdfd1`).
- Light theme and terminal colour schemes (`afac4e5`).
- WebGL rendering for visible panels, hidden-panel layout fix and flood-stall fix (`ec01186`, `4721142`, `aacf7b8`). GPU rendering is **off by default and marked experimental** (`25aaf75`, settings schema 8).
- Command status on tabs, OSC 133 (`a5d2dfa`).
- Collapsible side rail (`f325e82`).
- Release: version 1.3.0, bilingual CHANGELOG, `bench/v1.3.0.json`, Arabic-Indic digits in two Arabic strings changed to Western digits, and the smoke tests below.

## Checks

| Check | Result |
| --- | --- |
| `npm run check`, clippy (all targets), `cargo fmt --check` | Passed, no warnings |
| `npm run test:core` | 260 passed, 0 failed, 7 ignored (one run) |
| `npm run test:unit` | 16 passed |
| Native smoke (`test:desktop`) | Passed. New steps: the rail collapses and expands; a second launch with the language forced to Arabic checks `dir="rtl"`, `lang="ar"`, the translated rail label (`التنقل الرئيسي`) and that the panel path stays LTR |
| `npm run release` | Passed; `OLUZA.Shell_1.3.0_x64-setup.exe` (3.19 MiB), `.sig` and `latest.json` in `release\`. SHA-256 `9fab05de2bd3c8bf0f3acc21a89e317367906ca7b08e12ee90d1457c28f2f4cd`. Unsigned for Authenticode, signed for the updater |
| Packaged smoke (`test:release`) | Passed after three script fixes (below) |

Script fixes needed to run against this machine's real profile: the settings guard still said `schemaVersion <= 5` (now 10); the test now clicks a *visible* PowerShell tab; and it turns GPU rendering off for the run (the profile has it on, and WebGL text is not in the DOM the test reads). The profile's `settings.json` is restored afterwards.

Not run: `test:admin`, `test:update`, the soak test. The 10-session flood benchmark does not exist in `bench:ui`; only the 100 MiB flood was measured.

## Benchmarks (median of 3; [data](bench/v1.3.0.json))

| | v1.2.0 | v1.3.0 |
| --- | --- | --- |
| Engine throughput | 4.58 MiB/s | 4.77 MiB/s |
| Mean start of one session | 10.4 ms | 10.2 ms |
| Time outside its job | 0 | 0 |
| Monitor CPU, 10 projects | 0.091 % | 0.103 % |
| Refreshing every process | 0.229 % | 0.166 % |
| System usage sampler | 0 % | 0 % |

UI, 100 MiB flood (DOM renderer, GPU off): about 24.1 s, 1,443 to 1,612 frames, median longest frame gap **33.6 ms**. **Run 3 had a 2,333 ms gap** (29.2 s total); runs 1 and 2 had 33.6 and 33.3 ms. Not investigated, so the 200 ms target is met by the median but not by every run.

## Screenshots inspected

[Settings in Arabic](screenshots/ar-settings-v1.3.0.png) and [Sessions in the light theme](screenshots/light-sessions-v1.3.0.png) were looked at; both read correctly (mirrored layout, rail on the right, Latin paths and versions left-to-right). The settings shot exposed "١٦" in two strings, fixed. Captured but not inspected: [terminal](screenshots/ar-terminal-v1.3.0.png), [sessions](screenshots/ar-sessions-v1.3.0.png), [projects](screenshots/ar-projects-v1.3.0.png), [about](screenshots/ar-about-v1.3.0.png), [palette](screenshots/ar-palette-v1.3.0.png).

## Manual step (not run by an agent)

**Update from 1.2.0 to 1.3.0.** Install 1.2.0, press "Check for updates", install 1.3.0, and check that projects, layout and settings survive (settings migrate from schema 9 to 10 and earlier). Possible only after the release is published.
