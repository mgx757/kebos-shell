use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A shell, stored and sent as its id: `powershell`, `cmd`, `pwsh`, `git-bash`
/// `wsl:<distribution>` or `ssh:<host id>`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Shell {
    Powershell,
    Cmd,
    Pwsh,
    GitBash,
    Wsl(String),
    /// An SSH host, by its id in `hosts.json`.
    Ssh(String),
}

impl Shell {
    pub fn label(&self) -> String {
        match self {
            Self::Powershell => "PowerShell".into(),
            Self::Cmd => "Command Prompt".into(),
            Self::Pwsh => "PowerShell 7".into(),
            Self::GitBash => "Git Bash".into(),
            Self::Wsl(name) => name.clone(),
            Self::Ssh(_) => "SSH".into(),
        }
    }

    pub fn id(&self) -> String {
        match self {
            Self::Powershell => "powershell".into(),
            Self::Cmd => "cmd".into(),
            Self::Pwsh => "pwsh".into(),
            Self::GitBash => "git-bash".into(),
            Self::Wsl(name) => format!("wsl:{name}"),
            Self::Ssh(host) => format!("ssh:{host}"),
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        match id {
            "powershell" => Some(Self::Powershell),
            "cmd" => Some(Self::Cmd),
            "pwsh" => Some(Self::Pwsh),
            "git-bash" => Some(Self::GitBash),
            _ => id
                .strip_prefix("wsl:")
                .filter(|name| Self::valid_distribution(name))
                .map(|name| Self::Wsl(name.into()))
                .or_else(|| {
                    id.strip_prefix("ssh:")
                        .filter(|host| crate::logs::valid_project_id(host))
                        .map(|host| Self::Ssh(host.into()))
                }),
        }
    }

    /// A name that is safe on a command line and in the session's label. It may
    /// not start with `-` (it would read as an option of `wsl.exe`) or `.`.
    pub fn valid_distribution(name: &str) -> bool {
        (1..=64).contains(&name.len())
            && !name.starts_with(['-', '.'])
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    }

    pub fn is_wsl(&self) -> bool {
        matches!(self, Self::Wsl(_))
    }

    pub fn is_ssh(&self) -> bool {
        matches!(self, Self::Ssh(_))
    }
}

impl Serialize for Shell {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.id())
    }
}

impl<'de> Deserialize<'de> for Shell {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let id = String::deserialize(deserializer)?;
        Self::parse(&id).ok_or_else(|| serde::de::Error::custom("unknown shell id"))
    }
}

/// Whether a project run that fails is started again automatically.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Restart {
    #[default]
    Never,
    OnFailure,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub directory: String,
    pub command: String,
    pub shell: Shell,
    /// Absent from projects.json files written before 0.2.0.
    #[serde(default)]
    pub restart: Restart,
    /// Added to the inherited environment at start. Absent before schema 3.
    #[serde(default)]
    pub env: Vec<EnvVar>,
    /// Run the PowerShell profile (PowerShell and PowerShell 7 only).
    #[serde(default)]
    pub load_profile: bool,
    /// Notify when a run ends unexpectedly. Absent before schema 4: on.
    #[serde(default = "default_alert_on_crash")]
    pub alert_on_crash: bool,
    /// Notify when CPU stays at or above this share (1–100) for 30 s.
    #[serde(default)]
    pub alert_cpu_percent: Option<u32>,
    /// Notify when memory reaches this many MB (1–65,536).
    #[serde(default)]
    pub alert_memory_mb: Option<u32>,
}

fn default_alert_on_crash() -> bool {
    true
}

/// What a stack waits for after starting a member, before it starts the next.
/// Stored as `ready`, `started`, `exit0` or `delay:<seconds>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitFor {
    /// The project opened a port.
    Ready,
    /// Nothing: the next member starts straight away.
    Started,
    /// A setup step that must end with exit code 0.
    Exit0,
    /// A fixed number of seconds.
    Delay(u32),
}

impl WaitFor {
    pub const MAX_DELAY: u32 = 3600;

    pub fn id(self) -> String {
        match self {
            Self::Ready => "ready".into(),
            Self::Started => "started".into(),
            Self::Exit0 => "exit0".into(),
            Self::Delay(seconds) => format!("delay:{seconds}"),
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        match id {
            "ready" => Some(Self::Ready),
            "started" => Some(Self::Started),
            "exit0" => Some(Self::Exit0),
            _ => id
                .strip_prefix("delay:")
                .filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
                .and_then(|n| n.parse().ok())
                .filter(|n| (1..=Self::MAX_DELAY).contains(n))
                .map(Self::Delay),
        }
    }
}

impl Serialize for WaitFor {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.id())
    }
}

impl<'de> Deserialize<'de> for WaitFor {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let id = String::deserialize(deserializer)?;
        Self::parse(&id).ok_or_else(|| serde::de::Error::custom("unknown waitFor value"))
    }
}

pub const DEFAULT_STACK_TIMEOUT: u32 = 120;

fn default_stack_timeout() -> u32 {
    DEFAULT_STACK_TIMEOUT
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StackMember {
    pub project_id: String,
    pub wait_for: WaitFor,
    /// How long `ready` and `exit0` may take, in seconds.
    #[serde(default = "default_stack_timeout")]
    pub timeout_sec: u32,
}

/// Projects started in order, each after the one before it is far enough along.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Stack {
    pub id: String,
    pub name: String,
    pub members: Vec<StackMember>,
}

/// One member of a stack as Start all and Stop all see it.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MemberState {
    Idle,
    /// Its turn hasn't come yet.
    Waiting,
    /// Started; the stack waits for what the member's `waitFor` names.
    Starting,
    Ready,
    Failed,
    Stopping,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum StackPhase {
    Idle,
    Starting,
    /// Every member started and reached its `waitFor`.
    Started,
    /// A member failed or timed out; the members after it were not started.
    Failed,
    Stopping,
}

impl StackPhase {
    pub fn busy(self) -> bool {
        matches!(self, Self::Starting | Self::Stopping)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MemberStatus {
    pub project_id: String,
    pub state: MemberState,
    /// Why the member failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StackStatus {
    pub stack_id: String,
    pub phase: StackPhase,
    pub members: Vec<MemberStatus>,
}

/// One project variable. A secret's value travels only from the UI to the back
/// end: `projects.json` and every response hold `isSet` and no `value`.
#[derive(Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EnvVar {
    pub name: String,
    /// A secret sent without a value keeps the one already stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(default)]
    pub secret: bool,
    #[serde(default)]
    pub is_set: bool,
}

/// By hand, so a value can't reach a log or a panic through `{:?}`.
impl std::fmt::Debug for EnvVar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EnvVar")
            .field("name", &self.name)
            .field("secret", &self.secret)
            .field("is_set", &self.is_set)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SessionStatus {
    /// An elevated session waiting for Windows UAC and its host.
    Starting,
    Running,
    Exited,
}

/// The Windows permission a session's shell actually runs with.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Permission {
    User,
    /// Elevated through UAC for this session only.
    Administrator,
    /// An ordinary session of an app that was itself started as administrator.
    InheritedAdministrator,
}

/// Whether every process of the session is held by a Job Object.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Containment {
    Job,
    #[default]
    BestEffort,
    /// `wsl.exe` is in a job, but Linux processes never are: Stop ends them, and
    /// they can outlive a crash of the app.
    WslBestEffort,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum RestartState {
    #[default]
    Idle,
    /// A restart is scheduled.
    Waiting,
    /// The restart limit was reached.
    GaveUp,
}

/// Whether a running project has opened its first port yet.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Readiness {
    Starting,
    Ready,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub id: String,
    pub name: String,
    pub shell: Shell,
    pub directory: String,
    pub permission: Permission,
    pub status: SessionStatus,
    pub pid: Option<u32>,
    pub project_id: Option<String>,
    pub started_at: u64,
    pub exit_code: Option<u32>,
    #[serde(default)]
    pub containment: Containment,
    /// Automatic restarts that led to this run (0 for a run the user started).
    #[serde(default)]
    pub restart_count: u32,
    #[serde(default)]
    pub restart_state: RestartState,
    /// When a waiting restart fires, in milliseconds since the Unix epoch.
    #[serde(default)]
    pub restart_at: Option<u64>,
    /// The folder the shell last reported. Absent until it reports one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// Absent for what the monitor can't see: interactive and WSL sessions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readiness: Option<Readiness>,
    /// Kept running after the window closes. A session that is pinned but not
    /// yet `hosted` moves to the host the next time it starts.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// Runs in the pinned-session host rather than in this process.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hosted: bool,
}

/// How "Pin session" treats a session that runs in the window.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PinMode {
    /// Restart it in the host now if it is idle; otherwise ask.
    Auto,
    /// Restart it in the host now, stopping whatever it runs.
    RestartNow,
    /// Keep it here and move it when it next starts.
    OnNextStart,
}

/// What pinning did.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PinResult {
    /// The session as it is now; `None` when the user has to choose first.
    pub session: Option<SessionInfo>,
    /// The session the new one replaced in its tab, after a restart.
    pub replaced: Option<String>,
    /// A command is running: nothing changed, the window asks what to do.
    pub busy: bool,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputChunk {
    pub seq: u64,
    pub data: Vec<u8>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputEvent {
    pub id: String,
    pub chunk: OutputChunk,
}

/// A session's in-memory history, for tests (the app sends raw frames).
#[cfg(test)]
pub struct OutputSnapshot {
    pub chunks: Vec<OutputChunk>,
}

/// The result of `attach_output`. Output itself arrives as raw frames.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachedOutput {
    pub subscription: u64,
    /// Earlier output was trimmed from the in-memory history.
    pub truncated: bool,
}

/// Global CPU and memory, sampled every second in its own small event.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemUsage {
    pub cpu: f32,
    pub used_memory: u64,
    pub total_memory: u64,
    pub gpu: Option<crate::gpu::GpuUsage>,
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceSnapshot {
    pub cpu: f32,
    pub used_memory: u64,
    pub total_memory: u64,
    pub process_count: usize,
    pub projects: Vec<ProjectResource>,
    pub sampled_at: u64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectResource {
    pub project_id: String,
    pub pid: u32,
    pub cpu: f32,
    pub memory: u64,
    pub process_count: usize,
    /// Listening TCP ports of the project's processes, sorted and unique.
    pub ports: Vec<u16>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub version: String,
    pub storage_path: String,
    pub home_directory: String,
    pub elevated: bool,
    pub platform: String,
    pub storage_error: Option<String>,
    pub settings_error: Option<String>,
    /// The language the interface is shown in, from the `language` setting.
    pub language: crate::i18n::Lang,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bootstrap {
    pub info: AppInfo,
    pub projects: Vec<Project>,
    pub stacks: Vec<Stack>,
    /// Stacks that were started or stopped since the app opened.
    pub stack_statuses: Vec<StackStatus>,
    pub sessions: Vec<SessionInfo>,
    pub resources: ResourceSnapshot,
    pub shells: Vec<crate::shell_detect::ShellEntry>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_ids_round_trip_and_the_two_old_values_keep_working() {
        for (shell, id) in [
            (Shell::Powershell, "powershell"),
            (Shell::Cmd, "cmd"),
            (Shell::Pwsh, "pwsh"),
            (Shell::GitBash, "git-bash"),
            (Shell::Wsl("Ubuntu-22.04".into()), "wsl:Ubuntu-22.04"),
            (
                Shell::Ssh("6f1c2a3e-8b44-4c55-9d66-0a1b2c3d4e5f".into()),
                "ssh:6f1c2a3e-8b44-4c55-9d66-0a1b2c3d4e5f",
            ),
        ] {
            let json = format!("\"{id}\"");
            assert_eq!(serde_json::to_string(&shell).unwrap(), json);
            assert_eq!(serde_json::from_str::<Shell>(&json).unwrap(), shell);
        }
        for id in [
            "bash",
            "wsl:",
            "wsl:has space",
            "wsl:a\"b",
            "wsl:a;b",
            "ssh:",
            "ssh:-oProxyCommand=x",
            "ssh:not-a-uuid",
            "PowerShell",
        ] {
            assert_eq!(Shell::parse(id), None, "{id}");
        }
    }

    #[test]
    fn wait_for_values_round_trip_and_bad_delays_are_refused() {
        for (wait, id) in [
            (WaitFor::Ready, "ready"),
            (WaitFor::Started, "started"),
            (WaitFor::Exit0, "exit0"),
            (WaitFor::Delay(5), "delay:5"),
            (WaitFor::Delay(3600), "delay:3600"),
        ] {
            let json = format!("\"{id}\"");
            assert_eq!(serde_json::to_string(&wait).unwrap(), json);
            assert_eq!(serde_json::from_str::<WaitFor>(&json).unwrap(), wait);
        }
        for id in [
            "delay:0",
            "delay:3601",
            "delay:",
            "delay:-1",
            "delay:+5",
            "delay: 5",
            "Ready",
            "exit1",
        ] {
            assert_eq!(WaitFor::parse(id), None, "{id}");
        }
    }

    fn session(
        permission: Permission,
        status: SessionStatus,
        containment: Containment,
        restart_state: RestartState,
    ) -> SessionInfo {
        SessionInfo {
            id: "4b7f3c1e-0000-4000-8000-000000000001".into(),
            name: "PowerShell 01".into(),
            shell: Shell::Powershell,
            directory: r"C:\Users\dev".into(),
            permission,
            status,
            pid: Some(4242),
            project_id: None,
            started_at: 1_700_000_000,
            exit_code: None,
            containment,
            restart_count: 0,
            restart_state,
            restart_at: None,
            cwd: None,
            readiness: None,
            pinned: false,
            hosted: false,
        }
    }

    /// The exact JSON that 0.2.0 sent for each kind of session, when every one of
    /// these fields was a string. A renamed variant would break the frontend.
    #[test]
    fn session_info_json_is_unchanged_from_0_2_0() {
        let head = r#"{"id":"4b7f3c1e-0000-4000-8000-000000000001","name":"PowerShell 01","shell":"powershell","directory":"C:\\Users\\dev","#;
        let cases = [
            (
                session(
                    Permission::User,
                    SessionStatus::Running,
                    Containment::Job,
                    RestartState::Idle,
                ),
                r#""permission":"user","status":"running","pid":4242,"projectId":null,"startedAt":1700000000,"exitCode":null,"containment":"job","restartCount":0,"restartState":"idle","restartAt":null}"#,
            ),
            (
                session(
                    Permission::Administrator,
                    SessionStatus::Starting,
                    Containment::BestEffort,
                    RestartState::Idle,
                ),
                r#""permission":"administrator","status":"starting","pid":4242,"projectId":null,"startedAt":1700000000,"exitCode":null,"containment":"best-effort","restartCount":0,"restartState":"idle","restartAt":null}"#,
            ),
            (
                SessionInfo {
                    project_id: Some("p".into()),
                    exit_code: Some(3),
                    restart_count: 2,
                    restart_at: Some(1_700_000_004_000),
                    ..session(
                        Permission::InheritedAdministrator,
                        SessionStatus::Exited,
                        Containment::Job,
                        RestartState::Waiting,
                    )
                },
                r#""permission":"inherited-administrator","status":"exited","pid":4242,"projectId":"p","startedAt":1700000000,"exitCode":3,"containment":"job","restartCount":2,"restartState":"waiting","restartAt":1700000004000}"#,
            ),
            (
                SessionInfo {
                    exit_code: Some(1),
                    restart_count: 3,
                    ..session(
                        Permission::User,
                        SessionStatus::Exited,
                        Containment::BestEffort,
                        RestartState::GaveUp,
                    )
                },
                r#""permission":"user","status":"exited","pid":4242,"projectId":null,"startedAt":1700000000,"exitCode":1,"containment":"best-effort","restartCount":3,"restartState":"gave-up","restartAt":null}"#,
            ),
        ];
        for (info, tail) in cases {
            let expected = format!("{head}{tail}");
            assert_eq!(serde_json::to_string(&info).unwrap(), expected);
            // The elevated host sends SessionInfo back over its pipe.
            let parsed: SessionInfo = serde_json::from_str(&expected).unwrap();
            assert_eq!(serde_json::to_string(&parsed).unwrap(), expected);
        }
        // A 0.1.x elevated host omitted the fields added in 0.2.0.
        let old = format!(
            r#"{head}"permission":"administrator","status":"running","pid":1,"projectId":null,"startedAt":1,"exitCode":null}}"#
        );
        let parsed: SessionInfo = serde_json::from_str(&old).unwrap();
        assert_eq!(parsed.containment, Containment::BestEffort);
        assert_eq!(parsed.restart_state, RestartState::Idle);
    }
}
