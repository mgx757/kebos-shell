# Windows verification: OLUZA Shell 1.7.0

Verified on 9 November 2026 on Windows 11 x64 (10.0.26200), Rust MSVC (toolchain on D:), Node 24, 6 logical CPUs. All runs unelevated.

## What changed (`git log --oneline v1.5.0..HEAD`)

Milestones 1.6 and 1.7: slim panel bar with Copy and Clear, edge-to-edge terminal with inner padding, compact shell list, About cleanup with Third-party licenses, new settings (prompt colour, copy/paste and zoom keys, usage visibility), pinned sessions that outlive the window, attention requests with sound, one coloured status dot per tab (green, orange, red). kecode was added and removed before any release and is not part of 1.7.0.

## Checks

| Check | Result |
| --- | --- |
| `npm run check`, clippy (all targets, `-D warnings`), `cargo fmt --check` | Passed, no warnings |
| `npm run test:core` | 327 passed, 0 failed, 8 ignored (one run) |
| `npm run test:unit` | 35 passed (after the dot change) |
| Native smoke (`test:desktop`), English and Arabic | Passed, re-run after the dot change (selectors updated: the dot is orange, then green; the ring and red dot checked in both languages). New steps, once per language: the slim bar's Copy and Clear buttons work. Once, between the two passes: one pinned session is still running, and still pinned, after the window closes and the app is launched again. The smoke test only clicks Copy and Clear; it does not check the clipboard or the cleared display. |

Flaky tests: `pwsh_reports_command_states` and `the_waiter_blocks…` both passed in the full `test:core` run, so no re-runs were needed.

**Not run, on purpose:** `test:release` (packaged smoke) and `bench:ui`. The installed OLUZA Shell is running, and both need the machine and its WebView2 port to themselves. Also not run: `test:admin`, `test:update`, the soak test. The installer was built unsigned for Authenticode, as before; the updater signature (`.sig`) is made.

## Benchmark ([core](bench/v1.7.0-core.json), summary only)

Throughput about 5.0 MiB/s over 100 MiB (v1.5.0 4.4); 20 sessions spawned in about 204 ms (232); 0 ms outside the job, 0 leaked hosts, 0 orphans after 50 sessions.

## Screenshots inspected

Panel bar ([en](screenshots/panel-bar-en-v1.7.0.png), [ar](screenshots/panel-bar-ar-v1.7.0.png)), the + menu ([en](screenshots/new-menu-en-v1.7.0.png), [ar](screenshots/new-menu-ar-v1.7.0.png)), Settings ([en](screenshots/settings-agents-en-v1.7.0.png), [ar](screenshots/settings-agents-ar-v1.7.0.png), top: [en](screenshots/settings-top-en-v1.7.0.png), [ar](screenshots/settings-top-ar-v1.7.0.png)), About ([en](screenshots/about-en-v1.7.0.png), [ar](screenshots/about-ar-v1.7.0.png)), a pinned tab ([en](screenshots/pinned-tab-en-v1.7.0.png), [ar](screenshots/pinned-tab-ar-v1.7.0.png)) and the tab dots: red ([en](screenshots/attention-en-v1.7.0.png), [ar](screenshots/attention-ar-v1.7.0.png)), green with a ring ([en](screenshots/tab-ring-en-v1.7.0.png), [ar](screenshots/tab-ring-ar-v1.7.0.png)). I opened: settings-agents-ar, pinned-tab-en, new-menu-ar, attention-en, attention-ar. The others were not opened.

## Manual steps (not run by an agent)

Update the installed 1.5.0 to 1.7.0 after the release is published. Set up Claude Code and Codex from Settings → Agent notifications and check the chime and the red dot with a real approval request.

**Dot change:** after the first pass, the tab marks (✓, ✕, "!", spinner) were replaced by one coloured dot. Re-run for that change only: `npm run check`, `test:unit`, `test:desktop` in English and Arabic. No Rust changed, so no clippy; `test:core` and the benchmark were not repeated.
