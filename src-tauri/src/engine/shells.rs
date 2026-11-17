use super::{Integration, LaunchOptions};
use crate::{
    error::{AppError, AppResult, ErrorCode},
    models::Shell,
    platform::{system_program, ShellCommand},
    shell_detect::Detected,
};
use std::path::{Path, PathBuf};

/// One string that a POSIX shell reads back unchanged.
fn posix_quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// Everything a session's shell needs to know about where it runs.
pub(super) struct Launch<'a> {
    pub directory: &'a Path,
    pub session: &'a str,
    pub detected: &'a Detected,
    /// This process runs as administrator, so the shell will too. It then
    /// runs no file the unelevated user can write: no PowerShell profile, no
    /// integration script by path.
    pub elevated: bool,
}

/// The variable that marks a WSL session's Linux processes (see `linux_sweep`).
const SESSION_MARKER: &str = "OLUZA_SESSION";

/// Ends every Linux process of a session: `kill -TERM`, then `-KILL` after 3 s.
/// Linux processes are outside Windows jobs, and a process group or session is
/// not enough, since `setsid` leaves both. The marker variable is inherited by
/// everything the session starts, whatever it does to its group. The script is
/// sent to `sh` on standard input, so nothing in it passes through `wsl.exe`.
pub(super) fn linux_sweep(session: &str) -> String {
    format!(
        r#"list() {{ grep -lzsx '{SESSION_MARKER}={session}' /proc/[0-9]*/environ | cut -d/ -f3; }}
pids=$(list)
[ -n "$pids" ] || exit 0
kill -TERM $pids 2>/dev/null
i=0
while [ $i -lt 30 ]; do
  sleep 0.1
  pids=$(list)
  [ -n "$pids" ] || exit 0
  i=$((i + 1))
done
kill -KILL $pids 2>/dev/null
exit 0
"#
    )
}

/// The value of `WSLENV`: what was already shared, a project's own value of it,
/// then the name of every project variable and the session marker. Only names on
/// this list cross from Windows into a distribution.
fn shared_with_wsl(env: &[(String, String)]) -> String {
    let own = |(name, value): &(String, String)| {
        name.eq_ignore_ascii_case("WSLENV").then(|| value.clone())
    };
    let existing = env
        .iter()
        .find_map(own)
        .or_else(|| std::env::var("WSLENV").ok())
        .unwrap_or_default();
    let mut names: Vec<&str> = existing.split(':').filter(|n| !n.is_empty()).collect();
    names.extend(
        env.iter()
            .map(|(name, _)| name.as_str())
            .filter(|name| !name.eq_ignore_ascii_case("WSLENV")),
    );
    names.push(SESSION_MARKER);
    names.join(":")
}

/// Makes the prompt report its folder (OSC 9;9). Wrapping keeps whatever prompt
/// the profile set; only file system locations are reported.
const POWER_SHELL_PROMPT: &str = "$global:oluzaPrompt = $function:prompt; function global:prompt { $location = $executionContext.SessionState.Path.CurrentFileSystemLocation; if ($location.Provider.Name -eq 'FileSystem') { [Console]::Write([char]27 + ']9;9;' + $location.ProviderPath + [char]7) }; & $global:oluzaPrompt }";
/// Colours PowerShell's own default prompt: `PS` dim, the folder in bright yellow
/// (amber), the rest as is. It only replaces a prompt whose text is still the
/// default, so a prompt from the user's profile is left alone. Without colours it
/// reads exactly as the default does. Runs before the wrappers above and below.
const POWER_SHELL_COLOURED_PROMPT: &str = r"if ([string]$function:prompt -match 'PS \$\(\$executionContext\.SessionState\.Path\.CurrentLocation\)') { $c = '93'; if ($env:OLUZA_PROMPT_COLOUR -match '^#[0-9a-fA-F]{6}$') { $h = $env:OLUZA_PROMPT_COLOUR; $c = '38;2;' + [Convert]::ToInt32($h.Substring(1,2),16) + ';' + [Convert]::ToInt32($h.Substring(3,2),16) + ';' + [Convert]::ToInt32($h.Substring(5,2),16) }; function global:prompt { $e = [char]27; $e + '[90mPS' + $e + '[0m ' + $e + '[' + $c + 'm' + [string]$executionContext.SessionState.Path.CurrentLocation + $e + '[0m' + ('>' * ($nestedPromptLevel + 1)) + ' ' } }; ";
/// cmd's default prompt, and the same with the folder in bright yellow.
const CMD_DEFAULT_PROMPT: &str = "$P$G";
const CMD_COLOURED_PROMPT: &str = "$E[93m$P$E[0m$G";

/// `r;g;b` of a validated `#rrggbb`, or `None` for anything else, so only hex
/// digits ever reach a shell.
fn rgb_of(colour: &str) -> Option<String> {
    if colour.len() != 7 || !colour.starts_with('#') {
        return None;
    }
    let part = |range: std::ops::Range<usize>| {
        colour
            .get(range)
            .filter(|text| text.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|text| u8::from_str_radix(text, 16).ok())
    };
    Some(format!("{};{};{}", part(1..3)?, part(3..5)?, part(5..7)?))
}

/// PowerShell and its prompt colour, passed as a variable the prompt script
/// validates again.
fn with_prompt_colour(
    mut shell: ShellCommand,
    command: Option<&str>,
    options: &LaunchOptions,
) -> ShellCommand {
    if command.is_none() && options.coloured_prompt && rgb_of(&options.prompt_colour).is_some() {
        shell
            .env
            .push(("OLUZA_PROMPT_COLOUR".into(), options.prompt_colour.clone()));
    }
    shell
}
/// In front of cmd.exe's prompt. `$P` is the folder.
const CMD_PROMPT: &str = r"$E]9;9;$P$E\";
/// Git Bash reports POSIX paths, which only it can translate.
const BASH_PROMPT_COMMAND: &str = r#"printf '\033]9;9;%s\007' "$(cygpath -w "$PWD")""#;

/// cmd's marks around its prompt. cmd has no hook before a command, and no
/// exit code at the prompt, so the end mark carries none.
const CMD_MARKS_BEFORE: &str = r"$E]133;D$E\$E]133;A$E\";
const CMD_MARKS_AFTER: &str = r"$E]133;B$E\";
/// Picks the user's login shell in WSL. Only bash gets the integration rc file;
/// any other shell starts as a login shell, as `wsl.exe` would start it.
const WSL_START: &str = r#"s=$(getent passwd "$(id -un)" 2>/dev/null | cut -d: -f7); [ -n "$s" ] || s=${SHELL:-/bin/sh}; case "$s" in */bash) [ -r "$OLUZA_BASH_RC" ] && exec "$s" --rcfile "$OLUZA_BASH_RC" -i;; esac; exec "$s" -l"#;
/// Carries the rc file's Windows path into WSL; `/p` translates it there.
const WSL_RC_VARIABLE: &str = "OLUZA_BASH_RC";

/// One string that PowerShell reads back unchanged.
fn power_shell_quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// Enters `directory` by its literal name. PowerShell re-reads the folder it
/// was started in as a wildcard path, so a name with `[` or `]` fails there
/// and Windows PowerShell quietly moves to its own install folder. A folder
/// that can't be entered ends the shell: it never runs anywhere else.
fn power_shell_enter(directory: &Path) -> String {
    format!(
        "try {{ Set-Location -LiteralPath {} -ErrorAction Stop }} catch {{ [Console]::Error.WriteLine('OLUZA Shell could not open the folder: ' + $_.Exception.Message); exit 1 }}; ",
        power_shell_quoted(&directory.to_string_lossy())
    )
}

/// Loads the integration: by path normally, but as fixed text when elevated,
/// since an unelevated process could rewrite the file before a tab reads it.
fn power_shell_integration(integration: &Integration, elevated: bool) -> String {
    if elevated {
        format!(
            "; . ([scriptblock]::Create({}))",
            power_shell_quoted(Integration::POWER_SHELL)
        )
    } else {
        format!(
            "; . {}",
            power_shell_quoted(&integration.power_shell.to_string_lossy())
        )
    }
}

fn power_shell_args(
    command: Option<&str>,
    options: &LaunchOptions,
    directory: &Path,
    elevated: bool,
) -> Vec<String> {
    let mut args: Vec<String> = vec!["-NoLogo".into()];
    // The profile is a file the unelevated user owns.
    if !options.load_profile || elevated {
        args.push("-NoProfile".into());
    }
    let enter = power_shell_enter(directory);
    if let Some(command) = command {
        args.push("-Command".into());
        args.push(format!("[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new(); $OutputEncoding = [Console]::OutputEncoding; {enter}& {{ {command}\n }}; $oluzaCommandSucceeded = $?; if ($null -ne $LASTEXITCODE) {{ exit $LASTEXITCODE }}; if (-not $oluzaCommandSucceeded) {{ exit 1 }}"));
    } else {
        // After the profile, so the integration wraps the profile's prompt.
        let integration = options
            .integration
            .as_ref()
            .map(|i| power_shell_integration(i, elevated))
            .unwrap_or_default();
        let coloured = if options.coloured_prompt {
            POWER_SHELL_COLOURED_PROMPT
        } else {
            ""
        };
        args.extend([
            "-NoExit".into(),
            "-Command".into(),
            format!("[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new(); $OutputEncoding = [Console]::OutputEncoding; {enter}{coloured}{POWER_SHELL_PROMPT}{integration}"),
        ]);
    }
    args
}

/// The program and arguments for a shell, or `shell_unavailable` if it is not on
/// this machine. How they become a command line is up to the platform's `PtySpawner`.
pub(super) fn shell_command(
    shell: &Shell,
    command: Option<&str>,
    options: &LaunchOptions,
    launch: &Launch,
) -> AppResult<ShellCommand> {
    let label = shell.label();
    if let Shell::Ssh(_) = shell {
        let Some(ssh) = &options.ssh else {
            return Err(AppError::not_found("This SSH host no longer exists."));
        };
        // No shell integration and no coloured prompt: the prompt is the remote's.
        return Ok(ShellCommand {
            program: ssh.program.clone(),
            args: ssh.args.clone(),
            verbatim: None,
            env: options.env.clone(),
            label,
        });
    }
    let Some(detected) = launch.detected.program(shell) else {
        return Err(AppError::new(
            ErrorCode::ShellUnavailable,
            format!("{label} is not installed."),
        ));
    };
    let plain = |program: PathBuf, args: Vec<String>| ShellCommand {
        program,
        args,
        verbatim: None,
        env: options.env.clone(),
        label: label.clone(),
    };
    Ok(match (shell, detected) {
        (Shell::Pwsh, Some(program)) => with_prompt_colour(
            plain(
                program,
                power_shell_args(command, options, launch.directory, launch.elevated),
            ),
            command,
            options,
        ),
        (Shell::GitBash, Some(program)) => {
            // bash reads its rc file by path only: none when elevated.
            let rc = options
                .integration
                .as_ref()
                .filter(|_| command.is_none() && !launch.elevated);
            let mut args: Vec<String> = match rc {
                // The rc file reads the login files itself.
                Some(rc) => vec![
                    "--rcfile".into(),
                    rc.bash.to_string_lossy().replace('\\', "/"),
                ],
                None => vec!["--login".into()],
            };
            match command {
                Some(command) => args.extend(["-c".into(), command.into()]),
                None => args.push("-i".into()),
            }
            let mut bash = plain(program, args);
            // Without it the login profile changes to the home folder.
            bash.env.push(("CHERE_INVOKING".into(), "1".into()));
            if command.is_none() {
                bash.env
                    .push(("PROMPT_COMMAND".into(), BASH_PROMPT_COMMAND.into()));
            }
            bash
        }
        (Shell::Wsl(name), _) => {
            let args = vec![
                "-d".into(),
                name.clone(),
                "--cd".into(),
                launch.directory.to_string_lossy().into_owned(),
            ];
            let mut wsl = plain(system_program("wsl.exe"), args);
            // wsl.exe hands the raw text after `--` to a login shell, which would
            // expand anything in double quotes before bash saw it.
            wsl.verbatim = command.map(|command| format!("-- bash -lc {}", posix_quoted(command)));
            let mut shared = shared_with_wsl(&wsl.env);
            wsl.env
                .retain(|(name, _)| !name.eq_ignore_ascii_case("WSLENV"));
            wsl.env.push((SESSION_MARKER.into(), launch.session.into()));
            if let Some(rc) = options
                .integration
                .as_ref()
                .filter(|_| command.is_none() && !launch.elevated)
            {
                wsl.args
                    .extend(["--exec".into(), "sh".into(), "-c".into(), WSL_START.into()]);
                wsl.env.push((
                    WSL_RC_VARIABLE.into(),
                    rc.bash.to_string_lossy().into_owned(),
                ));
                shared.push_str(&format!(":{WSL_RC_VARIABLE}/p"));
            }
            wsl.env.push(("WSLENV".into(), shared));
            wsl
        }
        (Shell::Powershell, _) => with_prompt_colour(
            plain(
                system_program(r"WindowsPowerShell\v1.0\powershell.exe"),
                power_shell_args(command, options, launch.directory, launch.elevated),
            ),
            command,
            options,
        ),
        (Shell::Cmd, _) => {
            let mut args: Vec<String> = vec!["/d".into()];
            if let Some(command) = command {
                args.extend(["/s".into(), "/c".into(), command.into()]);
            }
            let mut cmd = plain(system_program("cmd.exe"), args);
            if command.is_none() {
                let prompt = std::env::var("PROMPT").unwrap_or_else(|_| CMD_DEFAULT_PROMPT.into());
                let prompt = if options.coloured_prompt && prompt == CMD_DEFAULT_PROMPT {
                    match rgb_of(&options.prompt_colour) {
                        Some(rgb) => format!("$E[38;2;{rgb}m$P$E[0m$G"),
                        None => CMD_COLOURED_PROMPT.into(),
                    }
                } else {
                    prompt
                };
                let prompt = if options.integration.is_some() {
                    format!("{CMD_MARKS_BEFORE}{CMD_PROMPT}{prompt}{CMD_MARKS_AFTER}")
                } else {
                    format!("{CMD_PROMPT}{prompt}")
                };
                cmd.env.push(("PROMPT".into(), prompt));
            }
            cmd
        }
        // `program` returns a path for these two whenever it returns anything.
        (Shell::Pwsh | Shell::GitBash, None) | (Shell::Ssh(_), _) => {
            return Err(AppError::new(
                ErrorCode::ShellUnavailable,
                format!("{label} is not installed."),
            ))
        }
    })
}
