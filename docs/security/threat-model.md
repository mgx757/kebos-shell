| Saved terminal output can be read by any process of the same user | DPAPI ties it to the account, not to the app; same-user malware can call DPAPI too. It holds what the terminal showed, secrets included. Turn "Keep terminal output after restart" off to keep nothing on disk |
| `scrollback.rs:233` | `CryptProtectData` | The input and entropy blobs point at live slices DPAPI only reads; `output` is written by the call and freed by `take_blob` |
| `scrollback.rs:262` | `CryptUnprotectData` | As for `CryptProtectData`; the description out-pointer is null, which DPAPI allows |
| `scrollback.rs:299` | `slice::from_raw_parts_mut` | DPAPI returned `cbData` bytes at a non-null `pbData`, valid until the `LocalFree` below; copied and wiped before it |
| `scrollback.rs:303` | `LocalFree` | DPAPI allocates its output with `LocalAlloc`; freed once, after the last use |
| `scrollback.rs:337` | `mem::zeroed` | `SYSTEMTIME` holds only integers; all-zero is valid |
| `scrollback.rs:338` | `mem::zeroed` | `SYSTEMTIME` holds only integers; all-zero is valid |
| `scrollback.rs:340` | block | `FileTimeToSystemTime` and `SystemTimeToTzSpecificLocalTime` get pointers to live structs; a null time zone means the current one |
# OLUZA Shell threat model

For 1.0.0. Reviewed 2026-11-06 at commit `0e0f83d` plus the changes in this section's commit.

OLUZA Shell is a local Windows terminal and project manager. It runs as the signed-in user and starts whatever that user asks it to. **It is not a sandbox.** A Job Object cleans up processes; it doesn't contain them. The review therefore asks one question: can something the user didn't choose make the app do what the user didn't ask?

Malware already running as the same user is out of scope, except where it could gain **elevation** through the app.

## Assets

| Asset | Where it lives | What protects it |
| --- | --- | --- |
| Secret project variables | Windows Credential Manager, per project and variable. Briefly in memory while saving or starting. In the environment of the shell started for them | Never in `projects.json`, logs or IPC responses. `load` refuses a file with a secret's value in it. `save_with_secrets` moves the value out before saving |
| User files | Anywhere on the user's disks | The window has no file system capability. Paths are chosen in the native picker or typed by the user, and checked by the backend |
| Project definitions and their commands | `%APPDATA%\com.oluza.shell\projects.json` | Runs of them start only from a user action, or a restart the user turned on. Versioned; a corrupt or newer file is preserved and never written |
| The elevated token | The elevated host process and its shell | UAC approval for each session, the pipe checks below, and identification-only impersonation |
| Saved terminal output (1.8) | `%APPDATA%\com.oluza.shell\scrollback\<sessionId>.bin`, the last 1 MiB of each ordinary tab, 20 MiB in all | DPAPI for the current user with an app entropy value; never plain text on disk. Never for administrator, SSH, pinned or project sessions. Read once on restore, then deleted. "Keep terminal output after restart" off (or restoring off) deletes every file; "Clear saved output" deletes them on demand |

## Trust boundaries

### 1. WebView ↔ IPC

**Who's on the other side:** the app's own bundled frontend. It displays text chosen by programs: terminal output, project names, log files.

| Threat | Mitigation |
| --- | --- |
| Terminal output runs as script | xterm draws cells, never HTML. CSP has `script-src 'self'`, with no inline script and no remote origin. The frontend has no raw-HTML rendering |
| A printed link opens a file or a protocol handler | `open_url` is the only way out. `validate_url` accepts `http` and `https` only and refuses control characters, whitespace, `"` (a browser's handler is a command line with `"%1"` in it) and backslashes in the host |
| A printed file link starts a program | `links::resolve` accepts only an existing file on a local drive (no UNC, WSL, device or stream paths). The default program opens only an allowlist of text, code, config, image and PDF types (`SAFE_EXTENSIONS`, after trailing dots and spaces are trimmed); any other type, or no extension, is shown in Explorer and never run. VS Code and a custom editor get the path as one argument |
| A forged IPC call reads or deletes outside the app's folders | No command takes a free file path to read or delete. Log paths are built from validated ids. Explorer opens backend-chosen folders only |
| A path with `..` | `security::has_traversal` refuses it at every place a folder enters. It works on the text, because `Path::components` doesn't parse `\\?\` paths, and it covers `.. ` (Windows drops trailing dots and spaces) |
| A malformed id becomes a file name | Project ids must be the plain 36-character UUID form. `Uuid::parse_str` alone also takes `urn:uuid:…`, whose colons would name an NTFS stream, so `validate_project` and `load` now use the strict check that the logs use |
| Secrets in a response | `bootstrap` and `save_project` return the stored `Project`, which has no secret values. The `isSet` flag is computed by the backend, never taken from the window |

**Commands that take a path or id:**

| Command | Input | Check |
| --- | --- | --- |
| `create_session` | `directory` | `spawn_with` and `spawn_elevated`: absolute, a folder, no traversal |
| `save_project` | `project.id`, `project.directory` | `validate_project`: strict id; absolute, a folder, no traversal |
| `save_settings` | `default_directory` | `settings::validate`: absolute, a folder, no traversal. Checked again before use; `new_session_directory` falls back to home |
| `start_project`, `restart_project` | `id` | Must match a stored project, then `validate_project` runs again |
| `stop_project`, `remove_project` | `id` | Must match a stored project or session; nothing is built from it |
| `list_project_logs`, `open_project_log_folder` | `project_id` | `LogStore::project_dir`: strict id |
| `read_project_log` | `project_id`, `log_id` | As above, plus `check_log_id`: exactly `YYYYMMDDTHHMMSSZ-<uuid>` |
| `get_project_history` | `project_id` | Map lookup only |
| `rename_session`, `close_session`, `write_terminal`, `resize_terminal`, `set_focused_session`, `get_output`, `attach_output`, `detach_output`, `ack_output` | `id` | Map lookup only |
| `update_session_layout` | session ids | Matched against live sessions in `compose` |
| `open_diagnostics_folder`, `bootstrap`, `get_settings`, `refresh_shells`, `restore_sessions`, `set_monitor_active`, `check_for_updates`, `pending_update`, `download_update`, `install_update` | none | Nothing to validate |

`create_session`, `save_project` and `save_settings` accept folders anywhere on the machine, UNC shares included, because the user chose them. A terminal can reach all of those anyway. What they refuse is a path that isn't what it looks like.

### 2. Program output

**Who's on the other side:** any program in a session, or any file one of them prints. This text is fully attacker-chosen when the user runs `type untrusted.txt`.

| Threat | Mitigation |
| --- | --- |
| OSC 9;9 names `\\attacker\share`. Checking that folder, or starting a tab there, makes Windows connect and offer the user's NTLM credentials | `check_reported_folder` accepts drive paths only, with no traversal, when the sequence is parsed and again before `restore_sessions` uses a saved tab. **New in this review.** A shell really sitting in a UNC folder no longer updates its tab's folder |
| A sequence that never ends grows without limit | `CwdParser` drops a path over 4,096 bytes |
| Terminal escape sequences reach logs | Run logs keep raw bytes, shown in xterm like live output. Diagnostics never hold output |

### 3. The broker's named pipe

**Who's on the other side:** the medium-integrity app and the elevated host, which verify each other.

| Threat | Mitigation |
| --- | --- |
| Another process connects first. The pipe exists while UAC waits for the user | The name holds a random UUID. The DACL allows only this SID and SYSTEM. `first_pipe_instance`, `max_instances(1)` and `reject_remote_clients` apply. The client's PID must equal the PID of the handle `ShellExecuteExW` returned, so an impostor can only make the session fail |
| The broker is started by something other than the app | Its live parent handle must have the app's image path and the same SID, must be the pipe's server, and must return the nonce from its arguments |
| A different account approves UAC | Both ends compare SIDs, and the app checks that the host and the shell really are elevated |
| The app impersonates the elevated token | The client connects with identification-level quality of service |
| A malformed or oversized frame | `receive` caps frames at 2 MiB and parses into closed types with `deny_unknown_fields`. Its errors are fixed text, since serde quotes what it refuses and a frame can hold keystrokes. **Changed in this review** |
| A version mismatch | The handshake requires the same version |
| A hostile `Init` reaches the elevated host | The host re-validates the folder through `spawn_with` and the shell id through `Shell::parse`, and takes the program path from its own detection, never from the message |

The app can type into an elevated shell. That is the feature: the user approved a session whose input comes from this app. Same-user malware that takes over the running app inherits that, which is listed under residual risks.

### 3a. The pinned-session host's pipe (1.7)

**Who's on the other side:** the app and `oluza-shell.exe --session-host`, a medium-integrity copy of the same executable that owns pinned sessions while the window is closed.

| Threat | Mitigation |
| --- | --- |
| Another account connects | The DACL allows only this account's SID (no SYSTEM, no Administrators), and `reject_remote_clients` applies. Each end also reads the peer's token and compares SIDs (`same_account`); a test opens a pipe whose ACL names another account and checks Windows refuses the token |
| Another program of the same account poses as the host or the app | Each end opens the peer process from the pipe's client or server PID and checks its image path is this executable. The name holds the logon session, the SID and a hash of the data folder, so a debug build and a test run never share a host with the installed app |
| Two hosts start | The first pipe instance is created with `first_pipe_instance`; a second host finds the name taken and exits, and the app connects to the first |
| A malformed or oversized frame | The broker's `send` and `receive`: 2 MiB frames, closed types with `deny_unknown_fields`, fixed error text. Scrollback goes out in 128 KiB pieces |
| A version mismatch after an update | The handshake requires the same version. An update is refused while pinned sessions run (`pinned_sessions_running`); the window lists them and stops them only when the user agrees |
| A start request names its own programs | As with the broker, the host takes the shell from its own detection and re-validates the folder; the integration script paths must be absolute |

Administrator and SSH sessions are never pinned in 1.7: the host runs at the app's integrity level and holds no credentials.

### 3b. The MCP pipe (1.11)

**Who's on the other side:** `oluza-shell.exe --mcp`, started by an AI agent (Claude Code, Codex) in one of the user's tabs, which relays the agent's MCP calls over the pipe. Six tools are read-only. Four are actions (`run_command`, `start_project`, `stop_project`, `free_port`) that need a second setting and the user's approval every time.

**The real gate is the "Allow AI agents to connect (MCP)" setting.** It is off by default, and while it is off the pipe does not exist (`with_the_setting_off_there_is_no_pipe`). The pipe's checks are the same as 3a: the DACL names only this account, and the app checks that the peer is this executable. Those checks stop other accounts. They do not stop other programs of this user: any program the user runs can start `oluza-shell.exe --mcp` itself and read what the tools return. Turn the setting on only while you use an agent.

| Threat | Mitigation |
| --- | --- |
| An agent reads an administrator session | The tools see only sessions with the user's own token. An administrator session, its output, its commands and the ports it holds are never listed and can't be named; a name that isn't visible gets the same answer as one that doesn't exist (`administrator_sessions_are_never_listed_or_readable`) |
| An agent reads a remote machine's output | SSH sessions are hidden from every tool unless "Let agents read SSH sessions" is on. It is off by default (`ssh_sessions_are_hidden_unless_the_setting_allows_them`) |
| A secret reaches the agent | Project secrets are masked in every result. See the limits below |
| A flood of calls | At most 20 calls a second per connection, one bridge per agent process, 256 KiB per response |
| A malformed or oversized frame | As in 3a: capped frames, closed types, the connection ends |

**Assets the actions reach.** The user's own sessions (a command runs with the user's token), their projects, and processes of this user that listen on a port.

**Why every action needs approval.** The agent reads output, and output can carry prompt injection: a web page, a log line, a README or a program's message can tell the agent to run something. The agent may obey. The app can't tell an injected request from a real one, so the user decides each time, looking at the exact text that will run.

| Threat | Mitigation |
| --- | --- |
| An injected or mistaken command runs | Nothing runs without **Allow once** in OLUZA Shell's own dialog. "Allow actions (with approval)" is a separate setting, off by default; the read-only setting alone allows no action (`with_actions_off_nothing_is_asked`). There is no "always allow" |
| The user approves something they didn't read | The dialog shows the agent's tab (or "Not in an OLUZA Shell tab"), the action, its target and the exact command in full in a scrolling monospace box, never a preview. **Deny** has focus, Enter never approves (`Enter never approves`, and the smoke test), and Allow ignores clicks for 0.7 s after the dialog opens |
| A command hides what it does in the dialog | One line, at most 2,000 characters, no control characters, no format characters (Unicode Cf: bidirectional marks, zero-width characters, tags), no line or paragraph separators, and no space but U+0020 (`multi_line_long_empty_and_disguised_commands_are_refused`) |
| A command lands in a running program, or joins text the user typed | Only when the shell's marks say it waits at its prompt, nothing runs, and nothing was typed since the prompt; checked before asking and again after the answer (`a_busy_session_is_refused_before_the_user_is_asked`, `a_session_that_gets_busy_while_the_user_reads_is_refused`). A shell without marks (cmd) never takes one. The line and Enter are written in one go, like block Rerun |
| A command runs elevated or on a remote machine | Administrator sessions can't be named; SSH sessions are refused even when agents may read them (`administrator_and_ssh_sessions_are_refused_even_with_ssh_reading_on`). These rules describe the program the tab started. A tab where `ssh`, `wsl`, `sudo`, `gsudo`, `runas`, a nested shell or a REPL runs inside that shell is covered by the same rules: `run_command` is refused while the shell has any child process (console hosts and Git Bash's own launcher aside), checked before asking and again before writing (`a_shell_with_a_program_inside_is_refused_before_asking_and_before_writing`). Linux processes inside a WSL tab are not visible to Windows; there only the shell's marks apply |
| An agent stops a system or elevated process | `free_port` uses Free port's refusal rules (system, service, elevated, OLUZA Shell itself), refuses before asking, plans again after the answer and stops nothing if more processes would stop than the dialog showed (`free_port_stops_nothing_when_more_would_stop_than_was_shown`), and checks again that the PID still holds the port before stopping it |
| The user approves a project start without knowing what it runs | The `start_project` dialog shows the folder, the command line and how many environment variables apply (`start_project_shows_the_command_and_its_variables`) |
| Requests pile up or the user is away | One dialog at a time; at most 3 others wait their turn (for up to 5 minutes), and any more are refused at once, so many bridges can't bury the user in dialogs (`at_most_three_wait_behind_the_open_one_and_the_rest_are_refused_at_once`). No answer in 60 seconds denies (`no_answer_in_time_is_a_denial_and_the_dialog_closes`). A notification appears when the window isn't focused. **Disconnect agents**, turning actions off, and turning MCP off deny what is open or waiting (`cancelling_denies_what_is_open_and_what_waits`) |
| The audit leaks a command | The log and "Recent calls" hold the time, tool, session id and verdict only, never arguments or output |

**Residual risk.** Approval is only as good as the user's reading. A command that looks harmless can still do harm (`npm install` of a planted package, a script in the project that the agent edited first). Any program of this user can start the bridge and ask; the dialog's "Not in an OLUZA Shell tab" is the sign of that, and the user can deny and turn the setting off.

**Limits of masking.** Masking is a best effort, not a guarantee:
- Only project secrets are masked, and only those of 6 or more characters.
- A secret is matched exactly. A secret split over two lines, wrapped by the terminal, or printed with escape codes or other text inside it is not masked.
- A password typed into a tab (at an `ssh`, `sudo` or database prompt) isn't a stored secret, so it is not masked if the program echoes it.
- Output can carry prompt injection. A program, a web page or a file the user prints can include text aimed at the agent. The tools return output as plain text and the app doesn't filter it; the agent and the user must treat it as untrusted.

### 3c. Remote access from the phone

**Status.** Built: pairing, watching, typing and project actions. This section was written before the listener so the code could be built to it; the rows name the tests that hold it.

**Who's on the other side.** iShell, a native iPhone app, on the same network as this PC or reached through the user's own VPN. It is the first boundary where the peer is **another machine** and the transport is **not private to the account**: the pipes in 3a and 3b are closed to every other account by a DACL, while a TCP port is open to anything that can route to it. The pipes' peer check (same account, same executable) has no equivalent here, so the checks below do that work: a pinned certificate for the PC, a device key for the phone, and a signature for every action.

**Decisions this section fixes (R0).**
1. **Actions need a fresh signature each; the terminal has a write window.** `project.start`, `stop`, `restart` and `logs.read` each carry a new signature made with Face ID. Typing into a terminal can't ask for Face ID per key, so one signature opens a **write window** for one session: at most 5 minutes, ended early by the phone, by a disconnect or by revocation, and never carried over to another session or connection.
2. **Pairing is approved on the PC.** The QR code only starts it. OLUZA Shell shows the device's name and a short code that the phone shows too, and registers the device only after the user presses Allow on the PC. A photographed QR code is therefore not enough.
3. **LAN or VPN only in v1. No relay, no cloud.** The listener refuses peers whose address isn't private, loopback or link-local, or a VPN range the user chose. Away from home the user needs their own VPN.
4. **Administrator and SSH sessions never appear on the phone**, with no setting to change that in v1. While OLUZA Shell itself runs as administrator, everything it starts is an administrator session, so a phone may then start, stop or restart no project and open no terminal (`an_administrator_app_starts_nothing_for_a_phone`). Secrets and environment values are never sent.

**The real gate is the "Phone access" setting.** It is off by default, and while it is off there is **no listener at all**: no socket, no thread, no certificate use (`with_phone_access_off_nothing_listens`). Turning it on shows what Windows Firewall will ask, and says that OLUZA Shell changes no firewall rule itself. The listener binds one chosen port (default 47821) on every interface, then refuses at accept time any peer that is not loopback, private, link-local or in 100.64.0.0/10, before reading a byte (`allowed_peer`). Choosing interfaces is not done in v1; the Windows Firewall "Private" profile is the way to narrow it further.

**Three permission tiers, per device, each off until the user turns it on:**

| Tier | Allows | Never allows |
| --- | --- | --- |
| Read | snapshot and events: projects, ports, health, sessions, alerts | output of any terminal, logs, any action |
| Actions | `project.start`, `stop`, `restart`, `logs.list`, `logs.read` | anything outside projects; free-form commands |
| Terminal | `output.attach` (view); with a separate setting, `input.write` and `resize` | administrator and SSH sessions |

A tier a device doesn't hold is refused with `permission_denied`, and the connection stays open.

**How the phone is known.**
- The PC has one self-signed certificate, made once with a stored private key (a key stored through DPAPI, like other user data) and a long life. The QR code carries its SHA-256. The phone pins that value and refuses any other certificate, so a different PC or a man in the middle fails the TLS handshake. Making a new certificate is an explicit action that unpairs every device.
- Each phone has a P-256 key in its Secure Enclave, which never leaves the phone. The PC stores only the public key (`devices.json`, versioned, with a migration test from the first version).
- Every connection starts with a `challenge { nonce }` from the PC. The phone answers with a signature over the nonce, the certificate's SHA-256 and a connection label. A signature copied from one connection or one PC is worthless on another.
- Every action carries a signature over a **fixed binary encoding** of: protocol version, device id, connection label, a counter that only goes up, the message type and its parameters. The PC verifies the bytes it received, not a re-serialised JSON, so field order and spacing can't change what was signed. A counter that isn't higher than the last one is refused, so a captured action can't be replayed.
- The signature format is fixed in the protocol: 64 bytes, `r || s`, big-endian, low-`s` not required. The golden vectors hold public keys, messages and signatures, and both sides only **verify** them, because ECDSA signatures differ every time.
- The phone's key is made with `.biometryCurrentSet`. If the user changes their enrolled faces, iOS invalidates the key and the device must be paired again. This is intended; the app says so.

| Threat | Mitigation |
| --- | --- |
| Anything on the network connects and probes | Before authentication a connection gets 4 KiB frames, 5 seconds to say hello and 30 to sign in (Face ID needs a person), 4 such connections at once, and is dropped after 3 failures, with the source blocked for 10 minutes. A peer that only goes away during the TLS handshake isn't a failure, and a login clears the count, so a phone that tries several addresses doesn't block itself (`attempts_dropped_before_tls_finishes_do_not_block_a_phone`, `a_login_clears_the_failures_before_it`). After authentication the limit is 1 MiB, as in `mcp/frame.rs` (`before_authentication_frames_are_capped_at_4_kib`, `a_handshake_that_takes_over_five_seconds_ends`, `after_its_hello_a_phone_has_thirty_seconds_to_sign_in`). A phone that stops reading is dropped after 10 seconds |
| Someone photographs the pairing QR code | It is valid for 2 minutes and once; and the PC asks the user to allow the device by name and short code (`a_pairing_needs_allow_on_the_pc`, `a_pairing_token_works_once`, `a_pairing_token_expires`) |
| A man in the middle | The phone pins the certificate's SHA-256 from the QR code and the challenge signs it (`a_different_certificate_fails_the_phones_check`) |
| A stolen phone | Face ID is needed for every action and to open a write window. The user can revoke the device on the PC, which ends its connection at once (`revoking_a_device_ends_its_connection`) |
| A captured message is sent again | A counter that must rise, and a connection label inside the signature (`a_replayed_input_open_is_refused`, and for actions `a_replayed_action_is_refused`, `a_wrong_signature_an_unknown_device_and_another_connections_signature_are_refused_alike`) |
| A project is started, stopped or restarted by someone with the phone | Actions are a separate setting per device, off by default, and each one carries its own signature made with Face ID. The PC checks the tier on every message against the stored record (`a_device_without_the_actions_tier_may_do_and_read_nothing_to_projects`). It can start, stop and restart a project that exists; it cannot add, edit or remove one and no action runs a command. The audit holds the device, project and action ids only |
| A signature for one action does another | The signed bytes carry the action code and the project (and log) id, the device and the connection (`a_signature_does_one_thing_to_one_project_on_one_connection`, `a_signature_for_typing_or_for_a_log_does_not_start_a_project`) |
| A log carries what a program printed | `logs.read` is signed and needs the actions tier. Logs are the run logs as they are on disk: raw bytes, masked only for the secrets the app knows (see "Run logs hold sensitive output"). Only the strict forms of both ids become part of a file name (`a_range_refuses_what_a_full_read_refuses`), so no path can be named |
| Someone with the unlocked phone types commands | Typing is a separate setting per device, off by default, and each session needs its own `input.open`, signed with Face ID (`.biometryCurrentSet`). The window ends after 5 minutes, and the PC can turn the setting off or remove the phone at once, and shows a notice when a phone starts (`taking_the_terminal_write_tier_away_ends_typing_at_once`). What is typed runs as the user, so this stays a deliberate choice (residual risk below) |
| A window for one session is used on another | The signature covers the session id, and the window lives in that session's attachment (`a_signed_open_lets_the_phone_type_into_that_session_only`, `detaching_or_attaching_again_ends_the_window`) |
| A phone keeps typing after the time is up | The clock is checked on every message (`the_window_ends_after_five_minutes`) |
| A signature is guessed or tried over and over | Three bad ones in a row end the connection and count against the address (`the_third_bad_signature_in_a_row_ends_the_connection`, `a_signature_for_another_connection_session_key_or_device_is_refused`) |
| A device gets more than it was given | Tiers are checked per message, from the stored device record, never from anything the phone says (`a_read_device_cannot_start_a_project`) |
| A flood of messages | The same limiter as MCP: at most 20 messages a second per connection, 256 KiB per reply, and the connection ends after 5 minutes without traffic |
| A malformed, oversized or unknown message | Capped frames and closed types. After authentication an unknown type gets `invalid_input` and the connection stays; before it, the connection ends (`an_unknown_type_or_garbage_ends_a_connection_that_is_not_authenticated_yet`, `after_authentication_an_unknown_type_is_refused_and_the_connection_stays`) |
| An administrator or SSH session is reached | They are not in any snapshot, event or output stream, and naming one gets the same answer as a session that doesn't exist (`administrator_and_ssh_sessions_are_not_visible_to_a_phone`) Output streams are checked per session against the same rule (`a_session_the_phone_may_not_see_is_not_found`, `a_device_without_the_terminal_tier_may_not_watch`, `taking_the_tier_away_ends_the_stream_at_once`) |
| A secret is sent to the phone | Snapshots carry no environment values (`snapshots_hold_no_secret`). **Live terminal output is not masked:** it is the raw byte stream, the same as the desktop's terminal, and a secret a program prints appears on the phone. That is why the `terminal` tier is off until the user turns it on for a device on the PC, and why the settings page says so. The run log's masking applies to logs only (3b) |
| The phone's terminal view runs something on the phone | The app must not obey escape sequences that write the clipboard (OSC 52), open links without a tap, or answer queries with data; the protocol sends output as bytes and the phone's terminal turns these off. Checked by hand on the phone and written into the iShell tests |
| An alert carries private text | It is the PC's own notification: the project's name and the exit code or limit, never output, a command or a folder. Only an authenticated device with the `read` tier gets it (`an_alert_does_not_reach_a_connection_that_has_not_authenticated`, `a_device_without_the_read_tier_gets_no_alert_even_after_getting_it_back`), and nothing is sent about the runs of an administrator app |
| The audit leaks a command | As in 3b, it holds time, device id, message type and verdict only. Typed input is never logged |
| A device is added by editing `devices.json` | The file holds public keys only, so a planted entry lets in only whoever owns the matching private key, and that is the attacker's own phone. Writing the file takes the user's own account, which is out of scope (see the start of this file). The window has no file system access to it |

**What the user sees on the PC.** A toast when a phone connects (at most one every 10 minutes per phone, because iOS closes the connection each time the app is left), and one for each project it starts, stops or restarts and each terminal it opens, and one when it starts typing into a session (not again while it keeps extending that time) (`the_user_is_told_when_a_phone_connects_or_does_something`). Like other notifications, they follow the Notifications setting. Also an entry for each device in Phone settings with its last connection, and one button to revoke each. A phone's own actions don't open the MCP approval dialog: the Face ID signature is the approval, and the toast and the log are the record.

**Residual risk.**
- Anyone on the same network can see that the port is open, and the PC's name and address from the certificate.
- Terminal output on the phone is as sensitive as the terminal; the screen is not redacted (see the residual risks).
- A phone that is unlocked, with Face ID satisfied by its owner, can start and stop projects. That is the point of the feature.
- iOS closes the connection soon after the app goes to the background, so alerts only reach an open app until a push service exists (a later decision, not part of v1).

**Dependencies to audit when added:** `tokio-rustls` (with `rustls`, already present through the updater), `rcgen`, `p256`, and a QR generator. Each goes through `cargo audit` and a look at what else it pulls in.

### 3d. A phone that opens terminals on the PC

**Status.** Built with this section. It is the most powerful thing a phone can do here: a new shell is a way to run anything as the user. So it is a tier of its own, off by default, with the narrowest shape that is still useful.

| Threat | What stops it |
| --- | --- |
| A stolen, unlocked phone opens a shell | The tier is off until the user turns on "Let this phone open new terminals" for that phone. Every `session.create` carries a fresh Face ID signature, and typing into the new shell needs a second one (`input.open`). `terminalCreate` needs `terminalWrite` and `terminal`, so it can never be on alone. |
| A captured message is replayed on another connection, or again | The signature covers the device, the connection and a counter that must rise (section 5, code 6). The tests include a signature made for typing offered as a create (`auth_failed`). |
| The phone picks the shell, folder or command | It cannot. There are no such fields. A new session is what a new tab on the PC opens, and an SSH default becomes PowerShell. Administrator sessions are never opened. |
| A phone floods the PC with shells | At most 3 alive and 10 an hour per device (`busy`, `rate_limited`), plus the 20 messages a second limit. |
| A phone closes the user's own sessions | `session.close` works only on a session that device opened. Anything else is `not_found`. |
| The user does not notice | Every shell is an ordinary tab in the app, and the phones page says what the switch allows. Each create and close is logged by ids only (device id, session id): no folder, no command, no output. |
| Turning typing off leaves creation on | `normalized` drops `terminalCreate` whenever `terminalWrite` or `terminal` is missing, so it goes with them. |

What is **not** stopped: with the tier on and Face ID given, the phone has a shell as the user. That is the point of the tier, and the reason the note beside the switch says so. The connection test the phone has for a server does not apply here: the PC's certificate is pinned in the phone at pairing, as for every other message.

### 3e. The agents board (1.11)

**Who's on the other side:** Claude Code or Codex, started by the app in a tab with a task the user wrote, working in a Git worktree of the user's repository. What it reads there can carry prompt injection.

**A worktree separates work; it is not a sandbox.** The agent runs with the user's own token and can reach anything the user can, as it can when the user starts it by hand. Its own permission prompts are the gate, and the app passes no flag that loosens them.

| Threat | Mitigation |
| --- | --- |
| Unreviewed work reaches the user's branch | A merge names the exact commit the review showed. If the copy changed since, it is refused with `review_outdated` and the review is read again |
| An agent merges or discards its own work | Neither is an MCP tool; both are commands of the main window only |
| A merge damages the user's own changes | The merge is worked out without touching a file (`git merge-tree`), then applied with `merge --ff-only`, which refuses when a file with changes in no commit is in the way |
| Task text runs as a command | The text is held in an environment variable of the tab, and the typed line is fixed. A text that starts like an option gets a space first |
| A repository's hooks or config run code | Every git call of the app sets `core.hooksPath` to nothing and uses the same safe arguments as the changes panel |
| Secrets reach an agent | Files Git ignores are not in a copy. `.env` files are copied only after the user says so for that project, are left out of the merged commit, and a project's secret variables are never passed |
| Deleting a copy deletes something else | Only a folder inside the app's own `agents` folder is removed |
| An elevated app runs git in a user's folder | The board is off while the app runs as administrator |

### 3f. A phone that answers agents (1.12)

**Who's on the other side:** two parties at once. The agent of 3b, which may have been told what to ask by something it read, and the phone of 3c, which is another machine. Allowing `run_command` runs that command as the user, so this is a tier of its own (`approvals`), off by default, and it needs no other tier.

**What the phone gets that it never got before:** the text of an agent's request, with the command, its folder and the agent's tab. The snapshot still holds none of these.

| Threat | Mitigation |
| --- | --- |
| The phone shows one command and the PC runs another | The signature covers every field of the request, and the PC checks it against the request it is about to run, not against anything the phone sends back (`an_answer_is_worth_something_only_for_the_text_the_phone_was_shown`) |
| An answer meant for one request lands on the next | It names the request and must be the one shown on this connection and still open (`a_request_that_closes_is_taken_off_the_phone_and_can_no_longer_be_answered`). The final check and the answer are one step under the approvals' lock |
| A denial is turned into an approval, or an answer is sent again | Allow and deny have their own action codes; the counter and the connection label are as for every action (`a_denial_is_no_approval_and_a_used_or_foreign_signature_answers_nothing`, `a_replayed_approval_is_refused`) |
| One tap opens the door for good | From a phone it is always **allow once**. No message carries "10 minutes" or "always", and the app passes neither |
| The text is disguised or cut on a small screen | A request with invisible or direction-changing characters, or over the protocol's limits, is not sent; it is answered on the PC (`a_request_a_phone_cannot_show_whole_or_that_holds_a_secret_stays_on_the_pc`). iShell must show the rest in full before Face ID (docs/protocol/v1.md) |
| A secret leaves the PC inside a command | A request that holds a secret value the app knows (the same list and limits as the masking in 3b) is not sent. It is not masked either, because the user would then approve something else than they see |
| A phone without the switch, or one whose switch was turned off | The tier is checked on every message and every look (`a_device_without_the_approvals_tier_sees_and_answers_no_request`, `taking_the_approvals_tier_away_closes_the_request_on_the_phone_at_once`) |
| An agent wears the user down with requests | The limits of 3b hold whoever answers: one request at a time, three waiting, pauses after a denial, and the connection closed after three |
| The user doesn't notice | The PC's dialog stays open beside the phone and closes when either answers. A notification says which phone allowed or denied. The log holds the device id, the request's number and the verdict, never the command |
| An administrator app | No request is sent and none can be answered from a phone |

**Residual risk.** Whoever holds the unlocked phone and passes Face ID can approve a harmful command that looks routine, now away from the PC, where there is less to check it against. A secret the app doesn't know, or one under the masking's minimum length, can still be part of a command that is shown. Another program of the user could add its own key to `devices.json`; as in 3c, such a program can already run commands as the user.

### 3g. The agents' own questions (1.13)

**Who's on the other side:** Claude Code or Codex in a tab of the agents board, which may have been told what to do by something it read; and any program of the user that starts `oluza-shell.exe --agent-ask`.

Both agents run a `PermissionRequest` hook before they ask the user. When the setting is on, the board starts them with one that runs this executable. It reads the question, sends it over the pipe of 3b and prints the answer. The question then takes the way of 3b (dialog) and 3f (phone). Off by default; while this and MCP are both off, there is no pipe.

| Threat | Mitigation |
| --- | --- |
| Silence or a fault becomes a yes | Only the words allow or deny print anything. No answer in time, a full queue, a setting turned off, a closed app, another version or unreadable input print nothing, and the agent asks in its tab (`only_a_clear_answer_reaches_the_agent`, `the_hook_prints_a_clear_answer_and_otherwise_nothing`). Tried with Claude Code 2.1.357: a hook that fails, is missing or runs out of time leaves the prompt open |
| The user approves less than what runs | The question is shown whole or not at all: hidden and control characters, or more than 8,192 characters, leave it to the tab. Every option of a command and every unknown field of an edit is shown (`a_command_is_shown_as_it_is_with_what_changes_how_it_runs`, `a_changed_file_is_shown_whole`, `what_cannot_be_shown_in_full_is_left_to_the_tab`). The agent's own description of the command is left out, because it is only a claim |
| One yes opens the door for good | Allow once only. No changed input and no permission rule is ever returned, and the approvals ignore "10 minutes" and "always" for a question (`a_question_is_allowed_once_whatever_the_answer_asks_for`) |
| Another program asks in an agent's name | The pipe's checks of 3b (account and executable) hold, and the process must run inside the tab of a board task; otherwise nobody is asked (`only_an_agent_of_the_board_is_answered_and_only_yes_or_no`). The answer goes only to the process that asked, so a forged question gains nothing by itself. An agent can't send one through `--mcp` |
| The pipe, open for questions, lets agents read | The tools need the MCP setting on every call (`a_pipe_open_for_questions_alone_serves_no_tool`) |
| The hook reaches other uses of the agents | It is passed on the command line of the board's own tabs. The user's Claude Code and Codex files are not edited. Codex runs it only after the user trusts it in Codex's own prompt, and the app never passes the flag that skips that |
| A shell reads the path as something else | Claude Code starts the program without a shell. Codex uses one, so the path is given only when it needs no quotes, if necessary in its 8.3 form; otherwise Codex's questions stay in its tab (`each_agent_gets_the_hook_without_quotes_a_shell_could_break`) |
| An old question is answered later | Typing in the tab, closing it or interrupting the agent closes the question here (`typing_in_a_tab_ends_its_questions_and_no_others`) |
| Questions crowd out other requests | They wait in places of their own (`questions_and_requests_wait_in_places_of_their_own`) |

**Residual risk.** As in 3b and 3f, the user can allow something harmful that looks routine. An edit's text is shown without the file around it. `agent-hooks.json`, which holds the hook's command, is in the user's local profile, where a program of the user could change it, as it could Claude Code's own settings. If Claude Code's prompt is answered by other means than typing in the tab, the question stays open here until it runs out, and an answer to it then changes nothing.

### 3h. Saved commands and project tasks (1.14, 1.15)

**Who's on the other side:** nobody new. The user writes the commands, and the window asks the back end to type one.

| Threat | Mitigation |
| --- | --- |
| A saved line runs more than it shows | It is one line without control characters, checked when it is saved, when `commands.json` is read and before it is typed. With placeholders, the filled line is shown before it runs |
| It lands in a program instead of a shell | It runs in an open tab only while the shell's marks say it waits at an empty prompt; otherwise a new tab opens. In an SSH tab it is typed without Enter. In a new tab the line is left alone if the user has started typing |
| A project's secrets leak into a tab | Only the project's plain variables are passed. A tab's output is not masked |
| An agent or a phone runs saved commands | They are not in MCP or in the phone protocol |
| A project's files name a task that is more than a name | Script and target names go into a command line only if they are letters, digits, `-`, `_`, `:` or `.`, and don't start like an option. What a script holds is shown beside it. Listing runs nothing; running a task runs the project's own code, as typing it would |
| A secret is saved in a command | The form says the file is plain text. The app can't recognise one |

### 3i. The server page (1.18)

`server.rs` runs `ssh` with `BatchMode=yes` and gives `sh` on the server a script on standard input. Only the interface's own IPC commands reach it: no MCP tool and no phone message does.

| Threat | Mitigation |
| --- | --- |
| A name from the server becomes a command there | The scripts are fixed text. Only a unit or container name goes into one, after `valid_unit` or `valid_container` (ASCII letters, digits and a few signs, no quote or space) and inside quotes (`only_plain_names_reach_a_command`) |
| The page changes a server nobody meant to change | `control` in `hosts.json` is off by default, is set only by its own switch, and goes off when the host's address, port, user or jump host changes (`control_is_only_set_by_its_switch_and_stays_with_the_server`). `act` refuses without it (`nothing_runs_while_control_is_off`), and each action is confirmed with its command shown |
| One press locks the owner out | SSH, network, VPN and firewall services are refused in the back end by name (`what_keeps_the_server_reachable_is_never_changed`). A service with an unusual name, or a container that carries the owner's VPN, is not recognised |
| A password leaks | None is asked for, kept or sent: `ssh` runs in batch mode and `sudo` with `-n`. Without a key, or when `sudo` wants a password, the user goes to a terminal |
| What a server prints misleads the page | Output is read between marks made up for each run (`sections_need_the_mark_of_their_own_run`), capped at 4 MiB, stripped of control characters, and shown as text. A hostile server can still lie about itself |
| A live view keeps running after the page | Only one is open at a time in the app. The remote script stops its own work when its standard input closes, which happens when the page, its tab or the app closes, or the window is hidden |
| A server floods the page | Lines are cut in length, a batch and the page's list have a limit, and a full queue makes the server wait |
| A container's settings show its secrets | The details ask Docker for named fields only, never for environment variables (`details_are_read_without_secrets`) |
| A dropped connection hides what happened | An action with no answer is reported as one that may have run, and the page reads again |

A server user who may use Docker has root's power there; the page says so. A command that times out here may go on running on the server.

### 4. Credential Manager

**Who's on the other side:** Windows, which protects the values with the user's logon.

| Threat | Mitigation |
| --- | --- |
| A value reaches the disk | Stored only with `CredWriteW`, as a generic credential named `OLUZA Shell/<project>/<name>`, under ids and names validated first. Values over 2,560 bytes continue in `#1`, `#2` and so on, and a shorter value removes the old tail |
| A value reaches an error message | Errors carry the OS code only |
| A value is left behind | Removing a project or a variable deletes its credentials. A failed save removes what that save created |
| A program prints a secret | The run log's `Redactor` masks values of 6 or more characters, including across chunk boundaries. **Only the run log:** the live terminal shows what the program printed |

### 5. Logs and the diagnostics log

| Threat | Mitigation |
| --- | --- |
| The diagnostics log collects private text | By rule and by test it holds ids, codes and versions, never input, output, commands, variables, project paths or error text. Panics log their message and location |
| A stored file quotes itself into the log | A refused `projects.json` or `settings.json` logs only that it was refused |
| Run logs fill the disk | Size and count limits, applied by the writer thread. A slow disk drops and counts bytes rather than blocking the session |
| Run logs hold sensitive output | They're plain files in the user's profile, readable by that user. Redaction covers known secrets only. Removing a project deletes its logs |

### 6. Stored files

**Who's on the other side:** the user, a sync tool, a restored backup, or a bug in an earlier version.

| Threat | Mitigation |
| --- | --- |
| A malformed file crashes the app | Every parser returns an error. **Fixed in this review:** a `projects.json` entry that wasn't an object (`[1]`, or `"projects":[1]` at version 2 or 3) panicked in `migrate` and stopped the app from starting |
| A malformed file is overwritten | A refused file is preserved and blocks writes until repaired |
| A file holds a secret's value | Refused, and the error names no value |
| A saved command | `projects.json` holds commands the app runs on Start. Anything that can write that file can already run code as the user |
| A saved output file names a path | Files are named only by a lowercase hyphenated UUID, checked on save, on read and in `session-layout.json`; anything else is refused before a path is built |
| A saved output file is copied to another account or machine, or damaged | DPAPI refuses to decrypt it; the file is deleted and the tab starts without it |
| Replayed output types into the new shell | Saved bytes are stripped of requests that make the terminal answer (device and window reports, DECRQM, XTVERSION, colour queries, DCS) and of OSC 52 clipboard writes; then a mode reset leaves the alternate screen, mouse reports and other modes before the new shell starts |

### 7. The updater

**Who's on the other side:** the public repository `mgx757/oluza-shell-releases` (versions up to 1.9.0 look under its earlier name, `saleh0x1/oluza-shell-releases`) and the network between it and the app. The manifest, `latest.json`, is not signed and is trusted for nothing except where to look. Only the signature decides what runs.

| Threat | Mitigation |
| --- | --- |
| A tampered or substituted file | `Update::download` verifies it against the public key in `tauri.conf.json`, and `Update::install` verifies it again. `test:update` shows a changed byte and another key's signature being refused, and neither can then be installed |
| A manifest pairs a new version number with an old, validly signed file | `requireSignedVersion` is on: the version in the signature must equal the version announced. `test:update` covers this |
| A downgrade or a preview is offered | `is_newer` accepts only a higher release with no pre-release or build part |
| The signing key leaks | Key at `D:\dev\keys\oluza-shell-updater.key`, outside the repo and encrypted. Its password comes only from `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. `scripts/release.mjs` hands the key to the build through its environment, and prints neither |
| The window picks what runs | The window has **no updater permission**. Four commands take no arguments: `check_for_updates`, `pending_update`, `download_update`, `install_update`. The plugin's own commands stay denied |
| A shipped build is pointed elsewhere | The endpoint is fixed. `OLUZA_SHELL_UPDATE_URL`, `OLUZA_SHELL_UPDATE_PUBKEY` and plain http exist only under `debug_assertions`, so optimized builds have no code for them |
| An install the user didn't choose | Automatic checks only look, at most once a day, and can be turned off. Installing takes a click, and a confirmation listing what will stop if anything is running |
| Release notes carry markup | Shown as text, capped at 8,192 characters |
| An update stops sessions without cleanup | Install ends the process with `exit`, skipping the normal exit path, so `on_before_exit` saves the layout and shuts the engine down first |
| A check reveals use of the app | Each check is one HTTPS request to GitHub, which sees the IP address and the time. Turning off automatic checks stops that |

## Attack surface

### Capabilities

`src-tauri/capabilities/default.json` applies to the local `main` window only.

| Permission | Why it's needed |
| --- | --- |
| `core:event:allow-listen` | Backend events: `session-changed`, `notice`, `resources`, `shells-changed`, and the window's close request |
| `core:event:allow-unlisten` | Removing those listeners when a view unmounts |
| `core:window:allow-minimize` | The title bar's minimize button (the window has no native frame) |
| `core:window:allow-toggle-maximize` | The title bar's maximize button |
| `core:window:allow-close` | The title bar's close button |
| `core:window:allow-destroy` | Quitting after the user confirms, and `onCloseRequested` closing the window itself |
| `core:window:allow-start-dragging` | `data-tauri-drag-region` on the title bar |
| `dialog:allow-open` | The folder picker in Projects and Settings |

**Removed in this review:** `core:window:allow-is-maximized`, which nothing called.

There's no `core:default`, and no file system, shell, HTTP or opener permission. `withGlobalTauri` is off.

No updater permission is granted: the plugin's commands aren't reachable from the window, and update work goes through the app's own commands below.

The 31 app commands in `lib.rs` are all available to `main`. All are called from `src/api.ts`, except `get_output`, which only the smoke tests and `measure-startup.mjs` use. It stays: it returns what `attach_output` already gives the window, and removing it would break those tests.

### CSP

| Directive | Value | Why |
| --- | --- | --- |
| `default-src` | `'self'` | Everything not listed below |
| `script-src` | `'self'` | Bundled scripts only |
| `style-src` | `'self' 'unsafe-inline'` | xterm's renderer creates `<style>` elements at run time for cell sizes and theme colors, so inline styles can't be dropped. Style can't run script under this policy |
| `img-src` | `'self'` | The app's icon. **Removed in this review:** `asset:` and `http://asset.localhost`; the asset protocol isn't enabled and nothing used it |
| `font-src` | `'self'` | The bundled Space Grotesk font |
| `connect-src` | `ipc: http://ipc.localhost` | Tauri IPC. The window has no other network access; update requests come from the Rust side |
| `object-src`, `frame-src` | `'none'` | No plugins, no frames |
| `base-uri` | `'self'` | A `<base>` tag can't redirect relative URLs |
| `form-action` | `'none'` | **Added in this review.** The app submits no forms, and this directive doesn't fall back to `default-src` |

The CSP and capability changes are confirmed by reading the code and the built bundle. The app itself hasn't been run with them yet; the native smoke test runs in the release step (part E).

## Property tests

`proptest` is a dev-dependency only. `src-tauri/src/proptest_support.rs` builds input that gets past a parser's first check: any JSON, and valid documents with one value replaced, bytes changed and the end cut off.

| Parser | Tests | Malformed input gives |
| --- | --- | --- |
| Broker frames (`admin::receive`) | `admin::tests` | `AppError`: `InvalidInput`, or `Io` for a broken pipe |
| OSC 9;9 (`engine::cwd`) | `engine::cwd::tests` | `AppError` from `path_from`; `feed` yields only usable paths |
| Log ids (`logs::check_log_id`) | `logs::tests` | `AppError` `InvalidInput` |
| Command line (`pty::checked_command_line`) | `pty::tests`, read back through the real `CommandLineToArgvW` | `AppError` `InvalidInput` for a NUL |
| `settings.json` (`settings::load`) | `settings::tests`, versions 1 to 3 | `AppError` `Storage` |
| `projects.json` (`storage::load`), with every migration | `storage::tests`, versions 1 to 4 | `AppError` `Storage` |
| Reported folders and links (`security`) | `security::tests` | `AppError` `InvalidInput` |
| `session-layout.json` (`session_layout::parse`) | `session_layout::parser_properties` | Ignored, not an error: this file is a convenience and the app starts without saved tabs |

## Dependency audit

Run 2026-11-07. The npm result is from 2026-11-06.

- **npm:** `npm audit --omit=dev` found 0 vulnerabilities.
- **Rust:** `cargo-audit` 0.22.2, the prebuilt release checked against its GitHub SHA-256, scanned `src-tauri/Cargo.lock` (527 crates) against 1422 advisories at [advisory-db](https://github.com/rustsec/advisory-db) `309392b`. It found no vulnerabilities and the 5 informational advisories below. It also reported `async-executor` 1.14.0 as yanked, which the script used in the first pass of this review could not see; `cargo update` moved it to 1.14.1. That crate is only in the Linux build too. To repeat the check:

  ```
  D:\dev\tools\cargo-audit.exe audit --db D:\dev\tools\advisory-db --file src-tauri\Cargo.lock
  ```

| Advisory | Crate | Kind | Decision |
| --- | --- | --- | --- |
| RUSTSEC-2024-0429 | `glib` 0.18.5 | Unsound | Ignored. Not in the Windows build |
| RUSTSEC-2024-0370 | `proc-macro-error` 1.0.4 | Unmaintained | Ignored. Not in the Windows build |
| RUSTSEC-2026-0370 | `zvariant` 5.15.1 | Unmaintained | Ignored. Not in the Windows build |
| RUSTSEC-2026-0371 | `zbus_names` 4.3.5 | Unmaintained | Ignored. Not in the Windows build |
| RUSTSEC-2026-0372 | `zvariant_derive` 5.15.1 | Unmaintained | Ignored. Not in the Windows build |

All five are locked for Tauri's Linux targets; `cargo tree --target x86_64-pc-windows-msvc` prints nothing for any of them. The reasons are recorded in `.cargo/audit.toml`.

## Residual risks

| Risk | Why it stands |
| --- | --- |
| The install folder is writable by the user. Same-user malware could replace the executable or plant a DLL before the next UAC prompt | A per-user install has no admin step. An unsigned build makes the UAC prompt show an unknown publisher, the only warning. Code signing would help; it isn't part of 1.0 |
| Same-user malware can type into a running elevated session | Input to an administrator session travels from the unelevated window, so anything that controls the window process controls that shell. This is the design's trade-off. Close elevated sessions when they aren't needed |
| A secret stays in memory, and in the environment of the shell started for it | Any process of the same user can read it. The values aren't zeroed after use |
| The live terminal isn't redacted | It shows exactly what programs print. Redacting it would also rewrite output the user needs to see |
| Secrets under 6 characters aren't masked in run logs | Masking short strings would corrupt ordinary output |
| A paste over about 2 MiB ends an elevated session | From reading the code, not from a test: `send` refuses the frame and the connection closes. This fails closed, with no effect on privileges |
| The real installer path hasn't run end to end | `test:update` stops before `install_update`, so the passive NSIS update, the restart and the `on_before_exit` cleanup are confirmed by reading the code only. Update a real installed copy before relying on them |
| A very large file is held in memory while it's verified | The URL comes from the manifest, which is unsigned, and the plugin offers no size limit. It costs memory, not integrity: nothing runs unless the signature holds |
| The tab of a shell in a UNC folder keeps showing its previous folder | The cost of not trusting a UNC path from output |
| A project with `..` in its folder stops starting until it's edited | Such a path can't come from the picker, only from typing it or editing the file |
| With MCP on, any program of this user can read what the agent tools return | The peer check proves the same executable and account, which any program of the user can satisfy by starting the bridge itself. The setting is the gate (see 3b) |
| An agent may see a secret the masking misses, and output may carry prompt injection | See the limits of masking in 3b |
| An approved agent action can still do harm | Prompt injection can make a harmful command look routine. Every action needs the user's approval in the app, with the exact text shown (see 3b) |
| An agent on the board can still change files outside its copy | A worktree is not a sandbox (see 3e). The agent's own permission prompts decide what it may do |

## `unsafe` blocks

Every block in `src-tauri/src`, generated from the source at this commit. "Test" marks code compiled only for tests. Blocks with an in-source `SAFETY:` comment repeat it here; the rest were written for this table.

126 blocks, all under `platform/windows/` since milestone 1.9. The 1.8 table listed 96: it left out `gpu.rs`, `pinned/`, `monitor.rs`, `i18n.rs` and `engine/integration.rs`, which are counted now.

| Location | Call | Invariant |
| --- | --- | --- |
| `platform/windows/dpapi.rs:32` | `CryptProtectData` | the input blobs point at live slices that DPAPI only reads, and `output` is written by the call and freed by `take_blob`. |
| `platform/windows/dpapi.rs:57` | `CryptUnprotectData` | as in `protect`. |
| `platform/windows/dpapi.rs:89` | `from_raw_parts_mut` | DPAPI returned `cbData` bytes at `pbData`, which stay valid until the LocalFree below. |
| `platform/windows/dpapi.rs:93` | `LocalFree` | DPAPI allocates its output with LocalAlloc. |
| `platform/windows/elevation.rs:47` | block | the token handle is closed before returning; the out pointers are valid for the calls. |
| `platform/windows/elevation.rs:72` | `CoUninitialize` | balances the successful CoInitializeEx below. |
| `platform/windows/elevation.rs:78` | `CoInitializeEx` | The reserved pointer is null, as required |
| `platform/windows/elevation.rs:84` | `mem::zeroed` | plain struct; all-zero is valid. |
| `platform/windows/elevation.rs:92` | `ShellExecuteExW` | every string in `info` is NUL-terminated and outlives the call. |
| `platform/windows/elevation.rs:94` | `GetLastError` | no preconditions. |
| `platform/windows/elevation.rs:108` | `from_raw_handle` | SEE_MASK_NOCLOSEPROCESS hands over an owned process handle. |
| `platform/windows/elevation.rs:127` | `OpenProcess` | no pointers; a null result is checked. |
| `platform/windows/elevation.rs:138` | `from_raw_handle` | a fresh handle that nothing else owns. |
| `platform/windows/elevation.rs:144` | `GetProcessId` | an open process handle. |
| `platform/windows/elevation.rs:150` | `WaitForSingleObject` | an open process handle with SYNCHRONIZE access. |
| `platform/windows/elevation.rs:157` | `WaitForSingleObject` | an open process handle with SYNCHRONIZE access. |
| `platform/windows/elevation.rs:164` | `ProcessIdToSessionId` | `session` is a valid out pointer for the call. |
| `platform/windows/elevation.rs:173` | `GetCurrentProcess` | the pseudo handle of the current process is always valid. |
| `platform/windows/elevation.rs:184` | block | `process` is open with query access; every buffer is sized by the call that fills it, and the SID string is freed after it is copied. |
| `platform/windows/elevation.rs:238` | `QueryFullProcessImageNameW` | `buffer` is writable for `size` characters. |
| `platform/windows/elevation.rs:259` | `ShellExecuteW` | both strings are NUL-terminated UTF-16 and outlive the call; the window, parameters and directory may be null. |
| `platform/windows/gpu.rs:31` | `PdhOpenQueryW` | a null data source is the live system; `query` is written on success. |
| `platform/windows/gpu.rs:56` | `PdhRemoveCounter` | the counter belongs to this open query. |
| `platform/windows/gpu.rs:67` | `PdhCollectQueryData` | the query is open for the life of `self`. |
| `platform/windows/gpu.rs:77` | `PdhCloseQuery` | closing the query also frees its counters. |
| `platform/windows/gpu.rs:85` | `PdhAddEnglishCounterW` | `wide` is NUL-terminated and outlives the call. |
| `platform/windows/gpu.rs:99` | block | a zero size with a null buffer asks for the size needed. |
| `platform/windows/gpu.rs:111` | `PdhGetFormattedCounterArrayW` | the buffer holds `size` bytes, aligned for the item type. |
| `platform/windows/gpu.rs:124` | `from_raw_parts` | on success PDH wrote `count` items at the start of the buffer. |
| `platform/windows/gpu.rs:140` | `wide_str` | szName is a NUL-terminated string inside the buffer. |
| `platform/windows/gpu.rs:142` | block | PDH_FMT_DOUBLE fills the double member. |
| `platform/windows/gpu.rs:150` | `unsafe fn` | `wide_str`: callers pass a pointer to a NUL-terminated UTF-16 string, as its `# Safety` section requires |
| `platform/windows/gpu.rs:153` | block | the caller promises a NUL terminator. |
| `platform/windows/gpu.rs:157` | `from_raw_parts` | the `len` units before the NUL are readable. |
| `platform/windows/gpu.rs:167` | `` | plain COM factory creation; failure is handled. |
| `platform/windows/gpu.rs:172` | block | enumeration stops at the first error (DXGI_ERROR_NOT_FOUND). |
| `platform/windows/gpu.rs:176` | block | the adapter is a live COM object. |
| `platform/windows/job.rs:53` | `CreateJobObjectW` | null security attributes and a null name are documented as valid; the call has no other preconditions. |
| `platform/windows/job.rs:58` | `from_raw_handle` | `handle` is a freshly created, valid, exclusively owned job handle. |
| `platform/windows/job.rs:61` | `zeroed` | the struct contains only integers and pointers, for which the all-zero bit pattern is valid, as required by the Win32 API contract. |
| `platform/windows/job.rs:65` | `SetInformationJobObject` | the handle is a live job; the pointer and size describe `limits`, which matches the JobObjectExtendedLimitInformation class. |
| `platform/windows/job.rs:83` | `AssignProcessToJobObject` | both handles are plain values; Win32 reports invalid ones as errors. |
| `platform/windows/job.rs:101` | `IsProcessInJob` (test) | both handles are plain values (invalid ones only fail the call) and `member` is writable. |
| `platform/windows/job.rs:109` | `TerminateJobObject` | the handle is a live job handle owned by `self`. |
| `platform/windows/job.rs:119` | `zeroed` | plain-integer struct; the all-zero pattern is valid. |
| `platform/windows/job.rs:122` | `QueryInformationJobObject` | the handle is a live job; the pointer and size describe `info`, which matches the JobObjectBasicAccountingInformation class. |
| `platform/windows/job.rs:150` | `QueryInformationJobObject` | `buffer` is writable, aligned for the struct, and the byte length passed is exactly its size. |
| `platform/windows/job.rs:161` | block | the buffer begins with the header written by the call (or the zeroed initial state, which is a valid header). |
| `platform/windows/job.rs:164` | `GetLastError` | GetLastError has no preconditions. |
| `platform/windows/job.rs:188` | `K32EnumProcesses` | `pids` is writable for `bytes` bytes and `needed` is writable. |
| `platform/windows/job.rs:213` | `GetThreadTimes` (test) | the pseudo handle of the current thread is always valid; four distinct writable FILETIMEs. |
| `platform/windows/job.rs:228` | `CreateToolhelp32Snapshot` | no preconditions; the result is checked below. |
| `platform/windows/job.rs:233` | `from_raw_handle` | a valid snapshot handle is owned by us and closed on drop. |
| `platform/windows/job.rs:236` | `zeroed` | plain-integer struct; zeroed is valid, and dwSize is set as required. |
| `platform/windows/job.rs:239` | `Process32FirstW` | the snapshot is valid and `entry` is a writable PROCESSENTRY32W. |
| `platform/windows/job.rs:254` | `Process32NextW` | same invariants as the first call. |
| `platform/windows/job.rs:264` | `OpenProcess` (test) | OpenProcess has no memory preconditions. |
| `platform/windows/job.rs:269` | `from_raw_handle` (test) | a non-null handle from OpenProcess is valid and owned by us. |
| `platform/windows/job.rs:276` | `GetProcessTimes` (test) | valid handle; four distinct writable FILETIMEs. |
| `platform/windows/job.rs:292` | `OpenProcess` (test) | OpenProcess has no memory preconditions. |
| `platform/windows/job.rs:297` | `from_raw_handle` (test) | valid handle owned by us. |
| `platform/windows/job.rs:300` | `GetExitCodeProcess` (test) | valid handle and writable u32. |
| `platform/windows/mod.rs:93` | `SetFileAttributesW` | `wide` is a NUL-terminated path that outlives the call. |
| `platform/windows/mod.rs:106` | `mem::zeroed` | plain structs, written by the calls. |
| `platform/windows/mod.rs:108` | `mem::zeroed` | as above. |
| `platform/windows/mod.rs:110` | block | valid pointers to the structs above. |
| `platform/windows/mod.rs:128` | `mem::zeroed` | an all-zero MEMORYSTATUSEX is valid; the length is set before the call. |
| `platform/windows/mod.rs:131` | `GlobalMemoryStatusEx` | `status` is writable and its length is set. |
| `platform/windows/mod.rs:164` | `GetProcessHandleCount` (test) | the pseudo handle of the current process is always valid and `handles` is writable. |
| `platform/windows/mod.rs:167` | `mem::zeroed` (test) | plain-integer struct; the all-zero pattern is valid. |
| `platform/windows/mod.rs:171` | `K32GetProcessMemoryInfo` (test) | the pseudo handle is valid; `memory` is writable for `cb` bytes, and the EX struct starts with the fields of the type the signature names. |
| `platform/windows/notify.rs:45` | `GetUserDefaultUILanguage` | takes no arguments and only reads the user's settings. |
| `platform/windows/notify.rs:53` | `MessageBoxW` | both buffers are NUL-terminated UTF-16 and outlive the call. |
| `platform/windows/pipe.rs:31` | `ConvertStringSecurityDescriptorToSecurityDescriptorW` | `descriptor` is NUL-terminated and outlives the call; the returned descriptor is freed below once the pipe has copied it. |
| `platform/windows/pipe.rs:52` | block | `attributes` points at a valid descriptor for the whole call. |
| `platform/windows/pipe.rs:59` | `LocalFree` | allocated by the conversion above with LocalAlloc. |
| `platform/windows/pipe.rs:67` | `GetNamedPipeClientProcessId` | the handle is the open pipe; `pid` is a valid out pointer. |
| `platform/windows/pipe.rs:77` | `GetNamedPipeServerProcessId` | the handle is the open pipe; `pid` is a valid out pointer. |
| `platform/windows/ports.rs:68` | `GetExtendedTcpTable` | `buffer` is writable for `bytes` bytes and aligned for the table, whose fields are all 32 bits or byte arrays; `bytes` is writable. |
| `platform/windows/secrets.rs:40` | `zeroed` | the struct holds only integers and pointers; all-zero is valid. |
| `platform/windows/secrets.rs:50` | `CredWriteW` | every pointer in `credential` is valid and NUL-terminated (or sized by CredentialBlobSize) for the call; flags are zero. |
| `platform/windows/secrets.rs:52` | `GetLastError` | no preconditions. |
| `platform/windows/secrets.rs:61` | `CredReadW` | `target` is NUL-terminated and the out-pointer is writable. |
| `platform/windows/secrets.rs:63` | `GetLastError` | no preconditions. |
| `platform/windows/secrets.rs:70` | block | on success `credential` points to a valid CREDENTIALW, whose blob is CredentialBlobSize bytes (null when empty). Copied before CredFree. |
| `platform/windows/secrets.rs:87` | `CredDeleteW` | `target` is NUL-terminated for the call. |
| `platform/windows/shells.rs:34` | `RegGetValueW` | `key` and `value` are NUL-terminated; `buffer` is writable for `bytes` bytes; the type out-pointer may be null. |
| `platform/windows/shells.rs:59` | `RegOpenKeyExW` | `key` is NUL-terminated and the out-pointer is writable. |
| `platform/windows/shells.rs:77` | `RegEnumKeyExW` | `opened` is an open key; `name` is writable for `length` characters; every optional out-pointer is null. |
| `platform/windows/shells.rs:95` | `RegCloseKey` | opened above and closed once, here. |
| `platform/windows/tray.rs:82` | `mem::zeroed` | NOTIFYICONDATAW is plain data; all-zero is a valid empty value. |
| `platform/windows/tray.rs:92` | block | a null module name means this executable; the id is an integer resource. |
| `platform/windows/tray.rs:113` | `Shell_NotifyIconW` | `data` describes this thread's window. |
| `platform/windows/tray.rs:122` | `Shell_NotifyIconW` | as above. |
| `platform/windows/tray.rs:130` | block | the menu is created, shown and destroyed on this thread, and every string outlives the call that copies it. |
| `platform/windows/tray.rs:237` | `DestroyWindow` | this thread owns the window. |
| `platform/windows/tray.rs:242` | `PostQuitMessage` | ends this thread's message loop. |
| `platform/windows/tray.rs:246` | `DefWindowProcW` | the default handling of a message this window doesn't use. |
| `platform/windows/tray.rs:265` | block | the class and window are registered and created on this thread, whose message loop serves them until WM_QUIT. |
| `platform/windows/tray.rs:317` | `PostMessageW` | posting to a window this tray created; a gone window just fails. |
| `platform/windows/pty/mod.rs:76` | `CreatePipe` | both out-pointers are valid for writes; null security attributes make the handles non-inheritable; 0 asks for the default buffer size. |
| `platform/windows/pty/mod.rs:80` | block | CreatePipe succeeded, so both are new handles owned only by us. |
| `platform/windows/pty/mod.rs:111` | `CreatePseudoConsole` | both handles are live pipe ends borrowed for the call, and the out-pointer is writable. No flags: the console starts at the top left, so it never asks the terminal where the cursor is (see the tests). |
| `platform/windows/pty/mod.rs:123` | `ClosePseudoConsole` | `self.0` came from a successful CreatePseudoConsole and is closed exactly once, here. |
| `platform/windows/pty/mod.rs:130` | `ResizePseudoConsole` | `self.0` is an open pseudo console for as long as `self` lives. |
| `platform/windows/pty/mod.rs:154` | `InitializeProcThreadAttributeList` | a null list with a size pointer is the documented size query; it reports failure (ERROR_INSUFFICIENT_BUFFER) and only writes `size`. |
| `platform/windows/pty/mod.rs:160` | block | `buffer` is writable, usize-aligned and at least `size` bytes. |
| `platform/windows/pty/mod.rs:175` | `UpdateProcThreadAttribute` | the list is initialized with room for `count` attributes; the value is a plain HPCON that outlives the CreateProcessW call. |
| `platform/windows/pty/mod.rs:192` | `UpdateProcThreadAttribute` | as above; `jobs` is a boxed one-element array of live job handles that the list owns, so the pointer stays valid until Drop. |
| `platform/windows/pty/mod.rs:219` | `DeleteProcThreadAttributeList` | an AttributeList exists only after a successful initialization, and it is deleted exactly once, here. |
| `platform/windows/pty/mod.rs:246` | `zeroed` | the struct holds only integers and pointers; all-zero is valid. |
| `platform/windows/pty/mod.rs:260` | `zeroed` | zeroed is a valid PROCESS_INFORMATION; it is only written to. |
| `platform/windows/pty/mod.rs:266` | `CreateProcessW` | every string is NUL-terminated UTF-16 that outlives the call; `command_line` is a mutable buffer, as CreateProcessW requires; the block is a double-NUL-terminated UTF-16 environment matching CREATE_UNICODE_ENVIRONMENT; `startup` is a STARTUPINFOEXW whose attribute list outlives the call. No handles are inherited. |
| `platform/windows/pty/mod.rs:285` | block | on success both handles are new and owned only by us. |
| `platform/windows/pty/mod.rs:300` | `ResumeThread` | a live thread handle with THREAD_SUSPEND_RESUME (from CreateProcessW). |
| `platform/windows/pty/mod.rs:365` | `WaitForSingleObject` | `self.process` is a live process handle owned by `self`. |
| `platform/windows/pty/mod.rs:369` | `GetExitCodeProcess` | live handle and a writable u32. |
| `platform/windows/pty/mod.rs:381` | `TerminateProcess` | live process handle with PROCESS_TERMINATE (from CreateProcessW). |
| `platform/windows/pty/mod.rs:454` | `CommandLineToArgvW` (test) | `line` is NUL-terminated UTF-16 and `count` is writable. |
| `platform/windows/pty/mod.rs:459` | block (test) | CommandLineToArgvW returned `count` valid NUL-terminated strings. |
| `platform/windows/pty/mod.rs:467` | `LocalFree` (test) | the array was allocated by CommandLineToArgvW and is freed once. |
| `platform/windows/pty/mod.rs:502` | `GetModuleHandleW` (test) | `name` is NUL-terminated UTF-16; the returned handle is not owned (no reference is added) and is only compared with null. |
| `platform/windows/pty/mod.rs:512` | `CreateEventW` | null attributes and name are valid; manual reset, not signaled. |
| `platform/windows/pty/mod.rs:517` | block | a new event handle owned only by us. |
| `platform/windows/pty/mod.rs:525` | `SetEvent` | a live event handle owned by `self`. |
| `platform/windows/pty/mod.rs:535` | `WaitForMultipleObjects` | both handles are live and owned by the callers for the whole call; the array pointer and count describe `handles`. |
