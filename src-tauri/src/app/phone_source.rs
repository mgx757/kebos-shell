//! What the phone may see: the user's own local sessions, the projects, the
//! open ports and a few numbers about the machine. Administrator and SSH
//! sessions are left out, and no folder, command or variable leaves the app
//! (see the threat model, section 3c).
use super::AppState;
use crate::{
    alerts::Alert,
    error::{AppError, ErrorCode},
    i18n::{tr, Text},
    models::{Permission, Readiness, SessionStatus as Status, Shell},
    platform,
    remote::{
        phone::{Activity, Seal, Snapshots},
        protocol::{
            Approval, Body, Health, LogInfo, PortInfo, ProjectInfo, ProjectState, SessionInfo,
            SessionStatus, WireCode,
        },
        session::ProjectAction,
    },
    security,
};
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    io,
    net::Ipv4Addr,
    sync::Weak,
    time::{Duration, Instant},
};
use sysinfo::{MemoryRefreshKind, Pid, ProcessRefreshKind, ProcessesToUpdate, System};

impl AppState {
    /// Starts or stops the listener to match the settings. A failure (the
    /// port is taken, say) is kept in the status the settings page shows.
    pub(super) fn apply_phone(&self, settings: &crate::settings::Settings) {
        if let Err(error) = self
            .phone
            .set_enabled(settings.phone_access, settings.phone_port)
        {
            tracing::warn!("the phone listener did not start: {error}");
        }
    }
}

/// How long a snapshot is reused. The listener asks about once a second.
const KEEP: Duration = Duration::from_secs(2);

/// Sessions one phone may have open at once, and how many it may open in an hour.
const MAX_OPEN: usize = 3;
const MAX_PER_HOUR: usize = 10;
const HOUR: Duration = Duration::from_secs(60 * 60);

/// What each phone opened: the sessions it still has, and when it opened the last ones.
#[derive(Default)]
struct Opened {
    sessions: Vec<String>,
    times: Vec<Instant>,
}

pub(super) struct PhoneSource {
    app: Weak<AppState>,
    cache: Mutex<Cache>,
    /// By device id. Only in memory: after a restart the sessions are gone too.
    opened: Mutex<HashMap<String, Opened>>,
    /// The last agent's request looked at, and what a phone is shown of it.
    #[cfg(windows)]
    looked: Mutex<Option<(u64, Option<Approval>)>>,
}

struct Cache {
    taken: Option<Instant>,
    body: Body,
    version: u64,
    system: System,
}

impl PhoneSource {
    pub(super) fn new(app: Weak<AppState>) -> Self {
        Self {
            app,
            cache: Mutex::new(Cache {
                taken: None,
                body: empty(),
                version: 0,
                system: System::new(),
            }),
            opened: Mutex::new(HashMap::new()),
            #[cfg(windows)]
            looked: Mutex::new(None),
        }
    }

    /// Takes a new snapshot when the last one is old, and counts a new
    /// version when it differs.
    fn refresh(&self) -> (Body, u64) {
        let mut cache = self.cache.lock();
        if cache.taken.is_some_and(|at| at.elapsed() < KEEP) {
            return (cache.body.clone(), cache.version);
        }
        let body = match self.app.upgrade() {
            Some(app) => build(&app, &mut cache.system),
            None => empty(),
        };
        cache.taken = Some(Instant::now());
        if body != cache.body {
            cache.body = body;
            cache.version += 1;
        }
        (cache.body.clone(), cache.version)
    }
}

impl Snapshots for PhoneSource {
    fn snapshot(&self) -> Body {
        self.refresh().0
    }

    fn version(&self) -> u64 {
        self.refresh().1
    }

    fn addresses(&self) -> Vec<Ipv4Addr> {
        // Without the list, the QR code still holds the main address.
        platform::own_addresses().unwrap_or_default()
    }

    fn announce(&self, device_name: &str, activity: Activity) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        if !app.get_settings().notifications {
            return;
        }
        let project = match activity {
            Activity::Project { id, .. } => app
                .store
                .lock()
                .projects
                .iter()
                .find(|p| p.id == id)
                .map(|p| (p.id.clone(), p.name.clone())),
            _ => None,
        };
        let (project_id, name) = project.unwrap_or_default();
        if let Some(send) = app.notifier.get() {
            send(Alert {
                project_id,
                title: device_name.to_owned(),
                body: tr(activity_text(activity, &name)),
            });
        }
    }

    fn output_start(&self, session_id: &str, backlog: usize) -> Option<u64> {
        let app = self.app.upgrade()?;
        watchable(&app, session_id)?;
        app.engine.output_start(session_id, backlog).ok()
    }

    fn output_since(&self, session_id: &str, after: u64, max: usize) -> Option<(u64, Vec<u8>)> {
        let app = self.app.upgrade()?;
        watchable(&app, session_id)?;
        app.engine.output_since(session_id, after, max).ok()
    }

    fn write_input(&self, session_id: &str, data: &[u8]) -> Result<(), WireCode> {
        let app = self.app.upgrade().ok_or(WireCode::ShuttingDown)?;
        watchable(&app, session_id).ok_or(WireCode::NotFound)?;
        // A keyboard sends text; bytes that are not text are not typing.
        let text = std::str::from_utf8(data).map_err(|_| WireCode::InvalidInput)?;
        // The same path as typing on the PC, so what the session records is the same.
        app.write_terminal(session_id, text).map_err(wire)
    }

    fn resize(&self, session_id: &str, cols: u16, rows: u16) -> Result<(), WireCode> {
        let app = self.app.upgrade().ok_or(WireCode::ShuttingDown)?;
        watchable(&app, session_id).ok_or(WireCode::NotFound)?;
        app.engine.resize(session_id, cols, rows).map_err(wire)
    }

    fn create_session(&self, device_id: &str) -> Result<String, WireCode> {
        let app = self.app.upgrade().ok_or(WireCode::ShuttingDown)?;
        refuse_as_administrator(security::is_elevated())?;
        let alive: Vec<String> = app.engine.list().into_iter().map(|info| info.id).collect();
        let mut opened = self.opened.lock();
        let mine = opened.entry(device_id.to_owned()).or_default();
        // Sessions that ended no longer count.
        mine.sessions.retain(|id| alive.contains(id));
        mine.times.retain(|at| at.elapsed() < HOUR);
        if mine.sessions.len() >= MAX_OPEN {
            return Err(WireCode::Busy);
        }
        if mine.times.len() >= MAX_PER_HOUR {
            return Err(WireCode::RateLimited);
        }
        // What a new tab on the PC opens, except that it can never be an SSH
        // session: those are not the phone's to start. Never administrator.
        let mut shell = app.get_settings().default_shell;
        if shell.is_ssh() {
            shell = Shell::Powershell;
        }
        let info = app.create_session(shell, "user", None).map_err(wire)?;
        mine.sessions.push(info.id.clone());
        mine.times.push(Instant::now());
        // Ids only: no folder, no command, nothing typed.
        tracing::info!(
            device = device_id,
            session = info.id.as_str(),
            "a phone opened a terminal"
        );
        Ok(info.id)
    }

    fn close_session(&self, device_id: &str, session_id: &str) -> Result<(), WireCode> {
        let app = self.app.upgrade().ok_or(WireCode::ShuttingDown)?;
        {
            let mut opened = self.opened.lock();
            let mine = opened.get_mut(device_id).ok_or(WireCode::NotFound)?;
            let at = mine
                .sessions
                .iter()
                .position(|id| id == session_id)
                .ok_or(WireCode::NotFound)?;
            mine.sessions.remove(at);
        }
        tracing::info!(
            device = device_id,
            session = session_id,
            "a phone closed a terminal"
        );
        app.close_session(session_id).map_err(wire)
    }

    fn project_action(
        &self,
        device_id: &str,
        project_id: &str,
        action: ProjectAction,
    ) -> Result<ProjectState, WireCode> {
        let app = self.app.upgrade().ok_or(WireCode::ShuttingDown)?;
        refuse_as_administrator(security::is_elevated())?;
        // The same calls as the buttons on the PC, so a restart, a backoff
        // that is waiting or a project that is already running behave the same.
        let state = match action {
            ProjectAction::Start => {
                project_state(Some(&app.start_project(project_id).map_err(wire)?))
            }
            ProjectAction::Restart => {
                project_state(Some(&app.restart_project(project_id).map_err(wire)?))
            }
            ProjectAction::Stop => {
                app.stop_project(project_id).map_err(wire)?;
                ProjectState::Stopped
            }
        };
        // Ids only: no name, command or output.
        tracing::info!(
            device = device_id,
            project = project_id,
            action = ?action,
            "a phone changed a project"
        );
        // The next snapshot should show it, not a copy from before.
        self.cache.lock().taken = None;
        Ok(state)
    }

    fn list_logs(&self, project_id: &str) -> Result<Vec<LogInfo>, WireCode> {
        let app = self.app.upgrade().ok_or(WireCode::ShuttingDown)?;
        let runs = app.list_project_logs(project_id).map_err(wire)?;
        Ok(runs
            .into_iter()
            .take(MAX_LOGS)
            .map(|run| LogInfo {
                id: run.log_id,
                started_at: run.meta.started_at,
                size: run.meta.bytes,
            })
            .collect())
    }

    fn read_log(
        &self,
        project_id: &str,
        log_id: &str,
        offset: u64,
        length: usize,
    ) -> Result<(Vec<u8>, bool), WireCode> {
        let app = self.app.upgrade().ok_or(WireCode::ShuttingDown)?;
        app.read_project_log_range(project_id, log_id, offset, length)
            .map_err(wire)
    }

    #[cfg(windows)]
    fn approval(&self) -> Option<Approval> {
        let app = self.app.upgrade()?;
        refuse_as_administrator(security::is_elevated()).ok()?;
        let prompt = app.mcp_pending()?;
        let seconds = seconds_left(&prompt, unix_millis())?;
        let mut looked = self.looked.lock();
        // The secrets are read once for each request, not at every look.
        if looked.as_ref().is_none_or(|(id, _)| *id != prompt.id) {
            use crate::mcp::tools::Source;
            let secrets = super::mcp_source::McpSource(self.app.clone()).secrets();
            let shown = approval_view(&prompt, &secrets);
            if shown.is_none() {
                tracing::info!(request = prompt.id, "a request is for the PC only");
            }
            *looked = Some((prompt.id, shown));
        }
        let (_, shown) = looked.as_ref()?;
        shown.clone().map(|approval| Approval {
            seconds,
            ..approval
        })
    }

    #[cfg(windows)]
    fn answer_approval(
        &self,
        device_id: &str,
        approval_id: &str,
        allow: bool,
    ) -> Result<(), WireCode> {
        let app = self.app.upgrade().ok_or(WireCode::ShuttingDown)?;
        refuse_as_administrator(security::is_elevated())?;
        let id = approval_id.parse().map_err(|_| WireCode::NotFound)?;
        // Once, never for a while or for good: a phone leaves no grant or rule.
        if !app.mcp_answer(id, allow, None) {
            return Err(WireCode::NotFound);
        }
        // Ids only: not what was asked.
        tracing::info!(
            device = device_id,
            request = id,
            allow,
            "a phone answered an agent's request"
        );
        Ok(())
    }
}

#[cfg(windows)]
fn unix_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Whole seconds until the deadline, at least 1. `None` once it has passed.
#[cfg(any(windows, test))]
fn seconds_left(prompt: &crate::mcp::approval::Prompt, now: u64) -> Option<u32> {
    use crate::mcp::approval::{ANSWER_WAIT, QUESTION_WAIT};
    let left = prompt.deadline.checked_sub(now).filter(|left| *left > 0)?;
    let most = match prompt.session {
        Some(_) => QUESTION_WAIT.as_secs(),
        None => ANSWER_WAIT.as_secs(),
    };
    u32::try_from(left.div_ceil(1000).min(most)).ok()
}

/// An agent's request as a phone shows it: whole, or not at all. A phone must
/// not get a secret, and must show exactly what would run, so nothing is
/// masked, cut or cleaned up to make a request fit.
#[cfg(any(windows, test))]
fn approval_view(prompt: &crate::mcp::approval::Prompt, secrets: &[String]) -> Option<Approval> {
    use crate::mcp::{text::mask, tools::disguising};
    let approval = Approval {
        approval_id: prompt.id.to_string(),
        tab: prompt.tab.clone(),
        tool: prompt.tool.clone(),
        target: prompt.target.clone(),
        folder: prompt.folder.clone(),
        detail: prompt.detail.clone(),
        seconds: 1,
    };
    let plain = approval.parameters().iter().all(|text| {
        !text.chars().any(|c| c != '\n' && disguising(c)) && mask(text, secrets) == **text
    });
    (plain && approval.within_limits()).then_some(approval)
}

/// Whatever an app started as administrator starts is an administrator session
/// too, and those are not the phone's business, so it may start and stop nothing.
fn refuse_as_administrator(elevated: bool) -> Result<(), WireCode> {
    if elevated {
        return Err(WireCode::PermissionDenied);
    }
    Ok(())
}

/// What the notification says a phone did.
fn activity_text<'a>(activity: Activity, project: &'a str) -> Text<'a> {
    match activity {
        Activity::Connected => Text::PhoneConnected,
        Activity::TerminalOpened => Text::PhoneOpenedTerminal,
        Activity::Typing => Text::PhoneTyping,
        Activity::Answered { allow: true } => Text::PhoneAllowed,
        Activity::Answered { allow: false } => Text::PhoneDenied,
        Activity::Project { action, .. } => match action {
            ProjectAction::Start => Text::PhoneStarted { name: project },
            ProjectAction::Stop => Text::PhoneStopped { name: project },
            ProjectAction::Restart => Text::PhoneRestarted { name: project },
        },
    }
}

/// Runs of one project listed to a phone (the protocol allows 256).
const MAX_LOGS: usize = 50;

/// What the phone is told of a failure: the kind, never the message.
fn wire(error: AppError) -> WireCode {
    match error.code {
        ErrorCode::NotFound => WireCode::NotFound,
        ErrorCode::InvalidInput => WireCode::InvalidInput,
        ErrorCode::AlreadyRunning => WireCode::AlreadyRunning,
        _ => WireCode::Io,
    }
}

/// The session, if it is one a phone may see (the same rule as the snapshot's).
fn watchable(app: &AppState, session_id: &str) -> Option<()> {
    app.engine
        .info(session_id)
        .is_some_and(|info| shown(&info))
        .then_some(())
}

fn empty() -> Body {
    Body::Snapshot {
        projects: Vec::new(),
        sessions: Vec::new(),
        ports: Vec::new(),
        health: Health {
            app_memory_mb: 0,
            cpu_percent: 0,
            memory_used_percent: 0,
        },
    }
}

fn build(app: &AppState, system: &mut System) -> Body {
    // Only the user's own local sessions: an SSH session's output may hold
    // anything, and an administrator session is not the phone's business.
    let visible: Vec<_> = app.engine.list().into_iter().filter(shown).collect();
    let projects = app.store.lock().projects.clone();
    let projects = projects
        .into_iter()
        .map(|project| {
            let latest = visible
                .iter()
                .filter(|s| s.project_id.as_deref() == Some(project.id.as_str()))
                .max_by_key(|s| s.started_at);
            let state = project_state(latest);
            ProjectInfo {
                id: project.id,
                name: project.name,
                state,
            }
        })
        .collect();
    let sessions = visible.iter().map(session_view).collect();
    // A port that belongs to an administrator or SSH session is not listed.
    let hidden: Vec<String> = app
        .engine
        .list()
        .into_iter()
        .filter(|info| !shown(info))
        .map(|info| info.id)
        .collect();
    let ports = app
        .list_ports()
        .map(|rows| {
            rows.into_iter()
                .filter(|row| {
                    row.session_id
                        .as_ref()
                        .is_none_or(|id| !hidden.contains(id))
                })
                .map(|row| PortInfo {
                    port: row.port,
                    pid: row.pid,
                    process: row.process.unwrap_or_default(),
                })
                .collect()
        })
        .unwrap_or_default();
    Body::Snapshot {
        projects,
        sessions,
        ports,
        health: health(system),
    }
}

/// Whether a session may be shown on a phone: the user's own, local ones.
/// An SSH session's output may hold anything, and an administrator session
/// (also one inherited from an administrator app) is not the phone's business.
fn shown(info: &crate::models::SessionInfo) -> bool {
    info.permission == Permission::User && !info.shell.is_ssh()
}

/// What a project is doing, from its newest shown session.
fn project_state(latest: Option<&crate::models::SessionInfo>) -> ProjectState {
    match latest {
        Some(s) if s.status == Status::Starting => ProjectState::Starting,
        Some(s) if s.status == Status::Running => match s.readiness {
            Some(Readiness::Starting) => ProjectState::Starting,
            Some(Readiness::Ready) | None => ProjectState::Ready,
        },
        _ => ProjectState::Stopped,
    }
}

/// A session as the phone sees it: no folder, command, process id or variable.
fn session_view(s: &crate::models::SessionInfo) -> SessionInfo {
    SessionInfo {
        id: s.id.clone(),
        name: s.name.clone(),
        shell: s.shell.id(),
        status: match s.status {
            Status::Exited => SessionStatus::Exited,
            Status::Starting | Status::Running => SessionStatus::Running,
        },
    }
}

fn health(system: &mut System) -> Health {
    system.refresh_cpu_usage();
    system.refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram());
    let me = Pid::from_u32(std::process::id());
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[me]),
        true,
        ProcessRefreshKind::nothing().with_memory(),
    );
    let total = system.total_memory();
    let used = system.used_memory();
    let percent = |part: u64, whole: u64| -> u8 {
        part.saturating_mul(100)
            .checked_div(whole)
            .map_or(0, |value| u8::try_from(value.min(100)).unwrap_or(100))
    };
    let app_memory = system.process(me).map_or(0, |p| p.memory());
    Health {
        app_memory_mb: u32::try_from(app_memory / (1024 * 1024)).unwrap_or(u32::MAX),
        cpu_percent: u8::try_from(system.global_cpu_usage().round().clamp(0.0, 100.0) as u32)
            .unwrap_or(100),
        memory_used_percent: percent(used, total),
    }
}

/// The certificate's key is kept under the user's own Windows protection.
pub(super) struct Protected;

impl Seal for Protected {
    fn seal(&self, data: &[u8], entropy: &[u8]) -> io::Result<Vec<u8>> {
        platform::data_protector().protect(data, entropy)
    }

    fn unseal(&self, data: &[u8], entropy: &[u8]) -> io::Result<Vec<u8>> {
        platform::data_protector().unprotect(data, entropy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::SessionInfo as Session;
    use serde_json::json;

    /// An SSH host is named by its id in `hosts.json`, a UUID.
    const SSH: &str = "ssh:6f1c1f0e-3a54-4f0b-9a6e-0d6c7c1f2a11";

    fn session(permission: &str, shell: &str, status: &str, readiness: Option<&str>) -> Session {
        let mut value = json!({
            "id": "s1", "name": "dev", "shell": shell,
            "directory": "C:\\Secret\\Folder", "permission": permission,
            "status": status, "pid": 4242, "projectId": null, "startedAt": 1,
            "exitCode": null, "cwd": "C:\\Secret\\Elsewhere",
        });
        if let Some(readiness) = readiness {
            value["readiness"] = json!(readiness);
        }
        serde_json::from_value(value).expect("a session")
    }

    #[test]
    fn administrator_and_ssh_sessions_are_not_visible_to_a_phone() {
        for permission in ["user", "administrator", "inherited-administrator"] {
            for shell in ["pwsh", "powershell", "cmd", "git-bash", "wsl:Ubuntu", SSH] {
                let info = session(permission, shell, "running", None);
                let wanted = permission == "user" && !shell.starts_with("ssh:");
                assert_eq!(shown(&info), wanted, "{permission} {shell}");
            }
        }
    }

    #[test]
    fn an_administrator_app_starts_nothing_for_a_phone() {
        assert_eq!(
            refuse_as_administrator(true),
            Err(WireCode::PermissionDenied)
        );
        assert_eq!(refuse_as_administrator(false), Ok(()));
    }

    #[test]
    fn snapshots_hold_no_secret() {
        let info = session("user", "pwsh", "running", Some("ready"));
        let text = serde_json::to_string(&session_view(&info)).expect("json");
        // Only the id, the name, the shell and whether it runs.
        for leaked in ["Secret", "4242", "directory", "cwd", "pid", "env"] {
            assert!(!text.contains(leaked), "{leaked} is in {text}");
        }
        assert_eq!(
            text,
            r#"{"id":"s1","name":"dev","shell":"pwsh","status":"running"}"#
        );
    }

    #[test]
    fn a_project_is_ready_when_its_newest_session_is_up_and_stopped_otherwise() {
        let running = session("user", "pwsh", "running", None);
        let starting = session("user", "pwsh", "running", Some("starting"));
        let ready = session("user", "pwsh", "running", Some("ready"));
        let waiting = session("user", "pwsh", "starting", None);
        let ended = session("user", "pwsh", "exited", None);
        assert_eq!(project_state(None), ProjectState::Stopped);
        assert_eq!(project_state(Some(&ended)), ProjectState::Stopped);
        assert_eq!(project_state(Some(&running)), ProjectState::Ready);
        assert_eq!(project_state(Some(&ready)), ProjectState::Ready);
        assert_eq!(project_state(Some(&starting)), ProjectState::Starting);
        assert_eq!(project_state(Some(&waiting)), ProjectState::Starting);
    }

    fn prompt(detail: &str) -> crate::mcp::approval::Prompt {
        crate::mcp::approval::Prompt {
            id: 7,
            tab: Some("وكيل".into()),
            tool: "run_command".into(),
            target: "main".into(),
            detail: detail.into(),
            deadline: 60_000,
            folder: Some("C:\\code\\web".into()),
            session: None,
        }
    }

    #[test]
    fn a_phone_is_shown_an_agents_request_word_for_word() {
        let shown = approval_view(&prompt("npm test -- \"a  b\""), &[]).expect("shown");
        assert_eq!(shown.approval_id, "7");
        assert_eq!(shown.detail, "npm test -- \"a  b\"");
        assert_eq!(shown.folder.as_deref(), Some("C:\\code\\web"));
        assert!(approval_view(&prompt("Stop a (PID 1)\nStop b (PID 2)"), &[]).is_some());
    }

    #[test]
    fn a_request_a_phone_cannot_show_whole_or_that_holds_a_secret_stays_on_the_pc() {
        let secrets = ["hunter2-token".to_owned()];
        for detail in [
            "curl -H hunter2-token".to_owned(),
            "dir \u{202e}txt.exe".into(),
            "dir\u{200b}".into(),
            "dir\u{1b}[8m".into(),
            "a".repeat(8193),
        ] {
            assert_eq!(
                approval_view(&prompt(&detail), &secrets),
                None,
                "{detail:?}"
            );
        }
        let mut in_folder = prompt("dir");
        in_folder.folder = Some("C:\\hunter2-token".into());
        assert_eq!(approval_view(&in_folder, &secrets), None);
    }

    #[test]
    fn the_seconds_left_are_rounded_up_and_none_are_left_at_the_deadline() {
        let left = |deadline, now, session: Option<&str>| {
            let prompt = crate::mcp::approval::Prompt {
                deadline,
                session: session.map(str::to_owned),
                ..prompt("dir")
            };
            seconds_left(&prompt, now)
        };
        assert_eq!(left(60_000, 0, None), Some(60));
        assert_eq!(left(60_000, 59_001, None), Some(1));
        assert_eq!(left(60_000, 60_000, None), None);
        assert_eq!(left(60_000, 61_000, None), None);
        // A clock that was set back can't promise more than there is.
        assert_eq!(left(9_000_000, 0, None), Some(60));
        // An agent's own question has the protocol's ten minutes.
        assert_eq!(left(9_000_000, 0, Some("tab")), Some(600));
    }
}
