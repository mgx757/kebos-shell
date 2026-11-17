use super::shells::{self, Launch};
use super::*;
use crate::{
    error::ErrorCode,
    models::{Containment, SessionStatus},
    shell_detect::Detected,
};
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
    while crate::platform::process_alive(pid) && std::time::Instant::now() < deadline {
        thread::sleep(Duration::from_millis(50));
    }
    !crate::platform::process_alive(pid)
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
    assert!(crate::platform::process_alive(grandchild));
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
    assert!(pids.iter().all(|&p| crate::platform::process_alive(p)));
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
        .filter(|&&p| crate::platform::process_alive(p))
        .collect();
    println!("console hosts that outlived the killed app: {left:?} of {hosts:?}");
    for pid in &left {
        crate::platform::kill_tree(**pid);
    }
    let _ = std::fs::remove_file(file);
    // On the kernel32 pseudo console the host goes away with the app.
    assert!(!hosts.is_empty(), "the helper had no console host to check");
    assert!(
        left.is_empty(),
        "console hosts outlived the killed app: {left:?}"
    );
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

fn launch_for<'a>(detected: &'a Detected) -> Launch<'a> {
    Launch {
        directory: Path::new(r"C:\work dir"),
        session: "session-id",
        detected,
        elevated: false,
    }
}

/// A machine with every shell, for the tests that only look at command lines.
fn every_shell() -> Detected {
    struct Everything;
    impl crate::platform::ShellCatalog for Everything {
        fn env(&self, name: &str) -> Option<std::ffi::OsString> {
            (name == "ProgramFiles").then(|| r"C:\PF".into())
        }
        fn machine_program_files(&self) -> Option<std::path::PathBuf> {
            None
        }
        fn is_file(&self, _: &Path) -> bool {
            true
        }
        fn subfolders(&self, path: &Path) -> Vec<std::path::PathBuf> {
            vec![path.join("7")]
        }
        fn git_install_path(&self) -> Option<std::path::PathBuf> {
            Some(r"C:\Program Files\Git".into())
        }
        fn wsl_distributions(&self) -> Vec<String> {
            vec!["Ubuntu".into()]
        }
    }
    Detected::scan(&Everything, false)
}

fn command_for(
    shell: &Shell,
    command: Option<&str>,
    load_profile: bool,
) -> crate::platform::ShellCommand {
    let detected = every_shell();
    shells::shell_command(
        shell,
        command,
        &LaunchOptions {
            load_profile,
            ..LaunchOptions::default()
        },
        &launch_for(&detected),
    )
    .unwrap()
}

/// The profile switch is exactly the -NoProfile flag, in both directions.
#[test]
fn powershell_and_pwsh_load_a_profile_only_when_asked() {
    for shell in [Shell::Powershell, Shell::Pwsh] {
        let flag = |load| {
            command_for(&shell, None, load)
                .args
                .contains(&"-NoProfile".to_string())
        };
        assert!(flag(false));
        assert!(!flag(true));
    }
}

/// The colour only goes into interactive sessions that ask for it, and cmd's
/// prompt keeps a prompt the user set.
#[test]
fn the_prompt_is_coloured_only_when_asked() {
    let detected = every_shell();
    let with = |shell: &Shell, coloured_prompt: bool| {
        let options = LaunchOptions {
            coloured_prompt,
            ..LaunchOptions::default()
        };
        shells::shell_command(shell, None, &options, &launch_for(&detected)).unwrap()
    };
    for shell in [Shell::Powershell, Shell::Pwsh] {
        assert!(with(&shell, true)
            .args
            .join(" ")
            .contains("OLUZA_PROMPT_COLOUR"));
        assert!(!with(&shell, false)
            .args
            .join(" ")
            .contains("OLUZA_PROMPT_COLOUR"));
    }
    // The colour reaches PowerShell as a validated variable and cmd as truecolour.
    let coloured = |colour: &str, shell: &Shell| {
        let options = LaunchOptions {
            coloured_prompt: true,
            prompt_colour: colour.into(),
            ..LaunchOptions::default()
        };
        shells::shell_command(shell, None, &options, &launch_for(&every_shell())).unwrap()
    };
    let ps = coloured("#10ab20", &Shell::Powershell);
    assert!(ps
        .env
        .contains(&("OLUZA_PROMPT_COLOUR".into(), "#10ab20".into())));
    let bad = coloured("#10ab2;calc", &Shell::Powershell);
    assert!(!bad
        .env
        .iter()
        .any(|(name, _)| name == "OLUZA_PROMPT_COLOUR"));
    if std::env::var_os("PROMPT").is_none() {
        let cmd = coloured("#10ab20", &Shell::Cmd);
        assert!(cmd
            .env
            .iter()
            .any(|(n, v)| n == "PROMPT" && v.contains("$E[38;2;16;171;32m$P")));
        let bad = coloured("#zzzzzz", &Shell::Cmd);
        assert!(bad
            .env
            .iter()
            .any(|(n, v)| n == "PROMPT" && v.contains("$E[93m$P")));
    }
    let prompt = |coloured| {
        with(&Shell::Cmd, coloured)
            .env
            .into_iter()
            .find(|(name, _)| name == "PROMPT")
            .map(|(_, value)| value)
            .unwrap()
    };
    assert!(!prompt(false).contains("[93m"));
    if std::env::var_os("PROMPT").is_none() {
        assert!(prompt(true).contains("$E[93m$P$E[0m$G"));
    }
    assert!(!with(&Shell::GitBash, true).args.join(" ").contains("[93m"));
}

#[test]
fn pwsh_uses_the_same_arguments_as_powershell() {
    for command in [None, Some("Write-Output hi")] {
        assert_eq!(
            command_for(&Shell::Pwsh, command, false).args,
            command_for(&Shell::Powershell, command, false).args
        );
    }
    assert_eq!(
        command_for(&Shell::Pwsh, None, false).program,
        Path::new(r"C:\PF\PowerShell\7\pwsh.exe")
    );
}

/// Interactive sessions load the fixed scripts by path; project runs never do.
#[test]
fn the_integration_is_loaded_by_path_in_interactive_sessions_only() {
    let detected = every_shell();
    let integration = Arc::new(Integration {
        power_shell: r"C:\Users\O'Neil\oluza.ps1".into(),
        bash: r"C:\Users\O'Neil\oluza.bash".into(),
    });
    let options = LaunchOptions {
        integration: Some(integration),
        ..LaunchOptions::default()
    };
    let with = |shell: &Shell, command: Option<&str>| {
        shells::shell_command(shell, command, &options, &launch_for(&detected)).unwrap()
    };
    let env = |command: &crate::platform::ShellCommand, name: &str| {
        command
            .env
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
    };
    let power_shell = with(&Shell::Powershell, None).args.join(" ");
    assert!(
        power_shell.ends_with(r"; . 'C:\Users\O''Neil\oluza.ps1'"),
        "{power_shell}"
    );
    let bash = with(&Shell::GitBash, None).args;
    assert_eq!(bash, ["--rcfile", "C:/Users/O'Neil/oluza.bash", "-i"]);
    let cmd = env(&with(&Shell::Cmd, None), "PROMPT").unwrap();
    assert!(cmd.starts_with(r"$E]133;D$E\$E]133;A$E\$E]9;9;"), "{cmd}");
    assert!(cmd.ends_with(r"$E]133;B$E\"), "{cmd}");
    let wsl = with(&Shell::Wsl("Ubuntu".into()), None);
    assert_eq!(wsl.args[4..7], ["--exec", "sh", "-c"]);
    assert_eq!(
        env(&wsl, "OLUZA_BASH_RC").as_deref(),
        Some(r"C:\Users\O'Neil\oluza.bash")
    );
    assert!(env(&wsl, "WSLENV").unwrap().ends_with(":OLUZA_BASH_RC/p"));
    for shell in [
        Shell::Powershell,
        Shell::GitBash,
        Shell::Cmd,
        Shell::Wsl("Ubuntu".into()),
    ] {
        let run = with(&shell, Some("echo hi"));
        let line = format!("{} {:?} {:?}", run.args.join(" "), run.verbatim, run.env);
        assert!(!line.contains("oluza.") && !line.contains("133"), "{line}");
    }
}

/// An elevated shell runs no file the unelevated user can write: no profile,
/// and the PowerShell integration as fixed text instead of by path.
#[test]
fn an_elevated_shell_reads_no_user_writable_file() {
    let detected = every_shell();
    let integration = Arc::new(Integration {
        power_shell: r"C:\Users\O'Neil\oluza.ps1".into(),
        bash: r"C:\Users\O'Neil\oluza.bash".into(),
    });
    let options = LaunchOptions {
        load_profile: true,
        integration: Some(integration),
        ..LaunchOptions::default()
    };
    let elevated = Launch {
        elevated: true,
        ..launch_for(&detected)
    };
    let with = |shell: &Shell, command: Option<&str>| {
        shells::shell_command(shell, command, &options, &elevated).unwrap()
    };
    for shell in [Shell::Powershell, Shell::Pwsh] {
        for command in [None, Some("echo hi")] {
            let run = with(&shell, command);
            assert!(run.args.contains(&"-NoProfile".to_string()), "{shell:?}");
            let line = format!("{} {:?} {:?}", run.args.join(" "), run.verbatim, run.env);
            assert!(
                !line.contains("oluza.ps1'") && !line.contains("O''Neil"),
                "{line}"
            );
        }
        let interactive = with(&shell, None).args.join(" ");
        assert!(
            interactive.contains("; . ([scriptblock]::Create('# OLUZA Shell integration"),
            "{interactive}"
        );
        assert!(interactive.contains("$global:oluzaIntegration = $true"));
        // Well within the 32,767-character command line.
        assert!(interactive.len() < 8_000, "{}", interactive.len());
    }
    // bash reads its rc file by path only, so it goes without.
    assert_eq!(with(&Shell::GitBash, None).args, ["--login", "-i"]);
    let wsl = with(&Shell::Wsl("Ubuntu".into()), None);
    let line = format!("{} {:?}", wsl.args.join(" "), wsl.env);
    assert!(
        !line.contains("oluza.bash") && !line.contains("OLUZA_BASH_RC"),
        "{line}"
    );
    // The inline script really loads: Windows PowerShell runs the same
    // arguments, with a check in place of the interactive prompt.
    let folder = std::env::temp_dir();
    let here = Launch {
        directory: &folder,
        ..elevated
    };
    let run = shells::shell_command(&Shell::Powershell, None, &options, &here).unwrap();
    let mut args: Vec<String> = run.args.into_iter().filter(|a| a != "-NoExit").collect();
    if let Some(last) = args.last_mut() {
        last.push_str("; if ($global:oluzaIntegration -and ((Get-Command prompt).Definition -match '133;B')) { 'INLINE OK' }");
    }
    let output = std::process::Command::new(&run.program)
        .args(&args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        text.contains("INLINE OK"),
        "{text} {}",
        String::from_utf8_lossy(&output.stderr)
    );
    // cmd's marks are in its prompt text, not a file: they stay.
    let cmd = with(&Shell::Cmd, None);
    assert!(cmd
        .env
        .iter()
        .any(|(name, value)| name == "PROMPT" && value.contains("133;B")));
}

#[test]
fn git_bash_starts_where_it_was_asked_to_and_quotes_its_command() {
    let interactive = command_for(&Shell::GitBash, None, false);
    assert_eq!(
        interactive.program,
        Path::new(r"C:\Program Files\Git\bin\bash.exe")
    );
    assert_eq!(interactive.args, ["--login", "-i"]);
    assert!(interactive
        .env
        .contains(&("CHERE_INVOKING".into(), "1".into())));
    let text = r#"echo "a b" $HOME 'c' && ls \"#;
    let project = command_for(&Shell::GitBash, Some(text), false);
    let parsed = crate::platform::windows::pty::parse_command_line(
        &crate::platform::windows::command_line::command_line(&project),
    );
    assert_eq!(&parsed[1..], ["--login", "-c", text]);
}

#[test]
fn wsl_names_its_distribution_and_quotes_for_posix_after_the_separator() {
    let wsl = Shell::Wsl("Ubuntu".into());
    let interactive = command_for(&wsl, None, false);
    assert!(interactive.program.ends_with("wsl.exe"));
    assert_eq!(interactive.args, ["-d", "Ubuntu", "--cd", r"C:\work dir"]);
    assert_eq!(interactive.verbatim, None);
    assert_eq!(
        crate::platform::windows::command_line::command_line(&interactive)
            .rsplit_once(".exe ")
            .unwrap()
            .1,
        r#"-d Ubuntu --cd "C:\work dir""#
    );
    let project = command_for(&wsl, Some(r#"echo "$HOME" 'it''s'"#), false);
    assert_eq!(
        project.verbatim.as_deref(),
        Some(r#"-- bash -lc 'echo "$HOME" '\''it'\'''\''s'\'''"#)
    );
    assert!(project
        .env
        .contains(&("OLUZA_SESSION".into(), "session-id".into())));
    let shared = &project.env.iter().find(|(n, _)| n == "WSLENV").unwrap().1;
    assert!(
        shared.split(':').any(|name| name == "OLUZA_SESSION"),
        "{shared}"
    );
}

#[test]
fn a_missing_shell_is_a_shell_unavailable_error_with_its_name() {
    let engine = Engine::new(Arc::new(|_| {}));
    let root = std::env::temp_dir().to_string_lossy().into_owned();
    let shell = Shell::Wsl("OluzaNoSuchDistribution".into());
    let error = engine.spawn(shell, &root, None, None, None).unwrap_err();
    assert_eq!(error.code, ErrorCode::ShellUnavailable);
    assert_eq!(error.message, "OluzaNoSuchDistribution is not installed.");
    assert!(engine.list().is_empty());
}

/// The only distribution these tests may start. Never iterate the installed
/// list here: on the test machine it holds podman-machine-default, too.
const WSL_TEST_DISTRIBUTION: &str = "Ubuntu";

/// Whether the shell can be tested here; a skip is printed for the record.
fn installed(engine: &Engine, shell: &Shell) -> bool {
    let found = engine.shells().current().program(shell).is_some();
    if !found {
        println!("SKIPPED: {} is not installed", shell.id());
    }
    found
}

fn wait_output(engine: &Engine, id: &str, text: &str, seconds: u64) -> String {
    let deadline = std::time::Instant::now() + Duration::from_secs(seconds);
    loop {
        let seen = output_text(engine, id);
        if seen.contains(text) {
            return seen;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "never saw {text:?} in {seen:?}"
        );
        thread::sleep(Duration::from_millis(50));
    }
}

fn wait_exited(engine: &Engine, id: &str, seconds: u64) -> Option<u32> {
    let deadline = std::time::Instant::now() + Duration::from_secs(seconds);
    loop {
        if let Some(session) = engine
            .list()
            .into_iter()
            .find(|s| s.id == id && s.status == SessionStatus::Exited)
        {
            return session.exit_code;
        }
        assert!(std::time::Instant::now() < deadline, "session never exited");
        thread::sleep(Duration::from_millis(50));
    }
}

/// A folder with a space, an interactive line and a project run with an exit code.
fn round_trip(shell: Shell, project: &str, expected: &[&str]) {
    let engine = Engine::new(Arc::new(|_| {}));
    if !installed(&engine, &shell) {
        return;
    }
    let root = std::env::temp_dir().join(format!("oluza round {}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let directory = root.to_string_lossy().into_owned();
    let session = engine
        .spawn(shell.clone(), &directory, None, None, None)
        .unwrap();
    assert_eq!(session.name, format!("{} 01", shell.label()));
    engine.write(&session.id, "echo ROUND_$((40+2))\r").unwrap();
    wait_output(&engine, &session.id, "ROUND_42", 60);
    engine.close(&session.id).unwrap();

    let run = engine
        .spawn(shell, &directory, Some(project), Some("round".into()), None)
        .unwrap();
    assert_eq!(wait_exited(&engine, &run.id, 60), Some(3));
    let seen = wait_output(&engine, &run.id, expected[0], 10);
    for text in expected {
        assert!(seen.contains(text), "{text:?} not in {seen:?}");
    }
    engine.shutdown();
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn pwsh_round_trip() {
    let engine = Engine::new(Arc::new(|_| {}));
    if !installed(&engine, &Shell::Pwsh) {
        return;
    }
    let root = std::env::temp_dir().to_string_lossy().into_owned();
    let session = engine.spawn(Shell::Pwsh, &root, None, None, None).unwrap();
    engine.write(&session.id, "echo ROUND_$(40+2)\r").unwrap();
    wait_output(&engine, &session.id, "ROUND_42", 30);
    engine.shutdown();
}

#[test]
fn git_bash_round_trip() {
    round_trip(
        Shell::GitBash,
        r#"echo "SUM=$((40+2))"; echo '$HOME "q" a&b|c'; pwd; exit 3"#,
        &["SUM=42", r#"$HOME "q" a&b|c"#, "oluza round"],
    );
}

#[test]
fn wsl_round_trip() {
    round_trip(
        Shell::Wsl(WSL_TEST_DISTRIBUTION.into()),
        r#"echo "SUM=$((40+2))"; echo '$HOME "q" a&b|c'; pwd; exit 3"#,
        &["SUM=42", r#"$HOME "q" a&b|c"#, "oluza round"],
    );
}

/// What is running in the distribution, from a process outside the session.
fn linux_processes(distribution: &str) -> String {
    use std::{
        io::Write,
        os::windows::process::CommandExt,
        process::{Command, Stdio},
    };
    let mut child = Command::new(crate::platform::system_program("wsl.exe"))
        .args(["-d", distribution, "--exec", "sh", "-s"])
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"ps -eo args\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Stop ends what ending wsl.exe would leave behind: a plain background job, one
/// in its own session, and one that ignores TERM and needs the KILL after 3 s.
#[test]
fn stopping_a_wsl_project_ends_its_linux_processes() {
    let shell = Shell::Wsl(WSL_TEST_DISTRIBUTION.into());
    let engine = Engine::new(Arc::new(|_| {}));
    if !installed(&engine, &shell) {
        return;
    }
    let token = 3000 + (uuid::Uuid::new_v4().as_u128() % 5000) as u32;
    let sleeps: Vec<String> = (0..3).map(|n| format!("sleep {}", token + n)).collect();
    let command = format!(
        "{} &\nsetsid {} &\n(trap '' TERM HUP; {}) &\necho READY\nwait",
        sleeps[0], sleeps[1], sleeps[2]
    );
    let root = std::env::temp_dir().to_string_lossy().into_owned();
    let session = engine
        .spawn(shell, &root, Some(&command), Some("wsl-stop".into()), None)
        .unwrap();
    assert_eq!(session.containment, Containment::WslBestEffort);
    wait_output(&engine, &session.id, "READY", 60);
    thread::sleep(Duration::from_millis(500));
    let before = linux_processes(WSL_TEST_DISTRIBUTION);
    for sleep in &sleeps {
        assert!(before.contains(sleep), "{sleep} not running: {before}");
    }
    let started = std::time::Instant::now();
    engine.stop(&session.id).unwrap();
    let took = started.elapsed();
    println!("wsl stop took {took:?}");
    assert!(
        took >= Duration::from_millis(2500),
        "no wait for the KILL: {took:?}"
    );
    let after = linux_processes(WSL_TEST_DISTRIBUTION);
    for sleep in &sleeps {
        assert!(!after.contains(sleep), "{sleep} survived Stop: {after}");
    }
    engine.shutdown();
}

/// An interactive shell ignores TERM, so it has to go with its terminal, not wait
/// for the KILL; `sleep &` is what the shell leaves behind.
#[test]
fn closing_an_interactive_wsl_session_ends_a_background_sleep() {
    let shell = Shell::Wsl(WSL_TEST_DISTRIBUTION.into());
    let engine = Engine::new(Arc::new(|_| {}));
    if !installed(&engine, &shell) {
        return;
    }
    let token = 8000 + (uuid::Uuid::new_v4().as_u128() % 900) as u32;
    let root = std::env::temp_dir().to_string_lossy().into_owned();
    let session = engine.spawn(shell, &root, None, None, None).unwrap();
    engine
        .write(&session.id, &format!("sleep {token} &\recho BG_$((1+1))\r"))
        .unwrap();
    wait_output(&engine, &session.id, "BG_2", 60);
    let started = std::time::Instant::now();
    engine.close(&session.id).unwrap();
    println!("wsl close took {:?}", started.elapsed());
    let after = linux_processes(WSL_TEST_DISTRIBUTION);
    assert!(!after.contains(&format!("sleep {token}")), "{after}");
    engine.shutdown();
}

/// The app's own variables win over a project's, however they got there.
#[test]
fn a_project_cannot_override_the_shell_environment() {
    let engine = Engine::new(Arc::new(|_| {}));
    let root = std::env::temp_dir().to_string_lossy().into_owned();
    let options = LaunchOptions {
        env: vec![
            ("term".into(), "dumb".into()),
            ("OLUZA_SHELL".into(), "0".into()),
            ("OLUZA_TEST_VAR".into(), "it works".into()),
        ],
        ..LaunchOptions::default()
    };
    let session = engine
        .spawn_with(
            Shell::Cmd,
            &root,
            Some("echo [%TERM%] [%OLUZA_SHELL%] [%OLUZA_TEST_VAR%]"),
            Some("env".into()),
            None,
            &options,
        )
        .unwrap();
    wait_exited(&engine, &session.id, 20);
    wait_output(&engine, &session.id, "[xterm-256color] [1] [it works]", 10);
    engine.shutdown();
}

/// Project variables reach Linux through WSLENV, next to what was already shared.
#[test]
fn wsl_project_variables_reach_the_distribution() {
    let shell = Shell::Wsl(WSL_TEST_DISTRIBUTION.into());
    let engine = Engine::new(Arc::new(|_| {}));
    if !installed(&engine, &shell) {
        return;
    }
    let options = LaunchOptions {
        env: vec![("OLUZA_TEST_VAR".into(), "from windows".into())],
        ..LaunchOptions::default()
    };
    let root = std::env::temp_dir().to_string_lossy().into_owned();
    let session = engine
        .spawn_with(
            shell.clone(),
            &root,
            Some(r#"echo "GOT=[$OLUZA_TEST_VAR]""#),
            Some("wslenv".into()),
            None,
            &options,
        )
        .unwrap();
    wait_exited(&engine, &session.id, 60);
    wait_output(&engine, &session.id, "GOT=[from windows]", 10);
    engine.shutdown();
    let detected = every_shell();
    let merged = shells::shell_command(
        &shell,
        None,
        &LaunchOptions {
            env: vec![
                ("WSLENV".into(), "EXISTING/p".into()),
                ("API_KEY".into(), "x".into()),
            ],
            ..LaunchOptions::default()
        },
        &launch_for(&detected),
    )
    .unwrap();
    let shared: Vec<_> = merged.env.iter().filter(|(n, _)| n == "WSLENV").collect();
    assert_eq!(shared.len(), 1);
    assert_eq!(shared[0].1, "EXISTING/p:API_KEY:OLUZA_SESSION");
}

fn cwd_of(engine: &Engine, id: &str) -> Option<String> {
    engine
        .list()
        .into_iter()
        .find(|s| s.id == id)
        .and_then(|s| s.cwd)
}

fn wait_cwd(engine: &Engine, id: &str, expected: &str) {
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        let seen = cwd_of(engine, id);
        if seen.as_deref() == Some(expected) {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "cwd stayed {seen:?}, wanted {expected:?}"
        );
        thread::sleep(Duration::from_millis(50));
    }
}

/// Every shell that reports its folder does so at its first prompt and after a
/// `cd`, on the real pseudo console. The folder has a space and non-ASCII text.
fn cwd_is_tracked(shell: Shell, change: &str) {
    let engine = Engine::new(Arc::new(|_| {}));
    if !installed(&engine, &shell) {
        return;
    }
    let root = std::env::temp_dir().join(format!("oluza cwd {}", uuid::Uuid::new_v4()));
    let inner = root.join("deeper 项目");
    std::fs::create_dir_all(&inner).unwrap();
    let start = root.to_string_lossy().into_owned();
    let session = engine.spawn(shell, &start, None, None, None).unwrap();
    wait_cwd(&engine, &session.id, &start);
    // Past the interval, so this report is not simply the one that waits.
    thread::sleep(Duration::from_millis(600));
    engine.write(&session.id, change).unwrap();
    wait_cwd(&engine, &session.id, &inner.to_string_lossy());
    engine.shutdown();
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn powershell_reports_its_folder() {
    cwd_is_tracked(Shell::Powershell, "cd 'deeper 项目'\r");
}

#[test]
fn pwsh_reports_its_folder() {
    cwd_is_tracked(Shell::Pwsh, "cd 'deeper 项目'\r");
}

#[test]
fn cmd_reports_its_folder() {
    cwd_is_tracked(Shell::Cmd, "cd \"deeper 项目\"\r");
}

#[test]
fn git_bash_reports_its_folder() {
    cwd_is_tracked(Shell::GitBash, "cd 'deeper 项目'\r");
}

/// Reports closer together than the interval still end on the last one.
#[test]
fn the_last_folder_of_a_burst_is_applied_without_further_output() {
    let changes = Arc::new(AtomicUsize::new(0));
    let counted = changes.clone();
    let engine = Engine::new(Arc::new(move |event| {
        if let EngineEvent::Changed(session) = event {
            if session.cwd.is_some() {
                counted.fetch_add(1, Ordering::SeqCst);
            }
        }
    }));
    let root = std::env::temp_dir().to_string_lossy().into_owned();
    let session = engine.spawn(Shell::Cmd, &root, None, None, None).unwrap();
    wait_cwd(&engine, &session.id, root.trim_end_matches('\\'));
    thread::sleep(Duration::from_millis(600));
    changes.store(0, Ordering::SeqCst);
    let burst: String = (0..20)
        .map(|n| format!("echo \x1b]9;9;C:\\burst{n}\x07\r"))
        .collect::<Vec<_>>()
        .concat();
    let process = engine.process(&session.id).unwrap();
    let sink = engine.sink.clone();
    for line in burst.split('\r') {
        process.publish(&sink, line.as_bytes());
    }
    wait_cwd(&engine, &session.id, r"C:\burst19");
    assert!(
        changes.load(Ordering::SeqCst) <= 3,
        "{} changes for 20 reports",
        changes.load(Ordering::SeqCst)
    );
    engine.shutdown();
}

#[test]
fn sessions_can_be_renamed_within_the_limits() {
    let names = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let seen = names.clone();
    let engine = Engine::new(Arc::new(move |event| {
        if let EngineEvent::Changed(session) = event {
            seen.lock().push(session.name);
        }
    }));
    let root = std::env::temp_dir().to_string_lossy().into_owned();
    let session = engine.spawn(Shell::Cmd, &root, None, None, None).unwrap();
    assert_eq!(
        engine.rename(&session.id, "  Build 项目  ").unwrap().name,
        "Build 项目"
    );
    assert_eq!(engine.list()[0].name, "Build 项目");
    assert_eq!(names.lock().last().unwrap(), "Build 项目");
    assert_eq!(
        engine
            .rename(&session.id, &"项".repeat(60))
            .unwrap()
            .name
            .chars()
            .count(),
        60
    );
    for name in [String::new(), "   ".into(), "x".repeat(61), "a\nb".into()] {
        let error = engine.rename(&session.id, &name).unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidInput, "{name:?}");
    }
    assert_eq!(
        engine.rename("no-such-session", "x").unwrap_err().code,
        ErrorCode::NotFound
    );
    engine.shutdown();
}

/// An engine that records command states, and options with the integration on.
fn command_engine() -> (
    Arc<Engine>,
    Arc<parking_lot::Mutex<Vec<CommandState>>>,
    LaunchOptions,
    std::path::PathBuf,
) {
    let states = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let seen = states.clone();
    let engine = Engine::new(Arc::new(move |event| {
        if let EngineEvent::Command(event) = event {
            seen.lock().push(event.state);
        }
    }));
    let folder = std::env::temp_dir().join(format!("oluza-integration {}", uuid::Uuid::new_v4()));
    let options = LaunchOptions {
        integration: Some(Arc::new(Integration::install(&folder).unwrap())),
        ..LaunchOptions::default()
    };
    (engine, states, options, folder)
}

fn wait_states(
    states: &parking_lot::Mutex<Vec<CommandState>>,
    expected: &[CommandState],
    seconds: u64,
) {
    let deadline = std::time::Instant::now() + Duration::from_secs(seconds);
    loop {
        let seen = states.lock().clone();
        if seen == expected {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline && seen.len() <= expected.len(),
            "states were {seen:?}, wanted {expected:?}"
        );
        thread::sleep(Duration::from_millis(50));
    }
}

/// Lets the read-only scripts be deleted.
fn remove_integration(folder: &Path) {
    for file in ["oluza.ps1", "oluza.bash"] {
        let path = folder.join(file);
        let _ = std::process::Command::new("attrib")
            .arg("-R")
            .arg(&path)
            .status();
    }
    let _ = std::fs::remove_dir_all(folder);
}

/// Runs `commands` one after another in an integrated session and checks the
/// states they lead to.
fn command_states_are_reported(shell: Shell, commands: &[(&str, &[CommandState])]) {
    let (engine, states, options, folder) = command_engine();
    if !installed(&engine, &shell) {
        return;
    }
    let root = std::env::temp_dir().to_string_lossy().into_owned();
    let session = engine
        .spawn_with(shell, &root, None, None, None, &options)
        .unwrap();
    wait_output(&engine, &session.id, "\x1b]133;B", 30);
    let mut expected = Vec::new();
    for (command, then) in commands {
        // The previous prompt is drawn before the next command is typed.
        let prompts = output_text(&engine, &session.id).matches("133;B").count();
        // A command with a gate holds until the test has seen it running, so
        // no timing is guessed; the gate opens on the Running event.
        // The name is short and relative to the session's folder, so the typed
        // line stays on one row.
        let name = format!("g{}", &uuid::Uuid::new_v4().simple().to_string()[..6]);
        let gate = std::path::Path::new(&root).join(&name);
        let typed = command.replace("{GATE}", &name);
        engine.write(&session.id, &typed).unwrap();
        if command.contains("{GATE}") {
            let mut running = expected.clone();
            running.push(RUN);
            wait_states(&states, &running, 30);
            // Only a lower bound: a command that ends sooner is "too short to
            // show", so the gate stays shut at least that long.
            thread::sleep(super::command::SHOWN_AFTER + Duration::from_millis(300));
            std::fs::write(&gate, "").unwrap();
        }
        expected.extend_from_slice(then);
        wait_states(&states, &expected, 30);
        let _ = std::fs::remove_file(&gate);
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while output_text(&engine, &session.id).matches("133;B").count() <= prompts {
            assert!(
                std::time::Instant::now() < deadline,
                "no prompt after {command:?}"
            );
            thread::sleep(Duration::from_millis(50));
        }
    }
    engine.shutdown();
    remove_integration(&folder);
}

const RUN: CommandState = CommandState::Running;

/// OSC 9, OSC 777 and a BEL during a command get through the pseudo console
/// and become attention requests; one session each, as each is rate-limited.
#[test]
fn powershell_attention_requests_pass_through_the_console() {
    use super::AttentionKind;
    let events = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let seen = events.clone();
    let engine = Engine::new(Arc::new(move |event| {
        if let EngineEvent::Attention(event) = event {
            seen.lock().push((event.id, event.kind, event.text));
        }
    }));
    if !installed(&engine, &Shell::Powershell) {
        return;
    }
    let folder = std::env::temp_dir().join(format!("oluza-integration {}", uuid::Uuid::new_v4()));
    let options = LaunchOptions {
        integration: Some(Arc::new(Integration::install(&folder).unwrap())),
        ..LaunchOptions::default()
    };
    let root = std::env::temp_dir().to_string_lossy().into_owned();
    let cases = [
        (
            "Write-Host -NoNewline \"$([char]27)]9;Claude needs your permission to use Bash$([char]7)\"\r",
            AttentionKind::Attention,
            "Claude needs your permission to use Bash",
        ),
        (
            "Write-Host -NoNewline \"$([char]27)]777;notify;Codex;Turn complete$([char]7)\"\r",
            AttentionKind::Done,
            "Codex: Turn complete",
        ),
        (
            "Write-Host -NoNewline \"$([char]7)\"; Start-Sleep 1\r",
            AttentionKind::Attention,
            "",
        ),
    ];
    let sessions: Vec<_> = cases
        .iter()
        .map(|_| {
            engine
                .spawn_with(Shell::Powershell, &root, None, None, None, &options)
                .unwrap()
        })
        .collect();
    for (session, (command, _, _)) in sessions.iter().zip(&cases) {
        wait_output(&engine, &session.id, "\x1b]133;B", 30);
        engine.write(&session.id, command).unwrap();
    }
    let expected: Vec<_> = sessions
        .iter()
        .zip(&cases)
        .map(|(s, (_, kind, text))| (s.id.clone(), *kind, text.to_string()))
        .collect();
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        let seen = events.lock().clone();
        if expected.iter().all(|e| seen.contains(e)) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "events were {seen:?}, wanted {expected:?}"
        );
        thread::sleep(Duration::from_millis(50));
    }
    // The prompt's own redraws never ring.
    assert_eq!(events.lock().len(), expected.len());
    engine.shutdown();
    remove_integration(&folder);
}

fn power_shell_command_states(shell: Shell) {
    command_states_are_reported(
        shell,
        &[
            (
                "while(!(Test-Path {GATE})){sleep -m 50}\r",
                &[RUN, CommandState::Success { code: Some(0) }],
            ),
            (
                "while(!(Test-Path {GATE})){sleep -m 50}; cmd /c exit 3\r",
                &[RUN, CommandState::Failed { code: 3 }],
            ),
            (
                "while(!(Test-Path {GATE})){sleep -m 50}; Get-Item C:\\no-such-oluza-file\r",
                &[RUN, CommandState::Failed { code: 1 }],
            ),
            ("cmd /c exit 3\r", &[RUN, CommandState::Idle]),
            // An empty line is not a command.
            ("\r", &[]),
        ],
    );
}

#[test]
fn powershell_reports_command_states() {
    power_shell_command_states(Shell::Powershell);
}

#[test]
fn pwsh_reports_command_states() {
    power_shell_command_states(Shell::Pwsh);
}

#[test]
fn cmd_reports_command_states_without_exit_codes() {
    command_states_are_reported(
        Shell::Cmd,
        &[(
            "ping -n 2 127.0.0.1 >nul\r",
            &[RUN, CommandState::Success { code: None }],
        )],
    );
}

#[test]
fn git_bash_reports_command_states() {
    command_states_are_reported(
        Shell::GitBash,
        &[
            ("sleep 1\r", &[RUN, CommandState::Success { code: Some(0) }]),
            (
                "sleep 1; (exit 4)\r",
                &[RUN, CommandState::Failed { code: 4 }],
            ),
        ],
    );
}

#[test]
fn wsl_bash_reports_command_states() {
    command_states_are_reported(
        Shell::Wsl("Ubuntu".into()),
        &[(
            "sleep 1; (exit 4)\r",
            &[RUN, CommandState::Failed { code: 4 }],
        )],
    );
}

/// Output without escape sequences, as the screen shows it.
fn visible(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('[') => {
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
            Some(']') => {
                while let Some(c) = chars.next() {
                    if c == '\x07' || (c == '\x1b' && chars.next_if_eq(&'\\').is_some()) {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The integration adds marks only: the prompt reads exactly as before.
#[test]
fn the_power_shell_prompt_text_is_unchanged() {
    let (engine, _, options, folder) = command_engine();
    let root = std::env::temp_dir().to_string_lossy().into_owned();
    let prompt = format!("PS {}> ", root.trim_end_matches('\\'));
    let plain = engine
        .spawn_with(
            Shell::Powershell,
            &root,
            None,
            None,
            None,
            &LaunchOptions::default(),
        )
        .unwrap();
    let marked = engine
        .spawn_with(Shell::Powershell, &root, None, None, None, &options)
        .unwrap();
    wait_output(&engine, &marked.id, "\x1b]133;B", 30);
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !visible(&output_text(&engine, &plain.id)).contains(&prompt) {
        assert!(std::time::Instant::now() < deadline, "no plain prompt");
        thread::sleep(Duration::from_millis(50));
    }
    let raw = output_text(&engine, &marked.id);
    let start = raw.rfind("\x1b]133;A\x07").unwrap() + "\x1b]133;A\x07".len();
    let end = start + raw[start..].find("\x1b]133;B\x07").unwrap();
    assert_eq!(
        visible(&raw[start..end]).trim_start_matches(['\r', '\n']),
        prompt
    );
    assert!(
        !visible(&raw).contains("133"),
        "a mark leaked into the text"
    );
    engine.shutdown();
    remove_integration(&folder);
}

// ---- Hard command lines, through the real shells -----------------------------

/// Runs `command` as a project in a folder with a space in its name. Every
/// command prints `HARD_END` last. Returns the exit code and what the screen
/// showed, or `None` when the shell is not installed.
fn hard_run(shell: Shell, command: &str) -> Option<(Option<u32>, String)> {
    let engine = Engine::new(Arc::new(|_| {}));
    if !installed(&engine, &shell) {
        return None;
    }
    let root = std::env::temp_dir().join(format!("oluza hard {}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let run = engine
        .spawn(
            shell,
            &root.to_string_lossy(),
            Some(command),
            Some("hard".into()),
            None,
        )
        .unwrap();
    let code = wait_exited(&engine, &run.id, 90);
    let seen = visible(&wait_output(&engine, &run.id, "HARD_END", 15));
    engine.shutdown();
    let _ = std::fs::remove_dir_all(root);
    Some((code, seen))
}

fn assert_shown(seen: &str, expected: &[&str]) {
    for text in expected {
        assert!(seen.contains(text), "{text:?} not in {seen:?}");
    }
}

/// The text without spaces and line breaks, so it reads the same however the
/// console wrapped it.
fn squeezed(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

/// Fails, showing where the screen first differs, unless `text` is on it whole.
fn assert_whole(seen: &str, text: &str) {
    let (seen, text) = (squeezed(seen), squeezed(text));
    if seen.contains(&text) {
        return;
    }
    let chars: Vec<char> = text.chars().collect();
    let part = |from: usize, to: usize| chars[from..to.min(chars.len())].iter().collect::<String>();
    let mut good = 0;
    while good < chars.len() && seen.contains(&part(0, good + 1)) {
        good += 1;
    }
    let lead = part(good.saturating_sub(20), good);
    let after: String = seen
        .find(&lead)
        .map(|at| seen[at + lead.len()..].chars().take(40).collect())
        .unwrap_or_default();
    panic!(
        "{good} of {} characters shown; after {lead:?} came {after:?}, not {:?}",
        chars.len(),
        part(good, good + 40)
    );
}

/// `count` numbered words, so a missing or repeated piece is seen.
fn numbered(word: &str, count: usize) -> String {
    let words: Vec<String> = (0..count).map(|n| format!("{word}{n}")).collect();
    words.join(" ")
}

const ARABIC: &str = "مرحبا بالعالم";

#[test]
fn cmd_runs_nested_quotes_pipes_redirects_and_arabic() {
    let command = format!(
        r#"echo "a|b&c" %OS%| findstr /c:"a|b&c" > "out file.txt" & type "out file.txt" & echo x^&y^|z^>w & echo {ARABIC}& echo HARD_END& exit 3"#
    );
    let (code, seen) = hard_run(Shell::Cmd, &command).unwrap();
    assert_eq!(code, Some(3), "{seen:?}");
    assert_shown(&seen, &[r#""a|b&c" Windows_NT"#, "x&y|z>w", ARABIC]);
}

#[test]
fn powershell_runs_nested_quotes_pipes_redirects_and_arabic() {
    let command = format!(
        r#"Write-Output "a 'b' ""c"" $(40+2) | <x>" | ForEach-Object {{ "$_ &{{y}}" }} > 'out file.txt'; Get-Content 'out file.txt'; Write-Output "tail\"; Write-Output 'it''s {ARABIC}'; Write-Output HARD_END; exit 3 # a comment at the end"#
    );
    let (code, seen) = hard_run(Shell::Powershell, &command).unwrap();
    assert_eq!(code, Some(3), "{seen:?}");
    assert_shown(
        &seen,
        &[
            r#"a 'b' "c" 42 | <x> &{y}"#,
            "tail\\\r\n",
            &format!("it's {ARABIC}"),
        ],
    );
}

const POSIX_HARD: &str = r#"printf '%s\n' "back\\slash" "q\"uote" "trail\\" 'single'"'"'q' "a|b>c&d" '$HOME `x`' | cat > "out file.txt"; cat < "out file.txt"; echo "مرحبا بالعالم $((40+2))"; echo HARD_END; exit 3"#;
const POSIX_SHOWN: [&str; 7] = [
    r"back\slash",
    "trail\\\r\n",
    r#"q"uote"#,
    "single'q",
    "a|b>c&d",
    "$HOME `x`",
    "مرحبا بالعالم 42",
];

#[test]
fn git_bash_runs_nested_quotes_pipes_redirects_and_arabic() {
    let Some((code, seen)) = hard_run(Shell::GitBash, POSIX_HARD) else {
        return;
    };
    assert_eq!(code, Some(3), "{seen:?}");
    assert_shown(&seen, &POSIX_SHOWN);
}

#[test]
fn wsl_runs_nested_quotes_pipes_redirects_and_arabic() {
    let shell = Shell::Wsl(WSL_TEST_DISTRIBUTION.into());
    let Some((code, seen)) = hard_run(shell, POSIX_HARD) else {
        return;
    };
    assert_eq!(code, Some(3), "{seen:?}");
    assert_shown(&seen, &POSIX_SHOWN);
}

/// A command with no space in it is passed without quotes; the shell alone
/// must expand its braces, wildcards and `~`.
#[test]
fn git_bash_expands_a_command_without_spaces_itself() {
    let command = "echo${IFS}{BRACE_a,BRACE_b}${IFS}'*';echo${IFS}HARD_END;exit${IFS}3";
    let Some((code, seen)) = hard_run(Shell::GitBash, command) else {
        return;
    };
    assert_eq!(code, Some(3), "{seen:?}");
    assert_shown(&seen, &["BRACE_a * echo BRACE_b *"]);
}

#[test]
fn very_long_command_lines_run_whole() {
    // cmd.exe reads at most 8,191 characters; a project command at most 8,192 bytes.
    let text = numbered("w", 1_200);
    assert!(text.len() > 5_000);
    let cmd = format!("echo {text}& echo HARD_END& exit 3");
    let (code, seen) = hard_run(Shell::Cmd, &cmd).unwrap();
    assert_eq!(code, Some(3));
    assert_whole(&seen, &text);

    // Arabic, and longer than the screen: the console repaints cells while such
    // a line scrolls, so the shell says what it received instead of echoing it.
    let text = numbered("كلمة", 700);
    assert!(text.len() > 7_000);
    let units: u32 = text.encode_utf16().map(u32::from).sum();
    let power_shell = format!(
        "$s = '{text}'; $t = 0; foreach ($c in $s.ToCharArray()) {{ $t += [int]$c }}; Write-Output \"LEN=$($s.Length) SUM=$t END=$($s.Substring($s.Length - 7))\"; Write-Output HARD_END; exit 3"
    );
    let (code, seen) = hard_run(Shell::Powershell, &power_shell).unwrap();
    assert_eq!(code, Some(3));
    let expected = format!("LEN={} SUM={units} END=كلمة699", text.chars().count());
    assert_shown(&seen, &[&expected]);

    let bytes: u32 = text.bytes().map(u32::from).sum();
    let bash = format!(
        "s='{text}'; t=0; for b in $(printf %s \"$s\" | od -An -v -tu1); do t=$((t+b)); done; echo \"LEN=$(printf %s \"$s\" | wc -c | tr -d ' ') SUM=$t END=${{s##* }}\"; echo HARD_END; exit 3"
    );
    let expected = format!("LEN={} SUM={bytes} END=كلمة699", text.len());
    for shell in [Shell::GitBash, Shell::Wsl(WSL_TEST_DISTRIBUTION.into())] {
        if let Some((code, seen)) = hard_run(shell, &bash) {
            assert_eq!(code, Some(3));
            assert_shown(&seen, &[&expected]);
        }
    }
}
