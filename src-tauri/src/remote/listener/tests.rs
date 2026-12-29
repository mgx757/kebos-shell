use super::*;
use crate::remote::testing::*;
use crate::remote::{
    devices::{Device, Devices},
    pairing::{Outcome, Pairing, Refused},
    protocol::{
        transcript, Approval, Body, Event, Health, LogInfo, Message, ProjectState, Tier, WireCode,
        PRE_AUTH_MAX,
    },
    session::{PairOutcome, ProjectAction},
};
use p256::ecdsa::SigningKey;
use std::{net::SocketAddr, sync::atomic::AtomicU64};
use tokio::net::TcpStream;

/// A project whose actions take two seconds.
const SLOW: &str = "p-slow";

/// A session's output: (sequence number, bytes) per chunk.
type Chunks = Arc<Mutex<Vec<(u64, Vec<u8>)>>>;

#[derive(Clone)]
struct App {
    devices: Devices,
    pairing: Arc<Mutex<Pairing>>,
    version: Arc<AtomicU64>,
    /// Output of session `s1`: (sequence number, bytes).
    output: Chunks,
    /// What was typed into `s1`, and the sizes it was given.
    typed: Arc<Mutex<Vec<u8>>>,
    sizes: Arc<Mutex<Vec<(u16, u16)>>>,
}

impl Host for App {
    fn device(&self, id: &str) -> Option<Device> {
        self.devices.find(id).cloned()
    }
    fn touch(&mut self, _: &str) {}
    fn offer_pairing(
        &mut self,
        token: &str,
        key: &[u8],
        name: &str,
    ) -> Result<(u64, String), Refused> {
        self.pairing
            .lock()
            .offer(
                0,
                token,
                "ffeeddccbbaa99887766554433221100",
                key,
                name,
                "042917".into(),
            )
            .map(|t| (t, "042917".into()))
    }
    fn pairing_outcome(&mut self, ticket: u64) -> PairOutcome {
        match self.pairing.lock().outcome(0, ticket) {
            Outcome::Waiting => PairOutcome::Waiting,
            Outcome::Refused => PairOutcome::Refused,
            Outcome::Allowed(id) => PairOutcome::Added(id),
        }
    }
    fn snapshot_version(&self) -> u64 {
        self.version.load(Ordering::SeqCst)
    }
    fn last_alert(&self) -> u64 {
        0
    }
    fn alerts_since(&self, _: u64) -> Vec<(u64, Event)> {
        vec![]
    }
    fn output_start(&self, session_id: &str, _: usize) -> Option<u64> {
        (session_id == "s1").then_some(0)
    }
    fn output_since(&self, session_id: &str, after: u64, _: usize) -> Option<(u64, Vec<u8>)> {
        if session_id != "s1" {
            return None;
        }
        let chunks = self.output.lock();
        let next = chunks.iter().find(|c| c.0 > after);
        Some(next.map_or((after, Vec::new()), |c| (c.0, c.1.clone())))
    }
    fn write_input(&mut self, session_id: &str, data: &[u8]) -> Result<(), WireCode> {
        if session_id != "s1" {
            return Err(WireCode::NotFound);
        }
        self.typed.lock().extend_from_slice(data);
        Ok(())
    }
    fn typing_opened(&mut self, _device_id: &str) {}
    fn resize(&mut self, session_id: &str, cols: u16, rows: u16) -> Result<(), WireCode> {
        if session_id != "s1" {
            return Err(WireCode::NotFound);
        }
        self.sizes.lock().push((cols, rows));
        Ok(())
    }
    fn create_session(&mut self, _device_id: &str) -> Result<String, WireCode> {
        Err(WireCode::PermissionDenied)
    }
    fn close_session(&mut self, _device_id: &str, _session_id: &str) -> Result<(), WireCode> {
        Err(WireCode::NotFound)
    }
    fn project_action(
        &mut self,
        _device_id: &str,
        project_id: &str,
        _action: ProjectAction,
    ) -> Result<ProjectState, WireCode> {
        if project_id != SLOW {
            return Err(WireCode::NotFound);
        }
        // As stopping a real process can.
        std::thread::sleep(Duration::from_secs(2));
        Ok(ProjectState::Starting)
    }
    fn list_logs(&self, _project_id: &str) -> Result<Vec<LogInfo>, WireCode> {
        Err(WireCode::NotFound)
    }
    fn read_log(
        &self,
        _project_id: &str,
        _log_id: &str,
        _offset: u64,
        _length: usize,
    ) -> Result<(Vec<u8>, bool), WireCode> {
        Err(WireCode::NotFound)
    }
    fn approval(&self) -> Option<Approval> {
        None
    }
    fn answer_approval(&mut self, _: &str, _: &str, _: bool) -> Result<(), WireCode> {
        Err(WireCode::NotFound)
    }
    fn snapshot(&self) -> Body {
        Body::Snapshot {
            projects: vec![],
            sessions: vec![],
            ports: vec![],
            health: Health {
                app_memory_mb: self.version.load(Ordering::SeqCst) as u32,
                cpu_percent: 0,
                memory_used_percent: 0,
            },
        }
    }
}

struct Running {
    pairing: Arc<Mutex<Pairing>>,
    version: Arc<AtomicU64>,
    output: Chunks,
    typed: Arc<Mutex<Vec<u8>>>,
    sizes: Arc<Mutex<Vec<(u16, u16)>>>,
    address: SocketAddr,
    pin: [u8; 32],
    stop: watch::Sender<bool>,
    task: tokio::task::JoinHandle<Option<()>>,
}

async fn start(devices: Devices, pairing: Pairing, limits: Limits) -> Running {
    let identity = Identity::generate().unwrap();
    let pin = identity.sha256();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (stop, receiver) = watch::channel(false);
    let pairing = Arc::new(Mutex::new(pairing));
    let version = Arc::new(AtomicU64::new(1));
    let output = Arc::new(Mutex::new(Vec::new()));
    let typed = Arc::new(Mutex::new(Vec::new()));
    let sizes = Arc::new(Mutex::new(Vec::new()));
    let host = App {
        devices,
        pairing: pairing.clone(),
        version: version.clone(),
        output: output.clone(),
        typed: typed.clone(),
        sizes: sizes.clone(),
    };
    let task = tokio::spawn(serve(listener, identity, host, "1.9.0", limits, receiver));
    Running {
        pairing,
        version,
        output,
        typed,
        sizes,
        address,
        pin,
        stop,
        task,
    }
}

fn known_device() -> Devices {
    let mut devices = Devices::default();
    assert!(devices.add(ID, "iPhone", &public(&key()), 1).is_some());
    devices
}

fn watching_device() -> Devices {
    let mut devices = known_device();
    assert!(devices.set_tiers(ID, &[Tier::Read, Tier::Terminal]));
    devices
}

#[tokio::test]
async fn a_known_phone_reaches_ready_over_tls_13_with_the_pinned_certificate() {
    let running = start(known_device(), Pairing::default(), Limits::default()).await;
    let mut stream = connect(running.address, running.pin).await.unwrap();
    assert_eq!(
        stream.get_ref().1.protocol_version(),
        Some(rustls::ProtocolVersion::TLSv1_3)
    );
    let replies = log_in(&mut stream, running.pin, &key()).await;
    assert!(
        matches!(&replies[0].body, Body::Ready { device_id, tiers, .. } if device_id == ID && tiers == &vec![Tier::Read])
    );
    assert!(matches!(replies[1].body, Body::Snapshot { .. }));
}

#[tokio::test]
async fn output_of_a_watched_session_reaches_the_phone_over_tls_and_stops_at_the_window() {
    let running = start(watching_device(), Pairing::default(), Limits::default()).await;
    running.output.lock().push((1, b"hello\r\n".to_vec()));
    let mut stream = connect(running.address, running.pin).await.unwrap();
    log_in(&mut stream, running.pin, &key()).await;
    send(
        &mut stream,
        Message::new(
            7,
            Body::OutputAttach {
                session_id: "s1".into(),
                from_seq: None,
            },
        ),
    )
    .await;
    let first = receive(&mut stream).await.unwrap();
    assert!(
        matches!(&first.body, Body::Output { session_id, seq: 1, data } if session_id == "s1" && data == b"hello\r\n"),
        "{first:?}"
    );
    // New output follows within a moment, without a request.
    running.output.lock().push((2, b"$ ".to_vec()));
    let next = receive(&mut stream).await.unwrap();
    assert!(
        matches!(&next.body, Body::Output { seq: 2, .. }),
        "{next:?}"
    );
    // A session the phone may not see is refused, and the connection stays up.
    send(
        &mut stream,
        Message::new(
            8,
            Body::OutputAttach {
                session_id: "admin".into(),
                from_seq: None,
            },
        ),
    )
    .await;
    let refused = receive(&mut stream).await.unwrap();
    assert!(matches!(
        refused.body,
        Body::Error {
            code: crate::remote::protocol::WireCode::NotFound,
            ..
        }
    ));
}

fn writing_device() -> Devices {
    let mut devices = known_device();
    assert!(devices.set_tiers(ID, &[Tier::Read, Tier::Terminal, Tier::TerminalWrite]));
    devices
}

#[tokio::test]
async fn a_signed_open_lets_the_phone_type_and_resize_over_tls() {
    let running = start(writing_device(), Pairing::default(), Limits::default()).await;
    let mut stream = connect(running.address, running.pin).await.unwrap();
    let (_, label) = log_in_labelled(&mut stream, running.pin, &key()).await;
    let attach = Body::OutputAttach {
        session_id: "s1".into(),
        from_seq: None,
    };
    send(&mut stream, Message::new(3, attach)).await;
    // Typing before a signature opens the window is refused, and nothing is typed.
    let early = Body::InputWrite {
        session_id: "s1".into(),
        data: b"ls\r".to_vec(),
    };
    send(&mut stream, Message::new(4, early)).await;
    let refused = receive(&mut stream).await.unwrap();
    assert!(matches!(
        refused.body,
        Body::Error {
            code: WireCode::PermissionDenied,
            ..
        }
    ));
    assert!(running.typed.lock().is_empty());
    // The signature covers this device, this connection, the counter and the session.
    let bytes = transcript::action(ID, &label, 1, transcript::Action::InputOpen, &["s1"]).unwrap();
    let open = Body::InputOpen {
        session_id: "s1".into(),
        counter: 1,
        signature: sign(&key(), &bytes),
    };
    send(&mut stream, Message::new(5, open)).await;
    let window = receive(&mut stream).await.unwrap();
    assert!(
        matches!(&window.body, Body::InputWindow { session_id, seconds: 300 } if session_id == "s1"),
        "{window:?}"
    );
    let typing = Body::InputWrite {
        session_id: "s1".into(),
        data: b"ls\r".to_vec(),
    };
    send(&mut stream, Message::new(6, typing)).await;
    let size = Body::Resize {
        session_id: "s1".into(),
        cols: 48,
        rows: 20,
    };
    send(&mut stream, Message::new(7, size)).await;
    // A ping after them: its pong proves both were handled first.
    send(&mut stream, Message::new(8, Body::Ping {})).await;
    let pong = receive(&mut stream).await.unwrap();
    assert!(matches!(pong.body, Body::Pong {}), "{pong:?}");
    assert_eq!(running.typed.lock().as_slice(), b"ls\r");
    assert_eq!(running.sizes.lock().as_slice(), &[(48, 20)]);
}

#[tokio::test]
async fn a_different_certificate_fails_the_phones_check() {
    let running = start(known_device(), Pairing::default(), Limits::default()).await;
    assert!(connect(running.address, [0; 32]).await.is_err());
}

#[tokio::test]
async fn a_plain_connection_without_tls_gets_nothing_and_is_dropped() {
    let running = start(known_device(), Pairing::default(), Limits::default()).await;
    let mut tcp = TcpStream::connect(running.address).await.unwrap();
    tcp.write_all(b"GET / HTTP/1.1\r\n\r\n").await.unwrap();
    let mut buffer = [0u8; 64];
    let read = timeout(Duration::from_secs(5), tcp.read(&mut buffer))
        .await
        .unwrap();
    // A TLS alert or nothing; never an HTTP answer.
    assert!(!buffer.starts_with(b"HTTP"), "{read:?}");
}

#[tokio::test]
async fn a_frame_over_4_kib_before_authentication_ends_the_connection() {
    let running = start(known_device(), Pairing::default(), Limits::default()).await;
    let mut stream = connect(running.address, running.pin).await.unwrap();
    stream
        .write_all(&((PRE_AUTH_MAX + 1) as u32).to_le_bytes())
        .await
        .unwrap();
    assert!(is_closed(&mut stream).await);
}

#[tokio::test]
async fn a_wrong_signature_is_refused_and_three_of_them_block_the_address() {
    let running = start(known_device(), Pairing::default(), Limits::default()).await;
    for _ in 0..3 {
        let mut stream = connect(running.address, running.pin).await.unwrap();
        let replies = log_in(
            &mut stream,
            running.pin,
            &SigningKey::from_slice(&[6; 32]).unwrap(),
        )
        .await;
        assert!(
            matches!(&replies[0].body, Body::Error { code, .. } if *code == crate::remote::protocol::WireCode::AuthFailed)
        );
        assert!(is_closed(&mut stream).await);
    }
    // Blocked: the connection is closed before TLS starts, so even the right key gets nowhere.
    let blocked = match connect(running.address, running.pin).await {
        Err(_) => true,
        Ok(mut stream) => {
            send(&mut stream, hello()).await;
            receive(&mut stream).await.is_none()
        }
    };
    assert!(blocked);
}

#[tokio::test]
async fn attempts_dropped_before_tls_finishes_do_not_block_a_phone() {
    let running = start(known_device(), Pairing::default(), Limits::default()).await;
    for _ in 0..5 {
        drop(TcpStream::connect(running.address).await.unwrap());
        // Each is handled before the next, so none waits for a free place.
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let mut stream = connect(running.address, running.pin).await.unwrap();
    let replies = log_in(&mut stream, running.pin, &key()).await;
    assert!(matches!(replies[0].body, Body::Ready { .. }));
}

#[tokio::test]
async fn a_login_clears_the_failures_before_it() {
    let running = start(known_device(), Pairing::default(), Limits::default()).await;
    let wrong = SigningKey::from_slice(&[6; 32]).unwrap();
    // Four failures in all, but never three without a login between them.
    for _ in 0..2 {
        for _ in 0..2 {
            let mut stream = connect(running.address, running.pin).await.unwrap();
            log_in(&mut stream, running.pin, &wrong).await;
            assert!(is_closed(&mut stream).await);
        }
        let mut stream = connect(running.address, running.pin).await.unwrap();
        let replies = log_in(&mut stream, running.pin, &key()).await;
        assert!(matches!(replies[0].body, Body::Ready { .. }));
    }
}

#[tokio::test]
async fn a_new_phone_gets_a_code_waits_and_is_told_when_the_user_allows_it() {
    let mut pairing = Pairing::default();
    pairing.open(0, TOKEN.into());
    let running = start(Devices::default(), pairing, Limits::default()).await;
    let mut stream = connect(running.address, running.pin).await.unwrap();
    send(&mut stream, hello()).await;
    receive(&mut stream).await.unwrap();
    let Body::Challenge { connection, .. } = receive(&mut stream).await.unwrap().body else {
        panic!("no challenge");
    };
    let new_key = SigningKey::from_slice(&[7; 32]).unwrap();
    let public_key = public(&new_key);
    let bytes = transcript::pair(&running.pin, &connection, TOKEN, &public_key).unwrap();
    send(
        &mut stream,
        Message::new(
            3,
            Body::Pair {
                token: TOKEN.into(),
                public_key,
                device_name: "New".into(),
                signature: sign(&new_key, &bytes),
            },
        ),
    )
    .await;
    assert_eq!(
        receive(&mut stream).await.unwrap().body,
        Body::PairPending {
            code: "042917".into()
        }
    );
    assert_eq!(
        running.pairing.lock().request(0).map(|r| r.code.clone()),
        Some("042917".to_owned())
    );
    // The user hasn't pressed Allow: the phone waits.
    assert!(timeout(Duration::from_millis(600), receive(&mut stream))
        .await
        .is_err());
    assert!(running.pairing.lock().allow(0).is_some());
    let told = receive(&mut stream).await.unwrap();
    assert_eq!(told.id, 3);
    assert!(
        matches!(told.body, Body::Paired { ref device_id } if device_id == "ffeeddccbbaa99887766554433221100")
    );
    assert!(is_closed(&mut stream).await);
}

#[tokio::test]
async fn only_four_connections_may_wait_unauthenticated() {
    let running = start(known_device(), Pairing::default(), Limits::default()).await;
    let mut held = vec![];
    for _ in 0..4 {
        held.push(connect(running.address, running.pin).await.unwrap());
    }
    // The fifth is closed at once.
    let blocked = match connect(running.address, running.pin).await {
        Err(_) => true,
        Ok(mut stream) => {
            send(&mut stream, hello()).await;
            receive(&mut stream).await.is_none()
        }
    };
    assert!(blocked);
    // After one of the four authenticates, a place is free.
    let mut first = held.remove(0);
    log_in(&mut first, running.pin, &key()).await;
    let mut again = connect(running.address, running.pin).await.unwrap();
    send(&mut again, hello()).await;
    assert!(receive(&mut again).await.is_some());
}

#[tokio::test]
async fn a_new_snapshot_is_sent_when_the_apps_state_changes_and_not_before() {
    let running = start(known_device(), Pairing::default(), Limits::default()).await;
    let mut stream = connect(running.address, running.pin).await.unwrap();
    log_in(&mut stream, running.pin, &key()).await;
    assert!(timeout(Duration::from_millis(700), receive(&mut stream))
        .await
        .is_err());
    running.version.store(2, Ordering::SeqCst);
    let pushed = receive(&mut stream).await.unwrap();
    assert_eq!(pushed.id, 0);
    assert!(matches!(
        pushed.body,
        Body::Snapshot {
            health: Health {
                app_memory_mb: 2,
                ..
            },
            ..
        }
    ));
}

#[tokio::test]
async fn stopping_closes_the_socket_and_every_connection() {
    let running = start(known_device(), Pairing::default(), Limits::default()).await;
    let mut stream = connect(running.address, running.pin).await.unwrap();
    log_in(&mut stream, running.pin, &key()).await;
    running.stop.send(true).unwrap();
    timeout(Duration::from_secs(5), running.task)
        .await
        .unwrap()
        .unwrap();
    assert!(is_closed(&mut stream).await);
    assert!(TcpStream::connect(running.address).await.is_err());
}

#[test]
fn only_this_machine_private_link_local_and_vpn_addresses_may_connect() {
    for ip in [
        "127.0.0.1",
        "10.1.2.3",
        "172.16.0.1",
        "172.31.255.255",
        "192.168.1.20",
        "169.254.3.4",
        "100.64.0.1",
        "100.127.255.255",
        "::1",
        "fd12::1",
        "fe80::1",
        "::ffff:192.168.1.5",
    ] {
        assert!(allowed_peer(ip.parse().unwrap()), "{ip}");
    }
    for ip in [
        "8.8.8.8",
        "172.32.0.1",
        "100.63.255.255",
        "100.128.0.1",
        "192.169.0.1",
        "2001:4860:4860::8888",
        "::ffff:8.8.8.8",
        "0.0.0.0",
    ] {
        assert!(!allowed_peer(ip.parse().unwrap()), "{ip}");
    }
}

#[test]
fn a_blocked_address_is_free_again_after_the_time_and_the_table_stays_small() {
    let limits = Limits {
        failures: 2,
        block_for: Duration::from_secs(60),
        ..Limits::default()
    };
    let mut list = Blocklist::default();
    let (ip, t0) = ("10.0.0.1".parse().unwrap(), Instant::now());
    list.failed(ip, t0, &limits);
    assert!(!list.blocked(ip, t0));
    list.failed(ip, t0, &limits);
    assert!(list.blocked(ip, t0 + Duration::from_secs(59)));
    assert!(!list.blocked(ip, t0 + Duration::from_secs(61)));
    for n in 0..3000u32 {
        list.failed(IpAddr::V4(Ipv4Addr::from(0x0a00_0000 + n)), t0, &limits);
    }
    assert!(list.seen.len() <= 1100);
}

#[test]
fn the_certificate_is_kept_across_a_restart_and_its_key_is_never_printed() {
    let first = Identity::generate().unwrap();
    let kept = Identity::from_der(first.cert_der().to_vec(), first.key_der().to_vec());
    assert_eq!(kept.sha256(), first.sha256());
    assert!(kept.server_config().is_some());
    assert!(!format!("{first:?}").contains(&format!("{:?}", first.key_der())));
    assert_ne!(Identity::generate().unwrap().sha256(), first.sha256());
    // A key that doesn't belong to the certificate makes no working server.
    let other = Identity::generate().unwrap();
    let mismatched = Identity::from_der(first.cert_der().to_vec(), other.key_der().to_vec());
    assert!(mismatched.server_config().is_none());
}

// One thread runs the listener here, so work on it would hold up everyone.
#[tokio::test]
async fn a_slow_project_action_holds_up_no_other_phone() {
    let mut devices = known_device();
    assert!(devices.set_tiers(ID, &[Tier::Read, Tier::Actions]));
    let running = start(devices, Pairing::default(), Limits::default()).await;
    let mut slow = connect(running.address, running.pin).await.unwrap();
    let (_, label) = log_in_labelled(&mut slow, running.pin, &key()).await;
    let mut other = connect(running.address, running.pin).await.unwrap();
    log_in(&mut other, running.pin, &key()).await;

    let bytes =
        transcript::action(ID, &label, 1, transcript::Action::ProjectStart, &[SLOW]).unwrap();
    let action = Body::ProjectStart {
        project_id: SLOW.into(),
        counter: 1,
        signature: sign(&key(), &bytes),
    };
    let asked = Instant::now();
    send(&mut slow, Message::new(9, action)).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    send(&mut other, Message::new(10, Body::Ping {})).await;
    assert_eq!(receive(&mut other).await.unwrap().body, Body::Pong {});
    assert!(asked.elapsed() < Duration::from_secs(1));

    assert!(matches!(
        receive(&mut slow).await.unwrap().body,
        Body::Event { .. }
    ));
    assert!(asked.elapsed() >= Duration::from_secs(2));
}
