# Cross-platform and plugins plan (from the 2026-11-17 review)

Status: **on hold.** It waits until the open fixes are done and OLUZA Shell has had a week of daily use.

## Why this order
The plugin interface becomes a public contract. Paths and shells still carry Windows assumptions, so generalise the model first, then Linux, then plugins, then macOS.

## Current state
- Ready: the `/platform` layer (PTY, process groups, secrets, ports, notifications, elevation traits) and a test that stops `windows` crate leaks; MCP with hand-written JSON-RPC and a `Source` trait (the seed of plugins).
- `platform/linux` exists and compiles, but every function returns `unsupported_platform`.
- Windows assumptions outside `/platform`:
  - **Paths:** `check_reported_folder`, `links.rs`, `git_info.rs`, `output_export.rs`, `envfile.rs` and `detect.rs` expect `C:\`. This is the biggest blocker.
  - **Shells:** a closed shell list.
  - **Command lines:** `ShellCommand` becomes a single string.
  - **Current folder:** comes from OSC 9;9 with a Windows path.
  - **Windows-only modules:** `admin.rs`, `pinned.rs` and the MCP pipes are `cfg(windows)`.
  - **Environment variables:** `USERPROFILE` and `APPDATA` are read directly.
  - **Packaging and tests:** packaging is NSIS only, and the smoke tests need WebView2.

## Phases
0. **Close what's open.** See `docs/prompts/21-fixes-2026-11-17.md`.
1. **Generalise the model, with no change in Windows behaviour.**
   - One path policy (`is_local_absolute`) in `platform`.
   - Extensible shell IDs (bash, zsh, fish) with no migration.
   - A neutral `ShellCatalog`.
   - `ShellCommand` carries argv; verbatim stays a Windows detail.
   - `home_dir()` and `data_dir()` instead of reading environment variables.
   - A `HostTransport` trait for the local channel.

   Gate: test:core and smoke pass unchanged on Windows, and `cargo check` passes for Linux in CI.
2. **Linux.**
   - PTY via openpty with setsid, and killpg (cgroup v2 when available).
   - Ports and statistics from `/proc`.
   - Secrets in Secret Service, with a random key kept in the keyring.
   - Unix socket with 0600 permissions and SO_PEERCRED.
   - OSC 7 for the current folder and xdg-open for links.
   - Smoke tests through tauri-driver.
   - AppImage and deb packages, with the updater.
3. **Declarative plugins (no code).**
   - A manifest folder that adds themes, shells, project detectors, link patterns and agent integrations.
   - The built-in detectors are converted into this format.
   - It can run in parallel with phase 2.
4. **macOS.**
   - A shared `platform/unix`.
   - Keychain, libproc, `open` and `open -R`.
   - Cmd shortcuts.
   - Signing and notarization.
   - No automated smoke tests; a manual checklist is used instead.
5. **Code plugins.**
   - Each plugin runs as a separate process over JSON-RPC on stdio.
   - Permissions are declared in the manifest and approved by the user.
   - Every call is audited.
   - The UI draws plugin contributions from data, never plugin JavaScript.
   - Plugins start read-only.
   - The plan chose separate processes over DLLs, which are unsafe, and over WASM, which brings a large runtime.

## Rules that protect what exists
- Each phase begins with a refactor that changes no behaviour.
- Shell IDs and file formats are added, never changed; every format change goes through a migration.
- Smoke-test texts don't change.
- An unavailable feature returns `unsupported_platform` and is hidden in the UI.

## Pending decisions (current leaning)
1. Elevated and pinned sessions in the first Linux release? Leaning: postpone, and show them as unavailable.
2. Accept macOS without automated smoke tests? Leaning: yes, with a manual checklist.
3. Are code plugins needed, or do declarative plugins and MCP suffice? Leaning: declarative plugins and MCP for now.
