use super::*;
use crate::remote::{
    devices::Devices,
    pairing::{Outcome, Pairing, Refused},
    protocol::{parse, Health, LogInfo, ProjectInfo, ProjectState},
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

/// A session's output: (sequence number, bytes) per chunk.
type Chunks = Vec<(u64, Vec<u8>)>;

struct Fake {
    devices: Devices,
    pairing: Pairing,
    seconds: u64,
    touched: Vec<String>,
    /// Sessions a phone may see, with their chunks (sequence number, bytes).
    terminals: Vec<(String, Chunks)>,
    /// What was typed, per session, and the sizes given.
    typed: Vec<(String, Vec<u8>)>,
    /// Times the PC was told that a phone may type.
    typing_opened: usize,
    sizes: Vec<(String, u16, u16)>,
    /// Sessions opened for a phone, and what the next opening answers with.
    created: Vec<String>,
    create_answer: Option<WireCode>,
    closed: Vec<(String, String)>,
    /// What was done to projects for a phone, and what the next action answers with.
    done: Vec<(String, ProjectAction)>,
    action_answer: Option<WireCode>,
    /// The logs a project has, and the bytes of the one the fake holds.
    log_list: Vec<LogInfo>,
    log_bytes: Vec<u8>,
    alerts: Vec<(u64, Event)>,
    /// The agent's request that waits, and the answers a phone gave.
    approval: Option<Approval>,
    answers: Vec<(String, bool)>,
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
            terminals: vec![],
            typed: vec![],
            typing_opened: 0,
            sizes: vec![],
            created: vec![],
            create_answer: None,
            closed: vec![],
            done: vec![],
            action_answer: None,
            log_list: vec![],
            log_bytes: vec![],
            alerts: vec![],
            approval: None,
            answers: vec![],
        }
    }

    fn alert(&mut self, message: &str) {
        let event = Event::Alert {
            project_id: Some("web".into()),
            message: message.into(),
        };
        self.alerts.push((self.alerts.len() as u64 + 1, event));
    }

    fn output(&mut self, session: &str, bytes: &[u8]) {
        let chunks = &mut self
            .terminals
            .iter_mut()
            .find(|(id, _)| id == session)
            .unwrap()
            .1;
        let seq = chunks.last().map_or(0, |c| c.0) + 1;
        chunks.push((seq, bytes.to_vec()));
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
            Outcome::Allowed(id) => PairOutcome::Added(id),
        }
    }
    fn snapshot_version(&self) -> u64 {
        0
    }
    fn last_alert(&self) -> u64 {
        self.alerts.last().map_or(0, |a| a.0)
    }
    fn alerts_since(&self, after: u64) -> Vec<(u64, Event)> {
        self.alerts
            .iter()
            .filter(|a| a.0 > after)
            .cloned()
            .collect()
    }
    fn output_start(&self, session_id: &str, backlog: usize) -> Option<u64> {
        let chunks = &self.terminals.iter().find(|(id, _)| id == session_id)?.1;
        let (mut total, mut start) = (0, chunks.last().map_or(0, |c| c.0));
        for (seq, data) in chunks.iter().rev() {
            total += data.len();
            if total > backlog {
                break;
            }
            start = seq - 1;
        }
        Some(start)
    }
    fn output_since(&self, session_id: &str, after: u64, max: usize) -> Option<(u64, Vec<u8>)> {
        let chunks = &self.terminals.iter().find(|(id, _)| id == session_id)?.1;
        let (mut seq, mut data) = (after, Vec::new());
        for (at, bytes) in chunks.iter().filter(|c| c.0 > after) {
            if !data.is_empty() && data.len() + bytes.len() > max {
                break;
            }
            data.extend_from_slice(bytes);
            seq = *at;
        }
        Some((seq, data))
    }
    fn write_input(&mut self, session_id: &str, data: &[u8]) -> Result<(), WireCode> {
        if !self.terminals.iter().any(|(id, _)| id == session_id) {
            return Err(WireCode::NotFound);
        }
        self.typed.push((session_id.into(), data.to_vec()));
        Ok(())
    }
    fn typing_opened(&mut self, device_id: &str) {
        assert_eq!(device_id, ID);
        self.typing_opened += 1;
    }
    fn resize(&mut self, session_id: &str, cols: u16, rows: u16) -> Result<(), WireCode> {
        if !self.terminals.iter().any(|(id, _)| id == session_id) {
            return Err(WireCode::NotFound);
        }
        self.sizes.push((session_id.into(), cols, rows));
        Ok(())
    }
    fn create_session(&mut self, device_id: &str) -> Result<String, WireCode> {
        assert_eq!(device_id, ID);
        if let Some(code) = self.create_answer {
            return Err(code);
        }
        let id = format!("new{}", self.created.len() + 1);
        self.created.push(id.clone());
        self.terminals.push((id.clone(), vec![]));
        Ok(id)
    }
    fn close_session(&mut self, device_id: &str, session_id: &str) -> Result<(), WireCode> {
        if !self.created.iter().any(|c| c == session_id) {
            return Err(WireCode::NotFound);
        }
        self.closed.push((device_id.into(), session_id.into()));
        self.terminals.retain(|(id, _)| id != session_id);
        Ok(())
    }
    fn project_action(
        &mut self,
        device_id: &str,
        project_id: &str,
        action: ProjectAction,
    ) -> Result<ProjectState, WireCode> {
        assert_eq!(device_id, ID);
        if let Some(code) = self.action_answer {
            return Err(code);
        }
        self.done.push((project_id.into(), action));
        Ok(match action {
            ProjectAction::Stop => ProjectState::Stopped,
            _ => ProjectState::Starting,
        })
    }
    fn list_logs(&self, _project_id: &str) -> Result<Vec<LogInfo>, WireCode> {
        Ok(self.log_list.clone())
    }
    fn read_log(
        &self,
        _project_id: &str,
        _log_id: &str,
        offset: u64,
        length: usize,
    ) -> Result<(Vec<u8>, bool), WireCode> {
        let start = (offset as usize).min(self.log_bytes.len());
        let end = (start + length).min(self.log_bytes.len());
        Ok((
            self.log_bytes[start..end].to_vec(),
            end == self.log_bytes.len(),
        ))
    }
    fn approval(&self) -> Option<Approval> {
        self.approval.clone()
    }
    fn answer_approval(
        &mut self,
        device_id: &str,
        approval_id: &str,
        allow: bool,
    ) -> Result<(), WireCode> {
        assert_eq!(device_id, ID);
        if self
            .approval
            .take_if(|a| a.approval_id == approval_id)
            .is_none()
        {
            return Err(WireCode::NotFound);
        }
        self.answers.push((approval_id.into(), allow));
        Ok(())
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
                tiers: vec![Tier::Read],
                approvals: false,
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
fn every_tier_a_record_holds_is_granted_and_a_message_still_needs_its_signature() {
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
            tiers: vec![
                Tier::Read,
                Tier::Actions,
                Tier::Terminal,
                Tier::TerminalWrite
            ],
            approvals: false,
        }
    );
    // The tier lets the message in; the signature is still checked.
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
    assert_eq!(codes(&step), vec![WireCode::AuthFailed]);
    assert!(host.done.is_empty());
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
}

#[test]
fn after_its_hello_a_phone_has_thirty_seconds_to_sign_in() {
    let mut host = Fake::with_device(&[Tier::Read]);
    let mut c = connection();
    c.on_parsed(T0, hello(), &mut host);
    assert!(!c.tick(T0 + HANDSHAKE_MS, &mut host).close);
    assert!(!c.tick(T0 + SIGN_IN_MS - 1, &mut host).close);
    let step = c.tick(T0 + SIGN_IN_MS, &mut host);
    assert!(step.close && step.failure);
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

fn attach(session: &str, from_seq: Option<u64>) -> Parsed {
    message(
        9,
        Body::OutputAttach {
            session_id: session.into(),
            from_seq,
        },
    )
}

fn ack(session: &str, seq: u64) -> Parsed {
    message(
        10,
        Body::Ack {
            session_id: session.into(),
            seq,
        },
    )
}

fn outputs(step: &Step) -> Vec<(u64, Vec<u8>)> {
    step.send
        .iter()
        .filter_map(|m| match &m.body {
            Body::Output { seq, data, .. } => Some((*seq, data.clone())),
            _ => None,
        })
        .collect()
}

fn watcher() -> (Fake, Connection) {
    let mut host = Fake::with_device(&[Tier::Read, Tier::Terminal]);
    host.terminals.push(("s1".into(), vec![]));
    let c = ready(&mut host);
    (host, c)
}

#[test]
fn a_device_without_the_terminal_tier_may_not_watch() {
    let mut host = Fake::with_device(&[Tier::Read]);
    host.terminals
        .push(("s1".into(), vec![(1, b"secret".to_vec())]));
    let mut c = ready(&mut host);
    let step = c.on_parsed(T0 + 2, attach("s1", None), &mut host);
    assert_eq!(step.send, vec![say(9, WireCode::PermissionDenied)]);
    assert!(!c.is_watching() && c.pump(&mut host).send.is_empty());
}

#[test]
fn a_session_the_phone_may_not_see_is_not_found() {
    let (mut host, mut c) = watcher();
    // Administrator and SSH sessions are not in the host's list at all.
    let step = c.on_parsed(T0 + 2, attach("admin-shell", None), &mut host);
    assert_eq!(step.send, vec![say(9, WireCode::NotFound)]);
    assert!(!c.is_watching());
}

#[test]
fn attaching_sends_the_backlog_then_only_new_output() {
    let (mut host, mut c) = watcher();
    host.output("s1", b"$ ls\r\n");
    host.output("s1", b"a.txt\r\n");
    let step = c.on_parsed(T0 + 2, attach("s1", None), &mut host);
    assert_eq!(outputs(&step), vec![(2, b"$ ls\r\na.txt\r\n".to_vec())]);
    assert!(c.pump(&mut host).send.is_empty(), "nothing is sent twice");
    host.output("s1", b"$ ");
    assert_eq!(outputs(&c.pump(&mut host)), vec![(3, b"$ ".to_vec())]);
}

#[test]
fn from_seq_resumes_after_a_reconnect() {
    let (mut host, mut c) = watcher();
    for chunk in [b"one", b"two", b"six"] {
        host.output("s1", chunk);
    }
    let step = c.on_parsed(T0 + 2, attach("s1", Some(2)), &mut host);
    assert_eq!(outputs(&step), vec![(3, b"six".to_vec())]);
}

#[test]
fn sending_pauses_until_the_phone_acknowledges() {
    let (mut host, mut c) = watcher();
    c.on_parsed(T0 + 2, attach("s1", None), &mut host);
    // A flood: far more than the window, in chunks the size of a pty read.
    for _ in 0..200 {
        host.output("s1", &[b'x'; 16 * 1024]);
    }
    let mut sent = 0u64;
    let mut last = 0;
    for _ in 0..100 {
        for (seq, data) in outputs(&c.pump(&mut host)) {
            sent += data.len() as u64;
            last = seq;
        }
    }
    assert!(sent >= WINDOW, "{sent}");
    assert!(sent <= WINDOW + SLICE as u64 + 16 * 1024, "{sent}");
    // Acknowledging everything so far lets more through.
    let step = c.on_parsed(T0 + 3, ack("s1", last), &mut host);
    assert!(!outputs(&step).is_empty());
}

#[test]
fn an_ended_session_is_detached() {
    let (mut host, mut c) = watcher();
    c.on_parsed(T0 + 2, attach("s1", None), &mut host);
    host.terminals.clear();
    let step = c.pump(&mut host);
    assert_eq!(
        step.send,
        vec![Message::new(
            0,
            Body::Detach {
                session_id: "s1".into()
            }
        )]
    );
    assert!(!c.is_watching());
}

#[test]
fn detach_stops_the_stream() {
    let (mut host, mut c) = watcher();
    c.on_parsed(T0 + 2, attach("s1", None), &mut host);
    c.on_parsed(
        T0 + 3,
        message(
            11,
            Body::Detach {
                session_id: "s1".into(),
            },
        ),
        &mut host,
    );
    host.output("s1", b"late");
    assert!(c.pump(&mut host).send.is_empty());
}

#[test]
fn taking_the_tier_away_ends_the_stream_at_once() {
    let (mut host, mut c) = watcher();
    c.on_parsed(T0 + 2, attach("s1", None), &mut host);
    assert!(host.devices.set_tiers(ID, &[Tier::Read]));
    host.output("s1", b"after");
    let step = c.pump(&mut host);
    assert!(outputs(&step).is_empty());
    assert_eq!(
        step.send,
        vec![Message::new(
            0,
            Body::Detach {
                session_id: "s1".into()
            }
        )]
    );
}

#[test]
fn at_most_four_sessions_at_once() {
    let mut host = Fake::with_device(&[Tier::Read, Tier::Terminal]);
    for i in 0..5 {
        host.terminals.push((format!("s{i}"), vec![]));
    }
    let mut c = ready(&mut host);
    for i in 0..4 {
        let step = c.on_parsed(T0 + 2, attach(&format!("s{i}"), None), &mut host);
        assert!(codes(&step).is_empty());
    }
    let step = c.on_parsed(T0 + 2, attach("s4", None), &mut host);
    assert_eq!(codes(&step), vec![WireCode::Busy]);
    // Attaching one it already watches is fine.
    let step = c.on_parsed(T0 + 2, attach("s0", None), &mut host);
    assert!(codes(&step).is_empty());
}

// Typing: one signature opens a window for one session (threat model 3c).

fn typist() -> (Fake, Connection) {
    let mut host = Fake::with_device(&[Tier::Read, Tier::Terminal, Tier::TerminalWrite]);
    host.terminals.push(("s1".into(), vec![]));
    host.terminals.push(("s2".into(), vec![]));
    let mut c = ready(&mut host);
    c.on_parsed(T0 + 2, attach("s1", None), &mut host);
    c.on_parsed(T0 + 2, attach("s2", None), &mut host);
    (host, c)
}

fn open_signed(session: &str, counter: u64, label: [u8; 16], key: &SigningKey) -> Parsed {
    let bytes = transcript::action(ID, &label, counter, Action::InputOpen, &[session]).unwrap();
    message(
        20 + counter,
        Body::InputOpen {
            session_id: session.into(),
            counter,
            signature: sign(key, &bytes),
        },
    )
}

fn open(session: &str, counter: u64) -> Parsed {
    open_signed(session, counter, LABEL, &signing_key(5))
}

fn type_into(session: &str, text: &[u8]) -> Parsed {
    message(
        40,
        Body::InputWrite {
            session_id: session.into(),
            data: text.to_vec(),
        },
    )
}

fn resize_to(session: &str, cols: u16, rows: u16) -> Parsed {
    message(
        41,
        Body::Resize {
            session_id: session.into(),
            cols,
            rows,
        },
    )
}

fn window_of(step: &Step) -> Option<(String, u32)> {
    step.send.iter().find_map(|m| match &m.body {
        Body::InputWindow {
            session_id,
            seconds,
        } => Some((session_id.clone(), *seconds)),
        _ => None,
    })
}

#[test]
fn a_device_without_the_terminal_write_tier_may_not_open_or_type() {
    let mut host = Fake::with_device(&[Tier::Read, Tier::Terminal]);
    host.terminals.push(("s1".into(), vec![]));
    let mut c = ready(&mut host);
    c.on_parsed(T0 + 2, attach("s1", None), &mut host);
    let step = c.on_parsed(T0 + 3, open("s1", 1), &mut host);
    assert_eq!(codes(&step), vec![WireCode::PermissionDenied]);
    let step = c.on_parsed(T0 + 4, type_into("s1", b"rm -rf /\r"), &mut host);
    assert_eq!(codes(&step), vec![WireCode::PermissionDenied]);
    assert!(host.typed.is_empty());
}

#[test]
fn typing_before_a_signature_opens_the_window_is_refused() {
    let (mut host, mut c) = typist();
    let step = c.on_parsed(T0 + 3, type_into("s1", b"ls\r"), &mut host);
    assert_eq!(codes(&step), vec![WireCode::PermissionDenied]);
    let step = c.on_parsed(T0 + 4, resize_to("s1", 80, 24), &mut host);
    assert_eq!(codes(&step), vec![WireCode::PermissionDenied]);
    assert!(host.typed.is_empty() && host.sizes.is_empty());
}

#[test]
fn a_signed_open_lets_the_phone_type_into_that_session_only() {
    let (mut host, mut c) = typist();
    let step = c.on_parsed(T0 + 3, open("s1", 1), &mut host);
    assert_eq!(window_of(&step), Some(("s1".into(), 300)));
    assert!(c
        .on_parsed(T0 + 4, type_into("s1", b"ls\r"), &mut host)
        .send
        .is_empty());
    assert!(c
        .on_parsed(T0 + 5, resize_to("s1", 48, 20), &mut host)
        .send
        .is_empty());
    assert_eq!(host.typed, vec![("s1".to_string(), b"ls\r".to_vec())]);
    assert_eq!(host.sizes, vec![("s1".to_string(), 48, 20)]);
    // The window never moves to another session.
    let step = c.on_parsed(T0 + 6, type_into("s2", b"id\r"), &mut host);
    assert_eq!(codes(&step), vec![WireCode::PermissionDenied]);
    assert_eq!(host.typed.len(), 1);
}

#[test]
fn the_pc_is_told_when_typing_opens_but_not_when_it_is_extended() {
    let (mut host, mut c) = typist();
    // A wrong counter opens nothing, so nothing is told.
    c.on_parsed(T0 + 3, open("s1", 0), &mut host);
    assert_eq!(host.typing_opened, 0);
    c.on_parsed(T0 + 4, open("s1", 1), &mut host);
    c.on_parsed(T0 + 5, open("s1", 2), &mut host);
    assert_eq!(host.typing_opened, 1);
    c.on_parsed(T0 + 5 + WRITE_WINDOW_MS, open("s1", 3), &mut host);
    assert_eq!(host.typing_opened, 2);
}

#[test]
fn the_window_ends_after_five_minutes() {
    let (mut host, mut c) = typist();
    c.on_parsed(T0 + 3, open("s1", 1), &mut host);
    let last = T0 + 3 + WRITE_WINDOW_MS - 1;
    assert!(c
        .on_parsed(last, type_into("s1", b"a"), &mut host)
        .send
        .is_empty());
    let step = c.on_parsed(last + 1, type_into("s1", b"b"), &mut host);
    assert_eq!(codes(&step), vec![WireCode::PermissionDenied]);
    assert_eq!(host.typed.len(), 1);
    // A fresh signature opens it again.
    let step = c.on_parsed(last + 2, open("s1", 2), &mut host);
    assert!(window_of(&step).is_some());
}

#[test]
fn a_replayed_input_open_is_refused() {
    let (mut host, mut c) = typist();
    assert!(window_of(&c.on_parsed(T0 + 3, open("s1", 5), &mut host)).is_some());
    // The same bytes again, and an older counter signed correctly, both fail.
    let again = c.on_parsed(T0 + 4, open("s1", 5), &mut host);
    assert_eq!(codes(&again), vec![WireCode::AuthFailed]);
    let older = c.on_parsed(T0 + 5, open("s1", 4), &mut host);
    assert_eq!(codes(&older), vec![WireCode::AuthFailed]);
    assert!(window_of(&c.on_parsed(T0 + 6, open("s1", 6), &mut host)).is_some());
}

#[test]
fn a_signature_for_another_connection_session_key_or_device_is_refused() {
    let (mut host, mut c) = typist();
    let other_connection = open_signed("s1", 1, [7; 16], &signing_key(5));
    let other_session = {
        let bytes = transcript::action(ID, &LABEL, 2, Action::InputOpen, &["s2"]).unwrap();
        message(
            30,
            Body::InputOpen {
                session_id: "s1".into(),
                counter: 2,
                signature: sign(&signing_key(5), &bytes),
            },
        )
    };
    let other_key = open_signed("s1", 3, LABEL, &signing_key(6));
    for (i, attempt) in [other_connection, other_session, other_key]
        .into_iter()
        .enumerate()
    {
        let step = c.on_parsed(T0 + 3 + i as u64, attempt, &mut host);
        assert_eq!(codes(&step), vec![WireCode::AuthFailed], "attempt {i}");
        assert!(window_of(&step).is_none(), "attempt {i}");
        // Three wrong answers in a row end it; each looks like the others.
        assert_eq!(step.close, i == 2, "attempt {i}");
    }
    assert!(host.typed.is_empty());
}

#[test]
fn the_third_bad_signature_in_a_row_ends_the_connection() {
    let (mut host, mut c) = typist();
    let bad = |n: u64| open_signed("s1", n, LABEL, &signing_key(6));
    assert!(!c.on_parsed(T0 + 3, bad(1), &mut host).close);
    assert!(!c.on_parsed(T0 + 4, bad(2), &mut host).close);
    let step = c.on_parsed(T0 + 5, bad(3), &mut host);
    assert!(step.close && step.failure);
    assert_eq!(codes(&step), vec![WireCode::AuthFailed]);
}

#[test]
fn a_good_signature_forgives_the_earlier_bad_ones() {
    let (mut host, mut c) = typist();
    let bad = |n: u64| open_signed("s1", n, LABEL, &signing_key(6));
    c.on_parsed(T0 + 3, bad(1), &mut host);
    c.on_parsed(T0 + 4, bad(2), &mut host);
    assert!(window_of(&c.on_parsed(T0 + 5, open("s1", 3), &mut host)).is_some());
    assert!(!c.on_parsed(T0 + 6, bad(4), &mut host).close);
    assert!(!c.on_parsed(T0 + 7, bad(5), &mut host).close);
}

#[test]
fn opening_a_session_that_is_not_watched_is_not_found() {
    let (mut host, mut c) = typist();
    let step = c.on_parsed(T0 + 3, open("admin-shell", 1), &mut host);
    assert_eq!(codes(&step), vec![WireCode::NotFound]);
    host.terminals.push(("s3".into(), vec![]));
    let step = c.on_parsed(T0 + 4, open("s3", 1), &mut host);
    assert_eq!(
        codes(&step),
        vec![WireCode::NotFound],
        "seen, but not attached"
    );
}

#[test]
fn detaching_or_attaching_again_ends_the_window() {
    let (mut host, mut c) = typist();
    c.on_parsed(T0 + 3, open("s1", 1), &mut host);
    c.on_parsed(
        T0 + 4,
        message(
            50,
            Body::Detach {
                session_id: "s1".into(),
            },
        ),
        &mut host,
    );
    let step = c.on_parsed(T0 + 5, type_into("s1", b"a"), &mut host);
    assert_eq!(codes(&step), vec![WireCode::PermissionDenied]);
    c.on_parsed(T0 + 6, open("s2", 2), &mut host);
    c.on_parsed(T0 + 7, attach("s2", None), &mut host);
    let step = c.on_parsed(T0 + 8, type_into("s2", b"a"), &mut host);
    assert_eq!(codes(&step), vec![WireCode::PermissionDenied]);
    assert!(host.typed.is_empty());
}

#[test]
fn taking_the_terminal_write_tier_away_ends_typing_at_once() {
    let (mut host, mut c) = typist();
    c.on_parsed(T0 + 3, open("s1", 1), &mut host);
    assert!(host.devices.set_tiers(ID, &[Tier::Read, Tier::Terminal]));
    let step = c.on_parsed(T0 + 4, type_into("s1", b"a"), &mut host);
    assert_eq!(codes(&step), vec![WireCode::PermissionDenied]);
    assert!(host.typed.is_empty());
    // Giving the tier back later does not bring the old window back.
    assert!(host
        .devices
        .set_tiers(ID, &[Tier::Read, Tier::Terminal, Tier::TerminalWrite]));
    let step = c.on_parsed(T0 + 5, type_into("s1", b"b"), &mut host);
    assert_eq!(codes(&step), vec![WireCode::PermissionDenied]);
    assert!(host.typed.is_empty());
}

#[test]
fn typing_into_a_session_that_ended_is_not_found() {
    let (mut host, mut c) = typist();
    c.on_parsed(T0 + 3, open("s1", 1), &mut host);
    host.terminals.retain(|(id, _)| id != "s1");
    let step = c.on_parsed(T0 + 4, type_into("s1", b"a"), &mut host);
    assert_eq!(codes(&step), vec![WireCode::NotFound]);
}

// --- Opening a terminal on the PC from the phone (tier `terminalCreate`) ---

fn creator() -> (Fake, Connection) {
    let mut host = Fake::with_device(&[
        Tier::Read,
        Tier::Terminal,
        Tier::TerminalWrite,
        Tier::TerminalCreate,
    ]);
    let c = ready(&mut host);
    (host, c)
}

fn create_signed(counter: u64, label: [u8; 16], key: &SigningKey) -> Parsed {
    let bytes = transcript::action(ID, &label, counter, Action::SessionCreate, &[]).unwrap();
    message(
        60 + counter,
        Body::SessionCreate {
            counter,
            signature: sign(key, &bytes),
        },
    )
}

fn create(counter: u64) -> Parsed {
    create_signed(counter, LABEL, &signing_key(5))
}

fn close_of(session: &str) -> Parsed {
    message(
        70,
        Body::SessionClose {
            session_id: session.into(),
        },
    )
}

fn created_id(step: &Step) -> Option<String> {
    step.send.iter().find_map(|m| match &m.body {
        Body::SessionCreated { session_id } => Some(session_id.clone()),
        _ => None,
    })
}

#[test]
fn a_signed_create_opens_a_session_and_names_it() {
    let (mut host, mut c) = creator();
    let step = c.on_parsed(T0 + 3, create(1), &mut host);
    assert_eq!(created_id(&step), Some("new1".into()));
    assert_eq!(step.send[0].id, 61, "the reply repeats the id");
    assert_eq!(host.created, vec!["new1".to_string()]);
}

#[test]
fn a_device_without_the_terminal_create_tier_may_not_create_or_close() {
    let mut host = Fake::with_device(&[Tier::Read, Tier::Terminal, Tier::TerminalWrite]);
    let mut c = ready(&mut host);
    let step = c.on_parsed(T0 + 3, create(1), &mut host);
    assert_eq!(codes(&step), vec![WireCode::PermissionDenied]);
    let step = c.on_parsed(T0 + 4, close_of("new1"), &mut host);
    assert_eq!(codes(&step), vec![WireCode::PermissionDenied]);
    assert!(host.created.is_empty() && host.closed.is_empty());
}

#[test]
fn terminal_create_means_nothing_without_the_tiers_under_it() {
    use crate::remote::devices::normalized;
    assert_eq!(
        normalized(&[Tier::Read, Tier::TerminalCreate]),
        vec![Tier::Read]
    );
    assert_eq!(
        normalized(&[Tier::Read, Tier::Terminal, Tier::TerminalCreate]),
        vec![Tier::Read, Tier::Terminal]
    );
    assert_eq!(
        normalized(&[Tier::TerminalCreate, Tier::TerminalWrite, Tier::Terminal]),
        vec![Tier::Terminal, Tier::TerminalWrite, Tier::TerminalCreate]
    );
}

#[test]
fn a_bad_signature_or_a_stale_counter_creates_nothing() {
    let (mut host, mut c) = creator();
    // Signed by another key.
    let step = c.on_parsed(T0 + 3, create_signed(1, LABEL, &signing_key(6)), &mut host);
    assert_eq!(codes(&step), vec![WireCode::AuthFailed]);
    // Signed for another connection.
    let step = c.on_parsed(
        T0 + 4,
        create_signed(2, [7; 16], &signing_key(5)),
        &mut host,
    );
    assert_eq!(codes(&step), vec![WireCode::AuthFailed]);
    assert!(host.created.is_empty());
    // A good one, then the same counter again.
    assert!(created_id(&c.on_parsed(T0 + 5, create(3), &mut host)).is_some());
    let step = c.on_parsed(T0 + 6, create(3), &mut host);
    assert_eq!(codes(&step), vec![WireCode::AuthFailed]);
    assert_eq!(host.created.len(), 1);
}

#[test]
fn a_signature_made_for_typing_does_not_create_a_session() {
    let (mut host, mut c) = creator();
    let bytes = transcript::action(ID, &LABEL, 1, Action::InputOpen, &[]).unwrap();
    let step = c.on_parsed(
        T0 + 3,
        message(
            80,
            Body::SessionCreate {
                counter: 1,
                signature: sign(&signing_key(5), &bytes),
            },
        ),
        &mut host,
    );
    assert_eq!(codes(&step), vec![WireCode::AuthFailed]);
    assert!(host.created.is_empty());
}

#[test]
fn three_bad_signatures_in_a_row_end_the_connection() {
    let (mut host, mut c) = creator();
    let bad = |n| create_signed(n, LABEL, &signing_key(6));
    assert!(!c.on_parsed(T0 + 3, bad(1), &mut host).close);
    assert!(!c.on_parsed(T0 + 4, bad(2), &mut host).close);
    assert!(c.on_parsed(T0 + 5, bad(3), &mut host).close);
}

#[test]
fn the_hosts_limits_reach_the_phone_as_busy_and_rate_limited() {
    let (mut host, mut c) = creator();
    host.create_answer = Some(WireCode::Busy);
    let step = c.on_parsed(T0 + 3, create(1), &mut host);
    assert_eq!(codes(&step), vec![WireCode::Busy]);
    host.create_answer = Some(WireCode::RateLimited);
    let step = c.on_parsed(T0 + 4, create(2), &mut host);
    assert_eq!(codes(&step), vec![WireCode::RateLimited]);
    // The connection stays open and the counter is used up.
    host.create_answer = None;
    assert!(created_id(&c.on_parsed(T0 + 5, create(3), &mut host)).is_some());
}

#[test]
fn a_created_session_can_be_watched_and_then_closed_by_the_phone_that_made_it() {
    let (mut host, mut c) = creator();
    let step = c.on_parsed(T0 + 3, create(1), &mut host);
    let session = created_id(&step).unwrap();
    c.on_parsed(T0 + 4, attach(&session, None), &mut host);
    assert!(c.is_watching());
    let step = c.on_parsed(T0 + 5, close_of(&session), &mut host);
    assert!(step
        .send
        .iter()
        .any(|m| matches!(&m.body, Body::Detach { session_id } if session_id == &session)));
    assert!(!c.is_watching(), "closing ends the watching");
    assert_eq!(host.closed, vec![(ID.to_string(), session)]);
}

#[test]
fn closing_a_session_the_device_did_not_create_is_not_found() {
    let (mut host, mut c) = creator();
    host.terminals.push(("mine-on-the-pc".into(), vec![]));
    let step = c.on_parsed(T0 + 3, close_of("mine-on-the-pc"), &mut host);
    assert_eq!(codes(&step), vec![WireCode::NotFound]);
    assert!(host.closed.is_empty());
}

#[test]
fn losing_the_create_tier_stops_creating_at_once() {
    let (mut host, mut c) = creator();
    assert!(created_id(&c.on_parsed(T0 + 3, create(1), &mut host)).is_some());
    assert!(host
        .devices
        .set_tiers(ID, &[Tier::Read, Tier::Terminal, Tier::TerminalWrite]));
    let step = c.on_parsed(T0 + 4, create(2), &mut host);
    assert_eq!(codes(&step), vec![WireCode::PermissionDenied]);
    assert_eq!(host.created.len(), 1);
}

// --- Starting, stopping and restarting projects (tier `actions`) ---

fn doer() -> (Fake, Connection) {
    let mut host = Fake::with_device(&[Tier::Read, Tier::Actions]);
    host.log_list = vec![LogInfo {
        id: "20240101T000000Z-aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".into(),
        started_at: 1_700_000_000,
        size: 12,
    }];
    host.log_bytes = b"hello, world".to_vec();
    let c = ready(&mut host);
    (host, c)
}

fn action_signed(
    counter: u64,
    action: Action,
    parameters: &[&str],
    label: [u8; 16],
    key: &SigningKey,
) -> Vec<u8> {
    let bytes = transcript::action(ID, &label, counter, action, parameters).unwrap();
    sign(key, &bytes)
}

fn start_of(project: &str, counter: u64) -> Parsed {
    message(
        100 + counter,
        Body::ProjectStart {
            project_id: project.into(),
            counter,
            signature: action_signed(
                counter,
                Action::ProjectStart,
                &[project],
                LABEL,
                &signing_key(5),
            ),
        },
    )
}

fn stop_of(project: &str, counter: u64) -> Parsed {
    message(
        100 + counter,
        Body::ProjectStop {
            project_id: project.into(),
            counter,
            signature: action_signed(
                counter,
                Action::ProjectStop,
                &[project],
                LABEL,
                &signing_key(5),
            ),
        },
    )
}

fn restart_of(project: &str, counter: u64) -> Parsed {
    message(
        100 + counter,
        Body::ProjectRestart {
            project_id: project.into(),
            counter,
            signature: action_signed(
                counter,
                Action::ProjectRestart,
                &[project],
                LABEL,
                &signing_key(5),
            ),
        },
    )
}

const LOG: &str = "20240101T000000Z-aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";

fn read_of(project: &str, log: &str, offset: u64, length: u32, counter: u64) -> Parsed {
    message(
        100 + counter,
        Body::LogsRead {
            project_id: project.into(),
            log_id: log.into(),
            offset,
            length,
            counter,
            signature: action_signed(
                counter,
                Action::LogsRead,
                &[project, log],
                LABEL,
                &signing_key(5),
            ),
        },
    )
}

fn project_event(step: &Step) -> Option<(String, ProjectState)> {
    step.send.iter().find_map(|m| match &m.body {
        Body::Event {
            event: Event::ProjectState { project_id, state },
        } => Some((project_id.clone(), *state)),
        _ => None,
    })
}

#[test]
fn a_signed_start_stop_and_restart_are_answered_by_the_event_for_the_new_state() {
    let (mut host, mut c) = doer();
    let step = c.on_parsed(T0 + 3, start_of("web", 1), &mut host);
    assert_eq!(
        project_event(&step),
        Some(("web".into(), ProjectState::Starting))
    );
    assert_eq!(step.send[0].id, 101, "the reply repeats the id");
    let step = c.on_parsed(T0 + 4, stop_of("web", 2), &mut host);
    assert_eq!(
        project_event(&step),
        Some(("web".into(), ProjectState::Stopped))
    );
    let step = c.on_parsed(T0 + 5, restart_of("web", 3), &mut host);
    assert_eq!(
        project_event(&step),
        Some(("web".into(), ProjectState::Starting))
    );
    assert_eq!(
        host.done,
        vec![
            ("web".to_string(), ProjectAction::Start),
            ("web".to_string(), ProjectAction::Stop),
            ("web".to_string(), ProjectAction::Restart),
        ]
    );
}

#[test]
fn a_device_without_the_actions_tier_may_do_and_read_nothing_to_projects() {
    let mut host = Fake::with_device(&[Tier::Read, Tier::Terminal, Tier::TerminalWrite]);
    host.log_bytes = b"x".to_vec();
    let mut c = ready(&mut host);
    for (n, parsed) in [
        start_of("web", 1),
        stop_of("web", 2),
        restart_of("web", 3),
        message(
            9,
            Body::LogsList {
                project_id: "web".into(),
            },
        ),
        read_of("web", LOG, 0, 10, 4),
    ]
    .into_iter()
    .enumerate()
    {
        let step = c.on_parsed(T0 + 3 + n as u64, parsed, &mut host);
        assert_eq!(
            codes(&step),
            vec![WireCode::PermissionDenied],
            "message {n}"
        );
    }
    assert!(host.done.is_empty());
}

#[test]
fn actions_are_a_tier_of_their_own() {
    use crate::remote::devices::normalized;
    assert_eq!(
        normalized(&[Tier::Read, Tier::Actions]),
        vec![Tier::Read, Tier::Actions]
    );
    // Actions alone give no view of any terminal.
    let (mut host, mut c) = doer();
    let step = c.on_parsed(
        T0 + 3,
        message(
            5,
            Body::OutputAttach {
                session_id: "s1".into(),
                from_seq: None,
            },
        ),
        &mut host,
    );
    assert_eq!(codes(&step), vec![WireCode::PermissionDenied]);
}

#[test]
fn a_replayed_action_is_refused() {
    let (mut host, mut c) = doer();
    assert!(project_event(&c.on_parsed(T0 + 3, start_of("web", 1), &mut host)).is_some());
    // The same message again, and an older counter.
    let step = c.on_parsed(T0 + 4, start_of("web", 1), &mut host);
    assert_eq!(codes(&step), vec![WireCode::AuthFailed]);
    assert!(project_event(&c.on_parsed(T0 + 5, start_of("web", 5), &mut host)).is_some());
    let step = c.on_parsed(T0 + 6, stop_of("web", 4), &mut host);
    assert_eq!(codes(&step), vec![WireCode::AuthFailed]);
    assert_eq!(host.done.len(), 2);
}

#[test]
fn a_signature_does_one_thing_to_one_project_on_one_connection() {
    // Each case on its own connection: three bad signatures in a row end one.
    let refused = |parsed: Parsed| {
        let (mut host, mut c) = doer();
        let step = c.on_parsed(T0 + 3, parsed, &mut host);
        assert_eq!(codes(&step), vec![WireCode::AuthFailed]);
        assert!(host.done.is_empty());
    };
    // A stop signature sent as a start.
    refused(message(
        1,
        Body::ProjectStart {
            project_id: "web".into(),
            counter: 1,
            signature: action_signed(1, Action::ProjectStop, &["web"], LABEL, &signing_key(5)),
        },
    ));
    // A signature for one project sent for another.
    refused(message(
        2,
        Body::ProjectStart {
            project_id: "api".into(),
            counter: 2,
            signature: action_signed(2, Action::ProjectStart, &["web"], LABEL, &signing_key(5)),
        },
    ));
    // Another connection's, another key's.
    refused(message(
        3,
        Body::ProjectStart {
            project_id: "web".into(),
            counter: 3,
            signature: action_signed(3, Action::ProjectStart, &["web"], [7; 16], &signing_key(5)),
        },
    ));
    refused(message(
        3,
        Body::ProjectStart {
            project_id: "web".into(),
            counter: 3,
            signature: action_signed(3, Action::ProjectStart, &["web"], LABEL, &signing_key(6)),
        },
    ));
}

#[test]
fn a_signature_for_typing_or_for_a_log_does_not_start_a_project() {
    let (mut host, mut c) = doer();
    for action in [Action::InputOpen, Action::SessionCreate, Action::LogsRead] {
        let signature = action_signed(1, action, &["web"], LABEL, &signing_key(5));
        let parsed = message(
            1,
            Body::ProjectStart {
                project_id: "web".into(),
                counter: 1,
                signature,
            },
        );
        assert_eq!(
            codes(&c.on_parsed(T0 + 3, parsed, &mut host)),
            vec![WireCode::AuthFailed]
        );
    }
    assert!(host.done.is_empty());
}

#[test]
fn what_the_host_refuses_reaches_the_phone_and_the_counter_is_still_spent() {
    let (mut host, mut c) = doer();
    host.action_answer = Some(WireCode::NotFound);
    let step = c.on_parsed(T0 + 3, start_of("gone", 1), &mut host);
    assert_eq!(codes(&step), vec![WireCode::NotFound]);
    host.action_answer = None;
    // The signed message was used up, even though the host said no.
    let step = c.on_parsed(T0 + 4, start_of("web", 1), &mut host);
    assert_eq!(codes(&step), vec![WireCode::AuthFailed]);
    assert!(project_event(&c.on_parsed(T0 + 5, start_of("web", 2), &mut host)).is_some());
}

#[test]
fn the_list_of_logs_needs_no_signature_and_the_text_of_one_does() {
    let (mut host, mut c) = doer();
    let step = c.on_parsed(
        T0 + 3,
        message(
            8,
            Body::LogsList {
                project_id: "web".into(),
            },
        ),
        &mut host,
    );
    match &step.send[0].body {
        Body::Logs { project_id, logs } => {
            assert_eq!(project_id, "web");
            assert_eq!(logs.len(), 1);
            assert_eq!(logs[0].size, 12);
        }
        other => panic!("{other:?}"),
    }
    // Reading is signed for this project and this log.
    let step = c.on_parsed(T0 + 4, read_of("web", LOG, 0, 5, 1), &mut host);
    match &step.send[0].body {
        Body::LogChunk {
            offset, data, end, ..
        } => assert_eq!((*offset, data.as_slice(), *end), (0, &b"hello"[..], false)),
        other => panic!("{other:?}"),
    }
    let step = c.on_parsed(T0 + 5, read_of("web", LOG, 5, 100, 2), &mut host);
    match &step.send[0].body {
        Body::LogChunk {
            offset, data, end, ..
        } => assert_eq!((*offset, data.as_slice(), *end), (5, &b", world"[..], true)),
        other => panic!("{other:?}"),
    }
    // A signature for another log is no signature for this one.
    let other = "20240102T000000Z-bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb";
    let signature = action_signed(3, Action::LogsRead, &["web", other], LABEL, &signing_key(5));
    let parsed = message(
        3,
        Body::LogsRead {
            project_id: "web".into(),
            log_id: LOG.into(),
            offset: 0,
            length: 5,
            counter: 3,
            signature,
        },
    );
    assert_eq!(
        codes(&c.on_parsed(T0 + 6, parsed, &mut host)),
        vec![WireCode::AuthFailed]
    );
}

/// The texts of the alerts in a step, each checked to be a message nobody asked for.
fn alert_texts(step: Step) -> Vec<String> {
    assert!(!step.close && !step.failure);
    step.send
        .into_iter()
        .map(|m| match (m.id, m.body) {
            (
                0,
                Body::Event {
                    event: Event::Alert { message, .. },
                },
            ) => message,
            other => panic!("not an alert: {other:?}"),
        })
        .collect()
}

#[test]
fn a_connected_phone_gets_each_new_alert_once_and_none_from_before() {
    let mut host = Fake::with_device(&[Tier::Read]);
    host.alert("before");
    let mut c = ready(&mut host);
    assert!(alert_texts(c.tick(T0 + 2, &mut host)).is_empty());
    host.alert("one");
    host.alert("two");
    assert_eq!(alert_texts(c.tick(T0 + 3, &mut host)), ["one", "two"]);
    assert!(alert_texts(c.tick(T0 + 4, &mut host)).is_empty());
}

#[test]
fn a_device_without_the_read_tier_gets_no_alert_even_after_getting_it_back() {
    let mut host = Fake::with_device(&[Tier::Read]);
    let mut c = ready(&mut host);
    assert!(host.devices.set_tiers(ID, &[]));
    host.alert("while it may not read");
    assert!(alert_texts(c.tick(T0 + 2, &mut host)).is_empty());
    assert!(host.devices.set_tiers(ID, &[Tier::Read]));
    assert!(alert_texts(c.tick(T0 + 3, &mut host)).is_empty());
    host.alert("now");
    assert_eq!(alert_texts(c.tick(T0 + 4, &mut host)), ["now"]);
}

#[test]
fn an_alert_does_not_reach_a_connection_that_has_not_authenticated() {
    let mut host = Fake::with_device(&[Tier::Read]);
    let mut c = connection();
    c.on_parsed(T0, hello(), &mut host);
    host.alert("secret project");
    assert_eq!(c.tick(T0 + 1, &mut host), Step::default());
}

fn asks(id: &str, command: &str) -> Approval {
    Approval {
        approval_id: id.into(),
        tab: Some("agent".into()),
        tool: "run_command".into(),
        target: "main".into(),
        folder: Some("C:\\code\\web".into()),
        detail: command.into(),
        seconds: 60,
    }
}

/// An answer signed over `seen`, for the request `id`.
fn answer_to(id: &str, seen: &Approval, allow: bool, counter: u64, key: &SigningKey) -> Parsed {
    let action = if allow {
        Action::ApprovalAllow
    } else {
        Action::ApprovalDeny
    };
    let signature = action_signed(counter, action, &seen.parameters(), LABEL, key);
    let approval_id = id.to_owned();
    message(
        70 + counter,
        if allow {
            Body::ApprovalAllow {
                approval_id,
                counter,
                signature,
            }
        } else {
            Body::ApprovalDeny {
                approval_id,
                counter,
                signature,
            }
        },
    )
}

fn answer(seen: &Approval, allow: bool, counter: u64) -> Parsed {
    answer_to(&seen.approval_id, seen, allow, counter, &signing_key(5))
}

fn closed(id: u64, approval_id: &str) -> Message {
    Message::new(
        id,
        Body::ApprovalClosed {
            approval_id: approval_id.into(),
        },
    )
}

#[test]
fn a_request_reaches_the_phone_once_and_its_signed_answer_counts() {
    for allow in [true, false] {
        let mut host = Fake::with_device(&[Tier::Read, Tier::Approvals]);
        // Already open when the phone connects.
        let first = asks("1", "npm test");
        host.approval = Some(first.clone());
        let mut c = ready(&mut host);
        let step = c.tick(T0 + 2, &mut host);
        assert_eq!(step.send, [Message::new(0, Body::Approval(first.clone()))]);
        // Fewer seconds left isn't a new request.
        host.approval = Some(Approval {
            seconds: 12,
            ..first.clone()
        });
        assert_eq!(c.tick(T0 + 3, &mut host), Step::default());
        let step = c.on_parsed(T0 + 4, answer(&first, allow, 1), &mut host);
        assert_eq!(step.send, [closed(71, "1")]);
        assert_eq!(host.answers, [("1".to_owned(), allow)]);
        assert_eq!(c.tick(T0 + 5, &mut host), Step::default());
    }
}

#[test]
fn a_request_that_closes_is_taken_off_the_phone_and_can_no_longer_be_answered() {
    let mut host = Fake::with_device(&[Tier::Read, Tier::Approvals]);
    let mut c = ready(&mut host);
    let (first, second) = (asks("1", "dir"), asks("2", "del /s /q ."));
    host.approval = Some(first.clone());
    c.tick(T0 + 2, &mut host);
    // Answered on the PC, and the next one is open before the phone hears of it.
    host.approval = Some(second.clone());
    let step = c.on_parsed(T0 + 3, answer(&first, true, 1), &mut host);
    assert_eq!(codes(&step), [WireCode::NotFound]);
    // Not even by naming the new one, which this phone was not shown.
    let step = c.on_parsed(T0 + 4, answer(&second, true, 2), &mut host);
    assert_eq!(codes(&step), [WireCode::NotFound]);
    assert!(host.answers.is_empty());
    let step = c.tick(T0 + 5, &mut host);
    assert_eq!(
        step.send,
        [closed(0, "1"), Message::new(0, Body::Approval(second))]
    );
    host.approval = None;
    assert_eq!(c.tick(T0 + 6, &mut host).send, [closed(0, "2")]);
}

#[test]
fn an_answer_is_worth_something_only_for_the_text_the_phone_was_shown() {
    let real = asks("1", "del /s /q .");
    let changes: [fn(&mut Approval); 6] = [
        |a| a.approval_id = "2".into(),
        |a| a.tab = None,
        |a| a.tool = "free_port".into(),
        |a| a.target = "other".into(),
        |a| a.folder = None,
        |a| a.detail = "dir".into(),
    ];
    for change in changes {
        let mut host = Fake::with_device(&[Tier::Approvals]);
        let mut c = ready(&mut host);
        host.approval = Some(real.clone());
        c.tick(T0 + 2, &mut host);
        let mut seen = real.clone();
        change(&mut seen);
        let signed = answer_to("1", &seen, true, 1, &signing_key(5));
        let step = c.on_parsed(T0 + 3, signed, &mut host);
        assert_eq!(codes(&step), [WireCode::AuthFailed], "{seen:?}");
        assert!(host.answers.is_empty());
    }
}

#[test]
fn a_denial_is_no_approval_and_a_used_or_foreign_signature_answers_nothing() {
    let mut host = Fake::with_device(&[Tier::Approvals]);
    let mut c = ready(&mut host);
    let request = asks("1", "dir");
    host.approval = Some(request.clone());
    c.tick(T0 + 2, &mut host);
    // The signature of a denial, sent as an approval.
    let signature = action_signed(
        1,
        Action::ApprovalDeny,
        &request.parameters(),
        LABEL,
        &signing_key(5),
    );
    let turned = message(
        9,
        Body::ApprovalAllow {
            approval_id: "1".into(),
            counter: 1,
            signature,
        },
    );
    let step = c.on_parsed(T0 + 3, turned, &mut host);
    assert_eq!(codes(&step), [WireCode::AuthFailed]);
    let other_phone = answer_to("1", &request, true, 1, &signing_key(6));
    let step = c.on_parsed(T0 + 4, other_phone, &mut host);
    assert_eq!(codes(&step), [WireCode::AuthFailed]);
    // The third bad one in a row ends the connection.
    let step = c.on_parsed(T0 + 5, answer(&request, true, 0), &mut host);
    assert!(step.close && step.failure);
    assert!(host.answers.is_empty());
}

#[test]
fn a_replayed_approval_is_refused() {
    let mut host = Fake::with_device(&[Tier::Approvals]);
    let mut c = ready(&mut host);
    let request = asks("1", "dir");
    host.approval = Some(request.clone());
    c.tick(T0 + 2, &mut host);
    c.on_parsed(T0 + 3, answer(&request, true, 1), &mut host);
    // Even if the very same request were open again.
    host.approval = Some(request.clone());
    c.tick(T0 + 4, &mut host);
    let step = c.on_parsed(T0 + 5, answer(&request, true, 1), &mut host);
    assert_eq!(codes(&step), [WireCode::AuthFailed]);
    assert_eq!(host.answers.len(), 1);
}

#[test]
fn a_device_without_the_approvals_tier_sees_and_answers_no_request() {
    let every_other = [
        Tier::Read,
        Tier::Actions,
        Tier::Terminal,
        Tier::TerminalWrite,
        Tier::TerminalCreate,
    ];
    let mut host = Fake::with_device(&every_other);
    let mut c = ready(&mut host);
    let request = asks("1", "dir");
    host.approval = Some(request.clone());
    assert_eq!(c.tick(T0 + 2, &mut host), Step::default());
    let step = c.on_parsed(T0 + 3, answer(&request, true, 1), &mut host);
    assert_eq!(codes(&step), [WireCode::PermissionDenied]);
    assert!(host.answers.is_empty());
}

#[test]
fn taking_the_approvals_tier_away_closes_the_request_on_the_phone_at_once() {
    let mut host = Fake::with_device(&[Tier::Read, Tier::Approvals]);
    let mut c = ready(&mut host);
    let request = asks("1", "dir");
    host.approval = Some(request.clone());
    c.tick(T0 + 2, &mut host);
    assert!(host.devices.set_tiers(ID, &[Tier::Read]));
    let step = c.on_parsed(T0 + 3, answer(&request, true, 1), &mut host);
    assert_eq!(codes(&step), [WireCode::PermissionDenied]);
    assert_eq!(c.tick(T0 + 4, &mut host).send, [closed(0, "1")]);
    assert!(host.answers.is_empty());
}

#[test]
fn a_request_does_not_reach_a_connection_that_has_not_authenticated() {
    let mut host = Fake::with_device(&[Tier::Read, Tier::Approvals]);
    host.approval = Some(asks("1", "secret command"));
    let mut c = connection();
    c.on_parsed(T0, hello(), &mut host);
    assert_eq!(c.tick(T0 + 1, &mut host), Step::default());
}

#[test]
fn ready_names_the_approvals_tier_only_in_its_own_field() {
    // An iShell from before the tier refuses a tier name it doesn't know.
    let mut host = Fake::with_device(&[Tier::Read, Tier::Approvals]);
    let mut c = connection();
    c.on_parsed(T0, hello(), &mut host);
    let step = c.on_parsed(T0 + 1, auth_with(&signing_key(5), LABEL), &mut host);
    assert_eq!(
        step.send[0].body,
        Body::Ready {
            device_id: ID.into(),
            tiers: vec![Tier::Read],
            approvals: true,
        }
    );
}
