//! Windows toast notifications. The Tauri notification plugin can't report a
//! click on desktop, so this talks to the toast API directly: a click shows and
//! focuses the main window and tells it to open the Projects page, or the tab
//! that asked for attention.
use crate::{
    alerts::Alert,
    app::AppState,
    engine::{AttentionEvent, AttentionKind},
    i18n::{tr, Text},
};
#[cfg(windows)]
use parking_lot::Mutex;
use std::sync::Arc;
#[cfg(windows)]
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

/// Shows `alert`. A failure is logged without its text and otherwise ignored.
pub fn show(app: &AppHandle, alert: Alert) {
    let handle = app.clone();
    send(app, &alert.title, &alert.body, move || {
        focus_main(&handle);
        let _ = handle.emit_to("main", "open-projects", ());
    });
}

/// The leak watch found memory growing: a notification that opens the Health
/// page, if notifications are on.
pub fn memory_growing(app: &AppHandle) {
    let enabled = app
        .try_state::<Arc<AppState>>()
        .is_some_and(|state| state.get_settings().notifications);
    if !enabled {
        return;
    }
    let handle = app.clone();
    send(app, "OLUZA Shell", &tr(Text::MemoryGrowing), move || {
        focus_main(&handle);
        let _ = handle.emit_to("main", "open-health", ());
    });
}

/// A program asked for the user while the window isn't focused: a notification
/// that opens its tab, if notifications are on.
pub fn attention(app: &AppHandle, event: &AttentionEvent) {
    if event.kind == AttentionKind::Cleared {
        return;
    }
    let enabled = app
        .try_state::<Arc<AppState>>()
        .is_some_and(|state| state.get_settings().notifications);
    let focused = app
        .get_webview_window("main")
        .and_then(|window| window.is_focused().ok())
        .unwrap_or(false);
    if !enabled || focused {
        return;
    }
    let body = if event.text.is_empty() {
        tr(Text::AttentionBell)
    } else {
        event.text.clone()
    };
    let (handle, id) = (app.clone(), event.id.clone());
    send(app, &event.name, &body, move || {
        focus_main(&handle);
        let _ = handle.emit_to("main", "focus-session", id.clone());
    });
}

/// An agent's action waits for approval while the window isn't focused: a
/// notification that brings the window and its dialog forward. Shown even with
/// notifications off, because an unseen request is denied in 60 seconds.
/// One approval toast may still be on screen this long after it was shown
/// (Windows' longest display time); no second one is raised meanwhile.
#[cfg(windows)]
const APPROVAL_TOAST_GAP: Duration = Duration::from_secs(25);

#[cfg(windows)]
static LAST_APPROVAL_TOAST: Mutex<Option<Instant>> = Mutex::new(None);

/// Whether a new approval toast may show, given when the last one did.
#[cfg(windows)]
fn approval_toast_due(last: Option<Instant>, now: Instant) -> bool {
    last.is_none_or(|shown| now.saturating_duration_since(shown) >= APPROVAL_TOAST_GAP)
}

#[cfg(windows)]
pub fn mcp_approval(app: &AppHandle) {
    let focused = app
        .get_webview_window("main")
        .and_then(|window| window.is_focused().ok())
        .unwrap_or(false);
    if focused {
        return;
    }
    {
        let mut last = LAST_APPROVAL_TOAST.lock();
        let now = Instant::now();
        if !approval_toast_due(*last, now) {
            return;
        }
        *last = Some(now);
    }
    let handle = app.clone();
    send(app, "OLUZA Shell", &tr(Text::McpApproval), move || {
        focus_main(&handle);
    });
}

fn send(app: &AppHandle, title: &str, body: &str, clicked: impl Fn() + Send + 'static) {
    let identifier = app.config().identifier.clone();
    let shown = crate::platform::notifier().notify(&identifier, title, body, Box::new(clicked));
    if shown.is_err() {
        tracing::warn!("a notification could not be shown");
    }
}

fn focus_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn no_second_approval_toast_while_the_first_may_still_show() {
        let start = Instant::now();
        assert!(approval_toast_due(None, start));
        assert!(!approval_toast_due(Some(start), start));
        assert!(!approval_toast_due(
            Some(start),
            start + APPROVAL_TOAST_GAP - Duration::from_millis(1)
        ));
        assert!(approval_toast_due(Some(start), start + APPROVAL_TOAST_GAP));
    }
}
