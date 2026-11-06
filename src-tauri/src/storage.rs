//! `projects.json`: the user's project definitions.
//!
//! Version 1 (0.2.0 and older) is a bare array of projects. Version 2 wraps it as
//! `{ "schemaVersion": 2, "projects": [...] }`. Version 3 (0.3.0) adds shell ids
//! beyond the two that existed. An older file is upgraded on load
//! after a copy is kept as `projects.v<N>.bak.json`; each release that changes the
//! shape adds one step to [`migrate`]. A file from a newer app is preserved and
//! never written, like a corrupt one.
use crate::{
    error::{AppError, AppResult},
    models::Project,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

/// The `projects.json` schema this version reads and writes.
pub const SCHEMA_VERSION: u32 = 3;

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProjectsFile {
    schema_version: u32,
    projects: Vec<Project>,
}

/// One migration step: the raw JSON of version `from` to version `from + 1`.
fn migrate(from: u32, value: Value) -> Result<Value, String> {
    match from {
        1 => Ok(json!({ "schemaVersion": 2, "projects": value })),
        // "powershell" and "cmd" are valid shell ids, so only the number changes.
        2 => Ok(json!({ "schemaVersion": 3, "projects": value["projects"] })),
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
    /// The version the file was written in, when older than [`SCHEMA_VERSION`].
    upgrade_from: Option<u32>,
}

pub(crate) fn preserved(reason: &str) -> String {
    format!("{reason} The file has been preserved; repair it and restart the app.")
}

fn load(data: &[u8]) -> Result<Loaded, String> {
    let read_error = |e: String| preserved(&format!("Could not read projects.json: {e}."));
    let mut value: Value = serde_json::from_slice(data).map_err(|e| read_error(e.to_string()))?;
    let found = schema_version(&value).map_err(read_error)?;
    if found > SCHEMA_VERSION {
        return Err(format!(
            "projects.json was created by a newer version of OLUZA Shell (schema version {found}). The file has been preserved and will not be changed; update OLUZA Shell to edit your projects."
        ));
    }
    for version in found..SCHEMA_VERSION {
        value = migrate(version, value).map_err(read_error)?;
    }
    let file: ProjectsFile =
        serde_json::from_value(value).map_err(|e| read_error(e.to_string()))?;
    let mut ids = std::collections::HashSet::new();
    if file
        .projects
        .iter()
        .any(|p| uuid::Uuid::parse_str(&p.id).is_err() || !ids.insert(p.id.clone()))
    {
        return Err(preserved(
            "projects.json contains invalid or duplicate IDs.",
        ));
    }
    Ok(Loaded {
        // A saved folder may be temporarily unavailable. Keep its definition.
        projects: file.projects,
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
    pub load_error: Option<String>,
}

pub fn validate_project(project: &Project) -> AppResult<()> {
    if uuid::Uuid::parse_str(&project.id).is_err() {
        return Err(AppError::invalid("Invalid project ID."));
    }
    let name = project.name.trim();
    if name.is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control) {
        return Err(AppError::invalid(
            "Enter a project name between 1 and 100 characters.",
        ));
    }
    if project.command.trim().is_empty()
        || project.command.len() > 8192
        || project.command.contains('\0')
    {
        return Err(AppError::invalid(
            "Enter a launch command of up to 8,192 bytes.",
        ));
    }
    let path = Path::new(&project.directory);
    if !path.is_absolute() || !path.is_dir() {
        return Err(AppError::invalid(
            "Project directory must be an existing absolute folder path.",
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
            load_error: None,
        };
        if !store.path.exists() {
            return Ok(store);
        }
        let loaded = fs::read(&store.path)
            .map_err(|e| preserved(&format!("Could not read projects.json: {e}.")))
            .and_then(|data| load(&data).map(|loaded| (data, loaded)));
        match loaded {
            Ok((data, loaded)) => {
                store.projects = loaded.projects;
                if let Some(version) = loaded.upgrade_from {
                    store.upgrade(version, &data);
                }
            }
            Err(error) => {
                // The text can quote the file; only that it was refused is logged.
                tracing::warn!("projects.json was preserved and writes are blocked");
                store.load_error = Some(error);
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
        match self.persist(&self.projects) {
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

    fn persist(&self, projects: &[Project]) -> AppResult<()> {
        if let Some(error) = &self.load_error {
            return Err(AppError::storage(error.clone()));
        }
        let file = ProjectsFile {
            schema_version: SCHEMA_VERSION,
            projects: projects.to_vec(),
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
        validate_project(&project)?;
        let mut updated = self.projects.clone();
        if let Some(existing) = updated.iter_mut().find(|p| p.id == project.id) {
            *existing = project;
        } else {
            updated.push(project);
        }
        self.persist(&updated)?;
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
        self.persist(&updated)?;
        self.projects = updated;
        Ok(self.projects.clone())
    }
}

#[cfg(test)]
mod tests;
