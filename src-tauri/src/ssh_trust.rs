//! An SSH host's key checked in the app before the first connection, instead
//! of `ssh`'s yes/no question inside the terminal: the key is read with
//! `ssh-keyscan`, its SHA256 fingerprint shown, and once the user trusts it,
//! it is added to `~/.ssh/known_hosts`, where `ssh` then finds it. A key that
//! no longer matches the one known is shown as a warning and never added.
//! Also: a new key pair for a host, made with `ssh-keygen`.
//!
//! Only OpenSSH's own tools beside `ssh.exe` are run, never a shell, with
//! arguments from a host that passed `ssh::problem`. Hosts reached through a
//! jump host are left to `ssh` itself: they can't be scanned from here.
use crate::{
    error::{AppError, AppResult},
    ssh::Host,
};
use serde::Serialize;
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    time::Duration,
};

const SCAN_SECONDS: &str = "5";
const TOOL_WAIT: Duration = Duration::from_secs(20);
/// Key types offered, strongest first.
pub const KEY_TYPES: [&str; 7] = [
    "ssh-ed25519",
    "ecdsa-sha2-nistp256",
    "ecdsa-sha2-nistp384",
    "ecdsa-sha2-nistp521",
    "rsa-sha2-512",
    "rsa-sha2-256",
    "ssh-rsa",
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostKey {
    pub key_type: String,
    /// The key, base64 as in `known_hosts`.
    pub key: String,
    /// `SHA256:…`, as `ssh` shows it.
    pub fingerprint: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "status")]
pub enum HostCheck {
    /// `known_hosts` has one of the host's keys: connect.
    Known,
    /// Never seen: show the fingerprints and ask.
    Unknown { keys: Vec<HostKey> },
    /// `known_hosts` has the host with other keys: someone may be in the
    /// middle. Never trusted from here.
    Changed { keys: Vec<HostKey> },
    /// Not scanned (a jump host, the tools missing, the host not answering):
    /// `ssh` asks itself, as before.
    Skipped,
}

/// The name `known_hosts` uses: `host`, or `[host]:port` off port 22.
pub fn host_spec(host: &str, port: u16) -> String {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    if port == 22 {
        bare.to_owned()
    } else {
        format!("[{bare}]:{port}")
    }
}

fn plausible_key(key_type: &str, key: &str) -> bool {
    KEY_TYPES.contains(&key_type)
        && (16..=4096).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
}

/// The keys in `known_hosts` lines (or `ssh-keyscan` output): type and key,
/// skipping comments, markers such as `@revoked`, and anything malformed.
pub fn parse_keys(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter(|line| !line.trim_start().starts_with(['#', '@']))
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let _host = parts.next()?;
            let (key_type, key) = (parts.next()?, parts.next()?);
            plausible_key(key_type, key).then(|| (key_type.to_owned(), key.to_owned()))
        })
        .collect()
}

/// The `SHA256:…` fingerprints in `ssh-keygen -l` output, in order.
pub fn parse_fingerprints(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            line.split_whitespace()
                .find(|word| word.starts_with("SHA256:"))
                .map(str::to_owned)
        })
        .collect()
}

/// What `known_hosts` says of a host it has `known` keys for, given the keys
/// it offers now.
pub fn compare(known: &[(String, String)], offered: &[(String, String)]) -> Verdict {
    if known.is_empty() {
        Verdict::Unknown
    } else if offered.iter().any(|o| known.contains(o)) {
        Verdict::Known
    } else {
        Verdict::Changed
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Known,
    Unknown,
    Changed,
}

/// An OpenSSH tool beside `ssh.exe`.
fn tool(name: &str) -> AppResult<PathBuf> {
    let ssh = crate::ssh::find_ssh()?;
    let file = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    };
    let path = ssh
        .parent()
        .map(|dir| dir.join(file))
        .filter(|p| p.is_file())
        .ok_or_else(|| AppError::not_found(format!("{name} was not found beside ssh.")))?;
    Ok(path)
}

/// Runs a tool and returns its standard output, or `None` when it failed to
/// start or took longer than [`TOOL_WAIT`].
fn run(program: &Path, args: &[&str]) -> Option<(String, i32)> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().ok()?;
    let mut out = child.stdout.take()?;
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let mut text = String::new();
        let _ = out.by_ref().take(256 * 1024).read_to_string(&mut text);
        let _ = send.send(text);
    });
    let Ok(text) = receive.recv_timeout(TOOL_WAIT) else {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };
    let code = child.wait().ok()?.code().unwrap_or(-1);
    Some((text, code))
}

fn known_hosts() -> AppResult<PathBuf> {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .ok_or_else(|| AppError::io("Your user folder could not be found."))?;
    Ok(PathBuf::from(home).join(".ssh").join("known_hosts"))
}

/// The keys `host` offers now.
fn scan(host: &Host) -> Option<Vec<(String, String)>> {
    let keyscan = tool("ssh-keyscan").ok()?;
    let bare = host.host.trim_start_matches('[').trim_end_matches(']');
    let port = host.port.to_string();
    let (text, _) = run(&keyscan, &["-T", SCAN_SECONDS, "-p", &port, "--", bare])?;
    let keys = parse_keys(&text);
    (!keys.is_empty()).then_some(keys)
}

/// The fingerprints of `keys`, in order, from `ssh-keygen -l`.
fn fingerprints(keys: &[(String, String)]) -> Option<Vec<String>> {
    let keygen = tool("ssh-keygen").ok()?;
    let file = std::env::temp_dir().join(format!("oluza-keys-{}", uuid::Uuid::new_v4()));
    let lines: String = keys.iter().map(|(t, k)| format!("{t} {k}\n")).collect();
    fs::write(&file, lines).ok()?;
    let name = file.to_string_lossy().into_owned();
    let result = run(&keygen, &["-l", "-f", &name]);
    let _ = fs::remove_file(&file);
    let found = parse_fingerprints(&result?.0);
    (found.len() == keys.len()).then_some(found)
}

/// The keys `known_hosts` has for `spec`, hashed entries included.
fn known_keys(spec: &str) -> Option<Vec<(String, String)>> {
    let file = known_hosts().ok()?;
    if !file.is_file() {
        return Some(Vec::new());
    }
    let keygen = tool("ssh-keygen").ok()?;
    let name = file.to_string_lossy().into_owned();
    // Exit 1 is "not found"; anything else that isn't 0 is an error.
    match run(&keygen, &["-F", spec, "-f", &name])? {
        (text, 0) => Some(parse_keys(&text)),
        (_, 1) => Some(Vec::new()),
        _ => None,
    }
}

fn with_fingerprints(keys: Vec<(String, String)>) -> Option<Vec<HostKey>> {
    let prints = fingerprints(&keys)?;
    let mut list: Vec<HostKey> = keys
        .into_iter()
        .zip(prints)
        .map(|((key_type, key), fingerprint)| HostKey {
            key_type,
            key,
            fingerprint,
        })
        .collect();
    list.sort_by_key(|k| KEY_TYPES.iter().position(|t| *t == k.key_type));
    Some(list)
}

pub fn check(host: &Host) -> HostCheck {
    if host.jump_host.is_some() {
        return HostCheck::Skipped;
    }
    let Some(offered) = scan(host) else {
        return HostCheck::Skipped;
    };
    let Some(known) = known_keys(&host_spec(&host.host, host.port)) else {
        return HostCheck::Skipped;
    };
    match compare(&known, &offered) {
        Verdict::Known => HostCheck::Known,
        verdict => match with_fingerprints(offered) {
            Some(keys) if verdict == Verdict::Unknown => HostCheck::Unknown { keys },
            Some(keys) => HostCheck::Changed { keys },
            None => HostCheck::Skipped,
        },
    }
}

/// Adds the key the user trusted to `known_hosts`, if the host still offers
/// it and nothing is known of the host yet.
pub fn trust(host: &Host, key_type: &str, key: &str) -> AppResult<()> {
    if !plausible_key(key_type, key) {
        return Err(AppError::invalid("Not a host key."));
    }
    let offered = scan(host).unwrap_or_default();
    let wanted = (key_type.to_owned(), key.to_owned());
    if !offered.contains(&wanted) {
        return Err(AppError::invalid(
            "The host doesn't offer that key now. Check the host again.",
        ));
    }
    let spec = host_spec(&host.host, host.port);
    match known_keys(&spec) {
        Some(known) if known.is_empty() => {}
        Some(_) => return Err(AppError::invalid(
            "known_hosts already has keys for this host; a changed key is not replaced from here.",
        )),
        None => return Err(AppError::io("known_hosts could not be read.")),
    }
    let file = known_hosts()?;
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder).map_err(|e| AppError::io(e.to_string()))?;
    }
    let mut out = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&file)
        .map_err(|e| AppError::io(e.to_string()))?;
    // A file that doesn't end in a line break would join the lines.
    let ends_cleanly = fs::read(&file)
        .map(|bytes| bytes.last().is_none_or(|b| *b == b'\n'))
        .unwrap_or(true);
    let line = format!(
        "{}{spec} {key_type} {key}\n",
        if ends_cleanly { "" } else { "\n" }
    );
    out.write_all(line.as_bytes())
        .map_err(|e| AppError::io(e.to_string()))
}

/// A file name part made of `name`'s letters and digits.
pub fn key_file_name(name: &str) -> String {
    let part: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let part = part.trim_matches('-');
    let part: String = part.chars().take(40).collect();
    if part.is_empty() {
        "oluza_ed25519".into()
    } else {
        format!("oluza_{part}_ed25519")
    }
}

/// Makes a new ed25519 key pair for `host` in `~/.ssh`, never over an
/// existing file. Returns the private key's path.
pub fn generate(host: &Host) -> AppResult<String> {
    let keygen = tool("ssh-keygen")?;
    let folder = known_hosts()?
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| AppError::io("The .ssh folder could not be found."))?;
    fs::create_dir_all(&folder).map_err(|e| AppError::io(e.to_string()))?;
    let base = key_file_name(&host.name);
    let path = (0..100)
        .map(|n| {
            if n == 0 {
                folder.join(&base)
            } else {
                folder.join(format!("{base}_{n}"))
            }
        })
        .find(|p| !p.exists() && !p.with_extension("pub").exists())
        .ok_or_else(|| AppError::invalid("Too many OLUZA keys for this host already."))?;
    let name = path.to_string_lossy().into_owned();
    let comment = format!("oluza-shell {}", key_file_name(&host.name));
    match run(
        &keygen,
        &["-q", "-t", "ed25519", "-N", "", "-C", &comment, "-f", &name],
    ) {
        Some((_, 0)) if path.is_file() => Ok(name),
        _ => Err(AppError::io("ssh-keygen could not make the key.")),
    }
}

/// The PowerShell line that appends a public key to the host's
/// `authorized_keys`; `ssh` asks for the password in the terminal.
pub fn install_command(host: &Host, public_key_file: &str) -> AppResult<String> {
    crate::ssh::arguments(host)?;
    let quoted = public_key_file.replace('\'', "''");
    let bare = host.host.trim_start_matches('[').trim_end_matches(']');
    let jump = host
        .jump_host
        .as_ref()
        .map(|j| format!(" -J '{}'", j.replace('\'', "''")))
        .unwrap_or_default();
    Ok(format!(
        "Get-Content -Raw -LiteralPath '{quoted}' | ssh -p {}{jump} -- '{}@{bare}' 'umask 077; mkdir -p ~/.ssh && cat >> ~/.ssh/authorized_keys'",
        host.port, host.user
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ED: &str = "AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";

    #[test]
    fn known_hosts_names_hosts_off_port_22_with_brackets() {
        assert_eq!(host_spec("example.com", 22), "example.com");
        assert_eq!(host_spec("example.com", 2222), "[example.com]:2222");
        assert_eq!(host_spec("[::1]", 22), "::1");
        assert_eq!(host_spec("[::1]", 2200), "[::1]:2200");
    }

    #[test]
    fn keys_are_read_from_keyscan_and_known_hosts_lines() {
        let text = format!(
            "# example.com:22 SSH-2.0-OpenSSH_9.6\nexample.com ssh-ed25519 {ED}\n@revoked example.com ssh-rsa AAAAB3Nza\n|1|abc=|def= ssh-ed25519 {ED} comment\nbad line\nexample.com ssh-dss AAAAB3NzaC1kc3MAAACBAL\nexample.com ssh-ed25519 has$bad*chars\n"
        );
        let keys = parse_keys(&text);
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0], ("ssh-ed25519".into(), ED.into()));
    }

    #[test]
    fn fingerprints_come_from_keygen_lines() {
        let out = "256 SHA256:Bc1eb0g/Fb6Y5oJwRo1hT3OXv/9t8Xb4n6VJXKGAoIw no comment (ED25519)\n3072 SHA256:x/y+z= no comment (RSA)\n";
        assert_eq!(
            parse_fingerprints(out),
            [
                "SHA256:Bc1eb0g/Fb6Y5oJwRo1hT3OXv/9t8Xb4n6VJXKGAoIw",
                "SHA256:x/y+z="
            ]
        );
    }

    #[test]
    fn a_host_is_known_unknown_or_changed() {
        let a = ("ssh-ed25519".to_string(), ED.to_string());
        let b = (
            "ssh-rsa".to_string(),
            "AAAAB3NzaC1yc2EAAAADAQABAAAB".to_string(),
        );
        assert_eq!(compare(&[], std::slice::from_ref(&a)), Verdict::Unknown);
        assert_eq!(
            compare(std::slice::from_ref(&a), &[b.clone(), a.clone()]),
            Verdict::Known
        );
        assert_eq!(compare(&[a], &[b]), Verdict::Changed);
    }

    #[test]
    fn key_file_names_are_plain() {
        assert_eq!(key_file_name("Prod DB #1"), "oluza_prod-db--1_ed25519");
        assert_eq!(key_file_name("سيرفر"), "oluza_ed25519");
        assert_eq!(key_file_name("../x"), "oluza_x_ed25519");
    }

    fn host(jump: Option<&str>) -> Host {
        Host {
            id: "h".into(),
            name: "Prod".into(),
            host: "example.com".into(),
            port: 2222,
            user: "deploy".into(),
            identity_file: None,
            jump_host: jump.map(str::to_owned),
            group_color: None,
            tmux: None,
            forwards: Vec::new(),
            control: false,
        }
    }

    #[test]
    fn the_install_line_quotes_the_key_path_for_powershell() {
        let line = install_command(&host(None), r"C:\Users\O'Neil\.ssh\k.pub").unwrap();
        assert_eq!(
            line,
            r"Get-Content -Raw -LiteralPath 'C:\Users\O''Neil\.ssh\k.pub' | ssh -p 2222 -- 'deploy@example.com' 'umask 077; mkdir -p ~/.ssh && cat >> ~/.ssh/authorized_keys'"
        );
        let jumped = install_command(&host(Some("bastion")), r"C:\k.pub").unwrap();
        assert!(jumped.contains(" -J 'bastion' -- "), "{jumped}");
    }

    #[test]
    fn hosts_behind_a_jump_host_are_left_to_ssh() {
        assert_eq!(check(&host(Some("bastion"))), HostCheck::Skipped);
    }

    #[test]
    fn a_malformed_key_is_never_trusted() {
        assert!(trust(&host(None), "ssh-ed25519", "not a key!").is_err());
        assert!(trust(&host(None), "ssh-dss", ED).is_err());
    }
}
