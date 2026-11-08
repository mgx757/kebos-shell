//! Command status from shell integration marks, `ESC ] 133 ; <mark> ST`, where ST
//! is BEL or `ESC \`: `A` prompt start, `B` input start, `C` command start and
//! `D[;<exit code>]` command end. A sequence can be split between chunks.
//!
//! A shell's output is not trusted: any program can print these marks. The worst
//! it can do is change a tab's mark, so a malformed mark is simply ignored.
use serde::Serialize;
use std::time::{Duration, Instant};

const PREFIX: &[u8] = b"\x1b]133;";
/// Longer than any mark this parser understands; a longer payload is dropped.
const MAX_PAYLOAD: usize = 32;
/// Commands shorter than this never show a mark, so `ls` doesn't flicker.
pub(super) const SHOWN_AFTER: Duration = Duration::from_millis(300);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mark {
    PromptStart,
    InputStart,
    CommandStart,
    /// The exit code, when the shell knows one.
    CommandEnd(Option<i32>),
}

fn mark_from(payload: &[u8]) -> Option<Mark> {
    let text = std::str::from_utf8(payload).ok()?;
    let mut parts = text.split(';');
    let mark = match parts.next()? {
        "A" => Mark::PromptStart,
        "B" => Mark::InputStart,
        "C" => Mark::CommandStart,
        "D" => match parts.next() {
            None | Some("") => Mark::CommandEnd(None),
            Some(code) => Mark::CommandEnd(Some(code.parse().ok()?)),
        },
        _ => return None,
    };
    Some(mark)
}

#[derive(Default)]
enum State {
    /// Looking for the prefix; the number of its bytes matched so far.
    #[default]
    Searching,
    Matched(usize),
    /// Inside the payload. The flag says the last byte was the ESC of an `ESC \`.
    Payload(Vec<u8>, bool),
}

#[derive(Default)]
pub(super) struct MarkParser {
    state: State,
}

impl MarkParser {
    /// Every complete mark in `bytes`, in order.
    pub(super) fn feed(&mut self, bytes: &[u8]) -> Vec<Mark> {
        let mut found = Vec::new();
        // Nearly all output has no ESC at all, so this is one scan in that case.
        if matches!(self.state, State::Searching) && !bytes.contains(&0x1b) {
            return found;
        }
        for &byte in bytes {
            self.state = match std::mem::take(&mut self.state) {
                State::Searching | State::Matched(0) => Self::start(byte),
                State::Matched(count) if byte == PREFIX[count] => {
                    if count + 1 == PREFIX.len() {
                        State::Payload(Vec::new(), false)
                    } else {
                        State::Matched(count + 1)
                    }
                }
                // Not a mark after all. This byte may start another one.
                State::Matched(_) => Self::start(byte),
                State::Payload(payload, true) => {
                    if byte == b'\\' {
                        found.extend(mark_from(&payload));
                        State::Searching
                    } else {
                        Self::start(byte)
                    }
                }
                State::Payload(payload, false) => match byte {
                    0x07 => {
                        found.extend(mark_from(&payload));
                        State::Searching
                    }
                    0x1b => State::Payload(payload, true),
                    _ if payload.len() >= MAX_PAYLOAD => State::Searching,
                    _ => {
                        let mut payload = payload;
                        payload.push(byte);
                        State::Payload(payload, false)
                    }
                },
            };
        }
        found
    }

    fn start(byte: u8) -> State {
        if byte == PREFIX[0] {
            State::Matched(1)
        } else {
            State::Searching
        }
    }
}

/// What a tab shows about its last command (`session-command-state`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum CommandState {
    /// No mark: nothing has run, or the last command was too short to show.
    Idle,
    Running,
    /// `code` is missing when the shell can't report one (cmd).
    Success {
        code: Option<i32>,
    },
    Failed {
        code: i32,
    },
}

/// Turns marks, and Enter where a shell has no command-start mark, into states.
#[derive(Default)]
pub(super) struct CommandTracker {
    parser: MarkParser,
    /// When the running command started.
    started: Option<Instant>,
    /// The prompt is waiting for input.
    at_prompt: bool,
    /// The shell marks command starts itself, so Enter isn't needed for that.
    marks_start: bool,
}

impl CommandTracker {
    /// The states that `bytes` of output lead to, in order.
    pub(super) fn output(&mut self, bytes: &[u8], now: Instant) -> Vec<CommandState> {
        let marks = self.parser.feed(bytes);
        marks
            .into_iter()
            .filter_map(|mark| self.mark(mark, now))
            .collect()
    }

    /// Input was sent. In a shell without a `C` mark (cmd), Enter at the prompt
    /// starts a command.
    pub(super) fn input(&mut self, data: &str, now: Instant) -> Option<CommandState> {
        if self.marks_start || !self.at_prompt || !data.contains('\r') {
            return None;
        }
        self.start(now)
    }

    pub(super) fn mark(&mut self, mark: Mark, now: Instant) -> Option<CommandState> {
        match mark {
            Mark::PromptStart => {
                self.at_prompt = false;
                None
            }
            Mark::InputStart => {
                self.at_prompt = true;
                None
            }
            Mark::CommandStart => {
                self.marks_start = true;
                // Enter already started it, before the shell's first own mark.
                if self.started.is_some() {
                    return None;
                }
                self.start(now)
            }
            Mark::CommandEnd(code) => {
                self.at_prompt = false;
                // An end with no start is a prompt drawn with nothing run before it.
                let started = self.started.take()?;
                Some(if now.saturating_duration_since(started) < SHOWN_AFTER {
                    CommandState::Idle
                } else {
                    match code {
                        Some(code) if code != 0 => CommandState::Failed { code },
                        code => CommandState::Success { code },
                    }
                })
            }
        }
    }

    fn start(&mut self, now: Instant) -> Option<CommandState> {
        self.at_prompt = false;
        self.started = Some(now);
        Some(CommandState::Running)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::{collection::vec, prelude::*};

    const WHOLE: &[u8] = b"PS> \x1b]133;D;3\x07\x1b]133;A\x1b\\x\x1b]133;B\x07dir\x1b]133;C\x07";
    const MARKS: [Mark; 4] = [
        Mark::CommandEnd(Some(3)),
        Mark::PromptStart,
        Mark::InputStart,
        Mark::CommandStart,
    ];

    fn marks(chunks: &[&[u8]]) -> Vec<Mark> {
        let mut parser = MarkParser::default();
        chunks.iter().flat_map(|c| parser.feed(c)).collect()
    }

    #[test]
    fn every_mark_is_found_with_either_terminator() {
        assert_eq!(marks(&[WHOLE]), MARKS);
        assert_eq!(
            marks(&[b"\x1b]133;D\x07\x1b]133;D;\x1b\\\x1b]133;D;-1\x07"]),
            [
                Mark::CommandEnd(None),
                Mark::CommandEnd(None),
                Mark::CommandEnd(Some(-1))
            ]
        );
    }

    #[test]
    fn a_split_at_any_byte_finds_the_same_marks() {
        for split in 1..WHOLE.len() {
            let (a, b) = WHOLE.split_at(split);
            assert_eq!(marks(&[a, b]), MARKS, "{split}");
        }
        let bytes: Vec<&[u8]> = WHOLE.chunks(1).collect();
        assert_eq!(marks(&bytes), MARKS);
    }

    #[test]
    fn malformed_and_other_sequences_are_ignored() {
        for text in [
            &b"\x1b]133;\x07"[..],
            b"\x1b]133;Z\x07",
            b"\x1b]133;D;x\x07",
            b"\x1b]133;D;99999999999\x07",
            b"\x1b]133;\xff\x07",
            b"\x1b]133;A\x1b[0m",
            b"\x1b]9;9;C:\\a\x07",
            b"\x1b]1337;A\x07",
            b"plain text",
        ] {
            assert_eq!(marks(&[text]), [], "{text:?}");
        }
    }

    #[test]
    fn a_mark_that_never_ends_is_dropped_and_parsing_recovers() {
        let mut parser = MarkParser::default();
        assert_eq!(parser.feed(b"\x1b]133;"), []);
        assert_eq!(parser.feed(&[b'x'; MAX_PAYLOAD + 10]), []);
        assert_eq!(parser.feed(b"\x1b]133;C\x07"), [Mark::CommandStart]);
    }

    #[test]
    fn a_false_start_can_begin_the_real_one() {
        assert_eq!(marks(&[b"\x1b\x1b]133;C\x07"]), [Mark::CommandStart]);
        assert_eq!(
            marks(&[b"\x1b]133;C\x1b\x1b]133;A\x07"]),
            [Mark::PromptStart]
        );
    }

    fn at(base: Instant, ms: u64) -> Instant {
        base + Duration::from_millis(ms)
    }

    #[test]
    fn a_long_command_runs_then_succeeds_or_fails() {
        let base = Instant::now();
        let mut tracker = CommandTracker::default();
        assert_eq!(tracker.output(b"\x1b]133;D;0\x07\x1b]133;A\x07", base), []);
        assert_eq!(
            tracker.output(b"\x1b]133;C\x07", at(base, 10)),
            [CommandState::Running]
        );
        assert_eq!(
            tracker.output(b"\x1b]133;D;0\x07", at(base, 2010)),
            [CommandState::Success { code: Some(0) }]
        );
        tracker.output(b"\x1b]133;C\x07", at(base, 3000));
        assert_eq!(
            tracker.output(b"\x1b]133;D;3\x07", at(base, 3400)),
            [CommandState::Failed { code: 3 }]
        );
    }

    #[test]
    fn a_short_command_ends_idle() {
        let base = Instant::now();
        let mut tracker = CommandTracker::default();
        tracker.output(b"\x1b]133;C\x07", base);
        assert_eq!(
            tracker.output(b"\x1b]133;D;1\x07", at(base, 299)),
            [CommandState::Idle]
        );
    }

    #[test]
    fn an_end_without_a_start_changes_nothing() {
        let base = Instant::now();
        let mut tracker = CommandTracker::default();
        assert_eq!(tracker.output(b"\x1b]133;D;5\x07", base), []);
        tracker.output(b"\x1b]133;C\x07\x1b]133;D;0\x07", base);
        assert_eq!(tracker.output(b"\x1b]133;D;0\x07", at(base, 900)), []);
    }

    #[test]
    fn without_start_marks_enter_at_the_prompt_starts_a_command() {
        let base = Instant::now();
        let mut tracker = CommandTracker::default();
        assert_eq!(tracker.input("dir\r", base), None, "no prompt yet");
        tracker.output(
            b"\x1b]133;D\x1b\\\x1b]133;A\x1b\\C:\\>\x1b]133;B\x1b\\",
            base,
        );
        assert_eq!(tracker.input("di", base), None);
        assert_eq!(tracker.input("r\r", base), Some(CommandState::Running));
        assert_eq!(tracker.input("\r", base), None, "a program reads input");
        assert_eq!(
            tracker.output(b"\x1b]133;D\x1b\\", at(base, 500)),
            [CommandState::Success { code: None }]
        );
    }

    #[test]
    fn a_start_mark_after_enter_is_the_same_command() {
        let base = Instant::now();
        let mut tracker = CommandTracker::default();
        tracker.output(b"\x1b]133;A\x07\x1b]133;B\x07", base);
        assert_eq!(tracker.input("\r", base), Some(CommandState::Running));
        assert_eq!(tracker.output(b"\x1b]133;C\x07", at(base, 5)), []);
        assert_eq!(
            tracker.output(b"\x1b]133;D;0\x07", at(base, 400)),
            [CommandState::Success { code: Some(0) }]
        );
    }

    #[test]
    fn with_start_marks_enter_is_not_a_start() {
        let base = Instant::now();
        let mut tracker = CommandTracker::default();
        tracker.output(b"\x1b]133;B\x07\x1b]133;C\x07\x1b]133;D;0\x07", base);
        tracker.output(b"\x1b]133;A\x07\x1b]133;B\x07", base);
        assert_eq!(tracker.input("\r", base), None);
    }

    proptest! {
        #![proptest_config(crate::proptest_support::config())]

        /// Whatever a program prints, nothing panics, and splits don't change the result.
        #[test]
        fn any_output_gives_the_same_marks_however_split(
            bytes in vec(prop_oneof![any::<u8>(), Just(0x1b), Just(0x07), Just(b']'), Just(b';'), Just(b'D')], 0..512),
            split in any::<prop::sample::Index>(),
        ) {
            let whole = marks(&[&bytes]);
            let (a, b) = bytes.split_at(split.index(bytes.len() + 1));
            prop_assert_eq!(marks(&[a, b]), whole);
        }
    }
}
