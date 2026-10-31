use super::{
    output::{OutputBuffer, StartupCursor},
    shells::shell_command,
    Engine, EngineEvent, EventSink, ExitEvent,
};
use crate::{
    error::{AppError, AppResult, ErrorCode},
    logs::RunLog,
    models::{OutputEvent, SessionInfo, SessionStatus, Shell},
    threads,
};
use parking_lot::{Condvar, Mutex};
use portable_pty::{native_pty_system, Child, MasterPty, PtySize};
use std::{
    io::{self, Read, Write},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Weak,
    },
    thread,
    time::Duration,
};

/// Pseudo consoles being closed off-thread (see `Process::drop`), so `shutdown` can
/// wait for them: a process that exits first would leave their console hosts behind.
static PTY_CLOSES: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());

/// Waits up to `timeout` for pseudo consoles that are still being closed.
pub(super) fn wait_for_pty_closes(timeout: Duration) {
    let (count, closed) = &PTY_CLOSES;
    let mut count = count.lock();
    closed.wait_while_for(&mut count, |n| *n > 0, timeout);
}

/// One pseudo console close in progress. Dropping it, even during a panic, ends it.
#[cfg(windows)]
struct PendingClose;

#[cfg(windows)]
impl PendingClose {
    fn start() -> Self {
        *PTY_CLOSES.0.lock() += 1;
        Self
    }
}

#[cfg(windows)]
impl Drop for PendingClose {
    fn drop(&mut self) {
        *PTY_CLOSES.0.lock() -= 1;
        PTY_CLOSES.1.notify_all();
    }
}

pub(super) struct Process {
    pub(super) id: String,
    pub(super) info: Mutex<SessionInfo>,
    backend: Backend,
    pub(super) output: Mutex<OutputBuffer>,
    stopping: AtomicBool,
    /// Set by any explicit stop (Stop, Restart, removal, app shutdown) and never
    /// cleared, so an exit can be told apart from a failure without looking at the
    /// exit code a terminated process happens to report.
    stop_requested: AtomicBool,
    log: Option<RunLog>,
    /// How long the shell ran before it joined its job, for diagnostics and benches.
    pub(super) outside_job: Option<Duration>,
    /// Declared last so it is dropped last: closing it kills whatever is left.
    #[cfg(windows)]
    pub(super) job: Option<crate::job::Job>,
}

/// Where a session's shell runs.
enum Backend {
    /// On a pseudo console owned by this process.
    Local(Local),
    /// In the elevated host. The control is attached once UAC and the host's
    /// handshake have succeeded.
    #[cfg(windows)]
    Remote(Mutex<Option<crate::admin::RemoteControl>>),
}

struct Local {
    /// Both are taken when the shell exits, which closes the pseudo console.
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    writer: Mutex<Option<Box<dyn Write + Send>>>,
    child: Mutex<Box<dyn Child + Send + Sync>>,
}

/// A shell freshly started on a new pseudo console, before it becomes a `Process`.
pub(super) struct Pty {
    master: Box<dyn MasterPty + Send>,
    reader: Box<dyn Read + Send>,
    writer: Box<dyn Write + Send>,
    pub(super) child: Box<dyn Child + Send + Sync>,
    #[cfg(windows)]
    pub(super) job: Option<crate::job::Job>,
    /// How long the shell ran before it joined its job (`None` if unknown).
    pub(super) outside_job: Option<Duration>,
}

impl Pty {
    pub(super) fn contained(&self) -> bool {
        #[cfg(windows)]
        {
            self.job.is_some()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }
}

/// Opens a pseudo console and starts the shell in `directory`, contained in a job.
pub(super) fn open(shell: Shell, directory: &Path, command: Option<&str>) -> AppResult<Pty> {
    let pair = native_pty_system()
        .openpty(PtySize {
            rows: 30,
            cols: 120,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| AppError::io(format!("Cannot create Windows ConPTY: {e}")))?;
    let mut cmd = shell_command(shell, command);
    cmd.cwd(directory);
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");
    cmd.env("OLUZA_SHELL", "1");
    let reader = pair
        .master
        .try_clone_reader()
        .map_err(|e| AppError::io(e.to_string()))?;
    let writer = pair
        .master
        .take_writer()
        .map_err(|e| AppError::io(e.to_string()))?;
    let child = pair
        .slave
        .spawn_command(cmd)
        .map_err(|e| AppError::io(format!("Cannot start {}: {e}", shell.label())))?;
    drop(pair.slave);
    #[cfg(windows)]
    let (job, outside_job) = match contain(child.as_ref()) {
        Some((job, outside)) => (Some(job), outside),
        None => (None, None),
    };
    #[cfg(not(windows))]
    let outside_job = None;
    Ok(Pty {
        master: pair.master,
        reader,
        writer,
        child,
        #[cfg(windows)]
        job,
        outside_job,
    })
}

#[cfg(windows)]
impl Drop for Process {
    /// End the process tree, then close the pseudo console on its own thread.
    /// `ClosePseudoConsole` blocks until the console's output is drained, and the
    /// last reference to a `Process` can be dropped by the very thread that drains
    /// it (the output reader). Closing here would then wait on itself until a
    /// system timeout, so the close is moved off whichever thread dropped us.
    fn drop(&mut self) {
        if let Some(job) = &self.job {
            let _ = job.terminate();
        }
        let Backend::Local(local) = &mut self.backend else {
            return;
        };
        // The watcher thread polls, so a run closed right after Stop may be dropped
        // before it saw the exit; read the status here so the saved log has a code.
        if let Some(log) = &self.log {
            let code = local
                .child
                .get_mut()
                .try_wait()
                .ok()
                .flatten()
                .map(|status| status.exit_code());
            log.finish(code);
        }
        let writer = local.writer.get_mut().take();
        let master = local.master.get_mut().take();
        if master.is_some() {
            let pending = PendingClose::start();
            // If no thread can be started, the closure (and the console) is dropped here.
            let _ = threads::spawn("oluza-pty-close", move || {
                drop(writer);
                drop(master);
                drop(pending);
            });
        }
    }
}

impl Process {
    /// A session on a local pseudo console. Returns the output reader, which the
    /// caller hands to [`spawn_reader`].
    pub(super) fn local(
        info: SessionInfo,
        pty: Pty,
        log: Option<RunLog>,
    ) -> (Self, Box<dyn Read + Send>) {
        let process = Self {
            id: info.id.clone(),
            info: Mutex::new(info),
            backend: Backend::Local(Local {
                master: Mutex::new(Some(pty.master)),
                writer: Mutex::new(Some(pty.writer)),
                child: Mutex::new(pty.child),
            }),
            output: Mutex::new(OutputBuffer::default()),
            stopping: AtomicBool::new(false),
            stop_requested: AtomicBool::new(false),
            log,
            outside_job: pty.outside_job,
            #[cfg(windows)]
            job: pty.job,
        };
        (process, pty.reader)
    }

    /// A session whose shell runs in the elevated host; it has no local console.
    #[cfg(windows)]
    pub(super) fn remote(info: SessionInfo) -> Self {
        Self {
            id: info.id.clone(),
            info: Mutex::new(info),
            backend: Backend::Remote(Mutex::new(None)),
            output: Mutex::new(OutputBuffer::default()),
            stopping: AtomicBool::new(false),
            stop_requested: AtomicBool::new(false),
            log: None,
            outside_job: None,
            job: None,
        }
    }

    #[cfg(windows)]
    pub(super) fn attach_remote(&self, control: crate::admin::RemoteControl) {
        if let Backend::Remote(remote) = &self.backend {
            *remote.lock() = Some(control);
        }
    }

    /// Asks the elevated host to end its shell, if this is an elevated session.
    #[cfg(windows)]
    pub(super) fn stop_remote(&self) {
        if let Backend::Remote(remote) = &self.backend {
            if let Some(control) = remote.lock().as_ref() {
                let _ = control.stop();
            }
        }
    }

    /// Stores output and forwards it to the UI.
    pub(super) fn publish(&self, sink: &EventSink, bytes: &[u8]) {
        if let Some(log) = &self.log {
            log.write(bytes);
        }
        let chunk = self.output.lock().push(bytes);
        sink(EngineEvent::Output(OutputEvent {
            id: self.id.clone(),
            chunk,
        }));
    }

    /// A dim one-line status message, like the error lines written for elevated hosts.
    pub(super) fn note(&self, sink: &EventSink, text: &str) {
        self.publish(
            sink,
            format!("\r\n\x1b[2m[OLUZA: {text}]\x1b[0m\r\n").as_bytes(),
        );
    }

    /// One of the session's helper threads panicked. End the session's processes
    /// and show it as exited; nothing restarts it, and other sessions are untouched.
    pub(super) fn fail(&self, sink: &EventSink, what: &str) {
        tracing::error!(
            session = self.id,
            what,
            "session ended after an internal error"
        );
        self.stop_requested.store(true, Ordering::SeqCst);
        self.note(
            sink,
            &format!("internal error in the {what}; this session was ended"),
        );
        #[cfg(windows)]
        if let Some(job) = &self.job {
            let _ = job.terminate();
        }
        let mut info = self.info.lock();
        info.status = SessionStatus::Exited;
        sink(EngineEvent::Changed(info.clone()));
    }

    pub(super) fn write(&self, data: &str) -> AppResult<()> {
        let exited = || AppError::not_found("This process has exited.");
        match &self.backend {
            #[cfg(windows)]
            Backend::Remote(remote) => remote
                .lock()
                .as_ref()
                .ok_or_else(exited)?
                .write(data)
                .map_err(AppError::io),
            Backend::Local(local) => {
                let mut writer = local.writer.lock();
                let writer = writer.as_mut().ok_or_else(exited)?;
                writer
                    .write_all(data.as_bytes())
                    .and_then(|_| writer.flush())
                    .map_err(|e| AppError::io(format!("Cannot write to terminal: {e}")))
            }
        }
    }

    pub(super) fn resize(&self, cols: u16, rows: u16) -> AppResult<()> {
        match &self.backend {
            #[cfg(windows)]
            Backend::Remote(remote) => match remote.lock().as_ref() {
                Some(control) => control.resize(cols, rows).map_err(AppError::io),
                None => Ok(()),
            },
            Backend::Local(local) => {
                if let Some(master) = local.master.lock().as_ref() {
                    master
                        .resize(PtySize {
                            rows,
                            cols,
                            pixel_width: 0,
                            pixel_height: 0,
                        })
                        .map_err(|e| AppError::io(format!("Cannot resize terminal: {e}")))?;
                }
                Ok(())
            }
        }
    }

    pub(super) fn stop(&self, sink: &EventSink) -> AppResult<()> {
        if self.info.lock().status != SessionStatus::Running {
            return Ok(());
        }
        self.stop_requested.store(true, Ordering::SeqCst);
        if self.stopping.swap(true, Ordering::SeqCst) {
            return Err(AppError::new(
                ErrorCode::Busy,
                "This process is already stopping.",
            ));
        }
        let result = match &self.backend {
            #[cfg(windows)]
            Backend::Remote(remote) => match remote.lock().as_ref() {
                Some(control) => control.stop().map_err(AppError::io),
                None => Err(AppError::io("Terminal process handle is unavailable.")),
            },
            Backend::Local(local) => self.stop_tree(local, sink),
        };
        self.stopping.store(false, Ordering::SeqCst);
        result
    }

    fn stop_tree(&self, local: &Local, sink: &EventSink) -> AppResult<()> {
        #[cfg(windows)]
        {
            if let Some(job) = &self.job {
                if job.terminate().is_ok() && wait_for_exit(local, STOP_TIMEOUT) {
                    let remaining = leftover_pids(job);
                    if remaining.is_empty() {
                        tracing::info!(session = self.id, path = "job", "session stopped");
                        self.note(sink, "stopped: job object ended the whole process tree");
                        return Ok(());
                    }
                    for pid in &remaining {
                        taskkill(*pid);
                    }
                    tracing::info!(
                        session = self.id,
                        path = "job, then taskkill",
                        outlived = remaining.len(),
                        "session stopped"
                    );
                    self.note(
                        sink,
                        &format!(
                            "stopped: {} process(es) outlived the job; taskkill fallback ran",
                            remaining.len()
                        ),
                    );
                    return Ok(());
                }
                tracing::warn!(
                    session = self.id,
                    path = "taskkill after job timeout",
                    "stopping session"
                );
                self.note(
                    sink,
                    "job did not end the shell in time; using taskkill fallback",
                );
            } else {
                tracing::info!(
                    session = self.id,
                    path = "taskkill, no job",
                    "stopping session"
                );
                self.note(
                    sink,
                    "stopped without a job object; using taskkill fallback",
                );
            }
        }
        #[cfg(not(windows))]
        let _ = sink;
        let mut child = local.child.lock();
        if child
            .try_wait()
            .map_err(|e| AppError::io(e.to_string()))?
            .is_some()
        {
            return Ok(());
        }
        // Fallback only: taskkill /T stops current descendants of the owned live child.
        #[cfg(windows)]
        if let Some(pid) = child.process_id() {
            if taskkill(pid) {
                return Ok(());
            }
        }
        child
            .kill()
            .map_err(|e| AppError::io(format!("Cannot stop process: {e}")))
    }
}

/// Lets a test force the reader thread to panic by printing this text.
#[cfg(test)]
pub(super) const TEST_READER_PANIC: &[u8] = b"OLUZA_TEST_READER_PANIC";

/// Reads the pseudo console until EOF and publishes what it reads. Holds only a
/// weak reference, so dropping the Engine (or closing a session) drops the Process
/// and with it the Job handle.
pub(super) fn spawn_reader(
    mut reader: Box<dyn Read + Send>,
    process: Weak<Process>,
    sink: EventSink,
) -> io::Result<()> {
    thread::Builder::new()
        .name("oluza-session-output".into())
        .spawn(move || {
            let mut buffer = [0u8; 16 * 1024];
            let read = threads::catch("the session output reader", || {
                read_output(&mut *reader, &mut buffer, &process, &sink)
            });
            if read.is_err() {
                if let Some(process) = process.upgrade() {
                    process.fail(&sink, "output reader");
                }
                // Closing the pseudo console blocks until its output has been read.
                while matches!(reader.read(&mut buffer), Ok(count) if count > 0) {}
            }
        })
        .map(|_| ())
}

fn read_output(
    reader: &mut dyn Read,
    buffer: &mut [u8],
    process: &Weak<Process>,
    sink: &EventSink,
) {
    let mut cursor = StartupCursor::new();
    loop {
        match reader.read(buffer) {
            Ok(0) | Err(_) => break,
            Ok(count) => {
                let Some(process) = process.upgrade() else {
                    // The session is gone. Keep draining until EOF: closing the
                    // pseudo console blocks until its output has been read.
                    continue;
                };
                let Backend::Local(local) = &process.backend else {
                    continue;
                };
                let (bytes, reply) = cursor.filter(&buffer[..count]);
                #[cfg(test)]
                if bytes
                    .windows(TEST_READER_PANIC.len())
                    .any(|part| part == TEST_READER_PANIC)
                {
                    panic!("reader panic forced by a test");
                }
                if reply {
                    if let Some(writer) = local.writer.lock().as_mut() {
                        let _ = writer.write_all(b"\x1b[1;1R").and_then(|_| writer.flush());
                    }
                }
                if bytes.is_empty() {
                    continue;
                }
                process.publish(sink, &bytes);
            }
        }
    }
}

/// Polls the child until it exits, then marks the session exited and reports it.
pub(super) fn spawn_waiter(
    process: &Arc<Process>,
    engine: Weak<Engine>,
    sink: EventSink,
) -> io::Result<()> {
    let waiting = Arc::downgrade(process);
    let (failed, failed_sink) = (waiting.clone(), sink.clone());
    threads::spawn_with(
        "oluza-session-wait",
        move || wait_for_child(&waiting, &engine, &sink),
        move |_| {
            if let Some(process) = failed.upgrade() {
                process.fail(&failed_sink, "process watcher");
            }
        },
    )
}

fn wait_for_child(waiting: &Weak<Process>, engine: &Weak<Engine>, sink: &EventSink) {
    loop {
        let Some(process) = waiting.upgrade() else {
            break;
        };
        let Backend::Local(local) = &process.backend else {
            break;
        };
        let result = local.child.lock().try_wait();
        match result {
            Ok(Some(status)) => {
                if let Some(log) = &process.log {
                    log.finish(Some(status.exit_code()));
                }
                let stop_requested = process.stop_requested.load(Ordering::SeqCst);
                tracing::info!(
                    session = process.id,
                    exit_code = status.exit_code(),
                    stop_requested,
                    "session exited"
                );
                let mut info = process.info.lock();
                info.status = SessionStatus::Exited;
                info.exit_code = Some(status.exit_code());
                sink(EngineEvent::Changed(info.clone()));
                let exited = info.clone();
                drop(info);
                local.writer.lock().take();
                local.master.lock().take();
                if let Some(engine) = engine.upgrade() {
                    engine.report_exit(ExitEvent {
                        session: exited,
                        stop_requested,
                    });
                }
                break;
            }
            Err(_) => break,
            Ok(None) => {
                drop(process);
                thread::sleep(Duration::from_millis(150));
            }
        }
    }
}

#[cfg(windows)]
const STOP_TIMEOUT: Duration = Duration::from_secs(5);

/// Creates the session's Job Object and puts the freshly spawned shell in it.
/// A failure is not fatal: the session runs with best-effort cleanup instead.
/// Also returns how long the shell had been running when it joined the job.
#[cfg(windows)]
fn contain(child: &(dyn Child + Send + Sync)) -> Option<(crate::job::Job, Option<Duration>)> {
    let job = crate::job::Job::new().ok()?;
    let pid = child.process_id()?;
    // Prefer the handle portable-pty already owns for the child; otherwise open one
    // by PID, which is safe because `child` keeps the process (and its PID) alive.
    match child.as_raw_handle() {
        Some(handle) => job.assign_handle(handle),
        None => job.assign_pid(pid),
    }
    .ok()?;
    let outside = child
        .as_raw_handle()
        .and_then(|handle| crate::job::process_age(handle).ok());
    job.adopt_descendants(pid);
    Some((job, outside))
}

#[cfg(windows)]
fn wait_for_exit(local: &Local, timeout: Duration) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if matches!(local.child.lock().try_wait(), Ok(Some(_))) {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(25));
    }
}

/// Members still in the job after the shell exited (processes need a moment to leave).
#[cfg(windows)]
fn leftover_pids(job: &crate::job::Job) -> Vec<u32> {
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    loop {
        let ids = job.process_ids().unwrap_or_default();
        if ids.is_empty() || std::time::Instant::now() >= deadline {
            return ids;
        }
        thread::sleep(Duration::from_millis(25));
    }
}

#[cfg(windows)]
pub(super) fn taskkill(pid: u32) -> bool {
    use std::os::windows::process::CommandExt;
    matches!(
        std::process::Command::new(super::shells::system_executable("taskkill.exe"))
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .creation_flags(0x08000000)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status(),
        Ok(s) if s.success()
    )
}
