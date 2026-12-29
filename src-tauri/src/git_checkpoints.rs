//! Checkpoints: snapshots of a repository's working tree that an agent's work
//! can be rolled back to. A checkpoint is a commit of every file git would
//! track (tracked and untracked, not ignored), made with a temporary index and
//! kept under `refs/oluza/checkpoints/`. Making one leaves the branch, the
//! index and the files alone; such refs are not pushed by default.
//!
//! Refs are shared by every worktree of a repository, so a linked worktree's
//! checkpoints are kept apart, under `refs/oluza/worktrees/<name>/`: restoring
//! one of another worktree would write that worktree's files here. Git's own
//! per-worktree refs (`refs/worktree/`) are no use for this: `git gc` in the
//! main working tree deletes what they point to.
//!
//! Restoring writes the checkpoint's files back and removes the files made
//! since, so `git status` reads as it did then. The state before a restore is
//! saved as a checkpoint first, so a restore can itself be undone. Ignored
//! files are never touched.
use crate::{
    error::{AppError, AppResult},
    git_changes::{capture_for, git, on_local_drive, safe_relative, MAX_LIST},
    git_info,
};
use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const REFS: &str = "refs/oluza/checkpoints/";
/// The same for linked worktrees, each under its name.
const WORKTREE_REFS: &str = "refs/oluza/worktrees/";
/// Checkpoints kept per working tree; older ones are dropped.
pub const KEEP: usize = 30;
/// Hashing every file of a big tree takes a while the first time.
pub(crate) const SLOW: Duration = Duration::from_secs(60);
pub(crate) const QUICK: Duration = Duration::from_secs(10);
/// A checkpoint keeps each file's bytes as they are: with `core.autocrlf`
/// on, LF files would come back as CRLF. Attributes and filters still apply,
/// the same way in and out.
const RAW: [&str; 2] = ["-c", "core.autocrlf=false"];
/// The longest label stored.
const MAX_LABEL: usize = 120;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Checkpoint {
    /// The ref's last part: milliseconds since the Unix epoch.
    pub id: String,
    pub commit: String,
    /// Seconds since the Unix epoch.
    pub at: u64,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Restored {
    /// The checkpoint made of the state before the restore.
    pub before: Checkpoint,
    /// Files removed because the checkpoint did not have them.
    pub removed: usize,
}

/// The repository root of `directory`, refusing what this module never
/// works on.
fn root_of(directory: &str, elevated: bool) -> AppResult<PathBuf> {
    if elevated {
        return Err(AppError::invalid(
            "Checkpoints are not made while OLUZA Shell runs as administrator.",
        ));
    }
    if !on_local_drive(directory) {
        return Err(AppError::invalid(
            "Checkpoints are made for folders on a local drive only.",
        ));
    }
    git_info::find(Path::new(directory))
        .map(|head| head.root)
        .ok_or_else(|| AppError::not_found("This folder is not in a Git repository."))
}

/// A git command that names an author, so `commit-tree` works without the
/// user's own identity set.
pub(crate) fn git_as_app(root: &Path) -> Command {
    let mut command = git(root);
    for (key, value) in [
        ("GIT_AUTHOR_NAME", "OLUZA Shell"),
        ("GIT_AUTHOR_EMAIL", "oluza-shell@localhost"),
        ("GIT_COMMITTER_NAME", "OLUZA Shell"),
        ("GIT_COMMITTER_EMAIL", "oluza-shell@localhost"),
    ] {
        command.env(key, value);
    }
    command
}

pub(crate) fn run(command: Command, timeout: Duration, what: &str) -> AppResult<Vec<u8>> {
    match capture_for(command, MAX_LIST, timeout) {
        Some((out, false, Some(0))) => Ok(out),
        Some((_, true, _)) => Err(AppError::io(format!("git {what}: too much output."))),
        Some(_) => Err(AppError::io(format!("git {what} failed."))),
        None => Err(AppError::io(format!(
            "git {what} did not finish in time, or git is not installed."
        ))),
    }
}

pub(crate) fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).trim().to_owned()
}

/// A temporary index file, removed when dropped.
struct TempIndex(PathBuf);

impl TempIndex {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!("oluza-index-{}", uuid::Uuid::new_v4())))
    }
    fn on(&self, mut command: Command) -> Command {
        command.env("GIT_INDEX_FILE", &self.0);
        command
    }
}

impl Drop for TempIndex {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Where the checkpoints of the working tree at `root` are kept. Every byte of
/// a worktree's name other than a letter, digit or `-` is written as `_xx`, so
/// any name is a valid ref and no two share one.
fn refs_of(root: &Path) -> String {
    match git_info::linked_worktree(root) {
        None => REFS.into(),
        Some(name) => {
            let mut refs = String::from(WORKTREE_REFS);
            for byte in name.bytes() {
                if byte.is_ascii_alphanumeric() || byte == b'-' {
                    refs.push(char::from(byte));
                } else {
                    refs.push_str(&format!("_{byte:02x}"));
                }
            }
            refs.push('/');
            refs
        }
    }
}

/// A label kept to one line of [`MAX_LABEL`] characters.
pub fn clean_label(label: &str) -> String {
    let line: String = label
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = line.chars().take(MAX_LABEL).collect();
    if cut.is_empty() {
        "Checkpoint".into()
    } else {
        cut
    }
}

/// Whether `id` is a checkpoint id this module made: digits only.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit())
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// The time in a checkpoint's id, in seconds. Always taken from the id: the
/// commit has a time of its own, which can be a second earlier.
fn seconds_of(id: &str) -> Option<u64> {
    u64::try_from(id.parse::<u128>().ok()? / 1000).ok()
}

/// Commits every file git would track, and returns the commit's hash. `raw`
/// keeps each file's bytes as they are; without it the user's line-ending
/// settings apply, as in a commit of their own. `without` names files at the
/// root that are left out even if git would track them.
pub(crate) fn commit_files(
    root: &Path,
    label: &str,
    raw: bool,
    without: &[String],
) -> AppResult<String> {
    let index = TempIndex::new();
    // Start from HEAD so the commit's tree is complete; a repository with
    // no commit yet starts empty.
    let mut head = git(root);
    head.args(["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]);
    let parent = capture_for(head, 1024, QUICK)
        .filter(|(_, _, code)| *code == Some(0))
        .map(|(out, _, _)| text(&out))
        .filter(|hash| !hash.is_empty());
    let mut read = index.on(git(root));
    match &parent {
        Some(hash) => read.args(["read-tree", hash]),
        None => read.args(["read-tree", "--empty"]),
    };
    run(read, QUICK, "read-tree")?;
    let mut add = index.on(git(root));
    if raw {
        add.args(RAW);
    }
    add.args(["add", "-A", "--", "."]);
    add.args(without.iter().map(|f| format!(":(top,exclude,literal){f}")));
    run(add, SLOW, "add")?;
    let mut write = index.on(git(root));
    write.arg("write-tree");
    let tree = text(&run(write, QUICK, "write-tree")?);
    let mut commit = git_as_app(root);
    commit.args(["commit-tree", &tree, "-m", label]);
    if let Some(hash) = &parent {
        commit.args(["-p", hash]);
    }
    Ok(text(&run(commit, QUICK, "commit-tree")?))
}

fn snapshot(root: &Path, label: &str) -> AppResult<Checkpoint> {
    let label = clean_label(label);
    let hash = commit_files(root, &label, true, &[])?;
    let refs = refs_of(root);
    // Two checkpoints in one millisecond get the next free id.
    let mut millis = now_millis();
    let existing = list_in(root)?;
    while existing.iter().any(|c| c.id == millis.to_string()) {
        millis += 1;
    }
    let id = millis.to_string();
    let mut update = git(root);
    update.args(["update-ref", &format!("{refs}{id}"), &hash]);
    run(update, QUICK, "update-ref")?;
    prune(root)?;
    Ok(Checkpoint {
        at: seconds_of(&id).unwrap_or(0),
        id,
        commit: hash,
        label,
    })
}

/// Parses `git for-each-ref` lines of `refname NUL hash NUL subject`,
/// keeping the refs right under `refs`.
pub fn parse_refs(output: &[u8], refs: &str) -> Vec<Checkpoint> {
    String::from_utf8_lossy(output)
        .lines()
        .filter_map(|line| {
            let mut parts = line.split('\0');
            let id = parts.next()?.strip_prefix(refs)?.to_owned();
            let commit = parts.next()?.to_owned();
            let label = parts.next().unwrap_or("").to_owned();
            let at = valid_id(&id).then(|| seconds_of(&id))??;
            Some(Checkpoint {
                id,
                commit,
                at,
                label,
            })
        })
        .collect()
}

/// Newest first.
fn list_in(root: &Path) -> AppResult<Vec<Checkpoint>> {
    let refs = refs_of(root);
    let mut command = git(root);
    command.args([
        "for-each-ref",
        "--sort=-refname",
        "--format=%(refname)%00%(objectname)%00%(contents:subject)",
        &refs,
    ]);
    let mut list = parse_refs(&run(command, QUICK, "for-each-ref")?, &refs);
    // Ids are times of different lengths only far apart; sort as numbers.
    list.sort_by(|a, b| b.id.len().cmp(&a.id.len()).then_with(|| b.id.cmp(&a.id)));
    Ok(list)
}

fn prune(root: &Path) -> AppResult<()> {
    drop_after(root, KEEP)
}

/// Deletes the checkpoints of the working tree at `root` past the newest `keep`.
pub(crate) fn drop_after(root: &Path, keep: usize) -> AppResult<()> {
    let refs = refs_of(root);
    for old in list_in(root)?.into_iter().skip(keep) {
        let mut delete = git(root);
        delete.args(["update-ref", "-d", &format!("{refs}{}", old.id)]);
        run(delete, QUICK, "update-ref")?;
    }
    Ok(())
}

pub fn create(directory: &str, label: &str, elevated: bool) -> AppResult<Checkpoint> {
    snapshot(&root_of(directory, elevated)?, label)
}

pub fn list(directory: &str, elevated: bool) -> AppResult<Vec<Checkpoint>> {
    list_in(&root_of(directory, elevated)?)
}

fn nul_list(bytes: &[u8]) -> Vec<String> {
    bytes
        .split(|b| *b == 0)
        .filter(|p| !p.is_empty())
        .map(|p| String::from_utf8_lossy(p).into_owned())
        .collect()
}

/// Removes `relative` under `root` (a file or a link, never a folder's
/// contents), then any folders it leaves empty.
fn remove_file(root: &Path, relative: &str) -> bool {
    let Some(rel) = safe_relative(relative) else {
        return false;
    };
    let path = root.join(&rel);
    let Ok(meta) = fs::symlink_metadata(&path) else {
        return false;
    };
    if meta.is_dir() || fs::remove_file(&path).is_err() {
        return false;
    }
    let mut parent = path.parent();
    while let Some(dir) = parent {
        if dir == root || fs::remove_dir(dir).is_err() {
            break;
        }
        parent = dir.parent();
    }
    true
}

/// The paths of `present` that `kept` doesn't have. With `ignore_case`, two
/// spellings are one file: after `a.txt` was renamed `A.txt`, removing the new
/// name would remove the file just written back.
fn made_since<'a>(present: &'a [String], kept: &[String], ignore_case: bool) -> Vec<&'a str> {
    let key = |path: &str| {
        if ignore_case {
            path.to_lowercase()
        } else {
            path.to_owned()
        }
    };
    let kept: std::collections::HashSet<String> = kept.iter().map(|p| key(p)).collect();
    present
        .iter()
        .map(String::as_str)
        .filter(|path| !kept.contains(&key(path)))
        .collect()
}

pub fn restore(
    directory: &str,
    id: &str,
    before_label: &str,
    elevated: bool,
) -> AppResult<Restored> {
    if !valid_id(id) {
        return Err(AppError::invalid("Not a checkpoint."));
    }
    let root = root_of(directory, elevated)?;
    let target = list_in(&root)?
        .into_iter()
        .find(|c| c.id == id)
        .ok_or_else(|| AppError::not_found("That checkpoint no longer exists."))?;
    let before = snapshot(&root, before_label)?;
    // Write the checkpoint's files over the working tree.
    let index = TempIndex::new();
    let mut read = index.on(git(&root));
    read.args(["read-tree", &target.commit]);
    run(read, QUICK, "read-tree")?;
    let mut checkout = index.on(git(&root));
    checkout.args(RAW).args(["checkout-index", "-a", "-f"]);
    run(checkout, SLOW, "checkout-index")?;
    // Remove what was made since: files git sees now that the checkpoint
    // does not have.
    let mut now = git(&root);
    now.args(["ls-files", "-z", "-c", "-o", "--exclude-standard"]);
    let present = nul_list(&run(now, SLOW, "ls-files")?);
    let mut then = git(&root);
    then.args(["ls-tree", "-r", "-z", "--name-only", &target.commit]);
    let kept = nul_list(&run(then, SLOW, "ls-tree")?);
    let removed = made_since(&present, &kept, cfg!(windows))
        .into_iter()
        .filter(|path| remove_file(&root, path))
        .count();
    Ok(Restored { before, removed })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_one_short_line() {
        assert_eq!(
            clean_label("before claude\nstarted\t now"),
            "before claude started now"
        );
        assert_eq!(clean_label("   "), "Checkpoint");
        assert_eq!(clean_label(&"x".repeat(500)).chars().count(), MAX_LABEL);
        assert_eq!(clean_label("قبل codex"), "قبل codex");
    }

    #[test]
    fn only_digit_ids_are_checkpoints() {
        assert!(valid_id("1797291412000"));
        for bad in ["", "abc", "1/../2", "-1", "1 2", &"9".repeat(21)] {
            assert!(!valid_id(bad), "{bad}");
        }
    }

    #[test]
    fn refs_parse_and_foreign_ones_are_skipped() {
        let out = b"refs/oluza/checkpoints/1700000000000\0abc\0before claude\nrefs/oluza/checkpoints/x\0def\0bad id\nrefs/heads/main\0ghi\0no\n";
        let list = parse_refs(out, REFS);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, "1700000000000");
        assert_eq!(list[0].commit, "abc");
        assert_eq!(list[0].at, 1_700_000_000);
        assert_eq!(list[0].label, "before claude");
    }

    #[test]
    fn nothing_runs_while_elevated_or_off_a_local_drive() {
        assert!(create(r"C:\repo", "x", true).is_err());
        assert!(list(r"\\server\share", false).is_err());
        assert!(restore(r"C:\repo", "../x", "x", false).is_err());
    }

    fn git_ok(dir: &Path, args: &[&str]) -> bool {
        Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    fn status(dir: &Path) -> String {
        Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["status", "--porcelain"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default()
    }

    #[test]
    fn a_checkpoint_restores_files_and_status_and_can_be_undone() {
        let dir = std::env::temp_dir().join(format!("oluza-cp-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        if !git_ok(&dir, &["init", "-q"]) {
            println!("SKIPPED: git is not installed");
            return;
        }
        let directory = dir.to_string_lossy().into_owned();
        if !on_local_drive(&directory) {
            println!("SKIPPED: the temp folder is not on a drive letter");
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        fs::write(dir.join(".gitignore"), "ignored.log\n").unwrap();
        fs::write(dir.join("a.txt"), "one\n").unwrap();
        fs::write(dir.join("k.txt"), "keep\n").unwrap();
        assert!(git_ok(&dir, &["add", "."]));
        assert!(git_ok(&dir, &["commit", "-qm", "c1"]));
        fs::write(dir.join("a.txt"), "one\ntwo\n").unwrap();
        fs::write(dir.join("new.txt"), "new\n").unwrap();
        fs::write(dir.join("staged.txt"), "staged\n").unwrap();
        assert!(git_ok(&dir, &["add", "staged.txt"]));
        fs::write(dir.join("ignored.log"), "junk\n").unwrap();
        let then = status(&dir);

        let cp = create(&directory, "before claude", false).unwrap();
        assert_eq!(status(&dir), then, "making a checkpoint changes nothing");
        assert_eq!(list(&directory, false).unwrap()[0], cp);

        // The agent's work.
        fs::write(dir.join("a.txt"), "broken\n").unwrap();
        fs::remove_file(dir.join("k.txt")).unwrap();
        fs::create_dir_all(dir.join("d")).unwrap();
        fs::write(dir.join("d").join("x.txt"), "x\n").unwrap();
        let after_agent = status(&dir);

        let restored = restore(&directory, &cp.id, "before restore", false).unwrap();
        assert_eq!(restored.removed, 1);
        assert_eq!(status(&dir), then);
        assert_eq!(
            fs::read_to_string(dir.join("a.txt"))
                .unwrap()
                .replace('\r', ""),
            "one\ntwo\n"
        );
        assert!(!dir.join("d").exists(), "a folder left empty goes too");
        assert_eq!(
            fs::read_to_string(dir.join("ignored.log")).unwrap(),
            "junk\n"
        );

        // The restore itself can be undone.
        restore(&directory, &restored.before.id, "before restore", false).unwrap();
        assert_eq!(status(&dir), after_agent);
        assert_eq!(list(&directory, false).unwrap().len(), 3);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_name_that_changed_only_in_case_is_not_a_new_file_on_windows() {
        let list = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        let present = list(&["src/Read.txt", "new.txt", "ملف.txt"]);
        let kept = list(&["src/read.txt", "ملف.txt"]);
        assert_eq!(made_since(&present, &kept, true), ["new.txt"]);
        assert_eq!(
            made_since(&present, &kept, false),
            ["src/Read.txt", "new.txt"]
        );
    }

    #[test]
    fn restoring_brings_back_a_file_renamed_only_in_case() {
        let dir = std::env::temp_dir().join(format!("oluza-cp-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let directory = dir.to_string_lossy().into_owned();
        if !git_ok(&dir, &["init", "-q"]) || !on_local_drive(&directory) {
            println!("SKIPPED: no git, or the temp folder is not on a drive letter");
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        fs::write(dir.join("read.txt"), "one\n").unwrap();
        assert!(git_ok(&dir, &["add", "."]));
        assert!(git_ok(&dir, &["commit", "-qm", "c1"]));
        let cp = create(&directory, "before", false).unwrap();
        assert!(git_ok(&dir, &["mv", "read.txt", "Read.txt"]));
        fs::write(dir.join("Read.txt"), "two\n").unwrap();
        restore(&directory, &cp.id, "before restore", false).unwrap();
        assert_eq!(
            fs::read_to_string(dir.join("read.txt"))
                .unwrap()
                .replace('\r', ""),
            "one\n"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_repository_without_commits_can_be_checkpointed_and_only_keep_are_kept() {
        let dir = std::env::temp_dir().join(format!("oluza-cp-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        if !git_ok(&dir, &["init", "-q"]) {
            println!("SKIPPED: git is not installed");
            return;
        }
        let directory = dir.to_string_lossy().into_owned();
        if !on_local_drive(&directory) {
            println!("SKIPPED: the temp folder is not on a drive letter");
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        fs::write(dir.join("a.txt"), "a\n").unwrap();
        for i in 0..KEEP + 2 {
            create(&directory, &format!("cp {i}"), false).unwrap();
        }
        let all = list(&directory, false).unwrap();
        assert_eq!(all.len(), KEEP);
        assert_eq!(all[0].label, format!("cp {}", KEEP + 1));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_worktree_has_its_own_checkpoints_and_gc_keeps_them() {
        let dir = std::env::temp_dir().join(format!("oluza-cp-{}", uuid::Uuid::new_v4()));
        let main = dir.join("main");
        fs::create_dir_all(&main).unwrap();
        if !git_ok(&main, &["init", "-q"]) {
            println!("SKIPPED: git is not installed");
            return;
        }
        fs::write(main.join("a.txt"), "a\n").unwrap();
        assert!(git_ok(&main, &["add", "."]));
        assert!(git_ok(&main, &["commit", "-qm", "c1"]));
        // A name git allows and a ref does not take as it is.
        for name in ["w 1", "w_201"] {
            let folder = dir.join(name).to_string_lossy().into_owned();
            assert!(git_ok(
                &main,
                &["worktree", "add", "-q", "--detach", &folder]
            ));
        }
        let (one, two) = (dir.join("w 1"), dir.join("w_201"));
        fs::write(one.join("only-one.txt"), "1\n").unwrap();
        let in_main = snapshot(&main, "main").unwrap();
        let in_one = snapshot(&one, "one").unwrap();
        snapshot(&two, "two").unwrap();
        assert_eq!(list_in(&main).unwrap(), [in_main]);
        assert_eq!(list_in(&one).unwrap(), std::slice::from_ref(&in_one));
        assert_eq!(list_in(&two).unwrap()[0].label, "two");
        assert_eq!(list_in(&two).unwrap().len(), 1);

        // Git stamps the commit a moment before the checkpoint gets its id, so
        // the two can fall in different seconds. The id's time is the one used.
        let early = format!("{}5000", refs_of(&two));
        assert!(git_ok(&two, &["update-ref", &early, &in_one.commit]));
        assert_eq!(list_in(&two).unwrap()[1].at, 5);

        assert!(git_ok(&main, &["gc", "-q", "--prune=now"]));
        let file = format!("{}:only-one.txt", in_one.commit);
        assert!(git_ok(&one, &["cat-file", "-e", &file]));

        drop_after(&one, 0).unwrap();
        assert!(list_in(&one).unwrap().is_empty());
        assert_eq!(list_in(&main).unwrap().len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }
}
