//! What the phone may see: the user's own local sessions, the projects, the
//! open ports and a few numbers about the machine. Administrator and SSH
//! sessions are left out, and no folder, command or variable leaves the app
//! (see the threat model, section 3c).
use super::AppState;
use crate::{
    models::{Permission, Readiness, SessionStatus as Status},
    platform,
    remote::{
        phone::{Seal, Snapshots},
        protocol::{Body, Health, PortInfo, ProjectInfo, ProjectState, SessionInfo, SessionStatus},
    },
};
use parking_lot::Mutex;
use std::{
    io,
    sync::Weak,
    time::{Duration, Instant},
};
use sysinfo::{MemoryRefreshKind, Pid, ProcessRefreshKind, ProcessesToUpdate, System};

impl AppState {
    /// Starts or stops the listener to match the settings. A failure (the
    /// port is taken, say) is kept in the status the settings page shows.
    pub(super) fn apply_phone(&self, settings: &crate::settings::Settings) {
        if let Err(error) = self
            .phone
            .set_enabled(settings.phone_access, settings.phone_port)
        {
            tracing::warn!("the phone listener did not start: {error}");
        }
    }
}

/// How long a snapshot is reused. The listener asks about once a second.
const KEEP: Duration = Duration::from_secs(2);

pub(super) struct PhoneSource {
    app: Weak<AppState>,
    cache: Mutex<Cache>,
}

struct Cache {
    taken: Option<Instant>,
    body: Body,
    version: u64,
    system: System,
}

impl PhoneSource {
    pub(super) fn new(app: Weak<AppState>) -> Self {
        Self {
            app,
            cache: Mutex::new(Cache {
                taken: None,
                body: empty(),
                version: 0,
                system: System::new(),
            }),
        }
    }

    /// Takes a new snapshot when the last one is old, and counts a new
    /// version when it differs.
    fn refresh(&self) -> (Body, u64) {
        let mut cache = self.cache.lock();
        if cache.taken.is_some_and(|at| at.elapsed() < KEEP) {
            return (cache.body.clone(), cache.version);
        }
        let body = match self.app.upgrade() {
            Some(app) => build(&app, &mut cache.system),
            None => empty(),
        };
        cache.taken = Some(Instant::now());
        if body != cache.body {
            cache.body = body;
            cache.version += 1;
        }
        (cache.body.clone(), cache.version)
    }
}

impl Snapshots for PhoneSource {
    fn snapshot(&self) -> Body {
        self.refresh().0
    }

    fn version(&self) -> u64 {
        self.refresh().1
    }
}

fn empty() -> Body {
    Body::Snapshot {
        projects: Vec::new(),
        sessions: Vec::new(),
        ports: Vec::new(),
        health: Health {
            app_memory_mb: 0,
            cpu_percent: 0,
            memory_used_percent: 0,
        },
    }
}

fn build(app: &AppState, system: &mut System) -> Body {
    // Only the user's own local sessions: an SSH session's output may hold
    // anything, and an administrator session is not the phone's business.
    let shown: Vec<_> = app
        .engine
        .list()
        .into_iter()
        .filter(|info| info.permission == Permission::User && !info.shell.is_ssh())
        .collect();
    let projects = app.store.lock().projects.clone();
    let projects = projects
        .into_iter()
        .map(|project| {
            let latest = shown
                .iter()
                .filter(|s| s.project_id.as_deref() == Some(project.id.as_str()))
                .max_by_key(|s| s.started_at);
            let state = match latest {
                Some(s) if s.status == Status::Starting => ProjectState::Starting,
                Some(s) if s.status == Status::Running => match s.readiness {
                    Some(Readiness::Starting) => ProjectState::Starting,
                    Some(Readiness::Ready) | None => ProjectState::Ready,
                },
                _ => ProjectState::Stopped,
            };
            ProjectInfo {
                id: project.id,
                name: project.name,
                state,
            }
        })
        .collect();
    let sessions = shown
        .iter()
        .map(|s| SessionInfo {
            id: s.id.clone(),
            name: s.name.clone(),
            shell: s.shell.id(),
            status: match s.status {
                Status::Exited => SessionStatus::Exited,
                Status::Starting | Status::Running => SessionStatus::Running,
            },
        })
        .collect();
    // A port that belongs to an administrator or SSH session is not listed.
    let hidden: Vec<String> = app
        .engine
        .list()
        .into_iter()
        .filter(|info| info.permission != Permission::User || info.shell.is_ssh())
        .map(|info| info.id)
        .collect();
    let ports = app
        .list_ports()
        .map(|rows| {
            rows.into_iter()
                .filter(|row| {
                    row.session_id
                        .as_ref()
                        .is_none_or(|id| !hidden.contains(id))
                })
                .map(|row| PortInfo {
                    port: row.port,
                    pid: row.pid,
                    process: row.process.unwrap_or_default(),
                })
                .collect()
        })
        .unwrap_or_default();
    Body::Snapshot {
        projects,
        sessions,
        ports,
        health: health(system),
    }
}

fn health(system: &mut System) -> Health {
    system.refresh_cpu_usage();
    system.refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram());
    let me = Pid::from_u32(std::process::id());
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[me]),
        true,
        ProcessRefreshKind::nothing().with_memory(),
    );
    let total = system.total_memory();
    let used = system.used_memory();
    let percent = |part: u64, whole: u64| -> u8 {
        if whole == 0 {
            0
        } else {
            u8::try_from((part.saturating_mul(100) / whole).min(100)).unwrap_or(100)
        }
    };
    let app_memory = system.process(me).map_or(0, |p| p.memory());
    Health {
        app_memory_mb: u32::try_from(app_memory / (1024 * 1024)).unwrap_or(u32::MAX),
        cpu_percent: u8::try_from(system.global_cpu_usage().round().clamp(0.0, 100.0) as u32)
            .unwrap_or(100),
        memory_used_percent: percent(used, total),
    }
}

/// The certificate's key is kept under the user's own Windows protection.
pub(super) struct Protected;

impl Seal for Protected {
    fn seal(&self, data: &[u8], entropy: &[u8]) -> io::Result<Vec<u8>> {
        platform::data_protector().protect(data, entropy)
    }

    fn unseal(&self, data: &[u8], entropy: &[u8]) -> io::Result<Vec<u8>> {
        platform::data_protector().unprotect(data, entropy)
    }
}
