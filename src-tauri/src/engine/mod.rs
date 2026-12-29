//! Terminal sessions: the process map and the public API used by the commands.
//! `process` owns a session's pseudo console, child and stop logic, `output` its
//! in-memory history, and `shells` the shell command lines.
mod attention;
#[cfg(test)]
#[cfg(windows)]
mod bench;
mod blocks;
mod command;
mod cwd;
mod integration;
mod output;
mod process;
mod shells;
#[cfg(test)]
#[cfg(windows)]
mod tests;

use crate::error::{AppError, AppResult, ErrorCode};
use crate::logs::LogStore;
#[cfg(test)]
use crate::models::OutputSnapshot;
pub use attention::AttentionKind;
pub use blocks::Block;
pub use command::CommandState;
pub use integration::Integration;
pub use output::FrameSink;

use crate::history::History;
use crate::models::{
    AttachedOutput, Containment, OutputEvent, Permission, Readiness, RestartState, SessionInfo,
    SessionStatus, Shell,
};
use crate::ports::{PortHolder, PortMemory};
use crate::shell_detect::ShellTable;
use parking_lot::Mutex;
use process::Process;
use serde::Serialize;
use std::{
    collections::HashMap,
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const SESSION_LIMIT: usize = 32;

/// The pseudo-console layer sessions run on, as written to the diagnostics log.
pub fn backend_name() -> &'static str {
    crate::platform::pty().name()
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
    /// A message for the user that isn't tied to a command they are waiting on.
    Notice(Notice),
    /// The status of a session's current or last command (`session-command-state`).
    Command(CommandEvent),
    /// An SSH session ended with exit code 255 (`session-disconnected`).
    Disconnected(DisconnectEvent),
    /// A program asked for the user, or the "!" it raised was cleared
    /// (`session-attention`).
    Attention(AttentionEvent),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AttentionEvent {
    pub id: String,
    pub kind: AttentionKind,
    /// The notification text, sanitised; empty for a bare BEL or a clear.
    pub text: String,
    /// The session's name, for the Windows notification.
    pub name: String,
}

/// `ssh.exe` exits with 255 when the connection failed or dropped.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DisconnectEvent {
    pub id: String,
    /// The last line `ssh` printed, or empty.
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CommandEvent {
    pub id: String,
    #[serde(flatten)]
    pub state: CommandState,
}

/// A notice as a code and its values; the frontend words it in the interface
/// language (`notices.*` in src/i18n).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum Notice {
    PortInUse { holders: Vec<PortHolder> },
}
pub type EventSink = Arc<dyn Fn(EngineEvent) + Send + Sync>;

/// How a session's shell is started, beyond the shell and its folder.
#[derive(Clone, Default)]
pub struct LaunchOptions {
    /// Load the user's PowerShell profile (PowerShell starts without it otherwise).
    pub load_profile: bool,
    /// Added to the inherited environment, secrets included.
    pub env: Vec<(String, String)>,
    /// Values to mask in this session's saved log.
    pub secrets: Vec<String>,
    /// The shell integration scripts, when tabs show command status. Used by
    /// interactive sessions only.
    pub integration: Option<Arc<Integration>>,
    /// Colour the default prompt of PowerShell and cmd (see `shells.rs`).
    pub coloured_prompt: bool,
    /// Its colour as `#rrggbb`; anything else falls back to bright yellow.
    pub prompt_colour: String,
    /// For an SSH session: the `ssh.exe` to run and its checked arguments.
    pub ssh: Option<SshLaunch>,
    /// Shown before the shell's first output: a restored tab's saved output.
    pub preface: Vec<u8>,
}

/// What an SSH session runs (see `ssh.rs`).
#[derive(Clone)]
pub struct SshLaunch {
    pub program: std::path::PathBuf,
    pub args: Vec<String>,
}

/// A shell that runs in another process of this app: the elevated host or the
/// pinned-session host.
#[cfg(windows)]
pub trait RemoteSession: Send + Sync {
    fn write(&self, data: &str) -> Result<(), String>;
    fn resize(&self, cols: u16, rows: u16) -> Result<(), String>;
    /// Ends the shell and returns once the host has confirmed it.
    fn stop(&self) -> Result<(), String>;
}

pub struct TreeUsage {
    pub pids: Vec<u32>,
    pub cpu_time: std::time::Duration,
}

pub struct Engine {
    processes: Mutex<HashMap<String, Arc<Process>>>,
    counter: AtomicUsize,
    pending: AtomicUsize,
    pub shutting_down: AtomicBool,
    sink: EventSink,
    /// Where project runs are saved. Interactive sessions are never saved.
    logs: Option<Arc<LogStore>>,
    exit_hooks: Mutex<Vec<ExitHook>>,
    shells: Arc<ShellTable>,
    /// What each project listened on, written by the resource monitor.
    pub ports: PortMemory,
    /// The last 10 minutes of usage per running project.
    pub history: History,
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
    pub fn add_exit_hook(&self, hook: ExitHook) {
        self.exit_hooks.lock().push(hook);
    }

    fn report_exit(&self, event: ExitEvent) {
        let hooks = self.exit_hooks.lock().clone();
        for hook in hooks {
            hook(ExitEvent {
                session: event.session.clone(),
                stop_requested: event.stop_requested,
            });
        }
    }

    /// A project's first port appeared. It stays ready until its next run.
    pub fn mark_ready(&self, id: &str) {
        let Ok(process) = self.process(id) else {
            return;
        };
        let mut info = process.info.lock();
        if info.readiness == Some(Readiness::Starting) {
            info.readiness = Some(Readiness::Ready);
            (self.sink)(EngineEvent::Changed(info.clone()));
        }
    }

    pub fn notice(&self, notice: Notice) {
        (self.sink)(EngineEvent::Notice(notice));
    }

    /// Updates a session's restart fields and tells the UI. `count` is left alone when `None`.
    pub fn set_restart(&self, id: &str, count: Option<u32>, state: RestartState, at: Option<u64>) {
        let Ok(process) = self.process(id) else {
            return;
        };
        let mut info = process.info.lock();
        if let Some(count) = count {
            info.restart_count = count;
        }
        info.restart_state = state;
        info.restart_at = at;
        (self.sink)(EngineEvent::Changed(info.clone()));
    }

    /// Ends any "waiting" restart shown on a project's sessions (the restart was cancelled).
    pub fn clear_waiting_restart(&self, project_id: &str) {
        let waiting: Vec<_> = self
            .list()
            .into_iter()
            .filter(|s| {
                s.project_id.as_deref() == Some(project_id)
                    && s.restart_state == RestartState::Waiting
            })
            .map(|s| s.id)
            .collect();
        for id in waiting {
            self.set_restart(&id, None, RestartState::Idle, None);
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
    #[cfg(any(test, not(windows)))]
    pub fn new(sink: EventSink) -> Arc<Self> {
        Self::build(sink, None, Arc::new(ShellTable::system(false)))
    }

    /// The engine of the elevated host: see `Detected::scan` for why it differs.
    #[cfg(windows)]
    pub fn elevated(sink: EventSink) -> Arc<Self> {
        Self::build(sink, None, Arc::new(ShellTable::system(true)))
    }

    /// The engine of the pinned-session host.
    #[cfg(windows)]
    pub fn hosted(sink: EventSink) -> Arc<Self> {
        Self::build(sink, None, Arc::new(ShellTable::system(false)))
    }

    pub fn with_logs(sink: EventSink, logs: Arc<LogStore>) -> Arc<Self> {
        Self::build(sink, Some(logs), Arc::new(ShellTable::system(false)))
    }

    /// The shells this engine can start.
    pub fn shells(&self) -> &Arc<ShellTable> {
        &self.shells
    }

    fn build(sink: EventSink, logs: Option<Arc<LogStore>>, shells: Arc<ShellTable>) -> Arc<Self> {
        Arc::new(Self {
            processes: Mutex::new(HashMap::new()),
            counter: AtomicUsize::new(0),
            pending: AtomicUsize::new(0),
            shutting_down: AtomicBool::new(false),
            sink,
            logs,
            exit_hooks: Mutex::new(Vec::new()),
            shells,
            ports: PortMemory::default(),
            history: History::default(),
        })
    }

    /// Counts `count` sessions as starting, so tests can reach the limit cheaply.
    #[cfg(test)]
    pub fn reserve_slots(&self, count: usize) {
        self.pending.fetch_add(count, Ordering::SeqCst);
    }

    #[cfg(test)]
    pub fn reserve_slots_release(&self, count: usize) {
        self.pending.fetch_sub(count, Ordering::SeqCst);
    }

    pub fn list(&self) -> Vec<SessionInfo> {
        let mut sessions: Vec<_> = self
            .processes
            .lock()
            .values()
            .map(|p| p.info.lock().clone())
            .collect();
        sessions.sort_by(|a, b| a.started_at.cmp(&b.started_at).then(a.name.cmp(&b.name)));
        sessions
    }

    /// One session, without copying the others.
    pub fn info(&self, id: &str) -> Option<SessionInfo> {
        let process = self.processes.lock().get(id).cloned()?;
        let info = process.info.lock().clone();
        Some(info)
    }

    /// PIDs and cumulative CPU time of everything in a session's Job Object, or
    /// `None` when the session is not contained (or its job can't be queried).
    pub fn tree_usage(&self, id: &str) -> Option<TreeUsage> {
        let process = self.processes.lock().get(id).cloned()?;
        let group = process.group.as_ref()?;
        Some(TreeUsage {
            pids: group.process_ids().ok()?,
            cpu_time: group.cpu_time().ok()?,
        })
    }

    #[cfg(test)]
    pub fn spawn(
        self: &Arc<Self>,
        shell: Shell,
        directory: &str,
        command: Option<&str>,
        project_id: Option<String>,
        name: Option<String>,
    ) -> AppResult<SessionInfo> {
        self.spawn_with(
            shell,
            directory,
            command,
            project_id,
            name,
            &LaunchOptions::default(),
        )
    }

    pub fn spawn_with(
        self: &Arc<Self>,
        shell: Shell,
        directory: &str,
        command: Option<&str>,
        project_id: Option<String>,
        name: Option<String>,
        options: &LaunchOptions,
    ) -> AppResult<SessionInfo> {
        if self.shutting_down.load(Ordering::Relaxed) {
            return Err(AppError::new(
                ErrorCode::ShuttingDown,
                "Application is shutting down.",
            ));
        }
        let path = Path::new(directory);
        // A drive path only, checked before `is_dir` touches it: a share would
        // make Windows offer the user's credentials to its server.
        if crate::security::check_reported_folder(directory).is_err() || !path.is_dir() {
            return Err(AppError::invalid(
                "Working directory does not exist or is not an absolute path.",
            ));
        }
        let mut processes = self.processes.lock();
        if processes
            .values()
            .filter(|p| p.info.lock().status == SessionStatus::Running)
            .count()
            + self.pending.load(Ordering::SeqCst)
            >= SESSION_LIMIT
        {
            return Err(AppError::new(
                ErrorCode::LimitReached,
                "The limit of 32 running processes has been reached. Close a session first.",
            ));
        }
        let id = uuid::Uuid::new_v4().to_string();
        let pty = process::open(
            &shell,
            command,
            options,
            &shells::Launch {
                directory: path,
                session: &id,
                detected: &self.shells.current(),
                elevated: crate::security::is_elevated(),
            },
        )?;
        let sequence = self.counter.fetch_add(1, Ordering::Relaxed) + 1;
        let readiness = (project_id.is_some() && !shell.is_wsl()).then_some(Readiness::Starting);
        let info = SessionInfo {
            id,
            name: name.unwrap_or_else(|| format!("{} {sequence:02}", shell.label())),
            shell: shell.clone(),
            directory: directory.into(),
            permission: if crate::security::is_elevated() {
                Permission::InheritedAdministrator
            } else {
                Permission::User
            },
            status: SessionStatus::Running,
            pid: pty.child.pid(),
            project_id,
            started_at: now(),
            exit_code: None,
            containment: if shell.is_wsl() {
                Containment::WslBestEffort
            } else if process::contained(&pty) {
                Containment::Job
            } else {
                Containment::BestEffort
            },
            restart_count: 0,
            restart_state: RestartState::Idle,
            restart_at: None,
            cwd: None,
            readiness,
            pinned: false,
            hosted: false,
        };
        // Only project runs are saved to disk; interactive sessions have no project.
        let (log, log_error) = match (&self.logs, &info.project_id, command) {
            (Some(logs), Some(project_id), Some(command)) => {
                match logs.start_run(
                    project_id,
                    &info.id,
                    info.started_at,
                    command,
                    shell.clone(),
                    &options.secrets,
                ) {
                    Ok(log) => (Some(log), None),
                    Err(error) => (None, Some(error)),
                }
            }
            _ => (None, None),
        };
        let (process, reader) = Process::local(info.clone(), pty, log);
        let process = Arc::new(process);
        if !options.preface.is_empty() {
            process.preload(&options.preface);
        }
        processes.insert(info.id.clone(), process.clone());
        drop(processes);
        if let Some(error) = log_error {
            process.note(&self.sink, &format!("this run is not being saved: {error}"));
        }
        (self.sink)(EngineEvent::Changed(info.clone()));
        // The helper threads hold only weak references, so dropping the Engine (or
        // closing a session) drops the Process and with it the Job handle.
        let started = process::spawn_reader(
            reader,
            Arc::downgrade(&process),
            process.stream.clone(),
            self.sink.clone(),
        )
        .and_then(|()| process::spawn_waiter(&process, Arc::downgrade(self), self.sink.clone()));
        if let Err(error) = started {
            process.fail(&self.sink, "session start-up");
            self.processes.lock().remove(&info.id);
            return Err(AppError::io(format!(
                "Cannot start the session's helper threads: {error}"
            )));
        }
        tracing::info!(
            session = info.id,
            shell = ?info.shell,
            permission = ?info.permission,
            containment = ?info.containment,
            outside_job_us = process.outside_job.map(|d| d.as_micros() as u64),
            start = ?process.start,
            project = info.project_id.as_deref(),
            "session created"
        );
        Ok(info)
    }

    /// A session that was never connected: it has no process, shows as exited
    /// and is started by `ssh_connect`. A restored SSH tab starts out like this.
    #[cfg(windows)]
    pub fn spawn_disconnected(
        &self,
        shell: Shell,
        directory: &str,
        name: String,
    ) -> AppResult<SessionInfo> {
        if self.shutting_down.load(Ordering::Relaxed) {
            return Err(AppError::new(
                ErrorCode::ShuttingDown,
                "Application is shutting down.",
            ));
        }
        let info = SessionInfo {
            id: uuid::Uuid::new_v4().to_string(),
            name,
            shell,
            directory: directory.into(),
            permission: Permission::User,
            status: SessionStatus::Exited,
            pid: None,
            project_id: None,
            started_at: now(),
            exit_code: None,
            containment: Containment::BestEffort,
            restart_count: 0,
            restart_state: RestartState::Idle,
            restart_at: None,
            cwd: None,
            readiness: None,
            pinned: false,
            hosted: false,
        };
        let process = Arc::new(Process::remote(info.clone()));
        self.processes.lock().insert(info.id.clone(), process);
        (self.sink)(EngineEvent::Changed(info.clone()));
        Ok(info)
    }

    #[cfg(windows)]
    pub fn spawn_elevated(
        self: &Arc<Self>,
        shell: Shell,
        directory: &str,
        options: &LaunchOptions,
    ) -> AppResult<SessionInfo> {
        use crate::admin::RemoteEvent;
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(AppError::new(
                ErrorCode::ShuttingDown,
                "Application is shutting down.",
            ));
        }
        let path = Path::new(directory);
        // A drive path only, checked before `is_dir` touches it: a share would
        // make Windows offer the user's credentials to its server.
        if crate::security::check_reported_folder(directory).is_err() || !path.is_dir() {
            return Err(AppError::invalid(
                "Working directory must be an existing absolute path.",
            ));
        }
        {
            let processes = self.processes.lock();
            let running = processes
                .values()
                .filter(|p| p.info.lock().status == SessionStatus::Running)
                .count();
            if running + self.pending.load(Ordering::SeqCst) >= SESSION_LIMIT {
                return Err(AppError::new(
                    ErrorCode::LimitReached,
                    "The limit of 32 running processes has been reached.",
                ));
            }
            self.pending.fetch_add(1, Ordering::SeqCst);
        }
        let result = (|| {
            let sequence = self.counter.fetch_add(1, Ordering::Relaxed) + 1;
            let info = SessionInfo {
                id: uuid::Uuid::new_v4().to_string(),
                name: format!("{} {sequence:02} · Admin", shell.label()),
                shell: shell.clone(),
                directory: directory.into(),
                permission: Permission::Administrator,
                status: SessionStatus::Starting,
                pid: None,
                project_id: None,
                started_at: now(),
                exit_code: None,
                containment: Containment::BestEffort,
                restart_count: 0,
                restart_state: RestartState::Idle,
                restart_at: None,
                cwd: None,
                readiness: None,
                pinned: false,
                hosted: false,
            };
            let process = Arc::new(Process::remote(info));
            let target = process.clone();
            let sink = self.sink.clone();
            let (verified, remote) = crate::admin::start(
                shell,
                directory.into(),
                options.clone(),
                Arc::new(move |event| match event {
                    RemoteEvent::Output(bytes) => target.publish(&sink, &bytes),
                    RemoteEvent::Error(message) => {
                        let bytes = format!("\r\n\x1b[31m[Elevated host: {message}]\x1b[0m\r\n");
                        target.publish(&sink, bytes.as_bytes());
                    }
                    RemoteEvent::Exited(code) => {
                        tracing::info!(
                            session = target.id,
                            exit_code = code,
                            "elevated session exited"
                        );
                        target.remote_exited(&sink, code);
                    }
                }),
            )
            .map_err(|message| AppError::new(ErrorCode::UacDeclined, message))?;
            process.attach_remote(Box::new(remote));
            let info = {
                let mut info = process.info.lock();
                info.pid = verified.pid;
                // The elevated broker's own Engine owns the job for this session.
                info.containment = verified.containment;
                if info.status == SessionStatus::Starting {
                    info.status = SessionStatus::Running;
                }
                info.clone()
            };
            if self.shutting_down.load(Ordering::SeqCst) {
                process.stop_remote();
                return Err(AppError::new(
                    ErrorCode::ShuttingDown,
                    "Application was closed while awaiting Windows UAC.",
                ));
            }
            self.processes.lock().insert(info.id.clone(), process);
            (self.sink)(EngineEvent::Changed(info.clone()));
            Ok(info)
        })();
        self.pending.fetch_sub(1, Ordering::SeqCst);
        match &result {
            Ok(info) => tracing::info!(
                session = info.id,
                shell = ?info.shell,
                permission = ?info.permission,
                containment = ?info.containment,
                "UAC approved; elevated session created"
            ),
            Err(error) => {
                tracing::warn!(code = error.code.as_str(), "elevated session not created")
            }
        }
        result
    }

    /// Whether a session can be restarted without stopping anything it runs.
    pub fn idle(&self, id: &str) -> AppResult<bool> {
        Ok(self.process(id)?.idle())
    }

    /// The newest command a session ran (or the newest that failed), if its
    /// shell reports commands.
    pub fn block(&self, id: &str, failed: bool) -> AppResult<Option<Block>> {
        Ok(self.process(id)?.block(failed))
    }

    /// Whether the session waits at its prompt, and whether its tab shows a
    /// request for the user's attention.
    pub fn activity(&self, id: &str) -> AppResult<(bool, bool)> {
        let process = self.process(id)?;
        Ok((process.at_prompt(), process.attention_raised()))
    }

    /// Whether a line written now would run alone: the shell waits at an empty
    /// prompt, as its marks say.
    pub fn ready_for_command(&self, id: &str) -> AppResult<bool> {
        Ok(self.process(id)?.ready_for_command())
    }

    /// Starts a shell in the pinned-session host and attaches it here. `banner`
    /// is written above the shell's first output, in this window only.
    #[cfg(windows)]
    pub fn spawn_hosted(
        self: &Arc<Self>,
        client: &Arc<crate::pinned::Client>,
        shell: Shell,
        directory: &str,
        name: Option<String>,
        options: &LaunchOptions,
        banner: Option<&str>,
    ) -> AppResult<SessionInfo> {
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(AppError::new(
                ErrorCode::ShuttingDown,
                "Application is shutting down.",
            ));
        }
        let path = Path::new(directory);
        // A drive path only, checked before `is_dir` touches it: a share would
        // make Windows offer the user's credentials to its server.
        if crate::security::check_reported_folder(directory).is_err() || !path.is_dir() {
            return Err(AppError::invalid(
                "Working directory does not exist or is not an absolute path.",
            ));
        }
        if self.running_count() + self.pending.load(Ordering::SeqCst) >= SESSION_LIMIT {
            return Err(AppError::new(
                ErrorCode::LimitReached,
                "The limit of 32 running processes has been reached. Close a session first.",
            ));
        }
        let sequence = self.counter.fetch_add(1, Ordering::Relaxed) + 1;
        let name = name.unwrap_or_else(|| format!("{} {sequence:02}", shell.label()));
        let launch = crate::pinned::HostedLaunch {
            load_profile: options.load_profile,
            coloured_prompt: options.coloured_prompt,
            prompt_colour: options.prompt_colour.clone(),
            integration: options
                .integration
                .as_ref()
                .map(|i| (i.power_shell.clone(), i.bash.clone())),
        };
        let info = client
            .start(shell, directory, &name, launch)
            .map_err(AppError::io)?;
        tracing::info!(session = info.id, "pinned session created");
        self.adopt_with(client, info, banner)
    }

    /// Shows a session that runs in the host here, starting with its scrollback.
    #[cfg(windows)]
    pub fn adopt_hosted(
        self: &Arc<Self>,
        client: &Arc<crate::pinned::Client>,
        info: SessionInfo,
    ) -> AppResult<SessionInfo> {
        self.adopt_with(client, info, None)
    }

    #[cfg(windows)]
    fn adopt_with(
        self: &Arc<Self>,
        client: &Arc<crate::pinned::Client>,
        mut info: SessionInfo,
        banner: Option<&str>,
    ) -> AppResult<SessionInfo> {
        use crate::pinned::HostedEvent;
        if let Ok(known) = self.process(&info.id) {
            return Ok(known.info.lock().clone());
        }
        info.pinned = true;
        info.hosted = true;
        info.status = SessionStatus::Running;
        let process = Arc::new(Process::remote(info.clone()));
        process.attach_remote(Box::new(client.control(&info.id)));
        self.processes
            .lock()
            .insert(info.id.clone(), process.clone());
        (self.sink)(EngineEvent::Changed(info.clone()));
        if let Some(banner) = banner {
            process.publish(&self.sink, banner.as_bytes());
        }
        let (target, sink) = (Arc::downgrade(&process), self.sink.clone());
        drop(process);
        let attached = client.attach(
            &info.id,
            Arc::new(move |event| {
                let Some(process) = target.upgrade() else {
                    return;
                };
                match event {
                    HostedEvent::Output(bytes) => process.publish(&sink, &bytes),
                    HostedEvent::Exited(code) => process.remote_exited(&sink, code),
                }
            }),
        );
        if let Err(message) = attached {
            self.processes.lock().remove(&info.id);
            return Err(AppError::io(message));
        }
        Ok(self.process(&info.id)?.info.lock().clone())
    }

    /// Marks a session to be kept after the window closes, or not.
    pub fn set_pinned(&self, id: &str, pinned: bool) -> AppResult<SessionInfo> {
        let process = self.process(id)?;
        let mut info = process.info.lock();
        if info.pinned != pinned {
            info.pinned = pinned;
            (self.sink)(EngineEvent::Changed(info.clone()));
        }
        Ok(info.clone())
    }

    #[cfg(windows)]
    fn running_count(&self) -> usize {
        self.processes
            .lock()
            .values()
            .filter(|p| p.info.lock().status == SessionStatus::Running)
            .count()
    }

    /// How long a session's shell ran before it joined its job.
    #[cfg(test)]
    pub fn outside_job(&self, id: &str) -> Option<Duration> {
        self.process(id).ok()?.outside_job
    }

    /// How a session's shell got into its job.
    #[cfg(test)]
    pub fn start_path(&self, id: &str) -> Option<crate::platform::StartPath> {
        Some(self.process(id).ok()?.start)
    }

    fn process(&self, id: &str) -> AppResult<Arc<Process>> {
        self.processes
            .lock()
            .get(id)
            .cloned()
            .ok_or_else(|| AppError::not_found("Session no longer exists."))
    }

    pub fn write(&self, id: &str, data: &str) -> AppResult<()> {
        if data.len() > 1024 * 1024 {
            return Err(AppError::invalid(
                "Input exceeds 1 MiB. Paste a smaller selection.",
            ));
        }
        let process = self.process(id)?;
        process.write(data)?;
        process.input_sent(&self.sink, data);
        Ok(())
    }

    /// The focused tab of the focused window, or `None` when the window isn't
    /// focused or shows no terminal. An unknown id just focuses nothing.
    pub fn set_focused(&self, id: Option<&str>) {
        let processes: Vec<_> = self.processes.lock().values().cloned().collect();
        for process in processes {
            process.focus(id == Some(process.id.as_str()));
        }
    }

    pub fn resize(&self, id: &str, cols: u16, rows: u16) -> AppResult<()> {
        if !(2..=1000).contains(&cols) || !(1..=500).contains(&rows) {
            return Err(AppError::invalid("Invalid terminal dimensions."));
        }
        self.process(id)?.resize(cols, rows)
    }

    #[cfg(test)]
    pub fn output(&self, id: &str) -> AppResult<OutputSnapshot> {
        let process = self.process(id)?;
        let output = process.output.lock();
        Ok(OutputSnapshot {
            chunks: output.chunks.iter().cloned().collect(),
        })
    }

    /// Sends the session's history as one frame to `sink`, then streams new
    /// output to it in coalesced frames until it is detached or replaced.
    pub fn attach_output(&self, id: &str, sink: FrameSink) -> AppResult<AttachedOutput> {
        let process = self.process(id)?;
        let output = process.output.lock();
        let history: Vec<u8> = output
            .chunks
            .iter()
            .flat_map(|c| c.data.iter().copied())
            .collect();
        let seq = output.last_seq();
        let truncated = output.truncated;
        let snapshot = (!history.is_empty()).then_some((seq, history.len()));
        let subscription = process.stream.attach(sink.clone(), snapshot);
        drop(output);
        if snapshot.is_some() && !sink(output::frame(seq, &history)) {
            process.stream.detach(Some(subscription));
            return Err(AppError::io("The terminal view is no longer listening."));
        }
        let stream = process.stream.clone();
        drop(process);
        crate::threads::spawn("oluza-output-flush", move || {
            stream.run_flusher(subscription)
        })
        .map_err(|e| AppError::io(format!("Cannot start the output stream: {e}")))?;
        Ok(AttachedOutput {
            subscription,
            truncated,
        })
    }

    /// Ends one attachment; a newer one for the same session is left alone.
    pub fn detach_output(&self, id: &str, subscription: u64) -> AppResult<()> {
        self.process(id)?.stream.detach(Some(subscription));
        Ok(())
    }

    /// The frontend has processed every frame up to `seq`.
    pub fn ack_output(&self, id: &str, seq: u64) -> AppResult<()> {
        self.process(id)?.stream.ack(seq);
        Ok(())
    }

    /// The newest `max` bytes of the session's history, with the sequence number
    /// of its last chunk.
    pub fn output_tail(&self, id: &str, max: usize) -> AppResult<(u64, Vec<u8>)> {
        let process = self.process(id)?;
        let output = process.output.lock();
        let total: usize = output.chunks.iter().map(|c| c.data.len()).sum();
        let skip = total.saturating_sub(max);
        let mut tail = Vec::with_capacity(total - skip);
        let mut seen = 0;
        for chunk in &output.chunks {
            let end = seen + chunk.data.len();
            if end > skip {
                tail.extend_from_slice(&chunk.data[skip.saturating_sub(seen)..]);
            }
            seen = end;
        }
        Ok((output.last_seq(), tail))
    }

    /// New output after `after`, up to `max` bytes: the sequence number of its
    /// last chunk and the bytes. Nothing new returns `after` and no bytes.
    pub fn output_since(&self, id: &str, after: u64, max: usize) -> AppResult<(u64, Vec<u8>)> {
        let process = self.process(id)?;
        let output = process.output.lock();
        Ok(output.since(after, max))
    }

    /// Where to start reading so at most `backlog` bytes of history come first.
    pub fn output_start(&self, id: &str, backlog: usize) -> AppResult<u64> {
        Ok(self.process(id)?.output.lock().start_for(backlog))
    }

    /// The session's history as one raw frame (see `output::frame`).
    pub fn output_frame(&self, id: &str) -> AppResult<Vec<u8>> {
        let process = self.process(id)?;
        let output = process.output.lock();
        let history: Vec<u8> = output
            .chunks
            .iter()
            .flat_map(|c| c.data.iter().copied())
            .collect();
        Ok(output::frame(output.last_seq(), &history))
    }

    #[cfg(test)]
    pub(crate) fn output_paused(&self, id: &str) -> bool {
        self.process(id).is_ok_and(|p| p.stream.paused())
    }

    /// Shown in its tab. Saved in the session layout, not with the session.
    pub fn rename(&self, id: &str, name: &str) -> AppResult<SessionInfo> {
        let name = name.trim();
        if !(1..=60).contains(&name.chars().count()) || name.chars().any(char::is_control) {
            return Err(AppError::invalid(
                "Enter a session name between 1 and 60 characters.",
            ));
        }
        let process = self.process(id)?;
        let mut info = process.info.lock();
        info.name = name.into();
        (self.sink)(EngineEvent::Changed(info.clone()));
        Ok(info.clone())
    }

    pub fn stop(&self, id: &str) -> AppResult<()> {
        self.process(id)?.stop(&self.sink)
    }

    pub fn close(&self, id: &str) -> AppResult<()> {
        self.stop(id)?;
        // A shell that exited on its own can leave Linux processes running.
        self.process(id)?.end_linux_processes();
        let removed = self.processes.lock().remove(id);
        if removed.is_some() {
            tracing::info!(session = id, "session closed");
        }
        // An exited shell can leave detached children in its job; closing ends them too.
        if let Some(group) = removed.as_ref().and_then(|p| p.group.as_ref()) {
            let _ = group.terminate();
        }
        Ok(())
    }

    pub fn shutdown(&self) {
        self.shutting_down.store(true, Ordering::SeqCst);
        let ids: Vec<_> = self.processes.lock().keys().cloned().collect();
        for id in ids {
            // A running pinned session stays in its host; this only lets go of it.
            let kept = self.process(&id).is_ok_and(|p| {
                let info = p.info.lock();
                info.hosted && info.pinned && info.status == SessionStatus::Running
            });
            if kept {
                self.processes.lock().remove(&id);
                tracing::info!(session = id, "pinned session left running");
                continue;
            }
            let _ = self.close(&id);
        }
        process::wait_for_pty_closes(Duration::from_secs(3));
    }
}
