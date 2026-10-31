//! The Windows pseudo console used directly, the default backend. Every `unsafe`
//! block of the pseudo-console layer is in this file, and every handle it creates
//! is owned by an RAII wrapper (`OwnedHandle`, [`PseudoConsole`], [`AttributeList`]).
//!
//! - `CreatePseudoConsole`, `ResizePseudoConsole` and `ClosePseudoConsole` are
//!   imported from kernel32, a KnownDLL, so no `conpty.dll` on PATH or next to the
//!   app can stand in for them, and the console host is always the system's
//!   `conhost.exe`.
//! - The shell is created by `CreateProcessW` with an attribute list holding both
//!   the pseudo console and its Job Object (`PROC_THREAD_ATTRIBUTE_JOB_LIST`), so it
//!   is a member of the job from its first instruction. If that attribute is
//!   refused, the shell is created suspended, assigned, then resumed.
use super::{
    command_line, environment_block, PtyBackend, PtyChild, PtyConsole, ShellCommand, Size, Spawned,
    StartPath, SHELL_ENVIRONMENT,
};
use crate::{
    error::{AppError, AppResult},
    job::Job,
};
use std::{
    ffi::{c_void, OsStr},
    fs::File,
    io,
    mem::{size_of, zeroed},
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle},
    },
    path::Path,
    ptr::{null, null_mut},
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::{
        Console::{ClosePseudoConsole, CreatePseudoConsole, ResizePseudoConsole, COORD, HPCON},
        Pipes::CreatePipe,
        Threading::{
            CreateProcessW, DeleteProcThreadAttributeList, GetExitCodeProcess,
            InitializeProcThreadAttributeList, ResumeThread, TerminateProcess,
            UpdateProcThreadAttribute, WaitForSingleObject, CREATE_SUSPENDED,
            CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT, LPPROC_THREAD_ATTRIBUTE_LIST,
            PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_JOB_LIST,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, STARTF_USESTDHANDLES, STARTUPINFOEXW,
        },
    },
};

pub struct WinPty;

/// Lets a test take the suspended-start path even where the job list works.
#[cfg(test)]
pub static FORCE_SUSPENDED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn raw(handle: &OwnedHandle) -> HANDLE {
    handle.as_raw_handle() as HANDLE
}

fn wide(value: impl AsRef<OsStr>) -> Vec<u16> {
    value.as_ref().encode_wide().chain(Some(0)).collect()
}

/// An anonymous pipe as (read end, write end); neither end is inheritable.
fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let (mut read, mut write): (HANDLE, HANDLE) = (null_mut(), null_mut());
    // SAFETY: both out-pointers are valid for writes; null security attributes
    // make the handles non-inheritable; 0 asks for the default buffer size.
    if unsafe { CreatePipe(&mut read, &mut write, null(), 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: CreatePipe succeeded, so both are new handles owned only by us.
    Ok(unsafe {
        (
            OwnedHandle::from_raw_handle(read as RawHandle),
            OwnedHandle::from_raw_handle(write as RawHandle),
        )
    })
}

fn coord(size: Size) -> COORD {
    // The engine limits sizes to 1000 x 500, well inside i16.
    COORD {
        X: size.cols.min(i16::MAX as u16) as i16,
        Y: size.rows.min(i16::MAX as u16) as i16,
    }
}

/// An open pseudo console. Dropping it calls `ClosePseudoConsole`, which on this
/// Windows version waits until the console host has exited, so the engine drops
/// it on a thread of its own while the reader drains the output pipe.
struct PseudoConsole(HPCON);

impl PseudoConsole {
    /// `input` is the read end of the input pipe and `output` the write end of the
    /// output pipe. The console host duplicates both, so the caller closes its
    /// copies afterwards; the output pipe then reaches EOF when the host exits.
    fn new(size: Size, input: &OwnedHandle, output: &OwnedHandle) -> io::Result<Self> {
        let mut console: HPCON = 0;
        // SAFETY: both handles are live pipe ends borrowed for the call, and the
        // out-pointer is writable. No flags: the console starts at the top left,
        // so it never asks the terminal where the cursor is (see the tests).
        let result =
            unsafe { CreatePseudoConsole(coord(size), raw(input), raw(output), 0, &mut console) };
        if result < 0 {
            return Err(io::Error::from_raw_os_error(result));
        }
        Ok(Self(console))
    }
}

impl Drop for PseudoConsole {
    fn drop(&mut self) {
        // SAFETY: `self.0` came from a successful CreatePseudoConsole and is closed
        // exactly once, here.
        unsafe { ClosePseudoConsole(self.0) };
    }
}

impl PtyConsole for PseudoConsole {
    fn resize(&self, size: Size) -> io::Result<()> {
        // SAFETY: `self.0` is an open pseudo console for as long as `self` lives.
        let result = unsafe { ResizePseudoConsole(self.0, coord(size)) };
        if result < 0 {
            return Err(io::Error::from_raw_os_error(result));
        }
        Ok(())
    }
}

/// A process thread attribute list holding a pseudo console and, optionally, a
/// job. The values it points to are stored inside it, so they stay valid and
/// unmoved for as long as the list exists.
struct AttributeList {
    /// usize elements give the alignment the opaque list needs.
    buffer: Vec<usize>,
    /// Pointed to by the JOB_LIST attribute. Boxed so its address never moves.
    jobs: Box<[HANDLE; 1]>,
}

impl AttributeList {
    fn new(console: &PseudoConsole, job: Option<&Job>) -> io::Result<Self> {
        let count = if job.is_some() { 2 } else { 1 };
        let mut size = 0usize;
        // SAFETY: a null list with a size pointer is the documented size query; it
        // reports failure (ERROR_INSUFFICIENT_BUFFER) and only writes `size`.
        unsafe { InitializeProcThreadAttributeList(null_mut(), count, 0, &mut size) };
        if size == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut buffer = vec![0usize; size.div_ceil(size_of::<usize>())];
        // SAFETY: `buffer` is writable, usize-aligned and at least `size` bytes.
        let ok = unsafe {
            InitializeProcThreadAttributeList(buffer.as_mut_ptr() as _, count, 0, &mut size)
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        // From here on, Drop deletes the initialized list on every path.
        let mut list = Self {
            buffer,
            jobs: Box::new([job.map_or(null_mut(), |job| job.raw_handle() as HANDLE)]),
        };
        // The pseudo console attribute takes the HPCON value itself as its
        // "pointer" (documented quirk); its size is that of an HPCON.
        // SAFETY: the list is initialized with room for `count` attributes; the
        // value is a plain HPCON that outlives the CreateProcessW call.
        let ok = unsafe {
            UpdateProcThreadAttribute(
                list.as_ptr(),
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                console.0 as *const c_void,
                size_of::<HPCON>(),
                null_mut(),
                null(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        if job.is_some() {
            // SAFETY: as above; `jobs` is a boxed one-element array of live job
            // handles that the list owns, so the pointer stays valid until Drop.
            let ok = unsafe {
                UpdateProcThreadAttribute(
                    list.as_ptr(),
                    0,
                    PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
                    list.jobs.as_ptr() as *const c_void,
                    size_of::<HANDLE>(),
                    null_mut(),
                    null(),
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(list)
    }

    fn as_ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.buffer.as_mut_ptr() as LPPROC_THREAD_ATTRIBUTE_LIST
    }
}

impl Drop for AttributeList {
    fn drop(&mut self) {
        // SAFETY: an AttributeList exists only after a successful initialization,
        // and it is deleted exactly once, here.
        unsafe { DeleteProcThreadAttributeList(self.as_ptr()) };
    }
}

/// What `CreateProcessW` needs, as NUL-terminated UTF-16.
struct Launch {
    application: Vec<u16>,
    command_line: Vec<u16>,
    environment: Vec<u16>,
    directory: Vec<u16>,
}

/// A started process: its handle, its main thread and its PID.
struct Created {
    process: OwnedHandle,
    thread: OwnedHandle,
    pid: u32,
}

fn create_process(
    launch: &mut Launch,
    console: &PseudoConsole,
    job: Option<&Job>,
    suspended: bool,
) -> io::Result<Created> {
    let mut attributes = AttributeList::new(console, job)?;
    // SAFETY: the struct holds only integers and pointers; all-zero is valid.
    let mut startup: STARTUPINFOEXW = unsafe { zeroed() };
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    // Invalid standard handles keep the shell from inheriting this process's
    // redirected stdio (a test runner, a log file); it uses the pseudo console.
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.StartupInfo.hStdInput = INVALID_HANDLE_VALUE;
    startup.StartupInfo.hStdOutput = INVALID_HANDLE_VALUE;
    startup.StartupInfo.hStdError = INVALID_HANDLE_VALUE;
    startup.lpAttributeList = attributes.as_ptr();
    let mut flags = EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT;
    if suspended {
        flags |= CREATE_SUSPENDED;
    }
    // SAFETY: zeroed is a valid PROCESS_INFORMATION; it is only written to.
    let mut info: PROCESS_INFORMATION = unsafe { zeroed() };
    // SAFETY: every string is NUL-terminated UTF-16 that outlives the call;
    // `command_line` is a mutable buffer, as CreateProcessW requires; the block is
    // a double-NUL-terminated UTF-16 environment matching CREATE_UNICODE_ENVIRONMENT;
    // `startup` is a STARTUPINFOEXW whose attribute list outlives the call. No
    // handles are inherited.
    let ok = unsafe {
        CreateProcessW(
            launch.application.as_ptr(),
            launch.command_line.as_mut_ptr(),
            null(),
            null(),
            0,
            flags,
            launch.environment.as_ptr() as *const c_void,
            launch.directory.as_ptr(),
            &startup.StartupInfo,
            &mut info,
        )
    };
    drop(attributes);
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: on success both handles are new and owned only by us.
    let (process, thread) = unsafe {
        (
            OwnedHandle::from_raw_handle(info.hProcess as RawHandle),
            OwnedHandle::from_raw_handle(info.hThread as RawHandle),
        )
    };
    Ok(Created {
        process,
        thread,
        pid: info.dwProcessId,
    })
}

fn resume(thread: &OwnedHandle) -> io::Result<()> {
    // SAFETY: a live thread handle with THREAD_SUSPEND_RESUME (from CreateProcessW).
    if unsafe { ResumeThread(raw(thread)) } == u32::MAX {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Starts the shell inside `job`: with the job list attribute if this Windows
/// accepts it, otherwise suspended, assigned, then resumed. Returns `None` for the
/// job if neither worked; the shell then runs uncontained.
fn start_in_job(
    launch: &mut Launch,
    console: &PseudoConsole,
    job: Job,
) -> io::Result<(Created, Option<Job>, StartPath)> {
    #[cfg(test)]
    let forced = FORCE_SUSPENDED.load(std::sync::atomic::Ordering::SeqCst);
    #[cfg(not(test))]
    let forced = false;
    if !forced {
        match create_process(launch, console, Some(&job), false) {
            Ok(created) => return Ok((created, Some(job), StartPath::JobList)),
            Err(error) => tracing::warn!(
                os_error = error.raw_os_error(),
                "job list attribute refused; starting the shell suspended"
            ),
        }
    }
    let created = create_process(launch, console, None, true)?;
    let assigned = job.assign_handle(created.process.as_raw_handle());
    if let Err(error) = &assigned {
        tracing::warn!(
            os_error = error.raw_os_error(),
            "cannot assign the suspended shell to its job; cleanup is best effort"
        );
    }
    if let Err(error) = resume(&created.thread) {
        let mut child = WinChild {
            process: created.process,
            pid: created.pid,
        };
        let _ = child.kill();
        return Err(error);
    }
    Ok(match assigned {
        Ok(()) => (created, Some(job), StartPath::Suspended),
        Err(_) => (created, None, StartPath::Uncontained),
    })
}

struct WinChild {
    process: OwnedHandle,
    pid: u32,
}

impl PtyChild for WinChild {
    fn pid(&self) -> Option<u32> {
        Some(self.pid)
    }

    fn wait_handle(&self) -> io::Result<OwnedHandle> {
        self.process.try_clone()
    }

    fn try_wait(&mut self) -> io::Result<Option<u32>> {
        // SAFETY: `self.process` is a live process handle owned by `self`.
        match unsafe { WaitForSingleObject(raw(&self.process), 0) } {
            WAIT_OBJECT_0 => {
                let mut code = 0u32;
                // SAFETY: live handle and a writable u32.
                if unsafe { GetExitCodeProcess(raw(&self.process), &mut code) } == 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(Some(code))
            }
            WAIT_TIMEOUT => Ok(None),
            _ => Err(io::Error::last_os_error()),
        }
    }

    fn kill(&mut self) -> io::Result<()> {
        // SAFETY: live process handle with PROCESS_TERMINATE (from CreateProcessW).
        if unsafe { TerminateProcess(raw(&self.process), 1) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

impl PtyBackend for WinPty {
    fn name(&self) -> &'static str {
        "winpty (kernel32 pseudo console)"
    }

    fn spawn(&self, command: &ShellCommand, directory: &Path, size: Size) -> AppResult<Spawned> {
        let console_error =
            |e: io::Error| AppError::io(format!("Cannot create Windows ConPTY: {e}"));
        let (input_read, input_write) = pipe().map_err(console_error)?;
        let (output_read, output_write) = pipe().map_err(console_error)?;
        let console =
            PseudoConsole::new(size, &input_read, &output_write).map_err(console_error)?;
        // The console host holds its own copies now.
        drop(input_read);
        drop(output_write);
        let mut launch = Launch {
            application: wide(&command.program),
            command_line: wide(command_line(command)),
            environment: environment_block(std::env::vars_os(), &SHELL_ENVIRONMENT),
            directory: wide(directory),
        };
        let started = match Job::new() {
            Ok(job) => start_in_job(&mut launch, &console, job),
            Err(error) => {
                tracing::warn!(
                    os_error = error.raw_os_error(),
                    "cannot create a job object; cleanup is best effort"
                );
                create_process(&mut launch, &console, None, false)
                    .map(|created| (created, None, StartPath::Uncontained))
            }
        };
        let (created, job, start) =
            started.map_err(|e| AppError::io(format!("Cannot start {}: {e}", command.label)))?;
        Ok(Spawned {
            console: Box::new(console),
            child: Box::new(WinChild {
                process: created.process,
                pid: created.pid,
            }),
            reader: Box::new(File::from(output_read)),
            writer: Box::new(File::from(input_write)),
            outside_job: job.is_some().then_some(Duration::ZERO),
            job,
            start,
            answers_cursor_query: false,
        })
    }
}

/// Splits a command line the way `CommandLineToArgvW` does, for the quoting tests.
#[cfg(test)]
pub fn parse_command_line(line: &str) -> Vec<String> {
    use windows_sys::Win32::{Foundation::LocalFree, UI::Shell::CommandLineToArgvW};
    let line = wide(line);
    let mut count = 0i32;
    // SAFETY: `line` is NUL-terminated UTF-16 and `count` is writable.
    let argv = unsafe { CommandLineToArgvW(line.as_ptr(), &mut count) };
    assert!(!argv.is_null(), "CommandLineToArgvW failed");
    let args = (0..count as usize)
        .map(|index| {
            // SAFETY: CommandLineToArgvW returned `count` valid NUL-terminated strings.
            unsafe {
                let arg = *argv.add(index);
                let length = (0..).take_while(|&i| *arg.add(i) != 0).count();
                String::from_utf16_lossy(std::slice::from_raw_parts(arg, length))
            }
        })
        .collect();
    // SAFETY: the array was allocated by CommandLineToArgvW and is freed once.
    unsafe { LocalFree(argv as _) };
    args
}

/// Starts `program` suspended inside `job` through the job list attribute, checks
/// membership before any of its code has run, then ends it. Proves the attribute
/// works on this Windows version without a pseudo console in the way.
#[cfg(test)]
pub fn job_member_before_first_instruction(job: &Job, program: &Path) -> io::Result<bool> {
    let (input_read, _input_write) = pipe()?;
    let (_output_read, output_write) = pipe()?;
    let console = PseudoConsole::new(Size { cols: 80, rows: 25 }, &input_read, &output_write)?;
    let mut launch = Launch {
        application: wide(program),
        command_line: wide(program),
        environment: environment_block(std::env::vars_os(), &[]),
        directory: wide(std::env::temp_dir()),
    };
    let created = create_process(&mut launch, &console, Some(job), true)?;
    let member = job.contains(created.process.as_raw_handle())?;
    let mut child = WinChild {
        process: created.process,
        pid: created.pid,
    };
    child.kill()?;
    Ok(member)
}

/// Whether a module of this name is loaded into this process.
#[cfg(test)]
pub fn module_loaded(name: &str) -> bool {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    let name = wide(name);
    // SAFETY: `name` is NUL-terminated UTF-16; the returned handle is not owned
    // (no reference is added) and is only compared with null.
    !unsafe { GetModuleHandleW(name.as_ptr()) }.is_null()
}

/// A manual-reset event that wakes a thread blocked in [`wait_exit_or_wake`].
pub struct WakeEvent(OwnedHandle);

impl WakeEvent {
    pub fn new() -> io::Result<Self> {
        use windows_sys::Win32::System::Threading::CreateEventW;
        // SAFETY: null attributes and name are valid; manual reset, not signaled.
        let handle = unsafe { CreateEventW(null(), 1, 0, null()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a new event handle owned only by us.
        Ok(Self(unsafe {
            OwnedHandle::from_raw_handle(handle as RawHandle)
        }))
    }

    pub fn set(&self) {
        use windows_sys::Win32::System::Threading::SetEvent;
        // SAFETY: a live event handle owned by `self`.
        unsafe { SetEvent(raw(&self.0)) };
    }
}

/// Why [`wait_exit_or_wake`] returned.
#[derive(Debug, PartialEq, Eq)]
pub enum Woke {
    Exited,
    Woken,
}

/// Blocks, without a timeout, until `process` exits or `wake` is set.
pub fn wait_exit_or_wake(process: &OwnedHandle, wake: &WakeEvent) -> io::Result<Woke> {
    use windows_sys::Win32::System::Threading::{WaitForMultipleObjects, INFINITE};
    let handles = [raw(process), raw(&wake.0)];
    // SAFETY: both handles are live and owned by the callers for the whole call;
    // the array pointer and count describe `handles`.
    match unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) } {
        WAIT_OBJECT_0 => Ok(Woke::Exited),
        result if result == WAIT_OBJECT_0 + 1 => Ok(Woke::Woken),
        _ => Err(io::Error::last_os_error()),
    }
}

/// A new handle to the same process, for a thread that waits on it while the
/// session (and the original handle) may be dropped at any time.
pub fn duplicate_process_handle(process: RawHandle) -> io::Result<OwnedHandle> {
    // SAFETY: callers pass a handle they own and keep open for this call; the
    // borrow ends before it returns, and try_clone duplicates it into a new one.
    unsafe { std::os::windows::io::BorrowedHandle::borrow_raw(process) }.try_clone_to_owned()
}
