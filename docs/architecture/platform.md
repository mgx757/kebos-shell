# Platform layer

Milestone 1.9 puts every operating-system call behind one trait per concern, in
`src-tauri/src/platform/`, to prepare for Linux in 2.0. The rule for the milestone
is **no behaviour change on Windows**.

- `platform/mod.rs` defines the traits and picks the implementation with `cfg`.
- `platform/windows/` holds the Windows implementation and its `unsafe` blocks.
- `platform/linux/` holds the Linux one. In 1.9 it is only stubs that return
  `unsupported_platform`, so the crate compiles for Linux (`npm run check:linux`).

Status:

| Part | Concerns | State |
| --- | --- | --- |
| A | `PtySpawner`, `ProcessGroup`, `ShellCatalog`, `SshLocator` | Behind traits |
| B | `PortScanner`, `SystemStats`, `SecretStore`, `DataProtector`, `Notifier`, `HostTransport`, `Elevation` | Behind traits; Linux stubs |

## 1. Inventory

Every Windows-specific use in `src-tauri/src` at the start of milestone 1.9
(`release: 1.8.0`, 4b54cf6), grouped by concern. Paths are the ones before part A
moved anything.

### Pseudo console (`PtySpawner`)

| Where | What |
| --- | --- |
| `pty/win.rs` | `CreatePseudoConsole`, `ResizePseudoConsole`, `ClosePseudoConsole` from kernel32; `CreatePipe`; `CreateProcessW` with `STARTUPINFOEXW` and a proc-thread attribute list (`PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE`, `PROC_THREAD_ATTRIBUTE_JOB_LIST`); `ResumeThread`; `WaitForSingleObject`, `GetExitCodeProcess`, `TerminateProcess`; `CreateEventW`, `SetEvent`, `WaitForMultipleObjects` for the exit waiter; `OwnedHandle` throughout |
| `pty/mod.rs` | `PtyChild::wait_handle` returns an `OwnedHandle` (`cfg(windows)`); `command_line` quotes by the `CommandLineToArgvW` rules, with cmd.exe's `/s /c` rule; `environment_block` builds a `CREATE_UNICODE_ENVIRONMENT` block (UTF-16, sorted ignoring case) |
| `pty/tests.rs` | `CommandLineToArgvW`, `GetModuleHandleW("conpty.dll")`, `conhost.exe`/`OpenConsole.exe` in the process table |
| `engine/process.rs` | Off-thread `ClosePseudoConsole` (`PendingClose`, `cfg(windows)`); the exit waiter (`block_until_exit`) |

### Process containment (`ProcessGroup`)

| Where | What |
| --- | --- |
| `job.rs` | Job Objects: `CreateJobObjectW` with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, `AssignProcessToJobObject`, `IsProcessInJob`, `TerminateJobObject`, `QueryInformationJobObject` (basic accounting, process ID list) |
| `job.rs` | The system process table: `CreateToolhelp32Snapshot`, `Process32FirstW/NextW`, `K32EnumProcesses`; tests use `OpenProcess`, `GetProcessTimes`, `GetThreadTimes` |
| `engine/process.rs` | `taskkill.exe /T /F` as the fallback and the sweep for members that outlive the job; `CREATE_NO_WINDOW` (`creation_flags(0x08000000)`); `Process.job` and its uses (`cfg(windows)`) |
| `engine/mod.rs` | `tree_usage` and `close` read or end the job (`cfg(windows)`) |
| `engine/bench.rs` | `conhost.exe`/`openconsole.exe` by name; `taskkill` for leftovers |

### Shells (`ShellCatalog`)

| Where | What |
| --- | --- |
| `shell_detect.rs` | Registry: `RegOpenKeyExW`, `RegGetValueW`, `RegEnumKeyExW`, `RegCloseKey`. `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\ProgramFilesDir`, `HKLM\SOFTWARE\GitForWindows\InstallPath`, `HKCU\Software\Microsoft\Windows\CurrentVersion\Lxss\*\DistributionName`; `pwsh.exe` under `Program Files\PowerShell\*` and on `PATH`; `bin\bash.exe` |
| `engine/shells.rs` | `%SystemRoot%\System32\` for `cmd.exe`, `WindowsPowerShell\v1.0\powershell.exe`, `wsl.exe`; `WSLENV` |
| `engine/process.rs` | The WSL sweep: `wsl.exe -d <name> --exec sh -s`, with `CREATE_NO_WINDOW` |
| `engine/integration.rs` | `SetFileAttributesW(FILE_ATTRIBUTE_NORMAL)` before rewriting the read-only integration scripts |

### SSH (`SshLocator`)

| Where | What |
| --- | --- |
| `ssh.rs` | `%SystemRoot%\System32\OpenSSH\ssh.exe`, then `ssh.exe` on `PATH` |

### Listening ports (`PortScanner`)

| Where | What |
| --- | --- |
| `ports.rs` | `GetExtendedTcpTable` (IPv4 and IPv6, `TCP_TABLE_OWNER_PID_LISTENER`); the process table to map PIDs to trees |

### System statistics (`SystemStats`)

| Where | What |
| --- | --- |
| `monitor.rs` | `GlobalMemoryStatusEx`; `K32EnumProcesses` for the process count; Job Object PIDs per tree; `sysinfo` for global CPU and per-process figures |
| `gpu.rs` | PDH counters (`PdhOpenQueryW`, `PdhAddEnglishCounterW`, `PdhCollectQueryData`, `PdhGetFormattedCounterArrayW`); DXGI (`windows` crate, `IDXGIFactory1::EnumAdapters1`) for adapter names, LUIDs and dedicated memory |
| `app/soak.rs` | Tests: `GetProcessHandleCount`, `K32GetProcessMemoryInfo` |

### Secrets (`SecretStore`)

| Where | What |
| --- | --- |
| `secrets.rs` | Credential Manager: `CredWriteW`, `CredReadW`, `CredDeleteW`, `CredFree` |

### Data at rest (`DataProtector`)

| Where | What |
| --- | --- |
| `scrollback.rs` | DPAPI: `CryptProtectData`, `CryptUnprotectData`, `LocalFree`, for `scrollback/<id>.bin` |

### Notifications (`Notifier`)

| Where | What |
| --- | --- |
| `toast.rs` | `tauri-winrt-notification` toasts, with the app's AUMID or PowerShell's when run from `target` |
| `i18n.rs` | `GetUserDefaultUILanguage` for the notification language |
| `lib.rs` | `MessageBoxW` when start-up fails |

### Session host and broker (`HostTransport`)

| Where | What |
| --- | --- |
| `pinned.rs` | Named pipe `\\.\pipe\OLUZA.Shell.Host.<logon session>.<SID>.<tag>` (tokio `named_pipe`), current-user DACL; `GetNamedPipeServerProcessId`; spawning `--session-host` with `CREATE_NO_WINDOW` and `DETACHED_PROCESS` |
| `pinned/host.rs` | The host side of the pipe; `GetNamedPipeClientProcessId`; process handles of the client |
| `pinned/tray.rs` | Tray icon: a hidden window and message loop (`RegisterClassW`, `CreateWindowExW`, `Shell_NotifyIconW`, `TrackPopupMenu`) |
| `app.rs`, `engine/mod.rs`, `engine/process.rs` | `RemoteSession`, `Backend::Remote`, `spawn_hosted`, `adopt_hosted`, `spawn_disconnected` and the host client, all `cfg(windows)` |

### Elevation (`Elevation`)

| Where | What |
| --- | --- |
| `admin.rs` | `ShellExecuteExW` with `runas`; the elevated pipe `\\.\pipe\OLUZA.Shell.<nonce>` with a SID-restricted security descriptor (`ConvertStringSecurityDescriptorToSecurityDescriptorW`); token user SIDs (`OpenProcessToken`, `GetTokenInformation`, `ConvertSidToStringSidW`); `QueryFullProcessImageNameW` to verify the peer; `CoInitializeEx` |
| `security.rs` | `is_elevated` (`TokenElevation`); `open_url` with `ShellExecuteW` |
| `lib.rs` | `admin::run_if_requested`, `pinned::run_if_requested`; `explorer.exe` under `%SystemRoot%` to open folders |
| `engine/mod.rs` | `Engine::elevated`, `spawn_elevated` (`cfg(windows)`) |

### Other

| Where | What |
| --- | --- |
| `agents.rs` | `claude.exe`/`.cmd`/`.bat` on `PATH`; `CREATE_NO_WINDOW` for the Claude CLI |
| `detect.rs` | `<program>.exe` on `PATH` for project detection |
| `Cargo.toml` | `[target.'cfg(windows)'.dependencies]`: `windows`, `windows-sys`, `tauri-winrt-notification` |

## 2. Design

One trait per concern. Every method returns `io::Result` (inside the platform
layer) or `AppResult` (at the trait boundary used by the engine and the app).
On Linux in 1.9 every method that needs the OS fails: an `AppResult` with
`AppError { code: "unsupported_platform" }`, an `io::Result` with
`io::ErrorKind::Unsupported`, which the callers report as `unsupported_platform`
(secrets) or treat as "nothing to show" (ports, statistics, saved output).

### Error mapping

| Failure | `AppError` code |
| --- | --- |
| Any OS call that fails | `io` (message carries the OS error, never a secret) |
| A shell that is not installed | `shell_unavailable` |
| No OpenSSH client | `ssh_not_installed` |
| A command line with a NUL | `invalid_input` |
| Credential store or DPAPI failure on a saved file | `storage` |
| The user declined elevation | `uac_declined` |
| Elevation not offered here | `permission_unavailable` |
| No implementation for this OS | `unsupported_platform` (new in part B) |

### Traits

| Trait | Methods | Windows | Linux (2.0) |
| --- | --- | --- | --- |
| `PtySpawner` | `name`, `spawn(command, dir, size) -> Spawned`; `Spawned` holds a `PtyConsole` (`resize`), a `PtyChild` (`pid`, `exit_handle`, `try_wait`, `kill`), the reader, the writer and the `ProcessGroup` | ConPTY from kernel32, `CreateProcessW` with the job-list attribute | `openpty`, `fork` + `setsid` + `TIOCSCTTY`, `execve`; `TIOCSWINSZ` for resize |
| `ProcessGroup` | `terminate`, `process_ids`, `cpu_time`; drop ends the group. Helpers: `kill_tree(pid)`, `background_command` | Job Object with kill-on-close; `taskkill /T /F`; `CREATE_NO_WINDOW` | Process group/session from `setsid`; `kill(-pgid, SIGTERM)` then `SIGKILL`; members from `/proc/*/stat` by pgid/sid; CPU from `/proc/<pid>/stat` |
| `ShellCatalog` | `env`, `machine_program_files`, `is_file`, `subfolders`, `git_install_path`, `wsl_distributions`. Helper: `system_program(name)` | Registry and `%SystemRoot%\System32` | `/etc/shells` and `$SHELL`; no Git Bash or WSL entries |
| `SshLocator` | `find() -> AppResult<PathBuf>` | `System32\OpenSSH\ssh.exe`, then `PATH` | `/usr/bin/ssh`, then `PATH` |
| `PortScanner` | `listening() -> Vec<(port, pid)>` | `GetExtendedTcpTable` v4 and v6 | `/proc/net/tcp{,6}` state `0A`, inode to PID through `/proc/<pid>/fd` |
| `SystemStats` | `cpu`, `memory`, `gpu`, `process_count`, `process_table` | `sysinfo`, `GlobalMemoryStatusEx`, PDH + DXGI, Toolhelp | `/proc/stat`, `/proc/meminfo`, `/proc` entries; GPU `None` at first |
| `SecretStore` | `write`, `read`, `delete` by target name | Credential Manager | Secret Service through the `keyring` crate |
| `DataProtector` | `protect(bytes)`, `unprotect(bytes)` | DPAPI, current user | AES-256-GCM with a random key held in Secret Service |
| `Notifier` | `notify(title, body, on_click)`, `language`, `fatal_message` | WinRT toast, `GetUserDefaultUILanguage`, `MessageBoxW` | `notify-rust` (D-Bus), `$LANG`, stderr |
| `HostTransport` | `listen(tag)`, `connect(tag)`, `peer_pid` | Named pipe with a current-user DACL; `GetNamedPipe{Client,Server}ProcessId` | Unix socket in `$XDG_RUNTIME_DIR`, mode 0600, `SO_PEERCRED` uid and pid check |
| `Elevation` | `is_elevated`, `launch_elevated` | UAC: `ShellExecuteExW runas`, token elevation | `pkexec` (later); `geteuid() == 0` |

## 3. Process core (part A)

Done in part A:

- `platform/pty.rs` holds the types that are the same on every platform: `Size`,
  `ShellCommand`, `StartPath`, `Woke`, `Spawned`, `PtyConsole`, `PtyChild` and
  `PtySpawner`.
- `platform/windows/` holds `pty/` (was `pty/win.rs` and `pty/tests.rs`),
  `command_line.rs` (the quoting and environment block from `pty/mod.rs`),
  `job.rs` (was `job.rs`), `shells.rs` (the registry probe from
  `shell_detect.rs`), and `mod.rs` (`ProcessGroup` for `Job`, `kill_tree`,
  `background_command`, `system_program`, the `ssh.exe` locator).
- The engine holds a `Box<dyn ProcessGroup>` where it held a `Job`. It calls
  `platform::pty()`, `platform::kill_tree`, `platform::system_program` and
  `platform::wait_exit_or_wake`, with no `cfg(windows)` left in the process core.
- `ExitHandle` and `WakeEvent` are concrete types picked in `platform/mod.rs`
  (`OwnedHandle` and an event on Windows), so the exit waiter needs no downcast.
- The process table (`process_table`, `system_process_count`) is re-exported from
  `platform/windows/job.rs` as it is, until part B puts it behind `SystemStats`.

Still `cfg(windows)` outside `platform/` after part A, for part B: the remote and
hosted session paths (`HostTransport`, `Elevation`), and every module listed under
the part B concerns above.

## 4. Everything else (part B)

Done in part B:

| Concern | Trait | Windows file | Callers |
| --- | --- | --- | --- |
| Listening ports | `PortScanner` (`listening`) | `ports.rs` (`GetExtendedTcpTable`) | `ports.rs` |
| Own addresses | `own_addresses()` | `addresses.rs` (`GetIpAddrTable`) | `app/phone_source.rs` |
| Statistics | `SystemStats` (`physical_memory`, `process_count`, `process_table`, `gpu_sampler`) and `GpuSampler` | `mod.rs` (`GlobalMemoryStatusEx`), `job.rs` (ToolHelp), `gpu.rs` (PDH, DXGI) | `monitor.rs`, `gpu.rs`, `ports.rs` |
| Secrets | `SecretStore` (`write`, `read`, `delete`) | `secrets.rs` (Credential Manager) | `secrets.rs` |
| Data at rest | `DataProtector` (`protect`, `unprotect`) | `dpapi.rs` | `scrollback.rs` |
| Notifications | `Notifier` (`notify`, `prefers_arabic`, `fatal_message`) | `notify.rs` (WinRT toast, `GetUserDefaultUILanguage`, `MessageBoxW`) | `toast.rs`, `i18n.rs`, `lib.rs` |
| Session host and broker | `HostTransport`: `platform::pipe` (`private_pipe`, `client_pid`, `server_pid`) and `platform::tray` | `pipe.rs`, `tray.rs` | `admin.rs`, `pinned.rs`, `pinned/host.rs` |
| Elevation | `Elevation` (`is_elevated`, `launch_elevated`), plus `platform::peer` for the identity checks on the process at the other end | `elevation.rs` (UAC, tokens, `QueryFullProcessImageNameW`) | `admin.rs`, `pinned.rs`, `security.rs` |
| Other | `open_url`, `make_writable`, `local_time`, `background_command` | `elevation.rs` (`ShellExecuteW`), `mod.rs` | `security.rs`, `engine/integration.rs`, `scrollback.rs`, `agents.rs` |

- **No `windows` or `windows-sys` outside `platform/`.** The test
  `platform::tests::nothing_outside_platform_names_the_windows_crates` fails if any
  file outside `platform/` names either crate. Module paths such as
  `std::os::windows` and `tokio::net::windows` don't count.
- **Every `unsafe` block is under `platform/windows/`.** See the list in
  `docs/security/threat-model.md`.
- **Still Windows-only, on purpose:** `admin.rs` (UAC broker), `pinned/` (the
  session host) and `history.rs` are compiled only on Windows, and so are the
  remote and hosted session paths in `app.rs` and `engine/`. They use tokio's
  named pipes and `OwnedHandle` directly; on Linux the features are absent, and
  `HostTransport` gets its Unix socket in 2.0.
- **`HostTransport` is a set of functions, not a trait object.** Its types (the
  tokio pipe server and client) differ per OS, and nothing outside Windows uses
  it in 1.9. It becomes a trait with associated types when the Unix socket lands.
- **Cargo:** `windows`, `windows-sys` and `tauri-winrt-notification` were already
  under `[target.'cfg(windows)'.dependencies]`. The Tauri plugins in use (dialog,
  single instance, updater) support Linux, so none needed gating.

### Linux compile check

`npm run check:linux` (`scripts/check-linux.mjs`) runs `cargo check --locked` in
WSL `Ubuntu`, on the repo through `/mnt/<drive>/…`, with `CARGO_TARGET_DIR` in
`~/.cache/oluza-shell/target` inside Ubuntu. If Rust, `pkg-config` or the
WebKitGTK dev packages are missing, it prints the install commands and exits 0.
It never runs `sudo` and never uses another distribution.
