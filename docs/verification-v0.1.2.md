# Windows verification — OLUZA Shell 0.1.2

Verified on 27 October 2026 on Windows 11 x64 (10.0.26200), Git 2.55, Rust MSVC stable.

## What changed

- The frontend was redesigned ("Ink": ink surfaces, paper text, one amber accent, bundled Space Grotesk, striped monogram numerals). The previous UI is kept outside Git in `_backup/`.
- One fix was needed after running the redesign in the native app: the Projects empty-state heading was reworded by the redesign and no longer matched the smoke test. It was restored to "A home for every project." (the UI was changed, not the test).
- The project is now a Git repository, with CI (`.github/workflows/ci.yml`) running build, Clippy and core tests on `windows-latest`.
- `scripts/smoke-release.mjs` now reads the expected version from `package.json` instead of the hardcoded `0.1.1`. `scripts/capture-screenshots.mjs` was added to regenerate documentation screenshots.
- No Rust backend, `src/api.ts`, `src/workspace.ts` or `src/types.ts` changes. Version bumped to 0.1.2 only.

## Verification

| Check                                | Result and evidence                                                                                                                                                                                               |
| ------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `npm run build`                      | Passed (tsc + Vite), rerun after the version bump                                                                                                                                                                 |
| `npm run check`                      | Passed (tsc + cargo check), rerun after the version bump                                                                                                                                                          |
| `cargo clippy -- -D warnings`        | Passed with no warnings and no `#[allow]` attributes, rerun after the version bump                                                                                                                                |
| `npm run test:core`                  | 8 passed, 0 failed (before and after the bump)                                                                                                                                                                    |
| Native UI smoke (`test:desktop`)     | First run failed at the final step on the old empty-state heading; after the UI fix it passed, and passed again on the 0.1.2 build. All seven check groups passed ([report](native-smoke-report-v0.1.2.json))       |
| Screenshot inspection                | Terminal, 4-panel, split, new-session menu, Sessions, Projects, logs dialog and Settings inspected by eye; no clipped text, unreadable contrast, or more than one amber focused-panel bar found                    |
| Minimum window size 860×600          | Split terminal, Sessions, Projects and Settings checked at an emulated 860×600 viewport; no overlap or breakage. Long tab and panel titles truncate with an ellipsis                                               |
| `npm run release`                    | Passed; produced `OLUZA Shell_0.1.2_x64-setup.exe` (1.92 MiB)                                                                                                                                                    |
| Packaged app smoke (`test:release`)  | Passed with Vite stopped: packaged assets, native keyboard input, graceful shutdown, version equals `package.json` ([report](release-smoke-report-v0.1.2.json))                                                     |

## Not run / scope and limits

- **`npm run test:admin` was not run.** It opens real UAC prompts and needs a human. Administrator sessions were therefore not created in the new UI. Their marking (striped "Administrator" tag in the panel header, shield on the tab, badge on Sessions) was confirmed in the source only and has not been seen rendered. The administrator permission row and button are visible in [the packaged-app menu](screenshots/release-administrator-menu-v0.1.2.png).
- The installer was built but **not installed**. Installing it is a manual step.
- The 860×600 check used a viewport emulation over the real WebView2, not an actual window resize.
- The installer and executable are unsigned. CI has not run yet because the repository has no remote.
- No independent security audit. Job Objects, persistent logs, more shells and monitoring are out of scope for this release.

## Evidence

- [Native UI report](native-smoke-report-v0.1.2.json) · [Packaged release report](release-smoke-report-v0.1.2.json)
- Screenshots: [terminal](screenshots/terminal-v0.1.2.png), [split layout](screenshots/split-layout-v0.1.2.png), [new-session menu](screenshots/new-session-menu-v0.1.2.png), [sessions](screenshots/sessions-v0.1.2.png), [projects](screenshots/projects-v0.1.2.png), [settings](screenshots/settings-v0.1.2.png), [packaged terminal](screenshots/release-terminal-v0.1.2.png), [packaged administrator menu](screenshots/release-administrator-menu-v0.1.2.png)
- SHA-256 hashes of the distribution files are in `release/SHA256SUMS.txt` (not committed; `release/` is ignored).
