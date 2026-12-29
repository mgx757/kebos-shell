//! Git side of the agents board: each agent works in a linked worktree on a
//! branch of its own (a "copy"), and what it made is compared, merged or set
//! aside from here.
//!
//! Merging is all or nothing. The merge is worked out in git's object store
//! first (`merge-tree`), which touches no file, and the branch then moves by a
//! fast-forward to the finished commit, which git refuses as a whole when it
//! would overwrite something the user has not committed. Hooks never run here
//! (see `git_changes`): an agent can write them.
use crate::{
    error::{AppError, AppResult, ErrorCode},
    git_changes::{self, capture_for, git, ChangedFile, FileDiff, FileStatus},
    git_checkpoints::{self, run, text, QUICK, SLOW},
    git_info,
};
use std::{fs, path::Path, process::Command, time::Duration};

/// Work set aside, kept for a while so it can be brought back.
const KEPT_REFS: &str = "refs/oluza/kept/";
/// Checking out a big repository takes a while.
const CHECKOUT: Duration = Duration::from_secs(300);
/// The biggest `.env` file copied.
const MAX_ENV: u64 = 1024 * 1024;

/// A git command that writes files: paths past 260 characters are allowed.
fn writing(root: &Path) -> Command {
    let mut command = git(root);
    command.args(["-c", "core.longpaths=true"]);
    command
}

/// Where a task starts from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Start {
    pub branch: String,
    pub commit: String,
}

fn commit_at(root: &Path, name: &str) -> Option<String> {
    let mut command = git(root);
    command.args(["rev-parse", "--verify", "--quiet"]);
    command.arg(format!("{name}^{{commit}}"));
    capture_for(command, 1024, QUICK)
        .filter(|(_, _, code)| *code == Some(0))
        .map(|(out, _, _)| text(&out))
        .filter(|hash| git_info::is_hash(hash))
}

/// The newest commit of a branch.
pub fn tip(root: &Path, branch: &str) -> Option<String> {
    commit_at(root, &format!("refs/heads/{branch}"))
}

/// The newest commit that both `branch` and `commit` contain.
pub fn common(root: &Path, branch: &str, commit: &str) -> Option<String> {
    let mut command = git(root);
    command.args(["merge-base", &format!("refs/heads/{branch}"), commit]);
    capture_for(command, 1024, QUICK)
        .filter(|(_, _, code)| *code == Some(0))
        .map(|(out, _, _)| text(&out))
        .filter(|hash| git_info::is_hash(hash))
}

pub fn no_repository() -> AppError {
    AppError::new(
        ErrorCode::NoRepository,
        "This folder is not in a Git repository.",
    )
}

/// The branch and commit checked out at `root`.
pub fn start_of(root: &Path) -> AppResult<Start> {
    let head = git_info::find(root).ok_or_else(no_repository)?;
    let commit = commit_at(root, "HEAD").ok_or_else(|| {
        AppError::new(
            ErrorCode::NoCommit,
            "This repository has no commit yet. Make one, then start an agent.",
        )
    })?;
    if head.detached {
        return Err(AppError::new(
            ErrorCode::NoBranch,
            "No branch is checked out in this repository. Switch to a branch, then start an agent.",
        ));
    }
    Ok(Start {
        branch: head.name,
        commit,
    })
}

/// How many files have changes that are not in a commit, which a copy won't have.
pub fn uncommitted(root: &Path) -> AppResult<usize> {
    let mut status = git(root);
    status.args(["status", "--porcelain=v1", "-z", "--ignore-submodules"]);
    let out = run(status, SLOW, "status")?;
    Ok(git_changes::parse_status(&out).len())
}

/// The `.env` files at the root that git ignores, so a copy won't have them.
pub fn env_files(root: &Path) -> AppResult<Vec<String>> {
    let mut list = git(root);
    list.args(["ls-files", "-z", "-o", "-i", "--exclude-standard", "--"]);
    list.args([":(top,glob).env", ":(top,glob).env.*"]);
    let out = run(list, SLOW, "ls-files")?;
    Ok(out
        .split(|b| *b == 0)
        .filter_map(|name| std::str::from_utf8(name).ok())
        .filter(|name| !name.is_empty() && !name.contains('/'))
        .filter(|name| {
            fs::symlink_metadata(root.join(name)).is_ok_and(|m| m.is_file() && m.len() <= MAX_ENV)
        })
        .map(str::to_owned)
        .collect())
}

/// Makes a copy of `commit` in `folder`, on the new branch `branch`.
pub fn add(root: &Path, folder: &Path, branch: &str, commit: &str) -> AppResult<()> {
    let mut command = writing(root);
    command.args(["worktree", "add", "--quiet", "--no-track", "-b", branch]);
    command.arg(folder).arg(commit);
    run(command, CHECKOUT, "worktree add").map(|_| ())
}

/// Copies the user's `.env` files into a new copy.
pub fn copy_env(root: &Path, folder: &Path, files: &[String]) -> AppResult<()> {
    for name in files {
        let to = folder.join(name);
        // The commit may have a file of that name by now.
        if fs::symlink_metadata(&to).is_ok() {
            continue;
        }
        fs::copy(root.join(name), &to)
            .map_err(|e| AppError::io(format!("Could not copy {name}: {e}")))?;
    }
    Ok(())
}

/// Everything in the copy at `folder` as one commit, whether the agent
/// committed it or not. Files git ignores and the copied `.env` files are left out.
pub fn result_of(folder: &Path, env: &[String]) -> AppResult<String> {
    git_checkpoints::commit_files(folder, "Agent result", false, env)
}

fn tree_of(root: &Path, commit: &str) -> Option<String> {
    let mut command = git(root);
    command.args(["rev-parse", "--verify", "--quiet"]);
    command.arg(format!("{commit}^{{tree}}"));
    capture_for(command, 1024, QUICK)
        .filter(|(_, _, code)| *code == Some(0))
        .map(|(out, _, _)| text(&out))
}

/// Whether two commits hold the same files.
pub fn same_files(root: &Path, a: &str, b: &str) -> bool {
    tree_of(root, a).is_some_and(|tree| tree_of(root, b) == Some(tree))
}

/// Parses `git diff --name-status -z`.
fn parse_names(output: &[u8]) -> Vec<ChangedFile> {
    let mut fields = output.split(|b| *b == 0).filter(|f| !f.is_empty());
    let mut files = Vec::new();
    let path = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    while let (Some(code), Some(first)) = (fields.next(), fields.next()) {
        let (status, from, to) = match code[0] {
            b'R' | b'C' => match fields.next() {
                Some(to) => (FileStatus::Renamed, Some(path(first)), path(to)),
                None => break,
            },
            b'A' => (FileStatus::Added, None, path(first)),
            b'D' => (FileStatus::Deleted, None, path(first)),
            _ => (FileStatus::Modified, None, path(first)),
        };
        files.push(ChangedFile {
            path: to,
            from,
            status,
            added: None,
            removed: None,
        });
    }
    files
}

const DIFF: [&str; 4] = [
    "-M",
    "--no-ext-diff",
    "--no-textconv",
    "--ignore-submodules",
];

/// The files that differ between two commits, with their line counts.
pub fn files_between(root: &Path, from: &str, to: &str) -> AppResult<Vec<ChangedFile>> {
    let diff = |format: &str| {
        let mut command = git(root);
        command.args(["diff", format, "-z"]).args(DIFF);
        command.args([from, to, "--"]);
        run(command, SLOW, "diff")
    };
    let mut files = parse_names(&diff("--name-status")?);
    for (path, added, removed) in git_changes::parse_numstat(&diff("--numstat")?) {
        if let Some(file) = files.iter_mut().find(|f| f.path == path) {
            file.added = added;
            file.removed = removed;
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

/// The diff of one file between two commits.
pub fn diff_between(
    root: &Path,
    from: &str,
    to: &str,
    path: &str,
    old: Option<&str>,
) -> AppResult<FileDiff> {
    let mut command = git(root);
    command.args(["diff", "--no-color"]).args(DIFF);
    command.args([from, to, "--"]);
    for name in old.into_iter().chain([path]) {
        if git_changes::safe_relative(name).is_none() {
            return Err(AppError::invalid("Not a file of this repository."));
        }
        command.arg(format!(":(top,literal){name}"));
    }
    match capture_for(command, git_changes::MAX_DIFF, SLOW) {
        // A cut diff is killed, so it has no exit code.
        Some((bytes, cut, code)) if cut || code == Some(0) => {
            Ok(git_changes::diff_text(bytes, cut))
        }
        _ => Err(AppError::io("git diff failed.")),
    }
}

/// How `result` would merge into what is checked out at `root`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outlook {
    /// The tree the merge would make.
    Clean(String),
    Conflicts(Vec<String>),
}

/// Works the merge out without touching a file.
pub fn outlook(root: &Path, head: &str, result: &str) -> AppResult<Outlook> {
    let mut command = git(root);
    command.args(["merge-tree", "--write-tree", "--name-only", "--no-messages"]);
    command.args(["-z", head, result]);
    let answer = capture_for(command, git_changes::MAX_LIST, SLOW);
    let Some((out, false, Some(code @ (0 | 1)))) = answer else {
        return Err(AppError::new(
            ErrorCode::GitTooOld,
            "Git could not work out the merge. It needs Git 2.38 or newer.",
        ));
    };
    let mut fields = out
        .split(|b| *b == 0)
        .map(text)
        .filter(|field| !field.is_empty());
    let tree = fields.next().unwrap_or_default();
    if !git_info::is_hash(&tree) {
        return Err(AppError::io("Git could not work out the merge."));
    }
    Ok(if code == 0 {
        Outlook::Clean(tree)
    } else {
        Outlook::Conflicts(fields.collect())
    })
}

/// Adds the finished merge `tree` to the branch at `root` as one commit on top
/// of `head`, by the user. Nothing changes when it can't.
pub fn merge(root: &Path, head: &str, tree: &str, message: &str) -> AppResult<String> {
    let mut commit = git(root);
    commit.args(["commit-tree", tree, "-p", head, "-m", message]);
    let hash = run(commit, QUICK, "commit-tree")
        .map(|out| text(&out))
        .map_err(|_| {
            AppError::new(
                ErrorCode::GitIdentity,
                "Git could not make the commit. Set your name and email in Git (user.name and user.email), then try again.",
            )
        })?;
    // Refused as a whole when the branch moved or a changed file is in the way.
    let mut forward = writing(root);
    forward.args(["merge", "--ff-only", "--no-autostash", "--quiet", &hash]);
    run(forward, CHECKOUT, "merge").map_err(|_| {
        AppError::new(
            ErrorCode::MergeBlocked,
            "Nothing was merged. Files the agent changed also have changes of yours that are not in a commit, or the branch just moved. Commit or put aside your changes, then try again.",
        )
    })?;
    Ok(hash)
}

/// Keeps `commit` under `id`, so it can be brought back after its copy is gone.
pub fn keep(root: &Path, id: &str, commit: &str) -> AppResult<()> {
    let mut command = git(root);
    command.args(["update-ref", &format!("{KEPT_REFS}{id}"), commit]);
    run(command, QUICK, "update-ref").map(|_| ())
}

pub fn forget(root: &Path, id: &str) -> AppResult<()> {
    let mut command = git(root);
    command.args(["update-ref", "-d", &format!("{KEPT_REFS}{id}")]);
    run(command, QUICK, "update-ref").map(|_| ())
}

/// Deletes a copy and its branch. The caller has kept what is worth keeping.
/// `copies` is the folder every copy is in: nothing outside it is deleted.
pub fn remove(root: &Path, copies: &Path, folder: &Path, branch: &str) -> AppResult<()> {
    if folder.parent() != Some(copies) || folder.file_name().is_none() {
        return Err(AppError::invalid("This folder is not an agent's copy."));
    }
    if folder.is_dir() {
        // Its checkpoints would otherwise stay in the repository for good.
        let _ = git_checkpoints::drop_after(folder, 0);
        // Deleted here and not by git: this never follows a link or a junction
        // out of the folder.
        fs::remove_dir_all(folder).map_err(|e| {
            AppError::io(format!(
                "The agent's copy could not be deleted; a program may still be using it. {e}"
            ))
        })?;
    }
    let mut command = writing(root);
    command.args(["worktree", "remove", "--force"]).arg(folder);
    // Fails when git no longer knows the copy, which is as good.
    let _ = run(command, QUICK, "worktree remove");
    if tip(root, branch).is_some() {
        let mut delete = writing(root);
        delete.args(["branch", "-D", "--quiet", branch]);
        run(delete, QUICK, "branch")?;
    }
    Ok(())
}
