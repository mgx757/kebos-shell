//! The agents board behind its commands: a task's copy (see `agent_tasks`)
//! joined to the tab its agent runs in.
use super::*;
use crate::{
    agent_tasks::{Agent, Board, NewTask, Preparation, Review, Task, TaskState},
    git_changes::{on_local_drive, FileDiff},
};
use serde::Serialize;
use std::time::{Duration, Instant};

/// Holds the task's text in the agent's tab, so it is never part of a command
/// line that a shell reads.
const TASK_VARIABLE: &str = "OLUZA_TASK";
/// How long a new shell may take to reach its prompt.
/// Holds what makes the agent pass its own questions to the app: the settings
/// file's path for Claude Code, a setting for Codex.
const HOOKS_VARIABLE: &str = "OLUZA_HOOKS";
const PROMPT_WAIT: Duration = Duration::from_secs(60);

/// The tabs of the tasks' agents, by task id. Sessions end with the app.
#[derive(Default)]
pub(super) struct Tabs(Mutex<HashMap<String, String>>);

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardTask {
    #[serde(flatten)]
    pub task: Task,
    /// The tab its agent runs in, while there is one.
    pub session_id: Option<String>,
}

/// Where the copies go. They are big and belong to this PC, so they are never
/// in the roaming part of the profile, where the app's own data is.
pub(super) fn copies_folder(data: &Path) -> PathBuf {
    let local = || {
        let (name, roaming) = (data.file_name()?, data.parent()?);
        (roaming.file_name()? == "Roaming").then(|| roaming.with_file_name("Local").join(name))
    };
    local().unwrap_or_else(|| data.into()).join("agents")
}

/// The task's text as Windows PowerShell must hold it to reach the agent
/// unchanged. Windows PowerShell puts an argument in quotes but leaves the
/// quotes inside it alone, so they are escaped here, with the backslashes
/// before them. A text that would read as an option or a subcommand (`login`)
/// gets a space first.
fn task_argument(prompt: &str) -> String {
    let mut out = String::with_capacity(prompt.len() + 8);
    if prompt.starts_with('-') || !prompt.contains(char::is_whitespace) {
        out.push(' ');
    }
    let mut slashes = 0;
    for c in prompt.chars() {
        if c == '"' {
            // Double the backslashes already written, then escape the quote.
            out.extend(std::iter::repeat_n('\\', slashes + 1));
        }
        slashes = if c == '\\' { slashes + 1 } else { 0 };
        out.push(c);
    }
    if slashes > 0 {
        // A backslash at the end would escape the closing quote.
        out.push(' ');
    }
    out
}

/// The line typed in the agent's tab.
fn start_line(agent: Agent, resume: bool, hooks: bool) -> String {
    let hooks = match (agent, hooks) {
        (Agent::Claude, true) => format!("--settings $env:{HOOKS_VARIABLE} "),
        (Agent::Codex, true) => format!("-c $env:{HOOKS_VARIABLE} "),
        (_, false) => String::new(),
    };
    match (agent, resume) {
        (Agent::Claude, false) => format!("claude {hooks}$env:{TASK_VARIABLE}"),
        (Agent::Codex, false) => format!("codex {hooks}$env:{TASK_VARIABLE}"),
        (Agent::Claude, true) => format!("claude {hooks}--continue"),
        (Agent::Codex, true) => format!("codex {hooks}resume --last"),
    }
}

impl AppState {
    fn board_allowed(&self) -> AppResult<&Board> {
        if security::is_elevated() {
            return Err(AppError::invalid(
                "The agents board is off while OLUZA Shell runs as administrator.",
            ));
        }
        Ok(&self.board)
    }

    /// The tab of a task, if it still runs.
    fn task_session(&self, id: &str) -> Option<String> {
        let session = self.board_tabs.0.lock().get(id).cloned()?;
        self.engine
            .list()
            .iter()
            .any(|s| s.id == session && s.status == SessionStatus::Running)
            .then_some(session)
    }

    fn with_session(&self, task: Task) -> BoardTask {
        BoardTask {
            session_id: self.task_session(&task.id),
            task,
        }
    }

    pub fn agent_tasks(&self) -> AppResult<Vec<BoardTask>> {
        let tasks = self.board.list()?;
        Ok(tasks.into_iter().map(|t| self.with_session(t)).collect())
    }

    pub fn agent_task_prepare(&self, directory: &str) -> AppResult<Preparation> {
        let board = self.board_allowed()?;
        if !on_local_drive(directory) {
            return Err(AppError::invalid("Choose a folder on a local drive."));
        }
        board.prepare(Path::new(directory))
    }

    /// Makes the copies and starts each agent in a tab of its own.
    pub fn agent_task_create(&self, new: &NewTask) -> AppResult<Vec<BoardTask>> {
        let board = self.board_allowed()?;
        if !on_local_drive(&new.directory) {
            return Err(AppError::invalid("Choose a folder on a local drive."));
        }
        let running = board
            .list()?
            .iter()
            .filter(|t| self.task_session(&t.id).is_some())
            .count();
        let limit = self.get_settings().max_agents as usize;
        if running + new.agents.len() > limit {
            return Err(AppError::new(
                ErrorCode::AgentLimit,
                format!("At most {limit} agents run at once. Finish one first, or raise the limit in Settings."),
            ));
        }
        let tasks = board.create(new, crate::engine::now())?;
        for task in &tasks {
            // A task whose tab could not open stays on the board, to be continued.
            if let Err(error) = self.start_agent(task, false) {
                tracing::warn!(code = error.code.as_str(), "agent tab not started");
            }
        }
        Ok(tasks.into_iter().map(|t| self.with_session(t)).collect())
    }

    fn start_agent(&self, task: &Task, resume: bool) -> AppResult<SessionInfo> {
        let settings = self.get_settings();
        let mut options = self.interactive_options(&settings);
        // Its marks say when the prompt is ready, whatever the tabs show.
        options.integration = self.integration.clone();
        options
            .env
            .push((TASK_VARIABLE.into(), task_argument(&task.prompt)));
        let hooks = settings
            .agent_questions
            .then(|| self.hooks(task.agent))
            .flatten();
        let line = start_line(task.agent, resume, hooks.is_some());
        if let Some(hooks) = hooks {
            options.env.push((HOOKS_VARIABLE.into(), hooks));
        }
        let name: String = task.title.chars().take(60).collect();
        let session = self.engine.spawn_with(
            // Always this shell: `task_argument` is written for how it quotes.
            Shell::Powershell,
            &task.folder,
            None,
            None,
            Some(name),
            &options,
        )?;
        self.board_tabs
            .0
            .lock()
            .insert(task.id.clone(), session.id.clone());
        let engine = Arc::downgrade(&self.engine);
        let id = session.id.clone();
        std::thread::spawn(move || {
            let until = Instant::now() + PROMPT_WAIT;
            while Instant::now() < until {
                std::thread::sleep(Duration::from_millis(100));
                let Some(engine) = engine.upgrade() else {
                    return;
                };
                match engine.ready_for_command(&id) {
                    Ok(true) => {
                        let _ = engine.write(&id, &format!("{line}\r"));
                        return;
                    }
                    Ok(false) => {}
                    Err(_) => return,
                }
            }
            tracing::warn!(session = id, "the agent's shell never reached its prompt");
        });
        Ok(session)
    }

    /// What the agent is started with so that its questions come here too, or
    /// `None` when that can't be set up: it then asks in its tab only.
    #[cfg(windows)]
    fn hooks(&self, agent: Agent) -> Option<String> {
        use crate::mcp::question;
        let exe = std::env::current_exe().ok()?;
        let hooks = match agent {
            Agent::Claude => {
                let settings = question::claude_settings(exe.to_str()?);
                std::fs::create_dir_all(self.agent_hooks.parent()?).ok()?;
                crate::storage::write_atomic(&self.agent_hooks, settings.as_bytes()).ok()?;
                self.agent_hooks.to_str().map(str::to_owned)
            }
            Agent::Codex => exe
                .to_str()
                .and_then(question::codex_setting)
                .or_else(|| question::codex_setting(&crate::platform::short_path(&exe)?)),
        };
        if hooks.is_none() {
            tracing::warn!("the agent's questions stay in its tab");
        }
        hooks
    }

    #[cfg(not(windows))]
    fn hooks(&self, _agent: Agent) -> Option<String> {
        let _ = &self.agent_hooks;
        None
    }

    /// The tab of the board's agent whose processes include `pid`, with the
    /// name its questions carry.
    #[cfg(windows)]
    pub(super) fn board_tab(&self, pid: u32) -> Option<(String, String)> {
        let tabs: Vec<(String, String)> = {
            let tabs = self.board_tabs.0.lock();
            tabs.iter().map(|(t, s)| (t.clone(), s.clone())).collect()
        };
        let (task, session) = tabs.into_iter().find(|(_, session)| {
            self.engine
                .tree_usage(session)
                .is_some_and(|tree| tree.pids.contains(&pid))
        })?;
        let task = self.board.task(&task).ok()?;
        let agent = match task.agent {
            Agent::Claude => "Claude Code",
            Agent::Codex => "Codex",
        };
        let title: String = task.title.chars().take(100).collect();
        Some((session, format!("{agent}: {title}")))
    }

    /// The task's tab; its agent carries on in a new one when there is none.
    pub fn agent_task_resume(&self, id: &str) -> AppResult<BoardTask> {
        let task = self.board_allowed()?.task(id)?;
        if task.state != TaskState::Open {
            return Err(AppError::invalid("This task has already ended."));
        }
        if self.task_session(id).is_none() {
            self.start_agent(&task, true)?;
        }
        Ok(self.with_session(task))
    }

    pub fn agent_task_review(&self, id: &str) -> AppResult<Review> {
        self.board_allowed()?.review(id)
    }

    pub fn agent_task_diff(
        &self,
        id: &str,
        result: &str,
        path: &str,
        from: Option<&str>,
    ) -> AppResult<FileDiff> {
        self.board_allowed()?.diff(id, result, path, from)
    }

    pub fn agent_task_merge(&self, id: &str, result: &str, message: &str) -> AppResult<BoardTask> {
        let board = self.board_allowed()?;
        let task = board.merge(id, result, message, crate::engine::now())?;
        self.close_copy(id);
        Ok(self.with_session(task))
    }

    pub fn agent_task_discard(&self, id: &str) -> AppResult<BoardTask> {
        let board = self.board_allowed()?;
        let task = board.discard(id, crate::engine::now())?;
        self.close_copy(id);
        Ok(self.with_session(task))
    }

    pub fn agent_task_restore(&self, id: &str) -> AppResult<BoardTask> {
        let task = self.board_allowed()?.restore(id)?;
        Ok(self.with_session(task))
    }

    /// Closes an ended task's tab and deletes its copy. A copy still in use is
    /// deleted by a later sweep.
    fn close_copy(&self, id: &str) {
        if let Some(session) = self.board_tabs.0.lock().remove(id) {
            let _ = self.engine.close(&session);
        }
        for wait in [0, 300, 1500] {
            std::thread::sleep(Duration::from_millis(wait));
            if self.board.remove(id).is_ok() {
                return;
            }
        }
        tracing::warn!("an agent's copy is still in use; it is deleted later");
    }

    /// Deletes what ended tasks left behind, off the caller's thread.
    pub fn sweep_agent_tasks(&self) {
        if security::is_elevated() {
            return;
        }
        let this = self.this.clone();
        std::thread::spawn(move || {
            if let Some(state) = this.upgrade() {
                state.board.sweep(crate::engine::now());
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How the C runtime reads the quoted argument Windows PowerShell passes.
    fn received(argument: &str) -> String {
        let (mut out, mut slashes) = (String::new(), 0);
        for c in argument.chars().chain(['"']) {
            match c {
                '\\' => slashes += 1,
                '"' => {
                    out.extend(std::iter::repeat_n('\\', slashes / 2));
                    if slashes % 2 == 0 {
                        return out;
                    }
                    out.push('"');
                    slashes = 0;
                }
                c => {
                    out.extend(std::iter::repeat_n('\\', slashes));
                    slashes = 0;
                    out.push(c);
                }
            }
        }
        out
    }

    #[test]
    fn the_task_reaches_the_agent_as_it_was_written() {
        for text in [
            "Fix the bug",
            "سطر أول\nand \"quoted\" text",
            r#"print "C:\dir\" and \\"x\\" now"#,
            "$(Remove-Item x); `whoami` & | > %PATH%",
        ] {
            assert_eq!(received(&task_argument(text)), text);
        }
        assert_eq!(received(&task_argument(r"open C:\")), r"open C:\ ");
        for text in ["--help", "login", "-p x"] {
            assert_eq!(task_argument(text), format!(" {text}"));
        }
    }

    #[test]
    fn the_typed_line_never_holds_the_task() {
        for agent in [Agent::Claude, Agent::Codex] {
            for resume in [false, true] {
                for hooks in [false, true] {
                    let line = start_line(agent, resume, hooks);
                    assert!(line.is_ascii() && !line.contains(['\r', '\n', ';', '"']));
                    assert_eq!(line.contains(HOOKS_VARIABLE), hooks);
                }
            }
        }
    }

    #[test]
    fn copies_are_never_in_the_roaming_profile() {
        let data = Path::new("/u/AppData").join("Roaming").join("com.oluza");
        assert_eq!(
            copies_folder(&data),
            Path::new("/u/AppData")
                .join("Local")
                .join("com.oluza")
                .join("agents")
        );
        let other = Path::new("/tmp/data");
        assert_eq!(copies_folder(other), other.join("agents"));
    }
}
