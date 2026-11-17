use super::*;
use crate::{
    mcp::{frame::MAX_FRAME, tools::tests::Fake},
    pinned::verify_peer,
    platform::pipe::private_pipe,
};
use tokio::{io::AsyncWriteExt, net::windows::named_pipe::ClientOptions};

fn new_tag() -> String {
    format!("{:016x}", uuid::Uuid::new_v4().as_u128() as u64)
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

fn mcp(tag: &str) -> Arc<Mcp> {
    Mcp::new(Arc::new(Fake), Arc::default(), Arc::default(), tag.into())
}

#[test]
fn the_name_holds_the_session_the_sid_and_the_data_folder() {
    let (sid, _) = peer::current_identity().unwrap();
    let tag = new_tag();
    let name = pipe_name(&tag).unwrap();
    assert!(name.starts_with(r"\\.\pipe\OLUZA.Shell.Mcp."));
    assert!(name.contains(&sid) && name.ends_with(&tag));
    assert!(pipe_name("not-hex").is_err());
}

#[test]
fn with_the_setting_off_there_is_no_pipe() {
    let runtime = runtime();
    let _context = runtime.enter();
    let tag = new_tag();
    let name = pipe_name(&tag).unwrap();
    let mcp = mcp(&tag);
    mcp.set_enabled(false);
    assert!(!mcp.running());
    let missing = ClientOptions::new().open(&name).unwrap_err();
    assert_eq!(missing.raw_os_error(), Some(2), "{missing}");

    mcp.set_enabled(true);
    // The pipe is made by another thread; give it a moment. The first client
    // that connects is kept: dropping it and opening again at once races the
    // thread that makes the next instance.
    let started = Instant::now();
    let client = loop {
        match ClientOptions::new().open(&name) {
            Ok(client) => break Some(client),
            Err(_) if started.elapsed() < Duration::from_secs(5) => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(_) => break None,
        }
    };
    assert!(mcp.running());
    assert!(client.is_some());
    drop(client);

    mcp.set_enabled(false);
    let gone = ClientOptions::new().open(&name).unwrap_err();
    assert_eq!(gone.raw_os_error(), Some(2), "{gone}");
}

#[test]
fn a_pipe_that_names_another_account_refuses_this_one() {
    let runtime = runtime();
    let _context = runtime.enter();
    let name = format!(r"\\.\pipe\OLUZA.Shell.Test.{}", uuid::Uuid::new_v4());
    let _server = private_pipe(&name, &["S-1-5-7"], true, false).unwrap();
    let refused = ClientOptions::new().open(&name).unwrap_err();
    assert_eq!(refused.raw_os_error(), Some(5), "{refused}");
}

#[test]
fn a_program_that_is_not_this_executable_is_refused() {
    let mut other = std::process::Command::new("cmd")
        .args(["/c", "ping -n 6 127.0.0.1 > nul"])
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let refused = verify_peer(other.id());
    let _ = other.kill();
    let _ = other.wait();
    assert!(refused.is_err());
    // This process is accepted.
    assert!(verify_peer(std::process::id()).is_ok());
}

/// Serves `Fake` on a fresh name until the returned notifier is used.
fn start(runtime: &tokio::runtime::Runtime) -> (String, Arc<Notify>, Arc<Audit>) {
    let name = pipe_name(&new_tag()).unwrap();
    let stop = Arc::new(Notify::new());
    let audit = Arc::new(Audit::default());
    let (n, s, a) = (name.clone(), stop.clone(), audit.clone());
    runtime.spawn(async move {
        let _ = serve(&n, Arc::new(Fake), a, s).await;
    });
    (name, stop, audit)
}

async fn open(name: &str) -> NamedPipeClient {
    for _ in 0..100 {
        if let Ok(pipe) = ClientOptions::new().open(name) {
            return pipe;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the pipe never opened");
}

use tokio::net::windows::named_pipe::NamedPipeClient;

async fn hello(pipe: &mut NamedPipeClient) {
    let request = Request::Hello {
        version: env!("CARGO_PKG_VERSION").into(),
    };
    send(pipe, &request).await.unwrap();
    let answer: Response = receive(pipe).await.unwrap();
    assert!(matches!(answer, Response::Hello { .. }));
}

#[test]
fn a_call_is_answered_and_recorded_without_its_text() {
    let runtime = runtime();
    let (name, stop, audit) = start(&runtime);
    runtime.block_on(async {
        let mut pipe = open(&name).await;
        hello(&mut pipe).await;
        let call = Request::Call {
            id: 1,
            tool: "list_sessions".into(),
            args: serde_json::Value::Null,
        };
        send(&mut pipe, &call).await.unwrap();
        let Response::Reply { id, outcome } = receive(&mut pipe).await.unwrap() else {
            panic!("no reply");
        };
        assert_eq!(id, 1);
        let Outcome::Done { text } = outcome else {
            panic!("refused");
        };
        assert!(text.contains("\"user\"") && !text.contains("admin"));
    });
    let recent = audit.recent();
    assert_eq!(recent[0].tool, "list_sessions");
    assert!(recent[0].allowed);
    stop.notify_one();
}

#[test]
fn a_frame_over_the_cap_ends_the_connection() {
    let runtime = runtime();
    let (name, stop, _) = start(&runtime);
    runtime.block_on(async {
        let mut pipe = open(&name).await;
        hello(&mut pipe).await;
        pipe.write_u32_le(MAX_FRAME as u32 + 1).await.unwrap();
        pipe.flush().await.unwrap();
        let next = tokio::time::timeout(Duration::from_secs(5), receive::<Response>(&mut pipe))
            .await
            .unwrap();
        assert_eq!(next.unwrap_err(), FrameError::Closed);
    });
    stop.notify_one();
}

#[test]
fn a_second_bridge_from_the_same_process_is_refused() {
    let runtime = runtime();
    let (name, stop, _) = start(&runtime);
    runtime.block_on(async {
        let mut first = open(&name).await;
        hello(&mut first).await;
        let mut second = open(&name).await;
        let request = Request::Hello {
            version: env!("CARGO_PKG_VERSION").into(),
        };
        let _ = send(&mut second, &request).await;
        let answer = tokio::time::timeout(Duration::from_secs(5), receive::<Response>(&mut second))
            .await
            .unwrap();
        assert!(answer.is_err());
    });
    stop.notify_one();
}

#[test]
fn more_than_twenty_calls_a_second_are_refused() {
    let runtime = runtime();
    let (name, stop, audit) = start(&runtime);
    runtime.block_on(async {
        let mut pipe = open(&name).await;
        hello(&mut pipe).await;
        let mut refused = 0;
        for id in 0..40 {
            let call = Request::Call {
                id,
                tool: "list_ports".into(),
                args: serde_json::Value::Null,
            };
            send(&mut pipe, &call).await.unwrap();
            if let Response::Reply {
                outcome: Outcome::Failed { .. },
                ..
            } = receive(&mut pipe).await.unwrap()
            {
                refused += 1;
            }
        }
        assert!(refused > 0, "no call was refused");
    });
    assert!(audit.recent().iter().any(|entry| !entry.allowed));
    stop.notify_one();
}
