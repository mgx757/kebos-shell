//! The record of what agents asked: time, tool, session id and the verdict.
//! Never the arguments' text or the output. Every call goes to the diagnostics
//! log and today's health report; the last [`KEPT`] stay in memory for the
//! "Recent calls" list.
use crate::health::reports::{self, Count};
use parking_lot::Mutex;
use serde::Serialize;
use std::collections::VecDeque;

/// Calls kept for the settings page.
pub const KEPT: usize = 50;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// Unix milliseconds.
    pub at: u64,
    pub tool: String,
    pub session: Option<String>,
    pub allowed: bool,
}

#[derive(Default)]
pub struct Audit {
    recent: Mutex<VecDeque<Entry>>,
}

/// What the app itself did to a connection, logged in place of a tool.
pub const DISCONNECTED: &str = "disconnected";

/// Tool names are fixed by us; anything else an agent sends is logged as one word.
fn known(tool: &str) -> &str {
    if super::tools::NAMES.contains(&tool) || tool == DISCONNECTED {
        tool
    } else {
        "unknown"
    }
}

impl Audit {
    pub fn record(&self, at: u64, tool: &str, session: Option<&str>, allowed: bool) {
        let tool = known(tool);
        // A session id is one this app made; an agent's own text is not logged.
        let session = session.filter(|id| id.len() <= 64 && id.bytes().all(is_id_byte));
        tracing::info!(tool, session = session.unwrap_or("-"), allowed, "mcp call");
        reports::note(Count::McpCall);
        if !allowed {
            reports::note(Count::McpRefusal);
        }
        let mut recent = self.recent.lock();
        if recent.len() == KEPT {
            recent.pop_front();
        }
        recent.push_back(Entry {
            at,
            tool: tool.into(),
            session: session.map(str::to_owned),
            allowed,
        });
    }

    /// The newest first, for the settings page's "Recent calls".
    pub fn recent(&self) -> Vec<Entry> {
        self.recent.lock().iter().rev().cloned().collect()
    }
}

fn is_id_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_tools_and_plain_ids_are_recorded() {
        let audit = Audit::default();
        audit.record(1, "list_sessions", None, true);
        audit.record(2, "rm -rf secret", Some("abc 123\n"), false);
        audit.record(3, "read_output", Some("abc-123"), true);
        let recent = audit.recent();
        assert_eq!(recent[0].session.as_deref(), Some("abc-123"));
        assert_eq!(recent[1].tool, "unknown");
        assert_eq!(recent[1].session, None);
        assert!(!recent[1].allowed);
    }

    #[test]
    fn the_list_keeps_the_newest_fifty() {
        let audit = Audit::default();
        for at in 0..60 {
            audit.record(at, "list_ports", None, true);
        }
        let recent = audit.recent();
        assert_eq!(recent.len(), KEPT);
        assert_eq!(recent[0].at, 59);
    }
}
