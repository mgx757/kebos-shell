use crate::{
    engine::{now, Engine},
    models::{ProjectResource, ResourceSnapshot},
};
use std::{
    sync::{atomic::Ordering, Arc, Mutex},
    thread,
    time::Duration,
};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

pub fn start(
    engine: &Arc<Engine>,
    snapshot: Arc<Mutex<ResourceSnapshot>>,
    emit: impl Fn(ResourceSnapshot) + Send + 'static,
) {
    let weak = Arc::downgrade(engine);
    thread::spawn(move || {
        let mut system = System::new();
        loop {
            let Some(engine) = weak.upgrade() else {
                break;
            };
            if engine.shutting_down.load(Ordering::Relaxed) {
                break;
            }
            system.refresh_cpu_usage();
            system.refresh_memory();
            system.refresh_processes_specifics(
                ProcessesToUpdate::All,
                true,
                ProcessRefreshKind::nothing().with_cpu().with_memory(),
            );
            let projects = engine
                .list()
                .iter()
                .filter(|s| s.status == "running")
                .filter_map(|session| {
                    let project_id = session.project_id.as_ref()?;
                    let pid = session.pid?;
                    let process = system.process(Pid::from_u32(pid))?;
                    Some(ProjectResource {
                        project_id: project_id.clone(),
                        pid,
                        cpu: process.cpu_usage() / system.cpus().len().max(1) as f32,
                        memory: process.memory(),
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
            *snapshot.lock().unwrap() = data.clone();
            emit(data);
            drop(engine);
            thread::sleep(Duration::from_secs(2));
        }
    });
}
