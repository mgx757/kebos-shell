//! The agents board: which task each agent was given, where its copy of the
//! code is, and what became of it. Kept in `agent-tasks.json`; the copies are
//! made, merged and removed by `agent_copies`.
//!
//! Only the user merges or discards. What is merged is exactly what they were
//! shown: a review names the commit it read, and a merge is refused when the
//! copy has changed since.
use crate::{
    agent_copies::{self as copies, Outlook},
    error::{AppError, AppResult, ErrorCode},
    git_changes::{ChangedFile, FileDiff, MAX_FILES},
    git_info,
    storage::{preserved, write_atomic},
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

/// The `agent-tasks.json` schema this version reads and writes.
const SCHEMA_VERSION: u32 = 1;
/// The longest task text, in characters. It is passed to the agent through an
/// environment variable, which Windows limits to 32,767.
const MAX_PROMPT: usize = 16_000;
const MAX_TITLE: usize = 80;
/// The longest commit message a merge takes, in characters.
const MAX_MESSAGE: usize = 5_000;
/// How long the work of a finished task can be brought back.
const KEPT_FOR: u64 = 7 * 24 * 60 * 60;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Agent {
    Claude,
    Codex,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TaskState {
    /// The agent has its copy, whether or not it is running now.
    Open,
    Merged,
    Discarded,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Task {
    pub id: String,
    /// Shared by the agents given the same task together.
    pub group: String,
    pub title: String,
    pub prompt: String,
    pub agent: Agent,
    /// The user's own working tree, where the task merges into.
    pub repository: String,
    /// The branch it started from and merges into.
    pub branch: String,
    /// The commit it started from.
    pub base: String,
    /// The agent's own branch and folder.
    pub copy_branch: String,
    pub folder: String,
    /// The `.env` files copied in, never part of the result.
    pub env_files: Vec<String>,
    pub state: TaskState,
    pub created_at: u64,
    /// When it was merged or discarded.
    #[serde(default)]
    pub ended_at: Option<u64>,
    /// The commit kept when it ended.
    #[serde(default)]
    pub kept: Option<String>,
    /// Its copy still has to be deleted (a program was using it).
    #[serde(default)]
    pub remove_later: bool,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TasksFile {
    schema_version: u32,
    tasks: Vec<Task>,
    /// Per repository: whether its `.env` files are copied. Absent: ask.
    #[serde(default)]
    copy_env: BTreeMap<String, bool>,
}

/// What the "new task" form shows about a folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preparation {
    pub repository: String,
    pub branch: String,
    /// Files with changes in no commit, which the agent won't see.
    pub uncommitted: usize,
    pub env_files: Vec<String>,
    /// The answer given before for this repository.
    pub copy_env: Option<bool>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewTask {
    pub directory: String,
    pub title: String,
    pub prompt: String,
    pub agents: Vec<Agent>,
    /// The answer about `.env` files, remembered for the repository.
    pub copy_env: Option<bool>,
}

/// Whether the reviewed work can be merged now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum MergeCheck {
    Clean,
    /// Files changed both by the agent and on the branch.
    Conflicts {
        files: Vec<String>,
    },
    /// The repository is on another branch, or on none.
    OtherBranch {
        current: Option<String>,
    },
    /// The branch already has all of it.
    Nothing,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    /// The commit this review read; a merge names it.
    pub result: String,
    pub files: Vec<ChangedFile>,
    /// Files past the limit that are not listed.
    pub more: usize,
    pub merge: MergeCheck,
}

struct State {
    file: TasksFile,
    load_error: Option<String>,
}

pub struct Board {
    path: PathBuf,
    /// The folder every copy is in.
    copies: PathBuf,
    state: Mutex<State>,
    /// One change at a time: a merge and a discard never overlap.
    working: Mutex<()>,
}

fn load(path: &Path) -> Result<TasksFile, String> {
    let fresh = TasksFile {
        schema_version: SCHEMA_VERSION,
        ..TasksFile::default()
    };
    let data = match fs::read(path) {
        Ok(data) => data,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(fresh),
        Err(e) => return Err(preserved(&format!("Could not read agent-tasks.json: {e}."))),
    };
    let file: TasksFile = serde_json::from_slice(&data)
        .map_err(|e| preserved(&format!("Could not read agent-tasks.json: {e}.")))?;
    if file.schema_version != SCHEMA_VERSION {
        return Err(preserved(
            "agent-tasks.json was created by another version of OLUZA Shell.",
        ));
    }
    Ok(file)
}

/// One line of at most `max` characters, without control characters.
fn one_line(text: &str, max: usize) -> String {
    let line: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    line.chars().take(max).collect()
}

/// A repository's key among the remembered answers: Windows paths ignore case.
fn key_of(repository: &str) -> String {
    repository
        .trim_end_matches(['/', '\\'])
        .replace('/', "\\")
        .to_lowercase()
}

impl Board {
    pub fn open(path: PathBuf, copies: PathBuf) -> Self {
        let (file, load_error) = match load(&path) {
            Ok(file) => (file, None),
            Err(error) => {
                tracing::warn!("agent-tasks.json could not be used");
                (TasksFile::default(), Some(error))
            }
        };
        Self {
            path,
            copies,
            state: Mutex::new(State { file, load_error }),
            working: Mutex::new(()),
        }
    }

    /// Changes the file's contents and saves them; a failed save changes nothing.
    fn change<T>(&self, change: impl FnOnce(&mut TasksFile) -> T) -> AppResult<T> {
        let mut state = self.state.lock();
        if let Some(error) = &state.load_error {
            return Err(AppError::storage(error.clone()));
        }
        let mut next = TasksFile {
            schema_version: SCHEMA_VERSION,
            tasks: state.file.tasks.clone(),
            copy_env: state.file.copy_env.clone(),
        };
        let answer = change(&mut next);
        let data = serde_json::to_vec_pretty(&next)
            .map_err(|e| AppError::storage(format!("Could not save agent tasks: {e}")))?;
        write_atomic(&self.path, &data)
            .map_err(|e| AppError::storage(format!("Could not save agent tasks: {e}")))?;
        state.file = next;
        Ok(answer)
    }

    /// Newest first.
    pub fn list(&self) -> AppResult<Vec<Task>> {
        let state = self.state.lock();
        match &state.load_error {
            Some(error) => Err(AppError::storage(error.clone())),
            None => Ok(state.file.tasks.iter().rev().cloned().collect()),
        }
    }

    pub fn task(&self, id: &str) -> AppResult<Task> {
        self.list()?
            .into_iter()
            .find(|t| t.id == id)
            .ok_or_else(|| AppError::not_found("This task no longer exists."))
    }

    fn open_task(&self, id: &str) -> AppResult<Task> {
        let task = self.task(id)?;
        if task.state != TaskState::Open {
            return Err(AppError::invalid("This task has already ended."));
        }
        Ok(task)
    }

    pub fn prepare(&self, directory: &Path) -> AppResult<Preparation> {
        let root = git_info::find(directory)
            .map(|head| head.root)
            .ok_or_else(copies::no_repository)?;
        let start = copies::start_of(&root)?;
        let repository = root.to_string_lossy().into_owned();
        let copy_env = self
            .state
            .lock()
            .file
            .copy_env
            .get(&key_of(&repository))
            .copied();
        Ok(Preparation {
            branch: start.branch,
            uncommitted: copies::uncommitted(&root)?,
            env_files: copies::env_files(&root)?,
            copy_env,
            repository,
        })
    }

    /// Makes a copy for each agent asked for. All of them are made, or none.
    pub fn create(&self, new: &NewTask, now: u64) -> AppResult<Vec<Task>> {
        let prompt = new.prompt.trim().replace("\r\n", "\n");
        if prompt.is_empty() || prompt.chars().count() > MAX_PROMPT || prompt.contains('\0') {
            return Err(AppError::invalid(
                "Write what the agent should do, in at most 16,000 characters.",
            ));
        }
        if new.agents.is_empty() || new.agents.len() > 2 {
            return Err(AppError::invalid("Choose one or two agents."));
        }
        let title = match one_line(&new.title, MAX_TITLE) {
            title if title.is_empty() => one_line(&prompt, MAX_TITLE),
            title => title,
        };
        let _working = self.working.lock();
        // Read again: the form may have been open for a while.
        let ready = self.prepare(Path::new(&new.directory))?;
        let root = PathBuf::from(&ready.repository);
        let start = copies::start_of(&root)?;
        let env_files = match new.copy_env {
            Some(true) => ready.env_files,
            None if !ready.env_files.is_empty() => {
                return Err(AppError::invalid(
                    "Choose whether to copy this project's .env files.",
                ))
            }
            _ => Vec::new(),
        };
        fs::create_dir_all(&self.copies)
            .map_err(|e| AppError::io(format!("Could not make the copies folder: {e}")))?;
        let group = uuid::Uuid::new_v4().to_string();
        let mut made: Vec<Task> = Vec::new();
        for &agent in &new.agents {
            let id = uuid::Uuid::new_v4().to_string();
            // Short: Windows tools still stumble over long paths.
            let short = id[..8].to_owned();
            let folder = self.copies.join(&short);
            let task = Task {
                id,
                group: group.clone(),
                title: title.clone(),
                prompt: prompt.clone(),
                agent,
                repository: ready.repository.clone(),
                branch: start.branch.clone(),
                base: start.commit.clone(),
                copy_branch: format!("oluza/{short}"),
                folder: folder.to_string_lossy().into_owned(),
                env_files: env_files.clone(),
                state: TaskState::Open,
                created_at: now,
                ended_at: None,
                kept: None,
                remove_later: false,
            };
            let done = copies::add(&root, &folder, &task.copy_branch, &task.base)
                .and_then(|()| copies::copy_env(&root, &folder, &env_files));
            made.push(task);
            if let Err(error) = done {
                self.undo(&made);
                return Err(error);
            }
        }
        let saved = self.change(|file| {
            file.tasks.extend(made.iter().cloned());
            if let Some(copy) = new.copy_env {
                file.copy_env.insert(key_of(&ready.repository), copy);
            }
        });
        if let Err(error) = saved {
            self.undo(&made);
            return Err(error);
        }
        Ok(made)
    }

    /// Removes copies no agent has worked in yet.
    fn undo(&self, made: &[Task]) {
        for task in made {
            let _ = self.remove_copy(task);
        }
    }

    fn remove_copy(&self, task: &Task) -> AppResult<()> {
        copies::remove(
            Path::new(&task.repository),
            &self.copies,
            Path::new(&task.folder),
            &task.copy_branch,
        )
    }

    fn check(&self, task: &Task, result: &str) -> AppResult<(MergeCheck, Option<Ready>)> {
        let root = Path::new(&task.repository);
        let head = git_info::find(root)
            .ok_or_else(|| AppError::not_found("The task's repository is gone."))?;
        if head.detached || head.name != task.branch {
            let current = (!head.detached).then_some(head.name);
            return Ok((MergeCheck::OtherBranch { current }, None));
        }
        let head = copies::start_of(root)?.commit;
        Ok(match copies::outlook(root, &head, result)? {
            Outlook::Conflicts(files) => (MergeCheck::Conflicts { files }, None),
            Outlook::Clean(tree) if copies::same_files(root, &tree, &head) => {
                (MergeCheck::Nothing, None)
            }
            Outlook::Clean(tree) => (MergeCheck::Clean, Some(Ready { head, tree })),
        })
    }

    /// Everything the agent changed since it started, and whether it merges.
    pub fn review(&self, id: &str) -> AppResult<Review> {
        let task = self.open_task(id)?;
        let result = copies::result_of(Path::new(&task.folder), &task.env_files)?;
        let root = Path::new(&task.repository);
        // From where its history left the branch: an agent that brought the
        // branch's newer commits in is not shown as having written them.
        let mut files = copies::files_between(root, &self.origin(&task, &result), &result)?;
        let more = files.len().saturating_sub(MAX_FILES);
        files.truncate(MAX_FILES);
        let (merge, _) = self.check(&task, &result)?;
        Ok(Review {
            result,
            files,
            more,
            merge,
        })
    }

    fn origin(&self, task: &Task, result: &str) -> String {
        copies::common(Path::new(&task.repository), &task.branch, result)
            .unwrap_or_else(|| task.base.clone())
    }

    /// The diff of one file of a review.
    pub fn diff(
        &self,
        id: &str,
        result: &str,
        path: &str,
        from: Option<&str>,
    ) -> AppResult<FileDiff> {
        let task = self.open_task(id)?;
        if !git_info::is_hash(result) {
            return Err(AppError::invalid("Not a review."));
        }
        let root = Path::new(&task.repository);
        copies::diff_between(root, &self.origin(&task, result), result, path, from)
    }

    /// Merges what the user reviewed as one commit on the task's branch. The
    /// copy stays until [`Board::remove`], which needs the agent stopped.
    pub fn merge(&self, id: &str, reviewed: &str, message: &str, now: u64) -> AppResult<Task> {
        let message = message.trim();
        if message.is_empty() || message.chars().count() > MAX_MESSAGE || message.contains('\0') {
            return Err(AppError::invalid("Write a message for the commit."));
        }
        if !git_info::is_hash(reviewed) {
            return Err(AppError::invalid("Not a review."));
        }
        let _working = self.working.lock();
        let task = self.open_task(id)?;
        let root = Path::new(&task.repository);
        let result = copies::result_of(Path::new(&task.folder), &task.env_files)?;
        if !copies::same_files(root, &result, reviewed) {
            return Err(AppError::new(
                ErrorCode::ReviewOutdated,
                "The agent changed files after you opened this review. Look at the new changes, then merge.",
            ));
        }
        let ready = match self.check(&task, &result)? {
            (_, Some(ready)) => ready,
            (MergeCheck::Conflicts { .. }, _) => {
                return Err(AppError::invalid(
                    "These changes conflict with newer work on the branch.",
                ))
            }
            (MergeCheck::OtherBranch { .. }, _) => {
                return Err(AppError::invalid(format!(
                    "Switch the repository to {} to merge this task.",
                    task.branch
                )))
            }
            _ => return Err(AppError::invalid("There is nothing to merge.")),
        };
        copies::keep(root, &task.id, &result)?;
        copies::merge(root, &ready.head, &ready.tree, message)?;
        self.end(&task, TaskState::Merged, result, now)
    }

    /// Sets the agent's work aside. It can be brought back for 7 days.
    pub fn discard(&self, id: &str, now: u64) -> AppResult<Task> {
        let _working = self.working.lock();
        let task = self.open_task(id)?;
        let folder = Path::new(&task.folder);
        // A copy the user deleted by hand leaves what the agent committed.
        let result = if folder.is_dir() {
            copies::result_of(folder, &task.env_files)?
        } else {
            copies::tip(Path::new(&task.repository), &task.copy_branch)
                .unwrap_or_else(|| task.base.clone())
        };
        copies::keep(Path::new(&task.repository), &task.id, &result)?;
        self.end(&task, TaskState::Discarded, result, now)
    }

    fn end(&self, task: &Task, state: TaskState, kept: String, now: u64) -> AppResult<Task> {
        self.change(|file| {
            let task = file.tasks.iter_mut().find(|t| t.id == task.id)?;
            task.state = state;
            task.ended_at = Some(now);
            task.kept = Some(kept);
            task.remove_later = true;
            Some(task.clone())
        })?
        .ok_or_else(|| AppError::not_found("This task no longer exists."))
    }

    /// Deletes the copy of a task that ended, once its agent has stopped. One
    /// that can't be deleted now is tried again by [`Board::sweep`].
    pub fn remove(&self, id: &str) -> AppResult<()> {
        let _working = self.working.lock();
        let task = self.task(id)?;
        if task.state == TaskState::Open || !task.remove_later {
            return Ok(());
        }
        self.remove_copy(&task)?;
        self.change(|file| {
            if let Some(task) = file.tasks.iter_mut().find(|t| t.id == id) {
                task.remove_later = false;
            }
        })
    }

    /// Brings a discarded task back, with a copy that holds its work.
    pub fn restore(&self, id: &str) -> AppResult<Task> {
        self.remove(id)?;
        let _working = self.working.lock();
        let task = self.task(id)?;
        let (TaskState::Discarded, Some(kept)) = (task.state, &task.kept) else {
            return Err(AppError::invalid("Only a discarded task can be restored."));
        };
        let root = Path::new(&task.repository);
        copies::add(root, Path::new(&task.folder), &task.copy_branch, kept)?;
        copies::copy_env(root, Path::new(&task.folder), &task.env_files)?;
        let restored = self
            .change(|file| {
                let task = file.tasks.iter_mut().find(|t| t.id == id)?;
                task.state = TaskState::Open;
                task.ended_at = None;
                task.kept = None;
                Some(task.clone())
            })?
            .ok_or_else(|| AppError::not_found("This task no longer exists."))?;
        let _ = copies::forget(root, id);
        Ok(restored)
    }

    /// Deletes what is left of ended tasks: copies that were in use, and work
    /// kept for more than 7 days, with the task itself.
    pub fn sweep(&self, now: u64) {
        let ended: Vec<Task> = self
            .list()
            .unwrap_or_default()
            .into_iter()
            .filter(|t| t.state != TaskState::Open)
            .collect();
        let mut gone = HashSet::new();
        for task in ended {
            if self.remove(&task.id).is_err() {
                continue;
            }
            if task
                .ended_at
                .is_some_and(|at| now.saturating_sub(at) > KEPT_FOR)
            {
                let root = Path::new(&task.repository);
                // A repository that is gone took the work with it.
                if copies::forget(root, &task.id).is_ok() || !root.is_dir() {
                    gone.insert(task.id);
                }
            }
        }
        if !gone.is_empty() {
            let _ = self.change(|file| file.tasks.retain(|t| !gone.contains(&t.id)));
        }
    }
}

/// A merge worked out against `head`.
struct Ready {
    head: String,
    tree: String,
}

#[cfg(test)]
mod tests;
