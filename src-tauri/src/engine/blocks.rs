//! The commands a session has run, kept for the MCP tools. They are built from
//! the same OSC 133 marks as the window's command blocks: the text between `B`
//! and `C` is the command line, the text between `C` and `D` its output. A shell
//! without those marks (cmd) records nothing.
use crate::mcp::text::{last_lines, plain};
use std::{collections::VecDeque, time::Instant};

const PREFIX: &[u8] = b"\x1b]133;";
/// Longer than any mark; a longer payload is not one.
const MAX_PAYLOAD: usize = 32;
/// Blocks kept per session.
const KEPT: usize = 20;
/// Raw bytes kept of one command's output.
const OUTPUT_BYTES: usize = 256 * 1024;
/// Raw bytes kept of one command line.
const INPUT_BYTES: usize = 8 * 1024;
/// Lines of output a block keeps.
pub const OUTPUT_LINES: usize = 200;
/// The longest command text kept, in characters.
const COMMAND_CHARS: usize = 2000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub command: String,
    pub exit_code: Option<i32>,
    pub duration_ms: u64,
    /// The last [`OUTPUT_LINES`] lines, as plain text.
    pub output: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Prompt,
    Input,
    Output,
}

pub struct BlockLog {
    carry: Vec<u8>,
    phase: Phase,
    input: Vec<u8>,
    output: Vec<u8>,
    command: String,
    started: Option<Instant>,
    blocks: VecDeque<Block>,
}

impl Default for BlockLog {
    fn default() -> Self {
        Self {
            carry: Vec::new(),
            phase: Phase::Prompt,
            input: Vec::new(),
            output: Vec::new(),
            command: String::new(),
            started: None,
            blocks: VecDeque::new(),
        }
    }
}

fn push_capped(buffer: &mut Vec<u8>, bytes: &[u8], cap: usize) {
    buffer.extend_from_slice(bytes);
    if buffer.len() > cap {
        let over = buffer.len() - cap;
        buffer.drain(..over);
    }
}

/// How many bytes at the end of `data` start the prefix without finishing it.
fn partial_prefix(data: &[u8]) -> usize {
    (1..PREFIX.len().min(data.len() + 1))
        .rev()
        .find(|&n| data.ends_with(&PREFIX[..n]))
        .unwrap_or(0)
}

impl BlockLog {
    /// The newest block, or the newest one that failed.
    pub fn last(&self, failed: bool) -> Option<&Block> {
        self.blocks
            .iter()
            .rev()
            .find(|b| !failed || b.exit_code.is_some_and(|code| code != 0))
    }

    /// Reads one chunk of the session's output.
    pub fn feed(&mut self, bytes: &[u8], now: Instant) {
        if self.carry.is_empty() && self.phase == Phase::Prompt && !bytes.contains(&0x1b) {
            return;
        }
        let mut data = std::mem::take(&mut self.carry);
        data.extend_from_slice(bytes);
        let mut pos = 0;
        while pos < data.len() {
            let rest = &data[pos..];
            let Some(at) = rest.windows(PREFIX.len()).position(|w| w == PREFIX) else {
                let keep = partial_prefix(rest);
                self.text(&rest[..rest.len() - keep]);
                self.carry = rest[rest.len() - keep..].to_vec();
                return;
            };
            self.text(&rest[..at]);
            let payload_at = pos + at + PREFIX.len();
            match terminator(&data[payload_at..]) {
                Term::Found(len, skip) => {
                    if let Some(mark) = mark_from(&data[payload_at..payload_at + len]) {
                        self.mark(mark, now);
                    }
                    pos = payload_at + len + skip;
                }
                Term::Incomplete if data.len() - payload_at <= MAX_PAYLOAD => {
                    self.carry = data[pos + at..].to_vec();
                    return;
                }
                // Not a mark after all: it is dropped and reading goes on after it.
                Term::Incomplete | Term::Broken => pos = payload_at,
            }
        }
    }

    fn text(&mut self, bytes: &[u8]) {
        match self.phase {
            Phase::Prompt => {}
            // A command is known by how it starts, so the start is what is kept.
            Phase::Input => {
                let room = INPUT_BYTES.saturating_sub(self.input.len());
                self.input
                    .extend_from_slice(&bytes[..bytes.len().min(room)]);
            }
            Phase::Output => push_capped(&mut self.output, bytes, OUTPUT_BYTES),
        }
    }

    fn mark(&mut self, mark: Mark, now: Instant) {
        match mark {
            Mark::Prompt => self.phase = Phase::Prompt,
            Mark::InputStart => {
                self.phase = Phase::Input;
                self.input.clear();
            }
            Mark::CommandStart => {
                self.phase = Phase::Output;
                self.output.clear();
                self.started = Some(now);
                let line = plain(&self.input);
                let line = line.lines().rev().find(|l| !l.trim().is_empty());
                self.command = line
                    .unwrap_or_default()
                    .trim()
                    .chars()
                    .take(COMMAND_CHARS)
                    .collect();
            }
            Mark::CommandEnd(code) => {
                self.phase = Phase::Prompt;
                let Some(started) = self.started.take() else {
                    return;
                };
                let block = Block {
                    command: std::mem::take(&mut self.command),
                    exit_code: code,
                    duration_ms: u64::try_from(now.saturating_duration_since(started).as_millis())
                        .unwrap_or(u64::MAX),
                    output: last_lines(&plain(&self.output), OUTPUT_LINES),
                };
                self.output.clear();
                if self.blocks.len() == KEPT {
                    self.blocks.pop_front();
                }
                self.blocks.push_back(block);
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Mark {
    Prompt,
    InputStart,
    CommandStart,
    CommandEnd(Option<i32>),
}

fn mark_from(payload: &[u8]) -> Option<Mark> {
    let text = std::str::from_utf8(payload).ok()?;
    let mut parts = text.split(';');
    Some(match parts.next()? {
        "A" => Mark::Prompt,
        "B" => Mark::InputStart,
        "C" => Mark::CommandStart,
        "D" => match parts.next() {
            None | Some("") => Mark::CommandEnd(None),
            Some(code) => Mark::CommandEnd(Some(code.parse().ok()?)),
        },
        _ => return None,
    })
}

enum Term {
    /// The payload's length and how many bytes its terminator takes.
    Found(usize, usize),
    Incomplete,
    Broken,
}

fn terminator(data: &[u8]) -> Term {
    for (i, &byte) in data.iter().enumerate() {
        match byte {
            0x07 => return Term::Found(i, 1),
            0x1b => {
                return match data.get(i + 1) {
                    Some(b'\\') => Term::Found(i, 2),
                    Some(_) => Term::Broken,
                    None => Term::Incomplete,
                }
            }
            _ => {}
        }
        if i >= MAX_PAYLOAD {
            return Term::Broken;
        }
    }
    Term::Incomplete
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUN: &[u8] = b"\x1b]133;A\x07PS> \x1b]133;B\x07\x1b[93mdir\x1b[0m\x1b]133;C\x07a.txt\r\nb.txt\r\n\x1b]133;D;2\x07\x1b]133;A\x07PS> ";

    fn log(chunks: &[&[u8]]) -> BlockLog {
        let mut log = BlockLog::default();
        let now = Instant::now();
        for chunk in chunks {
            log.feed(chunk, now);
        }
        log
    }

    #[test]
    fn a_run_becomes_a_block() {
        let log = log(&[RUN]);
        let block = log.last(false).unwrap();
        assert_eq!(block.command, "dir");
        assert_eq!(block.exit_code, Some(2));
        assert_eq!(block.output, "a.txt\nb.txt");
        assert_eq!(log.last(true), Some(block));
    }

    #[test]
    fn a_split_at_any_byte_gives_the_same_block() {
        let whole = log(&[RUN]).last(false).cloned();
        assert!(whole.is_some());
        for split in 1..RUN.len() {
            let (a, b) = RUN.split_at(split);
            assert_eq!(log(&[a, b]).last(false).cloned(), whole, "{split}");
        }
        let bytes: Vec<&[u8]> = RUN.chunks(1).collect();
        assert_eq!(log(&bytes).last(false).cloned(), whole);
    }

    #[test]
    fn only_a_failure_answers_the_failed_query_and_output_is_capped() {
        let mut text = b"\x1b]133;B\x07ok\x1b]133;C\x07fine\x1b]133;D;0\x07".to_vec();
        text.extend_from_slice(b"\x1b]133;B\x07big\x1b]133;C\x07");
        for n in 0..400 {
            text.extend_from_slice(format!("line {n}\r\n").as_bytes());
        }
        text.extend_from_slice(b"\x1b]133;D;1\x07");
        let log = log(&[&text]);
        assert_eq!(log.last(false).unwrap().command, "big");
        let failed = log.last(true).unwrap();
        assert_eq!(failed.output.lines().count(), OUTPUT_LINES);
        assert!(failed.output.ends_with("line 399"));
        let ok = super::tests::log(&[b"\x1b]133;B\x07ls\x1b]133;C\x07x\x1b]133;D;0\x07"]);
        assert!(ok.last(true).is_none() && ok.last(false).is_some());
    }

    fn run_of(command: &str) -> Vec<u8> {
        format!("\x1b]133;A\x07$ \x1b]133;B\x07{command}\r\n\x1b]133;C\x07out\r\n\x1b]133;D;0\x07")
            .into_bytes()
    }

    #[test]
    fn quotes_pipes_redirects_and_arabic_are_kept_as_typed_at_any_split() {
        for command in [
            r#"echo "a 'b' \"c\"" 'd "e"' | grep -v "x|y" > "out file.txt" 2>&1 < in.txt"#,
            r#"Get-Content 'it''s.txt' | ForEach-Object { "$_ `"q`"" } >> $env:TEMP\o.txt"#,
            "echo مرحبا بالعالم | tee ملف.txt && cat < ملف.txt # تعليق",
            "echo 项目 🙂 e\u{301} \u{200f}x\u{200e} ~ ! @ # $ % ^ & * ( ) [ ] { } ; ` \\",
        ] {
            let run = run_of(command);
            assert_eq!(log(&[&run]).last(false).unwrap().command, command);
            for split in 1..run.len() {
                let (a, b) = run.split_at(split);
                let block = log(&[a, b]).last(false).cloned().unwrap();
                assert_eq!(block.command, command, "{split}");
                assert_eq!(block.output, "out");
            }
        }
    }

    #[test]
    fn a_very_long_command_keeps_its_start() {
        let words: Vec<String> = (0..20_000).map(|n| format!("كلمة{n}")).collect();
        let command = words.join(" ");
        assert!(command.len() > 4 * INPUT_BYTES);
        let block = log(&[&run_of(&command)]).last(false).cloned().unwrap();
        assert_eq!(block.command.chars().count(), COMMAND_CHARS);
        assert!(command.starts_with(&block.command), "{:.80}", block.command);
        // One line of output with no line break at all is kept from its end.
        let mut run = b"\x1b]133;B\x07big\x1b]133;C\x07".to_vec();
        run.extend("م".repeat(OUTPUT_BYTES).bytes());
        run.extend_from_slice(b"END\x1b]133;D;0\x07");
        let block = log(&[&run]).last(false).cloned().unwrap();
        assert!(block.output.ends_with("مEND") && block.output.len() <= OUTPUT_BYTES);
    }

    #[test]
    fn a_shell_without_marks_records_nothing() {
        let log = log(&[b"C:\\> dir\r\n a.txt\r\nC:\\>"]);
        assert!(log.last(false).is_none());
    }
}
