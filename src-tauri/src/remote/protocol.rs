//! Protocol v1 between OLUZA Shell and iShell: frames, messages and the bytes
//! the phone signs. `docs/protocol/v1.md` is the specification; the vectors in
//! `docs/protocol/vectors/` are made by an independent program
//! (`scripts/gen-protocol-vectors.mjs`) and both apps must pass them.
//!
//! Nothing here touches a socket. A frame is bytes in, a [`Parsed`] out, so
//! the listener can be built on it and every rule can be tested without one.
use base64::engine::general_purpose::STANDARD;
use p256::ecdsa::{signature::Verifier, Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const VERSION: u64 = 1;
/// A frame before the device is authenticated: enough for any handshake message.
pub const PRE_AUTH_MAX: usize = 4 * 1024;
/// A frame after it, as on the MCP pipe.
pub const MAX_FRAME: usize = 1024 * 1024;
/// JavaScript can't hold a larger whole number exactly, and iShell may use it.
pub const MAX_COUNTER: u64 = (1 << 53) - 1;
/// What one `input.write` may carry.
pub const MAX_INPUT: usize = 64 * 1024;
/// The longest `detail` of an `approval`, in characters.
pub const MAX_DETAIL: usize = 8192;

#[derive(Debug, PartialEq, Eq)]
pub enum FrameError {
    /// A length of 0 or over the limit. The connection ends.
    Size,
}

/// The JSON `error` codes. Those from `error.rs` keep their names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireCode {
    InvalidInput,
    NotFound,
    AlreadyRunning,
    Busy,
    Io,
    ShuttingDown,
    /// The device's tier doesn't allow this.
    PermissionDenied,
    /// The signature, challenge or counter was wrong.
    AuthFailed,
    /// More than 20 messages a second.
    RateLimited,
    /// None of the versions the phone offered is 1.
    UnsupportedVersion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tier {
    Read,
    Actions,
    Terminal,
    TerminalWrite,
    TerminalCreate,
    /// Kept in the device's record only: `ready` says it in `approvals`.
    Approvals,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProjectState {
    Starting,
    Ready,
    Stopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SessionStatus {
    Running,
    Exited,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectInfo {
    pub id: String,
    pub name: String,
    pub state: ProjectState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionInfo {
    pub id: String,
    pub name: String,
    pub shell: String,
    pub status: SessionStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PortInfo {
    pub port: u16,
    pub pid: u32,
    pub process: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Health {
    pub app_memory_mb: u32,
    pub cpu_percent: u8,
    pub memory_used_percent: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LogInfo {
    pub id: String,
    pub started_at: u64,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Event {
    #[serde(rename_all = "camelCase")]
    ProjectState {
        project_id: String,
        state: ProjectState,
    },
    #[serde(rename_all = "camelCase")]
    Alert {
        project_id: Option<String>,
        message: String,
    },
    #[serde(rename_all = "camelCase")]
    Sample {
        cpu_percent: u8,
        memory_used_percent: u8,
    },
}

/// What an agent asks to do, in full: the phone shows every field and signs
/// every field but `seconds`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Approval {
    pub approval_id: String,
    /// The tab the agent runs in; `null` when it runs outside the app.
    pub tab: Option<String>,
    pub tool: String,
    pub target: String,
    /// The folder a command runs in, when it is a local one.
    pub folder: Option<String>,
    /// The exact command, or what the action does. Lines end with `\n`.
    pub detail: String,
    /// Whole seconds left to answer.
    pub seconds: u32,
}

impl Approval {
    /// Whether a phone can show all of it as it is. Nothing is ever cut or
    /// changed: a request that doesn't fit is answered on the PC only.
    pub fn within_limits(&self) -> bool {
        ident(&self.approval_id)
            && self.tab.as_deref().is_none_or(|t| text_ok(t, 128))
            && ident(&self.tool)
            && text_ok(&self.target, 1024)
            && self.folder.as_deref().is_none_or(|f| text_ok(f, 1024))
            && !self.detail.is_empty()
            && self.detail.chars().count() <= MAX_DETAIL
            && self.detail.chars().all(|c| c == '\n' || !c.is_control())
            && (1..=600).contains(&self.seconds)
    }

    /// The signed parameters, in order.
    pub fn parameters(&self) -> [&str; 6] {
        [
            &self.approval_id,
            self.tab.as_deref().unwrap_or_default(),
            &self.tool,
            &self.target,
            self.folder.as_deref().unwrap_or_default(),
            &self.detail,
        ]
    }
}

fn is_false(value: &bool) -> bool {
    !value
}

/// Bytes that travel as standard base64 with padding.
mod b64 {
    use super::STANDARD;
    use base64::Engine;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(deserializer)?;
        STANDARD
            .decode(text)
            .map_err(|_| serde::de::Error::custom("not base64"))
    }
}

/// Every message body. The tag is the `type` field of the frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", deny_unknown_fields)]
pub enum Body {
    #[serde(rename = "hello", rename_all = "camelCase")]
    Hello {
        app: String,
        app_version: String,
        protocol: Vec<u64>,
    },
    #[serde(rename = "challenge")]
    Challenge {
        #[serde(with = "b64")]
        nonce: Vec<u8>,
        #[serde(with = "b64")]
        connection: Vec<u8>,
    },
    #[serde(rename = "auth", rename_all = "camelCase")]
    Auth {
        device_id: String,
        #[serde(with = "b64")]
        signature: Vec<u8>,
    },
    #[serde(rename = "ready", rename_all = "camelCase")]
    Ready {
        device_id: String,
        tiers: Vec<Tier>,
        /// The device holds [`Tier::Approvals`]. Its own field, because an
        /// iShell from before it refuses a tier it doesn't know.
        #[serde(default, skip_serializing_if = "is_false")]
        approvals: bool,
    },
    #[serde(rename = "pair", rename_all = "camelCase")]
    Pair {
        token: String,
        #[serde(with = "b64")]
        public_key: Vec<u8>,
        device_name: String,
        #[serde(with = "b64")]
        signature: Vec<u8>,
    },
    #[serde(rename = "pairPending")]
    PairPending { code: String },
    #[serde(rename = "paired", rename_all = "camelCase")]
    Paired { device_id: String },
    #[serde(rename = "snapshot")]
    Snapshot {
        projects: Vec<ProjectInfo>,
        sessions: Vec<SessionInfo>,
        ports: Vec<PortInfo>,
        health: Health,
    },
    #[serde(rename = "event")]
    Event { event: Event },
    #[serde(rename = "project.start", rename_all = "camelCase")]
    ProjectStart {
        project_id: String,
        counter: u64,
        #[serde(with = "b64")]
        signature: Vec<u8>,
    },
    #[serde(rename = "project.stop", rename_all = "camelCase")]
    ProjectStop {
        project_id: String,
        counter: u64,
        #[serde(with = "b64")]
        signature: Vec<u8>,
    },
    #[serde(rename = "project.restart", rename_all = "camelCase")]
    ProjectRestart {
        project_id: String,
        counter: u64,
        #[serde(with = "b64")]
        signature: Vec<u8>,
    },
    #[serde(rename = "logs.list", rename_all = "camelCase")]
    LogsList { project_id: String },
    #[serde(rename = "logs", rename_all = "camelCase")]
    Logs {
        project_id: String,
        logs: Vec<LogInfo>,
    },
    #[serde(rename = "logs.read", rename_all = "camelCase")]
    LogsRead {
        project_id: String,
        log_id: String,
        offset: u64,
        length: u32,
        counter: u64,
        #[serde(with = "b64")]
        signature: Vec<u8>,
    },
    #[serde(rename = "logChunk", rename_all = "camelCase")]
    LogChunk {
        project_id: String,
        log_id: String,
        offset: u64,
        #[serde(with = "b64")]
        data: Vec<u8>,
        end: bool,
    },
    #[serde(rename = "output.attach", rename_all = "camelCase")]
    OutputAttach {
        session_id: String,
        from_seq: Option<u64>,
    },
    #[serde(rename = "output", rename_all = "camelCase")]
    Output {
        session_id: String,
        seq: u64,
        #[serde(with = "b64")]
        data: Vec<u8>,
    },
    #[serde(rename = "ack", rename_all = "camelCase")]
    Ack { session_id: String, seq: u64 },
    #[serde(rename = "detach", rename_all = "camelCase")]
    Detach { session_id: String },
    #[serde(rename = "input.open", rename_all = "camelCase")]
    InputOpen {
        session_id: String,
        counter: u64,
        #[serde(with = "b64")]
        signature: Vec<u8>,
    },
    #[serde(rename = "input.window", rename_all = "camelCase")]
    InputWindow { session_id: String, seconds: u32 },
    #[serde(rename = "input.write", rename_all = "camelCase")]
    InputWrite {
        session_id: String,
        #[serde(with = "b64")]
        data: Vec<u8>,
    },
    #[serde(rename = "resize", rename_all = "camelCase")]
    Resize {
        session_id: String,
        cols: u16,
        rows: u16,
    },
    #[serde(rename = "session.create", rename_all = "camelCase")]
    SessionCreate {
        counter: u64,
        #[serde(with = "b64")]
        signature: Vec<u8>,
    },
    #[serde(rename = "session.created", rename_all = "camelCase")]
    SessionCreated { session_id: String },
    #[serde(rename = "session.close", rename_all = "camelCase")]
    SessionClose { session_id: String },
    #[serde(rename = "approval")]
    Approval(Approval),
    #[serde(rename = "approval.allow", rename_all = "camelCase")]
    ApprovalAllow {
        approval_id: String,
        counter: u64,
        #[serde(with = "b64")]
        signature: Vec<u8>,
    },
    #[serde(rename = "approval.deny", rename_all = "camelCase")]
    ApprovalDeny {
        approval_id: String,
        counter: u64,
        #[serde(with = "b64")]
        signature: Vec<u8>,
    },
    #[serde(rename = "approval.closed", rename_all = "camelCase")]
    ApprovalClosed { approval_id: String },
    #[serde(rename = "ping")]
    Ping {},
    #[serde(rename = "pong")]
    Pong {},
    #[serde(rename = "error")]
    Error { code: WireCode, message: String },
}

/// The `type` of every body, to tell an unknown type from a damaged message.
const TYPES: [&str; 34] = [
    "hello",
    "challenge",
    "auth",
    "ready",
    "pair",
    "pairPending",
    "paired",
    "snapshot",
    "event",
    "project.start",
    "project.stop",
    "project.restart",
    "logs.list",
    "logs",
    "logs.read",
    "logChunk",
    "output.attach",
    "output",
    "ack",
    "detach",
    "input.open",
    "input.window",
    "input.write",
    "resize",
    "session.create",
    "session.created",
    "session.close",
    "approval",
    "approval.allow",
    "approval.deny",
    "approval.closed",
    "ping",
    "pong",
    "error",
];

/// One message: the version, the id a reply repeats, and the body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Message {
    pub v: u64,
    pub id: u64,
    #[serde(flatten)]
    pub body: Body,
}

impl Message {
    pub fn new(id: u64, body: Body) -> Self {
        Self {
            v: VERSION,
            id,
            body,
        }
    }
}

/// What a received frame turned out to be. Nothing here quotes the input:
/// serde's messages repeat the text they refused.
#[derive(Debug, PartialEq, Eq)]
pub enum Parsed {
    Message(Message),
    /// A well-formed envelope whose `type` this version doesn't know. After
    /// authentication the answer is `invalid_input` and the connection stays.
    UnknownType {
        id: u64,
    },
    /// `v` isn't 1.
    UnsupportedVersion {
        id: u64,
    },
    /// Not JSON, not an object, no `v`, `id` or `type`, a body that doesn't
    /// match its type, or a value outside the limits.
    Invalid,
}

fn ident(text: &str) -> bool {
    (1..=64).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'-'))
}

fn text_ok(text: &str, most: usize) -> bool {
    !text.is_empty() && text.chars().count() <= most && text.chars().all(|c| !c.is_control())
}

/// The 16 bytes of a device id, written as 32 lower-case hex characters.
pub fn device_id_bytes(text: &str) -> Option<[u8; 16]> {
    if text.len() != 32 {
        return None;
    }
    let mut out = [0u8; 16];
    for (i, pair) in text.as_bytes().chunks(2).enumerate() {
        let high = hex_digit(pair[0])?;
        let low = hex_digit(pair[1])?;
        out[i] = high << 4 | low;
    }
    Some(out)
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

fn signed(counter: u64, signature: &[u8]) -> bool {
    counter <= MAX_COUNTER && signature.len() == 64
}

impl Body {
    /// The limits of section "Limits" in the specification.
    fn within_limits(&self) -> bool {
        match self {
            Body::Hello {
                app,
                app_version,
                protocol,
            } => text_ok(app, 32) && text_ok(app_version, 32) && (1..=8).contains(&protocol.len()),
            Body::Challenge { nonce, connection } => nonce.len() == 32 && connection.len() == 16,
            Body::Auth {
                device_id,
                signature,
            } => device_id_bytes(device_id).is_some() && signature.len() == 64,
            Body::Ready {
                device_id, tiers, ..
            } => device_id_bytes(device_id).is_some() && tiers.len() <= 8,
            Body::Pair {
                token,
                public_key,
                device_name,
                signature,
            } => {
                (16..=64).contains(&token.len())
                    && token
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                    && public_key.len() == 65
                    && public_key.first() == Some(&4)
                    && text_ok(device_name, 64)
                    && signature.len() == 64
            }
            Body::PairPending { code } => {
                code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit())
            }
            Body::Paired { device_id } => device_id_bytes(device_id).is_some(),
            Body::Snapshot {
                projects,
                sessions,
                ports,
                health,
            } => {
                projects.len() <= 256
                    && sessions.len() <= 256
                    && ports.len() <= 1024
                    && projects
                        .iter()
                        .all(|p| ident(&p.id) && text_ok(&p.name, 128))
                    && sessions
                        .iter()
                        .all(|s| ident(&s.id) && text_ok(&s.name, 128) && text_ok(&s.shell, 64))
                    && ports.iter().all(|p| text_ok(&p.process, 128))
                    && health.cpu_percent <= 100
                    && health.memory_used_percent <= 100
            }
            Body::Event { event } => match event {
                Event::ProjectState { project_id, .. } => ident(project_id),
                Event::Alert {
                    project_id,
                    message,
                } => project_id.as_deref().is_none_or(ident) && text_ok(message, 200),
                Event::Sample {
                    cpu_percent,
                    memory_used_percent,
                } => *cpu_percent <= 100 && *memory_used_percent <= 100,
            },
            Body::ProjectStart {
                project_id,
                counter,
                signature,
            }
            | Body::ProjectStop {
                project_id,
                counter,
                signature,
            }
            | Body::ProjectRestart {
                project_id,
                counter,
                signature,
            } => ident(project_id) && signed(*counter, signature),
            Body::LogsList { project_id } => ident(project_id),
            Body::Logs { project_id, logs } => {
                ident(project_id) && logs.len() <= 256 && logs.iter().all(|l| ident(&l.id))
            }
            Body::LogsRead {
                project_id,
                log_id,
                length,
                counter,
                signature,
                ..
            } => {
                ident(project_id)
                    && ident(log_id)
                    && (1..=256 * 1024).contains(length)
                    && signed(*counter, signature)
            }
            Body::LogChunk {
                project_id,
                log_id,
                data,
                ..
            } => ident(project_id) && ident(log_id) && data.len() <= 256 * 1024,
            Body::OutputAttach { session_id, .. }
            | Body::Ack { session_id, .. }
            | Body::Detach { session_id } => ident(session_id),
            Body::Output {
                session_id, data, ..
            } => ident(session_id) && data.len() <= 64 * 1024,
            Body::InputOpen {
                session_id,
                counter,
                signature,
            } => ident(session_id) && signed(*counter, signature),
            Body::InputWindow {
                session_id,
                seconds,
            } => ident(session_id) && (1..=300).contains(seconds),
            Body::InputWrite { session_id, data } => {
                ident(session_id) && (1..=MAX_INPUT).contains(&data.len())
            }
            Body::Resize {
                session_id,
                cols,
                rows,
            } => ident(session_id) && (1..=1000).contains(cols) && (1..=1000).contains(rows),
            Body::SessionCreate { counter, signature } => signed(*counter, signature),
            Body::SessionCreated { session_id } | Body::SessionClose { session_id } => {
                ident(session_id)
            }
            Body::Approval(approval) => approval.within_limits(),
            Body::ApprovalAllow {
                approval_id,
                counter,
                signature,
            }
            | Body::ApprovalDeny {
                approval_id,
                counter,
                signature,
            } => ident(approval_id) && signed(*counter, signature),
            Body::ApprovalClosed { approval_id } => ident(approval_id),
            Body::Ping {} | Body::Pong {} => true,
            Body::Error { message, .. } => text_ok(message, 200),
        }
    }
}

/// Turns the bytes of one frame (without its length) into what they are.
pub fn parse(payload: &[u8]) -> Parsed {
    let Ok(Value::Object(mut fields)) = serde_json::from_slice::<Value>(payload) else {
        return Parsed::Invalid;
    };
    let (Some(v), Some(id), Some(Value::String(kind))) = (
        fields.remove("v").and_then(|v| v.as_u64()),
        fields.remove("id").and_then(|v| v.as_u64()),
        fields.get("type").cloned(),
    ) else {
        return Parsed::Invalid;
    };
    if id > MAX_COUNTER {
        return Parsed::Invalid;
    }
    if v != VERSION {
        return Parsed::UnsupportedVersion { id };
    }
    if !TYPES.contains(&kind.as_str()) {
        return Parsed::UnknownType { id };
    }
    match serde_json::from_value::<Body>(Value::Object(fields)) {
        Ok(body) if body.within_limits() => Parsed::Message(Message { v, id, body }),
        _ => Parsed::Invalid,
    }
}

/// The frame for `message`: a little-endian `u32` length, then the JSON.
pub fn encode(message: &Message) -> Result<Vec<u8>, FrameError> {
    let json = serde_json::to_vec(message).map_err(|_| FrameError::Size)?;
    if json.is_empty() || json.len() > MAX_FRAME {
        return Err(FrameError::Size);
    }
    let mut out = Vec::with_capacity(4 + json.len());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(&json);
    Ok(out)
}

/// Reads the first frame in `buffer`, whose payload may not exceed `limit`.
/// `Ok(None)` means the rest hasn't arrived yet; the size is checked as soon as
/// the four length bytes are there, so a large length is refused without waiting
/// for the data. On `Ok(Some)`, the second value is how many bytes the frame used.
pub fn decode(buffer: &[u8], limit: usize) -> Result<Option<(Parsed, usize)>, FrameError> {
    let Some(prefix) = buffer.first_chunk::<4>() else {
        return Ok(None);
    };
    let length = u32::from_le_bytes(*prefix) as usize;
    if length == 0 || length > limit {
        return Err(FrameError::Size);
    }
    match buffer.get(4..4 + length) {
        Some(payload) => Ok(Some((parse(payload), 4 + length))),
        None => Ok(None),
    }
}

/// What a device signs. Every transcript starts with a text that no other
/// transcript starts with, so a signature made for one purpose is worthless for
/// another. See "Signed bytes" in the specification.
pub mod transcript {
    use super::device_id_bytes;

    const AUTH: &[u8] = b"KEBOS-V1-AUTH\0";
    const PAIR: &[u8] = b"KEBOS-V1-PAIR\0";
    const ACTION: &[u8] = b"KEBOS-V1-ACTION\0";

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Action {
        ProjectStart = 1,
        ProjectStop = 2,
        ProjectRestart = 3,
        LogsRead = 4,
        InputOpen = 5,
        SessionCreate = 6,
        ApprovalAllow = 7,
        ApprovalDeny = 8,
    }

    fn field(out: &mut Vec<u8>, bytes: &[u8]) -> Option<()> {
        out.extend_from_slice(&u16::try_from(bytes.len()).ok()?.to_be_bytes());
        out.extend_from_slice(bytes);
        Some(())
    }

    /// The answer to a `challenge`.
    pub fn auth(
        cert_sha256: &[u8; 32],
        connection: &[u8],
        nonce: &[u8],
        device_id: &str,
    ) -> Option<Vec<u8>> {
        let device = device_id_bytes(device_id)?;
        if connection.len() != 16 || nonce.len() != 32 {
            return None;
        }
        let mut out = AUTH.to_vec();
        out.extend_from_slice(cert_sha256);
        out.extend_from_slice(connection);
        out.extend_from_slice(nonce);
        out.extend_from_slice(&device);
        Some(out)
    }

    /// The proof that the phone holds the key it is pairing with.
    pub fn pair(
        cert_sha256: &[u8; 32],
        connection: &[u8],
        token: &str,
        public_key: &[u8],
    ) -> Option<Vec<u8>> {
        if connection.len() != 16 || public_key.len() != 65 {
            return None;
        }
        let mut out = PAIR.to_vec();
        out.extend_from_slice(cert_sha256);
        out.extend_from_slice(connection);
        field(&mut out, token.as_bytes())?;
        out.extend_from_slice(public_key);
        Some(out)
    }

    /// One action: the counter and every parameter that decides what happens.
    pub fn action(
        device_id: &str,
        connection: &[u8],
        counter: u64,
        action: Action,
        parameters: &[&str],
    ) -> Option<Vec<u8>> {
        let device = device_id_bytes(device_id)?;
        if connection.len() != 16 {
            return None;
        }
        let mut out = ACTION.to_vec();
        out.push(super::VERSION as u8);
        out.extend_from_slice(&device);
        out.extend_from_slice(connection);
        out.extend_from_slice(&counter.to_be_bytes());
        out.push(action as u8);
        for parameter in parameters {
            field(&mut out, parameter.as_bytes())?;
        }
        Some(out)
    }
}

/// Whether `signature` (64 bytes, `r` then `s`) is the device's signature of
/// `message`. `public_key` is the 65-byte uncompressed SEC1 point. The message
/// is hashed with SHA-256 by the check, as Secure Enclave hashes it when signing.
pub fn verify(public_key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    let (Ok(key), Ok(signature)) = (
        VerifyingKey::from_sec1_bytes(public_key),
        Signature::from_slice(signature),
    ) else {
        return false;
    };
    key.verify(message, &signature).is_ok()
}

#[cfg(test)]
mod tests;
