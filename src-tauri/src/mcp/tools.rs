//! The tools an agent can call. The read-only ones show only what the window
//! already shows: administrator sessions are not listed and cannot be named,
//! and every secret value is masked in what is returned. The actions (see
//! `actions`) also need the "Allow actions" setting and the user's approval
//! each time.
use super::{
    approval::{Decision, Request},
    protocol::Outcome,
    text::{keep_tail, last_lines, mask, plain},
};
use crate::{
    engine::Block,
    models::{Permission, SessionInfo, SessionStatus, Shell},
};
use serde_json::{json, Value};

/// The most one response may carry.
pub const MAX_RESPONSE: usize = 256 * 1024;
/// The most lines `read_output` returns.
pub const MAX_LINES: usize = 500;
const DEFAULT_LINES: usize = 100;
/// Raw bytes read from the end of a session's history to find those lines.
pub const TAIL_BYTES: usize = 512 * 1024;
/// List results are cut at this many rows.
const MAX_ROWS: usize = 500;
/// The longest error line returned for a project, in characters.
const ERROR_CHARS: usize = 200;

pub const NAMES: [&str; 10] = [
    "list_sessions",
    "read_output",
    "last_command",
    "last_failed_command",
    "list_projects",
    "list_ports",
    "run_command",
    "start_project",
    "stop_project",
    "free_port",
];

/// The tools that change something; each needs the user's approval.
pub const ACTIONS: [&str; 4] = ["run_command", "start_project", "stop_project", "free_port"];

/// A session as the tools see it.
pub struct SessionView {
    pub info: SessionInfo,
    /// At its prompt with nothing running.
    pub idle: bool,
    /// Its tab shows the "!" of a program that waits for approval.
    pub attention: bool,
    pub branch: Option<String>,
}

pub struct ProjectView {
    pub id: String,
    pub name: String,
    pub directory: String,
    /// The command line it runs, as the user wrote it.
    pub command: String,
    /// How many environment variables it sets.
    pub variables: usize,
    /// Its newest session, if it has run.
    pub session: Option<SessionInfo>,
}

pub struct PortView {
    pub port: u16,
    pub process: Option<String>,
    pub session_id: Option<String>,
    pub project_id: Option<String>,
}

/// What the app offers the tools. The real one reads the engine; a test's own
/// supplies a fixed set. Nothing here is filtered: the tools do that.
pub trait Source: Send + Sync {
    fn sessions(&self) -> Vec<SessionView>;
    /// The newest raw bytes of a session's history.
    fn output_tail(&self, id: &str, bytes: usize) -> Option<Vec<u8>>;
    fn block(&self, id: &str, failed: bool) -> Option<Block>;
    fn projects(&self) -> Vec<ProjectView>;
    fn ports(&self) -> Result<Vec<PortView>, String>;
    /// Every known secret value, to be masked in what is returned.
    fn secrets(&self) -> Vec<String>;
    /// The "Let agents read SSH sessions" setting.
    fn read_ssh(&self) -> bool;

    // The actions. A source that doesn't override these refuses them all.

    /// The "Allow actions (with approval)" setting.
    fn actions_allowed(&self) -> bool {
        false
    }
    /// The name of the tab whose processes include `pid`, the agent's bridge.
    fn tab_of(&self, _pid: u32) -> Option<String> {
        None
    }
    /// Asks the user; blocks until they answer or the request times out.
    fn ask(&self, _request: Request) -> Decision {
        Decision::Denied
    }
    /// The shell waits at an empty prompt with nothing running.
    fn ready_for_command(&self, _id: &str) -> bool {
        false
    }
    /// The programs running inside the session's shell (`ssh`, `wsl`, a
    /// nested shell…), or `None` when that can't be told.
    fn inner_programs(&self, _id: &str) -> Option<Vec<String>> {
        None
    }
    /// Writes `line` and Enter, as block Rerun does.
    fn write_command(&self, _id: &str, _line: &str) -> Result<(), String> {
        Err(NO_ACTIONS.into())
    }
    fn start_project(&self, _id: &str) -> Result<(), String> {
        Err(NO_ACTIONS.into())
    }
    fn stop_project(&self, _id: &str) -> Result<(), String> {
        Err(NO_ACTIONS.into())
    }
    /// The processes listening on `port`, each with why it may not be stopped.
    fn port_holders(&self, _port: u16) -> Result<Vec<Holder>, String> {
        Err(NO_ACTIONS.into())
    }
    /// Stops `pid` and its children through the Free port rules.
    fn stop_port_holder(&self, _pid: u32, _port: u16) -> Result<(), String> {
        Err(NO_ACTIONS.into())
    }
}

/// A process that listens on a port, for `free_port`.
pub struct Holder {
    pub pid: u32,
    pub process: Option<String>,
    /// Processes it started that would stop with it.
    pub children: usize,
    /// Why the Free port rules refuse it, in the user's words.
    pub refusal: Option<String>,
}

const NO_ACTIONS: &str = "Actions are not available.";

/// Who may be seen: sessions of the user's own token only (an app that was
/// started as administrator has none), and SSH sessions only when the setting
/// lets agents read them.
pub fn visible(info: &SessionInfo, read_ssh: bool) -> bool {
    info.permission == Permission::User && (read_ssh || !info.shell.is_ssh())
}

/// The ids of the sessions an agent may see.
fn visible_ids(source: &dyn Source) -> Vec<String> {
    let read_ssh = source.read_ssh();
    source
        .sessions()
        .into_iter()
        .filter(|s| visible(&s.info, read_ssh))
        .map(|s| s.info.id)
        .collect()
}

/// What the call did, for the audit.
pub struct Verdict {
    pub allowed: bool,
    pub session: Option<String>,
}

pub(super) fn refused(message: &str, session: Option<String>) -> (Outcome, Verdict) {
    (
        Outcome::Failed {
            message: message.into(),
        },
        Verdict {
            allowed: false,
            session,
        },
    )
}

pub(super) fn done(text: String, session: Option<String>) -> (Outcome, Verdict) {
    (
        Outcome::Done { text },
        Verdict {
            allowed: true,
            session,
        },
    )
}

/// Answers one call from the bridge running as process `agent`.
pub fn call(source: &dyn Source, agent: u32, tool: &str, args: &Value) -> (Outcome, Verdict) {
    match tool {
        "list_sessions" => no_arguments(args).map_or_else(
            || refused("This tool takes no arguments.", None),
            |()| done(list_sessions(source), None),
        ),
        "list_projects" => no_arguments(args).map_or_else(
            || refused("This tool takes no arguments.", None),
            |()| list_projects(source),
        ),
        "list_ports" => no_arguments(args).map_or_else(
            || refused("This tool takes no arguments.", None),
            |()| list_ports(source),
        ),
        "read_output" => read_output(source, args),
        "last_command" => last_command(source, args, false),
        "last_failed_command" => last_command(source, args, true),
        "run_command" | "start_project" | "stop_project" | "free_port" => {
            actions::call(source, agent, tool, args)
        }
        _ => refused("Unknown tool.", None),
    }
}

fn no_arguments(args: &Value) -> Option<()> {
    match args {
        Value::Null => Some(()),
        Value::Object(map) if map.is_empty() => Some(()),
        _ => None,
    }
}

/// The session id in `args`, with the other arguments `allowed` permits.
pub(super) fn session_arg<'a>(args: &'a Value, allowed: &[&str]) -> Option<&'a str> {
    let map = args.as_object()?;
    if map
        .keys()
        .any(|k| k != "session_id" && !allowed.contains(&k.as_str()))
    {
        return None;
    }
    let id = map.get("session_id")?.as_str()?;
    (!id.is_empty() && id.len() <= 64).then_some(id)
}

/// The session `id` if it exists and may be seen. A session that may not be
/// seen looks exactly like one that does not exist.
pub(super) fn find(source: &dyn Source, id: &str) -> Option<SessionView> {
    let read_ssh = source.read_ssh();
    source
        .sessions()
        .into_iter()
        .find(|s| s.info.id == id && visible(&s.info, read_ssh))
}

pub(super) const NO_SESSION: &str = "No such session.";

fn shell_kind(shell: &Shell) -> &'static str {
    match shell {
        Shell::Powershell => "powershell",
        Shell::Cmd => "cmd",
        Shell::Pwsh => "pwsh",
        Shell::GitBash => "git-bash",
        Shell::Wsl(_) => "wsl",
        Shell::Ssh(_) => "ssh",
    }
}

fn list_sessions(source: &dyn Source) -> String {
    let read_ssh = source.read_ssh();
    let rows: Vec<Value> = source
        .sessions()
        .into_iter()
        .filter(|s| visible(&s.info, read_ssh))
        .take(MAX_ROWS)
        .map(|s| {
            let info = &s.info;
            let folder = info.cwd.as_deref().unwrap_or(&info.directory);
            json!({
                "id": info.id,
                "name": info.name,
                "shell": shell_kind(&info.shell),
                "folder": folder,
                "state": if info.status == SessionStatus::Exited {
                    "exited"
                } else if s.idle {
                    "idle"
                } else {
                    "busy"
                },
                "waitingForAttention": s.attention,
                "gitBranch": s.branch,
            })
        })
        .collect();
    Value::Array(rows).to_string()
}

fn read_output(source: &dyn Source, args: &Value) -> (Outcome, Verdict) {
    let Some(id) = session_arg(args, &["lines"]) else {
        return refused("Give session_id and, optionally, lines.", None);
    };
    let lines = match args.get("lines") {
        None | Some(Value::Null) => DEFAULT_LINES,
        Some(value) => match value.as_u64() {
            Some(n) if (1..=MAX_LINES as u64).contains(&n) => n as usize,
            _ => return refused("lines must be a whole number from 1 to 500.", None),
        },
    };
    if find(source, id).is_none() {
        return refused(NO_SESSION, None);
    }
    let Some(tail) = source.output_tail(id, TAIL_BYTES) else {
        return refused(NO_SESSION, None);
    };
    let text = last_lines(&plain(&tail), lines);
    let text = mask(&text, &source.secrets());
    done(keep_tail(&text, MAX_RESPONSE), Some(id.into()))
}

fn last_command(source: &dyn Source, args: &Value, failed: bool) -> (Outcome, Verdict) {
    let Some(id) = session_arg(args, &[]) else {
        return refused("Give session_id.", None);
    };
    if find(source, id).is_none() {
        return refused(NO_SESSION, None);
    }
    let Some(block) = source.block(id, failed) else {
        let text = if failed {
            "No failed command is recorded for this session."
        } else {
            "No command is recorded for this session. Its shell may not report commands."
        };
        return done(text.into(), Some(id.into()));
    };
    let secrets = source.secrets();
    let value = json!({
        "command": mask(&block.command, &secrets),
        "exitCode": block.exit_code,
        "durationMs": block.duration_ms,
        "output": mask(&block.output, &secrets),
    });
    done(keep_tail(&value.to_string(), MAX_RESPONSE), Some(id.into()))
}

/// The last non-empty line of `tail`, as a project's error line.
fn error_line(tail: &[u8], secrets: &[String]) -> Option<String> {
    let text = plain(tail);
    let line = text.lines().rev().find(|l| !l.trim().is_empty())?.trim();
    let line: String = line.chars().take(ERROR_CHARS).collect();
    Some(mask(&line, secrets))
}

fn list_projects(source: &dyn Source) -> (Outcome, Verdict) {
    // Only ports held by a session the user may see: a port an administrator
    // session opened is never tied to a project here.
    let read_ssh = source.read_ssh();
    let visible_ids = visible_ids(source);
    let ports: Vec<PortView> = source
        .ports()
        .unwrap_or_default()
        .into_iter()
        .filter(|p| {
            p.session_id
                .as_ref()
                .is_some_and(|id| visible_ids.contains(id))
        })
        .collect();
    let secrets = source.secrets();
    let rows: Vec<Value> = source
        .projects()
        .into_iter()
        .take(MAX_ROWS)
        .map(|p| {
            // A project's session is hidden like any other if it isn't the user's.
            let session = p.session.filter(|s| visible(s, read_ssh));
            let state = match &session {
                None => "stopped",
                Some(s) if s.status == SessionStatus::Starting => "starting",
                Some(s) if s.status == SessionStatus::Running => "running",
                Some(s) if s.exit_code.is_some_and(|c| c != 0) => "failed",
                Some(_) => "stopped",
            };
            let mut held: Vec<u16> = ports
                .iter()
                .filter(|port| port.project_id.as_deref() == Some(p.id.as_str()))
                .map(|port| port.port)
                .collect();
            held.sort_unstable();
            held.dedup();
            let last_error = session
                .as_ref()
                .filter(|_| state == "failed")
                .and_then(|s| source.output_tail(&s.id, 4096))
                .and_then(|tail| error_line(&tail, &secrets));
            json!({
                "name": p.name,
                "folder": p.directory,
                "state": state,
                "ports": held,
                "lastErrorLine": last_error,
            })
        })
        .collect();
    done(Value::Array(rows).to_string(), None)
}

fn list_ports(source: &dyn Source) -> (Outcome, Verdict) {
    let ports = match source.ports() {
        Ok(ports) => ports,
        Err(message) => return refused(&message, None),
    };
    let visible_ids = visible_ids(source);
    let names: Vec<(String, String)> = source
        .projects()
        .into_iter()
        .map(|p| (p.id, p.name))
        .collect();
    let rows: Vec<Value> = ports
        .into_iter()
        .take(MAX_ROWS)
        .map(|p| {
            // The owner of a port held by an administrator session is not named.
            let session = p.session_id.filter(|id| visible_ids.contains(id));
            let project = session.as_ref().and(p.project_id).and_then(|id| {
                names
                    .iter()
                    .find(|(project, _)| *project == id)
                    .map(|(_, name)| name.clone())
            });
            json!({
                "port": p.port,
                "process": p.process,
                "sessionId": session,
                "project": project,
            })
        })
        .collect();
    done(Value::Array(rows).to_string(), None)
}

/// The `tools/list` answer.
pub fn definitions() -> Value {
    let session = json!({
        "type": "object",
        "properties": {
            "session_id": {"type": "string", "description": "An id from list_sessions."}
        },
        "required": ["session_id"],
        "additionalProperties": false
    });
    let none = json!({"type": "object", "properties": {}, "additionalProperties": false});
    let read_only = json!({"readOnlyHint": true, "openWorldHint": false});
    let project = json!({
        "type": "object",
        "properties": {
            "name": {"type": "string", "description": "A project name from list_projects."}
        },
        "required": ["name"],
        "additionalProperties": false
    });
    json!([
        {
            "name": "list_sessions",
            "description": "List the terminal tabs open in OLUZA Shell: id, name, shell, current folder, idle or busy, whether it waits for attention, and Git branch.",
            "inputSchema": none,
            "annotations": read_only
        },
        {
            "name": "read_output",
            "description": "Read the last lines of a session's output, as plain text. Secret values are masked.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "session_id": {"type": "string", "description": "An id from list_sessions."},
                    "lines": {"type": "integer", "minimum": 1, "maximum": 500, "description": "How many lines from the end (default 100)."}
                },
                "required": ["session_id"],
                "additionalProperties": false
            },
            "annotations": read_only
        },
        {
            "name": "last_command",
            "description": "The last command a session ran: the command, exit code, duration and up to 200 lines of output.",
            "inputSchema": session,
            "annotations": read_only
        },
        {
            "name": "last_failed_command",
            "description": "The last command a session ran that exited with an error, with its output.",
            "inputSchema": session,
            "annotations": read_only
        },
        {
            "name": "list_projects",
            "description": "List the projects: name, folder, state, ports, and the last error line of a failed project.",
            "inputSchema": none,
            "annotations": read_only
        },
        {
            "name": "list_ports",
            "description": "List the listening TCP ports with their process and, if a session started it, the session and project.",
            "inputSchema": none,
            "annotations": read_only
        },
        {
            "name": "run_command",
            "description": "Run one command line in a session, as if typed at its prompt and Enter pressed. The user must approve each call in OLUZA Shell. Only in a session idle at an empty prompt; never in administrator or SSH sessions. One line, at most 2,000 characters. Read the result with read_output or last_command.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "session_id": {"type": "string", "description": "An id from list_sessions."},
                    "command": {"type": "string", "maxLength": 2000, "description": "One line, without the Enter."}
                },
                "required": ["session_id", "command"],
                "additionalProperties": false
            },
            "annotations": {"readOnlyHint": false, "destructiveHint": true, "openWorldHint": true}
        },
        {
            "name": "start_project",
            "description": "Start a project by name. The user must approve each call in OLUZA Shell.",
            "inputSchema": project,
            "annotations": {"readOnlyHint": false, "destructiveHint": false, "openWorldHint": true}
        },
        {
            "name": "stop_project",
            "description": "Stop a running project by name. The user must approve each call in OLUZA Shell.",
            "inputSchema": project,
            "annotations": {"readOnlyHint": false, "destructiveHint": true, "openWorldHint": false}
        },
        {
            "name": "free_port",
            "description": "Stop the process listening on a TCP port, with the processes it started, under the same rules as Free port in OLUZA Shell (never system, service, elevated or OLUZA Shell processes). The user must approve each call.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "port": {"type": "integer", "minimum": 1, "maximum": 65535}
                },
                "required": ["port"],
                "additionalProperties": false
            },
            "annotations": {"readOnlyHint": false, "destructiveHint": true, "openWorldHint": false}
        }
    ])
}

mod actions;
pub use actions::programs_inside;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::models::{Containment, RestartState};

    /// A call from a bridge outside any tab.
    pub(crate) fn call(source: &dyn Source, tool: &str, args: &Value) -> (Outcome, Verdict) {
        super::call(source, 0, tool, args)
    }

    pub(crate) fn info(id: &str, permission: Permission, status: SessionStatus) -> SessionInfo {
        SessionInfo {
            id: id.into(),
            name: format!("tab {id}"),
            shell: Shell::Powershell,
            directory: r"C:\work".into(),
            permission,
            status,
            pid: Some(1),
            project_id: None,
            started_at: 0,
            exit_code: None,
            containment: Containment::default(),
            restart_count: 0,
            restart_state: RestartState::default(),
            restart_at: None,
            cwd: None,
            readiness: None,
            pinned: false,
            hosted: false,
        }
    }

    pub(crate) struct Fake;

    pub(crate) const SECRET: &str = "s3cr3t-value";

    impl Source for Fake {
        fn sessions(&self) -> Vec<SessionView> {
            let view = |id, permission| SessionView {
                info: info(id, permission, SessionStatus::Running),
                idle: id == "user",
                attention: false,
                branch: Some("main".into()),
            };
            let mut remote = view("remote", Permission::User);
            remote.info.shell = Shell::Ssh("host".into());
            vec![
                view("user", Permission::User),
                view("admin", Permission::Administrator),
                view("inherited", Permission::InheritedAdministrator),
                remote,
            ]
        }
        fn output_tail(&self, id: &str, _: usize) -> Option<Vec<u8>> {
            Some(format!("\x1b[31mline of {id}\x1b[0m\r\ntoken {SECRET}\r\n").into_bytes())
        }
        fn block(&self, _: &str, failed: bool) -> Option<Block> {
            failed.then(|| Block {
                command: format!("deploy --key {SECRET}"),
                exit_code: Some(1),
                duration_ms: 5,
                output: format!("boom {SECRET}"),
            })
        }
        fn projects(&self) -> Vec<ProjectView> {
            let mut failed = info("p1", Permission::User, SessionStatus::Exited);
            failed.exit_code = Some(1);
            vec![
                ProjectView {
                    id: "a".into(),
                    name: "api".into(),
                    directory: r"C:\api".into(),
                    command: "npm run dev".into(),
                    variables: 0,
                    session: Some(failed),
                },
                ProjectView {
                    id: "b".into(),
                    name: "elevated".into(),
                    directory: r"C:\e".into(),
                    command: "serve".into(),
                    variables: 0,
                    session: Some(info(
                        "admin",
                        Permission::Administrator,
                        SessionStatus::Running,
                    )),
                },
            ]
        }
        fn ports(&self) -> Result<Vec<PortView>, String> {
            Ok(vec![
                PortView {
                    port: 3000,
                    process: Some("node.exe".into()),
                    session_id: Some("user".into()),
                    project_id: Some("a".into()),
                },
                PortView {
                    port: 9000,
                    process: Some("x.exe".into()),
                    session_id: Some("admin".into()),
                    project_id: Some("b".into()),
                },
            ])
        }
        fn secrets(&self) -> Vec<String> {
            vec![SECRET.into()]
        }
        fn read_ssh(&self) -> bool {
            false
        }
    }

    /// `Fake` with "Let agents read SSH sessions" on.
    struct SshAllowed;

    impl Source for SshAllowed {
        fn sessions(&self) -> Vec<SessionView> {
            Fake.sessions()
        }
        fn output_tail(&self, id: &str, bytes: usize) -> Option<Vec<u8>> {
            Fake.output_tail(id, bytes)
        }
        fn block(&self, id: &str, failed: bool) -> Option<Block> {
            Fake.block(id, failed)
        }
        fn projects(&self) -> Vec<ProjectView> {
            Fake.projects()
        }
        fn ports(&self) -> Result<Vec<PortView>, String> {
            Fake.ports()
        }
        fn secrets(&self) -> Vec<String> {
            Fake.secrets()
        }
        fn read_ssh(&self) -> bool {
            true
        }
    }

    #[test]
    fn ssh_sessions_are_hidden_unless_the_setting_allows_them() {
        let (listed, _) = call(&Fake, "list_sessions", &Value::Null);
        let listed = text(listed);
        assert!(listed.contains("\"user\"") && !listed.contains("remote"));
        for tool in ["read_output", "last_command", "last_failed_command"] {
            let (outcome, verdict) = call(&Fake, tool, &json!({"session_id": "remote"}));
            assert_eq!(text(outcome), NO_SESSION, "{tool}");
            assert!(!verdict.allowed);
        }

        let (listed, _) = call(&SshAllowed, "list_sessions", &Value::Null);
        let listed = text(listed);
        assert!(listed.contains("\"remote\"") && listed.contains("\"ssh\""));
        let (outcome, verdict) = call(&SshAllowed, "read_output", &json!({"session_id": "remote"}));
        assert!(verdict.allowed);
        assert!(text(outcome).contains("line of remote"));
        // Administrator sessions stay hidden either way.
        assert!(!listed.contains("admin"));
    }

    fn text(outcome: Outcome) -> String {
        match outcome {
            Outcome::Done { text } => text,
            Outcome::Failed { message } => message,
        }
    }

    #[test]
    fn administrator_sessions_are_never_listed_or_readable() {
        let (listed, _) = call(&Fake, "list_sessions", &Value::Null);
        let listed = text(listed);
        assert!(
            listed.contains("\"user\"")
                && !listed.contains("admin")
                && !listed.contains("inherited")
        );
        for id in ["admin", "inherited", "nope"] {
            for tool in ["read_output", "last_command", "last_failed_command"] {
                let (outcome, verdict) = call(&Fake, tool, &json!({"session_id": id}));
                assert_eq!(text(outcome), NO_SESSION, "{tool} {id}");
                assert!(!verdict.allowed);
            }
        }
        let (ports, _) = call(&Fake, "list_ports", &Value::Null);
        let ports = text(ports);
        assert!(ports.contains("3000") && ports.contains("9000"));
        assert!(!ports.contains("admin") && !ports.contains("elevated"));
        let (projects, _) = call(&Fake, "list_projects", &Value::Null);
        let projects: Value = serde_json::from_str(&text(projects)).unwrap();
        assert_eq!(projects[0]["state"], "failed");
        assert_eq!(projects[0]["ports"], json!([3000]));
        assert_eq!(projects[1]["state"], "stopped");
        assert_eq!(projects[1]["ports"], json!([]));
    }

    #[test]
    fn secrets_are_masked_in_every_result() {
        for (tool, args) in [
            ("read_output", json!({"session_id": "user"})),
            ("last_failed_command", json!({"session_id": "user"})),
            ("list_projects", Value::Null),
        ] {
            let (outcome, verdict) = call(&Fake, tool, &args);
            let out = text(outcome);
            assert!(!out.contains(SECRET), "{tool}: {out}");
            assert!(verdict.allowed);
        }
        let (outcome, _) = call(
            &Fake,
            "read_output",
            &json!({"session_id": "user", "lines": 5}),
        );
        assert_eq!(text(outcome), "line of user\ntoken ••••");
    }

    #[test]
    fn arguments_are_checked() {
        for (tool, args) in [
            ("read_output", json!({"session_id": "user", "lines": 501})),
            ("read_output", json!({"session_id": "user", "lines": 0})),
            ("read_output", json!({"session_id": "user", "lines": "5"})),
            ("read_output", json!({"session_id": "user", "extra": 1})),
            ("read_output", json!({})),
            ("last_command", json!({"session_id": 5})),
            ("list_sessions", json!({"x": 1})),
            (
                "run_command",
                json!({"session_id": "user", "command": "dir"}),
            ),
        ] {
            let (_, verdict) = call(&Fake, tool, &args);
            assert!(!verdict.allowed, "{tool} {args}");
        }
    }

    #[test]
    fn every_tool_is_defined_once_and_named() {
        let definitions = definitions();
        let names: Vec<&str> = definitions
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, NAMES);
    }

    #[test]
    fn a_long_output_is_cut_to_the_response_cap() {
        struct Big;
        impl Source for Big {
            fn sessions(&self) -> Vec<SessionView> {
                Fake.sessions()
            }
            fn output_tail(&self, _: &str, _: usize) -> Option<Vec<u8>> {
                Some(
                    "x".repeat(100)
                        .repeat(5000)
                        .replace("xx", "x\n")
                        .into_bytes(),
                )
            }
            fn block(&self, _: &str, _: bool) -> Option<Block> {
                None
            }
            fn projects(&self) -> Vec<ProjectView> {
                Vec::new()
            }
            fn ports(&self) -> Result<Vec<PortView>, String> {
                Ok(Vec::new())
            }
            fn secrets(&self) -> Vec<String> {
                Vec::new()
            }
            fn read_ssh(&self) -> bool {
                false
            }
        }
        let (outcome, _) = call(
            &Big,
            "read_output",
            &json!({"session_id": "user", "lines": 500}),
        );
        assert!(text(outcome).len() <= MAX_RESPONSE + 64);
    }
}
