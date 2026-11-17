# Fixes from security review 2 (2026-11-17)

Source: `docs/reviews/2026-11-17-security-2.md`. Its sections hold the details and the suggested code; this file sets the order and the decisions. Do one step per request, using the same rules as `21-fixes-2026-11-17.md`:
- No change to Windows behaviour beyond the fix.
- Migrations for format changes.
- A test that fails before the fix and passes after it.
- Light checks per step.
- One commit per step.
- A reply in under 10 lines that includes what to test by hand.

## G1. H1 — elevated pipes accept unelevated peers (HIGH)
- `verify_peer`: require the peer's elevation to equal this process's. Leave the broker pipe in `admin.rs`, whose check is asymmetric on purpose, unchanged.
- `private_pipe`: when the creator is elevated, add the mandatory label `S:(ML;;NW;;;HI)` so Windows refuses medium clients.
- Test: an elevated server refuses an unelevated client of the same account. If the test can't elevate, test the descriptor and the check function directly.
- Commit: `fix(security): elevated pipes refuse unelevated peers`

## G2. M1 + L2 — the user must see exactly what runs (MEDIUM)
- Always render the whole command in the approval dialog, with no preview and no "Show all". The box scrolls. Keep the 2,000-character limit.
- `command_problem`: refuse characters in Cf, Zl and Zp, and any whitespace other than U+0020. This includes U+061C, U+200B–U+200D, U+2060, U+FEFF, U+00AD, U+180E, the tag characters, U+00A0, U+2000–U+200A and U+3000.
- Tests for both.
- Commit: `fix(mcp): show the whole command and refuse hidden characters`

## G3. M2 + M3 — approvals tied to a live agent, with back-off (MEDIUM)
- While a call runs, watch the pipe. If the client closes it, cancel that request: close its dialog or drop it from the queue, and return `Cancelled`. Add a per-request cancel to `Approvals`.
- Back-off per bridge PID after a denial or timeout: refuse actions for 10 s, then 30 s, then 2 min, with a message that says so. After 3 denials in a row, close that connection and record it in Recent calls.
- Show no second toast while one for an open prompt is still showing.
- Tests: closing the client cancels the open prompt; back-off timing; disconnect after three denials.
- Commit: `fix(mcp): cancel on disconnect and back off after denials`

## G4. M4 + M5 + L5 — when the app itself runs as administrator (MEDIUM)
- M4: when `security::is_elevated()`, don't dot-source the integration file. Pass the fixed script text inline in `-Command` if it fits within the command-line limit; otherwise drop the integration for those tabs, as broker sessions already do.
- M5: `Updates::install` refuses when elevated, with a message in English and Arabic: "Restart OLUZA Shell normally to install the update."
- L5: administrator sessions always start PowerShell with `-NoProfile`, whatever the profile setting says. Note this next to the setting.
- Commit: `fix(security): no user-writable files run when elevated`

## G5. L1 + L3 — the dialog matches what happens (LOW)
- L1: before asking, and again before writing, refuse `run_command` when the tab's shell has child processes (`ssh`, `wsl`, `sudo` or a REPL running inside it). In the threat model, say the SSH and administrator rules cover tabs started that way.
- L3: the `start_project` detail shows the project's command line and says that its variables apply. For `free_port`, plan again after approval and refuse if more processes would stop than the dialog showed.
- Commit: `fix(mcp): refuse busy shells and show what will start or stop`

## G6. L4 + L6 + L7 — small hardening (LOW)
- L4: in `scrollback.rs`, drop U+0080–U+009F (C1 controls) before sanitizing. Add a test.
- L6: give the setup command a PowerShell form in single quotes (doubling any `'`), and keep the double-quoted form for cmd.
- L7: links in `ProjectsPage.tsx` and `AboutPage.tsx` become buttons without `href`, or get `onAuxClick` with `preventDefault`.
- Commit: `fix: C1 controls in restored output, setup command quoting, aux-click links`

## G7. Close
- In the threat model, add the line from the review's last section: "input to an administrator session travels from the unelevated window".
- Run `npm run check`, clippy, `fmt --check`, `test:unit`, and the full `test:core` once. Fix what breaks.
- `git push` the branch. Don't push tags.

## Still not covered
`tauri-plugin-updater` internals, the other dependencies, `scripts/sign.ps1` and the signing process. These are for a review before the next public release.
