# OLUZA Shell — working rules for Claude Code

## Keep usage low
- Read only the files the current task touches. Use search instead of reading whole files.
- Pipe long command output through a filter, and never print whole test or build logs. For example: `npm run test:core 2>&1 | Select-String -Pattern "test result|FAILED|panicked|error" | Select-Object -Last 40`.
- **Build first, test at release.** While working on a feature, run only the compiler checks (`npm run check`, clippy) and the tests of the module you changed (`cargo test --manifest-path src-tauri/Cargo.toml <module>`).
  - Don't run the full `test:core`, the smoke tests or the benchmarks before an ordinary commit.
  - Run the full suite once, in the release step (see "Milestones and releases").
  - Exception: if a change touches shared code (engine, pty, storage migrations), run `test:core` once before that commit.
- Run benchmarks and the native smoke test only in the release step.
- Look at screenshots only in the release step, and only the ones for screens that changed.
- Keep replies short: what changed, what failed, what's next. No recaps of earlier steps.

## Milestones and releases
- Work is split into **milestones** (1.5, 1.6 …). A milestone is **not published** and keeps the current version number.
  - **End of a milestone:** `npm run check`, clippy, `fmt --check` and `test:unit`. Add `test:core` once only if the milestone touched shared code (engine, pty, storage migrations). Then commit and add a local tag, `milestone-<n>`, with no push.
  - **Not at a milestone:** the smoke tests, benchmarks, screenshots, `test:release` or the release build.
- **A release happens only when the user asks for it**, usually at the end of a series, for example before 2.0. A release is the only time to run the full checks:
  - `test:core`
  - the smoke tests in English and Arabic
  - the benchmarks, only if code affecting performance changed since the last release
  - screenshots of the changed screens
  - `test:release`
  - the release build, the notes and the verification record
- **Exception:** a security fix or a crash fix may ship alone as a patch (x.y.z) when the user agrees.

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
