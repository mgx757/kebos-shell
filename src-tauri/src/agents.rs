//! Setting up Claude Code and Codex to send the notifications a tab turns into
//! attention requests (see `engine::attention`). Nothing changes until the user
//! confirms in Settings. Claude Code's `settings.json` and Codex's `config.toml`
//! are edited so that every other line stays as it was, after a `.bak` copy. A
//! file that doesn't parse is left alone.
use crate::{
    error::{AppError, AppResult},
    storage::write_atomic,
};
use serde::Serialize;
use serde_json::value::RawValue;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use toml_edit::{value, DocumentMut, Item, Table};

const CLAUDE_KEY: &str = "preferredNotifChannel";
const CLAUDE_VALUE: &str = "iterm2_with_bell";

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

/// `~/.claude/settings.json`, or the one in `CLAUDE_CONFIG_DIR` when that is set.
fn claude_file() -> Option<PathBuf> {
    match std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()) {
        Some(dir) => Some(PathBuf::from(dir).join("settings.json")),
        None => home().map(|h| h.join(".claude").join("settings.json")),
    }
}

fn codex_file() -> Option<PathBuf> {
    match std::env::var_os("CODEX_HOME").filter(|d| !d.is_empty()) {
        Some(dir) => Some(PathBuf::from(dir).join("config.toml")),
        None => home().map(|h| h.join(".codex").join("config.toml")),
    }
}

/// Claude's setting, read from its settings file.
fn claude_configured(text: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(text)
        .is_ok_and(|v| v.get(CLAUDE_KEY).and_then(serde_json::Value::as_str) == Some(CLAUDE_VALUE))
}

/// `text` with the notification channel set at its top level; every other
/// character is kept as it was.
pub fn enable_claude_notifications(text: &str) -> AppResult<String> {
    let entry = format!("\"{CLAUDE_KEY}\": \"{CLAUDE_VALUE}\"");
    if text.trim().is_empty() {
        return Ok(format!("{{\n  {entry}\n}}\n"));
    }
    let broken = || {
        AppError::invalid(
            "Claude Code's settings.json isn't a valid JSON object, so it was left unchanged.",
        )
    };
    let fields: BTreeMap<String, &RawValue> = serde_json::from_str(text).map_err(|_| broken())?;
    let new = if let Some(old) = fields.get(CLAUDE_KEY) {
        // The value is a slice of `text`, so its place is known exactly.
        let start = (old.get().as_ptr() as usize)
            .checked_sub(text.as_ptr() as usize)
            .ok_or_else(broken)?;
        let before = text.get(..start).ok_or_else(broken)?;
        let after = text.get(start + old.get().len()..).ok_or_else(broken)?;
        format!("{before}\"{CLAUDE_VALUE}\"{after}")
    } else {
        let (before, after) = text.split_once('{').ok_or_else(broken)?;
        let line = if text.contains("\r\n") { "\r\n" } else { "\n" };
        if fields.is_empty() {
            format!("{before}{{{line}  {entry}{line}{}", after.trim_start())
        } else {
            format!("{before}{{{line}  {entry},{after}")
        }
    };
    // Never save something Claude Code could not read.
    if claude_configured(&new) {
        Ok(new)
    } else {
        Err(broken())
    }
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

/// Reads a settings file; `None` when there is none yet.
fn read_settings(path: &Path, name: &str) -> AppResult<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(AppError::io(format!("Cannot read {name}: {e}"))),
    }
}

/// Saves a changed settings file, after copying the old one beside it as `.bak`.
fn save_settings(path: &Path, name: &str, old: Option<&str>, new: &str) -> AppResult<()> {
    if old == Some(new) {
        return Ok(());
    }
    if old.is_some() {
        let mut backup = path.as_os_str().to_owned();
        backup.push(".bak");
        fs::copy(path, PathBuf::from(backup))
            .map_err(|e| AppError::io(format!("Cannot back up {name}: {e}")))?;
    }
    write_atomic(path, new.as_bytes()).map_err(|e| AppError::io(format!("Cannot save {name}: {e}")))
}

/// Sets the notification channel in the settings file at `path`.
fn configure_claude_file(path: &Path) -> AppResult<()> {
    const NAME: &str = "Claude Code's settings.json";
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)
            .map_err(|e| AppError::io(format!("Cannot create Claude Code's folder: {e}")))?;
    }
    let old = read_settings(path, NAME)?;
    let new = enable_claude_notifications(old.as_deref().unwrap_or_default())?;
    save_settings(path, NAME, old.as_deref(), &new)
}

/// Sets Claude Code's notification channel in its own settings file, after
/// copying the file to `settings.json.bak`.
pub fn configure_claude() -> AppResult<AgentStatus> {
    let path = claude_file().ok_or_else(|| AppError::not_found("No user folder was found."))?;
    configure_claude_file(&path)?;
    Ok(status())
}

/// Turns Codex notifications on, after copying the file to `config.toml.bak`.
pub fn configure_codex() -> AppResult<AgentStatus> {
    let path = codex_file().ok_or_else(|| AppError::not_found("No user folder was found."))?;
    if !path.parent().is_some_and(Path::is_dir) {
        return Err(AppError::not_found(
            "Codex's folder (.codex) was not found.",
        ));
    }
    const NAME: &str = "Codex's config.toml";
    let old = read_settings(&path, NAME)?;
    let new = enable_codex_notifications(old.as_deref().unwrap_or_default())?;
    save_settings(&path, NAME, old.as_deref(), &new)?;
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

    #[test]
    fn the_claude_edit_keeps_everything_else_as_it_was() {
        assert_eq!(
            enable_claude_notifications("").unwrap(),
            "{\n  \"preferredNotifChannel\": \"iterm2_with_bell\"\n}\n"
        );
        let settings = "{\n    \"model\": \"opus\",\n    \"a\": 1.50\n}\n";
        let edited = enable_claude_notifications(settings).unwrap();
        assert_eq!(
            edited,
            "{\n  \"preferredNotifChannel\": \"iterm2_with_bell\",\n    \"model\": \"opus\",\n    \"a\": 1.50\n}\n"
        );
        // Running it again changes nothing.
        assert_eq!(enable_claude_notifications(&edited).unwrap(), edited);
        // Another value is replaced where it stands, not one nested deeper.
        let other =
            r#"{"env":{"preferredNotifChannel":"x"},"preferredNotifChannel": "auto" ,"b":2}"#;
        assert_eq!(
            enable_claude_notifications(other).unwrap(),
            r#"{"env":{"preferredNotifChannel":"x"},"preferredNotifChannel": "iterm2_with_bell" ,"b":2}"#
        );
        assert!(claude_configured(
            &enable_claude_notifications("{ }").unwrap()
        ));
    }

    #[test]
    fn a_broken_claude_file_is_left_alone() {
        for text in ["{", "[]", "3", "{\"a\":1,}", "// note\n{}"] {
            assert!(enable_claude_notifications(text).is_err(), "{text}");
        }
    }

    #[test]
    fn the_claude_file_is_saved_with_a_copy_of_the_old_one() {
        let home = std::env::temp_dir().join(format!("oluza-claude-{}", uuid::Uuid::new_v4()));
        let path = home.join(".claude").join("settings.json");
        configure_claude_file(&path).unwrap();
        assert!(claude_configured(&fs::read_to_string(&path).unwrap()));
        let backup = home.join(".claude").join("settings.json.bak");
        assert!(!backup.exists());
        fs::write(&path, "{\"model\":\"opus\"}").unwrap();
        configure_claude_file(&path).unwrap();
        assert!(fs::read_to_string(&path).unwrap().contains("opus"));
        assert_eq!(fs::read_to_string(&backup).unwrap(), "{\"model\":\"opus\"}");
        fs::write(&path, "{ broken").unwrap();
        assert!(configure_claude_file(&path).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{ broken");
        fs::remove_dir_all(home).unwrap();
    }
}
