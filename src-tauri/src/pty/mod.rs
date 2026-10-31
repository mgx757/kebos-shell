//! Pseudo consoles: everything the engine needs from one, behind [`PtyBackend`].
//!
//! - [`win::WinPty`] (the default) drives the Windows pseudo console straight from
//!   kernel32 and starts the shell inside its Job Object.
//! - [`legacy::LegacyPty`] is the portable-pty code of 0.2.1, unchanged, selected
//!   with `OLUZA_SHELL_PTY=legacy`.
//!
//! TODO(0.3): remove `LegacyPty`, the `portable-pty` dependency and the
//! `OLUZA_SHELL_PTY` switch if 0.2.2 shipped without a regression that needed them.
mod legacy;
#[cfg(test)]
#[cfg(windows)]
mod tests;
#[cfg(windows)]
mod win;
#[cfg(windows)]
pub use win::{wait_exit_or_wake, WakeEvent, Woke};

use crate::error::AppResult;
use std::{
    collections::BTreeMap,
    ffi::OsString,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::OnceLock,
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
    /// The shell's name in error messages ("PowerShell", "Command Prompt").
    pub label: &'static str,
}

/// Variables added to (or replacing) the parent's environment for every shell.
pub const SHELL_ENVIRONMENT: [(&str, &str); 3] = [
    ("TERM", "xterm-256color"),
    ("COLORTERM", "truecolor"),
    ("OLUZA_SHELL", "1"),
];

/// How the shell came to be in its Job Object. Written to the diagnostics log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartPath {
    /// Created with `PROC_THREAD_ATTRIBUTE_JOB_LIST`: a member from its first instruction.
    JobList,
    /// Created suspended, assigned, then resumed: no instruction ran outside the job.
    Suspended,
    /// Assigned after it had started (portable-pty): it ran briefly outside the job.
    AssignedAfterStart,
    /// No Job Object: best-effort cleanup.
    Uncontained,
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
    #[cfg(windows)]
    fn wait_handle(&self) -> io::Result<std::os::windows::io::OwnedHandle>;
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
    #[cfg(windows)]
    pub job: Option<crate::job::Job>,
    pub start: StartPath,
    /// How long the shell ran before it joined its job (zero when it never did).
    pub outside_job: Option<Duration>,
    /// The console asks for the cursor position once at start-up and waits for an
    /// answer (portable-pty passes `PSEUDOCONSOLE_INHERIT_CURSOR`).
    pub answers_cursor_query: bool,
}

pub trait PtyBackend: Send + Sync {
    fn name(&self) -> &'static str;
    /// Starts `command` in `directory` on a new pseudo console of `size`.
    fn spawn(&self, command: &ShellCommand, directory: &Path, size: Size) -> AppResult<Spawned>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    WinPty,
    Legacy,
}

static ACTIVE: OnceLock<Kind> = OnceLock::new();

/// The value of `OLUZA_SHELL_PTY` that selects a backend. Anything but `legacy`
/// (in any case) selects the default.
pub fn parse_kind(value: Option<&str>) -> Kind {
    match value {
        Some(value) if value.trim().eq_ignore_ascii_case("legacy") && cfg!(windows) => Kind::Legacy,
        _ if cfg!(windows) => Kind::WinPty,
        _ => Kind::Legacy,
    }
}

/// The active backend. `OLUZA_SHELL_PTY` is read once, the first time this runs.
pub fn active_kind() -> Kind {
    *ACTIVE.get_or_init(|| parse_kind(std::env::var("OLUZA_SHELL_PTY").ok().as_deref()))
}

/// Used by the elevated host before anything else runs. Its environment comes
/// from the unelevated user, so it never lets that choose code for an elevated
/// process: portable-pty would load a `conpty.dll` found on the user's PATH.
/// Returns false if another backend had somehow been chosen already.
pub fn require_winpty() -> bool {
    *ACTIVE.get_or_init(|| Kind::WinPty) == Kind::WinPty
}

pub fn active() -> &'static dyn PtyBackend {
    match active_kind() {
        #[cfg(windows)]
        Kind::WinPty => &win::WinPty,
        _ => &legacy::LegacyPty,
    }
}

/// Appends `arg` quoted so that `CommandLineToArgvW` (and the MSVC C runtime)
/// reads it back unchanged.
fn append_quoted(arg: &str, line: &mut String) {
    if !arg.is_empty() && !arg.contains([' ', '\t', '\n', '\x0b', '"']) {
        line.push_str(arg);
        return;
    }
    line.push('"');
    let mut backslashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                // Backslashes before a quote are doubled, and the quote is escaped.
                line.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                line.push('"');
                backslashes = 0;
            }
            _ => {
                line.extend(std::iter::repeat_n('\\', backslashes));
                line.push(c);
                backslashes = 0;
            }
        }
    }
    // Backslashes before the closing quote are doubled too.
    line.extend(std::iter::repeat_n('\\', backslashes * 2));
    line.push('"');
}

fn is_cmd(program: &Path) -> bool {
    program
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("cmd.exe"))
}

/// The command line `CreateProcessW` receives: the program, then each argument
/// quoted by the `CommandLineToArgvW` rules. cmd.exe does not use those rules:
/// with `/s /c` it removes the first and last quote and runs everything between
/// them as typed, so the text after `/c` is wrapped in one pair of quotes and
/// never escaped.
pub fn command_line(command: &ShellCommand) -> String {
    let mut line = String::new();
    append_quoted(&command.program.to_string_lossy(), &mut line);
    let mut args = command.args.iter();
    while let Some(arg) = args.next() {
        line.push(' ');
        if is_cmd(&command.program) && arg.eq_ignore_ascii_case("/c") {
            let rest: Vec<&str> = args.by_ref().map(String::as_str).collect();
            line.push_str(arg);
            line.push_str(" \"");
            line.push_str(&rest.join(" "));
            line.push('"');
            break;
        }
        append_quoted(arg, &mut line);
    }
    line
}

/// A `CREATE_UNICODE_ENVIRONMENT` block: `base` with `extra` added or replacing
/// variables of the same name (names compare case-insensitively), sorted by name
/// ignoring case as Windows expects, each `NAME=value` ending in NUL and the
/// block ending in one more NUL.
pub fn environment_block(
    base: impl IntoIterator<Item = (OsString, OsString)>,
    extra: &[(&str, &str)],
) -> Vec<u16> {
    #[cfg(windows)]
    use std::os::windows::ffi::OsStrExt;
    let mut variables: BTreeMap<String, (OsString, OsString)> = BTreeMap::new();
    let entries = base.into_iter().chain(
        extra
            .iter()
            .map(|(name, value)| (OsString::from(name), OsString::from(value))),
    );
    for (name, value) in entries {
        if name.is_empty() {
            continue;
        }
        variables.insert(name.to_string_lossy().to_uppercase(), (name, value));
    }
    let mut block = Vec::new();
    for (name, value) in variables.into_values() {
        #[cfg(windows)]
        {
            block.extend(name.encode_wide());
            block.push(u16::from(b'='));
            block.extend(value.encode_wide());
        }
        #[cfg(not(windows))]
        block.extend(
            format!("{}={}", name.to_string_lossy(), value.to_string_lossy()).encode_utf16(),
        );
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    block
}
