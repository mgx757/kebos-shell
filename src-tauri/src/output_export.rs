//! "Save output…": writes a session's text to a file the user chose in the
//! save dialog. The page is not trusted with the path, so it is checked here.
use crate::error::{AppError, AppResult};
use std::{fs, path::Path};

/// A terminal's whole buffer is at most 100,000 lines; this leaves room for
/// colour codes and very wide lines.
const MAX_BYTES: usize = 256 * 1024 * 1024;

pub fn save_output(path: &str, contents: &str) -> AppResult<()> {
    save_text(
        path,
        contents,
        &["txt", "log"],
        "Output can be saved as a .txt or .log file in a folder on a drive.",
    )
}

/// The Health page's history, as a `.csv` file.
pub fn save_csv(path: &str, contents: &str) -> AppResult<()> {
    save_text(
        path,
        contents,
        &["csv"],
        "The history can be saved as a .csv file in a folder on a drive.",
    )
}

/// The Health page's daily reports and history, as one `.zip` file.
pub fn save_zip(path: &str, contents: &[u8]) -> AppResult<()> {
    save_bytes(
        path,
        contents,
        &["zip"],
        "The reports can be saved as a .zip file in a folder on a drive.",
    )
}

fn save_text(path: &str, contents: &str, extensions: &[&str], refusal: &str) -> AppResult<()> {
    save_bytes(path, contents.as_bytes(), extensions, refusal)
}

fn save_bytes(path: &str, contents: &[u8], extensions: &[&str], refusal: &str) -> AppResult<()> {
    let target = Path::new(path);
    let extension = target
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    // A path on a drive only: `\\server`, `//server` and `//./pipe` would
    // reach the network or a device. A colon past the drive letter names an
    // alternate data stream (`b.exe:x.txt`), which hides behind another file.
    if crate::security::check_reported_folder(path).is_err()
        || path.get(2..).is_none_or(|rest| rest.contains(':'))
        || !extension.is_some_and(|e| extensions.contains(&e.as_str()))
    {
        return Err(AppError::invalid(refusal));
    }
    if contents.len() > MAX_BYTES {
        return Err(AppError::invalid("The output is too large to save."));
    }
    if target.is_dir() {
        return Err(AppError::invalid("Choose a file name, not a folder."));
    }
    fs::write(target, contents).map_err(|e| AppError::io(format!("Cannot save the output: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_text_and_log_files_and_refuses_other_paths() {
        let root = std::env::temp_dir().join(format!("oluza-export-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let txt = root.join("a.txt");
        save_output(&txt.to_string_lossy(), "hello").unwrap();
        assert_eq!(fs::read_to_string(&txt).unwrap(), "hello");
        let log = root.join("A.LOG");
        save_output(&log.to_string_lossy(), "x\u{1b}[0m").unwrap();
        for bad in [
            "relative.txt",
            r"\server\share\a.txt",
            &root.join("a.exe").to_string_lossy(),
            &root.join(r"...txt").to_string_lossy(),
            &root.to_string_lossy(),
            r"\\server\share\a.txt",
            "//server/share/a.txt",
            "//./pipe/x.txt",
            r"\\?\C:\a\b.txt",
            r"\\.\C:\a\b.txt",
            &root.join("b.exe:x.txt").to_string_lossy(),
            &root.join("b.txt:x.txt").to_string_lossy(),
            "C:a.txt",
        ] {
            assert!(save_output(bad, "x").is_err(), "{bad}");
        }
        // The data stream was never written to.
        assert!(!root.join("b.exe").exists() && !root.join("b.txt").exists());
        let csv = root.join("health.csv");
        save_csv(
            &csv.to_string_lossy(),
            "time
",
        )
        .unwrap();
        assert!(save_csv(&txt.to_string_lossy(), "x").is_err());
        assert!(save_output(&csv.to_string_lossy(), "x").is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
