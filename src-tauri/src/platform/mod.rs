//! The operating system behind traits. The engine and the app use only what this
//! module exports; each concern has one trait, and `cfg` picks the implementation.
//! Every `unsafe` block of the process core lives under `platform/windows`.
//! See `docs/architecture/platform.md`.
pub mod pty;

#[cfg(windows)]
pub(crate) mod windows;
#[cfg(windows)]
use windows as imp;

use crate::error::AppResult;
use std::{ffi::OsString, io, path::Path, path::PathBuf, time::Duration};

pub use pty::{
    PtyChild, PtyConsole, PtySpawner, ShellCommand, Size, Spawned, StartPath, Woke,
    SHELL_ENVIRONMENT,
};

/// A handle a thread can block on until a process exits.
pub use imp::ExitHandle;
/// Wakes a thread blocked in [`wait_exit_or_wake`].
pub use imp::WakeEvent;

/// A shell and every process it starts, ended together. Dropping the group ends
/// whatever is still in it.
pub trait ProcessGroup: Send + Sync {
    /// Ends every member now.
    fn terminate(&self) -> io::Result<()>;
    /// The members still running.
    fn process_ids(&self) -> io::Result<Vec<u32>>;
    /// CPU time used by every member so far, ended members included.
    fn cpu_time(&self) -> io::Result<Duration>;
}

/// The shells installed on this machine, read without starting any of them.
/// Injected into `shell_detect` so detection can be tested.
pub trait ShellCatalog: Send + Sync {
    fn env(&self, name: &str) -> Option<OsString>;
    /// `Program Files` from HKLM, which an unelevated user cannot change.
    fn machine_program_files(&self) -> Option<PathBuf>;
    fn is_file(&self, path: &Path) -> bool;
    fn subfolders(&self, path: &Path) -> Vec<PathBuf>;
    /// `HKLM\SOFTWARE\GitForWindows\InstallPath`.
    fn git_install_path(&self) -> Option<PathBuf>;
    /// `DistributionName` of each key under `HKCU\...\Lxss`.
    fn wsl_distributions(&self) -> Vec<String>;
}

/// Finds the OpenSSH client.
pub trait SshLocator: Send + Sync {
    /// The client to run, or `ErrorCode::SshNotInstalled`.
    fn find(&self) -> AppResult<PathBuf>;
}

/// The pseudo-console layer sessions run on.
pub fn pty() -> &'static dyn PtySpawner {
    imp::pty()
}

/// The machine's shell catalog.
pub fn shell_catalog() -> Box<dyn ShellCatalog> {
    imp::shell_catalog()
}

/// The OpenSSH client locator.
pub fn ssh() -> &'static dyn SshLocator {
    imp::ssh()
}

/// A program that ships with the operating system, by its path under the system
/// folder (`cmd.exe`, `WindowsPowerShell\v1.0\powershell.exe`).
pub fn system_program(name: &str) -> PathBuf {
    imp::system_program(name)
}

/// Blocks, without a timeout, until the process exits or `wake` is set.
pub fn wait_exit_or_wake(process: &ExitHandle, wake: &WakeEvent) -> io::Result<Woke> {
    imp::wait_exit_or_wake(process, wake)
}

/// Ends `pid` and every process it started. The fallback when a shell has no
/// group, and the sweep for members that outlive their group. Returns whether
/// the tree was ended.
pub fn kill_tree(pid: u32) -> bool {
    imp::kill_tree(pid)
}

/// A command that runs without a console window of its own.
pub fn background_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    imp::background_command(program)
}

// The process table belongs to `SystemStats` and `PortScanner`, which move behind
// their traits in part B of milestone 1.9. Until then the Windows functions are
// re-exported as they are.
#[cfg(test)]
pub use imp::job::{created_at, current_thread_cpu, process_alive};
pub use imp::job::{process_table, system_process_count};
