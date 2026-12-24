//! The tools that change something: run a command, start or stop a project,
//! free a port. Each one is checked, then shown to the user, then checked
//! again before it runs, because the session or port may have changed while
//! the user read the dialog. When in doubt, refuse.
use super::{done, find, refused, session_arg, Source, Verdict, NO_SESSION};
use crate::{
    free_port::descendants,
    mcp::{
        approval::{Decision, Request},
        protocol::Outcome,
    },
    models::{Permission, SessionStatus},
    platform::ProcessEntry,
};
use serde_json::Value;

/// The longest command line, in characters.
pub const MAX_COMMAND: usize = 2000;

const ACTIONS_OFF: &str = "Actions are off. The user can turn on Settings > AI agents (MCP) > Allow actions (with approval) in OLUZA Shell.";
const DENIED: &str = "Denied by the user.";
const TIMED_OUT: &str = "Timed out: the user did not answer within 60 seconds, so it was denied.";
const QUEUE_FULL: &str = "Refused: three other requests already wait for the user's approval. Try again after they are answered.";
const CANCELLED: &str =
    "Cancelled: the user disconnected agents or turned actions off, so it was denied.";

/// The refusal while the agent waits out a pause after a denial.
fn paused(seconds: u64) -> String {
    format!("Refused without asking: the user denied this agent's last request or did not answer it, so its actions are paused. Try again in {seconds} seconds at the earliest, and only if the user wants it.")
}

pub fn call(source: &dyn Source, agent: u32, tool: &str, args: &Value) -> (Outcome, Verdict) {
    if !source.actions_allowed() {
        return refused(ACTIONS_OFF, None);
    }
    match tool {
        "run_command" => run_command(source, agent, args),
        "start_project" => project(source, agent, args, true),
        "stop_project" => project(source, agent, args, false),
        "create_checkpoint" => checkpoint(source, agent, args),
        _ => free_port(source, agent, args),
    }
}

/// Characters that would hide, pad or reorder what the dialog shows: every
/// format character (Unicode category Cf: bidirectional marks and controls,
/// zero-width characters, the soft hyphen, tag characters…), the line and
/// paragraph separators (Zl, Zp), and any whitespace other than U+0020.
pub fn disguising(c: char) -> bool {
    (c.is_whitespace() && c != ' ')
        || matches!(
            c,
            // Cf, as of Unicode 15.1.
            '\u{00ad}'
                | '\u{0600}'..='\u{0605}'
                | '\u{061c}'
                | '\u{06dd}'
                | '\u{070f}'
                | '\u{0890}'..='\u{0891}'
                | '\u{08e2}'
                | '\u{180e}'
                | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{2064}'
                | '\u{2066}'..='\u{206f}'
                | '\u{feff}'
                | '\u{fff9}'..='\u{fffb}'
                | '\u{110bd}'
                | '\u{110cd}'
                | '\u{13430}'..='\u{1343f}'
                | '\u{1bca0}'..='\u{1bca3}'
                | '\u{1d173}'..='\u{1d17a}'
                | '\u{e0001}'
                | '\u{e0020}'..='\u{e007f}'
                // Zl, Zp.
                | '\u{2028}'
                | '\u{2029}'
        )
}

/// Why `command` can't be written as one line, if it can't.
pub fn command_problem(command: &str) -> Option<&'static str> {
    if command.trim().is_empty() {
        return Some("The command is empty.");
    }
    if command.chars().count() > MAX_COMMAND {
        return Some("The command is longer than 2,000 characters.");
    }
    if command.contains(['\r', '\n']) {
        return Some("The command must be a single line.");
    }
    if command.chars().any(|c| c.is_control() || disguising(c)) {
        return Some("The command contains control, invisible or direction characters, or a space other than U+0020.");
    }
    None
}

/// Asks the user and turns anything but "Allow once" into the agent's answer.
/// What a 10-minute grant covers, and the folder an "Always" rule keeps.
struct Scope {
    key: String,
    folder: Option<String>,
}

impl Scope {
    fn of(key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            folder: None,
        }
    }
}

fn approve(
    source: &dyn Source,
    agent: u32,
    tool: &str,
    target: String,
    detail: String,
    session: Option<&str>,
    scope: Scope,
) -> Result<(), (Outcome, Verdict)> {
    let request = Request {
        agent,
        tab: source.tab_of(agent),
        tool: tool.into(),
        target,
        detail,
        scope: scope.key,
        folder: scope.folder,
        session: None,
    };
    let message = match source.ask(request) {
        // Actions turned off while the dialog was open win over the answer.
        Decision::Allowed if source.actions_allowed() => return Ok(()),
        Decision::Allowed | Decision::Cancelled => CANCELLED.to_owned(),
        Decision::Denied => DENIED.to_owned(),
        Decision::TimedOut => TIMED_OUT.to_owned(),
        Decision::QueueFull => QUEUE_FULL.to_owned(),
        Decision::Paused { seconds } => paused(seconds),
    };
    Err(refused(&message, session.map(str::to_owned)))
}

/// The longest checkpoint label an agent gives, in characters.
pub const MAX_LABEL: usize = 100;

fn checkpoint(source: &dyn Source, agent: u32, args: &Value) -> (Outcome, Verdict) {
    let Some(id) = session_arg(args, &["label"]) else {
        return refused("Give session_id and, optionally, label.", None);
    };
    let label = match args.get("label") {
        None | Some(Value::Null) => "",
        Some(Value::String(l)) if l.chars().count() <= MAX_LABEL => l.as_str(),
        Some(_) => return refused("label must be text of at most 100 characters.", None),
    };
    if label.chars().any(|c| c.is_control() || disguising(c)) {
        return refused(
            "The label contains control, invisible or direction characters.",
            None,
        );
    }
    let Some(view) = find(source, id) else {
        return refused(NO_SESSION, None);
    };
    let Some(folder) = super::local_folder(&view) else {
        return refused(
            "This session is not in a local folder (SSH and WSL sessions have no checkpoints).",
            Some(id.into()),
        );
    };
    if crate::git_info::find(std::path::Path::new(&folder)).is_none() {
        return refused(
            "This session's folder is not in a Git repository.",
            Some(id.into()),
        );
    }
    let shown = if label.trim().is_empty() {
        "(no label)"
    } else {
        label
    };
    if let Err(answer) = approve(
        source,
        agent,
        "create_checkpoint",
        folder.clone(),
        shown.to_owned(),
        Some(id),
        Scope::of(format!("session:{id}")),
    ) {
        return answer;
    }
    let stored = if label.trim().is_empty() {
        "Saved by an agent".to_owned()
    } else {
        format!("Agent: {label}")
    };
    match crate::git_checkpoints::create(&folder, &stored, source.elevated()) {
        Ok(cp) => {
            let text = serde_json::json!({
                "id": cp.id,
                "label": cp.label,
                "at": cp.at,
            })
            .to_string();
            done(text, Some(id.into()))
        }
        Err(error) => refused(&error.message, Some(id.into())),
    }
}

/// Why the session can't take a command now, if it can't.
fn session_problem(source: &dyn Source, id: &str) -> Option<&'static str> {
    let Some(view) = find(source, id) else {
        return Some(NO_SESSION);
    };
    // `find` already hides these; the checks stay in case that ever changes.
    if view.info.permission != Permission::User {
        return Some(NO_SESSION);
    }
    if view.info.shell.is_ssh() {
        return Some("Commands can't be run in SSH sessions.");
    }
    if view.info.status != SessionStatus::Running {
        return Some("The session has ended.");
    }
    if !source.ready_for_command(id) {
        return Some(
            "The session is busy, or something is typed at its prompt. A command can only run when the shell waits at an empty prompt.",
        );
    }
    // The marks come from the output, which a program inside the shell (ssh,
    // wsl, sudo, a nested shell or a REPL) can print too. The tab's own rules
    // describe only its first shell, so anything inside it is refused.
    match source.inner_programs(id) {
        Some(programs) if programs.is_empty() => None,
        Some(_) => Some(
            "Another program runs inside this tab's shell (for example ssh, wsl, sudo or a nested shell). A command can only run in the tab's own shell.",
        ),
        None => Some("What runs in this tab can't be checked, so no command is sent to it."),
    }
}

/// Console hosts that Windows starts beside a console program; never the
/// user's.
const CONSOLE_HOSTS: [&str; 2] = ["conhost.exe", "openconsole.exe"];

/// The programs running inside the shell with process ID `shell`, by name.
/// Git Bash's `bash.exe` is a launcher for a second `bash.exe`: that one
/// child with the shell's own name is the shell itself.
pub fn programs_inside(table: &[ProcessEntry], shell: u32) -> Vec<String> {
    let name_of = |pid: u32| {
        table
            .iter()
            .find(|e| e.pid == pid)
            .map(|e| e.name.to_ascii_lowercase())
    };
    let shell_name = name_of(shell);
    let launched = table
        .iter()
        .find(|e| e.parent == shell && Some(e.name.to_ascii_lowercase()) == shell_name)
        .map(|e| e.pid);
    descendants(table, shell)
        .into_iter()
        .filter(|child| Some(child.pid) != launched)
        .filter(|child| !CONSOLE_HOSTS.contains(&child.name.to_ascii_lowercase().as_str()))
        .map(|child| child.name)
        .collect()
}

fn run_command(source: &dyn Source, agent: u32, args: &Value) -> (Outcome, Verdict) {
    let (Some(id), Some(command)) = (
        session_arg(args, &["command"]),
        args.get("command").and_then(Value::as_str),
    ) else {
        return refused("Give session_id and command.", None);
    };
    if let Some(problem) = command_problem(command) {
        return refused(problem, None);
    }
    if let Some(problem) = session_problem(source, id) {
        return refused(problem, None);
    }
    let view = find(source, id);
    let folder = view.as_ref().and_then(super::local_folder);
    let tab = view.map_or_else(String::new, |view| view.info.name);
    let scope = Scope {
        key: format!("session:{id}"),
        folder,
    };
    if let Err(answer) = approve(
        source,
        agent,
        "run_command",
        tab,
        command.into(),
        Some(id),
        scope,
    ) {
        return answer;
    }
    // The user took a while: the shell may have started something meanwhile.
    if let Some(problem) = session_problem(source, id) {
        return refused(problem, Some(id.into()));
    }
    match source.write_command(id, command) {
        Ok(()) => done(
            "The command was sent. Read its result with read_output or last_command.".into(),
            Some(id.into()),
        ),
        Err(message) => refused(&message, Some(id.into())),
    }
}

fn project(source: &dyn Source, agent: u32, args: &Value, start: bool) -> (Outcome, Verdict) {
    let name = args
        .as_object()
        .filter(|map| map.len() == 1)
        .and_then(|map| map.get("name"))
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty() && name.len() <= 200);
    let Some(name) = name else {
        return refused("Give the project's name.", None);
    };
    let matching: Vec<_> = source
        .projects()
        .into_iter()
        .filter(|p| p.name == name)
        .collect();
    let project = match matching.as_slice() {
        [] => return refused("No project has that name.", None),
        [one] => one,
        _ => return refused("More than one project has that name.", None),
    };
    let running = |source: &dyn Source| {
        source.projects().into_iter().any(|p| {
            p.id == project.id
                && p.session.as_ref().is_some_and(|s| {
                    matches!(s.status, SessionStatus::Running | SessionStatus::Starting)
                })
        })
    };
    let (tool, problem) = if start {
        ("start_project", "The project is already running.")
    } else {
        ("stop_project", "The project isn't running.")
    };
    if running(source) == start {
        return refused(problem, None);
    }
    let detail = if start {
        let variables = match project.variables {
            0 => "It sets no environment variables.".to_owned(),
            1 => "Its 1 environment variable applies.".to_owned(),
            n => format!("Its {n} environment variables apply."),
        };
        format!(
            "Start {} in {}\nRuns: {}\n{variables}",
            project.name, project.directory, project.command
        )
    } else {
        format!("Stop {}", project.name)
    };
    let scope = Scope::of(format!("project:{}", project.id));
    if let Err(answer) = approve(
        source,
        agent,
        tool,
        project.name.clone(),
        detail,
        None,
        scope,
    ) {
        return answer;
    }
    if running(source) == start {
        return refused(problem, None);
    }
    let result = if start {
        source.start_project(&project.id)
    } else {
        source.stop_project(&project.id)
    };
    match result {
        Ok(()) if start => done("The project is starting.".into(), None),
        Ok(()) => done("The project was stopped.".into(), None),
        Err(message) => refused(&message, None),
    }
}

fn free_port(source: &dyn Source, agent: u32, args: &Value) -> (Outcome, Verdict) {
    let port = args
        .as_object()
        .filter(|map| map.len() == 1)
        .and_then(|map| map.get("port"))
        .and_then(Value::as_u64)
        .and_then(|port| u16::try_from(port).ok())
        .filter(|port| *port != 0);
    let Some(port) = port else {
        return refused("Give a port from 1 to 65535.", None);
    };
    let holders = match source.port_holders(port) {
        Ok(holders) => holders,
        Err(message) => return refused(&message, None),
    };
    if holders.is_empty() {
        return refused("No process listens on that port.", None);
    }
    if let Some(reason) = holders.iter().find_map(|h| h.refusal.as_deref()) {
        return refused(reason, None);
    }
    let detail = holders
        .iter()
        .map(|h| {
            let name = h.process.as_deref().unwrap_or("A process");
            match h.children {
                0 => format!("Stop {name} (PID {})", h.pid),
                1 => format!("Stop {name} (PID {}) and 1 process it started", h.pid),
                n => format!("Stop {name} (PID {}) and {n} processes it started", h.pid),
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    if let Err(answer) = approve(
        source,
        agent,
        "free_port",
        format!("Port {port}"),
        detail,
        None,
        Scope::of(format!("port:{port}")),
    ) {
        return answer;
    }
    // Plan again: what stops must not be more than the dialog showed.
    let now = match source.port_holders(port) {
        Ok(now) => now,
        Err(message) => return refused(&message, None),
    };
    for holder in &holders {
        let grew = now
            .iter()
            .find(|h| h.pid == holder.pid)
            .is_some_and(|h| h.children > holder.children || h.refusal.is_some());
        if grew {
            return refused(
                "More processes would stop than the dialog showed, so nothing was stopped. Ask again to see the new list.",
                None,
            );
        }
    }
    // Each stop checks again that the process still holds the port and that
    // the rules still allow it, so a recycled PID is never stopped.
    for holder in &holders {
        if let Err(message) = source.stop_port_holder(holder.pid, port) {
            return refused(&message, None);
        }
    }
    done(format!("Port {port} was freed."), None)
}

#[cfg(test)]
mod tests;
