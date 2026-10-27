//! Saved project run logs: `<data dir>/logs/<projectId>/<UTC stamp>-<sessionId>.log`
//! with a same-name `.json` metadata file. Only project runs are saved; interactive
//! terminal sessions never reach this module.
//!
//! The output reader must never wait for the disk, so it only does a non-blocking
//! `try_send` into a bounded queue. One writer thread per run drains the queue,
//! flushes about every `flush_interval`, and finishes the run when the sender is
//! closed. Bytes that do not fit in the queue are counted and reported in the log
//! with a single marker once there is room again.
use crate::{engine::now, models::Shell};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, BufWriter, Read, Seek, SeekFrom, Write},
    path::PathBuf,
    sync::{
        mpsc::{self, RecvTimeoutError, SyncSender},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

pub const RUN_LIMIT_BYTES: u64 = 20 * 1024 * 1024;
pub const KEEP_RUNS: usize = 20;
pub const PROJECT_LIMIT_BYTES: u64 = 200 * 1024 * 1024;
pub const FLUSH_INTERVAL: Duration = Duration::from_millis(500);
/// Messages (each at most one 16 KiB read) the reader can queue before it drops bytes.
pub const QUEUE_MESSAGES: usize = 256;
pub const READ_TAIL_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Clone, Copy)]
pub struct Limits {
    pub run_bytes: u64,
    pub keep_runs: usize,
    pub project_bytes: u64,
    pub flush_interval: Duration,
    pub queue_messages: usize,
    pub read_tail_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            run_bytes: RUN_LIMIT_BYTES,
            keep_runs: KEEP_RUNS,
            project_bytes: PROJECT_LIMIT_BYTES,
            flush_interval: FLUSH_INTERVAL,
            queue_messages: QUEUE_MESSAGES,
            read_tail_bytes: READ_TAIL_BYTES,
        }
    }
}

/// Contents of a run's `.json` file.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RunMeta {
    pub started_at: u64,
    pub ended_at: Option<u64>,
    pub exit_code: Option<u32>,
    pub bytes: u64,
    pub truncated: bool,
    pub command: String,
    pub shell: Shell,
    /// The app died before the run ended: `ended_at` stays null.
    #[serde(default)]
    pub interrupted: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunLogInfo {
    pub log_id: String,
    #[serde(flatten)]
    pub meta: RunMeta,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogContents {
    pub text: String,
    /// Earlier output exists in the file but only the last part is returned.
    pub truncated_head: bool,
}

#[derive(Clone)]
pub struct LogStore {
    root: PathBuf,
    limits: Limits,
}

fn valid_project_id(id: &str) -> bool {
    id.len() == 36
        && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
        && uuid::Uuid::parse_str(id).is_ok()
}

/// `YYYYMMDDTHHMMSSZ-<session uuid>`, exactly.
fn valid_log_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    id.len() == 16 + 1 + 36
        && bytes[..8].iter().all(u8::is_ascii_digit)
        && bytes[8] == b'T'
        && bytes[9..15].iter().all(u8::is_ascii_digit)
        && bytes[15] == b'Z'
        && bytes[16] == b'-'
        && valid_project_id(&id[17..])
}

/// UTC `YYYYMMDDTHHMMSSZ` for Unix seconds (civil-from-days, no date crate needed).
fn utc_stamp(seconds: u64) -> String {
    let days = (seconds / 86_400) as i64;
    let rest = seconds % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}{month:02}{day:02}T{:02}{:02}{:02}Z",
        rest / 3_600,
        (rest % 3_600) / 60,
        rest % 60
    )
}

fn write_meta(path: &std::path::Path, meta: &RunMeta) -> io::Result<()> {
    let temp = path.with_extension("json.tmp");
    let mut file = fs::File::create(&temp)?;
    file.write_all(&serde_json::to_vec_pretty(meta).map_err(io::Error::other)?)?;
    file.sync_all()?;
    drop(file);
    fs::rename(temp, path)
}

fn read_meta(path: &std::path::Path) -> Option<RunMeta> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

fn dim_note(text: &str) -> String {
    format!("\r\n\x1b[2m[OLUZA: {text}]\x1b[0m\r\n")
}

impl LogStore {
    pub fn new(root: PathBuf) -> Self {
        Self::with_limits(root, Limits::default())
    }

    pub fn with_limits(root: PathBuf, limits: Limits) -> Self {
        Self { root, limits }
    }

    fn project_dir(&self, project_id: &str) -> Result<PathBuf, String> {
        if valid_project_id(project_id) {
            Ok(self.root.join(project_id))
        } else {
            Err("Invalid project ID.".into())
        }
    }

    /// Creates the run's files and its writer thread. The `.json` file is written now,
    /// without `endedAt`, so a run the app never got to finish can be recognised later.
    pub fn start_run(
        &self,
        project_id: &str,
        session_id: &str,
        started_at: u64,
        command: &str,
        shell: Shell,
    ) -> Result<RunLog, String> {
        let dir = self.project_dir(project_id)?;
        let log_id = format!("{}-{session_id}", utc_stamp(started_at));
        if !valid_log_id(&log_id) {
            return Err("Invalid session ID.".into());
        }
        fs::create_dir_all(&dir).map_err(|e| format!("Cannot create log folder: {e}"))?;
        let file = fs::File::create_new(dir.join(format!("{log_id}.log")))
            .map_err(|e| format!("Cannot create run log: {e}"))?;
        let meta = RunMeta {
            started_at,
            ended_at: None,
            exit_code: None,
            bytes: 0,
            truncated: false,
            command: command.into(),
            shell,
            interrupted: false,
        };
        let meta_path = dir.join(format!("{log_id}.json"));
        write_meta(&meta_path, &meta).map_err(|e| format!("Cannot write run metadata: {e}"))?;
        let (tx, rx) = mpsc::sync_channel(self.limits.queue_messages.max(1));
        let shared = Arc::new(Shared {
            producer: Mutex::new(Producer {
                tx: Some(tx),
                dropped: 0,
            }),
            ending: Mutex::new((None, 0)),
        });
        let writer = Writer {
            rx,
            shared: shared.clone(),
            out: BufWriter::new(file),
            meta,
            meta_path,
            store: self.clone(),
            dir,
        };
        thread::Builder::new()
            .name("oluza-run-log".into())
            .spawn(move || writer.run())
            .map_err(|e| format!("Cannot start log writer: {e}"))?;
        Ok(RunLog { shared })
    }

    /// Saved runs of a project, newest first.
    pub fn list(&self, project_id: &str) -> Result<Vec<RunLogInfo>, String> {
        let dir = self.project_dir(project_id)?;
        let Ok(entries) = fs::read_dir(&dir) else {
            return Ok(vec![]);
        };
        let mut runs: Vec<_> = entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let log_id = name.strip_suffix(".json")?;
                if !valid_log_id(log_id) {
                    return None;
                }
                Some(RunLogInfo {
                    log_id: log_id.into(),
                    meta: read_meta(&entry.path())?,
                })
            })
            .collect();
        runs.sort_by(|a, b| b.log_id.cmp(&a.log_id));
        Ok(runs)
    }

    /// The last `read_tail_bytes` of a run's log, starting at a line boundary.
    pub fn read(&self, project_id: &str, log_id: &str) -> Result<LogContents, String> {
        let dir = self.project_dir(project_id)?;
        if !valid_log_id(log_id) {
            return Err("Invalid log ID.".into());
        }
        let mut file = fs::File::open(dir.join(format!("{log_id}.log")))
            .map_err(|_| "This log was not found. It may have been removed.".to_string())?;
        let length = file.metadata().map_err(|e| e.to_string())?.len();
        let start = length.saturating_sub(self.limits.read_tail_bytes);
        file.seek(SeekFrom::Start(start))
            .map_err(|e| e.to_string())?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        if start > 0 {
            if let Some(newline) = bytes.iter().position(|&b| b == b'\n') {
                bytes.drain(..=newline);
            }
        }
        Ok(LogContents {
            text: String::from_utf8_lossy(&bytes).into_owned(),
            truncated_head: start > 0,
        })
    }

    /// The project's log folder, created if needed, for Explorer to open.
    pub fn folder(&self, project_id: &str) -> Result<PathBuf, String> {
        let dir = self.project_dir(project_id)?;
        fs::create_dir_all(&dir).map_err(|e| format!("Cannot create log folder: {e}"))?;
        Ok(dir)
    }

    pub fn remove_project(&self, project_id: &str) -> Result<(), String> {
        let dir = self.project_dir(project_id)?;
        // A writer that is still finishing its last run can briefly hold a file open.
        let mut last = None;
        for _ in 0..5 {
            match fs::remove_dir_all(&dir) {
                Ok(()) => return Ok(()),
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(e) => last = Some(e),
            }
            thread::sleep(Duration::from_millis(100));
        }
        Err(format!(
            "Cannot delete the project's logs: {}",
            last.map(|e| e.to_string()).unwrap_or_default()
        ))
    }

    /// App start: a run with no `endedAt` cannot still be running, so mark it
    /// interrupted; remove files that belong to no run; apply retention.
    pub fn recover_and_prune(&self) {
        let Ok(projects) = fs::read_dir(&self.root) else {
            return;
        };
        for project in projects.flatten() {
            let name = project.file_name().to_string_lossy().into_owned();
            if !valid_project_id(&name) || !project.path().is_dir() {
                continue;
            }
            let dir = project.path();
            let Ok(files) = fs::read_dir(&dir) else {
                continue;
            };
            for file in files.flatten() {
                let file_name = file.file_name().to_string_lossy().into_owned();
                let path = file.path();
                if file_name.ends_with(".tmp") {
                    let _ = fs::remove_file(path);
                } else if let Some(log_id) = file_name.strip_suffix(".json") {
                    if let Some(mut meta) = read_meta(&path) {
                        if valid_log_id(log_id) && meta.ended_at.is_none() && !meta.interrupted {
                            meta.interrupted = true;
                            let _ = write_meta(&path, &meta);
                        }
                    }
                } else if let Some(log_id) = file_name.strip_suffix(".log") {
                    if !dir.join(format!("{log_id}.json")).is_file() {
                        let _ = fs::remove_file(path);
                    }
                }
            }
            self.prune(&dir);
        }
    }

    /// Keeps the newest `keep_runs` runs and at most `project_bytes` per project.
    /// The newest run is always kept, even when it alone is over the size limit.
    fn prune(&self, dir: &std::path::Path) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        let mut runs: Vec<(String, u64)> = entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let log_id = name.strip_suffix(".json")?.to_string();
                if !valid_log_id(&log_id) {
                    return None;
                }
                let size = |extension: &str| {
                    fs::metadata(dir.join(format!("{log_id}.{extension}")))
                        .map(|m| m.len())
                        .unwrap_or(0)
                };
                let total = size("json") + size("log");
                Some((log_id, total))
            })
            .collect();
        runs.sort_by(|a, b| b.0.cmp(&a.0));
        let mut kept = 0usize;
        let mut total = 0u64;
        for (log_id, size) in runs {
            let keep = kept == 0
                || (kept < self.limits.keep_runs && total + size <= self.limits.project_bytes);
            if keep {
                kept += 1;
                total += size;
            } else {
                let _ = fs::remove_file(dir.join(format!("{log_id}.log")));
                let _ = fs::remove_file(dir.join(format!("{log_id}.json")));
            }
        }
    }
}

enum Message {
    Data(Vec<u8>),
    /// Bytes the reader had to drop because the queue was full.
    Dropped(u64),
}

struct Producer {
    tx: Option<SyncSender<Message>>,
    dropped: u64,
}

struct Shared {
    producer: Mutex<Producer>,
    /// Exit code and bytes still unsaved when the run ended, read by the writer
    /// after the sender is closed.
    ending: Mutex<(Option<u32>, u64)>,
}

/// Handle used by the engine to feed one run's output to its writer thread.
pub struct RunLog {
    shared: Arc<Shared>,
}

impl RunLog {
    /// Never blocks: when the queue is full the bytes are counted, not stored.
    pub fn write(&self, bytes: &[u8]) {
        let mut producer = self.shared.producer.lock().unwrap();
        let Producer { tx, dropped } = &mut *producer;
        let Some(tx) = tx.as_ref() else {
            return;
        };
        if *dropped > 0 {
            if tx.try_send(Message::Dropped(*dropped)).is_err() {
                *dropped += bytes.len() as u64;
                return;
            }
            *dropped = 0;
        }
        if tx.try_send(Message::Data(bytes.to_vec())).is_err() {
            *dropped += bytes.len() as u64;
        }
    }

    /// Ends the run. Closing the sender is the signal; the writer writes the
    /// final metadata and applies retention on its own thread.
    pub fn finish(&self, exit_code: Option<u32>) {
        let mut producer = self.shared.producer.lock().unwrap();
        if let Some(tx) = producer.tx.take() {
            *self.shared.ending.lock().unwrap() = (exit_code, producer.dropped);
            producer.dropped = 0;
            drop(tx);
        }
    }
}

impl Drop for RunLog {
    fn drop(&mut self) {
        self.finish(None);
    }
}

struct Writer {
    rx: mpsc::Receiver<Message>,
    shared: Arc<Shared>,
    out: BufWriter<fs::File>,
    meta: RunMeta,
    meta_path: PathBuf,
    store: LogStore,
    dir: PathBuf,
}

impl Writer {
    fn run(mut self) {
        let limit = self.store.limits.run_bytes;
        let interval = self.store.limits.flush_interval;
        let mut written = 0u64;
        let mut failed = false;
        let mut last_flush = Instant::now();
        loop {
            match self.rx.recv_timeout(interval) {
                Ok(message) => {
                    let bytes = match message {
                        Message::Data(bytes) => bytes,
                        Message::Dropped(count) => {
                            dim_note(&format!("{count} bytes not saved — disk too slow"))
                                .into_bytes()
                        }
                    };
                    self.append(&bytes, limit, &mut written, &mut failed);
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if last_flush.elapsed() >= interval {
                failed |= self.out.flush().is_err();
                last_flush = Instant::now();
            }
        }
        let (exit_code, dropped) = *self.shared.ending.lock().unwrap();
        if dropped > 0 {
            let note = dim_note(&format!("{dropped} bytes not saved — disk too slow"));
            self.append(note.as_bytes(), limit, &mut written, &mut failed);
        }
        failed |= self.out.flush().is_err();
        self.meta.ended_at = Some(now());
        self.meta.exit_code = exit_code;
        self.meta.bytes = written;
        self.meta.truncated |= failed;
        let _ = write_meta(&self.meta_path, &self.meta);
        self.store.prune(&self.dir);
    }

    fn append(&mut self, bytes: &[u8], limit: u64, written: &mut u64, failed: &mut bool) {
        if *failed || self.meta.truncated {
            return;
        }
        let room = limit.saturating_sub(*written);
        let take = (bytes.len() as u64).min(room) as usize;
        if take > 0 && self.out.write_all(&bytes[..take]).is_err() {
            *failed = true;
            return;
        }
        *written += take as u64;
        if take < bytes.len() {
            self.meta.truncated = true;
            let note = dim_note("log size limit reached — the rest of this run was not saved");
            if self.out.write_all(note.as_bytes()).is_err() {
                *failed = true;
            }
            *written += note.len() as u64;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_root() -> PathBuf {
        std::env::temp_dir().join(format!("oluza-logs-{}", uuid::Uuid::new_v4()))
    }

    fn project() -> String {
        uuid::Uuid::new_v4().to_string()
    }

    fn start(store: &LogStore, project: &str, at: u64) -> (RunLog, String) {
        let session = uuid::Uuid::new_v4().to_string();
        let run = store
            .start_run(project, &session, at, "npm run dev", Shell::Powershell)
            .unwrap();
        (run, format!("{}-{session}", utc_stamp(at)))
    }

    fn wait_ended(store: &LogStore, project: &str, log_id: &str) -> RunLogInfo {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let found = store
                .list(project)
                .unwrap()
                .into_iter()
                .find(|r| r.log_id == log_id && r.meta.ended_at.is_some());
            if let Some(found) = found {
                return found;
            }
            assert!(Instant::now() < deadline, "run {log_id} never finished");
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Retention runs just after the final metadata write, so poll for its result.
    fn wait_for_runs(store: &LogStore, project: &str, expected: &[String]) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let ids: Vec<_> = store
                .list(project)
                .unwrap()
                .into_iter()
                .map(|r| r.log_id)
                .collect();
            if ids == expected {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "runs are {ids:?}, wanted {expected:?}"
            );
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn stamps_are_utc_and_sortable() {
        assert_eq!(utc_stamp(0), "19700101T000000Z");
        assert_eq!(utc_stamp(1_700_000_000), "20231114T221320Z");
        assert_eq!(utc_stamp(951_782_400), "20000229T000000Z");
    }

    #[test]
    fn run_output_is_saved_with_metadata() {
        let store = LogStore::new(test_root());
        let id = project();
        let (run, log_id) = start(&store, &id, 1_700_000_000);
        // The start-of-run metadata already exists and has no end.
        let early = store.list(&id).unwrap();
        assert_eq!(early[0].meta.ended_at, None);
        run.write(b"\x1b[32mhello\x1b[0m\r\n");
        run.write("项目 ok\r\n".as_bytes());
        run.finish(Some(3));
        let info = wait_ended(&store, &id, &log_id);
        assert_eq!(info.meta.exit_code, Some(3));
        assert_eq!(info.meta.command, "npm run dev");
        assert_eq!(info.meta.shell, Shell::Powershell);
        assert!(!info.meta.truncated && !info.meta.interrupted);
        let raw = fs::read(store.root.join(&id).join(format!("{log_id}.log"))).unwrap();
        assert_eq!(
            raw,
            b"\x1b[32mhello\x1b[0m\r\n\xe9\xa1\xb9\xe7\x9b\xae ok\r\n"
        );
        assert_eq!(info.meta.bytes, raw.len() as u64);
        let read = store.read(&id, &log_id).unwrap();
        assert!(read.text.contains("hello") && !read.truncated_head);
        fs::remove_dir_all(&store.root).unwrap();
    }

    #[test]
    fn a_run_stops_at_its_size_limit_and_is_marked_truncated() {
        let limits = Limits {
            run_bytes: 1_000,
            ..Limits::default()
        };
        let store = LogStore::with_limits(test_root(), limits);
        let id = project();
        let (run, log_id) = start(&store, &id, 1_700_000_000);
        for _ in 0..30 {
            run.write(&[b'Q'; 100]);
        }
        run.finish(Some(0));
        let info = wait_ended(&store, &id, &log_id);
        assert!(info.meta.truncated);
        let raw = fs::read(store.root.join(&id).join(format!("{log_id}.log"))).unwrap();
        assert_eq!(raw.iter().filter(|&&b| b == b'Q').count(), 1_000);
        assert!(String::from_utf8_lossy(&raw).contains("size limit reached"));
        fs::remove_dir_all(&store.root).unwrap();
    }

    #[test]
    fn a_full_queue_drops_bytes_and_reports_exactly_how_many() {
        let limits = Limits {
            queue_messages: 2,
            ..Limits::default()
        };
        let store = LogStore::with_limits(test_root(), limits);
        let id = project();
        let (run, log_id) = start(&store, &id, 1_700_000_000);
        let sent = 20_000u64;
        for _ in 0..sent / 10 {
            run.write(&[b'Q'; 10]);
        }
        run.finish(Some(0));
        wait_ended(&store, &id, &log_id);
        let raw = fs::read(store.root.join(&id).join(format!("{log_id}.log"))).unwrap();
        let text = String::from_utf8_lossy(&raw);
        let saved = raw.iter().filter(|&&b| b == b'Q').count() as u64;
        let reported: u64 = text
            .split("[OLUZA: ")
            .skip(1)
            .filter_map(|part| part.split(" bytes not saved").next()?.parse::<u64>().ok())
            .sum();
        assert_eq!(saved + reported, sent, "{text}");
        fs::remove_dir_all(&store.root).unwrap();
    }

    #[test]
    fn retention_keeps_the_newest_runs_and_respects_the_size_cap() {
        let limits = Limits {
            keep_runs: 3,
            ..Limits::default()
        };
        let store = LogStore::with_limits(test_root(), limits);
        let id = project();
        let mut ids = vec![];
        for index in 0..5 {
            let (run, log_id) = start(&store, &id, 1_700_000_000 + index);
            run.write(b"output\r\n");
            run.finish(Some(0));
            wait_ended(&store, &id, &log_id);
            ids.push(log_id);
        }
        wait_for_runs(
            &store,
            &id,
            &[ids[4].clone(), ids[3].clone(), ids[2].clone()],
        );
        assert!(!store
            .root
            .join(&id)
            .join(format!("{}.log", ids[0]))
            .exists());
        fs::remove_dir_all(&store.root).unwrap();

        let limits = Limits {
            project_bytes: 1_000,
            ..Limits::default()
        };
        let store = LogStore::with_limits(test_root(), limits);
        let mut ids = vec![];
        for index in 0..3 {
            let (run, log_id) = start(&store, &id, 1_700_000_000 + index);
            run.write(&[b'Q'; 900]);
            run.finish(Some(0));
            wait_ended(&store, &id, &log_id);
            ids.push(log_id);
        }
        wait_for_runs(&store, &id, &[ids[2].clone()]);
        fs::remove_dir_all(&store.root).unwrap();
    }

    #[test]
    fn reading_rejects_traversal_absolute_paths_and_other_projects() {
        let store = LogStore::new(test_root());
        let (mine, other) = (project(), project());
        let (run, log_id) = start(&store, &mine, 1_700_000_000);
        run.write(b"secret\r\n");
        run.finish(Some(0));
        wait_ended(&store, &mine, &log_id);
        assert!(store.read(&mine, &log_id).is_ok());
        let parent_of_id = format!("..\\{log_id}");
        let with_extension = format!("{log_id}.log");
        for bad in [
            "..\\..\\projects",
            "../projects",
            "C:\\Windows\\win",
            "\\\\server\\share\\x",
            parent_of_id.as_str(),
            with_extension.as_str(),
            "",
        ] {
            assert!(store.read(&mine, bad).is_err(), "accepted log id {bad:?}");
        }
        let nested = format!("{mine}\\..");
        for bad in ["..", "..\\", "C:\\", nested.as_str()] {
            assert!(
                store.read(bad, &log_id).is_err(),
                "accepted project {bad:?}"
            );
            assert!(store.list(bad).is_err());
            assert!(store.folder(bad).is_err());
        }
        // Another project's ID cannot reach this run's file.
        assert!(store.read(&other, &log_id).is_err());
        fs::remove_dir_all(&store.root).unwrap();
    }

    #[test]
    fn reading_returns_only_the_tail_from_a_line_boundary() {
        let limits = Limits {
            read_tail_bytes: 1_000,
            // Large enough that this burst of small writes is never dropped.
            queue_messages: 4_096,
            ..Limits::default()
        };
        let store = LogStore::with_limits(test_root(), limits);
        let id = project();
        let (run, log_id) = start(&store, &id, 1_700_000_000);
        for line in 0..500 {
            run.write(format!("line {line:04}\n").as_bytes());
        }
        run.finish(Some(0));
        wait_ended(&store, &id, &log_id);
        let read = store.read(&id, &log_id).unwrap();
        assert!(read.truncated_head);
        assert!(read.text.len() <= 1_000);
        assert!(read.text.starts_with("line ") && read.text.ends_with("line 0499\n"));
        fs::remove_dir_all(&store.root).unwrap();
    }

    #[test]
    fn removing_a_project_deletes_only_its_logs() {
        let store = LogStore::new(test_root());
        let (gone, kept) = (project(), project());
        for id in [&gone, &kept] {
            let (run, log_id) = start(&store, id, 1_700_000_000);
            run.write(b"x");
            run.finish(Some(0));
            wait_ended(&store, id, &log_id);
        }
        store.remove_project(&gone).unwrap();
        assert!(!store.root.join(&gone).exists());
        assert!(store.list(&gone).unwrap().is_empty());
        assert_eq!(store.list(&kept).unwrap().len(), 1);
        store.remove_project(&gone).unwrap();
        assert!(store.remove_project("..").is_err());
        fs::remove_dir_all(&store.root).unwrap();
    }

    #[test]
    fn startup_marks_unfinished_runs_interrupted() {
        let store = LogStore::new(test_root());
        let id = project();
        let (dead, dead_id) = start(&store, &id, 1_700_000_000);
        dead.write(b"partial");
        // A killed app never finishes its run; leaking the handle keeps the writer waiting.
        std::mem::forget(dead);
        let (done, done_id) = start(&store, &id, 1_700_000_100);
        done.finish(Some(0));
        wait_ended(&store, &id, &done_id);
        fs::write(store.root.join(&id).join("stray.json.tmp"), "x").unwrap();
        fs::write(
            store
                .root
                .join(&id)
                .join(format!("{}-{}.log", utc_stamp(5), uuid::Uuid::new_v4())),
            "orphan",
        )
        .unwrap();
        store.recover_and_prune();
        let runs = store.list(&id).unwrap();
        let dead_run = runs.iter().find(|r| r.log_id == dead_id).unwrap();
        assert!(dead_run.meta.interrupted && dead_run.meta.ended_at.is_none());
        let done_run = runs.iter().find(|r| r.log_id == done_id).unwrap();
        assert!(!done_run.meta.interrupted && done_run.meta.ended_at.is_some());
        assert!(!store.root.join(&id).join("stray.json.tmp").exists());
        assert_eq!(fs::read_dir(store.root.join(&id)).unwrap().count(), 4);
    }
}
