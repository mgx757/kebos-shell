//! The record of what agents asked: time, tool, session id and the verdict.
//! Never the arguments' text or the output. Every call goes to the diagnostics
//! log and today's health report; the last [`KEPT`] stay in memory for the
//! "Recent calls" list.
use crate::health::reports::{self, Count};
use parking_lot::Mutex;
use serde::Serialize;
use std::collections::VecDeque;

/// Calls kept for the settings page.
pub const KEPT: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// Unix milliseconds.
    pub at: u64,
    pub tool: String,
    pub session: Option<String>,
    pub allowed: bool,
    /// Allowed without a dialog, by "Allow for 10 minutes" or an
    /// always-allowed command.
    pub granted: bool,
}

#[derive(Default)]
pub struct Audit {
    recent: Mutex<VecDeque<Entry>>,
}

/// What the app itself did to a connection, logged in place of a tool.
pub const DISCONNECTED: &str = "disconnected";

/// Tool names are fixed by us; anything else an agent sends is logged as one word.
fn known(tool: &str) -> &str {
    if super::tools::NAMES.contains(&tool) || [DISCONNECTED, super::question::CALL].contains(&tool)
    {
        tool
    } else {
        "unknown"
    }
}

impl Audit {
    pub fn record(&self, at: u64, tool: &str, session: Option<&str>, allowed: bool) {
        self.record_call(at, tool, session, allowed, false);
    }

    /// [`Self::record`], noting whether the user's earlier answer allowed it.
    pub fn record_call(
        &self,
        at: u64,
        tool: &str,
        session: Option<&str>,
        allowed: bool,
        granted: bool,
    ) {
        let tool = known(tool);
        let granted = granted && allowed;
        // A session id is one this app made; an agent's own text is not logged.
        let session = session.filter(|id| id.len() <= 64 && id.bytes().all(is_id_byte));
        tracing::info!(
            tool,
            session = session.unwrap_or("-"),
            allowed,
            granted,
            "mcp call"
        );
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
            granted,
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
    fn the_list_keeps_the_newest_two_hundred() {
        let audit = Audit::default();
        for at in 0..(KEPT as u64 + 10) {
            audit.record(at, "list_ports", None, true);
        }
        let recent = audit.recent();
        assert_eq!(recent.len(), KEPT);
        assert_eq!(recent[0].at, KEPT as u64 + 9);
    }

    #[test]
    fn calls_allowed_without_asking_are_marked() {
        let audit = Audit::default();
        audit.record_call(1, "run_command", Some("s1"), true, true);
        audit.record_call(2, "run_command", Some("s1"), false, true);
        audit.record(3, "run_command", Some("s1"), true);
        let recent = audit.recent();
        assert!(!recent[0].granted);
        assert!(!recent[1].granted, "a refusal is never marked");
        assert!(recent[2].granted);
    }
}
