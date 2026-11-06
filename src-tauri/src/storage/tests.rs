use super::*;
use crate::models::{Restart, Shell};

#[test]
fn a_0_1_2_projects_file_loads_with_restart_defaulting_to_never() {
    let root = std::env::temp_dir().join(format!("oluza-legacy-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(root.join("app")).unwrap();
    let file = root.join("projects.json");
    let id = uuid::Uuid::new_v4();
    // Exactly the shape 0.1.2 wrote: no "restart" field.
    fs::write(
        &file,
        format!(
            r#"[
  {{
"id": "{id}",
"name": "Old project",
"directory": {directory},
"command": "npm run dev",
"shell": "powershell"
  }}
]"#,
            directory = serde_json::to_string(&root.join("app").to_string_lossy()).unwrap()
        ),
    )
    .unwrap();
    let mut store = ProjectStore::open(file.clone()).unwrap();
    assert_eq!(store.load_error, None);
    assert_eq!(store.projects.len(), 1);
    assert_eq!(store.projects[0].restart, Restart::Never);
    // Saving writes the new field, and a 0.2 file reads back.
    let mut project = store.projects[0].clone();
    project.restart = Restart::OnFailure;
    store.save(project).unwrap();
    assert!(fs::read_to_string(&file)
        .unwrap()
        .contains(r#""restart": "on-failure""#));
    let reopened = ProjectStore::open(file.clone()).unwrap();
    assert_eq!(reopened.projects[0].restart, Restart::OnFailure);
    // Unknown fields are still rejected.
    fs::write(
        &file,
        format!(
            r#"[{{"id":"{id}","name":"x","directory":"C:\\","command":"x","shell":"cmd","surprise":1}}]"#
        ),
    )
    .unwrap();
    assert!(ProjectStore::open(file).unwrap().load_error.is_some());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn projects_survive_reopen_and_remove_never_deletes_directory() {
    let root = std::env::temp_dir().join(format!("oluza-store-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(root.join("project")).unwrap();
    fs::write(root.join("project/keep.txt"), "keep").unwrap();
    let file = root.join("data/projects.json");
    let project = Project {
        id: uuid::Uuid::new_v4().to_string(),
        name: " Example ".into(),
        directory: root.join("project").to_string_lossy().into(),
        command: "echo hello".into(),
        shell: Shell::Cmd,
        restart: Restart::Never,
    };
    let mut store = ProjectStore::open(file.clone()).unwrap();
    store.save(project.clone()).unwrap();
    let mut reopened = ProjectStore::open(file).unwrap();
    assert_eq!(reopened.projects[0].name, "Example");
    reopened.remove(&project.id).unwrap();
    assert!(root.join("project/keep.txt").is_file());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn corrupt_storage_is_preserved_and_writes_are_blocked() {
    let root = std::env::temp_dir().join(format!("oluza-corrupt-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&root).unwrap();
    let file = root.join("projects.json");
    fs::write(&file, "broken json").unwrap();
    let store = ProjectStore::open(file.clone()).unwrap();
    assert!(store.load_error.is_some());
    assert!(store.persist(&[]).is_err());
    assert_eq!(fs::read_to_string(file).unwrap(), "broken json");
    fs::remove_dir_all(root).unwrap();
}

fn temp_root(label: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("oluza-{label}-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(root.join("app")).unwrap();
    root
}

/// Exactly what 0.2.0 wrote: `serde_json::to_vec_pretty` of the bare project list.
fn file_from_0_2_0(root: &Path, ids: [&str; 2]) -> String {
    let directory = serde_json::to_string(&root.join("app").to_string_lossy()).unwrap();
    format!(
        r#"[
  {{
    "id": "{}",
    "name": "Web — 项目",
    "directory": {directory},
    "command": "npm run dev -- --port 5173",
    "shell": "powershell",
    "restart": "on-failure"
  }},
  {{
    "id": "{}",
    "name": "API",
    "directory": {directory},
    "command": "cargo run",
    "shell": "cmd",
    "restart": "never"
  }}
]"#,
        ids[0], ids[1]
    )
}

#[test]
fn a_0_2_0_file_migrates_with_every_field_kept_and_a_backup() {
    let root = temp_root("migrate");
    let file = root.join("projects.json");
    let ids = [
        uuid::Uuid::new_v4().to_string(),
        uuid::Uuid::new_v4().to_string(),
    ];
    let original = file_from_0_2_0(&root, [&ids[0], &ids[1]]);
    fs::write(&file, &original).unwrap();
    let store = ProjectStore::open(file.clone()).unwrap();
    assert_eq!(store.load_error, None);
    // The backup holds the original bytes.
    assert_eq!(fs::read_to_string(store.backup_path(1)).unwrap(), original);
    // The file is now version 2 and every field of every project survived.
    let written: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(written["schemaVersion"], SCHEMA_VERSION);
    let before: Value = serde_json::from_str(&original).unwrap();
    assert_eq!(written["projects"], before);
    assert_eq!(store.projects.len(), 2);
    assert_eq!(store.projects[0].name, "Web — 项目");
    assert_eq!(store.projects[0].restart, Restart::OnFailure);
    assert_eq!(store.projects[1].shell, Shell::Cmd);
    // A later upgrade of another version-1 file never replaces that backup.
    fs::write(&file, file_from_0_2_0(&root, [&ids[1], &ids[0]])).unwrap();
    let again = ProjectStore::open(file.clone()).unwrap();
    assert_eq!(again.load_error, None);
    assert_eq!(fs::read_to_string(again.backup_path(1)).unwrap(), original);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_version_2_file_loads_without_being_rewritten() {
    let root = temp_root("v2");
    let file = root.join("projects.json");
    let project = Project {
        id: uuid::Uuid::new_v4().to_string(),
        name: "Current".into(),
        directory: root.join("app").to_string_lossy().into(),
        command: "npm start".into(),
        shell: Shell::Powershell,
        restart: Restart::Never,
    };
    ProjectStore::open(file.clone())
        .unwrap()
        .save(project.clone())
        .unwrap();
    let bytes = fs::read(&file).unwrap();
    let modified = fs::metadata(&file).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(50));
    let store = ProjectStore::open(file.clone()).unwrap();
    assert_eq!(store.load_error, None);
    assert_eq!(store.projects[0].id, project.id);
    assert_eq!(fs::read(&file).unwrap(), bytes);
    assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), modified);
    assert!(!store.backup_path(1).exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_file_from_a_newer_version_is_preserved_and_blocks_writes() {
    let root = temp_root("v99");
    let file = root.join("projects.json");
    let future = r#"{ "schemaVersion": 99, "projects": [], "workspaces": [] }"#;
    fs::write(&file, future).unwrap();
    let mut store = ProjectStore::open(file.clone()).unwrap();
    let error = store.load_error.clone().unwrap();
    assert!(
        error.contains("created by a newer version of OLUZA Shell"),
        "{error}"
    );
    let project = Project {
        id: uuid::Uuid::new_v4().to_string(),
        name: "Blocked".into(),
        directory: root.join("app").to_string_lossy().into(),
        command: "exit 0".into(),
        shell: Shell::Cmd,
        restart: Restart::Never,
    };
    let refused = store.save(project).unwrap_err();
    assert_eq!(refused.code, crate::error::ErrorCode::Storage);
    assert_eq!(fs::read_to_string(&file).unwrap(), future);
    assert!(!store.backup_path(99).exists() && !store.backup_path(1).exists());
    fs::remove_dir_all(root).unwrap();
}
