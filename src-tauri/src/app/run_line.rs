//! Saved commands, and running one line in a tab for the user: in the tab in
//! view when its shell waits at an empty prompt, or in a new tab.
use super::*;
use crate::{
    project_tasks::{self, TaskGroup},
    saved_commands::{check_line, SavedCommand, MAX_NAME_CHARS},
};
use serde::Deserialize;
use std::{
    thread,
    time::{Duration, Instant},
};

const POLL: Duration = Duration::from_millis(100);
/// How long a new shell may take to reach its prompt. A shell that never
/// reports one (zsh or fish in WSL) gets the line without Enter after this.
const PROMPT_WAIT: Duration = Duration::from_secs(30);
const WSL_PROMPT_WAIT: Duration = Duration::from_secs(12);

/// Where a new tab for a line opens.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LineTarget {
    /// In this project's folder, with its shell and its plain variables.
    pub project_id: Option<String>,
    /// Beside this session: the same shell and folder, when they are local.
    pub beside: Option<String>,
}

/// A tab opened for a project's line, to be used again for the same line.
#[derive(Clone, PartialEq, Eq)]
struct LineTab {
    session: String,
    shell: Shell,
    directory: String,
    env: Vec<(String, String)>,
}

/// The last tab of each project's line, by project id and line name.
#[derive(Default)]
pub(super) struct LineTabs(Mutex<HashMap<(String, String), LineTab>>);

/// What the waiting thread does next.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    Wait,
    /// Type the line and press Enter.
    Run,
    /// Type the line; the user presses Enter.
    Type,
    /// The user has started typing: the line is theirs.
    Leave,
}

fn step(ready: bool, at_prompt: bool, late: bool) -> Step {
    match (ready, at_prompt, late) {
        (true, _, _) => Step::Run,
        (false, true, _) => Step::Leave,
        (false, false, true) => Step::Type,
        (false, false, false) => Step::Wait,
    }
}

impl AppState {
    fn project(&self, id: &str) -> AppResult<Project> {
        self.store
            .lock()
            .projects
            .iter()
            .find(|p| p.id == id)
            .cloned()
            .ok_or_else(|| AppError::not_found("Project not found."))
    }

    pub fn list_project_tasks(&self, id: &str) -> AppResult<Vec<TaskGroup>> {
        project_tasks::list(&self.project(id)?.directory)
    }

    pub fn list_saved_commands(&self) -> AppResult<Vec<SavedCommand>> {
        self.commands.lock().list()
    }

    pub fn save_command(&self, command: SavedCommand) -> AppResult<Vec<SavedCommand>> {
        if let Some(id) = &command.project_id {
            self.project(id)?;
        }
        self.commands.lock().save(command)
    }

    pub fn remove_saved_command(&self, id: &str) -> AppResult<Vec<SavedCommand>> {
        self.commands.lock().remove(id)
    }

    /// Runs `line` in a session whose shell waits at an empty prompt. False,
    /// with nothing written, when it doesn't.
    pub fn run_line_here(&self, session: &str, line: &str) -> AppResult<bool> {
        check_line(line)?;
        if !self.engine.ready_for_command(session)? {
            return Ok(false);
        }
        self.engine.write(session, &format!("{line}\r"))?;
        Ok(true)
    }

    /// Opens a tab and runs `line` in it once its shell is at the prompt.
    pub fn run_line_in_tab(
        &self,
        target: &LineTarget,
        name: &str,
        line: &str,
    ) -> AppResult<SessionInfo> {
        check_line(line)?;
        let settings = self.get_settings();
        let mut options = self.interactive_options(&settings);
        // Its marks say when the prompt is ready, whatever the tabs show.
        options.integration = self.integration.clone();
        let (shell, directory) = match (&target.project_id, &target.beside) {
            (Some(id), _) => {
                let project = self.project(id)?;
                options.load_profile |= project.load_profile;
                // Secrets stay out: this is a shell anything can be typed in,
                // and its output is not masked.
                options.env.extend(
                    project
                        .env
                        .iter()
                        .filter(|v| !v.secret)
                        .map(|v| (v.name.clone(), v.value.clone().unwrap_or_default())),
                );
                (project.shell, project.directory)
            }
            (None, beside) => self.place_beside(beside.as_deref(), &settings),
        };
        if shell.is_ssh() {
            return Err(AppError::invalid("Commands can't open an SSH tab."));
        }
        let name: String = name
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_NAME_CHARS)
            .collect();
        let name = Some(name.trim().to_string()).filter(|n| !n.is_empty());
        let wait = if shell.is_wsl() {
            WSL_PROMPT_WAIT
        } else {
            PROMPT_WAIT
        };
        let key = target
            .project_id
            .clone()
            .map(|id| (id, name.clone().unwrap_or_default()));
        let mut tab = LineTab {
            session: String::new(),
            shell: shell.clone(),
            directory: directory.clone(),
            env: options.env.clone(),
        };
        if let Some(session) = key.as_ref().and_then(|key| self.idle_line_tab(key, &tab)) {
            if self.run_line_here(&session.id, line)? {
                return Ok(session);
            }
        }
        let session = self
            .engine
            .spawn_with(shell, &directory, None, None, name, &options)?;
        if let Some(key) = key {
            tab.session = session.id.clone();
            self.line_tabs.0.lock().insert(key, tab);
        }
        self.type_when_ready(session.id.clone(), line.to_string(), wait);
        Ok(session)
    }

    /// The tab this line ran in before, if it still stands as a new one would:
    /// the same shell, folder and variables.
    fn idle_line_tab(&self, key: &(String, String), wanted: &LineTab) -> Option<SessionInfo> {
        let last = self.line_tabs.0.lock().get(key).cloned()?;
        let session = self
            .engine
            .list()
            .into_iter()
            .find(|s| s.id == last.session && s.status == SessionStatus::Running)?;
        let same = LineTab {
            session: String::new(),
            ..last
        } == *wanted;
        let folder = |d: &str| d.trim_end_matches(['\\', '/']).to_lowercase();
        let moved = session
            .cwd
            .as_deref()
            .is_some_and(|cwd| folder(cwd) != folder(&wanted.directory));
        (same && !moved).then_some(session)
    }

    /// The shell and folder of a local session, or the defaults.
    fn place_beside(&self, session: Option<&str>, settings: &Settings) -> (Shell, String) {
        let fallback = self.new_session_directory(settings);
        let current = session.and_then(|id| self.engine.list().into_iter().find(|s| s.id == id));
        match current {
            Some(current) if !current.shell.is_ssh() => {
                let folder = [current.cwd.as_ref(), Some(&current.directory)]
                    .into_iter()
                    .flatten()
                    // A WSL shell reports a Linux path, which can't start a tab.
                    .find(|d| security::check_reported_folder(d).is_ok() && Path::new(d).is_dir())
                    .cloned();
                (current.shell, folder.unwrap_or(fallback))
            }
            _ if settings.default_shell.is_ssh() => (Shell::Powershell, fallback),
            _ => (settings.default_shell.clone(), fallback),
        }
    }

    fn type_when_ready(&self, id: String, line: String, wait: Duration) {
        let engine = Arc::downgrade(&self.engine);
        thread::spawn(move || {
            let until = Instant::now() + wait;
            loop {
                thread::sleep(POLL);
                let Some(engine) = engine.upgrade() else {
                    return;
                };
                // Read in this order: a prompt that appears in between is
                // seen as typed at only if it was not ready a moment before.
                let Ok((at_prompt, _)) = engine.activity(&id) else {
                    return;
                };
                let Ok(ready) = engine.ready_for_command(&id) else {
                    return;
                };
                match step(ready, at_prompt, Instant::now() >= until) {
                    Step::Wait => continue,
                    Step::Run => {
                        let _ = engine.write(&id, &format!("{line}\r"));
                    }
                    Step::Type => {
                        let _ = engine.write(&id, &line);
                    }
                    Step::Leave => {}
                }
                return;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_runs_only_at_an_empty_prompt() {
        assert_eq!(step(false, false, false), Step::Wait);
        assert_eq!(step(true, true, false), Step::Run);
        assert_eq!(step(true, true, true), Step::Run);
        assert_eq!(step(false, true, false), Step::Leave);
        assert_eq!(step(false, false, true), Step::Type);
    }
}
