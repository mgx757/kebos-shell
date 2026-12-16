//! One phone connection, as a state machine with no socket in it: a parsed
//! message goes in, the messages to send come out, with whether to end the
//! connection. The listener does the reading, the writing and the clock; this
//! decides what each message means (docs/protocol/v1.md, threat model 3c).
use super::{
    devices::{normalized, Device},
    pairing::Refused,
    protocol::{
        transcript, verify, Body, Message, Parsed, Tier, WireCode, MAX_FRAME, PRE_AUTH_MAX, VERSION,
    },
};

pub const APP: &str = "kebos-shell";
/// Messages a connection may send in one second.
pub const MESSAGES_PER_SECOND: u32 = 20;
/// Silence that ends a connection, in milliseconds.
pub const IDLE_MS: u64 = 5 * 60 * 1000;
/// From connecting to `ready` or `pairPending`, in milliseconds.
pub const HANDSHAKE_MS: u64 = 5 * 1000;
/// The tiers this build can serve. A device's other tiers are kept in its
/// record and take effect when their messages exist (R4 for actions, R5 for the
/// terminal).
pub const SUPPORTED_TIERS: [Tier; 1] = [Tier::Read];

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
            Parsed::Message(message) => self.on_message(message, host),
        }
    }

    fn on_message(&mut self, message: Message, host: &mut dyn Host) -> Step {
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
            (Stage::Ready { .. }, body) => self.ready_message(id, body),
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
        self.stage = Stage::Ready {
            device_id: device_id.clone(),
        };
        let tiers = self.tiers(host);
        let mut send = vec![Message::new(
            id,
            Body::Ready {
                device_id,
                tiers: tiers.clone(),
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

    fn ready_message(&mut self, id: u64, body: Body) -> Step {
        let reply = |code| Step {
            send: vec![say(id, code)],
            ..Step::default()
        };
        match body {
            Body::Ping {} => Step {
                send: vec![Message::new(id, Body::Pong {})],
                ..Step::default()
            },
            Body::Pong {} => Step::default(),
            // What the phone may ask for once a tier allows it. No tier it can
            // hold in this build covers any of these, so all are refused.
            Body::ProjectStart { .. }
            | Body::ProjectStop { .. }
            | Body::ProjectRestart { .. }
            | Body::LogsList { .. }
            | Body::LogsRead { .. }
            | Body::OutputAttach { .. }
            | Body::Ack { .. }
            | Body::Detach { .. }
            | Body::InputOpen { .. }
            | Body::InputWrite { .. }
            | Body::Resize { .. } => reply(WireCode::PermissionDenied),
            // Messages only the PC sends, and the handshake again.
            _ => reply(WireCode::InvalidInput),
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
            Stage::AwaitHello | Stage::AwaitAuth => {
                if now.saturating_sub(self.started) >= HANDSHAKE_MS {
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
                    Step::default()
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
