//! Finding the folder a shell reports with `ESC ] 9 ; 9 ; <path> ST` in its
//! output, where ST is BEL or `ESC \`. The sequence can be split between chunks.
//! A shell's output is not trusted: a path counts only if it is on a drive with no
//! `..` (see `security::check_reported_folder`), and is used as a starting folder
//! only after a check that it exists.
use crate::{
    error::{AppError, AppResult},
    security::check_reported_folder,
};

const PREFIX: &[u8] = b"\x1b]9;9;";
/// Longer than any path Windows accepts, so a sequence that never ends is dropped.
const MAX_PATH_BYTES: usize = 4096;

#[derive(Default)]
enum State {
    /// Looking for the prefix; the number of its bytes matched so far.
    #[default]
    Searching,
    Matched(usize),
    /// Inside the path. The flag says the last byte was the ESC of an `ESC \`.
    Path(Vec<u8>, bool),
}

#[derive(Default)]
pub(super) struct CwdParser {
    state: State,
}

/// The folder in a finished sequence.
fn path_from(bytes: &[u8]) -> AppResult<String> {
    let refused = || AppError::invalid("A shell reported a folder that isn't usable text.");
    let text = std::str::from_utf8(bytes).map_err(|_| refused())?;
    if text.is_empty() || text.chars().any(char::is_control) {
        return Err(refused());
    }
    check_reported_folder(text)?;
    Ok(text.to_string())
}

impl CwdParser {
    /// The last complete path in `bytes`, if any.
    pub(super) fn feed(&mut self, bytes: &[u8]) -> Option<String> {
        // Nearly all output has no ESC at all, so this is one scan in that case.
        if matches!(self.state, State::Searching) && !bytes.contains(&0x1b) {
            return None;
        }
        let mut found = None;
        for &byte in bytes {
            self.state = match std::mem::take(&mut self.state) {
                State::Searching | State::Matched(0) => Self::start(byte),
                State::Matched(count) if byte == PREFIX[count] => {
                    if count + 1 == PREFIX.len() {
                        State::Path(Vec::new(), false)
                    } else {
                        State::Matched(count + 1)
                    }
                }
                // Not the sequence after all. This byte may start another one.
                State::Matched(_) => Self::start(byte),
                State::Path(path, true) => {
                    if byte == b'\\' {
                        found = path_from(&path).ok().or(found);
                        State::Searching
                    } else {
                        Self::start(byte)
                    }
                }
                State::Path(path, false) => match byte {
                    0x07 => {
                        found = path_from(&path).ok().or(found);
                        State::Searching
                    }
                    0x1b => State::Path(path, true),
                    _ if path.len() >= MAX_PATH_BYTES => State::Searching,
                    _ => {
                        let mut path = path;
                        path.push(byte);
                        State::Path(path, false)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorCode;
    use proptest::{collection::vec, prelude::*};

    const WHOLE: &[u8] = "before\x1b[0m\x1b]9;9;C:\\项目 x\x07after".as_bytes();

    fn found(chunks: &[&[u8]]) -> Option<String> {
        let mut parser = CwdParser::default();
        chunks.iter().filter_map(|c| parser.feed(c)).last()
    }

    #[test]
    fn a_path_is_found_with_either_terminator() {
        assert_eq!(found(&[WHOLE]).as_deref(), Some(r"C:\项目 x"));
        assert_eq!(
            found(&[b"\x1b]9;9;D:\\work\x1b\\rest"]).as_deref(),
            Some(r"D:\work")
        );
    }

    #[test]
    fn a_split_at_any_byte_finds_the_same_path() {
        for split in 1..WHOLE.len() {
            let (a, b) = WHOLE.split_at(split);
            assert_eq!(found(&[a, b]).as_deref(), Some(r"C:\项目 x"), "{split}");
        }
        let bytes: Vec<&[u8]> = WHOLE.chunks(1).collect();
        assert_eq!(found(&bytes).as_deref(), Some(r"C:\项目 x"));
    }

    #[test]
    fn the_last_path_of_a_chunk_wins() {
        assert_eq!(
            found(&[b"\x1b]9;9;C:\\a\x07\x1b]9;9;C:\\b\x07"]).as_deref(),
            Some(r"C:\b")
        );
    }

    #[test]
    fn other_sequences_and_bad_paths_are_ignored() {
        for text in [
            &b"\x1b]9;4;1;50\x07"[..],
            b"\x1b]0;title\x07",
            b"\x1b]9;9;\x07",
            b"\x1b]9;9;bad\xff\x07",
            b"\x1b]9;9;C:\\a\x1b[0m",
            b"plain text",
        ] {
            assert_eq!(found(&[text]), None, "{text:?}");
        }
    }

    #[test]
    fn a_sequence_that_never_ends_is_dropped_and_parsing_recovers() {
        let mut parser = CwdParser::default();
        assert_eq!(parser.feed(b"\x1b]9;9;"), None);
        assert_eq!(parser.feed(&vec![b'x'; MAX_PATH_BYTES + 10]), None);
        assert_eq!(
            parser.feed(b"\x1b]9;9;C:\\ok\x07").as_deref(),
            Some(r"C:\ok")
        );
    }

    #[test]
    fn a_path_off_the_local_drives_is_not_reported() {
        for text in [
            &b"\x1b]9;9;\\\\attacker\\share\x07"[..],
            b"\x1b]9;9;C:\\a\\..\\..\\b\x07",
            b"\x1b]9;9;relative\x07",
        ] {
            assert_eq!(found(&[text]), None, "{text:?}");
        }
    }

    #[test]
    fn a_false_start_can_begin_the_real_one() {
        assert_eq!(
            found(&[b"\x1b\x1b]9;9;C:\\a\x07"]).as_deref(),
            Some(r"C:\a")
        );
        assert_eq!(
            found(&[b"\x1b]9;9;C:\\a\x1b\x1b]9;9;C:\\b\x07"]).as_deref(),
            Some(r"C:\b")
        );
    }

    proptest! {
        #![proptest_config(crate::proptest_support::config())]

        /// Whatever a program prints: no panic, and only a usable path comes out.
        #[test]
        fn any_output_gives_only_usable_paths(
            chunks in vec(vec(prop_oneof![any::<u8>(), Just(0x1b), Just(0x07), Just(b']')], 0..256), 0..6),
        ) {
            let mut parser = CwdParser::default();
            for chunk in &chunks {
                if let Some(path) = parser.feed(chunk) {
                    prop_assert!(path_from(path.as_bytes()).is_ok());
                }
            }
        }

        #[test]
        fn any_payload_is_a_usable_path_or_an_app_error(payload in vec(any::<u8>(), 0..64)) {
            match path_from(&payload) {
                Ok(path) => {
                    prop_assert_eq!(path.as_bytes(), &payload[..]);
                    prop_assert!(check_reported_folder(&path).is_ok());
                }
                Err(error) => prop_assert_eq!(error.code, ErrorCode::InvalidInput),
            }
        }

        #[test]
        fn a_path_survives_any_split(name in "[a-zA-Z0-9 项目]{1,32}", split in any::<prop::sample::Index>()) {
            let path = format!(r"C:\{name}");
            let sequence = format!("x\x1b]9;9;{path}\x07y").into_bytes();
            let (a, b) = sequence.split_at(split.index(sequence.len()));
            prop_assert_eq!(found(&[a, b]), Some(path));
        }
    }
}
