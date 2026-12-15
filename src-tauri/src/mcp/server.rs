//! The app's end of the MCP pipe: exists only while the setting is on, takes
//! one connection per agent process, checks every peer's account and image, and
//! answers the tools. Follows 3a of the threat model (the pinned host's pipe).
use super::{
    approval::Approvals,
    audit::{Audit, DISCONNECTED},
    frame::{receive, send, FrameError},
    protocol::{Outcome, Request, Response},
    tools::{self, Source},
    Limiter,
};
use crate::{
    pinned::verify_peer,
    platform::{peer, pipe},
};
use parking_lot::Mutex;
use std::{
    collections::HashSet,
    sync::Arc,
    thread::JoinHandle,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::{net::windows::named_pipe::NamedPipeServer, sync::Notify};

/// A bridge that doesn't say hello this soon is dropped.
const HELLO_WAIT: Duration = Duration::from_secs(5);
const ERROR_ACCESS_DENIED: i32 = 5;
const ERROR_PIPE_BUSY: i32 = 231;

/// `\\.\pipe\OLUZA.Shell.Mcp.<logon session>.<account SID>.<tag>`. The tag
/// names the data folder, so a debug build and the installed app never meet.
pub fn pipe_name(tag: &str) -> Result<String, String> {
    if !crate::pinned::valid_tag(tag) {
        return Err("Invalid MCP pipe name.".into());
    }
    let (sid, _) = peer::current_identity()?;
    let session = peer::session_id()?;
    Ok(format!(r"\\.\pipe\OLUZA.Shell.Mcp.{session}.{sid}.{tag}"))
}

fn unix_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Takes the pipe name and serves it until `stop` is notified. Fails at once if
/// another process already owns the name.
pub async fn serve(
    name: &str,
    source: Arc<dyn Source>,
    audit: Arc<Audit>,
    approvals: Arc<Approvals>,
    stop: Arc<Notify>,
) -> Result<(), String> {
    let (sid, _) = peer::current_identity()?;
    // Only this account: no SYSTEM, no administrators. `first` fails if the
    // name is taken, so a program can't squat the name and wait for an agent.
    let mut next = pipe::private_pipe(name, &[&sid], true, false).map_err(|error| {
        match error.raw_os_error() {
            Some(ERROR_ACCESS_DENIED | ERROR_PIPE_BUSY) => "The MCP pipe name is taken.".into(),
            _ => format!("Cannot create the MCP pipe: {error}"),
        }
    })?;
    let clients = Arc::new(Mutex::new(HashSet::new()));
    loop {
        tokio::select! {
            connected = next.connect() => {
                connected.map_err(|e| format!("The MCP pipe failed: {e}"))?;
            }
            () = stop.notified() => return Ok(()),
        }
        let connection = next;
        next = pipe::private_pipe(name, &[&sid], false, false)
            .map_err(|e| format!("Cannot create the MCP pipe: {e}"))?;
        tokio::spawn(connection_task(
            connection,
            source.clone(),
            audit.clone(),
            approvals.clone(),
            clients.clone(),
        ));
    }
}

/// Removes a process from the connected set when its connection ends.
struct Slot(Arc<Mutex<HashSet<u32>>>, u32);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.lock().remove(&self.1);
    }
}

/// Whether the bridge has gone, or sent something while a call runs (it never
/// does: it waits for each answer). Either way the call is abandoned.
fn left_mid_call(pipe: &NamedPipeServer) -> bool {
    match pipe.try_read(&mut [0u8; 1]) {
        Ok(_) => true,
        Err(error) => error.kind() != std::io::ErrorKind::WouldBlock,
    }
}

/// Added to the refusal that closes an agent's connection.
const STRUCK_OUT: &str = "That is three denials in a row, so OLUZA Shell closed this agent's connection. Do not ask again unless the user wants it.";

async fn connection_task(
    mut pipe: NamedPipeServer,
    source: Arc<dyn Source>,
    audit: Arc<Audit>,
    approvals: Arc<Approvals>,
    clients: Arc<Mutex<HashSet<u32>>>,
) {
    let Ok(pid) = pipe::client_pid(&pipe) else {
        return;
    };
    // The client must be this executable, under this account. Anything else
    // is dropped before a byte of it is read.
    if verify_peer(pid).is_err() {
        tracing::warn!("an MCP connection from another program was refused");
        audit.record(unix_millis(), "connect", None, false);
        return;
    }
    // One bridge per agent process.
    if !clients.lock().insert(pid) {
        audit.record(unix_millis(), "connect", None, false);
        return;
    }
    let _slot = Slot(clients, pid);
    match tokio::time::timeout(HELLO_WAIT, receive::<Request>(&mut pipe)).await {
        Ok(Ok(Request::Hello { version })) if version == env!("CARGO_PKG_VERSION") => {}
        _ => return,
    }
    let hello = Response::Hello {
        version: env!("CARGO_PKG_VERSION").into(),
    };
    if send(&mut pipe, &hello).await.is_err() {
        return;
    }
    let mut limiter = Limiter::default();
    loop {
        let request = match receive::<Request>(&mut pipe).await {
            Ok(request) => request,
            Err(FrameError::Closed) => return,
            // An oversized or malformed frame ends the connection.
            Err(_) => {
                audit.record(unix_millis(), "frame", None, false);
                return;
            }
        };
        let Request::Call { id, tool, args } = request else {
            return;
        };
        let outcome = if limiter.allow(Instant::now()) {
            let source = source.clone();
            let name = tool.clone();
            let mut task =
                tokio::task::spawn_blocking(move || tools::call(&*source, pid, &name, &args));
            // Watch the pipe while the call runs: an agent that leaves takes
            // its request, shown or waiting, with it.
            let ran = loop {
                tokio::select! {
                    ran = &mut task => break Some(ran),
                    ready = pipe.readable() => {
                        if ready.is_err() || left_mid_call(&pipe) {
                            break None;
                        }
                    }
                }
            };
            let Some(ran) = ran else {
                approvals.cancel_agent(pid);
                // The call returns at once now; its slot is freed only then,
                // so a new connection from this process can't meet its dialog.
                if let Ok((_, verdict)) = task.await {
                    audit.record(
                        unix_millis(),
                        &tool,
                        verdict.session.as_deref(),
                        verdict.allowed,
                    );
                }
                approvals.release_agent(pid);
                return;
            };
            match ran {
                Ok((outcome, verdict)) => {
                    audit.record_call(
                        unix_millis(),
                        &tool,
                        verdict.session.as_deref(),
                        verdict.allowed,
                        approvals.take_granted(pid),
                    );
                    outcome
                }
                Err(_) => Outcome::Failed {
                    message: "The tool failed.".into(),
                },
            }
        } else {
            audit.record(unix_millis(), &tool, None, false);
            Outcome::Failed {
                message: "Too many calls. At most 20 a second.".into(),
            }
        };
        let struck_out = approvals.take_struck_out(pid);
        let outcome = match outcome {
            Outcome::Failed { message } if struck_out => Outcome::Failed {
                message: format!("{message} {STRUCK_OUT}"),
            },
            outcome => outcome,
        };
        if send(&mut pipe, &Response::Reply { id, outcome })
            .await
            .is_err()
        {
            return;
        }
        if struck_out {
            audit.record(unix_millis(), DISCONNECTED, None, false);
            return;
        }
    }
}

/// Starts and stops the pipe as the setting changes.
pub struct Mcp {
    source: Arc<dyn Source>,
    audit: Arc<Audit>,
    approvals: Arc<Approvals>,
    tag: String,
    running: Mutex<Option<Running>>,
}

struct Running {
    stop: Arc<Notify>,
    thread: JoinHandle<()>,
}

impl Mcp {
    pub fn new(
        source: Arc<dyn Source>,
        audit: Arc<Audit>,
        approvals: Arc<Approvals>,
        tag: String,
    ) -> Arc<Self> {
        Arc::new(Self {
            source,
            audit,
            approvals,
            tag,
            running: Mutex::new(None),
        })
    }

    #[cfg(test)]
    pub fn running(&self) -> bool {
        self.running.lock().is_some()
    }

    /// Ends every connected bridge and denies what they wait for; the pipe
    /// stays open if the setting is on, so an agent may connect again.
    pub fn disconnect(&self, enabled: bool) {
        self.close();
        self.set_enabled(enabled);
    }

    fn close(&self) {
        // First, so a call blocked on the user returns and its task can end.
        self.approvals.cancel_all();
        if let Some(old) = self.running.lock().take() {
            old.stop.notify_one();
            let _ = old.thread.join();
        }
    }

    /// Opens the pipe, or closes it (and with it every connected bridge).
    pub fn set_enabled(&self, enabled: bool) {
        if !enabled {
            self.close();
            return;
        }
        let mut running = self.running.lock();
        if let Some(old) = running.take() {
            // A pipe thread that ended by itself (the name was taken) is restarted.
            if !old.thread.is_finished() {
                *running = Some(old);
                return;
            }
            old.stop.notify_one();
            let _ = old.thread.join();
        }
        self.approvals.reopen();
        let name = match pipe_name(&self.tag) {
            Ok(name) => name,
            Err(_) => {
                tracing::warn!("the MCP pipe could not be named");
                return;
            }
        };
        let stop = Arc::new(Notify::new());
        let (source, audit, signal) = (self.source.clone(), self.audit.clone(), stop.clone());
        let approvals = self.approvals.clone();
        let spawned = std::thread::Builder::new()
            .name("oluza-mcp".into())
            .spawn(move || {
                let _ = crate::threads::catch("the MCP pipe", || {
                    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                    else {
                        return;
                    };
                    if let Err(error) =
                        runtime.block_on(serve(&name, source, audit, approvals, signal))
                    {
                        tracing::warn!("{error}");
                    }
                    // A call still blocked in a tool must not hold the pipe
                    // open; it ends by itself and its answer goes nowhere.
                    runtime.shutdown_timeout(Duration::from_secs(1));
                });
            });
        match spawned {
            Ok(thread) => *running = Some(Running { stop, thread }),
            Err(_) => tracing::warn!("the MCP pipe thread could not start"),
        }
    }
}

#[cfg(test)]
mod tests;
