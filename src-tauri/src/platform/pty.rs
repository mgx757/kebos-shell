//! Pseudo consoles: everything the engine needs from one, behind [`PtySpawner`].
//! The types here are the same on every platform; the implementation is picked in
//! `platform/mod.rs`.
use super::ProcessGroup;
use crate::error::AppResult;
use std::{
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

/// A terminal size in character cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
}

/// A program and its arguments, before they are quoted into a command line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Added to the command line exactly as written, after the quoted arguments.
    pub verbatim: Option<String>,
    /// Variables for this shell, after the inherited ones.
    pub env: Vec<(String, String)>,
    /// The shell's name in error messages ("PowerShell", "Command Prompt").
    pub label: String,
}

/// Variables added to (or replacing) the parent's environment for every shell.
pub const SHELL_ENVIRONMENT: [(&str, &str); 3] = [
    ("TERM", "xterm-256color"),
    ("COLORTERM", "truecolor"),
    ("OLUZA_SHELL", "1"),
];

/// How the shell came to be in its process group. Written to the diagnostics log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartPath {
    /// Created with `PROC_THREAD_ATTRIBUTE_JOB_LIST`: a member from its first instruction.
    JobList,
    /// Created suspended, assigned, then resumed: no instruction ran outside the job.
    Suspended,
    /// No process group: best-effort cleanup.
    Uncontained,
}

/// Why [`super::wait_exit_or_wake`] returned.
#[derive(Debug, PartialEq, Eq)]
pub enum Woke {
    Exited,
    Woken,
}

/// The pseudo console itself. Dropping it closes the console, which blocks until
/// its output has been drained, so callers drop it on a thread of its own.
pub trait PtyConsole: Send {
    fn resize(&self, size: Size) -> io::Result<()>;
}

/// The process started on a pseudo console.
pub trait PtyChild: Send + Sync {
    fn pid(&self) -> Option<u32>;
    /// A handle of its own to the process, which a thread can wait on even after
    /// the child (and its handle) is dropped.
    fn exit_handle(&self) -> io::Result<super::ExitHandle>;
    /// The exit code once the process has ended.
    fn try_wait(&mut self) -> io::Result<Option<u32>>;
    fn kill(&mut self) -> io::Result<()>;
}

/// A shell freshly started on a new pseudo console.
pub struct Spawned {
    pub console: Box<dyn PtyConsole>,
    pub child: Box<dyn PtyChild>,
    pub reader: Box<dyn Read + Send>,
    pub writer: Box<dyn Write + Send>,
    /// The shell and everything it starts; `None` when it runs uncontained.
    pub group: Option<Box<dyn ProcessGroup>>,
    pub start: StartPath,
    /// How long the shell ran before it joined its group (zero when it never did).
    pub outside_job: Option<Duration>,
}

/// Starts shells on pseudo consoles.
pub trait PtySpawner: Send + Sync {
    fn name(&self) -> &'static str;
    /// Starts `command` in `directory` on a new pseudo console of `size`.
    fn spawn(&self, command: &ShellCommand, directory: &Path, size: Size) -> AppResult<Spawned>;
}
