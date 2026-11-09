//! `session-layout.json`: the tabs and panels to bring back at the next start.
//!
//! The arrangement comes from the frontend, which owns the tab order and panels;
//! names, shells and folders come from the engine when the file is written. The
//! file is only ever a convenience, so one that can't be used is moved aside and
//! the app starts as if it weren't there. Administrator sessions are counted and
//! never saved, and project runs are never part of a layout.
use crate::{
    engine::Engine,
    models::{Permission, SessionInfo, SessionStatus, Shell},
    storage::write_atomic,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, OnceLock, Weak,
    },
    time::Duration,
};

/// Version 2 (1.1) had terminal pages; version 3 is flat again, so a version 2
/// file is flattened into one list of tabs and the panels of its current page.
/// Version 4 adds the divider positions. Version 5 (1.5) can hold SSH tabs, which
/// are saved even when not connected. Version 6 (1.7) marks pinned tabs, and
/// names the host session a running one is reattached to. Version 7 (1.8) names
/// the session whose output an ordinary tab may have kept (`scrollback.rs`).
pub const SCHEMA_VERSION: u32 = 7;
/// Divider positions are the first column's or row's share in thousandths.
pub const SPLIT_MIN: u16 = 150;
pub const SPLIT_MAX: u16 = 850;
pub const SPLIT_EQUAL: u16 = 500;
const PANES: usize = 4;
/// The engine's limit on running sessions.
const MAX_TABS: usize = 32;
const DEBOUNCE: Duration = Duration::from_secs(1);

/// What the frontend reports whenever the tabs or panels change.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Arrangement {
    /// Session ids, in tab order.
    pub tabs: Vec<String>,
    pub panes: [Option<String>; PANES],
    pub layout: u8,
    pub focused_pane: u8,
    pub col_split: u16,
    pub row_split: u16,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SavedTab {
    pub name: String,
    pub shell: Shell,
    pub cwd: String,
    /// Kept running after the window closes; started in the host when restored.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// The host's session for this tab, while it runs there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_session: Option<String>,
    /// The session this ordinary tab was, whose output may be saved under
    /// `scrollback/<id>.bin`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SavedLayout {
    pub schema_version: u32,
    pub tabs: Vec<SavedTab>,
    /// Each panel's index in `tabs`.
    pub panes: [Option<usize>; PANES],
    pub layout: u8,
    pub focused_pane: u8,
    pub col_split: u16,
    pub row_split: u16,
    /// Open when this was written, and deliberately left out of `tabs`.
    pub administrator_sessions: usize,
}

/// What `restore_sessions` gives the frontend.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoredLayout {
    /// In tab order.
    pub sessions: Vec<SessionInfo>,
    /// Session ids, one per panel.
    pub panes: Vec<Option<String>>,
    pub layout: u8,
    pub focused_pane: u8,
    pub col_split: u16,
    pub row_split: u16,
    pub administrator_sessions: usize,
    /// Saved tabs that could not be started (a shell that was uninstalled).
    pub failed: usize,
}

fn valid_tab_name(name: &str) -> bool {
    (1..=60).contains(&name.chars().count()) && !name.chars().any(char::is_control)
}

fn usable(layout: &SavedLayout) -> bool {
    matches!(layout.layout, 1 | 2 | 4)
        && usize::from(layout.focused_pane) < PANES
        && (SPLIT_MIN..=SPLIT_MAX).contains(&layout.col_split)
        && (SPLIT_MIN..=SPLIT_MAX).contains(&layout.row_split)
        && layout.tabs.len() <= MAX_TABS
        && layout.tabs.iter().all(|t| valid_tab_name(&t.name))
        && layout
            .tabs
            .iter()
            .filter_map(|t| t.output.as_deref())
            .all(crate::scrollback::valid_id)
        && layout
            .panes
            .iter()
            .flatten()
            .all(|&index| index < layout.tabs.len())
}

/// One upgrade step: the raw JSON of version `from` to version `from + 1`. An
/// entry that isn't what the version had is left for the deserializer to refuse.
fn migrate(from: u32, mut value: Value) -> Option<Value> {
    let fields = value.as_object_mut()?;
    match from {
        // Terminal pages go: tabs keep their order, grouped by page, and the
        // panels are those of the page that was on screen.
        2 => {
            let pages = fields.remove("pages")?;
            let current = usize::try_from(fields.remove("currentPage")?.as_u64()?).ok()?;
            let page = pages.as_array()?.get(current)?.as_object()?.clone();
            let mut tabs: Vec<(usize, u64, Value)> = Vec::new();
            for (index, tab) in fields.get("tabs")?.as_array()?.iter().enumerate() {
                let mut tab = tab.as_object()?.clone();
                let on = tab.remove("page")?.as_u64()?;
                tabs.push((index, on, Value::Object(tab)));
            }
            tabs.sort_by_key(|(index, on, _)| (*on, *index));
            let moved = |old: &Value| {
                let old = usize::try_from(old.as_u64()?).ok()?;
                tabs.iter().position(|(index, _, _)| *index == old)
            };
            let panes = page
                .get("panes")?
                .as_array()?
                .iter()
                .map(|pane| match pane.as_u64() {
                    Some(_) => moved(pane).map(Value::from),
                    None => Some(Value::Null),
                })
                .collect::<Option<Vec<_>>>()?;
            fields.insert("panes".into(), Value::Array(panes));
            fields.insert("layout".into(), page.get("layout")?.clone());
            fields.insert("focusedPane".into(), page.get("focusedPane")?.clone());
            fields.insert(
                "tabs".into(),
                Value::Array(tabs.into_iter().map(|(_, _, tab)| tab).collect()),
            );
        }
        // Dividers start out equal.
        3 => {
            fields.insert("colSplit".into(), SPLIT_EQUAL.into());
            fields.insert("rowSplit".into(), SPLIT_EQUAL.into());
        }
        // SSH tabs are new; the shape is the same.
        4 => {}
        // Pinned tabs are new; a tab without the fields isn't pinned.
        5 => {}
        // Saved output is new; a tab without the field has none.
        6 => {}
        _ => return None,
    }
    fields.insert("schemaVersion".into(), (from + 1).into());
    Some(value)
}

fn parse(data: &[u8]) -> Option<SavedLayout> {
    let mut value: Value = serde_json::from_slice(data).ok()?;
    let found = u32::try_from(value.get("schemaVersion")?.as_u64()?).ok()?;
    if !(1..=SCHEMA_VERSION).contains(&found) {
        return None;
    }
    let mut from = found;
    if found == 1 {
        from = 3;
        // Version 1 is already the shape of version 3.
        value
            .as_object_mut()?
            .insert("schemaVersion".into(), 3.into());
    }
    for version in from..SCHEMA_VERSION {
        value = migrate(version, value)?;
    }
    serde_json::from_value(value).ok().filter(usable)
}

/// An ordinary tab: one whose output may be kept across a restart. Pinned tabs
/// keep running in the host, SSH tabs reconnect, and administrator sessions
/// and project runs are never kept.
pub fn keeps_output(session: &SessionInfo) -> bool {
    session.project_id.is_none()
        && session.permission == Permission::User
        && !session.shell.is_ssh()
        && !session.pinned
        && !session.hosted
}

/// Composes the file's contents: what the frontend arranged, as it is right now.
/// Without `all_tabs` (restoring is off) only pinned tabs are kept.
pub fn compose(arrangement: &Arrangement, sessions: &[SessionInfo], all_tabs: bool) -> SavedLayout {
    let saved = |session: &&SessionInfo| {
        (all_tabs || session.pinned)
            && session.project_id.is_none()
            && session.permission != Permission::Administrator
            && (session.status == SessionStatus::Running
                // An SSH tab that dropped or was never connected stays saved.
                || (session.shell.is_ssh() && matches!(session.exit_code, None | Some(255))))
    };
    let tabs: Vec<&SessionInfo> = arrangement
        .tabs
        .iter()
        .filter_map(|id| sessions.iter().find(|s| &s.id == id))
        .filter(saved)
        .collect();
    let panes = arrangement
        .panes
        .clone()
        .map(|pane| pane.and_then(|id| tabs.iter().position(|session| session.id == id)));
    SavedLayout {
        schema_version: SCHEMA_VERSION,
        tabs: tabs
            .iter()
            .map(|session| SavedTab {
                name: session.name.clone(),
                shell: session.shell.clone(),
                cwd: session
                    .cwd
                    .clone()
                    .unwrap_or_else(|| session.directory.clone()),
                pinned: session.pinned,
                host_session: session.hosted.then(|| session.id.clone()),
                output: (keeps_output(session) && crate::scrollback::valid_id(&session.id))
                    .then(|| session.id.clone()),
            })
            .collect(),
        panes,
        layout: arrangement.layout,
        focused_pane: arrangement.focused_pane,
        col_split: arrangement.col_split,
        row_split: arrangement.row_split,
        administrator_sessions: sessions
            .iter()
            .filter(|s| {
                s.permission == Permission::Administrator && s.status == SessionStatus::Running
            })
            .count(),
    }
}

pub struct LayoutFile {
    path: PathBuf,
    arrangement: Mutex<Option<Arrangement>>,
    /// A write is scheduled.
    pending: AtomicBool,
    /// Every tab is saved; when off, only pinned ones are.
    all_tabs: AtomicBool,
    engine: OnceLock<Weak<Engine>>,
}

impl LayoutFile {
    pub fn new(path: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            path,
            arrangement: Mutex::new(None),
            pending: AtomicBool::new(false),
            all_tabs: AtomicBool::new(true),
            engine: OnceLock::new(),
        })
    }

    /// The saved layout, or `None`. An unusable file is kept beside the real one.
    pub fn read(&self) -> Option<SavedLayout> {
        let data = fs::read(&self.path).ok()?;
        let layout = parse(&data);
        if layout.is_none() {
            tracing::warn!("session-layout.json could not be used and was set aside");
            let _ = fs::rename(&self.path, self.path.with_extension("unusable.json"));
        }
        layout
    }

    /// Where the sessions of a scheduled write come from.
    pub fn attach(&self, engine: Weak<Engine>) {
        let _ = self.engine.set(engine);
    }

    pub fn set_arrangement(&self, arrangement: Arrangement) {
        *self.arrangement.lock() = Some(arrangement);
    }

    /// Stops all writing. On exit this runs after the last write: closing the
    /// sessions fires changes, which must not replace it with an empty layout.
    pub fn freeze(&self) {
        *self.arrangement.lock() = None;
    }

    /// Restoring every tab, or (when the user turned it off) only pinned ones.
    pub fn set_all_tabs(&self, all: bool) {
        self.all_tabs.store(all, Ordering::SeqCst);
    }

    /// Removes the file; the next write puts back whatever is still to be kept.
    pub fn clear(&self) {
        let _ = fs::remove_file(&self.path);
    }

    /// Something a saved tab shows has changed.
    pub fn touch(self: &Arc<Self>) {
        if self.arrangement.lock().is_none() {
            return;
        }
        let file = self.clone();
        self.schedule(move || {
            if let Some(engine) = file.engine.get().and_then(Weak::upgrade) {
                file.write(&engine.list());
            }
        });
    }

    /// Writes the layout, unless the frontend hasn't reported one. That is what
    /// keeps a start-up that dies early from replacing the last good file.
    pub fn write(&self, sessions: &[SessionInfo]) {
        let Some(arrangement) = self.arrangement.lock().clone() else {
            return;
        };
        let all_tabs = self.all_tabs.load(Ordering::SeqCst);
        let layout = compose(&arrangement, sessions, all_tabs);
        if !all_tabs && layout.tabs.is_empty() {
            let _ = fs::remove_file(&self.path);
            return;
        }
        let written = serde_json::to_vec_pretty(&layout)
            .map_err(std::io::Error::other)
            .and_then(|data| write_atomic(&self.path, &data));
        if let Err(error) = written {
            tracing::warn!(
                os_error = error.raw_os_error(),
                "session-layout.json not written"
            );
        }
    }

    /// Calls `flush` once, a second from now, however often this is called.
    pub fn schedule(self: &Arc<Self>, flush: impl FnOnce() + Send + 'static) {
        if self.pending.swap(true, Ordering::SeqCst) {
            return;
        }
        let file = self.clone();
        let started = crate::threads::spawn("oluza-layout-save", move || {
            std::thread::sleep(DEBOUNCE);
            file.pending.store(false, Ordering::SeqCst);
            flush();
        });
        if started.is_err() {
            self.pending.store(false, Ordering::SeqCst);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{Containment, RestartState};

    fn session(id: &str, permission: Permission) -> SessionInfo {
        SessionInfo {
            id: id.into(),
            name: format!("Tab {id}"),
            shell: Shell::Cmd,
            directory: r"C:\start".into(),
            permission,
            status: SessionStatus::Running,
            pid: Some(1),
            project_id: None,
            started_at: 1,
            exit_code: None,
            containment: Containment::Job,
            restart_count: 0,
            restart_state: RestartState::Idle,
            restart_at: None,
            cwd: None,
            readiness: None,
            pinned: false,
            hosted: false,
        }
    }

    fn arrangement(tabs: &[&str], panes: [Option<&str>; 4]) -> Arrangement {
        Arrangement {
            tabs: tabs.iter().map(|t| t.to_string()).collect(),
            panes: panes.map(|p| p.map(String::from)),
            layout: 2,
            focused_pane: 1,
            col_split: 400,
            row_split: 600,
        }
    }

    fn temp_file() -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("oluza-layout-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let file = root.join("session-layout.json");
        (root, file)
    }

    #[test]
    fn tabs_keep_their_order_and_panels_follow_them() {
        let mut moved = session("b", Permission::User);
        moved.cwd = Some(r"D:\moved".into());
        let sessions = [session("a", Permission::User), moved];
        let layout = compose(
            &arrangement(&["b", "a"], [Some("a"), Some("b"), None, None]),
            &sessions,
            true,
        );
        assert_eq!(layout.tabs[0].name, "Tab b");
        assert_eq!(layout.tabs[0].cwd, r"D:\moved");
        assert_eq!(layout.tabs[1].cwd, r"C:\start");
        assert_eq!(layout.panes, [Some(1), Some(0), None, None]);
        assert_eq!((layout.layout, layout.focused_pane), (2, 1));
        assert_eq!((layout.col_split, layout.row_split), (400, 600));
    }

    #[test]
    fn administrator_exited_and_project_sessions_are_left_out() {
        let mut exited = session("gone", Permission::User);
        exited.status = SessionStatus::Exited;
        let mut project = session("run", Permission::User);
        project.project_id = Some("p".into());
        let sessions = [
            session("a", Permission::User),
            session("admin", Permission::Administrator),
            session("inherited", Permission::InheritedAdministrator),
            exited,
            project,
        ];
        let layout = compose(
            &arrangement(
                &["admin", "a", "gone", "run", "inherited"],
                [Some("admin"), Some("a"), None, None],
            ),
            &sessions,
            true,
        );
        let names: Vec<_> = layout.tabs.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["Tab a", "Tab inherited"]);
        assert_eq!(layout.panes, [None, Some(0), None, None]);
        assert_eq!(layout.administrator_sessions, 1);
    }

    #[test]
    fn a_layout_survives_a_write_and_a_read() {
        let (root, path) = temp_file();
        let file = LayoutFile::new(path);
        file.set_arrangement(arrangement(&["a"], [Some("a"), None, None, None]));
        file.write(&[session("a", Permission::User)]);
        let read = file.read().unwrap();
        assert_eq!(read.schema_version, SCHEMA_VERSION);
        assert_eq!(read.tabs[0].shell, Shell::Cmd);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn nothing_is_written_before_the_frontend_has_reported() {
        let (root, path) = temp_file();
        fs::write(&path, "the last good layout").unwrap();
        LayoutFile::new(path.clone()).write(&[]);
        assert_eq!(fs::read_to_string(path).unwrap(), "the last good layout");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn nothing_is_written_after_a_freeze() {
        let (root, path) = temp_file();
        let file = LayoutFile::new(path.clone());
        file.set_arrangement(arrangement(&["a"], [Some("a"), None, None, None]));
        file.write(&[session("a", Permission::User)]);
        let last = fs::read(&path).unwrap();
        file.freeze();
        file.write(&[]);
        file.touch();
        assert_eq!(fs::read(&path).unwrap(), last);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_version_2_file_with_pages_is_flattened_in_order() {
        let v2 = r#"{"schemaVersion":2,"tabs":[{"name":"A","shell":"cmd","cwd":"C:\\","page":0},{"name":"B","shell":"cmd","cwd":"C:\\","page":1},{"name":"C","shell":"cmd","cwd":"C:\\","page":0}],"pages":[{"panes":[0,2,null,null],"layout":2,"focusedPane":0},{"panes":[1,null,null,null],"layout":1,"focusedPane":0}],"currentPage":1,"administratorSessions":0}"#;
        let layout = parse(v2.as_bytes()).unwrap();
        assert_eq!(layout.schema_version, SCHEMA_VERSION);
        let names: Vec<_> = layout.tabs.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["A", "C", "B"]);
        assert_eq!(layout.panes, [Some(2), None, None, None]);
        assert_eq!((layout.layout, layout.focused_pane), (1, 0));
        let first = v2.replace(r#""currentPage":1"#, r#""currentPage":0"#);
        assert_eq!(
            parse(first.as_bytes()).unwrap().panes,
            [Some(0), Some(1), None, None]
        );
    }

    #[test]
    fn a_version_3_file_gets_equal_dividers() {
        let v3 = r#"{"schemaVersion":3,"tabs":[],"panes":[null,null,null,null],"layout":2,"focusedPane":0,"administratorSessions":0}"#;
        let layout = parse(v3.as_bytes()).unwrap();
        assert_eq!(layout.schema_version, SCHEMA_VERSION);
        assert_eq!((layout.col_split, layout.row_split), (500, 500));
        let v4 = v3.replace(
            r#""schemaVersion":3"#,
            r#""schemaVersion":4,"colSplit":300,"rowSplit":700"#,
        );
        let kept = parse(v4.as_bytes()).unwrap();
        assert_eq!((kept.col_split, kept.row_split), (300, 700));
        // Out of range dividers make the file unusable.
        assert!(parse(v4.replace("300", "100").as_bytes()).is_none());
    }

    #[test]
    fn a_version_4_file_loads_and_a_version_5_one_can_hold_ssh_tabs() {
        let v4 = r#"{"schemaVersion":4,"tabs":[{"name":"A","shell":"cmd","cwd":"C:\\"}],"panes":[0,null,null,null],"layout":1,"focusedPane":0,"colSplit":500,"rowSplit":500,"administratorSessions":0}"#;
        let layout = parse(v4.as_bytes()).unwrap();
        assert_eq!(layout.schema_version, SCHEMA_VERSION);
        assert_eq!(layout.tabs[0].shell, Shell::Cmd);
        let id = "6f1c2a3e-8b44-4c55-9d66-0a1b2c3d4e5f";
        let v5 = v4
            .replace(r#""schemaVersion":4"#, r#""schemaVersion":5"#)
            .replace(r#""shell":"cmd""#, &format!(r#""shell":"ssh:{id}""#));
        let saved = parse(v5.as_bytes()).unwrap();
        assert_eq!(saved.tabs[0].shell, Shell::Ssh(id.into()));
    }

    #[test]
    fn pinned_tabs_name_their_host_session_and_stay_when_restoring_is_off() {
        let mut hosted = session("h", Permission::User);
        (hosted.pinned, hosted.hosted) = (true, true);
        let mut waiting = session("w", Permission::User);
        waiting.pinned = true;
        let sessions = [session("a", Permission::User), hosted, waiting];
        let tabs = arrangement(&["a", "h", "w"], [Some("h"), None, None, None]);
        let all = compose(&tabs, &sessions, true);
        assert_eq!(all.tabs.len(), 3);
        assert_eq!(all.tabs[1].host_session.as_deref(), Some("h"));
        assert!(all.tabs[2].pinned && all.tabs[2].host_session.is_none());
        let pinned = compose(&tabs, &sessions, false);
        let names: Vec<_> = pinned.tabs.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["Tab h", "Tab w"]);
        assert_eq!(pinned.panes, [Some(0), None, None, None]);
    }

    #[test]
    fn a_version_5_file_loads_with_nothing_pinned() {
        let v5 = r#"{"schemaVersion":5,"tabs":[{"name":"A","shell":"cmd","cwd":"C:\\"}],"panes":[0,null,null,null],"layout":1,"focusedPane":0,"colSplit":500,"rowSplit":500,"administratorSessions":0}"#;
        let layout = parse(v5.as_bytes()).unwrap();
        assert_eq!(layout.schema_version, SCHEMA_VERSION);
        assert!(!layout.tabs[0].pinned);
        assert_eq!(layout.tabs[0].host_session, None);
        let v6 = v5
            .replace(r#""schemaVersion":5"#, r#""schemaVersion":6"#)
            .replace(
                r#""cwd":"C:\\""#,
                r#""cwd":"C:\\","pinned":true,"hostSession":"x""#,
            );
        let saved = parse(v6.as_bytes()).unwrap();
        assert!(saved.tabs[0].pinned);
        assert_eq!(saved.tabs[0].host_session.as_deref(), Some("x"));
    }

    #[test]
    fn a_version_6_file_loads_with_no_saved_output_and_ordinary_tabs_name_theirs() {
        let v6 = r#"{"schemaVersion":6,"tabs":[{"name":"A","shell":"cmd","cwd":"C:\\","pinned":true}],"panes":[0,null,null,null],"layout":1,"focusedPane":0,"colSplit":500,"rowSplit":500,"administratorSessions":0}"#;
        let layout = parse(v6.as_bytes()).unwrap();
        assert_eq!(layout.schema_version, SCHEMA_VERSION);
        assert_eq!(layout.tabs[0].output, None);
        let id = "6f1c2a3e-8b44-4c55-9d66-0a1b2c3d4e5f";
        let mut pinned = session("p", Permission::User);
        pinned.pinned = true;
        let mut ssh = session("s", Permission::User);
        ssh.shell = Shell::Ssh("0b1c2a3e-8b44-4c55-9d66-0a1b2c3d4e5f".into());
        let sessions = [
            session(id, Permission::User),
            session("i", Permission::InheritedAdministrator),
            pinned,
            ssh,
        ];
        let layout = compose(
            &arrangement(&[id, "i", "p", "s"], [None, None, None, None]),
            &sessions,
            true,
        );
        let outputs: Vec<_> = layout.tabs.iter().map(|t| t.output.as_deref()).collect();
        assert_eq!(outputs, [Some(id), None, None, None]);
        let written = serde_json::to_string(&layout).unwrap();
        assert_eq!(
            parse(written.as_bytes()).unwrap().tabs[0].output.as_deref(),
            Some(id)
        );
    }

    #[test]
    fn an_unusable_file_is_set_aside_not_lost() {
        let good = r#"{"schemaVersion":1,"tabs":[],"panes":[null,null,null,null],"layout":1,"focusedPane":0,"administratorSessions":0}"#;
        assert!(parse(good.as_bytes()).is_some());
        for bad in [
            "{ not json".to_string(),
            good.replace(r#""schemaVersion":1"#, r#""schemaVersion":8"#),
            good.replace(
                r#""schemaVersion":1,"tabs":[]"#,
                r#""schemaVersion":7,"tabs":[{"name":"x","shell":"cmd","cwd":"C:\\","output":"..\\..\\x"}]"#,
            ),
            good.replace(r#""layout":1"#, r#""layout":3"#),
            good.replace(r#""focusedPane":0"#, r#""focusedPane":4"#),
            good.replace("[null,null,null,null]", "[0,null,null,null]"),
            good.replace("[null,null,null,null]", "[null,null]"),
            good.replace(
                r#""tabs":[]"#,
                r#""tabs":[{"name":"","shell":"cmd","cwd":"C:\\"}]"#,
            ),
            good.replace(
                r#""tabs":[]"#,
                r#""tabs":[{"name":"x","shell":"nope","cwd":"C:\\"}]"#,
            ),
        ] {
            let (root, path) = temp_file();
            fs::write(&path, &bad).unwrap();
            assert_eq!(LayoutFile::new(path.clone()).read(), None, "{bad}");
            assert!(!path.exists());
            let aside = path.with_extension("unusable.json");
            assert_eq!(fs::read_to_string(aside).unwrap(), bad);
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn many_changes_in_a_row_cause_one_save() {
        let (root, path) = temp_file();
        let file = LayoutFile::new(path);
        let (tx, rx) = std::sync::mpsc::channel();
        for _ in 0..20 {
            let tx = tx.clone();
            file.schedule(move || {
                let _ = tx.send(());
            });
        }
        drop(tx);
        let started = std::time::Instant::now();
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(started.elapsed() >= Duration::from_millis(900));
        // Every other sender was dropped unused.
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod parser_properties {
    use super::parse;
    use crate::proptest_support::any_json;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(crate::proptest_support::config())]

        /// This file is a convenience: anything wrong with it means no saved tabs.
        #[test]
        fn any_file_is_read_or_ignored(value in any_json(), bytes in proptest::collection::vec(any::<u8>(), 0..256)) {
            let _ = parse(&bytes);
            let _ = parse(&serde_json::to_vec(&value).unwrap());
            let file = serde_json::json!({ "schemaVersion": super::SCHEMA_VERSION, "tabs": value });
            let _ = parse(&serde_json::to_vec(&file).unwrap());
        }
    }
}
