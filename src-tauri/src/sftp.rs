//! Files on an SSH host: list a folder, download a file, upload one. Each call
//! runs Windows' own `sftp.exe` in batch mode (`-b -`, commands on standard
//! input) with `BatchMode=yes`, so it never waits for a password: it works
//! with a key (or ssh-agent) and says so otherwise. No SFTP is implemented
//! here, and no shell runs on either side.
//!
//! Paths go into the batch inside double quotes; a path holding a quote,
//! a control character or a line break is refused rather than escaped.
use crate::{
    error::{AppError, AppResult},
    ssh::Host,
};
use serde::Serialize;
use std::{
    collections::HashSet,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    time::Duration,
};

/// How long one transfer may take.
const WAIT: Duration = Duration::from_secs(600);
/// Entries listed at most.
pub const MAX_ENTRIES: usize = 2000;
const MAX_OUTPUT: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub name: String,
    pub folder: bool,
    pub link: bool,
    pub size: u64,
    /// As the server prints it: "Dec 15 10:00" or "Dec 15  2025".
    pub modified: String,
    pub permissions: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    /// The folder, as the server resolved it.
    pub path: String,
    pub entries: Vec<Entry>,
    /// Entries past [`MAX_ENTRIES`] that are not listed.
    pub more: usize,
}

/// A path that can go into the batch between double quotes.
pub fn quotable(path: &str) -> bool {
    !path.is_empty() && path.len() <= 4096 && !path.chars().any(|c| c == '"' || c.is_control())
}

fn quoted(path: &str) -> AppResult<String> {
    if quotable(path) {
        Ok(format!("\"{path}\""))
    } else {
        Err(AppError::invalid(
            "That path has quotes, line breaks or control characters, which this panel doesn't send.",
        ))
    }
}

/// Parses `ls -la` lines as `sftp` prints them; `.` and `..` are left out.
pub fn parse_listing(text: &str) -> Vec<Entry> {
    text.lines()
        .filter(|line| !line.starts_with("sftp>"))
        .filter_map(|line| {
            let mut rest = line;
            let mut fields = Vec::with_capacity(8);
            for _ in 0..8 {
                rest = rest.trim_start();
                let end = rest.find(char::is_whitespace)?;
                fields.push(&rest[..end]);
                rest = &rest[end..];
            }
            // One space after the time, then the name, which may have spaces.
            let name = rest.strip_prefix(' ').unwrap_or(rest);
            let permissions = fields[0];
            let kind = permissions.chars().next()?;
            if !matches!(kind, '-' | 'd' | 'l' | 'c' | 'b' | 'p' | 's') || permissions.len() < 10 {
                return None;
            }
            let size = fields[4].parse().ok()?;
            let link = kind == 'l';
            let name = if link {
                name.split(" -> ").next().unwrap_or(name)
            } else {
                name
            };
            if name.is_empty() || name == "." || name == ".." {
                return None;
            }
            Some(Entry {
                name: name.to_owned(),
                folder: kind == 'd',
                link,
                size,
                modified: format!("{} {} {}", fields[5], fields[6], fields[7]),
                permissions: permissions.to_owned(),
            })
        })
        .collect()
}

/// The folder `pwd` printed: `Remote working directory: /home/me`.
pub fn parse_pwd(text: &str) -> Option<String> {
    text.lines()
        .find_map(|l| l.strip_prefix("Remote working directory: "))
        .map(|p| p.trim_end().to_owned())
}

fn sftp() -> AppResult<PathBuf> {
    let ssh = crate::ssh::find_ssh()?;
    let name = if cfg!(windows) { "sftp.exe" } else { "sftp" };
    ssh.parent()
        .map(|dir| dir.join(name))
        .filter(|p| p.is_file())
        .ok_or_else(|| AppError::not_found("sftp was not found beside ssh."))
}

/// The arguments before the batch: the host's options, never a password
/// prompt, then the destination.
pub fn arguments(host: &Host) -> AppResult<Vec<String>> {
    crate::ssh::arguments(host)?;
    let mut args = vec![
        "-b".into(),
        "-".into(),
        "-o".into(),
        "BatchMode=yes".into(),
        "-o".into(),
        "ConnectTimeout=10".into(),
        "-P".into(),
        host.port.to_string(),
    ];
    if let Some(file) = &host.identity_file {
        args.extend(["-i".into(), file.clone()]);
    }
    if let Some(jump) = &host.jump_host {
        args.extend(["-J".into(), jump.clone()]);
    }
    let bare = host.host.trim_start_matches('[').trim_end_matches(']');
    let bare = if bare.contains(':') {
        format!("[{bare}]")
    } else {
        bare.to_owned()
    };
    args.extend(["--".into(), format!("{}@{bare}", host.user)]);
    Ok(args)
}

/// Runs a batch on the host; its output, or why it failed in a sentence.
fn run(host: &Host, batch: &str) -> AppResult<String> {
    let mut command = Command::new(sftp()?);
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
    let mut child = command
        .spawn()
        .map_err(|e| AppError::io(format!("sftp could not start: {e}")))?;
    if let Some(mut input) = child.stdin.take() {
        let _ = input.write_all(batch.as_bytes());
    }
    let (mut out, mut err) = (child.stdout.take(), child.stderr.take());
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(o) = out.as_mut() {
            let _ = o.take(MAX_OUTPUT).read_to_string(&mut text);
        }
        let mut problem = String::new();
        if let Some(e) = err.as_mut() {
            let _ = e.take(64 * 1024).read_to_string(&mut problem);
        }
        let _ = send.send((text, problem));
    });
    let Ok((text, problem)) = receive.recv_timeout(WAIT) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(AppError::io(
            "sftp took longer than 10 minutes and was stopped.",
        ));
    };
    let status = child.wait().map_err(|e| AppError::io(e.to_string()))?;
    if status.success() {
        return Ok(text);
    }
    let reason = problem
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .to_owned();
    if reason.contains("Permission denied") {
        return Err(AppError::invalid(
            "The server wants a password. Files need a key: set one up with this host's key button.",
        ));
    }
    Err(AppError::io(format!(
        "sftp failed: {}",
        reason.chars().take(300).collect::<String>()
    )))
}

/// What the host prints for `pwd` and `ls -la` in `path`.
fn read_folder(host: &Host, path: &str) -> AppResult<String> {
    let mut batch = String::new();
    if !path.is_empty() {
        batch.push_str(&format!("cd {}\n", quoted(path)?));
    }
    batch.push_str("pwd\nls -la\n");
    run(host, &batch)
}

/// Which of `names` the folder `path` already has. All of its entries count,
/// also those past [`MAX_ENTRIES`] that [`list`] leaves out.
pub fn existing(host: &Host, path: &str, names: &[String]) -> AppResult<Vec<String>> {
    Ok(taken(&read_folder(host, path)?, names))
}

/// Which of `names` an `ls -la` output has.
fn taken(text: &str, names: &[String]) -> Vec<String> {
    let there: HashSet<String> = parse_listing(text).into_iter().map(|e| e.name).collect();
    names
        .iter()
        .filter(|name| there.contains(*name))
        .cloned()
        .collect()
}

/// The folder `path` (the home folder when empty), folders first.
pub fn list(host: &Host, path: &str) -> AppResult<Listing> {
    let text = read_folder(host, path)?;
    let mut entries = parse_listing(&text);
    entries.sort_by(|a, b| b.folder.cmp(&a.folder).then_with(|| a.name.cmp(&b.name)));
    let more = entries.len().saturating_sub(MAX_ENTRIES);
    entries.truncate(MAX_ENTRIES);
    Ok(Listing {
        path: parse_pwd(&text).unwrap_or_else(|| path.to_owned()),
        entries,
        more,
    })
}

/// A local path the user chose: absolute, on a drive, its folder existing.
fn local_ok(local: &Path) -> AppResult<()> {
    let text = local.to_string_lossy();
    if !local.is_absolute() || !quotable(&text) || text.starts_with("\\\\") {
        return Err(AppError::invalid(
            "Choose a file on this computer's drives.",
        ));
    }
    Ok(())
}

/// Copies the host's `remote` file to `local`.
pub fn download(host: &Host, remote: &str, local: &Path) -> AppResult<()> {
    local_ok(local)?;
    if !local.parent().is_some_and(Path::is_dir) {
        return Err(AppError::invalid("The folder to save in doesn't exist."));
    }
    let batch = format!(
        "get {} {}\n",
        quoted(remote)?,
        quoted(&local.to_string_lossy())?
    );
    run(host, &batch).map(|_| ())
}

/// Copies the file `local` into the host's folder `remote_folder`.
pub fn upload(host: &Host, local: &Path, remote_folder: &str) -> AppResult<()> {
    local_ok(local)?;
    if !local.is_file() {
        return Err(AppError::invalid(
            "Only files can be uploaded, one at a time.",
        ));
    }
    let batch = format!(
        "cd {}\nput {}\n",
        quoted(remote_folder)?,
        quoted(&local.to_string_lossy())?
    );
    run(host, &batch).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listings_are_parsed_with_names_that_have_spaces() {
        let text = "sftp> pwd\nRemote working directory: /home/me\nsftp> ls -la\ndrwxr-xr-x    5 me       me           4096 Dec 15 10:00 .\ndrwxr-xr-x    3 root     root         4096 Nov  1  2025 ..\n-rw-r--r--    1 me       me            220 Dec 14 09:12 .bashrc\ndrwxr-xr-x    2 me       me           4096 Dec 15 10:00 my project\nlrwxrwxrwx    1 me       me             11 Dec 15 10:00 logs -> /var/log/app\n-rw-r--r--    1 me       me       10485760 Jan  2  2026 ملف كبير.zip\n";
        let entries = parse_listing(text);
        let names: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, [".bashrc", "my project", "logs", "ملف كبير.zip"]);
        assert!(entries[1].folder && !entries[1].link);
        assert!(entries[2].link);
        assert_eq!(entries[3].size, 10_485_760);
        assert_eq!(entries[3].modified, "Jan 2 2026");
        assert_eq!(parse_pwd(text).as_deref(), Some("/home/me"));
    }

    #[test]
    fn names_a_folder_already_has_are_found() {
        let text = "-rw-r--r--    1 me       me            220 Dec 14 09:12 a b.txt\ndrwxr-xr-x    2 me       me           4096 Dec 15 10:00 src\n";
        let names = ["a b.txt", "A b.txt", "new.txt", "src"].map(str::to_owned);
        assert_eq!(taken(text, &names), ["a b.txt", "src"]);
        assert!(taken("", &names).is_empty());
    }

    #[test]
    fn junk_lines_are_skipped() {
        assert!(parse_listing("Couldn't stat remote file\ntotal 12\n\n").is_empty());
    }

    #[test]
    fn paths_with_quotes_or_breaks_are_refused() {
        for good in [
            "/home/me",
            "my project",
            "/tmp/ملف.txt",
            "C:\\Users\\me\\a b.txt",
        ] {
            assert!(quotable(good), "{good}");
        }
        for bad in ["", "a\"b", "a\nrm -rf", "a\rb", "a\u{0}b"] {
            assert!(!quotable(bad), "{bad:?}");
        }
    }

    fn host() -> Host {
        Host {
            id: "h".into(),
            name: "web".into(),
            host: "[2001:db8::1]".into(),
            port: 2222,
            user: "deploy".into(),
            identity_file: None,
            jump_host: None,
            group_color: None,
            tmux: Some("work".into()),
            forwards: Vec::new(),
            control: false,
        }
    }

    #[test]
    fn sftp_never_asks_for_a_password_and_takes_the_host_last() {
        let args = arguments(&host()).unwrap();
        assert_eq!(&args[..4], ["-b", "-", "-o", "BatchMode=yes"]);
        assert!(args.windows(2).any(|w| w == ["-P", "2222"]));
        assert_eq!(&args[args.len() - 2..], ["--", "deploy@[2001:db8::1]"]);
        // No tmux, no forwards: those are for terminal tabs.
        assert!(!args.iter().any(|a| a == "-t" || a == "-L"));
    }

    #[test]
    fn local_paths_must_be_on_a_drive() {
        assert!(download(&host(), "/a", Path::new("relative.txt")).is_err());
        assert!(download(&host(), "/a", Path::new(r"\\server\share\x")).is_err());
        assert!(upload(&host(), Path::new("x\"y"), "/tmp").is_err());
    }
}
