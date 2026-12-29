//! The server page: looks at a Linux server over SSH, and starts, stops or
//! restarts its services and containers. Each call runs the system's own
//! `ssh` once with `BatchMode=yes`, so it never waits for a password, and
//! gives `sh` on the server a script on standard input. Nothing is installed
//! there.
//!
//! Every script is fixed text. The only values that go into one are a unit or
//! container name, checked by [`valid_unit`] and [`valid_container`] and then
//! quoted. Reading never uses `sudo` and never writes. An action needs the
//! host's `control` switch, uses `sudo -n` (which fails instead of asking for
//! a password), and never touches what keeps the server reachable
//! ([`guarded`]). What the server prints is data: it is parsed, stripped of
//! control characters and shown as text.
use crate::{
    error::{AppError, AppResult, ErrorCode},
    ssh::Host,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::{self, Read, Write},
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::Duration,
};

mod parse;
mod watch;

pub use watch::{watch, Event, Live, Watches};

const READ_WAIT: Duration = Duration::from_secs(30);
/// Stopping a service may take systemd 90 seconds before it kills it.
const ACTION_WAIT: Duration = Duration::from_secs(120);
const MAX_OUTPUT: u64 = 4 * 1024 * 1024;
/// Of what an action printed.
const MAX_ACTION_CHARS: usize = 2000;

// ---- What the page shows ----------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    pub host_name: String,
    pub os: String,
    pub kernel: String,
    pub uptime_seconds: Option<u64>,
    /// Over 1, 5 and 15 minutes; empty when unknown.
    pub load: Vec<f64>,
    pub cores: Option<u32>,
    /// Busy share of all cores over one second, 0 to 100.
    pub cpu: Option<f64>,
    pub memory_total: Option<u64>,
    pub memory_used: Option<u64>,
    pub swap_total: Option<u64>,
    pub swap_used: Option<u64>,
    /// Bytes a second over the same second, on every interface but loopback.
    pub received: Option<u64>,
    pub sent: Option<u64>,
    pub disks: Vec<Disk>,
    pub logins: Vec<String>,
    /// Services in the failed state; none without systemd.
    pub failed_services: Option<Vec<String>>,
    pub running_services: Option<u32>,
    /// None where Docker isn't there or this user may not ask it.
    pub containers: Option<ContainerCounts>,
    /// The system asks for a restart to finish an update.
    pub reboot_needed: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerCounts {
    pub running: u32,
    pub total: u32,
    /// Unhealthy, dead, or restarting again and again.
    pub troubled: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Disk {
    pub device: String,
    pub mount: String,
    pub total: u64,
    pub used: u64,
    /// As `df` counts it: space kept for root is not free.
    pub percent: f64,
}

/// Part of the page, or why this server doesn't have it, as it said so.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "status")]
pub enum Part<T> {
    Ready { items: Vec<T> },
    Unavailable { reason: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Service {
    pub name: String,
    pub active: String,
    pub sub: String,
    pub description: String,
    /// Only changed from a terminal: see [`guarded`].
    pub guarded: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Container {
    pub id: String,
    pub name: String,
    pub image: String,
    pub state: String,
    pub status: String,
    pub ports: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Process {
    pub pid: u32,
    pub user: String,
    pub cpu: f64,
    pub memory: f64,
    pub elapsed: String,
    pub command: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Port {
    pub port: u16,
    pub addresses: Vec<String>,
    /// The program, when this user may see it.
    pub process: Option<String>,
    /// Listens on more than the server itself.
    pub open: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    pub processes: Part<Process>,
    pub ports: Part<Port>,
}

/// One service or container, up close. No environment values: they hold secrets.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Detail {
    /// Only changed from a terminal: see [`guarded`].
    pub guarded: bool,
    pub facts: Part<Fact>,
    pub logs: Part<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fact {
    /// Named by the interface (`server.fact.*`).
    pub key: &'static str,
    pub value: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Priority {
    #[default]
    All,
    Warning,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Service,
    Container,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Target {
    pub kind: Kind,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Verb {
    Start,
    Stop,
    Restart,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionCommand {
    /// What the app runs, as the confirmation shows it.
    pub command: String,
    /// The same for a terminal, where `sudo` can ask for its password.
    pub terminal: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionResult {
    pub ok: bool,
    /// `sudo` wants a password (or isn't there): finish it in a terminal.
    pub needs_terminal: bool,
    pub output: String,
}

// ---- Checks -----------------------------------------------------------------

/// A systemd unit name, without the escapes (`\x2d`) some have.
pub fn valid_unit(name: &str) -> bool {
    (1..=256).contains(&name.len())
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '@' | '.' | '_' | ':' | '-'))
}

pub fn valid_container(name: &str) -> bool {
    (1..=128).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// Services that keep the server reachable: SSH, the network, VPNs and the
/// firewall. One wrong press could lock the owner out, so the page never
/// changes them.
pub fn guarded(unit: &str) -> bool {
    const NAMES: [&str; 20] = [
        "ssh",
        "sshd",
        "dropbear",
        "networking",
        "network",
        "NetworkManager",
        "systemd-networkd",
        "systemd-resolved",
        "dhcpcd",
        "wpa_supplicant",
        "tailscaled",
        "zerotier-one",
        "cloudflared",
        "ufw",
        "firewalld",
        "nftables",
        "iptables",
        "netfilter-persistent",
        "dbus",
        "dbus-broker",
    ];
    let name = unit.strip_suffix(".service").unwrap_or(unit);
    let base = name.split('@').next().unwrap_or(name);
    NAMES.contains(&base) || base == "wg-quick" || base.starts_with("openvpn")
}

fn checked(target: &Target) -> AppResult<String> {
    let ok = match target.kind {
        Kind::Service => valid_unit(&target.name),
        Kind::Container => valid_container(&target.name),
    };
    if ok {
        // Neither rule allows a quote, so this is one word to any shell.
        Ok(format!("'{}'", target.name))
    } else {
        Err(AppError::invalid(
            "That name has characters this page doesn't send.",
        ))
    }
}

/// The command for an action, or why this page doesn't run it.
pub fn action_command(host: &Host, target: &Target, verb: Verb) -> AppResult<ActionCommand> {
    let name = checked(target)?;
    let verb = match verb {
        Verb::Start => "start",
        Verb::Stop => "stop",
        Verb::Restart => "restart",
    };
    Ok(match target.kind {
        Kind::Container => {
            let command = format!("docker {verb} {name}");
            ActionCommand {
                terminal: command.clone(),
                command,
            }
        }
        Kind::Service => {
            if !target.name.ends_with(".service") || guarded(&target.name) {
                return Err(AppError::invalid(
                    "Change this service from a terminal: it can cut your own connection.",
                ));
            }
            let base = format!("systemctl {verb} {name}");
            if host.user == "root" {
                ActionCommand {
                    terminal: base.clone(),
                    command: base,
                }
            } else {
                ActionCommand {
                    command: format!("sudo -n {base}"),
                    terminal: format!("sudo {base}"),
                }
            }
        }
    })
}

// ---- Running a script on the server -----------------------------------------

/// The arguments for `ssh`: never a prompt, no terminal, no forwards.
fn arguments(host: &Host) -> AppResult<Vec<String>> {
    crate::ssh::arguments(host)?;
    let mut args: Vec<String> = vec!["-T".into()];
    for option in [
        "BatchMode=yes",
        "ConnectTimeout=10",
        "ServerAliveInterval=10",
        "ServerAliveCountMax=3",
        "ClearAllForwardings=yes",
        "RemoteCommand=none",
    ] {
        args.extend(["-o".into(), option.into()]);
    }
    args.extend(["-p".into(), host.port.to_string()]);
    if let Some(file) = &host.identity_file {
        args.extend(["-i".into(), file.clone()]);
    }
    if let Some(jump) = &host.jump_host {
        args.extend(["-J".into(), jump.clone()]);
    }
    let bare = host.host.trim_start_matches('[').trim_end_matches(']');
    args.extend(["--".into(), format!("{}@{bare}", host.user), "sh".into()]);
    Ok(args)
}

/// What one command of a script printed, and how it ended. No status means
/// the connection or the size limit cut it off.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Section {
    text: String,
    status: Option<i32>,
}

impl Section {
    fn ok(&self) -> bool {
        self.status == Some(0)
    }

    /// The first line it printed, for "not available".
    fn reason(&self) -> String {
        let line = self.text.lines().map(str::trim).find(|l| !l.is_empty());
        clean(line.unwrap_or("")).chars().take(300).collect()
    }
}

/// `$T` keeps a command that can hang, such as one that asks Docker, short.
const PRELUDE: &str = "LC_ALL=C; export LC_ALL\nPATH=\"$PATH:/usr/local/bin:/usr/sbin:/sbin\"; export PATH\nT=; command -v timeout >/dev/null 2>&1 && T='timeout 5'\n";

fn marked(mark: &str, commands: &[(&str, String)]) -> String {
    commands
        .iter()
        .map(|(name, command)| {
            format!("printf '\\n{mark} {name}\\n'\n{command}\nprintf '\\n{mark} =%s\\n' \"$?\"\n")
        })
        .collect()
}

/// The script for `sh`: each command between marker lines that carry `mark`,
/// a word made up for this run, so nothing a server prints can pass for one.
fn script(mark: &str, commands: &[(&str, String)]) -> String {
    let mut text = format!("{PRELUDE}{{\n");
    text.push_str(&marked(mark, commands));
    // The braces make sh read all of it first; no command may read the rest.
    text.push_str("} </dev/null\nexit 0\n");
    text
}

fn sections(mark: &str, text: &str) -> HashMap<String, Section> {
    let mut found: HashMap<String, Section> = HashMap::new();
    let mut current: Option<String> = None;
    for line in text.lines() {
        if let Some(rest) = line
            .strip_prefix(mark)
            .and_then(|rest| rest.strip_prefix(' '))
        {
            if let Some(status) = rest.strip_prefix('=') {
                if let Some(section) = current.take().and_then(|name| found.get_mut(&name)) {
                    section.status = status.trim().parse().ok();
                }
            } else {
                found.insert(rest.to_owned(), Section::default());
                current = Some(rest.to_owned());
            }
        } else if let Some(section) = current.as_ref().and_then(|name| found.get_mut(name)) {
            section.text.push_str(line);
            section.text.push('\n');
        }
    }
    found
}

/// Why `ssh` failed before the script ran, from what it said.
fn connection_error(problem: &str, status: Option<i32>) -> AppError {
    let has = |text: &str| problem.contains(text);
    if has("Host key verification failed") || has("HOST IDENTIFICATION HAS CHANGED") {
        return AppError::new(
            ErrorCode::SshHostKey,
            "This server's key isn't trusted yet, or it changed.",
        );
    }
    if has("Permission denied") || has("Too many authentication failures") {
        return AppError::new(
            ErrorCode::SshKeyNeeded,
            "The server didn't accept a key. This page needs one: set it up with the host's key button.",
        );
    }
    let last = problem
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let last: String = clean(last).chars().take(300).collect();
    if status == Some(255) {
        AppError::new(
            ErrorCode::ServerUnreachable,
            format!("Could not connect to the server. {last}"),
        )
    } else {
        AppError::new(
            ErrorCode::ServerUnsupported,
            format!("This page works with Linux servers. {last}"),
        )
    }
}

/// Reads up to the limit, then lets the rest go by so the other end can finish.
fn read_capped(mut from: impl Read, limit: u64) -> String {
    let mut data = Vec::new();
    let _ = from.by_ref().take(limit).read_to_end(&mut data);
    let _ = io::copy(&mut from, &mut io::sink());
    String::from_utf8_lossy(&data).into_owned()
}

fn new_mark() -> String {
    format!("@@{}", uuid::Uuid::new_v4().simple())
}

/// `ssh` with `sh` waiting on the server for its script.
fn spawn(host: &Host) -> AppResult<Child> {
    let mut command = Command::new(crate::ssh::find_ssh()?);
    command
        .args(arguments(host)?)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
        .spawn()
        .map_err(|e| AppError::io(format!("ssh could not start: {e}")))
}

fn run(
    host: &Host,
    commands: &[(&str, String)],
    wait: Duration,
) -> AppResult<HashMap<String, Section>> {
    let mark = new_mark();
    let mut child = spawn(host)?;
    let text = script(&mark, commands);
    if let Some(mut input) = child.stdin.take() {
        // A failed connection closes this early; its message says why.
        let _ = input.write_all(text.as_bytes());
    }
    let (send, receive) = mpsc::channel();
    if let (Some(out), Some(err)) = (child.stdout.take(), child.stderr.take()) {
        let problem = std::thread::spawn(move || read_capped(err, 64 * 1024));
        std::thread::spawn(move || {
            let text = read_capped(out, MAX_OUTPUT);
            let _ = send.send((text, problem.join().unwrap_or_default()));
        });
    }
    let Ok((text, problem)) = receive.recv_timeout(wait) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(AppError::new(
            ErrorCode::ServerTimeout,
            "The server took too long to answer.",
        ));
    };
    let status = child.wait().map_err(|e| AppError::io(e.to_string()))?;
    let found = sections(&mark, &text);
    if found.is_empty() {
        return Err(connection_error(&problem, status.code()));
    }
    Ok(found)
}

/// Without the control characters and escape sequences a log may hold.
fn clean(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for c in chars.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&c) {
                        break;
                    }
                }
            }
        } else if c == '\t' {
            out.push_str("    ");
        } else if !c.is_control() {
            out.push(c);
        }
    }
    out
}

// ---- Reading ----------------------------------------------------------------

fn section(found: &mut HashMap<String, Section>, name: &str) -> Section {
    found.remove(name).unwrap_or_default()
}

const SERVICES: &str =
    "systemctl list-units --type=service --all --no-legend --no-pager --plain --full 2>&1";
const CONTAINERS: &str =
    "$T docker ps -a --format '{{.ID}}|{{.Names}}|{{.Image}}|{{.State}}|{{.Status}}|{{.Ports}}' 2>&1";

pub fn services(host: &Host) -> AppResult<Part<Service>> {
    let mut found = run(host, &[("services", SERVICES.into())], READ_WAIT)?;
    Ok(parse::services(&section(&mut found, "services")))
}

pub fn containers(host: &Host) -> AppResult<Part<Container>> {
    let mut found = run(host, &[("containers", CONTAINERS.into())], READ_WAIT)?;
    Ok(parse::containers(&section(&mut found, "containers")))
}

pub fn activity(host: &Host) -> AppResult<Activity> {
    let commands = [
        (
            "processes",
            "ps -eo pid=,user=,pcpu=,pmem=,etime=,comm= --sort=-pcpu 2>&1".to_owned(),
        ),
        (
            "ports",
            "ss -tlnpH 2>/dev/null || ss -tlnH 2>/dev/null || netstat -tln 2>&1".to_owned(),
        ),
    ];
    let mut found = run(host, &commands, READ_WAIT)?;
    Ok(Activity {
        processes: parse::processes(&section(&mut found, "processes")),
        ports: parse::ports(&section(&mut found, "ports")),
    })
}

fn log_command(target: Option<&Target>, priority: Priority, lines: u32) -> AppResult<String> {
    let lines = lines.clamp(50, 1000);
    if let Some(target) = target {
        let name = checked(target)?;
        if target.kind == Kind::Container {
            return Ok(format!(
                "docker logs --timestamps --tail {lines} {name} 2>&1"
            ));
        }
    }
    let priority = match priority {
        Priority::All => "",
        Priority::Warning => " -p warning",
        Priority::Error => " -p err",
    };
    let unit = match target {
        Some(target) => format!(" -u {}", checked(target)?),
        None => String::new(),
    };
    Ok(format!(
        "journalctl -n {lines} --no-pager -o short-iso{priority}{unit} 2>&1"
    ))
}

fn detail_commands(target: &Target) -> AppResult<Vec<(&'static str, String)>> {
    let name = checked(target)?;
    let logs = log_command(Some(target), Priority::All, 100)?;
    Ok(match target.kind {
        Kind::Service => vec![
            (
                "facts",
                format!("systemctl show {name} --no-pager -p {} 2>&1", parse::SHOWN.join(",")),
            ),
            ("logs", logs),
        ],
        Kind::Container => vec![
            ("facts", format!("$T docker inspect --type container --format '{}' {name} 2>&1", parse::INSPECT)),
            (
                "stats",
                format!("$T docker stats --no-stream --format '{{{{.CPUPerc}}}}|{{{{.MemUsage}}}}|{{{{.NetIO}}}}' {name} 2>/dev/null"),
            ),
            ("logs", logs),
        ],
    })
}

pub fn detail(host: &Host, target: &Target) -> AppResult<Detail> {
    let mut found = run(host, &detail_commands(target)?, READ_WAIT)?;
    let facts = section(&mut found, "facts");
    Ok(Detail {
        guarded: target.kind == Kind::Service && guarded(&target.name),
        facts: match target.kind {
            Kind::Service => parse::service_facts(&facts),
            Kind::Container => parse::container_facts(&facts, &section(&mut found, "stats")),
        },
        logs: parse::logs(&section(&mut found, "logs")),
    })
}

// ---- Acting -----------------------------------------------------------------

fn action_result(section: &Section) -> ActionResult {
    let output: Vec<String> = section
        .text
        .lines()
        .map(clean)
        .filter(|l| !l.trim().is_empty())
        .collect();
    let output: String = output.join("\n").chars().take(MAX_ACTION_CHARS).collect();
    let ok = section.ok();
    // sudo and its Rust rewrite word it differently.
    let needs_terminal = !ok
        && [
            "password is required",
            "authentication is required",
            "terminal is required",
            "is not in the sudoers file",
            "not allowed to",
            "sudo: not found",
        ]
        .iter()
        .any(|text| output.contains(text));
    ActionResult {
        ok,
        needs_terminal,
        output,
    }
}

/// Starts, stops or restarts a service or a container the user confirmed.
/// A connection lost after the command was sent: it may have run. Only one
/// that was never made is sure to have done nothing.
fn unanswered(error: AppError) -> AppError {
    let never_made = ["connect to host", "Could not resolve"];
    if error.code == ErrorCode::ServerUnreachable
        && !never_made.iter().any(|text| error.message.contains(text))
    {
        return AppError::new(
            ErrorCode::ServerTimeout,
            "The connection ended before the server answered.",
        );
    }
    error
}

pub fn act(host: &Host, target: &Target, verb: Verb) -> AppResult<ActionResult> {
    if !host.control {
        return Err(AppError::new(
            ErrorCode::PermissionUnavailable,
            "Turn on control for this server first.",
        ));
    }
    let command = action_command(host, target, verb)?.command;
    let mut found =
        run(host, &[("action", format!("{command} 2>&1"))], ACTION_WAIT).map_err(unanswered)?;
    let section = section(&mut found, "action");
    if section.status.is_none() {
        // The connection dropped in the middle: it may have run.
        return Err(AppError::new(
            ErrorCode::ServerTimeout,
            "The connection ended before the server answered.",
        ));
    }
    Ok(action_result(&section))
}

#[cfg(test)]
mod tests;
