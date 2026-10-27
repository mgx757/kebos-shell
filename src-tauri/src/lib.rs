#[cfg(windows)]
mod admin;
mod engine;
#[cfg(windows)]
mod job;
mod models;
mod monitor;
mod security;
mod storage;

use engine::{Engine, EngineEvent};
use models::{AppInfo, Bootstrap, OutputSnapshot, Project, ResourceSnapshot, SessionInfo, Shell};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};
use storage::ProjectStore;
use tauri::{Emitter, Manager, State};

struct AppState {
    engine: Arc<Engine>,
    store: Mutex<ProjectStore>,
    resources: Arc<Mutex<ResourceSnapshot>>,
    project_ops: Mutex<()>,
    home: String,
}

#[tauri::command]
fn bootstrap(state: State<'_, AppState>) -> Bootstrap {
    let store = state.store.lock().unwrap();
    Bootstrap {
        info: AppInfo {
            version: env!("CARGO_PKG_VERSION").into(),
            storage_path: store.path.to_string_lossy().into(),
            home_directory: state.home.clone(),
            elevated: security::is_elevated(),
            platform: "Windows / ConPTY".into(),
            storage_error: store.load_error.clone(),
        },
        projects: store.projects.clone(),
        sessions: state.engine.list(),
        resources: state.resources.lock().unwrap().clone(),
    }
}

#[tauri::command]
async fn create_session(
    state: State<'_, AppState>,
    shell: Shell,
    permission: String,
    directory: Option<String>,
) -> Result<SessionInfo, String> {
    security::check_permission(&permission)?;
    if permission == "administrator" {
        #[cfg(windows)]
        {
            let engine = state.engine.clone();
            let directory = directory.unwrap_or_else(|| state.home.clone());
            return tauri::async_runtime::spawn_blocking(move || {
                engine.spawn_elevated(shell, &directory)
            })
            .await
            .map_err(|e| e.to_string())?;
        }
        #[cfg(not(windows))]
        return Err("Administrator sessions require Windows.".into());
    }
    state.engine.spawn(
        shell,
        directory.as_deref().unwrap_or(&state.home),
        None,
        None,
        None,
    )
}

#[tauri::command]
async fn close_session(state: State<'_, AppState>, id: String) -> Result<(), String> {
    if state
        .engine
        .list()
        .iter()
        .any(|s| s.id == id && s.project_id.is_some())
    {
        return Err("Use project controls to stop a project.".into());
    }
    state.engine.close(&id)
}

#[tauri::command]
async fn write_terminal(
    state: State<'_, AppState>,
    id: String,
    data: String,
) -> Result<(), String> {
    state.engine.write(&id, &data)
}

#[tauri::command]
async fn resize_terminal(
    state: State<'_, AppState>,
    id: String,
    cols: u16,
    rows: u16,
) -> Result<(), String> {
    state.engine.resize(&id, cols, rows)
}

#[tauri::command]
fn get_output(state: State<'_, AppState>, id: String) -> Result<OutputSnapshot, String> {
    state.engine.output(&id)
}

#[tauri::command]
async fn save_project(
    state: State<'_, AppState>,
    project: Project,
) -> Result<Vec<Project>, String> {
    let _operation = state.project_ops.lock().unwrap();
    if state
        .engine
        .list()
        .iter()
        .any(|s| s.project_id.as_deref() == Some(&project.id) && s.status == "running")
    {
        return Err("Stop the project before editing its launch settings.".into());
    }
    state.store.lock().unwrap().save(project)
}

#[tauri::command]
async fn remove_project(state: State<'_, AppState>, id: String) -> Result<Vec<Project>, String> {
    let _operation = state.project_ops.lock().unwrap();
    let sessions: Vec<_> = state
        .engine
        .list()
        .into_iter()
        .filter(|s| s.project_id.as_deref() == Some(&id))
        .collect();
    if sessions.iter().any(|s| s.status == "running") {
        return Err("Stop the project before removing it.".into());
    }
    let projects = state.store.lock().unwrap().remove(&id)?;
    for session in sessions {
        let _ = state.engine.close(&session.id);
    }
    Ok(projects)
}

fn start_project_inner(state: &AppState, id: &str) -> Result<SessionInfo, String> {
    let project = state
        .store
        .lock()
        .unwrap()
        .projects
        .iter()
        .find(|p| p.id == id)
        .cloned()
        .ok_or("Project not found.")?;
    storage::validate_project(&project)?;
    let old: Vec<_> = state
        .engine
        .list()
        .into_iter()
        .filter(|s| s.project_id.as_deref() == Some(id))
        .collect();
    if old.iter().any(|s| s.status == "running") {
        return Err("This project is already running.".into());
    }
    // Spawn before removing the previous run so failed launches preserve its logs.
    let session = state.engine.spawn(
        project.shell,
        &project.directory,
        Some(&project.command),
        Some(project.id),
        Some(project.name),
    )?;
    for previous in old {
        let _ = state.engine.close(&previous.id);
    }
    Ok(session)
}

#[tauri::command]
async fn start_project(state: State<'_, AppState>, id: String) -> Result<SessionInfo, String> {
    let _operation = state.project_ops.lock().unwrap();
    start_project_inner(&state, &id)
}

#[tauri::command]
async fn stop_project(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let _operation = state.project_ops.lock().unwrap();
    let session = state
        .engine
        .list()
        .into_iter()
        .find(|s| s.project_id.as_deref() == Some(&id) && s.status == "running");
    if let Some(session) = session {
        state.engine.stop(&session.id)?;
    }
    Ok(())
}

#[tauri::command]
async fn restart_project(state: State<'_, AppState>, id: String) -> Result<SessionInfo, String> {
    let _operation = state.project_ops.lock().unwrap();
    let old: Vec<_> = state
        .engine
        .list()
        .into_iter()
        .filter(|s| s.project_id.as_deref() == Some(&id))
        .collect();
    for previous in old {
        state.engine.close(&previous.id)?;
    }
    start_project_inner(&state, &id)
}

pub fn run() {
    #[cfg(windows)]
    if let Some(code) = admin::run_if_requested() {
        std::process::exit(code);
    }
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let handle = app.handle().clone();
            let engine = Engine::new(Arc::new(move |event| match event {
                EngineEvent::Output(output) => {
                    let _ = handle.emit_to("main", "terminal-output", output);
                }
                EngineEvent::Changed(session) => {
                    let _ = handle.emit_to("main", "session-changed", session);
                }
            }));
            let data = app.path().app_data_dir()?;
            #[cfg(debug_assertions)]
            let data = std::env::var_os("OLUZA_SHELL_TEST_DATA_DIR")
                .map(PathBuf::from)
                .unwrap_or(data);
            let store =
                ProjectStore::open(data.join("projects.json")).map_err(std::io::Error::other)?;
            let resources = Arc::new(Mutex::new(ResourceSnapshot::default()));
            let handle = app.handle().clone();
            monitor::start(&engine, resources.clone(), move |snapshot| {
                let _ = handle.emit_to("main", "resources", snapshot);
            });
            let home = std::env::var_os("USERPROFILE")
                .map(PathBuf::from)
                .filter(|p| p.is_dir())
                .unwrap_or(std::env::current_dir()?);
            app.manage(AppState {
                engine,
                store: Mutex::new(store),
                resources,
                project_ops: Mutex::new(()),
                home: home.to_string_lossy().into(),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            bootstrap,
            create_session,
            close_session,
            write_terminal,
            resize_terminal,
            get_output,
            save_project,
            remove_project,
            start_project,
            stop_project,
            restart_project
        ])
        .build(tauri::generate_context!())
        .expect("Unable to launch OLUZA Shell");
    app.run(|app, event| {
        if matches!(event, tauri::RunEvent::Exit) {
            app.state::<AppState>().engine.shutdown();
        }
    });
}
