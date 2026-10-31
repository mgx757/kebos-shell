use crate::{
    engine::{now, Engine},
    models::{ProjectResource, ResourceSnapshot, SessionStatus},
    threads,
};
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    sync::{atomic::Ordering, Arc},
    thread,
    time::{Duration, Instant},
};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

/// Share of the whole machine used by `cpu_time` over `wall`, in percent.
fn cpu_percent(cpu_time: Duration, wall: Duration, cpus: usize) -> f32 {
    let capacity = wall.as_secs_f64() * cpus.max(1) as f64;
    if capacity <= 0.0 {
        return 0.0;
    }
    (cpu_time.as_secs_f64() / capacity * 100.0).min(100.0) as f32
}

pub fn start(
    engine: &Arc<Engine>,
    snapshot: Arc<Mutex<ResourceSnapshot>>,
    emit: impl Fn(ResourceSnapshot) + Send + 'static,
) -> std::io::Result<()> {
    let weak = Arc::downgrade(engine);
    threads::spawn("oluza-monitor", move || {
        let mut sampler = Sampler {
            system: System::new(),
            previous: HashMap::new(),
        };
        loop {
            let Some(engine) = weak.upgrade() else {
                break;
            };
            if engine.shutting_down.load(Ordering::Relaxed) {
                break;
            }
            // One failed sample is reported and skipped; sampling goes on.
            if threads::catch("the resource monitor", || {
                sampler.sample(&engine, &snapshot, &emit)
            })
            .is_err()
            {
                sampler.previous.clear();
            }
            drop(engine);
            thread::sleep(Duration::from_secs(2));
        }
    })
}

struct Sampler {
    system: System,
    /// Last (cumulative job CPU time, sample instant) per session.
    previous: HashMap<String, (Duration, Instant)>,
}

impl Sampler {
    fn sample(
        &mut self,
        engine: &Engine,
        snapshot: &Mutex<ResourceSnapshot>,
        emit: &impl Fn(ResourceSnapshot),
    ) {
        let Self { system, previous } = self;
        // The job's PIDs are read before the process table is refreshed, so every
        // PID in a tree is already in the table when its memory is summed.
        let sampled = Instant::now();
        let running: Vec<_> = engine
            .list()
            .into_iter()
            .filter(|s| s.status == SessionStatus::Running && s.project_id.is_some())
            .map(|s| {
                let tree = engine.tree_usage(&s.id);
                (s, tree)
            })
            .collect();
        system.refresh_cpu_usage();
        system.refresh_memory();
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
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
        let data = ResourceSnapshot {
            cpu: system.global_cpu_usage(),
            used_memory: system.used_memory(),
            total_memory: system.total_memory(),
            process_count: system.processes().len(),
            projects,
            sampled_at: now(),
        };
        *snapshot.lock() = data.clone();
        emit(data);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Shell;
    use std::time::Instant;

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
