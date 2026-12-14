use super::*;
use crate::{
    engine::{Engine, EngineEvent},
    models::{SessionStatus, Shell},
    platform::windows::{
        command_line::command_line,
        job::{process_table, Job},
    },
};
use parking_lot::Mutex;
use proptest::{collection::vec, prelude::*};
use std::{
    ffi::OsString,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

/// Arguments that need every rule of the Windows quoting: spaces, quotes,
/// backslashes before quotes and at the end, shell metacharacters, non-ASCII
/// text and an empty argument.
const AWKWARD: &[&str] = &[
    "plain",
    "with space",
    "",
    "say \"hi\"",
    r"C:\path with space\",
    r"trailing\\",
    r#"back\"slash"#,
    "a&b|c<d>e^f%PATH%g",
    "项目 目录",
    "مرحبا بالعالم",
    "\t tab",
];

#[test]
fn quoted_arguments_read_back_unchanged_through_command_line_to_argv() {
    let command = ShellCommand {
        program: r"C:\Program Files\Some Tool\tool.exe".into(),
        args: AWKWARD.iter().map(|a| a.to_string()).collect(),
        verbatim: None,
        env: vec![],
        label: "Tool".into(),
    };
    let parsed = parse_command_line(&command_line(&command));
    assert_eq!(parsed[0], r"C:\Program Files\Some Tool\tool.exe");
    assert_eq!(&parsed[1..], AWKWARD);
}

#[test]
fn cmd_slash_c_text_is_wrapped_once_and_never_escaped() {
    let command = ShellCommand {
        program: r"C:\Windows\System32\cmd.exe".into(),
        args: vec![
            "/d".into(),
            "/s".into(),
            "/c".into(),
            r#"echo "a b" & echo x^&y"#.into(),
        ],
        verbatim: None,
        env: vec![],
        label: "Command Prompt".into(),
    };
    assert_eq!(
        command_line(&command),
        r#"C:\Windows\System32\cmd.exe /d /s /c "echo "a b" & echo x^&y""#
    );
    // Without /c nothing is special.
    let interactive = ShellCommand {
        args: vec!["/d".into()],
        ..command
    };
    assert_eq!(
        command_line(&interactive),
        r"C:\Windows\System32\cmd.exe /d"
    );
}

#[test]
fn environment_block_is_sorted_ignoring_case_and_overrides_by_name() {
    let base = [
        ("zeta", "1"),
        ("Path", r"C:\bin"),
        ("term", "dumb"),
        ("=C:", r"C:\work"),
        ("Alpha", "مرحبا"),
    ]
    .map(|(n, v)| (OsString::from(n), OsString::from(v)));
    let block = environment_block(base, &SHELL_ENVIRONMENT);
    assert_eq!(&block[block.len() - 2..], &[0, 0], "double NUL at the end");
    let text = String::from_utf16(&block[..block.len() - 2]).unwrap();
    let entries: Vec<&str> = text.split('\0').collect();
    assert_eq!(
        entries,
        [
            r"=C:=C:\work",
            "Alpha=مرحبا",
            "COLORTERM=truecolor",
            "OLUZA_SHELL=1",
            r"Path=C:\bin",
            "TERM=xterm-256color",
            "zeta=1",
        ]
    );
    assert_eq!(environment_block([], &[]), vec![0, 0]);
}

#[test]
fn the_job_list_makes_a_process_a_member_before_its_first_instruction() {
    let job = Job::new().unwrap();
    let program = crate::platform::system_program("cmd.exe");
    // Created suspended: its main thread has not run a single instruction.
    assert!(job_member_before_first_instruction(&job, &program).unwrap());
}

/// Collects a session's output as text.
fn recording_engine() -> (Arc<Engine>, Arc<Mutex<Vec<u8>>>) {
    let output = Arc::new(Mutex::new(Vec::new()));
    let sink = output.clone();
    let engine = Engine::new(Arc::new(move |event| {
        if let EngineEvent::Output(event) = event {
            sink.lock().extend_from_slice(&event.chunk.data);
        }
    }));
    (engine, output)
}

fn wait_for_text(output: &Mutex<Vec<u8>>, text: &str, seconds: u64) -> String {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        let seen = String::from_utf8_lossy(&output.lock()).into_owned();
        if seen.contains(text) {
            return seen;
        }
        assert!(Instant::now() < deadline, "never saw {text:?} in: {seen}");
        thread::sleep(Duration::from_millis(50));
    }
}

fn wait_exit(engine: &Engine, id: &str) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while engine
        .list()
        .iter()
        .any(|s| s.id == id && s.status == SessionStatus::Running)
    {
        assert!(Instant::now() < deadline, "session never exited");
        thread::sleep(Duration::from_millis(50));
    }
}

/// A working directory and arguments full of characters that need quoting reach
/// the shell intact, in both shells.
#[test]
fn awkward_directories_and_arguments_reach_the_shell_intact() {
    let directory = std::env::temp_dir().join(format!(
        "oluza q & 项目 مرحبا ^%x% {}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    let path = directory.to_string_lossy().into_owned();
    let (engine, output) = recording_engine();
    let session = engine
        .spawn(
            Shell::Powershell,
            &path,
            Some(r#"Write-Output "DIR=$((Get-Location).Path)"; Write-Output 'Q="quoted" a&b|c<d>e^f%PATH% 项目 مرحبا'"#),
            Some("quote-test".into()),
            None,
        )
        .unwrap();
    wait_exit(&engine, &session.id);
    let seen = wait_for_text(&output, "Q=", 10);
    assert!(seen.contains(&format!("DIR={path}")), "{seen}");
    assert!(
        seen.contains(r#"Q="quoted" a&b|c<d>e^f%PATH% 项目 مرحبا"#),
        "{seen}"
    );
    engine.close(&session.id).unwrap();

    // cmd.exe runs the text after /s /c as typed, quotes included.
    let (engine, output) = recording_engine();
    let session = engine
        .spawn(
            Shell::Cmd,
            &path,
            Some(r#"echo "two words"&echo x^&y&cd"#),
            Some("quote-test".into()),
            None,
        )
        .unwrap();
    wait_exit(&engine, &session.id);
    let seen = wait_for_text(&output, "x&y", 10);
    assert!(seen.contains("\"two words\""), "{seen}");
    assert!(seen.contains(&path), "{seen}");
    engine.shutdown();
    let _ = std::fs::remove_dir_all(directory);
}

/// The first thing the shell does is start a child; that child is in the job.
#[test]
fn a_child_started_on_the_first_line_is_in_the_job() {
    let (engine, output) = recording_engine();
    let root = std::env::temp_dir().to_string_lossy().into_owned();
    let session = engine
        .spawn(
            Shell::Powershell,
            &root,
            Some("$p = Start-Process -PassThru -WindowStyle Hidden ping -ArgumentList '-n','30','127.0.0.1'; Write-Output \"CHILD=$($p.Id)=\"; Start-Sleep 30"),
            Some("job-test".into()),
            None,
        )
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    let child: u32 = loop {
        let seen = String::from_utf8_lossy(&output.lock()).into_owned();
        let pid = seen
            .split("CHILD=")
            .nth(1)
            .filter(|rest| rest.contains('='))
            .and_then(|rest| rest.split('=').next())
            .and_then(|pid| pid.parse().ok());
        if let Some(pid) = pid {
            break pid;
        }
        assert!(Instant::now() < deadline, "no child PID in {seen}");
        thread::sleep(Duration::from_millis(50));
    };
    let tree = engine.tree_usage(&session.id).expect("session has a job");
    assert!(tree.pids.contains(&child), "{child} not in {:?}", tree.pids);
    assert!(tree.pids.contains(&session.pid.unwrap()));
    assert_eq!(engine.start_path(&session.id), Some(StartPath::JobList));
    assert_eq!(engine.outside_job(&session.id), Some(Duration::ZERO));
    engine.shutdown();
}

#[test]
fn the_suspended_fallback_also_starts_inside_the_job() {
    FORCE_SUSPENDED.store(true, std::sync::atomic::Ordering::SeqCst);
    let (engine, output) = recording_engine();
    let root = std::env::temp_dir().to_string_lossy().into_owned();
    let session = engine.spawn(Shell::Cmd, &root, None, None, None);
    FORCE_SUSPENDED.store(false, std::sync::atomic::Ordering::SeqCst);
    let session = session.unwrap();
    assert_eq!(engine.start_path(&session.id), Some(StartPath::Suspended));
    let tree = engine.tree_usage(&session.id).unwrap();
    assert_eq!(tree.pids, vec![session.pid.unwrap()]);
    engine.write(&session.id, "echo SUSPENDED_OK\r").unwrap();
    wait_for_text(&output, "SUSPENDED_OK\r\n", 15);
    engine.shutdown();
}

/// Console hosts that are direct children of this process.
fn my_console_hosts() -> Vec<String> {
    let me = std::process::id();
    process_table()
        .into_iter()
        .filter(|e| e.parent == me)
        .map(|e| e.name.to_ascii_lowercase())
        .filter(|name| name == "conhost.exe" || name == "openconsole.exe")
        .collect()
}

/// A `conpty.dll` on PATH (on this machine WezTerm puts a real one there) is
/// never loaded: the session works and its host is the system conhost.exe.
#[test]
fn a_conpty_dll_on_path_is_never_used() {
    let folder = std::env::temp_dir().join(format!("oluza-fake-conpty-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&folder).unwrap();
    let wezterm = std::path::Path::new(r"C:\Program Files\WezTerm");
    for file in ["conpty.dll", "OpenConsole.exe"] {
        if std::fs::copy(wezterm.join(file), folder.join(file)).is_err() {
            std::fs::write(folder.join(file), b"not a real module").unwrap();
        }
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut paths = vec![folder.clone()];
    paths.extend(std::env::split_paths(&path));
    // Tests run on one thread, so changing PATH here affects only this test.
    std::env::set_var("PATH", std::env::join_paths(paths).unwrap());
    let (engine, output) = recording_engine();
    let root = std::env::temp_dir().to_string_lossy().into_owned();
    let session = engine.spawn(Shell::Cmd, &root, None, None, None);
    let hosts = my_console_hosts();
    std::env::set_var("PATH", &path);
    let session = session.unwrap();
    engine.write(&session.id, "echo FAKE_CONPTY_OK\r").unwrap();
    wait_for_text(&output, "FAKE_CONPTY_OK\r\n", 15);
    assert!(!module_loaded("conpty.dll"), "conpty.dll was loaded");
    assert!(!hosts.iter().any(|h| h == "openconsole.exe"), "{hosts:?}");
    assert!(hosts.iter().any(|h| h == "conhost.exe"), "{hosts:?}");
    engine.shutdown();
    let _ = std::fs::remove_dir_all(folder);
}

/// Without PSEUDOCONSOLE_INHERIT_CURSOR the console never asks where the cursor
/// is, so the engine does not need to answer for it.
#[test]
fn the_pseudo_console_sends_no_cursor_query() {
    for shell in [Shell::Powershell, Shell::Cmd] {
        let (engine, output) = recording_engine();
        let root = std::env::temp_dir().to_string_lossy().into_owned();
        let session = engine.spawn(shell, &root, None, None, None).unwrap();
        engine.write(&session.id, "echo CURSOR_DONE\r").unwrap();
        // Once as typed, once as printed. What follows the printed word depends
        // on how this console version redraws, so no line ending is expected.
        let deadline = Instant::now() + Duration::from_secs(15);
        let seen = loop {
            let seen = String::from_utf8_lossy(&output.lock()).into_owned();
            if seen.matches("CURSOR_DONE").count() >= 2 {
                break seen;
            }
            assert!(
                Instant::now() < deadline,
                "never saw CURSOR_DONE printed in: {seen}"
            );
            thread::sleep(Duration::from_millis(50));
        };
        assert!(!seen.contains("\x1b[6n"), "cursor query in {seen:?}");
        engine.shutdown();
    }
}

#[test]
fn resize_changes_the_size_powershell_reports() {
    let (engine, output) = recording_engine();
    let root = std::env::temp_dir().to_string_lossy().into_owned();
    let session = engine
        .spawn(Shell::Powershell, &root, None, None, None)
        .unwrap();
    for (cols, rows) in [(100u16, 25u16), (73, 41)] {
        engine.resize(&session.id, cols, rows).unwrap();
        thread::sleep(Duration::from_millis(300));
        engine
            .write(
                &session.id,
                "Write-Output \"SIZE=$($Host.UI.RawUI.WindowSize.Width)x$($Host.UI.RawUI.WindowSize.Height)=\"\r",
            )
            .unwrap();
        wait_for_text(&output, &format!("SIZE={cols}x{rows}="), 15);
    }
    engine.shutdown();
}

const PROGRAM: &str = r"C:\Program Files\OLUZA Test\tool.exe";

fn with_args(program: &str, args: Vec<String>) -> ShellCommand {
    ShellCommand {
        program: program.into(),
        args,
        verbatim: None,
        env: vec![],
        label: "test".into(),
    }
}

proptest! {
    #![proptest_config(crate::proptest_support::config())]

    #[test]
    fn any_arguments_read_back_unchanged(args in vec("[^\\x00]{0,24}", 0..6)) {
        let line = checked_command_line(&with_args(PROGRAM, args.clone())).unwrap();
        let mut expected = vec![PROGRAM.to_string()];
        expected.extend(args);
        prop_assert_eq!(parse_command_line(&line), expected);
    }

    /// Backslashes and quotes are where the rules are, so they get a run of their own.
    #[test]
    fn quotes_and_backslashes_read_back_unchanged(args in vec("[\\\\\" a]{0,16}", 1..4)) {
        let line = checked_command_line(&with_args(PROGRAM, args.clone())).unwrap();
        prop_assert_eq!(&parse_command_line(&line)[1..], &args[..]);
    }

    #[test]
    fn a_nul_anywhere_is_refused(before in "[a-z ]{0,8}", after in "[a-z ]{0,8}", place in 0usize..3) {
        let bad = format!("{before}\0{after}");
        let mut command = with_args(PROGRAM, vec!["fine".into(), bad.clone()]);
        match place {
            0 => {}
            1 => command.verbatim = Some(bad),
            _ => command.program = format!(r"C:\{bad}.exe").into(),
        }
        if place != 0 {
            command.args = vec!["fine".into()];
        }
        let error = checked_command_line(&command).unwrap_err();
        prop_assert_eq!(error.code, crate::error::ErrorCode::InvalidInput);
    }

    /// cmd.exe's own rules: the text goes in as typed, between one pair of quotes.
    #[test]
    fn a_cmd_command_is_kept_as_typed(text in "[^\\x00]{0,48}") {
        let args = vec!["/d".into(), "/s".into(), "/c".into(), text.clone()];
        let line = command_line(&with_args(r"C:\Windows\System32\cmd.exe", args));
        let expected = format!("/d /s /c \"{text}\"");
        prop_assert!(line.ends_with(&expected));
    }
}
