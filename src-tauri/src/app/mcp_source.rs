//! What the MCP tools read from the app, and the actions they may take once
//! the user approves. Nothing here filters or asks: the tools hide
//! administrator sessions, mask secrets and ask first (see `mcp::tools`).
use super::AppState;
use crate::{
    engine::Block,
    free_port,
    mcp::{
        approval::{Decision, Prompt, Request, Show},
        audit::Entry,
        tools::{Holder, PortView, ProjectView, SessionView, Source},
    },
    models::Permission,
    platform, secrets,
    settings::Settings,
};
use std::{collections::BTreeSet, sync::Weak};

impl AppState {
    /// Where approval requests go: the window, and a notification.
    pub fn attach_mcp_prompt(&self, show: Show) {
        self.mcp_approvals.attach(show);
    }

    /// The approval on screen, for a window that loads while one is open.
    pub fn mcp_pending(&self) -> Option<Prompt> {
        self.mcp_approvals.current()
    }

    /// The user's answer: deny, allow once, for 10 minutes, or always (that
    /// command in that folder, kept in the settings). False when that request
    /// is no longer open.
    pub fn mcp_answer(&self, id: u64, allow: bool, remember: Option<&str>) -> bool {
        use crate::mcp::approval::Remember;
        let remember = match remember {
            Some("tenMinutes") => Remember::TenMinutes,
            Some("always") => Remember::Always,
            _ => Remember::Once,
        };
        let (open, rule) = self.mcp_approvals.answer_remembering(id, allow, remember);
        if let Some(rule) = rule {
            let mut settings = self.get_settings();
            if !settings.mcp_rules.contains(&rule)
                && settings.mcp_rules.len() < crate::settings::MAX_MCP_RULES
            {
                settings.mcp_rules.push(rule);
                if let Err(error) = self.save_settings(settings) {
                    tracing::warn!(
                        "could not keep the always-allowed command: {}",
                        error.message
                    );
                }
            }
        }
        open
    }

    /// Leaves an agent's own question to its tab. False when it is no longer open.
    pub fn agent_question_to_tab(&self, id: u64) -> bool {
        self.mcp_approvals.hand_back(id)
    }

    /// The last calls, newest first.
    pub fn mcp_recent(&self) -> Vec<Entry> {
        self.mcp_audit.recent()
    }

    /// Ends every agent's connection and denies what they wait for.
    pub fn mcp_disconnect(&self) {
        self.mcp.disconnect(pipe_wanted(&self.get_settings()));
        tracing::info!("agents disconnected");
    }
}

/// The pipe exists for the MCP tools, for the agents' own questions, or both.
pub(super) fn pipe_wanted(settings: &Settings) -> bool {
    settings.mcp_enabled || settings.agent_questions
}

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
                    command: project.command,
                    variables: project.env.len(),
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

    fn elevated(&self) -> bool {
        crate::security::is_elevated()
    }

    fn read_ssh(&self) -> bool {
        self.0
            .upgrade()
            .is_some_and(|app| app.get_settings().mcp_read_ssh)
    }

    fn actions_allowed(&self) -> bool {
        self.0.upgrade().is_some_and(|app| {
            let settings = app.get_settings();
            settings.mcp_enabled && settings.mcp_actions
        })
    }

    fn tools_allowed(&self) -> bool {
        self.0
            .upgrade()
            .is_some_and(|app| app.get_settings().mcp_enabled)
    }

    fn questions_allowed(&self) -> bool {
        self.0
            .upgrade()
            .is_some_and(|app| app.get_settings().agent_questions)
            && !self.elevated()
    }

    fn board_tab(&self, pid: u32) -> Option<(String, String)> {
        self.0.upgrade()?.board_tab(pid)
    }

    fn tab_of(&self, pid: u32) -> Option<String> {
        let app = self.0.upgrade()?;
        app.engine.list().into_iter().find_map(|session| {
            let tree = app.engine.tree_usage(&session.id)?;
            tree.pids.contains(&pid).then_some(session.name)
        })
    }

    fn ask(&self, request: Request) -> Decision {
        // Not while holding the app: the user may take a minute.
        let Some(approvals) = self.0.upgrade().map(|app| app.mcp_approvals.clone()) else {
            return Decision::Cancelled;
        };
        approvals.ask(request)
    }

    fn ready_for_command(&self, id: &str) -> bool {
        self.0
            .upgrade()
            .is_some_and(|app| app.engine.ready_for_command(id).unwrap_or(false))
    }

    fn inner_programs(&self, id: &str) -> Option<Vec<String>> {
        let app = self.0.upgrade()?;
        let shell = app.engine.list().into_iter().find(|s| s.id == id)?.pid?;
        let table = platform::process_table();
        // A shell that is gone from the table can't be checked.
        table.iter().any(|e| e.pid == shell).then_some(())?;
        Some(crate::mcp::tools::programs_inside(&table, shell))
    }

    fn write_command(&self, id: &str, line: &str) -> Result<(), String> {
        let app = self.0.upgrade().ok_or("OLUZA Shell is closing.")?;
        // The line and Enter in one write, exactly like block Rerun.
        app.engine
            .write(
                id,
                &format!(
                    "{line}
"
                ),
            )
            .map_err(|e| e.message)
    }

    fn start_project(&self, id: &str) -> Result<(), String> {
        let app = self.0.upgrade().ok_or("OLUZA Shell is closing.")?;
        app.start_project(id).map(|_| ()).map_err(|e| e.message)
    }

    fn stop_project(&self, id: &str) -> Result<(), String> {
        let app = self.0.upgrade().ok_or("OLUZA Shell is closing.")?;
        app.stop_project(id).map_err(|e| e.message)
    }

    fn port_holders(&self, port: u16) -> Result<Vec<Holder>, String> {
        let app = self.0.upgrade().ok_or("OLUZA Shell is closing.")?;
        let pids: BTreeSet<u32> = platform::ports()
            .listening()
            .map_err(|_| "The list of open ports could not be read.".to_string())?
            .into_iter()
            .filter(|l| l.port == port)
            .map(|l| l.pid)
            .collect();
        Ok(pids
            .into_iter()
            .map(|pid| {
                let plan = app.plan_stop_port(pid);
                Holder {
                    pid,
                    process: plan.process,
                    children: plan.children.len(),
                    refusal: plan.refusal.map(|r| free_port::refusal_text(r).to_owned()),
                }
            })
            .collect())
    }

    fn stop_port_holder(&self, pid: u32, port: u16) -> Result<(), String> {
        let app = self.0.upgrade().ok_or("OLUZA Shell is closing.")?;
        app.stop_port_process(pid, port).map_err(|e| e.message)
    }
}
