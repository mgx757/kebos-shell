use super::*;
use std::{sync::mpsc, thread, time::Duration};

/// Every test in this binary logs to one folder: the log is process-wide.
fn folder() -> PathBuf {
    init(&std::env::temp_dir().join(format!("oluza-diagnostics-tests-{}", std::process::id())))
}

fn today(dir: &Path) -> String {
    fs::read_to_string(file_for(dir, now())).unwrap_or_default()
}

#[test]
fn file_names_use_the_utc_day() {
    let dir = Path::new("logs");
    assert_eq!(
        file_for(dir, 1_700_000_000),
        dir.join("oluza-shell-2023-11-14.log")
    );
}

#[test]
fn only_the_newest_seven_files_are_kept() {
    let dir =
        std::env::temp_dir().join(format!("oluza-diagnostics-prune-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    for day in 1..=9 {
        fs::write(dir.join(format!("oluza-shell-2026-01-0{day}.log")), "x").unwrap();
    }
    fs::write(dir.join("other.txt"), "kept").unwrap();
    assert_eq!(prune(&dir), 2);
    let mut left: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    assert_eq!(left.len(), 8);
    assert_eq!(left[0], "oluza-shell-2026-01-03.log");
    assert!(left.contains(&"other.txt".to_string()));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_panic_in_a_background_thread_is_written_to_todays_log() {
    let dir = folder();
    let marker = format!("forced-panic-{}", uuid::Uuid::new_v4());
    let (tx, rx) = mpsc::channel();
    let message = marker.clone();
    crate::threads::spawn_with(
        "oluza-test-panic",
        move || panic!("{message}"),
        move |_| tx.send(()).unwrap(),
    )
    .unwrap();
    rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let text = today(&dir);
    let lines: Vec<_> = text.lines().filter(|l| l.contains(&marker)).collect();
    // The panic hook writes the message and location; the thread guard reports it caught.
    assert!(
        lines
            .iter()
            .any(|l| l.contains("panic:") && l.contains("diagnostics")),
        "{text}"
    );
    assert!(lines.iter().any(|l| l.contains("caught a panic")), "{text}");
}

#[cfg(windows)]
#[test]
fn the_log_never_contains_typed_input_project_commands_or_project_paths() {
    use crate::{
        app::AppState,
        error::reported,
        models::{Project, Restart, SessionStatus, Shell},
    };
    let dir = folder();
    let marker = format!("OLUZA_SECRET_{}", uuid::Uuid::new_v4().simple());
    let root = std::env::temp_dir().join(format!("oluza-privacy-{}", uuid::Uuid::new_v4()));
    // The project folder name holds the marker too, like a folder named after a user.
    let project_dir = root.join(&marker);
    fs::create_dir_all(&project_dir).unwrap();
    let state = AppState::open(
        &root.join("data"),
        root.to_string_lossy().into(),
        Arc::new(|_| {}),
    )
    .unwrap();
    let wait = |what: &str, done: &dyn Fn() -> bool| {
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while !done() {
            assert!(std::time::Instant::now() < deadline, "timed out: {what}");
            thread::sleep(Duration::from_millis(50));
        }
    };
    let text_of = |id: &str| {
        let output = state.get_output(id).unwrap();
        let bytes: Vec<u8> = output.chunks.iter().flat_map(|c| c.data.clone()).collect();
        String::from_utf8_lossy(&bytes).into_owned()
    };

    let terminal = state.create_session(Shell::Cmd, "user", None).unwrap();
    state
        .write_terminal(&terminal.id, &format!("echo {marker}\r"))
        .unwrap();
    wait("typed marker echoed", &|| {
        text_of(&terminal.id).matches(&marker).count() >= 2
    });

    let project = Project {
        id: uuid::Uuid::new_v4().to_string(),
        name: "Privacy".into(),
        directory: project_dir.to_string_lossy().into(),
        command: format!("echo {marker} & exit 3"),
        shell: Shell::Cmd,
        restart: Restart::Never,
    };
    state.save_project(project.clone()).unwrap();
    let run = reported("start_project", state.start_project(&project.id)).unwrap();
    wait("project exit", &|| {
        state.get_output(&run.id).is_ok_and(|_| {
            state
                .engine
                .list()
                .iter()
                .any(|s| s.id == run.id && s.status == SessionStatus::Exited)
        })
    });
    // A failed command is logged by code, never by its message.
    let failed = reported("write_terminal", state.write_terminal(&marker, &marker));
    assert!(failed.is_err());
    state.close_session(&terminal.id).unwrap();
    state.engine.shutdown();

    let text = today(&dir);
    assert!(text.contains("session created"), "{text}");
    assert!(text.contains("project started"), "{text}");
    assert!(text.contains("command failed"), "{text}");
    assert!(
        !text.contains(&marker),
        "the diagnostics log contains user data:\n{text}"
    );
    let _ = fs::remove_dir_all(root);
}
