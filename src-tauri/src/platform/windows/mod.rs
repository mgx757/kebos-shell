//! The Windows implementation of every platform trait. Only this folder may use
//! the `windows` and `windows-sys` crates.
mod addresses;
pub mod command_line;
mod dpapi;
pub mod elevation;
mod gpu;
pub mod job;
mod memory;
mod notify;
pub mod pipe;
mod ports;
mod process_probe;
pub mod pty;
mod secrets;
mod shells;
pub mod tray;

use super::{
    DataProtector, Elevation, GpuSampler, MemoryProbe, Notifier, PortScanner, ProcessEntry,
    ProcessGroup, PtySpawner, SecretStore, ShellCatalog, SshLocator, SystemStats,
};
use crate::error::{AppError, AppResult, ErrorCode};
use std::{
    ffi::OsStr,
    io,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{FILETIME, SYSTEMTIME},
    Storage::FileSystem::{GetShortPathNameW, SetFileAttributesW, FILE_ATTRIBUTE_NORMAL},
    System::{
        SystemInformation::{
            GetSystemDirectoryW, GetSystemWindowsDirectoryW, GlobalMemoryStatusEx, MEMORYSTATUSEX,
        },
        Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
    },
};

pub use addresses::own_addresses;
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

pub fn ports() -> &'static dyn PortScanner {
    &ports::TcpTable
}

pub fn system_stats() -> &'static dyn SystemStats {
    &WindowsStats
}

pub fn secrets() -> &'static dyn SecretStore {
    &secrets::CredentialManager
}

pub fn data_protector() -> &'static dyn DataProtector {
    &dpapi::Dpapi
}

pub fn notifier() -> &'static dyn Notifier {
    &notify::WindowsNotifier
}

pub fn elevation() -> &'static dyn Elevation {
    &elevation::Uac
}

pub fn memory() -> &'static dyn MemoryProbe {
    &memory::WindowsMemory
}

pub use memory::set_webview_memory_low;

pub fn open_url(url: &str) -> AppResult<()> {
    if elevation::open_url(url) {
        Ok(())
    } else {
        Err(AppError::io("Windows could not open this link."))
    }
}

/// Opens a file with the program Windows has chosen for its type.
pub fn open_path(path: &Path) -> AppResult<()> {
    if elevation::open_url(&path.to_string_lossy()) {
        Ok(())
    } else {
        Err(AppError::io("Windows could not open this file."))
    }
}

/// Shows a file selected in an Explorer window, without running it.
pub fn reveal_path(path: &Path) -> AppResult<()> {
    let explorer = windows_program("explorer.exe");
    // Explorer's exit code is not a result; starting it is.
    Command::new(explorer)
        .arg(format!("/select,{}", path.display()))
        .spawn()
        .map(drop)
        .map_err(|_| AppError::io("Windows could not show this file."))
}

/// Clears the read-only attribute. `Permissions::set_readonly(false)` would do
/// it too, but means "writable by everyone" on other systems.
pub fn make_writable(path: &Path) -> io::Result<()> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: `wide` is a NUL-terminated path that outlives the call.
    if unsafe { SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_NORMAL) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn local_time(at: u64) -> Option<String> {
    let ticks = at.saturating_add(11_644_473_600).saturating_mul(10_000_000);
    let file_time = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    // SAFETY: plain structs, written by the calls.
    let mut utc: SYSTEMTIME = unsafe { std::mem::zeroed() };
    // SAFETY: as above.
    let mut local: SYSTEMTIME = unsafe { std::mem::zeroed() };
    // SAFETY: valid pointers to the structs above.
    let ok = unsafe {
        FileTimeToSystemTime(&file_time, &mut utc) != 0
            && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) != 0
    };
    ok.then(|| {
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}",
            local.wYear, local.wMonth, local.wDay, local.wHour, local.wMinute
        )
    })
}

/// `GlobalMemoryStatusEx`, the ToolHelp process table and PDH for the GPU.
struct WindowsStats;

impl SystemStats for WindowsStats {
    fn physical_memory(&self) -> Option<(u64, u64)> {
        // SAFETY: an all-zero MEMORYSTATUSEX is valid; the length is set before the call.
        let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        status.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        // SAFETY: `status` is writable and its length is set.
        if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
            return None;
        }
        Some((
            status.ullTotalPhys.saturating_sub(status.ullAvailPhys),
            status.ullTotalPhys,
        ))
    }

    fn process_count(&self) -> io::Result<usize> {
        job::system_process_count()
    }

    fn process_table(&self) -> Vec<ProcessEntry> {
        job::process_table()
    }

    fn gpu_sampler(&self) -> Box<dyn GpuSampler> {
        Box::new(gpu::PdhSampler::new())
    }
}

#[cfg(test)]
pub fn own_handles_and_private_bytes() -> (u32, u64) {
    use windows_sys::Win32::System::{
        ProcessStatus::{
            K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
        },
        Threading::{GetCurrentProcess, GetProcessHandleCount},
    };
    let mut handles = 0u32;
    // SAFETY: the pseudo handle of the current process is always valid and
    // `handles` is writable.
    let counted = unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut handles) };
    assert_ne!(counted, 0, "GetProcessHandleCount failed");
    // SAFETY: plain-integer struct; the all-zero pattern is valid.
    let mut memory: PROCESS_MEMORY_COUNTERS_EX = unsafe { std::mem::zeroed() };
    memory.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    // SAFETY: the pseudo handle is valid; `memory` is writable for `cb` bytes, and
    // the EX struct starts with the fields of the type the signature names.
    let read = unsafe {
        K32GetProcessMemoryInfo(
            GetCurrentProcess(),
            (&raw mut memory).cast::<PROCESS_MEMORY_COUNTERS>(),
            memory.cb,
        )
    };
    assert_ne!(read, 0, "GetProcessMemoryInfo failed");
    (handles, memory.PrivateUsage as u64)
}

/// A folder a `Get…DirectoryW` call fills in, or `None` if it fails.
fn api_folder(get: unsafe extern "system" fn(*mut u16, u32) -> u32) -> Option<PathBuf> {
    let mut buffer = vec![0u16; 260];
    for _ in 0..2 {
        let size = u32::try_from(buffer.len()).ok()?;
        // SAFETY: `buffer` is writable for `size` UTF-16 units.
        let written = unsafe { get(buffer.as_mut_ptr(), size) } as usize;
        if written == 0 {
            return None;
        }
        if written < buffer.len() {
            buffer.truncate(written);
            return Some(PathBuf::from(std::ffi::OsString::from_wide(&buffer)));
        }
        // Too small: `written` is the size needed, with its NUL.
        buffer = vec![0u16; written];
    }
    None
}

/// The 8.3 form of an existing path (`C:\PROGRA~1\…`), which has no spaces.
/// `None` when the volume keeps no such names and `path` stays as it is.
pub fn short_path(path: &Path) -> Option<String> {
    let long = elevation::wide(path);
    let mut buffer = vec![0u16; 32768];
    // SAFETY: `long` is NUL-terminated and `buffer` is writable for its length.
    let written =
        unsafe { GetShortPathNameW(long.as_ptr(), buffer.as_mut_ptr(), buffer.len() as u32) };
    let written = usize::try_from(written).ok()?;
    let short = buffer.get(..written).filter(|s| !s.is_empty())?;
    String::from_utf16(short).ok()
}

/// `C:\Windows\System32`, from Windows itself. Never from `%SystemRoot%`: the
/// elevated broker inherits that from the user, who can set it in
/// `HKCU\Environment` and so choose what runs as administrator.
pub fn system_folder() -> PathBuf {
    api_folder(GetSystemDirectoryW).unwrap_or_else(|| PathBuf::from(r"C:\Windows\System32"))
}

/// `C:\Windows`, from Windows itself, for the same reason.
pub fn windows_folder() -> PathBuf {
    api_folder(GetSystemWindowsDirectoryW).unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
}

pub fn system_program(name: &str) -> PathBuf {
    system_folder().join(name)
}

/// A program in the Windows folder itself (`explorer.exe`).
pub fn windows_program(name: &str) -> PathBuf {
    windows_folder().join(name)
}

pub fn background_command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

/// Like [`background_command`], and the program yields to what the user is doing.
pub fn low_priority_command(program: impl AsRef<OsStr>) -> Command {
    const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
    let mut command = Command::new(program);
    command.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
    command
}

pub use process_probe::probe as process_probe;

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

#[cfg(test)]
mod tests {
    use super::*;

    /// Run inside a child whose `SystemRoot` names another folder: prints the
    /// paths it resolves, one per line.
    #[test]
    fn system_paths_helper_entry() {
        if std::env::var_os("OLUZA_SYSTEM_PATHS_HELPER").is_none() {
            return;
        }
        println!("PATH={}", system_program("cmd.exe").display());
        println!("PATH={}", windows_program("explorer.exe").display());
    }

    #[test]
    fn system_programs_ignore_a_changed_system_root() {
        let fake = std::env::temp_dir().join(format!("oluza-root-{}", uuid::Uuid::new_v4()));
        let out = Command::new(std::env::current_exe().unwrap())
            .args([
                "platform::windows::tests::system_paths_helper_entry",
                "--exact",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("OLUZA_SYSTEM_PATHS_HELPER", "1")
            .env("SystemRoot", &fake)
            .env("windir", &fake)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        let paths: Vec<&str> = text
            .lines()
            // The harness may print `test … ` on the same line first.
            .filter_map(|l| l.split_once("PATH=").map(|(_, path)| path))
            .collect();
        assert_eq!(paths.len(), 2, "{text}");
        let fake = fake.to_string_lossy();
        assert!(
            paths.iter().all(|p| !p.contains(fake.as_ref())),
            "{paths:?}"
        );
        // Here, in this process, they are the real files.
        assert!(system_program("cmd.exe").is_file());
        assert!(windows_program("explorer.exe").is_file());
        assert_eq!(system_folder().parent(), Some(windows_folder().as_path()));
    }

    #[test]
    fn a_short_path_leads_to_the_same_file() {
        let folder = std::env::temp_dir().join(format!("a b {}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&folder).unwrap();
        let short = short_path(&folder).unwrap();
        // A volume without 8.3 names gives the path back as it was.
        assert_eq!(
            std::fs::canonicalize(&short).unwrap(),
            std::fs::canonicalize(&folder).unwrap()
        );
        std::fs::remove_dir(&folder).unwrap();
        assert_eq!(short_path(&folder), None);
    }
}
