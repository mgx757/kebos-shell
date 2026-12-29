# OLUZA Shell — working rules for Claude Code

## Keep usage low
- Read only the files the current task touches. Use search instead of reading whole files.
- Pipe long command output through a filter, and never print whole test or build logs. For example: `npm run test:core 2>&1 | Select-String -Pattern "test result|FAILED|panicked|error" | Select-Object -Last 40`.
- **Build first, test at release.** While working on a feature, run only the compiler checks (`npm run check`, clippy) and the tests of the module you changed (`cargo test --manifest-path src-tauri/Cargo.toml <module>`).
  - Don't run the full `test:core`, the smoke tests or the benchmarks before an ordinary commit.
  - Run the full suite once, in the release step (see "Versions and releases").
  - Exception: if a change touches shared code (engine, pty, storage migrations), run `test:core` once before that commit.
- Run benchmarks and the native smoke test only in the release step.
- Look at screenshots only in the release step, and only the ones for screens that changed.
- Keep replies short: what changed, what failed, what's next. No recaps of earlier steps.

## Versions and releases
- **Every pull request that changes the app ships as a new version.** Documentation, CI and test-only changes don't get one.
- The pull request itself raises the version, in `package.json`, `package-lock.json`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock` and `src-tauri/tauri.conf.json`:
  - A fix or a dependency update raises the last number: 1.10.0 → 1.10.1.
  - A new feature, or a change in how something works, raises the middle number: 1.10.1 → 1.11.0.
  - The first number changes only when the user says so.
- The pull request also adds its `## <version>` section to `CHANGELOG.md`, in English and Arabic, with the "First install" text while the installer isn't code-signed.
- If another pull request took the number first, take the next free one before merging.
- **The release step: full checks for every version, however small**, on the user's Windows PC, once the pull request is otherwise ready:
  - `npm run check`, clippy, `fmt --check` and `test:unit`
  - `test:core`
  - the smoke tests in English and Arabic
  - the benchmarks, only if code affecting performance changed since the last release
  - screenshots of the changed screens
  - `test:release`
  - the release build and the verification record, `docs/verification-v<version>.md`
- **Publishing:** after the merge, ask the user, then start the Release workflow on `main`. It builds, publishes and adds the `v<version>` tag. Publish one version before merging the next.

## Environment
- This machine keeps Rust in the default user folders on C: (`%USERPROFILE%\.cargo` and `%USERPROFILE%\.rustup`), with the MSVC build tools and Node 26. There is no D:.
- Install nothing else without asking. Stop if C: has under 10 GB free.
- Run unelevated. The WebView debug port doesn't open when the app is elevated, so the smoke tests and `test:admin` fail.
- For WSL tests use the `Ubuntu` distribution only. Never run commands in `podman-machine-default`.

## Project rules
- No `#[allow]`; no `unwrap` or `expect` outside tests.
- Keep every message text and accessible name the smoke tests use.
- Every stored-format change goes through the `storage.rs` migrations, with a test that loads a file from the version before.
- Secrets never reach `projects.json`, logs or IPC responses.
- Never restore, reset or discard changes to files in docs/prompts/. They are the user's working notes. Commit them as they are.
- One commit per section, with checks green.
