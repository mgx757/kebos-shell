//! Signed updates. The window holds no updater permission: it calls the three
//! commands here, none of which takes a URL, path or version, so it can't choose
//! what is fetched or what runs. `Update::download` and `Update::install` both
//! verify the file against the public key in `tauri.conf.json`, and
//! `requireSignedVersion` ties that signature to the version announced.
use crate::{
    app::AppState,
    engine::now,
    error::{AppError, AppResult, ErrorCode},
};
use parking_lot::Mutex;
use semver::Version;
use serde::Serialize;
use std::{
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Error as UpdaterError, Update, Updater, UpdaterExt};

/// Between automatic checks while the app runs.
const CHECK_EVERY: Duration = Duration::from_secs(60 * 60);
/// Start-up doesn't wait for the network, or share its first seconds with it.
const FIRST_CHECK_DELAY: Duration = Duration::from_secs(15);
/// Covers the whole request, so it has to allow for a slow download.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(300);
const MAX_NOTES_CHARS: usize = 8192;

/// What the window shows. The notes are text from the release: it renders them as
/// text, never as HTML.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub version: String,
    pub notes: String,
}

/// Whether `offered` replaces `current`. Only a higher stable release does, so an
/// old signed release can't be offered again, and nor can a preview.
pub fn is_newer(current: &Version, offered: &Version) -> bool {
    offered.pre.is_empty() && offered.build.is_empty() && offered > current
}

fn download_error(error: &UpdaterError) -> AppError {
    match error {
        UpdaterError::Minisign(_)
        | UpdaterError::Base64(_)
        | UpdaterError::SignatureUtf8(_)
        | UpdaterError::SignedVersionMismatch { .. }
        | UpdaterError::MissingSignedVersion => {
            AppError::io("This update failed its signature check, so it was discarded.")
        }
        _ => AppError::io("Could not download the update. Check your connection and try again."),
    }
}

fn info_of(update: &Update) -> UpdateInfo {
    UpdateInfo {
        version: update.version.clone(),
        notes: update
            .body
            .as_deref()
            .unwrap_or_default()
            .chars()
            .take(MAX_NOTES_CHARS)
            .collect(),
    }
}

/// An update that was found, and its file once that has been downloaded and verified.
struct Pending {
    update: Update,
    package: Option<Vec<u8>>,
}

pub struct Updates {
    /// Holds the Unix time of the last automatic check.
    marker: PathBuf,
    /// When the last check that reached the server finished (0: none this run).
    checked: AtomicU64,
    pending: Mutex<Option<Pending>>,
}

impl Updates {
    pub fn new(data: &std::path::Path) -> Self {
        Self {
            marker: data.join("last-update-check"),
            checked: AtomicU64::new(0),
            pending: Mutex::new(None),
        }
    }

    /// Anything unreadable in the file only means another check.
    fn last_check(&self) -> Option<u64> {
        fs::read_to_string(&self.marker).ok()?.trim().parse().ok()
    }

    /// The time of the latest check, automatic or asked for, if any.
    pub fn last_checked(&self) -> Option<u64> {
        let manual = self.checked.load(Ordering::Relaxed);
        self.last_check().max(Some(manual).filter(|&at| at > 0))
    }

    fn record_check(&self, at: u64) {
        if fs::write(&self.marker, at.to_string()).is_err() {
            tracing::warn!("the time of the update check was not saved");
        }
    }

    /// Keeps what a check found. The same version found again keeps its downloaded
    /// file, so an hourly check can't undo a download.
    fn hold(&self, update: Option<Update>) -> Option<UpdateInfo> {
        let info = update.as_ref().map(info_of);
        let mut pending = self.pending.lock();
        let package = pending
            .take()
            .filter(|held| {
                update
                    .as_ref()
                    .is_some_and(|u| u.version == held.update.version)
            })
            .and_then(|held| held.package);
        *pending = update.map(|update| Pending { update, package });
        info
    }

    /// What was found already. The check at start-up can finish before the window
    /// is listening, so the window also asks when it opens.
    pub fn held_info(&self) -> Option<UpdateInfo> {
        self.pending
            .lock()
            .as_ref()
            .map(|pending| info_of(&pending.update))
    }

    fn held(&self) -> AppResult<Update> {
        self.pending
            .lock()
            .as_ref()
            .map(|pending| pending.update.clone())
            .ok_or_else(|| AppError::not_found("Check for updates first."))
    }

    fn keep_package(&self, version: &str, package: Vec<u8>) {
        if let Some(pending) = self.pending.lock().as_mut() {
            if pending.update.version == version {
                pending.package = Some(package);
            }
        }
    }

    /// Runs the installer, which ends this process when it starts. Blocks while
    /// the sessions stop, so this belongs on a blocking thread.
    /// Refused while pinned sessions run: their host locks the executable, and
    /// they are only ever stopped when the user agrees (see `stop_pinned_sessions`).
    pub fn install(&self, pinned: &[crate::models::SessionInfo]) -> AppResult<()> {
        self.install_as(pinned, crate::security::is_elevated())
    }

    /// Refused while the app runs as administrator: the installer would start
    /// elevated from a file an unelevated process may replace first. The
    /// install is per-user, so it never needs elevation.
    fn install_as(&self, pinned: &[crate::models::SessionInfo], elevated: bool) -> AppResult<()> {
        if elevated {
            return Err(AppError::new(
                ErrorCode::UpdateWhileElevated,
                "Restart OLUZA Shell normally to install the update.",
            ));
        }
        if !pinned.is_empty() {
            return Err(AppError::new(
                ErrorCode::PinnedSessionsRunning,
                "Pinned sessions are still running. Stop them before installing the update.",
            ));
        }
        let mut pending = self.pending.lock();
        if pending.as_ref().is_none_or(|p| p.package.is_none()) {
            return Err(AppError::not_found("Download the update first."));
        }
        let Some(Pending {
            update,
            package: Some(package),
        }) = pending.take()
        else {
            return Err(AppError::not_found("Download the update first."));
        };
        drop(pending);
        // Saved before the installer ends this process.
        crate::health::reports::note(crate::health::reports::Count::UpdateInstall);
        update.install(package).map_err(|error| {
            tracing::warn!(version = update.version, "update not installed: {error}");
            AppError::io("The installer could not start. Restart OLUZA Shell and try again.")
        })
    }
}

/// `install` ends the process with `exit`, so the normal exit path never runs. The
/// hook does its work first: the same two steps as the app's own exit.
fn updater(app: &AppHandle) -> AppResult<Updater> {
    let state = app.state::<Arc<AppState>>().inner().clone();
    app.updater_builder()
        .version_comparator(|current, release| is_newer(&current, &release.version))
        .timeout(REQUEST_TIMEOUT)
        .on_before_exit(move || {
            state.save_layout_on_exit();
            state.engine.shutdown();
        })
        .build()
        .map_err(|error| {
            tracing::warn!("the updater did not start: {error}");
            AppError::io("Updates are not available in this build.")
        })
}

/// Asks the release server. An update it reports is held for `download`.
pub async fn check(app: &AppHandle) -> AppResult<Option<UpdateInfo>> {
    crate::health::reports::note(crate::health::reports::Count::UpdateCheck);
    let found = updater(app)?.check().await.map_err(|error| {
        tracing::warn!("update check failed: {error}");
        AppError::io("Could not check for updates. Check your connection and try again.")
    })?;
    let updates = app.state::<Updates>();
    updates.checked.store(now(), Ordering::Relaxed);
    Ok(updates.hold(found))
}

/// Fetches the held update. It is kept only if its signature verifies.
pub async fn download(app: &AppHandle) -> AppResult<()> {
    let update = app.state::<Updates>().held()?;
    let package = update
        .download(|_, _| {}, || {})
        .await
        .map_err(|error| download_error(&error))?;
    app.state::<Updates>()
        .keep_package(&update.version, package);
    Ok(())
}

/// The automatic check: 15 s after start, then every hour, each time only while
/// `enabled` says so. A failed check says nothing: the user didn't ask for it.
pub fn check_periodically(app: AppHandle, enabled: impl Fn() -> bool + Send + 'static) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_CHECK_DELAY).await;
        loop {
            if enabled() {
                app.state::<Updates>().record_check(now());
                if let Ok(Some(info)) = check(&app).await {
                    let _ = app.emit_to("main", "update-available", info);
                }
            }
            tokio::time::sleep(CHECK_EVERY).await;
        }
    });
}

/// Whether this run may check by itself. Test runs keep off the network unless
/// a test asks for an update server.
pub fn automatic_checks_allowed(isolated: bool) -> bool {
    !isolated || test_endpoint().is_some()
}

#[cfg(debug_assertions)]
fn test_endpoint() -> Option<String> {
    std::env::var("OLUZA_SHELL_UPDATE_URL").ok()
}

#[cfg(not(debug_assertions))]
fn test_endpoint() -> Option<String> {
    None
}

/// Debug builds only: `OLUZA_SHELL_UPDATE_URL` replaces the endpoint and allows
/// plain http, and `OLUZA_SHELL_UPDATE_PUBKEY` the key, for the update test. Both
/// are compiled out of optimized builds, so a shipped app has one way to update.
#[cfg(debug_assertions)]
pub fn for_this_build<R: tauri::Runtime>(mut context: tauri::Context<R>) -> tauri::Context<R> {
    use serde_json::{json, Value};
    let settings = context.config_mut().plugins.0.get_mut("updater");
    if let (Some(url), Some(settings)) = (test_endpoint(), settings.and_then(Value::as_object_mut))
    {
        settings.insert("endpoints".into(), json!([url]));
        settings.insert("dangerousInsecureTransportProtocol".into(), json!(true));
        if let Ok(key) = std::env::var("OLUZA_SHELL_UPDATE_PUBKEY") {
            settings.insert("pubkey".into(), json!(key));
        }
    }
    context
}

#[cfg(not(debug_assertions))]
pub fn for_this_build<R: tauri::Runtime>(context: tauri::Context<R>) -> tauri::Context<R> {
    context
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn only_a_higher_stable_release_is_an_update() {
        for (current, offered, newer) in [
            ("1.0.0", "1.0.1", true),
            ("1.0.0", "1.1.0", true),
            ("1.0.0", "2.0.0", true),
            ("0.9.9", "1.0.0", true),
            ("1.0.9", "1.0.10", true),
            ("1.0.0-rc.1", "1.0.0", true),
            ("1.0.0", "1.0.0", false),
            ("1.0.1", "1.0.0", false),
            ("2.0.0", "1.9.9", false),
            ("1.0.0", "1.0.1-beta", false),
            ("1.0.0", "1.0.0+build", false),
            ("1.0.0", "1.0.1+build", false),
        ] {
            assert_eq!(
                is_newer(&version(current), &version(offered)),
                newer,
                "{current} -> {offered}"
            );
        }
    }

    #[test]
    fn the_time_of_the_last_check_survives_and_damage_means_another_check() {
        let root = std::env::temp_dir().join(format!("oluza-updates-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let updates = Updates::new(&root);
        assert_eq!(updates.last_check(), None);
        updates.record_check(1_800_000_000);
        assert_eq!(updates.last_check(), Some(1_800_000_000));
        for damage in ["", "not a number", "-1", "99999999999999999999999"] {
            fs::write(&updates.marker, damage).unwrap();
            assert_eq!(updates.last_check(), None, "{damage}");
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_last_check_is_the_later_of_the_saved_and_the_manual_one() {
        let root = std::env::temp_dir().join(format!("oluza-updates-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let updates = Updates::new(&root);
        assert_eq!(updates.last_checked(), None);
        updates.record_check(1_800_000_000);
        assert_eq!(updates.last_checked(), Some(1_800_000_000));
        updates.checked.store(1_800_000_500, Ordering::Relaxed);
        assert_eq!(updates.last_checked(), Some(1_800_000_500));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn every_signature_failure_says_so() {
        for error in [
            UpdaterError::MissingSignedVersion,
            UpdaterError::SignatureUtf8("x".into()),
        ] {
            assert!(download_error(&error).message.contains("signature"));
        }
        let other = download_error(&UpdaterError::ReleaseNotFound);
        assert!(!other.message.contains("signature"));
    }

    #[test]
    fn nothing_installs_without_a_verified_package() {
        let updates = Updates::new(&std::env::temp_dir());
        let error = updates.install_as(&[], false).unwrap_err();
        assert_eq!(error.code, crate::error::ErrorCode::NotFound);
    }

    /// The window asks first; the back end never stops pinned sessions itself.
    #[test]
    fn an_update_with_pinned_sessions_running_is_refused_until_they_stop() {
        let updates = Updates::new(&std::env::temp_dir());
        let session: crate::models::SessionInfo = serde_json::from_str(
            r#"{"id":"p","name":"Pinned","shell":"cmd","directory":"C:\\","permission":"user","status":"running","pid":1,"projectId":null,"startedAt":1,"exitCode":null,"pinned":true,"hosted":true}"#,
        )
        .unwrap();
        let error = updates.install_as(&[session], false).unwrap_err();
        assert_eq!(error.code, ErrorCode::PinnedSessionsRunning);
        // With none left, the usual checks apply.
        assert_eq!(
            updates.install_as(&[], false).unwrap_err().code,
            ErrorCode::NotFound
        );
    }

    #[test]
    fn an_elevated_app_refuses_to_install_and_asks_for_a_normal_restart() {
        let updates = Updates::new(&std::env::temp_dir());
        let error = updates.install_as(&[], true).unwrap_err();
        assert_eq!(error.code, ErrorCode::UpdateWhileElevated);
        assert_eq!(
            error.message,
            "Restart OLUZA Shell normally to install the update."
        );
        assert_eq!(
            updates.install_as(&[], false).unwrap_err().code,
            ErrorCode::NotFound
        );
    }
}
