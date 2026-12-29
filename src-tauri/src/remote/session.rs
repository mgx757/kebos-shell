//! One phone connection, as a state machine with no socket in it: a parsed
//! message goes in, the messages to send come out, with whether to end the
//! connection. The listener does the reading, the writing and the clock; this
//! decides what each message means (docs/protocol/v1.md, threat model 3c).
use super::{
    devices::{hex_decode, normalized, Device},
    pairing::Refused,
    protocol::transcript::Action,
    protocol::{
        transcript, verify, Approval, Body, Event, LogInfo, Message, Parsed, ProjectState, Tier,
        WireCode, MAX_FRAME, PRE_AUTH_MAX, VERSION,
    },
};

pub const APP: &str = "kebos-shell";
/// Messages a connection may send in one second.
pub const MESSAGES_PER_SECOND: u32 = 20;
/// Silence that ends a connection, in milliseconds.
pub const IDLE_MS: u64 = 5 * 60 * 1000;
/// From connecting to the phone's `hello`, in milliseconds.
pub const HANDSHAKE_MS: u64 = 5 * 1000;
/// From connecting to `ready` or `pairPending`, in milliseconds. The phone
/// signs its answer with Face ID, which takes a person a while.
pub const SIGN_IN_MS: u64 = 30 * 1000;
/// The tiers this build can serve. A device's other tiers are kept in its
/// record and take effect when their messages exist.
pub const SUPPORTED_TIERS: [Tier; 5] = [
    Tier::Read,
    Tier::Actions,
    Tier::Terminal,
    Tier::TerminalWrite,
    Tier::TerminalCreate,
];
/// How long one signed `input.open` lets a phone type into a session, in milliseconds.
pub const WRITE_WINDOW_MS: u64 = 300 * 1000;
/// Signatures in a row that may fail before the connection ends.
const BAD_SIGNATURES: u8 = 3;
/// Sessions one connection may watch at once.
pub const MAX_ATTACHED: usize = 4;
/// The history sent when a phone attaches without a sequence number.
pub const BACKLOG: usize = 256 * 1024;
/// Output sent but not acknowledged, per session, before sending pauses.
pub const WINDOW: u64 = 512 * 1024;
/// One `output` message carries at most this much (the protocol's limit is 64 KiB).
pub const SLICE: usize = 48 * 1024;
/// `output` messages sent per session each time the connection is pumped.
const PER_PUMP: usize = 8;

/// What a connection asks of the app.
pub trait Host {
    fn device(&self, id: &str) -> Option<Device>;
    /// A device authenticated.
    fn touch(&mut self, id: &str);
    /// A phone offers to pair. The ticket to poll with and the code to show.
    fn offer_pairing(
        &mut self,
        token: &str,
        public_key: &[u8],
        name: &str,
    ) -> Result<(u64, String), Refused>;
    fn pairing_outcome(&mut self, ticket: u64) -> PairOutcome;
    /// The `snapshot` body.
    fn snapshot(&self) -> Body;
    /// A number that changes whenever the snapshot would.
    fn snapshot_version(&self) -> u64;
    /// The number of the newest alert, 0 before the first.
    fn last_alert(&self) -> u64;
    /// The alerts numbered above `after`, oldest first, each with its number.
    fn alerts_since(&self, after: u64) -> Vec<(u64, Event)>;
    /// Where to start reading a session so at most `backlog` bytes of history
    /// come first. `None` when the session is gone or isn't one a phone may see.
    fn output_start(&self, session_id: &str, backlog: usize) -> Option<u64>;
    /// New output of a session after `after`, up to `max` bytes: the sequence
    /// number of its last chunk and the bytes. `None` as for `output_start`.
    fn output_since(&self, session_id: &str, after: u64, max: usize) -> Option<(u64, Vec<u8>)>;
    /// Types into a session the phone may see. `NotFound` when it is gone or
    /// isn't one a phone may see, `InvalidInput` when the bytes aren't text.
    fn write_input(&mut self, session_id: &str, data: &[u8]) -> Result<(), WireCode>;
    /// A device may now type into a session. Not called when it only extends
    /// the time it had.
    fn typing_opened(&mut self, device_id: &str);
    /// Resizes the session's terminal, with the same answers as `write_input`.
    fn resize(&mut self, session_id: &str, cols: u16, rows: u16) -> Result<(), WireCode>;
    /// Opens a new ordinary session (never administrator, never SSH) for a
    /// device and returns its id. The host keeps the limits: how many a device
    /// may have at once and how many in an hour (`Busy`, `RateLimited`).
    fn create_session(&mut self, device_id: &str) -> Result<String, WireCode>;
    /// Closes a session this device created. `NotFound` for any other.
    fn close_session(&mut self, device_id: &str, session_id: &str) -> Result<(), WireCode>;
    /// Starts, stops or restarts a project and says what state it is in now.
    /// `NotFound` for a project that doesn't exist.
    fn project_action(
        &mut self,
        device_id: &str,
        project_id: &str,
        action: ProjectAction,
    ) -> Result<ProjectState, WireCode>;
    /// The runs whose logs a project has, newest first.
    fn list_logs(&self, project_id: &str) -> Result<Vec<LogInfo>, WireCode>;
    /// Up to `length` bytes of one log from `offset`, and whether that is the end.
    fn read_log(
        &self,
        project_id: &str,
        log_id: &str,
        offset: u64,
        length: usize,
    ) -> Result<(Vec<u8>, bool), WireCode>;
    /// The agent's request that waits for an answer now, if a phone may see it.
    /// An id always means the same request, whose text never changes.
    fn approval(&self) -> Option<Approval>;
    /// Allows that request once, or denies it. `NotFound` when it is no longer
    /// the one waiting.
    fn answer_approval(
        &mut self,
        device_id: &str,
        approval_id: &str,
        allow: bool,
    ) -> Result<(), WireCode>;
}

/// An answer to an agent's request, as it arrived.
struct Answer {
    approval_id: String,
    allow: bool,
    counter: u64,
    signature: Vec<u8>,
}

/// Which piece of which log a phone asked for.
struct LogRange {
    project_id: String,
    log_id: String,
    offset: u64,
    length: u32,
}

/// What a phone may do to a project. Never edit, add or remove one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectAction {
    Start,
    Stop,
    Restart,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairOutcome {
    Waiting,
    /// The user allowed it; this is the new device's id.
    Added(String),
    Refused,
}

/// What to do after a message.
#[derive(Debug, Default, PartialEq)]
pub struct Step {
    pub send: Vec<Message>,
    pub close: bool,
    /// The peer did something only an attacker or a broken client does. The
    /// listener counts these by address.
    pub failure: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum Stage {
    AwaitHello,
    AwaitAuth,
    Pairing { ticket: u64, request: u64 },
    Ready { device_id: String },
    Done,
}

/// One terminal session a phone is watching.
#[derive(Debug)]
struct Attach {
    session_id: String,
    /// The last chunk sent.
    sent_seq: u64,
    /// (sequence number, total bytes sent up to and including it).
    in_flight: std::collections::VecDeque<(u64, u64)>,
    sent: u64,
    acked: u64,
    /// When typing stops being allowed, in the connection's clock. Set by a
    /// signed `input.open`; dies with the attachment, so with `detach`, a
    /// re-attach, a session that ended and the connection itself.
    write_until: Option<u64>,
}

pub struct Connection {
    cert_sha256: [u8; 32],
    app_version: String,
    label: [u8; 16],
    nonce: [u8; 32],
    stage: Stage,
    started: u64,
    last_traffic: u64,
    window_start: u64,
    in_window: u32,
    attached: Vec<Attach>,
    /// The highest signed counter accepted on this connection.
    counter: u64,
    /// Signatures that failed since the last good one.
    bad_signatures: u8,
    /// The newest alert this phone was sent, or that came before it connected.
    alerted: u64,
    /// The agent's request this phone was sent and not yet told is closed.
    approval: Option<String>,
}

fn say(id: u64, code: WireCode) -> Message {
    let text = match code {
        WireCode::InvalidInput => "That message isn't valid.",
        WireCode::PermissionDenied => "This device may not do that.",
        WireCode::AuthFailed => "Authentication failed.",
        WireCode::RateLimited => "Too many messages.",
        WireCode::UnsupportedVersion => "This protocol version isn't supported.",
        _ => "Something went wrong.",
    };
    Message::new(
        id,
        Body::Error {
            code,
            message: text.into(),
        },
    )
}

impl Connection {
    /// `label` and `nonce` must be random, new for every connection. `now` is in
    /// milliseconds, from any clock that only goes forward.
    pub fn new(
        now: u64,
        cert_sha256: [u8; 32],
        app_version: &str,
        label: [u8; 16],
        nonce: [u8; 32],
    ) -> Self {
        Self {
            cert_sha256,
            app_version: app_version.to_owned(),
            label,
            nonce,
            stage: Stage::AwaitHello,
            started: now,
            last_traffic: now,
            window_start: now,
            in_window: 0,
            attached: Vec::new(),
            counter: 0,
            bad_signatures: 0,
            alerted: 0,
            approval: None,
        }
    }

    /// The largest frame to accept now.
    pub fn frame_limit(&self) -> usize {
        match self.stage {
            Stage::Ready { .. } => MAX_FRAME,
            _ => PRE_AUTH_MAX,
        }
    }

    pub fn is_closed(&self) -> bool {
        self.stage == Stage::Done
    }

    /// The authenticated device, if there is one.
    pub fn device_id(&self) -> Option<&str> {
        match &self.stage {
            Stage::Ready { device_id } => Some(device_id),
            _ => None,
        }
    }

    fn ready(&self) -> bool {
        matches!(self.stage, Stage::Ready { .. })
    }

    fn end(&mut self, failure: bool) -> Step {
        self.stage = Stage::Done;
        Step {
            close: true,
            failure,
            ..Step::default()
        }
    }

    /// Ends the connection after telling the phone why.
    fn end_with(&mut self, id: u64, code: WireCode, failure: bool) -> Step {
        let mut step = self.end(failure);
        step.send.push(say(id, code));
        step
    }

    /// A frame that was refused for its size, or that can't be a frame.
    pub fn on_bad_frame(&mut self) -> Step {
        let failure = !self.ready();
        self.end(failure)
    }

    fn tiers(&self, host: &dyn Host) -> Vec<Tier> {
        let Stage::Ready { device_id } = &self.stage else {
            return Vec::new();
        };
        let held = host.device(device_id).map(|d| d.tiers).unwrap_or_default();
        normalized(&held)
            .into_iter()
            .filter(|t| SUPPORTED_TIERS.contains(t))
            .collect()
    }

    fn may_approve(&self, host: &dyn Host) -> bool {
        self.device_id()
            .and_then(|id| host.device(id))
            .is_some_and(|d| d.tiers.contains(&Tier::Approvals))
    }

    /// A frame arrived at `now`.
    pub fn on_parsed(&mut self, now: u64, parsed: Parsed, host: &mut dyn Host) -> Step {
        if self.stage == Stage::Done {
            return self.end(false);
        }
        self.last_traffic = now;
        if now.saturating_sub(self.window_start) >= 1000 {
            self.window_start = now;
            self.in_window = 0;
        }
        self.in_window += 1;
        if self.in_window > MESSAGES_PER_SECOND {
            return if self.ready() {
                Step {
                    send: vec![say(0, WireCode::RateLimited)],
                    ..Step::default()
                }
            } else {
                self.end(true)
            };
        }
        match parsed {
            Parsed::Invalid | Parsed::UnknownType { .. } if !self.ready() => self.end(true),
            Parsed::Invalid => Step {
                send: vec![say(0, WireCode::InvalidInput)],
                ..Step::default()
            },
            Parsed::UnknownType { id } => Step {
                send: vec![say(id, WireCode::InvalidInput)],
                ..Step::default()
            },
            Parsed::UnsupportedVersion { id } if self.ready() => Step {
                send: vec![say(id, WireCode::UnsupportedVersion)],
                ..Step::default()
            },
            Parsed::UnsupportedVersion { id } => {
                self.end_with(id, WireCode::UnsupportedVersion, false)
            }
            Parsed::Message(message) => self.on_message(now, message, host),
        }
    }

    fn on_message(&mut self, now: u64, message: Message, host: &mut dyn Host) -> Step {
        let id = message.id;
        match (&self.stage, message.body) {
            (Stage::AwaitHello, Body::Hello { protocol, .. }) => {
                if !protocol.contains(&VERSION) {
                    return self.end_with(id, WireCode::UnsupportedVersion, false);
                }
                self.stage = Stage::AwaitAuth;
                Step {
                    send: vec![
                        Message::new(
                            id,
                            Body::Hello {
                                app: APP.into(),
                                app_version: self.app_version.clone(),
                                protocol: vec![VERSION],
                            },
                        ),
                        Message::new(
                            id,
                            Body::Challenge {
                                nonce: self.nonce.to_vec(),
                                connection: self.label.to_vec(),
                            },
                        ),
                    ],
                    ..Step::default()
                }
            }
            (
                Stage::AwaitAuth,
                Body::Auth {
                    device_id,
                    signature,
                },
            ) => self.authenticate(id, device_id, &signature, host),
            (
                Stage::AwaitAuth,
                Body::Pair {
                    token,
                    public_key,
                    device_name,
                    signature,
                },
            ) => self.pair(id, &token, &public_key, &device_name, &signature, host),
            (Stage::Ready { .. }, body) => self.ready_message(now, id, body, host),
            (Stage::AwaitAuth | Stage::Pairing { .. }, Body::Ping {}) => Step {
                send: vec![Message::new(id, Body::Pong {})],
                ..Step::default()
            },
            _ => self.end(true),
        }
    }

    fn authenticate(
        &mut self,
        id: u64,
        device_id: String,
        signature: &[u8],
        host: &mut dyn Host,
    ) -> Step {
        let proved = host.device(&device_id).is_some_and(|device| {
            transcript::auth(&self.cert_sha256, &self.label, &self.nonce, &device_id)
                .is_some_and(|bytes| verify(&device.key(), &bytes, signature))
        });
        // An unknown device and a wrong signature get the same answer.
        if !proved {
            return self.end_with(id, WireCode::AuthFailed, true);
        }
        host.touch(&device_id);
        // Alerts have no time in them, so old ones would read as new.
        self.alerted = host.last_alert();
        self.stage = Stage::Ready {
            device_id: device_id.clone(),
        };
        let tiers = self.tiers(host);
        let mut send = vec![Message::new(
            id,
            Body::Ready {
                device_id,
                tiers: tiers.clone(),
                approvals: self.may_approve(host),
            },
        )];
        if tiers.contains(&Tier::Read) {
            send.push(Message::new(0, host.snapshot()));
        }
        Step {
            send,
            ..Step::default()
        }
    }

    fn pair(
        &mut self,
        id: u64,
        token: &str,
        public_key: &[u8],
        name: &str,
        signature: &[u8],
        host: &mut dyn Host,
    ) -> Step {
        let proved = transcript::pair(&self.cert_sha256, &self.label, token, public_key)
            .is_some_and(|bytes| verify(public_key, &bytes, signature));
        if !proved {
            return self.end_with(id, WireCode::AuthFailed, true);
        }
        match host.offer_pairing(token, public_key, name) {
            Err(Refused) => self.end_with(id, WireCode::PermissionDenied, true),
            Ok((ticket, code)) => {
                self.stage = Stage::Pairing {
                    ticket,
                    request: id,
                };
                Step {
                    send: vec![Message::new(id, Body::PairPending { code })],
                    ..Step::default()
                }
            }
        }
    }

    fn ready_message(&mut self, now: u64, id: u64, body: Body, host: &mut dyn Host) -> Step {
        let reply = |code| Step {
            send: vec![say(id, code)],
            ..Step::default()
        };
        let may_watch = self.tiers(host).contains(&Tier::Terminal);
        match body {
            Body::Ping {} => Step {
                send: vec![Message::new(id, Body::Pong {})],
                ..Step::default()
            },
            Body::Pong {} => Step::default(),
            Body::OutputAttach {
                session_id,
                from_seq,
            } => {
                if !may_watch {
                    return reply(WireCode::PermissionDenied);
                }
                let known = self.attached.iter().any(|a| a.session_id == session_id);
                if !known && self.attached.len() >= MAX_ATTACHED {
                    return reply(WireCode::Busy);
                }
                let Some(start) = host.output_start(&session_id, BACKLOG) else {
                    return reply(WireCode::NotFound);
                };
                self.attached.retain(|a| a.session_id != session_id);
                self.attached.push(Attach {
                    session_id,
                    sent_seq: from_seq.unwrap_or(start),
                    in_flight: Default::default(),
                    sent: 0,
                    acked: 0,
                    write_until: None,
                });
                self.pump(host)
            }
            Body::Ack { session_id, seq } => {
                if let Some(attach) = self
                    .attached
                    .iter_mut()
                    .find(|a| a.session_id == session_id)
                {
                    while let Some(&(at, total)) = attach.in_flight.front() {
                        if at > seq {
                            break;
                        }
                        attach.acked = total;
                        attach.in_flight.pop_front();
                    }
                }
                self.pump(host)
            }
            Body::Detach { session_id } => {
                self.attached.retain(|a| a.session_id != session_id);
                Step::default()
            }
            Body::ProjectStart {
                project_id,
                counter,
                signature,
            } => self.project_action(
                id,
                counter,
                &signature,
                project_id,
                ProjectAction::Start,
                host,
            ),
            Body::ProjectStop {
                project_id,
                counter,
                signature,
            } => self.project_action(
                id,
                counter,
                &signature,
                project_id,
                ProjectAction::Stop,
                host,
            ),
            Body::ProjectRestart {
                project_id,
                counter,
                signature,
            } => self.project_action(
                id,
                counter,
                &signature,
                project_id,
                ProjectAction::Restart,
                host,
            ),
            Body::LogsList { project_id } => {
                if !self.tiers(host).contains(&Tier::Actions) {
                    return reply(WireCode::PermissionDenied);
                }
                match host.list_logs(&project_id) {
                    Ok(logs) => Step {
                        send: vec![Message::new(id, Body::Logs { project_id, logs })],
                        ..Step::default()
                    },
                    Err(code) => reply(code),
                }
            }
            Body::LogsRead {
                project_id,
                log_id,
                offset,
                length,
                counter,
                signature,
            } => {
                let range = LogRange {
                    project_id,
                    log_id,
                    offset,
                    length,
                };
                self.read_log(id, range, counter, &signature, host)
            }
            Body::InputOpen {
                session_id,
                counter,
                signature,
            } => self.open_input(now, id, session_id, counter, &signature, host),
            Body::SessionCreate { counter, signature } => {
                self.create_terminal(id, counter, &signature, host)
            }
            Body::ApprovalAllow {
                approval_id,
                counter,
                signature,
            } => {
                let answer = Answer {
                    approval_id,
                    allow: true,
                    counter,
                    signature,
                };
                self.answer_approval(id, answer, host)
            }
            Body::ApprovalDeny {
                approval_id,
                counter,
                signature,
            } => {
                let answer = Answer {
                    approval_id,
                    allow: false,
                    counter,
                    signature,
                };
                self.answer_approval(id, answer, host)
            }
            Body::SessionClose { session_id } => self.close_terminal(id, session_id, host),
            Body::InputWrite { session_id, data } => {
                if !self.may_type(now, &session_id, host) {
                    return reply(WireCode::PermissionDenied);
                }
                match host.write_input(&session_id, &data) {
                    Ok(()) => Step::default(),
                    Err(code) => reply(code),
                }
            }
            Body::Resize {
                session_id,
                cols,
                rows,
            } => {
                if !self.may_type(now, &session_id, host) {
                    return reply(WireCode::PermissionDenied);
                }
                match host.resize(&session_id, cols, rows) {
                    Ok(()) => Step::default(),
                    Err(code) => reply(code),
                }
            }
            // Messages only the PC sends, and the handshake again.
            _ => reply(WireCode::InvalidInput),
        }
    }

    /// Whether typing into `session_id` is allowed right now: the device still
    /// holds the tier, the session is one this connection watches, and the
    /// window a signature opened has not run out. An expired window is dropped.
    fn may_type(&mut self, now: u64, session_id: &str, host: &dyn Host) -> bool {
        if !self.tiers(host).contains(&Tier::TerminalWrite) {
            // Losing the tier ends every window; getting it back opens none.
            for attach in &mut self.attached {
                attach.write_until = None;
            }
            return false;
        }
        let Some(attach) = self
            .attached
            .iter_mut()
            .find(|a| a.session_id == session_id)
        else {
            return false;
        };
        match attach.write_until {
            Some(until) if now < until => true,
            _ => {
                attach.write_until = None;
                false
            }
        }
    }

    /// `input.open`: a fresh signature, made with Face ID, over this device, this
    /// connection, a counter that went up and the session. It opens the window
    /// for that session only.
    fn open_input(
        &mut self,
        now: u64,
        id: u64,
        session_id: String,
        counter: u64,
        signature: &[u8],
        host: &mut dyn Host,
    ) -> Step {
        let reply = |code| Step {
            send: vec![say(id, code)],
            ..Step::default()
        };
        if !self.tiers(host).contains(&Tier::TerminalWrite) {
            return reply(WireCode::PermissionDenied);
        }
        if !self.attached.iter().any(|a| a.session_id == session_id) {
            return reply(WireCode::NotFound);
        }
        if let Err(step) = self.prove(
            id,
            counter,
            Action::InputOpen,
            &[&session_id],
            signature,
            host,
        ) {
            return step;
        }
        if let Some(attach) = self
            .attached
            .iter_mut()
            .find(|a| a.session_id == session_id)
        {
            let extended = attach.write_until.is_some_and(|until| now < until);
            attach.write_until = Some(now + WRITE_WINDOW_MS);
            if let (false, Some(device_id)) = (extended, self.device_id()) {
                host.typing_opened(device_id);
            }
        }
        Step {
            send: vec![Message::new(
                id,
                Body::InputWindow {
                    session_id,
                    seconds: (WRITE_WINDOW_MS / 1000) as u32,
                },
            )],
            ..Step::default()
        }
    }

    /// Checks a signed message: a signature over this device, this connection, a
    /// counter that went up and the parameters. A good one uses the counter up.
    /// A bad one is `auth_failed`, and the third in a row ends the connection.
    fn prove(
        &mut self,
        id: u64,
        counter: u64,
        action: Action,
        parameters: &[&str],
        signature: &[u8],
        host: &dyn Host,
    ) -> Result<(), Step> {
        let Stage::Ready { device_id } = &self.stage else {
            return Err(Step {
                send: vec![say(id, WireCode::InvalidInput)],
                ..Step::default()
            });
        };
        let device_id = device_id.clone();
        let proved = counter > self.counter
            && host
                .device(&device_id)
                .and_then(|d| hex_decode(&d.public_key))
                .zip(transcript::action(
                    &device_id,
                    &self.label,
                    counter,
                    action,
                    parameters,
                ))
                .is_some_and(|(key, bytes)| verify(&key, &bytes, signature));
        if proved {
            self.bad_signatures = 0;
            self.counter = counter;
            return Ok(());
        }
        self.bad_signatures += 1;
        Err(if self.bad_signatures >= BAD_SIGNATURES {
            self.end_with(id, WireCode::AuthFailed, true)
        } else {
            Step {
                send: vec![say(id, WireCode::AuthFailed)],
                ..Step::default()
            }
        })
    }

    /// `session.create`: a signature made with Face ID, and the device's
    /// `terminalCreate` tier. The host opens the session and keeps the limits.
    /// `project.start`, `stop` and `restart`: one signature each. The answer is
    /// the `event` that reports the project's new state.
    fn project_action(
        &mut self,
        id: u64,
        counter: u64,
        signature: &[u8],
        project_id: String,
        action: ProjectAction,
        host: &mut dyn Host,
    ) -> Step {
        let reply = |code| Step {
            send: vec![say(id, code)],
            ..Step::default()
        };
        if !self.tiers(host).contains(&Tier::Actions) {
            return reply(WireCode::PermissionDenied);
        }
        let Stage::Ready { device_id } = &self.stage else {
            return reply(WireCode::InvalidInput);
        };
        let device_id = device_id.clone();
        let code = match action {
            ProjectAction::Start => Action::ProjectStart,
            ProjectAction::Stop => Action::ProjectStop,
            ProjectAction::Restart => Action::ProjectRestart,
        };
        if let Err(step) = self.prove(id, counter, code, &[&project_id], signature, host) {
            return step;
        }
        match host.project_action(&device_id, &project_id, action) {
            Ok(state) => Step {
                send: vec![Message::new(
                    id,
                    Body::Event {
                        event: Event::ProjectState { project_id, state },
                    },
                )],
                ..Step::default()
            },
            Err(code) => reply(code),
        }
    }

    /// `logs.read`: a piece of a run's log, signed because logs can hold what a
    /// program printed.
    fn read_log(
        &mut self,
        id: u64,
        range: LogRange,
        counter: u64,
        signature: &[u8],
        host: &mut dyn Host,
    ) -> Step {
        let reply = |code| Step {
            send: vec![say(id, code)],
            ..Step::default()
        };
        if !self.tiers(host).contains(&Tier::Actions) {
            return reply(WireCode::PermissionDenied);
        }
        let LogRange {
            project_id,
            log_id,
            offset,
            length,
        } = range;
        if let Err(step) = self.prove(
            id,
            counter,
            Action::LogsRead,
            &[&project_id, &log_id],
            signature,
            host,
        ) {
            return step;
        }
        match host.read_log(&project_id, &log_id, offset, length as usize) {
            Ok((data, end)) => Step {
                send: vec![Message::new(
                    id,
                    Body::LogChunk {
                        project_id,
                        log_id,
                        offset,
                        data,
                        end,
                    },
                )],
                ..Step::default()
            },
            Err(code) => reply(code),
        }
    }

    fn create_terminal(
        &mut self,
        id: u64,
        counter: u64,
        signature: &[u8],
        host: &mut dyn Host,
    ) -> Step {
        let reply = |code| Step {
            send: vec![say(id, code)],
            ..Step::default()
        };
        if !self.tiers(host).contains(&Tier::TerminalCreate) {
            return reply(WireCode::PermissionDenied);
        }
        let Stage::Ready { device_id } = &self.stage else {
            return reply(WireCode::InvalidInput);
        };
        let device_id = device_id.clone();
        if let Err(step) = self.prove(id, counter, Action::SessionCreate, &[], signature, host) {
            return step;
        }
        match host.create_session(&device_id) {
            Ok(session_id) => Step {
                send: vec![Message::new(id, Body::SessionCreated { session_id })],
                ..Step::default()
            },
            Err(code) => reply(code),
        }
    }

    /// `session.close`: no signature, because closing is never harmful, but only
    /// for a session this device created.
    fn close_terminal(&mut self, id: u64, session_id: String, host: &mut dyn Host) -> Step {
        let reply = |code| Step {
            send: vec![say(id, code)],
            ..Step::default()
        };
        if !self.tiers(host).contains(&Tier::TerminalCreate) {
            return reply(WireCode::PermissionDenied);
        }
        let Stage::Ready { device_id } = &self.stage else {
            return reply(WireCode::InvalidInput);
        };
        let device_id = device_id.clone();
        match host.close_session(&device_id, &session_id) {
            Ok(()) => {
                self.attached.retain(|a| a.session_id != session_id);
                Step {
                    send: vec![Message::new(id, Body::Detach { session_id })],
                    ..Step::default()
                }
            }
            Err(code) => reply(code),
        }
    }

    /// `approval.allow` and `approval.deny`: a signature over the whole request
    /// this phone was sent, checked against the request that would run.
    fn answer_approval(&mut self, id: u64, answer: Answer, host: &mut dyn Host) -> Step {
        let reply = |code| Step {
            send: vec![say(id, code)],
            ..Step::default()
        };
        if !self.may_approve(host) {
            return reply(WireCode::PermissionDenied);
        }
        let Some(device_id) = self.device_id().map(str::to_owned) else {
            return reply(WireCode::InvalidInput);
        };
        // Only what was shown on this connection can be answered on it.
        if self.approval.as_ref() != Some(&answer.approval_id) {
            return reply(WireCode::NotFound);
        }
        let open = host
            .approval()
            .filter(|a| a.approval_id == answer.approval_id);
        let Some(open) = open else {
            return reply(WireCode::NotFound);
        };
        let action = if answer.allow {
            Action::ApprovalAllow
        } else {
            Action::ApprovalDeny
        };
        if let Err(step) = self.prove(
            id,
            answer.counter,
            action,
            &open.parameters(),
            &answer.signature,
            host,
        ) {
            return step;
        }
        match host.answer_approval(&device_id, &answer.approval_id, answer.allow) {
            Ok(()) => {
                self.approval = None;
                let approval_id = answer.approval_id;
                Step {
                    send: vec![Message::new(id, Body::ApprovalClosed { approval_id })],
                    ..Step::default()
                }
            }
            Err(code) => reply(code),
        }
    }

    /// Tells the phone that the request it shows is closed, and of the one that
    /// waits now. A device without the tier is only told to close what it has.
    fn approval_changes(&mut self, host: &dyn Host) -> Vec<Message> {
        let open = if self.may_approve(host) {
            host.approval()
        } else {
            None
        };
        let now = open.as_ref().map(|a| a.approval_id.clone());
        if now == self.approval {
            return Vec::new();
        }
        let closed = std::mem::replace(&mut self.approval, now)
            .map(|approval_id| Body::ApprovalClosed { approval_id });
        closed
            .into_iter()
            .chain(open.map(Body::Approval))
            .map(|body| Message::new(0, body))
            .collect()
    }

    /// Whether any terminal is being watched, so the listener knows to call
    /// [`Connection::pump`] often.
    pub fn is_watching(&self) -> bool {
        !self.attached.is_empty()
    }

    /// Sends new output of the watched sessions, as far as the phone's
    /// acknowledgements allow. A session that ended or may no longer be
    /// shown is detached with a `detach` message.
    pub fn pump(&mut self, host: &mut dyn Host) -> Step {
        if self.attached.is_empty() || !self.ready() {
            return Step::default();
        }
        if !self.tiers(host).contains(&Tier::Terminal) {
            let send = self
                .attached
                .drain(..)
                .map(|a| {
                    Message::new(
                        0,
                        Body::Detach {
                            session_id: a.session_id,
                        },
                    )
                })
                .collect();
            return Step {
                send,
                ..Step::default()
            };
        }
        let mut send = Vec::new();
        let mut gone = Vec::new();
        for attach in &mut self.attached {
            for _ in 0..PER_PUMP {
                if attach.sent.saturating_sub(attach.acked) >= WINDOW {
                    break;
                }
                let Some((seq, data)) =
                    host.output_since(&attach.session_id, attach.sent_seq, SLICE)
                else {
                    gone.push(attach.session_id.clone());
                    break;
                };
                if data.is_empty() {
                    break;
                }
                attach.sent_seq = seq;
                attach.sent += data.len() as u64;
                attach.in_flight.push_back((seq, attach.sent));
                send.push(Message::new(
                    0,
                    Body::Output {
                        session_id: attach.session_id.clone(),
                        seq,
                        data,
                    },
                ));
            }
        }
        for session_id in gone {
            self.attached.retain(|a| a.session_id != session_id);
            send.push(Message::new(0, Body::Detach { session_id }));
        }
        Step {
            send,
            ..Step::default()
        }
    }

    /// The snapshot again, when something in it changed. Nothing if the device
    /// may not read.
    pub fn snapshot(&self, host: &dyn Host) -> Step {
        if self.tiers(host).contains(&Tier::Read) {
            Step {
                send: vec![Message::new(0, host.snapshot())],
                ..Step::default()
            }
        } else {
            Step::default()
        }
    }

    /// Time passed, and the app's state may have changed: a phone was allowed,
    /// a device was revoked, or a connection went quiet.
    pub fn tick(&mut self, now: u64, host: &mut dyn Host) -> Step {
        match &self.stage {
            Stage::Done => Step::default(),
            stage @ (Stage::AwaitHello | Stage::AwaitAuth) => {
                let limit = if matches!(stage, Stage::AwaitHello) {
                    HANDSHAKE_MS
                } else {
                    SIGN_IN_MS
                };
                if now.saturating_sub(self.started) >= limit {
                    self.end(true)
                } else {
                    Step::default()
                }
            }
            Stage::Pairing { ticket, request } => {
                let (ticket, request) = (*ticket, *request);
                match host.pairing_outcome(ticket) {
                    PairOutcome::Waiting => Step::default(),
                    PairOutcome::Added(device_id) => {
                        let mut step = self.end(false);
                        step.send
                            .push(Message::new(request, Body::Paired { device_id }));
                        step
                    }
                    PairOutcome::Refused => {
                        self.end_with(request, WireCode::PermissionDenied, false)
                    }
                }
            }
            Stage::Ready { device_id } => {
                if host.device(device_id).is_none() {
                    self.end_with(0, WireCode::AuthFailed, false)
                } else if now.saturating_sub(self.last_traffic) >= IDLE_MS {
                    self.end(false)
                } else {
                    let mut step = self.new_alerts(host);
                    step.send.extend(self.approval_changes(host));
                    step
                }
            }
        }
    }

    /// The alerts raised since the last look. A device that may not read gets
    /// none, now or once it may.
    fn new_alerts(&mut self, host: &dyn Host) -> Step {
        let alerts = host.alerts_since(self.alerted);
        let Some((newest, _)) = alerts.last() else {
            return Step::default();
        };
        self.alerted = *newest;
        if !self.tiers(host).contains(&Tier::Read) {
            return Step::default();
        }
        Step {
            send: alerts
                .into_iter()
                .map(|(_, event)| Message::new(0, Body::Event { event }))
                .collect(),
            ..Step::default()
        }
    }
}

#[cfg(test)]
mod tests;
