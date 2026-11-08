//! Project secrets, kept in Windows Credential Manager. The value of a secret
//! variable exists only there, in the shell it was started for, and briefly in
//! memory while saving or starting: never in `projects.json`, the diagnostics log
//! or an IPC response. Errors carry an OS code, never a value.
//!
//! A generic credential holds at most 2,560 bytes and a variable up to 32 KiB, so
//! a longer value continues in `<target>#1`, `<target>#2` and so on.
use crate::error::{AppError, AppResult};

/// `CRED_MAX_CREDENTIAL_BLOB_SIZE`.
const CHUNK: usize = 2560;

/// Debug builds use their own prefix, so they never read the installed app's secrets.
#[cfg(debug_assertions)]
const PREFIX: &str = "OLUZA Shell Dev";
#[cfg(not(debug_assertions))]
const PREFIX: &str = "OLUZA Shell";

fn target(project: &str, name: &str) -> String {
    format!("{PREFIX}/{project}/{name}")
}

fn continuation(base: &str, index: usize) -> String {
    format!("{base}#{index}")
}

/// Stores `value`, replacing whatever was there. A failure leaves no part of it.
pub fn save(project: &str, name: &str, value: &str) -> AppResult<()> {
    let base = target(project, name);
    let chunks: Vec<&[u8]> = value.as_bytes().chunks(CHUNK).collect();
    for (index, chunk) in chunks.iter().enumerate() {
        let name = if index == 0 {
            base.clone()
        } else {
            continuation(&base, index)
        };
        if let Err(code) = store::write(&name, chunk) {
            delete_from(&base, 0);
            return Err(AppError::storage(format!(
                "Cannot save the secret in Credential Manager (error {code})."
            )));
        }
    }
    // A shorter value leaves the old value's tail behind otherwise.
    delete_from(&base, chunks.len().max(1));
    Ok(())
}

/// The value, or `None` if Credential Manager no longer has it.
pub fn load(project: &str, name: &str) -> AppResult<Option<String>> {
    let base = target(project, name);
    let read_error = |code| AppError::storage(format!("Cannot read a secret (error {code})."));
    let Some(mut bytes) = store::read(&base).map_err(read_error)? else {
        return Ok(None);
    };
    for index in 1.. {
        match store::read(&continuation(&base, index)).map_err(read_error)? {
            Some(chunk) => bytes.extend_from_slice(&chunk),
            None => break,
        }
    }
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| AppError::storage("A saved secret is not valid text."))
}

pub fn delete(project: &str, name: &str) {
    delete_from(&target(project, name), 0);
}

fn delete_from(base: &str, first: usize) {
    for index in first.. {
        let name = if index == 0 {
            base.to_string()
        } else {
            continuation(base, index)
        };
        if !store::delete(&name) {
            break;
        }
    }
}

#[cfg(windows)]
mod store {
    use std::{mem::zeroed, ptr::null_mut, slice};
    use windows_sys::Win32::{
        Foundation::{GetLastError, ERROR_NOT_FOUND},
        Security::Credentials::{
            CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE,
            CRED_TYPE_GENERIC,
        },
    };

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    pub fn write(target: &str, value: &[u8]) -> Result<(), u32> {
        let mut target = wide(target);
        let mut user = wide(super::PREFIX);
        // SAFETY: the struct holds only integers and pointers; all-zero is valid.
        let mut credential: CREDENTIALW = unsafe { zeroed() };
        credential.Type = CRED_TYPE_GENERIC;
        credential.TargetName = target.as_mut_ptr();
        credential.UserName = user.as_mut_ptr();
        credential.Persist = CRED_PERSIST_LOCAL_MACHINE;
        credential.CredentialBlobSize = value.len() as u32;
        // CredWriteW only reads the blob, despite the pointer being mutable.
        credential.CredentialBlob = value.as_ptr().cast_mut();
        // SAFETY: every pointer in `credential` is valid and NUL-terminated (or
        // sized by CredentialBlobSize) for the call; flags are zero.
        if unsafe { CredWriteW(&credential, 0) } == 0 {
            // SAFETY: no preconditions.
            return Err(unsafe { GetLastError() });
        }
        Ok(())
    }

    pub fn read(target: &str) -> Result<Option<Vec<u8>>, u32> {
        let target = wide(target);
        let mut credential: *mut CREDENTIALW = null_mut();
        // SAFETY: `target` is NUL-terminated and the out-pointer is writable.
        if unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut credential) } == 0 {
            // SAFETY: no preconditions.
            return match unsafe { GetLastError() } {
                ERROR_NOT_FOUND => Ok(None),
                code => Err(code),
            };
        }
        // SAFETY: on success `credential` points to a valid CREDENTIALW, whose blob
        // is CredentialBlobSize bytes (null when empty). Copied before CredFree.
        let value = unsafe {
            let found = &*credential;
            let size = found.CredentialBlobSize as usize;
            let bytes = if size == 0 || found.CredentialBlob.is_null() {
                vec![]
            } else {
                slice::from_raw_parts(found.CredentialBlob, size).to_vec()
            };
            CredFree(credential.cast());
            bytes
        };
        Ok(Some(value))
    }

    /// Whether a credential was deleted.
    pub fn delete(target: &str) -> bool {
        let target = wide(target);
        // SAFETY: `target` is NUL-terminated for the call.
        unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) != 0 }
    }
}

#[cfg(not(windows))]
mod store {
    pub fn write(_: &str, _: &[u8]) -> Result<(), u32> {
        Err(50) // ERROR_NOT_SUPPORTED
    }
    pub fn read(_: &str) -> Result<Option<Vec<u8>>, u32> {
        Err(50)
    }
    pub fn delete(_: &str) -> bool {
        false
    }
}

/// Some Windows sessions (a service account in CI) have no credential store.
#[cfg(test)]
pub fn unavailable_here() -> bool {
    const ERROR_NO_SUCH_LOGON_SESSION: u32 = 1312;
    let probe = format!("{PREFIX}/test-probe-{}", uuid::Uuid::new_v4());
    match store::write(&probe, b"x") {
        Ok(()) => {
            store::delete(&probe);
            false
        }
        Err(ERROR_NO_SUCH_LOGON_SESSION) => {
            println!("SKIPPED: this session has no credential store");
            true
        }
        Err(_) => false,
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// Against the real Credential Manager, under a project id nothing else uses.
    #[test]
    fn values_of_every_size_round_trip_and_leave_nothing_behind() {
        if unavailable_here() {
            return;
        }
        let project = uuid::Uuid::new_v4().to_string();
        let name = "OLUZA_TEST_SECRET";
        assert_eq!(load(&project, name).unwrap(), None);
        for value in [
            "short".to_string(),
            "x".repeat(CHUNK),
            "y".repeat(CHUNK + 1),
            // The largest value a variable can hold, with multi-byte text.
            "مرحبا-项目-".repeat(32 * 1024 / 22),
            "z".repeat(32 * 1024),
            // Shrinking must drop the old value's continuations.
            "tiny".to_string(),
        ] {
            save(&project, name, &value).unwrap();
            assert_eq!(load(&project, name).unwrap().as_deref(), Some(&*value));
        }
        assert!(!store::delete(&continuation(&target(&project, name), 1)));
        delete(&project, name);
        assert_eq!(load(&project, name).unwrap(), None);
    }

    #[test]
    fn a_value_is_stored_under_the_documented_target() {
        if unavailable_here() {
            return;
        }
        let project = uuid::Uuid::new_v4().to_string();
        save(&project, "API_KEY", "value").unwrap();
        let documented = format!("{PREFIX}/{project}/API_KEY");
        assert_eq!(store::read(&documented).unwrap().unwrap(), b"value");
        delete(&project, "API_KEY");
        assert_eq!(store::read(&documented).unwrap(), None);
    }
}
