//! Errors returned to the frontend. Each one carries a closed [`ErrorCode`] and
//! the English message the user sees, and is sent as `{ "code", "message" }`.
use serde::{ser::SerializeStruct, Serialize, Serializer};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// A session, project or log is gone.
    NotFound,
    /// Starting a project that is running.
    AlreadyRunning,
    /// Editing or removing a running project.
    MustStopFirst,
    /// The 32-process limit.
    LimitReached,
    /// Validation failures: name, directory, command, dimensions, sizes.
    InvalidInput,
    /// An unknown or restricted permission mode.
    PermissionUnavailable,
    /// The user declined UAC, or elevation failed.
    UacDeclined,
    /// Reading or writing `projects.json`, logs or settings.
    Storage,
    /// The app is closing.
    ShuttingDown,
    /// A stop of the same session is already in progress.
    Busy,
    /// The shell a session or project asks for is not on this machine.
    ShellUnavailable,
    /// Any other operating-system failure.
    Io,
    /// `ssh.exe` (the Windows OpenSSH Client) is not on this machine.
    SshNotInstalled,
    /// An update can't install while pinned sessions run.
    PinnedSessionsRunning,
    /// An update can't install while the app runs as administrator.
    UpdateWhileElevated,
    /// This operating system has no implementation of the feature yet.
    UnsupportedPlatform,
    /// The limit of agents running at once.
    AgentLimit,
    /// An agent changed files after its work was reviewed.
    ReviewOutdated,
    /// A merge would overwrite files with changes in no commit.
    MergeBlocked,
    /// Git has no name or email for the commit.
    GitIdentity,
    /// Git is too old to work out a merge.
    GitTooOld,
    /// The folder is in no Git repository.
    NoRepository,
    /// The repository has no commit yet.
    NoCommit,
    /// The repository has no branch checked out.
    NoBranch,
    /// An SSH server's key isn't trusted, or it changed.
    SshHostKey,
    /// An SSH server took no key, and this can't ask for a password.
    SshKeyNeeded,
    /// An SSH server did not answer.
    ServerUnreachable,
    /// A server stopped answering; what it was asked may have run.
    ServerTimeout,
    /// The server page only knows Linux.
    ServerUnsupported,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct AppError {
    pub code: ErrorCode,
    pub message: String,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotFound => "not_found",
            Self::AlreadyRunning => "already_running",
            Self::MustStopFirst => "must_stop_first",
            Self::LimitReached => "limit_reached",
            Self::InvalidInput => "invalid_input",
            Self::PermissionUnavailable => "permission_unavailable",
            Self::UacDeclined => "uac_declined",
            Self::Storage => "storage",
            Self::ShuttingDown => "shutting_down",
            Self::Busy => "busy",
            Self::ShellUnavailable => "shell_unavailable",
            Self::Io => "io",
            Self::SshNotInstalled => "ssh_not_installed",
            Self::PinnedSessionsRunning => "pinned_sessions_running",
            Self::UpdateWhileElevated => "update_while_elevated",
            Self::UnsupportedPlatform => "unsupported_platform",
            Self::AgentLimit => "agent_limit",
            Self::ReviewOutdated => "review_outdated",
            Self::MergeBlocked => "merge_blocked",
            Self::GitIdentity => "git_identity",
            Self::GitTooOld => "git_too_old",
            Self::NoRepository => "no_repository",
            Self::NoCommit => "no_commit",
            Self::NoBranch => "no_branch",
            Self::SshHostKey => "ssh_host_key",
            Self::SshKeyNeeded => "ssh_key_needed",
            Self::ServerUnreachable => "server_unreachable",
            Self::ServerTimeout => "server_timeout",
            Self::ServerUnsupported => "server_unsupported",
        }
    }
}

/// Logs a command's error before it goes to the frontend: the command name and
/// the code only, since a message can quote what the user typed.
pub fn reported<T>(command: &str, result: AppResult<T>) -> AppResult<T> {
    if let Err(error) = &result {
        tracing::warn!(command, code = error.code.as_str(), "command failed");
    }
    result
}

impl AppError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::NotFound, message)
    }
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidInput, message)
    }
    pub fn storage(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Storage, message)
    }
    pub fn io(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Io, message)
    }
    pub fn unsupported_platform() -> Self {
        Self::new(
            ErrorCode::UnsupportedPlatform,
            "This is not available on this operating system yet.",
        )
    }
}

impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut error = serializer.serialize_struct("AppError", 2)?;
        error.serialize_field("code", &self.code)?;
        error.serialize_field("message", &self.message)?;
        error.end()
    }
}

/// The elevated-host protocol and run-log notes carry plain text.
impl From<AppError> for String {
    fn from(error: AppError) -> Self {
        error.message
    }
}

pub type AppResult<T> = Result<T, AppError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_as_code_and_bare_message() {
        let error = AppError::new(
            ErrorCode::MustStopFirst,
            "Stop the project before removing it.",
        );
        assert_eq!(
            serde_json::to_string(&error).unwrap(),
            r#"{"code":"must_stop_first","message":"Stop the project before removing it."}"#
        );
        assert_eq!(error.to_string(), "Stop the project before removing it.");
        for (code, text) in [
            (ErrorCode::NotFound, "not_found"),
            (ErrorCode::AlreadyRunning, "already_running"),
            (ErrorCode::LimitReached, "limit_reached"),
            (ErrorCode::InvalidInput, "invalid_input"),
            (ErrorCode::PermissionUnavailable, "permission_unavailable"),
            (ErrorCode::UacDeclined, "uac_declined"),
            (ErrorCode::Storage, "storage"),
            (ErrorCode::ShuttingDown, "shutting_down"),
            (ErrorCode::Busy, "busy"),
            (ErrorCode::ShellUnavailable, "shell_unavailable"),
            (ErrorCode::Io, "io"),
            (ErrorCode::UpdateWhileElevated, "update_while_elevated"),
            (ErrorCode::UnsupportedPlatform, "unsupported_platform"),
        ] {
            assert_eq!(serde_json::to_value(code).unwrap(), text);
            assert_eq!(code.as_str(), text);
        }
    }
}
