//! `HostTransport` on Windows: local named pipes with an explicit ACL, and the
//! process at the other end of one.
use super::elevation::wide;
use std::{io, os::windows::io::AsRawHandle};
use tokio::net::windows::named_pipe::{NamedPipeClient, NamedPipeServer, ServerOptions};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::{
        Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW, SECURITY_ATTRIBUTES,
    },
    System::Pipes::{GetNamedPipeClientProcessId, GetNamedPipeServerProcessId},
};

/// A local pipe that only the listed accounts (SIDs, or aliases like `SY`) can
/// open, refusing remote clients. `first` fails if the name is already taken;
/// `single` allows no second instance of the name.
pub fn private_pipe(
    name: &str,
    allowed: &[&str],
    first: bool,
    single: bool,
) -> io::Result<NamedPipeServer> {
    let aces: String = allowed
        .iter()
        .map(|sid| format!("(A;;GA;;;{sid})"))
        .collect();
    let descriptor = wide(format!("D:P{aces}"));
    let mut security_descriptor = std::ptr::null_mut();
    // SAFETY: `descriptor` is NUL-terminated and outlives the call; the returned
    // descriptor is freed below once the pipe has copied it.
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            descriptor.as_ptr(),
            1,
            &mut security_descriptor,
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: security_descriptor,
        bInheritHandle: 0,
    };
    let mut options = ServerOptions::new();
    if single {
        options.max_instances(1);
    }
    // SAFETY: `attributes` points at a valid descriptor for the whole call.
    let server = unsafe {
        options
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .create_with_security_attributes_raw(name, &attributes as *const _ as _)
    };
    // SAFETY: allocated by the conversion above with LocalAlloc.
    unsafe { LocalFree(security_descriptor as _) };
    server
}

/// The process ID of the client connected to `pipe`.
pub fn client_pid(pipe: &NamedPipeServer) -> io::Result<u32> {
    let mut pid = 0;
    // SAFETY: the handle is the open pipe; `pid` is a valid out pointer.
    if unsafe { GetNamedPipeClientProcessId(pipe.as_raw_handle() as _, &mut pid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(pid)
}

/// The process ID of the server at the other end of `pipe`.
pub fn server_pid(pipe: &NamedPipeClient) -> io::Result<u32> {
    let mut pid = 0;
    // SAFETY: the handle is the open pipe; `pid` is a valid out pointer.
    if unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle() as _, &mut pid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(pid)
}
