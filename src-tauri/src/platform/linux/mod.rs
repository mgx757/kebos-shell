//! Linux, until 2.0: every trait is implemented, and every call that would need
//! the operating system returns `unsupported_platform`, so the crate compiles
//! for Linux. The mapping each stub will get is in `docs/architecture/platform.md`.
use super::{
    DataProtector, Elevation, GpuSampler, MemoryProbe, Notifier, PortScanner, ProcessEntry,
    PtySpawner, SecretStore, ShellCatalog, ShellCommand, Size, Spawned, SshLocator, SystemStats,
    Woke,
};
use crate::error::{AppError, AppResult};
use std::{
    ffi::{OsStr, OsString},
    io,
    net::Ipv4Addr,
    path::{Path, PathBuf},
    process::Command,
};

/// What an `io::Result` from a stub carries.
fn unsupported() -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, "unsupported_platform")
}

/// A process to wait on. No process is ever started here.
pub struct ExitHandle(());

/// Wakes a waiting exit watcher. Never made here, so no watcher waits.
pub struct WakeEvent(());

impl WakeEvent {
    pub fn new() -> io::Result<Self> {
        Err(unsupported())
    }

    pub fn set(&self) {}
}

pub fn wait_exit_or_wake(_process: &ExitHandle, _wake: &WakeEvent) -> io::Result<Woke> {
    Err(unsupported())
}

struct Unsupported;

impl PtySpawner for Unsupported {
    fn name(&self) -> &'static str {
        "unsupported"
    }

    fn spawn(&self, _command: &ShellCommand, _directory: &Path, _size: Size) -> AppResult<Spawned> {
        Err(AppError::unsupported_platform())
    }
}

/// Reads the environment and the file system like any program; the registry
/// entries don't exist here.
impl ShellCatalog for Unsupported {
    fn env(&self, name: &str) -> Option<OsString> {
        std::env::var_os(name)
    }

    fn machine_program_files(&self) -> Option<PathBuf> {
        None
    }

    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn subfolders(&self, _path: &Path) -> Vec<PathBuf> {
        Vec::new()
    }

    fn git_install_path(&self) -> Option<PathBuf> {
        None
    }

    fn wsl_distributions(&self) -> Vec<String> {
        Vec::new()
    }
}

impl SshLocator for Unsupported {
    fn find(&self) -> AppResult<PathBuf> {
        Err(AppError::unsupported_platform())
    }
}

impl PortScanner for Unsupported {
    fn listening(&self) -> io::Result<Vec<super::Listener>> {
        Err(unsupported())
    }
}

impl SystemStats for Unsupported {
    fn physical_memory(&self) -> Option<(u64, u64)> {
        None
    }

    fn process_count(&self) -> io::Result<usize> {
        Err(unsupported())
    }

    fn process_table(&self) -> Vec<ProcessEntry> {
        Vec::new()
    }

    fn gpu_sampler(&self) -> Box<dyn GpuSampler> {
        Box::new(Unsupported)
    }
}

impl GpuSampler for Unsupported {
    fn sample(&mut self) -> Option<crate::gpu::GpuUsage> {
        None
    }
}

impl SecretStore for Unsupported {
    fn write(&self, _target: &str, _user: &str, _value: &[u8]) -> io::Result<()> {
        Err(unsupported())
    }

    fn read(&self, _target: &str) -> io::Result<Option<Vec<u8>>> {
        Err(unsupported())
    }

    fn delete(&self, _target: &str) -> bool {
        false
    }
}

impl DataProtector for Unsupported {
    fn protect(&self, _data: &[u8], _entropy: &[u8]) -> io::Result<Vec<u8>> {
        Err(unsupported())
    }

    fn unprotect(&self, _data: &[u8], _entropy: &[u8]) -> io::Result<Vec<u8>> {
        Err(unsupported())
    }
}

impl Notifier for Unsupported {
    fn notify(
        &self,
        _identifier: &str,
        _title: &str,
        _body: &str,
        _clicked: Box<dyn Fn() + Send>,
    ) -> io::Result<()> {
        Err(unsupported())
    }

    fn prefers_arabic(&self) -> bool {
        false
    }

    /// Start-up errors already go to stderr.
    fn fatal_message(&self, _text: &str) {}
}

impl MemoryProbe for Unsupported {
    fn own(&self) -> Option<(super::ProcessMemory, u32)> {
        None
    }

    fn process(&self, _pid: u32) -> Option<super::ProcessMemory> {
        None
    }

    fn command_line(&self, _pid: u32) -> Option<String> {
        None
    }

    fn trim_own_working_set(&self) -> bool {
        false
    }
}

impl Elevation for Unsupported {
    fn is_elevated(&self) -> bool {
        false
    }

    fn launch_elevated(&self, _arguments: &str) -> Result<ExitHandle, String> {
        Err(AppError::unsupported_platform().message)
    }
}

pub fn pty() -> &'static dyn PtySpawner {
    &Unsupported
}

pub fn shell_catalog() -> Box<dyn ShellCatalog> {
    Box::new(Unsupported)
}

pub fn ssh() -> &'static dyn SshLocator {
    &Unsupported
}

pub fn ports() -> &'static dyn PortScanner {
    &Unsupported
}

pub fn system_stats() -> &'static dyn SystemStats {
    &Unsupported
}

pub fn secrets() -> &'static dyn SecretStore {
    &Unsupported
}

pub fn data_protector() -> &'static dyn DataProtector {
    &Unsupported
}

pub fn notifier() -> &'static dyn Notifier {
    &Unsupported
}

pub fn elevation() -> &'static dyn Elevation {
    &Unsupported
}

pub fn memory() -> &'static dyn MemoryProbe {
    &Unsupported
}

pub fn set_webview_memory_low(_window: &tauri::WebviewWindow, _low: bool) -> io::Result<()> {
    Err(unsupported())
}

/// Not a real path; nothing runs it here.
pub fn system_program(name: &str) -> PathBuf {
    PathBuf::from(name)
}

/// Not a real path; nothing runs it here.
pub fn windows_program(name: &str) -> PathBuf {
    PathBuf::from(name)
}

pub fn kill_tree(_pid: u32) -> bool {
    false
}

pub fn background_command(program: impl AsRef<OsStr>) -> Command {
    Command::new(program)
}

pub fn low_priority_command(program: impl AsRef<OsStr>) -> Command {
    Command::new(program)
}

pub fn own_addresses() -> io::Result<Vec<Ipv4Addr>> {
    Err(unsupported())
}

pub fn process_probe(_pid: u32) -> super::ProcessProbe {
    super::ProcessProbe {
        session: None,
        access: super::ProcessAccess::Gone,
    }
}

pub fn open_url(_url: &str) -> AppResult<()> {
    Err(AppError::unsupported_platform())
}

pub fn open_path(_path: &Path) -> AppResult<()> {
    Err(AppError::unsupported_platform())
}

pub fn reveal_path(_path: &Path) -> AppResult<()> {
    Err(AppError::unsupported_platform())
}

/// A read-only file can still be removed and written again outside Windows.
pub fn make_writable(path: &Path) -> io::Result<()> {
    std::fs::remove_file(path)
}

pub fn local_time(_at: u64) -> Option<String> {
    None
}

#[cfg(test)]
pub fn own_handles_and_private_bytes() -> (u32, u64) {
    (0, 0)
}

#[cfg(test)]
pub mod job {
    use std::time::Duration;

    pub fn created_at(_pid: u32) -> Option<u64> {
        None
    }

    pub fn current_thread_cpu() -> Duration {
        Duration::ZERO
    }

    pub fn process_alive(_pid: u32) -> bool {
        false
    }
}
