//! `Notifier` on Windows: WinRT toasts, the display language and a message box.
use crate::platform::Notifier;
use std::io;
use tauri_winrt_notification::Toast;
use windows_sys::Win32::{
    Globalization::GetUserDefaultUILanguage,
    UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK},
};

pub struct WindowsNotifier;

impl Notifier for WindowsNotifier {
    fn notify(
        &self,
        identifier: &str,
        title: &str,
        body: &str,
        clicked: Box<dyn Fn() + Send>,
    ) -> io::Result<()> {
        // An installed app has its own toast identity; a build run from `target`
        // borrows PowerShell's, the only one that works without an installer.
        let installed = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|dir| dir.to_path_buf()))
            .is_some_and(|dir| !dir.components().any(|part| part.as_os_str() == "target"));
        let id = if installed {
            identifier.to_string()
        } else {
            Toast::POWERSHELL_APP_ID.to_string()
        };
        Toast::new(&id)
            .title(title)
            .text1(body)
            .on_activated(move |_| {
                clicked();
                Ok(())
            })
            .show()
            .map_err(io::Error::other)
    }

    fn prefers_arabic(&self) -> bool {
        const LANG_ARABIC: u16 = 0x01;
        // SAFETY: takes no arguments and only reads the user's settings.
        let id = unsafe { GetUserDefaultUILanguage() };
        id & 0x3ff == LANG_ARABIC
    }

    fn fatal_message(&self, text: &str) {
        let wide = |value: &str| value.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        let (text, caption) = (wide(text), wide("OLUZA Shell"));
        // SAFETY: both buffers are NUL-terminated UTF-16 and outlive the call.
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                caption.as_ptr(),
                MB_OK | MB_ICONERROR,
            )
        };
    }
}
