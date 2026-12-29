//! Lists what a project can run besides its launch command: the scripts of
//! `package.json`, Cargo's commands and the targets of a Makefile. Read-only,
//! like `detect`: it reads those files and never runs anything.
use crate::{
    detect::{check_folder, exists, plain_name, read_small, script_runner},
    error::AppResult,
};
use serde::Serialize;
use std::{collections::HashSet, path::Path};

/// Of one file; a project with more keeps the first.
const MAX_TASKS: usize = 100;
const MAX_DETAIL_CHARS: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectTask {
    /// The script or target, such as `test`.
    pub name: String,
    /// The line that runs it, such as `npm run test`.
    pub command: String,
    /// What the script holds, or the target's `##` comment; may be empty.
    pub detail: String,
}

/// The tasks one file gives.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskGroup {
    pub source: String,
    pub tasks: Vec<ProjectTask>,
}

fn detail(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_DETAIL_CHARS)
        .collect::<String>()
        .trim()
        .into()
}

/// Scripts by name. `pre` and `post` hooks run with their script,
/// so they aren't listed.
fn node_tasks(dir: &Path) -> Vec<ProjectTask> {
    let scripts = read_small(&dir.join("package.json"))
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|json| json.get("scripts")?.as_object().cloned())
        .unwrap_or_default();
    let hook = |name: &str| {
        ["pre", "post"]
            .iter()
            .filter_map(|p| name.strip_prefix(p))
            .any(|base| scripts.contains_key(base))
    };
    let runner = match script_runner(dir) {
        // `yarn install` would be Yarn's own command, not the script.
        "yarn" => "yarn run",
        other => other,
    };
    scripts
        .iter()
        .filter(|(name, _)| plain_name(name) && !hook(name))
        .filter_map(|(name, body)| {
            Some(ProjectTask {
                name: name.clone(),
                command: format!("{runner} {name}"),
                detail: detail(body.as_str()?),
            })
        })
        .take(MAX_TASKS)
        .collect()
}

fn cargo_tasks(dir: &Path) -> Vec<ProjectTask> {
    let Some(text) = read_small(&dir.join("Cargo.toml")) else {
        return Vec::new();
    };
    let has_program = exists(dir, "src/main.rs")
        || dir.join("src/bin").is_dir()
        || text.lines().any(|l| l.trim() == "[[bin]]");
    ["run", "build", "test", "check", "clippy", "fmt"]
        .into_iter()
        .filter(|name| *name != "run" || has_program)
        .map(|name| ProjectTask {
            name: name.into(),
            command: format!("cargo {name}"),
            detail: String::new(),
        })
        .collect()
}

/// The targets a person would name: no patterns, files in folders, special
/// targets (`.PHONY`) or variables.
fn make_tasks(dir: &Path) -> Vec<ProjectTask> {
    let Some(text) = ["GNUmakefile", "makefile", "Makefile"]
        .iter()
        .find_map(|name| read_small(&dir.join(name)))
    else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for line in text.lines() {
        if line.starts_with(['\t', ' ', '#', '.']) {
            continue;
        }
        let Some((targets, rest)) = line.split_once(':') else {
            continue;
        };
        // `NAME := value`, `NAME ::= value` and `URL = http://…`.
        if rest.trim_start_matches(':').starts_with('=') || targets.contains('=') {
            continue;
        }
        let comment = rest.split_once("##").map_or("", |(_, comment)| comment);
        for target in targets.split_whitespace() {
            let named = plain_name(target) && !target.contains('.');
            if named && seen.insert(target.to_string()) && out.len() < MAX_TASKS {
                out.push(ProjectTask {
                    name: target.into(),
                    command: format!("make {target}"),
                    detail: detail(comment),
                });
            }
        }
    }
    out
}

/// What a project's folder can run, by the file that says so.
pub fn list(dir: &str) -> AppResult<Vec<TaskGroup>> {
    let dir = check_folder(dir)?;
    Ok([
        ("package.json", node_tasks(&dir)),
        ("Cargo.toml", cargo_tasks(&dir)),
        ("Makefile", make_tasks(&dir)),
    ]
    .into_iter()
    .filter(|(_, tasks)| !tasks.is_empty())
    .map(|(source, tasks)| TaskGroup {
        source: source.into(),
        tasks,
    })
    .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::PathBuf};

    struct Folder(PathBuf);
    impl Folder {
        fn with(files: &[(&str, &str)]) -> Self {
            let path = std::env::temp_dir().join(format!("oluza-tasks-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(path.join("src")).unwrap();
            for (name, text) in files {
                fs::write(path.join(name), text).unwrap();
            }
            Self(path)
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn commands(tasks: &[ProjectTask]) -> Vec<&str> {
        tasks.iter().map(|t| t.command.as_str()).collect()
    }

    #[test]
    fn every_script_is_listed_but_hooks_and_odd_names() {
        let folder = Folder::with(&[(
            "package.json",
            r#"{"scripts":{"dev":"vite","pretest":"tsc","test":"vitest\nrun","prepare":"husky","test:unit":"node --test","a b":"x","x; rm":"x","--help":"x","n":1}}"#,
        )]);
        let tasks = node_tasks(&folder.0);
        let mut found = commands(&tasks);
        found.sort_unstable();
        assert_eq!(
            found,
            [
                "npm run dev",
                "npm run prepare",
                "npm run test",
                "npm run test:unit"
            ]
        );
        let test = tasks.iter().find(|t| t.name == "test").unwrap();
        assert_eq!(test.detail, "vitest run");
        fs::write(folder.0.join("yarn.lock"), "").unwrap();
        assert!(commands(&node_tasks(&folder.0)).contains(&"yarn run test"));
        fs::write(folder.0.join("package.json"), "{").unwrap();
        assert!(node_tasks(&folder.0).is_empty());
    }

    #[test]
    fn cargo_run_needs_a_program() {
        let folder = Folder::with(&[("Cargo.toml", "[package]\nname = \"x\"\n")]);
        assert!(!commands(&cargo_tasks(&folder.0)).contains(&"cargo run"));
        fs::write(folder.0.join("src/main.rs"), "").unwrap();
        assert_eq!(commands(&cargo_tasks(&folder.0))[0], "cargo run");
        assert!(commands(&cargo_tasks(&folder.0)).contains(&"cargo test"));
    }

    #[test]
    fn make_lists_named_targets_once() {
        let folder = Folder::with(&[(
            "Makefile",
            "URL = http://x\nCC := gcc\nV ::= 1\n.PHONY: all\nall: build ## Everything\nbuild test: src\n\tcc x:y\n%.o: %.c\n$(BIN): x\nout/app: x\ntest: more\n-x: y\n# note: no\n",
        )]);
        let tasks = make_tasks(&folder.0);
        assert_eq!(commands(&tasks), ["make all", "make build", "make test"]);
        assert_eq!(tasks[0].detail, "Everything");
    }
}
