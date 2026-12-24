//! The MCP server for AI agents (Claude Code, Codex) that run in the user's
//! tabs. `oluza-shell.exe --mcp` is a thin stdio bridge (`bridge`); it talks to
//! the running app over a private named pipe (`server`) that exists only while
//! the "AI agents" setting is on. The read-only tools (`tools`) show only what
//! the window shows; the actions also need "Allow actions" and the user's
//! approval each time (`approval`). See section 3b of the threat model. The
//! questions Claude Code and Codex ask by themselves take the same way
//! (`question`, 3g).
//!
//! The JSON-RPC subset MCP needs over stdio (`initialize`, `ping`, `tools/list`,
//! `tools/call`) is written by hand rather than with the `rmcp` crate: it would
//! add a large dependency tree (async runtime glue, schema generation and proc
//! macros) to a program whose bridge is a few hundred lines, and every crate in
//! the executable is code that runs with the user's token and has to be audited.
pub mod approval;
pub mod audit;
#[cfg(windows)]
pub mod bridge;
pub mod frame;
pub mod protocol;
pub mod question;
#[cfg(windows)]
pub mod server;
pub mod text;
pub mod tools;

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// Calls an agent may make per second.
pub const CALLS_PER_SECOND: usize = 20;

/// A sliding window of the last second's calls.
#[derive(Default)]
pub struct Limiter {
    calls: VecDeque<Instant>,
}

impl Limiter {
    /// Whether a call at `now` is within the limit; counts it if so.
    pub fn allow(&mut self, now: Instant) -> bool {
        while self
            .calls
            .front()
            .is_some_and(|at| now.saturating_duration_since(*at) >= Duration::from_secs(1))
        {
            self.calls.pop_front();
        }
        if self.calls.len() >= CALLS_PER_SECOND {
            return false;
        }
        self.calls.push_back(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twenty_calls_a_second_and_no_more() {
        let mut limiter = Limiter::default();
        let start = Instant::now();
        assert!((0..20).all(|_| limiter.allow(start)));
        assert!(!limiter.allow(start + Duration::from_millis(999)));
        assert!(limiter.allow(start + Duration::from_secs(1)));
    }
}
