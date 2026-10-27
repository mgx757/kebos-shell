use crate::logs::{LogStore, RunLog};
use crate::models::{OutputChunk, OutputEvent, OutputSnapshot, SessionInfo, Shell};
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use std::{
    collections::{HashMap, VecDeque},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Pseudo consoles being closed off-thread (see `Process::drop`), so `shutdown` can
/// wait for them: a process that exits first would leave their console hosts behind.
static PTY_CLOSES: (Mutex<usize>, std::sync::Condvar) = (Mutex::new(0), std::sync::Condvar::new());

const OUTPUT_LIMIT: usize = 512 * 1024;
const SESSION_LIMIT: usize = 32;

// portable-pty creates ConPTY with INHERIT_CURSOR. Answer its first cursor
// query in the host, even when no xterm is mounted (background project runs).
// Consume the query so replaying history cannot send a duplicate reply.
struct StartupCursor {
    pending: Vec<u8>,
    waiting: bool,
}

impl StartupCursor {
    fn new() -> Self {
        Self {
            pending: vec![],
            waiting: cfg!(windows),
        }
    }

    fn filter(&mut self, bytes: &[u8]) -> (Vec<u8>, bool) {
        if !self.waiting {
            return (bytes.to_vec(), false);
        }
        const QUERY: &[u8] = b"\x1b[6n";
        self.pending.extend_from_slice(bytes);
        if let Some(index) = self
            .pending
            .windows(QUERY.len())
            .position(|part| part == QUERY)
        {
            self.pending.drain(index..index + QUERY.len());
            self.waiting = false;
            return (std::mem::take(&mut self.pending), true);
        }
        let retained = (1..QUERY.len())
            .rev()
            .find(|&length| self.pending.ends_with(&QUERY[..length]))
            .unwrap_or(0);
        let emitted = self.pending.len() - retained;
        (self.pending.drain(..emitted).collect(), false)
    }
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub enum EngineEvent {
    Output(OutputEvent),
    Changed(SessionInfo),
}
pub type EventSink = Arc<dyn Fn(EngineEvent) + Send + Sync>;

#[derive(Default)]
struct OutputBuffer {
    chunks: VecDeque<OutputChunk>,
    bytes: usize,
    seq: u64,
    truncated: bool,
}

impl OutputBuffer {
    fn push(&mut self, data: &[u8]) -> OutputChunk {
        self.seq += 1;
        let chunk = OutputChunk {
            seq: self.seq,
            data: data.to_vec(),
        };
        self.bytes += data.len();
        self.chunks.push_back(chunk.clone());
        while self.bytes > OUTPUT_LIMIT {
            if let Some(old) = self.chunks.pop_front() {
                self.bytes -= old.data.len();
                self.truncated = true;
            } else {
                break;
            }
        }
        chunk
    }
}

pub struct TreeUsage {
    pub pids: Vec<u32>,
    pub cpu_time: std::time::Duration,
}

struct Process {
    id: String,
    info: Mutex<SessionInfo>,
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    writer: Mutex<Option<Box<dyn Write + Send>>>,
    child: Mutex<Option<Box<dyn Child + Send + Sync>>>,
    #[cfg(windows)]
    remote: Mutex<Option<crate::admin::RemoteControl>>,
    output: Mutex<OutputBuffer>,
    stopping: AtomicBool,
    /// Set by any explicit stop (Stop, Restart, removal, app shutdown) and never
    /// cleared, so an exit can be told apart from a failure without looking at the
    /// exit code a terminated process happens to report.
    stop_requested: AtomicBool,
    log: Option<RunLog>,
    /// Declared last so it is dropped last: closing it kills whatever is left.
    #[cfg(windows)]
    job: Option<crate::job::Job>,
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
    /// Stores output and forwards it to the UI.
    fn publish(&self, sink: &EventSink, bytes: &[u8]) {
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
    fn note(&self, sink: &EventSink, text: &str) {
        self.publish(
            sink,
            format!("\r\n\x1b[2m[OLUZA: {text}]\x1b[0m\r\n").as_bytes(),
        );
    }
}

pub struct Engine {
    processes: Mutex<HashMap<String, Arc<Process>>>,
    counter: AtomicUsize,
    pending: AtomicUsize,
    pub shutting_down: AtomicBool,
    sink: EventSink,
    /// Where project runs are saved. Interactive sessions are never saved.
    logs: Option<Arc<LogStore>>,
    exit_hook: Mutex<Option<ExitHook>>,
}

/// A session's process ended on its own or because it was stopped.
pub struct ExitEvent {
    pub session: SessionInfo,
    /// The engine was asked to stop it (Stop, Restart, removal, app shutdown).
    pub stop_requested: bool,
}

pub type ExitHook = Arc<dyn Fn(ExitEvent) + Send + Sync>;

impl Engine {
    /// Called from the process-watching thread, so the hook must not block.
    pub fn set_exit_hook(&self, hook: ExitHook) {
        *self.exit_hook.lock().unwrap() = Some(hook);
    }

    fn report_exit(&self, event: ExitEvent) {
        let hook = self.exit_hook.lock().unwrap().clone();
        if let Some(hook) = hook {
            hook(event);
        }
    }

    /// Updates a session's restart fields and tells the UI. `count` is left alone when `None`.
    pub fn set_restart(&self, id: &str, count: Option<u32>, state: &str, at: Option<u64>) {
        let Ok(process) = self.process(id) else {
            return;
        };
        let mut info = process.info.lock().unwrap();
        if let Some(count) = count {
            info.restart_count = count;
        }
        info.restart_state = state.into();
        info.restart_at = at;
        (self.sink)(EngineEvent::Changed(info.clone()));
    }

    /// Ends any "waiting" restart shown on a project's sessions (the restart was cancelled).
    pub fn clear_waiting_restart(&self, project_id: &str) {
        let waiting: Vec<_> = self
            .list()
            .into_iter()
            .filter(|s| s.project_id.as_deref() == Some(project_id) && s.restart_state == "waiting")
            .map(|s| s.id)
            .collect();
        for id in waiting {
            self.set_restart(&id, None, "idle", None);
        }
    }

    /// Writes a dim status line into a session's output (and its saved log).
    pub fn note_session(&self, id: &str, text: &str) {
        if let Ok(process) = self.process(id) {
            process.note(&self.sink, text);
        }
    }
}

impl Engine {
    pub fn new(sink: EventSink) -> Arc<Self> {
        Self::build(sink, None)
    }

    pub fn with_logs(sink: EventSink, logs: Arc<LogStore>) -> Arc<Self> {
        Self::build(sink, Some(logs))
    }

    fn build(sink: EventSink, logs: Option<Arc<LogStore>>) -> Arc<Self> {
        Arc::new(Self {
            processes: Mutex::new(HashMap::new()),
            counter: AtomicUsize::new(0),
            pending: AtomicUsize::new(0),
            shutting_down: AtomicBool::new(false),
            sink,
            logs,
            exit_hook: Mutex::new(None),
        })
    }

    pub fn list(&self) -> Vec<SessionInfo> {
        let mut sessions: Vec<_> = self
            .processes
            .lock()
            .unwrap()
            .values()
            .map(|p| p.info.lock().unwrap().clone())
            .collect();
        sessions.sort_by(|a, b| a.started_at.cmp(&b.started_at).then(a.name.cmp(&b.name)));
        sessions
    }

    /// PIDs and cumulative CPU time of everything in a session's Job Object, or
    /// `None` when the session is not contained (or its job can't be queried).
    pub fn tree_usage(&self, id: &str) -> Option<TreeUsage> {
        #[cfg(windows)]
        {
            let process = self.processes.lock().unwrap().get(id).cloned()?;
            let job = process.job.as_ref()?;
            Some(TreeUsage {
                pids: job.process_ids().ok()?,
                cpu_time: job.cpu_time().ok()?,
            })
        }
        #[cfg(not(windows))]
        {
            let _ = id;
            None
        }
    }

    pub fn spawn(
        self: &Arc<Self>,
        shell: Shell,
        directory: &str,
        command: Option<&str>,
        project_id: Option<String>,
        name: Option<String>,
    ) -> Result<SessionInfo, String> {
        if self.shutting_down.load(Ordering::Relaxed) {
            return Err("Application is shutting down.".into());
        }
        let path = Path::new(directory);
        if !path.is_absolute() || !path.is_dir() {
            return Err("Working directory does not exist or is not an absolute path.".into());
        }
        let mut processes = self.processes.lock().unwrap();
        if processes
            .values()
            .filter(|p| p.info.lock().unwrap().status == "running")
            .count()
            + self.pending.load(Ordering::SeqCst)
            >= SESSION_LIMIT
        {
            return Err(
                "The limit of 32 running processes has been reached. Close a session first.".into(),
            );
        }
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: 30,
                cols: 120,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| format!("Cannot create Windows ConPTY: {e}"))?;
        let mut cmd = shell_command(shell, command);
        cmd.cwd(path);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("OLUZA_SHELL", "1");
        let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let writer = pair.master.take_writer().map_err(|e| e.to_string())?;
        let child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| format!("Cannot start {}: {e}", shell.label()))?;
        drop(pair.slave);
        #[cfg(windows)]
        let job = contain(child.as_ref());
        #[cfg(windows)]
        let contained = job.is_some();
        #[cfg(not(windows))]
        let contained = false;
        let sequence = self.counter.fetch_add(1, Ordering::Relaxed) + 1;
        let info = SessionInfo {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.unwrap_or_else(|| format!("{} {sequence:02}", shell.label())),
            shell,
            directory: directory.into(),
            permission: if crate::security::is_elevated() {
                "inherited-administrator"
            } else {
                "user"
            }
            .into(),
            status: "running".into(),
            pid: child.process_id(),
            project_id,
            started_at: now(),
            exit_code: None,
            containment: if contained { "job" } else { "best-effort" }.into(),
            restart_count: 0,
            restart_state: "idle".into(),
            restart_at: None,
        };
        // Only project runs are saved to disk; interactive sessions have no project.
        let (log, log_error) = match (&self.logs, &info.project_id, command) {
            (Some(logs), Some(project_id), Some(command)) => {
                match logs.start_run(project_id, &info.id, info.started_at, command, shell) {
                    Ok(log) => (Some(log), None),
                    Err(error) => (None, Some(error)),
                }
            }
            _ => (None, None),
        };
        let process = Arc::new(Process {
            id: info.id.clone(),
            info: Mutex::new(info.clone()),
            master: Mutex::new(Some(pair.master)),
            writer: Mutex::new(Some(writer)),
            child: Mutex::new(Some(child)),
            #[cfg(windows)]
            remote: Mutex::new(None),
            output: Mutex::new(OutputBuffer::default()),
            stopping: AtomicBool::new(false),
            stop_requested: AtomicBool::new(false),
            log,
            #[cfg(windows)]
            job,
        });
        processes.insert(info.id.clone(), process.clone());
        drop(processes);
        if let Some(error) = log_error {
            process.note(&self.sink, &format!("this run is not being saved: {error}"));
        }
        (self.sink)(EngineEvent::Changed(info.clone()));
        // The helper threads hold only weak references, so dropping the Engine (or
        // closing a session) drops the Process and with it the Job handle.
        let output_process = Arc::downgrade(&process);
        let waiting = Arc::downgrade(&process);
        let engine = Arc::downgrade(self);
        drop(process);
        let sink = self.sink.clone();
        thread::spawn(move || {
            let mut buffer = [0u8; 16 * 1024];
            let mut cursor = StartupCursor::new();
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(count) => {
                        let Some(process) = output_process.upgrade() else {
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
        let sink = self.sink.clone();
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
                    info.status = "exited".into();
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
        Ok(info)
    }

    #[cfg(windows)]
    pub fn spawn_elevated(
        self: &Arc<Self>,
        shell: Shell,
        directory: &str,
    ) -> Result<SessionInfo, String> {
        use crate::admin::RemoteEvent;
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err("Application is shutting down.".into());
        }
        if !Path::new(directory).is_absolute() || !Path::new(directory).is_dir() {
            return Err("Working directory must be an existing absolute path.".into());
        }
        {
            let processes = self.processes.lock().unwrap();
            let running = processes
                .values()
                .filter(|p| p.info.lock().unwrap().status == "running")
                .count();
            if running + self.pending.load(Ordering::SeqCst) >= SESSION_LIMIT {
                return Err("The limit of 32 running processes has been reached.".into());
            }
            self.pending.fetch_add(1, Ordering::SeqCst);
        }
        let result = (|| {
            let sequence = self.counter.fetch_add(1, Ordering::Relaxed) + 1;
            let info = SessionInfo {
                id: uuid::Uuid::new_v4().to_string(),
                name: format!("{} {sequence:02} · Admin", shell.label()),
                shell,
                directory: directory.into(),
                permission: "administrator".into(),
                status: "starting".into(),
                pid: None,
                project_id: None,
                started_at: now(),
                exit_code: None,
                containment: "best-effort".into(),
                restart_count: 0,
                restart_state: "idle".into(),
                restart_at: None,
            };
            let process = Arc::new(Process {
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
            });
            let target = process.clone();
            let sink = self.sink.clone();
            let (verified, remote) = crate::admin::start(
                shell,
                directory.into(),
                Arc::new(move |event| match event {
                    RemoteEvent::Output(bytes) => target.publish(&sink, &bytes),
                    RemoteEvent::Error(message) => {
                        let bytes = format!("\r\n\x1b[31m[Elevated host: {message}]\x1b[0m\r\n");
                        target.publish(&sink, bytes.as_bytes());
                    }
                    RemoteEvent::Exited(code) => {
                        let mut info = target.info.lock().unwrap();
                        info.status = "exited".into();
                        if code.is_some() {
                            info.exit_code = code;
                        }
                        sink(EngineEvent::Changed(info.clone()));
                    }
                }),
            )?;
            *process.remote.lock().unwrap() = Some(remote);
            let info = {
                let mut info = process.info.lock().unwrap();
                info.pid = verified.pid;
                // The elevated broker's own Engine owns the job for this session.
                info.containment = verified.containment.clone();
                if info.status == "starting" {
                    info.status = "running".into();
                }
                info.clone()
            };
            if self.shutting_down.load(Ordering::SeqCst) {
                if let Some(remote) = process.remote.lock().unwrap().as_ref() {
                    let _ = remote.stop();
                }
                return Err("Application was closed while awaiting Windows UAC.".into());
            }
            self.processes
                .lock()
                .unwrap()
                .insert(info.id.clone(), process);
            (self.sink)(EngineEvent::Changed(info.clone()));
            Ok(info)
        })();
        self.pending.fetch_sub(1, Ordering::SeqCst);
        result
    }

    fn process(&self, id: &str) -> Result<Arc<Process>, String> {
        self.processes
            .lock()
            .unwrap()
            .get(id)
            .cloned()
            .ok_or_else(|| "Session no longer exists.".into())
    }

    pub fn write(&self, id: &str, data: &str) -> Result<(), String> {
        if data.len() > 1024 * 1024 {
            return Err("Input exceeds 1 MiB. Paste a smaller selection.".into());
        }
        let process = self.process(id)?;
        #[cfg(windows)]
        if let Some(remote) = process.remote.lock().unwrap().as_ref() {
            return remote.write(data);
        }
        let mut writer = process.writer.lock().unwrap();
        let writer = writer.as_mut().ok_or("This process has exited.")?;
        writer
            .write_all(data.as_bytes())
            .and_then(|_| writer.flush())
            .map_err(|e| format!("Cannot write to terminal: {e}"))
    }

    pub fn resize(&self, id: &str, cols: u16, rows: u16) -> Result<(), String> {
        if !(2..=1000).contains(&cols) || !(1..=500).contains(&rows) {
            return Err("Invalid terminal dimensions.".into());
        }
        let process = self.process(id)?;
        #[cfg(windows)]
        if let Some(remote) = process.remote.lock().unwrap().as_ref() {
            return remote.resize(cols, rows);
        }
        let master = process.master.lock().unwrap();
        if let Some(master) = master.as_ref() {
            master
                .resize(PtySize {
                    rows,
                    cols,
                    pixel_width: 0,
                    pixel_height: 0,
                })
                .map_err(|e| format!("Cannot resize terminal: {e}"))?;
        }
        Ok(())
    }

    pub fn output(&self, id: &str) -> Result<OutputSnapshot, String> {
        let process = self.process(id)?;
        let output = process.output.lock().unwrap();
        Ok(OutputSnapshot {
            chunks: output.chunks.iter().cloned().collect(),
            truncated: output.truncated,
        })
    }

    pub fn stop(&self, id: &str) -> Result<(), String> {
        let process = self.process(id)?;
        if process.info.lock().unwrap().status != "running" {
            return Ok(());
        }
        process.stop_requested.store(true, Ordering::SeqCst);
        if process.stopping.swap(true, Ordering::SeqCst) {
            return Err("This process is already stopping.".into());
        }
        let result = (|| {
            #[cfg(windows)]
            if let Some(remote) = process.remote.lock().unwrap().as_ref() {
                return remote.stop();
            }
            #[cfg(windows)]
            {
                if let Some(job) = &process.job {
                    if job.terminate().is_ok() && wait_for_exit(&process, STOP_TIMEOUT) {
                        let remaining = leftover_pids(job);
                        if remaining.is_empty() {
                            process.note(
                                &self.sink,
                                "stopped: job object ended the whole process tree",
                            );
                            return Ok(());
                        }
                        for pid in &remaining {
                            taskkill(*pid);
                        }
                        process.note(
                            &self.sink,
                            &format!(
                                "stopped: {} process(es) outlived the job; taskkill fallback ran",
                                remaining.len()
                            ),
                        );
                        return Ok(());
                    }
                    process.note(
                        &self.sink,
                        "job did not end the shell in time; using taskkill fallback",
                    );
                } else {
                    process.note(
                        &self.sink,
                        "stopped without a job object; using taskkill fallback",
                    );
                }
            }
            let mut child = process.child.lock().unwrap();
            let child = child
                .as_mut()
                .ok_or("Terminal process handle is unavailable.")?;
            if child.try_wait().map_err(|e| e.to_string())?.is_some() {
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
                .map_err(|e| format!("Cannot stop process: {e}"))
        })();
        process.stopping.store(false, Ordering::SeqCst);
        result
    }

    pub fn close(&self, id: &str) -> Result<(), String> {
        self.stop(id)?;
        let removed = self.processes.lock().unwrap().remove(id);
        // An exited shell can leave detached children in its job; closing ends them too.
        #[cfg(windows)]
        if let Some(job) = removed.as_ref().and_then(|p| p.job.as_ref()) {
            let _ = job.terminate();
        }
        Ok(())
    }

    pub fn shutdown(&self) {
        self.shutting_down.store(true, Ordering::SeqCst);
        let ids: Vec<_> = self.processes.lock().unwrap().keys().cloned().collect();
        for id in ids {
            let _ = self.close(&id);
        }
        let (count, closed) = &PTY_CLOSES;
        let _ =
            closed.wait_timeout_while(count.lock().unwrap(), Duration::from_secs(3), |n| *n > 0);
    }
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
fn taskkill(pid: u32) -> bool {
    use std::os::windows::process::CommandExt;
    matches!(
        std::process::Command::new(system_executable("taskkill.exe"))
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .creation_flags(0x08000000)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status(),
        Ok(s) if s.success()
    )
}

fn system_executable(executable: &str) -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("System32")
        .join(executable)
}

fn shell_command(shell: Shell, command: Option<&str>) -> CommandBuilder {
    match shell {
        Shell::Powershell => {
            let executable = system_executable(r"WindowsPowerShell\v1.0\powershell.exe");
            let mut cmd = CommandBuilder::new(executable);
            cmd.args(["-NoLogo", "-NoProfile"]);
            if let Some(command) = command {
                cmd.arg("-Command");
                cmd.arg(format!("[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new(); $OutputEncoding = [Console]::OutputEncoding; & {{ {command}\n }}; $oluzaCommandSucceeded = $?; if ($null -ne $LASTEXITCODE) {{ exit $LASTEXITCODE }}; if (-not $oluzaCommandSucceeded) {{ exit 1 }}"));
            } else {
                cmd.args(["-NoExit", "-Command", "[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new(); $OutputEncoding = [Console]::OutputEncoding"]);
            }
            cmd
        }
        Shell::Cmd => {
            let mut cmd = CommandBuilder::new(system_executable("cmd.exe"));
            cmd.arg("/d");
            if let Some(command) = command {
                cmd.args(["/s", "/c", command]);
            }
            cmd
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn test_shell(shell: Shell) {
        let (tx, rx) = mpsc::channel();
        let engine = Engine::new(Arc::new(move |event| {
            let _ = tx.send(event);
        }));
        let root = std::env::temp_dir().to_string_lossy().into_owned();
        let session = engine.spawn(shell, &root, None, None, None).unwrap();
        engine.resize(&session.id, 100, 25).unwrap();
        engine.write(&session.id, "echo OLUZA_PTY_OK\r").unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        let mut output = String::new();
        while std::time::Instant::now() < deadline {
            if let Ok(EngineEvent::Output(event)) = rx.recv_timeout(Duration::from_millis(200)) {
                output.push_str(&String::from_utf8_lossy(&event.chunk.data));
                if output.matches("OLUZA_PTY_OK").count() >= 2 {
                    break;
                }
            }
        }
        assert!(
            output.matches("OLUZA_PTY_OK").count() >= 2,
            "No interactive command result: {output}"
        );
        assert!(!engine.output(&session.id).unwrap().chunks.is_empty());
        engine.write(&session.id, "exit\r").unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        while std::time::Instant::now() < deadline && engine.list()[0].status == "running" {
            thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(engine.list()[0].status, "exited");
        engine.close(&session.id).unwrap();
        assert!(engine.list().is_empty());
    }

    #[test]
    fn powershell_interactive_conpty_lifecycle() {
        test_shell(Shell::Powershell);
    }
    #[test]
    fn cmd_interactive_conpty_lifecycle() {
        test_shell(Shell::Cmd);
    }

    #[test]
    fn project_output_exit_code_and_stop() {
        let engine = Engine::new(Arc::new(|_| {}));
        let root = std::env::temp_dir().to_string_lossy().into_owned();
        let session = engine
            .spawn(
                Shell::Powershell,
                &root,
                Some("Write-Output '项目 OLUZA_PROJECT_OK'; exit 7"),
                Some("project-test".into()),
                Some("Test".into()),
            )
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        while std::time::Instant::now() < deadline && engine.list()[0].status == "running" {
            thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(engine.list()[0].exit_code, Some(7));
        let output: Vec<u8> = engine
            .output(&session.id)
            .unwrap()
            .chunks
            .iter()
            .flat_map(|c| c.data.clone())
            .collect();
        assert!(String::from_utf8_lossy(&output).contains("项目 OLUZA_PROJECT_OK"));
        engine.close(&session.id).unwrap();
        let running = engine
            .spawn(
                Shell::Powershell,
                &root,
                Some("Start-Sleep -Seconds 120"),
                Some("project-test".into()),
                None,
            )
            .unwrap();
        engine.stop(&running.id).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline && engine.list()[0].status == "running" {
            thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(engine.list()[0].status, "exited");
        engine.shutdown();
    }

    const GRANDCHILD_COMMAND: &str = "$p = Start-Process -WindowStyle Hidden -PassThru powershell -ArgumentList '-NoProfile','-Command','Start-Sleep 300'; Write-Output \"GRANDCHILD_PID=$($p.Id)\"; Start-Sleep 300";

    fn output_text(engine: &Engine, id: &str) -> String {
        let bytes: Vec<u8> = engine
            .output(id)
            .unwrap()
            .chunks
            .iter()
            .flat_map(|c| c.data.clone())
            .collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    fn grandchild_pid(engine: &Engine, id: &str) -> u32 {
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while std::time::Instant::now() < deadline {
            let text = output_text(engine, id);
            if let Some(rest) = text.split("GRANDCHILD_PID=").nth(1) {
                let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
                if let Ok(pid) = digits.parse() {
                    return pid;
                }
            }
            thread::sleep(Duration::from_millis(100));
        }
        panic!(
            "grandchild PID was never printed: {}",
            output_text(engine, id)
        );
    }

    fn wait_dead(pid: u32, seconds: u64) -> bool {
        let deadline = std::time::Instant::now() + Duration::from_secs(seconds);
        while crate::job::process_alive(pid) && std::time::Instant::now() < deadline {
            thread::sleep(Duration::from_millis(50));
        }
        !crate::job::process_alive(pid)
    }

    fn project_engine(command: &str) -> (Arc<Engine>, SessionInfo) {
        let engine = Engine::new(Arc::new(|_| {}));
        let root = std::env::temp_dir().to_string_lossy().into_owned();
        let session = engine
            .spawn(
                Shell::Powershell,
                &root,
                Some(command),
                Some("job-test".into()),
                None,
            )
            .unwrap();
        (engine, session)
    }

    #[test]
    fn project_runs_are_saved_and_interactive_sessions_never_are() {
        let root = std::env::temp_dir().join(format!("oluza-engine-logs-{}", uuid::Uuid::new_v4()));
        let logs = Arc::new(LogStore::new(root.clone()));
        let engine = Engine::with_logs(Arc::new(|_| {}), logs.clone());
        let directory = std::env::temp_dir().to_string_lossy().into_owned();
        let interactive = engine
            .spawn(Shell::Powershell, &directory, None, None, None)
            .unwrap();
        engine
            .write(&interactive.id, "echo INTERACTIVE_SECRET\r")
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        while !output_text(&engine, &interactive.id).contains("INTERACTIVE_SECRET")
            && std::time::Instant::now() < deadline
        {
            thread::sleep(Duration::from_millis(100));
        }
        engine.close(&interactive.id).unwrap();
        assert!(!root.exists(), "an interactive session created log files");

        let project = uuid::Uuid::new_v4().to_string();
        let session = engine
            .spawn(
                Shell::Powershell,
                &directory,
                Some("Write-Output 'LOGGED_OK'; exit 5"),
                Some(project.clone()),
                None,
            )
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        let run = loop {
            if let Some(run) = logs
                .list(&project)
                .unwrap()
                .into_iter()
                .find(|r| r.meta.ended_at.is_some())
            {
                break run;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "run never finished: {}",
                output_text(&engine, &session.id)
            );
            thread::sleep(Duration::from_millis(100));
        };
        assert_eq!(run.meta.exit_code, Some(5));
        assert!(run.log_id.ends_with(&session.id));
        let saved = logs.read(&project, &run.log_id).unwrap();
        assert!(saved.text.contains("LOGGED_OK"), "{}", saved.text);
        assert!(!saved.text.contains("INTERACTIVE_SECRET"));
        engine.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn closing_a_running_project_still_records_an_exit_code_in_its_log() {
        let root = std::env::temp_dir().join(format!("oluza-close-logs-{}", uuid::Uuid::new_v4()));
        let logs = Arc::new(LogStore::new(root.clone()));
        let engine = Engine::with_logs(Arc::new(|_| {}), logs.clone());
        let directory = std::env::temp_dir().to_string_lossy().into_owned();
        let project = uuid::Uuid::new_v4().to_string();
        let session = engine
            .spawn(
                Shell::Powershell,
                &directory,
                Some("Start-Sleep 60"),
                Some(project.clone()),
                None,
            )
            .unwrap();
        // Close right away, as Restart does, without waiting for the watcher thread.
        engine.close(&session.id).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let run = loop {
            if let Some(run) = logs
                .list(&project)
                .unwrap()
                .into_iter()
                .find(|r| r.meta.ended_at.is_some())
            {
                break run;
            }
            assert!(std::time::Instant::now() < deadline, "run never ended");
            thread::sleep(Duration::from_millis(50));
        };
        assert!(run.meta.exit_code.is_some(), "no exit code: {:?}", run.meta);
        assert!(!run.meta.interrupted);
        engine.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn normal_sessions_are_contained_in_a_job() {
        let (engine, session) = project_engine("Start-Sleep 60");
        assert_eq!(session.containment, "job");
        engine.shutdown();
    }

    #[test]
    fn stop_ends_a_detached_grandchild() {
        let (engine, session) = project_engine(GRANDCHILD_COMMAND);
        let grandchild = grandchild_pid(&engine, &session.id);
        assert!(crate::job::process_alive(grandchild));
        engine.stop(&session.id).unwrap();
        assert!(
            wait_dead(grandchild, 5),
            "grandchild {grandchild} survived Stop"
        );
        assert!(output_text(&engine, &session.id).contains("[OLUZA: stopped"));
        engine.shutdown();
    }

    #[test]
    fn dropping_the_engine_without_shutdown_ends_the_grandchild() {
        let (engine, session) = project_engine(GRANDCHILD_COMMAND);
        let grandchild = grandchild_pid(&engine, &session.id);
        drop(engine);
        assert!(
            wait_dead(grandchild, 8),
            "grandchild {grandchild} survived Engine drop"
        );
    }

    /// Entry point of the crash simulation: runs inside a child copy of the test
    /// binary that the next test kills with TerminateProcess.
    #[test]
    fn crash_helper_entry() {
        let Some(file) = std::env::var_os("OLUZA_CRASH_HELPER_FILE") else {
            return;
        };
        let (engine, session) = project_engine(GRANDCHILD_COMMAND);
        let grandchild = grandchild_pid(&engine, &session.id);
        std::fs::write(&file, format!("{} {grandchild}", session.pid.unwrap())).unwrap();
        thread::sleep(Duration::from_secs(120));
    }

    #[test]
    fn killing_the_app_process_ends_shell_and_grandchild() {
        let file = std::env::temp_dir().join(format!("oluza-crash-{}.txt", uuid::Uuid::new_v4()));
        let mut helper = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "engine::tests::crash_helper_entry",
                "--exact",
                "--nocapture",
            ])
            .env("OLUZA_CRASH_HELPER_FILE", &file)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(40);
        while !file.exists() && std::time::Instant::now() < deadline {
            thread::sleep(Duration::from_millis(100));
        }
        thread::sleep(Duration::from_millis(300));
        let text = std::fs::read_to_string(&file).expect("helper never reported PIDs");
        let pids: Vec<u32> = text.split(' ').map(|p| p.parse().unwrap()).collect();
        assert!(pids.iter().all(|&p| crate::job::process_alive(p)));
        let hosts = console_hosts_of(helper.id());
        helper.kill().unwrap(); // TerminateProcess: no Drop, no shutdown(), no cleanup code
        helper.wait().unwrap();
        for pid in pids {
            assert!(
                wait_dead(pid, 8),
                "process {pid} survived the app being killed"
            );
        }
        // The ConPTY host (conhost/OpenConsole) is not part of the shell's job. Report
        // whether any outlived the kill, then remove them so the test leaves nothing behind.
        thread::sleep(Duration::from_secs(1));
        let left: Vec<_> = hosts
            .iter()
            .filter(|&&p| crate::job::process_alive(p))
            .collect();
        println!("console hosts that outlived the killed app: {left:?} of {hosts:?}");
        for pid in left {
            taskkill(*pid);
        }
        let _ = std::fs::remove_file(file);
    }

    /// PIDs of conhost/OpenConsole processes started by `parent`.
    fn console_hosts_of(parent: u32) -> Vec<u32> {
        let script = format!(
            "Get-CimInstance Win32_Process -Filter 'ParentProcessId={parent}' | Where-Object {{ $_.Name -in 'OpenConsole.exe','conhost.exe' }} | ForEach-Object {{ $_.ProcessId }}"
        );
        let output = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-Command", &script])
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout)
            .split_whitespace()
            .filter_map(|p| p.parse().ok())
            .collect()
    }

    #[test]
    fn an_already_exited_grandchild_does_not_fail_stop() {
        let (engine, session) = project_engine(
            "$p = Start-Process -WindowStyle Hidden -PassThru powershell -ArgumentList '-NoProfile','-Command','exit 0'; $p.WaitForExit(); Write-Output \"GRANDCHILD_PID=$($p.Id)\"; Start-Sleep 300",
        );
        let grandchild = grandchild_pid(&engine, &session.id);
        assert!(wait_dead(grandchild, 5));
        engine.stop(&session.id).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while engine.list()[0].status == "running" && std::time::Instant::now() < deadline {
            thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(engine.list()[0].status, "exited");
        engine.shutdown();
    }

    #[test]
    fn startup_race_adoption_is_fast() {
        // Measures the window between spawn_command returning and containment finishing.
        let engine = Engine::new(Arc::new(|_| {}));
        let root = std::env::temp_dir().to_string_lossy().into_owned();
        let mut worst = Duration::ZERO;
        for _ in 0..5 {
            let started = std::time::Instant::now();
            let session = engine
                .spawn(
                    Shell::Cmd,
                    &root,
                    Some("ping -n 30 127.0.0.1 >nul"),
                    None,
                    None,
                )
                .unwrap();
            worst = worst.max(started.elapsed());
            engine.close(&session.id).unwrap();
        }
        println!("spawn + containment worst case over 5 runs: {worst:?}");
    }
}
