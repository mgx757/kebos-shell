//! The kecode service: `node scripts/dev.mjs` run like a project (in a job, with
//! saved logs and restarts on failure) but kept off the tabs and the Projects
//! page. It is ready when both its web UI port and its server port listen.
//!
//! Locking: every Start, Stop and Restart takes the service's project lock, the
//! same one the restart supervisor takes; the status lock is a leaf.
use super::AppState;
use crate::{
    engine::LaunchOptions,
    error::{AppError, AppResult, ErrorCode},
    kecode::{self, KecodeState, KecodeStatus, KecodeUrl, SERVICE_ID, SERVICE_NAME},
    models::{SessionInfo, SessionStatus, Shell},
    ports, security, threads,
};
use parking_lot::Mutex;
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// How often a starting service's ports are looked at.
const POLL: Duration = Duration::from_millis(250);

pub type KecodeSink = Box<dyn Fn(KecodeStatus) + Send + Sync>;
/// Tells the window to show the kecode page at this address.
pub type KecodeOpener = Box<dyn Fn(String) + Send + Sync>;

#[derive(Default)]
pub(super) struct Service {
    inner: Mutex<Inner>,
    sink: std::sync::OnceLock<KecodeSink>,
    opener: std::sync::OnceLock<KecodeOpener>,
}

#[derive(Default)]
struct Inner {
    /// The user stopped the service; its exit is not a failure.
    stopped: bool,
    /// Why the last start failed before kecode ran.
    start_error: Option<String>,
    /// The server port, other than 4317 only in tests.
    server_port: Option<u16>,
}

impl AppState {
    pub fn attach_kecode_sink(&self, sink: KecodeSink, opener: KecodeOpener) {
        let _ = self.kecode.sink.set(sink);
        let _ = self.kecode.opener.set(opener);
    }

    #[cfg(test)]
    pub(crate) fn set_kecode_server_port(&self, port: u16) {
        self.kecode.inner.lock().server_port = Some(port);
    }

    fn kecode_server_port(&self) -> u16 {
        self.kecode
            .inner
            .lock()
            .server_port
            .unwrap_or(kecode::SERVER_PORT)
    }

    /// A kecode checkout found on this computer, for the settings page.
    pub fn detect_kecode_folder(&self) -> Option<String> {
        kecode::detect(Path::new(&self.home)).map(|p| p.to_string_lossy().into_owned())
    }

    /// The folder set in the settings, or the one found when none is set.
    fn kecode_folder(&self) -> Option<PathBuf> {
        let folder = self.get_settings().kecode.folder;
        if folder.is_empty() {
            kecode::detect(Path::new(&self.home))
        } else {
            Some(PathBuf::from(folder))
        }
    }

    fn kecode_url(&self) -> KecodeUrl {
        KecodeUrl::parse(&self.get_settings().kecode.url)
            .or_else(|_| KecodeUrl::parse(kecode::DEFAULT_URL))
            .unwrap_or(KecodeUrl {
                host: "127.0.0.1".into(),
                port: 5317,
            })
    }

    /// The latest run of the service, if any.
    fn kecode_session(&self) -> Option<SessionInfo> {
        self.engine
            .list()
            .into_iter()
            .filter(|s| s.project_id.as_deref() == Some(SERVICE_ID))
            .max_by_key(|s| s.started_at)
    }

    /// Whether the run's own processes listen on both ports. Without a job (no
    /// process list), any listener counts.
    fn kecode_ports_open(&self, session: &SessionInfo, url: &KecodeUrl) -> bool {
        let Ok(listeners) = ports::listeners() else {
            return false;
        };
        let pids = self.engine.tree_usage(&session.id).map(|tree| tree.pids);
        [url.port, self.kecode_server_port()].iter().all(|port| {
            listeners
                .iter()
                .any(|l| l.port == *port && pids.as_ref().is_none_or(|pids| pids.contains(&l.pid)))
        })
    }

    pub fn kecode_status(&self) -> KecodeStatus {
        let folder = self.kecode_folder();
        let url = self.kecode_url();
        let session = self.kecode_session();
        let ready = session
            .as_ref()
            .filter(|s| s.status == SessionStatus::Running)
            .is_some_and(|s| self.kecode_ports_open(s, &url));
        let (stopped, start_error) = {
            let inner = self.kecode.inner.lock();
            (inner.stopped, inner.start_error.clone())
        };
        let mut state = kecode::state_of(session.as_ref(), ready, stopped);
        let last_error = match state {
            KecodeState::Failed => session
                .as_ref()
                .and_then(|s| self.engine.output_frame(&s.id).ok())
                // The frame starts with an 8-byte sequence number.
                .and_then(|frame| kecode::last_line(frame.get(8..).unwrap_or_default())),
            _ => None,
        };
        let last_error = match (state, start_error) {
            (KecodeState::Stopped, Some(error)) => {
                state = KecodeState::Failed;
                Some(error)
            }
            _ => last_error,
        };
        KecodeStatus {
            state,
            configured: folder.is_some(),
            folder: folder.map(|f| f.to_string_lossy().into_owned()),
            url: url.origin(),
            last_error,
            session_id: session.map(|s| s.id),
        }
    }

    fn send_kecode_status(&self) -> KecodeStatus {
        let status = self.kecode_status();
        if let Some(send) = self.kecode.sink.get() {
            send(status.clone());
        }
        status
    }

    /// Starts the service. The caller holds the service's lock.
    pub(super) fn start_kecode_locked(&self) -> AppResult<SessionInfo> {
        let result = self.spawn_kecode();
        {
            let mut inner = self.kecode.inner.lock();
            inner.stopped = false;
            inner.start_error = result.as_ref().err().map(|e| e.message.clone());
        }
        if let Ok(session) = &result {
            self.watch_kecode(session.id.clone());
        }
        self.send_kecode_status();
        result
    }

    fn spawn_kecode(&self) -> AppResult<SessionInfo> {
        let folder = self.kecode_folder().ok_or_else(|| {
            AppError::not_found("kecode isn't set up: choose its folder in Settings.")
        })?;
        let folder = kecode::check_folder(&folder.to_string_lossy())?;
        let old: Vec<SessionInfo> = self
            .engine
            .list()
            .into_iter()
            .filter(|s| s.project_id.as_deref() == Some(SERVICE_ID))
            .collect();
        if old.iter().any(|s| s.status == SessionStatus::Running) {
            return Err(AppError::new(
                ErrorCode::AlreadyRunning,
                "kecode is already running.",
            ));
        }
        let session = self.engine.spawn_with(
            Shell::Cmd,
            &folder.to_string_lossy(),
            Some(kecode::COMMAND),
            Some(SERVICE_ID.into()),
            Some(SERVICE_NAME.into()),
            &LaunchOptions {
                env: kecode::launch_env(cfg!(debug_assertions)),
                ..LaunchOptions::default()
            },
        )?;
        for previous in old {
            let _ = self.engine.close(&previous.id);
        }
        tracing::info!(session = session.id, "kecode started");
        Ok(session)
    }

    /// Sends the status each time it changes, for as long as this run lasts.
    fn watch_kecode(&self, session_id: String) {
        let Some(state) = self.this.upgrade() else {
            return;
        };
        let watched = threads::spawn("oluza-kecode-watch", move || {
            let mut last: Option<KecodeStatus> = None;
            loop {
                let status = state.kecode_status();
                let current = status.session_id.as_deref() == Some(session_id.as_str());
                if last.as_ref() != Some(&status) {
                    if let Some(send) = state.kecode.sink.get() {
                        send(status.clone());
                    }
                    last = Some(status.clone());
                }
                let running = state
                    .engine
                    .list()
                    .iter()
                    .any(|s| s.id == session_id && s.status == SessionStatus::Running);
                if !current || !running {
                    return;
                }
                std::thread::sleep(POLL);
            }
        });
        if let Err(error) = watched {
            tracing::warn!(%error, "kecode status not watched");
        }
    }

    pub fn start_kecode(&self) -> AppResult<KecodeStatus> {
        let lock = self.project_lock(SERVICE_ID);
        let _operation = lock.lock();
        self.supervisor.cancel(SERVICE_ID);
        let running = self
            .kecode_session()
            .is_some_and(|s| s.status == SessionStatus::Running);
        if !running {
            self.start_kecode_locked()?;
        }
        Ok(self.kecode_status())
    }

    pub fn stop_kecode(&self) -> AppResult<KecodeStatus> {
        let lock = self.project_lock(SERVICE_ID);
        let _operation = lock.lock();
        self.supervisor.cancel(SERVICE_ID);
        {
            let mut inner = self.kecode.inner.lock();
            inner.stopped = true;
            inner.start_error = None;
        }
        if let Some(session) = self
            .kecode_session()
            .filter(|s| s.status == SessionStatus::Running)
        {
            self.engine.stop(&session.id)?;
            tracing::info!(session = session.id, "kecode stopped");
        }
        Ok(self.send_kecode_status())
    }

    pub fn restart_kecode(&self) -> AppResult<KecodeStatus> {
        let lock = self.project_lock(SERVICE_ID);
        let _operation = lock.lock();
        self.supervisor.cancel(SERVICE_ID);
        for previous in self
            .engine
            .list()
            .into_iter()
            .filter(|s| s.project_id.as_deref() == Some(SERVICE_ID))
        {
            self.engine.close(&previous.id)?;
        }
        self.start_kecode_locked()?;
        Ok(self.kecode_status())
    }

    /// Waits until the service is ready, has failed or `timeout` passed.
    pub fn wait_kecode_ready(&self, timeout: Duration) -> AppResult<KecodeStatus> {
        let deadline = Instant::now() + timeout;
        loop {
            let status = self.kecode_status();
            match status.state {
                KecodeState::Ready => return Ok(status),
                KecodeState::Failed | KecodeState::Stopped => {
                    return Err(AppError::io(format!(
                        "kecode did not start{}",
                        status
                            .last_error
                            .map(|e| format!(": {e}"))
                            .unwrap_or_else(|| ".".into())
                    )))
                }
                KecodeState::Starting if Instant::now() >= deadline => {
                    return Err(AppError::io(format!(
                        "kecode did not open ports {} and {} within {} seconds.",
                        self.kecode_url().port,
                        self.kecode_server_port(),
                        timeout.as_secs()
                    )))
                }
                KecodeState::Starting => std::thread::sleep(POLL),
            }
        }
    }

    /// Opens `path` in kecode's session form: starts kecode if needed, waits for
    /// it, then has the window show the kecode page. Returns that page's address.
    pub fn open_in_kecode(&self, path: &str, timeout: Duration) -> AppResult<String> {
        let folder = Path::new(path);
        if !folder.is_absolute() || security::check_reported_folder(path).is_err() {
            return Err(AppError::invalid(
                "Only an absolute folder on a drive can be opened in kecode.",
            ));
        }
        if !folder.is_dir() {
            return Err(AppError::not_found("This folder does not exist."));
        }
        let status = self.start_kecode()?;
        if status.state != KecodeState::Ready {
            self.wait_kecode_ready(timeout)?;
        }
        let url = self.kecode_url().with_cwd(path);
        if let Some(open) = self.kecode.opener.get() {
            open(url.clone());
        }
        Ok(url)
    }

    /// Starts kecode at launch when the settings say so.
    pub fn start_kecode_with_app(&self) {
        if !self.get_settings().kecode.start_with_app {
            return;
        }
        if let Err(error) = self.start_kecode() {
            tracing::warn!(
                code = error.code.as_str(),
                "kecode not started with the app"
            );
        }
    }
}

#[cfg(test)]
#[cfg(windows)]
mod tests {
    use super::*;
    use crate::{engine::EventSink, restart::Policy, settings::KecodeSettings};
    use std::{fs, net::TcpListener, sync::Arc};

    fn free_port() -> u16 {
        TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    struct Fixture {
        root: PathBuf,
        state: Arc<AppState>,
        statuses: Arc<Mutex<Vec<KecodeState>>>,
        opened: Arc<Mutex<Vec<String>>>,
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            self.state.engine.shutdown();
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    /// An app whose kecode is a script that opens the two ports after `delay_ms`,
    /// or exits with 3 when `fail` is set.
    fn fixture(delay_ms: u32, fail: bool) -> (Fixture, u16, u16) {
        let root = std::env::temp_dir().join(format!("oluza-kecode-app-{}", uuid::Uuid::new_v4()));
        let data = root.join("data");
        let kecode = root.join("kecode");
        fs::create_dir_all(&data).unwrap();
        let (ui, server) = (free_port(), free_port());
        let script = if fail {
            "console.error('[server] Error: listen EADDRINUSE token=abc'); process.exit(3);"
                .to_string()
        } else {
            format!(
                "import http from 'node:http';\nsetTimeout(() => {{ for (const p of [{ui}, {server}]) http.createServer((q, r) => r.end('ok')).listen(p, '127.0.0.1'); console.log('listening'); }}, {delay_ms});\n"
            )
        };
        kecode::tests::fake_kecode(&kecode, &script);
        let sink: EventSink = Arc::new(|_| {});
        let state = AppState::open_with(
            &data,
            root.to_string_lossy().into(),
            sink,
            Policy {
                backoff: vec![Duration::from_millis(50)],
                ..Policy::default()
            },
        )
        .unwrap();
        let mut settings = state.get_settings();
        settings.kecode = KecodeSettings {
            folder: kecode.to_string_lossy().into(),
            url: format!("http://127.0.0.1:{ui}"),
            start_with_app: false,
        };
        state.save_settings(settings).unwrap();
        state.set_kecode_server_port(server);
        let statuses = Arc::new(Mutex::new(Vec::new()));
        let opened = Arc::new(Mutex::new(Vec::new()));
        let (seen, urls) = (statuses.clone(), opened.clone());
        state.attach_kecode_sink(
            Box::new(move |status| seen.lock().push(status.state)),
            Box::new(move |url| urls.lock().push(url)),
        );
        (
            Fixture {
                root,
                state,
                statuses,
                opened,
            },
            ui,
            server,
        )
    }

    #[test]
    fn the_status_goes_from_stopped_to_starting_to_ready_and_back() {
        let (f, ui, server) = fixture(800, false);
        assert_eq!(f.state.kecode_status().state, KecodeState::Stopped);
        assert!(f.state.kecode_status().configured);
        let started = f.state.start_kecode().unwrap();
        assert_eq!(started.state, KecodeState::Starting);
        assert_eq!(started.url, format!("http://127.0.0.1:{ui}"));
        let ready = f.state.wait_kecode_ready(Duration::from_secs(30)).unwrap();
        assert_eq!(ready.state, KecodeState::Ready);
        assert!(f.statuses.lock().contains(&KecodeState::Starting));
        // The watcher sends Ready on its next look.
        let deadline = Instant::now() + Duration::from_secs(5);
        while !f.statuses.lock().contains(&KecodeState::Ready) {
            assert!(Instant::now() < deadline, "Ready was not sent");
            std::thread::sleep(POLL);
        }
        // Its run is saved like a project's.
        assert_eq!(f.state.list_project_logs(SERVICE_ID).unwrap().len(), 1);
        // Start again does nothing while it runs.
        assert_eq!(f.state.start_kecode().unwrap().state, KecodeState::Ready);

        let stopped = f.state.stop_kecode().unwrap();
        assert_ne!(stopped.state, KecodeState::Ready);
        let deadline = Instant::now() + Duration::from_secs(10);
        while f.state.kecode_status().state != KecodeState::Stopped {
            assert!(Instant::now() < deadline, "kecode did not stop");
            std::thread::sleep(POLL);
        }
        // The job took both ports down with it.
        let open = ports::listeners().unwrap();
        assert!(!open.iter().any(|l| l.port == ui || l.port == server));
    }

    #[test]
    fn a_kecode_that_exits_fails_with_its_last_line_and_no_secret() {
        let (f, _, _) = fixture(0, true);
        f.state.start_kecode().unwrap();
        let error = f
            .state
            .wait_kecode_ready(Duration::from_secs(30))
            .unwrap_err();
        assert!(error.message.contains("EADDRINUSE"), "{}", error.message);
        let status = f.state.kecode_status();
        assert_eq!(status.state, KecodeState::Failed);
        let line = status.last_error.unwrap();
        assert!(line.contains("EADDRINUSE"));
        assert!(!line.contains("abc"), "{line}");
    }

    #[test]
    fn open_in_kecode_starts_it_and_shows_the_folder() {
        let (f, ui, _) = fixture(300, false);
        let target = f.root.join("my project");
        fs::create_dir_all(&target).unwrap();
        let url = f
            .state
            .open_in_kecode(&target.to_string_lossy(), Duration::from_secs(30))
            .unwrap();
        assert!(url.starts_with(&format!("http://127.0.0.1:{ui}/?cwd=")));
        assert!(url.contains("my%20project"));
        assert_eq!(*f.opened.lock(), vec![url]);
        assert_eq!(f.state.kecode_status().state, KecodeState::Ready);
    }

    #[test]
    fn open_in_kecode_refuses_a_relative_or_missing_folder() {
        let (f, _, _) = fixture(0, false);
        let missing = f.root.join("missing");
        for path in [
            "relative\\folder".to_string(),
            ".".into(),
            String::new(),
            r"\\server\share".into(),
            missing.to_string_lossy().into(),
            format!("{}\\..\\data", f.root.display()),
        ] {
            assert!(
                f.state
                    .open_in_kecode(&path, Duration::from_secs(1))
                    .is_err(),
                "{path}"
            );
        }
        // Nothing was started for them.
        assert_eq!(f.state.kecode_status().state, KecodeState::Stopped);
        assert!(f.opened.lock().is_empty());
    }

    #[test]
    fn a_missing_folder_means_not_set_up() {
        let (f, _, _) = fixture(0, false);
        let mut settings = f.state.get_settings();
        settings.kecode.folder = f.root.join("data").to_string_lossy().into();
        // Saving checks the folder, so the store refuses it…
        assert!(f.state.save_settings(settings).is_err());
        // …and a kecode folder that went away fails at start with the reason.
        fs::remove_dir_all(f.root.join("kecode")).unwrap();
        assert!(f.state.start_kecode().is_err());
        let status = f.state.kecode_status();
        assert_eq!(status.state, KecodeState::Failed);
        assert!(status.last_error.is_some());
    }
}
