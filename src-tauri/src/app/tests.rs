use super::*;
use std::{fs, thread, time::Duration};

struct Fixture {
    state: Arc<AppState>,
    root: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.state.engine.shutdown();
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn fixture() -> Fixture {
    let root = std::env::temp_dir().join(format!("oluza-app-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(root.join("project")).unwrap();
    let state = AppState::open(
        &root.join("data"),
        root.to_string_lossy().into(),
        Arc::new(|_| {}),
    )
    .unwrap();
    Fixture { state, root }
}

impl Fixture {
    fn project(&self, command: &str) -> Project {
        Project {
            id: uuid::Uuid::new_v4().to_string(),
            name: "Error codes".into(),
            directory: self.root.join("project").to_string_lossy().into(),
            command: command.into(),
            shell: Shell::Powershell,
            restart: Restart::Never,
        }
    }
}

fn code<T>(result: AppResult<T>) -> ErrorCode {
    match result {
        Ok(_) => panic!("the command should have failed"),
        Err(error) => error.code,
    }
}

#[test]
fn session_commands_return_the_right_codes() {
    let f = fixture();
    let s = &f.state;
    assert_eq!(
        code(s.create_session(Shell::Powershell, "restricted", None)),
        ErrorCode::PermissionUnavailable
    );
    let missing = f.root.join("missing").to_string_lossy().into_owned();
    assert_eq!(
        code(s.create_session(Shell::Cmd, "user", Some(missing))),
        ErrorCode::InvalidInput
    );
    assert_eq!(
        code(s.create_session(Shell::Cmd, "user", Some("relative".into()))),
        ErrorCode::InvalidInput
    );
    let unknown = uuid::Uuid::new_v4().to_string();
    assert_eq!(code(s.close_session(&unknown)), ErrorCode::NotFound);
    assert_eq!(code(s.write_terminal(&unknown, "x")), ErrorCode::NotFound);
    assert_eq!(
        code(s.resize_terminal(&unknown, 80, 25)),
        ErrorCode::NotFound
    );
    assert_eq!(code(s.get_output(&unknown)), ErrorCode::NotFound);
    let big = "x".repeat(1024 * 1024 + 1);
    assert_eq!(
        code(s.write_terminal(&unknown, &big)),
        ErrorCode::InvalidInput
    );
    assert_eq!(
        code(s.resize_terminal(&unknown, 1, 25)),
        ErrorCode::InvalidInput
    );
    assert_eq!(
        code(s.resize_terminal(&unknown, 80, 0)),
        ErrorCode::InvalidInput
    );

    // The limit counts sessions still waiting for UAC, which is how it is reached here.
    s.engine.reserve_slots(32);
    let limit = s.create_session(Shell::Cmd, "user", None).unwrap_err();
    assert_eq!(limit.code, ErrorCode::LimitReached);
    assert!(limit.message.contains("limit of 32"), "{}", limit.message);
    s.engine.reserve_slots_release(32);

    s.engine
        .shutting_down
        .store(true, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(
        code(s.create_session(Shell::Cmd, "user", None)),
        ErrorCode::ShuttingDown
    );
}

#[test]
fn project_commands_return_the_right_codes() {
    let f = fixture();
    let s = &f.state;
    let unknown = uuid::Uuid::new_v4().to_string();
    assert_eq!(code(s.start_project(&unknown)), ErrorCode::NotFound);
    assert_eq!(code(s.restart_project(&unknown)), ErrorCode::NotFound);
    assert_eq!(code(s.remove_project(&unknown)), ErrorCode::NotFound);
    assert!(
        s.stop_project(&unknown).is_ok(),
        "stopping nothing is not an error"
    );

    let mut invalid = f.project("exit 0");
    invalid.name = "  ".into();
    assert_eq!(code(s.save_project(invalid)), ErrorCode::InvalidInput);
    let mut invalid = f.project("exit 0");
    invalid.id = "not-a-uuid".into();
    assert_eq!(code(s.save_project(invalid)), ErrorCode::InvalidInput);
    let mut invalid = f.project("");
    invalid.command = "x".repeat(8193);
    assert_eq!(code(s.save_project(invalid)), ErrorCode::InvalidInput);
    let mut invalid = f.project("exit 0");
    invalid.directory = f.root.join("missing").to_string_lossy().into();
    assert_eq!(code(s.save_project(invalid)), ErrorCode::InvalidInput);

    let project = f.project("Start-Sleep 60");
    s.save_project(project.clone()).unwrap();
    let run = s.start_project(&project.id).unwrap();
    assert_eq!(
        code(s.start_project(&project.id)),
        ErrorCode::AlreadyRunning
    );
    assert_eq!(
        code(s.save_project(project.clone())),
        ErrorCode::MustStopFirst
    );
    assert_eq!(
        code(s.remove_project(&project.id)),
        ErrorCode::MustStopFirst
    );
    assert_eq!(code(s.close_session(&run.id)), ErrorCode::InvalidInput);
    s.stop_project(&project.id).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while s
        .sessions_of(&project.id)
        .iter()
        .any(|x| x.status == SessionStatus::Running)
    {
        assert!(
            std::time::Instant::now() < deadline,
            "project never stopped"
        );
        thread::sleep(Duration::from_millis(50));
    }
    s.remove_project(&project.id).unwrap();
}

#[test]
fn log_commands_return_the_right_codes() {
    let f = fixture();
    let s = &f.state;
    let project = uuid::Uuid::new_v4().to_string();
    assert_eq!(code(s.list_project_logs("..")), ErrorCode::InvalidInput);
    assert_eq!(code(s.read_project_log("..", "x")), ErrorCode::InvalidInput);
    assert_eq!(
        code(s.read_project_log(&project, "..")),
        ErrorCode::InvalidInput
    );
    let absent = format!("20260101T000000Z-{}", uuid::Uuid::new_v4());
    assert_eq!(
        code(s.read_project_log(&project, &absent)),
        ErrorCode::NotFound
    );
    assert_eq!(code(s.project_log_folder("C:\\")), ErrorCode::InvalidInput);
}

#[test]
fn a_blocked_projects_file_returns_storage() {
    let root = std::env::temp_dir().join(format!("oluza-app-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(root.join("data")).unwrap();
    fs::create_dir_all(root.join("project")).unwrap();
    fs::write(root.join("data/projects.json"), "broken json").unwrap();
    let state = AppState::open(
        &root.join("data"),
        root.to_string_lossy().into(),
        Arc::new(|_| {}),
    )
    .unwrap();
    let f = Fixture { state, root };
    let error = f.state.save_project(f.project("exit 0")).unwrap_err();
    assert_eq!(error.code, ErrorCode::Storage);
    assert!(error.message.contains("projects.json"), "{}", error.message);
}
