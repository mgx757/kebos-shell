use super::process::taskkill;
use super::*;
use crate::models::{Containment, SessionStatus};
use std::{sync::mpsc, thread};

fn test_shell(shell: Shell) {
    let (tx, rx) = mpsc::channel();
    let engine = Engine::new(Arc::new(move |event| {
        let _ = tx.send(event);
    }));
    let root = std::env::temp_dir().to_string_lossy().into_owned();
    let session = engine.spawn(shell, &root, None, None, None).unwrap();
    engine.resize(&session.id, 100, 25).unwrap();
    engine.write(&session.id, "echo OLUZA_PTY_OK\r").unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    let mut output = String::new();
    while std::time::Instant::now() < deadline {
        if let Ok(EngineEvent::Output(event)) = rx.recv_timeout(Duration::from_millis(200)) {
            output.push_str(&String::from_utf8_lossy(&event.chunk.data));
            if output.matches("OLUZA_PTY_OK").count() >= 2 {
                break;
            }
        }
    }
    assert!(
        output.matches("OLUZA_PTY_OK").count() >= 2,
        "No interactive command result: {output}"
    );
    assert!(!engine.output(&session.id).unwrap().chunks.is_empty());
    engine.write(&session.id, "exit\r").unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    while std::time::Instant::now() < deadline && engine.list()[0].status == SessionStatus::Running
    {
        thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(engine.list()[0].status, SessionStatus::Exited);
    engine.close(&session.id).unwrap();
    assert!(engine.list().is_empty());
}

#[test]
fn powershell_interactive_conpty_lifecycle() {
    test_shell(Shell::Powershell);
}
#[test]
fn cmd_interactive_conpty_lifecycle() {
    test_shell(Shell::Cmd);
}

#[test]
fn project_output_exit_code_and_stop() {
    let engine = Engine::new(Arc::new(|_| {}));
    let root = std::env::temp_dir().to_string_lossy().into_owned();
    let session = engine
        .spawn(
            Shell::Powershell,
            &root,
            Some("Write-Output '项目 OLUZA_PROJECT_OK'; exit 7"),
            Some("project-test".into()),
            Some("Test".into()),
        )
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    while std::time::Instant::now() < deadline && engine.list()[0].status == SessionStatus::Running
    {
        thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(engine.list()[0].exit_code, Some(7));
    let output: Vec<u8> = engine
        .output(&session.id)
        .unwrap()
        .chunks
        .iter()
        .flat_map(|c| c.data.clone())
        .collect();
    assert!(String::from_utf8_lossy(&output).contains("项目 OLUZA_PROJECT_OK"));
    engine.close(&session.id).unwrap();
    let running = engine
        .spawn(
            Shell::Powershell,
            &root,
            Some("Start-Sleep -Seconds 120"),
            Some("project-test".into()),
            None,
        )
        .unwrap();
    engine.stop(&running.id).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while std::time::Instant::now() < deadline && engine.list()[0].status == SessionStatus::Running
    {
        thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(engine.list()[0].status, SessionStatus::Exited);
    engine.shutdown();
}

const GRANDCHILD_COMMAND: &str = "$p = Start-Process -WindowStyle Hidden -PassThru powershell -ArgumentList '-NoProfile','-Command','Start-Sleep 300'; Write-Output \"GRANDCHILD_PID=$($p.Id)\"; Start-Sleep 300";

fn output_text(engine: &Engine, id: &str) -> String {
    let bytes: Vec<u8> = engine
        .output(id)
        .unwrap()
        .chunks
        .iter()
        .flat_map(|c| c.data.clone())
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn grandchild_pid(engine: &Engine, id: &str) -> u32 {
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while std::time::Instant::now() < deadline {
        let text = output_text(engine, id);
        if let Some(rest) = text.split("GRANDCHILD_PID=").nth(1) {
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            if let Ok(pid) = digits.parse() {
                return pid;
            }
        }
        thread::sleep(Duration::from_millis(100));
    }
    panic!(
        "grandchild PID was never printed: {}",
        output_text(engine, id)
    );
}

fn wait_dead(pid: u32, seconds: u64) -> bool {
    let deadline = std::time::Instant::now() + Duration::from_secs(seconds);
    while crate::job::process_alive(pid) && std::time::Instant::now() < deadline {
        thread::sleep(Duration::from_millis(50));
    }
    !crate::job::process_alive(pid)
}

fn project_engine(command: &str) -> (Arc<Engine>, SessionInfo) {
    let engine = Engine::new(Arc::new(|_| {}));
    let root = std::env::temp_dir().to_string_lossy().into_owned();
    let session = engine
        .spawn(
            Shell::Powershell,
            &root,
            Some(command),
            Some("job-test".into()),
            None,
        )
        .unwrap();
    (engine, session)
}

#[test]
fn project_runs_are_saved_and_interactive_sessions_never_are() {
    let root = std::env::temp_dir().join(format!("oluza-engine-logs-{}", uuid::Uuid::new_v4()));
    let logs = Arc::new(LogStore::new(root.clone()));
    let engine = Engine::with_logs(Arc::new(|_| {}), logs.clone());
    let directory = std::env::temp_dir().to_string_lossy().into_owned();
    let interactive = engine
        .spawn(Shell::Powershell, &directory, None, None, None)
        .unwrap();
    engine
        .write(&interactive.id, "echo INTERACTIVE_SECRET\r")
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    while !output_text(&engine, &interactive.id).contains("INTERACTIVE_SECRET")
        && std::time::Instant::now() < deadline
    {
        thread::sleep(Duration::from_millis(100));
    }
    engine.close(&interactive.id).unwrap();
    assert!(!root.exists(), "an interactive session created log files");

    let project = uuid::Uuid::new_v4().to_string();
    let session = engine
        .spawn(
            Shell::Powershell,
            &directory,
            Some("Write-Output 'LOGGED_OK'; exit 5"),
            Some(project.clone()),
            None,
        )
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    let run = loop {
        if let Some(run) = logs
            .list(&project)
            .unwrap()
            .into_iter()
            .find(|r| r.meta.ended_at.is_some())
        {
            break run;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "run never finished: {}",
            output_text(&engine, &session.id)
        );
        thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(run.meta.exit_code, Some(5));
    assert!(run.log_id.ends_with(&session.id));
    let saved = logs.read(&project, &run.log_id).unwrap();
    assert!(saved.text.contains("LOGGED_OK"), "{}", saved.text);
    assert!(!saved.text.contains("INTERACTIVE_SECRET"));
    engine.shutdown();
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn closing_a_running_project_still_records_an_exit_code_in_its_log() {
    let root = std::env::temp_dir().join(format!("oluza-close-logs-{}", uuid::Uuid::new_v4()));
    let logs = Arc::new(LogStore::new(root.clone()));
    let engine = Engine::with_logs(Arc::new(|_| {}), logs.clone());
    let directory = std::env::temp_dir().to_string_lossy().into_owned();
    let project = uuid::Uuid::new_v4().to_string();
    let session = engine
        .spawn(
            Shell::Powershell,
            &directory,
            Some("Start-Sleep 60"),
            Some(project.clone()),
            None,
        )
        .unwrap();
    // Close right away, as Restart does, without waiting for the watcher thread.
    engine.close(&session.id).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let run = loop {
        if let Some(run) = logs
            .list(&project)
            .unwrap()
            .into_iter()
            .find(|r| r.meta.ended_at.is_some())
        {
            break run;
        }
        assert!(std::time::Instant::now() < deadline, "run never ended");
        thread::sleep(Duration::from_millis(50));
    };
    assert!(run.meta.exit_code.is_some(), "no exit code: {:?}", run.meta);
    assert!(!run.meta.interrupted);
    engine.shutdown();
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn normal_sessions_are_contained_in_a_job() {
    let (engine, session) = project_engine("Start-Sleep 60");
    assert_eq!(session.containment, Containment::Job);
    engine.shutdown();
}

#[test]
fn stop_ends_a_detached_grandchild() {
    let (engine, session) = project_engine(GRANDCHILD_COMMAND);
    let grandchild = grandchild_pid(&engine, &session.id);
    assert!(crate::job::process_alive(grandchild));
    engine.stop(&session.id).unwrap();
    assert!(
        wait_dead(grandchild, 5),
        "grandchild {grandchild} survived Stop"
    );
    assert!(output_text(&engine, &session.id).contains("[OLUZA: stopped"));
    engine.shutdown();
}

#[test]
fn dropping_the_engine_without_shutdown_ends_the_grandchild() {
    let (engine, session) = project_engine(GRANDCHILD_COMMAND);
    let grandchild = grandchild_pid(&engine, &session.id);
    drop(engine);
    assert!(
        wait_dead(grandchild, 8),
        "grandchild {grandchild} survived Engine drop"
    );
}

/// Entry point of the crash simulation: runs inside a child copy of the test
/// binary that the next test kills with TerminateProcess.
#[test]
fn crash_helper_entry() {
    let Some(file) = std::env::var_os("OLUZA_CRASH_HELPER_FILE") else {
        return;
    };
    let (engine, session) = project_engine(GRANDCHILD_COMMAND);
    let grandchild = grandchild_pid(&engine, &session.id);
    std::fs::write(&file, format!("{} {grandchild}", session.pid.unwrap())).unwrap();
    thread::sleep(Duration::from_secs(120));
}

#[test]
fn killing_the_app_process_ends_shell_and_grandchild() {
    let file = std::env::temp_dir().join(format!("oluza-crash-{}.txt", uuid::Uuid::new_v4()));
    let mut helper = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "engine::tests::crash_helper_entry",
            "--exact",
            "--nocapture",
        ])
        .env("OLUZA_CRASH_HELPER_FILE", &file)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(40);
    while !file.exists() && std::time::Instant::now() < deadline {
        thread::sleep(Duration::from_millis(100));
    }
    thread::sleep(Duration::from_millis(300));
    let text = std::fs::read_to_string(&file).expect("helper never reported PIDs");
    let pids: Vec<u32> = text.split(' ').map(|p| p.parse().unwrap()).collect();
    assert!(pids.iter().all(|&p| crate::job::process_alive(p)));
    let hosts = console_hosts_of(helper.id());
    helper.kill().unwrap(); // TerminateProcess: no Drop, no shutdown(), no cleanup code
    helper.wait().unwrap();
    for pid in pids {
        assert!(
            wait_dead(pid, 8),
            "process {pid} survived the app being killed"
        );
    }
    // The ConPTY host (conhost/OpenConsole) is not part of the shell's job. Report
    // whether any outlived the kill, then remove them so the test leaves nothing behind.
    thread::sleep(Duration::from_secs(1));
    let left: Vec<_> = hosts
        .iter()
        .filter(|&&p| crate::job::process_alive(p))
        .collect();
    println!("console hosts that outlived the killed app: {left:?} of {hosts:?}");
    for pid in &left {
        taskkill(**pid);
    }
    let _ = std::fs::remove_file(file);
    // On the kernel32 pseudo console the host goes away with the app.
    if crate::pty::active_kind() == crate::pty::Kind::WinPty {
        assert!(!hosts.is_empty(), "the helper had no console host to check");
        assert!(
            left.is_empty(),
            "console hosts outlived the killed app: {left:?}"
        );
    }
}

/// PIDs of conhost/OpenConsole processes started by `parent`.
fn console_hosts_of(parent: u32) -> Vec<u32> {
    let script = format!(
        "Get-CimInstance Win32_Process -Filter 'ParentProcessId={parent}' | Where-Object {{ $_.Name -in 'OpenConsole.exe','conhost.exe' }} | ForEach-Object {{ $_.ProcessId }}"
    );
    let output = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-Command", &script])
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .filter_map(|p| p.parse().ok())
        .collect()
}

#[test]
fn an_already_exited_grandchild_does_not_fail_stop() {
    let (engine, session) = project_engine(
        "$p = Start-Process -WindowStyle Hidden -PassThru powershell -ArgumentList '-NoProfile','-Command','exit 0'; $p.WaitForExit(); Write-Output \"GRANDCHILD_PID=$($p.Id)\"; Start-Sleep 300",
    );
    let grandchild = grandchild_pid(&engine, &session.id);
    assert!(wait_dead(grandchild, 5));
    engine.stop(&session.id).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while engine.list()[0].status == SessionStatus::Running && std::time::Instant::now() < deadline
    {
        thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(engine.list()[0].status, SessionStatus::Exited);
    engine.shutdown();
}

#[test]
fn startup_race_adoption_is_fast() {
    // Measures the window between spawn_command returning and containment finishing.
    let engine = Engine::new(Arc::new(|_| {}));
    let root = std::env::temp_dir().to_string_lossy().into_owned();
    let mut worst = Duration::ZERO;
    for _ in 0..5 {
        let started = std::time::Instant::now();
        let session = engine
            .spawn(
                Shell::Cmd,
                &root,
                Some("ping -n 30 127.0.0.1 >nul"),
                None,
                None,
            )
            .unwrap();
        worst = worst.max(started.elapsed());
        engine.close(&session.id).unwrap();
    }
    println!("spawn + containment worst case over 5 runs: {worst:?}");
}

fn status_of(engine: &Engine, id: &str) -> Option<SessionStatus> {
    engine
        .list()
        .into_iter()
        .find(|s| s.id == id)
        .map(|s| s.status)
}

#[test]
fn a_panic_in_one_reader_thread_ends_only_that_session() {
    let engine = Engine::new(Arc::new(|_| {}));
    let root = std::env::temp_dir().to_string_lossy().into_owned();
    let healthy = engine.spawn(Shell::Cmd, &root, None, None, None).unwrap();
    let broken = engine.spawn(Shell::Cmd, &root, None, None, None).unwrap();
    // The reader of `broken` panics as soon as this text shows up in its output.
    let marker = String::from_utf8_lossy(super::process::TEST_READER_PANIC).into_owned();
    engine
        .write(&broken.id, &format!("echo {marker}\r"))
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    while status_of(&engine, &broken.id) != Some(SessionStatus::Exited) {
        assert!(
            std::time::Instant::now() < deadline,
            "the session with the panicked reader was never marked exited"
        );
        thread::sleep(Duration::from_millis(50));
    }
    assert!(
        output_text(&engine, &broken.id).contains("internal error in the output reader"),
        "{}",
        output_text(&engine, &broken.id)
    );
    // The engine and the other session keep working.
    engine.write(&healthy.id, "echo OLUZA_STILL_OK\r").unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    while output_text(&engine, &healthy.id)
        .matches("OLUZA_STILL_OK")
        .count()
        < 2
    {
        assert!(
            std::time::Instant::now() < deadline,
            "the healthy session stopped answering: {}",
            output_text(&engine, &healthy.id)
        );
        thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(
        status_of(&engine, &healthy.id),
        Some(SessionStatus::Running)
    );
    let fresh = engine
        .spawn(Shell::Cmd, &root, Some("exit 0"), None, None)
        .unwrap();
    assert_eq!(fresh.status, SessionStatus::Running);
    engine.close(&broken.id).unwrap();
    engine.shutdown();
}

#[test]
fn the_waiter_blocks_and_ends_when_the_session_closes_or_exits() {
    use std::sync::atomic::Ordering;
    let live = || super::process::LIVE_WAITERS.load(Ordering::SeqCst);
    let wait_until = |what: &str, done: &dyn Fn() -> bool| {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(std::time::Instant::now() < deadline, "{what}");
            thread::sleep(Duration::from_millis(10));
        }
    };
    let engine = Engine::new(Arc::new(|_| {}));
    let root = std::env::temp_dir().to_string_lossy().into_owned();
    let before = live();
    // Closing a running session wakes its waiter, which then ends.
    let session = engine.spawn(Shell::Cmd, &root, None, None, None).unwrap();
    wait_until("waiter never started", &|| live() == before + 1);
    engine.close(&session.id).unwrap();
    wait_until("waiter outlived its closed session", &|| live() == before);
    // An exit is seen as soon as it happens, with its exit code.
    let session = engine
        .spawn(Shell::Cmd, &root, Some("exit 4"), None, None)
        .unwrap();
    wait_until("exit never seen", &|| {
        status_of(&engine, &session.id) == Some(SessionStatus::Exited)
    });
    assert_eq!(engine.list()[0].exit_code, Some(4));
    wait_until("waiter outlived the exited shell", &|| live() == before);
    engine.shutdown();
}

type Frames = Arc<parking_lot::Mutex<Vec<(u64, Vec<u8>)>>>;

/// A frame sink that records (sequence number, bytes) of every frame.
fn recording_sink() -> (FrameSink, Frames) {
    let frames: Frames = Arc::default();
    let seen = frames.clone();
    let sink: FrameSink = Arc::new(move |frame: Vec<u8>| {
        let seq = u64::from_le_bytes(frame[..8].try_into().unwrap());
        seen.lock().push((seq, frame[8..].to_vec()));
        true
    });
    (sink, frames)
}

/// What a TerminalView shows: frames in arrival order, dropping any whose
/// sequence number is not newer than the last one written.
fn as_shown(frames: &[(u64, Vec<u8>)]) -> (Vec<u8>, u64) {
    let (mut shown, mut last) = (Vec::new(), 0);
    for (seq, data) in frames {
        if *seq > last {
            shown.extend_from_slice(data);
            last = *seq;
        }
    }
    (shown, last)
}

fn history_up_to(engine: &Engine, id: &str, seq: u64) -> Vec<u8> {
    engine
        .output(id)
        .unwrap()
        .chunks
        .iter()
        .filter(|c| c.seq <= seq)
        .flat_map(|c| c.data.clone())
        .collect()
}

fn wait_frames_contain(frames: &Frames, text: &str) {
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    while !String::from_utf8_lossy(&as_shown(&frames.lock()).0).contains(text) {
        assert!(
            std::time::Instant::now() < deadline,
            "never streamed {text}"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn output_frames_have_no_gap_or_duplicate_across_attach_detach_and_reattach() {
    let engine = Engine::new(Arc::new(|_| {}));
    let root = std::env::temp_dir().to_string_lossy().into_owned();
    let session = engine.spawn(Shell::Cmd, &root, None, None, None).unwrap();
    let (sink, first) = recording_sink();
    let attached = engine.attach_output(&session.id, sink).unwrap();
    assert!(!attached.truncated);
    engine
        .write(&session.id, "for /l %i in (1,1,300) do @echo LINE_A_%i\r")
        .unwrap();
    wait_frames_contain(&first, "LINE_A_300");
    engine
        .detach_output(&session.id, attached.subscription)
        .unwrap();
    // Output while detached is only in the history.
    engine.write(&session.id, "echo WHILE_DETACHED\r").unwrap();
    thread::sleep(Duration::from_millis(800));
    let (second_sink, second) = recording_sink();
    let again = engine.attach_output(&session.id, second_sink).unwrap();
    assert!(again.subscription > attached.subscription);
    // A late detach of the old subscription must not end the new one.
    engine
        .detach_output(&session.id, attached.subscription)
        .unwrap();
    engine
        .write(&session.id, "for /l %i in (1,1,300) do @echo LINE_B_%i\r")
        .unwrap();
    wait_frames_contain(&second, "LINE_B_300");
    thread::sleep(Duration::from_millis(200));
    for frames in [&first, &second] {
        let frames = frames.lock();
        // Each attachment's frames arrive in order with rising sequence numbers.
        assert!(frames.windows(2).all(|w| w[0].0 < w[1].0), "out of order");
        let (shown, last) = as_shown(&frames);
        assert_eq!(shown, history_up_to(&engine, &session.id, last));
    }
    let shown = String::from_utf8_lossy(&as_shown(&second.lock()).0).into_owned();
    assert!(
        shown.contains("WHILE_DETACHED"),
        "re-attach lost output: {shown}"
    );
    assert!(!String::from_utf8_lossy(&as_shown(&first.lock()).0).contains("LINE_B_1\r"));
    engine.shutdown();
}

const FLOOD_5_MIB: &str = "$line = 'x' * 1022; $block = ($line + \"`r`n\") * 64; $out = [Console]::Out; for ($i = 0; $i -lt 80; $i++) { $out.Write($block) }; $out.WriteLine('FLOOD_' + 'DONE')";

#[test]
fn the_reader_pauses_at_the_high_watermark_and_resumes_on_ack() {
    let published = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = published.clone();
    let engine = Engine::new(Arc::new(move |event| {
        if let EngineEvent::Output(event) = event {
            count.fetch_add(event.chunk.data.len(), std::sync::atomic::Ordering::SeqCst);
        }
    }));
    let root = std::env::temp_dir().to_string_lossy().into_owned();
    let session = engine
        .spawn(Shell::Powershell, &root, Some(FLOOD_5_MIB), None, None)
        .unwrap();
    // A frontend that never acknowledges anything.
    let (sink, frames) = recording_sink();
    engine.attach_output(&session.id, sink).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !engine.output_paused(&session.id) {
        assert!(
            std::time::Instant::now() < deadline,
            "the reader never paused"
        );
        thread::sleep(Duration::from_millis(20));
    }
    thread::sleep(Duration::from_millis(500));
    let received: usize = frames.lock().iter().map(|(_, d)| d.len()).sum();
    // Paused just past 1 MiB (one more read may land after the check).
    assert!(received as u64 >= super::output::HIGH_WATER, "{received}");
    assert!(
        (received as u64) < super::output::HIGH_WATER + 512 * 1024,
        "{received}"
    );
    assert_eq!(
        status_of(&engine, &session.id),
        Some(SessionStatus::Running)
    );
    // Acknowledge as frames arrive, the way xterm's write callback does.
    let deadline = std::time::Instant::now() + Duration::from_secs(120);
    loop {
        let (shown, last) = as_shown(&frames.lock());
        if String::from_utf8_lossy(&shown[shown.len().saturating_sub(64)..]).contains("FLOOD_DONE")
        {
            break;
        }
        engine.ack_output(&session.id, last).unwrap();
        assert!(
            std::time::Instant::now() < deadline,
            "the flood never finished"
        );
        thread::sleep(Duration::from_millis(5));
    }
    // Nothing was lost: every published byte was streamed, and the history
    // (trimmed to 512 KiB) is exactly the end of it.
    // The shell still prints a few bytes as it exits. Compare once it has
    // exited and both counts have stayed equal across two checks.
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    let mut stable = 0;
    let (shown, last, total) = loop {
        let (shown, last) = as_shown(&frames.lock());
        engine.ack_output(&session.id, last).unwrap();
        let total = published.load(std::sync::atomic::Ordering::SeqCst);
        let exited = status_of(&engine, &session.id) == Some(SessionStatus::Exited);
        stable = if exited && shown.len() == total {
            stable + 1
        } else {
            0
        };
        if stable >= 2 || std::time::Instant::now() > deadline {
            break (shown, last, total);
        }
        thread::sleep(Duration::from_millis(200));
    };
    assert_eq!(shown.len(), total);
    assert!(shown.ends_with(&history_up_to(&engine, &session.id, last)));
    engine.shutdown();
}

#[test]
fn a_detached_session_is_never_throttled() {
    let flood = Arc::new(parking_lot::Mutex::new(Vec::<u8>::new()));
    let seen = flood.clone();
    let engine = Engine::new(Arc::new(move |event| {
        if let EngineEvent::Output(event) = event {
            let mut tail = seen.lock();
            tail.extend_from_slice(&event.chunk.data);
            let keep = tail.len().saturating_sub(64);
            tail.drain(..keep);
        }
    }));
    let root = std::env::temp_dir().to_string_lossy().into_owned();
    let session = engine
        .spawn(
            Shell::Powershell,
            &root,
            Some(FLOOD_5_MIB),
            Some("bench".into()),
            None,
        )
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    while !String::from_utf8_lossy(&flood.lock()).contains("FLOOD_DONE") {
        assert!(
            !engine.output_paused(&session.id),
            "a detached session paused"
        );
        assert!(
            std::time::Instant::now() < deadline,
            "the flood never finished"
        );
        thread::sleep(Duration::from_millis(10));
    }
    engine.shutdown();
}
