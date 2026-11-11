//! Terminal smarts the front end asks for: file links, the Git branch of a tab
//! and freeing a port.
use super::AppState;
use crate::{
    error::{AppError, AppResult},
    free_port::{self, Machine, PortRow, StopPlan},
    git_info::{self, BranchInfo, DirtyCache},
    links::{self, Editor},
    platform,
};
use serde::Serialize;
use std::{collections::HashMap, sync::LazyLock};

static DIRTY: LazyLock<DirtyCache> = LazyLock::new(DirtyCache::default);

/// A file link that exists, with the location in it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileLink {
    pub path: String,
}

impl AppState {
    /// The file `reference` names, if it exists on a local drive.
    pub fn check_file_link(&self, reference: &str, cwd: Option<&str>) -> Option<FileLink> {
        links::resolve(reference, cwd).map(|path| FileLink {
            path: path.to_string_lossy().into_owned(),
        })
    }

    /// Opens a file link the way the "Open files with" setting says.
    pub fn open_file_link(
        &self,
        reference: &str,
        cwd: Option<&str>,
        line: Option<u32>,
        col: Option<u32>,
    ) -> AppResult<()> {
        let path = links::resolve(reference, cwd)
            .ok_or_else(|| AppError::not_found("That file does not exist."))?;
        let settings = self.get_settings();
        let editor = match settings.open_files_with.as_str() {
            "custom" => Editor::Custom(&settings.editor_command),
            "system" => Editor::System,
            _ => Editor::Vscode,
        };
        links::open(&path, line, col, editor)
    }

    /// The Git branch of a session's folder; `None` for no repository, or when
    /// the setting is off.
    pub fn git_branch(&self, directory: &str, with_dirty: bool) -> Option<BranchInfo> {
        if !self.get_settings().show_git_branch {
            return None;
        }
        git_info::info(directory, with_dirty, &DIRTY, git_info::dirty)
    }

    /// Session id and project id for every process of a live session.
    fn port_owners(&self) -> HashMap<u32, (String, Option<String>)> {
        let mut owners = HashMap::new();
        for session in self.engine.list() {
            let Some(tree) = self.engine.tree_usage(&session.id) else {
                continue;
            };
            for pid in tree.pids {
                owners.insert(pid, (session.id.clone(), session.project_id.clone()));
            }
        }
        owners
    }

    /// Every listening TCP port with its process, owner and whether it may be stopped.
    pub fn list_ports(&self) -> AppResult<Vec<PortRow>> {
        let listeners = platform::ports()
            .listening()
            .map_err(|_| AppError::io("The list of open ports could not be read."))?;
        let table = free_port::current_table();
        let own_exe = free_port::own_exe_name();
        let machine = Machine {
            table: &table,
            own_pid: std::process::id(),
            own_exe: &own_exe,
        };
        let owners = self.port_owners();
        Ok(free_port::rows(
            &listeners,
            &machine,
            |pid| owners.get(&pid).cloned(),
            platform::process_probe,
        ))
    }

    /// What stopping `pid` would do, for the confirmation.
    pub fn plan_stop_port(&self, pid: u32) -> StopPlan {
        let table = free_port::current_table();
        let own_exe = free_port::own_exe_name();
        let machine = Machine {
            table: &table,
            own_pid: std::process::id(),
            own_exe: &own_exe,
        };
        free_port::plan(pid, &machine, platform::process_probe(pid))
    }

    /// Stops the process that listens on `port`, with its children.
    pub fn stop_port_process(&self, pid: u32, port: u16) -> AppResult<()> {
        let listeners = platform::ports()
            .listening()
            .map_err(|_| AppError::io("The list of open ports could not be read."))?;
        let table = free_port::current_table();
        let own_exe = free_port::own_exe_name();
        let machine = Machine {
            table: &table,
            own_pid: std::process::id(),
            own_exe: &own_exe,
        };
        free_port::stop(
            pid,
            port,
            &listeners,
            &machine,
            platform::process_probe(pid),
            platform::kill_tree,
        )?;
        tracing::info!(pid, port, "process stopped to free a port");
        Ok(())
    }
}
