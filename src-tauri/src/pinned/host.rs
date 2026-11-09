//! `oluza-shell.exe --session-host <tag>`: the background process that owns the
//! pinned sessions. One window at a time is attached; a newer connection
//! replaces an older one. With no window attached it shows a tray icon.
use super::{
    pipe_name, tray::Tray, valid_tag, verify_peer, Call, HostedLaunch, Reply, Request, Response,
    CHUNK, SCROLLBACK, TIMEOUT,
};
use crate::{
    admin::{private_pipe, process_identity, receive, send},
    engine::{Engine, EngineEvent, Integration, LaunchOptions},
    models::{SessionInfo, SessionStatus},
};
use parking_lot::Mutex;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    os::windows::io::AsRawHandle,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{net::windows::named_pipe::NamedPipeServer, sync::mpsc};
use windows_sys::Win32::System::{
    Pipes::GetNamedPipeClientProcessId, Threading::GetCurrentProcess,
};

/// A host that never got a session leaves after this long.
const IDLE: Duration = Duration::from_secs(30);
const ERROR_ACCESS_DENIED: i32 = 5;
const ERROR_PIPE_BUSY: i32 = 231;

pub(crate) struct Options {
    /// Show the tray icon while no window is attached.
    pub tray: bool,
    /// Leave after this long if no session was ever started.
    pub idle: Duration,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Served {
    /// Another host already owns the pipe; this one did nothing.
    AlreadyRunning,
    /// The last session ended (or none ever started).
    Finished,
}

/// The newest output of one session, at most `SCROLLBACK` bytes.
#[derive(Default)]
struct Ring(VecDeque<u8>);

impl Ring {
    fn push(&mut self, bytes: &[u8]) {
        if bytes.len() >= SCROLLBACK {
            self.0.clear();
            self.0.extend(&bytes[bytes.len() - SCROLLBACK..]);
            return;
        }
        let over = (self.0.len() + bytes.len()).saturating_sub(SCROLLBACK);
        self.0.drain(..over);
        self.0.extend(bytes);
    }
}

/// The attached window.
struct Link {
    generation: u64,
    out: mpsc::UnboundedSender<Response>,
    attached: HashSet<String>,
}

/// Scrollback and the link share a lock, so a session's scrollback and its live
/// output reach the window once each, in order.
#[derive(Default)]
struct Shared {
    rings: HashMap<String, Ring>,
    link: Option<Link>,
}

enum Event {
    Exited(String, Option<u32>),
    Connected(NamedPipeServer),
    Request(u64, Request),
    Disconnected(u64),
    StopAll,
    Open,
}

pub fn run_if_requested() -> Option<i32> {
    let args: Vec<_> = std::env::args().collect();
    if args.get(1).map(String::as_str) != Some("--session-host") {
        return None;
    }
    let served = match args.get(2) {
        Some(tag) if args.len() == 3 && valid_tag(tag) => pipe_name(tag).and_then(|name| {
            serve(
                &name,
                Options {
                    tray: true,
                    idle: IDLE,
                },
            )
        }),
        _ => Err("Invalid session host arguments.".into()),
    };
    Some(if served.is_ok() { 0 } else { 1 })
}

fn reply(shared: &Mutex<Shared>, generation: u64, call: u64, reply: Reply) {
    if let Some(link) = shared.lock().link.as_ref() {
        if link.generation == generation {
            let _ = link.out.send(Response::Reply { call, reply });
        }
    }
}

fn failed(message: impl Into<String>) -> Reply {
    Reply::Failed {
        message: message.into(),
    }
}

fn hosted(mut session: SessionInfo) -> SessionInfo {
    session.pinned = true;
    session.hosted = true;
    session
}

fn launch_options(launch: HostedLaunch) -> Result<LaunchOptions, String> {
    let integration = match launch.integration {
        Some((power_shell, bash)) if power_shell.is_absolute() && bash.is_absolute() => {
            Some(Arc::new(Integration { power_shell, bash }))
        }
        Some(_) => return Err("Invalid shell integration path.".into()),
        None => None,
    };
    Ok(LaunchOptions {
        load_profile: launch.load_profile,
        coloured_prompt: launch.coloured_prompt,
        prompt_colour: launch.prompt_colour,
        integration,
        ..LaunchOptions::default()
    })
}

/// Serves the pinned sessions on `name` until none is left.
pub(crate) fn serve(name: &str, options: Options) -> Result<Served, String> {
    let (sid, _) = process_identity(unsafe { GetCurrentProcess() })?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let _context = runtime.enter();
    // Only this account: no SYSTEM, no administrators. The first instance
    // fails if another host owns the name.
    let first = match private_pipe(name, &[&sid], true, false) {
        Ok(server) => server,
        Err(error)
            if matches!(
                error.raw_os_error(),
                Some(ERROR_ACCESS_DENIED | ERROR_PIPE_BUSY)
            ) =>
        {
            return Ok(Served::AlreadyRunning)
        }
        Err(error) => return Err(format!("Cannot create the session host pipe: {error}")),
    };
    runtime.block_on(run(name, sid, first, options))
}

async fn run(
    name: &str,
    sid: String,
    first: NamedPipeServer,
    options: Options,
) -> Result<Served, String> {
    let (events, mut inbox) = mpsc::unbounded_channel::<Event>();
    let shared = Arc::new(Mutex::new(Shared::default()));
    let sink_shared = shared.clone();
    let sink_events = events.clone();
    let engine = Engine::hosted(Arc::new(move |event| match event {
        EngineEvent::Output(output) => {
            let mut shared = sink_shared.lock();
            let Shared { rings, link } = &mut *shared;
            rings
                .entry(output.id.clone())
                .or_default()
                .push(&output.chunk.data);
            if let Some(link) = link.as_ref().filter(|l| l.attached.contains(&output.id)) {
                let _ = link.out.send(Response::Output {
                    id: output.id,
                    data: output.chunk.data,
                });
            }
        }
        EngineEvent::Changed(info) if info.status == SessionStatus::Exited => {
            let _ = sink_events.send(Event::Exited(info.id, info.exit_code));
        }
        _ => {}
    }));
    // Keystrokes go to the shells from one thread, in the order they came.
    let (input, input_rx) = std::sync::mpsc::channel::<(String, String)>();
    let writer = engine.clone();
    crate::threads::spawn("oluza-host-input", move || {
        while let Ok((id, data)) = input_rx.recv() {
            let _ = writer.write(&id, &data);
        }
    })
    .map_err(|e| e.to_string())?;
    let tray = if options.tray {
        let (stop, open) = (events.clone(), events.clone());
        Tray::start(
            Box::new(move || {
                let _ = stop.send(Event::StopAll);
            }),
            Box::new(move || {
                let _ = open.send(Event::Open);
            }),
        )
    } else {
        None
    };
    let mut language = String::from("en");
    let mut generation = 0u64;
    let mut had_session = false;
    let started = Instant::now();
    let mut ticker = tokio::time::interval(Duration::from_secs(1));
    let accept = |server: NamedPipeServer, events: mpsc::UnboundedSender<Event>| {
        tokio::spawn(async move {
            if server.connect().await.is_ok() {
                let _ = events.send(Event::Connected(server));
            }
        })
    };
    // One instance waits at a time; the next is made once it is taken.
    let mut waiting = accept(first, events.clone());
    // The attached window's connection, so its last frames go out before exit.
    let mut connection: Option<tokio::task::JoinHandle<()>> = None;
    loop {
        let event = tokio::select! {
            event = inbox.recv() => event,
            _ = ticker.tick() => {
                let empty = engine.list().is_empty();
                if empty && (had_session || started.elapsed() > options.idle) {
                    break;
                }
                continue;
            }
        };
        let Some(event) = event else { break };
        match event {
            Event::Connected(mut pipe) => {
                // The next window can connect while this one is checked.
                let next = private_pipe(name, &[&sid], false, false)
                    .map_err(|e| format!("Cannot create the session host pipe: {e}"))?;
                waiting = accept(next, events.clone());
                let mut pid = 0;
                // SAFETY: the handle is the connected pipe; `pid` is a valid out pointer.
                let known =
                    unsafe { GetNamedPipeClientProcessId(pipe.as_raw_handle() as _, &mut pid) }
                        != 0;
                if !known || verify_peer(pid).is_err() {
                    continue;
                }
                let hello = tokio::time::timeout(TIMEOUT, receive::<Request>(&mut pipe)).await;
                let Ok(Ok(Request::Hello {
                    version,
                    language: spoken,
                })) = hello
                else {
                    continue;
                };
                let pid = std::process::id();
                let answer = Response::Hello {
                    version: env!("CARGO_PKG_VERSION").into(),
                    pid,
                };
                if send(&mut pipe, &answer).await.is_err() || version != env!("CARGO_PKG_VERSION") {
                    continue;
                }
                language = spoken;
                generation += 1;
                let (out, mut outbox) = mpsc::unbounded_channel::<Response>();
                shared.lock().link = Some(Link {
                    generation,
                    out,
                    attached: HashSet::new(),
                });
                if let Some(tray) = &tray {
                    tray.hide();
                }
                let events = events.clone();
                let this = generation;
                connection = Some(tokio::spawn(async move {
                    let (mut reader, mut writer) = tokio::io::split(pipe);
                    let read = async {
                        while let Ok(request) = receive::<Request>(&mut reader).await {
                            if events.send(Event::Request(this, request)).is_err() {
                                return;
                            }
                        }
                    };
                    let write = async {
                        while let Some(response) = outbox.recv().await {
                            if send(&mut writer, &response).await.is_err() {
                                return;
                            }
                        }
                    };
                    tokio::select! { _ = read => {}, _ = write => {} }
                    let _ = events.send(Event::Disconnected(this));
                }));
            }
            Event::Disconnected(gone) => {
                let mut state = shared.lock();
                if state.link.as_ref().is_some_and(|l| l.generation == gone) {
                    state.link = None;
                    drop(state);
                    if let Some(tray) = &tray {
                        tray.show(engine.list().len(), &language);
                    }
                }
            }
            Event::Exited(id, code) => {
                {
                    let mut state = shared.lock();
                    state.rings.remove(&id);
                    if let Some(link) = state.link.as_mut() {
                        if link.attached.remove(&id) {
                            let _ = link.out.send(Response::Exited {
                                id: id.clone(),
                                code,
                            });
                        }
                    }
                }
                let owned = engine.clone();
                let _ = tokio::task::spawn_blocking(move || owned.close(&id)).await;
                let count = engine.list().len();
                if let Some(tray) = &tray {
                    if shared.lock().link.is_none() {
                        tray.show(count, &language);
                    }
                }
                if count == 0 {
                    break;
                }
            }
            Event::StopAll => {
                let owned = engine.clone();
                let _ = tokio::task::spawn_blocking(move || stop_all(&owned)).await;
            }
            Event::Open => {
                if let Ok(exe) = std::env::current_exe() {
                    let _ = std::process::Command::new(exe).spawn();
                }
            }
            Event::Request(from, request) => {
                if shared.lock().link.as_ref().map(|l| l.generation) != Some(from) {
                    continue;
                }
                match request {
                    Request::Hello { .. } => {}
                    Request::Language { language: spoken } => language = spoken,
                    Request::Input { id, data } => {
                        let _ = input.send((id, data));
                    }
                    Request::Resize { id, cols, rows } => {
                        let _ = engine.resize(&id, cols, rows);
                    }
                    Request::Call { call, request } => {
                        if matches!(request, Call::Start { .. }) {
                            had_session = true;
                        }
                        handle(&engine, &shared, from, call, request);
                    }
                }
            }
        }
    }
    waiting.abort();
    drop(tray);
    // Closing the link ends the window's queue; what is in it still goes out,
    // such as the exit of the session whose end brought the host here.
    shared.lock().link = None;
    if let Some(connection) = connection {
        let _ = tokio::time::timeout(Duration::from_secs(2), connection).await;
    }
    let _ = tokio::task::spawn_blocking(move || engine.shutdown()).await;
    Ok(Served::Finished)
}

fn stop_all(engine: &Engine) {
    for session in engine.list() {
        let _ = engine.stop(&session.id);
    }
}

/// Answers one call. Anything that can block runs on the blocking pool and
/// replies when done; the rest replies at once.
fn handle(engine: &Arc<Engine>, shared: &Arc<Mutex<Shared>>, from: u64, call: u64, request: Call) {
    match request {
        Call::List => {
            let sessions = engine.list().into_iter().map(hosted).collect();
            reply(shared, from, call, Reply::Sessions { sessions });
        }
        Call::Attach { id } => {
            if !engine.list().iter().any(|s| s.id == id) {
                reply(shared, from, call, failed("This pinned session has ended."));
                return;
            }
            let mut state = shared.lock();
            let Shared { rings, link } = &mut *state;
            let Some(link) = link.as_mut().filter(|l| l.generation == from) else {
                return;
            };
            let history: Vec<u8> = rings
                .get(&id)
                .map(|ring| ring.0.iter().copied().collect())
                .unwrap_or_default();
            for piece in history.chunks(CHUNK) {
                let _ = link.out.send(Response::Output {
                    id: id.clone(),
                    data: piece.to_vec(),
                });
            }
            link.attached.insert(id);
            let _ = link.out.send(Response::Reply {
                call,
                reply: Reply::Done,
            });
        }
        Call::Rename { id, name } => {
            let answer = match engine.rename(&id, &name) {
                Ok(_) => Reply::Done,
                Err(error) => failed(error.message),
            };
            reply(shared, from, call, answer);
        }
        Call::Start {
            shell,
            directory,
            name,
            launch,
        } => {
            let (engine, shared) = (engine.clone(), shared.clone());
            tokio::task::spawn_blocking(move || {
                let answer = launch_options(launch)
                    .and_then(|options| {
                        engine
                            .spawn_with(shell, &directory, None, None, Some(name), &options)
                            .map_err(|e| e.message)
                    })
                    .map(|session| Reply::Session {
                        session: hosted(session),
                    })
                    .unwrap_or_else(failed);
                reply(&shared, from, call, answer);
            });
        }
        Call::Stop { id } => {
            let (engine, shared) = (engine.clone(), shared.clone());
            tokio::task::spawn_blocking(move || {
                let answer = match engine.stop(&id) {
                    Ok(()) => Reply::Done,
                    Err(error) => failed(error.message),
                };
                reply(&shared, from, call, answer);
            });
        }
        Call::StopAll => {
            let (engine, shared) = (engine.clone(), shared.clone());
            tokio::task::spawn_blocking(move || {
                stop_all(&engine);
                reply(&shared, from, call, Reply::Done);
            });
        }
    }
}

#[cfg(test)]
pub(crate) fn ring_len_for_test(bytes: &[&[u8]]) -> usize {
    let mut ring = Ring::default();
    for piece in bytes {
        ring.push(piece);
    }
    ring.0.len()
}
