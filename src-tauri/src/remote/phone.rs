//! Everything the app does about the phone link, apart from what the app
//! itself knows (its projects, sessions and ports): the paired phones on disk,
//! the certificate, the pairing, and the listener that runs while "Phone access"
//! is on. The app gives it a [`Snapshots`] and a [`Seal`] and calls these
//! methods; none of its other types appear here, so all of it is tested alone.
use super::{
    devices::{hex_encode, parse, Device, Devices, LoadError},
    identity::Identity,
    listener::{serve, Limits},
    pairing::{Outcome, Pairing, Refused, Request},
    protocol::{Approval, Body, Event, LogInfo, ProjectState, Tier, WireCode},
    session::{Host, PairOutcome, ProjectAction},
};
use parking_lot::Mutex;
use serde::Serialize;
use std::{
    collections::{HashMap, VecDeque},
    io,
    net::{IpAddr, Ipv4Addr, TcpListener as StdListener, UdpSocket},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{net::TcpListener, runtime::Handle, sync::watch, task::JoinHandle};

/// The port the listener uses unless the user chooses another.
pub const DEFAULT_PORT: u16 = 47821;
const ENTROPY: &[u8] = b"OLUZA Shell phone identity v1";
const DEVICES_FILE: &str = "devices.json";
const IDENTITY_FILE: &str = "phone-identity.bin";

/// Something a phone did that the user is told about on the PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activity<'a> {
    Connected,
    Project {
        id: &'a str,
        action: ProjectAction,
    },
    TerminalOpened,
    /// It may type into a session for the next few minutes.
    Typing,
    /// It allowed (or denied) an agent's request.
    Answered {
        allow: bool,
    },
}

/// A phone that connects again within this many seconds of the last notice isn't
/// announced again: iOS closes the connection each time the app is left.
const ANNOUNCE_AGAIN: u64 = 10 * 60;

/// Alerts kept for the connected phones. Each is read within a second.
const MAX_ALERTS: usize = 32;
/// The longest text of an alert, in characters (the protocol's limit).
const ALERT_CHARS: usize = 200;

/// What the app knows that a phone may be shown.
pub trait Snapshots: Send + Sync {
    /// The `snapshot` message body.
    fn snapshot(&self) -> Body;
    /// A number that changes whenever the snapshot does.
    fn version(&self) -> u64;
    /// This machine's IPv4 addresses, in any order.
    fn addresses(&self) -> Vec<Ipv4Addr> {
        Vec::new()
    }
    /// Tells the user what the phone called `device_name` did.
    fn announce(&self, _device_name: &str, _activity: Activity) {}
    /// See [`super::session::Host::output_start`].
    fn output_start(&self, session_id: &str, backlog: usize) -> Option<u64>;
    /// See [`super::session::Host::output_since`].
    fn output_since(&self, session_id: &str, after: u64, max: usize) -> Option<(u64, Vec<u8>)>;
    /// See [`super::session::Host::write_input`].
    fn write_input(&self, session_id: &str, data: &[u8]) -> Result<(), WireCode>;
    /// See [`super::session::Host::resize`].
    fn resize(&self, session_id: &str, cols: u16, rows: u16) -> Result<(), WireCode>;
    /// See [`super::session::Host::create_session`]. A source that cannot
    /// open sessions refuses.
    fn create_session(&self, _device_id: &str) -> Result<String, WireCode> {
        Err(WireCode::PermissionDenied)
    }
    /// See [`super::session::Host::close_session`].
    fn close_session(&self, _device_id: &str, _session_id: &str) -> Result<(), WireCode> {
        Err(WireCode::NotFound)
    }
    /// See [`super::session::Host::project_action`]. A source with no
    /// projects refuses.
    fn project_action(
        &self,
        _device_id: &str,
        _project_id: &str,
        _action: ProjectAction,
    ) -> Result<ProjectState, WireCode> {
        Err(WireCode::PermissionDenied)
    }
    /// See [`super::session::Host::list_logs`].
    fn list_logs(&self, _project_id: &str) -> Result<Vec<LogInfo>, WireCode> {
        Err(WireCode::NotFound)
    }
    /// See [`super::session::Host::read_log`].
    fn read_log(
        &self,
        _project_id: &str,
        _log_id: &str,
        _offset: u64,
        _length: usize,
    ) -> Result<(Vec<u8>, bool), WireCode> {
        Err(WireCode::NotFound)
    }
    /// See [`super::session::Host::approval`].
    fn approval(&self) -> Option<Approval> {
        None
    }
    /// See [`super::session::Host::answer_approval`].
    fn answer_approval(
        &self,
        _device_id: &str,
        _approval_id: &str,
        _allow: bool,
    ) -> Result<(), WireCode> {
        Err(WireCode::NotFound)
    }
}

/// Encryption bound to the current user, for the certificate's key.
pub trait Seal: Send + Sync {
    fn seal(&self, data: &[u8], entropy: &[u8]) -> io::Result<Vec<u8>>;
    fn unseal(&self, data: &[u8], entropy: &[u8]) -> io::Result<Vec<u8>>;
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// A file written whole or not at all.
fn write_file(path: &Path, data: &[u8]) -> io::Result<()> {
    let temporary = path.with_extension("tmp");
    std::fs::write(&temporary, data)?;
    std::fs::rename(&temporary, path)
}

struct State {
    folder: PathBuf,
    devices: Mutex<Devices>,
    /// `devices.json` was newer or damaged: it is kept, and nothing is written.
    devices_locked: bool,
    pairing: Mutex<Pairing>,
    snapshots: Arc<dyn Snapshots>,
    /// When each phone's connection was last announced, in Unix seconds.
    announced: Mutex<HashMap<String, u64>>,
    /// The newest alerts, oldest first, numbered from 1.
    alerts: Mutex<VecDeque<(u64, Event)>>,
}

impl State {
    fn announce(&self, id: &str, activity: Activity) {
        let name = self.devices.lock().find(id).map(|d| d.name.clone());
        if let Some(name) = name {
            self.snapshots.announce(&name, activity);
        }
    }

    /// Whether to announce that this phone connected, which then counts as done.
    fn connection_due(&self, id: &str, at: u64) -> bool {
        let mut announced = self.announced.lock();
        let due = announced
            .get(id)
            .is_none_or(|last| at.saturating_sub(*last) >= ANNOUNCE_AGAIN);
        if due {
            announced.insert(id.to_owned(), at);
        }
        due
    }

    fn save_devices(&self) -> io::Result<()> {
        if self.devices_locked {
            return Err(io::Error::other("devices.json is kept as it is"));
        }
        write_file(
            &self.folder.join(DEVICES_FILE),
            &self.devices.lock().to_bytes(),
        )
    }
}

/// What the listener asks the app, through the shared state.
#[derive(Clone)]
struct Link(Arc<State>);

impl Host for Link {
    fn device(&self, id: &str) -> Option<Device> {
        self.0.devices.lock().find(id).cloned()
    }

    fn touch(&mut self, id: &str) {
        self.0.devices.lock().touch(id, now());
        // The time of the last connection isn't worth failing for.
        let _ = self.0.save_devices();
        if self.0.connection_due(id, now()) {
            self.0.announce(id, Activity::Connected);
        }
    }

    fn offer_pairing(
        &mut self,
        token: &str,
        public_key: &[u8],
        name: &str,
    ) -> Result<(u64, String), Refused> {
        let device_id = uuid::Uuid::new_v4().simple().to_string();
        let random = uuid::Uuid::new_v4().into_bytes();
        let digits = u32::from_le_bytes([random[0], random[1], random[2], random[3]]);
        let code = format!("{:06}", digits % 1_000_000);
        let ticket = self.0.pairing.lock().offer(
            now(),
            token,
            &device_id,
            public_key,
            name,
            code.clone(),
        )?;
        Ok((ticket, code))
    }

    fn pairing_outcome(&mut self, ticket: u64) -> PairOutcome {
        let outcome = self.0.pairing.lock().outcome(now(), ticket);
        match outcome {
            Outcome::Waiting => PairOutcome::Waiting,
            Outcome::Refused => PairOutcome::Refused,
            Outcome::Allowed(id) => PairOutcome::Added(id),
        }
    }

    fn snapshot(&self) -> Body {
        self.0.snapshots.snapshot()
    }

    fn snapshot_version(&self) -> u64 {
        self.0.snapshots.version()
    }

    fn last_alert(&self) -> u64 {
        self.0.alerts.lock().back().map_or(0, |(number, _)| *number)
    }

    fn alerts_since(&self, after: u64) -> Vec<(u64, Event)> {
        let alerts = self.0.alerts.lock();
        alerts
            .iter()
            .filter(|(number, _)| *number > after)
            .cloned()
            .collect()
    }

    fn output_start(&self, session_id: &str, backlog: usize) -> Option<u64> {
        self.0.snapshots.output_start(session_id, backlog)
    }

    fn output_since(&self, session_id: &str, after: u64, max: usize) -> Option<(u64, Vec<u8>)> {
        self.0.snapshots.output_since(session_id, after, max)
    }

    fn write_input(&mut self, session_id: &str, data: &[u8]) -> Result<(), WireCode> {
        self.0.snapshots.write_input(session_id, data)
    }

    fn typing_opened(&mut self, device_id: &str) {
        self.0.announce(device_id, Activity::Typing);
    }

    fn resize(&mut self, session_id: &str, cols: u16, rows: u16) -> Result<(), WireCode> {
        self.0.snapshots.resize(session_id, cols, rows)
    }

    fn create_session(&mut self, device_id: &str) -> Result<String, WireCode> {
        let session_id = self.0.snapshots.create_session(device_id)?;
        self.0.announce(device_id, Activity::TerminalOpened);
        Ok(session_id)
    }

    fn close_session(&mut self, device_id: &str, session_id: &str) -> Result<(), WireCode> {
        self.0.snapshots.close_session(device_id, session_id)
    }

    fn project_action(
        &mut self,
        device_id: &str,
        project_id: &str,
        action: ProjectAction,
    ) -> Result<ProjectState, WireCode> {
        let state = self
            .0
            .snapshots
            .project_action(device_id, project_id, action)?;
        let activity = Activity::Project {
            id: project_id,
            action,
        };
        self.0.announce(device_id, activity);
        Ok(state)
    }

    fn list_logs(&self, project_id: &str) -> Result<Vec<LogInfo>, WireCode> {
        self.0.snapshots.list_logs(project_id)
    }

    fn read_log(
        &self,
        project_id: &str,
        log_id: &str,
        offset: u64,
        length: usize,
    ) -> Result<(Vec<u8>, bool), WireCode> {
        self.0
            .snapshots
            .read_log(project_id, log_id, offset, length)
    }

    fn approval(&self) -> Option<Approval> {
        self.0.snapshots.approval()
    }

    fn answer_approval(
        &mut self,
        device_id: &str,
        approval_id: &str,
        allow: bool,
    ) -> Result<(), WireCode> {
        self.0
            .snapshots
            .answer_approval(device_id, approval_id, allow)?;
        self.0.announce(device_id, Activity::Answered { allow });
        Ok(())
    }
}

struct Running {
    stop: watch::Sender<bool>,
    // Held so the task is joined with the runtime; it ends when `stop` is sent.
    _task: JoinHandle<()>,
    port: u16,
    sha256: [u8; 32],
}

/// A paired phone, as the window shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceView {
    pub id: String,
    pub name: String,
    pub tiers: Vec<Tier>,
    pub paired_at: u64,
    pub last_seen: Option<u64>,
}

/// A phone that waits for the user's Allow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestView {
    pub name: String,
    pub code: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// The listener is up.
    pub running: bool,
    pub port: Option<u16>,
    /// The SHA-256 of the certificate, in hexadecimal.
    pub fingerprint: Option<String>,
    pub devices: Vec<DeviceView>,
    /// `devices.json` is from a newer app or damaged, and is left alone.
    pub devices_locked: bool,
    /// Unix seconds until which the pairing QR code works.
    pub pairing_until: Option<u64>,
    pub request: Option<RequestView>,
}

/// What the phone scans.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Invite {
    /// The text in the QR code (see "Pairing" in docs/protocol/v1.md).
    pub payload: String,
    /// The QR code, as SVG.
    pub svg: String,
    pub until: u64,
}

pub struct Phone {
    state: Arc<State>,
    seal: Arc<dyn Seal>,
    handle: Handle,
    app_version: String,
    limits: Limits,
    run: Mutex<Option<Running>>,
}

fn views(devices: &Devices) -> Vec<DeviceView> {
    devices
        .list()
        .iter()
        .map(|d| DeviceView {
            id: d.id.clone(),
            name: d.name.clone(),
            tiers: d.tiers.clone(),
            paired_at: d.paired_at,
            last_seen: d.last_seen,
        })
        .collect()
}

/// The address the system would use to go out, found without sending anything.
fn main_address() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) => Some(ip),
        IpAddr::V6(_) => None,
    }
}

/// Most addresses in a QR code: more would only make it harder to scan.
const MAX_ADDRESSES: usize = 6;

/// The addresses a phone may reach this PC at, the likeliest first: the main one,
/// then VPNs in the shared range (Tailscale's), then the other private ones,
/// where a VPN and a virtual machine's switch can't be told apart.
fn reachable(main: Option<Ipv4Addr>, all: &[Ipv4Addr]) -> Vec<Ipv4Addr> {
    let shared = |ip: &Ipv4Addr| ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64;
    let vpns = all.iter().copied().filter(shared);
    let others = all.iter().copied().filter(Ipv4Addr::is_private);
    let mut out: Vec<Ipv4Addr> = Vec::new();
    for ip in main.into_iter().chain(vpns).chain(others) {
        let usable = !ip.is_unspecified() && !ip.is_loopback() && !ip.is_link_local();
        if usable && !out.contains(&ip) && out.len() < MAX_ADDRESSES {
            out.push(ip);
        }
    }
    out
}

fn computer_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_default()
}

impl Phone {
    /// Reads `devices.json` from `folder`. The certificate is only made or
    /// read when the listener first starts.
    pub fn open(
        folder: &Path,
        seal: Arc<dyn Seal>,
        snapshots: Arc<dyn Snapshots>,
        handle: Handle,
        app_version: &str,
    ) -> Self {
        let (devices, devices_locked) = match std::fs::read(folder.join(DEVICES_FILE)) {
            Ok(bytes) => match parse(&bytes) {
                Ok(devices) => (devices, false),
                Err(LoadError::Newer(_) | LoadError::Corrupt) => (Devices::default(), true),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => (Devices::default(), false),
            Err(_) => (Devices::default(), true),
        };
        Self {
            state: Arc::new(State {
                folder: folder.to_path_buf(),
                devices: Mutex::new(devices),
                devices_locked,
                pairing: Mutex::new(Pairing::default()),
                snapshots,
                announced: Mutex::new(HashMap::new()),
                alerts: Mutex::new(VecDeque::new()),
            }),
            seal,
            handle,
            app_version: app_version.to_owned(),
            limits: Limits::default(),
            run: Mutex::new(None),
        }
    }

    /// The certificate kept in `phone-identity.bin`, or a new one. A file that
    /// can't be opened (another user, damage) is replaced: phones then have to
    /// pair again, because they pin the old certificate.
    fn identity(&self) -> Result<Identity, String> {
        let path = self.state.folder.join(IDENTITY_FILE);
        let kept = std::fs::read(&path)
            .ok()
            .and_then(|sealed| self.seal.unseal(&sealed, ENTROPY).ok())
            .and_then(|plain| {
                let length = u32::from_be_bytes(plain.get(..4)?.try_into().ok()?) as usize;
                let cert = plain.get(4..4 + length)?.to_vec();
                let key = plain.get(4 + length..)?.to_vec();
                Some(Identity::from_der(cert, key))
            })
            .filter(|identity| identity.server_config().is_some());
        if let Some(identity) = kept {
            return Ok(identity);
        }
        let made = Identity::generate().ok_or("The certificate could not be made.")?;
        let mut plain = u32::try_from(made.cert_der().len())
            .map_err(|_| "The certificate is too large.")?
            .to_be_bytes()
            .to_vec();
        plain.extend_from_slice(made.cert_der());
        plain.extend_from_slice(made.key_der());
        let sealed = self
            .seal
            .seal(&plain, ENTROPY)
            .map_err(|_| "The certificate could not be protected.")?;
        write_file(&path, &sealed).map_err(|_| "The certificate could not be saved.")?;
        Ok(made)
    }

    /// Turns the listener on or off. On: it listens on `port` of every
    /// interface, and only private, local and VPN addresses are served.
    pub fn set_enabled(&self, enabled: bool, port: u16) -> Result<(), String> {
        let mut run = self.run.lock();
        if let Some(running) = run.as_ref() {
            if enabled && running.port == port {
                return Ok(());
            }
        }
        if let Some(running) = run.take() {
            let _ = running.stop.send(true);
            self.state.pairing.lock().close();
        }
        if !enabled {
            return Ok(());
        }
        let identity = self.identity()?;
        let sha256 = identity.sha256();
        // The old socket may take a moment to close when the port is reused.
        let mut bound = StdListener::bind(("0.0.0.0", port));
        for _ in 0..10 {
            if bound.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
            bound = StdListener::bind(("0.0.0.0", port));
        }
        let std_listener =
            bound.map_err(|_| format!("Port {port} is in use. Choose another port."))?;
        std_listener
            .set_nonblocking(true)
            .map_err(|_| "The port could not be opened.".to_string())?;
        let (stop, receiver) = watch::channel(false);
        let host = Link(self.state.clone());
        let version = self.app_version.clone();
        let limits = self.limits;
        let task = self.handle.spawn(async move {
            let Ok(listener) = TcpListener::from_std(std_listener) else {
                return;
            };
            serve(listener, identity, host, &version, limits, receiver).await;
        });
        *run = Some(Running {
            stop,
            _task: task,
            port,
            sha256,
        });
        Ok(())
    }

    pub fn status(&self) -> Status {
        let run = self.run.lock();
        let pairing = self.state.pairing.lock();
        let at = now();
        Status {
            running: run.is_some(),
            port: run.as_ref().map(|r| r.port),
            fingerprint: run.as_ref().map(|r| hex_encode(&r.sha256)),
            devices: views(&self.state.devices.lock()),
            devices_locked: self.state.devices_locked,
            pairing_until: pairing.is_open(at),
            request: pairing
                .request(at)
                .map(|Request { name, code }| RequestView {
                    name: name.clone(),
                    code: code.clone(),
                }),
        }
    }

    /// Starts a pairing: a token for two minutes, and the QR code that holds it.
    pub fn open_pairing(&self) -> Result<Invite, String> {
        let (port, sha256) = self
            .run
            .lock()
            .as_ref()
            .map(|r| (r.port, r.sha256))
            .ok_or("Turn on phone access first.")?;
        if self.state.devices_locked {
            return Err("devices.json is from a newer version or damaged. Repair it first.".into());
        }
        let token = uuid::Uuid::new_v4().simple().to_string();
        let at = now();
        self.state.pairing.lock().open(at, token.clone());
        let addresses = reachable(main_address(), &self.state.snapshots.addresses());
        let payload = serde_json::json!({
            "v": 1,
            "host": computer_name(),
            "addresses": addresses,
            "port": port,
            "certSha256": hex_encode(&sha256),
            "token": token,
        })
        .to_string();
        let svg = qrcode::QrCode::new(payload.as_bytes())
            .map_err(|_| "The QR code could not be made.")?
            .render::<qrcode::render::svg::Color>()
            .min_dimensions(240, 240)
            .build();
        Ok(Invite {
            payload,
            svg,
            until: at + super::pairing::LIFETIME.as_secs(),
        })
    }

    pub fn close_pairing(&self) {
        self.state.pairing.lock().close();
    }

    /// The user pressed Allow on the PC.
    pub fn allow(&self) -> Result<(), String> {
        let at = now();
        let allowed = self
            .state
            .pairing
            .lock()
            .allow(at)
            .ok_or("No phone is waiting.")?;
        let added = self
            .state
            .devices
            .lock()
            .add(&allowed.device_id, &allowed.name, &allowed.public_key, at)
            .is_some();
        if !added {
            // Too many phones, or something about this one isn't valid.
            return Err("The phone could not be added. Remove a phone first.".into());
        }
        self.state
            .save_devices()
            .map_err(|_| "The phone list could not be saved.".to_string())
    }

    pub fn deny(&self) {
        self.state.pairing.lock().deny();
    }

    /// Lets a phone watch the terminals (its tier `terminal`), or takes that
    /// away; the stream stops within a moment. Whether the phone was there.
    pub fn set_terminal_view(&self, id: &str, allowed: bool) -> Result<bool, String> {
        let mut devices = self.state.devices.lock();
        let Some(held) = devices.find(id).map(|d| d.tiers.clone()) else {
            return Ok(false);
        };
        // The terminal tiers all go (or the first comes); the others stay.
        let mut tiers = vec![Tier::Read];
        for own in [Tier::Actions, Tier::Approvals] {
            if held.contains(&own) {
                tiers.push(own);
            }
        }
        if allowed {
            tiers.push(Tier::Terminal);
        }
        devices.set_tiers(id, &tiers);
        drop(devices);
        self.state
            .save_devices()
            .map_err(|_| "The phone list could not be saved.".to_string())?;
        Ok(true)
    }

    /// Lets a phone start, stop and restart projects and read their logs (its
    /// tier `actions`), or takes that away. Each action carries its own
    /// signature, so this only decides whether the phone may ask. Whether the
    /// phone was there.
    pub fn set_actions(&self, id: &str, allowed: bool) -> Result<bool, String> {
        self.set_alone(id, Tier::Actions, allowed)
    }

    /// Lets a phone see agents' requests and allow (once) or deny each with its
    /// own signature (its tier `approvals`), or takes that away. Whether the
    /// phone was there.
    pub fn set_approvals(&self, id: &str, allowed: bool) -> Result<bool, String> {
        self.set_alone(id, Tier::Approvals, allowed)
    }

    /// Gives or takes a tier that needs no other.
    fn set_alone(&self, id: &str, tier: Tier, allowed: bool) -> Result<bool, String> {
        let mut devices = self.state.devices.lock();
        let Some(held) = devices.find(id).map(|d| d.tiers.clone()) else {
            return Ok(false);
        };
        let mut tiers: Vec<Tier> = held.into_iter().filter(|t| *t != tier).collect();
        if allowed {
            tiers.push(tier);
        }
        devices.set_tiers(id, &tiers);
        drop(devices);
        self.state
            .save_devices()
            .map_err(|_| "The phone list could not be saved.".to_string())?;
        Ok(true)
    }

    /// Lets a phone type into the sessions it watches (its tier `terminalWrite`),
    /// or takes that away; open windows end at once. It needs `terminal` first.
    /// Whether the phone was there.
    pub fn set_terminal_write(&self, id: &str, allowed: bool) -> Result<bool, String> {
        let mut devices = self.state.devices.lock();
        let Some(held) = devices.find(id).map(|d| d.tiers.clone()) else {
            return Ok(false);
        };
        if allowed && !held.contains(&Tier::Terminal) {
            return Err("Show terminals on this phone first.".into());
        }
        let mut tiers: Vec<Tier> = held
            .into_iter()
            .filter(|t| *t != Tier::TerminalWrite)
            .collect();
        if allowed {
            tiers.push(Tier::TerminalWrite);
        }
        devices.set_tiers(id, &tiers);
        drop(devices);
        self.state
            .save_devices()
            .map_err(|_| "The phone list could not be saved.".to_string())?;
        Ok(true)
    }

    /// Lets a phone open new terminals on this PC (its tier `terminalCreate`),
    /// or takes that away. It needs `terminal` and `terminalWrite` first.
    /// Whether the phone was there.
    pub fn set_terminal_create(&self, id: &str, allowed: bool) -> Result<bool, String> {
        let mut devices = self.state.devices.lock();
        let Some(held) = devices.find(id).map(|d| d.tiers.clone()) else {
            return Ok(false);
        };
        if allowed && !(held.contains(&Tier::Terminal) && held.contains(&Tier::TerminalWrite)) {
            return Err("Let this phone type into terminals first.".into());
        }
        let mut tiers: Vec<Tier> = held
            .into_iter()
            .filter(|t| *t != Tier::TerminalCreate)
            .collect();
        if allowed {
            tiers.push(Tier::TerminalCreate);
        }
        devices.set_tiers(id, &tiers);
        drop(devices);
        self.state
            .save_devices()
            .map_err(|_| "The phone list could not be saved.".to_string())?;
        Ok(true)
    }

    /// Sends an alert about a project to the phones that are connected now.
    pub fn alert(&self, project_id: &str, text: &str) {
        let message = text
            .chars()
            .filter(|c| !c.is_control())
            .take(ALERT_CHARS)
            .collect();
        let mut alerts = self.state.alerts.lock();
        let number = alerts.back().map_or(1, |(last, _)| last + 1);
        if alerts.len() >= MAX_ALERTS {
            alerts.pop_front();
        }
        let event = Event::Alert {
            project_id: Some(project_id.to_owned()),
            message,
        };
        alerts.push_back((number, event));
    }

    /// Forgets a phone; its connection ends within a second. Whether it was there.
    pub fn revoke(&self, id: &str) -> Result<bool, String> {
        let removed = self.state.devices.lock().remove(id);
        if removed {
            self.state
                .save_devices()
                .map_err(|_| "The phone list could not be saved.".to_string())?;
        }
        Ok(removed)
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        if let Some(running) = self.run.lock().take() {
            let _ = running.stop.send(true);
        }
    }
}

#[cfg(test)]
mod tests;
