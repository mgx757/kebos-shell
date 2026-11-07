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

/// Version 2 added terminal pages: version 1 is one page holding every tab.
pub const SCHEMA_VERSION: u32 = 2;
const PANES: usize = 4;
/// The engine's limit on running sessions.
const MAX_TABS: usize = 32;
/// Terminal pages the frontend offers.
const MAX_PAGES: usize = 6;
const DEBOUNCE: Duration = Duration::from_secs(1);

/// One terminal page as the frontend reports it.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PageArrangement {
    pub panes: [Option<String>; PANES],
    pub layout: u8,
    pub focused_pane: u8,
}

/// What the frontend reports whenever the tabs, pages or panels change.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Arrangement {
    /// Session ids, in tab order.
    pub tabs: Vec<String>,
    /// Each tab's page index, in tab order.
    pub tab_pages: Vec<u8>,
    pub pages: Vec<PageArrangement>,
    pub current_page: u8,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SavedTab {
    pub name: String,
    pub shell: Shell,
    pub cwd: String,
    /// Index in `pages`.
    pub page: u8,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SavedPage {
    /// Each panel's index in `tabs`.
    pub panes: [Option<usize>; PANES],
    pub layout: u8,
    pub focused_pane: u8,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SavedLayout {
    pub schema_version: u32,
    pub tabs: Vec<SavedTab>,
    pub pages: Vec<SavedPage>,
    pub current_page: u8,
    /// Open when this was written, and deliberately left out of `tabs`.
    pub administrator_sessions: usize,
}

/// One page as `restore_sessions` gives it back.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RestoredPage {
    /// Session ids, one per panel.
    pub panes: Vec<Option<String>>,
    pub layout: u8,
    pub focused_pane: u8,
}

impl Default for RestoredPage {
    fn default() -> Self {
        Self {
            panes: vec![None; PANES],
            layout: 1,
            focused_pane: 0,
        }
    }
}

/// What `restore_sessions` gives the frontend.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoredLayout {
    /// In tab order.
    pub sessions: Vec<SessionInfo>,
    /// Each session's page index.
    pub session_pages: Vec<u8>,
    pub pages: Vec<RestoredPage>,
    pub current_page: u8,
    pub administrator_sessions: usize,
    /// Saved tabs that could not be started (a shell that was uninstalled).
    pub failed: usize,
}

fn valid_tab_name(name: &str) -> bool {
    (1..=60).contains(&name.chars().count()) && !name.chars().any(char::is_control)
}

fn usable(layout: &SavedLayout) -> bool {
    let page_ok = |page: &SavedPage| {
        matches!(page.layout, 1 | 2 | 4)
            && usize::from(page.focused_pane) < PANES
            && page
                .panes
                .iter()
                .flatten()
                .all(|&index| index < layout.tabs.len())
    };
    (1..=MAX_PAGES).contains(&layout.pages.len())
        && usize::from(layout.current_page) < layout.pages.len()
        && layout.pages.iter().all(page_ok)
        && layout.tabs.len() <= MAX_TABS
        && layout
            .tabs
            .iter()
            .all(|t| valid_tab_name(&t.name) && usize::from(t.page) < layout.pages.len())
}

/// One upgrade step: the raw JSON of version `from` to version `from + 1`. An
/// entry that isn't what the version had is left for the deserializer to refuse.
fn migrate(from: u32, mut value: Value) -> Option<Value> {
    match from {
        // One page holding every tab, shown.
        1 => {
            let fields = value.as_object_mut()?;
            let page = serde_json::json!({
                "panes": fields.remove("panes")?,
                "layout": fields.remove("layout")?,
                "focusedPane": fields.remove("focusedPane")?,
            });
            for tab in fields.get_mut("tabs")?.as_array_mut()? {
                if let Some(tab) = tab.as_object_mut() {
                    tab.insert("page".into(), 0.into());
                }
            }
            fields.insert("pages".into(), Value::Array(vec![page]));
            fields.insert("currentPage".into(), 0.into());
            fields.insert("schemaVersion".into(), 2.into());
            Some(value)
        }
        _ => None,
    }
}

fn parse(data: &[u8]) -> Option<SavedLayout> {
    let mut value: Value = serde_json::from_slice(data).ok()?;
    let found = u32::try_from(value.get("schemaVersion")?.as_u64()?).ok()?;
    if !(1..=SCHEMA_VERSION).contains(&found) {
        return None;
    }
    for version in found..SCHEMA_VERSION {
        value = migrate(version, value)?;
    }
    serde_json::from_value(value).ok().filter(usable)
}

/// Composes the file's contents: what the frontend arranged, as it is right now.
/// A page left with no saved tab (only administrator sessions, say) is dropped,
/// except the first.
pub fn compose(arrangement: &Arrangement, sessions: &[SessionInfo]) -> SavedLayout {
    let saved = |session: &&SessionInfo| {
        session.project_id.is_none()
            && session.permission != Permission::Administrator
            && session.status == SessionStatus::Running
    };
    let reported = arrangement.pages.len().clamp(1, MAX_PAGES);
    let page_of = |id: &String| {
        let position = arrangement.tabs.iter().position(|tab| tab == id);
        position
            .and_then(|i| arrangement.tab_pages.get(i))
            .map(|&page| usize::from(page))
            .filter(|&page| page < reported)
            .unwrap_or(0)
    };
    let tabs: Vec<&SessionInfo> = arrangement
        .tabs
        .iter()
        .filter_map(|id| sessions.iter().find(|s| &s.id == id))
        .filter(saved)
        .collect();
    // Old page index to new, for the pages that keep a tab.
    let kept: Vec<usize> = (0..reported)
        .filter(|&page| page == 0 || tabs.iter().any(|s| page_of(&s.id) == page))
        .collect();
    let new_index = |page: usize| kept.iter().position(|&p| p == page).unwrap_or(0);
    let pages = kept
        .iter()
        .map(|&index| match arrangement.pages.get(index) {
            Some(page) => SavedPage {
                panes: page.panes.clone().map(|pane| {
                    pane.and_then(|id| tabs.iter().position(|session| session.id == id))
                }),
                layout: page.layout,
                focused_pane: page.focused_pane,
            },
            None => SavedPage {
                panes: [None; PANES],
                layout: 1,
                focused_pane: 0,
            },
        })
        .collect();
    // The page on screen, or the nearest kept one before it.
    let current = usize::from(arrangement.current_page);
    let current_page = kept.iter().rposition(|&p| p <= current).unwrap_or(0);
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
                page: u8::try_from(new_index(page_of(&session.id))).unwrap_or(0),
            })
            .collect(),
        pages,
        current_page: u8::try_from(current_page).unwrap_or(0),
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
    engine: OnceLock<Weak<Engine>>,
}

impl LayoutFile {
    pub fn new(path: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            path,
            arrangement: Mutex::new(None),
            pending: AtomicBool::new(false),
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

    /// For when the user turns restoring off.
    pub fn discard(&self) {
        self.freeze();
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
        let layout = compose(&arrangement, sessions);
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
        }
    }

    fn page(panes: [Option<&str>; 4]) -> PageArrangement {
        PageArrangement {
            panes: panes.map(|p| p.map(String::from)),
            layout: 2,
            focused_pane: 1,
        }
    }

    fn arrangement(tabs: &[&str], panes: [Option<&str>; 4]) -> Arrangement {
        Arrangement {
            tabs: tabs.iter().map(|t| t.to_string()).collect(),
            tab_pages: vec![0; tabs.len()],
            pages: vec![page(panes)],
            current_page: 0,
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
        );
        assert_eq!(layout.tabs[0].name, "Tab b");
        assert_eq!(layout.tabs[0].cwd, r"D:\moved");
        assert_eq!(layout.tabs[1].cwd, r"C:\start");
        assert_eq!(layout.pages[0].panes, [Some(1), Some(0), None, None]);
        assert_eq!(
            (layout.pages[0].layout, layout.pages[0].focused_pane),
            (2, 1)
        );
    }

    #[test]
    fn tabs_keep_their_pages_and_a_page_with_nothing_saved_goes() {
        let sessions = [
            session("a", Permission::User),
            session("admin", Permission::Administrator),
            session("c", Permission::User),
        ];
        let layout = compose(
            &Arrangement {
                tabs: vec!["a".into(), "admin".into(), "c".into()],
                tab_pages: vec![0, 1, 2],
                pages: vec![
                    page([Some("a"), None, None, None]),
                    page([Some("admin"), None, None, None]),
                    page([Some("c"), None, None, None]),
                ],
                current_page: 2,
            },
            &sessions,
        );
        // Page 2 held only the administrator session, so page 3 is now page 2.
        assert_eq!(layout.pages.len(), 2);
        let pages: Vec<_> = layout.tabs.iter().map(|t| t.page).collect();
        assert_eq!(pages, [0, 1]);
        assert_eq!(layout.pages[1].panes, [Some(1), None, None, None]);
        assert_eq!(layout.current_page, 1);
    }

    #[test]
    fn a_version_1_file_loads_as_one_page() {
        let v1 = r#"{"schemaVersion":1,"tabs":[{"name":"Server","shell":"cmd","cwd":"C:\\"},{"name":"Tests","shell":"powershell","cwd":"D:\\"}],"panes":[1,0,null,null],"layout":2,"focusedPane":1,"administratorSessions":1}"#;
        let layout = parse(v1.as_bytes()).unwrap();
        assert_eq!(layout.schema_version, SCHEMA_VERSION);
        assert_eq!(layout.tabs.len(), 2);
        assert!(layout.tabs.iter().all(|t| t.page == 0));
        assert_eq!(
            layout.pages,
            [SavedPage {
                panes: [Some(1), Some(0), None, None],
                layout: 2,
                focused_pane: 1,
            }]
        );
        assert_eq!((layout.current_page, layout.administrator_sessions), (0, 1));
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
        );
        let names: Vec<_> = layout.tabs.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["Tab a", "Tab inherited"]);
        assert_eq!(layout.pages[0].panes, [None, Some(0), None, None]);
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
    fn an_unusable_file_is_set_aside_not_lost() {
        let good = r#"{"schemaVersion":2,"tabs":[],"pages":[{"panes":[null,null,null,null],"layout":1,"focusedPane":0}],"currentPage":0,"administratorSessions":0}"#;
        assert!(parse(good.as_bytes()).is_some());
        let tab = |fields: &str| good.replace(r#""tabs":[]"#, &format!(r#""tabs":[{fields}]"#));
        for bad in [
            "{ not json".to_string(),
            good.replace(r#""schemaVersion":2"#, r#""schemaVersion":3"#),
            good.replace(r#""schemaVersion":2"#, r#""schemaVersion":0"#),
            good.replace(r#""layout":1"#, r#""layout":3"#),
            good.replace(r#""focusedPane":0"#, r#""focusedPane":4"#),
            good.replace("[null,null,null,null]", "[0,null,null,null]"),
            good.replace("[null,null,null,null]", "[null,null]"),
            good.replace(r#""currentPage":0"#, r#""currentPage":1"#),
            good.replace(
                r#""pages":[{"panes":[null,null,null,null],"layout":1,"focusedPane":0}]"#,
                r#""pages":[]"#,
            ),
            tab(r#"{"name":"","shell":"cmd","cwd":"C:\\","page":0}"#),
            tab(r#"{"name":"x","shell":"nope","cwd":"C:\\","page":0}"#),
            tab(r#"{"name":"x","shell":"cmd","cwd":"C:\\","page":1}"#),
            tab(r#"{"name":"x","shell":"cmd","cwd":"C:\\"}"#),
            // Version 1 with what a version 1 file lacks.
            r#"{"schemaVersion":1,"tabs":[],"layout":1,"focusedPane":0,"administratorSessions":0}"#
                .to_string(),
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
