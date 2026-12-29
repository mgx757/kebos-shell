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

/// Sessions of an elevated app are administrator sessions: never saved, never
/// pinned. Tests of saving and pinning skip there (CI runners are elevated);
/// a skip is printed for the record.
fn elevated_skip() -> bool {
    let elevated = crate::security::is_elevated();
    if elevated {
        println!("SKIPPED: the test process is elevated");
    }
    elevated
}

fn fixture() -> Fixture {
    fixture_with(Policy::default())
}

fn fixture_with(policy: Policy) -> Fixture {
    fixture_with_sink(policy, Arc::new(|_| {}))
}

fn fixture_with_sink(policy: Policy, sink: EventSink) -> Fixture {
    let root = std::env::temp_dir().join(format!("oluza-app-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(root.join("project")).unwrap();
    let state = AppState::open_with(
        &root.join("data"),
        root.to_string_lossy().into(),
        sink,
        policy,
    )
    .unwrap();
    Fixture { state, root }
}

/// A fixture and the notices it sends the user.
fn fixture_with_notices() -> (Fixture, Arc<Mutex<Vec<Notice>>>) {
    let notices = Arc::new(Mutex::new(Vec::new()));
    let seen = notices.clone();
    let sink: EventSink = Arc::new(move |event| {
        if let EngineEvent::Notice(text) = event {
            seen.lock().push(text);
        }
    });
    (fixture_with_sink(Policy::default(), sink), notices)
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
            env: vec![],
            load_profile: false,
            alert_on_crash: true,
            alert_cpu_percent: None,
            alert_memory_mb: None,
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

impl Fixture {
    fn running(&self, project_id: &str) -> Vec<SessionInfo> {
        self.state
            .sessions_of(project_id)
            .into_iter()
            .filter(|s| s.status == SessionStatus::Running)
            .collect()
    }

    fn saved(&self, command: &str, shell: Shell, restart: Restart) -> Project {
        let project = Project {
            shell,
            restart,
            ..self.project(command)
        };
        self.state.save_project(project.clone()).unwrap();
        project
    }
}

#[test]
fn a_slow_stop_of_one_project_does_not_delay_starting_another() {
    let f = fixture();
    let slow = f.saved("ping -n 60 127.0.0.1 >nul", Shell::Cmd, Restart::Never);
    let other = f.saved("ping -n 60 127.0.0.1 >nul", Shell::Cmd, Restart::Never);
    f.state.start_project(&slow.id).unwrap();
    // Make the Stop of `slow` take 2 s: it has to wait for the project's lock,
    // which a stand-in for a long operation holds. The old global lock made every
    // other project wait for that too.
    let lock = f.state.project_lock(&slow.id);
    let held = lock.lock();
    let state = f.state.clone();
    let id = slow.id.clone();
    let stopping = thread::spawn(move || {
        let started = std::time::Instant::now();
        state.stop_project(&id).unwrap();
        started.elapsed()
    });
    thread::sleep(Duration::from_millis(200));
    let started = std::time::Instant::now();
    f.state.start_project(&other.id).unwrap();
    let delay = started.elapsed();
    thread::sleep(Duration::from_millis(1800));
    drop(held);
    let stop_took = stopping.join().unwrap();
    assert!(
        stop_took >= Duration::from_millis(1500),
        "the stop was not slow: {stop_took:?}"
    );
    assert!(
        delay < Duration::from_millis(500),
        "starting another project waited {delay:?} for the slow stop"
    );
    assert_eq!(f.running(&other.id).len(), 1);
}

#[test]
fn two_starts_of_the_same_project_at_once_start_it_exactly_once() {
    let f = fixture();
    let project = f.saved("ping -n 60 127.0.0.1 >nul", Shell::Cmd, Restart::Never);
    let barrier = Arc::new(std::sync::Barrier::new(2));
    let starts: Vec<_> = (0..2)
        .map(|_| {
            let (state, id, barrier) = (f.state.clone(), project.id.clone(), barrier.clone());
            thread::spawn(move || {
                barrier.wait();
                state.start_project(&id)
            })
        })
        .collect();
    let results: Vec<_> = starts.into_iter().map(|t| t.join().unwrap()).collect();
    let started = results.iter().filter(|r| r.is_ok()).count();
    let refused: Vec<_> = results
        .iter()
        .filter_map(|r| r.as_ref().err())
        .map(|e| e.code)
        .collect();
    assert_eq!(started, 1, "exactly one Start must win");
    assert_eq!(refused, vec![ErrorCode::AlreadyRunning]);
    assert_eq!(f.running(&project.id).len(), 1);
}

#[test]
fn stop_during_a_restart_backoff_still_cancels_the_restart() {
    let f = fixture_with(Policy {
        backoff: vec![Duration::from_secs(3)],
        stable_after: Duration::from_secs(60),
    });
    let project = f.saved("exit 1", Shell::Cmd, Restart::OnFailure);
    let first = f.state.start_project(&project.id).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while !f
        .state
        .sessions_of(&project.id)
        .iter()
        .any(|s| s.restart_state == crate::models::RestartState::Waiting)
    {
        assert!(
            std::time::Instant::now() < deadline,
            "no restart was scheduled"
        );
        thread::sleep(Duration::from_millis(20));
    }
    f.state.stop_project(&project.id).unwrap();
    thread::sleep(Duration::from_secs(4));
    let sessions = f.state.sessions_of(&project.id);
    assert_eq!(sessions.len(), 1, "the cancelled restart still ran");
    assert_eq!(sessions[0].id, first.id);
    assert_eq!(sessions[0].restart_state, crate::models::RestartState::Idle);
}

#[test]
fn new_sessions_start_in_the_default_folder_and_fall_back_to_home() {
    let root = std::env::temp_dir().join(format!("oluza-default-{}", uuid::Uuid::new_v4()));
    let (data, folder) = (root.join("data"), root.join("work"));
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    let home = std::env::temp_dir().to_string_lossy().into_owned();
    let state = AppState::open(&data, home.clone(), Arc::new(|_| {})).unwrap();
    let session = state.create_session(Shell::Cmd, "user", None).unwrap();
    assert_eq!(session.directory, home);
    state.close_session(&session.id).unwrap();

    let mut settings = state.get_settings();
    settings.default_directory = folder.to_string_lossy().into();
    state.save_settings(settings).unwrap();
    let session = state.create_session(Shell::Cmd, "user", None).unwrap();
    assert_eq!(session.directory, folder.to_string_lossy());
    state.close_session(&session.id).unwrap();

    // The folder went away after it was saved.
    std::fs::remove_dir_all(&folder).unwrap();
    let session = state.create_session(Shell::Cmd, "user", None).unwrap();
    assert_eq!(session.directory, home);
    state.engine.shutdown();
    let _ = std::fs::remove_dir_all(root);
}

/// What each place that could hold a secret holds, against the real Credential
/// Manager. The project id is new, and removing the project cleans up.
#[test]
fn a_secret_stays_out_of_the_file_and_ipc_and_is_masked_in_saved_logs() {
    if crate::secrets::unavailable_here() {
        return;
    }
    const VALUE: &str = "oluza-test-secret-value-7f3a";
    let f = fixture();
    let s = &f.state;
    let mut project = f.project(
        "Write-Output \"LIVE=$env:OLUZA_TEST_KEY\"; Write-Output \"PLAIN=$env:OLUZA_TEST_PLAIN\"",
    );
    project.env = vec![
        EnvVar {
            name: "OLUZA_TEST_KEY".into(),
            value: Some(VALUE.into()),
            secret: true,
            is_set: false,
        },
        EnvVar {
            name: "OLUZA_TEST_PLAIN".into(),
            value: Some("visible".into()),
            ..EnvVar::default()
        },
    ];
    let id = project.id.clone();
    let returned = s.save_project(project).unwrap();
    let json = serde_json::to_string(&returned).unwrap();
    assert!(!json.contains(VALUE), "{json}");
    assert_eq!(returned[0].env[0].value, None);
    assert!(returned[0].env[0].is_set);
    assert_eq!(returned[0].env[1].value.as_deref(), Some("visible"));
    let file = fs::read_to_string(f.root.join("data/projects.json")).unwrap();
    assert!(!file.contains(VALUE), "{file}");
    assert!(file.contains("visible"));
    assert!(!format!("{:?}", returned[0]).contains(VALUE));
    assert!(!serde_json::to_string(&s.bootstrap().projects)
        .unwrap()
        .contains(VALUE));

    // The shell gets the value; the terminal shows it; the saved log doesn't.
    let session = s.start_project(&id).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while s
        .engine
        .list()
        .iter()
        .any(|x| x.id == session.id && x.status == SessionStatus::Running)
    {
        assert!(std::time::Instant::now() < deadline, "the run never ended");
        thread::sleep(Duration::from_millis(50));
    }
    let frame = s.get_output(&session.id).unwrap();
    let live = String::from_utf8_lossy(&frame[8..]).into_owned();
    assert!(live.contains(&format!("LIVE={VALUE}")), "{live}");
    assert!(live.contains("PLAIN=visible"), "{live}");
    let log_id = loop {
        let runs = s.list_project_logs(&id).unwrap();
        if let Some(run) = runs.iter().find(|r| r.meta.ended_at.is_some()) {
            break run.log_id.clone();
        }
        assert!(std::time::Instant::now() < deadline, "the log never ended");
        thread::sleep(Duration::from_millis(50));
    };
    let log = s.read_project_log(&id, &log_id).unwrap().text;
    assert!(log.contains("LIVE=••••••"), "{log}");
    assert!(!log.contains(VALUE), "{log}");

    // Saving without a value keeps the secret, and Credential Manager's copy.
    let mut edited = s.bootstrap().projects[0].clone();
    edited.name = "Renamed".into();
    s.save_project(edited.clone()).unwrap();
    assert_eq!(
        crate::secrets::load(&id, "OLUZA_TEST_KEY")
            .unwrap()
            .as_deref(),
        Some(VALUE)
    );
    // Removing the variable deletes the credential.
    edited.env.remove(0);
    s.save_project(edited).unwrap();
    assert_eq!(crate::secrets::load(&id, "OLUZA_TEST_KEY").unwrap(), None);

    // Removing the project deletes the rest.
    let mut again = s.bootstrap().projects[0].clone();
    again.env.push(EnvVar {
        name: "OLUZA_TEST_OTHER".into(),
        value: Some("another-value".into()),
        secret: true,
        is_set: false,
    });
    s.save_project(again).unwrap();
    s.remove_project(&id).unwrap();
    assert_eq!(crate::secrets::load(&id, "OLUZA_TEST_OTHER").unwrap(), None);
}

#[test]
fn a_secret_without_a_stored_value_is_refused_whatever_the_frontend_claims() {
    let f = fixture();
    let mut project = f.project("echo x");
    project.env = vec![EnvVar {
        name: "NEW_KEY".into(),
        value: None,
        secret: true,
        is_set: true,
    }];
    assert_eq!(code(f.state.save_project(project)), ErrorCode::InvalidInput);
}

fn arrangement(tabs: &[&SessionInfo], panes: [Option<&SessionInfo>; 4], layout: u8) -> Arrangement {
    Arrangement {
        tabs: tabs.iter().map(|s| s.id.clone()).collect(),
        panes: panes.map(|p| p.map(|s| s.id.clone())),
        layout,
        focused_pane: 1,
        col_split: 500,
        row_split: 500,
    }
}

#[test]
fn tabs_come_back_named_in_their_folders_and_panels_after_a_restart() {
    let f = fixture();
    let data = f.root.join("data");
    let (kept, gone) = (f.root.join("kept folder"), f.root.join("gone"));
    fs::create_dir_all(&kept).unwrap();
    fs::create_dir_all(&gone).unwrap();
    let s = &f.state;
    let spawn = |directory: &Path| {
        s.create_session(Shell::Cmd, "user", Some(directory.to_string_lossy().into()))
            .unwrap()
    };
    let (first, second) = (spawn(&kept), spawn(&gone));
    s.rename_session(&first.id, "Server").unwrap();
    s.rename_session(&second.id, "Tests").unwrap();
    let project = f.saved("ping -n 30 127.0.0.1", Shell::Cmd, Restart::Never);
    s.update_session_layout(arrangement(
        &[&second, &first],
        [Some(&first), Some(&second), None, None],
        2,
    ));
    s.save_layout_on_exit();
    s.engine.shutdown();
    fs::remove_dir_all(&gone).unwrap();

    let state = AppState::open(&data, f.root.to_string_lossy().into(), Arc::new(|_| {})).unwrap();
    let restored = state.restore_sessions().unwrap();
    let names: Vec<_> = restored.sessions.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Tests", "Server"]);
    // Home, because its folder went away.
    assert_eq!(restored.sessions[0].directory, f.root.to_string_lossy());
    assert_eq!(restored.sessions[1].directory, kept.to_string_lossy());
    assert_eq!(restored.layout, 2);
    assert_eq!(restored.focused_pane, 1);
    assert_eq!(restored.panes[0].as_ref(), Some(&restored.sessions[1].id));
    assert_eq!(restored.panes[1].as_ref(), Some(&restored.sessions[0].id));
    assert_eq!((restored.failed, restored.administrator_sessions), (0, 0));
    // Nothing but the saved shells started.
    assert_eq!(state.engine.list().len(), 2);
    assert!(state.sessions_of(&project.id).is_empty());
    // A second call, as after a reload of the window, starts nothing.
    assert!(state.restore_sessions().unwrap().sessions.is_empty());
    state.engine.shutdown();
}

/// The tab's whole history as text.
fn history(state: &AppState, id: &str) -> String {
    let (_, bytes) = state.engine.output_tail(id, usize::MAX).unwrap();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn wait_for_text(state: &AppState, id: &str, text: &str) -> String {
    for _ in 0..200 {
        let seen = history(state, id);
        if seen.contains(text) {
            return seen;
        }
        thread::sleep(Duration::from_millis(50));
    }
    panic!("{text:?} never appeared in {:?}", history(state, id));
}

#[test]
fn a_tab_comes_back_with_its_output_a_mode_reset_and_a_divider() {
    if elevated_skip() {
        return;
    }
    let f = fixture();
    let data = f.root.join("data");
    let s = &f.state;
    // Nothing is saved before the last run's files were restored.
    assert!(s.restore_sessions().unwrap().sessions.is_empty());
    let session = s.create_session(Shell::Cmd, "user", None).unwrap();
    s.write_terminal(&session.id, "echo OLUZA-%COMPUTERNAME:~0,0%KEPT-MARK\r")
        .unwrap();
    wait_for_text(s, &session.id, "OLUZA-KEPT-MARK");
    s.update_session_layout(arrangement(
        &[&session],
        [Some(&session), None, None, None],
        1,
    ));
    s.save_layout_on_exit();
    s.engine.shutdown();
    let file = data.join("scrollback").join(format!("{}.bin", session.id));
    let sealed = fs::read(&file).unwrap();
    assert!(!sealed.windows(15).any(|w| w == b"OLUZA-KEPT-MARK"));

    let state = AppState::open(&data, f.root.to_string_lossy().into(), Arc::new(|_| {})).unwrap();
    let restored = state.restore_sessions().unwrap();
    let id = &restored.sessions[0].id;
    let seen = history(&state, id);
    let mark = seen.find("OLUZA-KEPT-MARK").unwrap();
    let reset = seen.find(scrollback::MODE_RESET).unwrap();
    let divider = seen.find("──── Restored output from ").unwrap();
    assert!(mark < reset && reset < divider, "{seen:?}");
    assert!(seen[divider..].contains(", session restarted ────"));
    // Restored once, then gone.
    assert!(!file.exists());
    assert!(fs::read_dir(data.join("scrollback"))
        .unwrap()
        .next()
        .is_none());
    state.engine.shutdown();
}

#[test]
fn turning_kept_output_off_deletes_the_saved_files() {
    if elevated_skip() {
        return;
    }
    let f = fixture();
    let s = &f.state;
    s.restore_sessions().unwrap();
    let session = s.create_session(Shell::Cmd, "user", None).unwrap();
    wait_for_text(s, &session.id, ">");
    s.save_output();
    let folder = f.root.join("data/scrollback");
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
    s.clear_saved_output();
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
    s.save_output();
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
    let mut settings = s.get_settings();
    settings.keep_output = false;
    s.save_settings(settings).unwrap();
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
    s.save_output();
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
}

#[test]
fn administrator_sessions_are_counted_and_a_missing_shell_is_skipped() {
    let f = fixture();
    let path = f.root.join("data/session-layout.json");
    fs::write(
        &path,
        r#"{"schemaVersion":1,"tabs":[{"name":"Gone","shell":"wsl:OluzaNoSuchDistribution","cwd":"C:\\"},{"name":"Here","shell":"cmd","cwd":"C:\\"}],"panes":[0,1,null,null],"layout":2,"focusedPane":0,"administratorSessions":2}"#,
    )
    .unwrap();
    let restored = f.state.restore_sessions().unwrap();
    assert_eq!(restored.sessions.len(), 1);
    assert_eq!(restored.failed, 1);
    assert_eq!(restored.administrator_sessions, 2);
    assert_eq!(restored.panes[0], None);
    assert_eq!(restored.panes[1].as_ref(), Some(&restored.sessions[0].id));
}

#[test]
fn turning_restore_off_drops_the_saved_layout_and_stops_saving() {
    let f = fixture();
    let s = &f.state;
    let path = f.root.join("data/session-layout.json");
    let session = s.create_session(Shell::Cmd, "user", None).unwrap();
    let report = || arrangement(&[&session], [Some(&session), None, None, None], 1);
    s.update_session_layout(report());
    s.save_layout_on_exit();
    assert!(path.exists());
    let mut settings = s.get_settings();
    settings.restore_sessions = false;
    s.save_settings(settings).unwrap();
    assert!(!path.exists());
    s.update_session_layout(report());
    s.save_layout_on_exit();
    assert!(!path.exists());
    assert!(s.restore_sessions().unwrap().sessions.is_empty());
}

/// Closing the sessions on exit fires changes; the file keeps what was open.
#[test]
fn closing_sessions_on_exit_does_not_empty_the_saved_layout() {
    let f = fixture();
    let s = &f.state;
    let session = s.create_session(Shell::Cmd, "user", None).unwrap();
    s.update_session_layout(arrangement(
        &[&session],
        [Some(&session), None, None, None],
        1,
    ));
    s.save_layout_on_exit();
    s.engine.shutdown();
    thread::sleep(Duration::from_millis(1300));
    let text = fs::read_to_string(f.root.join("data/session-layout.json")).unwrap();
    assert!(text.contains(&session.name), "{text}");
}

#[test]
fn a_port_held_outside_the_project_warns_and_the_project_still_starts() {
    let (f, notices) = fixture_with_notices();
    let project = f.saved("ping -n 30 127.0.0.1", Shell::Cmd, Restart::Never);
    // This test process stands in for whatever took the port after the last run.
    let holder = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = holder.local_addr().unwrap().port();
    let me = std::process::id();
    let previous_run = ports::Listener { port, pid: me + 1 };
    let memory = &f.state.engine.ports;
    memory.record(&project.id, "old", &[previous_run]);

    f.state.start_project(&project.id).unwrap();

    let warning = notices.lock().clone();
    assert_eq!(warning.len(), 1, "{warning:?}");
    let Notice::PortInUse { holders } = &warning[0];
    assert_eq!(holders.len(), 1, "{warning:?}");
    assert_eq!((holders[0].port, holders[0].pid), (port, me), "{warning:?}");
    assert!(holders[0].process.is_some(), "{warning:?}");
    assert_eq!(f.running(&project.id).len(), 1);
}

#[test]
fn a_port_still_held_by_the_previous_run_does_not_warn() {
    let (f, notices) = fixture_with_notices();
    let project = f.saved("ping -n 30 127.0.0.1", Shell::Cmd, Restart::Never);
    let holder = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let exiting = ports::Listener {
        port: holder.local_addr().unwrap().port(),
        pid: std::process::id(),
    };
    f.state.engine.ports.record(&project.id, "old", &[exiting]);

    f.state.start_project(&project.id).unwrap();

    assert!(notices.lock().is_empty());
}

#[test]
fn a_project_session_cannot_be_renamed() {
    let f = fixture();
    let project = f.saved("ping -n 30 127.0.0.1", Shell::Cmd, Restart::Never);
    let session = f.state.start_project(&project.id).unwrap();
    assert_eq!(
        code(f.state.rename_session(&session.id, "Other")),
        ErrorCode::InvalidInput
    );
}

mod commands;
mod run_line;
mod stacks;

/// A stand-in for `ssh.exe` that prints its arguments and a failure, then exits 255.
#[cfg(windows)]
#[test]
fn a_dropped_ssh_session_is_reported_and_can_be_reconnected_and_restored() {
    let disconnects = Arc::new(Mutex::new(Vec::new()));
    let seen = disconnects.clone();
    let sink: EventSink = Arc::new(move |event| {
        if let EngineEvent::Disconnected(event) = event {
            seen.lock().push(event);
        }
    });
    let f = fixture_with_sink(Policy::default(), sink);
    let s = &f.state;
    let fake = f.root.join("fake-ssh.cmd");
    fs::write(
        &fake,
        "@echo off\r\necho ARGS: %*\r\necho ssh: connect to host x port 22: Connection refused\r\nexit /b 255\r\n",
    )
    .unwrap();
    std::env::set_var("OLUZA_SHELL_SSH_PATH", &fake);
    let hosts = s
        .add_host(ssh::HostInput {
            name: "Build box".into(),
            host: "build.example.com".into(),
            port: 2222,
            user: "deploy".into(),
            identity_file: None,
            jump_host: None,
            group_color: None,
            tmux: None,
            forwards: Vec::new(),
        })
        .unwrap();
    let host = hosts[0].clone();
    let session = s
        .create_session(Shell::Ssh(host.id.clone()), "user", None)
        .unwrap();
    assert_eq!(session.name, "Build box");
    let wait = |what: &str, done: &dyn Fn() -> bool| {
        for _ in 0..200 {
            if done() {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        panic!("timed out waiting for {what}");
    };
    wait("the disconnect event", &|| !disconnects.lock().is_empty());
    let event = disconnects.lock()[0].clone();
    assert_eq!(event.id, session.id);
    assert_eq!(
        event.message,
        "ssh: connect to host x port 22: Connection refused"
    );
    let text = String::from_utf8_lossy(
        &s.engine
            .output(&session.id)
            .unwrap()
            .chunks
            .iter()
            .flat_map(|c| c.data.clone())
            .collect::<Vec<u8>>(),
    )
    .into_owned();
    assert!(
        text.contains(
            "ARGS: -p 2222 -o ServerAliveInterval=15 -o ServerAliveCountMax=3 -- deploy@build.example.com"
        ),
        "{text}"
    );

    // Reconnect: a new session takes the old one's place.
    let again = s.reconnect_session(&session.id).unwrap();
    assert_ne!(again.id, session.id);
    assert_eq!(again.name, "Build box");
    assert!(s.engine.list().iter().all(|x| x.id != session.id));
    wait("the second disconnect", &|| disconnects.lock().len() == 2);
    assert_eq!(code(s.reconnect_session("nope")), ErrorCode::NotFound);

    // The dropped tab is saved, and comes back not connected.
    s.update_session_layout(arrangement(&[&again], [Some(&again), None, None, None], 1));
    s.save_layout_on_exit();
    s.engine.close(&again.id).unwrap();
    let restored = s.restore_sessions().unwrap();
    assert_eq!(restored.sessions.len(), 1);
    let back = &restored.sessions[0];
    assert_eq!(back.shell, Shell::Ssh(host.id.clone()));
    assert_eq!(back.status, SessionStatus::Exited);
    assert_eq!(back.pid, None);
    thread::sleep(Duration::from_millis(500));
    assert_eq!(disconnects.lock().len(), 2, "restoring must not connect");

    // Removing the host makes the saved tab unrestorable.
    s.remove_host(&host.id).unwrap();
    assert_eq!(
        code(s.create_session(Shell::Ssh(host.id), "user", None)),
        ErrorCode::NotFound
    );
    std::env::remove_var("OLUZA_SHELL_SSH_PATH");
}
