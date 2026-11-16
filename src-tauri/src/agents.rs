//! Setting up Claude Code and Codex to send the notifications a tab turns into
//! attention requests (see `engine::attention`). Nothing changes until the user
//! confirms in Settings. Claude's own files are only read: the change goes
//! through its CLI. Codex's `config.toml` is edited with a TOML-aware parser that
//! keeps every other line and comment, after a `.bak` copy.
use crate::{
    error::{AppError, AppResult},
    storage::write_atomic,
};
use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use toml_edit::{value, DocumentMut, Item, Table};

/// The command the Claude Code button runs (and shows, when it can't).
pub const CLAUDE_COMMAND: &str =
    "claude config set --global preferredNotifChannel iterm2_with_bell";
const CLAUDE_KEY: &str = "preferredNotifChannel";
const CLAUDE_VALUE: &str = "iterm2_with_bell";
/// `claude config set` normally answers in a second or two.
const CLAUDE_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentStatus {
    pub claude: ToolStatus,
    pub codex: ToolStatus,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolStatus {
    /// Already set up to send notifications.
    pub configured: bool,
    /// The tool seems installed (Claude: its CLI on PATH; Codex: `~/.codex`).
    pub found: bool,
    /// The file the setting lives in.
    pub file: String,
}

fn home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
}

/// `~/.claude.json`, or the one in `CLAUDE_CONFIG_DIR` when that is set.
fn claude_file() -> Option<PathBuf> {
    match std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()) {
        Some(dir) => Some(PathBuf::from(dir).join(".claude.json")),
        None => home().map(|h| h.join(".claude.json")),
    }
}

fn codex_file() -> Option<PathBuf> {
    match std::env::var_os("CODEX_HOME").filter(|d| !d.is_empty()) {
        Some(dir) => Some(PathBuf::from(dir).join("config.toml")),
        None => home().map(|h| h.join(".codex").join("config.toml")),
    }
}

/// Claude's setting, read from its config file.
fn claude_configured(text: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(text)
        .is_ok_and(|v| v.get(CLAUDE_KEY).and_then(serde_json::Value::as_str) == Some(CLAUDE_VALUE))
}

fn claude_on_path() -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|dir| {
        ["claude.exe", "claude.cmd", "claude.bat"]
            .iter()
            .any(|name| dir.join(name).is_file())
    })
}

/// `[tui] notifications` is on: `true`, or a non-empty list of events.
fn codex_configured(text: &str) -> bool {
    let Ok(doc) = text.parse::<DocumentMut>() else {
        return false;
    };
    match doc.get("tui").and_then(|t| t.get("notifications")) {
        Some(item) => {
            item.as_bool() == Some(true) || item.as_array().is_some_and(|a| !a.is_empty())
        }
        None => false,
    }
}

/// `text` with `notifications = true` under `[tui]`; everything else is kept as
/// it was, comments and order included.
pub fn enable_codex_notifications(text: &str) -> AppResult<String> {
    let mut doc: DocumentMut = text.parse().map_err(|_| {
        AppError::invalid("Codex's config.toml isn't valid TOML, so it was left unchanged.")
    })?;
    let tui = doc.entry("tui").or_insert(Item::Table(Table::new()));
    let Some(tui) = tui.as_table_like_mut() else {
        return Err(AppError::invalid(
            "`tui` in Codex's config.toml isn't a table, so it was left unchanged.",
        ));
    };
    tui.insert("notifications", value(true));
    Ok(doc.to_string())
}

pub fn status() -> AgentStatus {
    let claude = claude_file();
    let codex = codex_file();
    let read = |path: &Option<PathBuf>| {
        path.as_ref()
            .and_then(|p| fs::read_to_string(p).ok())
            .unwrap_or_default()
    };
    let shown = |path: &Option<PathBuf>| {
        path.as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    AgentStatus {
        claude: ToolStatus {
            configured: claude_configured(&read(&claude)),
            found: claude_on_path(),
            file: shown(&claude),
        },
        codex: ToolStatus {
            configured: codex_configured(&read(&codex)),
            found: codex
                .as_ref()
                .and_then(|p| p.parent())
                .is_some_and(Path::is_dir),
            file: shown(&codex),
        },
    }
}

/// Runs [`CLAUDE_COMMAND`] without a window. The caller shows the command for
/// the user to run when this fails.
pub fn configure_claude() -> AppResult<AgentStatus> {
    let failed = || {
        AppError::io(format!(
            "Claude Code couldn't be set up. Run this yourself: {CLAUDE_COMMAND}"
        ))
    };
    // cmd by its full path, run from its own folder: a bare `cmd` is looked up
    // in the current folder before PATH.
    let cmd = crate::platform::system_program("cmd.exe");
    let mut command = crate::platform::background_command(&cmd);
    if let Some(folder) = cmd.parent() {
        command.current_dir(folder);
    }
    command.args(["/d", "/c"]).args(CLAUDE_COMMAND.split(' '));
    let mut child = command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|_| failed())?;
    let started = Instant::now();
    let exit = loop {
        match child.try_wait() {
            Ok(Some(exit)) => break exit,
            Ok(None) if started.elapsed() < CLAUDE_TIMEOUT => {
                std::thread::sleep(Duration::from_millis(100));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(failed());
            }
        }
    };
    let status = status();
    if !exit.success() || !status.claude.configured {
        tracing::warn!(code = exit.code(), "claude config set did not apply");
        return Err(failed());
    }
    Ok(status)
}

/// Turns Codex notifications on, after copying the file to `config.toml.bak`.
pub fn configure_codex() -> AppResult<AgentStatus> {
    let path = codex_file().ok_or_else(|| AppError::not_found("No user folder was found."))?;
    let folder = path
        .parent()
        .filter(|p| p.is_dir())
        .ok_or_else(|| AppError::not_found("Codex's folder (.codex) was not found."))?;
    let old = match fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            return Err(AppError::io(format!(
                "Cannot read Codex's config.toml: {e}"
            )))
        }
    };
    let new = enable_codex_notifications(old.as_deref().unwrap_or_default())?;
    if old.is_some() {
        fs::copy(&path, folder.join("config.toml.bak"))
            .map_err(|e| AppError::io(format!("Cannot back up Codex's config.toml: {e}")))?;
    }
    write_atomic(&path, new.as_bytes())
        .map_err(|e| AppError::io(format!("Cannot save Codex's config.toml: {e}")))?;
    Ok(status())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str = r#"# My Codex settings
model = "o4-mini"   # fast one

[tui]
# keep the theme
theme = "dark"

[profiles.work]
model = "o3"
"#;

    #[test]
    fn the_codex_edit_keeps_every_other_line_and_comment() {
        let edited = enable_codex_notifications(CONFIG).unwrap();
        assert_eq!(
            edited,
            r#"# My Codex settings
model = "o4-mini"   # fast one

[tui]
# keep the theme
theme = "dark"
notifications = true

[profiles.work]
model = "o3"
"#
        );
        assert!(codex_configured(&edited));
        assert!(!codex_configured(CONFIG));
        // Running it again changes nothing.
        assert_eq!(enable_codex_notifications(&edited).unwrap(), edited);
    }

    #[test]
    fn the_codex_edit_adds_a_table_or_replaces_an_off_value() {
        assert_eq!(
            enable_codex_notifications("").unwrap(),
            "[tui]\nnotifications = true\n"
        );
        let off = "a = 1\n\n[tui]\nnotifications = false # off for now\n";
        let edited = enable_codex_notifications(off).unwrap();
        assert!(edited.starts_with("a = 1\n\n[tui]\n"));
        assert!(codex_configured(&edited));
        let inline = enable_codex_notifications("tui = { theme = \"dark\" }\n").unwrap();
        assert!(inline.contains("theme = \"dark\""));
        assert!(codex_configured(&inline));
    }

    #[test]
    fn a_broken_codex_file_is_left_alone() {
        for text in ["[tui\nx = 1", "tui = 3\n"] {
            assert!(enable_codex_notifications(text).is_err(), "{text}");
        }
    }

    #[test]
    fn codex_lists_of_events_count_as_configured() {
        assert!(codex_configured(
            "[tui]\nnotifications = [\"approval-requested\"]\n"
        ));
        assert!(!codex_configured("[tui]\nnotifications = []\n"));
        assert!(!codex_configured("not toml ["));
    }

    #[test]
    fn claude_is_configured_only_with_the_bell_channel() {
        assert!(claude_configured(
            r#"{"numStartups":3,"preferredNotifChannel":"iterm2_with_bell"}"#
        ));
        for text in [r#"{"preferredNotifChannel":"auto"}"#, "{}", "not json", ""] {
            assert!(!claude_configured(text), "{text}");
        }
    }
}
