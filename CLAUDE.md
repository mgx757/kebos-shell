# OLUZA Shell — working rules for Claude Code

## Keep usage low
- Read only the files the current task touches. Use search instead of reading whole files.
- Pipe long command output through a filter, and never print whole test or build logs. For example: `npm run test:core 2>&1 | Select-String -Pattern "test result|FAILED|panicked|error" | Select-Object -Last 40`.
- While working, run only the tests for the module you're changing (`cargo test --manifest-path src-tauri/Cargo.toml <module>`). Run the full `test:core` once before each commit, and three times only for the release.
- Run benchmarks and the native smoke test only in the release step.
- Look at screenshots only in the release step, and only the ones for screens that changed.
- Keep replies short: what changed, what failed, what's next. No recaps of earlier steps.

## Environment
- Rust lives on D: (`CARGO_HOME=D:\dev\.cargo`, `RUSTUP_HOME=D:\dev\.rustup`). Never install anything on C:. Stop if C: has under 5 GB free.
- Run unelevated. The WebView debug port doesn't open when the app is elevated, so the smoke tests and `test:admin` fail.
- For WSL tests use the `Ubuntu` distribution only. Never run commands in `podman-machine-default`.

## Project rules
- No `#[allow]`; no `unwrap` or `expect` outside tests.
- Keep every message text and accessible name the smoke tests use.
- Every stored-format change goes through the `storage.rs` migrations, with a test that loads a file from the version before.
- Secrets never reach `projects.json`, logs or IPC responses.
- One commit per section, with checks green.
