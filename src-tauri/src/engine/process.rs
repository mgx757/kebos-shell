use super::{
    output::{OutputBuffer, OutputStream, StartupCursor},
    shells::shell_command,
    Engine, EngineEvent, EventSink, ExitEvent,
};
use crate::{
    error::{AppError, AppResult, ErrorCode},
    logs::RunLog,
    models::{OutputEvent, SessionInfo, SessionStatus, Shell},
    pty::{self, PtyChild, PtyConsole, Size, Spawned, StartPath},
    threads,
};
use parking_lot::{Condvar, Mutex};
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
    /// Live output to an attached frontend, with its flow control.
    pub(super) stream: Arc<OutputStream>,
    stopping: AtomicBool,
    /// Set by any explicit stop (Stop, Restart, removal, app shutdown) and never
    /// cleared, so an exit can be told apart from a failure without looking at the
    /// exit code a terminated process happens to report.
    stop_requested: AtomicBool,
    log: Option<RunLog>,
    /// How long the shell ran before it joined its job, for diagnostics and benches.
    pub(super) outside_job: Option<Duration>,
    /// How the shell got into its job.
    pub(super) start: StartPath,
    /// Set when the session is dropped, so its waiter thread stops waiting.
    #[cfg(windows)]
    wake: Option<Arc<pty::WakeEvent>>,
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
    console: Mutex<Option<Box<dyn PtyConsole>>>,
    writer: Mutex<Option<Box<dyn Write + Send>>>,
    child: Mutex<Box<dyn PtyChild>>,
    /// The console waits for an answer to its start-up cursor query (legacy only).
    answers_cursor_query: bool,
}

/// Opens a pseudo console on the active backend and starts the shell in
/// `directory`, contained in a job.
pub(super) fn open(shell: Shell, directory: &Path, command: Option<&str>) -> AppResult<Spawned> {
    pty::active().spawn(
        &shell_command(shell, command),
        directory,
        Size {
            cols: 120,
            rows: 30,
        },
    )
}

pub(super) fn contained(pty: &Spawned) -> bool {
    #[cfg(windows)]
    {
        pty.job.is_some()
    }
    #[cfg(not(windows))]
    {
        let _ = pty;
        false
    }
}

#[cfg(windows)]
impl Drop for Process {
    /// End the process tree, then close the pseudo console on its own thread.
    /// `ClosePseudoConsole` blocks until the console's output is drained, and the
    /// last reference to a `Process` can be dropped by the very thread that drains
    /// it (the output reader). Closing here would then wait on itself until a
    /// system timeout, so the close is moved off whichever thread dropped us.
    fn drop(&mut self) {
        self.stream.close();
        if let Some(wake) = &self.wake {
            wake.set();
        }
        if let Some(job) = &self.job {
            let _ = job.terminate();
        }
        let Backend::Local(local) = &mut self.backend else {
            return;
        };
        // The watcher thread polls, so a run closed right after Stop may be dropped
        // before it saw the exit; read the status here so the saved log has a code.
        if let Some(log) = &self.log {
            let code = local.child.get_mut().try_wait().ok().flatten();
            log.finish(code);
        }
        // Stop accepting input; the job above has already ended the processes.
        drop(local.writer.get_mut().take());
        let console = local.console.get_mut().take();
        if console.is_some() {
            let pending = PendingClose::start();
            // The reader keeps draining the output pipe while the console closes,
            // and closes its end of the pipe at EOF. If no thread can be started,
            // the closure (and the console) is dropped here.
            let _ = threads::spawn("oluza-pty-close", move || {
                drop(console);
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
        pty: Spawned,
        log: Option<RunLog>,
    ) -> (Self, Box<dyn Read + Send>) {
        let process = Self {
            id: info.id.clone(),
            info: Mutex::new(info),
            backend: Backend::Local(Local {
                console: Mutex::new(Some(pty.console)),
                writer: Mutex::new(Some(pty.writer)),
                child: Mutex::new(pty.child),
                answers_cursor_query: pty.answers_cursor_query,
            }),
            output: Mutex::new(OutputBuffer::default()),
            stream: Arc::default(),
            stopping: AtomicBool::new(false),
            stop_requested: AtomicBool::new(false),
            log,
            outside_job: pty.outside_job,
            start: pty.start,
            #[cfg(windows)]
            wake: pty::WakeEvent::new().ok().map(Arc::new),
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
            stream: Arc::default(),
            stopping: AtomicBool::new(false),
            stop_requested: AtomicBool::new(false),
            log: None,
            outside_job: None,
            start: StartPath::Uncontained,
            wake: None,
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
        let mut output = self.output.lock();
        let chunk = output.push(bytes);
        self.stream.push(chunk.seq, bytes);
        drop(output);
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
                if let Some(console) = local.console.lock().as_ref() {
                    console
                        .resize(Size { cols, rows })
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
        if let Some(pid) = child.pid() {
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
    stream: Arc<OutputStream>,
    sink: EventSink,
) -> io::Result<()> {
    thread::Builder::new()
        .name("oluza-session-output".into())
        .spawn(move || {
            let mut buffer = [0u8; 16 * 1024];
            let read = threads::catch("the session output reader", || {
                read_output(&mut *reader, &mut buffer, &process, &stream, &sink)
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
    stream: &OutputStream,
    sink: &EventSink,
) {
    // Only the legacy console asks where the cursor is (see `StartupCursor`).
    let mut cursor = process
        .upgrade()
        .and_then(|process| match &process.backend {
            Backend::Local(local) if local.answers_cursor_query => Some(StartupCursor::new()),
            _ => None,
        });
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
                let (bytes, reply) = match cursor.as_mut() {
                    Some(cursor) => cursor.filter(&buffer[..count]),
                    None => (buffer[..count].to_vec(), false),
                };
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
                drop(process);
                // Pauses only while a frontend is attached and behind; the program
                // in the session then waits, as it would in any terminal.
                stream.wait_for_room();
            }
        }
    }
}

/// Waits for the child to exit, then marks the session exited and reports it.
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

/// Blocks on the process handle until the shell exits or the session is dropped.
/// Returns false when there is nothing left to report. On an error the caller
/// falls back to polling.
#[cfg(windows)]
fn block_until_exit(waiting: &Weak<Process>) -> bool {
    let prepared = waiting.upgrade().and_then(|process| {
        let Backend::Local(local) = &process.backend else {
            return None;
        };
        let handle = local.child.lock().wait_handle().ok()?;
        Some((handle, process.wake.clone()?))
        // The strong reference ends here, so the wait never keeps a session alive.
    });
    let Some((handle, wake)) = prepared else {
        return true;
    };
    !matches!(pty::wait_exit_or_wake(&handle, &wake), Ok(pty::Woke::Woken))
}

/// Waiter threads currently running, so tests can see that closing ends them.
#[cfg(test)]
pub(super) static LIVE_WAITERS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

fn wait_for_child(waiting: &Weak<Process>, engine: &Weak<Engine>, sink: &EventSink) {
    #[cfg(test)]
    LIVE_WAITERS.fetch_add(1, Ordering::SeqCst);
    #[cfg(test)]
    struct Live;
    #[cfg(test)]
    impl Drop for Live {
        fn drop(&mut self) {
            LIVE_WAITERS.fetch_sub(1, Ordering::SeqCst);
        }
    }
    #[cfg(test)]
    let _live = Live;
    #[cfg(windows)]
    if !block_until_exit(waiting) {
        return;
    }
    loop {
        let Some(process) = waiting.upgrade() else {
            break;
        };
        let Backend::Local(local) = &process.backend else {
            break;
        };
        let result = local.child.lock().try_wait();
        match result {
            Ok(Some(code)) => {
                if let Some(log) = &process.log {
                    log.finish(Some(code));
                }
                let stop_requested = process.stop_requested.load(Ordering::SeqCst);
                tracing::info!(
                    session = process.id,
                    exit_code = code,
                    stop_requested,
                    "session exited"
                );
                let mut info = process.info.lock();
                info.status = SessionStatus::Exited;
                info.exit_code = Some(code);
                sink(EngineEvent::Changed(info.clone()));
                let exited = info.clone();
                drop(info);
                local.writer.lock().take();
                local.console.lock().take();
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
                // Only reached when blocking on the handle was not possible.
                drop(process);
                thread::sleep(Duration::from_millis(150));
            }
        }
    }
}

#[cfg(windows)]
const STOP_TIMEOUT: Duration = Duration::from_secs(5);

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
