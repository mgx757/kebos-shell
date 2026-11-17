//! The host runs on a thread of the test process here: the peer checks pass,
//! because both ends are the same executable under the same account.
use super::{
    host::{ring_len_for_test, serve, Options, Served},
    pipe_name, same_account, same_elevation, Client, ConnectError, Launcher, SCROLLBACK,
};
use crate::{
    engine::{Engine, LaunchOptions},
    models::{SessionStatus, Shell},
    platform::{
        peer,
        pipe::{pipe_descriptor, private_pipe},
        tray::count_text,
    },
};
use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};
use tokio::net::windows::named_pipe::ClientOptions;

type Finished = mpsc::Receiver<Result<Served, String>>;

fn new_tag() -> String {
    format!("{:016x}", uuid::Uuid::new_v4().as_u128() as u64)
}

/// Starts a host thread for `tag` each time it is called, and counts the calls.
fn launcher(tag: &str, launches: Arc<AtomicUsize>, idle: Duration) -> (Launcher, Finished) {
    let (done, finished) = mpsc::channel();
    let name = pipe_name(tag).unwrap();
    let launch: Launcher = Box::new(move || {
        launches.fetch_add(1, Ordering::SeqCst);
        let (name, done) = (name.clone(), done.clone());
        std::thread::spawn(move || {
            let _ = done.send(serve(&name, Options { tray: false, idle }));
        });
        Ok(())
    });
    (launch, finished)
}

fn wait_for(what: &str, mut ready: impl FnMut() -> bool) {
    let started = Instant::now();
    while !ready() {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "timed out: {what}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn output_text(engine: &Engine, id: &str) -> String {
    let chunks = engine.output(id).map(|o| o.chunks).unwrap_or_default();
    String::from_utf8_lossy(
        &chunks
            .iter()
            .flat_map(|c| c.data.clone())
            .collect::<Vec<_>>(),
    )
    .into_owned()
}

#[test]
fn a_second_start_reuses_the_running_host() {
    let tag = new_tag();
    let launches = Arc::new(AtomicUsize::new(0));
    let (launch, finished) = launcher(&tag, launches.clone(), Duration::from_secs(2));
    let first = Client::connect(&tag, "en", Some(launch)).ok().unwrap();
    assert_eq!(launches.load(Ordering::SeqCst), 1);
    // Another window (or a second start) connects to the same host.
    let (again, _) = launcher(&tag, launches.clone(), Duration::from_secs(2));
    let second = Client::connect(&tag, "en", Some(again)).ok().unwrap();
    assert_eq!(launches.load(Ordering::SeqCst), 1);
    assert!(second.list().unwrap().is_empty());
    // A second host on the same name does nothing.
    let name = pipe_name(&tag).unwrap();
    let options = Options {
        tray: false,
        idle: Duration::from_secs(2),
    };
    assert_eq!(serve(&name, options), Ok(Served::AlreadyRunning));
    drop((first, second));
    // With no session ever started, it leaves after its idle time.
    let served = finished.recv_timeout(Duration::from_secs(20)).unwrap();
    assert_eq!(served, Ok(Served::Finished));
    assert!(matches!(
        Client::connect(&tag, "en", None),
        Err(ConnectError::NotRunning)
    ));
}

#[test]
fn the_pipe_refuses_another_account() {
    let (own, _) = peer::current_identity().unwrap();
    assert!(same_account(&own, &own.to_lowercase()).is_ok());
    assert!(same_account("S-1-5-21-1-2-3-1001", &own).is_err());
    assert!(pipe_name(&new_tag()).unwrap().contains(&own));
    assert!(pipe_name("not-hex").is_err());
    // A pipe whose ACL names another account (anonymous) refuses this token.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let _context = runtime.enter();
    let name = format!(r"\\.\pipe\OLUZA.Shell.Test.{}", uuid::Uuid::new_v4());
    let _server = private_pipe(&name, &["S-1-5-7"], true, false).unwrap();
    let refused = ClientOptions::new().open(&name).unwrap_err();
    assert_eq!(refused.raw_os_error(), Some(5), "{refused}");
    // The same code with this account's SID lets it in.
    let name = format!(r"\\.\pipe\OLUZA.Shell.Test.{}", uuid::Uuid::new_v4());
    let _server = private_pipe(&name, &[&own], true, false).unwrap();
    assert!(ClientOptions::new().open(&name).is_ok());
}

#[test]
fn an_elevated_pipe_refuses_unelevated_peers() {
    // The peer check: elevation must match in both directions.
    assert!(same_elevation(true, true).is_ok());
    assert!(same_elevation(false, false).is_ok());
    assert!(same_elevation(false, true).is_err());
    assert!(same_elevation(true, false).is_err());
    let (_, own_elevated) = peer::current_identity().unwrap();
    assert_eq!(own_elevated, crate::security::is_elevated());
    // The descriptor: an elevated creator labels the pipe high integrity, so
    // Windows refuses medium clients; an unelevated one adds no label.
    let sid = "S-1-5-21-1-2-3-1001";
    let high = pipe_descriptor(&[sid], true);
    assert_eq!(high, format!("D:P(A;;GA;;;{sid})S:(ML;;NW;;;HI)"));
    assert_eq!(
        pipe_descriptor(&[sid], false),
        format!("D:P(A;;GA;;;{sid})")
    );
    let text: Vec<u16> = high.encode_utf16().chain([0]).collect();
    let mut parsed = std::ptr::null_mut();
    // SAFETY: `text` is NUL-terminated; the result is freed right after.
    let ok = unsafe {
        windows_sys::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW(
            text.as_ptr(),
            1,
            &mut parsed,
            std::ptr::null_mut(),
        )
    };
    assert_ne!(ok, 0, "the elevated descriptor must parse");
    // SAFETY: allocated by the conversion above with LocalAlloc.
    unsafe { windows_sys::Win32::Foundation::LocalFree(parsed as _) };
}

#[test]
fn a_pinned_session_outlives_the_window_and_comes_back_with_its_scrollback() {
    let tag = new_tag();
    let (launch, finished) = launcher(&tag, Arc::default(), Duration::from_secs(30));
    let folder = std::env::temp_dir();
    let folder = folder.to_string_lossy();

    // The first window pins a session and prints something.
    let client = Client::connect(&tag, "en", Some(launch)).ok().unwrap();
    let window = Engine::new(Arc::new(|_| {}));
    let options = LaunchOptions::default();
    let session = window
        .spawn_hosted(
            &client,
            Shell::Cmd,
            &folder,
            Some("Pinned".into()),
            &options,
            None,
        )
        .unwrap();
    assert!(session.pinned && session.hosted);
    window.write(&session.id, "set /a 1234*1000\r").unwrap();
    wait_for("the first output", || {
        output_text(&window, &session.id).contains("1234000")
    });

    // The window closes: the session is let go of, not stopped.
    window.shutdown();
    drop((window, client));

    // The next window finds it running and gets its scrollback back.
    let client = Client::connect(&tag, "en", None).ok().unwrap();
    let running = client.list().unwrap();
    let found = running.iter().find(|s| s.id == session.id).unwrap().clone();
    assert_eq!(found.status, SessionStatus::Running);
    assert_eq!(found.name, "Pinned");
    let window = Engine::new(Arc::new(|_| {}));
    window.adopt_hosted(&client, found).unwrap();
    assert!(output_text(&window, &session.id).contains("1234000"));
    // It still takes input.
    window.write(&session.id, "set /a 4321*1000\r").unwrap();
    wait_for("output after reattaching", || {
        output_text(&window, &session.id).contains("4321000")
    });

    // Closing it ends the last pinned session, and with it the host.
    window.close(&session.id).unwrap();
    let served = finished.recv_timeout(Duration::from_secs(20)).unwrap();
    assert_eq!(served, Ok(Served::Finished));
}

#[test]
fn the_host_exits_when_the_last_pinned_session_ends() {
    let tag = new_tag();
    let (launch, finished) = launcher(&tag, Arc::default(), Duration::from_secs(30));
    let client = Client::connect(&tag, "en", Some(launch)).ok().unwrap();
    let window = Engine::new(Arc::new(|_| {}));
    let folder = std::env::temp_dir();
    let session = window
        .spawn_hosted(
            &client,
            Shell::Cmd,
            &folder.to_string_lossy(),
            None,
            &LaunchOptions::default(),
            None,
        )
        .unwrap();
    // The shell ends by itself, with the window still attached.
    window.write(&session.id, "exit 7\r").unwrap();
    let served = finished.recv_timeout(Duration::from_secs(20)).unwrap();
    assert_eq!(served, Ok(Served::Finished));
    wait_for("the exit to reach the window", || {
        window.list()[0].status == SessionStatus::Exited
    });
    assert_eq!(window.list()[0].exit_code, Some(7));
}

#[test]
fn scrollback_keeps_the_newest_two_mebibytes() {
    assert_eq!(ring_len_for_test(&[b"abc"]), 3);
    let big = vec![b'x'; SCROLLBACK - 10];
    assert_eq!(ring_len_for_test(&[&big, &[b'y'; 100]]), SCROLLBACK);
    let huge = vec![b'z'; SCROLLBACK + 5];
    assert_eq!(ring_len_for_test(&[b"old", &huge]), SCROLLBACK);
}

#[test]
fn the_tray_counts_sessions_in_both_languages() {
    assert_eq!(count_text(1, false), "1 pinned session running");
    assert_eq!(count_text(3, false), "3 pinned sessions running");
    assert_eq!(count_text(2, true), "جلستان مثبتتان قيد التشغيل");
    assert_eq!(count_text(4, true), "4 جلسات مثبتة قيد التشغيل");
}
