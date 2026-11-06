use super::*;
use crate::models::{EnvVar, Restart, Shell};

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
        env: vec![],
        load_profile: false,
        alert_on_crash: true,
        alert_cpu_percent: None,
        alert_memory_mb: None,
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
    // The file is now the current version and every field of every project
    // survived, next to exactly the fields later schemas add.
    let written: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(written["schemaVersion"], SCHEMA_VERSION);
    let before: Value = serde_json::from_str(&original).unwrap();
    for (old, new) in before
        .as_array()
        .unwrap()
        .iter()
        .zip(written["projects"].as_array().unwrap())
    {
        let mut expected = old.clone();
        expected["env"] = serde_json::json!([]);
        expected["loadProfile"] = serde_json::json!(false);
        expected["alertOnCrash"] = serde_json::json!(true);
        expected["alertCpuPercent"] = Value::Null;
        expected["alertMemoryMb"] = Value::Null;
        assert_eq!(new, &expected);
    }
    assert_eq!(written["projects"].as_array().unwrap().len(), 2);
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
        env: vec![],
        load_profile: false,
        alert_on_crash: true,
        alert_cpu_percent: None,
        alert_memory_mb: None,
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
        env: vec![],
        load_profile: false,
        alert_on_crash: true,
        alert_cpu_percent: None,
        alert_memory_mb: None,
    };
    let refused = store.save(project).unwrap_err();
    assert_eq!(refused.code, crate::error::ErrorCode::Storage);
    assert_eq!(fs::read_to_string(&file).unwrap(), future);
    assert!(!store.backup_path(99).exists() && !store.backup_path(1).exists());
    fs::remove_dir_all(root).unwrap();
}

fn file_from_0_2_2(root: &Path, id: &str) -> String {
    format!(
        r#"{{
  "schemaVersion": 2,
  "projects": [
    {{
      "id": "{id}",
      "name": "Saved by 0.2.2",
      "directory": {directory},
      "command": "npm run dev",
      "shell": "cmd",
      "restart": "on-failure"
    }}
  ]
}}"#,
        directory = serde_json::to_string(&root.to_string_lossy()).unwrap()
    )
}

#[test]
fn a_0_2_2_file_migrates_to_schema_3_with_a_backup() {
    let root = temp_root("migrate-3");
    let file = root.join("projects.json");
    let id = uuid::Uuid::new_v4().to_string();
    let original = file_from_0_2_2(&root, &id);
    fs::write(&file, &original).unwrap();
    let store = ProjectStore::open(file.clone()).unwrap();
    assert_eq!(store.load_error, None);
    assert_eq!(fs::read_to_string(store.backup_path(2)).unwrap(), original);
    let written: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(written["schemaVersion"], SCHEMA_VERSION);
    let project = &written["projects"][0];
    assert_eq!(project["alertOnCrash"], true);
    assert_eq!(project["env"], serde_json::json!([]));
    assert_eq!(project["loadProfile"], false);
    // Everything 0.2.2 wrote is still there, unchanged.
    let before: Value = serde_json::from_str(&original).unwrap();
    for (field, value) in before["projects"][0].as_object().unwrap() {
        assert_eq!(&project[field], value, "{field}");
    }
    assert_eq!(store.projects[0].shell, Shell::Cmd);
    assert_eq!(store.projects[0].restart, Restart::OnFailure);
    // Loading the result changes nothing and adds no backup of itself.
    let again = ProjectStore::open(file).unwrap();
    assert_eq!(again.load_error, None);
    assert!(!again.backup_path(3).exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_file_holding_a_secret_value_is_refused_without_quoting_it() {
    let root = temp_root("secret-in-file");
    let file = root.join("projects.json");
    let id = uuid::Uuid::new_v4();
    let directory = serde_json::to_string(&root.to_string_lossy()).unwrap();
    fs::write(
        &file,
        format!(
            r#"{{"schemaVersion":3,"projects":[{{"id":"{id}","name":"x","directory":{directory},"command":"x","shell":"cmd","env":[{{"name":"KEY","value":"do-not-quote","secret":true}}]}}]}}"#
        ),
    )
    .unwrap();
    let error = ProjectStore::open(file).unwrap().load_error.unwrap();
    assert!(error.contains("value of a secret"), "{error}");
    assert!(!error.contains("do-not-quote"), "{error}");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn variable_names_counts_and_sizes_are_validated() {
    let root = temp_root("env-rules");
    let project = |env: Vec<EnvVar>| Project {
        id: uuid::Uuid::new_v4().to_string(),
        name: "x".into(),
        directory: root.to_string_lossy().into(),
        command: "x".into(),
        shell: Shell::Cmd,
        restart: Restart::Never,
        env,
        load_profile: false,
        alert_on_crash: true,
        alert_cpu_percent: None,
        alert_memory_mb: None,
    };
    let plain = |name: &str, value: &str| EnvVar {
        name: name.into(),
        value: Some(value.into()),
        ..EnvVar::default()
    };
    for (name, valid) in [
        ("A", true),
        ("_a1", true),
        ("lower_Case_9", true),
        ("", false),
        ("1A", false),
        ("A-B", false),
        ("A B", false),
        ("A=B", false),
        ("اسم", false),
        // The app's own variables, in any case.
        ("TERM", false),
        ("term", false),
        ("COLORTERM", false),
        ("OLUZA_SHELL", false),
        ("oluza_session", false),
    ] {
        let result = validate_project(&project(vec![plain(name, "v")]));
        assert_eq!(result.is_ok(), valid, "{name:?}");
    }
    let twice = project(vec![plain("Path_X", "1"), plain("PATH_x", "2")]);
    assert!(validate_project(&twice).is_err());
    let at_limit = (0..100).map(|i| plain(&format!("V{i}"), "")).collect();
    assert!(validate_project(&project(at_limit)).is_ok());
    let over = (0..101).map(|i| plain(&format!("V{i}"), "")).collect();
    assert!(validate_project(&project(over)).is_err());
    let largest = "x".repeat(32 * 1024);
    assert!(validate_project(&project(vec![plain("A", &largest)])).is_ok());
    let oversized = "x".repeat(32 * 1024 + 1);
    assert!(validate_project(&project(vec![plain("A", &oversized)])).is_err());
    assert!(validate_project(&project(vec![plain("A", "a\0b")])).is_err());
    let unset = EnvVar {
        name: "KEY".into(),
        secret: true,
        ..EnvVar::default()
    };
    assert!(validate_project(&project(vec![unset.clone()])).is_err());
    let set = EnvVar {
        is_set: true,
        ..unset
    };
    assert!(validate_project(&project(vec![set])).is_ok());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_0_3_0_file_migrates_to_schema_4_with_the_default_alert_rules() {
    let root = temp_root("migrate-4");
    let file = root.join("projects.json");
    let id = uuid::Uuid::new_v4().to_string();
    let original = format!(
        r#"{{"schemaVersion":3,"projects":[{{"id":"{id}","name":"From 0.3.0","directory":{directory},"command":"npm run dev","shell":"cmd","restart":"never","env":[],"loadProfile":false}}]}}"#,
        directory = serde_json::to_string(&root.to_string_lossy()).unwrap()
    );
    fs::write(&file, &original).unwrap();
    let store = ProjectStore::open(file.clone()).unwrap();
    assert_eq!(store.load_error, None);
    assert_eq!(fs::read_to_string(store.backup_path(3)).unwrap(), original);
    let written: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(written["schemaVersion"], 4);
    let project = &store.projects[0];
    assert!(project.alert_on_crash);
    assert_eq!(
        (project.alert_cpu_percent, project.alert_memory_mb),
        (None, None)
    );
    assert_eq!(written["projects"][0]["name"], "From 0.3.0");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn alert_thresholds_outside_their_range_are_refused() {
    let root = temp_root("alert-range");
    let mut store = ProjectStore::open(root.join("projects.json")).unwrap();
    let mut project = Project {
        id: uuid::Uuid::new_v4().to_string(),
        name: "x".into(),
        directory: root.to_string_lossy().into(),
        command: "x".into(),
        shell: Shell::Cmd,
        restart: Restart::Never,
        env: vec![],
        load_profile: false,
        alert_on_crash: true,
        alert_cpu_percent: None,
        alert_memory_mb: None,
    };
    project.alert_cpu_percent = Some(101);
    assert!(store.save(project.clone()).is_err());
    project.alert_cpu_percent = Some(100);
    project.alert_memory_mb = Some(0);
    assert!(store.save(project.clone()).is_err());
    project.alert_memory_mb = Some(65_536);
    assert!(store.save(project).is_ok());
    fs::remove_dir_all(root).unwrap();
}
