use super::*;
use crate::health::{Interface, TabMemory};

const DAY: u64 = 86_400;
/// 2026-11-10 00:00 UTC.
const MIDNIGHT: u64 = 1_794_268_800;

fn utc_day(at: u64) -> String {
    crate::health::utc(at)[..10].to_owned()
}

fn folder() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("oluza-reports-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn open(dir: &Path, at: u64) -> Reports {
    Reports::open(dir.to_path_buf(), utc_day, "26200".into(), at)
}

fn on_disk(dir: &Path, date: &str) -> DayReport {
    DayReport::parse(&fs::read(dir.join(format!("{date}.json"))).unwrap()).unwrap()
}

fn now(at: u64, app: u64) -> Now {
    Now {
        at,
        app,
        app_working_set: app,
        handles: 400,
        threads: 30,
        interface: Interface {
            total: 2 * app,
            ..Interface::default()
        },
        tabs_total: 3 * app,
        sessions: 1,
        tabs: vec![TabMemory {
            id: "tab-1".into(),
            name: r"C:\Users\someone\secret-project".into(),
            private_bytes: 3 * app,
            processes: 2,
            top_process: Some("npm run dev --token=hunter2".into()),
        }],
    }
}

#[test]
fn dates_count_days_from_1970() {
    assert_eq!(days_of("1970-01-01"), Some(0));
    assert_eq!(days_of("2026-11-10"), Some((MIDNIGHT / DAY) as i64));
    assert_eq!(utc_day(MIDNIGHT), "2026-11-10");
    for bad in [
        "2026-13-01",
        "2026-1-01",
        "20261101xx",
        "2026/11/01",
        "abcd-ef-gh",
    ] {
        assert_eq!(days_of(bad), None, "{bad}");
    }
}

#[test]
fn a_run_across_midnight_closes_one_day_and_starts_the_next() {
    let dir = folder();
    let reports = open(&dir, MIDNIGHT - 180);
    reports.sample(&now(MIDNIGHT - 120, 100), 2);
    reports.sample(&now(MIDNIGHT - 60, 300), 3);
    reports.count(MIDNIGHT - 30, Count::Attention);
    reports.sample(&now(MIDNIGHT + 60, 50), 1);
    reports.count(MIDNIGHT + 90, Count::Stall);

    let before = on_disk(&dir, "2026-11-09");
    assert_eq!(before.starts, 1);
    assert_eq!(before.uptime_secs, 120);
    assert_eq!(before.memory.app.min, 100);
    assert_eq!(before.memory.app.average, 200);
    assert_eq!(before.memory.app.peak, 300);
    assert_eq!(before.memory.app.end, 300);
    assert_eq!(before.memory.interface.peak, 600);
    assert_eq!(before.peak_sessions, 3);
    assert_eq!(before.counts.attention_requests, 1);
    assert_eq!(before.counts.stalls, 0);

    let after = on_disk(&dir, "2026-11-10");
    // The app was already running: no start on the new day.
    assert_eq!(after.starts, 0);
    assert_eq!(after.uptime_secs, 120);
    assert_eq!(after.memory.app.samples, 1);
    assert_eq!(after.memory.app.end, 50);
    assert_eq!(after.peak_sessions, 1);
    assert_eq!(after.counts.stalls, 1);
    assert_eq!(
        after.events,
        vec![Event {
            at: MIDNIGHT + 90,
            kind: EventKind::Stall
        }]
    );
    assert_eq!(after.version, REPORT_VERSION);
    assert_eq!(after.windows_build, "26200");

    // The first start after midnight adds to the day's report; a gap while the
    // app was closed is not uptime.
    drop(reports);
    let again = open(&dir, MIDNIGHT + 3 * 3600);
    again.sample(&now(MIDNIGHT + 3 * 3600 + 60, 70), 1);
    let after = on_disk(&dir, "2026-11-10");
    assert_eq!(after.starts, 1);
    assert_eq!(after.uptime_secs, 180);
    assert_eq!(after.memory.app.samples, 2);
    assert_eq!(after.memory.app.min, 50);

    // A start on a day with no file yet writes one at once.
    drop(again);
    open(&dir, MIDNIGHT + DAY + 5);
    assert_eq!(on_disk(&dir, "2026-11-11").starts, 1);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn sessions_count_once_each_and_the_list_is_newest_first() {
    let dir = folder();
    let reports = open(&dir, MIDNIGHT - 60);
    reports.session_seen(MIDNIGHT - 50, "a");
    reports.session_seen(MIDNIGHT - 40, "a");
    reports.session_seen(MIDNIGHT - 30, "b");
    reports.count(MIDNIGHT - 20, Count::LeakWarning);
    reports.session_seen(MIDNIGHT + 10, "c");
    assert_eq!(on_disk(&dir, "2026-11-09").sessions_opened, 2);
    let rows = reports.list();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].date, "2026-11-10");
    assert_eq!(rows[0].sessions_opened, 1);
    assert!(!rows[0].flagged);
    assert_eq!(rows[1].date, "2026-11-09");
    assert_eq!(rows[1].leak_warnings, 1);
    assert!(rows[1].flagged);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn only_the_newest_90_days_are_kept() {
    let dir = folder();
    let today = MIDNIGHT + 12 * 3600;
    for back in 1..=120u64 {
        let date = utc_day(today - back * DAY);
        let report = DayReport::new(&date, "26200");
        fs::write(
            dir.join(format!("{date}.json")),
            serde_json::to_vec(&report).unwrap(),
        )
        .unwrap();
    }
    fs::write(dir.join("notes.txt"), "keep").unwrap();
    let reports = open(&dir, today);
    let files = report_files(&dir);
    assert_eq!(files.len(), KEEP_DAYS as usize);
    assert_eq!(files[0].0, utc_day(today - 89 * DAY));
    assert_eq!(files[files.len() - 1].0, "2026-11-10");
    assert!(dir.join("notes.txt").exists());
    assert_eq!(reports.list().len(), KEEP_DAYS as usize);

    // A run that crosses into a new day prunes too.
    reports.sample(&now(today + DAY, 1), 0);
    let files = report_files(&dir);
    assert_eq!(files.len(), KEEP_DAYS as usize);
    assert_eq!(files[0].0, utc_day(today - 88 * DAY));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_crash_is_on_disk_before_the_process_ends() {
    let dir = folder();
    let reports = Arc::new(open(&dir, MIDNIGHT + 10));
    let writer = reports.clone();
    let crashed = std::thread::spawn(move || {
        // What the panic hook does, then the panic itself.
        writer.count(MIDNIGHT + 20, Count::Panic);
        panic!("boom");
    })
    .join();
    assert!(crashed.is_err());
    // Nothing is flushed on drop: the process may never get there.
    std::mem::forget(reports);
    let report = on_disk(&dir, "2026-11-10");
    assert_eq!(report.counts.panics, 1);
    assert_eq!(
        report.events,
        vec![Event {
            at: MIDNIGHT + 20,
            kind: EventKind::Panic
        }]
    );
    assert!(report.summary().flagged);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_panic_while_the_report_is_busy_does_not_hang() {
    let dir = folder();
    let reports = open(&dir, MIDNIGHT);
    let held = reports.state.lock();
    let started = std::time::Instant::now();
    reports.count(MIDNIGHT + 1, Count::Panic);
    assert!(started.elapsed() < Duration::from_secs(5));
    drop(held);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn unreadable_or_newer_reports_are_not_used() {
    let dir = folder();
    fs::write(dir.join("2026-11-10.json"), b"{ not json").unwrap();
    open(&dir, MIDNIGHT + 5);
    assert_eq!(on_disk(&dir, "2026-11-10").starts, 1);
    let mut future = DayReport::new("2026-11-11", "1");
    future.version = REPORT_VERSION + 1;
    future.starts = 7;
    assert_eq!(
        DayReport::parse(&serde_json::to_vec(&future).unwrap()),
        None
    );
    fs::remove_dir_all(&dir).unwrap();
}

/// Every string in a report is a date, a version or a build number: never a
/// command line, a path, a name or output.
fn assert_private(json: &serde_json::Value) {
    match json {
        serde_json::Value::String(text) => {
            assert!(
                text.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+')),
                "a report holds text that may be a command line or a path: {text:?}"
            );
        }
        serde_json::Value::Array(items) => items.iter().for_each(assert_private),
        serde_json::Value::Object(fields) => {
            for (key, value) in fields {
                assert!(key.chars().all(|c| c.is_ascii_alphanumeric()), "{key}");
                assert_private(value);
            }
        }
        _ => {}
    }
}

#[test]
fn reports_hold_no_command_lines_paths_or_names() {
    let dir = folder();
    let reports = open(&dir, MIDNIGHT + 10);
    reports.sample(&now(MIDNIGHT + 60, 10 << 20), 1);
    reports.session_seen(MIDNIGHT + 61, r"C:\Users\someone\proj");
    for count in [
        Count::Panic,
        Count::Stall,
        Count::SshDisconnect,
        Count::Attention,
        Count::UpdateCheck,
        Count::UpdateInstall,
        Count::LeakWarning,
        Count::McpCall,
        Count::McpRefusal,
    ] {
        reports.count(MIDNIGHT + 70, count);
    }
    let raw = fs::read_to_string(dir.join("2026-11-10.json")).unwrap();
    for secret in [
        "someone",
        "secret-project",
        "npm",
        "hunter2",
        "tab-1",
        "proj",
    ] {
        assert!(!raw.contains(secret), "{secret}");
    }
    assert_private(&serde_json::from_str(&raw).unwrap());
    assert_private(&serde_json::to_value(reports.list()).unwrap());

    // The check itself catches a path and a command line.
    for leaked in [r"C:\Users\someone", "/home/someone", "git push --force"] {
        let mut report = reports.today();
        report.app_version = leaked.into();
        let value = serde_json::to_value(&report).unwrap();
        assert!(std::panic::catch_unwind(|| assert_private(&value)).is_err());
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn export_holds_every_report_and_the_csv() {
    let dir = folder();
    let reports = open(&dir, MIDNIGHT - 10);
    reports.sample(&now(MIDNIGHT + 10, 1), 0);
    let zip = reports.export("time,app\n").unwrap();
    let text = String::from_utf8_lossy(&zip);
    assert!(text.contains("reports/2026-11-09.json"));
    assert!(text.contains("reports/2026-11-10.json"));
    assert!(text.contains("memory-history.csv"));
    assert!(text.contains("time,app"));
    fs::remove_dir_all(&dir).unwrap();
}
