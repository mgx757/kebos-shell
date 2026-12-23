//! Suggests launch commands for a project folder. Read-only: it looks at a few
//! well-known files (at most 1 MiB of each) and never runs anything.
use crate::error::{AppError, AppResult};
use crate::security::{check_reported_folder, has_traversal};
use serde::Serialize;
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

pub const MAX_FILE_BYTES: u64 = 1024 * 1024;
const MAX_SUGGESTIONS: usize = 8;

/// One command the folder seems to be run with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandSuggestion {
    /// Chip text, such as "npm run dev".
    pub label: String,
    pub command: String,
    /// A project name to offer when the name field is empty.
    pub name: String,
}

/// A folder from the UI: an absolute path on a drive that exists.
pub fn check_folder(dir: &str) -> AppResult<PathBuf> {
    check_reported_folder(dir)?;
    let path = Path::new(dir);
    if has_traversal(dir) || !path.is_dir() {
        return Err(AppError::invalid("This folder doesn't exist."));
    }
    Ok(path.to_path_buf())
}

/// The text of a file up to 1 MiB, or `None` if it is missing, longer or not text.
pub fn read_small(path: &Path) -> Option<String> {
    let file = File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return None;
    }
    String::from_utf8(bytes).ok()
}

pub(crate) fn exists(dir: &Path, name: &str) -> bool {
    dir.join(name).is_file()
}

fn on_path(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths).any(|folder| folder.join(format!("{program}.exe")).is_file())
    })
}

/// Docker unless Podman is the only one installed.
fn compose_command(docker: bool, podman: bool) -> &'static str {
    if podman && !docker {
        "podman compose up"
    } else {
        "docker compose up"
    }
}

fn folder_name(dir: &Path) -> String {
    dir.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn suggestion(command: impl Into<String>, name: &str) -> CommandSuggestion {
    let command = command.into();
    CommandSuggestion {
        label: command.clone(),
        command,
        name: name.to_string(),
    }
}

/// A name that can stand in a command line of any shell as it is, and never as
/// an option.
pub(crate) fn plain_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.'))
}

/// The package manager the lockfile points to: pnpm, then yarn, bun, npm.
pub(crate) fn script_runner(dir: &Path) -> &'static str {
    if exists(dir, "pnpm-lock.yaml") {
        "corepack pnpm run"
    } else if exists(dir, "yarn.lock") {
        "yarn"
    } else if exists(dir, "bun.lock") || exists(dir, "bun.lockb") {
        "bun run"
    } else {
        "npm run"
    }
}

fn node_commands(dir: &Path, folder: &str, out: &mut Vec<CommandSuggestion>) {
    let Some(text) = read_small(&dir.join("package.json")) else {
        return;
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else {
        return;
    };
    let Some(scripts) = json.get("scripts").and_then(|s| s.as_object()) else {
        return;
    };
    let name = json
        .get("name")
        .and_then(|n| n.as_str())
        .filter(|n| !n.trim().is_empty() && n.len() <= 100 && !n.chars().any(char::is_control))
        .unwrap_or(folder);
    let runner = script_runner(dir);
    // Only plain names go into a command line.
    let plain = |s: &str| {
        s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':'))
    };
    let mut wanted: Vec<&str> = ["dev", "start", "serve"]
        .into_iter()
        .filter(|s| scripts.contains_key(*s))
        .collect();
    if wanted.is_empty() {
        wanted = scripts
            .keys()
            .map(String::as_str)
            .filter(|s| plain(s))
            .filter(|s| !s.starts_with("pre") && !s.starts_with("post"))
            .take(2)
            .collect();
    }
    for script in wanted.into_iter().filter(|s| plain(s)) {
        out.push(suggestion(format!("{runner} {script}"), name));
    }
}

fn python_commands(dir: &Path, folder: &str, out: &mut Vec<CommandSuggestion>) {
    if exists(dir, "manage.py") {
        out.push(suggestion("python manage.py runserver", folder));
    }
    let Some(text) = read_small(&dir.join("pyproject.toml")) else {
        return;
    };
    let prefix = if exists(dir, "uv.lock") {
        "uv run "
    } else if exists(dir, "poetry.lock") {
        "poetry run "
    } else {
        ""
    };
    let mut in_scripts = false;
    let mut found = 0;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_scripts = matches!(line, "[project.scripts]" | "[tool.poetry.scripts]");
        } else if in_scripts && found < 2 {
            let Some((name, _)) = line.split_once('=') else {
                continue;
            };
            let name = name.trim().trim_matches('"');
            if !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            {
                out.push(suggestion(format!("{prefix}{name}"), folder));
                found += 1;
            }
        }
    }
}

fn makefile_commands(dir: &Path, folder: &str, out: &mut Vec<CommandSuggestion>) {
    let Some(text) = read_small(&dir.join("Makefile")) else {
        return;
    };
    let targets: Vec<&str> = text
        .lines()
        .filter(|l| !l.starts_with(['\t', ' ', '#', '.']))
        .filter_map(|l| l.split_once(':'))
        .filter(|(_, rest)| !rest.starts_with('='))
        .map(|(target, _)| target.trim())
        .collect();
    for wanted in ["dev", "run", "start", "serve", "up"] {
        if targets.contains(&wanted) {
            out.push(suggestion(format!("make {wanted}"), folder));
        }
    }
}

fn csproj_commands(dir: &Path, out: &mut Vec<CommandSuggestion>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<String> = entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.to_ascii_lowercase().ends_with(".csproj"))
        .collect();
    files.sort();
    for file in files.into_iter().take(2) {
        let name = file[..file.len() - ".csproj".len()].to_string();
        if file
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        {
            out.push(suggestion(format!("dotnet run --project {file}"), &name));
        }
    }
}

fn detect_in(dir: &Path, docker: bool, podman: bool) -> Vec<CommandSuggestion> {
    let folder = folder_name(dir);
    let mut out = Vec::new();
    node_commands(dir, &folder, &mut out);
    if exists(dir, "Cargo.toml") {
        out.push(suggestion("cargo run", &folder));
    }
    if exists(dir, "compose.yaml") || exists(dir, "docker-compose.yml") {
        out.push(suggestion(compose_command(docker, podman), &folder));
    }
    python_commands(dir, &folder, &mut out);
    if exists(dir, "go.mod") {
        out.push(suggestion("go run .", &folder));
    }
    csproj_commands(dir, &mut out);
    makefile_commands(dir, &folder, &mut out);
    out.truncate(MAX_SUGGESTIONS);
    out
}

/// Commands the folder seems to be run with, best first. Runs nothing.
pub fn detect_project_commands(dir: &str) -> AppResult<Vec<CommandSuggestion>> {
    let path = check_folder(dir)?;
    Ok(detect_in(&path, on_path("docker"), on_path("podman")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(files: &[(&str, &str)]) -> tempdir::Dir {
        tempdir::Dir::with(files)
    }

    /// A scratch folder, removed on drop.
    mod tempdir {
        use std::path::{Path, PathBuf};
        pub struct Dir(PathBuf);
        impl Dir {
            pub fn with(files: &[(&str, &str)]) -> Self {
                let path =
                    std::env::temp_dir().join(format!("oluza-detect-{}", uuid::Uuid::new_v4()));
                std::fs::create_dir_all(&path).unwrap();
                for (name, text) in files {
                    std::fs::write(path.join(name), text).unwrap();
                }
                Dir(path)
            }
            pub fn path(&self) -> &Path {
                &self.0
            }
        }
        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }

    fn commands(dir: &tempdir::Dir, docker: bool, podman: bool) -> Vec<String> {
        detect_in(dir.path(), docker, podman)
            .into_iter()
            .map(|s| s.command)
            .collect()
    }

    const PACKAGE: &str = r#"{"name":"web","scripts":{"build":"x","dev":"vite","start":"node ."}}"#;

    #[test]
    fn package_scripts_prefer_dev_start_and_serve() {
        let dir = folder(&[("package.json", PACKAGE)]);
        assert_eq!(
            commands(&dir, true, false),
            ["npm run dev", "npm run start"]
        );
        assert_eq!(detect_in(dir.path(), true, false)[0].name, "web");
    }

    #[test]
    fn the_lockfile_picks_the_package_manager() {
        for (lock, expected) in [
            ("pnpm-lock.yaml", "corepack pnpm run dev"),
            ("yarn.lock", "yarn dev"),
            ("bun.lockb", "bun run dev"),
            ("package-lock.json", "npm run dev"),
        ] {
            let dir = folder(&[("package.json", PACKAGE), (lock, "")]);
            assert_eq!(commands(&dir, true, false)[0], expected, "{lock}");
        }
        // pnpm wins over yarn.
        let dir = folder(&[
            ("package.json", PACKAGE),
            ("yarn.lock", ""),
            ("pnpm-lock.yaml", ""),
        ]);
        assert_eq!(commands(&dir, true, false)[0], "corepack pnpm run dev");
    }

    #[test]
    fn a_script_name_with_shell_characters_is_not_suggested() {
        let dir = folder(&[("package.json", r#"{"scripts":{"a&calc":"x","ok":"y"}}"#)]);
        assert_eq!(commands(&dir, true, false), ["npm run ok"]);
    }

    #[test]
    fn compose_uses_podman_only_when_docker_is_missing() {
        let dir = folder(&[("compose.yaml", "")]);
        assert_eq!(commands(&dir, true, true), ["docker compose up"]);
        assert_eq!(commands(&dir, false, true), ["podman compose up"]);
        assert_eq!(commands(&dir, false, false), ["docker compose up"]);
    }

    #[test]
    fn other_project_files_are_recognized() {
        let dir = folder(&[
            ("Cargo.toml", ""),
            ("go.mod", ""),
            ("manage.py", ""),
            ("App.csproj", ""),
            (
                "Makefile",
                "VAR := 1\n.PHONY: dev\ndev:\n\techo hi\nbuild:\n\tx\n",
            ),
            (
                "pyproject.toml",
                "[project]\nname = \"x\"\n[project.scripts]\nserver = \"x:main\"\n",
            ),
        ]);
        let found = commands(&dir, true, false);
        for expected in [
            "cargo run",
            "go run .",
            "python manage.py runserver",
            "dotnet run --project App.csproj",
            "make dev",
            "server",
        ] {
            assert!(
                found.iter().any(|c| c == expected),
                "{expected} in {found:?}"
            );
        }
        assert!(!found.iter().any(|c| c == "make build"));
    }

    #[test]
    fn a_file_over_1_mib_is_ignored() {
        let big = format!(
            "{{\"scripts\":{{\"dev\":\"{}\"}}}}",
            "x".repeat(1024 * 1024)
        );
        let dir = folder(&[("package.json", &big)]);
        assert!(commands(&dir, true, false).is_empty());
    }

    #[test]
    fn only_an_existing_drive_folder_is_accepted() {
        for bad in [
            "",
            "relative",
            r"\\server\share",
            r"C:\..\x",
            r"C:\no\such\folder\here",
        ] {
            assert!(detect_project_commands(bad).is_err(), "{bad}");
        }
        let dir = folder(&[]);
        assert!(detect_project_commands(&dir.path().to_string_lossy()).is_ok());
    }
}
