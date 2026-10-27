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

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub id: String,
    pub name: String,
    pub shell: Shell,
    pub directory: String,
    pub permission: String,
    pub status: String,
    pub pid: Option<u32>,
    pub project_id: Option<String>,
    pub started_at: u64,
    pub exit_code: Option<u32>,
    /// "job" when every process of the session is held by a Job Object, otherwise "best-effort".
    #[serde(default = "default_containment")]
    pub containment: String,
    /// Automatic restarts that led to this run (0 for a run the user started).
    #[serde(default)]
    pub restart_count: u32,
    /// "idle", "waiting" (a restart is scheduled) or "gave-up" (the limit was reached).
    #[serde(default = "default_restart_state")]
    pub restart_state: String,
    /// When a waiting restart fires, in milliseconds since the Unix epoch.
    #[serde(default)]
    pub restart_at: Option<u64>,
}

fn default_containment() -> String {
    "best-effort".into()
}

fn default_restart_state() -> String {
    "idle".into()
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

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputSnapshot {
    pub chunks: Vec<OutputChunk>,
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
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bootstrap {
    pub info: AppInfo,
    pub projects: Vec<Project>,
    pub sessions: Vec<SessionInfo>,
    pub resources: ResourceSnapshot,
}
