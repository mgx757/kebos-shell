use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Shell {
    Powershell,
    Cmd,
}

impl Shell {
    pub fn label(self) -> &'static str {
        match self {
            Self::Powershell => "PowerShell",
            Self::Cmd => "Command Prompt",
        }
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
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bootstrap {
    pub info: AppInfo,
    pub projects: Vec<Project>,
    pub sessions: Vec<SessionInfo>,
    pub resources: ResourceSnapshot,
}

#[cfg(test)]
mod tests {
    use super::*;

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
