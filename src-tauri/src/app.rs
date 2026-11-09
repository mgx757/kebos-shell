//! Application state and the work behind each Tauri command. Nothing here uses
//! Tauri types, so every command's error paths can be tested directly.
use crate::{
    alerts::{Alert, Alerts, Host as AlertsHost, ProjectRules},
    engine::{Engine, EngineEvent, EventSink, FrameSink, Integration, LaunchOptions, Notice},
    error::{AppError, AppResult, ErrorCode},
    i18n,
    logs::{LogContents, LogStore, RunLogInfo},
    models::{
        AppInfo, AttachedOutput, Bootstrap, EnvVar, Permission, Project, ResourceSnapshot, Restart,
        SessionInfo, SessionStatus, Shell,
    },
    ports,
    restart::{Host, Policy, Supervisor},
    secrets, security,
    session_layout::{Arrangement, LayoutFile, RestoredLayout},
    settings::{Settings, SettingsStore},
    ssh::{self, Host as SshHost, HostInput, HostStore},
    storage::{self, ProjectStore},
};
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock, Weak},
};

pub struct AppState {
    pub engine: Arc<Engine>,
    store: Mutex<ProjectStore>,
    settings: Mutex<SettingsStore>,
    hosts: Mutex<HostStore>,
    layout: Arc<LayoutFile>,
    logs: Arc<LogStore>,
    supervisor: Arc<Supervisor>,
    pub alerts: Arc<Alerts>,
    /// Shows a notification; set once the window system is up.
    notifier: OnceLock<Notifier>,
    pub resources: Arc<Mutex<ResourceSnapshot>>,
    /// The shell integration scripts, or `None` if they couldn't be written.
    integration: Option<Arc<Integration>>,
    diagnostics: PathBuf,
    /// One lock per project, taken around every Start, Stop, Restart, edit and
    /// removal of that project, and by the restart supervisor. Projects never
    /// wait for each other. Created on demand, removed with the project.
    project_locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// What each stack is doing.
    stack_runs: stacks::Runs,
    /// The kecode service.
    kecode: kecode::Service,
    /// This state, for the threads that run stacks.
    this: Weak<AppState>,
    home: String,
}

/// Writes the shell integration scripts. Without them sessions simply show no
/// command status.
fn install_integration(data: &Path) -> Option<Arc<Integration>> {
    match Integration::install(&data.join("shell-integration")) {
        Ok(integration) => Some(Arc::new(integration)),
        Err(error) => {
            tracing::warn!(error = %error.message, "shell integration not installed");
            None
        }
    }
}

impl AppState {
    /// Opens the data folder and wires the engine, log store and restart supervisor.
    pub fn open(data: &Path, home: String, sink: EventSink) -> AppResult<Arc<Self>> {
        Self::open_with(data, home, sink, Policy::default())
    }

    pub(crate) fn open_with(
        data: &Path,
        home: String,
        sink: EventSink,
        policy: Policy,
    ) -> AppResult<Arc<Self>> {
        // Before any run can start: whatever is unfinished on disk is from a
        // previous app instance that died.
        let logs = Arc::new(LogStore::new(data.join("logs")));
        logs.recover_and_prune();
        let layout = LayoutFile::new(data.join("session-layout.json"));
        // A new name or folder is part of what a saved tab holds. Output isn't.
        let changes = layout.clone();
        let sink: EventSink = Arc::new(move |event| {
            if matches!(event, EngineEvent::Changed(_)) {
                changes.touch();
            }
            sink(event);
        });
        let engine = Engine::with_logs(sink, logs.clone());
        layout.attach(Arc::downgrade(&engine));
        let store = ProjectStore::open(data.join("projects.json"))?;
        let settings = SettingsStore::open(data.join("settings.json"));
        i18n::apply(settings.settings.language);
        let supervisor = Supervisor::install(&engine, policy);
        let state = Arc::new_cyclic(|weak: &Weak<AppState>| Self {
            alerts: Arc::new(Alerts::new(Arc::new(AlertHost(weak.clone())))),
            notifier: OnceLock::new(),
            engine,
            store: Mutex::new(store),
            settings: Mutex::new(settings),
            hosts: Mutex::new(HostStore::open(data.join("hosts.json"))),
            layout,
            logs,
            supervisor: supervisor.clone(),
            resources: Arc::new(Mutex::new(ResourceSnapshot::default())),
            integration: install_integration(data),
            diagnostics: data.join("diagnostics"),
            project_locks: Mutex::new(HashMap::new()),
            stack_runs: stacks::Runs::default(),
            kecode: kecode::Service::default(),
            this: weak.clone(),
            home,
        });
        supervisor.attach_host(Arc::new(AppHost(Arc::downgrade(&state))));
        let alerts = state.alerts.clone();
        let engine = Arc::downgrade(&state.engine);
        state.engine.add_exit_hook(Arc::new(move |event| {
            let shutting_down = engine
                .upgrade()
                .is_none_or(|e| e.shutting_down.load(std::sync::atomic::Ordering::SeqCst));
            alerts.on_exit(&event, shutting_down);
        }));
        Ok(state)
    }

    /// Where alert notifications go. Set once; later calls are ignored.
    pub fn attach_notifier(&self, notifier: Notifier) {
        let _ = self.notifier.set(notifier);
    }

    /// The lock that serializes operations on one project. Lock order: take it
    /// before anything inside the engine, never while holding an engine lock.
    pub(crate) fn project_lock(&self, project_id: &str) -> Arc<Mutex<()>> {
        self.project_locks
            .lock()
            .entry(project_id.to_string())
            .or_default()
            .clone()
    }

    pub fn bootstrap(&self) -> Bootstrap {
        let store = self.store.lock();
        Bootstrap {
            info: AppInfo {
                version: env!("CARGO_PKG_VERSION").into(),
                storage_path: store.path.to_string_lossy().into(),
                home_directory: self.home.clone(),
                elevated: security::is_elevated(),
                platform: "Windows / ConPTY".into(),
                storage_error: store.load_error.clone(),
                settings_error: self.settings.lock().load_error.clone(),
                language: i18n::current(),
            },
            projects: store.projects.clone(),
            stacks: store.stacks.clone(),
            stack_statuses: self.stack_runs.statuses(),
            sessions: self.engine.list(),
            resources: self.resources.lock().clone(),
            shells: self.engine.shells().entries(),
        }
    }

    /// The integration for a new interactive session, if tabs show command status.
    fn integration_for(&self, settings: &Settings) -> Option<Arc<Integration>> {
        self.integration.clone().filter(|_| settings.command_status)
    }

    pub fn get_settings(&self) -> Settings {
        self.settings.lock().settings.clone()
    }

    pub fn save_settings(&self, settings: Settings) -> AppResult<Settings> {
        let saved = self.settings.lock().save(settings)?;
        i18n::apply(saved.language);
        if !saved.restore_sessions {
            self.layout.discard();
        }
        Ok(saved)
    }

    pub fn rename_session(&self, id: &str, name: &str) -> AppResult<SessionInfo> {
        if self
            .engine
            .list()
            .iter()
            .any(|s| s.id == id && s.project_id.is_some())
        {
            return Err(AppError::invalid(
                "A project's session takes its name from the project.",
            ));
        }
        self.engine.rename(id, name)
    }

    /// The tabs and panels as the frontend has them now.
    pub fn update_session_layout(&self, arrangement: Arrangement) {
        if self.get_settings().restore_sessions {
            self.layout.set_arrangement(arrangement);
            self.layout.touch();
        }
    }

    /// The last write. Runs while the sessions are still open.
    pub fn save_layout_on_exit(&self) {
        self.layout.write(&self.engine.list());
        self.layout.freeze();
    }

    /// Recreates the saved tabs, each in its folder (home if that is gone). Only
    /// shells come back: projects never start by themselves, and administrator
    /// sessions are only counted.
    pub fn restore_sessions(&self) -> AppResult<RestoredLayout> {
        let settings = self.get_settings();
        let empty = RestoredLayout {
            panes: vec![None; 4],
            layout: 1,
            col_split: 500,
            row_split: 500,
            ..RestoredLayout::default()
        };
        if !settings.restore_sessions || !self.engine.list().is_empty() {
            return Ok(empty);
        }
        let Some(saved) = self.layout.read() else {
            return Ok(empty);
        };
        let options = LaunchOptions {
            load_profile: settings.load_powershell_profile,
            integration: self.integration_for(&settings),
            coloured_prompt: settings.coloured_prompt,
            ..LaunchOptions::default()
        };
        let mut restored = RestoredLayout {
            administrator_sessions: saved.administrator_sessions,
            ..empty
        };
        let mut ids = Vec::with_capacity(saved.tabs.len());
        for tab in saved.tabs {
            let usable = security::check_reported_folder(&tab.cwd).is_ok();
            let directory = if usable && Path::new(&tab.cwd).is_dir() {
                tab.cwd
            } else {
                self.home.clone()
            };
            // An SSH tab comes back not connected: nothing connects by itself.
            let result = match &tab.shell {
                Shell::Ssh(host) if self.hosts.lock().get(host).is_none() => {
                    Err(AppError::not_found("This SSH host no longer exists."))
                }
                #[cfg(windows)]
                Shell::Ssh(_) => {
                    self.engine
                        .spawn_disconnected(tab.shell.clone(), &directory, tab.name.clone())
                }
                _ => self.engine.spawn_with(
                    tab.shell,
                    &directory,
                    None,
                    None,
                    Some(tab.name),
                    &options,
                ),
            };
            match result {
                Ok(session) => {
                    ids.push(Some(session.id.clone()));
                    restored.sessions.push(session);
                }
                Err(error) => {
                    tracing::warn!(code = error.code.as_str(), "a saved tab was not restored");
                    ids.push(None);
                    restored.failed += 1;
                }
            }
        }
        restored.panes = saved
            .panes
            .iter()
            .map(|pane| pane.and_then(|index| ids.get(index).cloned().flatten()))
            .collect();
        restored.layout = saved.layout;
        restored.focused_pane = saved.focused_pane;
        restored.col_split = saved.col_split;
        restored.row_split = saved.row_split;
        Ok(restored)
    }

    /// Where a new session starts: the default folder if it exists, or home.
    fn new_session_directory(&self, settings: &Settings) -> String {
        let directory = &settings.default_directory;
        if !directory.is_empty()
            && Path::new(directory).is_dir()
            && !security::has_traversal(directory)
        {
            directory.clone()
        } else {
            self.home.clone()
        }
    }

    pub fn create_session(
        &self,
        shell: Shell,
        permission: &str,
        directory: Option<String>,
    ) -> AppResult<SessionInfo> {
        let settings = self.get_settings();
        if let Shell::Ssh(host) = &shell {
            if security::check_permission(permission)? == Permission::Administrator {
                return Err(AppError::new(
                    ErrorCode::PermissionUnavailable,
                    "SSH sessions can't run as administrator.",
                ));
            }
            return self.connect_host(host, None);
        }
        let directory = directory.unwrap_or_else(|| self.new_session_directory(&settings));
        let options = LaunchOptions {
            load_profile: settings.load_powershell_profile,
            integration: self.integration_for(&settings),
            coloured_prompt: settings.coloured_prompt,
            ..LaunchOptions::default()
        };
        if security::check_permission(permission)? == Permission::Administrator {
            #[cfg(windows)]
            return self.engine.spawn_elevated(shell, &directory, &options);
            #[cfg(not(windows))]
            return Err(AppError::new(
                ErrorCode::PermissionUnavailable,
                "Administrator sessions require Windows.",
            ));
        }
        self.engine
            .spawn_with(shell, &directory, None, None, None, &options)
    }

    pub fn list_hosts(&self) -> Vec<SshHost> {
        self.hosts.lock().list()
    }

    pub fn add_host(&self, input: HostInput) -> AppResult<Vec<SshHost>> {
        self.hosts.lock().add(input)
    }

    pub fn update_host(&self, host: SshHost) -> AppResult<Vec<SshHost>> {
        self.hosts.lock().update(host)
    }

    pub fn remove_host(&self, id: &str) -> AppResult<Vec<SshHost>> {
        self.hosts.lock().remove(id)
    }

    pub fn import_ssh_config(&self) -> AppResult<ssh::ConfigImport> {
        ssh::read_config(&self.home)
    }

    /// Adds the hosts the user ticked in the import preview. The first entry that
    /// can't be used stops the import with the reason.
    pub fn add_imported_hosts(&self, entries: Vec<ssh::ImportedHost>) -> AppResult<Vec<SshHost>> {
        let mut hosts = self.hosts.lock();
        for entry in &entries {
            hosts.add(ssh::entry_input(entry))?;
        }
        Ok(hosts.list())
    }

    pub fn host_public_key(&self, identity_file: &str) -> AppResult<String> {
        ssh::public_key(identity_file)
    }

    /// Starts `ssh.exe` for a host. `replace` is a disconnected session of the same
    /// host that this one takes over: it is closed once the new one runs.
    fn connect_host(&self, host_id: &str, replace: Option<&str>) -> AppResult<SessionInfo> {
        let host = self
            .hosts
            .lock()
            .get(host_id)
            .ok_or_else(|| AppError::not_found("This SSH host no longer exists."))?;
        let options = LaunchOptions {
            ssh: Some(crate::engine::SshLaunch {
                program: ssh::find_ssh()?,
                args: ssh::arguments(&host)?,
            }),
            ..LaunchOptions::default()
        };
        let directory = self.new_session_directory(&self.get_settings());
        let session = self.engine.spawn_with(
            Shell::Ssh(host.id.clone()),
            &directory,
            None,
            None,
            Some(host.name.clone()),
            &options,
        )?;
        if let Some(old) = replace {
            let _ = self.engine.close(old);
        }
        Ok(session)
    }

    /// Connects a disconnected or restored SSH session again. The new session
    /// takes the old one's place; the interface keeps the tab and its scrollback.
    pub fn reconnect_session(&self, id: &str) -> AppResult<SessionInfo> {
        let old = self
            .engine
            .list()
            .into_iter()
            .find(|s| s.id == id)
            .ok_or_else(|| AppError::not_found("This session no longer exists."))?;
        let Shell::Ssh(host) = &old.shell else {
            return Err(AppError::invalid("Only SSH sessions can be reconnected."));
        };
        if old.status == SessionStatus::Running {
            return Err(AppError::invalid("This session is still connected."));
        }
        self.connect_host(host, Some(id))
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

    pub fn set_focused_session(&self, id: Option<&str>) {
        self.engine.set_focused(id);
    }

    pub fn resize_terminal(&self, id: &str, cols: u16, rows: u16) -> AppResult<()> {
        self.engine.resize(id, cols, rows)
    }

    /// The session's history as one raw frame: an 8-byte little-endian sequence
    /// number, then the bytes.
    pub fn get_output(&self, id: &str) -> AppResult<Vec<u8>> {
        self.engine.output_frame(id)
    }

    pub fn attach_output(&self, id: &str, sink: FrameSink) -> AppResult<AttachedOutput> {
        self.engine.attach_output(id, sink)
    }

    pub fn detach_output(&self, id: &str, subscription: u64) -> AppResult<()> {
        self.engine.detach_output(id, subscription)
    }

    pub fn ack_output(&self, id: &str, seq: u64) -> AppResult<()> {
        self.engine.ack_output(id, seq)
    }

    fn sessions_of(&self, project_id: &str) -> Vec<SessionInfo> {
        self.engine
            .list()
            .into_iter()
            .filter(|s| s.project_id.as_deref() == Some(project_id))
            .collect()
    }

    pub fn save_project(&self, project: Project) -> AppResult<Vec<Project>> {
        if project.id == crate::kecode::SERVICE_ID {
            return Err(AppError::invalid("This project id is reserved."));
        }
        let lock = self.project_lock(&project.id);
        let _operation = lock.lock();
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
        self.save_with_secrets(project)
    }

    /// Moves secret values to Credential Manager, then saves what is left. The
    /// caller holds the project's lock.
    fn save_with_secrets(&self, mut project: Project) -> AppResult<Vec<Project>> {
        let stored: Vec<String> = self
            .store
            .lock()
            .projects
            .iter()
            .find(|p| p.id == project.id)
            .map(|p| secret_names(&p.env))
            .unwrap_or_default();
        for variable in &mut project.env {
            variable.name = variable.name.trim().into();
            // What the frontend says about this is never trusted.
            variable.is_set = variable.secret && stored.contains(&variable.name);
            if !variable.secret {
                variable.value.get_or_insert_default();
            }
        }
        storage::validate_project(&project)?;
        if let Some(error) = &self.store.lock().load_error {
            return Err(AppError::storage(error.clone()));
        }
        let mut written = Vec::new();
        for variable in project.env.iter_mut().filter(|v| v.secret) {
            let value = variable.value.take().filter(|v| !v.is_empty());
            if let Some(value) = value {
                if let Err(error) = secrets::save(&project.id, &variable.name, &value) {
                    self.forget(&project.id, &written, &stored);
                    return Err(error);
                }
                written.push(variable.name.clone());
                variable.is_set = true;
            }
        }
        let id = project.id.clone();
        let kept = secret_names(&project.env);
        match self.store.lock().save(project) {
            Ok(projects) => {
                let gone: Vec<&String> = stored.iter().filter(|n| !kept.contains(n)).collect();
                for name in gone {
                    secrets::delete(&id, name);
                }
                Ok(projects)
            }
            Err(error) => {
                self.forget(&id, &written, &stored);
                Err(error)
            }
        }
    }

    /// Undoes a failed save: secrets it created go. One it replaced can't come
    /// back, so the project keeps `isSet` and the newer value.
    fn forget(&self, project: &str, written: &[String], stored: &[String]) {
        for name in written.iter().filter(|name| !stored.contains(name)) {
            secrets::delete(project, name);
        }
    }

    /// The variables and options of a project's next run.
    fn project_options(&self, project: &Project) -> AppResult<LaunchOptions> {
        let mut options = LaunchOptions {
            load_profile: project.load_profile,
            ..LaunchOptions::default()
        };
        for variable in &project.env {
            let value = if variable.secret {
                let value = secrets::load(&project.id, &variable.name)?.ok_or_else(|| {
                    AppError::storage(format!(
                        "The secret {} is no longer in Credential Manager. Edit the project and replace it.",
                        variable.name
                    ))
                })?;
                options.secrets.push(value.clone());
                value
            } else {
                variable.value.clone().unwrap_or_default()
            };
            options.env.push((variable.name.clone(), value));
        }
        Ok(options)
    }

    pub fn remove_project(&self, id: &str) -> AppResult<Vec<Project>> {
        let lock = self.project_lock(id);
        let _operation = lock.lock();
        let sessions = self.sessions_of(id);
        if sessions.iter().any(|s| s.status == SessionStatus::Running) {
            return Err(AppError::new(
                ErrorCode::MustStopFirst,
                "Stop the project before removing it.",
            ));
        }
        self.supervisor.cancel(id);
        self.engine.ports.forget(id);
        let names = self
            .store
            .lock()
            .projects
            .iter()
            .find(|p| p.id == id)
            .map(|p| secret_names(&p.env))
            .unwrap_or_default();
        let projects = self.store.lock().remove(id)?;
        for name in names {
            secrets::delete(id, &name);
        }
        self.project_locks.lock().remove(id);
        for session in sessions {
            let _ = self.engine.close(&session.id);
        }
        // The project is already gone from projects.json, so a log folder that cannot
        // be deleted is reported rather than failing the removal.
        if let Err(error) = self.logs.remove_project(id) {
            tracing::warn!(
                project = id,
                code = error.code.as_str(),
                "project logs not deleted"
            );
        }
        tracing::info!(project = id, "project removed");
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

    /// The diagnostics folder, created if needed, for Explorer to open.
    pub fn diagnostics_folder(&self) -> AppResult<PathBuf> {
        std::fs::create_dir_all(&self.diagnostics)
            .map_err(|e| AppError::storage(format!("Cannot create the diagnostics folder: {e}")))?;
        Ok(self.diagnostics.clone())
    }

    fn start_project_locked(&self, id: &str) -> AppResult<SessionInfo> {
        let project = self
            .store
            .lock()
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
        let options = self.project_options(&project)?;
        let port_warning = self.port_warning(id, &old);
        // Spawn before removing the previous run so failed launches preserve its logs.
        let session = self.engine.spawn_with(
            project.shell,
            &project.directory,
            Some(&project.command),
            Some(project.id),
            Some(project.name),
            &options,
        )?;
        for previous in old {
            let _ = self.engine.close(&previous.id);
        }
        tracing::info!(project = id, session = session.id, "project started");
        if let Some(holders) = port_warning {
            self.engine.notice(Notice::PortInUse { holders });
        }
        Ok(session)
    }

    /// Whether a port from the project's previous run is held by something else.
    /// Processes of that run don't count, even while they are still exiting.
    fn port_warning(&self, id: &str, old: &[SessionInfo]) -> Option<Vec<ports::PortHolder>> {
        let (ports, mut own) = self.engine.ports.recall(id)?;
        own.extend(
            old.iter()
                .filter_map(|s| self.engine.tree_usage(&s.id))
                .flat_map(|tree| tree.pids),
        );
        ports::in_use_warning(&ports, &own)
    }

    pub fn start_project(&self, id: &str) -> AppResult<SessionInfo> {
        let lock = self.project_lock(id);
        let _operation = lock.lock();
        self.supervisor.cancel(id);
        self.start_project_locked(id)
    }

    pub fn stop_project(&self, id: &str) -> AppResult<()> {
        let lock = self.project_lock(id);
        let _operation = lock.lock();
        // Stop also cancels a restart that is waiting for its backoff to pass.
        self.supervisor.cancel(id);
        let session = self
            .sessions_of(id)
            .into_iter()
            .find(|s| s.status == SessionStatus::Running);
        if let Some(session) = session {
            self.engine.stop(&session.id)?;
            tracing::info!(project = id, session = session.id, "project stopped");
        }
        Ok(())
    }

    pub fn restart_project(&self, id: &str) -> AppResult<SessionInfo> {
        let lock = self.project_lock(id);
        let _operation = lock.lock();
        self.supervisor.cancel(id);
        for previous in self.sessions_of(id) {
            self.engine.close(&previous.id)?;
        }
        tracing::info!(project = id, "project restart requested");
        self.start_project_locked(id)
    }
}

fn secret_names(env: &[EnvVar]) -> Vec<String> {
    env.iter()
        .filter(|v| v.secret)
        .map(|v| v.name.clone())
        .collect()
}

pub type Notifier = Box<dyn Fn(Alert) + Send + Sync>;

/// Gives alerts the project rules and the global switch, and sends what they raise.
struct AlertHost(Weak<AppState>);

impl AlertsHost for AlertHost {
    fn enabled(&self) -> bool {
        self.0
            .upgrade()
            .is_some_and(|state| state.settings.lock().settings.notifications)
    }

    fn rules(&self, project_id: &str) -> Option<ProjectRules> {
        let state = self.0.upgrade()?;
        let store = state.store.lock();
        store
            .projects
            .iter()
            .find(|p| p.id == project_id)
            .map(|p| ProjectRules {
                name: p.name.clone(),
                crash: p.alert_on_crash,
                cpu_percent: p.alert_cpu_percent,
                memory_mb: p.alert_memory_mb,
            })
    }

    fn notify(&self, alert: Alert) {
        let Some(state) = self.0.upgrade() else {
            return;
        };
        if let Some(send) = state.notifier.get() {
            send(alert);
        }
    }
}

/// Lets the restart supervisor start projects the same way the Start button does.
struct AppHost(Weak<AppState>);

impl Host for AppHost {
    fn restart_setting(&self, project_id: &str) -> Option<Restart> {
        if project_id == crate::kecode::SERVICE_ID {
            return Some(Restart::OnFailure);
        }
        let state = self.0.upgrade()?;
        let store = state.store.lock();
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
        // The same per-project lock as the Start and Stop buttons, so a Stop that
        // cancels this restart either runs first or sees the new run.
        let lock = state.project_lock(project_id);
        let _operation = lock.lock();
        if !wanted() {
            return Ok(None);
        }
        if project_id == crate::kecode::SERVICE_ID {
            return state.start_kecode_locked().map(Some);
        }
        state.start_project_locked(project_id).map(Some)
    }
}

mod kecode;
mod stacks;

#[cfg(test)]
#[cfg(windows)]
mod soak;
#[cfg(test)]
#[cfg(windows)]
mod tests;
