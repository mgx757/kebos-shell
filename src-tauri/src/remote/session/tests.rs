use super::*;
use crate::remote::{
    devices::Devices,
    pairing::{Outcome, Pairing, Refused},
    protocol::{parse, Health, ProjectInfo, ProjectState},
};
use p256::ecdsa::{signature::Signer, Signature, SigningKey};

const CERT: [u8; 32] = [9; 32];
const LABEL: [u8; 16] = [2; 16];
const NONCE: [u8; 32] = [1; 32];
const ID: &str = "00112233445566778899aabbccddeeff";
const TOKEN: &str = "AbCdEfGhIjKlMnOp-_12";
const T0: u64 = 1_000_000;

fn signing_key(seed: u8) -> SigningKey {
    SigningKey::from_slice(&[seed; 32]).unwrap()
}

fn public_key(key: &SigningKey) -> Vec<u8> {
    key.verifying_key().to_sec1_point(false).as_bytes().to_vec()
}

fn sign(key: &SigningKey, bytes: &[u8]) -> Vec<u8> {
    let signature: Signature = key.sign(bytes);
    signature.to_bytes().to_vec()
}

struct Fake {
    devices: Devices,
    pairing: Pairing,
    seconds: u64,
    touched: Vec<String>,
}

impl Fake {
    fn with_device(tiers: &[Tier]) -> Self {
        let mut devices = Devices::default();
        assert!(devices
            .add(ID, "iPhone", &public_key(&signing_key(5)), 1)
            .is_some());
        assert!(devices.set_tiers(ID, tiers));
        Self {
            devices,
            pairing: Pairing::default(),
            seconds: 1_800_000_000,
            touched: vec![],
        }
    }
}

impl Host for Fake {
    fn device(&self, id: &str) -> Option<Device> {
        self.devices.find(id).cloned()
    }
    fn touch(&mut self, id: &str) {
        self.touched.push(id.into());
    }
    fn offer_pairing(
        &mut self,
        token: &str,
        key: &[u8],
        name: &str,
    ) -> Result<(u64, String), Refused> {
        self.pairing
            .offer(
                self.seconds,
                token,
                "ffeeddccbbaa99887766554433221100",
                key,
                name,
                "042917".into(),
            )
            .map(|ticket| (ticket, "042917".into()))
            .map_err(|_| Refused)
    }
    fn pairing_outcome(&mut self, ticket: u64) -> PairOutcome {
        match self.pairing.outcome(self.seconds, ticket) {
            Outcome::Waiting => PairOutcome::Waiting,
            Outcome::Refused => PairOutcome::Refused,
            Outcome::Allowed => PairOutcome::Added("ffeeddccbbaa99887766554433221100".into()),
        }
    }
    fn snapshot_version(&self) -> u64 {
        0
    }
    fn snapshot(&self) -> Body {
        Body::Snapshot {
            projects: vec![ProjectInfo {
                id: "web".into(),
                name: "Web".into(),
                state: ProjectState::Ready,
            }],
            sessions: vec![],
            ports: vec![],
            health: Health {
                app_memory_mb: 1,
                cpu_percent: 2,
                memory_used_percent: 3,
            },
        }
    }
}

fn connection() -> Connection {
    Connection::new(T0, CERT, "1.9.0", LABEL, NONCE)
}

fn message(id: u64, body: Body) -> Parsed {
    Parsed::Message(Message::new(id, body))
}

fn hello() -> Parsed {
    message(
        1,
        Body::Hello {
            app: "ishell".into(),
            app_version: "1".into(),
            protocol: vec![1],
        },
    )
}

fn auth_with(key: &SigningKey, label: [u8; 16]) -> Parsed {
    let bytes = transcript::auth(&CERT, &label, &NONCE, ID).unwrap();
    message(
        2,
        Body::Auth {
            device_id: ID.into(),
            signature: sign(key, &bytes),
        },
    )
}

fn codes(step: &Step) -> Vec<WireCode> {
    step.send
        .iter()
        .filter_map(|m| match &m.body {
            Body::Error { code, .. } => Some(*code),
            _ => None,
        })
        .collect()
}

fn ready(host: &mut Fake) -> Connection {
    let mut c = connection();
    c.on_parsed(T0, hello(), host);
    let step = c.on_parsed(T0 + 1, auth_with(&signing_key(5), LABEL), host);
    assert!(!step.close, "{step:?}");
    assert_eq!(c.device_id(), Some(ID));
    c
}

#[test]
fn hello_gets_a_hello_and_a_challenge_with_this_connections_values() {
    let mut host = Fake::with_device(&[Tier::Read]);
    let mut c = connection();
    let step = c.on_parsed(T0, hello(), &mut host);
    assert!(!step.close && !step.failure);
    assert_eq!(step.send.len(), 2);
    assert!(
        matches!(&step.send[0].body, Body::Hello { app, protocol, .. } if app == APP && protocol == &vec![1])
    );
    assert_eq!(
        step.send[1].body,
        Body::Challenge {
            nonce: NONCE.to_vec(),
            connection: LABEL.to_vec()
        }
    );
    assert!(step.send.iter().all(|m| m.id == 1));
}

#[test]
fn a_known_device_with_a_good_signature_gets_ready_then_the_snapshot() {
    let mut host = Fake::with_device(&[Tier::Read]);
    let mut c = connection();
    c.on_parsed(T0, hello(), &mut host);
    let step = c.on_parsed(T0 + 1, auth_with(&signing_key(5), LABEL), &mut host);
    assert_eq!(
        step.send[0],
        Message::new(
            2,
            Body::Ready {
                device_id: ID.into(),
                tiers: vec![Tier::Read]
            }
        )
    );
    assert!(matches!(step.send[1].body, Body::Snapshot { .. }));
    assert_eq!(step.send[1].id, 0);
    assert_eq!(host.touched, vec![ID.to_string()]);
    assert_eq!(c.frame_limit(), MAX_FRAME);
}

#[test]
fn before_authentication_frames_are_capped_at_4_kib() {
    let mut host = Fake::with_device(&[Tier::Read]);
    let mut c = connection();
    assert_eq!(c.frame_limit(), PRE_AUTH_MAX);
    c.on_parsed(T0, hello(), &mut host);
    assert_eq!(c.frame_limit(), PRE_AUTH_MAX);
    let step = c.on_bad_frame();
    assert!(step.close && step.failure);
}

#[test]
fn a_wrong_signature_an_unknown_device_and_another_connections_signature_are_refused_alike() {
    let mut wrong_key = None;
    for (name, parsed) in [
        ("another key", auth_with(&signing_key(6), LABEL)),
        ("another connection", auth_with(&signing_key(5), [3; 16])),
        (
            "an unknown device",
            message(
                2,
                Body::Auth {
                    device_id: "ffffffffffffffffffffffffffffffff".into(),
                    signature: vec![0; 64],
                },
            ),
        ),
        ("a pairing proof offered as an answer", {
            let bytes =
                transcript::pair(&CERT, &LABEL, TOKEN, &public_key(&signing_key(5))).unwrap();
            message(
                2,
                Body::Auth {
                    device_id: ID.into(),
                    signature: sign(&signing_key(5), &bytes),
                },
            )
        }),
    ] {
        let mut host = Fake::with_device(&[Tier::Read]);
        let mut c = connection();
        c.on_parsed(T0, hello(), &mut host);
        let step = c.on_parsed(T0 + 1, parsed, &mut host);
        assert!(step.close && step.failure, "{name}");
        assert_eq!(codes(&step), vec![WireCode::AuthFailed], "{name}");
        assert!(c.is_closed() && c.device_id().is_none(), "{name}");
        assert!(host.touched.is_empty(), "{name}");
        // All four say the same thing, so a probe learns nothing from the answer.
        match &wrong_key {
            None => wrong_key = Some(step.send.clone()),
            Some(first) => assert_eq!(&step.send, first, "{name}"),
        }
    }
}

#[test]
fn a_hello_without_version_1_is_refused() {
    let mut host = Fake::with_device(&[Tier::Read]);
    let mut c = connection();
    let step = c.on_parsed(
        T0,
        message(
            1,
            Body::Hello {
                app: "x".into(),
                app_version: "1".into(),
                protocol: vec![2, 3],
            },
        ),
        &mut host,
    );
    assert!(step.close);
    assert_eq!(codes(&step), vec![WireCode::UnsupportedVersion]);
}

#[test]
fn anything_before_hello_or_before_authentication_ends_the_connection() {
    let mut host = Fake::with_device(&[Tier::Read]);
    let mut c = connection();
    assert!(
        c.on_parsed(
            T0,
            message(
                1,
                Body::Detach {
                    session_id: "s".into()
                }
            ),
            &mut host
        )
        .close
    );
    let mut c = connection();
    c.on_parsed(T0, hello(), &mut host);
    let step = c.on_parsed(
        T0,
        message(
            2,
            Body::Detach {
                session_id: "s".into(),
            },
        ),
        &mut host,
    );
    assert!(step.close && step.failure);
}

#[test]
fn an_unknown_type_or_garbage_ends_a_connection_that_is_not_authenticated_yet() {
    let mut host = Fake::with_device(&[Tier::Read]);
    for parsed in [Parsed::Invalid, Parsed::UnknownType { id: 4 }] {
        let mut c = connection();
        let step = c.on_parsed(T0, parsed, &mut host);
        assert!(step.close && step.failure);
    }
}

#[test]
fn after_authentication_an_unknown_type_is_refused_and_the_connection_stays() {
    let mut host = Fake::with_device(&[Tier::Read]);
    let mut c = ready(&mut host);
    let step = c.on_parsed(T0 + 2, Parsed::UnknownType { id: 7 }, &mut host);
    assert!(!step.close);
    assert_eq!(step.send, vec![say(7, WireCode::InvalidInput)]);
    let step = c.on_parsed(T0 + 3, Parsed::Invalid, &mut host);
    assert!(!step.close);
    assert_eq!(codes(&step), vec![WireCode::InvalidInput]);
    let step = c.on_parsed(T0 + 4, Parsed::UnsupportedVersion { id: 8 }, &mut host);
    assert!(!step.close);
    assert_eq!(step.send, vec![say(8, WireCode::UnsupportedVersion)]);
    // Still working.
    let step = c.on_parsed(T0 + 5, message(9, Body::Ping {}), &mut host);
    assert_eq!(step.send, vec![Message::new(9, Body::Pong {})]);
}

#[test]
fn a_read_device_cannot_start_a_project() {
    let mut host = Fake::with_device(&[Tier::Read]);
    let mut c = ready(&mut host);
    let step = c.on_parsed(
        T0 + 2,
        message(
            5,
            Body::ProjectStart {
                project_id: "web".into(),
                counter: 1,
                signature: vec![0; 64],
            },
        ),
        &mut host,
    );
    assert!(!step.close);
    assert_eq!(step.send, vec![say(5, WireCode::PermissionDenied)]);
}

#[test]
fn tiers_this_build_cannot_serve_are_kept_but_not_granted() {
    let mut host = Fake::with_device(&[
        Tier::Read,
        Tier::Actions,
        Tier::Terminal,
        Tier::TerminalWrite,
    ]);
    let mut c = connection();
    c.on_parsed(T0, hello(), &mut host);
    let step = c.on_parsed(T0 + 1, auth_with(&signing_key(5), LABEL), &mut host);
    assert_eq!(
        step.send[0].body,
        Body::Ready {
            device_id: ID.into(),
            tiers: vec![Tier::Read]
        }
    );
    // The record still holds them, for when they exist.
    assert_eq!(host.devices.find(ID).unwrap().tiers.len(), 4);
    // Even a device whose record has the actions tier is refused for now.
    let step = c.on_parsed(
        T0 + 2,
        message(
            5,
            Body::ProjectStop {
                project_id: "web".into(),
                counter: 1,
                signature: vec![0; 64],
            },
        ),
        &mut host,
    );
    assert_eq!(codes(&step), vec![WireCode::PermissionDenied]);
}

#[test]
fn a_device_without_the_read_tier_gets_no_snapshot() {
    let mut host = Fake::with_device(&[]);
    let mut c = connection();
    c.on_parsed(T0, hello(), &mut host);
    let step = c.on_parsed(T0 + 1, auth_with(&signing_key(5), LABEL), &mut host);
    assert_eq!(step.send.len(), 1);
    assert!(c.snapshot(&host).send.is_empty());
}

#[test]
fn messages_only_the_pc_sends_are_refused_from_a_phone() {
    let mut host = Fake::with_device(&[Tier::Read]);
    let mut c = ready(&mut host);
    for (i, body) in [
        Body::Snapshot {
            projects: vec![],
            sessions: vec![],
            ports: vec![],
            health: Health {
                app_memory_mb: 0,
                cpu_percent: 0,
                memory_used_percent: 0,
            },
        },
        Body::PairPending {
            code: "123456".into(),
        },
        Body::Hello {
            app: "x".into(),
            app_version: "1".into(),
            protocol: vec![1],
        },
        Body::Auth {
            device_id: ID.into(),
            signature: vec![0; 64],
        },
    ]
    .into_iter()
    .enumerate()
    {
        let step = c.on_parsed(T0 + 2 + i as u64, message(3, body), &mut host);
        assert!(!step.close);
        assert_eq!(codes(&step), vec![WireCode::InvalidInput]);
    }
}

#[test]
fn the_twenty_first_message_in_a_second_is_refused_and_the_next_second_starts_over() {
    let mut host = Fake::with_device(&[Tier::Read]);
    let mut c = ready(&mut host);
    // Two messages were used by the handshake.
    for i in 0..(MESSAGES_PER_SECOND - 2) {
        let step = c.on_parsed(T0 + 2 + u64::from(i), message(3, Body::Pong {}), &mut host);
        assert!(step.send.is_empty());
    }
    let step = c.on_parsed(T0 + 900, message(4, Body::Ping {}), &mut host);
    assert_eq!(codes(&step), vec![WireCode::RateLimited]);
    assert!(!step.close);
    let step = c.on_parsed(T0 + 1001, message(5, Body::Ping {}), &mut host);
    assert_eq!(step.send, vec![Message::new(5, Body::Pong {})]);
}

#[test]
fn a_flood_before_authentication_ends_the_connection() {
    let mut host = Fake::with_device(&[Tier::Read]);
    let mut c = connection();
    c.on_parsed(T0, hello(), &mut host);
    let mut ended = false;
    for _ in 0..MESSAGES_PER_SECOND {
        ended |= c
            .on_parsed(T0 + 5, message(2, Body::Ping {}), &mut host)
            .close;
    }
    assert!(ended);
}

#[test]
fn revoking_a_device_ends_its_connection() {
    let mut host = Fake::with_device(&[Tier::Read]);
    let mut c = ready(&mut host);
    assert!(!c.tick(T0 + 10, &mut host).close);
    assert!(host.devices.remove(ID));
    let step = c.tick(T0 + 11, &mut host);
    assert!(step.close);
    assert!(c.is_closed());
}

#[test]
fn a_connection_that_is_silent_for_five_minutes_ends_and_traffic_resets_the_time() {
    let mut host = Fake::with_device(&[Tier::Read]);
    let mut c = ready(&mut host);
    assert!(!c.tick(T0 + 1 + IDLE_MS - 1, &mut host).close);
    c.on_parsed(T0 + IDLE_MS, message(3, Body::Ping {}), &mut host);
    assert!(!c.tick(T0 + IDLE_MS + IDLE_MS - 1, &mut host).close);
    assert!(c.tick(T0 + IDLE_MS + IDLE_MS, &mut host).close);
}

#[test]
fn a_handshake_that_takes_over_five_seconds_ends() {
    let mut host = Fake::with_device(&[Tier::Read]);
    let mut c = connection();
    assert!(!c.tick(T0 + HANDSHAKE_MS - 1, &mut host).close);
    let step = c.tick(T0 + HANDSHAKE_MS, &mut host);
    assert!(step.close && step.failure);
    let mut c = connection();
    c.on_parsed(T0, hello(), &mut host);
    assert!(c.tick(T0 + HANDSHAKE_MS, &mut host).close);
}

fn pair_message(key: &SigningKey, token: &str, label: [u8; 16]) -> Parsed {
    let public = public_key(key);
    let bytes = transcript::pair(&CERT, &label, token, &public).unwrap();
    message(
        3,
        Body::Pair {
            token: token.into(),
            public_key: public,
            device_name: "New phone".into(),
            signature: sign(key, &bytes),
        },
    )
}

fn at_pairing(host: &mut Fake) -> Connection {
    host.pairing.open(host.seconds, TOKEN.into());
    let mut c = connection();
    c.on_parsed(T0, hello(), host);
    c
}

#[test]
fn a_new_phone_waits_for_allow_and_is_told_when_it_was_added() {
    let mut host = Fake::with_device(&[Tier::Read]);
    let mut c = at_pairing(&mut host);
    let step = c.on_parsed(
        T0 + 1,
        pair_message(&signing_key(7), TOKEN, LABEL),
        &mut host,
    );
    assert_eq!(
        step.send,
        vec![Message::new(
            3,
            Body::PairPending {
                code: "042917".into()
            }
        )]
    );
    assert!(!step.close);
    assert!(!c.tick(T0 + 2, &mut host).close);
    assert!(host.pairing.allow(host.seconds).is_some());
    let step = c.tick(T0 + 3, &mut host);
    assert_eq!(
        step.send,
        vec![Message::new(
            3,
            Body::Paired {
                device_id: "ffeeddccbbaa99887766554433221100".into()
            }
        )]
    );
    assert!(step.close && !step.failure);
}

#[test]
fn pairing_that_the_user_refuses_ends_without_counting_as_an_attack() {
    let mut host = Fake::with_device(&[Tier::Read]);
    let mut c = at_pairing(&mut host);
    c.on_parsed(
        T0 + 1,
        pair_message(&signing_key(7), TOKEN, LABEL),
        &mut host,
    );
    host.pairing.deny();
    let step = c.tick(T0 + 2, &mut host);
    assert!(step.close && !step.failure);
    assert_eq!(codes(&step), vec![WireCode::PermissionDenied]);
}

#[test]
fn a_pairing_proof_must_come_from_the_key_offered_and_for_this_connection() {
    for (name, parsed) in [
        ("signed by another key", {
            let offered = public_key(&signing_key(7));
            let bytes = transcript::pair(&CERT, &LABEL, TOKEN, &offered).unwrap();
            message(
                3,
                Body::Pair {
                    token: TOKEN.into(),
                    public_key: offered,
                    device_name: "x".into(),
                    signature: sign(&signing_key(8), &bytes),
                },
            )
        }),
        (
            "another connection",
            pair_message(&signing_key(7), TOKEN, [3; 16]),
        ),
    ] {
        let mut host = Fake::with_device(&[Tier::Read]);
        let mut c = at_pairing(&mut host);
        let step = c.on_parsed(T0 + 1, parsed, &mut host);
        assert!(step.close && step.failure, "{name}");
        assert_eq!(codes(&step), vec![WireCode::AuthFailed], "{name}");
        assert!(host.pairing.request(host.seconds).is_none(), "{name}");
    }
}

#[test]
fn a_wrong_token_ends_the_connection_as_a_failure() {
    let mut host = Fake::with_device(&[Tier::Read]);
    let mut c = at_pairing(&mut host);
    let step = c.on_parsed(
        T0 + 1,
        pair_message(&signing_key(7), "wrong-token-wrong-token", LABEL),
        &mut host,
    );
    assert!(step.close && step.failure);
    assert_eq!(codes(&step), vec![WireCode::PermissionDenied]);
}

#[test]
fn pairing_with_nothing_open_is_refused() {
    let mut host = Fake::with_device(&[Tier::Read]);
    let mut c = connection();
    c.on_parsed(T0, hello(), &mut host);
    let step = c.on_parsed(
        T0 + 1,
        pair_message(&signing_key(7), TOKEN, LABEL),
        &mut host,
    );
    assert!(step.close && step.failure);
}

#[test]
fn a_message_other_than_ping_while_waiting_ends_the_connection() {
    let mut host = Fake::with_device(&[Tier::Read]);
    let mut c = at_pairing(&mut host);
    c.on_parsed(
        T0 + 1,
        pair_message(&signing_key(7), TOKEN, LABEL),
        &mut host,
    );
    assert_eq!(
        c.on_parsed(T0 + 2, message(4, Body::Ping {}), &mut host)
            .send,
        vec![Message::new(4, Body::Pong {})]
    );
    assert!(
        c.on_parsed(
            T0 + 3,
            message(
                5,
                Body::Detach {
                    session_id: "s".into()
                }
            ),
            &mut host
        )
        .close
    );
}

#[test]
fn what_arrives_as_bytes_reaches_the_machine_through_parse() {
    let mut host = Fake::with_device(&[Tier::Read]);
    let mut c = connection();
    let payload =
        br#"{"v":1,"id":1,"type":"hello","app":"ishell","appVersion":"1","protocol":[1]}"#;
    let step = c.on_parsed(T0, parse(payload), &mut host);
    assert_eq!(step.send.len(), 2);
}
