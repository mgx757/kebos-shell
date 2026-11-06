use crate::{
    error::{AppError, AppResult, ErrorCode},
    models::Permission,
};

#[cfg(windows)]
pub fn is_elevated() -> bool {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE},
        Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY},
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut length = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut _ as *mut _,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut length,
        );
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}

#[cfg(not(windows))]
pub fn is_elevated() -> bool {
    false
}

/// Parses the permission mode the frontend asks for. Only "user" and
/// "administrator" can be requested; "inherited-administrator" is a status.
pub fn check_permission(permission: &str) -> AppResult<Permission> {
    match permission {
        "user" => Ok(Permission::User),
        "administrator" => Ok(Permission::Administrator),
        _ => Err(AppError::new(
            ErrorCode::PermissionUnavailable,
            "Unknown permission mode. Restricted sessions are unavailable.",
        )),
    }
}

/// Only web links leave the app. Anything else a program prints could name a file
/// or a protocol handler, and a link in a terminal is text the program chose.
pub fn validate_url(url: &str) -> AppResult<()> {
    let refused = || AppError::invalid("Only http and https links can be opened.");
    if url.len() > 2048 || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(refused());
    }
    let (scheme, rest) = url.split_once("://").ok_or_else(refused)?;
    let web = scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https");
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if !web || host.is_empty() || host.contains('\\') {
        return Err(refused());
    }
    Ok(())
}

/// Opens a validated link in the default browser. The argument is one URL, so
/// nothing in it can become a command line of its own.
#[cfg(windows)]
pub fn open_url(url: &str) -> AppResult<()> {
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    validate_url(url)?;
    let wide = |text: &str| text.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let (verb, url) = (wide("open"), wide(url));
    // SAFETY: both strings are NUL-terminated UTF-16 and outlive the call; the
    // window, parameters and directory may be null.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            url.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // Documented: a value above 32 means success.
    if result as isize <= 32 {
        return Err(AppError::io("Windows could not open this link."));
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn open_url(url: &str) -> AppResult<()> {
    validate_url(url)?;
    Err(AppError::io("Opening links requires Windows."))
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_http_and_https_links_pass() {
        for url in [
            "http://localhost:3000/",
            "https://example.com/a?b=c#d",
            "HTTPS://EXAMPLE.COM",
            "http://[::1]:8080/x",
            "https://user@example.com/path",
        ] {
            assert!(super::validate_url(url).is_ok(), "{url}");
        }
        for url in [
            "file:///C:/Windows/System32/calc.exe",
            r"file:\\server\share",
            "javascript:alert(1)",
            "ms-settings:privacy",
            "calculator://",
            "mailto:a@b.c",
            "ftp://example.com",
            "C:\\Windows\\System32\\cmd.exe",
            "http:example.com",
            "http:/example.com",
            r"http:\\example.com",
            "http://",
            "https:///path",
            "http://?query",
            r"http://a\b",
            "http://a b",
            "http://a\nb",
            "http://a\u{7}b",
            " http://example.com",
            "",
        ] {
            let error = super::validate_url(url).unwrap_err();
            assert_eq!(error.code, crate::error::ErrorCode::InvalidInput, "{url:?}");
        }
        assert!(super::validate_url(&format!("http://a/{}", "x".repeat(2048))).is_err());
    }

    #[test]
    fn rejects_unknown_permission_modes() {
        assert!(super::check_permission("user").is_ok());
        assert!(super::check_permission("administrator").is_ok());
        for permission in ["restricted", "admin", "", "User", "inherited-administrator"] {
            assert!(super::check_permission(permission).is_err());
        }
    }
}
