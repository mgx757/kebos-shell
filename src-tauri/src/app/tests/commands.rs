//! Every command the window can send, through the function behind it: what it
//! does when used as meant, and what it answers at its limits and outside them.
use super::*;
use crate::{
    free_port::Refusal,
    models::{Stack, StackMember, WaitFor},
};
use std::time::Instant;

fn unknown_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn wait_exit(state: &AppState, id: &str) -> Option<u32> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let exited = state
            .engine
            .list()
            .into_iter()
            .find(|s| s.id == id && s.status == SessionStatus::Exited);
        if let Some(session) = exited {
            return session.exit_code;
        }
        assert!(Instant::now() < deadline, "the session never exited");
        thread::sleep(Duration::from_millis(50));
    }
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < deadline, "never happened: {what}");
        thread::sleep(Duration::from_millis(50));
    }
}

fn installed(state: &AppState, shell: &Shell) -> bool {
    let found = state.engine.shells().current().program(shell).is_some();
    if !found {
        println!("SKIPPED: {} is not installed", shell.id());
    }
    found
}

fn cmd_project(f: &Fixture, command: &str) -> Project {
    Project {
        shell: Shell::Cmd,
        ..f.project(command)
    }
}

fn variable(name: &str, value: &str) -> EnvVar {
    EnvVar {
        name: name.into(),
        value: Some(value.into()),
        secret: false,
        is_set: false,
    }
}

// ---- Start-up and settings ----------------------------------------------------

#[test]
fn a_new_data_folder_starts_empty_with_the_default_settings() {
    let f = fixture();
    let boot = f.state.bootstrap();
    assert!(boot.projects.is_empty() && boot.stacks.is_empty() && boot.sessions.is_empty());
    assert!(boot.stack_statuses.is_empty());
    assert_eq!(boot.info.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(boot.info.home_directory, f.root.to_string_lossy());
    assert_eq!(boot.info.storage_error, None);
    assert_eq!(boot.info.settings_error, None);
    assert!(boot.info.storage_path.ends_with("projects.json"));
    assert_eq!(f.state.get_settings(), Settings::default());
    // Nothing is running, so these have nothing to do and say so quietly.
    assert!(f.state.pinned_sessions().unwrap().is_empty());
    f.state.stop_pinned_sessions().unwrap();
    f.state.clear_saved_output();
    f.state.set_focused_session(None);
    f.state.set_focused_session(Some(&unknown_id()));
    assert!(f.state.diagnostics_folder().unwrap().is_dir());
}

#[test]
fn settings_are_checked_saved_whole_and_read_again_after_a_restart() {
    let f = fixture();
    let s = &f.state;
    let folder = f.root.join("project").to_string_lossy().into_owned();
    let wanted = Settings {
        font_size: 24,
        scrollback: 100_000,
        default_shell: Shell::Cmd,
        default_directory: format!("  {folder}  "),
        prompt_colour: "#00FFaa".into(),
        open_files_with: "custom".into(),
        editor_command: "notepad++".into(),
        show_git_branch: false,
        ..Settings::default()
    };
    let saved = s.save_settings(wanted).unwrap();
    assert_eq!(saved.default_directory, folder, "the folder is trimmed");
    assert_eq!(s.get_settings(), saved);

    let bad = |change: fn(&mut Settings)| {
        let mut settings = saved.clone();
        change(&mut settings);
        settings
    };
    for (what, settings) in [
        ("font too small", bad(|s| s.font_size = 9)),
        ("font too large", bad(|s| s.font_size = 25)),
        ("scrollback too small", bad(|s| s.scrollback = 999)),
        ("scrollback too large", bad(|s| s.scrollback = 100_001)),
        (
            "unknown opener",
            bad(|s| s.open_files_with = "shell".into()),
        ),
        ("no editor", bad(|s| s.editor_command = "  ".into())),
        (
            "an editor with a pipe",
            bad(|s| s.editor_command = "code | calc".into()),
        ),
        ("a colour name", bad(|s| s.prompt_colour = "amber".into())),
        ("a short colour", bad(|s| s.prompt_colour = "#fff".into())),
        (
            "a relative folder",
            bad(|s| s.default_directory = "project".into()),
        ),
        (
            "a missing folder",
            bad(|s| s.default_directory = r"C:\no\such\oluza".into()),
        ),
        (
            "a folder with ..",
            bad(|s| s.default_directory = format!(r"{}\..", s.default_directory)),
        ),
    ] {
        assert_eq!(
            code(s.save_settings(settings)),
            ErrorCode::InvalidInput,
            "{what}"
        );
        assert_eq!(s.get_settings(), saved, "{what} changed the settings");
    }

    let again = AppState::open(
        &f.root.join("data"),
        f.root.to_string_lossy().into(),
        Arc::new(|_| {}),
    )
    .unwrap();
    assert_eq!(again.get_settings(), saved);
    again.engine.shutdown();
}

#[test]
fn arguments_with_unknown_fields_or_shells_are_refused_before_any_command_runs() {
    for id in ["powershell", "cmd", "pwsh", "git-bash", "wsl:Ubuntu-22.04"] {
        let shell: Shell = serde_json::from_str(&format!("\"{id}\"")).unwrap();
        assert_eq!(shell.id(), id);
    }
    let host = unknown_id();
    assert_eq!(
        serde_json::from_str::<Shell>(&format!("\"ssh:{host}\"")).unwrap(),
        Shell::Ssh(host)
    );
    for id in [
        "",
        "PowerShell",
        "cmd ",
        "bash",
        "wsl:",
        "wsl:Ubuntu; rm -rf",
        "wsl:اوبنتو",
        "ssh:",
        "ssh:../hosts",
        "ssh:not-a-uuid",
        r"C:\Windows\System32\calc.exe",
    ] {
        let json = serde_json::to_string(id).unwrap();
        assert!(serde_json::from_str::<Shell>(&json).is_err(), "{id:?}");
    }
    let id = unknown_id();
    let minimal =
        format!(r#"{{"id":"{id}","name":"n","directory":"C:\\","command":"dir","shell":"cmd"}}"#);
    let project: Project = serde_json::from_str(&minimal).unwrap();
    assert!(project.env.is_empty() && project.alert_on_crash && !project.load_profile);
    assert_eq!(project.restart, Restart::Never);
    let extra = minimal.replace("\"shell\"", "\"program\":\"calc.exe\",\"shell\"");
    assert!(serde_json::from_str::<Project>(&extra).is_err());
    let secret = minimal.replace(
        "\"shell\"",
        "\"env\":[{\"name\":\"A\",\"value\":\"v\",\"path\":\"x\"}],\"shell\"",
    );
    assert!(serde_json::from_str::<Project>(&secret).is_err());
    for mode in ["auto", "restartNow", "onNextStart"] {
        assert!(serde_json::from_str::<PinMode>(&format!("\"{mode}\"")).is_ok());
    }
    assert!(serde_json::from_str::<PinMode>("\"always\"").is_err());
}

// ---- Sessions -----------------------------------------------------------------

#[test]
fn a_session_takes_input_is_resized_renamed_and_closed() {
    let f = fixture();
    let s = &f.state;
    let session = s.create_session(Shell::Cmd, "user", None).unwrap();
    assert_eq!(session.status, SessionStatus::Running);
    assert_eq!(session.name, "Command Prompt 01");
    assert_eq!(session.directory, f.root.to_string_lossy());
    assert_ne!(session.permission, Permission::Administrator);
    assert!(session.pid.is_some() && session.project_id.is_none());
    assert!(!session.pinned && !session.hosted);
    let id = session.id.as_str();

    s.write_terminal(id, "").unwrap();
    s.write_terminal(id, "echo SUM_%OS%_مرحبا_🙂\r").unwrap();
    wait_for_text(s, id, "SUM_Windows_NT_مرحبا_🙂");

    for (cols, rows) in [(2, 1), (1000, 500), (80, 25)] {
        s.resize_terminal(id, cols, rows).unwrap();
    }
    for (cols, rows) in [
        (1, 25),
        (0, 25),
        (1001, 25),
        (80, 0),
        (80, 501),
        (u16::MAX, u16::MAX),
    ] {
        assert_eq!(
            code(s.resize_terminal(id, cols, rows)),
            ErrorCode::InvalidInput,
            "{cols}x{rows}"
        );
    }

    assert_eq!(
        s.rename_session(id, "  خادم الويب 🙂  ").unwrap().name,
        "خادم الويب 🙂"
    );
    let longest = "ط".repeat(60);
    assert_eq!(s.rename_session(id, &longest).unwrap().name, longest);
    for name in ["", "   ", &"x".repeat(61), "a\nb", "a\u{7}b", "tab\there"] {
        assert_eq!(
            code(s.rename_session(id, name)),
            ErrorCode::InvalidInput,
            "{name:?}"
        );
    }
    assert_eq!(
        s.engine.list()[0].name,
        longest,
        "a refused name changes nothing"
    );
    // Two tabs may share a name.
    let other = s.create_session(Shell::Cmd, "user", None).unwrap();
    assert_eq!(other.name, "Command Prompt 02");
    assert_eq!(s.rename_session(&other.id, &longest).unwrap().name, longest);

    s.close_session(id).unwrap();
    assert_eq!(code(s.close_session(id)), ErrorCode::NotFound);
    assert_eq!(code(s.write_terminal(id, "x")), ErrorCode::NotFound);
    assert_eq!(code(s.rename_session(id, "x")), ErrorCode::NotFound);
    assert_eq!(code(s.get_output(id)), ErrorCode::NotFound);
    assert_eq!(code(s.reconnect_session(id)), ErrorCode::NotFound);
    assert_eq!(s.engine.list().len(), 1);
}

#[test]
fn a_shell_that_exited_keeps_its_output_and_refuses_input() {
    let f = fixture();
    let s = &f.state;
    let session = s.create_session(Shell::Cmd, "user", None).unwrap();
    let id = session.id.as_str();
    s.write_terminal(id, "echo LAST_WORDS& exit 7\r").unwrap();
    assert_eq!(wait_exit(s, id), Some(7));
    assert!(history(s, id).contains("LAST_WORDS"));
    assert!(s.get_output(id).unwrap().len() > 8);
    assert_eq!(code(s.write_terminal(id, "dir\r")), ErrorCode::NotFound);
    s.resize_terminal(id, 100, 30).unwrap();
    assert_eq!(s.rename_session(id, "done").unwrap().name, "done");
    assert_eq!(
        code(s.reconnect_session(id)),
        ErrorCode::InvalidInput,
        "only SSH sessions reconnect"
    );
    s.close_session(id).unwrap();
    assert!(s.engine.list().is_empty());
}

#[test]
fn input_is_limited_to_1_mib_and_ids_are_only_ever_looked_up() {
    let f = fixture();
    let s = &f.state;
    let at_limit = "x".repeat(1024 * 1024);
    for id in [
        unknown_id(),
        String::new(),
        "..".into(),
        r"..\..\projects".into(),
        "x".repeat(10_000),
        "معرّف".into(),
    ] {
        let id = id.as_str();
        // At the limit the size is fine, so the answer is about the session.
        assert_eq!(code(s.write_terminal(id, &at_limit)), ErrorCode::NotFound);
        assert_eq!(code(s.resize_terminal(id, 80, 25)), ErrorCode::NotFound);
        assert_eq!(code(s.rename_session(id, "name")), ErrorCode::NotFound);
        assert_eq!(code(s.close_session(id)), ErrorCode::NotFound);
        assert_eq!(code(s.get_output(id)), ErrorCode::NotFound);
        assert_eq!(code(s.detach_output(id, 1)), ErrorCode::NotFound);
        assert_eq!(code(s.ack_output(id, u64::MAX)), ErrorCode::NotFound);
        assert_eq!(code(s.reconnect_session(id)), ErrorCode::NotFound);
        assert_eq!(
            code(s.pin_session(id, true, PinMode::Auto)),
            ErrorCode::NotFound
        );
        let sink: FrameSink = Arc::new(|_| true);
        assert_eq!(code(s.attach_output(id, sink)), ErrorCode::NotFound);
    }
}

#[test]
fn output_arrives_as_numbered_frames_until_the_view_detaches() {
    let f = fixture();
    let s = &f.state;
    let session = s.create_session(Shell::Cmd, "user", None).unwrap();
    let id = session.id.as_str();
    s.write_terminal(id, "echo BEFORE_ATTACH\r").unwrap();
    wait_for_text(s, id, "BEFORE_ATTACH");

    let frames: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
    let seen = frames.clone();
    let sink: FrameSink = Arc::new(move |frame| {
        seen.lock().push(frame);
        true
    });
    let text = |frames: &Arc<Mutex<Vec<Vec<u8>>>>| {
        let bytes: Vec<u8> = frames.lock().iter().flat_map(|f| f[8..].to_vec()).collect();
        String::from_utf8_lossy(&bytes).into_owned()
    };
    let attached = s.attach_output(id, sink).unwrap();
    assert!(!attached.truncated);
    assert!(
        text(&frames).contains("BEFORE_ATTACH"),
        "the history comes first"
    );
    let whole = s.get_output(id).unwrap();
    assert_eq!(
        whole[..8],
        frames.lock()[0][..8],
        "both carry the sequence number"
    );

    s.write_terminal(id, "echo AFTER_ATTACH\r").unwrap();
    wait_until("live output", || {
        text(&frames).matches("AFTER_ATTACH").count() >= 2
    });
    let numbers: Vec<u64> = frames
        .lock()
        .iter()
        .map(|f| u64::from_le_bytes(f[..8].try_into().unwrap()))
        .collect();
    assert!(
        numbers.windows(2).all(|pair| pair[0] < pair[1]),
        "{numbers:?}"
    );
    s.ack_output(id, *numbers.last().unwrap()).unwrap();
    s.ack_output(id, u64::MAX).unwrap();
    s.ack_output(id, 0).unwrap();

    s.detach_output(id, attached.subscription).unwrap();
    s.detach_output(id, attached.subscription).unwrap();
    s.detach_output(id, u64::MAX).unwrap();
    let count = frames.lock().len();
    s.write_terminal(id, "echo AFTER_DETACH\r").unwrap();
    wait_for_text(s, id, "AFTER_DETACH");
    thread::sleep(Duration::from_millis(100));
    assert_eq!(frames.lock().len(), count, "a detached view gets nothing");

    // A view that is gone is noticed when the history is sent.
    let closed: FrameSink = Arc::new(|_| false);
    assert_eq!(code(s.attach_output(id, closed)), ErrorCode::Io);
}

#[test]
fn many_sessions_started_at_once_each_get_their_own_number() {
    let f = fixture();
    let s = &f.state;
    let sessions: Vec<SessionInfo> = thread::scope(|scope| {
        let starts: Vec<_> = (0..8)
            .map(|_| scope.spawn(|| s.create_session(Shell::Cmd, "user", None).unwrap()))
            .collect();
        starts.into_iter().map(|t| t.join().unwrap()).collect()
    });
    let mut names: Vec<&str> = sessions.iter().map(|s| s.name.as_str()).collect();
    names.sort_unstable();
    let expected: Vec<String> = (1..=8).map(|n| format!("Command Prompt {n:02}")).collect();
    assert_eq!(names, expected);
    for session in &sessions {
        s.write_terminal(&session.id, &format!("echo ID_{}\r", &session.id[..8]))
            .unwrap();
    }
    for session in &sessions {
        let seen = wait_for_text(s, &session.id, &format!("ID_{}", &session.id[..8]));
        // Only its own line. Counting `ID_` is not enough: cmd may also put
        // the command in its window title.
        for other in sessions.iter().filter(|o| o.id != session.id) {
            assert!(
                !seen.contains(&format!("ID_{}", &other.id[..8])),
                "another session's line: {seen:?}"
            );
        }
        s.close_session(&session.id).unwrap();
    }
    assert!(s.engine.list().is_empty());
}

/// Folder names with everything a Windows name may hold that a shell reads.
/// The second is a wildcard to PowerShell (`[ab]` matches `a` or `b`).
const AWKWARD_FOLDERS: [&str; 2] = [
    "مجلد a&b ^c 100%d 'q' [1] (x) #é;$HOME`x`!",
    "[ab] ]x[ `'مشروع[v2]",
];

#[test]
fn sessions_and_projects_run_in_a_folder_with_an_awkward_name() {
    let f = fixture();
    let s = &f.state;
    let posix = r#"echo "LEAF=<${PWD##*/}>""#;
    let power_shell = r#"Write-Output "LEAF=<$(Split-Path -Leaf (Get-Location).ProviderPath)>""#;
    let shells = [
        (Shell::Cmd, "for %I in (.) do @echo LEAF=^<%~nxI^>"),
        (Shell::Powershell, power_shell),
        (Shell::Pwsh, power_shell),
        (Shell::GitBash, posix),
        (Shell::Wsl("Ubuntu".into()), posix),
    ];
    let runs = shells
        .iter()
        .flat_map(|run| AWKWARD_FOLDERS.iter().map(move |name| (run, *name)));
    for ((shell, command), name) in runs {
        let (shell, command) = (shell.clone(), *command);
        if !installed(s, &shell) {
            continue;
        }
        let folder = f.root.join(name);
        fs::create_dir_all(&folder).unwrap();
        let directory = folder.to_string_lossy().into_owned();
        let leaf = format!("LEAF=<{name}>");
        let session = s
            .create_session(shell.clone(), "user", Some(directory.clone()))
            .unwrap();
        assert_eq!(session.directory, directory);
        s.write_terminal(&session.id, &format!("{command}\r"))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        while !history(s, &session.id).contains(&leaf) {
            assert!(
                Instant::now() < deadline,
                "{}: {:?}",
                shell.id(),
                history(s, &session.id)
            );
            thread::sleep(Duration::from_millis(50));
        }
        if !shell.is_wsl() {
            wait_until(&format!("{} reports its folder", shell.id()), || {
                s.engine
                    .list()
                    .iter()
                    .any(|x| x.id == session.id && x.cwd.as_deref() == Some(directory.as_str()))
            });
        }
        s.close_session(&session.id).unwrap();

        let project = Project {
            shell: shell.clone(),
            directory: directory.clone(),
            ..f.project(command)
        };
        s.save_project(project.clone()).unwrap();
        let run = s.start_project(&project.id).unwrap();
        wait_exit(s, &run.id);
        wait_for_text(s, &run.id, &leaf);
        s.remove_project(&project.id).unwrap();
    }
}

#[test]
fn a_session_folder_must_be_an_existing_absolute_folder() {
    let f = fixture();
    let s = &f.state;
    let root = f.root.to_string_lossy().into_owned();
    let file = f.root.join("file.txt");
    fs::write(&file, "x").unwrap();
    for directory in [
        String::new(),
        "project".into(),
        r".\project".into(),
        format!(r"{root}\missing"),
        format!(r"{root}\project\..\project"),
        format!(r"{root}\project\.. \project"),
        file.to_string_lossy().into_owned(),
        "C:project".into(),
        "/home/user".into(),
        // The same folder through a share or a device path: never touched.
        format!(r"\\localhost\{}$\{}", &root[..1], &root[3..]),
        format!(
            "//localhost/{}$/{}",
            &root[..1],
            root[3..].replace('\\', "/")
        ),
        format!(r"\\?\{root}"),
        format!(r"\\.\{root}"),
    ] {
        assert_eq!(
            code(s.create_session(Shell::Cmd, "user", Some(directory.clone()))),
            ErrorCode::InvalidInput,
            "{directory:?}"
        );
    }
    for permission in ["", "User", "admin", "inherited-administrator", "restricted"] {
        assert_eq!(
            code(s.create_session(Shell::Cmd, permission, None)),
            ErrorCode::PermissionUnavailable,
            "{permission:?}"
        );
    }
    for name in ["no-such-distribution", "--exec", "-d", "."] {
        assert_eq!(
            code(s.create_session(Shell::Wsl(name.into()), "user", None)),
            ErrorCode::ShellUnavailable,
            "{name}"
        );
    }
    assert!(
        s.engine.list().is_empty(),
        "a refused session leaves nothing behind"
    );
    // Forward slashes and a trailing separator name the same folder.
    for directory in [root.replace('\\', "/"), format!(r"{root}\project\")] {
        let session = s
            .create_session(Shell::Cmd, "user", Some(directory.clone()))
            .unwrap();
        assert_eq!(session.directory, directory);
        s.close_session(&session.id).unwrap();
    }
}

#[test]
fn pinning_is_refused_for_sessions_that_cannot_move_and_remembered_for_the_rest() {
    if elevated_skip() {
        return;
    }
    let f = fixture();
    let s = &f.state;
    assert_eq!(
        code(s.create_pinned_session(Shell::Ssh(unknown_id()))),
        ErrorCode::InvalidInput
    );
    let session = s.create_session(Shell::Cmd, "user", None).unwrap();
    let id = session.id.as_str();
    // Kept in the window and moved when it next starts: no host is needed yet.
    let pinned = s.pin_session(id, true, PinMode::OnNextStart).unwrap();
    assert!(!pinned.busy && pinned.replaced.is_none());
    let now = pinned.session.unwrap();
    assert!(now.pinned && !now.hosted && now.id == id);
    let again = s.pin_session(id, true, PinMode::OnNextStart).unwrap();
    assert!(again.session.unwrap().pinned);
    for mode in [PinMode::Auto, PinMode::RestartNow, PinMode::OnNextStart] {
        let unpinned = s.pin_session(id, false, mode).unwrap();
        assert!(!unpinned.session.unwrap().pinned && !unpinned.busy);
    }
    assert!(s.pinned_sessions().unwrap().is_empty());

    let project = cmd_project(&f, "ping -n 60 127.0.0.1 > nul");
    s.save_project(project.clone()).unwrap();
    let run = s.start_project(&project.id).unwrap();
    for mode in [PinMode::Auto, PinMode::RestartNow, PinMode::OnNextStart] {
        assert_eq!(
            code(s.pin_session(&run.id, true, mode)),
            ErrorCode::InvalidInput
        );
    }
    assert!(!s.pin_session(&run.id, false, PinMode::Auto).unwrap().busy);
    s.stop_project(&project.id).unwrap();
}

// ---- SSH hosts ----------------------------------------------------------------

fn host(name: &str) -> HostInput {
    HostInput {
        name: name.into(),
        host: "build.example.com".into(),
        port: 22,
        user: "deploy".into(),
        identity_file: None,
        jump_host: None,
        group_color: None,
        tmux: None,
        forwards: Vec::new(),
    }
}

#[test]
fn hosts_are_added_changed_and_removed_and_bad_ones_are_refused() {
    let f = fixture();
    let s = &f.state;
    assert!(s.list_hosts().is_empty());
    let key = f.root.join("id_ed25519");
    fs::write(&key, "key").unwrap();
    let full = HostInput {
        name: "  خادم البناء  ".into(),
        host: " [::1] ".into(),
        port: 65535,
        user: " deploy.user_1-x ".into(),
        identity_file: Some(format!("  {}  ", key.display())),
        jump_host: Some("jump@bastion.example.com:2222".into()),
        group_color: Some(5),
        tmux: None,
        forwards: Vec::new(),
    };
    let hosts = s.add_host(full).unwrap();
    let first = hosts[0].clone();
    assert_eq!(
        (
            first.name.as_str(),
            first.host.as_str(),
            first.user.as_str()
        ),
        ("خادم البناء", "[::1]", "deploy.user_1-x")
    );
    assert_eq!(first.identity_file.as_deref(), key.to_str());
    // The same host twice is two entries: the id tells them apart.
    assert_eq!(s.add_host(host("twin")).unwrap().len(), 2);
    assert_eq!(s.add_host(host("twin")).unwrap().len(), 3);
    // Blank optional fields mean "none".
    let blank = HostInput {
        identity_file: Some("   ".into()),
        jump_host: Some(String::new()),
        ..host("blank")
    };
    let added = s.add_host(blank).unwrap();
    let last = added.last().unwrap();
    assert!(last.identity_file.is_none() && last.jump_host.is_none());

    let refused: Vec<(&str, HostInput)> = vec![
        ("no name", host("  ")),
        ("a long name", host(&"n".repeat(61))),
        ("a name with a line break", host("a\nb")),
        (
            "no host",
            HostInput {
                host: String::new(),
                ..host("x")
            },
        ),
        (
            "an option as host",
            HostInput {
                host: "-oProxyCommand=calc".into(),
                ..host("x")
            },
        ),
        (
            "a host with a space",
            HostInput {
                host: "a b".into(),
                ..host("x")
            },
        ),
        (
            "a host with a command",
            HostInput {
                host: "a;calc".into(),
                ..host("x")
            },
        ),
        (
            "an Arabic host",
            HostInput {
                host: "خادم.example".into(),
                ..host("x")
            },
        ),
        (
            "bare IPv6",
            HostInput {
                host: "::1".into(),
                ..host("x")
            },
        ),
        (
            "port 0",
            HostInput {
                port: 0,
                ..host("x")
            },
        ),
        (
            "no user",
            HostInput {
                user: String::new(),
                ..host("x")
            },
        ),
        (
            "an option as user",
            HostInput {
                user: "-l".into(),
                ..host("x")
            },
        ),
        (
            "a user with @",
            HostInput {
                user: "a@b".into(),
                ..host("x")
            },
        ),
        (
            "a long user",
            HostInput {
                user: "u".repeat(65),
                ..host("x")
            },
        ),
        (
            "a relative key",
            HostInput {
                identity_file: Some("id_ed25519".into()),
                ..host("x")
            },
        ),
        (
            "a missing key",
            HostInput {
                identity_file: Some(r"C:\no\such\key".into()),
                ..host("x")
            },
        ),
        (
            "a jump with an option",
            HostInput {
                jump_host: Some("-J x".into()),
                ..host("x")
            },
        ),
        (
            "a jump with port 0",
            HostInput {
                jump_host: Some("a:0".into()),
                ..host("x")
            },
        ),
        (
            "two jumps",
            HostInput {
                jump_host: Some("a,b".into()),
                ..host("x")
            },
        ),
        (
            "a seventh colour",
            HostInput {
                group_color: Some(6),
                tmux: None,
                forwards: Vec::new(),
                ..host("x")
            },
        ),
    ];
    for (what, input) in refused {
        assert_eq!(
            code(s.add_host(input.clone())),
            ErrorCode::InvalidInput,
            "{what}"
        );
        let changed = SshHost {
            id: first.id.clone(),
            name: input.name,
            host: input.host,
            port: input.port,
            user: input.user,
            identity_file: input.identity_file,
            jump_host: input.jump_host,
            group_color: input.group_color,
            tmux: input.tmux.clone(),
            forwards: input.forwards.clone(),
            control: false,
        };
        assert_eq!(
            code(s.update_host(changed)),
            ErrorCode::InvalidInput,
            "{what}"
        );
    }
    assert_eq!(s.list_hosts().len(), 4, "a refused host changes nothing");
    assert_eq!(s.list_hosts()[0], first);

    let renamed = SshHost {
        name: "renamed".into(),
        port: 2222,
        ..first.clone()
    };
    assert_eq!(s.update_host(renamed.clone()).unwrap()[0], renamed);
    let stranger = SshHost {
        id: unknown_id(),
        ..first.clone()
    };
    assert_eq!(code(s.update_host(stranger)), ErrorCode::NotFound);
    assert_eq!(code(s.remove_host(&unknown_id())), ErrorCode::NotFound);
    assert_eq!(code(s.remove_host("")), ErrorCode::NotFound);
    assert_eq!(s.remove_host(&first.id).unwrap().len(), 3);
    assert_eq!(code(s.remove_host(&first.id)), ErrorCode::NotFound);

    // A session for a host that is gone, or as administrator, never starts.
    assert_eq!(
        code(s.create_session(Shell::Ssh(first.id.clone()), "user", None)),
        ErrorCode::NotFound
    );
    let kept = s.list_hosts()[0].id.clone();
    assert_eq!(
        code(s.create_session(Shell::Ssh(kept), "administrator", None)),
        ErrorCode::PermissionUnavailable
    );
    assert!(s.engine.list().is_empty());
}

#[test]
fn the_host_list_stops_at_200_and_comes_back_after_a_restart() {
    let f = fixture();
    let s = &f.state;
    for n in 0..200 {
        s.add_host(host(&format!("host {n}"))).unwrap();
    }
    let error = s.add_host(host("one too many")).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidInput);
    assert!(error.message.contains("200"), "{}", error.message);
    let again = AppState::open(
        &f.root.join("data"),
        f.root.to_string_lossy().into(),
        Arc::new(|_| {}),
    )
    .unwrap();
    assert_eq!(again.list_hosts(), s.list_hosts());
    assert_eq!(again.list_hosts().len(), 200);
    again.engine.shutdown();
}

#[test]
fn an_ssh_config_is_previewed_and_only_usable_entries_are_added() {
    let f = fixture();
    let s = &f.state;
    assert!(
        s.import_ssh_config().unwrap().hosts.is_empty(),
        "no config yet"
    );
    fs::create_dir_all(f.root.join(".ssh")).unwrap();
    fs::write(
        f.root.join(".ssh").join("config"),
        "Host good\n  HostName g.example.com\n  User me\n  Port 2200\nHost bad\n  User \"a b\"\nHost also-good\n  User you\nHost *\n  User all\n",
    )
    .unwrap();
    let import = s.import_ssh_config().unwrap();
    let names: Vec<&str> = import.hosts.iter().map(|h| h.alias.as_str()).collect();
    assert_eq!(names, ["good", "bad", "also-good"]);
    assert!(import.hosts[0].problem.is_none() && import.hosts[1].problem.is_some());
    assert!(s.list_hosts().is_empty(), "a preview adds nothing");

    let usable = vec![import.hosts[0].clone(), import.hosts[2].clone()];
    let added = s.add_imported_hosts(usable).unwrap();
    assert_eq!(added.len(), 2);
    assert_eq!(
        (added[0].host.as_str(), added[0].port),
        ("g.example.com", 2200)
    );
    assert_eq!((added[1].host.as_str(), added[1].port), ("also-good", 22));
    assert_eq!(s.add_imported_hosts(Vec::new()).unwrap().len(), 2);
    let unusable = vec![import.hosts[1].clone()];
    assert_eq!(
        code(s.add_imported_hosts(unusable)),
        ErrorCode::InvalidInput
    );
    assert_eq!(s.list_hosts().len(), 2);
}

#[test]
fn a_public_key_is_only_read_from_beside_an_existing_identity_file() {
    let f = fixture();
    let s = &f.state;
    let key = f.root.join("مفتاح id");
    fs::write(&key, "private").unwrap();
    let path = key.to_string_lossy().into_owned();
    assert_eq!(
        code(s.host_public_key(&path)),
        ErrorCode::NotFound,
        "no .pub yet"
    );
    fs::write(format!("{path}.pub"), "  ssh-ed25519 AAAA أنا@box \r\n").unwrap();
    assert_eq!(
        s.host_public_key(&path).unwrap(),
        "ssh-ed25519 AAAA أنا@box"
    );
    for bad in [
        String::new(),
        "id".into(),
        format!(r"{}\missing", f.root.display()),
        format!(r"{}\project\..\مفتاح id", f.root.display()),
        f.root.to_string_lossy().into_owned(),
    ] {
        assert_eq!(
            code(s.host_public_key(&bad)),
            ErrorCode::InvalidInput,
            "{bad:?}"
        );
    }
    fs::write(format!("{path}.pub"), [0xff, 0xfe, 0x00]).unwrap();
    assert_eq!(
        code(s.host_public_key(&path)),
        ErrorCode::NotFound,
        "not text"
    );
}

// ---- Projects -----------------------------------------------------------------

#[test]
fn a_project_is_saved_run_logged_changed_and_removed() {
    let f = fixture();
    let s = &f.state;
    let mut project = cmd_project(&f, "echo PROJ_%OLUZA_GREETING%& exit 5");
    project.name = "  واجهة API  ".into();
    project.env = vec![variable("OLUZA_GREETING", "مرحبا")];
    let saved = s.save_project(project.clone()).unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].name, "واجهة API", "the name is trimmed");
    assert_eq!(s.bootstrap().projects.len(), 1);
    assert!(s.list_project_logs(&project.id).unwrap().is_empty());

    let run = s.start_project(&project.id).unwrap();
    assert_eq!(run.project_id.as_deref(), Some(project.id.as_str()));
    assert_eq!(run.name, "واجهة API");
    assert_eq!(wait_exit(s, &run.id), Some(5));
    wait_for_text(s, &run.id, "PROJ_مرحبا");
    assert_eq!(
        code(s.rename_session(&run.id, "x")),
        ErrorCode::InvalidInput
    );
    wait_until("the run is logged", || {
        s.list_project_logs(&project.id).unwrap().len() == 1
    });
    let log = s.list_project_logs(&project.id).unwrap().remove(0);
    let contents = s.read_project_log(&project.id, &log.log_id).unwrap();
    assert!(contents.text.contains("PROJ_مرحبا") && !contents.truncated_head);
    let folder = s.project_log_folder(&project.id).unwrap();
    assert!(folder.starts_with(f.root.join("data")) && folder.is_dir());

    // Saving again changes the one project; it does not add a second.
    project.command = "echo SECOND& exit 0".into();
    assert_eq!(s.save_project(project.clone()).unwrap().len(), 1);
    let second = s.restart_project(&project.id).unwrap();
    assert_ne!(second.id, run.id);
    assert_eq!(wait_exit(s, &second.id), Some(0));
    wait_for_text(s, &second.id, "SECOND");
    assert_eq!(
        s.sessions_of(&project.id).len(),
        1,
        "the old run's tab is gone"
    );
    wait_until("both runs are logged", || {
        s.list_project_logs(&project.id).unwrap().len() == 2
    });
    s.stop_project(&project.id).unwrap();

    assert!(s.remove_project(&project.id).unwrap().is_empty());
    assert!(s.engine.list().is_empty(), "its tab closes with it");
    assert!(!folder.exists(), "its logs go with it");
    assert!(s.list_project_logs(&project.id).unwrap().is_empty());
    assert_eq!(code(s.start_project(&project.id)), ErrorCode::NotFound);
    assert_eq!(code(s.remove_project(&project.id)), ErrorCode::NotFound);
}

#[test]
fn a_restart_that_cannot_start_again_leaves_the_project_running() {
    let f = fixture();
    let s = &f.state;
    let project = cmd_project(&f, "ping -n 60 127.0.0.1 >nul");
    s.save_project(project.clone()).unwrap();
    let run = s.start_project(&project.id).unwrap();
    let gone = f.root.join("gone").to_string_lossy().into_owned();
    s.store.lock().projects[0].directory = gone;
    assert_eq!(
        code(s.restart_project(&project.id)),
        ErrorCode::InvalidInput
    );
    let left = s.sessions_of(&project.id);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].id, run.id);
    assert_eq!(left[0].status, SessionStatus::Running);
    s.stop_project(&project.id).unwrap();
}

#[test]
fn project_fields_are_accepted_up_to_their_limits_and_not_beyond() {
    let f = fixture();
    let s = &f.state;
    let base = cmd_project(&f, "echo ok");
    let with = |change: &dyn Fn(&mut Project)| {
        let mut project = base.clone();
        change(&mut project);
        project
    };
    let root = f.root.to_string_lossy().into_owned();
    let many = |count: usize| -> Vec<EnvVar> {
        (0..count)
            .map(|n| variable(&format!("V{n}"), "x"))
            .collect()
    };

    let accepted: Vec<(&str, Project)> = vec![
        (
            "a name of 100 characters",
            with(&|p| p.name = "ط".repeat(100)),
        ),
        (
            "a command of 8,191 bytes, the most cmd.exe reads",
            with(&|p| p.command = "x".repeat(8191)),
        ),
        (
            "a command of several lines",
            with(&|p| p.command = "echo a\r\necho b".into()),
        ),
        (
            "alerts at their lowest",
            with(&|p| {
                p.alert_cpu_percent = Some(1);
                p.alert_memory_mb = Some(1);
            }),
        ),
        (
            "alerts at their highest",
            with(&|p| {
                p.alert_cpu_percent = Some(100);
                p.alert_memory_mb = Some(65_536);
            }),
        ),
        ("100 variables", with(&|p| p.env = many(100))),
        (
            "a value of 32 KiB",
            with(&|p| p.env = vec![variable("BIG", &"v".repeat(32 * 1024))]),
        ),
        (
            "a value of anything else",
            with(&|p| {
                p.env = vec![variable("_a1", "a=b \"q\" %PATH% $HOME\r\n\t🙂 عربي")];
            }),
        ),
        (
            "a name with spaces around it",
            with(&|p| p.env = vec![variable("  PADDED  ", "x")]),
        ),
        (
            "a shell that is not installed",
            with(&|p| p.shell = Shell::Wsl("no-such-distribution".into())),
        ),
    ];
    for (what, project) in accepted {
        if let Err(error) = s.save_project(project) {
            panic!("{what} was refused: {}", error.message);
        }
    }
    assert_eq!(
        s.bootstrap().projects.len(),
        1,
        "every save was the same project"
    );
    assert_eq!(code(s.start_project(&base.id)), ErrorCode::ShellUnavailable);
    let kept = s.bootstrap().projects.remove(0);

    let refused: Vec<(&str, Project)> = vec![
        ("an empty id", with(&|p| p.id = String::new())),
        ("an id that is a path", with(&|p| p.id = r"..\..\x".into())),
        ("no name", with(&|p| p.name = String::new())),
        (
            "a name of 101 characters",
            with(&|p| p.name = "ط".repeat(101)),
        ),
        (
            "a name with a line break",
            with(&|p| p.name = "a\nb".into()),
        ),
        ("no command", with(&|p| p.command = " \t ".into())),
        (
            "a command of 8,192 bytes",
            with(&|p| p.command = "x".repeat(8192)),
        ),
        (
            "a command of 8,192 bytes in fewer characters",
            with(&|p| p.command = "ط".repeat(4096)),
        ),
        (
            "an empty value, which the program would see as no variable",
            with(&|p| p.env = vec![variable("EMPTY", "")]),
        ),
        (
            "an empty value after a good one",
            with(&|p| p.env = vec![variable("A", "1"), variable("EMPTY", "")]),
        ),
        (
            "a command with a NUL",
            with(&|p| p.command = "echo a\0b".into()),
        ),
        ("no folder", with(&|p| p.directory = String::new())),
        (
            "a relative folder",
            with(&|p| p.directory = "project".into()),
        ),
        (
            "a folder with ..",
            with(&|p| p.directory = format!(r"{root}\project\..\project")),
        ),
        (
            "a file as folder",
            with(&|p| p.directory = format!(r"{root}\data\projects.json")),
        ),
        ("CPU alert 0", with(&|p| p.alert_cpu_percent = Some(0))),
        ("CPU alert 101", with(&|p| p.alert_cpu_percent = Some(101))),
        ("memory alert 0", with(&|p| p.alert_memory_mb = Some(0))),
        (
            "memory alert 65,537",
            with(&|p| p.alert_memory_mb = Some(65_537)),
        ),
        ("101 variables", with(&|p| p.env = many(101))),
        (
            "a value over 32 KiB",
            with(&|p| p.env = vec![variable("BIG", &"v".repeat(32 * 1024 + 1))]),
        ),
        (
            "a value with a NUL",
            with(&|p| p.env = vec![variable("A", "a\0b")]),
        ),
        (
            "a variable without a name",
            with(&|p| p.env = vec![variable("", "x")]),
        ),
        (
            "a name that starts with a digit",
            with(&|p| p.env = vec![variable("1A", "x")]),
        ),
        (
            "a name with a dash",
            with(&|p| p.env = vec![variable("A-B", "x")]),
        ),
        (
            "a name with a space",
            with(&|p| p.env = vec![variable("A B", "x")]),
        ),
        (
            "a name with =",
            with(&|p| p.env = vec![variable("A=B", "x")]),
        ),
        (
            "an Arabic name",
            with(&|p| p.env = vec![variable("متغير", "x")]),
        ),
        (
            "the same name twice",
            with(&|p| p.env = vec![variable("Path_X", "1"), variable("PATH_x", "2")]),
        ),
        (
            "a reserved name",
            with(&|p| p.env = vec![variable("term", "dumb")]),
        ),
        (
            "the session marker",
            with(&|p| p.env = vec![variable("OLUZA_SESSION", "x")]),
        ),
        (
            "a secret without a value",
            with(&|p| {
                p.env = vec![EnvVar {
                    name: "S".into(),
                    value: None,
                    secret: true,
                    is_set: true,
                }];
            }),
        ),
    ];
    for (what, project) in refused {
        match s.save_project(project) {
            Ok(_) => panic!("{what} was accepted"),
            Err(error) => assert_eq!(error.code, ErrorCode::InvalidInput, "{what}"),
        }
    }
    let after = s.bootstrap().projects.remove(0);
    assert_eq!(
        serde_json::to_string(&after).unwrap(),
        serde_json::to_string(&kept).unwrap(),
        "a refused save changes nothing"
    );
}

#[test]
fn project_variables_reach_the_process_exactly_as_entered() {
    let f = fixture();
    let s = &f.state;
    let value = "a=b \"q\" 'r' & | > %PATH% $HOME `x` ^ مرحبا 🙂 \\";
    let mut project = f.project(concat!(
        r#"Write-Output "A=[$env:OLUZA_A]"; "#,
        r#"Write-Output "L=[$($env:OLUZA_L.Length)]"; "#,
        r#"Write-Output "M=[$($env:OLUZA_M -replace "`r`n", '|')]""#,
    ));
    project.env = vec![
        // An empty value is refused when saving (see
        // `project_fields_are_accepted_up_to_their_limits_and_not_beyond`).
        variable("OLUZA_A", value),
        variable("OLUZA_L", &"v".repeat(32 * 1024)),
        variable("OLUZA_M", "one\r\ntwo"),
    ];
    s.save_project(project.clone()).unwrap();
    let run = s.start_project(&project.id).unwrap();
    assert_eq!(wait_exit(s, &run.id), Some(0));
    let seen = wait_for_text(s, &run.id, "M=[");
    assert!(seen.contains(&format!("A=[{value}]")), "{seen:?}");
    assert!(seen.contains("L=[32768]"), "{seen:?}");
    assert!(seen.contains("M=[one|two]"), "{seen:?}");
}

#[test]
fn a_project_started_twice_at_its_limits_runs_once_and_stops_cleanly() {
    let f = fixture();
    let s = &f.state;
    let project = cmd_project(&f, "ping -n 60 127.0.0.1 > nul");
    s.save_project(project.clone()).unwrap();
    s.stop_project(&project.id).unwrap();
    let run = s.start_project(&project.id).unwrap();
    assert_eq!(
        code(s.start_project(&project.id)),
        ErrorCode::AlreadyRunning
    );
    assert_eq!(code(s.close_session(&run.id)), ErrorCode::InvalidInput);
    assert_eq!(
        code(s.save_project(project.clone())),
        ErrorCode::MustStopFirst
    );
    assert_eq!(
        code(s.remove_project(&project.id)),
        ErrorCode::MustStopFirst
    );
    // Input still reaches a running project, and its tab can be resized.
    s.write_terminal(&run.id, "\u{3}").unwrap();
    s.resize_terminal(&run.id, 132, 43).unwrap();
    s.stop_project(&project.id).unwrap();
    s.stop_project(&project.id).unwrap();
    wait_exit(s, &run.id);
    let again = s.restart_project(&project.id).unwrap();
    assert_ne!(again.id, run.id);
    assert_eq!(s.sessions_of(&project.id).len(), 1);
    s.stop_project(&project.id).unwrap();
    wait_exit(s, &again.id);
    s.remove_project(&project.id).unwrap();
    assert!(s.engine.list().is_empty());
}

// ---- Stacks -------------------------------------------------------------------

fn member(project: &Project, wait_for: WaitFor, timeout_sec: u32) -> StackMember {
    StackMember {
        project_id: project.id.clone(),
        wait_for,
        timeout_sec,
    }
}

#[test]
fn stacks_are_checked_saved_and_follow_their_projects() {
    let f = fixture();
    let s = &f.state;
    let first = cmd_project(&f, "echo one");
    let second = cmd_project(&f, "echo two");
    s.save_project(first.clone()).unwrap();
    s.save_project(second.clone()).unwrap();
    let stack = Stack {
        id: unknown_id(),
        name: "  كل الخدمات  ".into(),
        members: vec![
            member(&first, WaitFor::Delay(3600), 1),
            member(&second, WaitFor::Started, 3600),
        ],
    };
    let saved = s.save_stack(stack.clone()).unwrap();
    assert_eq!(saved[0].name, "كل الخدمات");
    assert_eq!(
        s.save_stack(stack.clone()).unwrap().len(),
        1,
        "saved again, still one"
    );

    let with = |change: &dyn Fn(&mut Stack)| {
        let mut changed = stack.clone();
        change(&mut changed);
        changed
    };
    let stranger = cmd_project(&f, "echo x");
    let refused: Vec<(&str, Stack, ErrorCode)> = vec![
        (
            "a bad id",
            with(&|s| s.id = "stack".into()),
            ErrorCode::InvalidInput,
        ),
        (
            "no name",
            with(&|s| s.name = "  ".into()),
            ErrorCode::InvalidInput,
        ),
        (
            "a long name",
            with(&|s| s.name = "n".repeat(101)),
            ErrorCode::InvalidInput,
        ),
        (
            "no members",
            with(&|s| s.members.clear()),
            ErrorCode::InvalidInput,
        ),
        (
            "a member twice",
            with(&|s| s.members.push(s.members[0].clone())),
            ErrorCode::InvalidInput,
        ),
        (
            "a timeout of 0",
            with(&|s| s.members[0].timeout_sec = 0),
            ErrorCode::InvalidInput,
        ),
        (
            "a timeout over an hour",
            with(&|s| s.members[0].timeout_sec = 3601),
            ErrorCode::InvalidInput,
        ),
        (
            "a delay of 0",
            with(&|s| s.members[0].wait_for = WaitFor::Delay(0)),
            ErrorCode::InvalidInput,
        ),
        (
            "a delay over an hour",
            with(&|s| s.members[0].wait_for = WaitFor::Delay(3601)),
            ErrorCode::InvalidInput,
        ),
        (
            "a project that does not exist",
            with(&|s| s.members[0].project_id = stranger.id.clone()),
            ErrorCode::NotFound,
        ),
    ];
    for (what, changed, expected) in refused {
        assert_eq!(code(s.save_stack(changed)), expected, "{what}");
    }
    assert_eq!(
        s.bootstrap().stacks,
        saved,
        "a refused stack changes nothing"
    );
    for text in [
        "\"delay:0\"",
        "\"delay:3601\"",
        "\"delay:-1\"",
        "\"delay:1.5\"",
        "\"delay:\"",
        "\"Ready\"",
        "\"\"",
    ] {
        assert!(serde_json::from_str::<WaitFor>(text).is_err(), "{text}");
    }

    let missing = unknown_id();
    assert_eq!(code(s.start_stack(&missing)), ErrorCode::NotFound);
    assert_eq!(code(s.stop_stack(&missing)), ErrorCode::NotFound);
    assert_eq!(code(s.restart_stack(&missing)), ErrorCode::NotFound);
    assert_eq!(code(s.remove_stack(&missing)), ErrorCode::NotFound);

    // A removed project leaves its stacks; the stack itself stays.
    s.remove_project(&first.id).unwrap();
    assert_eq!(
        s.bootstrap().stacks[0].members,
        [member(&second, WaitFor::Started, 3600)]
    );
    s.remove_project(&second.id).unwrap();
    let emptied = s.bootstrap().stacks;
    assert!(emptied.len() == 1 && emptied[0].members.is_empty());
    assert!(
        s.start_stack(&stack.id).is_err(),
        "a stack with no members has nothing to start"
    );
    assert!(s.remove_stack(&stack.id).unwrap().is_empty());
}

// ---- Files, links, branches and ports -------------------------------------------

#[test]
fn a_file_link_is_a_file_that_exists_on_a_drive_and_nothing_else() {
    let f = fixture();
    let s = &f.state;
    let folder = f.root.join("project");
    let name = "ملف a&b (1) [x] #é.rs";
    let file = folder.join("src").join(name);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "fn main() {}").unwrap();
    let full = file.to_string_lossy().into_owned();
    let cwd = folder.to_string_lossy().into_owned();
    let found =
        |reference: &str, cwd: Option<&str>| s.check_file_link(reference, cwd).map(|l| l.path);

    assert_eq!(found(&full, None), Some(full.clone()));
    assert_eq!(found(&full.replace('\\', "/"), None), Some(full.clone()));
    assert_eq!(
        found(&format!("src/{name}"), Some(&cwd)),
        Some(full.clone())
    );
    assert_eq!(
        found(&format!(r".\src\..\src\{name}"), Some(&cwd)),
        Some(full.clone())
    );
    assert_eq!(
        found(&format!("../project/src/{name}"), Some(&cwd)),
        Some(full.clone())
    );
    // A reference that names the file but can't be placed is not a link.
    let stream = format!("{full}:hidden");
    let padded = format!("{full}{}", " ".repeat(600));
    let unc = format!(r"\\localhost\C$\{}", &full[3..]);
    let verbatim = format!(r"\\?\{full}");
    for (reference, cwd) in [
        ("", Some(cwd.as_str())),
        (name, None),
        (name, Some("project")),
        (name, Some(r"\\server\share")),
        ("src", Some(cwd.as_str())),
        ("src/missing.rs", Some(cwd.as_str())),
        ("src/*.rs", Some(cwd.as_str())),
        ("/src/x.rs", Some(cwd.as_str())),
        (
            r"..\..\..\..\..\..\..\..\..\..\..\..\..\..\..\..\Windows\win.ini",
            Some(cwd.as_str()),
        ),
        (stream.as_str(), None),
        (padded.as_str(), None),
        (unc.as_str(), None),
        (verbatim.as_str(), None),
        ("C:", None),
        ("C:win.ini", None),
        ("src/a\u{0}b.rs", Some(cwd.as_str())),
    ] {
        assert_eq!(found(reference, cwd), None, "{reference:?} in {cwd:?}");
        assert_eq!(
            code(s.open_file_link(reference, cwd, Some(1), Some(1))),
            ErrorCode::NotFound,
            "{reference:?}"
        );
    }
    // The editor that opens a link is a program that exists, or nothing opens.
    s.save_settings(Settings {
        open_files_with: "custom".into(),
        editor_command: "no-such-editor-oluza".into(),
        ..s.get_settings()
    })
    .unwrap();
    let error = s
        .open_file_link(&full, None, Some(u32::MAX), Some(0))
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    assert!(error.message.contains("editor"), "{}", error.message);
}

#[test]
fn the_branch_of_a_folder_is_read_only_from_a_local_repository() {
    let f = fixture();
    let s = &f.state;
    let repo = f.root.join("مستودع repo");
    let deep = repo.join("a").join("b");
    fs::create_dir_all(&deep).unwrap();
    fs::create_dir_all(repo.join(".git")).unwrap();
    let head = repo.join(".git").join("HEAD");
    let branch = |folder: &Path| s.git_branch(&folder.to_string_lossy(), false);

    fs::write(&head, "ref: refs/heads/ميزة/جديدة-1\n").unwrap();
    let info = branch(&deep).unwrap();
    assert_eq!(
        (info.branch.as_str(), info.detached),
        ("ميزة/جديدة-1", false)
    );
    assert_eq!(info.root, repo.to_string_lossy());
    assert_eq!(info.dirty, None, "not asked for");
    fs::write(&head, "0123456789abcdef0123456789abcdef01234567\r\n").unwrap();
    let info = branch(&repo).unwrap();
    assert_eq!((info.branch.as_str(), info.detached), ("0123456", true));
    for broken in ["", "\n", "garbage", "0123", &"f".repeat(41)] {
        fs::write(&head, broken).unwrap();
        assert!(branch(&repo).is_none(), "{broken:?}");
    }
    fs::write(&head, [0xff, 0xfe, b'x']).unwrap();
    assert!(branch(&repo).is_none(), "a HEAD that is not text");
    fs::write(&head, "ref: refs/heads/main\n").unwrap();
    for folder in [
        "",
        "repo",
        r"\\localhost\C$\x",
        "/home/me",
        "C:",
        r"\\?\C:\x",
    ] {
        assert!(s.git_branch(folder, true).is_none(), "{folder:?}");
    }
    s.save_settings(Settings {
        show_git_branch: false,
        ..s.get_settings()
    })
    .unwrap();
    assert!(branch(&repo).is_none(), "the setting is off");
}

#[test]
fn the_app_and_windows_cannot_be_stopped_to_free_a_port() {
    let f = fixture();
    let s = &f.state;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let own = std::process::id();

    let rows = s.list_ports().unwrap();
    assert!(rows
        .windows(2)
        .all(|pair| (pair[0].port, pair[0].pid) < (pair[1].port, pair[1].pid)));
    let row = rows
        .iter()
        .find(|r| r.port == port && r.pid == own)
        .unwrap();
    assert_eq!(row.refusal, Some(Refusal::ThisApp));
    assert!(row.process.is_some() && row.session_id.is_none() && row.project_id.is_none());

    assert_eq!(s.plan_stop_port(own).refusal, Some(Refusal::ThisApp));
    assert_eq!(s.plan_stop_port(0).refusal, Some(Refusal::System));
    assert_eq!(s.plan_stop_port(4).refusal, Some(Refusal::System));
    let nobody = s.plan_stop_port(u32::MAX);
    assert!(nobody.process.is_none() && nobody.children.is_empty());

    assert_eq!(
        code(s.stop_port_process(own, port)),
        ErrorCode::InvalidInput
    );
    let other = if port == u16::MAX { port - 1 } else { port + 1 };
    if !rows.iter().any(|r| r.port == other && r.pid == own) {
        assert_eq!(code(s.stop_port_process(own, other)), ErrorCode::NotFound);
    }
    assert_eq!(
        code(s.stop_port_process(u32::MAX, port)),
        ErrorCode::NotFound
    );
    assert_eq!(code(s.stop_port_process(0, 0)), ErrorCode::NotFound);
    assert_eq!(code(s.stop_port_process(4, port)), ErrorCode::NotFound);
    assert!(listener.local_addr().is_ok(), "the listener was left alone");
}

#[test]
fn env_files_and_launch_commands_are_read_from_a_project_folder_only() {
    let f = fixture();
    let folder = f.root.join("project");
    let directory = folder.to_string_lossy().into_owned();
    for name in [
        ".env",
        ".ENV.local",
        ".env.production",
        "prod.env",
        "notes.txt",
        "env",
    ] {
        fs::write(folder.join(name), "A=1\n").unwrap();
    }
    fs::create_dir_all(folder.join(".env.d")).unwrap();
    assert_eq!(
        crate::envfile::list_env_files(&directory).unwrap(),
        [".ENV.local", ".env", ".env.production"]
    );
    for n in 0..30 {
        fs::write(folder.join(format!(".env.{n:02}")), "").unwrap();
    }
    assert_eq!(
        crate::envfile::list_env_files(&directory).unwrap().len(),
        20
    );
    for bad in [
        "",
        "project",
        r"\\localhost\C$",
        &format!(r"{directory}\missing"),
        &format!(r"{directory}\.."),
    ] {
        assert_eq!(
            code(crate::envfile::list_env_files(bad)),
            ErrorCode::InvalidInput,
            "{bad:?}"
        );
        assert_eq!(
            code(crate::detect::detect_project_commands(bad)),
            ErrorCode::InvalidInput,
            "{bad:?}"
        );
    }

    let env = folder.join(".env");
    let path = env.to_string_lossy().into_owned();
    fs::write(
        &env,
        "\u{feff}PORT=3000\r\nAPI_KEY=\"ك ل م ة\"\r\nexport EMPTY=\r\n",
    )
    .unwrap();
    let read = crate::envfile::read_env_file(&path).unwrap();
    let rows: Vec<(&str, &str, bool)> = read
        .iter()
        .map(|v| (v.name.as_str(), v.value.as_str(), v.secret))
        .collect();
    assert_eq!(
        rows,
        [
            ("PORT", "3000", false),
            ("API_KEY", "ك ل م ة", true),
            ("EMPTY", "", false)
        ]
    );
    assert!(crate::envfile::read_env_file(&folder.join("prod.env").to_string_lossy()).is_ok());
    let many: String = (0..500).map(|n| format!("N{n}={n}\n")).collect();
    fs::write(&env, many).unwrap();
    assert_eq!(crate::envfile::read_env_file(&path).unwrap().len(), 200);
    fs::write(&env, "").unwrap();
    assert!(crate::envfile::read_env_file(&path).unwrap().is_empty());
    fs::write(&env, [b'A', b'=', 0xff]).unwrap();
    assert_eq!(
        code(crate::envfile::read_env_file(&path)),
        ErrorCode::InvalidInput
    );
    fs::write(&env, "A=".to_string() + &"x".repeat(1024 * 1024)).unwrap();
    assert_eq!(
        code(crate::envfile::read_env_file(&path)),
        ErrorCode::InvalidInput
    );
    for bad in [
        folder.join("notes.txt"),
        folder.join("env"),
        folder.join(".env.d"),
        folder.join(".env.missing"),
        PathBuf::from(".env"),
        PathBuf::from(r"\\localhost\C$\.env"),
    ] {
        assert_eq!(
            code(crate::envfile::read_env_file(&bad.to_string_lossy())),
            ErrorCode::InvalidInput,
            "{bad:?}"
        );
    }

    // Only script names that are plain words become a command.
    assert!(crate::detect::detect_project_commands(&directory)
        .unwrap()
        .is_empty());
    fs::write(
        folder.join("package.json"),
        r#"{"name":"متجر","scripts":{"dev":"vite","start":"node .","serve & calc":"x","build":"tsc"}}"#,
    )
    .unwrap();
    let found = crate::detect::detect_project_commands(&directory).unwrap();
    let commands: Vec<&str> = found.iter().map(|c| c.command.as_str()).collect();
    assert!(
        commands.contains(&"npm run dev") && commands.contains(&"npm run start"),
        "{commands:?}"
    );
    assert!(commands.iter().all(|c| !c.contains('&')), "{commands:?}");
    assert!(found.iter().all(|c| c.name == "متجر"));
    for broken in [
        "",
        "{",
        "[]",
        "null",
        r#"{"scripts":"dev"}"#,
        r#"{"scripts":{"dev":7}}"#,
    ] {
        fs::write(folder.join("package.json"), broken).unwrap();
        let found = crate::detect::detect_project_commands(&directory);
        assert!(found.is_ok(), "{broken:?}");
    }
}

#[test]
fn output_is_saved_only_as_a_text_file_on_a_drive() {
    let f = fixture();
    let folder = f.root.join("مجلد out");
    fs::create_dir_all(&folder).unwrap();
    let save = crate::output_export::save_output;
    let target = folder.join("جلسة 1.txt");
    let path = target.to_string_lossy().into_owned();
    let text = "سطر\r\n\x1b[31mred\x1b[0m 🙂\n";
    save(&path, text).unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), text);
    save(&path, "").unwrap();
    assert_eq!(
        fs::read(&target).unwrap(),
        b"",
        "saving again replaces the file"
    );
    save(&folder.join("a.LOG").to_string_lossy(), "x").unwrap();
    let root = folder.to_string_lossy().into_owned();
    for bad in [
        String::new(),
        "out.txt".into(),
        root.clone(),
        format!(r"{root}\a"),
        format!(r"{root}\a.txt.exe"),
        format!(r"{root}\a.ps1"),
        format!(r"{root}\..\a.txt"),
        format!(r"{root}\missing\a.txt"),
        r"\\localhost\C$\a.txt".into(),
        r"\\?\C:\a.txt".into(),
        r"\\.\pipe\a.txt".into(),
    ] {
        assert!(save(&bad, "x").is_err(), "{bad:?}");
    }
    let csv = folder.join("h.csv").to_string_lossy().into_owned();
    crate::output_export::save_csv(&csv, "time\n").unwrap();
    assert!(crate::output_export::save_csv(&path, "x").is_err());
    assert!(crate::output_export::save_zip(&csv, b"x").is_err());
}

// ---- Known issues ---------------------------------------------------------------

/// What these tests found that the app does not do yet. Each says what should
/// happen and fails today; run them with `-- --ignored`, and remove the
/// attribute with the fix.
mod known_issues {
    use super::*;

    #[test]
    fn powershell_starts_in_a_folder_with_brackets_in_its_name() {
        let f = fixture();
        let s = &f.state;
        let folder = f.root.join("app [v2]");
        fs::create_dir_all(&folder).unwrap();
        let directory = folder.to_string_lossy().into_owned();
        let command =
            "Write-Output ('LEAF' + '=<' + (Split-Path -Leaf (Get-Location).ProviderPath) + '>')";
        let session = s
            .create_session(Shell::Powershell, "user", Some(directory.clone()))
            .unwrap();
        s.write_terminal(&session.id, &format!("{command}\r"))
            .unwrap();
        let seen = wait_for_text(s, &session.id, "LEAF=<");
        assert!(seen.contains("LEAF=<app [v2]>"), "interactive: {seen:?}");
        let project = Project {
            directory,
            ..f.project(command)
        };
        s.save_project(project.clone()).unwrap();
        let run = s.start_project(&project.id).unwrap();
        wait_exit(s, &run.id);
        let seen = wait_for_text(s, &run.id, "LEAF=<");
        assert!(seen.contains("LEAF=<app [v2]>"), "project: {seen:?}");
    }

    #[test]
    fn a_refused_ssh_import_adds_nothing() {
        let f = fixture();
        let s = &f.state;
        let entry = |alias: &str, user: &str| ssh::ImportedHost {
            alias: alias.into(),
            host_name: "h.example.com".into(),
            user: Some(user.into()),
            ..ssh::ImportedHost::default()
        };
        let mixed = vec![
            entry("good", "me"),
            entry("bad", "a b"),
            entry("later", "you"),
        ];
        assert_eq!(code(s.add_imported_hosts(mixed)), ErrorCode::InvalidInput);
        assert!(s.list_hosts().is_empty(), "{:?}", s.list_hosts());
    }

    #[test]
    fn a_head_without_a_branch_name_is_not_a_branch() {
        let f = fixture();
        let repo = f.root.join("repo");
        fs::create_dir_all(repo.join(".git")).unwrap();
        for head in ["ref:", "ref: ", "ref: refs/heads/"] {
            fs::write(repo.join(".git").join("HEAD"), head).unwrap();
            let shown = f.state.git_branch(&repo.to_string_lossy(), false);
            assert!(shown.is_none(), "{head:?}: {shown:?}");
        }
    }

    #[test]
    fn a_project_id_in_capitals_is_refused() {
        let f = fixture();
        let mut project = cmd_project(&f, "echo ok");
        project.id = project.id.to_uppercase();
        assert_eq!(code(f.state.save_project(project)), ErrorCode::InvalidInput);
    }

    #[test]
    fn a_distribution_name_cannot_look_like_an_option() {
        for id in ["wsl:--exec", "wsl:-d", "wsl:-", "wsl:."] {
            assert_eq!(Shell::parse(id), None, "{id}");
        }
    }
}
