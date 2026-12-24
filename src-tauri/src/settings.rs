//! `settings.json`: the user's preferences. The file follows the same rules as
//! `projects.json`: it is versioned, a corrupt file or one from a newer app is
//! preserved and never written, and the defaults apply until it is repaired.
use crate::{
    error::{AppError, AppResult},
    i18n::Language,
    models::Shell,
    security::check_reported_folder,
    storage::{preserved, write_atomic},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

/// The `settings.json` schema this version reads and writes.
/// Version 2 added `showToolWslDistributions`; version 1 files load with it off.
/// Version 3 added `notifications`; older files load with it on.
/// Version 4 added `automaticUpdates`; older files load with it on.
/// Version 5 added `language`; older files load with `system`.
/// Version 6 added `theme`, `terminalScheme` and `customScheme`; older files load
/// with `system`, `ink` and no imported scheme.
/// Version 7 added `gpuRendering`, on by default.
/// Version 8 turned it off by default: with WebGL a session could stall for
/// seconds, or for good, during a 10-session flood. Older files load with it off.
/// Version 9 added `commandStatus`; older files load with it on.
/// Version 10 added `rail`.
/// Version 11 dropped `rail` (the side rail opens on hover) and added
/// `colouredPrompt`; older files load with it on, and their `rail` is ignored.
/// Version 12 made English the default language; a saved `system` becomes `en`.
/// Version 13 added `kecode`, which is gone again: files drop it on load.
/// Version 14 added `promptColour`, `ctrlCopyPaste`, `zoomKeys` and the two usage
/// switches; older files load with amber and everything on.
/// Version 15 added `pinnedNoticeDismissed`; older files load with it off, so
/// the notice about pinned sessions shows until dismissed.
/// Version 16 added `attentionSound` and `doneSound`; older files load with both on.
/// Version 17 added `keepOutput`; older files load with it on.
/// Version 18 added `keybindings`, only the shortcuts the user changed; older
/// files load with none, so every action keeps its default keys.
/// Version 19 added `reduceMemoryWhileMinimized`; older files load with it on.
/// Version 20 added `commandBlocks`; older files load with it on.
/// Version 21 added `openFilesWith`, `editorCommand` and `showGitBranch`; older
/// files load with VS Code, no command and the branch shown.
/// Version 22 added `mcpEnabled` and `mcpReadSsh`; older files load with AI
/// agents refused and SSH sessions hidden from them.
/// Version 23 added `mcpActions`; older files load with agents' actions off.
/// Version 24 turned `ctrlCopyPaste` off by default and for older files, so
/// Ctrl+C and Ctrl+V reach the shell; copy and paste are on the right-click
/// menu. It can still be turned on.
/// Version 25 added `mcpRules`: commands the user always allows an agent to
/// run in one folder. Older files load with none.
/// Version 26 added `phoneAccess` and `phonePort`: the phone listener, off by
/// default. Older files load with it off and the default port.
/// Version 27 added `maxAgents`: how many agents of the board run at once.
/// Older files load with 4.
/// Version 28 added `agentQuestions`; older files load with it off.
pub const SCHEMA_VERSION: u32 = 28;

/// Most changed shortcuts a file may hold, and the longest id or key text.
const MAX_KEYBINDINGS: usize = 64;
const MAX_KEYBINDING_TEXT: usize = 40;

const MAX_AGENTS: std::ops::RangeInclusive<u32> = 1..=8;
const FONT_SIZE: std::ops::RangeInclusive<u32> = 10..=24;
const SCROLLBACK: std::ops::RangeInclusive<u32> = 1_000..=100_000;

/// The app theme; `system` follows the Windows light or dark setting.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Dark,
    Light,
}

/// A terminal colour scheme imported from Windows Terminal. Every colour is
/// `#rrggbb`.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CustomScheme {
    pub name: String,
    pub background: String,
    pub foreground: String,
    pub cursor: String,
    pub selection: String,
    /// black, red, green, yellow, blue, purple, cyan, white, then the bright ones.
    pub ansi: Vec<String>,
}

const BUILT_IN_SCHEMES: [&str; 6] = [
    "ink",
    "paper",
    "one-dark",
    "solarized-dark",
    "solarized-light",
    "dracula",
];

fn is_hex_colour(text: &str) -> bool {
    text.len() == 7 && text.starts_with('#') && text[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

fn validate_scheme(scheme: &CustomScheme) -> AppResult<()> {
    let name = scheme.name.trim();
    let colours_ok = [
        &scheme.background,
        &scheme.foreground,
        &scheme.cursor,
        &scheme.selection,
    ]
    .into_iter()
    .chain(scheme.ansi.iter())
    .all(|c| is_hex_colour(c));
    if name.is_empty() || name.chars().count() > 60 || scheme.ansi.len() != 16 || !colours_ok {
        return Err(AppError::invalid(
            "A colour scheme needs a name, 16 colours, a background, a foreground, a cursor and a selection, all as #rrggbb.",
        ));
    }
    Ok(())
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Settings {
    pub font_size: u32,
    pub scrollback: u32,
    pub default_shell: Shell,
    /// An absolute folder, or empty for the user's home.
    pub default_directory: String,
    pub load_powershell_profile: bool,
    pub restore_sessions: bool,
    /// Show WSL distributions that belong to tools (podman, Docker, Rancher).
    #[serde(default)]
    pub show_tool_wsl_distributions: bool,
    /// Windows notifications for project alerts.
    #[serde(default = "turned_on")]
    pub notifications: bool,
    /// Look for an update at most once a day, at start-up.
    #[serde(default = "turned_on")]
    pub automatic_updates: bool,
    /// `system`, `en` or `ar`.
    #[serde(default = "english")]
    pub language: Language,
    /// `system`, `dark` or `light`.
    #[serde(default)]
    pub theme: Theme,
    /// A built-in scheme id, or `custom` for the imported one.
    #[serde(default = "default_scheme")]
    pub terminal_scheme: String,
    #[serde(default)]
    pub custom_scheme: Option<CustomScheme>,
    /// Draw visible terminals with WebGL.
    #[serde(default)]
    pub gpu_rendering: bool,
    /// Mark tabs with the status of their command, through shell integration.
    #[serde(default = "turned_on")]
    pub command_status: bool,
    /// Colour the default prompt of new PowerShell and cmd sessions.
    #[serde(default = "turned_on")]
    pub coloured_prompt: bool,
    /// The colour of that prompt, `#rrggbb`.
    #[serde(default = "amber")]
    pub prompt_colour: String,
    /// Ctrl+C copies a selection and Ctrl+V pastes. Off by default.
    #[serde(default)]
    pub ctrl_copy_paste: bool,
    /// Ctrl +, Ctrl − and Ctrl 0 (and Ctrl+wheel) zoom the terminal font.
    #[serde(default = "turned_on")]
    pub zoom_keys: bool,
    /// CPU, RAM and GPU in the Terminal page's status bar.
    #[serde(default = "turned_on")]
    pub show_terminal_usage: bool,
    /// Per-project figures and sparklines on the Projects page.
    #[serde(default = "turned_on")]
    pub show_projects_usage: bool,
    /// The notice that pinned sessions keep running was dismissed for good.
    #[serde(default)]
    pub pinned_notice_dismissed: bool,
    /// A chime when a program in a tab asks for approval.
    #[serde(default = "turned_on")]
    pub attention_sound: bool,
    /// A chime when a program in a tab says it finished.
    #[serde(default = "turned_on")]
    pub done_sound: bool,
    /// Ordinary tabs keep their recent output, encrypted, across a restart.
    #[serde(default = "turned_on")]
    pub keep_output: bool,
    /// Changed shortcuts only: action id → keys such as `Ctrl+Shift+K`.
    #[serde(default)]
    pub keybindings: BTreeMap<String, String>,
    /// WebView2 is asked to use less memory after two minutes minimized or hidden.
    #[serde(default = "turned_on")]
    pub reduce_memory_while_minimized: bool,
    /// Each command and its output form a block, with a gutter and a toolbar.
    #[serde(default = "turned_on")]
    pub command_blocks: bool,
    /// What a file link in terminal output opens: `vscode`, `custom` or `system`.
    #[serde(default = "vscode")]
    pub open_files_with: String,
    /// The editor program for `custom`; the file argument follows it.
    #[serde(default)]
    pub editor_command: String,
    /// Tabs show the Git branch of the session's folder.
    #[serde(default = "turned_on")]
    pub show_git_branch: bool,
    /// AI agents (Claude Code, Codex) may connect over the MCP pipe. Off by
    /// default; while off, the pipe does not exist.
    #[serde(default)]
    pub mcp_enabled: bool,
    /// Agents may list and read SSH sessions. Off by default: a remote
    /// machine's output is not handed to an agent unless the user says so.
    #[serde(default)]
    pub mcp_read_ssh: bool,
    /// Agents may ask to run a command, start or stop a project or free a
    /// port, each time with the user's approval. Off by default.
    #[serde(default)]
    pub mcp_actions: bool,
    /// Commands an agent may run in a folder without asking ("Always allow"
    /// in the approval dialog). Removed one by one in Settings.
    #[serde(default)]
    pub mcp_rules: Vec<crate::mcp::approval::Rule>,
    /// The phone (iShell) may connect over the network. Off by default; while
    /// off, nothing listens at all.
    #[serde(default)]
    pub phone_access: bool,
    /// The TCP port the phone listener uses.
    #[serde(default = "default_phone_port")]
    pub phone_port: u16,
    /// How many agents started from the agents board run at once.
    #[serde(default = "default_max_agents")]
    pub max_agents: u32,
    /// What Claude Code or Codex asks in a tab of the agents board is also
    /// shown in a dialog and on a phone that may answer agents. Off by default.
    #[serde(default)]
    pub agent_questions: bool,
}

fn default_max_agents() -> u32 {
    4
}

fn default_phone_port() -> u16 {
    crate::remote::phone::DEFAULT_PORT
}

fn vscode() -> String {
    "vscode".into()
}

fn amber() -> String {
    "#ffb000".into()
}

fn default_scheme() -> String {
    "ink".into()
}

fn turned_on() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            font_size: 13,
            scrollback: 5_000,
            default_shell: Shell::Powershell,
            default_directory: String::new(),
            load_powershell_profile: false,
            restore_sessions: true,
            show_tool_wsl_distributions: false,
            notifications: true,
            automatic_updates: true,
            language: Language::En,
            theme: Theme::System,
            terminal_scheme: default_scheme(),
            custom_scheme: None,
            gpu_rendering: false,
            command_status: true,
            coloured_prompt: true,
            prompt_colour: amber(),
            ctrl_copy_paste: false,
            zoom_keys: true,
            show_terminal_usage: true,
            show_projects_usage: true,
            pinned_notice_dismissed: false,
            attention_sound: true,
            done_sound: true,
            keep_output: true,
            keybindings: BTreeMap::new(),
            reduce_memory_while_minimized: true,
            command_blocks: true,
            open_files_with: vscode(),
            editor_command: String::new(),
            show_git_branch: true,
            mcp_enabled: false,
            mcp_read_ssh: false,
            mcp_actions: false,
            mcp_rules: Vec::new(),
            phone_access: false,
            phone_port: default_phone_port(),
            max_agents: default_max_agents(),
            agent_questions: false,
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SettingsFile {
    schema_version: u32,
    settings: Settings,
}

/// Everything but whether the default directory exists right now.
/// The most "Always allow" rules kept.
pub const MAX_MCP_RULES: usize = 50;

fn validate_values(settings: &Settings) -> AppResult<()> {
    if !MAX_AGENTS.contains(&settings.max_agents) {
        return Err(AppError::invalid(
            "The number of agents at once must be between 1 and 8.",
        ));
    }
    if !FONT_SIZE.contains(&settings.font_size) {
        return Err(AppError::invalid("Font size must be between 10 and 24."));
    }
    if !SCROLLBACK.contains(&settings.scrollback) {
        return Err(AppError::invalid(
            "Scrollback must be between 1,000 and 100,000 lines.",
        ));
    }
    if let Some(scheme) = &settings.custom_scheme {
        validate_scheme(scheme)?;
    }
    if settings.mcp_rules.len() > MAX_MCP_RULES {
        return Err(AppError::invalid(
            "At most 50 always-allowed agent commands.",
        ));
    }
    for rule in &settings.mcp_rules {
        let bad = |t: &str, max: usize| {
            t.trim().is_empty() || t.chars().count() > max || t.chars().any(char::is_control)
        };
        if bad(&rule.command, 2000) || bad(&rule.folder, 1024) {
            return Err(AppError::invalid(
                "An always-allowed agent command is not valid.",
            ));
        }
    }
    if !(1024..=65535).contains(&settings.phone_port) {
        return Err(AppError::invalid(
            "The phone port must be between 1024 and 65535.",
        ));
    }
    if !["vscode", "custom", "system"].contains(&settings.open_files_with.as_str()) {
        return Err(AppError::invalid("Unknown way to open files."));
    }
    let editor = settings.editor_command.as_str();
    if editor.len() > 260
        || editor
            .chars()
            .any(|c| c.is_control() || "\"<>|&^%".contains(c))
    {
        return Err(AppError::invalid("The editor command is not valid."));
    }
    if settings.open_files_with == "custom" && editor.trim().is_empty() {
        return Err(AppError::invalid("Enter the editor command."));
    }
    if !is_hex_colour(&settings.prompt_colour) {
        return Err(AppError::invalid("The prompt colour must be #rrggbb."));
    }
    let chosen = settings.terminal_scheme.as_str();
    if chosen == "custom" {
        if settings.custom_scheme.is_none() {
            return Err(AppError::invalid("No imported colour scheme is saved."));
        }
    } else if !BUILT_IN_SCHEMES.contains(&chosen) {
        return Err(AppError::invalid("Unknown terminal colour scheme."));
    }
    if settings.keybindings.len() > MAX_KEYBINDINGS {
        return Err(AppError::invalid("Too many changed shortcuts."));
    }
    for (action, keys) in &settings.keybindings {
        let plain = |text: &str| {
            !text.is_empty()
                && text.len() <= MAX_KEYBINDING_TEXT
                && text
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '-' | '_'))
        };
        if !plain(action) || !plain(keys) {
            return Err(AppError::invalid("A saved shortcut is not valid."));
        }
    }
    let directory = &settings.default_directory;
    if !directory.is_empty() && !Path::new(directory).is_absolute() {
        return Err(AppError::invalid(
            "Default directory must be an absolute folder path, or empty.",
        ));
    }
    Ok(())
}

pub fn validate(settings: &Settings) -> AppResult<()> {
    validate_values(settings)?;
    let directory = &settings.default_directory;
    // A drive path only, checked before `is_dir` touches it. A stored share
    // still loads (it isn't touched then); the engine refuses to start in it.
    if !directory.is_empty()
        && (check_reported_folder(directory).is_err() || !Path::new(directory).is_dir())
    {
        return Err(AppError::invalid(
            "Default directory must be an existing folder.",
        ));
    }
    Ok(())
}

fn english() -> Language {
    Language::En
}

fn load(data: &[u8]) -> AppResult<Settings> {
    let read_error =
        |e: String| AppError::storage(preserved(&format!("Could not read settings.json: {e}.")));
    let value: Value = serde_json::from_slice(data).map_err(|e| read_error(e.to_string()))?;
    let found = value
        .get("schemaVersion")
        .and_then(Value::as_u64)
        .filter(|&version| version >= 1)
        .ok_or_else(|| read_error("schemaVersion is missing or invalid".into()))?;
    if found > u64::from(SCHEMA_VERSION) {
        return Err(AppError::storage(format!(
            "settings.json was created by a newer version of OLUZA Shell (schema version {found}). The file has been preserved and will not be changed; update OLUZA Shell to edit your settings."
        )));
    }
    let mut value = value;
    if found < 11 {
        // Version 10 stored the side rail's state; the rail now opens on hover.
        if let Some(settings) = value.get_mut("settings").and_then(Value::as_object_mut) {
            settings.remove("rail");
        }
    }
    if found < 12 {
        // Version 12 made English the default; `system` stays selectable.
        if let Some(settings) = value.get_mut("settings").and_then(Value::as_object_mut) {
            if settings.get("language").and_then(Value::as_str) == Some("system") {
                settings.insert("language".into(), Value::String("en".into()));
            }
        }
    }
    if found == 13 {
        // The kecode integration was removed; a file that has its fields drops them.
        if let Some(settings) = value.get_mut("settings").and_then(Value::as_object_mut) {
            settings.remove("kecode");
        }
    }
    let mut file: SettingsFile =
        serde_json::from_value(value).map_err(|e| read_error(e.to_string()))?;
    // A saved folder may be temporarily unavailable, so only its form is checked.
    validate_values(&file.settings).map_err(|e| read_error(e.message))?;
    if found < 8 {
        file.settings.gpu_rendering = false;
    }
    if found < 24 {
        file.settings.ctrl_copy_paste = false;
    }
    Ok(file.settings)
}

pub struct SettingsStore {
    path: PathBuf,
    pub settings: Settings,
    pub load_error: Option<String>,
}

impl SettingsStore {
    pub fn open(path: PathBuf) -> Self {
        let mut store = Self {
            path,
            settings: Settings::default(),
            load_error: None,
        };
        if !store.path.exists() {
            return store;
        }
        let loaded = fs::read(&store.path)
            .map_err(|e| {
                AppError::storage(preserved(&format!("Could not read settings.json: {e}.")))
            })
            .and_then(|data| load(&data));
        match loaded {
            Ok(settings) => store.settings = settings,
            Err(error) => {
                // The text can quote the file; only that it was refused is logged.
                tracing::warn!("settings.json was preserved and writes are blocked");
                store.load_error = Some(error.message);
            }
        }
        store
    }

    pub fn save(&mut self, mut settings: Settings) -> AppResult<Settings> {
        settings.default_directory = settings.default_directory.trim().into();
        validate(&settings)?;
        if let Some(error) = &self.load_error {
            return Err(AppError::storage(error.clone()));
        }
        let file = SettingsFile {
            schema_version: SCHEMA_VERSION,
            settings: settings.clone(),
        };
        let data =
            serde_json::to_vec_pretty(&file).map_err(|e| AppError::storage(e.to_string()))?;
        write_atomic(&self.path, &data)
            .map_err(|e| AppError::storage(format!("Cannot save settings: {e}")))?;
        self.settings = settings;
        Ok(self.settings.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proptest_support::{any_json, damaged};
    use proptest::{collection::vec, prelude::*};

    fn sample_scheme() -> CustomScheme {
        CustomScheme {
            name: "Mine".into(),
            background: "#101010".into(),
            foreground: "#eeeeee".into(),
            cursor: "#ffffff".into(),
            selection: "#334455".into(),
            ansi: (0..16).map(|i| format!("#{i:02x}{i:02x}{i:02x}")).collect(),
        }
    }

    fn folder() -> PathBuf {
        let root = std::env::temp_dir().join(format!("oluza-settings-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn a_missing_file_gives_the_documented_defaults_and_writes_nothing() {
        let root = folder();
        let file = root.join("settings.json");
        let store = SettingsStore::open(file.clone());
        assert_eq!(store.load_error, None);
        assert_eq!(
            serde_json::to_value(&store.settings).unwrap(),
            serde_json::json!({
                "fontSize": 13,
                "scrollback": 5000,
                "defaultShell": "powershell",
                "defaultDirectory": "",
                "loadPowershellProfile": false,
                "restoreSessions": true,
                "showToolWslDistributions": false,
                "notifications": true,
                "automaticUpdates": true,
                "language": "en",
                "theme": "system",
                "terminalScheme": "ink",
                "customScheme": null,
                "gpuRendering": false,
                "commandStatus": true,
                "colouredPrompt": true,
                "promptColour": "#ffb000",
                "ctrlCopyPaste": false,
                "zoomKeys": true,
                "showTerminalUsage": true,
                "showProjectsUsage": true,
                "pinnedNoticeDismissed": false,
                "attentionSound": true,
                "doneSound": true,
                "keepOutput": true,
                "keybindings": {},
                "reduceMemoryWhileMinimized": true,
                "commandBlocks": true,
                "openFilesWith": "vscode",
                "editorCommand": "",
                "showGitBranch": true,
                "mcpEnabled": false,
                "mcpReadSsh": false,
                "mcpActions": false,
                "mcpRules": [],
                "phoneAccess": false,
                "phonePort": 47821,
                "maxAgents": 4,
                "agentQuestions": false
            })
        );
        assert!(!file.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn settings_survive_a_reopen() {
        let root = folder();
        let file = root.join("settings.json");
        let mut store = SettingsStore::open(file.clone());
        let saved = store
            .save(Settings {
                font_size: 18,
                scrollback: 20_000,
                default_shell: Shell::Cmd,
                default_directory: format!("  {}  ", root.display()),
                load_powershell_profile: true,
                restore_sessions: false,
                show_tool_wsl_distributions: true,
                notifications: false,
                automatic_updates: false,
                language: Language::Ar,
                theme: Theme::Light,
                terminal_scheme: "custom".into(),
                custom_scheme: Some(sample_scheme()),
                gpu_rendering: false,
                command_status: false,
                coloured_prompt: false,
                prompt_colour: "#12abef".into(),
                ctrl_copy_paste: false,
                zoom_keys: false,
                show_terminal_usage: false,
                show_projects_usage: true,
                pinned_notice_dismissed: true,
                attention_sound: false,
                done_sound: true,
                keep_output: false,
                keybindings: BTreeMap::from([("search.all".to_string(), "Ctrl+Alt+K".to_string())]),
                reduce_memory_while_minimized: false,
                command_blocks: false,
                open_files_with: "system".into(),
                editor_command: String::new(),
                show_git_branch: false,
                mcp_enabled: true,
                mcp_read_ssh: true,
                mcp_actions: true,
                mcp_rules: Vec::new(),
                phone_access: true,
                phone_port: 50000,
                max_agents: 4,
                agent_questions: true,
            })
            .unwrap();
        assert_eq!(saved.default_directory, root.to_string_lossy());
        assert_eq!(SettingsStore::open(file).settings, saved);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn every_field_is_validated_at_both_ends_of_its_range() {
        let root = folder();
        let mut store = SettingsStore::open(root.join("settings.json"));
        let directory = root.to_string_lossy().into_owned();
        for (font_size, scrollback, default_directory, valid) in [
            (10, 1_000, String::new(), true),
            (24, 100_000, directory.clone(), true),
            (9, 5_000, String::new(), false),
            (25, 5_000, String::new(), false),
            (13, 999, String::new(), false),
            (13, 100_001, String::new(), false),
            (13, 5_000, "relative\\folder".to_string(), false),
            (13, 5_000, format!("{directory}\\missing"), false),
            // The same folder through a share or a device path.
            (
                13,
                5_000,
                format!(r"\\localhost\{}$\{}", &directory[..1], &directory[3..]),
                false,
            ),
            (13, 5_000, format!(r"\\?\{directory}"), false),
        ] {
            let result = store.save(Settings {
                font_size,
                scrollback,
                default_directory: default_directory.clone(),
                ..Settings::default()
            });
            assert_eq!(result.is_ok(), valid, "{font_size} {scrollback}");
            if let Err(error) = result {
                assert_eq!(error.code, crate::error::ErrorCode::InvalidInput);
            }
        }
        // An unknown shell or field never reaches validation.
        for field in [r#""defaultShell":"bash""#, r#""surprise":1"#] {
            let json = format!(
                r#"{{"fontSize":13,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":"","loadPowershellProfile":false,"restoreSessions":true,{field}}}"#
            );
            assert!(serde_json::from_str::<Settings>(&json).is_err(), "{field}");
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_corrupt_file_is_preserved_and_blocks_writes() {
        for corrupt in [
            "{ not json".to_string(),
            r#"{"schemaVersion":1,"settings":{"fontSize":13}}"#.to_string(),
            r#"{"settings":{}}"#.to_string(),
            // Out of range in the file itself.
            r#"{"schemaVersion":1,"settings":{"fontSize":99,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":"","loadPowershellProfile":false,"restoreSessions":true}}"#.to_string(),
        ] {
            let root = folder();
            let file = root.join("settings.json");
            fs::write(&file, &corrupt).unwrap();
            let mut store = SettingsStore::open(file.clone());
            let error = store.load_error.clone().expect("refused");
            assert!(error.contains("has been preserved"), "{error}");
            assert_eq!(store.settings, Settings::default());
            let saved = store.save(Settings::default()).unwrap_err();
            assert_eq!(saved.code, crate::error::ErrorCode::Storage);
            assert_eq!(fs::read_to_string(&file).unwrap(), corrupt);
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn a_file_from_a_newer_app_is_preserved_and_never_written() {
        let root = folder();
        let file = root.join("settings.json");
        let newer = r#"{"schemaVersion":99,"settings":{"future":true}}"#;
        fs::write(&file, newer).unwrap();
        let mut store = SettingsStore::open(file.clone());
        assert!(store.load_error.clone().unwrap().contains("newer version"));
        assert!(store.save(Settings::default()).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), newer);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_version_1_file_loads_with_tool_distributions_hidden() {
        let root = folder();
        let file = root.join("settings.json");
        fs::write(
            &file,
            r#"{"schemaVersion":1,"settings":{"fontSize":15,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":"","loadPowershellProfile":false,"restoreSessions":true}}"#,
        )
        .unwrap();
        let mut store = SettingsStore::open(file.clone());
        assert_eq!(store.load_error, None);
        assert_eq!(store.settings.font_size, 15);
        assert!(!store.settings.show_tool_wsl_distributions);
        store.save(store.settings.clone()).unwrap();
        assert!(fs::read_to_string(&file)
            .unwrap()
            .contains(&format!("\"schemaVersion\": {SCHEMA_VERSION}")));
        assert!(store.settings.notifications);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_version_3_file_loads_with_automatic_updates_on_and_saves_as_version_6() {
        let root = folder();
        let file = root.join("settings.json");
        let old = r#"{"schemaVersion":3,"settings":{"fontSize":15,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":"","loadPowershellProfile":false,"restoreSessions":true,"showToolWslDistributions":true,"notifications":false}}"#;
        fs::write(&file, old).unwrap();
        let mut store = SettingsStore::open(file.clone());
        assert_eq!(store.load_error, None);
        assert!(store.settings.automatic_updates);
        assert!(!store.settings.notifications);
        assert_eq!(fs::read_to_string(&file).unwrap(), old);
        store.save(store.settings.clone()).unwrap();
        let saved = fs::read_to_string(&file).unwrap();
        assert!(saved.contains(&format!("\"schemaVersion\": {SCHEMA_VERSION}")));
        assert!(saved.contains("\"automaticUpdates\": true"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_version_4_file_loads_with_english_and_saves_as_version_6() {
        let root = folder();
        let file = root.join("settings.json");
        let old = r#"{"schemaVersion":4,"settings":{"fontSize":15,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":"","loadPowershellProfile":false,"restoreSessions":true,"showToolWslDistributions":false,"notifications":true,"automaticUpdates":false}}"#;
        fs::write(&file, old).unwrap();
        let mut store = SettingsStore::open(file.clone());
        assert_eq!(store.load_error, None);
        assert_eq!(store.settings.language, Language::En);
        assert!(!store.settings.automatic_updates);
        assert_eq!(fs::read_to_string(&file).unwrap(), old);
        store
            .save(Settings {
                language: Language::En,
                ..store.settings.clone()
            })
            .unwrap();
        let saved = fs::read_to_string(&file).unwrap();
        assert!(saved.contains(&format!("\"schemaVersion\": {SCHEMA_VERSION}")));
        assert!(saved.contains("\"language\": \"en\""));
        assert_eq!(SettingsStore::open(file).settings.language, Language::En);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_version_13_file_loads_with_the_new_keyboard_and_prompt_settings_on() {
        let root = folder();
        let path = root.join("settings.json");
        fs::write(
            &path,
            r#"{"schemaVersion":13,"settings":{"fontSize":15,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":"","loadPowershellProfile":false,"restoreSessions":true}}"#,
        )
        .unwrap();
        let mut store = SettingsStore::open(path.clone());
        assert!(store.load_error.is_none());
        let s = store.settings.clone();
        assert_eq!(s.prompt_colour, "#ffb000");
        // Version 24 turned Ctrl+C / Ctrl+V copying off for every older file.
        assert!(!s.ctrl_copy_paste && s.zoom_keys);
        assert!(s.show_terminal_usage && s.show_projects_usage);
        store.save(s).unwrap();
        assert!(fs::read_to_string(&path)
            .unwrap()
            .contains(&format!("\"schemaVersion\": {SCHEMA_VERSION}")));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_version_24_file_loads_with_no_always_allowed_commands_and_keeps_new_ones() {
        let root = folder();
        let path = root.join("settings.json");
        let old = r#"{"schemaVersion":24,"settings":{"fontSize":15,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":"","loadPowershellProfile":false,"restoreSessions":true,"mcpActions":true}}"#;
        fs::write(&path, old).unwrap();
        let mut store = SettingsStore::open(path.clone());
        assert!(store.load_error.is_none());
        let s = store.settings.clone();
        assert!(s.mcp_rules.is_empty());
        assert!(s.mcp_actions, "other choices are kept");
        let rule = crate::mcp::approval::Rule {
            command: "npm test".into(),
            folder: r"C:\app".into(),
        };
        store
            .save(Settings {
                mcp_rules: vec![rule.clone()],
                ..s
            })
            .unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains(&format!("\"schemaVersion\": {SCHEMA_VERSION}")));
        assert_eq!(SettingsStore::open(path).settings.mcp_rules, vec![rule]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn always_allowed_commands_are_checked() {
        let rule = |command: &str, folder: &str| crate::mcp::approval::Rule {
            command: command.into(),
            folder: folder.into(),
        };
        let with = |rules| Settings {
            mcp_rules: rules,
            ..Settings::default()
        };
        assert!(validate(&with(vec![rule("npm test", r"C:\a")])).is_ok());
        for bad in [
            rule("", r"C:\a"),
            rule("x", ""),
            rule("a\nb", r"C:\a"),
            rule(&"x".repeat(2001), r"C:\a"),
        ] {
            assert!(validate(&with(vec![bad])).is_err());
        }
        assert!(validate(&with(vec![rule("x", r"C:\a"); MAX_MCP_RULES + 1])).is_err());
    }

    #[test]
    fn a_version_23_file_loads_with_ctrl_copy_and_paste_off_and_can_turn_it_on() {
        let root = folder();
        let path = root.join("settings.json");
        let old = r#"{"schemaVersion":23,"settings":{"fontSize":15,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":"","loadPowershellProfile":false,"restoreSessions":true,"ctrlCopyPaste":true,"zoomKeys":false}}"#;
        fs::write(&path, old).unwrap();
        let mut store = SettingsStore::open(path.clone());
        assert!(store.load_error.is_none());
        let s = store.settings.clone();
        assert!(!s.ctrl_copy_paste, "Ctrl+C and Ctrl+V go to the shell");
        assert!(!s.zoom_keys, "other choices are kept");
        assert_eq!(fs::read_to_string(&path).unwrap(), old);
        store
            .save(Settings {
                ctrl_copy_paste: true,
                ..s
            })
            .unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains(&format!("\"schemaVersion\": {SCHEMA_VERSION}")));
        assert!(SettingsStore::open(path).settings.ctrl_copy_paste);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_version_25_file_loads_with_phone_access_off_and_the_default_port() {
        let root = folder();
        let path = root.join("settings.json");
        let old = r#"{"schemaVersion":25,"settings":{"fontSize":15,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":"","loadPowershellProfile":false,"restoreSessions":true,"mcpEnabled":true}}"#;
        fs::write(&path, old).unwrap();
        let mut store = SettingsStore::open(path.clone());
        assert!(store.load_error.is_none());
        let s = store.settings.clone();
        assert!(
            !s.phone_access,
            "nothing listens until the user turns it on"
        );
        assert_eq!(s.phone_port, 47821);
        assert!(s.mcp_enabled, "other choices are kept");
        assert_eq!(fs::read_to_string(&path).unwrap(), old);
        store
            .save(Settings {
                phone_access: true,
                ..s
            })
            .unwrap();
        assert!(SettingsStore::open(path).settings.phone_access);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_version_27_file_loads_with_agents_own_questions_off_and_keeps_them_on() {
        let root = folder();
        let path = root.join("settings.json");
        let old = r#"{"schemaVersion":27,"settings":{"fontSize":15,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":"","loadPowershellProfile":false,"restoreSessions":true,"mcpEnabled":true,"maxAgents":6}}"#;
        fs::write(&path, old).unwrap();
        let mut store = SettingsStore::open(path.clone());
        assert!(store.load_error.is_none());
        let mut s = store.settings.clone();
        assert!(!s.agent_questions && s.mcp_enabled && s.max_agents == 6);
        s.agent_questions = true;
        store.save(s).unwrap();
        assert!(SettingsStore::open(path).settings.agent_questions);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_version_26_file_loads_with_four_agents_at_once() {
        let root = folder();
        let path = root.join("settings.json");
        let old = r#"{"schemaVersion":26,"settings":{"fontSize":15,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":"","loadPowershellProfile":false,"restoreSessions":true,"phoneAccess":true,"phonePort":50000}}"#;
        fs::write(&path, old).unwrap();
        let mut store = SettingsStore::open(path.clone());
        assert!(store.load_error.is_none());
        let s = store.settings.clone();
        assert_eq!(s.max_agents, 4);
        assert_eq!(s.phone_port, 50000, "other choices are kept");
        for (max_agents, valid) in [(0, false), (1, true), (8, true), (9, false)] {
            let settings = Settings {
                max_agents,
                ..s.clone()
            };
            assert_eq!(store.save(settings).is_ok(), valid, "{max_agents}");
        }
        assert_eq!(SettingsStore::open(path).settings.max_agents, 8);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_phone_port_must_be_a_user_port() {
        let root = folder();
        let mut store = SettingsStore::open(root.join("settings.json"));
        for (port, valid) in [
            (1024, true),
            (65535, true),
            (1023, false),
            (80, false),
            (0, false),
        ] {
            let result = store.save(Settings {
                phone_port: port,
                ..Settings::default()
            });
            assert_eq!(result.is_ok(), valid, "{port}");
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_version_14_file_loads_with_the_pinned_notice_still_to_show() {
        let root = folder();
        let path = root.join("settings.json");
        fs::write(
            &path,
            r##"{"schemaVersion":14,"settings":{"fontSize":15,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":"","loadPowershellProfile":false,"restoreSessions":true,"promptColour":"#00ff00","ctrlCopyPaste":false,"zoomKeys":true,"showTerminalUsage":true,"showProjectsUsage":false}}"##,
        )
        .unwrap();
        let mut store = SettingsStore::open(path.clone());
        assert!(store.load_error.is_none());
        let s = store.settings.clone();
        assert!(!s.pinned_notice_dismissed);
        assert_eq!(s.prompt_colour, "#00ff00");
        assert!(!s.ctrl_copy_paste && !s.show_projects_usage);
        store
            .save(Settings {
                pinned_notice_dismissed: true,
                ..s
            })
            .unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains(&format!("\"schemaVersion\": {SCHEMA_VERSION}")));
        assert!(SettingsStore::open(path).settings.pinned_notice_dismissed);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_version_15_file_loads_with_both_sounds_on() {
        let root = folder();
        let path = root.join("settings.json");
        let old = r#"{"schemaVersion":15,"settings":{"fontSize":15,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":"","loadPowershellProfile":false,"restoreSessions":true,"notifications":false,"pinnedNoticeDismissed":true}}"#;
        fs::write(&path, old).unwrap();
        let mut store = SettingsStore::open(path.clone());
        assert!(store.load_error.is_none());
        let s = store.settings.clone();
        assert!(s.attention_sound && s.done_sound);
        assert!(s.pinned_notice_dismissed && !s.notifications);
        assert_eq!(fs::read_to_string(&path).unwrap(), old);
        store
            .save(Settings {
                done_sound: false,
                ..s
            })
            .unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains(&format!("\"schemaVersion\": {SCHEMA_VERSION}")));
        let reopened = SettingsStore::open(path).settings;
        assert!(reopened.attention_sound && !reopened.done_sound);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_version_16_file_loads_with_output_kept() {
        let root = folder();
        let path = root.join("settings.json");
        let old = r#"{"schemaVersion":16,"settings":{"fontSize":15,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":"","loadPowershellProfile":false,"restoreSessions":true,"attentionSound":false,"doneSound":true}}"#;
        fs::write(&path, old).unwrap();
        let mut store = SettingsStore::open(path.clone());
        assert!(store.load_error.is_none());
        let s = store.settings.clone();
        assert!(s.keep_output && !s.attention_sound);
        assert_eq!(fs::read_to_string(&path).unwrap(), old);
        store
            .save(Settings {
                keep_output: false,
                ..s
            })
            .unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains(&format!("\"schemaVersion\": {SCHEMA_VERSION}")));
        assert!(!SettingsStore::open(path).settings.keep_output);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_version_20_file_loads_with_vscode_and_the_branch_shown() {
        let root = folder();
        let path = root.join("settings.json");
        let old = r#"{"schemaVersion":20,"settings":{"fontSize":15,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":"","loadPowershellProfile":false,"restoreSessions":true,"commandBlocks":false}}"#;
        fs::write(&path, old).unwrap();
        let mut store = SettingsStore::open(path.clone());
        assert!(store.load_error.is_none());
        let s = store.settings.clone();
        assert!(s.open_files_with == "vscode" && s.show_git_branch && !s.command_blocks);
        assert!(s.editor_command.is_empty());
        assert_eq!(fs::read_to_string(&path).unwrap(), old);
        let mut changed = s;
        changed.show_git_branch = false;
        changed.open_files_with = "custom".into();
        changed.editor_command = "notepad++".into();
        store.save(changed).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains(&format!("\"schemaVersion\": {SCHEMA_VERSION}")));
        let reopened = SettingsStore::open(path).settings;
        assert!(!reopened.show_git_branch && reopened.editor_command == "notepad++");
        // 20 → 23 in one step: the later fields take their defaults.
        assert!(!reopened.mcp_enabled && !reopened.mcp_read_ssh && !reopened.mcp_actions);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_version_21_file_loads_with_mcp_off() {
        let root = folder();
        let path = root.join("settings.json");
        let old = r#"{"schemaVersion":21,"settings":{"fontSize":15,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":"","loadPowershellProfile":false,"restoreSessions":true,"showGitBranch":false}}"#;
        fs::write(&path, old).unwrap();
        let mut store = SettingsStore::open(path.clone());
        assert!(store.load_error.is_none());
        let s = store.settings.clone();
        assert!(!s.mcp_enabled && !s.mcp_read_ssh && !s.show_git_branch);
        assert_eq!(fs::read_to_string(&path).unwrap(), old);
        let mut changed = s;
        changed.mcp_enabled = true;
        store.save(changed).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains(&format!("\"schemaVersion\": {SCHEMA_VERSION}")));
        assert!(SettingsStore::open(path).settings.mcp_enabled);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_version_22_file_loads_with_agent_actions_off() {
        let root = folder();
        let path = root.join("settings.json");
        let old = r#"{"schemaVersion":22,"settings":{"fontSize":15,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":"","loadPowershellProfile":false,"restoreSessions":true,"mcpEnabled":true,"mcpReadSsh":true}}"#;
        fs::write(&path, old).unwrap();
        let mut store = SettingsStore::open(path.clone());
        assert!(store.load_error.is_none());
        let s = store.settings.clone();
        assert!(s.mcp_enabled && s.mcp_read_ssh && !s.mcp_actions);
        assert_eq!(fs::read_to_string(&path).unwrap(), old);
        let mut changed = s;
        changed.mcp_actions = true;
        store.save(changed).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains(&format!("\"schemaVersion\": {SCHEMA_VERSION}")));
        assert!(SettingsStore::open(path).settings.mcp_actions);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn editor_settings_reject_shell_characters_and_an_empty_custom_command() {
        let mut s = Settings {
            open_files_with: "custom".into(),
            ..Settings::default()
        };
        assert!(validate_values(&s).is_err());
        s.editor_command = "code & calc".into();
        assert!(validate_values(&s).is_err());
        s.editor_command = "notepad++".into();
        assert!(validate_values(&s).is_ok());
        s.open_files_with = "other".into();
        assert!(validate_values(&s).is_err());
    }

    #[test]
    fn a_version_19_file_loads_with_command_blocks_on() {
        let root = folder();
        let path = root.join("settings.json");
        let old = r#"{"schemaVersion":19,"settings":{"fontSize":15,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":"","loadPowershellProfile":false,"restoreSessions":true,"reduceMemoryWhileMinimized":false}}"#;
        fs::write(&path, old).unwrap();
        let mut store = SettingsStore::open(path.clone());
        assert!(store.load_error.is_none());
        let s = store.settings.clone();
        assert!(s.command_blocks && !s.reduce_memory_while_minimized);
        assert_eq!(fs::read_to_string(&path).unwrap(), old);
        let mut changed = s;
        changed.command_blocks = false;
        store.save(changed).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains(&format!("\"schemaVersion\": {SCHEMA_VERSION}")));
        assert!(!SettingsStore::open(path).settings.command_blocks);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_version_18_file_loads_with_memory_reduced_while_minimized() {
        let root = folder();
        let path = root.join("settings.json");
        let old = r#"{"schemaVersion":18,"settings":{"fontSize":15,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":"","loadPowershellProfile":false,"restoreSessions":true,"keybindings":{"palette":"Ctrl+Alt+P"}}}"#;
        fs::write(&path, old).unwrap();
        let mut store = SettingsStore::open(path.clone());
        assert!(store.load_error.is_none());
        let s = store.settings.clone();
        assert!(s.reduce_memory_while_minimized);
        assert_eq!(s.keybindings["palette"], "Ctrl+Alt+P");
        assert_eq!(fs::read_to_string(&path).unwrap(), old);
        let mut changed = s;
        changed.reduce_memory_while_minimized = false;
        store.save(changed).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains(&format!("\"schemaVersion\": {SCHEMA_VERSION}")));
        assert!(
            !SettingsStore::open(path)
                .settings
                .reduce_memory_while_minimized
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_version_17_file_loads_with_no_changed_shortcuts() {
        let root = folder();
        let path = root.join("settings.json");
        let old = r#"{"schemaVersion":17,"settings":{"fontSize":15,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":"","loadPowershellProfile":false,"restoreSessions":true,"keepOutput":false}}"#;
        fs::write(&path, old).unwrap();
        let mut store = SettingsStore::open(path.clone());
        assert!(store.load_error.is_none());
        let s = store.settings.clone();
        assert!(s.keybindings.is_empty() && !s.keep_output);
        assert_eq!(fs::read_to_string(&path).unwrap(), old);
        let mut changed = s;
        changed
            .keybindings
            .insert("palette".into(), "Ctrl+Alt+P".into());
        store.save(changed).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains(&format!("\"schemaVersion\": {SCHEMA_VERSION}")));
        let reopened = SettingsStore::open(path).settings;
        assert_eq!(reopened.keybindings["palette"], "Ctrl+Alt+P");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn changed_shortcuts_are_validated() {
        let root = folder();
        let mut store = SettingsStore::open(root.join("settings.json"));
        for (id, keys) in [
            ("", "Ctrl+K"),
            ("palette", ""),
            ("../x", "Ctrl+K"),
            ("palette", "Ctrl K"),
        ] {
            let mut s = Settings::default();
            s.keybindings.insert(id.into(), keys.into());
            assert!(store.save(s).is_err(), "{id:?} {keys:?}");
        }
        let mut s = Settings::default();
        for i in 0..=MAX_KEYBINDINGS {
            s.keybindings.insert(format!("a{i}"), "Ctrl+K".into());
        }
        assert!(store.save(s).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_prompt_colour_must_be_hex() {
        let with = |colour: &str| Settings {
            prompt_colour: colour.into(),
            ..Settings::default()
        };
        assert!(validate(&with("red;rm")).is_err());
        assert!(validate(&with("#12abEF")).is_ok());
    }

    #[test]
    fn a_version_13_file_with_kecode_fields_loads_without_them() {
        let root = folder();
        let file = root.join("settings.json");
        fs::write(
            &file,
            r#"{"schemaVersion":13,"settings":{"fontSize":15,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":"","loadPowershellProfile":false,"restoreSessions":true,"kecode":{"folder":"D:/kecode","url":"http://127.0.0.1:5317","startWithApp":true}}}"#,
        )
        .unwrap();
        let mut store = SettingsStore::open(file.clone());
        assert!(store.load_error.is_none());
        assert_eq!(store.settings.font_size, 15);
        store.save(store.settings.clone()).unwrap();
        let saved = fs::read_to_string(&file).unwrap();
        assert!(!saved.contains("kecode"));
        assert!(saved.contains(&format!("\"schemaVersion\": {SCHEMA_VERSION}")));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_version_11_system_language_becomes_english_and_other_languages_stay() {
        let root = folder();
        let file = root.join("settings.json");
        let make = |language: &str| {
            format!(
                r#"{{"schemaVersion":11,"settings":{{"fontSize":15,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":"","loadPowershellProfile":false,"restoreSessions":true,"language":"{language}"}}}}"#
            )
        };
        fs::write(&file, make("system")).unwrap();
        assert_eq!(
            SettingsStore::open(file.clone()).settings.language,
            Language::En
        );
        fs::write(&file, make("ar")).unwrap();
        assert_eq!(
            SettingsStore::open(file.clone()).settings.language,
            Language::Ar
        );
        fs::remove_dir_all(root).unwrap();
        assert_eq!(Settings::default().language, Language::En);
    }

    #[test]
    fn a_version_5_file_loads_with_system_theme_and_ink_scheme_and_saves_as_version_6() {
        let root = folder();
        let file = root.join("settings.json");
        let old = r#"{"schemaVersion":5,"settings":{"fontSize":15,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":"","loadPowershellProfile":false,"restoreSessions":true,"showToolWslDistributions":false,"notifications":true,"automaticUpdates":false,"language":"ar"}}"#;
        fs::write(&file, old).unwrap();
        let mut store = SettingsStore::open(file.clone());
        assert_eq!(store.load_error, None);
        assert_eq!(store.settings.theme, Theme::System);
        assert_eq!(store.settings.terminal_scheme, "ink");
        assert_eq!(store.settings.custom_scheme, None);
        assert_eq!(fs::read_to_string(&file).unwrap(), old);
        store
            .save(Settings {
                theme: Theme::Light,
                terminal_scheme: "dracula".into(),
                ..store.settings.clone()
            })
            .unwrap();
        let saved = fs::read_to_string(&file).unwrap();
        assert!(saved.contains(&format!("\"schemaVersion\": {SCHEMA_VERSION}")));
        let reopened = SettingsStore::open(file).settings;
        assert_eq!(reopened.theme, Theme::Light);
        assert_eq!(reopened.language, Language::Ar);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_version_6_file_loads_with_gpu_rendering_off_and_saves_as_version_9() {
        let root = folder();
        let file = root.join("settings.json");
        let old = r#"{"schemaVersion":6,"settings":{"fontSize":15,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":"","loadPowershellProfile":false,"restoreSessions":true,"showToolWslDistributions":false,"notifications":true,"automaticUpdates":true,"language":"ar","theme":"light","terminalScheme":"paper","customScheme":null}}"#;
        fs::write(&file, old).unwrap();
        let mut store = SettingsStore::open(file.clone());
        assert_eq!(store.load_error, None);
        assert!(!store.settings.gpu_rendering);
        assert_eq!(store.settings.terminal_scheme, "paper");
        assert_eq!(fs::read_to_string(&file).unwrap(), old);
        store
            .save(Settings {
                gpu_rendering: true,
                ..store.settings.clone()
            })
            .unwrap();
        let saved = fs::read_to_string(&file).unwrap();
        assert!(saved.contains(&format!("\"schemaVersion\": {SCHEMA_VERSION}")));
        assert!(SettingsStore::open(file).settings.gpu_rendering);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_version_7_file_with_gpu_rendering_on_loads_with_it_off() {
        let root = folder();
        let file = root.join("settings.json");
        let old = r#"{"schemaVersion":7,"settings":{"fontSize":15,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":"","loadPowershellProfile":false,"restoreSessions":true,"showToolWslDistributions":false,"notifications":true,"automaticUpdates":true,"language":"ar","theme":"light","terminalScheme":"paper","customScheme":null,"gpuRendering":true}}"#;
        fs::write(&file, old).unwrap();
        let store = SettingsStore::open(file.clone());
        assert_eq!(store.load_error, None);
        assert!(!store.settings.gpu_rendering);
        assert_eq!(store.settings.font_size, 15);
        assert_eq!(fs::read_to_string(&file).unwrap(), old);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_version_8_file_loads_with_command_status_on_and_saves_as_version_11() {
        let root = folder();
        let file = root.join("settings.json");
        let old = r#"{"schemaVersion":8,"settings":{"fontSize":15,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":"","loadPowershellProfile":false,"restoreSessions":true,"showToolWslDistributions":false,"notifications":true,"automaticUpdates":true,"language":"ar","theme":"light","terminalScheme":"paper","customScheme":null,"gpuRendering":true}}"#;
        fs::write(&file, old).unwrap();
        let mut store = SettingsStore::open(file.clone());
        assert_eq!(store.load_error, None);
        assert!(store.settings.command_status);
        assert!(store.settings.gpu_rendering, "a version 8 choice is kept");
        assert_eq!(fs::read_to_string(&file).unwrap(), old);
        store
            .save(Settings {
                command_status: false,
                ..store.settings.clone()
            })
            .unwrap();
        assert!(fs::read_to_string(&file)
            .unwrap()
            .contains(&format!("\"schemaVersion\": {SCHEMA_VERSION}")));
        assert!(!SettingsStore::open(file).settings.command_status);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_version_10_file_drops_its_rail_and_loads_with_the_coloured_prompt_on() {
        let root = folder();
        let file = root.join("settings.json");
        let old = r#"{"schemaVersion":10,"settings":{"fontSize":15,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":"","loadPowershellProfile":false,"restoreSessions":true,"showToolWslDistributions":false,"notifications":true,"automaticUpdates":true,"language":"ar","theme":"light","terminalScheme":"paper","customScheme":null,"gpuRendering":true,"commandStatus":false,"rail":"collapsed"}}"#;
        fs::write(&file, old).unwrap();
        let mut store = SettingsStore::open(file.clone());
        assert_eq!(store.load_error, None);
        assert!(store.settings.coloured_prompt);
        assert!(
            !store.settings.command_status,
            "a version 10 choice is kept"
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), old);
        store
            .save(Settings {
                coloured_prompt: false,
                ..store.settings.clone()
            })
            .unwrap();
        let saved = fs::read_to_string(&file).unwrap();
        assert!(saved.contains(&format!("\"schemaVersion\": {SCHEMA_VERSION}")));
        assert!(!saved.contains("rail"));
        assert!(!SettingsStore::open(file).settings.coloured_prompt);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn colour_schemes_are_validated() {
        let root = folder();
        let mut store = SettingsStore::open(root.join("settings.json"));
        let with = |scheme: &str, custom: Option<CustomScheme>| Settings {
            terminal_scheme: scheme.into(),
            custom_scheme: custom,
            ..Settings::default()
        };
        assert!(store.save(with("custom", Some(sample_scheme()))).is_ok());
        assert!(store.save(with("solarized-light", None)).is_ok());
        assert!(store.save(with("custom", None)).is_err());
        assert!(store.save(with("neon", None)).is_err());
        let mut short = sample_scheme();
        short.ansi.pop();
        assert!(store.save(with("custom", Some(short))).is_err());
        let mut bad = sample_scheme();
        bad.selection = "#12345".into();
        assert!(store.save(with("ink", Some(bad))).is_err());
        let mut named = sample_scheme();
        named.background = "red".into();
        assert!(store.save(with("custom", Some(named))).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_unknown_language_refuses_the_file() {
        let root = folder();
        let file = root.join("settings.json");
        let bad = r#"{"schemaVersion":5,"settings":{"fontSize":13,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":"","loadPowershellProfile":false,"restoreSessions":true,"language":"fr"}}"#;
        fs::write(&file, bad).unwrap();
        let store = SettingsStore::open(file);
        assert!(store.load_error.is_some());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_default_folder_with_traversal_is_refused() {
        let root = folder();
        let mut store = SettingsStore::open(root.join("settings.json"));
        let error = store
            .save(Settings {
                default_directory: format!("{}\\..", root.display()),
                ..Settings::default()
            })
            .unwrap_err();
        assert_eq!(error.code, crate::error::ErrorCode::InvalidInput);
        fs::remove_dir_all(root).unwrap();
    }

    fn valid_file(version: u32) -> serde_json::Value {
        serde_json::json!({
            "schemaVersion": version,
            "settings": {
                "fontSize": 13,
                "scrollback": 5000,
                "defaultShell": "wsl:Ubuntu",
                "defaultDirectory": "C:\\work",
                "loadPowershellProfile": false,
                "restoreSessions": true,
                "showToolWslDistributions": false,
                "notifications": true,
                "language": "ar"
            }
        })
    }

    fn check(bytes: &[u8]) -> Result<(), TestCaseError> {
        match load(bytes) {
            Ok(settings) => prop_assert!(validate_values(&settings).is_ok()),
            Err(error) => prop_assert_eq!(error.code, crate::error::ErrorCode::Storage),
        }
        Ok(())
    }

    proptest! {
        #![proptest_config(crate::proptest_support::config())]

        #[test]
        fn any_bytes_load_or_give_an_app_error(bytes in vec(any::<u8>(), 0..512)) {
            check(&bytes)?;
        }

        #[test]
        fn any_json_loads_or_gives_an_app_error(value in any_json(), version in 0u32..=SCHEMA_VERSION + 1) {
            check(&serde_json::to_vec(&value).unwrap())?;
            let file = serde_json::json!({ "schemaVersion": version, "settings": value });
            check(&serde_json::to_vec(&file).unwrap())?;
        }

        #[test]
        fn a_damaged_file_of_any_version_loads_or_gives_an_app_error(
            bytes in (1..=SCHEMA_VERSION).prop_flat_map(|version| damaged(valid_file(version))),
        ) {
            check(&bytes)?;
        }
    }

    #[test]
    fn a_default_folder_that_went_away_does_not_refuse_the_file() {
        let root = folder();
        let file = root.join("settings.json");
        let gone = serde_json::to_string(&root.join("gone").to_string_lossy()).unwrap();
        fs::write(
            &file,
            format!(
                r#"{{"schemaVersion":1,"settings":{{"fontSize":13,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":{gone},"loadPowershellProfile":false,"restoreSessions":true}}}}"#
            ),
        )
        .unwrap();
        let store = SettingsStore::open(file);
        assert_eq!(store.load_error, None);
        assert_eq!(store.settings.default_shell, Shell::Cmd);
        fs::remove_dir_all(root).unwrap();
    }
}
