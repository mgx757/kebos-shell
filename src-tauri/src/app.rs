//! Application state and the work behind each Tauri command. Nothing here uses
//! Tauri types, so every command's error paths can be tested directly.
use crate::{
    alerts::{Alert, Alerts, Host as AlertsHost, ProjectRules},
    engine::{Engine, EngineEvent, EventSink, FrameSink, Integration, LaunchOptions, Notice},
    error::{AppError, AppResult, ErrorCode},
    i18n,
    logs::{LogContents, LogStore, RunLogInfo},
    models::{
        AppInfo, AttachedOutput, Bootstrap, EnvVar, Permission, PinMode, PinResult, Project,
        ResourceSnapshot, Restart, SessionInfo, SessionStatus, Shell,
    },
    ports,
    restart::{Host, Policy, Supervisor},
    saved_commands::CommandStore,
    scrollback::{self, Candidate, ScrollbackStore},
    secrets, security,
    session_layout::{self as layouts, Arrangement, LayoutFile, RestoredLayout, SavedLayout},
    settings::{Settings, SettingsStore},
    ssh::{self, Host as SshHost, HostInput, HostStore},
    storage::{self, ProjectStore},
};
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, OnceLock, Weak,
    },
};

pub struct AppState {
    pub engine: Arc<Engine>,
    store: Mutex<ProjectStore>,
    settings: Mutex<SettingsStore>,
    hosts: Mutex<HostStore>,
    pub server_watches: crate::server::Watches,
    commands: Mutex<CommandStore>,
    /// The tabs that projects' lines ran in.
    line_tabs: run_line::LineTabs,
    layout: Arc<LayoutFile>,
    /// Ordinary tabs' output, kept across a restart.
    scrollback: ScrollbackStore,
    /// The saved tabs were brought back (or there were none), so the files of
    /// the last run are used up and this run's may be saved.
    restored: AtomicBool,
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
    /// The agents board, and the tabs its agents run in.
    board: crate::agent_tasks::Board,
    board_tabs: board::Tabs,
    /// The settings Claude Code is started with, when its questions are
    /// answered here too.
    agent_hooks: PathBuf,
    /// What each stack is doing.
    stack_runs: stacks::Runs,
    /// This state, for the threads that run stacks.
    this: Weak<AppState>,
    home: String,
    /// The connection to the pinned-session host, once one was needed.
    #[cfg(windows)]
    host: Mutex<Option<Arc<crate::pinned::Client>>>,
    /// Names this data folder's host (see `pinned::tag_for`).
    #[cfg(windows)]
    host_tag: String,
    /// The pipe AI agents connect to while the setting is on.
    #[cfg(windows)]
    mcp: Arc<crate::mcp::server::Mcp>,
    /// Agents' calls, for "Recent calls".
    #[cfg(windows)]
    mcp_audit: Arc<crate::mcp::audit::Audit>,
    /// Agents' actions waiting for the user.
    #[cfg(windows)]
    mcp_approvals: Arc<crate::mcp::approval::Approvals>,
    /// The listener for the phone while the setting is on, and the paired
    /// phones.
    pub phone: Arc<crate::remote::phone::Phone>,
}

/// Output is kept only for tabs that come back.
fn keeps_output(settings: &Settings) -> bool {
    settings.keep_output && settings.restore_sessions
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
        layout.set_all_tabs(settings.settings.restore_sessions);
        let keep_output = keeps_output(&settings.settings);
        let supervisor = Supervisor::install(&engine, policy);
        #[cfg(windows)]
        let (mcp_audit, mcp_approvals) = (Arc::default(), Arc::default());
        let state = Arc::new_cyclic(|weak: &Weak<AppState>| Self {
            alerts: Arc::new(Alerts::new(Arc::new(AlertHost(weak.clone())))),
            notifier: OnceLock::new(),
            engine,
            store: Mutex::new(store),
            settings: Mutex::new(settings),
            hosts: Mutex::new(HostStore::open(data.join("hosts.json"))),
            server_watches: crate::server::Watches::default(),
            commands: Mutex::new(CommandStore::open(data.join("commands.json"))),
            line_tabs: run_line::LineTabs::default(),
            scrollback: ScrollbackStore::new(data.join("scrollback"), keep_output),
            restored: AtomicBool::new(false),
            layout,
            logs,
            supervisor: supervisor.clone(),
            resources: Arc::new(Mutex::new(ResourceSnapshot::default())),
            integration: install_integration(data),
            diagnostics: data.join("diagnostics"),
            project_locks: Mutex::new(HashMap::new()),
            board: crate::agent_tasks::Board::open(
                data.join("agent-tasks.json"),
                board::copies_folder(data),
            ),
            board_tabs: board::Tabs::default(),
            agent_hooks: board::copies_folder(data).with_file_name("agent-hooks.json"),
            stack_runs: stacks::Runs::default(),
            this: weak.clone(),
            home,
            #[cfg(windows)]
            host: Mutex::new(None),
            #[cfg(windows)]
            host_tag: crate::pinned::tag_for(data),
            #[cfg(windows)]
            mcp: crate::mcp::server::Mcp::new(
                Arc::new(mcp_source::McpSource(weak.clone())),
                Arc::clone(&mcp_audit),
                Arc::clone(&mcp_approvals),
                crate::pinned::tag_for(data),
            ),
            #[cfg(windows)]
            mcp_audit,
            #[cfg(windows)]
            mcp_approvals,
            phone: Arc::new(crate::remote::phone::Phone::open(
                data,
                Arc::new(phone_source::Protected),
                Arc::new(phone_source::PhoneSource::new(weak.clone())),
                tauri::async_runtime::handle().inner().clone(),
                env!("CARGO_PKG_VERSION"),
            )),
        });
        #[cfg(windows)]
        state
            .mcp
            .set_enabled(mcp_source::pipe_wanted(&state.get_settings()));
        state.apply_phone(&state.get_settings());
        #[cfg(windows)]
        state
            .mcp_approvals
            .set_rules(state.get_settings().mcp_rules);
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
        let before = self.get_settings();
        let was_restoring = before.restore_sessions;
        let saved = self.settings.lock().save(settings)?;
        let lang = i18n::apply(saved.language);
        self.layout.set_all_tabs(saved.restore_sessions);
        // Off deletes every saved file at once.
        self.scrollback.set_enabled(keeps_output(&saved));
        if was_restoring && !saved.restore_sessions {
            // Only pinned tabs are kept from now on.
            self.layout.clear();
            self.layout.touch();
        }
        #[cfg(windows)]
        {
            // Turning actions off denies what waits for the user now.
            if (before.mcp_actions && !saved.mcp_actions)
                || (before.agent_questions && !saved.agent_questions)
            {
                self.mcp_approvals.cancel_all();
                self.mcp_approvals.reopen();
            }
            if before.mcp_enabled && !saved.mcp_enabled {
                // Ends the agents' connections, also when the pipe stays for
                // their questions.
                self.mcp.set_enabled(false);
            }
            self.mcp.set_enabled(mcp_source::pipe_wanted(&saved));
            // Rules removed in Settings stop allowing at once.
            self.mcp_approvals.set_rules(saved.mcp_rules.clone());
        }
        self.apply_phone(&saved);
        #[cfg(windows)]
        if let Some(host) = self.host.lock().as_ref().filter(|h| h.alive()) {
            host.set_language(language_code(lang));
        }
        #[cfg(not(windows))]
        let _ = lang;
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
        let renamed = self.engine.rename(id, name)?;
        // The host keeps the name for a window that reattaches without a layout.
        #[cfg(windows)]
        if renamed.hosted {
            if let Some(host) = self.host.lock().as_ref().filter(|h| h.alive()) {
                let _ = host.rename(id, &renamed.name);
            }
        }
        Ok(renamed)
    }

    /// The tabs and panels as the frontend has them now. With restoring off the
    /// file still keeps the pinned tabs and their places.
    pub fn update_session_layout(&self, arrangement: Arrangement) {
        self.layout.set_arrangement(arrangement);
        self.layout.touch();
    }

    /// The last write. Runs while the sessions are still open.
    pub fn save_layout_on_exit(&self) {
        self.layout.write(&self.engine.list());
        self.layout.freeze();
        self.save_output();
    }

    /// Saves the recent output of every ordinary running tab (see
    /// scrollback.rs). Runs every minute and on exit, once the last run's
    /// files have been restored.
    pub fn save_output(&self) {
        if !self.restored.load(Ordering::SeqCst) || !keeps_output(&self.get_settings()) {
            return;
        }
        let candidates = self
            .engine
            .list()
            .into_iter()
            .filter(|s| s.status == SessionStatus::Running && layouts::keeps_output(s))
            .filter_map(|s| {
                let (seq, bytes) = self
                    .engine
                    .output_tail(&s.id, scrollback::PER_SESSION)
                    .ok()?;
                Some(Candidate {
                    id: s.id,
                    started_at: s.started_at,
                    seq,
                    bytes,
                })
            })
            .collect();
        self.scrollback.save(candidates, crate::engine::now());
    }

    /// Deletes every saved output file now.
    pub fn clear_saved_output(&self) {
        self.scrollback.clear();
    }

    /// Recreates the saved tabs, each in its folder (home if that is gone), and
    /// reattaches pinned sessions that kept running, in their places. Only
    /// shells come back: projects never start by themselves, and administrator
    /// sessions are only counted. With restoring off, only pinned tabs return.
    pub fn restore_sessions(&self) -> AppResult<RestoredLayout> {
        let restored = self.restore_tabs();
        // Whatever wasn't restored by now never will be.
        if !self.restored.swap(true, Ordering::SeqCst) {
            self.scrollback.clear();
        }
        restored
    }

    fn restore_tabs(&self) -> AppResult<RestoredLayout> {
        let settings = self.get_settings();
        let empty = RestoredLayout {
            panes: vec![None; 4],
            layout: 1,
            col_split: 500,
            row_split: 500,
            ..RestoredLayout::default()
        };
        if !self.engine.list().is_empty() {
            return Ok(empty);
        }
        let mut running = self.running_pinned();
        let saved = match self.layout.read() {
            Some(saved) => saved,
            None if running.is_empty() => return Ok(empty),
            None => SavedLayout {
                schema_version: crate::session_layout::SCHEMA_VERSION,
                tabs: Vec::new(),
                panes: [None; 4],
                layout: 1,
                focused_pane: 0,
                col_split: 500,
                row_split: 500,
                administrator_sessions: 0,
            },
        };
        let options = self.interactive_options(&settings);
        let mut restored = RestoredLayout {
            administrator_sessions: if settings.restore_sessions {
                saved.administrator_sessions
            } else {
                0
            },
            ..empty
        };
        let mut ids = Vec::with_capacity(saved.tabs.len());
        for tab in saved.tabs {
            // A pinned tab whose shell kept running comes back attached to it.
            let kept = tab
                .host_session
                .as_ref()
                .and_then(|id| running.iter().position(|s| &s.id == id));
            if let Some(index) = kept {
                let mut session = running.remove(index);
                session.name = tab.name;
                match self.adopt_pinned(session) {
                    Ok(session) => {
                        ids.push(Some(session.id.clone()));
                        restored.sessions.push(session);
                    }
                    Err(error) => {
                        tracing::warn!(
                            code = error.code.as_str(),
                            "a pinned session was not reattached"
                        );
                        ids.push(None);
                        restored.failed += 1;
                    }
                }
                continue;
            }
            if !settings.restore_sessions && !tab.pinned {
                ids.push(None);
                continue;
            }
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
                #[cfg(windows)]
                _ if tab.pinned => {
                    self.spawn_pinned(tab.shell, &directory, Some(tab.name), &options, None)
                }
                _ => {
                    let saved = tab
                        .output
                        .as_deref()
                        .filter(|_| keeps_output(&settings))
                        .and_then(|id| self.scrollback.take(id));
                    let options = match saved {
                        Some(saved) => LaunchOptions {
                            preface: scrollback::preface(
                                &saved,
                                &i18n::tr(i18n::Text::RestoredOutput {
                                    at: &scrollback::local_time(saved.saved_at),
                                }),
                            ),
                            ..options.clone()
                        },
                        None => options.clone(),
                    };
                    self.engine.spawn_with(
                        tab.shell,
                        &directory,
                        None,
                        None,
                        Some(tab.name),
                        &options,
                    )
                }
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
        // Pinned sessions the layout doesn't know about go last.
        for session in running {
            match self.adopt_pinned(session) {
                Ok(session) => restored.sessions.push(session),
                Err(_) => restored.failed += 1,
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
        let options = self.interactive_options(&settings);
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

    /// How interactive sessions start with these settings.
    fn interactive_options(&self, settings: &Settings) -> LaunchOptions {
        LaunchOptions {
            load_profile: settings.load_powershell_profile,
            integration: self.integration_for(settings),
            coloured_prompt: settings.coloured_prompt,
            prompt_colour: settings.prompt_colour.clone(),
            ..LaunchOptions::default()
        }
    }

    /// The pinned-session host, connected. With `start`, one is started if none
    /// runs; without, `None` means no host is running.
    #[cfg(windows)]
    fn host_client(&self, start: bool) -> AppResult<Option<Arc<crate::pinned::Client>>> {
        use crate::pinned::{launch_host, Client, ConnectError, Launcher};
        let mut slot = self.host.lock();
        if let Some(client) = slot.as_ref().filter(|c| c.alive()) {
            return Ok(Some(client.clone()));
        }
        let tag = self.host_tag.clone();
        let launch: Option<Launcher> =
            start.then(|| Box::new(move || launch_host(&tag)) as Launcher);
        match Client::connect(&self.host_tag, language_code(i18n::current()), launch) {
            Ok(client) => {
                *slot = Some(client.clone());
                Ok(Some(client))
            }
            Err(ConnectError::NotRunning) => Ok(None),
            Err(ConnectError::Failed(message)) => Err(AppError::io(message)),
        }
    }

    /// What runs in the host now. Nothing when no host runs or it can't be reached.
    fn running_pinned(&self) -> Vec<SessionInfo> {
        #[cfg(windows)]
        match self.host_client(false) {
            Ok(Some(client)) => client.list().unwrap_or_default(),
            Ok(None) => Vec::new(),
            Err(error) => {
                tracing::warn!(
                    code = error.code.as_str(),
                    "pinned-session host not reached"
                );
                Vec::new()
            }
        }
        #[cfg(not(windows))]
        Vec::new()
    }

    #[cfg(windows)]
    fn adopt_pinned(&self, session: SessionInfo) -> AppResult<SessionInfo> {
        let client = self
            .host_client(false)?
            .ok_or_else(|| AppError::not_found("The pinned-session host has stopped."))?;
        let name = session.name.clone();
        let adopted = self.engine.adopt_hosted(&client, session)?;
        if adopted.name != name {
            return self.engine.rename(&adopted.id, &name);
        }
        Ok(adopted)
    }

    #[cfg(not(windows))]
    fn adopt_pinned(&self, _: SessionInfo) -> AppResult<SessionInfo> {
        Err(AppError::io("Pinned sessions require Windows."))
    }

    /// Starts a shell in the host (starting the host if needed). A host that
    /// was just leaving as it was asked is replaced once.
    #[cfg(windows)]
    fn spawn_pinned(
        &self,
        shell: Shell,
        directory: &str,
        name: Option<String>,
        options: &LaunchOptions,
        banner: Option<&str>,
    ) -> AppResult<SessionInfo> {
        let unavailable = || AppError::io("The pinned-session host did not start.");
        let client = self.host_client(true)?.ok_or_else(unavailable)?;
        let spawn = |client: &Arc<crate::pinned::Client>| {
            self.engine.spawn_hosted(
                client,
                shell.clone(),
                directory,
                name.clone(),
                options,
                banner,
            )
        };
        match spawn(&client) {
            Err(_) if !client.alive() => spawn(&self.host_client(true)?.ok_or_else(unavailable)?),
            result => result,
        }
    }

    /// A new session of `shell` that runs in the host from the start.
    pub fn create_pinned_session(&self, shell: Shell) -> AppResult<SessionInfo> {
        if shell.is_ssh() {
            return Err(AppError::invalid("SSH sessions can't be pinned."));
        }
        let settings = self.get_settings();
        let directory = self.new_session_directory(&settings);
        #[cfg(windows)]
        return self.spawn_pinned(
            shell,
            &directory,
            None,
            &self.interactive_options(&settings),
            None,
        );
        #[cfg(not(windows))]
        {
            let _ = directory;
            Err(AppError::io("Pinned sessions require Windows."))
        }
    }

    /// Pins or unpins a session. A session that runs in the window can't move
    /// to the host as it is, so it is restarted there: at once when it idles at
    /// its prompt, or as the user chooses when a command runs.
    pub fn pin_session(&self, id: &str, pinned: bool, mode: PinMode) -> AppResult<PinResult> {
        let session = self
            .engine
            .list()
            .into_iter()
            .find(|s| s.id == id)
            .ok_or_else(|| AppError::not_found("This session no longer exists."))?;
        if pinned
            && (session.project_id.is_some()
                || session.shell.is_ssh()
                || session.permission != Permission::User)
        {
            return Err(AppError::invalid(
                "Administrator, SSH and project sessions can't be pinned.",
            ));
        }
        let moves = pinned && !session.hosted && session.status == SessionStatus::Running;
        let restart = match mode {
            _ if !moves => false,
            PinMode::Auto => self.engine.idle(id)?,
            PinMode::RestartNow => true,
            PinMode::OnNextStart => false,
        };
        if moves && mode == PinMode::Auto && !restart {
            return Ok(PinResult {
                busy: true,
                ..PinResult::default()
            });
        }
        if restart {
            return self.restart_pinned(&session);
        }
        Ok(PinResult {
            session: Some(self.engine.set_pinned(id, pinned)?),
            ..PinResult::default()
        })
    }

    /// Starts the session again in the host, in the folder its shell last
    /// reported, with the same name; then ends the old one. The window keeps the
    /// tab, its place and the old output, with a line where the new run starts.
    fn restart_pinned(&self, old: &SessionInfo) -> AppResult<PinResult> {
        let settings = self.get_settings();
        let folder = old
            .cwd
            .clone()
            .filter(|cwd| security::check_reported_folder(cwd).is_ok() && Path::new(cwd).is_dir())
            .unwrap_or_else(|| old.directory.clone());
        let banner = format!(
            "\r\n\x1b[2m──── {} ────\x1b[0m\r\n",
            i18n::tr(i18n::Text::PinnedRestart)
        );
        #[cfg(windows)]
        let session = self.spawn_pinned(
            old.shell.clone(),
            &folder,
            Some(old.name.clone()),
            &self.interactive_options(&settings),
            Some(&banner),
        )?;
        #[cfg(not(windows))]
        let session: SessionInfo = {
            let _ = (settings, folder, banner);
            return Err(AppError::io("Pinned sessions require Windows."));
        };
        if let Err(error) = self.engine.close(&old.id) {
            tracing::warn!(
                code = error.code.as_str(),
                "the session a pin replaced did not close"
            );
        }
        tracing::info!(
            old = old.id,
            new = session.id,
            "session restarted as pinned"
        );
        Ok(PinResult {
            session: Some(session),
            replaced: Some(old.id.clone()),
            busy: false,
        })
    }

    /// The sessions running in the host, attached here or not.
    pub fn pinned_sessions(&self) -> AppResult<Vec<SessionInfo>> {
        #[cfg(windows)]
        if let Some(client) = self.host_client(false)? {
            return client.list().map_err(AppError::io);
        }
        Ok(Vec::new())
    }

    /// Ends every session in the host and waits for the host to exit, so the
    /// installer can replace the executable. Only ever on the user's request.
    pub fn stop_pinned_sessions(&self) -> AppResult<()> {
        #[cfg(windows)]
        {
            for session in self.engine.list() {
                if session.hosted && session.status == SessionStatus::Running {
                    let _ = self.engine.close(&session.id);
                }
            }
            if let Some(client) = self.host_client(false)? {
                client.stop_all().map_err(AppError::io)?;
                if !client.wait_for_host_exit(std::time::Duration::from_secs(10)) {
                    return Err(AppError::io(
                        "The pinned-session host is still running. Try again in a moment.",
                    ));
                }
            }
        }
        Ok(())
    }

    pub fn list_hosts(&self) -> Vec<SshHost> {
        self.hosts.lock().list()
    }

    /// A saved host by id.
    pub fn host(&self, id: &str) -> AppResult<crate::ssh::Host> {
        self.hosts
            .lock()
            .get(id)
            .ok_or_else(|| AppError::not_found("That host is no longer saved."))
    }

    pub fn add_host(&self, input: HostInput) -> AppResult<Vec<SshHost>> {
        self.hosts.lock().add(input)
    }

    pub fn update_host(&self, host: SshHost) -> AppResult<Vec<SshHost>> {
        self.hosts.lock().update(host)
    }

    pub fn set_host_control(&self, id: &str, on: bool) -> AppResult<Vec<SshHost>> {
        self.hosts.lock().set_control(id, on)
    }

    pub fn remove_host(&self, id: &str) -> AppResult<Vec<SshHost>> {
        self.hosts.lock().remove(id)
    }

    pub fn import_ssh_config(&self) -> AppResult<ssh::ConfigImport> {
        ssh::read_config(&self.home)
    }

    /// Adds the hosts the user ticked in the import preview, all or none: the
    /// first entry that can't be used stops the import with the reason, and
    /// nothing is added.
    pub fn add_imported_hosts(&self, entries: Vec<ssh::ImportedHost>) -> AppResult<Vec<SshHost>> {
        self.hosts
            .lock()
            .add_all(entries.iter().map(ssh::entry_input).collect())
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
        self.engine.write(id, data)?;
        self.typed_in(id, data);
        Ok(())
    }

    /// An agent that is answered in its tab needs no answer elsewhere.
    fn typed_in(&self, id: &str, data: &str) {
        #[cfg(windows)]
        if crate::mcp::question::typed(data) {
            self.mcp_approvals.answered_in_tab(id);
        }
        #[cfg(not(windows))]
        let _ = (id, data);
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
        storage::validate_saved_project(&project)?;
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
        // Kept as commands of no project, so nothing the user wrote is lost.
        if let Err(error) = self.commands.lock().release_project(id) {
            tracing::warn!(
                project = id,
                code = error.code.as_str(),
                "saved commands not updated"
            );
        }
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

    /// A piece of a run's log by offset, for a phone that reads it in pieces.
    pub fn read_project_log_range(
        &self,
        project_id: &str,
        log_id: &str,
        offset: u64,
        length: usize,
    ) -> AppResult<(Vec<u8>, bool)> {
        self.logs.read_range(project_id, log_id, offset, length)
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

    /// The project, if it could start now: it exists, is valid, and its folder
    /// is there. A drive path only, as the engine requires.
    fn startable(&self, id: &str) -> AppResult<Project> {
        let project = self
            .store
            .lock()
            .projects
            .iter()
            .find(|p| p.id == id)
            .cloned()
            .ok_or_else(|| AppError::not_found("Project not found."))?;
        storage::validate_project(&project)?;
        if crate::security::check_reported_folder(&project.directory).is_err()
            || !std::path::Path::new(&project.directory).is_dir()
        {
            return Err(AppError::invalid(
                "Working directory does not exist or is not an absolute path.",
            ));
        }
        Ok(project)
    }

    fn start_project_locked(&self, id: &str) -> AppResult<SessionInfo> {
        let project = self.startable(id)?;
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
        // A project that can't start again (its folder is gone, or a secret is
        // missing) keeps running instead of being stopped for nothing.
        self.project_options(&self.startable(id)?)?;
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
        // The runs of an app started as administrator aren't the phone's business.
        if !security::is_elevated() {
            let text = format!("{}. {}", alert.title, alert.body);
            state.phone.alert(&alert.project_id, &text);
        }
        if let Some(send) = state.notifier.get() {
            send(alert);
        }
    }
}

/// Lets the restart supervisor start projects the same way the Start button does.
struct AppHost(Weak<AppState>);

impl Host for AppHost {
    fn restart_setting(&self, project_id: &str) -> Option<Restart> {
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
        state.start_project_locked(project_id).map(Some)
    }
}

pub mod board;
#[cfg(windows)]
mod mcp_source;
mod phone_source;
pub mod run_line;
mod smarts;
pub use smarts::FileLink;
mod stacks;

#[cfg(test)]
#[cfg(windows)]
mod soak;
#[cfg(test)]
#[cfg(windows)]
mod tests;

/// The language code the host's tray menu uses.
#[cfg(windows)]
fn language_code(lang: i18n::Lang) -> &'static str {
    match lang {
        i18n::Lang::Ar => "ar",
        i18n::Lang::En => "en",
    }
}
