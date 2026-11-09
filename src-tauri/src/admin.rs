//! Per-session elevation. The same executable runs a headless, UAC-elevated
//! ConPTY host. A private, local, SID-restricted pipe carries bounded frames.
//! Both peers verify live process handles, image paths and account identity.
use crate::{
    engine::{Engine, EngineEvent, LaunchOptions},
    error::{AppError, AppResult},
    models::{SessionInfo, SessionStatus, Shell},
};
use parking_lot::{Condvar, Mutex};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    ffi::OsStr,
    io,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::PathBuf,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::windows::named_pipe::{ClientOptions, NamedPipeServer, ServerOptions},
    sync::mpsc,
};
use windows_sys::Win32::{
    Foundation::{GetLastError, LocalFree, HANDLE},
    Security::{
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
        },
        GetTokenInformation, TokenElevation, TokenUser, SECURITY_ATTRIBUTES, TOKEN_ELEVATION,
        TOKEN_QUERY, TOKEN_USER,
    },
    System::{
        Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
        Pipes::{GetNamedPipeClientProcessId, GetNamedPipeServerProcessId},
        Threading::{
            GetCurrentProcess, GetProcessId, OpenProcess, OpenProcessToken,
            QueryFullProcessImageNameW, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION,
            PROCESS_SYNCHRONIZE,
        },
    },
    UI::Shell::{
        ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS,
        SHELLEXECUTEINFOW,
    },
};

pub(crate) const MAX_FRAME: usize = 2 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
enum Request {
    Init {
        nonce: String,
        shell: Shell,
        directory: String,
        load_profile: bool,
    },
    Input {
        data: String,
    },
    Resize {
        cols: u16,
        rows: u16,
    },
    Stop,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
enum Response {
    Hello { nonce: String, version: String },
    Ready { session: SessionInfo },
    Output { data: Vec<u8> },
    Exited { code: Option<u32> },
    Error { message: String },
}

pub enum RemoteEvent {
    Output(Vec<u8>),
    Exited(Option<u32>),
    Error(String),
}

pub struct RemoteControl {
    sender: mpsc::Sender<Request>,
    finished: Arc<(Mutex<bool>, Condvar)>,
}

impl crate::engine::RemoteSession for RemoteControl {
    fn write(&self, data: &str) -> Result<(), String> {
        RemoteControl::write(self, data)
    }
    fn resize(&self, cols: u16, rows: u16) -> Result<(), String> {
        RemoteControl::resize(self, cols, rows)
    }
    fn stop(&self) -> Result<(), String> {
        RemoteControl::stop(self)
    }
}

impl RemoteControl {
    fn send(&self, request: Request) -> Result<(), String> {
        self.sender
            .try_send(request)
            .map_err(|e| format!("Elevated session connection is unavailable: {e}"))
    }
    pub fn write(&self, data: &str) -> Result<(), String> {
        self.send(Request::Input { data: data.into() })
    }
    pub fn resize(&self, cols: u16, rows: u16) -> Result<(), String> {
        self.send(Request::Resize { cols, rows })
    }
    pub fn stop(&self) -> Result<(), String> {
        let (mutex, changed) = &*self.finished;
        if *mutex.lock() {
            return Ok(());
        }
        self.send(Request::Stop)?;
        let mut done = mutex.lock();
        changed.wait_while_for(&mut done, |done| !*done, Duration::from_secs(12));
        if !*done {
            return Err(
                "The elevated host has not confirmed shutdown. Try closing the session again."
                    .into(),
            );
        }
        Ok(())
    }
}

pub(crate) fn wide(value: impl AsRef<OsStr>) -> Vec<u16> {
    value.as_ref().encode_wide().chain(Some(0)).collect()
}
pub(crate) fn last_error(context: &str) -> String {
    format!("{context}: {}", io::Error::last_os_error())
}
pub(crate) fn raw(handle: &OwnedHandle) -> HANDLE {
    handle.as_raw_handle() as HANDLE
}

pub(crate) fn process_handle(pid: u32) -> Result<OwnedHandle, String> {
    let handle = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        )
    };
    if handle.is_null() {
        return Err(last_error("Cannot verify peer process"));
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(handle as _) })
}

pub(crate) fn process_identity(process: HANDLE) -> Result<(String, bool), String> {
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
            return Err(last_error("Cannot verify process token"));
        }
        let token = OwnedHandle::from_raw_handle(token as _);
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut length = 0;
        if GetTokenInformation(
            raw(&token),
            TokenElevation,
            &mut elevation as *mut _ as _,
            std::mem::size_of_val(&elevation) as u32,
            &mut length,
        ) == 0
        {
            return Err(last_error("Cannot verify token elevation"));
        }
        GetTokenInformation(raw(&token), TokenUser, std::ptr::null_mut(), 0, &mut length);
        if length == 0 {
            return Err(last_error("Cannot read token identity"));
        }
        // usize backing provides the alignment required by TOKEN_USER.
        let mut storage = vec![0usize; (length as usize).div_ceil(std::mem::size_of::<usize>())];
        if GetTokenInformation(
            raw(&token),
            TokenUser,
            storage.as_mut_ptr() as _,
            length,
            &mut length,
        ) == 0
        {
            return Err(last_error("Cannot read token identity"));
        }
        let user = &*(storage.as_ptr() as *const TOKEN_USER);
        let mut sid = std::ptr::null_mut();
        if ConvertSidToStringSidW(user.User.Sid, &mut sid) == 0 {
            return Err(last_error("Cannot read account SID"));
        }
        let mut count = 0;
        while *sid.add(count) != 0 {
            count += 1;
        }
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(sid, count));
        LocalFree(sid as _);
        Ok((text, elevation.TokenIsElevated != 0))
    }
}

pub(crate) fn verify_image(process: HANDLE) -> Result<(), String> {
    let mut buffer = vec![0u16; 32768];
    let mut size = buffer.len() as u32;
    if unsafe { QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut size) } == 0 {
        return Err(last_error("Cannot verify peer executable"));
    }
    let image = PathBuf::from(String::from_utf16_lossy(&buffer[..size as usize]));
    let expected = std::fs::canonicalize(std::env::current_exe().map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let image = std::fs::canonicalize(image).map_err(|e| e.to_string())?;
    if !image
        .to_string_lossy()
        .eq_ignore_ascii_case(&expected.to_string_lossy())
    {
        return Err("The elevation peer is not the OLUZA Shell executable.".into());
    }
    Ok(())
}

/// A local pipe that only the listed accounts (SIDs, or aliases like `SY`) can
/// open, refusing remote clients. `first` fails if the name is already taken;
/// `single` allows no second instance of the name.
pub(crate) fn private_pipe(
    name: &str,
    allowed: &[&str],
    first: bool,
    single: bool,
) -> io::Result<NamedPipeServer> {
    let aces: String = allowed
        .iter()
        .map(|sid| format!("(A;;GA;;;{sid})"))
        .collect();
    let descriptor = wide(format!("D:P{aces}"));
    let mut security_descriptor = std::ptr::null_mut();
    // SAFETY: `descriptor` is NUL-terminated and outlives the call; the returned
    // descriptor is freed below once the pipe has copied it.
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            descriptor.as_ptr(),
            1,
            &mut security_descriptor,
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: security_descriptor,
        bInheritHandle: 0,
    };
    // SAFETY: `attributes` points at a valid descriptor for the whole call.
    let mut options = ServerOptions::new();
    if single {
        options.max_instances(1);
    }
    let server = unsafe {
        options
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .create_with_security_attributes_raw(name, &attributes as *const _ as _)
    };
    unsafe { LocalFree(security_descriptor as _) };
    server
}

pub(crate) async fn send<T: Serialize>(
    writer: &mut (impl AsyncWrite + Unpin),
    message: &T,
) -> Result<(), String> {
    let bytes = serde_json::to_vec(message).map_err(|e| e.to_string())?;
    if bytes.len() > MAX_FRAME {
        return Err("Elevation message exceeds its size limit.".into());
    }
    writer
        .write_u32_le(bytes.len() as u32)
        .await
        .map_err(|e| e.to_string())?;
    writer.write_all(&bytes).await.map_err(|e| e.to_string())?;
    writer.flush().await.map_err(|e| e.to_string())
}

/// One frame: a little-endian length, then that much JSON. A parse error is not
/// passed on, because serde quotes the text it refused and this can be keystrokes.
pub(crate) async fn receive<T: DeserializeOwned>(
    reader: &mut (impl AsyncRead + Unpin),
) -> AppResult<T> {
    let broken = |e: io::Error| AppError::io(format!("The elevation pipe failed: {e}"));
    let length = reader.read_u32_le().await.map_err(broken)? as usize;
    if length == 0 || length > MAX_FRAME {
        return Err(AppError::invalid("Invalid elevation message size."));
    }
    let mut bytes = vec![0u8; length];
    reader.read_exact(&mut bytes).await.map_err(broken)?;
    serde_json::from_slice(&bytes).map_err(|_| AppError::invalid("Invalid elevation message."))
}

fn launch_uac(nonce: &str) -> Result<OwnedHandle, String> {
    struct Com(bool);
    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }
    let _com =
        Com(unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) } >= 0);
    let executable = wide(std::env::current_exe().map_err(|e| e.to_string())?);
    let arguments = wide(format!(
        "--oluza-elevated-broker {nonce} {}",
        std::process::id()
    ));
    let verb = wide("runas");
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI;
    info.lpVerb = verb.as_ptr();
    info.lpFile = executable.as_ptr();
    info.lpParameters = arguments.as_ptr();
    info.nShow = 0;
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        if unsafe { GetLastError() } == 1223 {
            return Err(
                "Administrator session cancelled in Windows UAC. No session was created.".into(),
            );
        }
        return Err(last_error(
            "Windows could not start the elevated terminal host",
        ));
    }
    if info.hProcess.is_null() {
        return Err("Windows did not return an elevated process handle.".into());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(info.hProcess as _) })
}

pub fn start(
    shell: Shell,
    directory: String,
    options: LaunchOptions,
    on_event: Arc<dyn Fn(RemoteEvent) + Send + Sync>,
) -> Result<(SessionInfo, RemoteControl), String> {
    let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);
    let (requests_tx, mut requests_rx) = mpsc::channel(32);
    let finished = Arc::new((Mutex::new(false), Condvar::new()));
    let completion = finished.clone();
    let connection = thread::Builder::new().name("oluza-elevated-connection".into());
    let started = connection.spawn(move || {
        let run = || -> Result<(), String> {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())?;
            runtime.block_on(async {
                let nonce = uuid::Uuid::new_v4().to_string();
                let pipe_name = format!(r"\\.\pipe\OLUZA.Shell.{nonce}");
                let (sid, _) = process_identity(unsafe { GetCurrentProcess() })?;
                let mut server = private_pipe(&pipe_name, &[&sid, "SY"], true, true).map_err(|e| format!("Cannot create private elevation pipe: {e}"))?;
                let broker = launch_uac(&nonce)?;
                tokio::time::timeout(TIMEOUT, server.connect()).await.map_err(|_| "Elevated host did not connect after UAC approval.")?.map_err(|e| e.to_string())?;
                let mut client_pid = 0;
                if unsafe { GetNamedPipeClientProcessId(server.as_raw_handle() as _, &mut client_pid) } == 0 || client_pid != unsafe { GetProcessId(raw(&broker)) } { return Err("Elevation pipe client did not match the process approved by Windows.".into()); }
                if unsafe { WaitForSingleObject(raw(&broker), 0) } != 258 { return Err("The elevated host has already exited.".into()); }
                verify_image(raw(&broker))?;
                let (peer_sid, elevated) = process_identity(raw(&broker))?;
                if peer_sid != sid || !elevated { return Err("Windows did not grant administrator privileges to this account. Use the same Windows account for UAC.".into()); }
                match tokio::time::timeout(TIMEOUT, receive::<Response>(&mut server)).await.map_err(|_| "Elevation handshake timed out.")?? {
                    Response::Hello { nonce: peer_nonce, version } if nonce == peer_nonce && version == env!("CARGO_PKG_VERSION") => {},
                    _ => return Err("Invalid elevation handshake.".into()),
                }
                send(&mut server, &Request::Init { nonce, shell, directory, load_profile: options.load_profile }).await?;
                let info = match tokio::time::timeout(TIMEOUT, receive::<Response>(&mut server)).await.map_err(|_| "Elevated shell startup timed out.")?? {
                    Response::Ready { session } => session,
                    Response::Error { message } => return Err(message),
                    _ => return Err("Elevated host did not confirm a terminal process.".into()),
                };
                let shell_handle = process_handle(info.pid.ok_or("Elevated shell has no process ID.")?)?;
                let (shell_sid, shell_elevated) = process_identity(raw(&shell_handle))?;
                if !shell_elevated || shell_sid != sid { return Err("The shell process did not receive the verified administrator token.".into()); }
                if ready_tx.send(Ok(info)).is_err() { return Ok(()); }
                let (mut reader, mut writer) = tokio::io::split(server);
                // Independent pumps keep reads progressing while a large paste
                // is blocked on writing. Framed reads are cancelled only when
                // the connection itself is being discarded.
                let read_output = async {
                    loop {
                        match receive::<Response>(&mut reader).await? {
                            Response::Output { data } => on_event(RemoteEvent::Output(data)),
                            Response::Exited { code } => { on_event(RemoteEvent::Exited(code)); return Ok::<(), String>(()); },
                            Response::Error { message } => on_event(RemoteEvent::Error(message)),
                            _ => return Err("Unexpected message from elevated terminal host.".into()),
                        }
                    }
                };
                let write_input = async {
                    while let Some(request) = requests_rx.recv().await { send(&mut writer, &request).await?; }
                    Err::<(), String>("Elevated session owner disconnected.".into())
                };
                tokio::select! { result = read_output => result, result = write_input => result }
            })
        };
        let outcome = crate::threads::catch("the elevated session connection", || {
            if let Err(error) = run() {
                let _ = ready_tx.send(Err(error.clone()));
                on_event(RemoteEvent::Error(error));
            }
        });
        if outcome.is_err() {
            on_event(RemoteEvent::Error(
                "internal error in the elevated session connection".into(),
            ));
        }
        on_event(RemoteEvent::Exited(None));
        let (mutex, changed) = &*completion;
        *mutex.lock() = true;
        changed.notify_all();
    });
    started.map_err(|e| format!("Cannot start the elevated session connection: {e}"))?;
    let info = ready_rx
        .recv()
        .map_err(|_| "Elevated host disconnected during startup.")??;
    Ok((
        info,
        RemoteControl {
            sender: requests_tx,
            finished,
        },
    ))
}

pub fn run_if_requested() -> Option<i32> {
    let args: Vec<_> = std::env::args().collect();
    if args.get(1).map(String::as_str) != Some("--oluza-elevated-broker") {
        return None;
    }
    let run = || -> Result<(), String> {
        if args.len() != 4 || uuid::Uuid::parse_str(&args[2]).is_err() {
            return Err("Invalid elevated host arguments.".into());
        }
        if !crate::security::is_elevated() {
            return Err("The terminal host requires Windows UAC elevation.".into());
        }
        let parent_pid = args[3].parse::<u32>().map_err(|e| e.to_string())?;
        let parent = process_handle(parent_pid)?;
        verify_image(raw(&parent))?;
        let (sid, _) = process_identity(unsafe { GetCurrentProcess() })?;
        if process_identity(raw(&parent))?.0 != sid {
            return Err("The terminal host and parent must use the same Windows account.".into());
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        runtime.block_on(async {
            let pipe_name = format!(r"\\.\pipe\OLUZA.Shell.{}", args[2]);
            // Tokio's client defaults to SECURITY_IDENTIFICATION, preventing
            // the medium-integrity server from impersonating this admin token.
            let mut pipe = ClientOptions::new().open(&pipe_name).map_err(|e| e.to_string())?;
            let mut server_pid = 0;
            if unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle() as _, &mut server_pid) } == 0 || server_pid != parent_pid || unsafe { WaitForSingleObject(raw(&parent), 0) } != 258 { return Err("The elevation pipe does not belong to the live parent process.".into()); }
            send(&mut pipe, &Response::Hello { nonce: args[2].clone(), version: env!("CARGO_PKG_VERSION").into() }).await?;
            let (shell, directory, options) = match tokio::time::timeout(TIMEOUT, receive::<Request>(&mut pipe)).await.map_err(|_| "Parent handshake timed out.")?? {
                Request::Init { nonce, shell, directory, load_profile } if nonce == args[2] => (shell, directory, LaunchOptions { load_profile, ..LaunchOptions::default() }),
                _ => return Err("Invalid parent handshake.".into()),
            };
            let (events_tx, mut events_rx) = mpsc::channel(64);
            let engine = Engine::elevated(Arc::new(move |event| { let _ = events_tx.blocking_send(event); }));
            let owned_engine = engine.clone();
            let session = tokio::task::spawn_blocking(move || owned_engine.spawn_with(shell, &directory, None, None, None, &options)).await.map_err(|e| e.to_string())?;
            let session = match session {
                Ok(session) => session,
                Err(error) => { let message = error.message; send(&mut pipe, &Response::Error { message: message.clone() }).await?; return Err(message); }
            };
            // Every exit path after spawn must clean up the elevated process tree.
            let result = async {
                send(&mut pipe, &Response::Ready { session: session.clone() }).await?;
                let (mut reader, mut writer) = tokio::io::split(pipe);
                let (input_tx, mut input_rx) = mpsc::channel::<String>(32);
                let stopping_at = Mutex::new(None::<Instant>);
                let read_commands = async {
                    loop {
                        match receive::<Request>(&mut reader).await? {
                            Request::Input { data } => input_tx.try_send(data).map_err(|_| "Elevated terminal input queue is full.".to_string())?,
                            Request::Resize { cols, rows } => {
                                let owned = engine.clone(); let id = session.id.clone();
                                tokio::task::spawn_blocking(move || owned.resize(&id, cols, rows)).await.map_err(|e| e.to_string())??;
                            }
                            Request::Stop => {
                                *stopping_at.lock() = Some(Instant::now());
                                let owned = engine.clone(); let id = session.id.clone();
                                tokio::task::spawn_blocking(move || owned.stop(&id)).await.map_err(|e| e.to_string())??;
                            }
                            Request::Init { .. } => return Err::<(), String>("Session was already initialized.".into()),
                        }
                    }
                };
                let write_terminal = async {
                    while let Some(data) = input_rx.recv().await {
                        let owned = engine.clone(); let id = session.id.clone();
                        tokio::task::spawn_blocking(move || owned.write(&id, &data)).await.map_err(|e| e.to_string())??;
                    }
                    Err::<(), String>("Terminal input stream disconnected.".into())
                };
                let write_output = async {
                    while let Some(event) = events_rx.recv().await {
                        match event {
                            EngineEvent::Output(event) => send(&mut writer, &Response::Output { data: event.chunk.data }).await?,
                            EngineEvent::Changed(info) if info.status == SessionStatus::Exited => {
                                send(&mut writer, &Response::Exited { code: info.exit_code }).await?;
                                return Ok::<(), String>(());
                            }
                            _ => {},
                        }
                    }
                    Err::<(), String>("Terminal event stream disconnected.".into())
                };
                let watch_parent = async {
                    let mut interval = tokio::time::interval(Duration::from_millis(250));
                    loop {
                        interval.tick().await;
                        if unsafe { WaitForSingleObject(raw(&parent), 0) } != 258 { return Err::<(), String>("Parent process exited.".into()); }
                        if stopping_at.lock().is_some_and(|at| at.elapsed() > Duration::from_secs(8)) { return Err("Terminal shutdown timed out.".into()); }
                    }
                };
                tokio::select! { result = read_commands => result, result = write_terminal => result, result = write_output => result, result = watch_parent => result }
            }.await;
            // Drop receiver first to release a reader thread applying backpressure.
            drop(events_rx);
            tokio::task::spawn_blocking(move || engine.shutdown()).await.map_err(|e| e.to_string())?;
            result
        })
    };
    Some(if run().is_ok() { 0 } else { 1 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        error::ErrorCode,
        proptest_support::{any_json, damaged},
    };
    use proptest::{collection::vec, prelude::*};
    #[test]
    fn bounded_frames_roundtrip_and_reject_oversized_lengths() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let (mut writer, mut reader) = tokio::io::duplex(4096);
            send(&mut writer, &Request::Input { data: "مرحبا\r".into() }).await.unwrap();
            assert!(matches!(receive::<Request>(&mut reader).await.unwrap(), Request::Input { data } if data == "مرحبا\r"));
            writer.write_u32_le(MAX_FRAME as u32 + 1).await.unwrap();
            assert!(receive::<Request>(&mut reader).await.is_err());
        });
    }
    #[test]
    fn frames_are_refused_with_the_right_code() {
        assert_eq!(decoded::<Request>(&[]).err().unwrap().code, ErrorCode::Io);
        assert_eq!(
            decoded::<Request>(&framed(b"")).err().unwrap().code,
            ErrorCode::InvalidInput
        );
        assert_eq!(
            decoded::<Request>(&framed(b"{}")).err().unwrap().code,
            ErrorCode::InvalidInput
        );
        // The body of a refused frame stays out of the message.
        let secret = br#"{"type":"input","data":"hunter2","extra":"hunter2"}"#;
        let error = decoded::<Request>(&framed(secret)).err().unwrap();
        assert!(!error.message.contains("hunter2"));
    }

    fn decoded<T: DeserializeOwned>(mut bytes: &[u8]) -> AppResult<T> {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(receive(&mut bytes))
    }

    fn framed(body: &[u8]) -> Vec<u8> {
        let mut frame = (body.len() as u32).to_le_bytes().to_vec();
        frame.extend_from_slice(body);
        frame
    }

    fn check<T>(decoded: AppResult<T>) -> Result<(), TestCaseError> {
        if let Err(error) = decoded {
            prop_assert!(matches!(
                error.code,
                ErrorCode::InvalidInput | ErrorCode::Io
            ));
        }
        Ok(())
    }

    proptest! {
        #![proptest_config(crate::proptest_support::config())]

        #[test]
        fn any_bytes_are_a_frame_or_an_app_error(bytes in vec(any::<u8>(), 0..1024)) {
            check(decoded::<Request>(&bytes))?;
            check(decoded::<Response>(&bytes))?;
        }

        #[test]
        fn any_length_is_refused_or_read_within_the_limit(
            length in prop_oneof![any::<u32>(), 0u32..128],
            body in vec(any::<u8>(), 0..64),
        ) {
            let mut frame = length.to_le_bytes().to_vec();
            frame.extend_from_slice(&body);
            check(decoded::<Request>(&frame))?;
            if length as usize > MAX_FRAME || length as usize > body.len() {
                prop_assert!(decoded::<Request>(&frame).is_err());
            }
        }

        #[test]
        fn any_json_in_a_whole_frame_decodes_safely(value in any_json()) {
            let body = serde_json::to_vec(&value).unwrap();
            check(decoded::<Request>(&framed(&body)))?;
            check(decoded::<Response>(&framed(&body)))?;
        }

        #[test]
        fn a_damaged_message_decodes_safely(body in damaged(serde_json::json!({
            "type": "init",
            "nonce": "x",
            "shell": "cmd",
            "directory": "C:\\",
            "load_profile": false
        }))) {
            check(decoded::<Request>(&framed(&body)))?;
        }

        #[test]
        fn input_survives_a_round_trip(data in "\\PC{0,256}") {
            let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
            let received = runtime.block_on(async {
                let (mut writer, mut reader) = tokio::io::duplex(64 * 1024);
                send(&mut writer, &Request::Input { data: data.clone() }).await.unwrap();
                receive::<Request>(&mut reader).await
            });
            let same = matches!(received, Ok(Request::Input { data: back }) if back == data);
            prop_assert!(same);
        }
    }

    #[test]
    fn current_process_identity_matches_windows_elevation_check() {
        let (sid, elevated) = process_identity(unsafe { GetCurrentProcess() }).unwrap();
        assert!(sid.starts_with("S-1-"));
        assert_eq!(elevated, crate::security::is_elevated());
    }
}
