//! Commands the user saved to run again, in `commands.json`. A command belongs
//! to one project or to none; its `{name}` placeholders are filled in by the
//! window before it runs (see `src/savedCommands.ts`).
use crate::{
    error::{AppError, AppResult},
    logs::valid_project_id,
    storage::{preserved, write_atomic, MAX_COMMAND_BYTES},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::HashSet, fs, path::PathBuf};

const SCHEMA_VERSION: u32 = 1;
const MAX_COMMANDS: usize = 500;
pub const MAX_NAME_CHARS: usize = 60;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SavedCommand {
    /// Empty for a command that is being added.
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub command: String,
    /// The project it runs in; `None` for a command that runs anywhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CommandsFile {
    schema_version: u32,
    commands: Vec<SavedCommand>,
}

/// A line that can be typed at a prompt: Enter is pressed once, after it.
pub fn check_line(command: &str) -> AppResult<()> {
    if command.trim().is_empty() || command.len() > MAX_COMMAND_BYTES {
        return Err(AppError::invalid("Enter a command of up to 8,191 bytes."));
    }
    if command.chars().any(char::is_control) {
        return Err(AppError::invalid("A command must be a single line."));
    }
    Ok(())
}

pub fn check_name(name: &str) -> AppResult<()> {
    let length = name.trim().chars().count();
    if length == 0 || length > MAX_NAME_CHARS || name.chars().any(char::is_control) {
        return Err(AppError::invalid(
            "Enter a name between 1 and 60 characters.",
        ));
    }
    Ok(())
}

fn load(data: &[u8]) -> AppResult<Vec<SavedCommand>> {
    let read_error =
        |e: String| AppError::storage(preserved(&format!("Could not read commands.json: {e}.")));
    let value: Value = serde_json::from_slice(data).map_err(|e| read_error(e.to_string()))?;
    let found = value
        .get("schemaVersion")
        .and_then(Value::as_u64)
        .filter(|&v| v >= 1)
        .ok_or_else(|| read_error("schemaVersion is missing or invalid".into()))?;
    if found > u64::from(SCHEMA_VERSION) {
        return Err(AppError::storage(format!(
            "commands.json was created by a newer version of OLUZA Shell (schema version {found}). The file has been preserved and will not be changed; update OLUZA Shell to edit your commands."
        )));
    }
    let file: CommandsFile =
        serde_json::from_value(value).map_err(|e| read_error(e.to_string()))?;
    let mut ids = HashSet::new();
    if file
        .commands
        .iter()
        .any(|c| !valid_project_id(&c.id) || !ids.insert(c.id.to_ascii_lowercase()))
    {
        return Err(AppError::storage(preserved(
            "commands.json contains invalid or duplicate IDs.",
        )));
    }
    // One edited by hand must still be a single line: it is typed at a prompt.
    if file
        .commands
        .iter()
        .any(|c| check_name(&c.name).is_err() || check_line(&c.command).is_err())
    {
        return Err(AppError::storage(preserved(
            "commands.json contains an invalid command.",
        )));
    }
    Ok(file.commands)
}

pub struct CommandStore {
    path: PathBuf,
    commands: Vec<SavedCommand>,
    /// Set when the file could not be used. The file is then never written.
    load_error: Option<String>,
}

impl CommandStore {
    pub fn open(path: PathBuf) -> Self {
        let (commands, load_error) = match fs::read(&path) {
            Ok(data) => match load(&data) {
                Ok(commands) => (commands, None),
                Err(error) => (Vec::new(), Some(error.message)),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Vec::new(), None),
            Err(e) => (
                Vec::new(),
                Some(preserved(&format!("Could not read commands.json: {e}."))),
            ),
        };
        Self {
            path,
            commands,
            load_error,
        }
    }

    /// The saved commands, or why the file could not be used.
    pub fn list(&self) -> AppResult<Vec<SavedCommand>> {
        match &self.load_error {
            Some(error) => Err(AppError::storage(error.clone())),
            None => Ok(self.commands.clone()),
        }
    }

    fn persist(&mut self, commands: Vec<SavedCommand>) -> AppResult<Vec<SavedCommand>> {
        if let Some(error) = &self.load_error {
            return Err(AppError::storage(error.clone()));
        }
        let failed = |e: String| AppError::storage(format!("Cannot save commands: {e}"));
        let data = serde_json::to_vec_pretty(&CommandsFile {
            schema_version: SCHEMA_VERSION,
            commands: commands.clone(),
        })
        .map_err(|e| failed(e.to_string()))?;
        write_atomic(&self.path, &data).map_err(|e| failed(e.to_string()))?;
        self.commands = commands;
        Ok(self.commands.clone())
    }

    /// Adds a command (one with no ID) or replaces the one with its ID. The
    /// caller has checked that its project exists.
    pub fn save(&mut self, mut command: SavedCommand) -> AppResult<Vec<SavedCommand>> {
        command.name = command.name.trim().into();
        command.command = command.command.trim().into();
        check_name(&command.name)?;
        check_line(&command.command)?;
        let mut commands = self.commands.clone();
        if command.id.is_empty() {
            if commands.len() >= MAX_COMMANDS {
                return Err(AppError::invalid("There is a limit of 500 saved commands."));
            }
            command.id = uuid::Uuid::new_v4().to_string();
            commands.push(command);
        } else {
            let existing = commands
                .iter_mut()
                .find(|c| c.id == command.id)
                .ok_or_else(|| AppError::not_found("This command no longer exists."))?;
            *existing = command;
        }
        self.persist(commands)
    }

    pub fn remove(&mut self, id: &str) -> AppResult<Vec<SavedCommand>> {
        if !self.commands.iter().any(|c| c.id == id) {
            return Err(AppError::not_found("This command no longer exists."));
        }
        let commands = self
            .commands
            .iter()
            .filter(|c| c.id != id)
            .cloned()
            .collect();
        self.persist(commands)
    }

    /// The project was removed: its commands stay, and belong to none.
    pub fn release_project(&mut self, project_id: &str) -> AppResult<()> {
        let mut commands = self.commands.clone();
        let mut changed = false;
        for command in &mut commands {
            if command.project_id.as_deref() == Some(project_id) {
                command.project_id = None;
                changed = true;
            }
        }
        if changed {
            self.persist(commands)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);
    impl Folder {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("oluza-saved-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn file(&self) -> PathBuf {
            self.0.join("commands.json")
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn command(name: &str, line: &str, project_id: Option<&str>) -> SavedCommand {
        SavedCommand {
            id: String::new(),
            name: name.into(),
            command: line.into(),
            project_id: project_id.map(Into::into),
        }
    }

    #[test]
    fn commands_are_added_changed_removed_and_read_back() {
        let folder = Folder::new();
        let mut store = CommandStore::open(folder.file());
        let all = store
            .save(command(
                " Serve ",
                " npm run dev -- --port {port=3000} ",
                None,
            ))
            .unwrap();
        assert_eq!(all[0].name, "Serve");
        assert_eq!(all[0].command, "npm run dev -- --port {port=3000}");
        let mut changed = all[0].clone();
        changed.name = "Serve the site".into();
        store.save(changed.clone()).unwrap();
        store
            .save(command("Logs", "docker logs web", None))
            .unwrap();

        let mut store = CommandStore::open(folder.file());
        let all = store.list().unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0], changed);
        assert_eq!(store.remove(&changed.id).unwrap().len(), 1);
        assert!(store.remove(&changed.id).is_err());
        assert!(store.save(changed).is_err(), "it is gone");
    }

    #[test]
    fn a_command_is_one_line_with_a_name() {
        let folder = Folder::new();
        let mut store = CommandStore::open(folder.file());
        for (name, line) in [
            ("", "ls"),
            ("a\u{7}b", "ls"),
            ("ok", " "),
            ("ok", "ls\r\nrm x"),
            ("ok", "echo \u{1b}[31m"),
        ] {
            assert!(store.save(command(name, line, None)).is_err(), "{line:?}");
        }
        assert!(store.save(command(&"x".repeat(61), "ls", None)).is_err());
        assert!(store
            .save(command("long", &"x".repeat(MAX_COMMAND_BYTES + 1), None))
            .is_err());
        assert!(!folder.file().exists());
    }

    #[test]
    fn a_removed_project_leaves_its_commands() {
        let folder = Folder::new();
        let mut store = CommandStore::open(folder.file());
        store.save(command("One", "a", Some("p1"))).unwrap();
        store.save(command("Two", "b", Some("p2"))).unwrap();
        store.release_project("p1").unwrap();
        let all = CommandStore::open(folder.file()).list().unwrap();
        assert_eq!(all[0].project_id, None);
        assert_eq!(all[1].project_id.as_deref(), Some("p2"));
    }

    #[test]
    fn a_file_that_cannot_be_used_is_reported_and_never_written() {
        let line = |command: &str| {
            format!(
                r#"{{"schemaVersion":1,"commands":[{{"id":"{}","name":"x","command":"{command}"}}]}}"#,
                uuid::Uuid::new_v4()
            )
        };
        for text in [
            "{".to_string(),
            r#"{"commands":[]}"#.into(),
            r#"{"schemaVersion":2,"commands":[]}"#.into(),
            r#"{"schemaVersion":1,"commands":[{"id":"x","name":"a","command":"b"}]}"#.into(),
            line(r"ls\rrm x"),
        ] {
            let folder = Folder::new();
            fs::write(folder.file(), &text).unwrap();
            let mut store = CommandStore::open(folder.file());
            assert!(store.list().is_err(), "{text}");
            assert!(store.save(command("a", "b", None)).is_err());
            assert_eq!(fs::read_to_string(folder.file()).unwrap(), text);
        }
    }

    #[test]
    fn a_version_1_file_loads() {
        let folder = Folder::new();
        fs::write(
            folder.file(),
            r#"{"schemaVersion":1,"commands":[{"id":"6f1c2a3e-8b44-4c55-9d66-0a1b2c3d4e5f","name":"Test","command":"npm test","projectId":"7f1c2a3e-8b44-4c55-9d66-0a1b2c3d4e5f"}]}"#,
        )
        .unwrap();
        let all = CommandStore::open(folder.file()).list().unwrap();
        assert_eq!(all[0].command, "npm test");
        assert!(all[0].project_id.is_some());
    }
}
