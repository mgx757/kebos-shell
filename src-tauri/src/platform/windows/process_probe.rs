//! Whether this user may end a process, and which Windows session it runs in.
use crate::platform::{ProcessAccess, ProcessProbe};
use windows_sys::Win32::{
    Foundation::{CloseHandle, GetLastError, ERROR_ACCESS_DENIED},
    System::{
        RemoteDesktop::ProcessIdToSessionId,
        Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE},
    },
};

pub fn probe(pid: u32) -> ProcessProbe {
    let mut session = 0u32;
    // SAFETY: `session` is a writable u32; the call has no other preconditions.
    let known = unsafe { ProcessIdToSessionId(pid, &mut session) } != 0;
    // SAFETY: OpenProcess has no memory preconditions.
    let handle = unsafe {
        OpenProcess(
            PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
            0,
            pid,
        )
    };
    let access = if handle.is_null() {
        // SAFETY: reads the calling thread's last error.
        if unsafe { GetLastError() } == ERROR_ACCESS_DENIED {
            ProcessAccess::Denied
        } else {
            ProcessAccess::Gone
        }
    } else {
        // SAFETY: a non-null handle from OpenProcess is valid and owned here.
        unsafe { CloseHandle(handle) };
        ProcessAccess::Allowed
    };
    ProcessProbe {
        session: known.then_some(session),
        access,
    }
}
