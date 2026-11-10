//! `SecretStore` on Windows: generic credentials in Credential Manager.
use crate::platform::SecretStore;
use std::{io, mem::zeroed, ptr::null_mut, slice};
use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_NOT_FOUND},
    Security::Credentials::{
        CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE,
        CRED_TYPE_GENERIC,
    },
};

pub struct CredentialManager;

impl SecretStore for CredentialManager {
    fn write(&self, target: &str, user: &str, value: &[u8]) -> io::Result<()> {
        write(target, user, value).map_err(os_error)
    }

    fn read(&self, target: &str) -> io::Result<Option<Vec<u8>>> {
        read(target).map_err(os_error)
    }

    fn delete(&self, target: &str) -> bool {
        delete(target)
    }
}

fn os_error(code: u32) -> io::Error {
    io::Error::from_raw_os_error(code as i32)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn write(target: &str, user: &str, value: &[u8]) -> Result<(), u32> {
    let mut target = wide(target);
    let mut user = wide(user);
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

fn read(target: &str) -> Result<Option<Vec<u8>>, u32> {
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

fn delete(target: &str) -> bool {
    let target = wide(target);
    // SAFETY: `target` is NUL-terminated for the call.
    unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) != 0 }
}
