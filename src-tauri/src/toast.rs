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
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager};

/// Shows `alert`. A failure is logged without its text and otherwise ignored.
pub fn show(app: &AppHandle, alert: Alert) {
    let handle = app.clone();
    send(app, &alert.title, &alert.body, move || {
        focus_main(&handle);
        let _ = handle.emit_to("main", "open-projects", ());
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

#[cfg(windows)]
fn send(app: &AppHandle, title: &str, body: &str, clicked: impl Fn() + Send + 'static) {
    use tauri_winrt_notification::Toast;
    // An installed app has its own toast identity; a build run from `target`
    // borrows PowerShell's, the only one that works without an installer.
    let installed = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.to_path_buf()))
        .is_some_and(|dir| !dir.components().any(|part| part.as_os_str() == "target"));
    let id = if installed {
        app.config().identifier.clone()
    } else {
        Toast::POWERSHELL_APP_ID.to_string()
    };
    let shown = Toast::new(&id)
        .title(title)
        .text1(body)
        .on_activated(move |_| {
            clicked();
            Ok(())
        })
        .show();
    if shown.is_err() {
        tracing::warn!("a notification could not be shown");
    }
}

#[cfg(not(windows))]
fn send(_app: &AppHandle, _title: &str, _body: &str, _clicked: impl Fn() + Send + 'static) {}

fn focus_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}
