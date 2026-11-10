//! The app's own diagnostics log: `<app data>/diagnostics/oluza-shell-YYYY-MM-DD.log`,
//! one file per UTC day, the newest 7 kept. Level `info` in release builds and
//! `debug` in debug builds, or whatever `OLUZA_SHELL_LOG` names.
//!
//! Privacy: never log terminal input or output, project commands, environment
//! variables, or paths of user projects (a folder name can hold a user name);
//! log the session or project ID instead. Error messages are not logged either,
//! only their codes.
//!
//! Lines are written synchronously: logging is rare (no per-output events), and a
//! panic must reach the file even if the process ends right after it.
use crate::engine::now;
use parking_lot::Mutex;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};
use tracing::level_filters::LevelFilter;

const KEEP_FILES: usize = 7;
const PREFIX: &str = "oluza-shell-";

/// UTC `YYYY-MM-DD` for Unix seconds.
fn utc_date(seconds: u64) -> String {
    let stamp = crate::logs::utc_stamp(seconds);
    format!("{}-{}-{}", &stamp[0..4], &stamp[4..6], &stamp[6..8])
}

/// The diagnostics file of the given UTC day.
pub fn file_for(dir: &Path, seconds: u64) -> PathBuf {
    dir.join(format!("{PREFIX}{}.log", utc_date(seconds)))
}

/// Appends to the current day's file, switching (and pruning) when the day changes.
struct DailyFile {
    dir: PathBuf,
    date: String,
    file: Option<File>,
}

impl DailyFile {
    fn current(&mut self) -> io::Result<&mut File> {
        let today = utc_date(now());
        if self.file.is_none() || self.date != today {
            fs::create_dir_all(&self.dir)?;
            let file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(file_for(&self.dir, now()))?;
            self.file = Some(file);
            self.date = today;
            let removed = prune(&self.dir);
            if removed > 0 {
                let note = format!("diagnostics: deleted {removed} old diagnostics log(s)\n");
                if let Some(file) = self.file.as_mut() {
                    let _ = file.write_all(note.as_bytes());
                }
            }
        }
        self.file
            .as_mut()
            .ok_or_else(|| io::Error::other("diagnostics file is not open"))
    }
}

/// Keeps the newest `KEEP_FILES` diagnostics files. Returns how many were deleted.
fn prune(dir: &Path) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.starts_with(PREFIX) && name.ends_with(".log"))
        .collect();
    // The date in the name sorts the same way as time.
    names.sort_unstable_by(|a, b| b.cmp(a));
    names
        .iter()
        .skip(KEEP_FILES)
        .filter(|name| fs::remove_file(dir.join(name)).is_ok())
        .count()
}

#[derive(Clone)]
struct SharedFile(Arc<Mutex<DailyFile>>);

impl Write for SharedFile {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut daily = self.0.lock();
        daily.current()?.write_all(bytes)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        match self.0.lock().file.as_mut() {
            Some(file) => file.flush(),
            None => Ok(()),
        }
    }
}

fn level() -> LevelFilter {
    let configured = std::env::var("OLUZA_SHELL_LOG")
        .ok()
        .and_then(|value| value.trim().parse::<LevelFilter>().ok());
    configured.unwrap_or(if cfg!(debug_assertions) {
        LevelFilter::DEBUG
    } else {
        LevelFilter::INFO
    })
}

static FOLDER: OnceLock<PathBuf> = OnceLock::new();

/// Starts the diagnostics log in `<data>/diagnostics` and installs the panic hook.
/// Only the first call in a process takes effect; it returns the folder in use.
pub fn init(data: &Path) -> PathBuf {
    FOLDER
        .get_or_init(|| {
            let dir = data.join("diagnostics");
            let file = SharedFile(Arc::new(Mutex::new(DailyFile {
                dir: dir.clone(),
                date: String::new(),
                file: None,
            })));
            let _ = tracing_subscriber::fmt()
                .with_writer(move || file.clone())
                .with_ansi(false)
                .with_max_level(level())
                .try_init();
            install_panic_hook();
            dir
        })
        .clone()
}

/// Writes the panic message and location to the log, then runs the default hook.
fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|text| (*text).to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown panic".into());
        let location = info
            .location()
            .map(|at| format!("{}:{}", at.file(), at.line()))
            .unwrap_or_default();
        let thread = std::thread::current();
        tracing::error!(
            thread = thread.name().unwrap_or("unnamed"),
            location,
            "panic: {message}"
        );
        crate::health::reports::note(crate::health::reports::Count::Panic);
        default(info);
    }));
}

static RENDERER_FALLBACK_LOGGED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Notes, once per run, that terminals fell back to the DOM renderer. `reason`
/// comes from the page, so it is cut short and stripped of control characters.
pub fn log_renderer_fallback(reason: &str) {
    if RENDERER_FALLBACK_LOGGED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let reason = page_text(reason, 120);
    tracing::warn!(
        reason,
        "terminal renderer: WebGL unavailable, using the DOM renderer"
    );
}

/// Text from the page, cut short and stripped of control characters.
pub(crate) fn page_text(text: &str, limit: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(limit)
        .collect()
}

/// Stalls logged this run; a page in a loop can't fill the log.
static TERMINAL_STALLS_LOGGED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
const TERMINAL_STALLS_LIMIT: u32 = 20;

/// Notes that a terminal's write queue stopped and its output was released,
/// with the last page error the page caught, if any. Returns whether it was
/// logged.
pub fn log_terminal_stall(page_error: Option<&str>) -> bool {
    if TERMINAL_STALLS_LOGGED.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        >= TERMINAL_STALLS_LIMIT
    {
        return false;
    }
    let page_error = page_error.map_or_else(|| "none".to_string(), |e| page_text(e, 300));
    tracing::warn!(
        page_error,
        "terminal output stalled: no write callback for 5 s; output acknowledged"
    );
    true
}

/// Logs what the app started as: version, Windows build and elevation.
pub fn log_start() {
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        windows = sysinfo::System::long_os_version().unwrap_or_default(),
        build = sysinfo::System::kernel_version().unwrap_or_default(),
        elevated = crate::security::is_elevated(),
        "app started"
    );
}

#[cfg(test)]
mod tests;
