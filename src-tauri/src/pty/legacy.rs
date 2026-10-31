//! The portable-pty backend of 0.2.1, kept unchanged behind [`PtyBackend`] for one
//! release (`OLUZA_SHELL_PTY=legacy`). portable-pty prefers a `conpty.dll` it finds
//! on the DLL search path over the one in Windows, and it cannot start the shell
//! suspended, so the shell runs briefly before it joins its job.
//!
//! TODO(0.3): delete this file and the portable-pty dependency.
use super::{PtyBackend, PtyChild, PtyConsole, ShellCommand, Size, Spawned, StartPath};
use crate::error::{AppError, AppResult};
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use std::{io, path::Path, time::Duration};

pub struct LegacyPty;

struct Console(Box<dyn MasterPty + Send>);

impl PtyConsole for Console {
    fn resize(&self, size: Size) -> io::Result<()> {
        self.0
            .resize(PtySize {
                rows: size.rows,
                cols: size.cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(io::Error::other)
    }
}

struct Process(Box<dyn Child + Send + Sync>);

impl PtyChild for Process {
    fn pid(&self) -> Option<u32> {
        self.0.process_id()
    }

    #[cfg(windows)]
    fn wait_handle(&self) -> io::Result<std::os::windows::io::OwnedHandle> {
        let handle = self
            .0
            .as_raw_handle()
            .ok_or_else(|| io::Error::other("no process handle"))?;
        // `self.0` owns the handle and keeps it open during the call.
        super::win::duplicate_process_handle(handle)
    }

    fn try_wait(&mut self) -> io::Result<Option<u32>> {
        Ok(self.0.try_wait()?.map(|status| status.exit_code()))
    }

    fn kill(&mut self) -> io::Result<()> {
        self.0.kill()
    }
}

impl PtyBackend for LegacyPty {
    fn name(&self) -> &'static str {
        "legacy (portable-pty)"
    }

    fn spawn(&self, command: &ShellCommand, directory: &Path, size: Size) -> AppResult<Spawned> {
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: size.rows,
                cols: size.cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| AppError::io(format!("Cannot create Windows ConPTY: {e}")))?;
        let mut cmd = CommandBuilder::new(&command.program);
        cmd.args(&command.args);
        cmd.cwd(directory);
        for (name, value) in super::SHELL_ENVIRONMENT {
            cmd.env(name, value);
        }
        let reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| AppError::io(e.to_string()))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|e| AppError::io(e.to_string()))?;
        let child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| AppError::io(format!("Cannot start {}: {e}", command.label)))?;
        drop(pair.slave);
        #[cfg(windows)]
        let (job, outside_job) = match contain(child.as_ref()) {
            Some((job, outside)) => (Some(job), outside),
            None => (None, None),
        };
        #[cfg(not(windows))]
        let outside_job = None;
        #[cfg(windows)]
        let start = if job.is_some() {
            StartPath::AssignedAfterStart
        } else {
            StartPath::Uncontained
        };
        #[cfg(not(windows))]
        let start = StartPath::Uncontained;
        Ok(Spawned {
            console: Box::new(Console(pair.master)),
            child: Box::new(Process(child)),
            reader,
            writer,
            #[cfg(windows)]
            job,
            start,
            outside_job,
            answers_cursor_query: true,
        })
    }
}

/// Creates the session's Job Object and puts the freshly spawned shell in it.
/// A failure is not fatal: the session runs with best-effort cleanup instead.
/// Also returns how long the shell had been running when it joined the job.
#[cfg(windows)]
fn contain(child: &(dyn Child + Send + Sync)) -> Option<(crate::job::Job, Option<Duration>)> {
    let job = crate::job::Job::new().ok()?;
    let pid = child.process_id()?;
    // Prefer the handle portable-pty already owns for the child; otherwise open one
    // by PID, which is safe because `child` keeps the process (and its PID) alive.
    match child.as_raw_handle() {
        Some(handle) => job.assign_handle(handle),
        None => job.assign_pid(pid),
    }
    .ok()?;
    let outside = child
        .as_raw_handle()
        .and_then(|handle| crate::job::process_age(handle).ok());
    job.adopt_descendants(pid);
    Some((job, outside))
}
