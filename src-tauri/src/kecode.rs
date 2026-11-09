//! kecode, the local coding-agent web UI, run by OLUZA Shell as a background
//! service. This file holds what doesn't need the app: which folder is a kecode
//! checkout, which address may be framed, and how a status is read. The service
//! itself is in `app/kecode.rs`.
//!
//! Security: the kecode page is framed from its own origin, which gets no Tauri
//! IPC (Tauri refuses app commands from a remote origin unless a capability
//! names it, and none does; see the test below). kecode's connection token never
//! passes through OLUZA Shell: the page reads it from kecode's own server.
use crate::{
    error::{AppError, AppResult},
    models::{RestartState, SessionInfo, SessionStatus},
    security,
};
use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

/// The id kecode's runs are kept under, in the engine and the log store. It is
/// a fixed UUID so the log store accepts it; projects can't take it.
pub const SERVICE_ID: &str = "6b65636f-6465-4000-8000-000000000001";
pub const SERVICE_NAME: &str = "kecode";
pub const DEFAULT_URL: &str = "http://127.0.0.1:5317";
/// kecode's API server. The web UI's port comes from the URL setting.
pub const SERVER_PORT: u16 = 4317;
/// `node` itself, not `pnpm`: under pnpm the server hangs on its first read
/// of stdin (kecode's `scripts/dev.mjs` explains it).
pub const COMMAND: &str = "node scripts/dev.mjs";
/// The app's own dev origin (`devUrl` in tauri.conf.json), which a debug build
/// lets kecode frame and message.
pub const DEV_PARENT_ORIGIN: &str = "http://127.0.0.1:1420";

/// What kecode gets added to its environment: in a debug build only, the dev
/// origin as `KECODE_EXTRA_PARENT_ORIGIN`.
pub fn launch_env(debug: bool) -> Vec<(String, String)> {
    if debug {
        vec![(
            "KECODE_EXTRA_PARENT_ORIGIN".into(),
            DEV_PARENT_ORIGIN.into(),
        )]
    } else {
        Vec::new()
    }
}

/// How long Open in kecode waits for a service it started.
pub const READY_TIMEOUT: Duration = Duration::from_secs(60);
/// The folder kecode is developed in, looked at first.
const KNOWN_FOLDER: &str = r"D:\myprojects2\oluza-kecode";
/// `package.json` is read only up to this size.
const PACKAGE_LIMIT: u64 = 1024 * 1024;

/// Whether `path` is a kecode checkout: an absolute folder on a drive whose
/// `package.json` is named `kecode` and which has `scripts/dev.mjs`.
pub fn check_folder(path: &str) -> AppResult<PathBuf> {
    let not_kecode = || {
        AppError::invalid(
            "This folder is not kecode: its package.json must be named \"kecode\" and it must have scripts/dev.mjs.",
        )
    };
    let folder = Path::new(path);
    if !folder.is_absolute() || security::check_reported_folder(path).is_err() {
        return Err(AppError::invalid(
            "The kecode folder must be an absolute path on a drive.",
        ));
    }
    if !folder.is_dir() {
        return Err(AppError::not_found("The kecode folder does not exist."));
    }
    let package = folder.join("package.json");
    let small = fs::metadata(&package).is_ok_and(|m| m.is_file() && m.len() <= PACKAGE_LIMIT);
    if !small {
        return Err(not_kecode());
    }
    let named = fs::read(&package)
        .ok()
        .and_then(|data| serde_json::from_slice::<serde_json::Value>(&data).ok())
        .is_some_and(|value| value.get("name").and_then(|n| n.as_str()) == Some("kecode"));
    if !named || !folder.join("scripts").join("dev.mjs").is_file() {
        return Err(not_kecode());
    }
    Ok(folder.to_path_buf())
}

/// Folders that may hold kecode: the known one, then every folder whose name
/// has `kecode` in it inside a `myprojects…` folder at the top of `roots`.
fn candidates(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = vec![PathBuf::from(KNOWN_FOLDER)];
    for root in roots {
        let Ok(entries) = fs::read_dir(root) else {
            continue;
        };
        let mut projects: Vec<PathBuf> = entries
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .to_lowercase()
                    .starts_with("myprojects")
            })
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        projects.sort();
        for folder in projects {
            let Ok(entries) = fs::read_dir(&folder) else {
                continue;
            };
            let mut inside: Vec<PathBuf> = entries
                .flatten()
                .filter(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .to_lowercase()
                        .contains("kecode")
                })
                .map(|e| e.path())
                .collect();
            inside.sort();
            found.extend(inside);
        }
    }
    found
}

/// The first kecode checkout in the candidate folders under `roots`.
pub fn detect_in(roots: &[PathBuf]) -> Option<PathBuf> {
    candidates(roots)
        .into_iter()
        .find(|folder| check_folder(&folder.to_string_lossy()).is_ok())
}

/// Looks in the user's home and at the top of every drive.
pub fn detect(home: &Path) -> Option<PathBuf> {
    let mut roots = vec![home.to_path_buf()];
    roots.extend(
        (b'C'..=b'Z')
            .map(|letter| PathBuf::from(format!("{}:\\", letter as char)))
            .filter(|root| root.is_dir()),
    );
    detect_in(&roots)
}

/// The address of kecode's web UI: `http://127.0.0.1:<port>` or
/// `http://localhost:<port>`, nothing more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KecodeUrl {
    pub host: String,
    pub port: u16,
}

impl KecodeUrl {
    pub fn parse(url: &str) -> AppResult<Self> {
        let refused = || {
            AppError::invalid(
                "The kecode URL must be http://127.0.0.1:<port> or http://localhost:<port>.",
            )
        };
        let rest = url.strip_prefix("http://").ok_or_else(refused)?;
        let rest = rest.strip_suffix('/').unwrap_or(rest);
        let (host, port) = rest.split_once(':').ok_or_else(refused)?;
        if !matches!(host, "127.0.0.1" | "localhost")
            || port.is_empty()
            || port.len() > 5
            || !port.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(refused());
        }
        let port: u16 = port.parse().map_err(|_| refused())?;
        if port == 0 {
            return Err(refused());
        }
        Ok(Self {
            host: host.into(),
            port,
        })
    }

    /// `http://host:port`, as a browser writes the origin.
    pub fn origin(&self) -> String {
        format!("http://{}:{}", self.host, self.port)
    }

    /// The page that opens `folder` in kecode's session form.
    pub fn with_cwd(&self, folder: &str) -> String {
        format!("{}/?cwd={}", self.origin(), encode_component(folder))
    }
}

/// Percent-encodes everything but the unreserved characters, as
/// `encodeURIComponent` does.
pub fn encode_component(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The CSP with its `frame-src` set to kecode's origin alone. Other directives
/// are kept as they are.
pub fn with_frame_src(csp: &str, origin: &str) -> String {
    let mut directives: Vec<String> = csp
        .split(';')
        .map(str::trim)
        .filter(|d| !d.is_empty() && d.split_whitespace().next() != Some("frame-src"))
        .map(String::from)
        .collect();
    directives.push(format!("frame-src {origin}"));
    directives.join("; ")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum KecodeState {
    Stopped,
    Starting,
    Ready,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KecodeStatus {
    pub state: KecodeState,
    /// A kecode folder is set or was found.
    pub configured: bool,
    /// The folder in use, if any.
    pub folder: Option<String>,
    /// The web UI's origin.
    pub url: String,
    /// The last line kecode wrote before it failed, or why it couldn't start.
    pub last_error: Option<String>,
    /// The current run, for its logs.
    pub session_id: Option<String>,
}

/// The state of kecode's latest run. `ready` is whether both ports are open;
/// `stopped` whether the user stopped it.
pub fn state_of(session: Option<&SessionInfo>, ready: bool, stopped: bool) -> KecodeState {
    let Some(session) = session else {
        return KecodeState::Stopped;
    };
    match session.status {
        SessionStatus::Starting => KecodeState::Starting,
        SessionStatus::Running if ready => KecodeState::Ready,
        SessionStatus::Running => KecodeState::Starting,
        SessionStatus::Exited if session.restart_state == RestartState::Waiting => {
            KecodeState::Starting
        }
        SessionStatus::Exited if stopped || session.exit_code == Some(0) => KecodeState::Stopped,
        SessionStatus::Exited => KecodeState::Failed,
    }
}

/// Removes terminal escape sequences.
fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            if !c.is_control() || c == '\n' {
                out.push(c);
            } else if c == '\r' {
                out.push('\n');
            }
            continue;
        }
        match chars.next() {
            // CSI: parameters, then one final byte.
            Some('[') => {
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
            // OSC: up to BEL or ST.
            Some(']') => {
                while let Some(c) = chars.next() {
                    if c == '\u{7}' {
                        break;
                    }
                    if c == '\u{1b}' {
                        chars.next();
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Hides what follows a word ending in `token`, `secret` or `password`.
fn redact(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    for key in ["token", "secret", "password"] {
        if let Some(at) = lower.find(key) {
            let mut end = at + key.len();
            let rest = &lower[end..];
            let skip = rest.len() - rest.trim_start_matches([' ', '=', ':', '"', '\'']).len();
            if skip > 0 {
                end += skip;
                return format!("{}…", &line[..end]);
            }
        }
    }
    line.to_string()
}

/// The last non-empty line of a run's output, cleaned of escapes and secrets,
/// at most 240 characters.
pub fn last_line(output: &[u8]) -> Option<String> {
    let tail = &output[output.len().saturating_sub(16 * 1024)..];
    let text = strip_ansi(&String::from_utf8_lossy(tail));
    let line = text
        .lines()
        .map(str::trim)
        .rev()
        .find(|line| !line.is_empty())?;
    let line = redact(line);
    Some(if line.chars().count() > 240 {
        line.chars().take(239).chain(['…']).collect()
    } else {
        line
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::models::{Containment, Permission, Shell};

    #[test]
    fn only_a_debug_build_adds_the_dev_origin() {
        assert!(launch_env(false).is_empty());
        assert_eq!(
            launch_env(true),
            vec![(
                "KECODE_EXTRA_PARENT_ORIGIN".to_string(),
                "http://127.0.0.1:1420".to_string()
            )]
        );
    }

    fn folder() -> PathBuf {
        let root = std::env::temp_dir().join(format!("oluza-kecode-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        root
    }

    /// A folder that passes `check_folder`.
    pub(crate) fn fake_kecode(at: &Path, dev: &str) {
        fs::create_dir_all(at.join("scripts")).unwrap();
        fs::write(
            at.join("package.json"),
            r#"{"name":"kecode","private":true}"#,
        )
        .unwrap();
        fs::write(at.join("scripts").join("dev.mjs"), dev).unwrap();
    }

    #[test]
    fn a_kecode_folder_needs_the_name_and_the_dev_script() {
        let root = folder();
        let good = root.join("oluza-kecode");
        fake_kecode(&good, "");
        assert_eq!(check_folder(&good.to_string_lossy()).unwrap(), good);

        let renamed = root.join("other");
        fake_kecode(&renamed, "");
        fs::write(renamed.join("package.json"), r#"{"name":"not-kecode"}"#).unwrap();
        assert!(check_folder(&renamed.to_string_lossy()).is_err());

        let no_script = root.join("no-script");
        fake_kecode(&no_script, "");
        fs::remove_file(no_script.join("scripts").join("dev.mjs")).unwrap();
        assert!(check_folder(&no_script.to_string_lossy()).is_err());

        let broken = root.join("broken");
        fake_kecode(&broken, "");
        fs::write(broken.join("package.json"), "{ not json").unwrap();
        assert!(check_folder(&broken.to_string_lossy()).is_err());

        for refused in [
            "relative\\kecode".to_string(),
            r"\\server\share\kecode".into(),
            format!("{}\\..\\oluza-kecode", good.display()),
            root.join("missing").to_string_lossy().into(),
        ] {
            assert!(check_folder(&refused).is_err(), "{refused}");
        }
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn detection_finds_kecode_in_a_myprojects_folder_only() {
        let root = folder();
        fake_kecode(&root.join("elsewhere").join("kecode"), "");
        assert!(candidates(std::slice::from_ref(&root))
            .iter()
            .all(|c| !c.starts_with(&root)));

        let inside = root.join("MyProjects3").join("oluza-kecode");
        fake_kecode(&inside, "");
        fake_kecode(&root.join("myprojects").join("unrelated"), "");
        let found = candidates(std::slice::from_ref(&root));
        assert!(found.contains(&inside));
        assert!(!found.contains(&root.join("myprojects").join("unrelated")));
        // The known folder comes first; past it, the one under the root.
        let detected = detect_in(std::slice::from_ref(&root)).unwrap();
        assert!(detected == inside || detected == Path::new(KNOWN_FOLDER));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn only_a_loopback_url_with_a_port_is_accepted() {
        for (url, host, port) in [
            ("http://127.0.0.1:5317", "127.0.0.1", 5317),
            ("http://localhost:8080/", "localhost", 8080),
            ("http://127.0.0.1:1", "127.0.0.1", 1),
            ("http://localhost:65535", "localhost", 65535),
        ] {
            let parsed = KecodeUrl::parse(url).unwrap();
            assert_eq!((parsed.host.as_str(), parsed.port), (host, port), "{url}");
        }
        for refused in [
            "",
            "http://127.0.0.1",
            "http://127.0.0.1:",
            "http://127.0.0.1:0",
            "http://127.0.0.1:65536",
            "http://127.0.0.1:+80",
            "http://127.0.0.1:5317/path",
            "http://127.0.0.1:5317?x=1",
            "https://127.0.0.1:5317",
            "http://example.com:5317",
            "http://127.0.0.2:5317",
            "http://localhost.evil.com:5317",
            "http://user@127.0.0.1:5317",
            "http://[::1]:5317",
            "javascript:alert(1)",
            "HTTP://127.0.0.1:5317",
        ] {
            assert!(KecodeUrl::parse(refused).is_err(), "{refused}");
        }
        assert_eq!(
            KecodeUrl::parse(DEFAULT_URL).unwrap().origin(),
            "http://127.0.0.1:5317"
        );
    }

    #[test]
    fn the_cwd_is_url_encoded() {
        let url = KecodeUrl::parse(DEFAULT_URL).unwrap();
        assert_eq!(
            url.with_cwd(r"D:\my projects\a&b=c#d"),
            "http://127.0.0.1:5317/?cwd=D%3A%5Cmy%20projects%5Ca%26b%3Dc%23d"
        );
        assert_eq!(encode_component("مشروع"), "%D9%85%D8%B4%D8%B1%D9%88%D8%B9");
    }

    fn session(status: SessionStatus, code: Option<u32>, restart: RestartState) -> SessionInfo {
        SessionInfo {
            id: "s".into(),
            name: SERVICE_NAME.into(),
            shell: Shell::Cmd,
            directory: "C:\\".into(),
            permission: Permission::User,
            status,
            pid: None,
            project_id: Some(SERVICE_ID.into()),
            started_at: 0,
            exit_code: code,
            containment: Containment::Job,
            restart_count: 0,
            restart_state: restart,
            restart_at: None,
            cwd: None,
            readiness: None,
        }
    }

    #[test]
    fn the_state_follows_the_run() {
        use KecodeState::*;
        use SessionStatus::{Exited, Running};
        let idle = RestartState::Idle;
        assert_eq!(state_of(None, false, false), Stopped);
        assert_eq!(
            state_of(Some(&session(Running, None, idle)), false, false),
            Starting
        );
        assert_eq!(
            state_of(Some(&session(Running, None, idle)), true, false),
            Ready
        );
        assert_eq!(
            state_of(Some(&session(Exited, Some(1), idle)), false, false),
            Failed
        );
        assert_eq!(
            state_of(Some(&session(Exited, Some(1), idle)), false, true),
            Stopped
        );
        assert_eq!(
            state_of(Some(&session(Exited, Some(0), idle)), false, false),
            Stopped
        );
        let waiting = session(Exited, Some(1), RestartState::Waiting);
        assert_eq!(state_of(Some(&waiting), false, false), Starting);
        let gave_up = session(Exited, Some(1), RestartState::GaveUp);
        assert_eq!(state_of(Some(&gave_up), false, false), Failed);
    }

    #[test]
    fn the_last_line_is_clean_and_has_no_secret() {
        let output = b"\x1b[32m[web]\x1b[0m ready\r\n\x1b]0;title\x07[server] Error: EADDRINUSE 4317\r\n\r\n";
        assert_eq!(
            last_line(output).unwrap(),
            "[server] Error: EADDRINUSE 4317"
        );
        assert_eq!(last_line(b"bad token=abc123def").unwrap(), "bad token=…");
        assert_eq!(last_line(b"\r\n  \r\n"), None);
        let long = "x".repeat(500);
        assert_eq!(last_line(long.as_bytes()).unwrap().chars().count(), 240);
    }

    #[test]
    fn frame_src_is_replaced_and_nothing_else_changes() {
        let csp = "default-src 'self'; connect-src ipc: http://ipc.localhost; frame-src 'none'";
        assert_eq!(
            with_frame_src(csp, "http://localhost:6000"),
            "default-src 'self'; connect-src ipc: http://ipc.localhost; frame-src http://localhost:6000"
        );
    }

    /// The frame's origin must never reach Tauri IPC. Tauri refuses app commands
    /// from a remote origin unless a capability lists it under `remote`, so: one
    /// capability, for the main window, with no `remote`; and the kecode origin
    /// is in `frame-src` and nowhere else in the CSP.
    #[test]
    fn only_the_app_itself_has_ipc_and_kecode_is_only_framed() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
        let files: Vec<PathBuf> = fs::read_dir(&folder)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .collect();
        assert_eq!(files.len(), 1, "{files:?}");
        let capability: serde_json::Value =
            serde_json::from_slice(&fs::read(&files[0]).unwrap()).unwrap();
        assert!(capability.get("remote").is_none());
        assert_eq!(capability["windows"], serde_json::json!(["main"]));
        assert!(capability.get("webviews").is_none());

        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let security = &config["app"]["security"];
        assert_eq!(
            security["capabilities"],
            serde_json::json!(["main-capability"])
        );
        assert!(security.get("dangerousRemoteDomainIpcAccess").is_none());
        let csp = security["csp"].as_str().unwrap();
        let origin = KecodeUrl::parse(DEFAULT_URL).unwrap().origin();
        for directive in csp.split(';').map(str::trim) {
            let name = directive.split_whitespace().next().unwrap_or_default();
            if name == "frame-src" {
                assert_eq!(directive, format!("frame-src {origin}"));
            } else {
                assert!(!directive.contains("5317"), "{directive}");
                assert!(!directive.contains("localhost:"), "{directive}");
            }
        }
        let release: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.release.conf.json")).unwrap();
        assert!(release.get("app").is_none());
    }
}
