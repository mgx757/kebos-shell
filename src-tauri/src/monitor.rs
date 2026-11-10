//! Resource monitor. Each sample refreshes only the processes of running
//! project trees (from their Job Objects), plus global CPU and memory, and
//! counts the system's processes with one cheap call. It samples every 2 s
//! while the window is visible and every 10 s while it is hidden or minimized.
//! While visible it also checks listening ports between samples, which keeps a
//! new port within 2 s of opening however long a sample takes.
//! Global CPU and memory have their own 1 s sampler (`start_system`).
//! Restart decisions never depend on it: they come from the exit hook.
use crate::{
    engine::{now, Engine, TreeUsage},
    history::HistorySample,
    models::{ProjectResource, ResourceSnapshot, SessionInfo, SessionStatus, SystemUsage},
    ports, threads,
};
use parking_lot::{Condvar, Mutex};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

pub const VISIBLE_INTERVAL: Duration = Duration::from_secs(2);
pub const HIDDEN_INTERVAL: Duration = Duration::from_secs(10);
const PORT_INTERVAL: Duration = Duration::from_secs(1);
const SYSTEM_INTERVAL: Duration = Duration::from_secs(1);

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
    /// Whether anything shows the global figures; when not, their sampler sleeps.
    system_wanted: AtomicBool,
}

impl MonitorControl {
    fn new() -> Self {
        Self {
            active: Mutex::new(true),
            changed: Condvar::new(),
            system_wanted: AtomicBool::new(true),
        }
    }

    /// Wakes or parks the global CPU, memory and GPU sampler.
    pub fn set_system_wanted(&self, wanted: bool) {
        let _guard = self.active.lock();
        if self.system_wanted.swap(wanted, Ordering::Relaxed) != wanted {
            self.changed.notify_all();
        }
    }

    fn system_wanted(&self) -> bool {
        self.system_wanted.load(Ordering::Relaxed)
    }

    /// Blocks while nothing wants the global figures, waking now and then so a
    /// shutdown is noticed.
    fn wait_until_system_wanted(&self) {
        let mut active = self.active.lock();
        let deadline = Instant::now() + Duration::from_secs(60);
        self.changed
            .wait_while_until(&mut active, |_| !self.system_wanted(), deadline);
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

    fn is_active(&self) -> bool {
        *self.active.lock()
    }

    /// Sleeps until the next check, or until the window becomes visible.
    fn sleep(&self) {
        self.sleep_for(PORT_INTERVAL);
    }

    /// Like `sleep`, with `visible` as the wait while the window is visible.
    fn sleep_for(&self, visible: Duration) {
        let mut active = self.active.lock();
        let was_active = *active;
        let interval = if was_active { visible } else { HIDDEN_INTERVAL };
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
                let data = if sampler.due() {
                    Some(sampler.sample(&engine))
                } else {
                    sampler.refresh_ports(&engine, &snapshot)
                };
                if let Some(data) = data {
                    *snapshot.lock() = data.clone();
                    emit(data);
                }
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

/// Samples global CPU and memory every second while the window is visible and
/// sends them in their own small event; the per-project sample stays at 2 s.
pub fn start_system(
    engine: &Arc<Engine>,
    control: &Arc<MonitorControl>,
    emit: impl Fn(SystemUsage) + Send + 'static,
) -> std::io::Result<()> {
    let weak = Arc::downgrade(engine);
    let control = control.clone();
    threads::spawn("oluza-system-usage", move || {
        let mut system = System::new();
        let mut gpu = crate::gpu::GpuSampler::new();
        loop {
            let Some(engine) = weak.upgrade() else {
                break;
            };
            if engine.shutting_down.load(Ordering::Relaxed) {
                break;
            }
            drop(engine);
            if !control.system_wanted() {
                control.wait_until_system_wanted();
                continue;
            }
            if control.is_active() {
                if let Err(error) = threads::catch("the system usage sampler", || {
                    let mut usage = system_usage(&mut system);
                    if threads::catch("the GPU sampler", || usage.gpu = gpu.sample()).is_err() {
                        gpu = crate::gpu::GpuSampler::new();
                    }
                    emit(usage);
                }) {
                    tracing::debug!(%error, "system usage sample failed");
                }
            }
            control.sleep_for(SYSTEM_INTERVAL);
        }
    })?;
    Ok(())
}

/// Global CPU from sysinfo, memory from `GlobalMemoryStatusEx`.
fn system_usage(system: &mut System) -> SystemUsage {
    system.refresh_cpu_usage();
    let (used_memory, total_memory) = physical_memory().unwrap_or_else(|| {
        system.refresh_memory();
        (system.used_memory(), system.total_memory())
    });
    SystemUsage {
        cpu: system.global_cpu_usage(),
        used_memory,
        total_memory,
        gpu: None,
    }
}

/// (used, total) physical memory in bytes.
#[cfg(windows)]
fn physical_memory() -> Option<(u64, u64)> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: an all-zero MEMORYSTATUSEX is valid; the length is set before the call.
    let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    status.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: `status` is writable and its length is set.
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
        return None;
    }
    Some((
        status.ullTotalPhys.saturating_sub(status.ullAvailPhys),
        status.ullTotalPhys,
    ))
}

#[cfg(not(windows))]
fn physical_memory() -> Option<(u64, u64)> {
    None
}

type RunningProject = (SessionInfo, Option<TreeUsage>);

/// Linux processes can't be measured from Windows: the UI shows "—".
fn running_projects(engine: &Engine) -> Vec<RunningProject> {
    engine
        .list()
        .into_iter()
        .filter(|s| {
            s.status == SessionStatus::Running && s.project_id.is_some() && !s.shell.is_wsl()
        })
        .map(|s| {
            let tree = engine.tree_usage(&s.id);
            (s, tree)
        })
        .collect()
}

/// The ports of each running project that has any. A project that does becomes
/// ready, and its ports are remembered for the next start.
fn observe_ports(engine: &Engine, running: &[RunningProject]) -> HashMap<String, Vec<u16>> {
    if running.is_empty() {
        return HashMap::new();
    }
    let listeners = ports::listeners().unwrap_or_else(|error| {
        tracing::debug!(%error, "could not read the listening ports");
        vec![]
    });
    running
        .iter()
        .filter_map(|(session, tree)| {
            let project_id = session.project_id.as_ref()?;
            let mut pids: Vec<u32> = session.pid.into_iter().collect();
            pids.extend(tree.iter().flat_map(|t| t.pids.iter().copied()));
            let held = ports::held_by(&listeners, &pids);
            if held.is_empty() {
                return None;
            }
            engine.mark_ready(&session.id);
            engine.ports.record(project_id, &session.id, &held);
            Some((project_id.clone(), ports::numbers(&held)))
        })
        .collect()
}

struct Sampler {
    system: System,
    /// Last (cumulative job CPU time, sample instant) per session.
    previous: HashMap<String, (Duration, Instant)>,
    last_sample: Option<Instant>,
}

impl Sampler {
    fn new() -> Self {
        Self {
            system: System::new(),
            previous: HashMap::new(),
            last_sample: None,
        }
    }

    fn due(&self) -> bool {
        self.last_sample
            .is_none_or(|at| at.elapsed() >= VISIBLE_INTERVAL)
    }

    /// The latest snapshot with new port lists, or `None` if no list changed.
    /// A port of a project that has no row yet takes a full sample, to add it.
    fn refresh_ports(
        &mut self,
        engine: &Engine,
        snapshot: &Mutex<ResourceSnapshot>,
    ) -> Option<ResourceSnapshot> {
        let mut found = observe_ports(engine, &running_projects(engine));
        let mut data = snapshot.lock().clone();
        let mut changed = false;
        for project in &mut data.projects {
            let ports = found.remove(&project.project_id).unwrap_or_default();
            if project.ports != ports {
                project.ports = ports;
                changed = true;
            }
        }
        if !found.is_empty() {
            return Some(self.sample(engine));
        }
        changed.then_some(data)
    }

    fn sample(&mut self, engine: &Engine) -> ResourceSnapshot {
        let Self {
            system,
            previous,
            last_sample,
        } = self;
        // The job's PIDs are read before the processes are refreshed, so every
        // PID in a tree has fresh figures when its memory is summed.
        let sampled = Instant::now();
        *last_sample = Some(sampled);
        let running = running_projects(engine);
        let mut found = observe_ports(engine, &running);
        let mut pids: Vec<Pid> = running
            .iter()
            .flat_map(|(session, tree)| {
                let tree = tree.as_ref().map(|t| t.pids.clone()).unwrap_or_default();
                session.pid.into_iter().chain(tree)
            })
            .map(Pid::from_u32)
            .collect();
        // sysinfo drops a dead process only if it is asked about that PID, and every
        // process it remembers keeps a handle open. Ask about all of them.
        pids.extend(system.processes().keys().copied());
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
        let projects: Vec<ProjectResource> = running
            .into_iter()
            .filter_map(|(session, tree)| {
                let project_id = session.project_id.as_ref()?;
                let pid = session.pid?;
                let ports = found.remove(project_id).unwrap_or_default();
                let main = system.process(Pid::from_u32(pid))?;
                // Whole-tree numbers come from the session's Job Object. Without one
                // (or if it can't be queried) only the main process is measured.
                let Some(tree) = tree else {
                    previous.remove(&session.id);
                    let cpu = main.cpu_usage() / cpus as f32;
                    let memory = main.memory();
                    engine.history.push(
                        project_id,
                        HistorySample {
                            cpu,
                            memory,
                            process_count: 1,
                        },
                    );
                    return Some(ProjectResource {
                        project_id: project_id.clone(),
                        pid,
                        cpu,
                        memory,
                        process_count: 1,
                        ports,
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
                engine.history.push(
                    project_id,
                    HistorySample {
                        cpu,
                        memory,
                        process_count: tree.pids.len(),
                    },
                );
                Some(ProjectResource {
                    project_id: project_id.clone(),
                    pid,
                    cpu,
                    memory,
                    process_count: tree.pids.len(),
                    ports,
                })
            })
            .collect();
        // A project that stopped has no history any more.
        let sampled_ids: Vec<&str> = projects.iter().map(|p| p.project_id.as_str()).collect();
        engine.history.keep_only(&sampled_ids);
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
    crate::platform::system_process_count().unwrap_or_default()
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
        let cheap = crate::platform::system_process_count().unwrap();
        let full = crate::platform::process_table().len();
        assert!(cheap > 10, "{cheap}");
        // Processes start and stop between the two calls; allow some drift.
        assert!(cheap.abs_diff(full) <= full / 10 + 5, "{cheap} vs {full}");
    }

    #[cfg(windows)]
    #[test]
    fn system_usage_reports_physical_memory() {
        let mut system = System::new();
        let usage = system_usage(&mut system);
        assert!(usage.total_memory > 1 << 30, "{usage:?}");
        assert!(usage.used_memory > 0 && usage.used_memory <= usage.total_memory);
    }

    /// The 1 s system sampler's own CPU, as a share of the machine.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn bench_system_usage_1s() {
        let cpus = std::thread::available_parallelism().map_or(1, |n| n.get());
        let mut system = System::new();
        let (wall, cpu) = (Instant::now(), crate::platform::current_thread_cpu());
        for _ in 0..20 {
            system_usage(&mut system);
            thread::sleep(SYSTEM_INTERVAL);
        }
        let used = crate::platform::current_thread_cpu() - cpu;
        let percent = used.as_secs_f64() / wall.elapsed().as_secs_f64() * 100.0 / cpus as f64;
        println!(
            "BENCH_RESULT {}",
            serde_json::json!({ "bench": "system-usage", "cpuPercentOfMachine": percent, "cpus": cpus })
        );
        assert!(percent < 2.0, "{percent}");
    }

    /// The monitor's own CPU with 10 projects running (`npm run bench:core`),
    /// including the 1 s port check.
    /// Also times the 0.2.1 refresh of every process at the same rate.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn bench_monitor_10_projects() {
        let engine = Engine::new(Arc::new(|_| {}));
        let root = std::env::temp_dir().to_string_lossy().into_owned();
        let command = "$l = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0); $l.Start(); Start-Process -WindowStyle Hidden ping -ArgumentList '-n','300','127.0.0.1'; Start-Sleep 300";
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
        let measure = |ticks: u32, every: Duration, work: &mut dyn FnMut()| {
            let (wall, cpu) = (Instant::now(), crate::platform::current_thread_cpu());
            for _ in 0..ticks {
                work();
                thread::sleep(every);
            }
            let used = crate::platform::current_thread_cpu() - cpu;
            used.as_secs_f64() / wall.elapsed().as_secs_f64() * 100.0 / cpus as f64
        };
        // The monitor's own loop: a tick every PORT_INTERVAL runs a full sample
        // when one is due and the port check otherwise, so this includes both.
        let mut sampler = Sampler::new();
        let snapshot = Mutex::new(sampler.sample(&engine));
        let mut projects = 0;
        let new = measure(20, PORT_INTERVAL, &mut || {
            if sampler.due() {
                let data = sampler.sample(&engine);
                projects = data.projects.len();
                *snapshot.lock() = data;
            } else if let Some(data) = sampler.refresh_ports(&engine, &snapshot) {
                *snapshot.lock() = data;
            }
        });
        assert_eq!(projects, 10);
        let with_ports = snapshot
            .lock()
            .projects
            .iter()
            .filter(|p| !p.ports.is_empty())
            .count();
        assert_eq!(with_ports, 10, "every project should hold a port");
        let mut system = System::new();
        let old = measure(10, VISIBLE_INTERVAL, &mut || {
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
                "portCheckMs": PORT_INTERVAL.as_millis() as u64,
                "cpuPercentOfMachine": new,
                "allProcessesCpuPercentOfMachine": old,
                "cpus": cpus,
            })
        );
        engine.shutdown();
    }

    /// Runs a project that listens on a free port and writes its number to a
    /// file, then checks the port shows within 2 s of the file appearing.
    #[cfg(windows)]
    fn port_is_detected_within_two_seconds(address: &str, project: &str) {
        use crate::models::Readiness;
        let changes = Arc::new(Mutex::new(Vec::new()));
        let seen = changes.clone();
        let engine = Engine::new(Arc::new(move |event| {
            if let crate::engine::EngineEvent::Changed(session) = event {
                seen.lock().push(session.readiness);
            }
        }));
        let snapshot = Arc::new(Mutex::new(ResourceSnapshot::default()));
        start(&engine, snapshot.clone(), |_| {}).unwrap();
        // The promise is about a running monitor; its first sample is the slowest.
        let deadline = Instant::now() + Duration::from_secs(30);
        while snapshot.lock().sampled_at == 0 {
            assert!(Instant::now() < deadline, "the monitor never sampled");
            thread::sleep(Duration::from_millis(10));
        }
        let file = std::env::temp_dir().join(format!("oluza-port-{}", uuid::Uuid::new_v4()));
        let command = format!(
            "$l = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::{address}, 0); \
             $l.Start(); Set-Content -LiteralPath '{}' $l.LocalEndpoint.Port; Start-Sleep 60",
            file.display()
        );
        let root = std::env::temp_dir().to_string_lossy().into_owned();
        let session = engine
            .spawn(
                Shell::Powershell,
                &root,
                Some(&command),
                Some(project.into()),
                None,
            )
            .unwrap();
        assert_eq!(session.readiness, Some(Readiness::Starting));
        let deadline = Instant::now() + Duration::from_secs(30);
        let port: u16 = loop {
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            if let Ok(port) = text.trim().parse() {
                break port;
            }
            assert!(Instant::now() < deadline, "the listener never started");
            thread::sleep(Duration::from_millis(10));
        };
        let opened = Instant::now();
        let listed = || {
            snapshot
                .lock()
                .projects
                .iter()
                .any(|p| p.project_id == project && p.ports == [port])
        };
        while !listed() {
            let waited = opened.elapsed();
            assert!(waited <= Duration::from_secs(2), "{waited:?}");
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(
            engine.list()[0].readiness,
            Some(Readiness::Ready),
            "ready flips with the first port"
        );
        assert!(changes.lock().contains(&Some(Readiness::Ready)));
        assert_eq!(engine.ports.recall(project).unwrap().0, [port]);
        engine.shutdown();
        let _ = std::fs::remove_file(file);
    }

    #[cfg(windows)]
    #[test]
    fn an_ipv4_listener_is_detected_and_makes_the_project_ready() {
        port_is_detected_within_two_seconds("Loopback", "port-v4");
    }

    #[cfg(windows)]
    #[test]
    fn an_ipv6_listener_is_detected_and_makes_the_project_ready() {
        port_is_detected_within_two_seconds("IPv6Loopback", "port-v6");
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
    fn a_process_that_ended_is_forgotten_with_its_handle() {
        let engine = Engine::new(Arc::new(|_| {}));
        let root = std::env::temp_dir().to_string_lossy().into_owned();
        let session = engine
            .spawn(
                Shell::Cmd,
                &root,
                Some("ping -n 60 127.0.0.1"),
                Some("forget-test".into()),
                None,
            )
            .unwrap();
        let pid = Pid::from_u32(session.pid.unwrap());
        let mut sampler = Sampler::new();
        sampler.sample(&engine);
        assert!(sampler.system.process(pid).is_some());
        engine.close(&session.id).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while crate::platform::process_alive(pid.as_u32()) {
            assert!(Instant::now() < deadline, "the session never ended");
            thread::sleep(Duration::from_millis(20));
        }
        sampler.sample(&engine);
        assert!(sampler.system.process(pid).is_none());
        engine.shutdown();
    }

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
