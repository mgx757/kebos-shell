//! Resource monitor. Each sample refreshes only the processes of running
//! project trees (from their Job Objects), plus global CPU and memory, and
//! counts the system's processes with one cheap call. It samples every 2 s
//! while the window is visible and every 10 s while it is hidden or minimized.
//! Restart decisions never depend on it: they come from the exit hook.
use crate::{
    engine::{now, Engine},
    models::{ProjectResource, ResourceSnapshot, SessionStatus},
    threads,
};
use parking_lot::{Condvar, Mutex};
use std::{
    collections::HashMap,
    sync::{atomic::Ordering, Arc},
    time::{Duration, Instant},
};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

pub const VISIBLE_INTERVAL: Duration = Duration::from_secs(2);
pub const HIDDEN_INTERVAL: Duration = Duration::from_secs(10);

/// Share of the whole machine used by `cpu_time` over `wall`, in percent.
fn cpu_percent(cpu_time: Duration, wall: Duration, cpus: usize) -> f32 {
    let capacity = wall.as_secs_f64() * cpus.max(1) as f64;
    if capacity <= 0.0 {
        return 0.0;
    }
    (cpu_time.as_secs_f64() / capacity * 100.0).min(100.0) as f32
}

/// Whether the window is visible, which sets the sampling rate.
pub struct MonitorControl {
    active: Mutex<bool>,
    changed: Condvar,
}

impl MonitorControl {
    fn new() -> Self {
        Self {
            active: Mutex::new(true),
            changed: Condvar::new(),
        }
    }

    /// Becoming visible takes a sample right away.
    pub fn set_active(&self, active: bool) {
        let mut current = self.active.lock();
        if *current != active {
            *current = active;
            tracing::info!(active, "resource monitor rate changed");
            self.changed.notify_all();
        }
    }

    /// Sleeps one interval, or until the window becomes visible.
    fn sleep(&self) {
        let mut active = self.active.lock();
        let was_active = *active;
        let interval = if was_active {
            VISIBLE_INTERVAL
        } else {
            HIDDEN_INTERVAL
        };
        let deadline = Instant::now() + interval;
        self.changed
            .wait_while_until(&mut active, |active| *active == was_active, deadline);
    }
}

pub fn start(
    engine: &Arc<Engine>,
    snapshot: Arc<Mutex<ResourceSnapshot>>,
    emit: impl Fn(ResourceSnapshot) + Send + 'static,
) -> std::io::Result<Arc<MonitorControl>> {
    let weak = Arc::downgrade(engine);
    let control = Arc::new(MonitorControl::new());
    let pacing = control.clone();
    threads::spawn("oluza-monitor", move || {
        let mut sampler = Sampler::new();
        loop {
            let Some(engine) = weak.upgrade() else {
                break;
            };
            if engine.shutting_down.load(Ordering::Relaxed) {
                break;
            }
            // One failed sample is reported and skipped; sampling goes on.
            if threads::catch("the resource monitor", || {
                let data = sampler.sample(&engine);
                *snapshot.lock() = data.clone();
                emit(data);
            })
            .is_err()
            {
                sampler.previous.clear();
            }
            drop(engine);
            pacing.sleep();
        }
    })?;
    Ok(control)
}

struct Sampler {
    system: System,
    /// Last (cumulative job CPU time, sample instant) per session.
    previous: HashMap<String, (Duration, Instant)>,
}

impl Sampler {
    fn new() -> Self {
        Self {
            system: System::new(),
            previous: HashMap::new(),
        }
    }

    fn sample(&mut self, engine: &Engine) -> ResourceSnapshot {
        let Self { system, previous } = self;
        // The job's PIDs are read before the processes are refreshed, so every
        // PID in a tree has fresh figures when its memory is summed.
        let sampled = Instant::now();
        let running: Vec<_> = engine
            .list()
            .into_iter()
            // Linux processes can't be measured from Windows: the UI shows "—".
            .filter(|s| {
                s.status == SessionStatus::Running && s.project_id.is_some() && !s.shell.is_wsl()
            })
            .map(|s| {
                let tree = engine.tree_usage(&s.id);
                (s, tree)
            })
            .collect();
        let mut pids: Vec<Pid> = running
            .iter()
            .flat_map(|(session, tree)| {
                let tree = tree.as_ref().map(|t| t.pids.clone()).unwrap_or_default();
                session.pid.into_iter().chain(tree)
            })
            .map(Pid::from_u32)
            .collect();
        pids.sort_unstable();
        pids.dedup();
        system.refresh_cpu_usage();
        system.refresh_memory();
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&pids),
            true,
            ProcessRefreshKind::nothing().with_cpu().with_memory(),
        );
        let cpus = system.cpus().len().max(1);
        previous.retain(|id, _| running.iter().any(|(s, _)| &s.id == id));
        let projects = running
            .into_iter()
            .filter_map(|(session, tree)| {
                let project_id = session.project_id.as_ref()?;
                let pid = session.pid?;
                let main = system.process(Pid::from_u32(pid))?;
                // Whole-tree numbers come from the session's Job Object. Without one
                // (or if it can't be queried) only the main process is measured.
                let Some(tree) = tree else {
                    previous.remove(&session.id);
                    return Some(ProjectResource {
                        project_id: project_id.clone(),
                        pid,
                        cpu: main.cpu_usage() / cpus as f32,
                        memory: main.memory(),
                        process_count: 1,
                    });
                };
                let cpu = match previous.insert(session.id.clone(), (tree.cpu_time, sampled)) {
                    Some((before, at)) => cpu_percent(
                        tree.cpu_time.saturating_sub(before),
                        sampled.duration_since(at),
                        cpus,
                    ),
                    None => 0.0,
                };
                let memory = tree
                    .pids
                    .iter()
                    .filter_map(|&id| system.process(Pid::from_u32(id)))
                    .map(|p| p.memory())
                    .sum();
                Some(ProjectResource {
                    project_id: project_id.clone(),
                    pid,
                    cpu,
                    memory,
                    process_count: tree.pids.len(),
                })
            })
            .collect();
        ResourceSnapshot {
            cpu: system.global_cpu_usage(),
            used_memory: system.used_memory(),
            total_memory: system.total_memory(),
            process_count: process_count(),
            projects,
            sampled_at: now(),
        }
    }
}

#[cfg(windows)]
fn process_count() -> usize {
    crate::job::system_process_count().unwrap_or_default()
}

#[cfg(not(windows))]
fn process_count() -> usize {
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Shell;
    use std::{thread, time::Instant};

    #[test]
    fn becoming_visible_ends_the_slow_wait_at_once() {
        let control = Arc::new(MonitorControl::new());
        control.set_active(false);
        let waker = control.clone();
        let wake = thread::spawn(move || {
            thread::sleep(Duration::from_millis(200));
            waker.set_active(true);
        });
        let started = Instant::now();
        control.sleep();
        let waited = started.elapsed();
        wake.join().unwrap();
        assert!(waited >= Duration::from_millis(150), "{waited:?}");
        assert!(waited < Duration::from_secs(2), "{waited:?}");
    }

    #[cfg(windows)]
    #[test]
    fn the_cheap_process_count_matches_a_full_snapshot() {
        let cheap = crate::job::system_process_count().unwrap();
        let full = crate::job::process_table().len();
        assert!(cheap > 10, "{cheap}");
        // Processes start and stop between the two calls; allow some drift.
        assert!(cheap.abs_diff(full) <= full / 10 + 5, "{cheap} vs {full}");
    }

    /// The monitor's own CPU with 10 projects running (`npm run bench:core`).
    /// Also times the 0.2.1 refresh of every process at the same rate.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn bench_monitor_10_projects() {
        let engine = Engine::new(Arc::new(|_| {}));
        let root = std::env::temp_dir().to_string_lossy().into_owned();
        let command = "Start-Process -WindowStyle Hidden ping -ArgumentList '-n','300','127.0.0.1'; Start-Sleep 300";
        for index in 0..10 {
            engine
                .spawn(
                    Shell::Powershell,
                    &root,
                    Some(command),
                    Some(format!("monitor-bench-{index}")),
                    None,
                )
                .unwrap();
        }
        thread::sleep(Duration::from_secs(3));
        let cpus = std::thread::available_parallelism().map_or(1, |n| n.get());
        let measure = |work: &mut dyn FnMut()| {
            let (wall, cpu) = (Instant::now(), crate::job::current_thread_cpu());
            for _ in 0..10 {
                work();
                thread::sleep(VISIBLE_INTERVAL);
            }
            let used = crate::job::current_thread_cpu() - cpu;
            used.as_secs_f64() / wall.elapsed().as_secs_f64() * 100.0 / cpus as f64
        };
        let mut sampler = Sampler::new();
        sampler.sample(&engine);
        let mut projects = 0;
        let new = measure(&mut || projects = sampler.sample(&engine).projects.len());
        assert_eq!(projects, 10);
        let mut system = System::new();
        let old = measure(&mut || {
            system.refresh_cpu_usage();
            system.refresh_memory();
            system.refresh_processes_specifics(
                ProcessesToUpdate::All,
                true,
                ProcessRefreshKind::nothing().with_cpu().with_memory(),
            );
        });
        println!(
            "BENCH_RESULT {}",
            serde_json::json!({
                "bench": "monitor",
                "projects": 10,
                "intervalMs": VISIBLE_INTERVAL.as_millis() as u64,
                "cpuPercentOfMachine": new,
                "allProcessesCpuPercentOfMachine": old,
                "cpus": cpus,
            })
        );
        engine.shutdown();
    }

    #[test]
    fn cpu_percent_is_share_of_all_logical_cpus() {
        let one_second = Duration::from_secs(1);
        assert_eq!(cpu_percent(Duration::from_millis(500), one_second, 1), 50.0);
        assert_eq!(cpu_percent(Duration::from_secs(2), one_second, 4), 50.0);
        assert_eq!(cpu_percent(one_second, Duration::ZERO, 4), 0.0);
    }

    #[cfg(windows)]
    #[test]
    fn project_metrics_cover_the_whole_tree() {
        let engine = Engine::new(Arc::new(|_| {}));
        let snapshot = Arc::new(Mutex::new(ResourceSnapshot::default()));
        start(&engine, snapshot.clone(), |_| {}).unwrap();
        let hidden = "Start-Process powershell -WindowStyle Hidden -ArgumentList '-NoProfile','-Command','Start-Sleep 60'";
        let command = format!("{hidden}; {hidden}; Start-Sleep 60");
        let root = std::env::temp_dir().to_string_lossy().into_owned();
        let session = engine
            .spawn(
                Shell::Powershell,
                &root,
                Some(&command),
                Some("metrics-test".into()),
                None,
            )
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        let found = loop {
            let found = snapshot
                .lock()
                .projects
                .iter()
                .find(|p| p.project_id == "metrics-test" && p.process_count >= 3)
                .cloned();
            if found.is_some() || Instant::now() > deadline {
                break found;
            }
            thread::sleep(Duration::from_millis(250));
        };
        let tree = found.expect("tree of at least three processes was never reported");
        let mut system = System::new();
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_memory(),
        );
        let shell_alone = system
            .process(Pid::from_u32(session.pid.unwrap()))
            .unwrap()
            .memory();
        assert!(
            tree.memory > shell_alone,
            "tree {} should exceed the main shell alone {shell_alone}",
            tree.memory
        );
        engine.shutdown();
    }
}
