//! The Windows implementation of every platform trait. Only this folder may use
//! the `windows` and `windows-sys` crates for the process core.
pub mod command_line;
pub mod job;
pub mod pty;
mod shells;

use super::{ProcessGroup, PtySpawner, ShellCatalog, SshLocator};
use crate::error::{AppError, AppResult, ErrorCode};
use std::{
    ffi::OsStr,
    io,
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
    time::Duration,
};

pub use pty::{wait_exit_or_wake, WakeEvent};
pub type ExitHandle = std::os::windows::io::OwnedHandle;

/// Keeps a started program from opening a console window of its own.
const CREATE_NO_WINDOW: u32 = 0x08000000;

pub fn pty() -> &'static dyn PtySpawner {
    &pty::WinPty
}

pub fn shell_catalog() -> Box<dyn ShellCatalog> {
    Box::new(shells::SystemShells)
}

pub fn ssh() -> &'static dyn SshLocator {
    &WindowsSsh
}

pub fn system_program(name: &str) -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("System32")
        .join(name)
}

pub fn background_command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

pub fn kill_tree(pid: u32) -> bool {
    matches!(
        background_command(system_program("taskkill.exe"))
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status(),
        Ok(s) if s.success()
    )
}

impl ProcessGroup for job::Job {
    fn terminate(&self) -> io::Result<()> {
        job::Job::terminate(self)
    }

    fn process_ids(&self) -> io::Result<Vec<u32>> {
        job::Job::process_ids(self)
    }

    fn cpu_time(&self) -> io::Result<Duration> {
        job::Job::cpu_time(self)
    }
}

/// `ssh.exe`: the one in Windows' OpenSSH folder, then the first on `PATH`.
struct WindowsSsh;

impl SshLocator for WindowsSsh {
    fn find(&self) -> AppResult<PathBuf> {
        let system = system_program(r"OpenSSH\ssh.exe");
        if system.is_file() {
            return Ok(system);
        }
        std::env::var_os("PATH")
            .into_iter()
            .flat_map(|paths| std::env::split_paths(&paths).collect::<Vec<_>>())
            .map(|dir| dir.join("ssh.exe"))
            .find(|candidate| candidate.is_file())
            .ok_or_else(|| {
                AppError::new(
                    ErrorCode::SshNotInstalled,
                    "The OpenSSH Client is not installed.",
                )
            })
    }
}
