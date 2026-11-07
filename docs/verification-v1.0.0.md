# Windows verification: OLUZA Shell 1.0.0

Verified on 7 November 2026 on Windows 11 x64 (10.0.26200), Rust MSVC (toolchain on D:), Node 24, 6 logical CPUs. All runs unelevated.

## What changed (`git log --oneline v0.4.0..HEAD`)

- Performance targets met on a release build (`0e0f83d`), threat model, property tests and surface review (`876c8f8`), signed automatic updates (`cb2c2a7`), `cargo audit` and a yanked dependency updated (`50ff648`), soak test (`bedaad9`).
- Part E: `scripts/sign.ps1` wired in as `bundle.windows.signCommand` (prints "unsigned build" without `OLUZA_SIGN_THUMBPRINT`), `scripts/clean-install.wsb`, `CHANGELOG.md`, a user guide in the README, `.gitattributes` (`export-ignore` for `docs/prompts`, `CLAUDE.md`, `docs/ui-redesign-prompt.md`), version 1.0.0.
- `scripts/smoke-release.mjs` was made tolerant of restored sessions: the machine's saved layout restores three PowerShell tabs, which made its locators match more than one element. It now uses the first match and the active tab's session. The app was fine (the log shows the three sessions created).

## Checks

| Check | Result |
| --- | --- |
| `npm run check`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` | Passed |
| `npm run test:unit` | 9 passed |
| `npm run test:core`, three runs | 203 passed, 0 failed, 6 ignored (benches) in each (96 s, 89 s, 89 s) |
| Native smoke (`test:desktop`) | Passed, 16 checks |
| `npm run release` | Passed; installer, `.sig` and `latest.json` in `release\` |
| Packaged smoke (`test:release`) | Passed (packaged assets, native keyboard, graceful shutdown) |

Screenshots inspected once: the four-panel terminal, Projects with a running project, and Settings. All look right (version shows v1.0.0 in the status bar).

## Benchmarks (median of 3; [data](bench/v1.0.0.json))

| | 0.4.0 | 1.0.0 |
| --- | --- | --- |
| Engine throughput | 4.94 MiB/s | 4.90 MiB/s (4.88, 4.90, 4.98) |
| Monitor CPU, 10 projects | 0.08 % | 0.078 % |
| Console hosts left (20 starts / 50 sessions) | 0 / 0 | 0 / 0 |
| Time outside the job | 0 ms | 0 ms |
| UI flood, 100 MiB: longest frame gap | not run | 16.9 ms (one run; app peak working set 41.6 MiB, whole tree 844 MiB) |

Start-up, idle memory and the 10-session flood on a release build were recorded in `docs/bench/README.md` in part A (1.19 s, 31.7 MiB, 167 ms).

## Hashes (SHA-256)

| File | Hash |
| --- | --- |
| `OLUZA.Shell_1.0.0_x64-setup.exe` | `169989b5f18d9da386f919c8105cc9bb096aed727dec92f3502c193f64573656` |
| `OLUZA.Shell_1.0.0_x64-setup.exe.sig` | `435f03d38fc06b3fe8b17fab220c95280fa6ad207c585febd8073c77118eabb1` |
| `latest.json` | `05e0212ef8afeaadbb72718075691802cc109a054d0167b593c8c600b20a094d` |

## Manual checklist (not run by an agent)

1. `npm run test:admin` (answer the UAC prompts; run unelevated).
2. Install in Windows Sandbox: open `scripts\clean-install.wsb`, run the installer from the mapped `release` folder, start the app from the Start Menu, open a PowerShell session.
3. The crash-notification test on the installed copy: a project with the command `exit 1`, restart "Never", Alerts on; start it and expect a toast under the name OLUZA Shell and a click that opens Projects.
4. **Update a real installed 1.0.0 to a test 1.0.1 through the updater.** Install 1.0.0, publish a test 1.0.1 (signed with the real key, to a place the app is pointed at), use Settings → Updates, and check the notes, the list of what will stop, the install, and that the app comes back as 1.0.1.
5. **24-hour soak: check private bytes first.** `npm run soak -- --hours 24`; read the private-bytes trend in `test-results/soak-<time>.csv` before the handles and threads, then the summary line.
6. Windows 10 1809, if available.
7. Code signing, once a certificate exists (`OLUZA_SIGN_THUMBPRINT`).

## Limits

- The installer has no Windows code signature (SmartScreen warns).
- WSL processes can outlive a crash of the app (`wsl-best-effort`).
- Administrator sessions are not restored.
- The updater was verified against a fake 1.0.1 and never installed anything in tests; step 4 is its first real run.
- `bench:ui` was run once, not three times.
