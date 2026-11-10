//! Soak test, run with `npm run soak -- --hours N`. It drives the real app state
//! (projects, restarts, interactive sessions, the monitor and alerts) in a loop,
//! records this process's handles, threads and private bytes about once a minute,
//! and fails if any of them keeps growing after the warm-up.
use super::*;
use crate::{models::RestartState, monitor, platform::process_table};
use std::{
    fs::{self, File},
    io::Write as _,
    sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::System::{
    ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX},
    Threading::{GetCurrentProcess, GetProcessHandleCount},
};

const SAMPLE_EVERY: Duration = Duration::from_secs(60);
/// Printed after each burst, and built at run time so the typed command can't match.
const MARKER: &[u8] = b"SOAK_DONE";
const MIB: f64 = 1024.0 * 1024.0;
/// Fewer samples than this after the warm-up can't show a trend.
const MIN_SAMPLES: usize = 10;

#[derive(Clone, Copy, Debug)]
struct Sample {
    minutes: f64,
    handles: f64,
    threads: f64,
    private_bytes: f64,
}

struct Metric {
    name: &'static str,
    read: fn(&Sample) -> f64,
    /// Display units per raw unit.
    scale: f64,
    unit: &'static str,
    /// The steepest fitted growth that still counts as flat, in units per hour.
    tolerance: f64,
}

/// One leaked handle or thread per session is far above these: a run opens hundreds
/// of sessions an hour.
const METRICS: [Metric; 3] = [
    Metric {
        name: "handles",
        read: |s| s.handles,
        scale: 1.0,
        unit: "",
        tolerance: 30.0,
    },
    Metric {
        name: "threads",
        read: |s| s.threads,
        scale: 1.0,
        unit: "",
        tolerance: 2.0,
    },
    Metric {
        name: "private bytes",
        read: |s| s.private_bytes,
        scale: 1.0 / MIB,
        unit: " MiB",
        tolerance: 4.0,
    },
];

/// Least-squares slope of `points`, as (x, y). Zero if x never changes.
fn slope(points: &[(f64, f64)]) -> f64 {
    let count = points.len() as f64;
    let mean_x = points.iter().map(|p| p.0).sum::<f64>() / count;
    let mean_y = points.iter().map(|p| p.1).sum::<f64>() / count;
    let (mut covariance, mut variance) = (0.0, 0.0);
    for (x, y) in points {
        covariance += (x - mean_x) * (y - mean_y);
        variance += (x - mean_x) * (x - mean_x);
    }
    if variance == 0.0 {
        0.0
    } else {
        covariance / variance
    }
}

#[derive(Debug, PartialEq)]
enum Verdict {
    Flat,
    Growing,
    /// Too few samples after the warm-up to tell: never a pass.
    Inconclusive,
}

struct Check {
    metric: &'static Metric,
    first: f64,
    last: f64,
    per_hour: f64,
    verdict: Verdict,
}

fn judge(samples: &[Sample], warm_up_minutes: f64) -> Vec<Check> {
    let settled: Vec<&Sample> = samples
        .iter()
        .filter(|s| s.minutes >= warm_up_minutes)
        .collect();
    METRICS
        .iter()
        .map(|metric| {
            let points: Vec<(f64, f64)> = settled
                .iter()
                .map(|s| (s.minutes / 60.0, (metric.read)(s) * metric.scale))
                .collect();
            let per_hour = if points.is_empty() {
                0.0
            } else {
                slope(&points)
            };
            Check {
                metric,
                first: points.first().map_or(0.0, |p| p.1),
                last: points.last().map_or(0.0, |p| p.1),
                per_hour,
                verdict: if points.len() < MIN_SAMPLES {
                    Verdict::Inconclusive
                } else if per_hour > metric.tolerance {
                    Verdict::Growing
                } else {
                    Verdict::Flat
                },
            }
        })
        .collect()
}

fn measure(started: Instant) -> Sample {
    let pid = std::process::id();
    let mut handles = 0u32;
    // SAFETY: the pseudo handle of the current process is always valid and
    // `handles` is writable.
    let counted = unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut handles) };
    assert_ne!(counted, 0, "GetProcessHandleCount failed");
    // SAFETY: plain-integer struct; the all-zero pattern is valid.
    let mut memory: PROCESS_MEMORY_COUNTERS_EX = unsafe { std::mem::zeroed() };
    memory.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    // SAFETY: the pseudo handle is valid; `memory` is writable for `cb` bytes, and
    // the EX struct starts with the fields of the type the signature names.
    let read = unsafe {
        K32GetProcessMemoryInfo(
            GetCurrentProcess(),
            (&raw mut memory).cast::<PROCESS_MEMORY_COUNTERS>(),
            memory.cb,
        )
    };
    assert_ne!(read, 0, "GetProcessMemoryInfo failed");
    let threads = process_table()
        .iter()
        .find(|entry| entry.pid == pid)
        .map_or(0, |entry| entry.threads);
    Sample {
        minutes: started.elapsed().as_secs_f64() / 60.0,
        handles: f64::from(handles),
        threads: f64::from(threads),
        private_bytes: memory.PrivateUsage as f64,
    }
}

/// What the loop has done, to prove the run exercised what it claims to.
#[derive(Default)]
struct Counters {
    cycles: AtomicUsize,
    sessions: AtomicUsize,
    project_starts: AtomicUsize,
    /// Runs the restart supervisor scheduled.
    restarts: AtomicUsize,
    alerts: AtomicUsize,
    monitor_samples: AtomicUsize,
    errors: AtomicUsize,
}

fn count(counter: &AtomicUsize) {
    counter.fetch_add(1, Ordering::Relaxed);
}

struct Soak {
    state: Arc<AppState>,
    counters: Arc<Counters>,
    directory: String,
}

impl Soak {
    fn failed(&self, what: &str, detail: impl std::fmt::Display) {
        count(&self.counters.errors);
        println!("SOAK_ERROR {what}: {detail}");
    }

    fn project(&self, name: &str, command: &str, shell: Shell, restart: Restart) -> Project {
        let project = Project {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.into(),
            directory: self.directory.clone(),
            command: command.into(),
            shell,
            restart,
            env: vec![],
            load_profile: false,
            alert_on_crash: true,
            alert_cpu_percent: None,
            alert_memory_mb: None,
        };
        self.state.save_project(project.clone()).unwrap();
        project
    }

    /// A restart may already have started the project, which is not a failure.
    fn start(&self, id: &str) {
        match self.state.start_project(id) {
            Ok(_) => count(&self.counters.project_starts),
            Err(error) if error.code == ErrorCode::AlreadyRunning => {}
            Err(error) => self.failed("start project", error.message),
        }
    }

    fn restart(&self, id: &str) {
        match self.state.restart_project(id) {
            Ok(_) => count(&self.counters.project_starts),
            Err(error) => self.failed("restart project", error.message),
        }
    }

    fn stop_and_start(&self, id: &str) {
        if let Err(error) = self.state.stop_project(id) {
            return self.failed("stop project", error.message);
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        while self
            .state
            .sessions_of(id)
            .iter()
            .any(|s| s.status == SessionStatus::Running)
        {
            if Instant::now() > deadline {
                return self.failed("stop project", "it kept running");
            }
            thread::sleep(Duration::from_millis(20));
        }
        self.start(id);
    }

    /// One terminal tab: opened, attached, flooded, resized, detached and closed.
    fn interactive(&self, shell: Shell, burst: &str) {
        let state = &self.state;
        let session = match state.create_session(shell, "user", Some(self.directory.clone())) {
            Ok(session) => session,
            Err(error) => return self.failed("open session", error.message),
        };
        count(&self.counters.sessions);
        let seen = Arc::new(AtomicU64::new(0));
        let done = Arc::new(AtomicBool::new(false));
        let tail = Mutex::new(Vec::<u8>::new());
        let sink: FrameSink = {
            let (seen, done) = (seen.clone(), done.clone());
            Arc::new(move |frame: Vec<u8>| {
                seen.store(
                    u64::from_le_bytes(frame[..8].try_into().unwrap()),
                    Ordering::Relaxed,
                );
                let mut tail = tail.lock();
                tail.extend_from_slice(&frame[8..]);
                if tail.windows(MARKER.len()).any(|w| w == MARKER) {
                    done.store(true, Ordering::Relaxed);
                }
                let keep = tail.len().saturating_sub(MARKER.len());
                tail.drain(..keep);
                true
            })
        };
        let attached = match state.attach_output(&session.id, sink) {
            Ok(attached) => attached,
            Err(error) => {
                self.failed("attach output", error.message);
                let _ = state.close_session(&session.id);
                return;
            }
        };
        if let Err(error) = state.write_terminal(&session.id, burst) {
            self.failed("write to session", error.message);
        }
        let _ = state.resize_terminal(&session.id, 100, 30);
        let deadline = Instant::now() + Duration::from_secs(30);
        while !done.load(Ordering::Relaxed) {
            if Instant::now() > deadline {
                self.failed("burst", "the end marker never arrived");
                break;
            }
            let _ = state.ack_output(&session.id, seen.load(Ordering::Relaxed));
            thread::sleep(Duration::from_millis(10));
        }
        let _ = state.ack_output(&session.id, seen.load(Ordering::Relaxed));
        if let Err(error) = state.detach_output(&session.id, attached.subscription) {
            self.failed("detach output", error.message);
        }
        if let Err(error) = state.close_session(&session.id) {
            self.failed("close session", error.message);
        }
    }

    fn interactive_round(&self) {
        let cmd = "(for /L %i in (1,1,1500) do @echo soak-burst-soak-burst-soak-burst-soak-burst) & echo SOAK_^DONE\r";
        let powershell = "1..3000 | ForEach-Object { 'soak ' * 40 }; 'SOAK_' + 'DONE'\r";
        thread::scope(|scope| {
            scope.spawn(|| self.interactive(Shell::Cmd, cmd));
            scope.spawn(|| self.interactive(Shell::Cmd, cmd));
            scope.spawn(|| self.interactive(Shell::Powershell, powershell));
            scope.spawn(|| self.interactive(Shell::Powershell, powershell));
        });
    }
}

fn number(name: &str, fallback: f64) -> f64 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(fallback)
}

#[test]
#[ignore]
fn soak_engine() {
    // Ends the line libtest left open, so the first report starts one of its own.
    println!();
    let hours = number("OLUZA_SOAK_HOURS", 1.0);
    let warm_up = number("OLUZA_SOAK_WARMUP_MINUTES", 30.0);
    let stamp =
        std::env::var("OLUZA_SOAK_STAMP").unwrap_or_else(|_| crate::engine::now().to_string());
    let results = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("test-results");
    // On this drive, not in %TEMP%: a long run shouldn't write to the system drive.
    let root = results.join(format!("soak-{stamp}-data"));
    let directory = root.join("project");
    fs::create_dir_all(&directory).unwrap();
    let csv_path = results.join(format!("soak-{stamp}.csv"));
    let mut csv = File::create(&csv_path).unwrap();
    writeln!(
        csv,
        "minutes,handles,threads,private_bytes,cycles,sessions,project_starts,alerts"
    )
    .unwrap();

    let counters = Arc::new(Counters::default());
    let sink: EventSink = {
        let counters = counters.clone();
        Arc::new(move |event| {
            if let EngineEvent::Changed(session) = event {
                if session.restart_state == RestartState::Waiting {
                    count(&counters.restarts);
                }
            }
        })
    };
    let policy = Policy {
        backoff: vec![
            Duration::from_millis(100),
            Duration::from_millis(200),
            Duration::from_millis(400),
        ],
        stable_after: Duration::from_secs(60),
    };
    let state = AppState::open_with(
        &root.join("data"),
        root.to_string_lossy().into(),
        sink,
        policy,
    )
    .unwrap();
    let alerted = counters.clone();
    state.attach_notifier(Box::new(move |_| count(&alerted.alerts)));
    // Wired as in `lib.rs`, with a counter where the window would be.
    let sampled = counters.clone();
    let alerts = state.alerts.clone();
    let _monitor = monitor::start(&state.engine, state.resources.clone(), move |snapshot| {
        alerts.observe(&snapshot.projects, Instant::now());
        count(&sampled.monitor_samples);
    })
    .unwrap();

    let soak = Soak {
        state,
        counters: counters.clone(),
        directory: directory.to_string_lossy().into(),
    };
    // Ten projects: six stay up, and four fail or end on purpose.
    let ticking = "ping -n 100000 127.0.0.1";
    let listening = "$l = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0); $l.Start(); Start-Sleep 100000";
    let mut steady: Vec<String> = (0..4)
        .map(|i| {
            soak.project(&format!("Steady {i}"), ticking, Shell::Cmd, Restart::Never)
                .id
        })
        .collect();
    steady.push(
        soak.project("Listener", listening, Shell::Powershell, Restart::Never)
            .id,
    );
    let mut watched = soak.project("Over limits", ticking, Shell::Cmd, Restart::Never);
    // Low enough that the memory rule fires on a run the monitor samples.
    watched.alert_memory_mb = Some(1);
    soak.state.save_project(watched.clone()).unwrap();
    steady.push(watched.id);
    let failing = [
        ("Crash, restarts", "exit 3", Restart::OnFailure),
        ("Crash, restarts 2", "exit 4", Restart::OnFailure),
        ("Crash", "ping -n 2 127.0.0.1 >nul & exit 5", Restart::Never),
        ("Finishes", "echo finished", Restart::Never),
    ]
    .map(|(name, command, restart)| soak.project(name, command, Shell::Cmd, restart).id);
    for id in steady.iter().chain(&failing) {
        soak.start(id);
    }

    let started = Instant::now();
    let deadline = started + Duration::from_secs_f64(hours * 3600.0);
    let mut samples = vec![];
    let mut next_sample = started;
    let mut cycle = 0usize;
    while Instant::now() < deadline {
        soak.restart(&steady[cycle % steady.len()]);
        soak.stop_and_start(&steady[(cycle + 1) % steady.len()]);
        for id in &failing {
            soak.start(id);
        }
        soak.interactive_round();
        // Long enough for a crash streak to run out its backoff and give up.
        thread::sleep(Duration::from_secs(3));
        cycle += 1;
        count(&counters.cycles);
        // Between cycles, so each sample sees the same state: no terminal open.
        if Instant::now() >= next_sample {
            let sample = measure(started);
            writeln!(
                csv,
                "{:.2},{},{},{},{},{},{},{}",
                sample.minutes,
                sample.handles,
                sample.threads,
                sample.private_bytes,
                counters.cycles.load(Ordering::Relaxed),
                counters.sessions.load(Ordering::Relaxed),
                counters.project_starts.load(Ordering::Relaxed),
                counters.alerts.load(Ordering::Relaxed),
            )
            .unwrap();
            csv.flush().unwrap();
            samples.push(sample);
            next_sample += SAMPLE_EVERY;
        }
    }
    soak.state.engine.shutdown();
    drop(soak);
    let _ = fs::remove_dir_all(&root);

    let checks = judge(&samples, warm_up);
    let load = |counter: &AtomicUsize| counter.load(Ordering::Relaxed);
    println!(
        "SOAK_SUMMARY {hours} h, {} samples, warm-up {warm_up} min, {} cycles, {} sessions, {} project starts, {} restarts, {} alerts, {} monitor samples, {} errors",
        samples.len(),
        load(&counters.cycles),
        load(&counters.sessions),
        load(&counters.project_starts),
        load(&counters.restarts),
        load(&counters.alerts),
        load(&counters.monitor_samples),
        load(&counters.errors),
    );
    for check in &checks {
        let unit = check.metric.unit;
        println!(
            "SOAK_SUMMARY {}: {:.1}{unit} -> {:.1}{unit}, {:+.1}{unit}/h (limit {}{unit}/h): {:?}",
            check.metric.name,
            check.first,
            check.last,
            check.per_hour,
            check.metric.tolerance,
            check.verdict,
        );
    }
    let exercised = [
        load(&counters.sessions),
        load(&counters.restarts),
        load(&counters.alerts),
        load(&counters.monitor_samples),
    ]
    .iter()
    .all(|&n| n > 0);
    let passed = checks.iter().all(|c| c.verdict == Verdict::Flat)
        && exercised
        && load(&counters.errors) == 0;
    println!("SOAK_SUMMARY csv: {}", csv_path.display());
    println!(
        "SOAK_SUMMARY result: {}",
        if passed { "PASS" } else { "FAIL" }
    );
    assert!(passed, "the soak test failed; see the summary above");
}

fn samples_of(minutes: usize, handles: impl Fn(f64) -> f64) -> Vec<Sample> {
    (0..minutes)
        .map(|minute| {
            let minutes = minute as f64;
            Sample {
                minutes,
                handles: handles(minutes),
                threads: 40.0,
                private_bytes: 50.0 * MIB,
            }
        })
        .collect()
}

fn handles_verdict(samples: &[Sample]) -> Verdict {
    judge(samples, 30.0).swap_remove(0).verdict
}

#[test]
fn slope_recovers_a_line_and_survives_a_single_x() {
    let points: Vec<(f64, f64)> = (0..10)
        .map(|x| (f64::from(x), 3.0 * f64::from(x) + 7.0))
        .collect();
    assert!((slope(&points) - 3.0).abs() < 1e-9);
    assert_eq!(slope(&[(1.0, 2.0), (1.0, 5.0)]), 0.0);
}

#[test]
fn growth_after_the_warm_up_fails_and_growth_during_it_does_not() {
    // One handle a minute is 60 an hour, over the limit.
    assert_eq!(
        handles_verdict(&samples_of(60, |m| 500.0 + m)),
        Verdict::Growing
    );
    let settles = samples_of(60, |m| 500.0 + m.min(30.0) * 10.0);
    assert_eq!(handles_verdict(&settles), Verdict::Flat);
}

#[test]
fn noise_and_a_fall_are_flat() {
    let noisy = samples_of(60, |m| 500.0 + (m * 1.7).sin() * 8.0);
    assert_eq!(handles_verdict(&noisy), Verdict::Flat);
    assert_eq!(
        handles_verdict(&samples_of(60, |m| 900.0 - m)),
        Verdict::Flat
    );
}

#[test]
fn a_run_too_short_to_show_a_trend_is_not_a_pass() {
    assert_eq!(
        handles_verdict(&samples_of(35, |_| 500.0)),
        Verdict::Inconclusive
    );
}

#[test]
fn memory_is_judged_in_mib_per_hour() {
    let mut samples = samples_of(60, |_| 500.0);
    for sample in &mut samples {
        sample.private_bytes = 50.0 * MIB + sample.minutes * MIB / 6.0; // 10 MiB/h
    }
    let checks = judge(&samples, 30.0);
    assert_eq!(checks[2].verdict, Verdict::Growing);
    assert!((checks[2].per_hour - 10.0).abs() < 1e-6);
}
