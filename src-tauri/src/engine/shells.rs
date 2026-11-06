use super::LaunchOptions;
use crate::{models::Shell, pty::ShellCommand};
use std::path::PathBuf;

pub(super) fn system_executable(executable: &str) -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("System32")
        .join(executable)
}

/// The program and arguments for a shell, the same for every backend. How they
/// become a command line is up to the backend (see `pty::command_line`).
pub(super) fn shell_command(
    shell: Shell,
    command: Option<&str>,
    options: &LaunchOptions,
) -> ShellCommand {
    let label = shell.label();
    match shell {
        Shell::Powershell => {
            let mut args: Vec<String> = vec!["-NoLogo".into()];
            if !options.load_profile {
                args.push("-NoProfile".into());
            }
            if let Some(command) = command {
                args.push("-Command".into());
                args.push(format!("[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new(); $OutputEncoding = [Console]::OutputEncoding; & {{ {command}\n }}; $oluzaCommandSucceeded = $?; if ($null -ne $LASTEXITCODE) {{ exit $LASTEXITCODE }}; if (-not $oluzaCommandSucceeded) {{ exit 1 }}"));
            } else {
                args.extend([
                    "-NoExit".into(),
                    "-Command".into(),
                    "[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new(); $OutputEncoding = [Console]::OutputEncoding".into(),
                ]);
            }
            ShellCommand {
                program: system_executable(r"WindowsPowerShell\v1.0\powershell.exe"),
                args,
                label,
            }
        }
        Shell::Cmd => {
            let mut args: Vec<String> = vec!["/d".into()];
            if let Some(command) = command {
                args.extend(["/s".into(), "/c".into(), command.into()]);
            }
            ShellCommand {
                program: system_executable("cmd.exe"),
                args,
                label,
            }
        }
    }
}
