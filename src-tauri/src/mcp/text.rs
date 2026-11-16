//! Turning terminal bytes into the plain text an agent reads, and masking
//! secrets in it.

/// Shortest secret value that is masked (as the run log's redactor does).
const MIN_SECRET: usize = 6;
pub const MASK: &str = "••••";

/// The bytes as plain text: escape sequences and control characters removed,
/// a carriage return overwriting the line it is on (progress bars), and
/// trailing spaces trimmed. Line feeds stay.
pub fn plain(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut lines: Vec<String> = vec![String::new()];
    // A carriage return was read: the next character starts the line again.
    // Until then the line stays, so `\r\n`, `\r\r\n` and a last `\r` keep it.
    let mut returned = false;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                Some('[') => {
                    for n in chars.by_ref() {
                        if ('@'..='~').contains(&n) {
                            break;
                        }
                    }
                }
                Some(']' | 'P' | '^' | '_') => {
                    while let Some(n) = chars.next() {
                        if n == '\u{7}' || (n == '\u{1b}' && chars.next() == Some('\\')) {
                            break;
                        }
                    }
                }
                // A three-character sequence such as `ESC ( B`.
                Some('(' | ')' | '*' | '+' | '#' | '%') => {
                    chars.next();
                }
                _ => {}
            },
            '\n' => {
                returned = false;
                lines.push(String::new());
            }
            '\r' => returned = true,
            c if c != '\t' && (c.is_control() || c == '\u{fffd}') => {}
            c => {
                if let Some(line) = lines.last_mut() {
                    if std::mem::take(&mut returned) {
                        line.clear();
                    }
                    line.push(c);
                }
            }
        }
    }
    lines
        .iter()
        .map(|line| line.trim_end())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The last `max` lines of `text`, without trailing blank lines.
pub fn last_lines(text: &str, max: usize) -> String {
    let lines: Vec<&str> = text.trim_end().split('\n').collect();
    let from = lines.len().saturating_sub(max);
    lines[from..].join("\n")
}

/// `text` with every known secret value replaced by [`MASK`].
pub fn mask(text: &str, secrets: &[String]) -> String {
    let mut masked = text.to_owned();
    for secret in secrets.iter().filter(|s| s.chars().count() >= MIN_SECRET) {
        if masked.contains(secret.as_str()) {
            masked = masked.replace(secret.as_str(), MASK);
        }
    }
    masked
}

/// At most `max` bytes of `text`, keeping the end, cut at a character.
pub fn keep_tail(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut from = text.len() - max;
    while !text.is_char_boundary(from) {
        from += 1;
    }
    format!("[earlier output left out]\n{}", &text[from..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_and_overwritten_text_are_removed() {
        let bytes =
            b"\x1b[32mgreen\x1b[0m\r\nprogress 10%\rprogress 90%\r\n\x1b]0;title\x07done\x1b(B";
        assert_eq!(plain(bytes), "green\nprogress 90%\ndone");
    }

    #[test]
    fn a_doubled_carriage_return_keeps_the_line() {
        // Programs that write `\r\n` through a text-mode stream print `\r\r\n`.
        assert_eq!(plain(b"one\r\r\ntwo\r\r\n"), "one\ntwo\n");
        assert_eq!(plain(b"kept\r"), "kept");
        assert_eq!(
            plain("مرحبا\r\r\nبالعالم 项目 🙂".as_bytes()),
            "مرحبا\nبالعالم 项目 🙂"
        );
    }

    #[test]
    fn secrets_are_masked_wherever_they_appear() {
        let secrets = vec!["hunter2hunter2".to_string(), "abc".to_string()];
        assert_eq!(
            mask("a hunter2hunter2 b hunter2hunter2 abc", &secrets),
            "a •••• b •••• abc"
        );
    }

    #[test]
    fn the_tail_is_kept_at_a_character() {
        let text = "é".repeat(100);
        let kept = keep_tail(&text, 51);
        assert!(kept.ends_with('é') && kept.len() < 80);
        assert_eq!(last_lines("a\nb\nc\n\n", 2), "b\nc");
    }
}
