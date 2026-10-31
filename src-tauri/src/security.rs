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

#[cfg(test)]
mod tests {
    #[test]
    fn rejects_unknown_permission_modes() {
        assert!(super::check_permission("user").is_ok());
        assert!(super::check_permission("administrator").is_ok());
        for permission in ["restricted", "admin", "", "User", "inherited-administrator"] {
            assert!(super::check_permission(permission).is_err());
        }
    }
}
