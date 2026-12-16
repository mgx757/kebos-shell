use super::*;
use crate::remote::{
    devices::{Device, Devices},
    pairing::{Outcome, Pairing, Refused},
    protocol::{parse, transcript, Body, Health, Message, Parsed, Tier, PRE_AUTH_MAX},
    session::PairOutcome,
};
use p256::ecdsa::{signature::Signer, Signature, SigningKey};
use rustls::{
    client::danger::{HandshakeSignatureValid, ServerCertVerifier},
    pki_types::{CertificateDer, ServerName, UnixTime},
    ClientConfig, DigitallySignedStruct, SignatureScheme,
};
use sha2::{Digest, Sha256};
use std::{net::SocketAddr, sync::atomic::AtomicU64};
use tokio::net::TcpStream;
use tokio_rustls::{client::TlsStream, TlsConnector};

const ID: &str = "00112233445566778899aabbccddeeff";
const TOKEN: &str = "AbCdEfGhIjKlMnOp-_12";

fn key() -> SigningKey {
    SigningKey::from_slice(&[5; 32]).unwrap()
}

fn public(key: &SigningKey) -> Vec<u8> {
    key.verifying_key().to_sec1_point(false).as_bytes().to_vec()
}

fn sign(key: &SigningKey, bytes: &[u8]) -> Vec<u8> {
    let signature: Signature = key.sign(bytes);
    signature.to_bytes().to_vec()
}

/// The app's side, with the parts a test needs to reach from outside.
struct App {
    devices: Devices,
    pairing: Arc<Mutex<Pairing>>,
    version: Arc<AtomicU64>,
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
            Outcome::Allowed => PairOutcome::Added("ffeeddccbbaa99887766554433221100".into()),
        }
    }
    fn snapshot_version(&self) -> u64 {
        self.version.load(Ordering::SeqCst)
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

/// A client that accepts only the certificate whose SHA-256 it was given, as the phone does.
#[derive(Debug)]
struct Pinned([u8; 32]);

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        if Sha256::digest(end_entity.as_ref()).as_slice() == self.0 {
            Ok(rustls::client::danger::ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::General("not the pinned certificate".into()))
        }
    }
    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("TLS 1.2 is not used".into()))
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let provider = rustls::crypto::ring::default_provider();
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &provider.signature_verification_algorithms,
        )
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        rustls::crypto::ring::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

struct Running {
    pairing: Arc<Mutex<Pairing>>,
    version: Arc<AtomicU64>,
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
    let host = App {
        devices,
        pairing: pairing.clone(),
        version: version.clone(),
    };
    let task = tokio::spawn(serve(listener, identity, host, "1.9.0", limits, receiver));
    Running {
        pairing,
        version,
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

async fn connect(running: &Running, pin: [u8; 32]) -> std::io::Result<TlsStream<TcpStream>> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Pinned(pin)))
        .with_no_client_auth();
    let tcp = TcpStream::connect(running.address).await?;
    TlsConnector::from(Arc::new(config))
        .connect(ServerName::try_from("kebos-shell").unwrap(), tcp)
        .await
}

async fn send(stream: &mut TlsStream<TcpStream>, message: Message) {
    stream.write_all(&encode(&message).unwrap()).await.unwrap();
}

/// The next message, or `None` when the connection ended.
async fn receive(stream: &mut TlsStream<TcpStream>) -> Option<Message> {
    let mut length = [0u8; 4];
    timeout(Duration::from_secs(5), stream.read_exact(&mut length))
        .await
        .ok()?
        .ok()?;
    let mut payload = vec![0u8; u32::from_le_bytes(length) as usize];
    timeout(Duration::from_secs(5), stream.read_exact(&mut payload))
        .await
        .ok()?
        .ok()?;
    match parse(&payload) {
        Parsed::Message(message) => Some(message),
        other => panic!("not a message: {other:?}"),
    }
}

async fn is_closed(stream: &mut TlsStream<TcpStream>) -> bool {
    let mut byte = [0u8; 1];
    matches!(
        timeout(Duration::from_secs(5), stream.read(&mut byte)).await,
        Ok(Ok(0) | Err(_))
    )
}

fn hello() -> Message {
    Message::new(
        1,
        Body::Hello {
            app: "ishell".into(),
            app_version: "1".into(),
            protocol: vec![1],
        },
    )
}

/// Hello, then the challenge, then an answer signed by `signer` over `pin`.
async fn log_in(
    stream: &mut TlsStream<TcpStream>,
    pin: [u8; 32],
    signer: &SigningKey,
) -> Vec<Message> {
    send(stream, hello()).await;
    assert!(matches!(
        receive(stream).await.unwrap().body,
        Body::Hello { .. }
    ));
    let Body::Challenge { nonce, connection } = receive(stream).await.unwrap().body else {
        panic!("no challenge");
    };
    let bytes = transcript::auth(&pin, &connection, &nonce, ID).unwrap();
    send(
        stream,
        Message::new(
            2,
            Body::Auth {
                device_id: ID.into(),
                signature: sign(signer, &bytes),
            },
        ),
    )
    .await;
    let mut out = vec![];
    while let Some(message) = receive(stream).await {
        let done = matches!(message.body, Body::Snapshot { .. } | Body::Error { .. });
        out.push(message);
        if done {
            break;
        }
    }
    out
}

#[tokio::test]
async fn a_known_phone_reaches_ready_over_tls_13_with_the_pinned_certificate() {
    let running = start(known_device(), Pairing::default(), Limits::default()).await;
    let mut stream = connect(&running, running.pin).await.unwrap();
    assert_eq!(
        stream.get_ref().1.protocol_version(),
        Some(rustls::ProtocolVersion::TLSv1_3)
    );
    let replies = log_in(&mut stream, running.pin, &key()).await;
    assert!(
        matches!(&replies[0].body, Body::Ready { device_id, tiers } if device_id == ID && tiers == &vec![Tier::Read])
    );
    assert!(matches!(replies[1].body, Body::Snapshot { .. }));
}

#[tokio::test]
async fn a_different_certificate_fails_the_phones_check() {
    let running = start(known_device(), Pairing::default(), Limits::default()).await;
    assert!(connect(&running, [0; 32]).await.is_err());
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
    let mut stream = connect(&running, running.pin).await.unwrap();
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
        let mut stream = connect(&running, running.pin).await.unwrap();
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
    let blocked = match connect(&running, running.pin).await {
        Err(_) => true,
        Ok(mut stream) => {
            send(&mut stream, hello()).await;
            receive(&mut stream).await.is_none()
        }
    };
    assert!(blocked);
}

#[tokio::test]
async fn a_new_phone_gets_a_code_waits_and_is_told_when_the_user_allows_it() {
    let mut pairing = Pairing::default();
    pairing.open(0, TOKEN.into());
    let running = start(Devices::default(), pairing, Limits::default()).await;
    let mut stream = connect(&running, running.pin).await.unwrap();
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
        held.push(connect(&running, running.pin).await.unwrap());
    }
    // The fifth is closed at once.
    let blocked = match connect(&running, running.pin).await {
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
    let mut again = connect(&running, running.pin).await.unwrap();
    send(&mut again, hello()).await;
    assert!(receive(&mut again).await.is_some());
}

#[tokio::test]
async fn a_new_snapshot_is_sent_when_the_apps_state_changes_and_not_before() {
    let running = start(known_device(), Pairing::default(), Limits::default()).await;
    let mut stream = connect(&running, running.pin).await.unwrap();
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
    let mut stream = connect(&running, running.pin).await.unwrap();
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
