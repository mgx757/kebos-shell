//! `Elevation` on Windows: UAC, token elevation, and the identity checks the
//! elevated broker and the session host make on the process at the other end.
use crate::platform::Elevation;
use std::{
    ffi::OsStr,
    io,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::PathBuf,
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, GetLastError, LocalFree, HANDLE},
    Security::{
        Authorization::ConvertSidToStringSidW, GetTokenInformation, TokenElevation, TokenUser,
        TOKEN_ELEVATION, TOKEN_QUERY, TOKEN_USER,
    },
    System::{
        Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
        RemoteDesktop::ProcessIdToSessionId,
        Threading::{
            GetCurrentProcess, GetCurrentProcessId, GetProcessId, OpenProcess, OpenProcessToken,
            QueryFullProcessImageNameW, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION,
            PROCESS_SYNCHRONIZE,
        },
    },
    UI::{
        Shell::{
            ShellExecuteExW, ShellExecuteW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC,
            SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
        },
        WindowsAndMessaging::SW_SHOWNORMAL,
    },
};

/// `WAIT_TIMEOUT`.
const STILL_RUNNING: u32 = 258;

pub struct Uac;

impl Elevation for Uac {
    fn is_elevated(&self) -> bool {
        // SAFETY: the token handle is closed before returning; the out pointers
        // are valid for the calls.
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

    fn launch_elevated(&self, arguments: &str) -> Result<OwnedHandle, String> {
        struct Com(bool);
        impl Drop for Com {
            fn drop(&mut self) {
                if self.0 {
                    // SAFETY: balances the successful CoInitializeEx below.
                    unsafe { CoUninitialize() };
                }
            }
        }
        // SAFETY: no reserved pointer; the apartment is released on drop.
        let initialized =
            unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) } >= 0;
        let _com = Com(initialized);
        let executable = wide(std::env::current_exe().map_err(|e| e.to_string())?);
        let arguments = wide(arguments);
        let verb = wide("runas");
        // SAFETY: plain struct; all-zero is valid.
        let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI;
        info.lpVerb = verb.as_ptr();
        info.lpFile = executable.as_ptr();
        info.lpParameters = arguments.as_ptr();
        info.nShow = 0;
        // SAFETY: every string in `info` is NUL-terminated and outlives the call.
        if unsafe { ShellExecuteExW(&mut info) } == 0 {
            // SAFETY: no preconditions.
            if unsafe { GetLastError() } == 1223 {
                return Err(
                    "Administrator session cancelled in Windows UAC. No session was created."
                        .into(),
                );
            }
            return Err(last_error(
                "Windows could not start the elevated terminal host",
            ));
        }
        if info.hProcess.is_null() {
            return Err("Windows did not return an elevated process handle.".into());
        }
        // SAFETY: SEE_MASK_NOCLOSEPROCESS hands over an owned process handle.
        Ok(unsafe { OwnedHandle::from_raw_handle(info.hProcess as _) })
    }
}

pub fn wide(value: impl AsRef<OsStr>) -> Vec<u16> {
    value.as_ref().encode_wide().chain(Some(0)).collect()
}

pub fn last_error(context: &str) -> String {
    format!("{context}: {}", io::Error::last_os_error())
}

fn raw(handle: &OwnedHandle) -> HANDLE {
    handle.as_raw_handle() as HANDLE
}

/// A handle to `pid` that can read its identity and wait for it.
pub fn process_handle(pid: u32) -> Result<OwnedHandle, String> {
    // SAFETY: no pointers; a null result is checked.
    let handle = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        )
    };
    if handle.is_null() {
        return Err(last_error("Cannot verify peer process"));
    }
    // SAFETY: a fresh handle that nothing else owns.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle as _) })
}

/// The process's ID.
pub fn process_id(process: &OwnedHandle) -> u32 {
    // SAFETY: an open process handle.
    unsafe { GetProcessId(raw(process)) }
}

/// Whether the process is still running.
pub fn is_running(process: &OwnedHandle) -> bool {
    // SAFETY: an open process handle with SYNCHRONIZE access.
    unsafe { WaitForSingleObject(raw(process), 0) == STILL_RUNNING }
}

/// Waits up to `timeout` for the process to end. True once it has.
pub fn wait_for_exit(process: &OwnedHandle, timeout: Duration) -> bool {
    let wait = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
    // SAFETY: an open process handle with SYNCHRONIZE access.
    unsafe { WaitForSingleObject(raw(process), wait) == 0 }
}

/// The Windows logon session this process runs in.
pub fn session_id() -> Result<u32, String> {
    let mut session = 0;
    // SAFETY: `session` is a valid out pointer for the call.
    if unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) } == 0 {
        return Err(last_error("Cannot read the Windows session"));
    }
    Ok(session)
}

/// This process's account SID, and whether it runs elevated.
pub fn current_identity() -> Result<(String, bool), String> {
    // SAFETY: the pseudo handle of the current process is always valid.
    identity(unsafe { GetCurrentProcess() })
}

/// The account SID of `process`, and whether it runs elevated.
pub fn process_identity(process: &OwnedHandle) -> Result<(String, bool), String> {
    identity(raw(process))
}

fn identity(process: HANDLE) -> Result<(String, bool), String> {
    // SAFETY: `process` is open with query access; every buffer is sized by the
    // call that fills it, and the SID string is freed after it is copied.
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
            return Err(last_error("Cannot verify process token"));
        }
        let token = OwnedHandle::from_raw_handle(token as _);
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut length = 0;
        if GetTokenInformation(
            raw(&token),
            TokenElevation,
            &mut elevation as *mut _ as _,
            std::mem::size_of_val(&elevation) as u32,
            &mut length,
        ) == 0
        {
            return Err(last_error("Cannot verify token elevation"));
        }
        GetTokenInformation(raw(&token), TokenUser, std::ptr::null_mut(), 0, &mut length);
        if length == 0 {
            return Err(last_error("Cannot read token identity"));
        }
        // usize backing provides the alignment required by TOKEN_USER.
        let mut storage = vec![0usize; (length as usize).div_ceil(std::mem::size_of::<usize>())];
        if GetTokenInformation(
            raw(&token),
            TokenUser,
            storage.as_mut_ptr() as _,
            length,
            &mut length,
        ) == 0
        {
            return Err(last_error("Cannot read token identity"));
        }
        let user = &*(storage.as_ptr() as *const TOKEN_USER);
        let mut sid = std::ptr::null_mut();
        if ConvertSidToStringSidW(user.User.Sid, &mut sid) == 0 {
            return Err(last_error("Cannot read account SID"));
        }
        let mut count = 0;
        while *sid.add(count) != 0 {
            count += 1;
        }
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(sid, count));
        LocalFree(sid as _);
        Ok((text, elevation.TokenIsElevated != 0))
    }
}

/// Fails unless `process` runs this executable.
pub fn verify_image(process: &OwnedHandle) -> Result<(), String> {
    let mut buffer = vec![0u16; 32768];
    let mut size = buffer.len() as u32;
    // SAFETY: `buffer` is writable for `size` characters.
    if unsafe { QueryFullProcessImageNameW(raw(process), 0, buffer.as_mut_ptr(), &mut size) } == 0 {
        return Err(last_error("Cannot verify peer executable"));
    }
    let image = PathBuf::from(String::from_utf16_lossy(&buffer[..size as usize]));
    let expected = std::fs::canonicalize(std::env::current_exe().map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let image = std::fs::canonicalize(image).map_err(|e| e.to_string())?;
    if !image
        .to_string_lossy()
        .eq_ignore_ascii_case(&expected.to_string_lossy())
    {
        return Err("The elevation peer is not the OLUZA Shell executable.".into());
    }
    Ok(())
}

/// Opens `url` with its default handler. False if Windows refused.
pub fn open_url(url: &str) -> bool {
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
    result as isize > 32
}
