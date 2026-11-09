//! `settings.json`: the user's preferences. The file follows the same rules as
//! `projects.json`: it is versioned, a corrupt file or one from a newer app is
//! preserved and never written, and the defaults apply until it is repaired.
use crate::{
    error::{AppError, AppResult},
    i18n::Language,
    kecode,
    models::Shell,
    security::has_traversal,
    storage::{preserved, write_atomic},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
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
/// Version 13 added `kecode`; older files load with no folder, the default URL
/// and kecode not started with the app.
pub const SCHEMA_VERSION: u32 = 13;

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
    /// The kecode service.
    #[serde(default)]
    pub kecode: KecodeSettings,
}

/// Where kecode is and how OLUZA Shell runs it.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KecodeSettings {
    /// A kecode checkout, or empty to use the one found on this computer.
    #[serde(default)]
    pub folder: String,
    /// The web UI: `http://127.0.0.1:<port>` or `http://localhost:<port>`.
    #[serde(default = "kecode_url")]
    pub url: String,
    /// Start kecode when OLUZA Shell starts.
    #[serde(default)]
    pub start_with_app: bool,
}

fn kecode_url() -> String {
    kecode::DEFAULT_URL.into()
}

impl Default for KecodeSettings {
    fn default() -> Self {
        Self {
            folder: String::new(),
            url: kecode_url(),
            start_with_app: false,
        }
    }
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
            kecode: KecodeSettings::default(),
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
fn validate_values(settings: &Settings) -> AppResult<()> {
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
    let chosen = settings.terminal_scheme.as_str();
    if chosen == "custom" {
        if settings.custom_scheme.is_none() {
            return Err(AppError::invalid("No imported colour scheme is saved."));
        }
    } else if !BUILT_IN_SCHEMES.contains(&chosen) {
        return Err(AppError::invalid("Unknown terminal colour scheme."));
    }
    let directory = &settings.default_directory;
    if !directory.is_empty() && !Path::new(directory).is_absolute() {
        return Err(AppError::invalid(
            "Default directory must be an absolute folder path, or empty.",
        ));
    }
    kecode::KecodeUrl::parse(&settings.kecode.url)?;
    let folder = &settings.kecode.folder;
    if !folder.is_empty() && !Path::new(folder).is_absolute() {
        return Err(AppError::invalid(
            "The kecode folder must be an absolute path, or empty.",
        ));
    }
    Ok(())
}

pub fn validate(settings: &Settings) -> AppResult<()> {
    validate_values(settings)?;
    let directory = &settings.default_directory;
    if !directory.is_empty() && (!Path::new(directory).is_dir() || has_traversal(directory)) {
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
    let mut file: SettingsFile =
        serde_json::from_value(value).map_err(|e| read_error(e.to_string()))?;
    // A saved folder may be temporarily unavailable, so only its form is checked.
    validate_values(&file.settings).map_err(|e| read_error(e.message))?;
    if found < 8 {
        file.settings.gpu_rendering = false;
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
        settings.kecode.folder = settings.kecode.folder.trim().into();
        settings.kecode.url = settings.kecode.url.trim().into();
        validate(&settings)?;
        // A folder is looked into when it is chosen; one that went away later
        // doesn't block saving other settings.
        let folder = &settings.kecode.folder;
        if !folder.is_empty() && *folder != self.settings.kecode.folder {
            kecode::check_folder(folder)?;
        }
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

/// The kecode URL in a settings file, before the app is up (for the frame's
/// CSP). Anything unreadable gives the default.
pub fn read_kecode_url(path: &Path) -> String {
    fs::read(path)
        .ok()
        .and_then(|data| load(&data).ok())
        .map_or_else(kecode_url, |settings| settings.kecode.url)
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
                "kecode": {
                    "folder": "",
                    "url": "http://127.0.0.1:5317",
                    "startWithApp": false
                }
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
                kecode: KecodeSettings {
                    folder: String::new(),
                    url: "http://localhost:6000/".into(),
                    start_with_app: true,
                },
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
            .contains("\"schemaVersion\": 13"));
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
        assert!(saved.contains("\"schemaVersion\": 13"));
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
        assert!(saved.contains("\"schemaVersion\": 13"));
        assert!(saved.contains("\"language\": \"en\""));
        assert_eq!(SettingsStore::open(file).settings.language, Language::En);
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
        assert!(saved.contains("\"schemaVersion\": 13"));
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
        assert!(saved.contains("\"schemaVersion\": 13"));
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
            .contains("\"schemaVersion\": 13"));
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
        assert!(saved.contains("\"schemaVersion\": 13"));
        assert!(!saved.contains("rail"));
        assert!(!SettingsStore::open(file).settings.coloured_prompt);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_version_12_file_loads_with_kecode_off_and_saves_as_version_13() {
        let root = folder();
        let file = root.join("settings.json");
        let old = r#"{"schemaVersion":12,"settings":{"fontSize":15,"scrollback":5000,"defaultShell":"cmd","defaultDirectory":"","loadPowershellProfile":false,"restoreSessions":true,"showToolWslDistributions":false,"notifications":true,"automaticUpdates":true,"language":"ar","theme":"light","terminalScheme":"paper","customScheme":null,"gpuRendering":false,"commandStatus":false,"colouredPrompt":false}}"#;
        fs::write(&file, old).unwrap();
        let mut store = SettingsStore::open(file.clone());
        assert_eq!(store.load_error, None);
        assert_eq!(store.settings.kecode, KecodeSettings::default());
        assert_eq!(store.settings.kecode.url, "http://127.0.0.1:5317");
        assert!(!store.settings.kecode.start_with_app);
        assert!(
            !store.settings.coloured_prompt,
            "a version 12 choice is kept"
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), old);
        let kecode = root.join("kecode");
        crate::kecode::tests::fake_kecode(&kecode, "");
        store
            .save(Settings {
                kecode: KecodeSettings {
                    folder: kecode.to_string_lossy().into(),
                    url: "http://localhost:5400".into(),
                    start_with_app: true,
                },
                ..store.settings.clone()
            })
            .unwrap();
        let saved = fs::read_to_string(&file).unwrap();
        assert!(saved.contains("\"schemaVersion\": 13"));
        let reopened = SettingsStore::open(file).settings;
        assert_eq!(reopened.kecode.folder, kecode.to_string_lossy());
        assert!(reopened.kecode.start_with_app);
        assert_eq!(
            read_kecode_url(&root.join("settings.json")),
            "http://localhost:5400"
        );
        assert_eq!(
            read_kecode_url(&root.join("missing.json")),
            "http://127.0.0.1:5317"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn kecode_settings_are_validated() {
        let root = folder();
        let mut store = SettingsStore::open(root.join("settings.json"));
        let with = |folder: String, url: &str| Settings {
            kecode: KecodeSettings {
                folder,
                url: url.into(),
                start_with_app: false,
            },
            ..Settings::default()
        };
        let not_kecode = root.join("plain");
        fs::create_dir_all(&not_kecode).unwrap();
        for (folder, url) in [
            (String::new(), "https://127.0.0.1:5317"),
            (String::new(), "http://example.com:5317"),
            (String::new(), "http://127.0.0.1"),
            ("relative\\kecode".to_string(), "http://127.0.0.1:5317"),
            (not_kecode.to_string_lossy().into(), "http://127.0.0.1:5317"),
        ] {
            assert!(
                store.save(with(folder.clone(), url)).is_err(),
                "{folder} {url}"
            );
        }
        assert!(store
            .save(with(String::new(), " http://localhost:5317/ "))
            .is_ok());
        // A file with a bad URL is preserved, as any invalid file is.
        let file = root.join("bad.json");
        let mut value = valid_file(SCHEMA_VERSION);
        value["settings"]["kecode"] = serde_json::json!({"url": "http://evil.example:80"});
        fs::write(&file, value.to_string()).unwrap();
        assert!(SettingsStore::open(file).load_error.is_some());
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
