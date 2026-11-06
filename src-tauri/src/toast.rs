//! Windows toast notifications. The Tauri notification plugin can't report a
//! click on desktop, so this talks to the toast API directly: a click shows and
//! focuses the main window and tells it to open the Projects page.
use crate::alerts::Alert;
use tauri::{AppHandle, Emitter, Manager};

/// Shows `alert`. A failure is logged without its text and otherwise ignored.
#[cfg(windows)]
pub fn show(app: &AppHandle, alert: Alert) {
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
    let handle = app.clone();
    let shown = Toast::new(&id)
        .title(&alert.title)
        .text1(&alert.body)
        .on_activated(move |_| {
            focus_projects(&handle);
            Ok(())
        })
        .show();
    if shown.is_err() {
        tracing::warn!("a notification could not be shown");
    }
}

#[cfg(not(windows))]
pub fn show(_app: &AppHandle, _alert: Alert) {}

fn focus_projects(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
    let _ = app.emit_to("main", "open-projects", ());
}
