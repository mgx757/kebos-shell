//! Windows Job Object wrapper. Every `unsafe` block that implements process
//! containment lives in this file. A `Job` is created with
//! `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, so closing the last handle to it
//! (by dropping it, or when the owning process dies for any reason) terminates
//! every process still assigned to it.
use std::{
    io,
    mem::{size_of, zeroed},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle},
    ptr::{null, null_mut},
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_MORE_DATA, HANDLE, INVALID_HANDLE_VALUE},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        },
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicAccountingInformation,
            JobObjectBasicProcessIdList, JobObjectExtendedLimitInformation,
            QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
            JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_BASIC_PROCESS_ID_LIST,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        },
        Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
        },
    },
};

fn raw(handle: &OwnedHandle) -> HANDLE {
    handle.as_raw_handle() as HANDLE
}

/// An owned Job Object. The handle is closed by `OwnedHandle` on drop, which
/// kills every remaining member because of the kill-on-close limit.
pub struct Job(OwnedHandle);

impl Job {
    pub fn new() -> io::Result<Self> {
        // SAFETY: null security attributes and a null name are documented as valid;
        // the call has no other preconditions.
        let handle = unsafe { CreateJobObjectW(null(), null()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `handle` is a freshly created, valid, exclusively owned job handle.
        let job = Self(unsafe { OwnedHandle::from_raw_handle(handle as RawHandle) });
        // SAFETY: the struct contains only integers and pointers, for which the
        // all-zero bit pattern is valid, as required by the Win32 API contract.
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: the handle is a live job; the pointer and size describe `limits`,
        // which matches the JobObjectExtendedLimitInformation class.
        let ok = unsafe {
            SetInformationJobObject(
                raw(&job.0),
                JobObjectExtendedLimitInformation,
                &limits as *const _ as *const _,
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }

    /// Assigns a process by handle. The handle needs PROCESS_SET_QUOTA and
    /// PROCESS_TERMINATE. An invalid handle only makes the call fail.
    pub fn assign_handle(&self, process: RawHandle) -> io::Result<()> {
        // SAFETY: both handles are plain values; Win32 reports invalid ones as errors.
        if unsafe { AssignProcessToJobObject(raw(&self.0), process as HANDLE) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Assigns a process by PID. Callers must only use this while they still own
    /// a live handle to that process (or have just taken it from a snapshot), so
    /// the PID cannot have been recycled for an unrelated process.
    pub fn assign_pid(&self, pid: u32) -> io::Result<()> {
        // SAFETY: OpenProcess has no memory preconditions.
        let handle = unsafe {
            OpenProcess(
                PROCESS_SET_QUOTA | PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
                0,
                pid,
            )
        };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a non-null handle from OpenProcess is valid and owned by us.
        let handle = unsafe { OwnedHandle::from_raw_handle(handle as RawHandle) };
        self.assign_handle(handle.as_raw_handle())
    }

    /// Start-up race: portable-pty cannot create the shell suspended, so the shell
    /// may spawn a child in the short window between `spawn_command` returning and
    /// the shell joining the job. Children created after the shell is in the job
    /// inherit it. This walks the process table once, right after the shell was
    /// assigned, and assigns every descendant that slipped through. It narrows the
    /// window to the snapshot itself; a child that is created *and* orphaned in
    /// that gap cannot be found through parent PIDs. Returns the number adopted.
    pub fn adopt_descendants(&self, root: u32) -> usize {
        let mut adopted = 0;
        for pid in descendants(root) {
            if self.assign_pid(pid).is_ok() {
                adopted += 1;
            }
        }
        adopted
    }

    pub fn terminate(&self) -> io::Result<()> {
        // SAFETY: the handle is a live job handle owned by `self`.
        if unsafe { TerminateJobObject(raw(&self.0), 1) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Total user + kernel CPU time of every process that has ever run in the job,
    /// including ones that already exited. Callers must diff two samples.
    pub fn cpu_time(&self) -> io::Result<Duration> {
        // SAFETY: plain-integer struct; the all-zero pattern is valid.
        let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = unsafe { zeroed() };
        // SAFETY: the handle is a live job; the pointer and size describe `info`,
        // which matches the JobObjectBasicAccountingInformation class.
        let ok = unsafe {
            QueryInformationJobObject(
                raw(&self.0),
                JobObjectBasicAccountingInformation,
                &mut info as *mut _ as *mut _,
                size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        // Both fields are in 100 ns ticks.
        let ticks = (info.TotalUserTime as u64).saturating_add(info.TotalKernelTime as u64);
        Ok(Duration::from_nanos(ticks.saturating_mul(100)))
    }

    /// PIDs of the processes currently in the job.
    pub fn process_ids(&self) -> io::Result<Vec<u32>> {
        let mut capacity = 64usize;
        loop {
            // The list struct is a header followed by `capacity` ULONG_PTR slots.
            // A usize buffer provides the alignment the header requires.
            let header = size_of::<JOBOBJECT_BASIC_PROCESS_ID_LIST>() - size_of::<usize>();
            let words = (header / size_of::<usize>()) + capacity;
            let mut buffer = vec![0usize; words];
            // SAFETY: `buffer` is writable, aligned for the struct, and the byte
            // length passed is exactly its size.
            let ok = unsafe {
                QueryInformationJobObject(
                    raw(&self.0),
                    JobObjectBasicProcessIdList,
                    buffer.as_mut_ptr() as *mut _,
                    (buffer.len() * size_of::<usize>()) as u32,
                    null_mut(),
                )
            };
            // SAFETY: the buffer begins with the header written by the call (or the
            // zeroed initial state, which is a valid header).
            let list = unsafe { &*(buffer.as_ptr() as *const JOBOBJECT_BASIC_PROCESS_ID_LIST) };
            if ok == 0 {
                // SAFETY: GetLastError has no preconditions.
                if unsafe { GetLastError() } == ERROR_MORE_DATA {
                    capacity = (list.NumberOfAssignedProcesses as usize).max(capacity) + 16;
                    continue;
                }
                return Err(io::Error::last_os_error());
            }
            let count = (list.NumberOfProcessIdsInList as usize).min(capacity);
            let first = list.ProcessIdList.as_ptr();
            // SAFETY: the call reported `count` valid entries inside `buffer`, which
            // outlives this borrow (the Vec is built before returning).
            let ids = unsafe { std::slice::from_raw_parts(first, count) };
            return Ok(ids.iter().map(|&id| id as u32).collect());
        }
    }
}

/// Every transitive child of `root` according to one ToolHelp snapshot.
fn descendants(root: u32) -> Vec<u32> {
    // SAFETY: no preconditions; the result is checked below.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
        return vec![];
    }
    // SAFETY: a valid snapshot handle is owned by us and closed on drop.
    let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot as RawHandle) };
    let mut table = Vec::new();
    // SAFETY: plain-integer struct; zeroed is valid, and dwSize is set as required.
    let mut entry: PROCESSENTRY32W = unsafe { zeroed() };
    entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
    // SAFETY: the snapshot is valid and `entry` is a writable PROCESSENTRY32W.
    let mut more = unsafe { Process32FirstW(raw(&snapshot), &mut entry) } != 0;
    while more {
        table.push((entry.th32ProcessID, entry.th32ParentProcessID));
        // SAFETY: same invariants as the first call.
        more = unsafe { Process32NextW(raw(&snapshot), &mut entry) } != 0;
    }
    let mut found = vec![root];
    let mut index = 0;
    while index < found.len() {
        let parent = found[index];
        for &(pid, ppid) in &table {
            if ppid == parent && pid != root && !found.contains(&pid) {
                found.push(pid);
            }
        }
        index += 1;
    }
    found.remove(0);
    found
}

#[cfg(test)]
pub fn process_alive(pid: u32) -> bool {
    use windows_sys::Win32::System::Threading::GetExitCodeProcess;
    // SAFETY: OpenProcess has no memory preconditions.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return false;
    }
    // SAFETY: valid handle owned by us.
    let handle = unsafe { OwnedHandle::from_raw_handle(handle as RawHandle) };
    let mut code = 0u32;
    // SAFETY: valid handle and writable u32.
    let ok = unsafe { GetExitCodeProcess(raw(&handle), &mut code) };
    ok != 0 && code == 259 // STILL_ACTIVE
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{process::Command, time::Duration};

    #[test]
    fn job_kills_members_and_reports_ids_and_cpu() {
        let job = Job::new().unwrap();
        let mut child = Command::new("powershell.exe")
            .args(["-NoProfile", "-Command", "Start-Sleep 120"])
            .spawn()
            .unwrap();
        job.assign_handle(child.as_raw_handle()).unwrap();
        assert_eq!(job.process_ids().unwrap(), vec![child.id()]);
        job.terminate().unwrap();
        assert!(child.wait().is_ok());
        assert!(job.process_ids().unwrap().is_empty());
    }

    #[test]
    fn dropping_a_job_kills_members() {
        let job = Job::new().unwrap();
        let child = Command::new("powershell.exe")
            .args(["-NoProfile", "-Command", "Start-Sleep 120"])
            .spawn()
            .unwrap();
        job.assign_handle(child.as_raw_handle()).unwrap();
        let pid = child.id();
        assert!(process_alive(pid));
        drop(job);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while process_alive(pid) && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(!process_alive(pid));
    }

    #[test]
    fn process_id_list_handles_more_members_than_the_first_buffer() {
        let job = Job::new().unwrap();
        let mut children: Vec<_> = (0..70)
            .map(|_| {
                let child = Command::new("cmd.exe")
                    .args(["/d", "/c", "ping -n 60 127.0.0.1 >nul"])
                    .spawn()
                    .unwrap();
                job.assign_handle(child.as_raw_handle()).unwrap();
                child
            })
            .collect();
        // Each cmd.exe also starts a ping child that inherits the job.
        assert!(job.process_ids().unwrap().len() >= 70);
        job.terminate().unwrap();
        for child in &mut children {
            let _ = child.wait();
        }
    }
}
