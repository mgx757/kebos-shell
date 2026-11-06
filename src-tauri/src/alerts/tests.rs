use super::*;
use crate::models::SessionInfo;

struct Fake {
    enabled: Mutex<bool>,
    rules: ProjectRules,
    sent: Mutex<Vec<Alert>>,
}

impl Host for Fake {
    fn enabled(&self) -> bool {
        *self.enabled.lock()
    }
    fn rules(&self, _: &str) -> Option<ProjectRules> {
        Some(self.rules.clone())
    }
    fn notify(&self, alert: Alert) {
        self.sent.lock().push(alert);
    }
}

fn setup(crash: bool, cpu: Option<u32>, memory_mb: Option<u32>) -> (Arc<Fake>, Alerts) {
    let host = Arc::new(Fake {
        enabled: Mutex::new(true),
        rules: ProjectRules {
            name: "api".into(),
            crash,
            cpu_percent: cpu,
            memory_mb,
        },
        sent: Mutex::new(vec![]),
    });
    (host.clone(), Alerts::new(host))
}

fn usage(cpu: f32, memory_mb: u64) -> Vec<ProjectResource> {
    vec![ProjectResource {
        project_id: "p1".into(),
        pid: 1,
        cpu,
        memory: memory_mb * MB,
        process_count: 1,
        ports: vec![],
    }]
}

fn exit(code: u32, stop_requested: bool, run_secs: u64) -> ExitEvent {
    let session: SessionInfo = serde_json::from_value(serde_json::json!({
        "id": "s1", "name": "api", "shell": "cmd", "directory": "C:\\", "permission": "user",
        "status": "exited", "pid": null, "projectId": "p1",
        "startedAt": now() - run_secs, "exitCode": code
    }))
    .unwrap();
    ExitEvent {
        session,
        stop_requested,
    }
}

fn sent(host: &Fake) -> usize {
    host.sent.lock().len()
}

#[test]
fn a_crash_alerts_once_even_when_restarts_fail_again() {
    let (host, alerts) = setup(true, None, None);
    alerts.on_exit(&exit(1, false, 2), false);
    alerts.on_exit(&exit(1, false, 2), false);
    alerts.on_exit(&exit(1, false, 2), false);
    assert_eq!(sent(&host), 1);
    assert!(host.sent.lock()[0].body.contains("code 1"));
    // A run that stayed up is a new episode.
    alerts.on_exit(&exit(1, false, 120), false);
    assert_eq!(sent(&host), 2);
}

#[test]
fn stops_clean_exits_shutdown_and_a_disabled_rule_do_not_alert() {
    let (host, alerts) = setup(true, None, None);
    alerts.on_exit(&exit(1, true, 5), false);
    alerts.on_exit(&exit(0, false, 5), false);
    alerts.on_exit(&exit(1, false, 5), true);
    assert_eq!(sent(&host), 0);
    let (host, alerts) = setup(false, None, None);
    alerts.on_exit(&exit(1, false, 5), false);
    assert_eq!(sent(&host), 0);
}

#[test]
fn a_clean_exit_ends_the_streak() {
    let (host, alerts) = setup(true, None, None);
    alerts.on_exit(&exit(1, false, 2), false);
    alerts.on_exit(&exit(0, false, 2), false);
    alerts.on_exit(&exit(1, false, 2), false);
    assert_eq!(sent(&host), 2);
}

#[test]
fn cpu_needs_thirty_seconds_and_rearms_after_thirty_seconds_below_eighty_percent() {
    let (host, alerts) = setup(false, Some(50), None);
    let t0 = Instant::now();
    let at = |s: u64| t0 + Duration::from_secs(s);
    alerts.observe(&usage(60.0, 1), at(0));
    alerts.observe(&usage(60.0, 1), at(29));
    assert_eq!(sent(&host), 0);
    // A dip below the limit restarts the 30 s window.
    alerts.observe(&usage(10.0, 1), at(30));
    alerts.observe(&usage(60.0, 1), at(31));
    alerts.observe(&usage(60.0, 1), at(60));
    assert_eq!(sent(&host), 0);
    alerts.observe(&usage(60.0, 1), at(61));
    assert_eq!(sent(&host), 1);
    // Still high: no second notification.
    alerts.observe(&usage(90.0, 1), at(200));
    assert_eq!(sent(&host), 1);
    // 45% is under the limit but not under 80% of it (40%): not re-armed.
    alerts.observe(&usage(45.0, 1), at(210));
    alerts.observe(&usage(45.0, 1), at(260));
    alerts.observe(&usage(60.0, 1), at(261));
    alerts.observe(&usage(60.0, 1), at(300));
    assert_eq!(sent(&host), 1);
    // Below 40% for 30 s re-arms it; then 30 s over fires again.
    alerts.observe(&usage(30.0, 1), at(310));
    alerts.observe(&usage(30.0, 1), at(340));
    alerts.observe(&usage(60.0, 1), at(341));
    alerts.observe(&usage(60.0, 1), at(371));
    assert_eq!(sent(&host), 2);
}

#[test]
fn memory_alerts_at_the_limit_and_follows_the_same_hysteresis() {
    let (host, alerts) = setup(false, None, Some(1000));
    let t0 = Instant::now();
    let at = |s: u64| t0 + Duration::from_secs(s);
    alerts.observe(&usage(0.0, 999), at(0));
    assert_eq!(sent(&host), 0);
    alerts.observe(&usage(0.0, 1000), at(2));
    alerts.observe(&usage(0.0, 1500), at(4));
    assert_eq!(sent(&host), 1);
    alerts.observe(&usage(0.0, 700), at(6));
    alerts.observe(&usage(0.0, 700), at(40));
    alerts.observe(&usage(0.0, 1000), at(42));
    assert_eq!(sent(&host), 2);
}

#[test]
fn the_global_switch_off_sends_nothing() {
    let (host, alerts) = setup(true, Some(10), Some(10));
    *host.enabled.lock() = false;
    let t0 = Instant::now();
    alerts.on_exit(&exit(1, false, 2), false);
    alerts.observe(&usage(99.0, 5000), t0);
    alerts.observe(&usage(99.0, 5000), t0 + Duration::from_secs(60));
    assert_eq!(sent(&host), 0);
}
