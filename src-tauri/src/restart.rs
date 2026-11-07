//! Optional restart-on-failure for project runs (`Project.restart == OnFailure`).
//!
//! A run has *failed* when it exits non-zero and nobody stopped it: Stop, Restart,
//! project removal and app shutdown set an explicit `stop_requested` flag on the
//! process, so the exit code is never used to guess why it ended.
//!
//! Restarts wait 1 s, 2 s, then 4 s. After three failed restarts the supervisor
//! gives up. A run that stayed up for 60 s starts the count again. The restart itself
//! goes through [`Host::start_if`], which the app implements under that project's
//! own lock; cancelling takes the same lock, so a cancelled restart can never
//! slip through.
use crate::{
    engine::{now, Engine, ExitEvent},
    error::AppResult,
    i18n::{tr, Text},
    models::{Restart, RestartState, SessionInfo},
    threads,
};
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, OnceLock, Weak,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone)]
pub struct Policy {
    /// One delay per allowed restart, in order.
    pub backoff: Vec<Duration>,
    /// A run that lasted at least this long resets the restart count.
    pub stable_after: Duration,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            backoff: vec![
                Duration::from_secs(1),
                Duration::from_secs(2),
                Duration::from_secs(4),
            ],
            stable_after: Duration::from_secs(60),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    GiveUp,
    /// Restart number `attempt` (1-based) after `delay`.
    Retry {
        attempt: u32,
        delay: Duration,
    },
}

/// What to do after a failed run, given the restarts already used in this streak
/// and how long the failed run stayed up.
pub fn next_step(policy: &Policy, used: u32, uptime: Duration) -> Step {
    let used = if uptime >= policy.stable_after {
        0
    } else {
        used
    };
    match policy.backoff.get(used as usize) {
        Some(&delay) => Step::Retry {
            attempt: used + 1,
            delay,
        },
        None => Step::GiveUp,
    }
}

/// Whether an exit is a failure nobody asked for: a non-zero code, and not
/// Stop, Restart, removal or app shutdown. Alerts use the same definition.
pub fn is_unexpected_failure(code: Option<u32>, stop_requested: bool, shutting_down: bool) -> bool {
    code.is_some_and(|c| c != 0) && !stop_requested && !shutting_down
}

/// What the supervisor needs from the application.
pub trait Host: Send + Sync {
    /// The project's current restart setting, or `None` if the project is gone.
    fn restart_setting(&self, project_id: &str) -> Option<Restart>;
    /// Starts the project's next run unless `wanted()` is false. Implementations must
    /// hold the project's own operation lock around both the check and the start.
    fn start_if(
        &self,
        project_id: &str,
        wanted: &dyn Fn() -> bool,
    ) -> AppResult<Option<SessionInfo>>;
}

struct Pending {
    /// Restarts used so far in this streak.
    used: u32,
    token: u64,
}

pub struct Supervisor {
    engine: Weak<Engine>,
    policy: Policy,
    host: OnceLock<Arc<dyn Host>>,
    entries: Mutex<HashMap<String, Pending>>,
    tokens: AtomicU64,
}

impl Supervisor {
    /// Creates the supervisor and registers it for exit notifications. Restarts do
    /// nothing until [`Supervisor::attach_host`] is called.
    pub fn install(engine: &Arc<Engine>, policy: Policy) -> Arc<Self> {
        let supervisor = Arc::new(Self {
            engine: Arc::downgrade(engine),
            policy,
            host: OnceLock::new(),
            entries: Mutex::new(HashMap::new()),
            tokens: AtomicU64::new(0),
        });
        let hook = supervisor.clone();
        engine.add_exit_hook(Arc::new(move |event| hook.on_exit(event)));
        supervisor
    }

    pub fn attach_host(&self, host: Arc<dyn Host>) {
        let _ = self.host.set(host);
    }

    /// Cancels a scheduled restart and forgets the failure streak. Called when the
    /// user stops, starts, restarts, edits or removes the project.
    pub fn cancel(&self, project_id: &str) {
        self.entries.lock().remove(project_id);
        if let Some(engine) = self.engine.upgrade() {
            engine.clear_waiting_restart(project_id);
        }
    }

    fn is_current(&self, project_id: &str, token: u64) -> bool {
        self.entries
            .lock()
            .get(project_id)
            .is_some_and(|entry| entry.token == token)
    }

    fn on_exit(self: &Arc<Self>, event: ExitEvent) {
        let session = event.session;
        let Some(project_id) = session.project_id.clone() else {
            return;
        };
        let Some(engine) = self.engine.upgrade() else {
            return;
        };
        let Some(code) = session.exit_code else {
            return;
        };
        if code == 0 {
            // A clean exit ends the failure streak.
            self.entries.lock().remove(&project_id);
            return;
        }
        if event.stop_requested || engine.shutting_down.load(Ordering::SeqCst) {
            return;
        }
        let Some(host) = self.host.get().cloned() else {
            return;
        };
        if host.restart_setting(&project_id) != Some(Restart::OnFailure) {
            return;
        }
        let uptime = Duration::from_secs(now().saturating_sub(session.started_at));
        let token = self.tokens.fetch_add(1, Ordering::SeqCst) + 1;
        let step = {
            let mut entries = self.entries.lock();
            let used = entries.get(&project_id).map_or(0, |entry| entry.used);
            let step = next_step(&self.policy, used, uptime);
            match &step {
                Step::Retry { attempt, .. } => {
                    entries.insert(
                        project_id.clone(),
                        Pending {
                            used: *attempt,
                            token,
                        },
                    );
                }
                Step::GiveUp => {
                    entries.remove(&project_id);
                }
            }
            step
        };
        match step {
            Step::GiveUp => {
                tracing::info!(
                    project = project_id,
                    exit_code = code,
                    "automatic restart gave up"
                );
                engine.set_restart(&session.id, None, RestartState::GaveUp, None)
            }
            Step::Retry { attempt, delay } => {
                let due = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    + delay;
                tracing::info!(
                    project = project_id,
                    exit_code = code,
                    attempt,
                    delay_ms = delay.as_millis() as u64,
                    "automatic restart scheduled"
                );
                engine.set_restart(
                    &session.id,
                    None,
                    RestartState::Waiting,
                    Some(due.as_millis() as u64),
                );
                let this = self.clone();
                let failed = session.id.clone();
                let give_up = move |engine: &Weak<Engine>| {
                    if let Some(engine) = engine.upgrade() {
                        engine.set_restart(&failed, None, RestartState::GaveUp, None);
                    }
                };
                let (recover, unstarted) = (give_up.clone(), give_up);
                let weak = self.engine.clone();
                if threads::spawn_with(
                    "oluza-restart",
                    move || {
                        this.restart_later(&project_id, &session, token, attempt, delay, &*host)
                    },
                    move |_| recover(&weak),
                )
                .is_err()
                {
                    unstarted(&self.engine);
                }
            }
        }
    }

    fn restart_later(
        &self,
        project_id: &str,
        failed: &SessionInfo,
        token: u64,
        attempt: u32,
        delay: Duration,
        host: &dyn Host,
    ) {
        let deadline = Instant::now() + delay;
        loop {
            let Some(engine) = self.engine.upgrade() else {
                return;
            };
            if engine.shutting_down.load(Ordering::SeqCst) || !self.is_current(project_id, token) {
                return;
            }
            drop(engine);
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            thread::sleep((deadline - now).min(Duration::from_millis(50)));
        }
        let Some(engine) = self.engine.upgrade() else {
            return;
        };
        let code = failed.exit_code.unwrap_or_default();
        match host.start_if(project_id, &|| {
            !engine.shutting_down.load(Ordering::SeqCst) && self.is_current(project_id, token)
        }) {
            Ok(Some(next)) => {
                tracing::info!(
                    project = project_id,
                    session = next.id,
                    attempt,
                    "project restarted automatically"
                );
                engine.set_restart(&next.id, Some(attempt), RestartState::Idle, None);
                engine.note_session(
                    &next.id,
                    &tr(Text::Restarted {
                        code,
                        attempt,
                        of: self.policy.backoff.len(),
                    }),
                );
            }
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(
                    project = project_id,
                    code = error.code.as_str(),
                    "automatic restart failed; gave up"
                );
                self.entries.lock().remove(project_id);
                engine.note_session(
                    &failed.id,
                    &tr(Text::RestartFailed {
                        error: &error.message,
                    }),
                );
                engine.set_restart(&failed.id, None, RestartState::GaveUp, None);
            }
        }
    }
}

#[cfg(test)]
#[cfg(windows)]
mod tests {
    use super::*;
    use crate::models::{SessionStatus, Shell};
    use std::sync::atomic::AtomicUsize;

    fn quick() -> Policy {
        Policy {
            backoff: vec![
                Duration::from_millis(30),
                Duration::from_millis(60),
                Duration::from_millis(120),
            ],
            stable_after: Duration::from_secs(60),
        }
    }

    #[test]
    fn backoff_is_1_2_4_seconds_then_gives_up() {
        let policy = Policy::default();
        let short = Duration::from_secs(1);
        let steps: Vec<_> = (0..4).map(|used| next_step(&policy, used, short)).collect();
        assert_eq!(
            steps,
            vec![
                Step::Retry {
                    attempt: 1,
                    delay: Duration::from_secs(1)
                },
                Step::Retry {
                    attempt: 2,
                    delay: Duration::from_secs(2)
                },
                Step::Retry {
                    attempt: 3,
                    delay: Duration::from_secs(4)
                },
                Step::GiveUp,
            ]
        );
    }

    #[test]
    fn a_run_that_stayed_up_for_a_minute_resets_the_count() {
        let policy = Policy::default();
        assert_eq!(
            next_step(&policy, 3, Duration::from_secs(60)),
            Step::Retry {
                attempt: 1,
                delay: Duration::from_secs(1)
            }
        );
        assert_eq!(next_step(&policy, 3, Duration::from_secs(59)), Step::GiveUp);
    }

    /// Runs one project definition on a real engine.
    struct TestHost {
        engine: Weak<Engine>,
        setting: Restart,
        command: String,
        starts: AtomicUsize,
    }

    impl Host for TestHost {
        fn restart_setting(&self, _: &str) -> Option<Restart> {
            Some(self.setting)
        }

        fn start_if(
            &self,
            project_id: &str,
            wanted: &dyn Fn() -> bool,
        ) -> AppResult<Option<SessionInfo>> {
            if !wanted() {
                return Ok(None);
            }
            self.starts.fetch_add(1, Ordering::SeqCst);
            let engine = self
                .engine
                .upgrade()
                .ok_or_else(|| crate::error::AppError::not_found("engine is gone"))?;
            engine
                .spawn(
                    Shell::Powershell,
                    &std::env::temp_dir().to_string_lossy(),
                    Some(&self.command),
                    Some(project_id.into()),
                    None,
                )
                .map(Some)
        }
    }

    struct Fixture {
        engine: Arc<Engine>,
        supervisor: Arc<Supervisor>,
        host: Arc<TestHost>,
        project: String,
    }

    /// Starts the first run the way the app does, then lets the supervisor take over.
    fn fixture(setting: Restart, command: &str, policy: Policy) -> Fixture {
        let engine = Engine::new(Arc::new(|_| {}));
        let supervisor = Supervisor::install(&engine, policy);
        let host = Arc::new(TestHost {
            engine: Arc::downgrade(&engine),
            setting,
            command: command.into(),
            starts: AtomicUsize::new(0),
        });
        supervisor.attach_host(host.clone());
        let project = uuid::Uuid::new_v4().to_string();
        host.start_if(&project, &|| true).unwrap();
        Fixture {
            engine,
            supervisor,
            host,
            project,
        }
    }

    impl Fixture {
        fn session(&self) -> Option<SessionInfo> {
            self.engine
                .list()
                .into_iter()
                .filter(|s| s.project_id.as_deref() == Some(&self.project))
                .max_by_key(|s| s.restart_count)
        }

        fn wait_for(&self, what: &str, seconds: u64, done: impl Fn(&Fixture) -> bool) {
            let deadline = Instant::now() + Duration::from_secs(seconds);
            while !done(self) {
                assert!(Instant::now() < deadline, "timed out waiting for {what}");
                thread::sleep(Duration::from_millis(50));
            }
        }

        fn starts(&self) -> usize {
            self.host.starts.load(Ordering::SeqCst)
        }
    }

    #[test]
    fn exit_3_with_on_failure_runs_once_plus_three_restarts_then_gives_up() {
        let fixture = fixture(Restart::OnFailure, "exit 3", quick());
        fixture.wait_for("gave-up", 60, |f| {
            f.session()
                .is_some_and(|s| s.restart_state == RestartState::GaveUp)
        });
        let last = fixture.session().unwrap();
        assert_eq!(fixture.starts(), 4, "the first run plus three restarts");
        assert_eq!((last.restart_count, last.exit_code), (3, Some(3)));
        let note = {
            let output = fixture.engine.output(&last.id).unwrap();
            let bytes: Vec<u8> = output.chunks.iter().flat_map(|c| c.data.clone()).collect();
            String::from_utf8_lossy(&bytes).into_owned()
        };
        assert!(
            note.contains("restarted after exit code 3 — attempt 3 of 3"),
            "{note}"
        );
        // Nothing more happens once it gave up.
        thread::sleep(Duration::from_millis(600));
        assert_eq!(fixture.starts(), 4);
        fixture.engine.shutdown();
    }

    #[test]
    fn stopping_while_a_restart_is_waiting_cancels_it() {
        let slow = Policy {
            backoff: vec![Duration::from_secs(3)],
            stable_after: Duration::from_secs(60),
        };
        let fixture = fixture(Restart::OnFailure, "exit 1", slow);
        fixture.wait_for("waiting", 30, |f| {
            f.session()
                .is_some_and(|s| s.restart_state == RestartState::Waiting)
        });
        fixture.supervisor.cancel(&fixture.project);
        assert_eq!(fixture.session().unwrap().restart_state, RestartState::Idle);
        thread::sleep(Duration::from_secs(4));
        assert_eq!(fixture.starts(), 1, "the cancelled restart still ran");
        fixture.engine.shutdown();
    }

    #[test]
    fn never_does_not_restart() {
        let fixture = fixture(Restart::Never, "exit 3", quick());
        fixture.wait_for("exit", 30, |f| {
            f.session()
                .is_some_and(|s| s.status == SessionStatus::Exited)
        });
        thread::sleep(Duration::from_millis(800));
        assert_eq!(fixture.starts(), 1);
        assert_eq!(fixture.session().unwrap().restart_state, RestartState::Idle);
        fixture.engine.shutdown();
    }

    #[test]
    fn exit_0_does_not_restart() {
        let fixture = fixture(Restart::OnFailure, "exit 0", quick());
        fixture.wait_for("exit", 30, |f| {
            f.session()
                .is_some_and(|s| s.status == SessionStatus::Exited)
        });
        thread::sleep(Duration::from_millis(800));
        assert_eq!(fixture.starts(), 1);
        fixture.engine.shutdown();
    }

    #[test]
    fn an_explicit_stop_is_not_a_failure_even_though_it_exits_non_zero() {
        let fixture = fixture(Restart::OnFailure, "Start-Sleep 60", quick());
        let id = fixture.session().unwrap().id;
        fixture.engine.stop(&id).unwrap();
        fixture.wait_for("exit", 30, |f| {
            f.session()
                .is_some_and(|s| s.status == SessionStatus::Exited)
        });
        assert_ne!(fixture.session().unwrap().exit_code, Some(0));
        thread::sleep(Duration::from_millis(800));
        assert_eq!(fixture.starts(), 1, "Stop must not trigger a restart");
        fixture.engine.shutdown();
    }
}
