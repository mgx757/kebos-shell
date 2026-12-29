//! The operating system behind traits. The engine and the app use only what this
//! module exports; each concern has one trait, and `cfg` picks the implementation.
//! Every `unsafe` block lives under `platform/windows`, and nothing outside
//! `platform/` names the `windows` or `windows-sys` crates.
//! `platform/linux` implements every trait as `unsupported_platform` until 2.0.
//! See `docs/architecture/platform.md`.
pub mod pty;

#[cfg(windows)]
pub(crate) mod windows;
#[cfg(windows)]
use windows as imp;

#[cfg(not(windows))]
pub(crate) mod linux;
#[cfg(not(windows))]
use linux as imp;

/// The process at the other end of a pipe, for the elevated broker and the
/// session host. Windows only until 2.0.
#[cfg(windows)]
pub(crate) use imp::elevation as peer;
/// Local pipes with an explicit ACL (`HostTransport`). Windows only until 2.0.
#[cfg(windows)]
pub(crate) use imp::pipe;
/// The session host's tray icon. Windows only until 2.0.
#[cfg(windows)]
pub(crate) use imp::tray;

use crate::{error::AppResult, gpu::GpuUsage};
use std::{ffi::OsString, io, net::Ipv4Addr, path::Path, path::PathBuf, time::Duration};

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

#[cfg(windows)]
pub(crate) use imp::short_path;

/// A program that ships with the operating system, by its path under the system
/// folder (`cmd.exe`, `WindowsPowerShell\v1.0\powershell.exe`).
/// The folder comes from the operating system, never from an environment
/// variable the user could change.
pub fn system_program(name: &str) -> PathBuf {
    imp::system_program(name)
}

/// A program in the Windows folder itself (`explorer.exe`), found the same way.
pub fn windows_program(name: &str) -> PathBuf {
    imp::windows_program(name)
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

/// Every IPv4 address this machine has in use, loopback and VPNs included.
pub fn own_addresses() -> io::Result<Vec<Ipv4Addr>> {
    imp::own_addresses()
}

/// Opens `url` with its default handler.
pub fn open_url(url: &str) -> AppResult<()> {
    imp::open_url(url)
}

/// Clears a file's read-only attribute, so it can be written again.
/// A command that runs without a console window, at below-normal priority.
pub fn low_priority_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    imp::low_priority_command(program)
}

/// Whether this user may end a process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessAccess {
    Allowed,
    /// Another user's process, or an elevated or protected one.
    Denied,
    Gone,
}

/// What can be told about a process before ending it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessProbe {
    /// The Windows session it runs in; 0 is where services run.
    pub session: Option<u32>,
    pub access: ProcessAccess,
}

pub fn process_probe(pid: u32) -> ProcessProbe {
    imp::process_probe(pid)
}

/// Opens a file with its default program. Callers keep program files out.
pub fn open_path(path: &Path) -> AppResult<()> {
    imp::open_path(path)
}

/// Selects a file in the file manager without opening it.
pub fn reveal_path(path: &Path) -> AppResult<()> {
    imp::reveal_path(path)
}

pub fn make_writable(path: &Path) -> io::Result<()> {
    imp::make_writable(path)
}

/// `at` (Unix seconds) as local `YYYY-MM-DD HH:MM`, if the time zone can be read.
pub fn local_time(at: u64) -> Option<String> {
    imp::local_time(at)
}

/// A listening TCP socket and the process that owns it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Listener {
    pub port: u16,
    pub pid: u32,
}

/// The machine's listening TCP sockets.
pub trait PortScanner: Send + Sync {
    /// Every listening socket, IPv4 and IPv6.
    fn listening(&self) -> io::Result<Vec<Listener>>;
}

/// One row of a process table snapshot.
pub struct ProcessEntry {
    pub pid: u32,
    pub parent: u32,
    pub threads: u32,
    pub name: String,
}

/// Machine-wide figures for the status bar and the monitor.
pub trait SystemStats: Send + Sync {
    /// (used, total) physical memory in bytes.
    fn physical_memory(&self) -> Option<(u64, u64)>;
    /// How many processes run on the machine, read cheaply.
    fn process_count(&self) -> io::Result<usize>;
    /// Every process on the machine.
    fn process_table(&self) -> Vec<ProcessEntry>;
    /// A GPU reader, made on the thread that samples with it.
    fn gpu_sampler(&self) -> Box<dyn GpuSampler>;
}

/// Reads GPU usage once a second, on one thread.
pub trait GpuSampler {
    /// One reading, or `None` while it can't be read.
    fn sample(&mut self) -> Option<GpuUsage>;
}

/// The OS secret store. Values are bytes under a target name.
pub trait SecretStore: Send + Sync {
    /// Stores `value` under `target`, replacing what was there.
    fn write(&self, target: &str, user: &str, value: &[u8]) -> io::Result<()>;
    /// The value, or `None` if there is none.
    fn read(&self, target: &str) -> io::Result<Option<Vec<u8>>>;
    /// Whether a value was deleted.
    fn delete(&self, target: &str) -> bool;
}

/// What a process holds in memory.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ProcessMemory {
    /// Memory only this process can use (commit charge).
    pub private_bytes: u64,
    /// Physical memory it holds right now.
    pub working_set: u64,
}

/// Per-process memory for the Health page.
pub trait MemoryProbe: Send + Sync {
    /// This process's memory and open handle count.
    fn own(&self) -> Option<(ProcessMemory, u32)>;
    /// Another process's memory, if it may be read.
    fn process(&self, pid: u32) -> Option<ProcessMemory>;
    /// Another process's command line, if it may be read.
    fn command_line(&self, pid: u32) -> Option<String>;
    /// Moves this process's pages out of physical memory; whether it worked.
    fn trim_own_working_set(&self) -> bool;
}

/// Encryption of data at rest, bound to the current user.
pub trait DataProtector: Send + Sync {
    fn protect(&self, data: &[u8], entropy: &[u8]) -> io::Result<Vec<u8>>;
    fn unprotect(&self, data: &[u8], entropy: &[u8]) -> io::Result<Vec<u8>>;
}

/// Desktop notifications, the user's language and the start-up error box.
pub trait Notifier: Send + Sync {
    /// Shows a notification from the app `identifier`; `clicked` runs if the
    /// user clicks it.
    fn notify(
        &self,
        identifier: &str,
        title: &str,
        body: &str,
        clicked: Box<dyn Fn() + Send>,
    ) -> io::Result<()>;
    /// Whether the user's display language is Arabic.
    fn prefers_arabic(&self) -> bool;
    /// Tells the user start-up failed, before any window exists.
    fn fatal_message(&self, text: &str);
}

/// Administrator rights for one session.
pub trait Elevation: Send + Sync {
    /// Whether this process runs with administrator rights.
    fn is_elevated(&self) -> bool;
    /// Starts this executable with administrator rights and `arguments`,
    /// after the user approves. The error is the text to show.
    fn launch_elevated(&self, arguments: &str) -> Result<ExitHandle, String>;
}

pub fn ports() -> &'static dyn PortScanner {
    imp::ports()
}

pub fn system_stats() -> &'static dyn SystemStats {
    imp::system_stats()
}

pub fn secrets() -> &'static dyn SecretStore {
    imp::secrets()
}

pub fn data_protector() -> &'static dyn DataProtector {
    imp::data_protector()
}

pub fn notifier() -> &'static dyn Notifier {
    imp::notifier()
}

pub fn elevation() -> &'static dyn Elevation {
    imp::elevation()
}

pub fn memory() -> &'static dyn MemoryProbe {
    imp::memory()
}

/// Asks the window's web view to use less memory (`low`), or as much as it
/// likes again.
pub fn set_webview_memory_low(window: &tauri::WebviewWindow, low: bool) -> io::Result<()> {
    imp::set_webview_memory_low(window, low)
}

/// Every process on the machine.
pub fn process_table() -> Vec<ProcessEntry> {
    system_stats().process_table()
}

/// How many processes run on the machine.
pub fn system_process_count() -> io::Result<usize> {
    system_stats().process_count()
}

/// This process's open handles and private bytes, for the soak test.
#[cfg(test)]
pub fn own_handles_and_private_bytes() -> (u32, u64) {
    imp::own_handles_and_private_bytes()
}

#[cfg(test)]
pub use imp::job::{created_at, current_thread_cpu, process_alive};

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    /// Lines outside `platform/` that name the `windows` or `windows-sys` crate.
    /// `std::os::windows`, `tokio::net::windows` and `platform::windows` are
    /// module paths, not the crate, so they don't count.
    fn crate_uses(dir: &Path, found: &mut Vec<String>) {
        for entry in fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                if path.file_name().is_some_and(|name| name != "platform") {
                    crate_uses(&path, found);
                }
                continue;
            }
            if path.extension().is_none_or(|ext| ext != "rs") {
                continue;
            }
            let text = fs::read_to_string(&path).unwrap();
            for (number, line) in text.lines().enumerate() {
                let names_crate = ["windows_sys", "windows"].iter().any(|name| {
                    line.match_indices(&format!("{name}::")).any(|(at, _)| {
                        let before = line[..at].chars().next_back();
                        !matches!(before, Some(':') | Some('_'))
                            && !before.is_some_and(char::is_alphanumeric)
                    })
                });
                if names_crate {
                    found.push(format!(
                        "{}:{}: {}",
                        path.display(),
                        number + 1,
                        line.trim()
                    ));
                }
            }
        }
    }

    #[test]
    fn nothing_outside_platform_names_the_windows_crates() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut found = Vec::new();
        crate_uses(&src, &mut found);
        assert!(
            found.is_empty(),
            "move these into platform/:\n{}",
            found.join("\n")
        );
    }
}
