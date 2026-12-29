//! Tauri commands and app start-up. The work behind each command is in `app.rs`.
//!
//! Lock order: a project's own lock (`AppState::project_lock`) first, then the
//! project store, then engine internals (the process map, then a session's
//! fields). Never take a project lock while holding a store or engine lock.
//! No lock guard is ever held across an `.await`: every command that can block
//! runs its whole body on the blocking thread pool through [`blocking`].
#![deny(clippy::unwrap_used, clippy::expect_used)]

#[cfg(windows)]
mod admin;
mod agent_copies;
mod agent_tasks;
mod agents;
mod alerts;
mod app;
mod detect;
mod diagnostics;
mod engine;
mod envfile;
mod error;
mod free_port;
mod git_changes;
mod git_checkpoints;
mod git_info;
mod gpu;
mod health;
mod history;
mod i18n;
mod links;
mod logs;
mod mcp;
mod mcp_setup;
mod models;
mod monitor;
mod output_export;
#[cfg(windows)]
mod pinned;
mod platform;
mod ports;
mod project_tasks;
#[cfg(test)]
mod proptest_support;
// Public so the protocol, which nothing uses until the listener exists, isn't dead code.
pub mod remote;
mod restart;
mod saved_commands;
mod scrollback;
mod secrets;
mod security;
mod server;
mod session_layout;
mod settings;
mod sftp;
mod shell_detect;
mod ssh;
mod ssh_trust;
mod storage;
mod threads;
mod toast;
mod updates;

use app::AppState;
use engine::EngineEvent;
use error::{AppError, AppResult};
use logs::{LogContents, RunLogInfo};
use models::{AttachedOutput, Bootstrap, Project, SessionInfo, Shell, Stack, StackStatus};
use settings::Settings;
use std::{path::PathBuf, sync::Arc};
use tauri::{
    ipc::{Channel, InvokeResponseBody, Response},
    AppHandle, Emitter, Manager, State,
};
use updates::{UpdateInfo, Updates};

type AppHandleState<'a> = State<'a, Arc<AppState>>;

/// Runs a command body that can block (stopping or starting processes, UAC,
/// disk access) on the blocking pool, so the async runtime is never held up.
/// Errors are logged with the command name before they reach the frontend.
async fn blocking<T: Send + 'static>(
    command: &'static str,
    state: AppHandleState<'_>,
    work: impl FnOnce(&AppState) -> AppResult<T> + Send + 'static,
) -> AppResult<T> {
    let state = state.inner().clone();
    let result = tauri::async_runtime::spawn_blocking(move || work(&state))
        .await
        .map_err(|e| AppError::io(e.to_string()))
        .and_then(|result| result);
    error::reported(command, result)
}

/// The agent action waiting for the user, if any. On the blocking pool, never
/// the main thread, which the approvals may be waiting for.
#[tauri::command]
async fn mcp_pending_approval(
    state: AppHandleState<'_>,
) -> AppResult<Option<mcp::approval::Prompt>> {
    blocking("mcp_pending_approval", state, |s| {
        #[cfg(windows)]
        return Ok(s.mcp_pending());
        #[cfg(not(windows))]
        {
            let _ = s;
            Ok(None)
        }
    })
    .await
}

/// "Deny", or allow once, for 10 minutes (`remember: "tenMinutes"`) or
/// always (`"always"`). False when the request already timed out. On the
/// blocking pool, never the main thread, which the approvals may be waiting for.
#[tauri::command]
async fn answer_mcp_approval(
    state: AppHandleState<'_>,
    id: u64,
    allow: bool,
    remember: Option<String>,
) -> AppResult<bool> {
    blocking("answer_mcp_approval", state, move |s| {
        #[cfg(windows)]
        return Ok(s.mcp_answer(id, allow, remember.as_deref()));
        #[cfg(not(windows))]
        {
            let _ = (s, id, allow, remember);
            Ok(false)
        }
    })
    .await
}

#[tauri::command]
fn phone_status(state: AppHandleState<'_>) -> remote::phone::Status {
    state.phone.status()
}

#[tauri::command]
async fn phone_open_pairing(state: AppHandleState<'_>) -> AppResult<remote::phone::Invite> {
    blocking("phone_open_pairing", state, |s| {
        s.phone.open_pairing().map_err(AppError::invalid)
    })
    .await
}

#[tauri::command]
fn phone_close_pairing(state: AppHandleState<'_>) {
    state.phone.close_pairing();
}

#[tauri::command]
async fn phone_allow(state: AppHandleState<'_>) -> AppResult<()> {
    blocking("phone_allow", state, |s| {
        s.phone.allow().map_err(AppError::invalid)
    })
    .await
}

#[tauri::command]
fn phone_deny(state: AppHandleState<'_>) {
    state.phone.deny();
}

#[tauri::command]
async fn phone_set_terminal_view(
    state: AppHandleState<'_>,
    id: String,
    allowed: bool,
) -> AppResult<bool> {
    blocking("phone_set_terminal_view", state, move |s| {
        s.phone
            .set_terminal_view(&id, allowed)
            .map_err(AppError::io)
    })
    .await
}

#[tauri::command]
async fn phone_set_terminal_write(
    state: AppHandleState<'_>,
    id: String,
    allowed: bool,
) -> AppResult<bool> {
    blocking("phone_set_terminal_write", state, move |s| {
        s.phone
            .set_terminal_write(&id, allowed)
            .map_err(AppError::io)
    })
    .await
}

#[tauri::command]
async fn phone_set_actions(
    state: AppHandleState<'_>,
    id: String,
    allowed: bool,
) -> AppResult<bool> {
    blocking("phone_set_actions", state, move |s| {
        s.phone.set_actions(&id, allowed).map_err(AppError::io)
    })
    .await
}

#[tauri::command]
async fn phone_set_approvals(
    state: AppHandleState<'_>,
    id: String,
    allowed: bool,
) -> AppResult<bool> {
    blocking("phone_set_approvals", state, move |s| {
        s.phone.set_approvals(&id, allowed).map_err(AppError::io)
    })
    .await
}

#[tauri::command]
async fn phone_set_terminal_create(
    state: AppHandleState<'_>,
    id: String,
    allowed: bool,
) -> AppResult<bool> {
    blocking("phone_set_terminal_create", state, move |s| {
        s.phone
            .set_terminal_create(&id, allowed)
            .map_err(AppError::io)
    })
    .await
}

#[tauri::command]
async fn phone_revoke(state: AppHandleState<'_>, id: String) -> AppResult<bool> {
    blocking("phone_revoke", state, move |s| {
        s.phone.revoke(&id).map_err(AppError::io)
    })
    .await
}

/// Leaves an agent's own question to its tab.
#[tauri::command]
async fn agent_question_to_tab(state: AppHandleState<'_>, id: u64) -> AppResult<bool> {
    blocking("agent_question_to_tab", state, move |s| {
        #[cfg(windows)]
        return Ok(s.agent_question_to_tab(id));
        #[cfg(not(windows))]
        {
            let _ = (s, id);
            Ok(false)
        }
    })
    .await
}

#[tauri::command]
fn mcp_recent_calls(state: AppHandleState<'_>) -> Vec<mcp::audit::Entry> {
    #[cfg(windows)]
    return state.mcp_recent();
    #[cfg(not(windows))]
    {
        let _ = state;
        Vec::new()
    }
}

#[tauri::command]
async fn disconnect_mcp_agents(state: AppHandleState<'_>) -> AppResult<()> {
    blocking("disconnect_mcp_agents", state, |s| {
        #[cfg(windows)]
        s.mcp_disconnect();
        #[cfg(not(windows))]
        let _ = s;
        Ok(())
    })
    .await
}

/// This program's path, for the agents' setup commands.
#[tauri::command]
fn mcp_bridge_path() -> AppResult<String> {
    std::env::current_exe()
        .map(|path| path.to_string_lossy().into_owned())
        .map_err(|_| AppError::io("The path of OLUZA Shell could not be read."))
}

/// Connects Claude Code or Codex to OLUZA Shell's MCP bridge; what was done.
#[tauri::command]
async fn mcp_connect_agent(state: AppHandleState<'_>, agent: String) -> AppResult<String> {
    blocking("mcp_connect_agent", state, move |_| {
        let exe = mcp_bridge_path()?;
        mcp_setup::connect(&agent, &exe, security::is_elevated())
    })
    .await
}

/// A folder on an SSH host; the home folder for an empty path.
#[tauri::command]
async fn sftp_list(
    state: AppHandleState<'_>,
    id: String,
    path: String,
) -> AppResult<sftp::Listing> {
    blocking("sftp_list", state, move |s| {
        sftp::list(&s.host(&id)?, &path)
    })
    .await
}

/// Which of `names` a folder of an SSH host already has, before an upload.
#[tauri::command]
async fn sftp_existing(
    state: AppHandleState<'_>,
    id: String,
    folder: String,
    names: Vec<String>,
) -> AppResult<Vec<String>> {
    blocking("sftp_existing", state, move |s| {
        sftp::existing(&s.host(&id)?, &folder, &names)
    })
    .await
}

/// Copies a file of an SSH host to `local`, a path the user chose.
#[tauri::command]
async fn sftp_download(
    state: AppHandleState<'_>,
    id: String,
    remote: String,
    local: String,
) -> AppResult<()> {
    blocking("sftp_download", state, move |s| {
        sftp::download(&s.host(&id)?, &remote, std::path::Path::new(&local))
    })
    .await
}

/// Copies a local file into a folder of an SSH host.
#[tauri::command]
async fn sftp_upload(
    state: AppHandleState<'_>,
    id: String,
    local: String,
    remote_folder: String,
) -> AppResult<()> {
    blocking("sftp_upload", state, move |s| {
        sftp::upload(&s.host(&id)?, std::path::Path::new(&local), &remote_folder)
    })
    .await
}

/// Starts the server page's live view, in place of the one before, and sends
/// what it reads to `channel` until `server_unwatch` with the returned number.
#[tauri::command]
async fn server_watch(
    state: AppHandleState<'_>,
    id: String,
    live: server::Live,
    channel: Channel<server::Event>,
) -> AppResult<u64> {
    blocking("server_watch", state, move |s| {
        let host = s.host(&id)?;
        server::watch(&s.server_watches, &host, &live, move |event| {
            channel.send(event).is_ok()
        })
    })
    .await
}

#[tauri::command]
fn server_unwatch(state: AppHandleState<'_>, watch: u64) {
    state.server_watches.stop(watch);
}

/// A service or a container up close, with its newest log lines.
#[tauri::command]
async fn server_detail(
    state: AppHandleState<'_>,
    id: String,
    target: server::Target,
) -> AppResult<server::Detail> {
    blocking("server_detail", state, move |s| {
        server::detail(&s.host(&id)?, &target)
    })
    .await
}

#[tauri::command]
async fn server_services(
    state: AppHandleState<'_>,
    id: String,
) -> AppResult<server::Part<server::Service>> {
    blocking("server_services", state, move |s| {
        server::services(&s.host(&id)?)
    })
    .await
}

#[tauri::command]
async fn server_containers(
    state: AppHandleState<'_>,
    id: String,
) -> AppResult<server::Part<server::Container>> {
    blocking("server_containers", state, move |s| {
        server::containers(&s.host(&id)?)
    })
    .await
}

/// The busiest processes and the listening ports of a server.
#[tauri::command]
async fn server_activity(state: AppHandleState<'_>, id: String) -> AppResult<server::Activity> {
    blocking("server_activity", state, move |s| {
        server::activity(&s.host(&id)?)
    })
    .await
}

/// The command an action would run, for its confirmation.
#[tauri::command]
fn server_action_command(
    state: AppHandleState<'_>,
    id: String,
    target: server::Target,
    verb: server::Verb,
) -> AppResult<server::ActionCommand> {
    server::action_command(&state.host(&id)?, &target, verb)
}

/// Runs the action the user confirmed. Needs the host's control switch.
#[tauri::command]
async fn server_action(
    state: AppHandleState<'_>,
    id: String,
    target: server::Target,
    verb: server::Verb,
) -> AppResult<server::ActionResult> {
    blocking("server_action", state, move |s| {
        server::act(&s.host(&id)?, &target, verb)
    })
    .await
}

#[tauri::command]
async fn set_host_control(
    state: AppHandleState<'_>,
    id: String,
    on: bool,
) -> AppResult<Vec<ssh::Host>> {
    blocking("set_host_control", state, move |s| {
        s.set_host_control(&id, on)
    })
    .await
}

/// The host's key as `known_hosts` sees it, before the first connection.
#[tauri::command]
async fn ssh_check_host(state: AppHandleState<'_>, id: String) -> AppResult<ssh_trust::HostCheck> {
    blocking("ssh_check_host", state, move |s| {
        Ok(ssh_trust::check(&s.host(&id)?))
    })
    .await
}

/// Adds the host key the user trusted to `known_hosts`.
#[tauri::command]
async fn ssh_trust_host(
    state: AppHandleState<'_>,
    id: String,
    key_type: String,
    key: String,
) -> AppResult<()> {
    blocking("ssh_trust_host", state, move |s| {
        ssh_trust::trust(&s.host(&id)?, &key_type, &key)
    })
    .await
}

/// A new key pair for the host in `~/.ssh`; the private key's path.
#[tauri::command]
async fn ssh_generate_key(state: AppHandleState<'_>, id: String) -> AppResult<String> {
    blocking("ssh_generate_key", state, move |s| {
        ssh_trust::generate(&s.host(&id)?)
    })
    .await
}

/// The PowerShell line that installs a public key on the host.
#[tauri::command]
async fn ssh_install_key_command(
    state: AppHandleState<'_>,
    id: String,
    public_key_file: String,
) -> AppResult<String> {
    blocking("ssh_install_key_command", state, move |s| {
        ssh_trust::install_command(&s.host(&id)?, &public_key_file)
    })
    .await
}

#[tauri::command]
fn bootstrap(state: AppHandleState<'_>) -> Bootstrap {
    state.bootstrap()
}

#[tauri::command]
fn get_settings(state: AppHandleState<'_>) -> Settings {
    state.get_settings()
}

/// The language the interface is shown in, after a settings change.
#[tauri::command]
fn get_language() -> i18n::Lang {
    i18n::current()
}

#[tauri::command]
async fn save_settings(
    state: AppHandleState<'_>,
    control: State<'_, Arc<monitor::MonitorControl>>,
    settings: Settings,
) -> AppResult<Settings> {
    let saved = blocking("save_settings", state, move |s| s.save_settings(settings)).await?;
    control.set_system_wanted(saved.show_terminal_usage || saved.show_projects_usage);
    Ok(saved)
}

/// Looks for installed shells again (the new session menu does this when it opens).
#[tauri::command]
async fn refresh_shells(state: AppHandleState<'_>) -> AppResult<Vec<shell_detect::ShellEntry>> {
    blocking("refresh_shells", state, |s| Ok(s.engine.shells().refresh())).await
}

#[tauri::command]
async fn rename_session(
    state: AppHandleState<'_>,
    id: String,
    name: String,
) -> AppResult<SessionInfo> {
    blocking("rename_session", state, move |s| {
        s.rename_session(&id, &name)
    })
    .await
}

/// The tabs and panels changed. Saved a second later, with what they show then.
#[tauri::command]
fn update_session_layout(state: AppHandleState<'_>, layout: session_layout::Arrangement) {
    state.update_session_layout(layout);
}

/// The scripts and targets of a project's folder. Read-only.
#[tauri::command]
async fn list_project_tasks(
    state: AppHandleState<'_>,
    project_id: String,
) -> AppResult<Vec<project_tasks::TaskGroup>> {
    blocking("list_project_tasks", state, move |s| {
        s.list_project_tasks(&project_id)
    })
    .await
}

#[tauri::command]
fn list_saved_commands(state: AppHandleState<'_>) -> AppResult<Vec<saved_commands::SavedCommand>> {
    error::reported("list_saved_commands", state.list_saved_commands())
}

#[tauri::command]
async fn save_command(
    state: AppHandleState<'_>,
    command: saved_commands::SavedCommand,
) -> AppResult<Vec<saved_commands::SavedCommand>> {
    blocking("save_command", state, move |s| s.save_command(command)).await
}

#[tauri::command]
async fn remove_saved_command(
    state: AppHandleState<'_>,
    id: String,
) -> AppResult<Vec<saved_commands::SavedCommand>> {
    blocking("remove_saved_command", state, move |s| {
        s.remove_saved_command(&id)
    })
    .await
}

/// Runs a line at the empty prompt of a session; false when it has none.
#[tauri::command]
async fn run_line_here(
    state: AppHandleState<'_>,
    session: String,
    line: String,
) -> AppResult<bool> {
    blocking("run_line_here", state, move |s| {
        s.run_line_here(&session, &line)
    })
    .await
}

/// Runs a line in a tab of its own.
#[tauri::command]
async fn run_line_in_tab(
    state: AppHandleState<'_>,
    target: app::run_line::LineTarget,
    name: String,
    line: String,
) -> AppResult<SessionInfo> {
    blocking("run_line_in_tab", state, move |s| {
        s.run_line_in_tab(&target, &name, &line)
    })
    .await
}

#[tauri::command]
fn list_hosts(state: AppHandleState<'_>) -> Vec<ssh::Host> {
    state.list_hosts()
}

#[tauri::command]
async fn add_host(state: AppHandleState<'_>, host: ssh::HostInput) -> AppResult<Vec<ssh::Host>> {
    blocking("add_host", state, move |s| s.add_host(host)).await
}

#[tauri::command]
async fn update_host(state: AppHandleState<'_>, host: ssh::Host) -> AppResult<Vec<ssh::Host>> {
    blocking("update_host", state, move |s| s.update_host(host)).await
}

#[tauri::command]
async fn remove_host(state: AppHandleState<'_>, id: String) -> AppResult<Vec<ssh::Host>> {
    blocking("remove_host", state, move |s| s.remove_host(&id)).await
}

#[tauri::command]
async fn import_ssh_config(state: AppHandleState<'_>) -> AppResult<ssh::ConfigImport> {
    blocking("import_ssh_config", state, |s| s.import_ssh_config()).await
}

#[tauri::command]
async fn add_imported_hosts(
    state: AppHandleState<'_>,
    entries: Vec<ssh::ImportedHost>,
) -> AppResult<Vec<ssh::Host>> {
    blocking("add_imported_hosts", state, move |s| {
        s.add_imported_hosts(entries)
    })
    .await
}

#[tauri::command]
async fn host_public_key(state: AppHandleState<'_>, identity_file: String) -> AppResult<String> {
    blocking("host_public_key", state, move |s| {
        s.host_public_key(&identity_file)
    })
    .await
}

#[tauri::command]
async fn reconnect_session(state: AppHandleState<'_>, id: String) -> AppResult<SessionInfo> {
    blocking("reconnect_session", state, move |s| {
        s.reconnect_session(&id)
    })
    .await
}

#[tauri::command]
async fn restore_sessions(state: AppHandleState<'_>) -> AppResult<session_layout::RestoredLayout> {
    blocking("restore_sessions", state, |s| s.restore_sessions()).await
}

/// Deletes every tab's saved output now.
#[tauri::command]
async fn clear_saved_output(state: AppHandleState<'_>) -> AppResult<()> {
    blocking("clear_saved_output", state, |s| {
        s.clear_saved_output();
        Ok(())
    })
    .await
}

/// Writes a tab's output to the file chosen in the save dialog.
#[tauri::command]
async fn save_output(path: String, contents: String) -> AppResult<()> {
    tauri::async_runtime::spawn_blocking(move || output_export::save_output(&path, &contents))
        .await
        .map_err(|e| AppError::io(e.to_string()))
        .and_then(|result| result)
}

#[tauri::command]
async fn create_session(
    state: AppHandleState<'_>,
    shell: Shell,
    permission: String,
    directory: Option<String>,
) -> AppResult<SessionInfo> {
    blocking("create_session", state, move |s| {
        s.create_session(shell, &permission, directory)
    })
    .await
}

/// Keeps a session running after the window closes, or stops doing so.
#[tauri::command]
async fn pin_session(
    state: AppHandleState<'_>,
    id: String,
    pinned: bool,
    mode: models::PinMode,
) -> AppResult<models::PinResult> {
    blocking("pin_session", state, move |s| {
        s.pin_session(&id, pinned, mode)
    })
    .await
}

/// A new session that runs in the pinned-session host from the start.
#[tauri::command]
async fn create_pinned_session(state: AppHandleState<'_>, shell: Shell) -> AppResult<SessionInfo> {
    blocking("create_pinned_session", state, move |s| {
        s.create_pinned_session(shell)
    })
    .await
}

/// The sessions running in the pinned-session host.
#[tauri::command]
async fn list_pinned_sessions(state: AppHandleState<'_>) -> AppResult<Vec<SessionInfo>> {
    blocking("list_pinned_sessions", state, |s| s.pinned_sessions()).await
}

/// Ends every pinned session, once the user has agreed (before an update).
#[tauri::command]
async fn stop_pinned_sessions(state: AppHandleState<'_>) -> AppResult<()> {
    blocking("stop_pinned_sessions", state, |s| s.stop_pinned_sessions()).await
}

#[tauri::command]
async fn close_session(state: AppHandleState<'_>, id: String) -> AppResult<()> {
    blocking("close_session", state, move |s| s.close_session(&id)).await
}

/// Runs inline: keystrokes must reach the shell in the order they were typed,
/// which separate blocking tasks would not guarantee.
#[tauri::command]
async fn write_terminal(state: AppHandleState<'_>, id: String, data: String) -> AppResult<()> {
    error::reported("write_terminal", state.write_terminal(&id, &data))
}

/// Whether Claude Code and Codex are set up to send attention requests.
#[tauri::command]
async fn agent_status() -> agents::AgentStatus {
    tauri::async_runtime::spawn_blocking(agents::status)
        .await
        .unwrap_or_else(|_| agents::status())
}

/// Edits Claude Code's settings.json once the user has confirmed.
#[tauri::command]
async fn configure_claude(state: AppHandleState<'_>) -> AppResult<agents::AgentStatus> {
    blocking("configure_claude", state, |_| agents::configure_claude()).await
}

/// Edits Codex's config.toml once the user has confirmed.
#[tauri::command]
async fn configure_codex(state: AppHandleState<'_>) -> AppResult<agents::AgentStatus> {
    blocking("configure_codex", state, |_| agents::configure_codex()).await
}

/// The focused tab of the focused window, for the "waiting for you" mark.
#[tauri::command]
fn set_focused_session(state: AppHandleState<'_>, id: Option<String>) {
    state.set_focused_session(id.as_deref());
}

#[tauri::command]
async fn resize_terminal(
    state: AppHandleState<'_>,
    id: String,
    cols: u16,
    rows: u16,
) -> AppResult<()> {
    error::reported("resize_terminal", state.resize_terminal(&id, cols, rows))
}

/// The session's history as raw bytes (an ArrayBuffer in the frontend).
#[tauri::command]
async fn get_output(state: AppHandleState<'_>, id: String) -> AppResult<Response> {
    error::reported("get_output", state.get_output(&id).map(Response::new))
}

/// Streams a session's output to a TerminalView: its history first, then new
/// output, each as a raw frame (8-byte little-endian sequence number + bytes).
#[tauri::command]
async fn attach_output(
    state: AppHandleState<'_>,
    id: String,
    channel: Channel<InvokeResponseBody>,
) -> AppResult<AttachedOutput> {
    let sink = Arc::new(move |frame: Vec<u8>| channel.send(InvokeResponseBody::Raw(frame)).is_ok());
    error::reported("attach_output", state.attach_output(&id, sink))
}

#[tauri::command]
async fn detach_output(state: AppHandleState<'_>, id: String, subscription: u64) -> AppResult<()> {
    error::reported("detach_output", state.detach_output(&id, subscription))
}

/// The TerminalView has written every frame up to `seq` into xterm.
#[tauri::command]
async fn ack_output(state: AppHandleState<'_>, id: String, seq: u64) -> AppResult<()> {
    error::reported("ack_output", state.ack_output(&id, seq))
}

/// The window became visible (sample every 2 s) or hidden (every 10 s).
#[tauri::command]
fn set_monitor_active(
    app: tauri::AppHandle,
    control: State<'_, Arc<monitor::MonitorControl>>,
    trim: State<'_, Arc<health::Trim>>,
    state: AppHandleState<'_>,
    active: bool,
) {
    control.set_active(active);
    trim.visibility(
        &app,
        active,
        state.get_settings().reduce_memory_while_minimized,
    );
}

/// The Health page: the latest figures, seven days of history and the leak watch.
#[tauri::command]
fn get_health(health: State<'_, Arc<health::Health>>) -> health::Report {
    health.report()
}

/// The figures before and after "Free memory".
#[derive(serde::Serialize)]
struct Freed {
    before: health::Now,
    after: health::Now,
}

/// Asks WebView2 to use less memory for ten seconds and trims the app's working
/// set, then reads the figures again once WebView2 has had time to act.
#[tauri::command]
async fn free_memory(
    app: tauri::AppHandle,
    state: AppHandleState<'_>,
    health: State<'_, Arc<health::Health>>,
    trim: State<'_, Arc<health::Trim>>,
) -> AppResult<Freed> {
    let (engine, reader) = (state.engine.clone(), health.inner().clone());
    let before = tauri::async_runtime::spawn_blocking(move || reader.sample(&engine))
        .await
        .map_err(|e| AppError::io(e.to_string()))?;
    trim.free(&app);
    platform::memory().trim_own_working_set();
    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    let (engine, reader) = (state.engine.clone(), health.inner().clone());
    let after = tauri::async_runtime::spawn_blocking(move || reader.sample(&engine))
        .await
        .map_err(|e| AppError::io(e.to_string()))?;
    Ok(Freed { before, after })
}

/// Writes the history as CSV to the file chosen in the save dialog.
#[tauri::command]
async fn export_health_csv(health: State<'_, Arc<health::Health>>, path: String) -> AppResult<()> {
    let contents = health.csv();
    tauri::async_runtime::spawn_blocking(move || output_export::save_csv(&path, &contents))
        .await
        .map_err(|e| AppError::io(e.to_string()))
        .and_then(|result| result)
}

/// The daily reports, one row per day, newest first.
#[tauri::command]
async fn get_health_reports() -> AppResult<Vec<health::reports::DaySummary>> {
    tauri::async_runtime::spawn_blocking(|| {
        health::reports::current().map_or_else(Vec::new, |reports| reports.list())
    })
    .await
    .map_err(|e| AppError::io(e.to_string()))
}

/// Writes every daily report and the history CSV, as one `.zip`, to the file
/// chosen in the save dialog.
#[tauri::command]
async fn export_health_reports(
    health: State<'_, Arc<health::Health>>,
    path: String,
) -> AppResult<()> {
    let csv = health.csv();
    tauri::async_runtime::spawn_blocking(move || {
        let reports = health::reports::current()
            .ok_or_else(|| AppError::not_found("The daily reports are not open."))?;
        let zip = reports
            .export(&csv)
            .ok_or_else(|| AppError::io("The reports could not be packed into a .zip file."))?;
        output_export::save_zip(&path, &zip)
    })
    .await
    .map_err(|e| AppError::io(e.to_string()))
    .and_then(|result| result)
}

#[tauri::command]
fn clear_health_history(health: State<'_, Arc<health::Health>>) -> AppResult<health::Report> {
    health
        .clear()
        .map_err(|e| AppError::io(format!("Cannot clear the history: {e}")))?;
    Ok(health.report())
}

/// Up to 300 samples (10 minutes), oldest first; empty unless the project runs.
#[tauri::command]
fn get_project_history(
    state: AppHandleState<'_>,
    project_id: String,
) -> Vec<history::HistorySample> {
    state.engine.history.get(&project_id)
}

/// Suggests launch commands for a folder. Read-only.
#[tauri::command]
async fn detect_project_commands(dir: String) -> AppResult<Vec<detect::CommandSuggestion>> {
    let result =
        tauri::async_runtime::spawn_blocking(move || detect::detect_project_commands(&dir))
            .await
            .map_err(|e| AppError::io(e.to_string()))
            .and_then(|result| result);
    error::reported("detect_project_commands", result)
}

/// The `.env*` files in a project folder, by name.
#[tauri::command]
async fn list_env_files(dir: String) -> AppResult<Vec<String>> {
    let result = tauri::async_runtime::spawn_blocking(move || envfile::list_env_files(&dir))
        .await
        .map_err(|e| AppError::io(e.to_string()))
        .and_then(|result| result);
    error::reported("list_env_files", result)
}

/// The variables of a `.env` file, for the import preview. The values go to the
/// dialog's form only; nothing logs them.
#[tauri::command]
async fn read_env_file(path: String) -> AppResult<Vec<envfile::ImportedVar>> {
    let result = tauri::async_runtime::spawn_blocking(move || envfile::read_env_file(&path))
        .await
        .map_err(|e| AppError::io(e.to_string()))
        .and_then(|result| result);
    error::reported("read_env_file", result)
}

#[tauri::command]
async fn save_project(state: AppHandleState<'_>, project: Project) -> AppResult<Vec<Project>> {
    blocking("save_project", state, move |s| s.save_project(project)).await
}

#[tauri::command]
async fn remove_project(state: AppHandleState<'_>, id: String) -> AppResult<Vec<Project>> {
    blocking("remove_project", state, move |s| s.remove_project(&id)).await
}

#[tauri::command]
async fn list_project_logs(
    state: AppHandleState<'_>,
    project_id: String,
) -> AppResult<Vec<RunLogInfo>> {
    blocking("list_project_logs", state, move |s| {
        s.list_project_logs(&project_id)
    })
    .await
}

#[tauri::command]
async fn read_project_log(
    state: AppHandleState<'_>,
    project_id: String,
    log_id: String,
) -> AppResult<LogContents> {
    blocking("read_project_log", state, move |s| {
        s.read_project_log(&project_id, &log_id)
    })
    .await
}

/// Opens a folder the backend chose in Explorer. Callers build the path
/// themselves, so the window needs no shell or opener permission.
fn open_in_explorer(folder: PathBuf) -> AppResult<()> {
    let explorer = platform::windows_program("explorer.exe");
    std::process::Command::new(explorer)
        .arg(folder)
        .spawn()
        .map(|_| ())
        .map_err(|e| AppError::io(format!("Cannot open Explorer: {e}")))
}

/// Opens only the project's own log folder in Explorer. The path is built by the
/// backend from a validated project ID, so the window cannot ask for any other
/// location.
#[tauri::command]
async fn open_project_log_folder(state: AppHandleState<'_>, project_id: String) -> AppResult<()> {
    blocking("open_project_log_folder", state, move |s| {
        open_in_explorer(s.project_log_folder(&project_id)?)
    })
    .await
}

/// Opens only the diagnostics folder in Explorer, the same way as the log folder.
#[tauri::command]
async fn open_diagnostics_folder(state: AppHandleState<'_>) -> AppResult<()> {
    blocking("open_diagnostics_folder", state, |s| {
        open_in_explorer(s.diagnostics_folder()?)
    })
    .await
}

/// Records, once, that WebGL failed and terminals use the DOM renderer.
#[tauri::command]
fn log_renderer_fallback(reason: String) {
    diagnostics::log_renderer_fallback(&reason);
}

/// Records that a terminal's xterm write queue stopped (see `src/watchdog.ts`).
#[tauri::command]
fn log_terminal_stall(page_error: Option<String>) {
    health::reports::note(health::reports::Count::Stall);
    diagnostics::log_terminal_stall(page_error.as_deref());
}

/// Opens a terminal link. There is no opener capability: this one command is
/// the only way out, and it takes http and https only.
#[tauri::command]
async fn open_url(state: AppHandleState<'_>, url: String) -> AppResult<()> {
    blocking("open_url", state, move |_| security::open_url(&url)).await
}

/// Whether `reference` names a file that exists on a local drive; the answer is
/// what lets the terminal underline it as a link.
#[tauri::command]
async fn check_file_link(
    state: AppHandleState<'_>,
    reference: String,
    cwd: Option<String>,
) -> AppResult<Option<app::FileLink>> {
    blocking("check_file_link", state, move |s| {
        Ok(s.check_file_link(&reference, cwd.as_deref()))
    })
    .await
}

/// Opens a file link with the editor the settings name; programs and scripts
/// are shown in Explorer instead.
#[tauri::command]
async fn open_file_link(
    state: AppHandleState<'_>,
    reference: String,
    cwd: Option<String>,
    line: Option<u32>,
    col: Option<u32>,
) -> AppResult<()> {
    blocking("open_file_link", state, move |s| {
        s.open_file_link(&reference, cwd.as_deref(), line, col)
    })
    .await
}

#[tauri::command]
async fn git_branch(
    state: AppHandleState<'_>,
    directory: String,
    with_dirty: bool,
) -> AppResult<Option<git_info::BranchInfo>> {
    blocking("git_branch", state, move |s| {
        Ok(s.git_branch(&directory, with_dirty))
    })
    .await
}

#[tauri::command]
async fn git_changes(
    state: AppHandleState<'_>,
    directory: String,
) -> AppResult<git_changes::Changes> {
    blocking("git_changes", state, move |_| {
        Ok(git_changes::changes(&directory, security::is_elevated()))
    })
    .await
}

#[tauri::command]
async fn git_file_diff(
    state: AppHandleState<'_>,
    directory: String,
    path: String,
    from: Option<String>,
    untracked: bool,
) -> AppResult<Option<git_changes::FileDiff>> {
    blocking("git_file_diff", state, move |_| {
        Ok(git_changes::file_diff(
            &directory,
            &path,
            from.as_deref(),
            untracked,
            security::is_elevated(),
        ))
    })
    .await
}

#[tauri::command]
async fn git_checkpoints(
    state: AppHandleState<'_>,
    directory: String,
) -> AppResult<Vec<git_checkpoints::Checkpoint>> {
    blocking("git_checkpoints", state, move |_| {
        git_checkpoints::list(&directory, security::is_elevated())
    })
    .await
}

#[tauri::command]
async fn git_checkpoint_create(
    state: AppHandleState<'_>,
    directory: String,
    label: String,
) -> AppResult<git_checkpoints::Checkpoint> {
    blocking("git_checkpoint_create", state, move |_| {
        git_checkpoints::create(&directory, &label, security::is_elevated())
    })
    .await
}

#[tauri::command]
async fn git_checkpoint_restore(
    state: AppHandleState<'_>,
    directory: String,
    id: String,
    before_label: String,
) -> AppResult<git_checkpoints::Restored> {
    blocking("git_checkpoint_restore", state, move |_| {
        git_checkpoints::restore(&directory, &id, &before_label, security::is_elevated())
    })
    .await
}

/// The agents board (see `agent_tasks`): every command works on a task by id.
#[tauri::command]
async fn agent_tasks(state: AppHandleState<'_>) -> AppResult<Vec<app::board::BoardTask>> {
    blocking("agent_tasks", state, |s| s.agent_tasks()).await
}

#[tauri::command]
async fn agent_task_prepare(
    state: AppHandleState<'_>,
    directory: String,
) -> AppResult<agent_tasks::Preparation> {
    blocking("agent_task_prepare", state, move |s| {
        s.agent_task_prepare(&directory)
    })
    .await
}

#[tauri::command]
async fn agent_task_create(
    state: AppHandleState<'_>,
    task: agent_tasks::NewTask,
) -> AppResult<Vec<app::board::BoardTask>> {
    blocking("agent_task_create", state, move |s| {
        s.agent_task_create(&task)
    })
    .await
}

#[tauri::command]
async fn agent_task_resume(
    state: AppHandleState<'_>,
    id: String,
) -> AppResult<app::board::BoardTask> {
    blocking("agent_task_resume", state, move |s| {
        s.agent_task_resume(&id)
    })
    .await
}

#[tauri::command]
async fn agent_task_review(
    state: AppHandleState<'_>,
    id: String,
) -> AppResult<agent_tasks::Review> {
    blocking("agent_task_review", state, move |s| {
        s.agent_task_review(&id)
    })
    .await
}

#[tauri::command]
async fn agent_task_diff(
    state: AppHandleState<'_>,
    id: String,
    result: String,
    path: String,
    from: Option<String>,
) -> AppResult<git_changes::FileDiff> {
    blocking("agent_task_diff", state, move |s| {
        s.agent_task_diff(&id, &result, &path, from.as_deref())
    })
    .await
}

#[tauri::command]
async fn agent_task_merge(
    state: AppHandleState<'_>,
    id: String,
    result: String,
    message: String,
) -> AppResult<app::board::BoardTask> {
    blocking("agent_task_merge", state, move |s| {
        s.agent_task_merge(&id, &result, &message)
    })
    .await
}

#[tauri::command]
async fn agent_task_discard(
    state: AppHandleState<'_>,
    id: String,
) -> AppResult<app::board::BoardTask> {
    blocking("agent_task_discard", state, move |s| {
        s.agent_task_discard(&id)
    })
    .await
}

#[tauri::command]
async fn agent_task_restore(
    state: AppHandleState<'_>,
    id: String,
) -> AppResult<app::board::BoardTask> {
    blocking("agent_task_restore", state, move |s| {
        s.agent_task_restore(&id)
    })
    .await
}

#[tauri::command]
async fn list_ports(state: AppHandleState<'_>) -> AppResult<Vec<free_port::PortRow>> {
    blocking("list_ports", state, |s| s.list_ports()).await
}

#[tauri::command]
async fn plan_stop_port(state: AppHandleState<'_>, pid: u32) -> AppResult<free_port::StopPlan> {
    blocking("plan_stop_port", state, move |s| Ok(s.plan_stop_port(pid))).await
}

#[tauri::command]
async fn stop_port_process(state: AppHandleState<'_>, pid: u32, port: u16) -> AppResult<()> {
    blocking("stop_port_process", state, move |s| {
        s.stop_port_process(pid, port)
    })
    .await
}

#[tauri::command]
async fn start_project(state: AppHandleState<'_>, id: String) -> AppResult<SessionInfo> {
    blocking("start_project", state, move |s| s.start_project(&id)).await
}

#[tauri::command]
async fn stop_project(state: AppHandleState<'_>, id: String) -> AppResult<()> {
    blocking("stop_project", state, move |s| s.stop_project(&id)).await
}

#[tauri::command]
async fn restart_project(state: AppHandleState<'_>, id: String) -> AppResult<SessionInfo> {
    blocking("restart_project", state, move |s| s.restart_project(&id)).await
}

#[tauri::command]
async fn save_stack(state: AppHandleState<'_>, stack: Stack) -> AppResult<Vec<Stack>> {
    blocking("save_stack", state, move |s| s.save_stack(stack)).await
}

#[tauri::command]
async fn remove_stack(state: AppHandleState<'_>, id: String) -> AppResult<Vec<Stack>> {
    blocking("remove_stack", state, move |s| s.remove_stack(&id)).await
}

/// Returns once the first member is on its way; progress arrives as `stack-changed`.
#[tauri::command]
async fn start_stack(state: AppHandleState<'_>, id: String) -> AppResult<StackStatus> {
    blocking("start_stack", state, move |s| s.start_stack(&id)).await
}

/// Returns when every member has stopped.
#[tauri::command]
async fn stop_stack(state: AppHandleState<'_>, id: String) -> AppResult<StackStatus> {
    blocking("stop_stack", state, move |s| s.stop_stack(&id)).await
}

#[tauri::command]
async fn restart_stack(state: AppHandleState<'_>, id: String) -> AppResult<StackStatus> {
    blocking("restart_stack", state, move |s| s.restart_stack(&id)).await
}

/// Asks the release server. The endpoint is fixed: the window can't name one.
#[tauri::command]
async fn check_for_updates(app: AppHandle) -> AppResult<Option<UpdateInfo>> {
    error::reported("check_for_updates", updates::check(&app).await)
}

/// The update a check already found, if any.
#[tauri::command]
fn pending_update(updates: State<'_, Updates>) -> Option<UpdateInfo> {
    updates.held_info()
}

/// Unix time of the last update check, if there was one.
#[tauri::command]
fn last_update_check(updates: State<'_, Updates>) -> Option<u64> {
    updates.last_checked()
}

/// Downloads the update the last check found, and keeps it if its signature holds.
#[tauri::command]
async fn download_update(app: AppHandle) -> AppResult<()> {
    error::reported("download_update", updates::download(&app).await)
}

/// Stops everything and runs the verified installer, which ends this process.
/// Refused while pinned sessions run; the window asks the user to stop them.
#[tauri::command]
async fn install_update(app: AppHandle) -> AppResult<()> {
    let result = tauri::async_runtime::spawn_blocking(move || {
        let pinned = app.state::<Arc<AppState>>().pinned_sessions()?;
        app.state::<Updates>().install(&pinned)
    })
    .await
    .map_err(|e| AppError::io(e.to_string()))
    .and_then(|result| result);
    error::reported("install_update", result)
}

/// Debug builds get their own identity: data folder, single-instance lock, toast
/// id and window title, so `npm run desktop` runs beside the installed app and
/// never reads or migrates its files. Release builds are unchanged.
#[cfg(debug_assertions)]
fn dev_identity<R: tauri::Runtime>(mut context: tauri::Context<R>) -> tauri::Context<R> {
    let config = context.config_mut();
    config.identifier = format!("{}.dev", config.identifier);
    for window in &mut config.app.windows {
        window.title = "OLUZA Shell (Dev)".into();
    }
    context
}

#[cfg(not(debug_assertions))]
fn dev_identity<R: tauri::Runtime>(context: tauri::Context<R>) -> tauri::Context<R> {
    context
}

/// True in debug builds; the title bar shows a DEV badge.
#[tauri::command]
fn is_dev_build() -> bool {
    cfg!(debug_assertions)
}

pub fn run() {
    #[cfg(windows)]
    if let Some(code) = admin::run_if_requested() {
        std::process::exit(code);
    }
    #[cfg(windows)]
    if let Some(code) = pinned::run_if_requested() {
        std::process::exit(code);
    }
    #[cfg(windows)]
    if let Some(code) = mcp::bridge::run_if_requested() {
        std::process::exit(code);
    }
    let mut builder = tauri::Builder::default();
    // One running copy, so two windows never write the same projects.json and
    // logs: opening the app again focuses the existing window. Isolated test runs
    // skip it, so the smoke tests can run while the user's own copy is open.
    if test_data_dir().is_none() {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }));
    }
    let app = builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let data = match test_data_dir() {
                Some(data) => data,
                None => app.path().app_data_dir()?,
            };
            diagnostics::init(&data);
            diagnostics::log_start();
            // Open before the sessions are restored, so each is counted.
            let reports = Arc::new(health::reports::Reports::open(
                data.join("health").join("reports"),
                health::reports::local_day,
                sysinfo::System::kernel_version().unwrap_or_default(),
                engine::now(),
            ));
            health::reports::install(reports.clone());
            tracing::info!(backend = engine::backend_name(), "pseudo console backend");
            let home = std::env::var_os("USERPROFILE")
                .map(PathBuf::from)
                .filter(|p| p.is_dir())
                .unwrap_or(std::env::current_dir()?);
            let handle = app.handle().clone();
            let state = AppState::open(
                &data,
                home.to_string_lossy().into(),
                // Output reaches the window through attach_output channels only.
                Arc::new(move |event| match event {
                    EngineEvent::Changed(session) => {
                        health::reports::note_session(&session.id);
                        let _ = handle.emit_to("main", "session-changed", session);
                    }
                    EngineEvent::Notice(text) => {
                        let _ = handle.emit_to("main", "notice", text);
                    }
                    EngineEvent::Command(state) => {
                        let _ = handle.emit_to("main", "session-command-state", state);
                    }
                    EngineEvent::Disconnected(event) => {
                        health::reports::note(health::reports::Count::SshDisconnect);
                        let _ = handle.emit_to("main", "session-disconnected", event);
                    }
                    EngineEvent::Attention(event) => {
                        if event.kind == engine::AttentionKind::Attention {
                            health::reports::note(health::reports::Count::Attention);
                        }
                        toast::attention(&handle, &event);
                        let _ = handle.emit_to("main", "session-attention", event);
                    }
                    EngineEvent::Output(_) => {}
                }),
            )
            .map_err(std::io::Error::other)?;
            // Registry and file checks only, but start-up doesn't wait for them.
            let handle = app.handle().clone();
            let shells = state.engine.shells().clone();
            threads::spawn("oluza-shell-detect", move || {
                let _ = handle.emit_to("main", "shells-changed", shells.refresh());
            })?;
            let handle = app.handle().clone();
            let monitor = monitor::start(&state.engine, state.resources.clone(), {
                let alerts = state.alerts.clone();
                move |snapshot| {
                    alerts.observe(&snapshot.projects, std::time::Instant::now());
                    let _ = handle.emit_to("main", "resources", snapshot);
                }
            })?;
            let settings = state.get_settings();
            monitor.set_system_wanted(settings.show_terminal_usage || settings.show_projects_usage);
            let handle = app.handle().clone();
            monitor::start_system(&state.engine, &monitor, move |usage| {
                let _ = handle.emit_to("main", "system-usage", usage);
            })?;
            let handle = app.handle().clone();
            state.attach_notifier(Box::new(move |alert| toast::show(&handle, alert)));
            #[cfg(windows)]
            {
                let handle = app.handle().clone();
                state.attach_mcp_prompt(Box::new(move |prompt| {
                    let _ = handle.emit_to("main", "mcp-approval", prompt);
                    // Not under the approvals' lock: the focus check waits
                    // for the main thread.
                    if prompt.is_some() {
                        let handle = handle.clone();
                        let _ = threads::spawn("oluza-mcp-toast", move || {
                            toast::mcp_approval(&handle);
                        });
                    }
                }));
            }
            let handle = app.handle().clone();
            state.attach_stack_sink(Box::new(move |status| {
                let _ = handle.emit_to("main", "stack-changed", status);
            }));
            // A crash loses at most a minute of a tab's output.
            let saver = Arc::downgrade(&state);
            threads::spawn("oluza-output-save", move || loop {
                std::thread::sleep(std::time::Duration::from_secs(60));
                match saver.upgrade() {
                    Some(state) => state.save_output(),
                    None => return,
                }
            })?;
            let health = health::Health::open(&data);
            let handle = app.handle().clone();
            health::start(&state.engine, health.clone(), move |now, growing| {
                reports.sample(&now, now.sessions);
                if growing {
                    reports.count(now.at, health::reports::Count::LeakWarning);
                    toast::memory_growing(&handle);
                }
                let _ = handle.emit_to("main", "health", now);
            })?;
            app.manage(health);
            app.manage(Arc::new(health::Trim::default()));
            let updater_state = state.clone();
            state.sweep_agent_tasks();
            app.manage(state);
            app.manage(monitor);
            app.manage(Updates::new(&data));
            if updates::automatic_checks_allowed(test_data_dir().is_some()) {
                updates::check_periodically(app.handle().clone(), move || {
                    updater_state.get_settings().automatic_updates
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            bootstrap,
            get_settings,
            get_language,
            is_dev_build,
            save_settings,
            refresh_shells,
            rename_session,
            update_session_layout,
            restore_sessions,
            clear_saved_output,
            save_output,
            list_project_tasks,
            list_saved_commands,
            save_command,
            remove_saved_command,
            run_line_here,
            run_line_in_tab,
            list_hosts,
            add_host,
            update_host,
            remove_host,
            import_ssh_config,
            add_imported_hosts,
            host_public_key,
            ssh_check_host,
            server_watch,
            server_unwatch,
            server_detail,
            server_services,
            server_containers,
            server_activity,
            server_action_command,
            server_action,
            set_host_control,
            sftp_list,
            sftp_download,
            sftp_upload,
            sftp_existing,
            ssh_trust_host,
            ssh_generate_key,
            ssh_install_key_command,
            reconnect_session,
            create_session,
            pin_session,
            create_pinned_session,
            list_pinned_sessions,
            stop_pinned_sessions,
            close_session,
            write_terminal,
            set_focused_session,
            agent_status,
            configure_claude,
            configure_codex,
            resize_terminal,
            get_output,
            attach_output,
            detach_output,
            ack_output,
            set_monitor_active,
            get_health,
            free_memory,
            export_health_csv,
            get_health_reports,
            export_health_reports,
            clear_health_history,
            get_project_history,
            detect_project_commands,
            list_env_files,
            read_env_file,
            save_project,
            remove_project,
            start_project,
            stop_project,
            restart_project,
            save_stack,
            remove_stack,
            start_stack,
            stop_stack,
            restart_stack,
            list_project_logs,
            read_project_log,
            open_project_log_folder,
            open_diagnostics_folder,
            log_renderer_fallback,
            log_terminal_stall,
            open_url,
            check_file_link,
            open_file_link,
            git_branch,
            git_changes,
            git_file_diff,
            git_checkpoints,
            git_checkpoint_create,
            git_checkpoint_restore,
            agent_tasks,
            agent_task_prepare,
            agent_task_create,
            agent_task_resume,
            agent_task_review,
            agent_task_diff,
            agent_task_merge,
            agent_task_discard,
            agent_task_restore,
            list_ports,
            plan_stop_port,
            stop_port_process,
            mcp_pending_approval,
            answer_mcp_approval,
            agent_question_to_tab,
            mcp_recent_calls,
            phone_status,
            phone_open_pairing,
            phone_close_pairing,
            phone_allow,
            phone_deny,
            phone_revoke,
            phone_set_terminal_view,
            phone_set_terminal_write,
            phone_set_terminal_create,
            phone_set_approvals,
            phone_set_actions,
            disconnect_mcp_agents,
            mcp_bridge_path,
            mcp_connect_agent,
            check_for_updates,
            pending_update,
            last_update_check,
            download_update,
            install_update
        ])
        .build(dev_identity(updates::for_this_build(
            tauri::generate_context!(),
        )));
    let app = match app {
        Ok(app) => app,
        Err(error) => fail_to_start(&error),
    };
    app.run(|app, event| {
        if matches!(event, tauri::RunEvent::Exit) {
            if let Some(state) = app.try_state::<Arc<AppState>>() {
                state.save_layout_on_exit();
                state.engine.shutdown();
            }
        }
    });
}

/// The isolated data folder of a test run (`OLUZA_SHELL_TEST_DATA_DIR`), honoured
/// by debug builds, and by optimized builds made with the `isolated-data` feature
/// to measure the release targets. Shipped builds never read it.
pub(crate) fn test_data_dir() -> Option<PathBuf> {
    #[cfg(any(debug_assertions, feature = "isolated-data"))]
    {
        std::env::var_os("OLUZA_SHELL_TEST_DATA_DIR").map(PathBuf::from)
    }
    #[cfg(not(any(debug_assertions, feature = "isolated-data")))]
    {
        None
    }
}

/// Start-up failed before a window could show anything: tell the user in a
/// native message box and exit with code 1.
fn fail_to_start(error: &dyn std::fmt::Display) -> ! {
    let text = format!("Unable to launch OLUZA Shell.\n\n{error}");
    eprintln!("{text}");
    crate::platform::notifier().fatal_message(&text);
    std::process::exit(1)
}
