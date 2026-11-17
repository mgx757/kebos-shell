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

/// A running command is active while it printed something this recently.
pub(super) const ACTIVE_FOR: Duration = Duration::from_secs(2);
/// Small output this soon after the user's input is the echo or redraw of typing.
const ECHO_WINDOW: Duration = Duration::from_millis(200);
/// Output shorter than this is "small".
const SMALL: usize = 512;
/// A small chunk counts only when another one came this shortly before it, so a
/// lone redraw (a clock, a cursor) doesn't count as activity.
const PAIR_WINDOW: Duration = Duration::from_secs(1);
/// Active this long, then idle: finished, and waiting for the user (the green ✓).
const WAIT_AFTER: Duration = Duration::from_secs(3);

/// What a tab shows about its last command (`session-command-state`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum CommandState {
    /// No mark: nothing has run, the last command was too short to show, or the
    /// running command is idle.
    Idle,
    /// Running and active.
    Running,
    /// Was busy for a while and is now idle, or said it is done: shown as a
    /// green ✓ "Finished, waiting for you" until input or new activity.
    Waiting,
    /// `code` is missing when the shell can't report one (cmd).
    Success {
        code: Option<i32>,
    },
    Failed {
        code: i32,
    },
}

/// What the running command's tab shows, so only changes are sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shown {
    Quiet,
    Running,
    Waiting,
}

struct Run {
    started: Instant,
    /// The last output that counted as activity. `None` while the command hasn't
    /// printed anything, which keeps a silent command (`Start-Sleep`) active.
    last_active: Option<Instant>,
    /// The start of the current active stretch; `None` while idle.
    active_since: Option<Instant>,
    /// The last small chunk, counted or not.
    last_small: Option<Instant>,
    /// Started by Enter: output up to the next newline is the shell echoing the
    /// submitted line, not the command.
    echoing: bool,
    shown: Shown,
}

/// Turns marks, and Enter where a shell has no command-start mark, into states;
/// while a command runs, its output decides whether it is active or idle.
#[derive(Default)]
pub(super) struct CommandTracker {
    parser: MarkParser,
    /// The running command.
    run: Option<Run>,
    /// The prompt is waiting for input.
    at_prompt: bool,
    /// The shell marks command starts itself, so Enter isn't needed for that.
    marks_start: bool,
    last_input: Option<Instant>,
    /// Something was typed since the prompt was drawn: the line may not be empty.
    typed: bool,
    /// The session is the focused tab of the focused window.
    focused: bool,
    /// A timer thread will call [`Self::tick`].
    timer: bool,
}

impl CommandTracker {
    /// At its prompt with nothing running, as the shell's own marks say. A shell
    /// without marks (or one that hasn't drawn a prompt yet) is never idle here.
    pub(super) fn idle_at_prompt(&self) -> bool {
        self.at_prompt && self.run.is_none()
    }

    /// Idle at its prompt with nothing typed since the prompt was drawn, so a
    /// line written now runs alone. Typing and erasing still counts as typed:
    /// the tracker can't see the line, so it errs on the side of "not empty".
    pub(super) fn ready_for_command(&self) -> bool {
        self.idle_at_prompt() && !self.typed
    }

    /// The states that `bytes` of output lead to, in order.
    pub(super) fn output(&mut self, bytes: &[u8], now: Instant) -> Vec<CommandState> {
        let marks = self.parser.feed(bytes);
        let mut states: Vec<_> = marks
            .into_iter()
            .filter_map(|mark| self.mark(mark, now))
            .collect();
        states.extend(self.activity(bytes, now));
        states
    }

    /// Input was sent. In a shell without a `C` mark (cmd), Enter at the prompt
    /// starts a command. Input ends a "waiting" (✓) mark.
    pub(super) fn input(&mut self, data: &str, now: Instant) -> Option<CommandState> {
        self.last_input = Some(now);
        // A terminal's own reports (focus, cursor position) start with ESC and
        // put nothing on the line; anything else may.
        if self.at_prompt && !data.starts_with('\x1b') {
            self.typed = true;
        }
        if self.run.as_ref().is_some_and(|r| r.shown == Shown::Waiting) {
            return self.show(Shown::Quiet);
        }
        if self.marks_start || !self.at_prompt || !data.contains('\r') {
            return None;
        }
        self.start(now, true)
    }

    /// The session became, or stopped being, the focused tab.
    pub(super) fn focus(&mut self, focused: bool) {
        self.focused = focused;
    }

    /// The session is the focused tab of the focused window.
    pub(super) fn focused(&self) -> bool {
        self.focused
    }

    /// A program said it finished or waits for the user: a running command
    /// shows the ✓ "waiting".
    pub(super) fn notified(&mut self) -> Option<CommandState> {
        self.show(Shown::Waiting)
    }

    /// When [`Self::tick`] is next due, if a timer is needed and none is running
    /// yet. The caller then starts one.
    pub(super) fn arm(&mut self) -> Option<Instant> {
        let run = self.run.as_ref()?;
        if self.timer || run.shown != Shown::Running {
            return None;
        }
        let due = run.last_active? + ACTIVE_FOR;
        self.timer = true;
        Some(due)
    }

    /// The timer from [`Self::arm`] could not be started.
    pub(super) fn disarm(&mut self) {
        self.timer = false;
    }

    /// The timer fired: an active command that printed nothing for
    /// [`ACTIVE_FOR`] becomes idle. Returns the new state, if any, and when to
    /// tick again; `None` ends the timer.
    pub(super) fn tick(&mut self, now: Instant) -> (Option<CommandState>, Option<Instant>) {
        let due = self
            .run
            .as_ref()
            .filter(|run| run.shown == Shown::Running)
            .and_then(|run| Some((run.last_active?, run.active_since)));
        let Some((last, since)) = due else {
            self.timer = false;
            return (None, None);
        };
        if now < last + ACTIVE_FOR {
            return (None, Some(last + ACTIVE_FOR));
        }
        self.timer = false;
        let long = since.is_some_and(|since| last.saturating_duration_since(since) >= WAIT_AFTER);
        if let Some(run) = &mut self.run {
            run.active_since = None;
        }
        let shown = if long { Shown::Waiting } else { Shown::Quiet };
        (self.show(shown), None)
    }

    /// Counts a chunk of the running command's output as activity, or not.
    fn activity(&mut self, bytes: &[u8], now: Instant) -> Option<CommandState> {
        let echo = self
            .last_input
            .is_some_and(|at| now.saturating_duration_since(at) < ECHO_WINDOW);
        let run = self.run.as_mut()?;
        if run.echoing {
            // The rest of the line the user submitted, however slow the shell is.
            run.echoing = !bytes.contains(&b'\n');
            return None;
        }
        let len = bytes.len();
        if len < SMALL {
            if echo {
                return None;
            }
            let paired = run
                .last_small
                .is_some_and(|at| now.saturating_duration_since(at) < PAIR_WINDOW);
            run.last_small = Some(now);
            if !paired {
                return None;
            }
        }
        run.last_active = Some(now);
        run.active_since.get_or_insert(now);
        self.show(Shown::Running)
    }

    fn show(&mut self, shown: Shown) -> Option<CommandState> {
        let run = self.run.as_mut()?;
        if run.shown == shown {
            return None;
        }
        run.shown = shown;
        Some(match shown {
            Shown::Quiet => CommandState::Idle,
            Shown::Running => CommandState::Running,
            Shown::Waiting => CommandState::Waiting,
        })
    }

    pub(super) fn mark(&mut self, mark: Mark, now: Instant) -> Option<CommandState> {
        match mark {
            Mark::PromptStart => {
                self.at_prompt = false;
                None
            }
            Mark::InputStart => {
                self.at_prompt = true;
                self.typed = false;
                None
            }
            Mark::CommandStart => {
                self.marks_start = true;
                // Enter already started it, before the shell's first own mark;
                // the shell has echoed the line by now.
                if let Some(run) = &mut self.run {
                    run.echoing = false;
                    return None;
                }
                self.start(now, false)
            }
            Mark::CommandEnd(code) => {
                self.at_prompt = false;
                // An end with no start is a prompt drawn with nothing run before it.
                let started = self.run.take()?.started;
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

    fn start(&mut self, now: Instant, echoing: bool) -> Option<CommandState> {
        self.at_prompt = false;
        self.run = Some(Run {
            started: now,
            last_active: None,
            active_since: Some(now),
            last_small: None,
            echoing,
            shown: Shown::Running,
        });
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

    /// Pinning restarts a session at once only when this says it is idle.
    #[test]
    fn only_a_shell_waiting_at_its_marked_prompt_is_idle() {
        let base = Instant::now();
        let mut tracker = CommandTracker::default();
        // No marks yet: unknown, so not idle.
        tracker.output(b"PS C:\\> ", base);
        assert!(!tracker.idle_at_prompt());
        tracker.output(b"\x1b]133;A\x07PS C:\\> \x1b]133;B\x07", at(base, 10));
        assert!(tracker.idle_at_prompt());
        tracker.output(b"\x1b]133;C\x07line 1\r\n", at(base, 20));
        assert!(!tracker.idle_at_prompt());
        tracker.output(
            b"\x1b]133;D;0\x07\x1b]133;A\x07PS> \x1b]133;B\x07",
            at(base, 900),
        );
        assert!(tracker.idle_at_prompt());
    }

    /// An agent's command is written only at an empty prompt.
    #[test]
    fn typing_at_the_prompt_means_not_ready_until_the_next_prompt() {
        let base = Instant::now();
        let mut tracker = CommandTracker::default();
        tracker.output(b"\x1b]133;A\x07PS> \x1b]133;B\x07", base);
        assert!(tracker.ready_for_command());
        // The terminal's focus report types nothing.
        tracker.input("\x1b[I", at(base, 5));
        assert!(tracker.ready_for_command());
        tracker.input("di", at(base, 10));
        assert!(tracker.idle_at_prompt() && !tracker.ready_for_command());
        tracker.output(b"\x1b]133;A\x07PS> \x1b]133;B\x07", at(base, 20));
        assert!(tracker.ready_for_command());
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

    const START: &[u8] = b"\x1b]133;C\x07";
    const SCREEN: [u8; 2000] = [b'x'; 2000];
    const REDRAW: [u8; 40] = [b'x'; 40];

    /// A tracker whose command started at `base`, with its timer armed by output.
    fn started(base: Instant) -> CommandTracker {
        let mut tracker = CommandTracker::default();
        assert_eq!(tracker.output(START, base), [CommandState::Running]);
        tracker
    }

    /// A burst from `from` to `to` ms, a big chunk every 100 ms; its states.
    fn burst(tracker: &mut CommandTracker, base: Instant, from: u64, to: u64) -> Vec<CommandState> {
        (from..=to)
            .step_by(100)
            .flat_map(|ms| tracker.output(&SCREEN, at(base, ms)))
            .collect()
    }

    #[test]
    fn an_idle_tui_loses_its_spinner_and_lone_redraws_dont_bring_it_back() {
        let base = Instant::now();
        let mut tracker = started(base);
        assert_eq!(tracker.output(&SCREEN, at(base, 100)), []);
        let due = tracker.arm();
        assert_eq!(due, Some(at(base, 2100)));
        assert_eq!(tracker.arm(), None, "one timer at a time");
        assert_eq!(tracker.tick(at(base, 1000)), (None, Some(at(base, 2100))));
        // Active under 3 s, so it's idle, not waiting, though nobody looks.
        assert_eq!(
            tracker.tick(at(base, 2100)),
            (Some(CommandState::Idle), None)
        );
        for ms in [4000, 5500, 7000, 8500] {
            assert_eq!(tracker.output(&REDRAW, at(base, ms)), [], "{ms}");
        }
        assert_eq!(tracker.arm(), None);
        assert_eq!(
            tracker.output(b"\x1b]133;D;0\x07", at(base, 60_000)),
            [CommandState::Success { code: Some(0) }]
        );
    }

    #[test]
    fn typing_echo_is_not_activity() {
        let base = Instant::now();
        let mut tracker = started(base);
        tracker.output(&SCREEN, at(base, 100));
        let (_, next) = tracker.tick(at(base, 2100));
        assert_eq!(next, None);
        for ms in (3000..6000).step_by(150) {
            assert_eq!(tracker.input("a", at(base, ms)), None);
            assert_eq!(tracker.output(&REDRAW, at(base, ms + 30)), [], "{ms}");
            assert_eq!(tracker.output(&REDRAW, at(base, ms + 90)), [], "{ms}");
        }
        // Two small chunks well after input are output, not echo.
        assert_eq!(tracker.output(&REDRAW, at(base, 9000)), []);
        assert_eq!(
            tracker.output(&REDRAW, at(base, 9300)),
            [CommandState::Running]
        );
    }

    #[test]
    fn a_long_burst_then_idle_shows_the_check_until_input() {
        let base = Instant::now();
        let mut tracker = started(base);
        assert_eq!(burst(&mut tracker, base, 500, 5000), []);
        assert_eq!(tracker.arm(), Some(at(base, 7000)));
        assert_eq!(
            tracker.tick(at(base, 7000)),
            (Some(CommandState::Waiting), None)
        );
        // Focus does not clear it; only input does.
        tracker.focus(true);
        assert_eq!(
            tracker.input("[I", at(base, 7500)),
            Some(CommandState::Idle)
        );

        // Again; a "done" notice and new activity also replace it.
        assert_eq!(
            burst(&mut tracker, base, 10_000, 14_000),
            [CommandState::Running],
            "sent once, on the change"
        );
        let due = tracker.arm();
        assert_eq!(due, Some(at(base, 16_000)));
        assert_eq!(
            tracker.tick(at(base, 16_000)),
            (Some(CommandState::Waiting), None)
        );
        assert_eq!(
            tracker.input("y", at(base, 20_000)),
            Some(CommandState::Idle)
        );
    }

    #[test]
    fn output_after_waiting_spins_again() {
        let base = Instant::now();
        let mut tracker = started(base);
        burst(&mut tracker, base, 0, 4000);
        tracker.arm();
        tracker.tick(at(base, 6000));
        assert_eq!(
            tracker.output(&SCREEN, at(base, 8000)),
            [CommandState::Running]
        );
    }

    #[test]
    fn a_long_burst_then_idle_in_the_focused_tab_shows_the_check_too() {
        let base = Instant::now();
        let mut tracker = started(base);
        tracker.focus(true);
        burst(&mut tracker, base, 500, 5000);
        tracker.arm();
        assert_eq!(
            tracker.tick(at(base, 7000)),
            (Some(CommandState::Waiting), None)
        );
    }

    #[test]
    fn attention_input_active_idle_ends_with_the_check() {
        // The "!" itself is shown by the front end; here the command side of
        // attention → input → active → idle (✓).
        let base = Instant::now();
        let mut tracker = started(base);
        tracker.focus(true);
        assert_eq!(
            tracker.input("y", at(base, 100)),
            None,
            "still busy, no mark change"
        );
        burst(&mut tracker, base, 500, 4000);
        tracker.arm();
        assert_eq!(
            tracker.tick(at(base, 6000)),
            (Some(CommandState::Waiting), None)
        );
        assert_eq!(tracker.input("n", at(base, 9000)), Some(CommandState::Idle));
    }

    #[test]
    fn a_done_notice_shows_the_check_and_input_clears_it() {
        let base = Instant::now();
        let mut tracker = started(base);
        tracker.focus(true);
        assert_eq!(tracker.notified(), Some(CommandState::Waiting));
        assert_eq!(tracker.input("x", at(base, 50)), Some(CommandState::Idle));
    }

    #[test]
    fn a_silent_command_stays_running_without_a_timer() {
        let base = Instant::now();
        let mut tracker = started(base);
        assert_eq!(tracker.input("\r", base), None);
        // The newline after Enter is echo.
        assert_eq!(tracker.output(b"\r\n", at(base, 20)), []);
        assert_eq!(tracker.arm(), None);
        assert_eq!(
            tracker.output(b"\x1b]133;D;0\x07", at(base, 5000)),
            [CommandState::Success { code: Some(0) }]
        );
        assert_eq!(tracker.tick(at(base, 7000)), (None, None));
    }

    #[test]
    fn a_slow_echo_after_enter_is_not_activity() {
        let base = Instant::now();
        let mut tracker = CommandTracker::default();
        tracker.output(b"\x1b]133;A\x07PS> \x1b]133;B\x07", base);
        assert_eq!(
            tracker.input("Start-Sleep 5\r", base),
            Some(CommandState::Running)
        );
        // A first prompt redraws the line a second later, in pieces.
        for (ms, chunk) in [
            (1050, &b"\x1b[?25l"[..]),
            (1060, b"Start"),
            (1070, b"-Sleep 5"),
            (1190, b"\r\n"),
        ] {
            assert_eq!(tracker.output(chunk, at(base, ms)), [], "{ms}");
        }
        assert_eq!(tracker.output(START, at(base, 1200)), []);
        assert_eq!(tracker.arm(), None, "still silent, so still running");
        assert_eq!(
            tracker.output(b"\x1b]133;D;0\x07", at(base, 5200)),
            [CommandState::Success { code: Some(0) }]
        );
    }

    #[test]
    fn a_stale_timer_ends_quietly_across_commands() {
        let base = Instant::now();
        let mut tracker = started(base);
        tracker.output(&SCREEN, at(base, 100));
        assert!(tracker.arm().is_some());
        tracker.output(b"\x1b]133;D;0\x07", at(base, 500));
        assert_eq!(tracker.tick(at(base, 2100)), (None, None));
        // The next command arms a fresh timer.
        tracker.output(START, at(base, 3000));
        tracker.output(&SCREEN, at(base, 3100));
        assert_eq!(tracker.arm(), Some(at(base, 5100)));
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
