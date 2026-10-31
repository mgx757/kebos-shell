use crate::models::OutputChunk;
use std::collections::VecDeque;

const OUTPUT_LIMIT: usize = 512 * 1024;

// portable-pty creates ConPTY with INHERIT_CURSOR. Answer its first cursor
// query in the host, even when no xterm is mounted (background project runs).
// Consume the query so replaying history cannot send a duplicate reply.
pub(super) struct StartupCursor {
    pending: Vec<u8>,
    waiting: bool,
}

impl StartupCursor {
    pub(super) fn new() -> Self {
        Self {
            pending: vec![],
            waiting: cfg!(windows),
        }
    }

    pub(super) fn filter(&mut self, bytes: &[u8]) -> (Vec<u8>, bool) {
        if !self.waiting {
            return (bytes.to_vec(), false);
        }
        const QUERY: &[u8] = b"\x1b[6n";
        self.pending.extend_from_slice(bytes);
        if let Some(index) = self
            .pending
            .windows(QUERY.len())
            .position(|part| part == QUERY)
        {
            self.pending.drain(index..index + QUERY.len());
            self.waiting = false;
            return (std::mem::take(&mut self.pending), true);
        }
        let retained = (1..QUERY.len())
            .rev()
            .find(|&length| self.pending.ends_with(&QUERY[..length]))
            .unwrap_or(0);
        let emitted = self.pending.len() - retained;
        (self.pending.drain(..emitted).collect(), false)
    }
}

#[derive(Default)]
pub(super) struct OutputBuffer {
    pub(super) chunks: VecDeque<OutputChunk>,
    bytes: usize,
    seq: u64,
    pub(super) truncated: bool,
}

impl OutputBuffer {
    pub(super) fn push(&mut self, data: &[u8]) -> OutputChunk {
        self.seq += 1;
        let chunk = OutputChunk {
            seq: self.seq,
            data: data.to_vec(),
        };
        self.bytes += data.len();
        self.chunks.push_back(chunk.clone());
        while self.bytes > OUTPUT_LIMIT {
            if let Some(old) = self.chunks.pop_front() {
                self.bytes -= old.data.len();
                self.truncated = true;
            } else {
                break;
            }
        }
        chunk
    }
}
