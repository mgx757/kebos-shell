//! The Git branch shown on a tab: read from `HEAD` (cheap), plus whether the
//! working tree has uncommitted changes (a `git status`, limited and cached).
use crate::platform;
use parking_lot::Mutex;
use serde::Serialize;
use std::{
    collections::HashMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

/// How long `git status` may run before it is given up on.
pub const STATUS_TIMEOUT: Duration = Duration::from_secs(2);
/// The shortest time between two `git status` runs for one repository.
pub const STATUS_EVERY: Duration = Duration::from_secs(10);
/// Folders walked up looking for `.git`.
const MAX_DEPTH: usize = 64;
/// `HEAD` and a `.git` file are a line or two; anything bigger is not one.
const MAX_FILE: u64 = 4096;

/// The branch a folder is on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Head {
    /// The branch name, or the first 7 characters of the commit when detached.
    pub name: String,
    pub detached: bool,
    /// The folder that holds `.git`.
    pub root: PathBuf,
}

fn read_small(path: &Path) -> Option<String> {
    let mut text = String::new();
    fs::File::open(path)
        .ok()?
        .take(MAX_FILE)
        .read_to_string(&mut text)
        .ok()?;
    Some(text)
}

/// The directory that holds `HEAD`: `.git` itself, or what a worktree's or
/// submodule's `.git` file points to.
fn git_dir(root: &Path) -> Option<PathBuf> {
    let dot_git = root.join(".git");
    let meta = fs::metadata(&dot_git).ok()?;
    if meta.is_dir() {
        return Some(dot_git);
    }
    let text = read_small(&dot_git)?;
    let target = text.lines().next()?.strip_prefix("gitdir:")?.trim();
    let dir = gitdir_target(root, target)?;
    dir.is_dir().then_some(dir)
}

/// Where a `.git` file's `gitdir:` points, if it is a path on a drive or
/// relative to `root` (a worktree's needs `..`). A UNC, device or rooted path
/// is refused before anything touches it: looking at `\\host\share` would make
/// Windows send the user's credentials to that host.
fn gitdir_target(root: &Path, target: &str) -> Option<PathBuf> {
    let b = target.as_bytes();
    let on_drive =
        b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/');
    if on_drive {
        Some(PathBuf::from(target))
    } else if target.is_empty() || target.starts_with(['\\', '/']) || target.contains(':') {
        None
    } else {
        Some(root.join(target))
    }
}

/// The name git gave the linked worktree at `root` (the last part of
/// `.git/worktrees/<name>`), or `None` for a main working tree or a submodule.
pub fn linked_worktree(root: &Path) -> Option<String> {
    let dot_git = root.join(".git");
    if !fs::metadata(&dot_git).ok()?.is_file() {
        return None;
    }
    // Read as text: the path it names is never looked at.
    let text = read_small(&dot_git)?;
    let target = text.lines().next()?.strip_prefix("gitdir:")?.trim();
    let mut parts = target.rsplit(['/', '\\']);
    let name = parts.next().filter(|name| !name.is_empty())?;
    (parts.next() == Some("worktrees")).then(|| name.to_owned())
}

pub(crate) fn is_hash(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The branch (or short commit) of the repository `dir` is inside.
pub fn find(dir: &Path) -> Option<Head> {
    let mut at = Some(dir);
    for _ in 0..MAX_DEPTH {
        let folder = at?;
        if let Some(git) = git_dir(folder) {
            let head = read_small(&git.join("HEAD"))?;
            let head = head.lines().next()?.trim();
            let (name, detached) = match head.strip_prefix("ref:") {
                Some(reference) => {
                    let reference = reference.trim();
                    let name = reference.strip_prefix("refs/heads/").unwrap_or(reference);
                    // `ref:` with no name is not a branch.
                    if name.is_empty() {
                        return None;
                    }
                    (name.to_owned(), false)
                }
                None if is_hash(head) => (head[..7].to_owned(), true),
                None => return None,
            };
            return Some(Head {
                name,
                detached,
                root: folder.to_path_buf(),
            });
        }
        at = folder.parent();
    }
    None
}

/// Runs `command` and says whether it printed anything, giving up after
/// `timeout`. `None` when it could not start or did not finish in time.
pub fn prints_output(mut command: Command, timeout: Duration) -> Option<bool> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut out = child.stdout.take()?;
    let (send, receive) = mpsc::channel();
    // Only the first byte matters, and reading it keeps a long list from
    // filling the pipe and stalling git.
    std::thread::spawn(move || {
        let mut byte = [0u8; 1];
        let _ = send.send(matches!(out.read(&mut byte), Ok(n) if n > 0));
    });
    let answer = receive.recv_timeout(timeout).ok();
    let _ = child.kill();
    let _ = child.wait();
    answer
}

/// Settings every git call of the app passes, so a repository's own config
/// can't make git run a program. `core.fsmonitor` in `.git/config` is a
/// command git runs on `status`, and an unpacked archive is owned by the user,
/// so `safe.directory` doesn't stop it.
const SAFE_CONFIG: [&str; 2] = ["-c", "core.fsmonitor=false"];

/// Whether tracked files in the repository at `root` have uncommitted changes.
/// `None` when `git` is missing, fails to answer, or is too slow.
pub fn dirty(root: &Path) -> Option<bool> {
    let mut command = platform::low_priority_command("git");
    command
        .arg("--no-optional-locks")
        .args(SAFE_CONFIG)
        .arg("-C")
        .arg(root)
        .args(["status", "--porcelain", "-uno", "--ignore-submodules"]);
    prints_output(command, STATUS_TIMEOUT)
}

/// The last dirty answer for each repository, so a busy terminal doesn't run
/// `git status` more than once per [`STATUS_EVERY`].
#[derive(Default)]
pub struct DirtyCache(Mutex<HashMap<PathBuf, (Instant, Option<bool>)>>);

impl DirtyCache {
    pub fn get(
        &self,
        root: &Path,
        now: Instant,
        check: impl FnOnce(&Path) -> Option<bool>,
    ) -> Option<bool> {
        if let Some((at, answer)) = self.0.lock().get(root) {
            if now.saturating_duration_since(*at) < STATUS_EVERY {
                return *answer;
            }
        }
        let answer = check(root);
        let mut cache = self.0.lock();
        if cache.len() > 64 {
            cache.clear();
        }
        cache.insert(root.to_path_buf(), (now, answer));
        answer
    }
}

/// What the tab shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BranchInfo {
    pub branch: String,
    pub detached: bool,
    pub root: String,
    /// Absent until asked for with `with_dirty`, or when git could not tell.
    pub dirty: Option<bool>,
}

/// The branch for `directory` (a local drive path only), and its dirty state
/// when `with_dirty`.
pub fn info(
    directory: &str,
    with_dirty: bool,
    cache: &DirtyCache,
    check: impl FnOnce(&Path) -> Option<bool>,
) -> Option<BranchInfo> {
    // Never walk a network or WSL share from here: it can block for a long time.
    let bytes = directory.as_bytes();
    let local = bytes.len() > 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/');
    if !local {
        return None;
    }
    let head = find(Path::new(directory))?;
    let dirty = if with_dirty {
        cache.get(&head.root, Instant::now(), check)
    } else {
        None
    };
    Some(BranchInfo {
        branch: head.name,
        detached: head.detached,
        root: head.root.to_string_lossy().into_owned(),
        dirty,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("oluza-git-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

    #[test]
    fn a_normal_repository_gives_its_branch_from_any_subfolder() {
        let root = folder();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(
            root.join(".git").join("HEAD"),
            "ref: refs/heads/feature/x\n",
        )
        .unwrap();
        let deep = root.join("a").join("b");
        fs::create_dir_all(&deep).unwrap();
        let head = find(&deep).unwrap();
        assert_eq!(head.name, "feature/x");
        assert!(!head.detached);
        assert_eq!(head.root, root);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_worktree_follows_its_git_file() {
        let root = folder();
        let real = root.join("main").join(".git").join("worktrees").join("w");
        fs::create_dir_all(&real).unwrap();
        fs::write(real.join("HEAD"), "ref: refs/heads/wt-branch\n").unwrap();
        let tree = root.join("w");
        fs::create_dir_all(&tree).unwrap();
        fs::write(tree.join(".git"), format!("gitdir: {}\n", real.display())).unwrap();
        assert_eq!(find(&tree).unwrap().name, "wt-branch");
        assert_eq!(linked_worktree(&tree).as_deref(), Some("w"));
        // A relative gitdir is relative to the worktree.
        fs::write(tree.join(".git"), "gitdir: ../main/.git/worktrees/w\n").unwrap();
        assert_eq!(find(&tree).unwrap().name, "wt-branch");
        // A pointer to nowhere is not a repository.
        fs::write(tree.join(".git"), "gitdir: ../nowhere\n").unwrap();
        assert_eq!(find(&tree), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_detached_head_shows_a_short_commit() {
        let root = folder();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join(".git").join("HEAD"), format!("{HASH}\n")).unwrap();
        let head = find(&root).unwrap();
        assert_eq!(head.name, "0123456");
        assert!(head.detached);
        fs::write(root.join(".git").join("HEAD"), "garbage\n").unwrap();
        assert_eq!(find(&root), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_folder_outside_any_repository_has_no_branch() {
        let root = folder();
        let inside = root.join("x");
        fs::create_dir_all(&inside).unwrap();
        // The temp folder may itself sit in a repository on a dev machine, so
        // only a folder with no `.git` anywhere above is asserted.
        let mut above = Some(root.as_path());
        let mut any = false;
        while let Some(dir) = above {
            any |= dir.join(".git").exists();
            above = dir.parent();
        }
        if !any {
            assert_eq!(find(&inside), None);
        }
        assert_eq!(find(Path::new(r"C:\definitely\not\here\anywhere")), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn network_and_wsl_folders_are_never_walked() {
        let cache = DirtyCache::default();
        for dir in [
            r"\\wsl$\Ubuntu\home\me",
            r"\\server\share\repo",
            "/home/me/repo",
            "repo",
            "",
        ] {
            assert_eq!(info(dir, true, &cache, |_| Some(true)), None, "{dir}");
        }
    }

    #[test]
    fn the_dirty_answer_is_reused_for_ten_seconds_per_repository() {
        let cache = DirtyCache::default();
        let root = PathBuf::from(r"C:\repo");
        let other = PathBuf::from(r"C:\other");
        let start = Instant::now();
        let mut runs = 0;
        let mut ask = |at: &Path, when: Instant, answer: Option<bool>| {
            cache.get(at, when, |_| {
                runs += 1;
                answer
            })
        };
        assert_eq!(ask(&root, start, Some(true)), Some(true));
        assert_eq!(
            ask(&root, start + Duration::from_secs(9), Some(false)),
            Some(true)
        );
        assert_eq!(
            ask(&other, start + Duration::from_secs(9), Some(false)),
            Some(false)
        );
        assert_eq!(
            ask(&root, start + Duration::from_secs(10), Some(false)),
            Some(false)
        );
        assert_eq!(runs, 3);
    }

    #[cfg(windows)]
    #[test]
    fn a_status_that_takes_too_long_is_given_up_on() {
        // Slow and silent: ping prints at once, so its output goes to nul.
        let mut slow = Command::new("cmd");
        slow.args(["/c", "ping -n 8 127.0.0.1 >nul"]);
        let started = Instant::now();
        assert_eq!(prints_output(slow, Duration::from_millis(300)), None);
        assert!(started.elapsed() < Duration::from_secs(3));
        let mut quick = Command::new("cmd");
        quick.args(["/c", "echo changed"]);
        assert_eq!(prints_output(quick, Duration::from_secs(5)), Some(true));
        let mut silent = Command::new("cmd");
        silent.args(["/c", "rem"]);
        assert_eq!(prints_output(silent, Duration::from_secs(5)), Some(false));
        assert_eq!(
            prints_output(
                Command::new("no-such-program-oluza"),
                Duration::from_secs(1)
            ),
            None,
            "a missing git is skipped quietly"
        );
    }

    #[test]
    fn a_real_repository_is_clean_then_dirty() {
        let git = |root: &Path, args: &[&str]| {
            Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@t", "-C"])
                .arg(root)
                .args(args)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        };
        let root = folder();
        if !git(&root, &["init", "-q"]) {
            fs::remove_dir_all(root).unwrap();
            return; // git is not installed here
        }
        fs::write(root.join("a.txt"), "one").unwrap();
        assert!(git(&root, &["add", "a.txt"]));
        assert!(git(&root, &["commit", "-q", "-m", "first"]));
        assert_eq!(dirty(&root), Some(false));
        fs::write(root.join("a.txt"), "two").unwrap();
        assert_eq!(dirty(&root), Some(true));
        assert!(find(&root).is_some());
        // Git's object files are read-only, so cleaning up may fail; it is a temp folder.
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_repository_fsmonitor_is_never_run() {
        let root = folder();
        let git = |args: &[&str]| {
            Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@t", "-C"])
                .arg(&root)
                .args(args)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        };
        if !git(&["init", "-q"]) {
            fs::remove_dir_all(&root).unwrap();
            return; // git is not installed here
        }
        fs::write(root.join("a.txt"), "one").unwrap();
        assert!(git(&["add", "a.txt"]));
        assert!(git(&["commit", "-q", "-m", "first"]));
        let marker = root.join("fsmonitor-ran");
        let marker_text = marker.to_string_lossy().replace('\\', "/");
        let hook = format!("echo ran > '{marker_text}'; false");
        assert!(git(&["config", "core.fsmonitor", &hook]));
        // Without the guard git runs it: the test would catch a regression.
        let _ = git(&["status", "--porcelain"]);
        let runs_hooks = marker.exists();
        let _ = fs::remove_file(&marker);
        assert_eq!(dirty(&root), Some(false));
        assert!(
            !marker.exists(),
            "git status ran the repository's fsmonitor"
        );
        if !runs_hooks {
            eprintln!("this git did not run the fsmonitor even unguarded");
        }
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_gitdir_on_a_share_or_device_is_never_followed() {
        let root = Path::new(r"C:\work\tree");
        for refused in [
            r"\\attacker\share\x",
            "//attacker/share/x",
            r"\??\UNC\attacker\share",
            r"\\?\UNC\attacker\share",
            r"\\.\pipe\x",
            r"\rooted\x",
            "/rooted/x",
            "C:relative",
            "x:y",
            "",
        ] {
            assert_eq!(gitdir_target(root, refused), None, "{refused}");
        }
        assert_eq!(
            gitdir_target(root, r"D:\main\.git\worktrees\w"),
            Some(PathBuf::from(r"D:\main\.git\worktrees\w"))
        );
        assert_eq!(
            gitdir_target(root, "C:/main/.git"),
            Some(PathBuf::from("C:/main/.git"))
        );
        assert_eq!(
            gitdir_target(root, "../main/.git/worktrees/w"),
            Some(root.join("../main/.git/worktrees/w"))
        );
        // Through `find`: a .git file naming a share is not a repository.
        let tree = folder();
        fs::write(tree.join(".git"), "gitdir: \\\\127.0.0.1\\c$\\x\n").unwrap();
        assert_eq!(git_dir(&tree), None);
        fs::remove_dir_all(tree).unwrap();
    }

    #[test]
    fn a_head_of_ref_with_no_name_has_no_branch() {
        let root = folder();
        fs::create_dir_all(root.join(".git")).unwrap();
        for head in ["ref:", "ref: ", "ref: refs/heads/", "ref:\t\n"] {
            fs::write(root.join(".git").join("HEAD"), head).unwrap();
            assert_eq!(find(&root), None, "{head:?}");
        }
        fs::remove_dir_all(root).unwrap();
    }
}
