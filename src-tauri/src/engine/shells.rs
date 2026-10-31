use crate::models::Shell;
use portable_pty::CommandBuilder;
use std::path::PathBuf;

pub(super) fn system_executable(executable: &str) -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("System32")
        .join(executable)
}

pub(super) fn shell_command(shell: Shell, command: Option<&str>) -> CommandBuilder {
    match shell {
        Shell::Powershell => {
            let executable = system_executable(r"WindowsPowerShell\v1.0\powershell.exe");
            let mut cmd = CommandBuilder::new(executable);
            cmd.args(["-NoLogo", "-NoProfile"]);
            if let Some(command) = command {
                cmd.arg("-Command");
                cmd.arg(format!("[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new(); $OutputEncoding = [Console]::OutputEncoding; & {{ {command}\n }}; $oluzaCommandSucceeded = $?; if ($null -ne $LASTEXITCODE) {{ exit $LASTEXITCODE }}; if (-not $oluzaCommandSucceeded) {{ exit 1 }}"));
            } else {
                cmd.args(["-NoExit", "-Command", "[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new(); $OutputEncoding = [Console]::OutputEncoding"]);
            }
            cmd
        }
        Shell::Cmd => {
            let mut cmd = CommandBuilder::new(system_executable("cmd.exe"));
            cmd.arg("/d");
            if let Some(command) = command {
                cmd.args(["/s", "/c", command]);
            }
            cmd
        }
    }
}
