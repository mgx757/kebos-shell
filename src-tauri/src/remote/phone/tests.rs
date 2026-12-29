use super::*;
use crate::remote::{
    protocol::{transcript, Health, Message},
    testing::*,
};
use p256::ecdsa::SigningKey;
use std::{
    net::SocketAddr,
    sync::atomic::{AtomicU64, Ordering},
};
use tokio::net::TcpStream;

/// Seals by flipping every byte: enough to tell sealed from plain.
struct Flip;

impl Seal for Flip {
    fn seal(&self, data: &[u8], entropy: &[u8]) -> io::Result<Vec<u8>> {
        Ok(data.iter().chain(entropy).map(|b| !b).collect())
    }
    fn unseal(&self, data: &[u8], entropy: &[u8]) -> io::Result<Vec<u8>> {
        let cut = data
            .len()
            .checked_sub(entropy.len())
            .ok_or_else(|| io::Error::other("short"))?;
        Ok(data[..cut].iter().map(|b| !b).collect())
    }
}

struct Fixed(AtomicU64);

impl Snapshots for Fixed {
    fn snapshot(&self) -> Body {
        Body::Snapshot {
            projects: vec![],
            sessions: vec![],
            ports: vec![],
            health: Health {
                app_memory_mb: 7,
                cpu_percent: 1,
                memory_used_percent: 2,
            },
        }
    }
    fn version(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
    fn output_start(&self, _: &str, _: usize) -> Option<u64> {
        None
    }
    fn output_since(&self, _: &str, _: u64, _: usize) -> Option<(u64, Vec<u8>)> {
        None
    }
    fn write_input(&self, _: &str, _: &[u8]) -> Result<(), WireCode> {
        Err(WireCode::NotFound)
    }
    fn resize(&self, _: &str, _: u16, _: u16) -> Result<(), WireCode> {
        Err(WireCode::NotFound)
    }
}

fn folder() -> PathBuf {
    let path = std::env::temp_dir().join(format!("oluza-phone-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn phone_in(folder: &Path) -> Phone {
    Phone::open(
        folder,
        Arc::new(Flip),
        Arc::new(Fixed(AtomicU64::new(1))),
        Handle::current(),
        "1.9.0",
    )
}

fn free_port() -> u16 {
    StdListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn address(port: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], port))
}

fn pin_of(phone: &Phone) -> [u8; 32] {
    let text = phone.status().fingerprint.unwrap();
    let bytes = crate::remote::devices::hex_decode(&text).unwrap();
    bytes.try_into().unwrap()
}

/// What a phone does with the QR code: connect and offer its key with the token.
async fn pair_over_the_network(
    phone: &Phone,
    port: u16,
    name: &str,
    key: &SigningKey,
) -> Vec<Message> {
    let invite = phone.open_pairing().unwrap();
    let payload: serde_json::Value = serde_json::from_str(&invite.payload).unwrap();
    assert_eq!(payload["port"], port);
    let pin = pin_of(phone);
    assert_eq!(payload["certSha256"], hex_encode(&pin));
    let token = payload["token"].as_str().unwrap().to_owned();
    let mut stream = connect(address(port), pin).await.unwrap();
    send(&mut stream, hello()).await;
    receive(&mut stream).await.unwrap();
    let Body::Challenge { connection, .. } = receive(&mut stream).await.unwrap().body else {
        panic!("no challenge");
    };
    let public_key = public(key);
    let bytes = transcript::pair(&pin, &connection, &token, &public_key).unwrap();
    send(
        &mut stream,
        Message::new(
            3,
            Body::Pair {
                token,
                public_key,
                device_name: name.into(),
                signature: sign(key, &bytes),
            },
        ),
    )
    .await;
    let pending = receive(&mut stream).await.unwrap();
    assert!(matches!(pending.body, Body::PairPending { .. }));
    // The user sees the same name and code on the PC, then presses Allow.
    let seen = phone.status().request.unwrap();
    assert_eq!(seen.name, name);
    assert!(matches!(&pending.body, Body::PairPending { code } if *code == seen.code));
    phone.allow().unwrap();
    let mut out = vec![pending];
    while let Some(message) = receive(&mut stream).await {
        out.push(message);
    }
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn with_phone_access_off_nothing_listens() {
    let dir = folder();
    let phone = phone_in(&dir);
    let port = free_port();
    assert!(!phone.status().running);
    assert!(TcpStream::connect(address(port)).await.is_err());
    assert!(phone.open_pairing().is_err());
    // Nothing was made on disk either: no certificate until it is turned on.
    assert!(!dir.join(IDENTITY_FILE).exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn turning_it_on_listens_and_turning_it_off_closes_the_port_and_connections() {
    let dir = folder();
    let phone = phone_in(&dir);
    let port = free_port();
    phone.set_enabled(true, port).unwrap();
    let status = phone.status();
    assert!(status.running && status.port == Some(port));
    let mut stream = connect(address(port), pin_of(&phone)).await.unwrap();
    send(&mut stream, hello()).await;
    assert!(receive(&mut stream).await.is_some());
    phone.set_enabled(false, port).unwrap();
    assert!(is_closed(&mut stream).await);
    assert!(!phone.status().running);
    assert!(TcpStream::connect(address(port)).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_certificate_comes_back_after_off_and_on_and_after_a_restart() {
    let dir = folder();
    let port = free_port();
    let first = {
        let phone = phone_in(&dir);
        phone.set_enabled(true, port).unwrap();
        let pin = pin_of(&phone);
        phone.set_enabled(false, port).unwrap();
        phone.set_enabled(true, port).unwrap();
        assert_eq!(pin_of(&phone), pin);
        pin
    };
    // The file holds the key sealed, never in the clear.
    let kept = std::fs::read(dir.join(IDENTITY_FILE)).unwrap();
    let again = phone_in(&dir);
    again.set_enabled(true, port).unwrap();
    assert_eq!(pin_of(&again), first);
    assert_eq!(std::fs::read(dir.join(IDENTITY_FILE)).unwrap(), kept);
    let plain = Flip.unseal(&kept, ENTROPY).unwrap();
    assert!(!kept.windows(32).any(|w| w == &plain[4..36]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_certificate_that_cannot_be_opened_is_replaced() {
    let dir = folder();
    std::fs::write(dir.join(IDENTITY_FILE), b"damaged").unwrap();
    let phone = phone_in(&dir);
    phone.set_enabled(true, free_port()).unwrap();
    assert!(phone.status().fingerprint.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_port_in_use_is_reported() {
    let dir = folder();
    let busy = StdListener::bind(("0.0.0.0", 0)).unwrap();
    let port = busy.local_addr().unwrap().port();
    let phone = phone_in(&dir);
    let error = phone.set_enabled(true, port).unwrap_err();
    assert!(error.contains("in use"), "{error}");
    assert!(!phone.status().running);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_pairs_with_the_qr_code_and_allow_then_logs_in_and_can_be_revoked() {
    let dir = folder();
    let phone = phone_in(&dir);
    let port = free_port();
    phone.set_enabled(true, port).unwrap();
    // Pairing works from the QR code, and Allow is what adds the phone.
    let key = key();
    let told = pair_over_the_network(&phone, port, "My iPhone", &key).await;
    let Body::Paired { device_id } = &told.last().unwrap().body else {
        panic!("not told it was paired: {told:?}");
    };
    let device_id = device_id.clone();
    let status = phone.status();
    assert_eq!(status.devices.len(), 1);
    assert_eq!(status.devices[0].name, "My iPhone");
    assert_eq!(status.devices[0].tiers, vec![Tier::Read]);
    assert!(status.request.is_none());
    // devices.json holds it, with the public key only.
    let file = std::fs::read_to_string(dir.join(DEVICES_FILE)).unwrap();
    assert!(file.contains(&device_id) && file.contains(&hex_encode(&public(&key))));

    // A second connection logs in with the key it paired with.
    let pin = pin_of(&phone);
    let mut stream = connect(address(port), pin).await.unwrap();
    send(&mut stream, hello()).await;
    receive(&mut stream).await.unwrap();
    let Body::Challenge { nonce, connection } = receive(&mut stream).await.unwrap().body else {
        panic!("no challenge");
    };
    let bytes = transcript::auth(&pin, &connection, &nonce, &device_id).unwrap();
    send(
        &mut stream,
        Message::new(
            2,
            Body::Auth {
                device_id: device_id.clone(),
                signature: sign(&key, &bytes),
            },
        ),
    )
    .await;
    let ready = receive(&mut stream).await.unwrap();
    assert!(matches!(ready.body, Body::Ready { .. }));
    assert!(matches!(
        receive(&mut stream).await.unwrap().body,
        Body::Snapshot { .. }
    ));
    assert!(phone.status().devices[0].last_seen.is_some());

    // Revoking ends that connection and removes the phone from the file.
    assert_eq!(phone.revoke(&device_id), Ok(true));
    assert!(is_closed(&mut stream).await);
    assert!(phone.status().devices.is_empty());
    assert!(!std::fs::read_to_string(dir.join(DEVICES_FILE))
        .unwrap()
        .contains(&device_id));
    assert_eq!(phone.revoke(&device_id), Ok(false));
}

#[tokio::test(flavor = "multi_thread")]
async fn paired_phones_survive_a_restart() {
    let dir = folder();
    let port = free_port();
    let phone = phone_in(&dir);
    phone.set_enabled(true, port).unwrap();
    pair_over_the_network(&phone, port, "Kept", &key()).await;
    drop(phone);
    let again = phone_in(&dir);
    assert_eq!(again.status().devices.len(), 1);
    assert_eq!(again.status().devices[0].name, "Kept");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_the_user_denies_is_not_added() {
    let dir = folder();
    let phone = phone_in(&dir);
    let port = free_port();
    phone.set_enabled(true, port).unwrap();
    let invite = phone.open_pairing().unwrap();
    let token = serde_json::from_str::<serde_json::Value>(&invite.payload).unwrap()["token"]
        .as_str()
        .unwrap()
        .to_owned();
    let pin = pin_of(&phone);
    let mut stream = connect(address(port), pin).await.unwrap();
    send(&mut stream, hello()).await;
    receive(&mut stream).await.unwrap();
    let Body::Challenge { connection, .. } = receive(&mut stream).await.unwrap().body else {
        panic!("no challenge");
    };
    let key = key();
    let public_key = public(&key);
    let bytes = transcript::pair(&pin, &connection, &token, &public_key).unwrap();
    send(
        &mut stream,
        Message::new(
            3,
            Body::Pair {
                token,
                public_key,
                device_name: "Nope".into(),
                signature: sign(&key, &bytes),
            },
        ),
    )
    .await;
    receive(&mut stream).await.unwrap();
    phone.deny();
    let told = receive(&mut stream).await.unwrap();
    assert!(
        matches!(told.body, Body::Error { code, .. } if code == crate::remote::protocol::WireCode::PermissionDenied)
    );
    assert!(phone.status().devices.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_invite_carries_what_the_phone_needs_and_a_qr_code() {
    let dir = folder();
    let phone = phone_in(&dir);
    let port = free_port();
    phone.set_enabled(true, port).unwrap();
    let invite = phone.open_pairing().unwrap();
    let payload: serde_json::Value = serde_json::from_str(&invite.payload).unwrap();
    assert_eq!(payload["v"], 1);
    assert_eq!(payload["port"], port);
    let token = payload["token"].as_str().unwrap();
    assert!((16..=64).contains(&token.len()));
    assert!(token.bytes().all(|b| b.is_ascii_alphanumeric()));
    assert!(invite.svg.contains("<svg"));
    assert_eq!(phone.status().pairing_until, Some(invite.until));
    phone.close_pairing();
    assert_eq!(phone.status().pairing_until, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_devices_file_from_a_newer_app_is_kept_and_blocks_pairing() {
    let dir = folder();
    let newer = r#"{"schemaVersion":3,"devices":[]}"#;
    std::fs::write(dir.join(DEVICES_FILE), newer).unwrap();
    let phone = phone_in(&dir);
    phone.set_enabled(true, free_port()).unwrap();
    assert!(phone.status().devices_locked);
    assert!(phone.open_pairing().is_err());
    assert!(phone.revoke("anything") == Ok(false));
    assert_eq!(
        std::fs::read_to_string(dir.join(DEVICES_FILE)).unwrap(),
        newer
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn typing_is_a_separate_setting_that_needs_watching_and_survives_a_restart() {
    let dir = folder();
    let port = free_port();
    let phone = phone_in(&dir);
    phone.set_enabled(true, port).unwrap();
    pair_over_the_network(&phone, port, "Typist", &key()).await;
    let id = phone.status().devices[0].id.clone();
    // Off to begin with, and not allowed before the terminals are shown.
    assert!(!phone.status().devices[0]
        .tiers
        .contains(&Tier::TerminalWrite));
    assert!(phone.set_terminal_write(&id, true).is_err());
    assert!(phone.set_terminal_view(&id, true).unwrap());
    assert!(phone.set_terminal_write(&id, true).unwrap());
    let tiers = phone.status().devices[0].tiers.clone();
    assert!(tiers.contains(&Tier::Terminal) && tiers.contains(&Tier::TerminalWrite));
    // It is kept on disk.
    drop(phone);
    let again = phone_in(&dir);
    assert!(again.status().devices[0]
        .tiers
        .contains(&Tier::TerminalWrite));
    // Turning only typing off keeps watching; turning watching off takes both.
    assert!(again.set_terminal_write(&id, false).unwrap());
    let tiers = again.status().devices[0].tiers.clone();
    assert!(tiers.contains(&Tier::Terminal) && !tiers.contains(&Tier::TerminalWrite));
    assert!(again.set_terminal_write(&id, true).unwrap());
    assert!(again.set_terminal_view(&id, false).unwrap());
    assert!(!again.status().devices[0]
        .tiers
        .contains(&Tier::TerminalWrite));
    assert!(!again.set_terminal_write("not-a-phone", true).unwrap());
}

/// Keeps what was announced; every request succeeds.
#[derive(Default)]
struct Told(Mutex<Vec<String>>);

impl Snapshots for Told {
    fn snapshot(&self) -> Body {
        Fixed(AtomicU64::new(1)).snapshot()
    }
    fn version(&self) -> u64 {
        1
    }
    fn addresses(&self) -> Vec<Ipv4Addr> {
        vec![Ipv4Addr::LOCALHOST, Ipv4Addr::new(100, 101, 102, 103)]
    }
    fn announce(&self, device_name: &str, activity: Activity) {
        self.0.lock().push(format!("{device_name}: {activity:?}"));
    }
    fn output_start(&self, _: &str, _: usize) -> Option<u64> {
        None
    }
    fn output_since(&self, _: &str, _: u64, _: usize) -> Option<(u64, Vec<u8>)> {
        None
    }
    fn write_input(&self, _: &str, _: &[u8]) -> Result<(), WireCode> {
        Err(WireCode::NotFound)
    }
    fn resize(&self, _: &str, _: u16, _: u16) -> Result<(), WireCode> {
        Err(WireCode::NotFound)
    }
    fn create_session(&self, _: &str) -> Result<String, WireCode> {
        Ok("s1".into())
    }
    fn project_action(
        &self,
        _: &str,
        project_id: &str,
        _: ProjectAction,
    ) -> Result<ProjectState, WireCode> {
        if project_id == "p1" {
            Ok(ProjectState::Starting)
        } else {
            Err(WireCode::NotFound)
        }
    }
}

#[tokio::test]
async fn the_user_is_told_when_a_phone_connects_or_does_something() {
    let dir = folder();
    let told = Arc::new(Told::default());
    let phone = Phone::open(
        &dir,
        Arc::new(Flip),
        told.clone(),
        Handle::current(),
        "1.9.0",
    );
    phone
        .state
        .devices
        .lock()
        .add(ID, "iPhone", &public(&key()), 1)
        .unwrap();
    let mut link = Link(phone.state.clone());
    link.touch(ID);
    // Coming back right away is not announced again.
    link.touch(ID);
    link.project_action(ID, "p1", ProjectAction::Start).unwrap();
    // What failed is not announced as done.
    assert!(link.project_action(ID, "p2", ProjectAction::Stop).is_err());
    link.create_session(ID).unwrap();
    link.typing_opened(ID);
    assert_eq!(
        *told.0.lock(),
        [
            "iPhone: Connected",
            "iPhone: Project { id: \"p1\", action: Start }",
            "iPhone: TerminalOpened",
            "iPhone: Typing",
        ]
    );
}

#[tokio::test]
async fn a_connection_is_announced_again_after_ten_minutes() {
    let phone = phone_in(&folder());
    assert!(phone.state.connection_due(ID, 1000));
    assert!(!phone.state.connection_due(ID, 1000 + ANNOUNCE_AGAIN - 1));
    assert!(phone.state.connection_due(ID, 1000 + ANNOUNCE_AGAIN));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_alert_reaches_a_connected_phone() {
    let phone = phone_in(&folder());
    let port = free_port();
    phone
        .state
        .devices
        .lock()
        .add(ID, "iPhone", &public(&key()), 1)
        .unwrap();
    phone.alert("p1", "from before it connected");
    phone.set_enabled(true, port).unwrap();
    let pin = pin_of(&phone);
    let mut stream = connect(address(port), pin).await.unwrap();
    log_in(&mut stream, pin, &key()).await;
    phone.alert("p1", "api stopped unexpectedly");
    assert_eq!(
        receive(&mut stream).await.unwrap().body,
        Body::Event {
            event: Event::Alert {
                project_id: Some("p1".into()),
                message: "api stopped unexpectedly".into(),
            }
        }
    );
}

#[tokio::test]
async fn only_the_newest_alerts_are_kept_and_each_fits_the_protocol() {
    let phone = phone_in(&folder());
    let link = Link(phone.state.clone());
    assert_eq!(link.last_alert(), 0);
    for _ in 0..MAX_ALERTS + 5 {
        phone.alert("p1", &format!("line\n{}", "x".repeat(300)));
    }
    let newest = MAX_ALERTS as u64 + 5;
    assert_eq!(link.last_alert(), newest);
    let kept = link.alerts_since(0);
    assert_eq!(kept.len(), MAX_ALERTS);
    assert_eq!(kept[0].0, 6);
    assert!(link.alerts_since(newest).is_empty());
    let Event::Alert { message, .. } = &kept[0].1 else {
        panic!("not an alert");
    };
    assert_eq!(message.chars().count(), ALERT_CHARS);
    assert!(message.starts_with("linexxx"));
}

#[test]
fn a_qr_code_lists_the_main_address_then_vpns_then_other_private_ones() {
    let ip = |text: &str| text.parse::<Ipv4Addr>().unwrap();
    let main = ip("192.168.1.20");
    let all = [
        "127.0.0.1",
        "172.20.0.1",
        "169.254.7.7",
        "192.168.1.20",
        "100.101.102.103",
        "8.8.8.8",
        "100.128.0.1",
        "10.8.0.2",
    ]
    .map(ip);
    let wanted = ["192.168.1.20", "100.101.102.103", "172.20.0.1", "10.8.0.2"].map(ip);
    assert_eq!(reachable(Some(main), &all), wanted);
    // Without a network there is nothing to list.
    assert!(reachable(None, &[Ipv4Addr::LOCALHOST]).is_empty());
    let many: Vec<_> = (1..=20).map(|n| Ipv4Addr::new(10, 0, 0, n)).collect();
    assert_eq!(reachable(Some(main), &many).len(), MAX_ADDRESSES);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_qr_code_holds_the_address_of_a_vpn() {
    let phone = Phone::open(
        &folder(),
        Arc::new(Flip),
        Arc::new(Told::default()),
        Handle::current(),
        "1.9.0",
    );
    phone.set_enabled(true, free_port()).unwrap();
    let invite = phone.open_pairing().unwrap();
    let payload: serde_json::Value = serde_json::from_str(&invite.payload).unwrap();
    let addresses = payload["addresses"].as_array().unwrap();
    assert!(addresses.contains(&"100.101.102.103".into()));
    assert!(!addresses.contains(&"127.0.0.1".into()));
}

#[tokio::test(flavor = "multi_thread")]
async fn answering_agents_is_a_switch_of_its_own_and_starts_off() {
    let dir = folder();
    let phone = phone_in(&dir);
    let port = free_port();
    phone.set_enabled(true, port).unwrap();
    pair_over_the_network(&phone, port, "Mine", &key()).await;
    let id = phone.status().devices[0].id.clone();
    let tiers = || phone.status().devices[0].tiers.clone();
    assert_eq!(tiers(), [Tier::Read]);
    // Every other switch leaves it off.
    phone.set_actions(&id, true).unwrap();
    phone.set_terminal_view(&id, true).unwrap();
    phone.set_terminal_write(&id, true).unwrap();
    phone.set_terminal_create(&id, true).unwrap();
    assert!(!tiers().contains(&Tier::Approvals));
    assert_eq!(phone.set_approvals(&id, true), Ok(true));
    // Turning the terminal or the projects off doesn't touch it.
    phone.set_terminal_view(&id, false).unwrap();
    phone.set_actions(&id, false).unwrap();
    assert_eq!(tiers(), [Tier::Read, Tier::Approvals]);
    assert_eq!(phone.set_approvals(&id, false), Ok(true));
    assert_eq!(tiers(), [Tier::Read]);
    assert_eq!(phone.set_approvals("nobody", true), Ok(false));
}
