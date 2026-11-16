//! How a command becomes a `CreateProcessW` command line and environment block.
use crate::error::{AppError, AppResult};
use crate::platform::ShellCommand;
use std::{collections::BTreeMap, ffi::OsString, os::windows::ffi::OsStrExt, path::Path};

/// Appends `arg` quoted so that `CommandLineToArgvW` (and the MSVC C runtime)
/// reads it back unchanged. Git Bash (MSYS) reads its command line by rules of
/// its own: in an argument without quotes it expands wildcards, braces and `~`,
/// reads `'` as a quote and a leading `@file` as a file of arguments. Quotes
/// stop all of that and change nothing for a program that follows the usual
/// rules, so such an argument gets them.
fn append_quoted(arg: &str, line: &mut String) {
    const NEEDS_QUOTES: [char; 13] = [
        ' ', '\t', '\n', '\x0b', '"', '*', '?', '[', ']', '{', '}', '~', '\'',
    ];
    if !arg.is_empty() && !arg.contains(NEEDS_QUOTES) && !arg.starts_with('@') {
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
    if let Some(verbatim) = &command.verbatim {
        line.push(' ');
        line.push_str(verbatim);
    }
    line
}

/// The command line, refused if it holds a NUL: Windows would end the string there
/// and run the rest of the command without whatever followed.
pub fn checked_command_line(command: &ShellCommand) -> AppResult<String> {
    let line = command_line(command);
    if line.contains('\0') {
        return Err(AppError::invalid(
            "A command line can't contain a null character.",
        ));
    }
    Ok(line)
}

/// A `CREATE_UNICODE_ENVIRONMENT` block: `base` with `extra` added or replacing
/// variables of the same name (names compare case-insensitively), sorted by name
/// ignoring case as Windows expects, each `NAME=value` ending in NUL and the
/// block ending in one more NUL.
pub fn environment_block(
    base: impl IntoIterator<Item = (OsString, OsString)>,
    extra: &[(&str, &str)],
) -> Vec<u16> {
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
        block.extend(name.encode_wide());
        block.push(u16::from(b'='));
        block.extend(value.encode_wide());
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    block
}
