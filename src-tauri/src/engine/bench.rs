//! Benchmarks, run with `npm run bench:core` (`cargo test -- --ignored`). Each one
//! prints a single `BENCH_RESULT {json}` line that `scripts/bench-core.mjs` collects.
use super::*;
use crate::job::{created_at, process_alive, process_table};
use std::{collections::HashSet, thread, time::Instant};

const DONE: &[u8] = b"OLUZA_BENCH_DONE";

fn report(name: &str, fields: serde_json::Value) {
    let mut value = serde_json::json!({ "bench": name, "backend": super::backend_name() });
    if let (Some(target), Some(source)) = (value.as_object_mut(), fields.as_object()) {
        target.extend(source.clone());
    }
    println!("BENCH_RESULT {value}");
}

fn root() -> String {
    std::env::temp_dir().to_string_lossy().into_owned()
}

#[derive(Default)]
struct Flood {
    bytes: u64,
    first: Option<Instant>,
    done: Option<Instant>,
    tail: Vec<u8>,
}

/// A session prints 100 MiB as 1 KiB lines; measures until the last byte (an end
/// marker printed after the flood) has gone through the engine's output path.
#[test]
#[ignore]
fn bench_throughput_100_mib() {
    let flood = Arc::new(Mutex::new(Flood::default()));
    let seen = flood.clone();
    let engine = Engine::new(Arc::new(move |event| {
        if let EngineEvent::Output(event) = event {
            let mut flood = seen.lock();
            let data = &event.chunk.data;
            flood.bytes += data.len() as u64;
            flood.first.get_or_insert_with(Instant::now);
            if flood.done.is_none() {
                let mut tail = std::mem::take(&mut flood.tail);
                tail.extend_from_slice(&data[data.len().saturating_sub(64)..]);
                if tail.windows(DONE.len()).any(|w| w == DONE) {
                    flood.done = Some(Instant::now());
                }
                let keep = tail.len().saturating_sub(DONE.len());
                tail.drain(..keep);
                flood.tail = tail;
            }
        }
    }));
    // 1600 writes of 64 lines of 1022 characters + CRLF = 100 MiB. The marker is
    // built at run time so it never appears in the command line itself.
    let command = "$line = 'x' * 1022; $block = ($line + \"`r`n\") * 64; $out = [Console]::Out; for ($i = 0; $i -lt 1600; $i++) { $out.Write($block) }; $out.WriteLine('OLUZA_BENCH_' + 'DONE')";
    let started = Instant::now();
    let session = engine
        .spawn(
            Shell::Powershell,
            &root(),
            Some(command),
            Some("bench".into()),
            None,
        )
        .unwrap();
    let deadline = started + Duration::from_secs(600);
    while flood.lock().done.is_none() {
        assert!(Instant::now() < deadline, "the flood never finished");
        thread::sleep(Duration::from_millis(20));
    }
    let flood = flood.lock();
    let (first, done) = (flood.first.unwrap(), flood.done.unwrap());
    let total = done.duration_since(started);
    let stream = done.duration_since(first);
    report(
        "throughput",
        serde_json::json!({
            "payloadBytes": 100u64 * 1024 * 1024,
            "receivedBytes": flood.bytes,
            "totalMs": total.as_secs_f64() * 1000.0,
            "firstByteMs": first.duration_since(started).as_secs_f64() * 1000.0,
            "streamMs": stream.as_secs_f64() * 1000.0,
            "mibPerSecond": flood.bytes as f64 / 1048576.0 / stream.as_secs_f64(),
        }),
    );
    drop(flood);
    engine.close(&session.id).unwrap();
    engine.shutdown();
}

/// 20 interactive PowerShell sessions started one after another.
#[test]
#[ignore]
fn bench_spawn_20_sessions() {
    let before: HashSet<u32> = process_table().iter().map(|e| e.pid).collect();
    let engine = Engine::new(Arc::new(|_| {}));
    let mut spawn_ms = vec![];
    let mut outside_ms = vec![];
    let mut ids = vec![];
    let started = Instant::now();
    for _ in 0..20 {
        let at = Instant::now();
        let session = engine
            .spawn(Shell::Powershell, &root(), None, None, None)
            .unwrap();
        spawn_ms.push(at.elapsed().as_secs_f64() * 1000.0);
        outside_ms.push(
            engine
                .outside_job(&session.id)
                .map_or(-1.0, |d| d.as_secs_f64() * 1000.0),
        );
        ids.push(session.id);
    }
    let total = started.elapsed();
    for id in ids {
        engine.close(&id).unwrap();
    }
    engine.shutdown();
    drop(engine);
    // Quick closes can leave console hosts behind; count them, then end them so
    // they do not slow down the benchmarks that follow.
    let leaked = settle_and_clean(&before, std::process::id());
    let max = |v: &[f64]| v.iter().cloned().fold(f64::MIN, f64::max);
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let share: Vec<f64> = outside_ms
        .iter()
        .zip(&spawn_ms)
        .map(|(o, s)| if *o < 0.0 { -1.0 } else { o / s })
        .collect();
    report(
        "spawn",
        serde_json::json!({
            "sessions": 20,
            "totalMs": total.as_secs_f64() * 1000.0,
            "meanSpawnMs": mean(&spawn_ms),
            "maxSpawnMs": max(&spawn_ms),
            "meanOutsideJobMs": mean(&outside_ms),
            "maxOutsideJobMs": max(&outside_ms),
            "meanOutsideJobShare": mean(&share),
            "outsideJobMs": outside_ms,
            "leakedHosts": leaked,
        }),
    );
}

const HOSTS: [&str; 2] = ["conhost.exe", "openconsole.exe"];

/// Console hosts that are children of `parent`, or whose parent is gone, leaving
/// out any that existed before `before` was taken. A parent PID can be reused
/// quickly, so a "parent" created after the host does not count as alive.
pub(crate) fn stray_hosts(before: &HashSet<u32>, parent: u32) -> Vec<(u32, String)> {
    process_table()
        .iter()
        .filter(|e| HOSTS.contains(&e.name.to_ascii_lowercase().as_str()))
        .filter(|e| !before.contains(&e.pid))
        .filter(|e| {
            if e.parent == parent {
                return true;
            }
            match (created_at(e.pid), created_at(e.parent)) {
                (Some(host), Some(owner)) => owner > host,
                (Some(_), None) => true,
                _ => false,
            }
        })
        .map(|e| (e.pid, e.name.clone()))
        .collect()
}

/// Waits up to 10 s for console hosts to exit normally, then ends and counts the
/// ones still left (see [`stray_hosts`]).
pub(crate) fn settle_and_clean(before: &HashSet<u32>, parent: u32) -> usize {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut left = stray_hosts(before, parent);
    while !left.is_empty() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(250));
        left = stray_hosts(before, parent);
    }
    for (pid, _) in &left {
        if process_alive(*pid) {
            super::process::taskkill(*pid);
        }
    }
    left.len()
}

/// Runs inside a helper copy of the test binary: opens and closes 50 sessions,
/// each closed 0–900 ms after it started (the leak shows on quick closes), then
/// shuts the engine down and exits normally.
#[test]
#[ignore]
fn orphan_helper_entry() {
    let Some(file) = std::env::var_os("OLUZA_ORPHAN_HELPER_FILE") else {
        return;
    };
    let engine = Engine::new(Arc::new(|_| {}));
    let started = Instant::now();
    for index in 0..50u64 {
        let session = engine
            .spawn(Shell::Powershell, &root(), None, None, None)
            .unwrap();
        thread::sleep(Duration::from_millis((index % 10) * 100));
        engine.close(&session.id).unwrap();
    }
    let elapsed = started.elapsed();
    engine.shutdown();
    std::fs::write(&file, format!("{}", elapsed.as_secs_f64() * 1000.0)).unwrap();
}

/// Opens and closes 50 sessions in a helper process, then counts every console
/// host it left behind: still a child of the helper, or orphaned after it exited.
/// Leftovers are reported, then ended so the machine stays clean.
#[test]
#[ignore]
fn bench_orphans_50_sessions() {
    let (left, elapsed) = open_and_close_50_in_a_helper();
    report(
        "orphans",
        serde_json::json!({
            "sessions": 50,
            "elapsedMs": elapsed,
            "orphanedHosts": left,
        }),
    );
}

/// Not a benchmark: WinPty must leave no console host behind at all.
#[test]
fn winpty_leaves_no_console_host_after_50_quick_sessions() {
    if crate::pty::active_kind() != crate::pty::Kind::WinPty {
        return;
    }
    let (left, _) = open_and_close_50_in_a_helper();
    assert_eq!(left, 0, "console hosts were left behind");
}

/// Runs [`orphan_helper_entry`] and returns (console hosts left behind, the
/// helper's time for its 50 sessions in ms).
fn open_and_close_50_in_a_helper() -> (usize, f64) {
    let before: HashSet<u32> = process_table().iter().map(|e| e.pid).collect();
    let file = std::env::temp_dir().join(format!("oluza-orphans-{}.txt", uuid::Uuid::new_v4()));
    let mut helper = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "engine::bench::orphan_helper_entry",
            "--exact",
            "--ignored",
            "--nocapture",
        ])
        .env("OLUZA_ORPHAN_HELPER_FILE", &file)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let helper_pid = helper.id();
    assert!(helper.wait().unwrap().success(), "the orphan helper failed");
    let elapsed: f64 = std::fs::read_to_string(&file)
        .expect("the helper never reported")
        .parse()
        .unwrap();
    let _ = std::fs::remove_file(&file);
    (settle_and_clean(&before, helper_pid), elapsed)
}
