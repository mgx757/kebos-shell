//! The board on real repositories: what a copy holds, and that a merge or a
//! discard never costs the user a file.
use super::*;
use crate::git_changes::FileStatus;
use std::process::Command;

struct Fixture {
    dir: PathBuf,
    root: PathBuf,
    board: Board,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// A repository with one commit, or `None` without git.
fn fixture() -> Option<Fixture> {
    let dir = std::env::temp_dir().join(format!("oluza-board-{}", uuid::Uuid::new_v4()));
    let root = dir.join("repo");
    fs::create_dir_all(&root).unwrap();
    if git(&root, &["init", "-q", "-b", "main"]).is_none() {
        println!("SKIPPED: git is not installed");
        return None;
    }
    for (key, value) in [("user.name", "Test User"), ("user.email", "t@example.com")] {
        git(&root, &["config", key, value]).unwrap();
    }
    fs::write(root.join(".gitignore"), ".env\nnode_modules/\n").unwrap();
    fs::write(root.join("a.txt"), "1\n2\n3\n4\n5\n").unwrap();
    fs::write(root.join("b.txt"), "b\n").unwrap();
    commit(&root, "base");
    let board = Board::open(dir.join("agent-tasks.json"), dir.join("copies"));
    Some(Fixture { dir, root, board })
}

fn commit(dir: &Path, message: &str) {
    git(dir, &["add", "-A"]).unwrap();
    git(dir, &["commit", "-qm", message]).unwrap();
}

fn read(path: PathBuf) -> String {
    fs::read_to_string(path).unwrap().replace('\r', "")
}

impl Fixture {
    fn start(&self, agents: &[Agent], copy_env: Option<bool>) -> AppResult<Vec<Task>> {
        self.board.create(
            &NewTask {
                directory: self.root.to_string_lossy().into_owned(),
                title: String::new(),
                prompt: "أصلح الخلل\nand add a test".into(),
                agents: agents.to_vec(),
                copy_env,
            },
            100,
        )
    }
    fn one(&self) -> Task {
        self.start(&[Agent::Claude], None).unwrap().remove(0)
    }
    /// One commit of the agent's, one change it did not commit, one new file.
    fn work(&self, task: &Task) {
        let copy = Path::new(&task.folder);
        fs::write(copy.join("a.txt"), "1\n2\n3\n4\n5\n6\n").unwrap();
        commit(copy, "agent");
        fs::write(copy.join("a.txt"), "1\n2\n3\n4\n5\n6\n7\n").unwrap();
        fs::write(copy.join("new.txt"), "new\n").unwrap();
        fs::create_dir_all(copy.join("node_modules")).unwrap();
        fs::write(copy.join("node_modules").join("x"), "x").unwrap();
    }
    fn head(&self) -> String {
        git(&self.root, &["rev-parse", "HEAD"]).unwrap()
    }
    fn status(&self) -> String {
        git(&self.root, &["status", "--porcelain"]).unwrap()
    }
}

#[test]
fn a_task_is_reviewed_and_merged_as_one_commit_beside_the_users_changes() {
    let Some(f) = fixture() else { return };
    let task = f.one();
    assert_eq!(task.title, "أصلح الخلل and add a test");
    assert_eq!(f.status(), "", "a copy leaves the repository alone");
    f.work(&task);
    let review = f.board.review(&task.id).unwrap();
    assert_eq!(review.merge, MergeCheck::Clean);
    let files: Vec<_> = review
        .files
        .iter()
        .map(|x| (x.path.as_str(), x.status, x.added, x.removed))
        .collect();
    assert_eq!(
        files,
        [
            ("a.txt", FileStatus::Modified, Some(2), Some(0)),
            ("new.txt", FileStatus::Added, Some(1), Some(0)),
        ]
    );
    let diff = f
        .board
        .diff(&task.id, &review.result, "a.txt", None)
        .unwrap();
    assert!(diff.text.contains("+6") && diff.text.contains("+7"));
    assert!(f
        .board
        .diff(&task.id, &review.result, "../x", None)
        .is_err());

    // The branch moved on, and another file has a change in no commit.
    fs::write(f.root.join("a.txt"), "0\n1\n2\n3\n4\n5\n").unwrap();
    commit(&f.root, "mine");
    fs::write(f.root.join("b.txt"), "mine\n").unwrap();
    let before = f.head();
    let merged = f
        .board
        .merge(&task.id, &review.result, "Fix it", 200)
        .unwrap();
    assert_eq!(merged.state, TaskState::Merged);
    assert_eq!(git(&f.root, &["rev-parse", "HEAD^"]).unwrap(), before);
    assert_eq!(
        git(&f.root, &["log", "-1", "--format=%an|%s"]).unwrap(),
        "Test User|Fix it"
    );
    assert_eq!(read(f.root.join("a.txt")), "0\n1\n2\n3\n4\n5\n6\n7\n");
    assert_eq!(read(f.root.join("new.txt")), "new\n");
    assert_eq!(f.status(), "M b.txt", "the user's own change is untouched");

    f.board.remove(&task.id).unwrap();
    assert!(!Path::new(&task.folder).exists());
    assert!(git(&f.root, &["rev-parse", "--verify", &task.copy_branch]).is_none());
    assert!(f
        .board
        .merge(&task.id, &review.result, "again", 201)
        .is_err());
}

#[test]
fn a_merge_that_would_overwrite_the_users_files_changes_nothing() {
    let Some(f) = fixture() else { return };
    let task = f.one();
    f.work(&task);
    let review = f.board.review(&task.id).unwrap();
    let head = f.head();
    let refused = || {
        assert!(f.board.merge(&task.id, &review.result, "m", 2).is_err());
        assert_eq!(f.head(), head);
        assert_eq!(f.board.task(&task.id).unwrap().state, TaskState::Open);
    };
    // A change in the same file.
    fs::write(f.root.join("a.txt"), "mine\n").unwrap();
    refused();
    assert_eq!(read(f.root.join("a.txt")), "mine\n");
    git(&f.root, &["checkout", "-q", "a.txt"]).unwrap();
    // A new file of the same name.
    fs::write(f.root.join("new.txt"), "mine\n").unwrap();
    refused();
    assert_eq!(read(f.root.join("new.txt")), "mine\n");
    fs::remove_file(f.root.join("new.txt")).unwrap();
    // Out of the way, the same review merges.
    f.board.merge(&task.id, &review.result, "m", 3).unwrap();
}

#[test]
fn conflicts_and_another_branch_are_told_before_anything_changes() {
    let Some(f) = fixture() else { return };
    let task = f.one();
    f.work(&task);
    fs::write(f.root.join("a.txt"), "1\n2\n3\n4\n5\nmine\n").unwrap();
    commit(&f.root, "mine");
    let head = f.head();
    let review = f.board.review(&task.id).unwrap();
    assert_eq!(
        review.merge,
        MergeCheck::Conflicts {
            files: vec!["a.txt".into()]
        }
    );
    assert!(f.board.merge(&task.id, &review.result, "m", 2).is_err());
    assert_eq!((f.head(), f.status()), (head, String::new()));

    // The agent brings the branch in and settles it: only its own work shows.
    let copy = Path::new(&task.folder);
    commit(copy, "agent 2");
    assert!(git(copy, &["merge", "-q", "main"]).is_none());
    fs::write(copy.join("a.txt"), "1\n2\n3\n4\n5\nmine\n6\n7\n").unwrap();
    commit(copy, "settled");
    let review = f.board.review(&task.id).unwrap();
    assert_eq!(review.merge, MergeCheck::Clean);
    assert_eq!(review.files[0].added, Some(2));

    git(&f.root, &["switch", "-qc", "other"]).unwrap();
    assert_eq!(
        f.board.review(&task.id).unwrap().merge,
        MergeCheck::OtherBranch {
            current: Some("other".into())
        }
    );
    assert!(f.board.merge(&task.id, &review.result, "m", 2).is_err());
}

#[test]
fn work_done_after_the_review_is_not_merged_unseen() {
    let Some(f) = fixture() else { return };
    let task = f.one();
    assert_eq!(f.board.review(&task.id).unwrap().merge, MergeCheck::Nothing);
    f.work(&task);
    let review = f.board.review(&task.id).unwrap();
    fs::write(Path::new(&task.folder).join("late.txt"), "late\n").unwrap();
    let head = f.head();
    let error = f.board.merge(&task.id, &review.result, "m", 2).unwrap_err();
    assert_eq!(error.code, ErrorCode::ReviewOutdated);
    assert_eq!(f.head(), head);
}

#[test]
fn discarded_work_comes_back_for_seven_days() {
    let Some(f) = fixture() else { return };
    let task = f.one();
    f.work(&task);
    let head = f.head();
    f.board.discard(&task.id, 1_000).unwrap();
    f.board.remove(&task.id).unwrap();
    assert!(!Path::new(&task.folder).exists());
    git(&f.root, &["gc", "-q", "--prune=now"]).unwrap();
    f.board.sweep(1_000 + KEPT_FOR);

    let back = f.board.restore(&task.id).unwrap();
    assert_eq!(back.state, TaskState::Open);
    let copy = Path::new(&back.folder);
    assert_eq!(read(copy.join("a.txt")), "1\n2\n3\n4\n5\n6\n7\n");
    assert_eq!(read(copy.join("new.txt")), "new\n");
    assert_eq!(f.board.review(&task.id).unwrap().files.len(), 2);

    f.board.discard(&task.id, 2_000).unwrap();
    f.board.sweep(2_001 + KEPT_FOR);
    assert!(f.board.list().unwrap().is_empty());
    assert_eq!(git(&f.root, &["for-each-ref", "refs/oluza"]).unwrap(), "");
    assert_eq!((f.head(), f.status()), (head, String::new()));
}

#[test]
fn env_files_are_copied_only_when_allowed_and_never_reach_the_result() {
    let Some(f) = fixture() else { return };
    fs::write(f.root.join(".env"), "TOKEN=secret\n").unwrap();
    let ready = f.board.prepare(&f.root).unwrap();
    assert_eq!(ready.env_files, [".env"]);
    assert_eq!(ready.copy_env, None);
    assert!(f.start(&[Agent::Claude], None).is_err(), "it asks first");
    assert!(f.board.list().unwrap().is_empty());

    let without = f.start(&[Agent::Claude], Some(false)).unwrap().remove(0);
    assert!(!Path::new(&without.folder).join(".env").exists());
    assert_eq!(f.board.prepare(&f.root).unwrap().copy_env, Some(false));

    let task = f.start(&[Agent::Claude], Some(true)).unwrap().remove(0);
    let copy = Path::new(&task.folder);
    assert_eq!(read(copy.join(".env")), "TOKEN=secret\n");
    // Even when the agent stops ignoring it.
    fs::write(copy.join(".gitignore"), "\n").unwrap();
    let files = f.board.review(&task.id).unwrap().files;
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, ".gitignore");
    let saved = read(f.dir.join("agent-tasks.json"));
    assert!(!saved.contains("secret"));
}

#[test]
fn two_agents_get_the_same_task_apart_and_the_list_survives_a_restart() {
    let Some(f) = fixture() else { return };
    let tasks = f.start(&[Agent::Claude, Agent::Codex], None).unwrap();
    assert_eq!(tasks[0].group, tasks[1].group);
    assert_ne!(tasks[0].folder, tasks[1].folder);
    f.work(&tasks[0]);
    assert!(f.board.review(&tasks[1].id).unwrap().files.is_empty());
    let again = Board::open(f.dir.join("agent-tasks.json"), f.dir.join("copies"));
    assert_eq!(again.list().unwrap().len(), 2);
}

#[test]
fn hooks_an_agent_could_write_never_run() {
    let Some(f) = fixture() else { return };
    let hooks = f.root.join(".git").join("hooks");
    fs::create_dir_all(&hooks).unwrap();
    let mark = f.dir.join("hook-ran");
    for name in ["post-checkout", "post-merge", "reference-transaction"] {
        let hook = hooks.join(name);
        let script = format!("#!/bin/sh\necho x > '{}'\n", mark.display()).replace('\\', "/");
        fs::write(&hook, script).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    let task = f.one();
    fs::write(Path::new(&task.folder).join("new.txt"), "new\n").unwrap();
    let review = f.board.review(&task.id).unwrap();
    f.board.merge(&task.id, &review.result, "m", 2).unwrap();
    f.board.remove(&task.id).unwrap();
    assert!(!mark.exists());
}

#[test]
fn unusable_repositories_and_files_are_refused() {
    let Some(f) = fixture() else { return };
    assert!(f.board.prepare(&f.dir).is_err(), "not a repository");
    let empty = f.dir.join("empty");
    fs::create_dir_all(&empty).unwrap();
    git(&empty, &["init", "-q"]).unwrap();
    assert!(f.board.prepare(&empty).is_err(), "no commit");
    git(&f.root, &["checkout", "-q", "--detach"]).unwrap();
    assert!(f.board.prepare(&f.root).is_err(), "no branch");

    // A file this version can't read is kept, and nothing is written over it.
    let path = f.dir.join("other.json");
    fs::write(&path, r#"{"schemaVersion":9,"tasks":[]}"#).unwrap();
    let board = Board::open(path.clone(), f.dir.join("copies"));
    assert!(board.list().is_err());
    assert!(board.change(|_| ()).is_err());
    assert_eq!(read(path), r#"{"schemaVersion":9,"tasks":[]}"#);
}

#[test]
fn only_a_copys_own_folder_is_ever_deleted() {
    let Some(f) = fixture() else { return };
    let copies = f.dir.join("copies");
    for folder in [f.root.clone(), copies.clone(), copies.join("x").join("y")] {
        assert!(crate::agent_copies::remove(&f.root, &copies, &folder, "main").is_err());
    }
    assert!(f.root.join("a.txt").exists());
    assert_eq!(git(&f.root, &["branch", "--show-current"]).unwrap(), "main");
}
