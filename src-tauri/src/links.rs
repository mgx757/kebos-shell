//! File links in terminal output: whether a reference names a real file on this
//! computer, and how to open it. Nothing here goes through a shell: the editor
//! is started with an argument list, and programs and scripts are shown in the
//! file manager instead of being opened.
use crate::{
    error::{AppError, AppResult},
    platform,
};
use std::path::{Component, Path, PathBuf};

/// The only types a link opens with the default program: text, code, config,
/// images and PDF, whose usual programs show them rather than run them. A link
/// comes from whatever a program prints (an SSH server, `OSC 9;9`), so every
/// other type, and a file with no extension, is shown in Explorer instead.
/// Left out on purpose: scripts an installed runtime may start on a double
/// click (`js`, `py`, `rb`, `pl`, `php`, `lua`, `sh`), and `html` and `svg`,
/// which run script in a browser.
const SAFE_EXTENSIONS: &[&str] = &[
    // Text
    "txt",
    "log",
    "md",
    "markdown",
    "rst",
    "csv",
    "tsv",
    "diff",
    "patch",
    // Code
    "rs",
    "c",
    "h",
    "cc",
    "cpp",
    "cxx",
    "hpp",
    "hh",
    "cs",
    "go",
    "java",
    "kt",
    "kts",
    "swift",
    "ts",
    "tsx",
    "jsx",
    "css",
    "scss",
    "sass",
    "less",
    "sql",
    "vue",
    "svelte",
    "dart",
    "zig",
    // Config
    "json",
    "jsonc",
    "json5",
    "yaml",
    "yml",
    "toml",
    "ini",
    "cfg",
    "conf",
    "xml",
    "lock",
    "properties",
    "editorconfig",
    "gitignore",
    "gitattributes",
    "env",
    // Images
    "png",
    "jpg",
    "jpeg",
    "gif",
    "bmp",
    "webp",
    "ico",
    "tif",
    "tiff",
    "avif",
    "heic",
    // Documents
    "pdf",
];

/// Longest path accepted; links come from arbitrary output.
const MAX_PATH_TEXT: usize = 520;

/// Where a link's file is opened.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Editor<'a> {
    Vscode,
    Custom(&'a str),
    System,
}

/// What to do for one link.
#[derive(Debug, PartialEq)]
pub enum Plan {
    /// Start `program` with these arguments.
    Run { program: PathBuf, args: Vec<String> },
    /// Open with the default program for the type.
    Default(PathBuf),
    /// Show the file in the file manager; it is never run.
    Reveal(PathBuf),
}

fn is_separator(c: char) -> bool {
    c == '\\' || c == '/'
}

/// `C:\` or `C:/`: a drive path. UNC (`\\wsl$\…`, `\\server\…`), `\\?\`, a path
/// that starts at the current drive's root and `C:name` are not.
fn is_drive_path(text: &str) -> bool {
    let mut chars = text.chars();
    matches!(
        (chars.next(), chars.next(), chars.next()),
        (Some(d), Some(':'), Some(s)) if d.is_ascii_alphabetic() && is_separator(s)
    )
}

fn has_forbidden(text: &str) -> bool {
    text.is_empty()
        || text.len() > MAX_PATH_TEXT
        || text
            .chars()
            .any(|c| c.is_control() || "*?\"<>|".contains(c))
}

/// Removes `.` and `..` without touching the disk; `None` if `..` would climb
/// out of the drive root.
fn normalized(path: &Path) -> Option<PathBuf> {
    let mut parts: Vec<Component<'_>> = Vec::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => match parts.last() {
                Some(Component::Normal(_)) => {
                    parts.pop();
                }
                _ => return None,
            },
            other => parts.push(other),
        }
    }
    Some(parts.iter().collect())
}

/// The file `reference` names, or `None` when it is not a link: not a path on a
/// local drive, an SSH, WSL or network path, or no such file. A relative
/// reference is resolved against `cwd`, which must be a drive path itself.
pub fn resolve(reference: &str, cwd: Option<&str>) -> Option<PathBuf> {
    if has_forbidden(reference) {
        return None;
    }
    let full = if is_drive_path(reference) {
        PathBuf::from(reference)
    } else {
        // `\\server`, `/home/x`, `C:name`, `\x`: not a local relative path.
        if reference.starts_with(is_separator) || reference.chars().nth(1) == Some(':') {
            return None;
        }
        let cwd = cwd.filter(|c| is_drive_path(c) && !has_forbidden(c))?;
        Path::new(cwd).join(reference)
    };
    let full = normalized(&full)?;
    // A stream name (`file.txt:hidden`) is a colon past the drive letter.
    if full.to_string_lossy().chars().skip(2).any(|c| c == ':') {
        return None;
    }
    full.is_file().then_some(full)
}

/// Whether the file's type is one the default program only shows (see
/// [`SAFE_EXTENSIONS`]).
pub fn opens_safely(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    // Windows ignores trailing dots and spaces: `run.exe.` is `run.exe`.
    let name = name.trim_end_matches(['.', ' ']);
    name.rsplit_once('.').is_some_and(|(_, ext)| {
        SAFE_EXTENSIONS
            .iter()
            .any(|safe| safe.eq_ignore_ascii_case(ext))
    })
}

/// A program on `PATH` (or a drive path) with an extension Windows starts.
fn find_program(name: &str) -> Option<PathBuf> {
    const STARTABLE: &[&str] = &["exe", "cmd", "bat"];
    if name.is_empty() || has_forbidden(name) {
        return None;
    }
    let with_extension = |base: PathBuf| -> Option<PathBuf> {
        let given = base
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default();
        if STARTABLE.iter().any(|e| e.eq_ignore_ascii_case(given)) {
            return base.is_file().then_some(base);
        }
        STARTABLE.iter().find_map(|ext| {
            let mut file = base.clone().into_os_string();
            file.push(format!(".{ext}"));
            let file = PathBuf::from(file);
            file.is_file().then_some(file)
        })
    };
    if is_drive_path(name) {
        return with_extension(PathBuf::from(name));
    }
    if name.contains(is_separator) || name.contains(':') {
        return None;
    }
    std::env::split_paths(&std::env::var_os("PATH")?).find_map(|dir| with_extension(dir.join(name)))
}

fn location(path: &Path, line: Option<u32>, col: Option<u32>) -> String {
    let mut text = path.to_string_lossy().into_owned();
    if let Some(line) = line.filter(|l| *l > 0) {
        text.push_str(&format!(":{line}"));
        if let Some(col) = col.filter(|c| *c > 0) {
            text.push_str(&format!(":{col}"));
        }
    }
    text
}

/// Decides what opening `path` does. `find` looks a program up; it is a
/// parameter so tests need no editor installed.
pub fn plan(
    path: &Path,
    line: Option<u32>,
    col: Option<u32>,
    editor: Editor<'_>,
    find: impl Fn(&str) -> Option<PathBuf>,
) -> AppResult<Plan> {
    let system = || {
        if opens_safely(path) {
            Plan::Default(path.to_path_buf())
        } else {
            Plan::Reveal(path.to_path_buf())
        }
    };
    match editor {
        Editor::System => Ok(system()),
        // Without VS Code on PATH the default program is the next best thing.
        Editor::Vscode => Ok(find("code").map_or_else(system, |program| Plan::Run {
            program,
            args: vec!["-g".into(), location(path, line, col)],
        })),
        Editor::Custom(command) => {
            let program = find(command.trim())
                .ok_or_else(|| AppError::not_found("The editor command was not found."))?;
            Ok(Plan::Run {
                program,
                args: vec![path.to_string_lossy().into_owned()],
            })
        }
    }
}

/// Opens a link's file. The caller has resolved it with [`resolve`].
pub fn open(path: &Path, line: Option<u32>, col: Option<u32>, editor: Editor<'_>) -> AppResult<()> {
    match plan(path, line, col, editor, find_program)? {
        Plan::Run { program, args } => platform::background_command(program)
            .args(args)
            .spawn()
            .map(drop)
            .map_err(|_| AppError::io("The editor could not be started.")),
        Plan::Default(path) => platform::open_path(&path),
        Plan::Reveal(path) => platform::reveal_path(&path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn folder() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("oluza-links-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join("src").join("main.rs"), "fn main() {}").unwrap();
        fs::write(dir.join("run.exe"), "").unwrap();
        dir
    }

    #[test]
    fn existing_files_resolve_absolute_and_relative() {
        let dir = folder();
        let cwd = dir.to_string_lossy().into_owned();
        let absolute = dir.join("src").join("main.rs");
        assert_eq!(
            resolve(&absolute.to_string_lossy(), None),
            Some(absolute.clone())
        );
        assert_eq!(resolve(r"src\main.rs", Some(&cwd)), Some(absolute.clone()));
        assert_eq!(resolve("./src/../src/main.rs", Some(&cwd)), Some(absolute));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn nonexistent_and_unsafe_references_are_not_links() {
        let dir = folder();
        let cwd = dir.to_string_lossy().into_owned();
        assert_eq!(resolve("src/missing.rs", Some(&cwd)), None);
        assert_eq!(
            resolve("src/main.rs", None),
            None,
            "no folder to start from"
        );
        assert_eq!(resolve("src", Some(&cwd)), None, "a folder is not a file");
        for odd in [
            r"\\wsl$\Ubuntu\etc\passwd",
            r"\\wsl.localhost\Ubuntu\etc\hosts",
            r"\\server\share\a.txt",
            r"\\?\C:\Windows\notepad.exe",
            "/etc/passwd",
            "/home/me/main.rs",
            "C:main.rs",
            "src/main.rs:stream",
            r"..\..\..\..\..\..\..\..\..\..\..\..\Windows\win.ini",
            "src/ma*.rs",
        ] {
            assert_eq!(resolve(odd, Some(&cwd)), None, "{odd}");
        }
        // A WSL or UNC folder is not a base either.
        assert_eq!(resolve("a.txt", Some(r"\\wsl$\Ubuntu\home")), None);
        assert_eq!(resolve("a.txt", Some("/home/me")), None);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_known_safe_types_open_whatever_the_spelling() {
        for name in [
            // Programs and scripts.
            "a.exe",
            "A.EXE",
            "a.bat",
            "a.cmd",
            "a.com",
            "a.ps1",
            "a.psm1",
            "a.vbs",
            "a.vbe",
            "a.js",
            "a.jse",
            "a.wsf",
            "a.wsh",
            "a.msi",
            "a.msp",
            "a.lnk",
            "a.scr",
            "a.hta",
            "a.cpl",
            "a.reg",
            "a.jar",
            // Types the old block list missed.
            "a.url",
            "a.scf",
            "a.pif",
            "a.msc",
            "a.appref-ms",
            "a.application",
            "a.settingcontent-ms",
            "a.chm",
            "a.py",
            "a.pyw",
            "a.diagcab",
            "a.sh",
            "a.html",
            "a.svg",
            // Disguised.
            "a.txt.exe",
            "a.exe.",
            "a.exe ",
            "a.exe . .",
            r"C:\x\a.Ps1",
            // No extension.
            "exe",
            "a",
            "Makefile",
            "a.",
            "",
        ] {
            assert!(!opens_safely(Path::new(name)), "{name:?}");
        }
        for name in [
            "a.rs",
            "a.json",
            "a.jsx",
            "A.TXT",
            "a.md",
            "a.yaml",
            "a.png",
            "a.pdf",
            "a.log.",
            "a.txt  ",
            r"C:\x\مجلد\ملف.Toml",
        ] {
            assert!(opens_safely(Path::new(name)), "{name:?}");
        }
    }

    #[test]
    fn programs_are_revealed_and_never_opened_with_the_system_default() {
        let none = |_: &str| None;
        let exe = Path::new(r"C:\x\run.exe");
        for editor in [Editor::System, Editor::Vscode] {
            assert_eq!(
                plan(exe, Some(3), None, editor, none).unwrap(),
                Plan::Reveal(exe.to_path_buf())
            );
        }
        let text = Path::new(r"C:\x\notes.txt");
        assert_eq!(
            plan(text, None, None, Editor::System, none).unwrap(),
            Plan::Default(text.to_path_buf())
        );
        // An unknown type, or none, is shown and never opened.
        for odd in [r"C:\x\link.url", r"C:\x\tool.py", r"C:\x\README"] {
            let odd = Path::new(odd);
            assert_eq!(
                plan(odd, None, None, Editor::System, none).unwrap(),
                Plan::Reveal(odd.to_path_buf()),
                "{}",
                odd.display()
            );
        }
    }

    #[test]
    fn vscode_gets_the_location_as_one_argument() {
        let code = |name: &str| (name == "code").then(|| PathBuf::from(r"C:\vs\code.cmd"));
        let path = Path::new(r"C:\my project\a & b.rs");
        let planned = plan(path, Some(12), Some(5), Editor::Vscode, code).unwrap();
        assert_eq!(
            planned,
            Plan::Run {
                program: PathBuf::from(r"C:\vs\code.cmd"),
                args: vec!["-g".into(), r"C:\my project\a & b.rs:12:5".into()],
            }
        );
        let Plan::Run { args, .. } = plan(path, Some(7), None, Editor::Vscode, code).unwrap()
        else {
            panic!("expected a run");
        };
        assert_eq!(args[1], r"C:\my project\a & b.rs:7");
        let Plan::Run { args, .. } = plan(path, None, None, Editor::Vscode, code).unwrap() else {
            panic!("expected a run");
        };
        assert_eq!(args[1], r"C:\my project\a & b.rs");
    }

    #[test]
    fn a_custom_editor_must_be_found_and_gets_only_the_path() {
        let path = Path::new(r"C:\x\a.rs");
        let found = |name: &str| (name == "hx").then(|| PathBuf::from(r"C:\bin\hx.exe"));
        assert_eq!(
            plan(path, Some(1), Some(1), Editor::Custom("hx"), found).unwrap(),
            Plan::Run {
                program: PathBuf::from(r"C:\bin\hx.exe"),
                args: vec![r"C:\x\a.rs".into()],
            }
        );
        assert!(plan(path, None, None, Editor::Custom("nope"), found).is_err());
    }

    #[test]
    fn programs_are_looked_up_only_by_plain_name_or_drive_path() {
        assert_eq!(find_program(r"\\server\share\x.exe"), None);
        assert_eq!(find_program("../x"), None);
        assert_eq!(find_program(""), None);
        assert_eq!(find_program("code & calc"), None);
    }
}
