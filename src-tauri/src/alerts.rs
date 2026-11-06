//! Project alerts: a notification when a run crashes or a project stays above a
//! CPU or memory limit. The rules live on each project; the global switch lives in
//! the settings. Each rule sends one notification per episode. After it fires, it
//! can fire again only once the value has stayed below 80% of its threshold for
//! 30 s. Time is passed in, so the windows can be tested without waiting.
use crate::{
    engine::{now, ExitEvent},
    models::ProjectResource,
    restart::is_unexpected_failure,
};
use parking_lot::Mutex;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};

/// CPU must stay at or above its limit this long before it counts.
pub const CPU_SUSTAIN: Duration = Duration::from_secs(30);
/// After firing, the value must stay under 80% of the limit this long.
pub const REARM_AFTER: Duration = Duration::from_secs(30);
/// A run that lasted this long is a new episode when it crashes.
const STABLE_RUN_SECS: u64 = 60;
const MB: u64 = 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectRules {
    pub name: String,
    pub crash: bool,
    pub cpu_percent: Option<u32>,
    pub memory_mb: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alert {
    pub project_id: String,
    pub title: String,
    pub body: String,
}

/// What alerts need from the application.
pub trait Host: Send + Sync {
    /// The global "Notifications" setting.
    fn enabled(&self) -> bool;
    /// The project's rules, or `None` if the project is gone.
    fn rules(&self, project_id: &str) -> Option<ProjectRules>;
    fn notify(&self, alert: Alert);
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Rule {
    Cpu,
    Memory,
}

#[derive(Default)]
struct Episode {
    over_since: Option<Instant>,
    below_since: Option<Instant>,
    fired: bool,
}

impl Episode {
    /// Feeds one reading; true when a notification is due.
    fn step(&mut self, value: f64, limit: f64, sustain: Duration, at: Instant) -> bool {
        if self.fired {
            if value < limit * 0.8 {
                let since = *self.below_since.get_or_insert(at);
                if at.duration_since(since) >= REARM_AFTER {
                    *self = Self::default();
                }
            } else {
                self.below_since = None;
            }
            return false;
        }
        if value < limit {
            self.over_since = None;
            return false;
        }
        let since = *self.over_since.get_or_insert(at);
        if at.duration_since(since) >= sustain {
            self.fired = true;
            self.below_since = None;
            return true;
        }
        false
    }
}

#[derive(Default)]
struct State {
    episodes: HashMap<(String, Rule), Episode>,
    /// Projects whose crash was already reported and that have not run well since.
    crashed: HashSet<String>,
}

pub struct Alerts {
    host: Arc<dyn Host>,
    state: Mutex<State>,
}

impl Alerts {
    pub fn new(host: Arc<dyn Host>) -> Self {
        Self {
            host,
            state: Mutex::new(State::default()),
        }
    }

    /// One monitor sample of the running projects.
    pub fn observe(&self, projects: &[ProjectResource], at: Instant) {
        let mut state = self.state.lock();
        state
            .episodes
            .retain(|(id, _), _| projects.iter().any(|p| &p.project_id == id));
        if !self.host.enabled() {
            return;
        }
        for project in projects {
            let Some(rules) = self.host.rules(&project.project_id) else {
                continue;
            };
            let readings = [
                (
                    Rule::Cpu,
                    rules.cpu_percent,
                    f64::from(project.cpu),
                    CPU_SUSTAIN,
                ),
                (
                    Rule::Memory,
                    rules.memory_mb,
                    (project.memory / MB) as f64,
                    Duration::ZERO,
                ),
            ];
            for (rule, limit, value, sustain) in readings {
                let key = (project.project_id.clone(), rule);
                let Some(limit) = limit else {
                    state.episodes.remove(&key);
                    continue;
                };
                let due = state.episodes.entry(key).or_default().step(
                    value,
                    f64::from(limit),
                    sustain,
                    at,
                );
                if due {
                    let (title, body) = match rule {
                        Rule::Cpu => (
                            format!("{} is using a lot of CPU", rules.name),
                            format!("At or above {limit}% for 30 seconds."),
                        ),
                        Rule::Memory => (
                            format!("{} is using a lot of memory", rules.name),
                            format!("At or above {limit} MB."),
                        ),
                    };
                    self.host.notify(Alert {
                        project_id: project.project_id.clone(),
                        title,
                        body,
                    });
                }
            }
        }
    }

    /// A process ended. Only an unexpected failure alerts, once per streak of
    /// quick failures (an automatic restart that fails again stays quiet).
    pub fn on_exit(&self, event: &ExitEvent, shutting_down: bool) {
        let session = &event.session;
        let Some(project_id) = session.project_id.as_deref() else {
            return;
        };
        let mut state = self.state.lock();
        let failed = is_unexpected_failure(session.exit_code, event.stop_requested, shutting_down);
        if !failed {
            // A clean exit or a stop that was asked for ends the streak.
            if !shutting_down {
                state.crashed.remove(project_id);
            }
            return;
        }
        let stable = now().saturating_sub(session.started_at) >= STABLE_RUN_SECS;
        if stable {
            state.crashed.remove(project_id);
        }
        if !self.host.enabled() || state.crashed.contains(project_id) {
            return;
        }
        let Some(rules) = self.host.rules(project_id).filter(|r| r.crash) else {
            return;
        };
        state.crashed.insert(project_id.to_string());
        let code = session.exit_code.unwrap_or_default();
        self.host.notify(Alert {
            project_id: project_id.to_string(),
            title: format!("{} stopped unexpectedly", rules.name),
            body: format!("It exited with code {code}."),
        });
    }
}

#[cfg(test)]
mod tests;
