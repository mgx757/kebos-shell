# Windows verification: OLUZA Shell 0.3.0

Verified on 6 November 2026 on Windows 11 x64 (10.0.26200), Rust MSVC (toolchain on D:), Node 24, 6 logical CPUs. All runs unelevated.

## What changed (`git log --oneline v0.2.2..HEAD`)

- Legacy portable-pty backend removed (`29dbe85`, `1c31499`).
- Versioned `settings.json` and a Terminal section (`6c497de`).
- Detected shells: PowerShell 7, Git Bash, WSL (`cf0d15c`).
- Project environment variables, Credential Manager secrets, profile switch; projects schema 3 (`36810a5`).
- Folder tracking, rename, reorder, session restore (`8cc58d1`).
- Terminal search, links, command palette (`e343591`).

## Checks

| Check | Result |
| --- | --- |
| `npm run check`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` | Passed |
| `npm run test:unit` | 5 passed |
| `npm run test:core` | 137 passed, 0 failed, 5 ignored (benches), one run (87 s); not repeated because nothing failed or looked flaky |
| Native smoke (`test:desktop`) | Passed, 15 checks ([report](native-smoke-report-v0.3.0.json)) |
| `npm run release` | Passed; `OLUZA Shell_0.3.0_x64-setup.exe` (2.13 MiB) |
| Packaged smoke (`test:release`) | Passed ([report](release-smoke-report-v0.3.0.json), [screenshot](screenshots/release-terminal-v0.3.0.png)) |

## Benchmarks (`bench:core`, median of 3; [data](bench/v0.3.0.json))

| Median of 3 runs | v0.2.2 | v0.3.0 | Change |
| --- | --- | --- | --- |
| Engine: 100 MiB printed, until the last byte | 19.4 s | 20.3 s | +5% |
| Engine: throughput | 5.65 MiB/s | 5.39 MiB/s | -5% |
| 20 sessions started in a row | 191 ms | 192 ms | +1% |
| Time a shell ran outside its job (mean / worst) | 0 / 0 ms | 0 / 0 ms | — |
| Console hosts left (20 starts / 50 quick sessions) | 0 / 0 | 0 / 0 | — |
| Monitor CPU, 10 projects | 0.13 % | 0.06 % | -50% |

`bench:ui` was not run (not required for this release); its 0.2.2 figures are unchanged in the table above in `bench/v0.2.2.json`.

## Shells tested

- **Tested natively:** Windows PowerShell 5.1, CMD (smoke tests); Git Bash and the Ubuntu WSL distribution are detected and listed (Rust tests cover detection, quoting, WSL cleanup).
- **Skipped:** PowerShell 7 (not installed; the menu shows "Not installed"). `podman-machine-default` appears in the menu as a detected WSL distribution and was never started, per project rules.

## Screenshots inspected

[Search](screenshots/search-v0.3.0.png), [command palette](screenshots/palette-v0.3.0.png), [new-session shell menu](screenshots/new-session-menu-v0.3.0.png), [Settings](screenshots/settings-v0.3.0.png). The project environment section has no screenshot (no script opens that dialog) and was not looked at; the smoke and Rust tests cover its behaviour. The captured debug-build status bar reads v0.2.2 because the debug binary had not been rebuilt; the packaged build reads v0.3.0 in the release smoke.

## Limits

- WSL processes can outlive a crash of the app (`wsl-best-effort`).
- Administrator sessions are not restored.
- The command palette title sits tight against its input.

SHA-256 hashes are in `release/SHA256SUMS.txt` (not committed; `release/` is ignored).
