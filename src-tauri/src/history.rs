//! Short usage history of running projects: the last 10 minutes of samples,
//! kept in memory only. A project's history ends when it stops.
use parking_lot::Mutex;
use serde::Serialize;
use std::collections::{HashMap, VecDeque};

/// 300 samples at 2 s each.
pub const CAPACITY: usize = 300;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistorySample {
    pub cpu: f32,
    pub memory: u64,
    pub process_count: usize,
}

#[derive(Default)]
pub struct History(Mutex<HashMap<String, VecDeque<HistorySample>>>);

impl History {
    /// Adds a sample, dropping the oldest once the buffer holds `CAPACITY`.
    pub fn push(&self, project_id: &str, sample: HistorySample) {
        let mut all = self.0.lock();
        let ring = all.entry(project_id.into()).or_default();
        if ring.len() >= CAPACITY {
            ring.pop_front();
        }
        ring.push_back(sample);
    }

    /// Oldest first.
    pub fn get(&self, project_id: &str) -> Vec<HistorySample> {
        self.0
            .lock()
            .get(project_id)
            .map(|ring| ring.iter().copied().collect())
            .unwrap_or_default()
    }

    /// Clears every project that is not in `running`.
    pub fn keep_only(&self, running: &[&str]) {
        self.0.lock().retain(|id, _| running.contains(&id.as_str()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(n: u64) -> HistorySample {
        HistorySample {
            cpu: n as f32,
            memory: n,
            process_count: 1,
        }
    }

    #[test]
    fn the_buffer_wraps_at_300_and_keeps_the_newest() {
        let history = History::default();
        for n in 0..(CAPACITY as u64 + 20) {
            history.push("p", sample(n));
        }
        let all = history.get("p");
        assert_eq!(all.len(), CAPACITY);
        assert_eq!(all.first().map(|s| s.memory), Some(20));
        assert_eq!(all.last().map(|s| s.memory), Some(CAPACITY as u64 + 19));
    }

    #[test]
    fn history_is_cleared_when_a_project_stops() {
        let history = History::default();
        history.push("a", sample(1));
        history.push("b", sample(2));
        history.keep_only(&["a"]);
        assert_eq!(history.get("a").len(), 1);
        assert!(history.get("b").is_empty());
        history.keep_only(&[]);
        assert!(history.get("a").is_empty());
    }
}
