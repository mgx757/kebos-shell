# Windows verification: OLUZA Shell 1.8.0

Verified on 10 November 2026 on Windows 11 x64 (10.0.26200), Rust MSVC (toolchain on D:), Node 24, 6 logical CPUs. All runs unelevated, with the installed OLUZA Shell closed.

## What changed (`git log --oneline v1.5.0..HEAD`)

Milestones 1.6, 1.7 and 1.8. Version 1.7.0 was built but never published, so these notes cover everything since 1.5.0: edge-to-edge terminal with floating Copy, Clear and Save output buttons; compact shell list; About cleanup with Third-party licenses; prompt colour, copy/paste and zoom keys, usage visibility; pinned sessions; attention requests with sound and Agent notifications setup; one coloured status dot per tab; encrypted output kept across restarts; search all sessions; export output; custom keyboard shortcuts. kecode is not included.

**Found and fixed during this verification:** restored output and its divider were erased on screen, because ConPTY starts every shell with `ESC[2J`. Fixed in `5f36d23` (`scrollOnEraseInDisplay`: the clear now pushes the screen into scrollback). `test:desktop` now checks, in English and Arabic, that search all finds the restored output and that scrolling up shows the divider. Side effect: a `clear` or `cls` in a terminal also keeps the old screen in scrollback.

## Checks

| Check | Result |
| --- | --- |
| `npm run check`, clippy (all targets, `-D warnings`), `cargo fmt --check` | Passed, no warnings |
| `npm run test:core` | 343 passed, 0 failed, 8 ignored (one run, before the fix; the fix changed no Rust) |
| `npm run test:unit` | 48 passed |
| Native smoke (`test:desktop`), English and Arabic | Passed after the fix, including the new restored-output step in both languages and the floating Copy, Clear and Save output buttons |
| `npm run test:release` (packaged app) | Passed. The shipped app reads the real data folder, whose layout has custom tab names, so `restoreSessions` was set to false for the run; `settings.json` and `session-layout.json` were restored byte for byte afterwards |
| `npm run release` | Built and signed (`.sig` made). Not signed for Authenticode, as before |

Not run: `test:admin`, `test:update`, the soak test.

## Benchmarks (summary only, [core](bench/v1.8.0-core.json), [ui](bench/v1.8.0-ui.json); compared with v1.5.0)

| | v1.5.0 | v1.8.0 |
| --- | --- | --- |
| Core throughput, 100 MiB | 4.4 MiB/s | 4.9 MiB/s |
| 20 sessions spawned | 232 ms total | 599 ms total (mean 30 ms, max 117 ms) |
| Outside the job / leaked hosts / orphans after 50 sessions | 0 / 0 / 0 | 0 / 0 / 0 |
| UI flood, 100 MiB (v1.4.0 is the last UI baseline) | 32.9 s, max frame gap 33 ms | 25.3 s, max frame gap 17 ms, app peak 47 MiB |

Spawn time is about 2.6 times slower than v1.5.0 in this run. Nothing leaks and nothing runs outside the job, so it was not investigated; it may be machine load, and it is worth a look if it repeats.

## Screenshots inspected

Floating buttons ([en](screenshots/floating-buttons-en-v1.8.0.png), [ar](screenshots/floating-buttons-ar-v1.8.0.png)), search all ([en](screenshots/search-all-en-v1.8.0.png), [ar](screenshots/search-all-ar-v1.8.0.png)), keyboard shortcuts settings ([en](screenshots/shortcuts-en-v1.8.0.png), [ar](screenshots/shortcuts-ar-v1.8.0.png)) and the restored-output divider ([en](screenshots/restored-divider-en-v1.8.0.png), [ar](screenshots/restored-divider-ar-v1.8.0.png)). I opened: search-all-en, shortcuts-ar, restored-divider-ar (after the fix). The others were not opened. In the Arabic divider the terminal draws the Arabic text unshaped (xterm has no right-to-left shaping); the line is still readable as a divider.

## Manual steps (not run by an agent)

Update the installed 1.5.0 to 1.8.0 after the release is published. Set up Claude Code and Codex from Settings → Agent notifications and check the chime and the red dot with a real approval request.
