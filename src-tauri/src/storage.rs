use crate::{
    error::{AppError, AppResult},
    models::Project,
};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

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
        if store.path.exists() {
            match fs::read(&store.path).map_err(|e| e.to_string()).and_then(|data| {
                serde_json::from_slice::<Vec<Project>>(&data).map_err(|e| e.to_string())
            }) {
                Ok(projects) => {
                    let mut ids = std::collections::HashSet::new();
                    if projects.iter().any(|p| uuid::Uuid::parse_str(&p.id).is_err() || !ids.insert(p.id.clone())) {
                        store.load_error = Some("projects.json contains invalid or duplicate IDs. The file has been preserved; repair it and restart the app.".into());
                    } else {
                        // A saved folder may be temporarily unavailable. Keep its definition.
                        store.projects = projects;
                    }
                }
                Err(error) => store.load_error = Some(format!("Could not read projects.json: {error}. The file has been preserved; repair it and restart the app.")),
            }
        }
        Ok(store)
    }

    fn persist(&self, projects: &[Project]) -> AppResult<()> {
        if let Some(error) = &self.load_error {
            return Err(AppError::storage(error.clone()));
        }
        let data =
            serde_json::to_vec_pretty(projects).map_err(|e| AppError::storage(e.to_string()))?;
        let temp = self.path.with_extension("json.tmp");
        let mut file = fs::File::create(&temp)
            .map_err(|e| AppError::storage(format!("Cannot save projects: {e}")))?;
        file.write_all(&data)
            .and_then(|_| file.sync_all())
            .map_err(|e| AppError::storage(e.to_string()))?;
        drop(file);
        // Rust's Windows rename uses MoveFileExW(REPLACE_EXISTING).
        fs::rename(&temp, &self.path)
            .map_err(|e| AppError::storage(format!("Cannot replace projects.json: {e}")))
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
mod tests {
    use super::*;
    use crate::models::{Restart, Shell};

    #[test]
    fn a_0_1_2_projects_file_loads_with_restart_defaulting_to_never() {
        let root = std::env::temp_dir().join(format!("oluza-legacy-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("app")).unwrap();
        let file = root.join("projects.json");
        let id = uuid::Uuid::new_v4();
        // Exactly the shape 0.1.2 wrote: no "restart" field.
        fs::write(
            &file,
            format!(
                r#"[
  {{
    "id": "{id}",
    "name": "Old project",
    "directory": {directory},
    "command": "npm run dev",
    "shell": "powershell"
  }}
]"#,
                directory = serde_json::to_string(&root.join("app").to_string_lossy()).unwrap()
            ),
        )
        .unwrap();
        let mut store = ProjectStore::open(file.clone()).unwrap();
        assert_eq!(store.load_error, None);
        assert_eq!(store.projects.len(), 1);
        assert_eq!(store.projects[0].restart, Restart::Never);
        // Saving writes the new field, and a 0.2 file reads back.
        let mut project = store.projects[0].clone();
        project.restart = Restart::OnFailure;
        store.save(project).unwrap();
        assert!(fs::read_to_string(&file)
            .unwrap()
            .contains(r#""restart": "on-failure""#));
        let reopened = ProjectStore::open(file.clone()).unwrap();
        assert_eq!(reopened.projects[0].restart, Restart::OnFailure);
        // Unknown fields are still rejected.
        fs::write(
            &file,
            format!(
                r#"[{{"id":"{id}","name":"x","directory":"C:\\","command":"x","shell":"cmd","surprise":1}}]"#
            ),
        )
        .unwrap();
        assert!(ProjectStore::open(file).unwrap().load_error.is_some());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn projects_survive_reopen_and_remove_never_deletes_directory() {
        let root = std::env::temp_dir().join(format!("oluza-store-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("project")).unwrap();
        fs::write(root.join("project/keep.txt"), "keep").unwrap();
        let file = root.join("data/projects.json");
        let project = Project {
            id: uuid::Uuid::new_v4().to_string(),
            name: " Example ".into(),
            directory: root.join("project").to_string_lossy().into(),
            command: "echo hello".into(),
            shell: Shell::Cmd,
            restart: Restart::Never,
        };
        let mut store = ProjectStore::open(file.clone()).unwrap();
        store.save(project.clone()).unwrap();
        let mut reopened = ProjectStore::open(file).unwrap();
        assert_eq!(reopened.projects[0].name, "Example");
        reopened.remove(&project.id).unwrap();
        assert!(root.join("project/keep.txt").is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn corrupt_storage_is_preserved_and_writes_are_blocked() {
        let root = std::env::temp_dir().join(format!("oluza-corrupt-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let file = root.join("projects.json");
        fs::write(&file, "broken json").unwrap();
        let store = ProjectStore::open(file.clone()).unwrap();
        assert!(store.load_error.is_some());
        assert!(store.persist(&[]).is_err());
        assert_eq!(fs::read_to_string(file).unwrap(), "broken json");
        fs::remove_dir_all(root).unwrap();
    }
}
