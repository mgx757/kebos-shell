//! Application state and the work behind each Tauri command. Nothing here uses
//! Tauri types, so every command's error paths can be tested directly.
use crate::{
    engine::{Engine, EventSink},
    error::{AppError, AppResult, ErrorCode},
    logs::{LogContents, LogStore, RunLogInfo},
    models::{
        AppInfo, Bootstrap, OutputSnapshot, Permission, Project, ResourceSnapshot, Restart,
        SessionInfo, SessionStatus, Shell,
    },
    restart::{Host, Policy, Supervisor},
    security,
    storage::{self, ProjectStore},
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
};

pub struct AppState {
    pub engine: Arc<Engine>,
    store: Mutex<ProjectStore>,
    logs: Arc<LogStore>,
    supervisor: Arc<Supervisor>,
    pub resources: Arc<Mutex<ResourceSnapshot>>,
    project_ops: Mutex<()>,
    home: String,
}

impl AppState {
    /// Opens the data folder and wires the engine, log store and restart supervisor.
    pub fn open(data: &Path, home: String, sink: EventSink) -> AppResult<Arc<Self>> {
        // Before any run can start: whatever is unfinished on disk is from a
        // previous app instance that died.
        let logs = Arc::new(LogStore::new(data.join("logs")));
        logs.recover_and_prune();
        let engine = Engine::with_logs(sink, logs.clone());
        let store = ProjectStore::open(data.join("projects.json"))?;
        let supervisor = Supervisor::install(&engine, Policy::default());
        let state = Arc::new(Self {
            engine,
            store: Mutex::new(store),
            logs,
            supervisor: supervisor.clone(),
            resources: Arc::new(Mutex::new(ResourceSnapshot::default())),
            project_ops: Mutex::new(()),
            home,
        });
        supervisor.attach_host(Arc::new(AppHost(Arc::downgrade(&state))));
        Ok(state)
    }

    pub fn bootstrap(&self) -> Bootstrap {
        let store = self.store.lock().unwrap();
        Bootstrap {
            info: AppInfo {
                version: env!("CARGO_PKG_VERSION").into(),
                storage_path: store.path.to_string_lossy().into(),
                home_directory: self.home.clone(),
                elevated: security::is_elevated(),
                platform: "Windows / ConPTY".into(),
                storage_error: store.load_error.clone(),
            },
            projects: store.projects.clone(),
            sessions: self.engine.list(),
            resources: self.resources.lock().unwrap().clone(),
        }
    }

    pub fn create_session(
        &self,
        shell: Shell,
        permission: &str,
        directory: Option<String>,
    ) -> AppResult<SessionInfo> {
        let directory = directory.unwrap_or_else(|| self.home.clone());
        if security::check_permission(permission)? == Permission::Administrator {
            #[cfg(windows)]
            return self.engine.spawn_elevated(shell, &directory);
            #[cfg(not(windows))]
            return Err(AppError::new(
                ErrorCode::PermissionUnavailable,
                "Administrator sessions require Windows.",
            ));
        }
        self.engine.spawn(shell, &directory, None, None, None)
    }

    pub fn close_session(&self, id: &str) -> AppResult<()> {
        if self
            .engine
            .list()
            .iter()
            .any(|s| s.id == id && s.project_id.is_some())
        {
            return Err(AppError::invalid("Use project controls to stop a project."));
        }
        self.engine.close(id)
    }

    pub fn write_terminal(&self, id: &str, data: &str) -> AppResult<()> {
        self.engine.write(id, data)
    }

    pub fn resize_terminal(&self, id: &str, cols: u16, rows: u16) -> AppResult<()> {
        self.engine.resize(id, cols, rows)
    }

    pub fn get_output(&self, id: &str) -> AppResult<OutputSnapshot> {
        self.engine.output(id)
    }

    fn sessions_of(&self, project_id: &str) -> Vec<SessionInfo> {
        self.engine
            .list()
            .into_iter()
            .filter(|s| s.project_id.as_deref() == Some(project_id))
            .collect()
    }

    pub fn save_project(&self, project: Project) -> AppResult<Vec<Project>> {
        let _operation = self.project_ops.lock().unwrap();
        if self
            .sessions_of(&project.id)
            .iter()
            .any(|s| s.status == SessionStatus::Running)
        {
            return Err(AppError::new(
                ErrorCode::MustStopFirst,
                "Stop the project before editing its launch settings.",
            ));
        }
        self.supervisor.cancel(&project.id);
        self.store.lock().unwrap().save(project)
    }

    pub fn remove_project(&self, id: &str) -> AppResult<Vec<Project>> {
        let _operation = self.project_ops.lock().unwrap();
        let sessions = self.sessions_of(id);
        if sessions.iter().any(|s| s.status == SessionStatus::Running) {
            return Err(AppError::new(
                ErrorCode::MustStopFirst,
                "Stop the project before removing it.",
            ));
        }
        self.supervisor.cancel(id);
        let projects = self.store.lock().unwrap().remove(id)?;
        for session in sessions {
            let _ = self.engine.close(&session.id);
        }
        // The project is already gone from projects.json, so a log folder that cannot
        // be deleted is reported rather than failing the removal.
        if let Err(error) = self.logs.remove_project(id) {
            eprintln!("{error}");
        }
        Ok(projects)
    }

    pub fn list_project_logs(&self, project_id: &str) -> AppResult<Vec<RunLogInfo>> {
        self.logs.list(project_id)
    }

    pub fn read_project_log(&self, project_id: &str, log_id: &str) -> AppResult<LogContents> {
        self.logs.read(project_id, log_id)
    }

    /// The project's own log folder, for Explorer to open.
    pub fn project_log_folder(&self, project_id: &str) -> AppResult<PathBuf> {
        self.logs.folder(project_id)
    }

    fn start_project_locked(&self, id: &str) -> AppResult<SessionInfo> {
        let project = self
            .store
            .lock()
            .unwrap()
            .projects
            .iter()
            .find(|p| p.id == id)
            .cloned()
            .ok_or_else(|| AppError::not_found("Project not found."))?;
        storage::validate_project(&project)?;
        let old = self.sessions_of(id);
        if old.iter().any(|s| s.status == SessionStatus::Running) {
            return Err(AppError::new(
                ErrorCode::AlreadyRunning,
                "This project is already running.",
            ));
        }
        // Spawn before removing the previous run so failed launches preserve its logs.
        let session = self.engine.spawn(
            project.shell,
            &project.directory,
            Some(&project.command),
            Some(project.id),
            Some(project.name),
        )?;
        for previous in old {
            let _ = self.engine.close(&previous.id);
        }
        Ok(session)
    }

    pub fn start_project(&self, id: &str) -> AppResult<SessionInfo> {
        let _operation = self.project_ops.lock().unwrap();
        self.supervisor.cancel(id);
        self.start_project_locked(id)
    }

    pub fn stop_project(&self, id: &str) -> AppResult<()> {
        let _operation = self.project_ops.lock().unwrap();
        // Stop also cancels a restart that is waiting for its backoff to pass.
        self.supervisor.cancel(id);
        let session = self
            .sessions_of(id)
            .into_iter()
            .find(|s| s.status == SessionStatus::Running);
        if let Some(session) = session {
            self.engine.stop(&session.id)?;
        }
        Ok(())
    }

    pub fn restart_project(&self, id: &str) -> AppResult<SessionInfo> {
        let _operation = self.project_ops.lock().unwrap();
        self.supervisor.cancel(id);
        for previous in self.sessions_of(id) {
            self.engine.close(&previous.id)?;
        }
        self.start_project_locked(id)
    }
}

/// Lets the restart supervisor start projects the same way the Start button does.
struct AppHost(Weak<AppState>);

impl Host for AppHost {
    fn restart_setting(&self, project_id: &str) -> Option<Restart> {
        let state = self.0.upgrade()?;
        let store = state.store.lock().unwrap();
        store
            .projects
            .iter()
            .find(|p| p.id == project_id)
            .map(|p| p.restart)
    }

    fn start_if(
        &self,
        project_id: &str,
        wanted: &dyn Fn() -> bool,
    ) -> AppResult<Option<SessionInfo>> {
        let Some(state) = self.0.upgrade() else {
            return Ok(None);
        };
        let _operation = state.project_ops.lock().unwrap();
        if !wanted() {
            return Ok(None);
        }
        state.start_project_locked(project_id).map(Some)
    }
}

#[cfg(all(test, windows))]
mod tests;
