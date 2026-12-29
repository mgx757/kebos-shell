//! SSH hosts: the saved list (`hosts.json`), the checks that make a host safe to
//! put on a command line, the argument list for Windows' own `ssh.exe`, and a
//! read-only importer for `~/.ssh/config`. No SSH protocol is implemented here.
use crate::{
    error::{AppError, AppResult},
    logs::valid_project_id,
    security::check_reported_folder,
    storage::write_atomic,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

/// The `hosts.json` schema this version reads and writes.
/// Version 2 added `tmux` and `forwards`; a version 1 file has neither.
/// Version 3 added `control`.
pub const SCHEMA_VERSION: u32 = 3;
/// Port forwards kept per host.
pub const MAX_FORWARDS: usize = 10;
const MAX_HOSTS: usize = 200;
/// The most of `~/.ssh/config` that is read.
const MAX_CONFIG_BYTES: u64 = 1024 * 1024;
/// The tab group tints (`GROUP_TINTS` in the interface).
const TINTS: u8 = 6;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Host {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jump_host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_color: Option<u8>,
    /// The tmux session to open or go back to on the host; `None` opens a
    /// plain shell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tmux: Option<String>,
    /// Local ports forwarded to the host while the tab is connected.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forwards: Vec<Forward>,
    /// The server page may start, stop and restart services and containers.
    /// Set by its own switch ([`HostStore::set_control`]), never by the form.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub control: bool,
}

/// `127.0.0.1:local_port` on this computer reaches `remote_host:remote_port`
/// as the SSH host sees it (`ssh -L`).
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Forward {
    pub local_port: u16,
    pub remote_host: String,
    pub remote_port: u16,
}

/// A host as the user entered it: everything but the id.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HostInput {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    #[serde(default)]
    pub identity_file: Option<String>,
    #[serde(default)]
    pub jump_host: Option<String>,
    #[serde(default)]
    pub group_color: Option<u8>,
    #[serde(default)]
    pub tmux: Option<String>,
    #[serde(default)]
    pub forwards: Vec<Forward>,
}

fn invalid(message: &str) -> AppError {
    AppError::invalid(message)
}

// ---- Validation -------------------------------------------------------------

/// A host name, an IPv4 address or a bracketed IPv6 address. The first character
/// is never `-`, so the value can't be read as an option.
fn valid_host(host: &str) -> bool {
    if let Some(inner) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        return inner.parse::<std::net::Ipv6Addr>().is_ok();
    }
    host.len() <= 253
        && host
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

fn valid_user(user: &str) -> bool {
    (1..=64).contains(&user.len())
        && !user.starts_with('-')
        && user
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn valid_name(name: &str) -> bool {
    (1..=60).contains(&name.chars().count()) && !name.chars().any(char::is_control)
}

/// `[user@]host[:port]`, each part by the rules above. IPv6 needs its brackets
/// to carry a port.
fn valid_jump(jump: &str) -> bool {
    let (user, rest) = match jump.split_once('@') {
        Some((user, rest)) => (Some(user), rest),
        None => (None, jump),
    };
    if user.is_some_and(|u| !valid_user(u)) {
        return false;
    }
    let (host, port) = match rest.rsplit_once(':') {
        Some((host, port)) if !host.is_empty() && !host.ends_with(':') && !port.contains(']') => {
            (host, Some(port))
        }
        _ => (rest, None),
    };
    valid_host(host) && port.is_none_or(|p| p.parse::<u16>().is_ok_and(|p| p > 0))
}

/// A key file on a drive. A share is refused before `is_file` looks at it:
/// that would make Windows offer the user's credentials to its server.
fn valid_identity(file: &str) -> bool {
    check_reported_folder(file).is_ok()
        && !file.chars().any(char::is_control)
        && Path::new(file).is_file()
}

/// A tmux session name: letters, digits, `_` and `-`, as tmux allows them
/// without quoting, never starting with `-` (tmux would read an option).
fn valid_tmux(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

/// Why a port forward can't be used, if it can't.
fn forward_problem(forwards: &[Forward]) -> Option<&'static str> {
    if forwards.len() > MAX_FORWARDS {
        return Some("There is a limit of 10 port forwards per host.");
    }
    let mut locals = std::collections::HashSet::new();
    for f in forwards {
        if f.local_port == 0 || f.remote_port == 0 {
            return Some("Forwarded ports must be 1–65535.");
        }
        if !valid_host(&f.remote_host) {
            return Some("A forward's remote host must be a host name or address.");
        }
        if !locals.insert(f.local_port) {
            return Some("Each local port can be forwarded once.");
        }
    }
    None
}

/// Why a host can't be used, in the words shown beside the field.
pub fn problem(input: &HostInput) -> Option<String> {
    let text = if !valid_name(&input.name) {
        "The name must be 1–60 characters."
    } else if !valid_host(&input.host) {
        "The host must be a host name, an IPv4 address or an [IPv6] address."
    } else if input.port == 0 {
        "The port must be 1–65535."
    } else if !valid_user(&input.user) {
        "The user may use letters, digits, . _ - and can't start with -."
    } else if input
        .identity_file
        .as_deref()
        .is_some_and(|f| !valid_identity(f))
    {
        "The identity file must be the absolute path of an existing file."
    } else if input.jump_host.as_deref().is_some_and(|j| !valid_jump(j)) {
        "The jump host must look like user@host:port."
    } else if input.group_color.is_some_and(|c| c >= TINTS) {
        "The colour must be one of the 6 tints."
    } else if input.tmux.as_deref().is_some_and(|t| !valid_tmux(t)) {
        "The tmux session name may use letters, digits, _ and - (not first), at most 32."
    } else {
        forward_problem(&input.forwards)?
    };
    Some(text.into())
}

fn checked(input: &HostInput) -> AppResult<()> {
    match problem(input) {
        Some(text) => Err(AppError::invalid(text)),
        None => Ok(()),
    }
}

fn normalized(mut input: HostInput) -> HostInput {
    input.name = input.name.trim().into();
    input.host = input.host.trim().into();
    input.user = input.user.trim().into();
    let blank = |value: &mut Option<String>| {
        *value = value
            .take()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
    };
    blank(&mut input.identity_file);
    blank(&mut input.jump_host);
    blank(&mut input.tmux);
    for forward in &mut input.forwards {
        forward.remote_host = forward.remote_host.trim().into();
    }
    input
}

/// What runs on the host for a tmux tab: the named session, made or joined,
/// or the login shell where tmux isn't installed. Fixed text around a name
/// that `valid_tmux` allowed.
pub fn tmux_command(session: &str) -> String {
    format!(
        "command -v tmux >/dev/null 2>&1 && exec tmux new-session -A -s {session} || exec \"$SHELL\" -l"
    )
}

// ---- Arguments --------------------------------------------------------------

/// The arguments for `ssh.exe`, one list entry per argument: options first, then
/// `--` and `user@host` last. Every value was checked, and `--` means that even a
/// value that slipped through could not be read as an option.
pub fn arguments(host: &Host) -> AppResult<Vec<String>> {
    let input = HostInput {
        name: host.name.clone(),
        host: host.host.clone(),
        port: host.port,
        user: host.user.clone(),
        identity_file: host.identity_file.clone(),
        jump_host: host.jump_host.clone(),
        group_color: host.group_color,
        tmux: host.tmux.clone(),
        forwards: host.forwards.clone(),
    };
    checked(&input)?;
    let mut args = vec!["-p".into(), host.port.to_string()];
    // A dead link is noticed within 45 seconds instead of hanging the tab.
    args.extend([
        "-o".into(),
        "ServerAliveInterval=15".into(),
        "-o".into(),
        "ServerAliveCountMax=3".into(),
    ]);
    if let Some(file) = &host.identity_file {
        args.extend(["-i".into(), file.clone()]);
    }
    if let Some(jump) = &host.jump_host {
        args.extend(["-J".into(), jump.clone()]);
    }
    for f in &host.forwards {
        // Only this computer can use the port, never the network around it.
        let remote = f.remote_host.trim_start_matches('[').trim_end_matches(']');
        let remote = if remote.contains(':') {
            format!("[{remote}]")
        } else {
            remote.to_owned()
        };
        args.extend([
            "-L".into(),
            format!("127.0.0.1:{}:{remote}:{}", f.local_port, f.remote_port),
        ]);
    }
    if host.tmux.is_some() {
        args.push("-t".into());
    }
    // ssh takes an IPv6 address without its brackets.
    let bare = host.host.trim_start_matches('[').trim_end_matches(']');
    args.extend(["--".into(), format!("{}@{bare}", host.user)]);
    if let Some(session) = &host.tmux {
        args.push(tmux_command(session));
    }
    Ok(args)
}

/// The OpenSSH client, as the platform finds it (`platform::SshLocator`).
/// Debug builds let `OLUZA_SHELL_SSH_PATH` replace it, for tests.
pub fn find_ssh() -> AppResult<PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os("OLUZA_SHELL_SSH_PATH") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Ok(path);
        }
    }
    crate::platform::ssh().find()
}

// ---- Storage ----------------------------------------------------------------

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct HostsFile {
    schema_version: u32,
    hosts: Vec<Host>,
}

/// One upgrade step, from `from` to `from + 1`, each with a test that loads a
/// file of the version before.
fn migrate(from: u32, mut value: Value) -> Result<Value, String> {
    match from {
        // Version 2 only adds fields with defaults: no tmux, no forwards.
        1 => {
            value["schemaVersion"] = Value::from(2);
            Ok(value)
        }
        // Version 3 only adds `control`, off.
        2 => {
            value["schemaVersion"] = Value::from(3);
            Ok(value)
        }
        _ => Err(format!("no upgrade from schema version {from}")),
    }
}

fn load(data: &[u8]) -> AppResult<Vec<Host>> {
    let read_error = |e: String| {
        AppError::storage(crate::storage::preserved(&format!(
            "Could not read hosts.json: {e}."
        )))
    };
    let mut value: Value = serde_json::from_slice(data).map_err(|e| read_error(e.to_string()))?;
    let found = value
        .get("schemaVersion")
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())
        .filter(|&v| v >= 1)
        .ok_or_else(|| read_error("schemaVersion is missing or invalid".into()))?;
    if found > SCHEMA_VERSION {
        return Err(AppError::storage(format!(
            "hosts.json was created by a newer version of OLUZA Shell (schema version {found}). The file has been preserved and will not be changed; update OLUZA Shell to edit your hosts."
        )));
    }
    for version in found..SCHEMA_VERSION {
        value = migrate(version, value).map_err(read_error)?;
    }
    let file: HostsFile = serde_json::from_value(value).map_err(|e| read_error(e.to_string()))?;
    let mut ids = std::collections::HashSet::new();
    if file
        .hosts
        .iter()
        .any(|h| !valid_project_id(&h.id) || !ids.insert(h.id.clone()))
    {
        return Err(AppError::storage(crate::storage::preserved(
            "hosts.json contains invalid or duplicate IDs.",
        )));
    }
    Ok(file.hosts)
}

pub struct HostStore {
    path: PathBuf,
    hosts: Vec<Host>,
    /// Set when the file could not be used. The file is then never written.
    load_error: Option<String>,
}

impl HostStore {
    pub fn open(path: PathBuf) -> Self {
        let (hosts, load_error) = match fs::read(&path) {
            Ok(data) => match load(&data) {
                Ok(hosts) => (hosts, None),
                Err(error) => (Vec::new(), Some(error.message)),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Vec::new(), None),
            Err(e) => (
                Vec::new(),
                Some(crate::storage::preserved(&format!(
                    "Could not read hosts.json: {e}."
                ))),
            ),
        };
        Self {
            path,
            hosts,
            load_error,
        }
    }

    pub fn list(&self) -> Vec<Host> {
        self.hosts.clone()
    }

    pub fn get(&self, id: &str) -> Option<Host> {
        self.hosts.iter().find(|h| h.id == id).cloned()
    }

    fn persist(&mut self, hosts: Vec<Host>) -> AppResult<Vec<Host>> {
        if let Some(error) = &self.load_error {
            return Err(AppError::storage(error.clone()));
        }
        let data = serde_json::to_vec_pretty(&HostsFile {
            schema_version: SCHEMA_VERSION,
            hosts: hosts.clone(),
        })
        .map_err(|e| AppError::storage(format!("Cannot save hosts: {e}")))?;
        write_atomic(&self.path, &data)
            .map_err(|e| AppError::storage(format!("Cannot save hosts: {e}")))?;
        self.hosts = hosts;
        Ok(self.list())
    }

    pub fn add(&mut self, input: HostInput) -> AppResult<Vec<Host>> {
        self.add_all(vec![input])
    }

    /// Adds every host, or none: each is checked before the file is written
    /// once, so an entry that can't be used leaves the list as it was.
    pub fn add_all(&mut self, inputs: Vec<HostInput>) -> AppResult<Vec<Host>> {
        let mut hosts = self.hosts.clone();
        for input in inputs {
            let input = normalized(input);
            checked(&input)?;
            if hosts.len() >= MAX_HOSTS {
                return Err(invalid("There is a limit of 200 hosts."));
            }
            hosts.push(Host {
                id: uuid::Uuid::new_v4().to_string(),
                name: input.name,
                host: input.host,
                port: input.port,
                user: input.user,
                identity_file: input.identity_file,
                jump_host: input.jump_host,
                group_color: input.group_color,
                tmux: input.tmux.clone(),
                forwards: input.forwards.clone(),
                control: false,
            });
        }
        self.persist(hosts)
    }

    pub fn update(&mut self, host: Host) -> AppResult<Vec<Host>> {
        let input = normalized(HostInput {
            name: host.name,
            host: host.host,
            port: host.port,
            user: host.user,
            identity_file: host.identity_file,
            jump_host: host.jump_host,
            group_color: host.group_color,
            tmux: host.tmux.clone(),
            forwards: host.forwards.clone(),
        });
        checked(&input)?;
        let mut hosts = self.hosts.clone();
        let existing = hosts
            .iter_mut()
            .find(|h| h.id == host.id)
            .ok_or_else(|| AppError::not_found("This host no longer exists."))?;
        let same_account = existing.host == input.host
            && existing.port == input.port
            && existing.user == input.user
            && existing.jump_host == input.jump_host;
        *existing = Host {
            id: host.id,
            name: input.name,
            host: input.host,
            port: input.port,
            user: input.user,
            identity_file: input.identity_file,
            jump_host: input.jump_host,
            group_color: input.group_color,
            tmux: input.tmux.clone(),
            forwards: input.forwards.clone(),
            // For the server it was turned on for, not for another address.
            control: existing.control && same_account,
        };
        self.persist(hosts)
    }

    pub fn set_control(&mut self, id: &str, on: bool) -> AppResult<Vec<Host>> {
        let mut hosts = self.hosts.clone();
        let host = hosts
            .iter_mut()
            .find(|h| h.id == id)
            .ok_or_else(|| AppError::not_found("This host no longer exists."))?;
        host.control = on;
        self.persist(hosts)
    }

    pub fn remove(&mut self, id: &str) -> AppResult<Vec<Host>> {
        if self.get(id).is_none() {
            return Err(AppError::not_found("This host no longer exists."));
        }
        let hosts = self.hosts.iter().filter(|h| h.id != id).cloned().collect();
        self.persist(hosts)
    }
}

// ---- Importing ~/.ssh/config ------------------------------------------------

/// A concrete `Host` entry of an SSH config, ready to be previewed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedHost {
    pub alias: String,
    pub host_name: String,
    pub user: Option<String>,
    pub port: Option<u16>,
    pub identity_file: Option<String>,
    pub proxy_jump: Option<String>,
    /// Why it can't be added as it is, if it can't.
    #[serde(default)]
    pub problem: Option<String>,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigImport {
    pub hosts: Vec<ImportedHost>,
    /// Things that were left out, such as `Include` lines.
    pub notes: Vec<String>,
}

/// Splits a config line into words. Double quotes group, `#` outside quotes ends
/// the line, and the first `=` right after the keyword counts as a space.
fn words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut started = false;
    for c in line.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            '#' if !quoted => break,
            c if c.is_whitespace() && !quoted => {
                if started {
                    words.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            '=' if !quoted && words.is_empty() && started => {
                words.push(std::mem::take(&mut current));
                started = false;
            }
            c => {
                current.push(c);
                started = true;
            }
        }
    }
    if started {
        words.push(current);
    }
    words
}

fn expand_home(path: &str, home: &str) -> String {
    match path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")) {
        Some(rest) => Path::new(home).join(rest).to_string_lossy().into_owned(),
        None if path == "~" => home.into(),
        None => path.into(),
    }
}

pub fn parse_config(text: &str, home: &str) -> ConfigImport {
    let mut import = ConfigImport::default();
    // Entries of the `Host` line being read; options apply to all of them.
    let mut block: Vec<usize> = Vec::new();
    let mut included = false;
    for line in text.lines() {
        let words = words(line);
        let Some((keyword, args)) = words.split_first() else {
            continue;
        };
        // `Keyword = value` and `Keyword =value`: the equals sign is a separator.
        let mut args = args.to_vec();
        if args.first().is_some_and(|a| a == "=") {
            args.remove(0);
        } else if let Some(first) = args.first_mut() {
            if let Some(rest) = first.strip_prefix('=') {
                *first = rest.into();
            }
        }
        let args = &args[..];
        let value = args.first().map(String::as_str);
        match keyword.to_ascii_lowercase().as_str() {
            "host" => {
                block = Vec::new();
                for pattern in args {
                    if pattern.contains(['*', '?', '!']) || pattern.is_empty() {
                        continue;
                    }
                    import.hosts.push(ImportedHost {
                        alias: pattern.clone(),
                        host_name: pattern.clone(),
                        ..ImportedHost::default()
                    });
                    block.push(import.hosts.len() - 1);
                }
            }
            "match" => block = Vec::new(),
            "include" => {
                if !included {
                    included = true;
                    import.notes.push(
                        "Include lines were ignored; hosts in included files are not listed."
                            .into(),
                    );
                }
            }
            option => {
                let Some(value) = value else { continue };
                for &index in &block {
                    let entry = &mut import.hosts[index];
                    match option {
                        "hostname" => entry.host_name = value.into(),
                        "user" => entry.user = Some(value.into()),
                        "port" => entry.port = value.parse().ok(),
                        // The first one counts, as in ssh. Tokens such as %d
                        // are not expanded, so such a path is left out.
                        "identityfile" if entry.identity_file.is_none() && !value.contains('%') => {
                            entry.identity_file = Some(expand_home(value, home));
                        }
                        "proxyjump" if entry.proxy_jump.is_none() && value != "none" => {
                            entry.proxy_jump = Some(value.into());
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    for entry in &mut import.hosts {
        entry.problem = problem(&entry_input(entry));
    }
    import
}

/// The host an imported entry would become, with the missing parts at their
/// defaults: port 22, and the user's own name as ssh would use it.
pub fn entry_input(entry: &ImportedHost) -> HostInput {
    HostInput {
        name: entry.alias.clone(),
        host: entry.host_name.clone(),
        port: entry.port.unwrap_or(22),
        user: entry
            .user
            .clone()
            .or_else(|| std::env::var("USERNAME").ok())
            .unwrap_or_default(),
        identity_file: entry.identity_file.clone(),
        jump_host: entry.proxy_jump.clone(),
        group_color: None,
        tmux: None,
        forwards: Vec::new(),
    }
}

/// Reads `~/.ssh/config`, at most 1 MiB of it. A missing file is an empty list.
pub fn read_config(home: &str) -> AppResult<ConfigImport> {
    let path = Path::new(home).join(".ssh").join("config");
    let file = match fs::File::open(&path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(ConfigImport::default()),
        Err(e) => return Err(AppError::io(format!("Cannot read the SSH config: {e}"))),
    };
    let mut bytes = Vec::new();
    file.take(MAX_CONFIG_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| AppError::io(format!("Cannot read the SSH config: {e}")))?;
    if bytes.len() as u64 > MAX_CONFIG_BYTES {
        return Err(invalid("The SSH config is larger than 1 MiB."));
    }
    Ok(parse_config(&String::from_utf8_lossy(&bytes), home))
}

/// The matching public key of an identity file, if there is a `.pub` beside it.
pub fn public_key(identity_file: &str) -> AppResult<String> {
    if !valid_identity(identity_file) {
        return Err(invalid(
            "The identity file must be an existing absolute path.",
        ));
    }
    let mut name = std::ffi::OsString::from(identity_file);
    name.push(".pub");
    let mut text = String::new();
    fs::File::open(PathBuf::from(name))
        .and_then(|file| file.take(16 * 1024).read_to_string(&mut text))
        .map_err(|_| AppError::not_found("There is no public key beside this identity file."))?;
    Ok(text.trim().into())
}

/// Whether a line of `ssh.exe` output is worth showing as the reason for a
/// disconnect: not blank and not just terminal control text.
pub fn last_error_line(output: &[u8]) -> String {
    let text = String::from_utf8_lossy(output);
    let mut clean = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // Skip a CSI sequence (ESC [ ... final byte) or an OSC (ESC ] ... BEL/ST).
            match chars.next() {
                Some('[') => {
                    for n in chars.by_ref() {
                        if ('@'..='~').contains(&n) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    while let Some(n) = chars.next() {
                        if n == '\u{7}' || (n == '\u{1b}' && chars.next() == Some('\\')) {
                            break;
                        }
                    }
                }
                _ => {}
            }
        } else if c == '\n' || c == '\r' || !c.is_control() {
            clean.push(c);
        }
    }
    clean
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .unwrap_or_default()
        .chars()
        .take(300)
        .collect()
}

#[cfg(test)]
mod tests;
