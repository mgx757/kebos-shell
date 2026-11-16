use super::*;
use crate::{
    models::{EnvVar, Restart, Shell},
    proptest_support::{any_json, damaged},
};
use proptest::{collection::vec, prelude::*};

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
    assert!(store.persist(&[], &[]).is_err());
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
    assert!(validate_project(&project(vec![set.clone()])).is_ok());
    assert!(validate_saved_project(&project(vec![set])).is_ok());

    // Saved before 1.11: an empty value and a command of 8,192 bytes. It still
    // starts (`validate_project`), and is refused only when saved again.
    let mut old = project(vec![plain("A", "1"), plain("EMPTY", "")]);
    old.command = "x".repeat(MAX_COMMAND_BYTES + 1);
    assert!(validate_project(&old).is_ok());
    let error = validate_saved_project(&old).unwrap_err();
    assert!(error.message.contains("8,191"), "{}", error.message);
    old.command = "x".repeat(MAX_COMMAND_BYTES);
    let error = validate_saved_project(&old).unwrap_err();
    assert!(error.message.contains("EMPTY"), "{}", error.message);
    old.env.pop();
    assert!(validate_saved_project(&old).is_ok());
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
    assert_eq!(written["schemaVersion"], SCHEMA_VERSION);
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

/// Before: indexing the entry panicked and took the app down at start-up.
#[test]
fn an_entry_that_is_not_an_object_is_refused_by_every_migration() {
    for file in [
        r#"[1]"#,
        r#"[null, "x", [true]]"#,
        r#"{"schemaVersion":2,"projects":[1]}"#,
        r#"{"schemaVersion":3,"projects":["x"]}"#,
    ] {
        let error = load(file.as_bytes()).err().expect("refused");
        assert_eq!(error.code, crate::error::ErrorCode::Storage, "{file}");
        assert!(error.message.contains("has been preserved"), "{file}");
    }
}

#[test]
fn a_project_id_must_be_the_plain_form() {
    let root = temp_root("id-forms");
    let plain = uuid::Uuid::new_v4();
    for id in [
        plain.simple().to_string(),
        plain.braced().to_string(),
        plain.urn().to_string(),
    ] {
        let mut project = project_in(&root);
        project.id = id.clone();
        let error = validate_project(&project).unwrap_err();
        assert_eq!(error.code, crate::error::ErrorCode::InvalidInput, "{id}");
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_project_folder_with_traversal_is_refused() {
    let root = temp_root("traversal");
    fs::create_dir_all(root.join("app")).unwrap();
    let mut project = project_in(&root);
    project.directory = format!("{}\\app\\..", root.display());
    let error = validate_project(&project).unwrap_err();
    assert_eq!(error.code, crate::error::ErrorCode::InvalidInput);
    fs::remove_dir_all(root).unwrap();
}

fn project_in(root: &Path) -> Project {
    fs::create_dir_all(root).unwrap();
    serde_json::from_value(serde_json::json!({
        "id": uuid::Uuid::new_v4().to_string(),
        "name": "Test",
        "directory": root.to_string_lossy(),
        "command": "npm run dev",
        "shell": "cmd"
    }))
    .unwrap()
}

const FIXTURE_ID: &str = "11111111-2222-4333-8444-555555555555";

/// A complete project as version `version` wrote it, which is valid at that version.
fn fixture(version: u32) -> serde_json::Value {
    let mut project = serde_json::json!({
        "id": FIXTURE_ID,
        "name": "Fixture",
        "directory": "C:\\work",
        "command": "npm run dev",
        "shell": "powershell",
        "restart": "on-failure"
    });
    if version >= 3 {
        project["env"] = serde_json::json!([
            { "name": "PLAIN", "value": "x", "secret": false, "isSet": false },
            { "name": "KEY", "secret": true, "isSet": true }
        ]);
        project["loadProfile"] = serde_json::json!(true);
    }
    if version >= 4 {
        project["alertOnCrash"] = serde_json::json!(true);
        project["alertCpuPercent"] = serde_json::json!(90);
        project["alertMemoryMb"] = serde_json::Value::Null;
    }
    if version == 1 {
        serde_json::json!([project])
    } else if version < 5 {
        serde_json::json!({ "schemaVersion": version, "projects": [project] })
    } else {
        serde_json::json!({
            "schemaVersion": version,
            "projects": [project],
            "stacks": [{
                "id": "66666666-7777-4888-9999-000000000000",
                "name": "Fixture stack",
                "members": [{ "projectId": FIXTURE_ID, "waitFor": "delay:3", "timeoutSec": 120 }]
            }]
        })
    }
}

#[test]
fn every_fixture_is_valid_at_its_version() {
    for version in 1..=SCHEMA_VERSION {
        let bytes = serde_json::to_vec(&fixture(version)).unwrap();
        let loaded = load(&bytes).unwrap_or_else(|e| panic!("{version}: {e}"));
        assert_eq!(loaded.projects.len(), 1, "{version}");
    }
}

fn check(bytes: &[u8]) -> Result<(), TestCaseError> {
    match load(bytes) {
        Ok(loaded) => {
            let secret_value = loaded
                .projects
                .iter()
                .flat_map(|p| &p.env)
                .any(|v| v.secret && v.value.is_some());
            prop_assert!(!secret_value, "a secret value was accepted");
            prop_assert!(loaded.projects.iter().all(|p| valid_project_id(&p.id)));
        }
        Err(error) => prop_assert_eq!(error.code, crate::error::ErrorCode::Storage),
    }
    Ok(())
}

proptest! {
    #![proptest_config(crate::proptest_support::config())]

    #[test]
    fn any_bytes_load_or_give_an_app_error(bytes in vec(any::<u8>(), 0..512)) {
        check(&bytes)?;
    }

    #[test]
    fn any_json_loads_or_gives_an_app_error(value in any_json(), version in 0u32..=SCHEMA_VERSION + 1) {
        check(&serde_json::to_vec(&value).unwrap())?;
        check(&serde_json::to_vec(&vec![value.clone()]).unwrap())?;
        let file = serde_json::json!({ "schemaVersion": version, "projects": value });
        check(&serde_json::to_vec(&file).unwrap())?;
    }

    /// Runs every migration, since each fixture starts at its own version.
    #[test]
    fn a_damaged_file_of_any_version_loads_or_gives_an_app_error(
        bytes in (1..=SCHEMA_VERSION).prop_flat_map(|version| damaged(fixture(version))),
    ) {
        check(&bytes)?;
    }
}

/// The `projects.json` that 1.1 wrote: schema 4, with no stacks.
#[test]
fn a_1_1_file_migrates_to_schema_5_with_no_stacks_and_a_backup() {
    let root = temp_root("migrate-5");
    let file = root.join("projects.json");
    let id = uuid::Uuid::new_v4().to_string();
    let original = format!(
        r#"{{"schemaVersion":4,"projects":[{{"id":"{id}","name":"From 1.1","directory":{directory},"command":"npm run dev","shell":"pwsh","restart":"on-failure","env":[{{"name":"KEY","secret":true,"isSet":true}}],"loadProfile":true,"alertOnCrash":false,"alertCpuPercent":80,"alertMemoryMb":null}}]}}"#,
        directory = serde_json::to_string(&root.to_string_lossy()).unwrap()
    );
    fs::write(&file, &original).unwrap();
    let store = ProjectStore::open(file.clone()).unwrap();
    assert_eq!(store.load_error, None);
    assert_eq!(fs::read_to_string(store.backup_path(4)).unwrap(), original);
    let written: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(written["schemaVersion"], 5);
    assert_eq!(written["stacks"], serde_json::json!([]));
    assert!(store.stacks.is_empty());
    let project = &store.projects[0];
    assert_eq!(project.name, "From 1.1");
    assert_eq!(project.restart, Restart::OnFailure);
    assert!(!project.alert_on_crash);
    assert_eq!(project.alert_cpu_percent, Some(80));
    assert!(project.env[0].secret && project.env[0].is_set);
    fs::remove_dir_all(root).unwrap();
}

/// A schema 5 file whose IDs were saved in capitals, as 1.10 allowed.
#[test]
fn a_version_5_file_with_capital_ids_loads_them_in_lowercase() {
    let root = temp_root("capital-ids");
    let file = root.join("projects.json");
    let id = uuid::Uuid::new_v4().to_string();
    let stack = uuid::Uuid::new_v4().to_string();
    let project = |id: &str| {
        format!(
            r#"{{"id":"{id}","name":"Caps","directory":{directory},"command":"npm start","shell":"cmd","restart":"never","env":[],"loadProfile":false,"alertOnCrash":true,"alertCpuPercent":null,"alertMemoryMb":null}}"#,
            directory = serde_json::to_string(&root.to_string_lossy()).unwrap()
        )
    };
    let original = format!(
        r#"{{"schemaVersion":5,"projects":[{}],"stacks":[{{"id":"{}","name":"S","members":[{{"projectId":"{}","waitFor":"ready","timeoutSec":120}}]}}]}}"#,
        project(&id.to_uppercase()),
        stack.to_uppercase(),
        id.to_uppercase()
    );
    fs::write(&file, &original).unwrap();
    let store = ProjectStore::open(file.clone()).unwrap();
    assert_eq!(store.load_error, None);
    assert_eq!(store.projects[0].id, id);
    assert_eq!(store.stacks[0].id, stack);
    // The member still names its project.
    assert_eq!(store.stacks[0].members[0].project_id, id);

    // Two IDs that differ only in case are one ID: the file is refused, kept.
    let clash = format!(
        r#"{{"schemaVersion":5,"projects":[{},{}],"stacks":[]}}"#,
        project(&id),
        project(&id.to_uppercase())
    );
    fs::write(&file, &clash).unwrap();
    let store = ProjectStore::open(file.clone()).unwrap();
    assert!(store.load_error.is_some());
    assert_eq!(fs::read_to_string(&file).unwrap(), clash);

    // A new ID in capitals is refused when saved.
    let mut store = ProjectStore::open(root.join("new.json")).unwrap();
    let mut caps = project_in(&root);
    caps.id = caps.id.to_uppercase();
    assert!(store.save(caps).is_err());
    fs::remove_dir_all(root).unwrap();
}

fn stack_of(ids: &[&str]) -> crate::models::Stack {
    crate::models::Stack {
        id: uuid::Uuid::new_v4().to_string(),
        name: " API and web ".into(),
        members: ids
            .iter()
            .map(|id| crate::models::StackMember {
                project_id: (*id).into(),
                wait_for: crate::models::WaitFor::Ready,
                timeout_sec: 120,
            })
            .collect(),
    }
}

#[test]
fn stacks_are_validated_saved_and_lose_a_removed_project() {
    let root = temp_root("stacks");
    let file = root.join("projects.json");
    let mut store = ProjectStore::open(file.clone()).unwrap();
    let (api, web) = (project_in(&root), project_in(&root));
    store.save(api.clone()).unwrap();
    store.save(web.clone()).unwrap();

    let invalid = |stack: crate::models::Stack| {
        let mut store = ProjectStore::open(file.clone()).unwrap();
        store.save_stack(stack).unwrap_err().code
    };
    use crate::error::ErrorCode;
    assert_eq!(invalid(stack_of(&[])), ErrorCode::InvalidInput);
    assert_eq!(
        invalid(stack_of(&[&api.id, &api.id])),
        ErrorCode::InvalidInput
    );
    let unknown = uuid::Uuid::new_v4().to_string();
    assert_eq!(invalid(stack_of(&[&unknown])), ErrorCode::NotFound);
    let mut stack = stack_of(&[&api.id]);
    stack.name = "  ".into();
    assert_eq!(invalid(stack), ErrorCode::InvalidInput);
    let mut stack = stack_of(&[&api.id]);
    stack.members[0].timeout_sec = 0;
    assert_eq!(invalid(stack), ErrorCode::InvalidInput);
    let mut stack = stack_of(&[&api.id]);
    stack.id = "not-an-id".into();
    assert_eq!(invalid(stack), ErrorCode::InvalidInput);

    let stack = stack_of(&[&api.id, &web.id]);
    let saved = store.save_stack(stack.clone()).unwrap();
    assert_eq!(saved[0].name, "API and web");
    let reopened = ProjectStore::open(file.clone()).unwrap();
    assert_eq!(reopened.stacks, saved);

    store.remove(&api.id).unwrap();
    assert_eq!(store.stacks[0].members.len(), 1);
    assert_eq!(store.stacks[0].members[0].project_id, web.id);
    let reopened = ProjectStore::open(file.clone()).unwrap();
    assert_eq!(reopened.stacks[0].members.len(), 1);

    store.remove_stack(&stack.id).unwrap();
    assert!(ProjectStore::open(file).unwrap().stacks.is_empty());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_stack_member_whose_project_is_gone_is_dropped_on_load() {
    let mut value = fixture(5);
    let unknown = uuid::Uuid::new_v4().to_string();
    value["stacks"][0]["members"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({ "projectId": unknown, "waitFor": "ready", "timeoutSec": 5 }));
    let loaded = load(&serde_json::to_vec(&value).unwrap()).unwrap();
    assert_eq!(loaded.stacks[0].members.len(), 1);
    assert_eq!(loaded.stacks[0].members[0].project_id, FIXTURE_ID);
    // A bad waitFor is the user's to repair, like any other bad field.
    value["stacks"][0]["members"][0]["waitFor"] = serde_json::json!("delay:0");
    let error = load(&serde_json::to_vec(&value).unwrap())
        .err()
        .expect("refused");
    assert!(error.message.contains("has been preserved"));
}
