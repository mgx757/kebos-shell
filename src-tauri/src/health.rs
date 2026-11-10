//! The Health page: the app watches its own memory. Once a minute it samples
//! this process, the WebView2 processes it started and each tab's process tree;
//! it keeps seven days of five-minute averages and peaks in
//! `health/history.bin`, and warns once when memory grows steadily.
//! Only numbers are stored: tab names live in memory, never in the file.
use crate::{
    engine::Engine,
    platform::{self, MemoryProbe, ProcessEntry},
    storage::write_atomic,
    threads,
};
use parking_lot::Mutex;
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub mod reports;
#[cfg(test)]
mod tests;
mod trim;
mod zip;

pub use trim::Trim;

pub const SAMPLE_INTERVAL: Duration = Duration::from_secs(60);
const BUCKET_SECS: u64 = 5 * 60;
const KEEP_SECS: u64 = 7 * 24 * 60 * 60;
/// Seven days of five-minute points.
pub const MAX_POINTS: usize = (KEEP_SECS / BUCKET_SECS) as usize;
/// Memory settles after a start; these points don't count for the leak watch.
const FRESH_SECS: u64 = 30 * 60;
const LEAK_WINDOW_SECS: u64 = 24 * 60 * 60;
const MB: f64 = 1024.0 * 1024.0;
const LEAK_BYTES_PER_HOUR: f64 = 20.0 * MB;
/// The line must explain most of the change, so noise alone never warns.
const LEAK_MIN_R2: f64 = 0.6;
/// At least two hours of settled points.
const LEAK_MIN_POINTS: usize = 24;

const MAGIC: &[u8; 4] = b"OLZH";
const FILE_VERSION: u16 = 1;
const HEADER_BYTES: usize = 4 + 2 + 2 + 4;
const POINT_BYTES: usize = 7 * 8 + 3 * 4;
const MAX_FILE_BYTES: usize = HEADER_BYTES + MAX_POINTS * POINT_BYTES + 8;

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// One sample, every figure in bytes except the counts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    /// Unix seconds.
    pub at: u64,
    pub app: u64,
    pub interface: u64,
    pub tabs: u64,
    pub handles: u32,
    pub threads: u32,
    /// Taken within 30 minutes of the app starting.
    pub fresh: bool,
}

/// Five minutes of samples: the average and the peak of each total.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Point {
    /// Unix seconds at the start of the five minutes.
    pub at: u64,
    pub app: u64,
    pub app_peak: u64,
    pub interface: u64,
    pub interface_peak: u64,
    pub tabs: u64,
    pub tabs_peak: u64,
    pub handles: u32,
    pub threads: u32,
    #[serde(skip)]
    pub fresh: bool,
}

#[derive(Clone, Copy)]
struct Bucket {
    start: u64,
    count: u64,
    sums: [u64; 3],
    peaks: [u64; 3],
    handles: u32,
    threads: u32,
    fresh: bool,
}

impl Bucket {
    fn new(sample: &Sample) -> Self {
        let values = [sample.app, sample.interface, sample.tabs];
        Self {
            start: sample.at - sample.at % BUCKET_SECS,
            count: 1,
            sums: values,
            peaks: values,
            handles: sample.handles,
            threads: sample.threads,
            fresh: sample.fresh,
        }
    }

    fn add(&mut self, sample: &Sample) {
        let values = [sample.app, sample.interface, sample.tabs];
        for ((sum, peak), value) in self.sums.iter_mut().zip(&mut self.peaks).zip(values) {
            *sum = sum.saturating_add(value);
            *peak = (*peak).max(value);
        }
        self.count += 1;
        self.handles = sample.handles;
        self.threads = sample.threads;
        self.fresh |= sample.fresh;
    }

    fn point(&self) -> Point {
        let average = |i: usize| self.sums[i] / self.count.max(1);
        Point {
            at: self.start,
            app: average(0),
            app_peak: self.peaks[0],
            interface: average(1),
            interface_peak: self.peaks[1],
            tabs: average(2),
            tabs_peak: self.peaks[2],
            handles: self.handles,
            threads: self.threads,
            fresh: self.fresh,
        }
    }
}

/// Seven days of five-minute points, oldest first, and the five minutes
/// still being filled.
#[derive(Default)]
pub struct History {
    points: VecDeque<Point>,
    bucket: Option<Bucket>,
}

impl History {
    /// Adds a sample; returns whether it closed a five-minute point.
    pub fn push(&mut self, sample: Sample) -> bool {
        let start = sample.at - sample.at % BUCKET_SECS;
        match &mut self.bucket {
            Some(bucket) if bucket.start == start => {
                bucket.add(&sample);
                false
            }
            // A clock that went back starts a new five minutes, and the
            // points after it are dropped so the history stays in order.
            current => {
                let closed = current.replace(Bucket::new(&sample));
                if let Some(bucket) = closed {
                    self.points.push_back(bucket.point());
                }
                while self.points.back().is_some_and(|p| p.at >= start) {
                    self.points.pop_back();
                }
                let oldest = start.saturating_sub(KEEP_SECS);
                while self.points.front().is_some_and(|p| p.at < oldest)
                    || self.points.len() > MAX_POINTS
                {
                    self.points.pop_front();
                }
                closed.is_some()
            }
        }
    }

    /// Every point, the five minutes being filled last.
    pub fn points(&self) -> Vec<Point> {
        let mut points: Vec<Point> = self.points.iter().copied().collect();
        points.extend(self.bucket.map(|b| b.point()));
        points
    }

    pub fn clear(&mut self) {
        self.points.clear();
        self.bucket = None;
    }

    /// The closed points: a header, fixed-size little-endian points and an
    /// FNV-1a checksum of everything before it.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER_BYTES + self.points.len() * POINT_BYTES + 8);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&FILE_VERSION.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(self.points.len() as u32).to_le_bytes());
        for p in &self.points {
            for value in [
                p.at,
                p.app,
                p.app_peak,
                p.interface,
                p.interface_peak,
                p.tabs,
                p.tabs_peak,
            ] {
                out.extend_from_slice(&value.to_le_bytes());
            }
            for value in [p.handles, p.threads, u32::from(p.fresh)] {
                out.extend_from_slice(&value.to_le_bytes());
            }
        }
        let sum = fnv1a(&out);
        out.extend_from_slice(&sum.to_le_bytes());
        out
    }

    /// `None` for anything but a whole file this version wrote.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < HEADER_BYTES + 8 || bytes.len() > MAX_FILE_BYTES {
            return None;
        }
        let (body, sum) = bytes.split_at(bytes.len() - 8);
        if fnv1a(body) != u64::from_le_bytes(sum.try_into().ok()?) || &body[..4] != MAGIC {
            return None;
        }
        let u16_at = |at: usize| {
            body.get(at..at + 2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
        };
        let u32_at = |at: usize| {
            body.get(at..at + 4)
                .and_then(|b| b.try_into().ok())
                .map(u32::from_le_bytes)
        };
        let u64_at = |at: usize| {
            body.get(at..at + 8)
                .and_then(|b| b.try_into().ok())
                .map(u64::from_le_bytes)
        };
        if u16_at(4)? != FILE_VERSION {
            return None;
        }
        let count = u32_at(8)? as usize;
        if count > MAX_POINTS || body.len() != HEADER_BYTES + count * POINT_BYTES {
            return None;
        }
        let mut points = VecDeque::with_capacity(count);
        for i in 0..count {
            let at = HEADER_BYTES + i * POINT_BYTES;
            let word = |n: usize| u64_at(at + n * 8);
            let small = |n: usize| u32_at(at + 56 + n * 4);
            let point = Point {
                at: word(0)?,
                app: word(1)?,
                app_peak: word(2)?,
                interface: word(3)?,
                interface_peak: word(4)?,
                tabs: word(5)?,
                tabs_peak: word(6)?,
                handles: small(0)?,
                threads: small(1)?,
                fresh: small(2)? != 0,
            };
            if points.back().is_some_and(|p: &Point| p.at >= point.at) {
                return None;
            }
            points.push_back(point);
        }
        Some(Self {
            points,
            bucket: None,
        })
    }

    /// The saved history. A missing file is an empty history; a damaged one is
    /// logged and replaced at the next save.
    pub fn load(path: &Path) -> Self {
        match fs::read(path) {
            Ok(bytes) => Self::decode(&bytes).unwrap_or_else(|| {
                tracing::warn!("health history was damaged; starting a new one");
                Self::default()
            }),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        write_atomic(path, &self.encode())
    }
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &b| {
        (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// A least-squares line through (hours, bytes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub per_hour: f64,
    /// How much of the change the line explains, 0 to 1.
    pub r2: f64,
}

pub fn fit_line(points: &[(f64, f64)]) -> Option<Fit> {
    if points.len() < 2 {
        return None;
    }
    let n = points.len() as f64;
    let mean_x = points.iter().map(|p| p.0).sum::<f64>() / n;
    let mean_y = points.iter().map(|p| p.1).sum::<f64>() / n;
    let (mut sxx, mut sxy, mut syy) = (0.0, 0.0, 0.0);
    for &(x, y) in points {
        sxx += (x - mean_x) * (x - mean_x);
        sxy += (x - mean_x) * (y - mean_y);
        syy += (y - mean_y) * (y - mean_y);
    }
    if sxx <= 0.0 {
        return None;
    }
    let per_hour = sxy / sxx;
    let r2 = if syy > 0.0 {
        (sxy * sxy) / (sxx * syy)
    } else {
        0.0
    };
    Some(Fit { per_hour, r2 })
}

/// The leak watch over the last 24 hours, in bytes per hour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Leak {
    pub app_per_hour: Option<f64>,
    pub interface_per_hour: Option<f64>,
    pub growing: bool,
}

pub fn leak_watch(points: &[Point], now: u64) -> Leak {
    let since = now.saturating_sub(LEAK_WINDOW_SECS);
    let settled: Vec<&Point> = points
        .iter()
        .filter(|p| p.at >= since && !p.fresh)
        .collect();
    let fit = |value: fn(&Point) -> u64| {
        if settled.len() < LEAK_MIN_POINTS {
            return None;
        }
        let series: Vec<(f64, f64)> = settled
            .iter()
            .map(|p| ((p.at - since) as f64 / 3600.0, value(p) as f64))
            .collect();
        fit_line(&series)
    };
    let app = fit(|p| p.app);
    let interface = fit(|p| p.interface);
    let grows = |fit: Option<Fit>| {
        fit.is_some_and(|f| f.per_hour > LEAK_BYTES_PER_HOUR && f.r2 >= LEAK_MIN_R2)
    };
    Leak {
        app_per_hour: app.map(|f| f.per_hour),
        interface_per_hour: interface.map(|f| f.per_hour),
        growing: grows(app) || grows(interface),
    }
}

/// What a WebView2 process does, from its `--type=` switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Browser,
    Renderer,
    Gpu,
    Utility,
    Other,
}

pub fn role_of(command_line: Option<&str>) -> Role {
    let Some(line) = command_line else {
        return Role::Other;
    };
    match line
        .split_whitespace()
        .find_map(|arg| arg.trim_matches('"').strip_prefix("--type="))
    {
        None => Role::Browser,
        Some("renderer") => Role::Renderer,
        Some("gpu-process") => Role::Gpu,
        Some("utility") => Role::Utility,
        Some(_) => Role::Other,
    }
}

/// The WebView2 processes this app started: each `msedgewebview2.exe` whose
/// parent is `own`, and everything below it.
pub fn webview_tree(table: &[ProcessEntry], own: u32) -> Vec<u32> {
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for entry in table {
        if entry.pid != entry.parent {
            children.entry(entry.parent).or_default().push(entry.pid);
        }
    }
    let mut found: Vec<u32> = table
        .iter()
        .filter(|e| e.parent == own && e.name.eq_ignore_ascii_case("msedgewebview2.exe"))
        .map(|e| e.pid)
        .collect();
    let mut seen: HashSet<u32> = found.iter().copied().collect();
    let mut next = 0;
    while next < found.len() {
        for &child in children.get(&found[next]).into_iter().flatten() {
            if seen.insert(child) {
                found.push(child);
            }
        }
        next += 1;
    }
    found
}

/// The WebView2 processes, summed and by role, in private bytes.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Interface {
    pub total: u64,
    pub browser: u64,
    pub renderer: u64,
    pub gpu: u64,
    pub utility: u64,
    pub other: u64,
    pub processes: u32,
}

/// One tab's process tree.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TabMemory {
    pub id: String,
    pub name: String,
    pub private_bytes: u64,
    pub processes: u32,
    pub top_process: Option<String>,
}

/// Sums a tab's processes; the one using the most memory names the tab's top
/// process. Processes that ended since the list was read are skipped.
pub fn tab_memory(
    id: &str,
    name: &str,
    pids: &[u32],
    memory_of: impl Fn(u32) -> Option<u64>,
    names: &HashMap<u32, &str>,
) -> TabMemory {
    let mut tab = TabMemory {
        id: id.into(),
        name: name.into(),
        ..TabMemory::default()
    };
    let mut top = (0u64, None);
    for &pid in pids {
        let Some(bytes) = memory_of(pid) else {
            continue;
        };
        tab.private_bytes += bytes;
        tab.processes += 1;
        if top.1.is_none() || bytes > top.0 {
            top = (bytes, names.get(&pid).map(|n| n.to_string()));
        }
    }
    tab.top_process = top.1;
    tab
}

/// The figures right now.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Now {
    /// Unix seconds.
    pub at: u64,
    pub app: u64,
    pub app_working_set: u64,
    pub handles: u32,
    pub threads: u32,
    pub interface: Interface,
    pub tabs_total: u64,
    /// Every session open, tabs and project commands.
    pub sessions: u32,
    /// Largest first.
    pub tabs: Vec<TabMemory>,
}

/// Reads the figures. Keeps each WebView2 process's role, so its command line
/// is read once.
#[derive(Default)]
pub struct Sampler {
    roles: HashMap<u32, Role>,
}

impl Sampler {
    pub fn sample(&mut self, engine: &Engine, probe: &dyn MemoryProbe) -> Now {
        let table = platform::process_table();
        let own = std::process::id();
        let names: HashMap<u32, &str> = table.iter().map(|e| (e.pid, e.name.as_str())).collect();
        let (memory, handles) = probe.own().unwrap_or_default();
        let mut now = Now {
            at: unix_now(),
            app: memory.private_bytes,
            app_working_set: memory.working_set,
            handles,
            threads: table.iter().find(|e| e.pid == own).map_or(0, |e| e.threads),
            ..Now::default()
        };
        let webview = webview_tree(&table, own);
        self.roles.retain(|pid, _| webview.contains(pid));
        for pid in webview {
            let Some(bytes) = probe.process(pid).map(|m| m.private_bytes) else {
                continue;
            };
            let role = *self
                .roles
                .entry(pid)
                .or_insert_with(|| role_of(probe.command_line(pid).as_deref()));
            let interface = &mut now.interface;
            interface.total += bytes;
            interface.processes += 1;
            *match role {
                Role::Browser => &mut interface.browser,
                Role::Renderer => &mut interface.renderer,
                Role::Gpu => &mut interface.gpu,
                Role::Utility => &mut interface.utility,
                Role::Other => &mut interface.other,
            } += bytes;
        }
        let sessions = engine.list();
        now.sessions = u32::try_from(sessions.len()).unwrap_or(u32::MAX);
        for session in sessions.into_iter().filter(|s| s.project_id.is_none()) {
            let Some(pids) = engine
                .tree_usage(&session.id)
                .map(|usage| usage.pids)
                .or_else(|| session.pid.map(|pid| vec![pid]))
            else {
                continue;
            };
            let tab = tab_memory(
                &session.id,
                &session.name,
                &pids,
                |pid| probe.process(pid).map(|m| m.private_bytes),
                &names,
            );
            now.tabs_total += tab.private_bytes;
            now.tabs.push(tab);
        }
        now.tabs
            .sort_by_key(|tab| std::cmp::Reverse(tab.private_bytes));
        now
    }
}

/// Unix seconds as `YYYY-MM-DDTHH:MM:SSZ`.
fn utc(at: u64) -> String {
    let (days, secs) = ((at / 86_400) as i64, at % 86_400);
    // Howard Hinnant's days-to-civil.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        secs / 3600,
        secs / 60 % 60,
        secs % 60
    )
}

/// The history as CSV: the five-minute averages, in bytes.
pub fn csv(points: &[Point]) -> String {
    let mut out = String::from(
        "time,app,interface,tabs,handles,threads
",
    );
    for p in points {
        out.push_str(&format!(
            "{},{},{},{},{},{}
",
            utc(p.at),
            p.app,
            p.interface,
            p.tabs,
            p.handles,
            p.threads
        ));
    }
    out
}

/// Everything the Health page shows.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub now: Option<Now>,
    pub history: Vec<Point>,
    pub leak: Leak,
}

/// The history, the latest figures and the leak watch, shared by the sampling
/// thread and the page's commands.
pub struct Health {
    path: PathBuf,
    started: Instant,
    history: Mutex<History>,
    latest: Mutex<Option<Now>>,
    leak: Mutex<Leak>,
    sampler: Mutex<Sampler>,
    warned: AtomicBool,
}

impl Health {
    pub fn open(data: &Path) -> Arc<Self> {
        let path = data.join("health").join("history.bin");
        let history = History::load(&path);
        let leak = leak_watch(&history.points(), unix_now());
        Arc::new(Self {
            path,
            started: Instant::now(),
            history: Mutex::new(history),
            latest: Mutex::new(None),
            leak: Mutex::new(leak),
            sampler: Mutex::new(Sampler::default()),
            warned: AtomicBool::new(false),
        })
    }

    /// Reads the figures now, without recording them.
    pub fn sample(&self, engine: &Engine) -> Now {
        self.sampler.lock().sample(engine, platform::memory())
    }

    /// Records `now`. Returns true the first time this run that memory is
    /// found growing steadily.
    pub fn record(&self, now: Now) -> bool {
        let sample = Sample {
            at: now.at,
            app: now.app,
            interface: now.interface.total,
            tabs: now.tabs_total,
            handles: now.handles,
            threads: now.threads,
            fresh: self.started.elapsed() < Duration::from_secs(FRESH_SECS),
        };
        *self.latest.lock() = Some(now);
        let mut history = self.history.lock();
        if !history.push(sample) {
            return false;
        }
        if history.save(&self.path).is_err() {
            tracing::warn!("the health history could not be saved");
        }
        let leak = leak_watch(&history.points(), sample.at);
        drop(history);
        *self.leak.lock() = leak;
        leak.growing && !self.warned.swap(true, Ordering::Relaxed)
    }

    pub fn report(&self) -> Report {
        Report {
            now: self.latest.lock().clone(),
            history: self.history.lock().points(),
            leak: *self.leak.lock(),
        }
    }

    pub fn csv(&self) -> String {
        csv(&self.history.lock().points())
    }

    pub fn clear(&self) -> std::io::Result<()> {
        let mut history = self.history.lock();
        history.clear();
        *self.leak.lock() = Leak::default();
        match fs::remove_file(&self.path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

/// Samples once a minute for as long as the app runs, hidden or not.
/// `on_sample` gets the new figures and whether memory just started growing.
pub fn start(
    engine: &Arc<Engine>,
    health: Arc<Health>,
    on_sample: impl Fn(Now, bool) + Send + 'static,
) -> std::io::Result<()> {
    let engine = Arc::downgrade(engine);
    threads::spawn("oluza-health", move || loop {
        let Some(engine) = engine.upgrade() else {
            return;
        };
        let now = health.sample(&engine);
        drop(engine);
        let growing = health.record(now.clone());
        on_sample(now, growing);
        std::thread::sleep(SAMPLE_INTERVAL);
    })
}
