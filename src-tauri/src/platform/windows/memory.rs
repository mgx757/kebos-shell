//! Process memory for the Health page: private bytes, working set and handle
//! count, another process's command line, trimming our own working set, and
//! asking WebView2 to use less memory.
use super::super::{MemoryProbe, ProcessMemory};
use std::{
    mem::{size_of, zeroed},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle},
    ptr::null_mut,
};
use windows_sys::{
    Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation},
    Win32::{
        Foundation::{HANDLE, UNICODE_STRING},
        System::{
            ProcessStatus::{
                K32EmptyWorkingSet, K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
                PROCESS_MEMORY_COUNTERS_EX,
            },
            Threading::{
                GetCurrentProcess, GetProcessHandleCount, OpenProcess,
                PROCESS_QUERY_LIMITED_INFORMATION,
            },
        },
    },
};

/// `GetProcessMemoryInfo` and `NtQueryInformationProcess`.
pub struct WindowsMemory;

fn open(pid: u32) -> Option<OwnedHandle> {
    // SAFETY: OpenProcess has no memory preconditions.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    // SAFETY: a non-null handle from OpenProcess is valid and owned by us.
    (!handle.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(handle as RawHandle) })
}

fn memory_of(process: HANDLE) -> Option<ProcessMemory> {
    // SAFETY: plain-integer struct; the all-zero pattern is valid.
    let mut memory: PROCESS_MEMORY_COUNTERS_EX = unsafe { zeroed() };
    memory.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    // SAFETY: `process` is valid for the call; `memory` is writable for `cb` bytes,
    // and the EX struct starts with the fields of the type the signature names.
    let read = unsafe {
        K32GetProcessMemoryInfo(
            process,
            (&raw mut memory).cast::<PROCESS_MEMORY_COUNTERS>(),
            memory.cb,
        )
    };
    (read != 0).then_some(ProcessMemory {
        private_bytes: memory.PrivateUsage as u64,
        working_set: memory.WorkingSetSize as u64,
    })
}

impl MemoryProbe for WindowsMemory {
    fn own(&self) -> Option<(ProcessMemory, u32)> {
        // SAFETY: the pseudo handle of the current process is always valid.
        let process = unsafe { GetCurrentProcess() };
        let memory = memory_of(process)?;
        let mut handles = 0u32;
        // SAFETY: valid pseudo handle; `handles` is writable.
        unsafe { GetProcessHandleCount(process, &mut handles) };
        Some((memory, handles))
    }

    fn process(&self, pid: u32) -> Option<ProcessMemory> {
        let handle = open(pid)?;
        memory_of(handle.as_raw_handle() as HANDLE)
    }

    fn command_line(&self, pid: u32) -> Option<String> {
        let handle = open(pid)?;
        let mut needed = 0u32;
        // SAFETY: a size query: no buffer, `needed` is writable.
        unsafe {
            NtQueryInformationProcess(
                handle.as_raw_handle() as HANDLE,
                ProcessCommandLineInformation,
                null_mut(),
                0,
                &mut needed,
            )
        };
        if (needed as usize) < size_of::<UNICODE_STRING>() || needed > 1 << 20 {
            return None;
        }
        // u64 keeps the buffer aligned for the UNICODE_STRING at its start.
        let mut buffer = vec![0u64; (needed as usize).div_ceil(8)];
        // SAFETY: `buffer` is writable for `needed` bytes and suitably aligned.
        let status = unsafe {
            NtQueryInformationProcess(
                handle.as_raw_handle() as HANDLE,
                ProcessCommandLineInformation,
                buffer.as_mut_ptr().cast(),
                needed,
                &mut needed,
            )
        };
        if status < 0 {
            return None;
        }
        // SAFETY: on success the buffer starts with a UNICODE_STRING whose text
        // lies inside the same buffer.
        let text = unsafe {
            let header = &*buffer.as_ptr().cast::<UNICODE_STRING>();
            if header.Buffer.is_null() {
                return None;
            }
            std::slice::from_raw_parts(header.Buffer, usize::from(header.Length) / 2)
        };
        Some(String::from_utf16_lossy(text))
    }

    fn trim_own_working_set(&self) -> bool {
        // SAFETY: the pseudo handle of the current process is always valid.
        unsafe { K32EmptyWorkingSet(GetCurrentProcess()) != 0 }
    }
}

/// Sets WebView2's `MemoryUsageTargetLevel` to Low or Normal.
pub fn set_webview_memory_low(window: &tauri::WebviewWindow, low: bool) -> std::io::Result<()> {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows_core::Interface;
    let level = if low {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
    } else {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
    };
    window
        .with_webview(move |webview| {
            // SAFETY: COM calls on the controller WebView2 handed us, on its own
            // thread; an older runtime without the interface fails the cast.
            let result = unsafe {
                webview
                    .controller()
                    .CoreWebView2()
                    .and_then(|core| core.cast::<ICoreWebView2_19>())
                    .and_then(|core| core.SetMemoryUsageTargetLevel(level))
            };
            if let Err(error) = result {
                tracing::warn!(%error, low, "WebView2 memory target");
            }
        })
        .map_err(std::io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_its_own_memory_and_command_line() {
        let (memory, handles) = WindowsMemory.own().unwrap();
        assert!(memory.private_bytes > 0 && memory.working_set > 0 && handles > 0);
        let line = WindowsMemory.command_line(std::process::id()).unwrap();
        assert!(!line.is_empty());
        assert!(WindowsMemory.process(std::process::id()).is_some());
    }
}
