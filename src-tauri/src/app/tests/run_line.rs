use super::*;
use crate::{app::run_line::LineTarget, saved_commands::SavedCommand};

fn saved(name: &str, line: &str, project_id: Option<String>) -> SavedCommand {
    SavedCommand {
        id: String::new(),
        name: name.into(),
        command: line.into(),
        project_id,
    }
}

fn in_project(id: &str) -> LineTarget {
    LineTarget {
        project_id: Some(id.into()),
        beside: None,
    }
}

fn shows(state: &AppState, id: &str, text: &str) -> bool {
    let until = std::time::Instant::now() + Duration::from_secs(60);
    while std::time::Instant::now() < until {
        let output = state.get_output(id).unwrap();
        if String::from_utf8_lossy(&output[8..]).contains(text) {
            return true;
        }
        thread::sleep(Duration::from_millis(100));
    }
    false
}

fn becomes_ready(state: &AppState, id: &str) -> bool {
    let until = std::time::Instant::now() + Duration::from_secs(60);
    while std::time::Instant::now() < until {
        if state.engine.ready_for_command(id).unwrap() {
            return true;
        }
        thread::sleep(Duration::from_millis(100));
    }
    false
}

#[test]
fn a_saved_command_needs_its_project_and_outlives_it() {
    let f = fixture();
    let s = &f.state;
    let project = f.project("echo hi");
    assert_eq!(
        code(s.save_command(saved("Test", "npm test", Some(project.id.clone())))),
        ErrorCode::NotFound
    );
    s.save_project(project.clone()).unwrap();
    s.save_command(saved("Test", "npm test", Some(project.id.clone())))
        .unwrap();
    s.remove_project(&project.id).unwrap();
    let all = s.list_saved_commands().unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].project_id, None);
}

#[test]
fn a_projects_line_runs_in_its_folder_with_plain_variables_and_reuses_its_tab() {
    let f = fixture();
    let s = &f.state;
    let mut project = f.project("echo hi");
    project.shell = Shell::Cmd;
    project.env = vec![EnvVar {
        name: "OLUZA_LINE".into(),
        value: Some("plain".into()),
        ..EnvVar::default()
    }];
    s.save_project(project.clone()).unwrap();
    let line = "echo [%OLUZA_LINE%] %CD%";
    let first = s
        .run_line_in_tab(&in_project(&project.id), "Show", line)
        .unwrap();
    assert_eq!(first.name, "Show");
    assert_eq!(first.project_id, None, "a tab, not the project's run");
    assert!(shows(s, &first.id, "[plain]"));
    assert!(becomes_ready(s, &first.id));
    let again = s
        .run_line_in_tab(&in_project(&project.id), "Show", "echo second-%OLUZA_LINE%")
        .unwrap();
    assert_eq!(again.id, first.id);
    assert!(shows(s, &first.id, "second-plain"));
    let other = s
        .run_line_in_tab(&in_project(&project.id), "Other", "echo x")
        .unwrap();
    assert_ne!(other.id, first.id);
}

#[test]
fn a_line_is_refused_where_it_would_not_run_alone() {
    let f = fixture();
    let s = &f.state;
    let tab = s.create_session(Shell::Cmd, "user", None).unwrap();
    assert!(becomes_ready(s, &tab.id));
    assert_eq!(
        code(s.run_line_here(&tab.id, "echo a\r\necho b")),
        ErrorCode::InvalidInput
    );
    s.write_terminal(&tab.id, "ec").unwrap();
    assert!(!s.run_line_here(&tab.id, "echo a").unwrap());
    assert_eq!(
        code(s.run_line_here("missing", "echo a")),
        ErrorCode::NotFound
    );
    assert_eq!(
        code(s.run_line_in_tab(
            &in_project(&uuid::Uuid::new_v4().to_string()),
            "x",
            "echo a"
        )),
        ErrorCode::NotFound
    );
}

#[test]
fn a_line_beside_a_tab_takes_its_shell_and_folder() {
    let f = fixture();
    let s = &f.state;
    let folder = f.root.join("project").to_string_lossy().into_owned();
    let tab = s
        .create_session(Shell::Cmd, "user", Some(folder.clone()))
        .unwrap();
    let target = LineTarget {
        project_id: None,
        beside: Some(tab.id),
    };
    let next = s.run_line_in_tab(&target, "", "echo beside-ok").unwrap();
    assert_eq!(next.shell, Shell::Cmd);
    assert_eq!(next.directory, folder);
    assert!(shows(s, &next.id, "beside-ok"));
}
