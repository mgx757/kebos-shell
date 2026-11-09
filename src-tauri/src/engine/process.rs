use super::{
    attention::{AttentionKind, AttentionParser},
    command::CommandTracker,
    cwd::CwdParser,
    output::{OutputBuffer, OutputStream},
    shells::{linux_sweep, shell_command, Launch},
    AttentionEvent, CommandEvent, DisconnectEvent, Engine, EngineEvent, EventSink, ExitEvent,
    LaunchOptions,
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
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Weak,
    },
    thread,
    time::{Duration, Instant},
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
    /// A WSL session's Linux processes have been ended.
    swept: AtomicBool,
    cwd: Mutex<CwdState>,
    command: Mutex<CommandTracker>,
    attention: Mutex<AttentionState>,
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

/// `SessionInfo::cwd` changes at most this often, however busy the prompt.
const CWD_INTERVAL: Duration = Duration::from_millis(500);

#[derive(Default)]
struct CwdState {
    parser: CwdParser,
    /// When `SessionInfo::cwd` last changed.
    applied: Option<std::time::Instant>,
    /// Waiting for the interval to pass. The newest report wins.
    waiting: Option<String>,
}

#[derive(Default)]
struct AttentionState {
    parser: AttentionParser,
    /// The tab shows a "!" until the user focuses it and types.
    raised: bool,
}

/// Where a session's shell runs.
enum Backend {
    /// On a pseudo console owned by this process.
    Local(Local),
    /// In the elevated host or the pinned-session host. The control is attached
    /// once the host has confirmed the shell.
    #[cfg(windows)]
    Remote(Mutex<Option<Box<dyn super::RemoteSession>>>),
}

struct Local {
    /// Both are taken when the shell exits, which closes the pseudo console.
    console: Mutex<Option<Box<dyn PtyConsole>>>,
    writer: Mutex<Option<Box<dyn Write + Send>>>,
    child: Mutex<Box<dyn PtyChild>>,
}

/// Opens a pseudo console on the active backend and starts the shell in
/// `directory`, contained in a job.
pub(super) fn open(
    shell: &Shell,
    command: Option<&str>,
    options: &LaunchOptions,
    launch: &Launch,
) -> AppResult<Spawned> {
    let directory = launch.directory;
    pty::active().spawn(
        &shell_command(shell, command, options, launch)?,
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
            }),
            output: Mutex::new(OutputBuffer::default()),
            stream: Arc::default(),
            stopping: AtomicBool::new(false),
            stop_requested: AtomicBool::new(false),
            swept: AtomicBool::new(false),
            cwd: Mutex::default(),
            command: Mutex::default(),
            attention: Mutex::default(),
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
            swept: AtomicBool::new(false),
            cwd: Mutex::default(),
            command: Mutex::default(),
            attention: Mutex::default(),
            log: None,
            outside_job: None,
            start: StartPath::Uncontained,
            wake: None,
            job: None,
        }
    }

    #[cfg(windows)]
    pub(super) fn attach_remote(&self, control: Box<dyn super::RemoteSession>) {
        if let Backend::Remote(remote) = &self.backend {
            *remote.lock() = Some(control);
        }
    }

    /// Safe to restart without losing work: the shell's marks say it waits at
    /// its prompt, and its job holds the shell alone, so no child runs.
    pub(super) fn idle(&self) -> bool {
        if !matches!(self.backend, Backend::Local(_)) || !self.command.lock().idle_at_prompt() {
            return false;
        }
        #[cfg(windows)]
        {
            self.job
                .as_ref()
                .and_then(|job| job.process_ids().ok())
                .is_some_and(|pids| pids.len() <= 1)
        }
        #[cfg(not(windows))]
        false
    }

    /// A remote shell ended (`None`: its host is gone and the code unknown).
    #[cfg(windows)]
    pub(super) fn remote_exited(&self, sink: &EventSink, code: Option<u32>) {
        let mut info = self.info.lock();
        info.status = SessionStatus::Exited;
        if code.is_some() {
            info.exit_code = code;
        }
        sink(EngineEvent::Changed(info.clone()));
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

    /// Applies a reported folder now, or from a short-lived thread once the
    /// interval has passed, so the last report is never left waiting for output.
    fn report_cwd(self: &Arc<Self>, sink: &EventSink, bytes: &[u8]) {
        let mut state = self.cwd.lock();
        let Some(path) = state.parser.feed(bytes) else {
            return;
        };
        let since = state.applied.map(|at| at.elapsed());
        if since.is_none_or(|since| since >= CWD_INTERVAL) {
            state.applied = Some(std::time::Instant::now());
            drop(state);
            self.apply_cwd(sink, path);
            return;
        }
        let scheduled = state.waiting.replace(path).is_some();
        drop(state);
        if scheduled {
            return;
        }
        let delay = CWD_INTERVAL.saturating_sub(since.unwrap_or_default());
        let (process, sink) = (Arc::downgrade(self), sink.clone());
        let _ = threads::spawn("oluza-cwd-report", move || {
            thread::sleep(delay);
            let Some(process) = process.upgrade() else {
                return;
            };
            let waiting = {
                let mut state = process.cwd.lock();
                state.applied = Some(std::time::Instant::now());
                state.waiting.take()
            };
            if let Some(path) = waiting {
                process.apply_cwd(&sink, path);
            }
        });
    }

    fn apply_cwd(&self, sink: &EventSink, path: String) {
        let mut info = self.info.lock();
        if info.cwd.as_deref() != Some(&path) {
            info.cwd = Some(path);
            sink(EngineEvent::Changed(info.clone()));
        }
    }

    fn send_command_state(&self, sink: &EventSink, state: super::CommandState) {
        sink(EngineEvent::Command(CommandEvent {
            id: self.id.clone(),
            state,
        }));
    }

    /// Input reached the shell; Enter can start a command in a shell without marks.
    /// Typing in the focused tab clears its "!".
    pub(super) fn input_sent(&self, sink: &EventSink, data: &str) {
        let (state, focused) = {
            let mut command = self.command.lock();
            (command.input(data, Instant::now()), command.focused())
        };
        if let Some(state) = state {
            self.send_command_state(sink, state);
        }
        // Focus reports (`ESC [ I`, `ESC [ O`) arrive when the tab is focused,
        // before the user has typed anything.
        let typed = !matches!(data, "\x1b[I" | "\x1b[O");
        if focused && typed && std::mem::take(&mut self.attention.lock().raised) {
            self.send_attention(sink, AttentionKind::Cleared, String::new());
        }
    }

    fn send_attention(&self, sink: &EventSink, kind: AttentionKind, text: String) {
        let name = self.info.lock().name.clone();
        sink(EngineEvent::Attention(AttentionEvent {
            id: self.id.clone(),
            kind,
            text,
            name,
        }));
    }

    /// Raises a request a program printed: a "!" for an approval, the "waiting"
    /// dot for anything else.
    fn report_attention(&self, sink: &EventSink, bytes: &[u8]) {
        let request = {
            let mut attention = self.attention.lock();
            let request = attention.parser.feed(bytes, Instant::now());
            if request
                .as_ref()
                .is_some_and(|r| r.kind == AttentionKind::Attention)
            {
                attention.raised = true;
            }
            request
        };
        let Some(request) = request else {
            return;
        };
        if request.kind == AttentionKind::Done {
            let state = self.command.lock().notified();
            if let Some(state) = state {
                self.send_command_state(sink, state);
            }
        }
        self.send_attention(sink, request.kind, request.text);
    }

    /// The session became, or stopped being, the focused tab.
    pub(super) fn focus(&self, focused: bool) {
        self.command.lock().focus(focused);
    }

    /// Ticks the command tracker from a short-lived thread until its command is
    /// idle, so an active command that falls silent loses its spinner.
    fn start_command_timer(self: &Arc<Self>, sink: &EventSink, due: Instant) {
        let (process, sink) = (Arc::downgrade(self), sink.clone());
        let started = threads::spawn("oluza-command-timer", move || {
            let mut due = due;
            loop {
                thread::sleep(due.saturating_duration_since(Instant::now()));
                let Some(process) = process.upgrade() else {
                    return;
                };
                let (state, next) = process.command.lock().tick(Instant::now());
                if let Some(state) = state {
                    process.send_command_state(&sink, state);
                }
                match next {
                    Some(next) => due = next,
                    None => return,
                }
            }
        });
        if started.is_err() {
            // No timer: the next output arms one again.
            self.command.lock().disarm();
        }
    }

    /// Stores output and forwards it to the UI.
    pub(super) fn publish(self: &Arc<Self>, sink: &EventSink, bytes: &[u8]) {
        if let Some(log) = &self.log {
            log.write(bytes);
        }
        self.report_cwd(sink, bytes);
        // Read here, before any buffering, so hidden sessions report too.
        let (states, due) = {
            let mut command = self.command.lock();
            let states = command.output(bytes, Instant::now());
            (states, command.arm())
        };
        for state in states {
            self.send_command_state(sink, state);
        }
        if let Some(due) = due {
            self.start_command_timer(sink, due);
        }
        self.report_attention(sink, bytes);
        let mut output = self.output.lock();
        let chunk = output.push(bytes);
        self.stream.push(chunk.seq, bytes);
        drop(output);
        sink(EngineEvent::Output(OutputEvent {
            id: self.id.clone(),
            chunk,
        }));
    }

    /// Output from before this process (a restored tab's saved output), stored
    /// ahead of its own. It isn't read for status, folders or attention, and goes
    /// in pieces so new output pushes it out gradually.
    pub(super) fn preload(&self, bytes: &[u8]) {
        let mut output = self.output.lock();
        for piece in bytes.chunks(64 * 1024) {
            let chunk = output.push(piece);
            self.stream.push(chunk.seq, piece);
        }
    }

    /// A dim one-line status message, like the error lines written for elevated hosts.
    pub(super) fn note(self: &Arc<Self>, sink: &EventSink, text: &str) {
        self.publish(
            sink,
            format!("\r\n\x1b[2m[OLUZA: {text}]\x1b[0m\r\n").as_bytes(),
        );
    }

    /// One of the session's helper threads panicked. End the session's processes
    /// and show it as exited; nothing restarts it, and other sessions are untouched.
    pub(super) fn fail(self: &Arc<Self>, sink: &EventSink, what: &str) {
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

    /// The last line of the session's recent output (see `ssh::last_error_line`).
    fn last_output_line(&self) -> String {
        let output = self.output.lock();
        let mut tail: Vec<u8> = Vec::new();
        for chunk in output.chunks.iter().rev() {
            tail.splice(0..0, chunk.data.iter().copied());
            if tail.len() >= 4096 {
                break;
            }
        }
        crate::ssh::last_error_line(&tail)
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

    pub(super) fn stop(self: &Arc<Self>, sink: &EventSink) -> AppResult<()> {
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
            Backend::Local(local) => {
                let stopped = self.stop_tree(local, sink);
                self.end_linux_processes();
                stopped
            }
        };
        self.stopping.store(false, Ordering::SeqCst);
        result
    }

    /// Linux processes are outside the session's job, and ending `wsl.exe` does not
    /// end them. This runs after the job so that an interactive shell has already
    /// gone with its terminal, and only background processes wait for the -KILL.
    pub(super) fn end_linux_processes(&self) {
        let Shell::Wsl(name) = self.info.lock().shell.clone() else {
            return;
        };
        if !matches!(self.backend, Backend::Local(_)) || self.swept.swap(true, Ordering::SeqCst) {
            return;
        }
        #[cfg(windows)]
        match run_in_distribution(&name, &linux_sweep(&self.id)) {
            Ok(true) => tracing::info!(session = self.id, "linux processes ended"),
            Ok(false) => tracing::warn!(session = self.id, "linux sweep did not finish"),
            Err(error) => tracing::warn!(
                session = self.id,
                os_error = error.raw_os_error(),
                "linux sweep could not start"
            ),
        }
        #[cfg(not(windows))]
        let _ = name;
    }

    fn stop_tree(self: &Arc<Self>, local: &Local, sink: &EventSink) -> AppResult<()> {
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
    loop {
        match reader.read(buffer) {
            Ok(0) | Err(_) => break,
            Ok(count) => {
                let Some(process) = process.upgrade() else {
                    // The session is gone. Keep draining until EOF: closing the
                    // pseudo console blocks until its output has been read.
                    continue;
                };
                let bytes = &buffer[..count];
                #[cfg(test)]
                if bytes
                    .windows(TEST_READER_PANIC.len())
                    .any(|part| part == TEST_READER_PANIC)
                {
                    panic!("reader panic forced by a test");
                }
                process.publish(sink, bytes);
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
                let ssh_dropped = exited.shell.is_ssh() && code == 255 && !stop_requested;
                if let Some(engine) = engine.upgrade() {
                    engine.report_exit(ExitEvent {
                        session: exited,
                        stop_requested,
                    });
                }
                if ssh_dropped {
                    // The reader may still be draining the last of the output.
                    thread::sleep(Duration::from_millis(250));
                    sink(EngineEvent::Disconnected(DisconnectEvent {
                        id: process.id.clone(),
                        message: process.last_output_line(),
                    }));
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

/// Runs `script` with `sh` in a distribution. Returns whether it finished in time.
#[cfg(windows)]
fn run_in_distribution(name: &str, script: &str) -> io::Result<bool> {
    use std::{
        os::windows::process::CommandExt,
        process::{Command, Stdio},
    };
    let mut child = Command::new(super::shells::system_executable("wsl.exe"))
        .args(["-d", name, "--exec", "sh", "-s"])
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(script.as_bytes())?;
    }
    // The script itself takes at most 3 s; a distribution may have to wake first.
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    while std::time::Instant::now() < deadline {
        if child.try_wait()?.is_some() {
            return Ok(true);
        }
        thread::sleep(Duration::from_millis(25));
    }
    let _ = child.kill();
    let _ = child.wait();
    Ok(false)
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
