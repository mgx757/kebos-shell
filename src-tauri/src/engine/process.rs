use super::{
    output::{OutputBuffer, StartupCursor},
    shells::shell_command,
    Engine, EngineEvent, EventSink, ExitEvent,
};
use crate::{
    error::{AppError, AppResult, ErrorCode},
    logs::RunLog,
    models::{OutputEvent, SessionInfo, SessionStatus, Shell},
};
use portable_pty::{native_pty_system, Child, MasterPty, PtySize};
use std::{
    io::{Read, Write},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex, Weak,
    },
    thread,
    time::Duration,
};

/// Pseudo consoles being closed off-thread (see `Process::drop`), so `shutdown` can
/// wait for them: a process that exits first would leave their console hosts behind.
static PTY_CLOSES: (Mutex<usize>, std::sync::Condvar) = (Mutex::new(0), std::sync::Condvar::new());

/// Waits up to `timeout` for pseudo consoles that are still being closed.
pub(super) fn wait_for_pty_closes(timeout: Duration) {
    let (count, closed) = &PTY_CLOSES;
    let _ = closed.wait_timeout_while(count.lock().unwrap(), timeout, |n| *n > 0);
}

pub(super) struct Process {
    pub(super) id: String,
    pub(super) info: Mutex<SessionInfo>,
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    writer: Mutex<Option<Box<dyn Write + Send>>>,
    child: Mutex<Option<Box<dyn Child + Send + Sync>>>,
    #[cfg(windows)]
    pub(super) remote: Mutex<Option<crate::admin::RemoteControl>>,
    pub(super) output: Mutex<OutputBuffer>,
    stopping: AtomicBool,
    /// Set by any explicit stop (Stop, Restart, removal, app shutdown) and never
    /// cleared, so an exit can be told apart from a failure without looking at the
    /// exit code a terminated process happens to report.
    stop_requested: AtomicBool,
    log: Option<RunLog>,
    /// Declared last so it is dropped last: closing it kills whatever is left.
    #[cfg(windows)]
    pub(super) job: Option<crate::job::Job>,
}

/// A shell freshly started on a new pseudo console, before it becomes a `Process`.
pub(super) struct Pty {
    master: Box<dyn MasterPty + Send>,
    reader: Box<dyn Read + Send>,
    writer: Box<dyn Write + Send>,
    pub(super) child: Box<dyn Child + Send + Sync>,
    #[cfg(windows)]
    pub(super) job: Option<crate::job::Job>,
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
    let job = contain(child.as_ref());
    Ok(Pty {
        master: pair.master,
        reader,
        writer,
        child,
        #[cfg(windows)]
        job,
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
        // The watcher thread polls, so a run closed right after Stop may be dropped
        // before it saw the exit; read the status here so the saved log has a code.
        if let Some(log) = &self.log {
            let code = self
                .child
                .get_mut()
                .unwrap()
                .as_mut()
                .and_then(|child| child.try_wait().ok().flatten())
                .map(|status| status.exit_code());
            log.finish(code);
        }
        let writer = self.writer.get_mut().unwrap().take();
        let master = self.master.get_mut().unwrap().take();
        if master.is_some() {
            *PTY_CLOSES.0.lock().unwrap() += 1;
            thread::spawn(move || {
                drop(writer);
                drop(master);
                *PTY_CLOSES.0.lock().unwrap() -= 1;
                PTY_CLOSES.1.notify_all();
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
            master: Mutex::new(Some(pty.master)),
            writer: Mutex::new(Some(pty.writer)),
            child: Mutex::new(Some(pty.child)),
            #[cfg(windows)]
            remote: Mutex::new(None),
            output: Mutex::new(OutputBuffer::default()),
            stopping: AtomicBool::new(false),
            stop_requested: AtomicBool::new(false),
            log,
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
            master: Mutex::new(None),
            writer: Mutex::new(None),
            child: Mutex::new(None),
            remote: Mutex::new(None),
            output: Mutex::new(OutputBuffer::default()),
            stopping: AtomicBool::new(false),
            stop_requested: AtomicBool::new(false),
            log: None,
            job: None,
        }
    }

    /// Stores output and forwards it to the UI.
    pub(super) fn publish(&self, sink: &EventSink, bytes: &[u8]) {
        if let Some(log) = &self.log {
            log.write(bytes);
        }
        let chunk = self.output.lock().unwrap().push(bytes);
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

    pub(super) fn write(&self, data: &str) -> AppResult<()> {
        #[cfg(windows)]
        if let Some(remote) = self.remote.lock().unwrap().as_ref() {
            return remote.write(data).map_err(AppError::io);
        }
        let mut writer = self.writer.lock().unwrap();
        let writer = writer
            .as_mut()
            .ok_or_else(|| AppError::not_found("This process has exited."))?;
        writer
            .write_all(data.as_bytes())
            .and_then(|_| writer.flush())
            .map_err(|e| AppError::io(format!("Cannot write to terminal: {e}")))
    }

    pub(super) fn resize(&self, cols: u16, rows: u16) -> AppResult<()> {
        #[cfg(windows)]
        if let Some(remote) = self.remote.lock().unwrap().as_ref() {
            return remote.resize(cols, rows).map_err(AppError::io);
        }
        let master = self.master.lock().unwrap();
        if let Some(master) = master.as_ref() {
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

    pub(super) fn stop(&self, sink: &EventSink) -> AppResult<()> {
        if self.info.lock().unwrap().status != SessionStatus::Running {
            return Ok(());
        }
        self.stop_requested.store(true, Ordering::SeqCst);
        if self.stopping.swap(true, Ordering::SeqCst) {
            return Err(AppError::new(
                ErrorCode::Busy,
                "This process is already stopping.",
            ));
        }
        let result = self.stop_tree(sink);
        self.stopping.store(false, Ordering::SeqCst);
        result
    }

    fn stop_tree(&self, sink: &EventSink) -> AppResult<()> {
        #[cfg(windows)]
        if let Some(remote) = self.remote.lock().unwrap().as_ref() {
            return remote.stop().map_err(AppError::io);
        }
        #[cfg(windows)]
        {
            if let Some(job) = &self.job {
                if job.terminate().is_ok() && wait_for_exit(self, STOP_TIMEOUT) {
                    let remaining = leftover_pids(job);
                    if remaining.is_empty() {
                        self.note(sink, "stopped: job object ended the whole process tree");
                        return Ok(());
                    }
                    for pid in &remaining {
                        taskkill(*pid);
                    }
                    self.note(
                        sink,
                        &format!(
                            "stopped: {} process(es) outlived the job; taskkill fallback ran",
                            remaining.len()
                        ),
                    );
                    return Ok(());
                }
                self.note(
                    sink,
                    "job did not end the shell in time; using taskkill fallback",
                );
            } else {
                self.note(
                    sink,
                    "stopped without a job object; using taskkill fallback",
                );
            }
        }
        #[cfg(not(windows))]
        let _ = sink;
        let mut child = self.child.lock().unwrap();
        let child = child
            .as_mut()
            .ok_or_else(|| AppError::io("Terminal process handle is unavailable."))?;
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

/// Reads the pseudo console until EOF and publishes what it reads. Holds only a
/// weak reference, so dropping the Engine (or closing a session) drops the Process
/// and with it the Job handle.
pub(super) fn spawn_reader(
    mut reader: Box<dyn Read + Send>,
    process: Weak<Process>,
    sink: EventSink,
) {
    thread::spawn(move || {
        let mut buffer = [0u8; 16 * 1024];
        let mut cursor = StartupCursor::new();
        loop {
            match reader.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(count) => {
                    let Some(process) = process.upgrade() else {
                        // The session is gone. Keep draining until EOF: closing the
                        // pseudo console blocks until its output has been read.
                        continue;
                    };
                    let (bytes, reply) = cursor.filter(&buffer[..count]);
                    if reply {
                        if let Some(writer) = process.writer.lock().unwrap().as_mut() {
                            let _ = writer.write_all(b"\x1b[1;1R").and_then(|_| writer.flush());
                        }
                    }
                    if bytes.is_empty() {
                        continue;
                    }
                    process.publish(&sink, &bytes);
                }
            }
        }
    });
}

/// Polls the child until it exits, then marks the session exited and reports it.
pub(super) fn spawn_waiter(waiting: Weak<Process>, engine: Weak<Engine>, sink: EventSink) {
    thread::spawn(move || loop {
        let Some(process) = waiting.upgrade() else {
            break;
        };
        let result = process.child.lock().unwrap().as_mut().unwrap().try_wait();
        match result {
            Ok(Some(status)) => {
                if let Some(log) = &process.log {
                    log.finish(Some(status.exit_code()));
                }
                let mut info = process.info.lock().unwrap();
                info.status = SessionStatus::Exited;
                info.exit_code = Some(status.exit_code());
                sink(EngineEvent::Changed(info.clone()));
                let exited = info.clone();
                drop(info);
                process.writer.lock().unwrap().take();
                process.master.lock().unwrap().take();
                let stop_requested = process.stop_requested.load(Ordering::SeqCst);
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
    });
}

#[cfg(windows)]
const STOP_TIMEOUT: Duration = Duration::from_secs(5);

/// Creates the session's Job Object and puts the freshly spawned shell in it.
/// A failure is not fatal: the session runs with best-effort cleanup instead.
#[cfg(windows)]
fn contain(child: &(dyn Child + Send + Sync)) -> Option<crate::job::Job> {
    let job = crate::job::Job::new().ok()?;
    let pid = child.process_id()?;
    // Prefer the handle portable-pty already owns for the child; otherwise open one
    // by PID, which is safe because `child` keeps the process (and its PID) alive.
    match child.as_raw_handle() {
        Some(handle) => job.assign_handle(handle),
        None => job.assign_pid(pid),
    }
    .ok()?;
    job.adopt_descendants(pid);
    Some(job)
}

#[cfg(windows)]
fn wait_for_exit(process: &Process, timeout: Duration) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        let exited = process
            .child
            .lock()
            .unwrap()
            .as_mut()
            .is_none_or(|child| matches!(child.try_wait(), Ok(Some(_))));
        if exited {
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
