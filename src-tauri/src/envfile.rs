//! Reads `.env` files for the project dialog. The values go to the dialog's form
//! and nowhere else: they are not logged, `Debug` hides them, and a saved
//! project's responses carry `isSet` instead (see `models::EnvVar`).
use crate::detect::{check_folder, read_small};
use crate::error::{AppError, AppResult};
use crate::security::{check_reported_folder, has_traversal};
use serde::Serialize;
use std::path::Path;

const MAX_ENTRIES: usize = 200;
const SECRET_WORDS: [&str; 8] = [
    "KEY",
    "SECRET",
    "TOKEN",
    "PASSWORD",
    "PRIVATE",
    "CREDENTIAL",
    "PASSWD",
    "PASSPHRASE",
];
/// The same, for words too short to look for inside others.
const SECRET_PARTS: [&str; 5] = ["PASS", "PWD", "PAT", "DSN", "AUTH"];

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedVar {
    pub name: String,
    pub value: String,
    /// Looks like a secret by its name or value; the user can change it in the preview.
    pub secret: bool,
}

impl std::fmt::Debug for ImportedVar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImportedVar")
            .field("name", &self.name)
            .field("secret", &self.secret)
            .finish_non_exhaustive()
    }
}

/// Whether a variable name suggests a secret.
pub fn looks_secret(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    SECRET_WORDS.iter().any(|word| upper.contains(word))
        || upper.split('_').any(|part| SECRET_PARTS.contains(&part))
}

/// Whether a value holds a password whatever its name: a private key, a
/// connection string with a password, or an address such as
/// `postgres://user:password@host/db`.
fn holds_secret(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    if lower.contains("-----begin")
        || lower.split(';').any(|part| {
            part.split_once('=').is_some_and(|(name, value)| {
                matches!(name.trim(), "password" | "pwd") && !value.trim().is_empty()
            })
        })
    {
        return true;
    }
    value.split_once("://").is_some_and(|(_, rest)| {
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        rest[..end]
            .rsplit_once('@')
            .and_then(|(user, _)| user.split_once(':'))
            .is_some_and(|(_, password)| !password.is_empty())
    })
}

fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Reads a quoted value starting after its opening quote. Returns the value and
/// the rest of the text after the closing quote, or `None` if it never closes.
fn quoted(rest: &str, quote: char) -> Option<(String, &str)> {
    let mut value = String::new();
    let mut chars = rest.char_indices();
    while let Some((index, c)) = chars.next() {
        if c == quote {
            return Some((value, &rest[index + 1..]));
        }
        if c == '\\' && quote == '"' {
            match chars.next() {
                Some((_, 'n')) => value.push('\n'),
                Some((_, 'r')) => value.push('\r'),
                Some((_, 't')) => value.push('\t'),
                Some((_, c @ ('\\' | '"' | '\'' | '$' | '`'))) => value.push(c),
                Some((_, other)) => {
                    value.push('\\');
                    value.push(other);
                }
                None => return None,
            }
        } else {
            value.push(c);
        }
    }
    None
}

/// An unquoted value ends at a `#` that follows a space, or at the line's end.
fn unquoted(line: &str) -> &str {
    let mut end = line.len();
    let mut previous_blank = false;
    for (index, c) in line.char_indices() {
        if c == '#' && previous_blank {
            end = index;
            break;
        }
        previous_blank = c == ' ' || c == '\t';
    }
    line[..end].trim()
}

/// Parses the text of a `.env` file. A later line wins over an earlier one with
/// the same name; lines that aren't `NAME=value` are skipped.
pub fn parse(text: &str) -> Vec<(String, String)> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut out: Vec<(String, String)> = Vec::new();
    // Where each name is in `out`: a file can hold a hundred thousand names.
    let mut places: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut pos = 0;
    while pos < text.len() {
        let line_end = text[pos..].find('\n').map_or(text.len(), |i| pos + i);
        let line = &text[pos..line_end];
        let mut next = (line_end + 1).min(text.len());
        let trimmed = line.trim_start();
        let trimmed = trimmed
            .strip_prefix("export")
            .filter(|r| r.starts_with([' ', '\t']))
            .map_or(trimmed, str::trim_start);
        let entry = if trimmed.starts_with('#') {
            None
        } else {
            trimmed.split_once('=')
        };
        if let Some((name, value)) = entry {
            let name = name.trim();
            let value = value.trim_start_matches([' ', '\t']);
            let parsed = match value.chars().next() {
                Some(quote @ ('"' | '\'')) if valid_name(name) => {
                    // A quoted value may continue over several lines, so it is
                    // read from the whole remaining text. `value` ends the line.
                    let start = pos + line.len() - value.len();
                    quoted(&text[start + 1..], quote).map(|(v, remainder)| {
                        let closed_at = text.len() - remainder.len();
                        next = text[closed_at..]
                            .find('\n')
                            .map_or(text.len(), |i| closed_at + i + 1);
                        v
                    })
                }
                _ if valid_name(name) => Some(unquoted(value).to_string()),
                _ => None,
            };
            if let Some(value) = parsed {
                match places.get(name).and_then(|&at| out.get_mut(at)) {
                    Some(existing) => existing.1 = value,
                    None => {
                        places.insert(name.to_string(), out.len());
                        out.push((name.to_string(), value));
                    }
                }
            }
        }
        pos = next;
    }
    out
}

fn check_env_file(path: &str) -> AppResult<&Path> {
    check_reported_folder(path)?;
    let file = Path::new(path);
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if has_traversal(path) || !(name.starts_with(".env") || name.ends_with(".env")) {
        return Err(AppError::invalid("Choose a .env file."));
    }
    Ok(file)
}

/// The `.env*` files directly in a project folder, by name.
pub fn list_env_files(dir: &str) -> AppResult<Vec<String>> {
    let folder = check_folder(dir)?;
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .map_err(|e| AppError::io(e.to_string()))?
        .flatten()
        .filter(|e| e.path().is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.to_ascii_lowercase().starts_with(".env"))
        .collect();
    names.sort();
    names.truncate(20);
    Ok(names)
}

/// The variables of one `.env` file (at most 1 MiB, 200 variables).
pub fn read_env_file(path: &str) -> AppResult<Vec<ImportedVar>> {
    let file = check_env_file(path)?;
    let text = read_small(file).ok_or_else(|| {
        AppError::invalid("This file can't be read as text, or it is over 1 MiB.")
    })?;
    Ok(parse(&text)
        .into_iter()
        .take(MAX_ENTRIES)
        .map(|(name, value)| ImportedVar {
            secret: looks_secret(&name) || holds_secret(&value),
            name,
            value,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(text: &str) -> Vec<(String, String)> {
        parse(text)
    }

    fn one(text: &str) -> String {
        let all = pairs(text);
        assert_eq!(all.len(), 1, "{all:?}");
        all[0].1.clone()
    }

    #[test]
    fn comments_blank_lines_and_export() {
        let text = "# note\n\nA=1\nexport B=2\nexport\tC=3\n  D = 4 # trailing\nE=a#b\r\n";
        assert_eq!(
            pairs(text),
            [("A", "1"), ("B", "2"), ("C", "3"), ("D", "4"), ("E", "a#b")]
                .map(|(a, b)| (a.to_string(), b.to_string()))
        );
    }

    #[test]
    fn quotes_and_escapes() {
        assert_eq!(one(r#"A="x y # not a comment""#), "x y # not a comment");
        assert_eq!(
            one(r#"A="line\nbreak\t\"q\" \\ \$""#),
            "line\nbreak\t\"q\" \\ $"
        );
        assert_eq!(one(r"A='raw \n stays'"), r"raw \n stays");
        assert_eq!(one(r#"A="v" # comment"#), "v");
        assert_eq!(one(r#"A="""#), "");
    }

    #[test]
    fn multi_line_quoted_values() {
        let text = "A=\"one\ntwo\r\nthree\"\nB=2\nC='x\ny'\n";
        let all = pairs(text);
        assert_eq!(all[0], ("A".into(), "one\ntwo\r\nthree".into()));
        assert_eq!(all[1], ("B".into(), "2".into()));
        assert_eq!(all[2], ("C".into(), "x\ny".into()));
    }

    #[test]
    fn nested_quotes_shell_characters_and_arabic_are_plain_text() {
        assert_eq!(
            one(r#"A="it's \"x\" 'y' | > < & ; $(z) `w` %P% ^""#),
            r#"it's "x" 'y' | > < & ; $(z) `w` %P% ^"#
        );
        assert_eq!(
            one(r#"A='say "hi" | tee > out & \'"#),
            r#"say "hi" | tee > out & \"#
        );
        assert_eq!(one("A=a|b>c<d&e;f 2>&1"), "a|b>c<d&e;f 2>&1");
        assert_eq!(one(r#"A=say "hi" 'there'"#), r#"say "hi" 'there'"#);
        assert_eq!(one("A=مرحبا بالعالم # تعليق"), "مرحبا بالعالم");
        assert_eq!(
            one("A=\"مرحبا\\nبالعالم 项目 🙂 e\u{301}\""),
            "مرحبا\nبالعالم 项目 🙂 e\u{301}"
        );
        // A name is ASCII; a line with any other name is skipped, not an error.
        assert_eq!(pairs("مفتاح=1\nA=2\nBé=3\n"), [("A".into(), "2".into())]);
    }

    #[test]
    fn very_long_lines_and_very_many_names_are_read_quickly() {
        let long = "ط".repeat(450_000);
        assert_eq!(one(&format!("A={long}")), long);
        assert_eq!(one(&format!("A=\"{long}\"\n")), long);
        assert_eq!(
            pairs(&format!("A=\"{long}\nB=1\n")),
            [("B".into(), "1".into())]
        );
        // 1 MiB of distinct names, the most `read_env_file` lets through.
        let many: String = (0..110_000).map(|n| format!("N{n}=1\n")).collect();
        let started = std::time::Instant::now();
        let all = pairs(&format!("{many}N0=2\n"));
        assert_eq!(all.len(), 110_000);
        assert_eq!(all[0], ("N0".into(), "2".into()));
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }

    #[test]
    fn bad_lines_are_skipped_and_later_values_win() {
        let text = "\u{feff}1BAD=x\nno equals\nA=1\nA=2\n=x\nB-C=3\nD=\"open\nE=5\n";
        let all = pairs(text);
        assert_eq!(all[0], ("A".into(), "2".into()));
        // An unclosed quote skips only its own line.
        assert!(all.iter().any(|(n, v)| n == "E" && v == "5"));
        assert!(!all.iter().any(|(n, _)| n == "D" || n == "B-C"));
    }

    #[test]
    fn secret_names_are_recognized() {
        for name in [
            "API_KEY",
            "db_password",
            "GITHUB_TOKEN",
            "MY_SECRET",
            "PRIVATE_URL",
            "AWS_CREDENTIALS",
            "DB_PASS",
            "MYSQL_PWD",
            "SENTRY_DSN",
        ] {
            assert!(looks_secret(name), "{name}");
        }
        for name in ["PORT", "NODE_ENV", "DATABASE_URL", "BYPASS_CACHE", "PATH"] {
            assert!(!looks_secret(name), "{name}");
        }
    }

    #[test]
    fn values_that_hold_a_password_are_recognized() {
        for value in [
            "postgres://me:hunter2@localhost:5432/app",
            "redis://:hunter2@cache:6379",
            "Server=db;User Id=me;Password=hunter2;",
            "-----BEGIN PRIVATE KEY-----",
        ] {
            assert!(holds_secret(value), "{value}");
        }
        for value in [
            "postgres://localhost:5432/app",
            "postgres://me@localhost/app",
            "https://example.com/a:b@c",
            "Server=db;Password=;",
            "3000",
            "",
        ] {
            assert!(!holds_secret(value), "{value}");
        }
    }

    #[test]
    fn the_debug_text_hides_the_value() {
        let var = ImportedVar {
            name: "A".into(),
            value: "hunter2".into(),
            secret: true,
        };
        assert!(!format!("{var:?}").contains("hunter2"));
    }

    #[test]
    fn only_env_files_on_a_drive_are_read() {
        for bad in [
            "",
            r"\\server\share\.env",
            r"C:\x\notes.txt",
            r"C:\..\.env",
            "rel\\.env",
        ] {
            assert!(read_env_file(bad).is_err(), "{bad}");
        }
    }

    proptest::proptest! {
        #![proptest_config(crate::proptest_support::config())]

        #[test]
        fn no_text_panics_the_parser(text in "\\PC{0,200}|[A-Z=\"'\\\\ \n\r#]{0,80}") {
            for (name, _) in parse(&text) {
                proptest::prop_assert!(valid_name(&name));
            }
        }

        #[test]
        fn a_double_quoted_value_reads_back_as_written(
            name in "[A-Z_][A-Z0-9_]{0,10}",
            value in "[ -~\n\t]{0,60}",
            before in "(# c\n|\n|A_=1\n){0,2}",
            after in "(# c\n|\n|Z_=2\n){0,2}",
        ) {
            // A name also used by the lines around it would be read back from them.
            proptest::prop_assume!(name != "A_" && name != "Z_");
            let escaped = value
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('\n', "\\n")
                .replace('\t', "\\t");
            let multi_line = value.replace('\\', "\\\\").replace('"', "\\\"");
            for written in [escaped, multi_line] {
                let text = format!("{before}{name}=\"{written}\"\n{after}");
                let parsed = parse(&text);
                let got = parsed.iter().rev().find(|(n, _)| *n == name).map(|(_, v)| v.clone());
                proptest::prop_assert_eq!(got, Some(value.clone()), "{:?}", text);
            }
        }
    }
}
