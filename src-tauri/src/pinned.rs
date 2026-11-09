//! Pinned sessions: shells that keep running after the window closes. They live
//! in a small background copy of this executable, `--session-host`, which owns
//! their pseudo consoles and Job Objects and keeps 2 MiB of scrollback each.
//! The app talks to it over a named pipe that only the current account can
//! open, with the elevated broker's frames, identity checks and ACL code. There
//! is one host per Windows logon session and data folder; it exits by itself
//! once no pinned session is left.
mod host;
#[cfg(test)]
mod tests;
mod tray;

pub use host::run_if_requested;

use crate::{
    admin::{process_handle, process_identity, raw, receive, send, verify_image},
    engine::RemoteSession,
    models::{SessionInfo, Shell},
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    os::windows::io::AsRawHandle,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
        mpsc as sync_mpsc, Arc, Weak,
    },
    thread,
    time::{Duration, Instant},
};
use tokio::{
    net::windows::named_pipe::{ClientOptions, NamedPipeClient},
    sync::mpsc,
};
use windows_sys::Win32::System::{
    Pipes::GetNamedPipeServerProcessId,
    RemoteDesktop::ProcessIdToSessionId,
    Threading::{GetCurrentProcess, GetCurrentProcessId, WaitForSingleObject},
};

/// Kept for each session while no window is attached.
pub const SCROLLBACK: usize = 2 * 1024 * 1024;
/// Scrollback goes out in pieces; JSON makes a byte up to four characters.
const CHUNK: usize = 128 * 1024;
const TIMEOUT: Duration = Duration::from_secs(15);
/// How long `connect` waits for a host it started.
const START_WAIT: Duration = Duration::from_secs(5);
const ERROR_FILE_NOT_FOUND: i32 = 2;
const ERROR_PIPE_BUSY: i32 = 231;

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Request {
    Hello { version: String, language: String },
    Language { language: String },
    Call { call: u64, request: Call },
    Input { id: String, data: String },
    Resize { id: String, cols: u16, rows: u16 },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Call {
    Start {
        shell: Shell,
        directory: String,
        name: String,
        launch: HostedLaunch,
    },
    List,
    /// The session's scrollback, then its live output.
    Attach {
        id: String,
    },
    Stop {
        id: String,
    },
    StopAll,
    Rename {
        id: String,
        name: String,
    },
}

/// What a hosted shell needs besides its shell and folder (see `LaunchOptions`).
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HostedLaunch {
    pub load_profile: bool,
    pub coloured_prompt: bool,
    pub prompt_colour: String,
    /// The PowerShell and bash integration scripts, already installed.
    pub integration: Option<(PathBuf, PathBuf)>,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Response {
    Hello { version: String, pid: u32 },
    Reply { call: u64, reply: Reply },
    Output { id: String, data: Vec<u8> },
    Exited { id: String, code: Option<u32> },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Reply {
    Session { session: SessionInfo },
    Sessions { sessions: Vec<SessionInfo> },
    Done,
    Failed { message: String },
}

/// What a hosted session reports to the engine.
pub enum HostedEvent {
    Output(Vec<u8>),
    Exited(Option<u32>),
}

pub type Handler = Arc<dyn Fn(HostedEvent) + Send + Sync>;
/// Starts a host when none is running (`launch_host`, or a test's own).
pub type Launcher = Box<dyn Fn() -> Result<(), String> + Send>;

/// Identifies the data folder in the pipe name, so the installed app, a debug
/// build and a test run each have their own host. FNV-1a, as 16 hex digits.
pub fn tag_for(data: &Path) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in data.to_string_lossy().to_lowercase().bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn valid_tag(tag: &str) -> bool {
    tag.len() == 16 && tag.bytes().all(|b| b.is_ascii_hexdigit())
}

/// `\\.\pipe\OLUZA.Shell.Host.<logon session>.<account SID>.<tag>`.
pub(crate) fn pipe_name(tag: &str) -> Result<String, String> {
    if !valid_tag(tag) {
        return Err("Invalid pinned-session host name.".into());
    }
    let (sid, _) = process_identity(unsafe { GetCurrentProcess() })?;
    let mut session = 0;
    // SAFETY: `session` is a valid out pointer for the call.
    if unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) } == 0 {
        return Err(crate::admin::last_error("Cannot read the Windows session"));
    }
    Ok(format!(r"\\.\pipe\OLUZA.Shell.Host.{session}.{sid}.{tag}"))
}

/// Whether the account on the other end of the pipe is ours. A peer running as
/// any other user is refused, whatever the pipe's ACL let through.
pub(crate) fn same_account(peer: &str, own: &str) -> Result<(), String> {
    if peer.eq_ignore_ascii_case(own) {
        Ok(())
    } else {
        Err("The pinned-session pipe peer runs as another Windows account.".into())
    }
}

/// Checks the process at the other end: alive, this executable, this account.
pub(crate) fn verify_peer(pid: u32) -> Result<(), String> {
    let peer = process_handle(pid)?;
    verify_image(raw(&peer))?;
    let (own, _) = process_identity(unsafe { GetCurrentProcess() })?;
    same_account(&process_identity(raw(&peer))?.0, &own)
}

pub enum ConnectError {
    /// No host is running, and none was to be started.
    NotRunning,
    Failed(String),
}

impl From<String> for ConnectError {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}

/// Starts the host as a detached process that outlives this one.
pub fn launch_host(tag: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let folder = exe.parent().map(Path::to_path_buf).unwrap_or_default();
    let start = |flags: u32| {
        std::process::Command::new(&exe)
            .args(["--session-host", tag])
            .current_dir(&folder)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(flags)
            .spawn()
    };
    let flags = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
    // Leaving the app's job (if it has one) keeps the host alive after the app;
    // a job that forbids it still lets the host start.
    start(flags | CREATE_BREAKAWAY_FROM_JOB)
        .or_else(|_| start(flags))
        .map(|_| ())
        .map_err(|e| format!("Cannot start the pinned-session host: {e}"))
}

/// The app's connection to the host.
pub struct Client {
    requests: mpsc::UnboundedSender<Request>,
    calls: Mutex<HashMap<u64, sync_mpsc::SyncSender<Reply>>>,
    handlers: Mutex<HashMap<String, Handler>>,
    next_call: AtomicU64,
    alive: AtomicBool,
    host_pid: AtomicU32,
}

impl Client {
    /// Connects to the host of `tag`. When none runs, `launch` (if any) starts
    /// one, once; a host that is already running is used as it is.
    pub fn connect(
        tag: &str,
        language: &str,
        launch: Option<Launcher>,
    ) -> Result<Arc<Self>, ConnectError> {
        let name = pipe_name(tag)?;
        let (requests, requests_rx) = mpsc::unbounded_channel();
        let client = Arc::new(Self {
            requests,
            calls: Mutex::new(HashMap::new()),
            handlers: Mutex::new(HashMap::new()),
            next_call: AtomicU64::new(1),
            alive: AtomicBool::new(true),
            host_pid: AtomicU32::new(0),
        });
        let (ready_tx, ready_rx) = sync_mpsc::sync_channel(1);
        let weak = Arc::downgrade(&client);
        let hello = Request::Hello {
            version: env!("CARGO_PKG_VERSION").into(),
            language: language.into(),
        };
        thread::Builder::new()
            .name("oluza-pinned-connection".into())
            .spawn(move || {
                let _ = crate::threads::catch("the pinned-session connection", || {
                    run_connection(name, launch, hello, requests_rx, weak.clone(), ready_tx)
                });
                if let Some(client) = weak.upgrade() {
                    client.lost();
                }
            })
            .map_err(|e| ConnectError::Failed(format!("Cannot start the connection: {e}")))?;
        match ready_rx.recv_timeout(TIMEOUT + START_WAIT) {
            Ok(Ok(pid)) => {
                client.host_pid.store(pid, Ordering::SeqCst);
                Ok(client)
            }
            Ok(Err(error)) => Err(error),
            Err(_) => Err(ConnectError::Failed(
                "The pinned-session host did not answer.".into(),
            )),
        }
    }

    pub fn alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    /// Waits up to `timeout` for the host process to end. True once it has.
    pub fn wait_for_host_exit(&self, timeout: Duration) -> bool {
        let Ok(host) = process_handle(self.host_pid.load(Ordering::SeqCst)) else {
            // It can no longer be opened: it is gone.
            return true;
        };
        let wait = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
        // SAFETY: `host` is an open process handle with SYNCHRONIZE access.
        unsafe { WaitForSingleObject(raw(&host), wait) == 0 }
    }

    /// The connection ended: pending calls fail and every session shows as exited.
    fn lost(&self) {
        self.alive.store(false, Ordering::SeqCst);
        self.calls.lock().clear();
        let handlers: Vec<_> = self.handlers.lock().drain().map(|(_, h)| h).collect();
        for handler in handlers {
            handler(HostedEvent::Exited(None));
        }
    }

    fn dispatch(&self, response: Response) {
        match response {
            Response::Reply { call, reply } => {
                if let Some(waiting) = self.calls.lock().remove(&call) {
                    let _ = waiting.try_send(reply);
                }
            }
            Response::Output { id, data } => {
                let handler = self.handlers.lock().get(&id).cloned();
                if let Some(handler) = handler {
                    handler(HostedEvent::Output(data));
                }
            }
            Response::Exited { id, code } => {
                let handler = self.handlers.lock().remove(&id);
                if let Some(handler) = handler {
                    handler(HostedEvent::Exited(code));
                }
            }
            Response::Hello { .. } => {}
        }
    }

    fn post(&self, request: Request) -> Result<(), String> {
        self.requests
            .send(request)
            .map_err(|_| "The pinned-session host is not connected.".to_string())
    }

    fn call(&self, request: Call) -> Result<Reply, String> {
        let call = self.next_call.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = sync_mpsc::sync_channel(1);
        self.calls.lock().insert(call, tx);
        if let Err(error) = self.post(Request::Call { call, request }) {
            self.calls.lock().remove(&call);
            return Err(error);
        }
        let reply = rx.recv_timeout(TIMEOUT);
        self.calls.lock().remove(&call);
        match reply {
            Ok(Reply::Failed { message }) => Err(message),
            Ok(reply) => Ok(reply),
            Err(_) => Err("The pinned-session host did not answer.".into()),
        }
    }

    pub fn start(
        &self,
        shell: Shell,
        directory: &str,
        name: &str,
        launch: HostedLaunch,
    ) -> Result<SessionInfo, String> {
        match self.call(Call::Start {
            shell,
            directory: directory.into(),
            name: name.into(),
            launch,
        })? {
            Reply::Session { session } => Ok(session),
            _ => Err("Unexpected reply from the pinned-session host.".into()),
        }
    }

    /// The sessions running in the host, attached or not.
    pub fn list(&self) -> Result<Vec<SessionInfo>, String> {
        match self.call(Call::List)? {
            Reply::Sessions { sessions } => Ok(sessions),
            _ => Err("Unexpected reply from the pinned-session host.".into()),
        }
    }

    /// Routes a session's output and exit to `handler`, starting with its
    /// scrollback. Returns once the scrollback has been delivered.
    pub fn attach(&self, id: &str, handler: Handler) -> Result<(), String> {
        self.handlers.lock().insert(id.into(), handler);
        let attached = self.call(Call::Attach { id: id.into() }).map(|_| ());
        if attached.is_err() {
            self.handlers.lock().remove(id);
        }
        attached
    }

    /// Stops routing a session's events; its shell keeps running in the host.
    pub fn forget(&self, id: &str) {
        self.handlers.lock().remove(id);
    }

    /// A call that can end the host: it leaves once its last session has
    /// ended, sometimes before the reply is out. A lost reply then means done.
    fn call_to_end(&self, request: Call) -> Result<(), String> {
        match self.call(request) {
            Ok(_) => Ok(()),
            Err(_) if !self.alive() => Ok(()),
            Err(error) => Err(error),
        }
    }

    pub fn stop(&self, id: &str) -> Result<(), String> {
        self.call_to_end(Call::Stop { id: id.into() })
    }

    pub fn stop_all(&self) -> Result<(), String> {
        self.call_to_end(Call::StopAll)
    }

    pub fn rename(&self, id: &str, name: &str) -> Result<(), String> {
        self.call(Call::Rename {
            id: id.into(),
            name: name.into(),
        })
        .map(|_| ())
    }

    /// The language of the tray menu.
    pub fn set_language(&self, language: &str) {
        let _ = self.post(Request::Language {
            language: language.into(),
        });
    }

    /// The engine's handle on one hosted session.
    pub fn control(self: &Arc<Self>, id: &str) -> HostedControl {
        HostedControl {
            client: self.clone(),
            id: id.into(),
        }
    }
}

/// Opens the host's pipe, starting the host once if it isn't running.
async fn open(name: &str, launch: Option<&Launcher>) -> Result<NamedPipeClient, ConnectError> {
    let started = Instant::now();
    let mut launched = false;
    loop {
        match ClientOptions::new().open(name) {
            Ok(pipe) => return Ok(pipe),
            Err(error) => match error.raw_os_error() {
                Some(ERROR_FILE_NOT_FOUND) => match launch {
                    Some(launch) if !launched => {
                        launch()?;
                        launched = true;
                    }
                    Some(_) => {}
                    None => return Err(ConnectError::NotRunning),
                },
                Some(ERROR_PIPE_BUSY) => {}
                _ => {
                    return Err(ConnectError::Failed(format!(
                        "Cannot open the pinned-session host: {error}"
                    )))
                }
            },
        }
        if started.elapsed() > START_WAIT {
            return Err(ConnectError::Failed(
                "The pinned-session host did not start.".into(),
            ));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The server must be this executable under this account, on the same version.
async fn handshake(pipe: &mut NamedPipeClient, hello: &Request) -> Result<u32, String> {
    let mut pid = 0;
    // SAFETY: the handle is the open pipe; `pid` is a valid out pointer.
    if unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle() as _, &mut pid) } == 0 {
        return Err(crate::admin::last_error(
            "Cannot identify the pinned-session host",
        ));
    }
    verify_peer(pid)?;
    send(pipe, hello).await?;
    match tokio::time::timeout(TIMEOUT, receive::<Response>(pipe)).await {
        Ok(Ok(Response::Hello { version, .. })) if version == env!("CARGO_PKG_VERSION") => Ok(pid),
        Ok(Ok(Response::Hello { .. })) => Err(
            "A pinned-session host from another version of OLUZA Shell is running. Stop its sessions from the tray icon first."
                .into(),
        ),
        _ => Err("Invalid pinned-session handshake.".into()),
    }
}

/// The connection thread: opens and checks the pipe, reports to `connect`, then
/// pumps requests out and replies and output in until either side goes.
fn run_connection(
    name: String,
    launch: Option<Launcher>,
    hello: Request,
    mut requests: mpsc::UnboundedReceiver<Request>,
    client: Weak<Client>,
    ready: sync_mpsc::SyncSender<Result<u32, ConnectError>>,
) {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            let _ = ready.send(Err(ConnectError::Failed(error.to_string())));
            return;
        }
    };
    runtime.block_on(async move {
        let mut pipe = match open(&name, launch.as_ref()).await {
            Ok(pipe) => pipe,
            Err(error) => {
                let _ = ready.send(Err(error));
                return;
            }
        };
        let pid = match handshake(&mut pipe, &hello).await {
            Ok(pid) => pid,
            Err(error) => {
                let _ = ready.send(Err(ConnectError::Failed(error)));
                return;
            }
        };
        if ready.send(Ok(pid)).is_err() {
            return;
        }
        let (mut reader, mut writer) = tokio::io::split(pipe);
        let read = async {
            while let Ok(response) = receive::<Response>(&mut reader).await {
                match client.upgrade() {
                    Some(client) => client.dispatch(response),
                    None => return,
                }
            }
        };
        let write = async {
            while let Some(request) = requests.recv().await {
                if send(&mut writer, &request).await.is_err() {
                    return;
                }
            }
        };
        tokio::select! { _ = read => {}, _ = write => {} }
    });
}

/// One hosted session, as the engine drives it.
pub struct HostedControl {
    client: Arc<Client>,
    id: String,
}

impl RemoteSession for HostedControl {
    fn write(&self, data: &str) -> Result<(), String> {
        self.client.post(Request::Input {
            id: self.id.clone(),
            data: data.into(),
        })
    }
    fn resize(&self, cols: u16, rows: u16) -> Result<(), String> {
        self.client.post(Request::Resize {
            id: self.id.clone(),
            cols,
            rows,
        })
    }
    fn stop(&self) -> Result<(), String> {
        self.client.stop(&self.id)
    }
}

impl Drop for HostedControl {
    fn drop(&mut self) {
        self.client.forget(&self.id);
    }
}
