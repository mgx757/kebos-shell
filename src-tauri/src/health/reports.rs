//! Daily reports: `health/reports/YYYY-MM-DD.json`, one per local day, the
//! newest 90 days kept. Each holds the day's uptime, memory, peaks and event
//! counts, and the time of every crash and terminal stall. The file is written
//! atomically after each minute's sample and at once after each event, so a
//! crash still leaves a record.
//!
//! Privacy: only numbers, the date, the app version and the Windows build.
//! Never command lines, output, names or paths: nothing here takes text from a
//! session.
use super::{unix_now, zip, Now};
use crate::storage::write_atomic;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::Duration,
};

/// The report format this version reads and writes.
pub const REPORT_VERSION: u32 = 1;
pub const KEEP_DAYS: i64 = 90;
/// A day with a crash loop can't grow its file without end.
const MAX_EVENTS: usize = 500;
/// A longer gap between samples means the PC slept; it isn't uptime.
const MAX_TICK_SECS: u64 = 5 * 60;
/// The panic hook waits this long for a report another thread is writing.
const LOCK_WAIT: Duration = Duration::from_millis(500);
const MAX_REPORT_BYTES: u64 = 1024 * 1024;

/// One figure over the day.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Stat {
    pub min: u64,
    pub average: u64,
    pub peak: u64,
    /// The last sample of the day.
    pub end: u64,
    pub samples: u64,
}

impl Stat {
    fn add(&mut self, value: u64) {
        self.min = if self.samples == 0 {
            value
        } else {
            self.min.min(value)
        };
        let sum = u128::from(self.average) * u128::from(self.samples) + u128::from(value);
        self.samples += 1;
        self.average = u64::try_from(sum / u128::from(self.samples)).unwrap_or(u64::MAX);
        self.peak = self.peak.max(value);
        self.end = value;
    }
}

/// Private bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Memory {
    pub app: Stat,
    pub interface: Stat,
    pub tabs: Stat,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Counts {
    pub panics: u32,
    pub stalls: u32,
    pub ssh_disconnects: u32,
    pub attention_requests: u32,
    pub update_checks: u32,
    pub update_installs: u32,
    pub leak_warnings: u32,
    pub mcp_calls: u32,
    pub mcp_refusals: u32,
}

/// What happened. Panics and stalls are also kept with their time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Count {
    Panic,
    Stall,
    SshDisconnect,
    Attention,
    UpdateCheck,
    UpdateInstall,
    LeakWarning,
    McpCall,
    McpRefusal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EventKind {
    Panic,
    Stall,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// Unix seconds.
    pub at: u64,
    pub kind: EventKind,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DayReport {
    pub version: u32,
    /// Local `YYYY-MM-DD`.
    pub date: String,
    pub app_version: String,
    pub windows_build: String,
    pub uptime_secs: u64,
    pub starts: u32,
    pub memory: Memory,
    pub peak_handles: u32,
    pub peak_threads: u32,
    pub peak_sessions: u32,
    pub sessions_opened: u32,
    pub counts: Counts,
    pub events: Vec<Event>,
}

impl DayReport {
    fn new(date: &str, build: &str) -> Self {
        Self {
            version: REPORT_VERSION,
            date: date.into(),
            app_version: env!("CARGO_PKG_VERSION").into(),
            windows_build: build.into(),
            ..Self::default()
        }
    }

    /// `None` for a file that isn't a report this version can read.
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let report: Self = serde_json::from_slice(bytes).ok()?;
        (report.version >= 1 && report.version <= REPORT_VERSION && days_of(&report.date).is_some())
            .then_some(report)
    }

    fn count(&mut self, at: u64, count: Count) {
        let counts = &mut self.counts;
        let (field, event) = match count {
            Count::Panic => (&mut counts.panics, Some(EventKind::Panic)),
            Count::Stall => (&mut counts.stalls, Some(EventKind::Stall)),
            Count::SshDisconnect => (&mut counts.ssh_disconnects, None),
            Count::Attention => (&mut counts.attention_requests, None),
            Count::UpdateCheck => (&mut counts.update_checks, None),
            Count::UpdateInstall => (&mut counts.update_installs, None),
            Count::LeakWarning => (&mut counts.leak_warnings, None),
            Count::McpCall => (&mut counts.mcp_calls, None),
            Count::McpRefusal => (&mut counts.mcp_refusals, None),
        };
        *field = field.saturating_add(1);
        if let Some(kind) = event {
            if self.events.len() < MAX_EVENTS {
                self.events.push(Event { at, kind });
            }
        }
    }

    pub fn summary(&self) -> DaySummary {
        let c = &self.counts;
        DaySummary {
            date: self.date.clone(),
            uptime_secs: self.uptime_secs,
            starts: self.starts,
            app_peak: self.memory.app.peak,
            app_average: self.memory.app.average,
            interface_peak: self.memory.interface.peak,
            tabs_peak: self.memory.tabs.peak,
            peak_sessions: self.peak_sessions,
            sessions_opened: self.sessions_opened,
            panics: c.panics,
            stalls: c.stalls,
            leak_warnings: c.leak_warnings,
            ssh_disconnects: c.ssh_disconnects,
            mcp_calls: c.mcp_calls,
            mcp_refusals: c.mcp_refusals,
            flagged: c.panics > 0 || c.stalls > 0 || c.leak_warnings > 0,
        }
    }
}

/// A row of the Reports list.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DaySummary {
    pub date: String,
    pub uptime_secs: u64,
    pub starts: u32,
    pub app_peak: u64,
    pub app_average: u64,
    pub interface_peak: u64,
    pub tabs_peak: u64,
    pub peak_sessions: u32,
    pub sessions_opened: u32,
    pub panics: u32,
    pub stalls: u32,
    pub leak_warnings: u32,
    pub ssh_disconnects: u32,
    pub mcp_calls: u32,
    pub mcp_refusals: u32,
    /// A crash, a stall or a leak warning.
    pub flagged: bool,
}

/// Days since 1970-01-01 for `YYYY-MM-DD` (Howard Hinnant's days-from-civil).
pub fn days_of(date: &str) -> Option<i64> {
    let bytes = date.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let number = |range: std::ops::Range<usize>| -> Option<i64> {
        let part = date.get(range)?;
        if part.bytes().all(|b| b.is_ascii_digit()) {
            part.parse().ok()
        } else {
            None
        }
    };
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

/// The local date of `at`; UTC where the time zone can't be read.
pub fn local_day(at: u64) -> String {
    crate::platform::local_time(at)
        .and_then(|time| time.get(..10).map(str::to_owned))
        .filter(|day| days_of(day).is_some())
        .unwrap_or_else(|| super::utc(at)[..10].to_owned())
}

fn file_name(date: &str) -> String {
    format!("{date}.json")
}

/// The report files in `dir`, oldest first.
fn report_files(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut files: Vec<(String, PathBuf)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let date = name.strip_suffix(".json")?;
            days_of(date)?;
            Some((date.to_owned(), entry.path()))
        })
        .collect();
    files.sort();
    files
}

/// Deletes the reports older than the newest 90 days, counted back from
/// `today`. Returns how many were deleted.
pub fn prune(dir: &Path, today: &str) -> usize {
    let Some(today) = days_of(today) else {
        return 0;
    };
    report_files(dir)
        .into_iter()
        .filter(|(date, _)| days_of(date).is_some_and(|d| d <= today - KEEP_DAYS))
        .filter(|(_, path)| fs::remove_file(path).is_ok())
        .count()
}

fn read_report(path: &Path) -> Option<DayReport> {
    let size = fs::metadata(path).ok()?.len();
    if size > MAX_REPORT_BYTES {
        return None;
    }
    DayReport::parse(&fs::read(path).ok()?)
}

struct State {
    report: DayReport,
    /// Unix seconds of the last sample, or of the start.
    last_tick: u64,
    /// Sessions seen this run, so each counts as opened once.
    seen: HashSet<String>,
}

pub struct Reports {
    dir: PathBuf,
    day_of: fn(u64) -> String,
    build: String,
    state: Mutex<State>,
}

impl Reports {
    /// Opens today's report, counting this start, and prunes old ones.
    /// `day_of` turns Unix seconds into a `YYYY-MM-DD` day.
    pub fn open(dir: PathBuf, day_of: fn(u64) -> String, build: String, at: u64) -> Self {
        let date = day_of(at);
        let mut report = Self::load_or_new(&dir, &date, &build);
        report.starts = report.starts.saturating_add(1);
        let reports = Self {
            dir,
            day_of,
            build,
            state: Mutex::new(State {
                report,
                last_tick: at,
                seen: HashSet::new(),
            }),
        };
        reports.save(&reports.state.lock().report);
        prune(&reports.dir, &date);
        reports
    }

    fn load_or_new(dir: &Path, date: &str, build: &str) -> DayReport {
        let mut report = read_report(&dir.join(file_name(date)))
            .filter(|r| r.date == date)
            .unwrap_or_else(|| DayReport::new(date, build));
        report.version = REPORT_VERSION;
        report.app_version = env!("CARGO_PKG_VERSION").into();
        report.windows_build = build.into();
        report
    }

    fn save(&self, report: &DayReport) {
        let saved = fs::create_dir_all(&self.dir).and_then(|_| {
            let json = serde_json::to_vec_pretty(report).map_err(std::io::Error::other)?;
            write_atomic(&self.dir.join(file_name(&report.date)), &json)
        });
        if saved.is_err() {
            tracing::warn!("the daily health report could not be saved");
        }
    }

    /// Starts the next day's report when `at` is in a new day. The finished
    /// day's file is already on disk: every change is saved as it happens.
    fn roll(&self, state: &mut State, at: u64) {
        let date = (self.day_of)(at);
        if date != state.report.date {
            self.save(&state.report);
            state.report = Self::load_or_new(&self.dir, &date, &self.build);
            prune(&self.dir, &date);
        }
    }

    /// Records a minute's figures and the number of sessions open.
    pub fn sample(&self, now: &Now, sessions: u32) {
        let at = now.at;
        let mut state = self.state.lock();
        self.roll(&mut state, at);
        let gap = at.saturating_sub(state.last_tick);
        state.last_tick = at;
        let report = &mut state.report;
        if gap <= MAX_TICK_SECS {
            report.uptime_secs += gap;
        }
        report.memory.app.add(now.app);
        report.memory.interface.add(now.interface.total);
        report.memory.tabs.add(now.tabs_total);
        report.peak_handles = report.peak_handles.max(now.handles);
        report.peak_threads = report.peak_threads.max(now.threads);
        report.peak_sessions = report.peak_sessions.max(sessions);
        self.save(&state.report);
    }

    /// Counts an event and saves the report at once. Gives up rather than wait
    /// long, so a panic while the report is being written can't hang.
    pub fn count(&self, at: u64, count: Count) {
        let Some(mut state) = self.state.try_lock_for(LOCK_WAIT) else {
            return;
        };
        self.roll(&mut state, at);
        state.report.count(at, count);
        self.save(&state.report);
    }

    /// Counts a session the first time this run it is seen.
    pub fn session_seen(&self, at: u64, id: &str) {
        let mut state = self.state.lock();
        if state.seen.contains(id) {
            return;
        }
        state.seen.insert(id.to_owned());
        self.roll(&mut state, at);
        state.report.sessions_opened = state.report.sessions_opened.saturating_add(1);
        self.save(&state.report);
    }

    /// Today's report as it stands.
    pub fn today(&self) -> DayReport {
        self.state.lock().report.clone()
    }

    /// One row per day, newest first.
    pub fn list(&self) -> Vec<DaySummary> {
        let today = self.today();
        let mut rows: Vec<DaySummary> = report_files(&self.dir)
            .into_iter()
            .rev()
            .filter(|(date, _)| *date != today.date)
            .filter_map(|(_, path)| read_report(&path))
            .map(|r| r.summary())
            .collect();
        rows.insert(0, today.summary());
        rows.sort_by(|a, b| b.date.cmp(&a.date));
        rows
    }

    /// A `.zip` of every daily report and the memory history as CSV.
    pub fn export(&self, history_csv: &str) -> Option<Vec<u8>> {
        self.save(&self.state.lock().report);
        let mut entries: Vec<(String, Vec<u8>)> = report_files(&self.dir)
            .into_iter()
            .filter_map(|(date, path)| {
                read_report(&path)?;
                Some((
                    format!("reports/{}", file_name(&date)),
                    fs::read(path).ok()?,
                ))
            })
            .collect();
        entries.push(("memory-history.csv".into(), history_csv.as_bytes().to_vec()));
        zip::stored(&entries)
    }
}

static GLOBAL: OnceLock<Arc<Reports>> = OnceLock::new();

/// Makes `reports` the one the panic hook and the event sites write to.
pub fn install(reports: Arc<Reports>) {
    let _ = GLOBAL.set(reports);
}

/// The reports the app opened, if it has.
pub fn current() -> Option<Arc<Reports>> {
    GLOBAL.get().cloned()
}

/// Counts an event in today's report; nothing before the reports are open.
pub fn note(count: Count) {
    if let Some(reports) = GLOBAL.get() {
        reports.count(unix_now(), count);
    }
}

/// Counts a session the first time it is seen this run.
pub fn note_session(id: &str) {
    if let Some(reports) = GLOBAL.get() {
        reports.session_seen(unix_now(), id);
    }
}

#[cfg(test)]
mod tests;
