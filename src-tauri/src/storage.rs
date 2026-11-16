//! `projects.json`: the user's project definitions.
//!
//! Version 1 (0.2.0 and older) is a bare array of projects. Version 2 wraps it as
//! `{ "schemaVersion": 2, "projects": [...] }`. Version 3 (0.3.0) adds shell ids
//! beyond the two that existed, and each project's `env` and `loadProfile`. Version 4
//! (0.4.0) adds the alert rules. Version 5 (1.2.0) adds `stacks`. An older file
//! is upgraded on load
//! after a copy is kept as `projects.v<N>.bak.json`; each release that changes the
//! shape adds one step to [`migrate`]. A file from a newer app is preserved and
//! never written, like a corrupt one.
use crate::{
    error::{AppError, AppResult},
    logs::valid_project_id,
    models::{EnvVar, Project, Stack, WaitFor},
    security::has_traversal,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

/// The `projects.json` schema this version reads and writes.
pub const SCHEMA_VERSION: u32 = 5;

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProjectsFile {
    schema_version: u32,
    projects: Vec<Project>,
    #[serde(default)]
    stacks: Vec<Stack>,
}

/// The file's projects as version `version`, with `fields` set on each. An entry
/// that isn't an object is left for the deserializer to refuse: indexing it would
/// panic, and the file is the user's to repair.
fn with_fields(value: &Value, version: u32, fields: &[(&str, Value)]) -> Value {
    let mut projects = value["projects"].clone();
    let objects = projects.as_array_mut().into_iter().flatten();
    for project in objects.filter_map(Value::as_object_mut) {
        for (name, field) in fields {
            project.insert((*name).into(), field.clone());
        }
    }
    json!({ "schemaVersion": version, "projects": projects })
}

/// One migration step: the raw JSON of version `from` to version `from + 1`.
fn migrate(from: u32, value: Value) -> Result<Value, String> {
    match from {
        1 => Ok(json!({ "schemaVersion": 2, "projects": value })),
        // "powershell" and "cmd" are valid shell ids, so those stay as they are.
        2 => Ok(with_fields(
            &value,
            3,
            &[("env", json!([])), ("loadProfile", json!(false))],
        )),
        // Alert rules: crashes on, the resource rules off.
        3 => Ok(with_fields(
            &value,
            4,
            &[
                ("alertOnCrash", json!(true)),
                ("alertCpuPercent", Value::Null),
                ("alertMemoryMb", Value::Null),
            ],
        )),
        // Stacks: none yet.
        4 => Ok(json!({
            "schemaVersion": 5,
            "projects": value["projects"].clone(),
            "stacks": [],
        })),
        _ => Err(format!("no upgrade from schema version {from}")),
    }
}

/// The schema version of a parsed file. Version 1 has no field of its own.
fn schema_version(value: &Value) -> Result<u32, String> {
    match value {
        Value::Array(_) => Ok(1),
        Value::Object(fields) => fields
            .get("schemaVersion")
            .and_then(Value::as_u64)
            .and_then(|version| u32::try_from(version).ok())
            .filter(|&version| version >= 2)
            .ok_or_else(|| "schemaVersion is missing or invalid".into()),
        _ => Err("expected a list of projects".into()),
    }
}

/// What `load` found in an existing file.
struct Loaded {
    projects: Vec<Project>,
    stacks: Vec<Stack>,
    /// The version the file was written in, when older than [`SCHEMA_VERSION`].
    upgrade_from: Option<u32>,
}

pub(crate) fn preserved(reason: &str) -> String {
    format!("{reason} The file has been preserved; repair it and restart the app.")
}

fn load(data: &[u8]) -> AppResult<Loaded> {
    let read_error =
        |e: String| AppError::storage(preserved(&format!("Could not read projects.json: {e}.")));
    let mut value: Value = serde_json::from_slice(data).map_err(|e| read_error(e.to_string()))?;
    let found = schema_version(&value).map_err(read_error)?;
    if found > SCHEMA_VERSION {
        return Err(AppError::storage(format!(
            "projects.json was created by a newer version of OLUZA Shell (schema version {found}). The file has been preserved and will not be changed; update OLUZA Shell to edit your projects."
        )));
    }
    for version in found..SCHEMA_VERSION {
        value = migrate(version, value).map_err(read_error)?;
    }
    let mut file: ProjectsFile =
        serde_json::from_value(value).map_err(|e| read_error(e.to_string()))?;
    if file
        .projects
        .iter()
        .flat_map(|p| &p.env)
        .any(|v| v.secret && v.value.is_some())
    {
        // Named without the value: the text of this error is shown and logged.
        return Err(AppError::storage(preserved(
            "projects.json contains the value of a secret variable.",
        )));
    }
    // IDs are lowercase. One written in capitals (by hand, or saved before
    // 1.11) is lowercased here: Windows folders and Credential Manager ignore
    // case, so `ABC…` and `abc…` would share a log folder and secrets. Two IDs
    // that differ only in case then fail as duplicates.
    for project in &mut file.projects {
        project.id.make_ascii_lowercase();
    }
    for stack in &mut file.stacks {
        stack.id.make_ascii_lowercase();
        for member in &mut stack.members {
            member.project_id.make_ascii_lowercase();
        }
    }
    let mut ids = std::collections::HashSet::new();
    if file
        .projects
        .iter()
        .any(|p| !valid_project_id(&p.id) || !ids.insert(p.id.clone()))
    {
        return Err(AppError::storage(preserved(
            "projects.json contains invalid or duplicate IDs.",
        )));
    }
    // A member whose project is gone (an edit by hand) is dropped, not refused.
    for stack in &mut file.stacks {
        stack
            .members
            .retain(|m| file.projects.iter().any(|p| p.id == m.project_id));
    }
    let mut stack_ids = std::collections::HashSet::new();
    if file
        .stacks
        .iter()
        .any(|s| validate_stack_shape(s).is_err() || !stack_ids.insert(s.id.clone()))
    {
        return Err(AppError::storage(preserved(
            "projects.json contains an invalid stack.",
        )));
    }
    Ok(Loaded {
        // A saved folder may be temporarily unavailable. Keep its definition.
        projects: file.projects,
        stacks: file.stacks,
        upgrade_from: (found < SCHEMA_VERSION).then_some(found),
    })
}

/// Writes through a temporary file and a rename, so a crash leaves the old file.
pub(crate) fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let temp = path.with_extension("json.tmp");
    let mut file = fs::File::create(&temp)?;
    file.write_all(data).and_then(|_| file.sync_all())?;
    drop(file);
    // Rust's Windows rename uses MoveFileExW(REPLACE_EXISTING).
    fs::rename(&temp, path)
}

pub struct ProjectStore {
    pub path: PathBuf,
    pub projects: Vec<Project>,
    pub stacks: Vec<Stack>,
    pub load_error: Option<String>,
}

/// Names the app needs for itself; the first three are in every shell's
/// environment and the last marks a WSL session's processes.
const RESERVED_NAMES: [&str; 4] = ["TERM", "COLORTERM", "OLUZA_SHELL", "OLUZA_SESSION"];
const MAX_VARIABLES: usize = 100;
const MAX_VALUE_BYTES: usize = 32 * 1024;

fn valid_variable_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn validate_environment(env: &[EnvVar]) -> AppResult<()> {
    if env.len() > MAX_VARIABLES {
        return Err(AppError::invalid(
            "A project can have at most 100 variables.",
        ));
    }
    let mut names = std::collections::HashSet::new();
    for variable in env {
        let name = &variable.name;
        if !valid_variable_name(name) {
            return Err(AppError::invalid(format!(
                "\"{name}\" is not a valid variable name. Use letters, digits and underscores, and don't start with a digit."
            )));
        }
        if !names.insert(name.to_ascii_uppercase()) {
            return Err(AppError::invalid(format!(
                "The variable {name} is listed twice."
            )));
        }
        if RESERVED_NAMES
            .iter()
            .any(|reserved| reserved.eq_ignore_ascii_case(name))
        {
            return Err(AppError::invalid(format!(
                "{name} is set by OLUZA Shell and can't be changed."
            )));
        }
        let value = variable.value.as_deref().unwrap_or_default();
        if value.len() > MAX_VALUE_BYTES {
            return Err(AppError::invalid(format!(
                "The value of {name} is over 32 KiB."
            )));
        }
        if value.contains('\0') {
            return Err(AppError::invalid(format!(
                "The value of {name} contains a null character."
            )));
        }
        if variable.secret && !variable.is_set && value.is_empty() {
            return Err(AppError::invalid(format!(
                "Enter a value for the secret {name}."
            )));
        }
    }
    Ok(())
}

/// The longest launch command: cmd.exe reads at most 8,191 characters.
pub const MAX_COMMAND_BYTES: usize = 8191;
const COMMAND_TOO_LONG: &str = "Enter a launch command of up to 8,191 bytes.";

/// [`validate_project`], plus the rules only a project being saved must meet,
/// so a project saved before them still starts.
pub fn validate_saved_project(project: &Project) -> AppResult<()> {
    validate_project(project)?;
    if project.command.len() > MAX_COMMAND_BYTES {
        return Err(AppError::invalid(COMMAND_TOO_LONG));
    }
    // An empty value reaches the program as no variable at all (cmd's
    // `if defined`, PowerShell's `Test-Path env:`).
    if let Some(empty) = project
        .env
        .iter()
        .find(|v| !v.secret && v.value.as_deref().unwrap_or_default().is_empty())
    {
        return Err(AppError::invalid(format!(
            "Enter a value for {}, or remove it: a variable with an empty value is not defined for the program.",
            empty.name
        )));
    }
    Ok(())
}

/// A saved ID: a UUID in lowercase (see the note in `load`).
fn valid_new_id(id: &str) -> bool {
    valid_project_id(id) && !id.bytes().any(|b| b.is_ascii_uppercase())
}

pub fn validate_project(project: &Project) -> AppResult<()> {
    if !valid_new_id(&project.id) {
        return Err(AppError::invalid("Invalid project ID."));
    }
    validate_environment(&project.env)?;
    if project
        .alert_cpu_percent
        .is_some_and(|v| !(1..=100).contains(&v))
    {
        return Err(AppError::invalid(
            "CPU alert must be between 1 and 100 percent.",
        ));
    }
    if project
        .alert_memory_mb
        .is_some_and(|v| !(1..=65_536).contains(&v))
    {
        return Err(AppError::invalid(
            "Memory alert must be between 1 and 65,536 MB.",
        ));
    }
    let name = project.name.trim();
    if name.is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control) {
        return Err(AppError::invalid(
            "Enter a project name between 1 and 100 characters.",
        ));
    }
    // 8,192 here, not MAX_COMMAND_BYTES: a project saved before 1.11 may hold
    // that many and must still start. Saving applies the lower limit.
    if project.command.trim().is_empty()
        || project.command.len() > MAX_COMMAND_BYTES + 1
        || project.command.contains('\0')
    {
        return Err(AppError::invalid(COMMAND_TOO_LONG));
    }
    let path = Path::new(&project.directory);
    if !path.is_absolute() || !path.is_dir() || has_traversal(&project.directory) {
        return Err(AppError::invalid(
            "Project directory must be an existing absolute folder path.",
        ));
    }
    Ok(())
}

pub const MAX_STACK_MEMBERS: usize = 32;
const MAX_STACK_TIMEOUT: u32 = 3600;

/// Everything about a stack that doesn't depend on the projects.
fn validate_stack_shape(stack: &Stack) -> AppResult<()> {
    if !valid_new_id(&stack.id) {
        return Err(AppError::invalid("Invalid stack ID."));
    }
    let name = stack.name.trim();
    if name.is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control) {
        return Err(AppError::invalid(
            "Enter a stack name between 1 and 100 characters.",
        ));
    }
    if stack.members.len() > MAX_STACK_MEMBERS {
        return Err(AppError::invalid("A stack can have at most 32 projects."));
    }
    let mut seen = std::collections::HashSet::new();
    for member in &stack.members {
        if !seen.insert(member.project_id.as_str()) {
            return Err(AppError::invalid("A project is in this stack twice."));
        }
        if !(1..=MAX_STACK_TIMEOUT).contains(&member.timeout_sec) {
            return Err(AppError::invalid(
                "A timeout must be between 1 and 3,600 seconds.",
            ));
        }
        if let WaitFor::Delay(seconds) = member.wait_for {
            if !(1..=WaitFor::MAX_DELAY).contains(&seconds) {
                return Err(AppError::invalid(
                    "A delay must be between 1 and 3,600 seconds.",
                ));
            }
        }
    }
    Ok(())
}

/// A stack as the editor saves it: at least one member, each an existing project.
pub fn validate_stack(stack: &Stack, projects: &[Project]) -> AppResult<()> {
    validate_stack_shape(stack)?;
    if stack.members.is_empty() {
        return Err(AppError::invalid("Add at least one project to the stack."));
    }
    if stack
        .members
        .iter()
        .any(|m| !projects.iter().any(|p| p.id == m.project_id))
    {
        return Err(AppError::not_found(
            "A project in this stack no longer exists.",
        ));
    }
    Ok(())
}

impl ProjectStore {
    pub fn open(path: PathBuf) -> AppResult<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                AppError::storage(format!("Cannot create application data folder: {e}"))
            })?;
        }
        let mut store = Self {
            path,
            projects: vec![],
            stacks: vec![],
            load_error: None,
        };
        if !store.path.exists() {
            return Ok(store);
        }
        let loaded = fs::read(&store.path)
            .map_err(|e| {
                AppError::storage(preserved(&format!("Could not read projects.json: {e}.")))
            })
            .and_then(|data| load(&data).map(|loaded| (data, loaded)));
        match loaded {
            Ok((data, loaded)) => {
                store.projects = loaded.projects;
                store.stacks = loaded.stacks;
                if let Some(version) = loaded.upgrade_from {
                    store.upgrade(version, &data);
                }
            }
            Err(error) => {
                // The text can quote the file; only that it was refused is logged.
                tracing::warn!("projects.json was preserved and writes are blocked");
                store.load_error = Some(error.message);
            }
        }
        Ok(store)
    }

    /// The copy of a version `version` file kept before it was first upgraded.
    pub fn backup_path(&self, version: u32) -> PathBuf {
        self.path
            .with_file_name(format!("projects.v{version}.bak.json"))
    }

    /// Keeps the original bytes as a backup (an existing backup is never
    /// replaced), then rewrites the file in the current version. Without a
    /// backup nothing is written and further writes are blocked.
    fn upgrade(&mut self, version: u32, original: &[u8]) {
        let backup = self.backup_path(version);
        let kept = match fs::File::create_new(&backup) {
            Ok(mut file) => file.write_all(original).and_then(|_| file.sync_all()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
            Err(e) => Err(e),
        };
        if let Err(error) = kept {
            tracing::warn!(from = version, "projects.json not upgraded: no backup");
            let _ = fs::remove_file(&backup);
            self.load_error = Some(preserved(&format!(
                "Could not back up projects.json before upgrading it: {error}."
            )));
            return;
        }
        // If this write fails the file stays in the old version and the next save
        // writes the new one.
        match self.persist(&self.projects, &self.stacks) {
            Ok(()) => tracing::info!(
                from = version,
                to = SCHEMA_VERSION,
                backup = format!("projects.v{version}.bak.json"),
                "projects.json upgraded"
            ),
            Err(error) => tracing::warn!(
                from = version,
                code = error.code.as_str(),
                "projects.json upgrade not written; kept in the old version"
            ),
        }
    }

    fn persist(&self, projects: &[Project], stacks: &[Stack]) -> AppResult<()> {
        if let Some(error) = &self.load_error {
            return Err(AppError::storage(error.clone()));
        }
        let file = ProjectsFile {
            schema_version: SCHEMA_VERSION,
            projects: projects.to_vec(),
            stacks: stacks.to_vec(),
        };
        let data =
            serde_json::to_vec_pretty(&file).map_err(|e| AppError::storage(e.to_string()))?;
        write_atomic(&self.path, &data)
            .map_err(|e| AppError::storage(format!("Cannot save projects: {e}")))
    }

    pub fn save(&mut self, mut project: Project) -> AppResult<Vec<Project>> {
        project.name = project.name.trim().into();
        project.directory = project.directory.trim().into();
        project.command = project.command.trim().into();
        validate_saved_project(&project)?;
        let mut updated = self.projects.clone();
        if let Some(existing) = updated.iter_mut().find(|p| p.id == project.id) {
            *existing = project;
        } else {
            updated.push(project);
        }
        self.persist(&updated, &self.stacks)?;
        self.projects = updated;
        Ok(self.projects.clone())
    }

    pub fn remove(&mut self, id: &str) -> AppResult<Vec<Project>> {
        if !self.projects.iter().any(|p| p.id == id) {
            return Err(AppError::not_found("Project not found."));
        }
        let updated: Vec<_> = self
            .projects
            .iter()
            .filter(|p| p.id != id)
            .cloned()
            .collect();
        // The project leaves every stack it was in.
        let mut stacks = self.stacks.clone();
        for stack in &mut stacks {
            stack.members.retain(|m| m.project_id != id);
        }
        self.persist(&updated, &stacks)?;
        self.projects = updated;
        self.stacks = stacks;
        Ok(self.projects.clone())
    }

    pub fn save_stack(&mut self, mut stack: Stack) -> AppResult<Vec<Stack>> {
        stack.name = stack.name.trim().into();
        validate_stack(&stack, &self.projects)?;
        let mut updated = self.stacks.clone();
        if let Some(existing) = updated.iter_mut().find(|s| s.id == stack.id) {
            *existing = stack;
        } else {
            updated.push(stack);
        }
        self.persist(&self.projects, &updated)?;
        self.stacks = updated;
        Ok(self.stacks.clone())
    }

    pub fn remove_stack(&mut self, id: &str) -> AppResult<Vec<Stack>> {
        if !self.stacks.iter().any(|s| s.id == id) {
            return Err(AppError::not_found("Stack not found."));
        }
        let updated: Vec<_> = self.stacks.iter().filter(|s| s.id != id).cloned().collect();
        self.persist(&self.projects, &updated)?;
        self.stacks = updated;
        Ok(self.stacks.clone())
    }
}

#[cfg(test)]
mod tests;
