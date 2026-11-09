//! Requests for the user's attention in a session's output: OSC 9 text
//! notifications (`ESC ] 9 ; <text> ST`), OSC 777 (`ESC ] 777 ; notify ; <title> ;
//! <body> ST`) and a bare BEL while a command runs. ST is BEL or `ESC \`, and a
//! sequence can be split between chunks.
//!
//! Claude Code and Codex print these when they ask for approval or finish. A
//! shell's output is not trusted: the text is stripped of control characters and
//! capped, and a session raises at most one request per [`RATE_LIMIT`].
use serde::Serialize;
use std::time::{Duration, Instant};

/// At most one request per session this often.
pub(super) const RATE_LIMIT: Duration = Duration::from_secs(10);
/// The longest text a request carries, in characters.
pub(super) const MAX_TEXT: usize = 200;
/// Longer than any notification worth reading; the rest is skipped.
const MAX_PAYLOAD: usize = 1024;

/// What a request asks of the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AttentionKind {
    /// The program waits for an approval: a red "!" on its tab.
    Attention,
    /// The program finished or waits for the next prompt: the "waiting" dot.
    Done,
    /// The user looked at the tab and typed: the "!" goes away.
    Cleared,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Request {
    pub kind: AttentionKind,
    /// Empty for a bare BEL.
    pub text: String,
}

/// Words that mark a notification as a request for approval.
const ASKING: [&str; 5] = ["permission", "approval", "approve", "allow", "needs your"];

/// Attention when the text asks for approval, done otherwise.
pub(super) fn classify(text: &str) -> AttentionKind {
    let lower = text.to_lowercase();
    if ASKING.iter().any(|word| lower.contains(word)) {
        AttentionKind::Attention
    } else {
        AttentionKind::Done
    }
}

/// The text without control characters (each run becomes one space), trimmed and
/// capped at [`MAX_TEXT`] characters.
pub(super) fn sanitise(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut clean = String::with_capacity(text.len().min(MAX_TEXT * 4));
    let mut gap = false;
    for c in text.chars() {
        if c.is_control() || c == '\u{fffd}' {
            gap = true;
            continue;
        }
        if gap && !clean.is_empty() && !clean.ends_with(char::is_whitespace) && c != ' ' {
            clean.push(' ');
        }
        gap = false;
        clean.push(c);
    }
    clean.trim().chars().take(MAX_TEXT).collect()
}

/// The notification text of an OSC payload, if it is one.
fn notification(payload: &[u8]) -> Option<String> {
    let text = if let Some(rest) = payload.strip_prefix(b"9;") {
        // `9;<n>;…` are ConEmu commands (9;9 is the folder, 9;4 progress).
        let code = rest.iter().take_while(|b| b.is_ascii_digit()).count();
        if code > 0 && matches!(rest.get(code), None | Some(b';')) {
            return None;
        }
        sanitise(rest)
    } else if let Some(rest) = payload.strip_prefix(b"777;notify;") {
        let (title, body) = match rest.iter().position(|&b| b == b';') {
            Some(at) => (sanitise(&rest[..at]), sanitise(&rest[at + 1..])),
            None => (sanitise(rest), String::new()),
        };
        match (title.is_empty(), body.is_empty()) {
            (_, true) => title,
            (true, false) => body,
            (false, false) => sanitise(format!("{title}: {body}").as_bytes()),
        }
    } else {
        return None;
    };
    (!text.is_empty()).then_some(text)
}

#[derive(Default)]
enum State {
    /// Plain output.
    #[default]
    Text,
    /// After an ESC.
    Escape,
    /// Inside an OSC. The flag says the last byte was the ESC of an `ESC \`.
    Osc(Vec<u8>, bool),
}

/// Finds requests in a session's output, tracking OSC 133 command marks itself
/// so a BEL counts only while a command runs.
#[derive(Default)]
pub(super) struct AttentionParser {
    state: State,
    /// After an OSC 133 `C` and before the next `D` or `A`.
    running: bool,
    /// When the last request was raised, and whether it had text.
    last: Option<(Instant, bool)>,
}

impl AttentionParser {
    /// The request in `bytes`, if one is due. Within a chunk, a notification
    /// with text wins over a bare BEL.
    pub(super) fn feed(&mut self, bytes: &[u8], now: Instant) -> Option<Request> {
        // Nearly all output has neither ESC nor BEL, so this is one scan then.
        if matches!(self.state, State::Text) && !bytes.iter().any(|&b| b == 0x1b || b == 0x07) {
            return None;
        }
        let mut found: Option<Request> = None;
        let mut offer = |request: Request| {
            if found.as_ref().is_none_or(|f| f.text.is_empty()) {
                found = Some(request);
            }
        };
        for &byte in bytes {
            self.state = match std::mem::take(&mut self.state) {
                State::Text | State::Escape if byte == 0x1b => State::Escape,
                State::Text => {
                    if byte == 0x07 && self.running {
                        offer(Request {
                            kind: AttentionKind::Attention,
                            text: String::new(),
                        });
                    }
                    State::Text
                }
                State::Escape if byte == b']' => State::Osc(Vec::new(), false),
                // Another sequence; a BEL right after a lone ESC is still a BEL.
                State::Escape => {
                    if byte == 0x07 && self.running {
                        offer(Request {
                            kind: AttentionKind::Attention,
                            text: String::new(),
                        });
                    }
                    State::Text
                }
                State::Osc(payload, true) => match byte {
                    b'\\' => {
                        if let Some(request) = self.finish(&payload) {
                            offer(request);
                        }
                        State::Text
                    }
                    // An unfinished OSC, then another sequence.
                    b']' => State::Osc(Vec::new(), false),
                    0x1b => State::Escape,
                    _ => State::Text,
                },
                State::Osc(payload, false) => match byte {
                    0x07 => {
                        if let Some(request) = self.finish(&payload) {
                            offer(request);
                        }
                        State::Text
                    }
                    0x1b => State::Osc(payload, true),
                    _ => {
                        let mut payload = payload;
                        // Past the cap the rest is skipped, up to the terminator.
                        if payload.len() < MAX_PAYLOAD {
                            payload.push(byte);
                        }
                        State::Osc(payload, false)
                    }
                },
            };
        }
        let request = found?;
        self.allow(&request, now).then_some(request)
    }

    /// Notes a command mark; returns a notification's request, if it is one.
    fn finish(&mut self, payload: &[u8]) -> Option<Request> {
        match payload {
            b"133;C" => self.running = true,
            _ if payload.starts_with(b"133;D") || payload.starts_with(b"133;A") => {
                self.running = false;
            }
            _ => {}
        }
        let text = notification(payload)?;
        Some(Request {
            kind: classify(&text),
            text,
        })
    }

    /// One request per [`RATE_LIMIT`]; a notification with text may still follow
    /// a bare BEL, since programs often ring and then say why.
    fn allow(&mut self, request: &Request, now: Instant) -> bool {
        let has_text = !request.text.is_empty();
        let due = self.last.is_none_or(|(at, had_text)| {
            now.saturating_duration_since(at) >= RATE_LIMIT || (has_text && !had_text)
        });
        if due {
            self.last = Some((now, has_text));
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::{collection::vec, prelude::*};

    const ASK: &[u8] = b"\x1b]9;Claude needs your permission to use Bash\x07";

    fn feed(chunks: &[&[u8]]) -> Vec<Request> {
        let mut parser = AttentionParser::default();
        let now = Instant::now();
        chunks
            .iter()
            .filter_map(|c| parser.feed(c, now))
            .collect::<Vec<_>>()
    }

    fn one(chunks: &[&[u8]]) -> Option<Request> {
        feed(chunks).into_iter().next()
    }

    #[test]
    fn osc_9_text_is_a_request_and_the_cwd_form_is_not() {
        let request = one(&[ASK]).unwrap();
        assert_eq!(request.kind, AttentionKind::Attention);
        assert_eq!(request.text, "Claude needs your permission to use Bash");
        let done = one(&[b"\x1b]9;Build finished\x1b\\"]).unwrap();
        assert_eq!(done.kind, AttentionKind::Done);
        assert_eq!(done.text, "Build finished");
        for other in [
            &b"\x1b]9;9;C:\\work\x07"[..],
            b"\x1b]9;4;1;50\x07",
            b"\x1b]9;12\x07",
            b"\x1b]9;\x07",
            b"\x1b]0;title\x07",
            b"\x1b]1337;SetMark\x07",
        ] {
            assert_eq!(one(&[other]), None, "{other:?}");
        }
    }

    #[test]
    fn osc_777_joins_title_and_body() {
        let request = one(&[b"\x1b]777;notify;Codex;Approval requested\x07"]).unwrap();
        assert_eq!(request.kind, AttentionKind::Attention);
        assert_eq!(request.text, "Codex: Approval requested");
        assert_eq!(
            one(&[b"\x1b]777;notify;;Turn complete\x07"]).unwrap().text,
            "Turn complete"
        );
        assert_eq!(
            one(&[b"\x1b]777;notify;Done\x07"]).unwrap().kind,
            AttentionKind::Done
        );
        assert_eq!(one(&[b"\x1b]777;other;x;y\x07"]), None);
    }

    #[test]
    fn a_bel_counts_only_while_a_command_runs() {
        assert_eq!(one(&[b"\x07"]), None, "at the prompt");
        assert_eq!(one(&[b"\x1b]133;A\x07PS> \x07"]), None);
        let request = one(&[b"\x1b]133;C\x07", b"working\x07"]).unwrap();
        assert_eq!(request.kind, AttentionKind::Attention);
        assert_eq!(request.text, "");
        assert_eq!(
            one(&[b"\x1b]133;C\x07\x1b]133;D;0\x07\x07"]),
            None,
            "after the command ended"
        );
        // The BEL ending an OSC is not a bell.
        assert_eq!(one(&[b"\x1b]133;C\x07\x1b]0;title\x07"]), None);
    }

    #[test]
    fn text_wins_over_a_bel_in_the_same_chunk_and_may_follow_one() {
        let mut chunk = b"\x1b]133;C\x07\x07".to_vec();
        chunk.extend_from_slice(ASK);
        assert_eq!(one(&[&chunk]).unwrap().text.len(), 40);
        let requests = feed(&[b"\x1b]133;C\x07\x07", ASK]);
        assert_eq!(requests.len(), 2);
        assert!(!requests[1].text.is_empty());
    }

    #[test]
    fn a_split_at_any_byte_finds_the_same_request() {
        let mut whole = b"x\x1b]133;C\x1b\\out ".to_vec();
        whole.extend_from_slice(ASK);
        let expected = one(&[&whole]).unwrap();
        for split in 1..whole.len() {
            let (a, b) = whole.split_at(split);
            assert_eq!(feed(&[a, b]), std::slice::from_ref(&expected), "{split}");
        }
        let bytes: Vec<&[u8]> = whole.chunks(1).collect();
        assert_eq!(feed(&bytes), [expected]);
    }

    #[test]
    fn one_request_per_session_per_ten_seconds() {
        let mut parser = AttentionParser::default();
        let start = Instant::now();
        assert!(parser.feed(ASK, start).is_some());
        assert!(parser.feed(ASK, start + Duration::from_secs(9)).is_none());
        assert!(parser.feed(ASK, start + RATE_LIMIT).is_some());
        // A bare BEL after text waits its turn too.
        let later = start + RATE_LIMIT + Duration::from_secs(1);
        assert!(parser.feed(b"\x1b]133;C\x07\x07", later).is_none());
    }

    #[test]
    fn text_is_sanitised_and_capped() {
        let request =
            one(&[b"\x1b]9;\n\nClaude Code\n\nneeds\tyour \x01approval \xff!\x07"]).unwrap();
        assert_eq!(request.text, "Claude Code needs your approval !");
        let long = format!("\x1b]9;{}\x07", "é".repeat(500));
        assert_eq!(
            one(&[long.as_bytes()]).unwrap().text.chars().count(),
            MAX_TEXT
        );
        assert_eq!(sanitise(b"\x1b[31m"), "[31m");
        assert_eq!(sanitise(b"  \r\n "), "");
    }

    #[test]
    fn classification_is_case_insensitive() {
        for text in [
            "Claude needs your permission to use Bash",
            "APPROVAL requested",
            "Approve this edit?",
            "Allow network access",
            "Codex NEEDS YOUR input",
        ] {
            assert_eq!(classify(text), AttentionKind::Attention, "{text}");
        }
        for text in ["Claude is waiting for your input", "Task complete", ""] {
            assert_eq!(classify(text), AttentionKind::Done, "{text}");
        }
    }

    #[test]
    fn an_endless_sequence_is_capped_and_parsing_recovers() {
        let mut parser = AttentionParser::default();
        let now = Instant::now();
        assert!(parser.feed(b"\x1b]9;", now).is_none());
        assert!(parser.feed(&vec![b'x'; MAX_PAYLOAD * 4], now).is_none());
        let request = parser.feed(b"\x07", now).unwrap();
        assert!(request.text.chars().count() <= MAX_TEXT);
        assert!(parser.feed(ASK, now + RATE_LIMIT).is_some());
    }

    proptest! {
        #![proptest_config(crate::proptest_support::config())]

        /// Whatever a program prints: no panic, and only clean, short text comes out.
        #[test]
        fn any_output_gives_only_clean_requests(
            chunks in vec(vec(prop_oneof![any::<u8>(), Just(0x1b), Just(0x07), Just(b']'), Just(b'9'), Just(b';')], 0..256), 0..6),
        ) {
            let mut parser = AttentionParser::default();
            let now = Instant::now();
            for chunk in &chunks {
                if let Some(request) = parser.feed(chunk, now) {
                    prop_assert!(request.text.chars().count() <= MAX_TEXT);
                    prop_assert!(!request.text.chars().any(char::is_control));
                }
            }
        }

        #[test]
        fn a_notification_survives_any_split(text in "[a-zA-Z0-9 ]{1,40}", split in any::<prop::sample::Index>()) {
            let sequence = format!("x\x1b]9;Z{text}\x07y").into_bytes();
            let (a, b) = sequence.split_at(split.index(sequence.len()));
            let found = feed(&[a, b]);
            prop_assert_eq!(found.len(), 1);
            prop_assert_eq!(found[0].text.clone(), sanitise(format!("Z{text}").as_bytes()));
        }
    }
}
