//! What the MCP tools read from the app. Nothing here filters: the tools hide
//! administrator sessions and mask secrets (see `mcp::tools`).
use super::AppState;
use crate::{
    engine::Block,
    mcp::tools::{PortView, ProjectView, SessionView, Source},
    models::Permission,
    secrets,
};
use std::sync::Weak;

pub(super) struct McpSource(pub Weak<AppState>);

impl Source for McpSource {
    fn sessions(&self) -> Vec<SessionView> {
        let Some(app) = self.0.upgrade() else {
            return Vec::new();
        };
        app.engine
            .list()
            .into_iter()
            .map(|info| {
                let (idle, attention) = app.engine.activity(&info.id).unwrap_or((false, false));
                // Only the user's own local sessions may be shown, so only they
                // are probed; an SSH session's folder is on the remote machine.
                let branch = (info.permission == Permission::User && !info.shell.is_ssh())
                    .then(|| {
                        let folder = info.cwd.as_deref().unwrap_or(&info.directory);
                        app.git_branch(folder, false).map(|b| b.branch)
                    })
                    .flatten();
                SessionView {
                    info,
                    idle,
                    attention,
                    branch,
                }
            })
            .collect()
    }

    fn output_tail(&self, id: &str, bytes: usize) -> Option<Vec<u8>> {
        let app = self.0.upgrade()?;
        app.engine.output_tail(id, bytes).ok().map(|(_, tail)| tail)
    }

    fn block(&self, id: &str, failed: bool) -> Option<Block> {
        self.0.upgrade()?.engine.block(id, failed).ok().flatten()
    }

    fn projects(&self) -> Vec<ProjectView> {
        let Some(app) = self.0.upgrade() else {
            return Vec::new();
        };
        let projects = app.store.lock().projects.clone();
        projects
            .into_iter()
            .map(|project| {
                let session = app
                    .sessions_of(&project.id)
                    .into_iter()
                    .max_by_key(|s| s.started_at);
                ProjectView {
                    id: project.id,
                    name: project.name,
                    directory: project.directory,
                    session,
                }
            })
            .collect()
    }

    fn ports(&self) -> Result<Vec<PortView>, String> {
        let app = self.0.upgrade().ok_or("OLUZA Shell is closing.")?;
        let rows = app.list_ports().map_err(|e| e.message)?;
        Ok(rows
            .into_iter()
            .map(|row| PortView {
                port: row.port,
                process: row.process,
                session_id: row.session_id,
                project_id: row.project_id,
            })
            .collect())
    }

    fn secrets(&self) -> Vec<String> {
        let Some(app) = self.0.upgrade() else {
            return Vec::new();
        };
        let projects = app.store.lock().projects.clone();
        projects
            .iter()
            .flat_map(|project| {
                project
                    .env
                    .iter()
                    .filter(|variable| variable.secret)
                    .filter_map(|variable| {
                        secrets::load(&project.id, &variable.name).ok().flatten()
                    })
            })
            .collect()
    }

    fn read_ssh(&self) -> bool {
        self.0
            .upgrade()
            .is_some_and(|app| app.get_settings().mcp_read_ssh)
    }
}
