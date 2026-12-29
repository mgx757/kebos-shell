//! The changes panel: which files in a tab's repository differ from `HEAD`,
//! and the diff of one of them. Read with `git`, never written.
//!
//! Every call passes [`SAFE_ARGS`] so a repository's own config can't make git
//! run a program (fsmonitor, external diff, textconv, hooks). Clean and smudge
//! filters can still run, as with any `git status`, so nothing here runs while
//! the app is elevated.
use crate::platform;
use serde::Serialize;
use std::{
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    time::Duration,
};

/// How long one git call may run.
pub(crate) const TIMEOUT: Duration = Duration::from_secs(5);
/// Files listed at most; the rest are counted as cut.
pub const MAX_FILES: usize = 500;
/// The most of one diff (or untracked file) that is shown.
pub const MAX_DIFF: usize = 512 * 1024;
/// The most `git status` or `--numstat` output that is read.
pub(crate) const MAX_LIST: usize = 4 * 1024 * 1024;

const SAFE_ARGS: [&str; 8] = [
    "--no-optional-locks",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "diff.external=",
    "-c",
    "core.hooksPath=/dev/null",
    "--no-pager",
];

/// How a file differs from `HEAD`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FileStatus {
    Modified,
    Added,
    Deleted,
    Renamed,
    Untracked,
    Conflicted,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangedFile {
    /// Relative to the repository root, with `/`.
    pub path: String,
    /// The name before a rename.
    pub from: Option<String>,
    pub status: FileStatus,
    /// Lines added and removed; `None` for binary or unknown.
    pub added: Option<u32>,
    pub removed: Option<u32>,
}

/// What the panel shows for a folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Changes {
    /// The folder is in no repository, or is not on a local drive.
    NotRepo,
    /// The app runs as administrator.
    Elevated,
    /// `git` is missing, failed or was too slow.
    Unavailable,
    #[serde(rename_all = "camelCase")]
    Repo {
        root: String,
        branch: String,
        files: Vec<ChangedFile>,
        /// Files past [`MAX_FILES`] that are not listed.
        more: usize,
    },
}

/// One file's diff, as unified diff text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDiff {
    pub text: String,
    pub binary: bool,
    /// Cut at [`MAX_DIFF`].
    pub truncated: bool,
}

/// A local drive path such as `C:\x`; network and WSL shares are never read
/// from here (slow, and touching `\\host` sends the user's credentials).
pub(crate) fn on_local_drive(directory: &str) -> bool {
    let b = directory.as_bytes();
    b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/')
}

/// Runs `command`, reading at most `max` bytes of its output. `None` when it
/// could not start or did not finish within [`TIMEOUT`].
fn capture(command: Command, max: usize) -> Option<(Vec<u8>, bool, Option<i32>)> {
    capture_for(command, max, TIMEOUT)
}

/// [`capture`] with its own time limit.
pub(crate) fn capture_for(
    mut command: Command,
    max: usize,
    timeout: Duration,
) -> Option<(Vec<u8>, bool, Option<i32>)> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let out = child.stdout.take()?;
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let limit = u64::try_from(max).unwrap_or(u64::MAX).saturating_add(1);
        let read = out.take(limit).read_to_end(&mut bytes).is_ok();
        let _ = send.send(read.then_some(bytes));
    });
    let bytes = receive.recv_timeout(timeout).ok().flatten();
    // Cut output leaves git waiting on a full pipe; it is stopped either way.
    let status = match bytes {
        Some(ref b) if b.len() <= max => child.wait().ok().and_then(|s| s.code()),
        _ => {
            let _ = child.kill();
            let _ = child.wait();
            None
        }
    };
    let mut bytes = bytes?;
    let cut = bytes.len() > max;
    bytes.truncate(max);
    Some((bytes, cut, status))
}

pub(crate) fn git(root: &Path) -> Command {
    let mut command = platform::low_priority_command("git");
    command.args(SAFE_ARGS).arg("-C").arg(root);
    command
}

/// The status of one `git status --porcelain -z` entry.
fn status_of(code: &[u8]) -> FileStatus {
    let (x, y) = (code[0], code[1]);
    match (x, y) {
        (b'?', b'?') => FileStatus::Untracked,
        (b'U', _) | (_, b'U') | (b'A', b'A') | (b'D', b'D') => FileStatus::Conflicted,
        (b'R', _) | (_, b'R') | (b'C', _) => FileStatus::Renamed,
        (b'D', _) | (_, b'D') => FileStatus::Deleted,
        (b'A', _) => FileStatus::Added,
        _ => FileStatus::Modified,
    }
}

/// Parses `git status --porcelain=v1 -z`.
pub fn parse_status(output: &[u8]) -> Vec<ChangedFile> {
    let mut files = Vec::new();
    let mut fields = output.split(|b| *b == 0);
    while let Some(entry) = fields.next() {
        if entry.len() < 4 || entry[2] != b' ' {
            continue;
        }
        let status = status_of(&entry[..2]);
        let path = String::from_utf8_lossy(&entry[3..]).into_owned();
        // A rename or copy is followed by the name it had.
        let from = if matches!(entry[0], b'R' | b'C') || entry[1] == b'R' {
            fields
                .next()
                .map(|old| String::from_utf8_lossy(old).into_owned())
        } else {
            None
        };
        files.push(ChangedFile {
            path,
            from,
            status,
            added: None,
            removed: None,
        });
    }
    files
}

/// Parses `git diff --numstat -z` into (path, added, removed); binary files
/// have no counts.
pub fn parse_numstat(output: &[u8]) -> Vec<(String, Option<u32>, Option<u32>)> {
    let mut rows = Vec::new();
    let mut fields = output.split(|b| *b == 0);
    while let Some(field) = fields.next() {
        let text = String::from_utf8_lossy(field);
        let mut parts = text.splitn(3, '\t');
        let (Some(added), Some(removed), Some(path)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        // A rename has an empty path, then the old and the new name.
        let path = if path.is_empty() {
            let _old = fields.next();
            match fields.next() {
                Some(new) => String::from_utf8_lossy(new).into_owned(),
                None => continue,
            }
        } else {
            path.to_owned()
        };
        rows.push((path, added.parse().ok(), removed.parse().ok()));
    }
    rows
}

/// The changes of the repository `directory` is in.
pub fn changes(directory: &str, elevated: bool) -> Changes {
    if elevated {
        return Changes::Elevated;
    }
    if !on_local_drive(directory) {
        return Changes::NotRepo;
    }
    let Some(head) = crate::git_info::find(Path::new(directory)) else {
        return Changes::NotRepo;
    };
    let mut status = git(&head.root);
    status.args([
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=all",
        "--ignore-submodules",
    ]);
    let Some((output, _, Some(0))) = capture(status, MAX_LIST) else {
        return Changes::Unavailable;
    };
    let mut files = parse_status(&output);
    // Counts against HEAD; a repository with no commit yet has none.
    let mut numstat = git(&head.root);
    numstat.args([
        "diff",
        "HEAD",
        "--numstat",
        "-z",
        "-M",
        "--no-ext-diff",
        "--no-textconv",
        "--ignore-submodules",
    ]);
    if let Some((output, false, Some(0))) = capture(numstat, MAX_LIST) {
        for (path, added, removed) in parse_numstat(&output) {
            if let Some(file) = files.iter_mut().find(|f| f.path == path) {
                file.added = added;
                file.removed = removed;
            }
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let more = files.len().saturating_sub(MAX_FILES);
    files.truncate(MAX_FILES);
    Changes::Repo {
        root: head.root.to_string_lossy().into_owned(),
        branch: head.name,
        files,
        more,
    }
}

/// A repository-relative path from the list: no drive, root, `..` or option.
pub fn safe_relative(path: &str) -> Option<PathBuf> {
    if path.is_empty() || path.starts_with('-') || path.contains(['\0', ':']) {
        return None;
    }
    let relative = PathBuf::from(path);
    relative
        .components()
        .all(|c| matches!(c, Component::Normal(_)))
        .then_some(relative)
}

pub(crate) fn diff_text(bytes: Vec<u8>, truncated: bool) -> FileDiff {
    let binary = bytes.contains(&0);
    FileDiff {
        text: if binary {
            String::new()
        } else {
            String::from_utf8_lossy(&bytes).into_owned()
        },
        binary,
        truncated,
    }
}

/// An untracked file shown as all added lines, read without git.
pub fn untracked_diff(file: &Path, name: &str) -> Option<FileDiff> {
    let mut bytes = Vec::new();
    let limit = u64::try_from(MAX_DIFF)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    fs::File::open(file)
        .ok()?
        .take(limit)
        .read_to_end(&mut bytes)
        .ok()?;
    let truncated = bytes.len() > MAX_DIFF;
    bytes.truncate(MAX_DIFF);
    if bytes.contains(&0) {
        return Some(diff_text(bytes, truncated));
    }
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text.lines().collect();
    let mut out = format!(
        "--- /dev/null\n+++ b/{name}\n@@ -0,0 +1,{} @@\n",
        lines.len()
    );
    for line in lines {
        out.push('+');
        out.push_str(line);
        out.push('\n');
    }
    Some(FileDiff {
        text: out,
        binary: false,
        truncated,
    })
}

/// The diff of `path` (from [`changes`]) in the repository `directory` is in.
pub fn file_diff(
    directory: &str,
    path: &str,
    from: Option<&str>,
    untracked: bool,
    elevated: bool,
) -> Option<FileDiff> {
    if elevated || !on_local_drive(directory) {
        return None;
    }
    let relative = safe_relative(path)?;
    let from = match from {
        Some(old) => Some(safe_relative(old)?),
        None => None,
    };
    let head = crate::git_info::find(Path::new(directory))?;
    if untracked {
        let file = head.root.join(&relative);
        // A link could point outside the repository.
        let real = fs::canonicalize(&file).ok()?;
        let root = fs::canonicalize(&head.root).ok()?;
        if !real.starts_with(&root) || !real.is_file() {
            return None;
        }
        return untracked_diff(&real, path);
    }
    let mut diff = git(&head.root);
    diff.args([
        "diff",
        "HEAD",
        "-M",
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
        "--",
    ]);
    if let Some(old) = &from {
        diff.arg(old);
    }
    diff.arg(&relative);
    let (bytes, truncated, code) = capture(diff, MAX_DIFF)?;
    // A cut diff is killed, so it has no exit code.
    if !truncated && code != Some(0) {
        return None;
    }
    Some(diff_text(bytes, truncated))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_lines_become_files() {
        let output =
            b" M src/a.rs\0A  new.txt\0 D gone.md\0?? notes/x y.txt\0R  b.rs\0old b.rs\0UU both.rs\0";
        let files = parse_status(output);
        let got: Vec<_> = files
            .iter()
            .map(|f| (f.path.as_str(), f.from.as_deref(), f.status))
            .collect();
        assert_eq!(
            got,
            [
                ("src/a.rs", None, FileStatus::Modified),
                ("new.txt", None, FileStatus::Added),
                ("gone.md", None, FileStatus::Deleted),
                ("notes/x y.txt", None, FileStatus::Untracked),
                ("b.rs", Some("old b.rs"), FileStatus::Renamed),
                ("both.rs", None, FileStatus::Conflicted),
            ]
        );
    }

    #[test]
    fn arabic_names_survive_the_status_list() {
        let output = " M ملف.txt\0".as_bytes();
        assert_eq!(parse_status(output)[0].path, "ملف.txt");
    }

    #[test]
    fn short_or_broken_entries_are_skipped() {
        assert!(parse_status(b"\0M\0xx\0").is_empty());
    }

    #[test]
    fn numstat_gives_counts_and_follows_renames() {
        let output = b"3\t1\tsrc/a.rs\0-\t-\timage.png\x002\t0\t\0old.rs\0new.rs\0";
        let rows = parse_numstat(output);
        assert_eq!(rows[0], ("src/a.rs".into(), Some(3), Some(1)));
        assert_eq!(rows[1], ("image.png".into(), None, None));
        assert_eq!(rows[2].0, "new.rs");
    }

    #[test]
    fn only_plain_relative_paths_are_accepted() {
        for good in ["a.txt", "src/a.rs", "ملف/ب.txt", "x y/z"] {
            assert!(safe_relative(good).is_some(), "{good}");
        }
        for bad in [
            "",
            "../secret",
            "a/../../b",
            "/etc/passwd",
            r"C:\Windows\x",
            r"\\host\share",
            "-p",
            "--output=x",
            "a\0b",
            "./a",
        ] {
            assert!(safe_relative(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn nothing_runs_while_elevated_or_off_a_local_drive() {
        assert_eq!(changes(r"C:\repo", true), Changes::Elevated);
        for dir in [r"\\wsl$\Ubuntu\home", r"\\server\share", "/home/me", ""] {
            assert_eq!(changes(dir, false), Changes::NotRepo, "{dir}");
        }
        assert_eq!(file_diff(r"C:\repo", "a.txt", None, false, true), None);
        assert_eq!(
            file_diff(r"\\server\share", "a.txt", None, false, false),
            None
        );
    }

    #[test]
    fn an_untracked_file_reads_as_added_lines() {
        let dir = std::env::temp_dir().join(format!("oluza-changes-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("n.txt");
        fs::write(&file, "one\nسطر\n").unwrap();
        let diff = untracked_diff(&file, "n.txt").unwrap();
        assert!(!diff.binary && !diff.truncated);
        assert!(
            diff.text.ends_with("@@ -0,0 +1,2 @@\n+one\n+سطر\n"),
            "{}",
            diff.text
        );
        fs::write(&file, b"a\0b").unwrap();
        assert!(untracked_diff(&file, "n.txt").unwrap().binary);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_real_repository_lists_and_diffs_its_changes() {
        let dir = std::env::temp_dir().join(format!("oluza-changes-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let run = |args: &[&str]| {
            Command::new("git")
                .arg("-C")
                .arg(&dir)
                .args(args)
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        };
        if !run(&["init", "-q"]) {
            println!("SKIPPED: git is not installed");
            return;
        }
        fs::write(dir.join("a.txt"), "one\n").unwrap();
        assert!(run(&["add", "a.txt"]));
        assert!(run(&[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "c"
        ]));
        fs::write(dir.join("a.txt"), "one\ntwo\n").unwrap();
        fs::write(dir.join("b.txt"), "new\n").unwrap();
        let directory = dir.to_string_lossy().into_owned();
        if !on_local_drive(&directory) {
            println!("SKIPPED: the temp folder is not on a drive letter");
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        let Changes::Repo { files, more, .. } = changes(&directory, false) else {
            panic!("not read as a repository");
        };
        assert_eq!(more, 0);
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].path, "a.txt");
        assert_eq!(files[0].status, FileStatus::Modified);
        assert_eq!((files[0].added, files[0].removed), (Some(1), Some(0)));
        assert_eq!(files[1].status, FileStatus::Untracked);
        let diff = file_diff(&directory, "a.txt", None, false, false).unwrap();
        assert!(diff.text.contains("\n+two"), "{}", diff.text);
        let new = file_diff(&directory, "b.txt", None, true, false).unwrap();
        assert!(new.text.contains("\n+new"), "{}", new.text);
        let _ = fs::remove_dir_all(&dir);
    }
}
