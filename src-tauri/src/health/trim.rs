//! Lowering WebView2's memory target: after two minutes minimized or hidden
//! ("Reduce memory while minimized"), and for ten seconds after "Free memory".
use crate::platform;
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    },
    time::Duration,
};
use tauri::{AppHandle, Manager};

const HIDDEN_FOR: Duration = Duration::from_secs(120);
const FREE_FOR: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct Trim {
    /// Bumped on every visibility change, so a stale timer does nothing.
    generation: AtomicU64,
    /// The target is Low because the window is hidden.
    lowered: AtomicBool,
}

fn set_low(app: &AppHandle, low: bool) {
    if let Some(window) = app.get_webview_window("main") {
        if platform::set_webview_memory_low(&window, low).is_err() {
            tracing::warn!(low, "the web view's memory target could not be set");
        }
    }
}

impl Trim {
    /// The window became visible or hidden. `enabled` is the setting.
    pub fn visibility(self: &Arc<Self>, app: &AppHandle, visible: bool, enabled: bool) {
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        if visible {
            if self.lowered.swap(false, Ordering::SeqCst) {
                set_low(app, false);
            }
            return;
        }
        if !enabled {
            return;
        }
        let (trim, app) = (self.clone(), app.clone());
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(HIDDEN_FOR).await;
            if trim.generation.load(Ordering::SeqCst) == generation {
                trim.lowered.store(true, Ordering::SeqCst);
                set_low(&app, true);
            }
        });
    }

    /// "Free memory": Low now, Normal again after ten seconds unless the
    /// window was hidden long enough to keep it Low.
    pub fn free(self: &Arc<Self>, app: &AppHandle) {
        set_low(app, true);
        let (trim, app) = (self.clone(), app.clone());
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(FREE_FOR).await;
            if !trim.lowered.load(Ordering::SeqCst) {
                set_low(&app, false);
            }
        });
    }
}
