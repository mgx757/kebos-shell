use crate::models::OutputChunk;
use parking_lot::{Condvar, Mutex};
use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};

/// Also what a tab keeps across a restart (`scrollback::PER_SESSION`).
const OUTPUT_LIMIT: usize = 1024 * 1024;

#[derive(Default)]
pub(super) struct OutputBuffer {
    pub(super) chunks: VecDeque<OutputChunk>,
    bytes: usize,
    seq: u64,
    pub(super) truncated: bool,
}

impl OutputBuffer {
    /// The sequence number of the newest chunk (0 before any output).
    pub(super) fn last_seq(&self) -> u64 {
        self.seq
    }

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

    /// The chunks after `after`, up to `max` bytes (at least one chunk, so a
    /// reader can always move on). Returns the sequence number of the last one
    /// returned, or `after` when there is nothing new. A reader that fell behind
    /// the history limit gets what is left.
    pub(super) fn since(&self, after: u64, max: usize) -> (u64, Vec<u8>) {
        let mut seq = after;
        let mut data = Vec::new();
        for chunk in self.chunks.iter().filter(|c| c.seq > after) {
            if !data.is_empty() && data.len() + chunk.data.len() > max {
                break;
            }
            data.extend_from_slice(&chunk.data);
            seq = chunk.seq;
        }
        (seq, data)
    }

    /// The sequence number to read from so that at most `backlog` bytes of
    /// history come first: the newest chunks that fit, or all if they do.
    pub(super) fn start_for(&self, backlog: usize) -> u64 {
        let mut total = 0usize;
        let mut start = self.seq;
        for chunk in self.chunks.iter().rev() {
            total += chunk.data.len();
            if total > backlog {
                break;
            }
            start = chunk.seq - 1;
        }
        start
    }
}

#[cfg(test)]
mod buffer_tests {
    use super::OutputBuffer;

    fn filled(sizes: &[usize]) -> OutputBuffer {
        let mut buffer = OutputBuffer::default();
        for (i, size) in sizes.iter().enumerate() {
            buffer.push(&vec![i as u8; *size]);
        }
        buffer
    }

    #[test]
    fn since_returns_what_is_new_and_nothing_twice() {
        let buffer = filled(&[3, 3, 3]);
        assert_eq!(buffer.since(0, 100), (3, vec![0, 0, 0, 1, 1, 1, 2, 2, 2]));
        assert_eq!(buffer.since(3, 100), (3, vec![]));
        assert_eq!(buffer.since(1, 100), (3, vec![1, 1, 1, 2, 2, 2]));
    }

    #[test]
    fn since_stops_at_a_chunk_boundary_but_always_moves_on() {
        let buffer = filled(&[4, 4, 4]);
        assert_eq!(buffer.since(0, 8), (2, vec![0, 0, 0, 0, 1, 1, 1, 1]));
        // One chunk larger than the limit still goes out whole.
        assert_eq!(buffer.since(0, 2), (1, vec![0, 0, 0, 0]));
    }

    #[test]
    fn a_reader_that_fell_behind_gets_what_is_left() {
        let mut buffer = filled(&[600 * 1024, 600 * 1024]);
        // The first chunk was dropped by the history limit.
        assert_eq!(buffer.chunks.front().map(|c| c.seq), Some(2));
        assert!(buffer.truncated);
        let (seq, data) = buffer.since(0, usize::MAX);
        assert_eq!((seq, data.len()), (2, 600 * 1024));
        buffer.push(&[9]);
        assert_eq!(buffer.since(2, 10).0, 3);
    }

    #[test]
    fn start_for_keeps_the_backlog_small() {
        let buffer = filled(&[4, 4, 4]);
        assert_eq!(buffer.start_for(100), 0);
        assert_eq!(buffer.start_for(8), 1);
        assert_eq!(buffer.start_for(4), 2);
        // Even the newest chunk alone is too big: start after it, so only new output follows.
        assert_eq!(buffer.start_for(3), 3);
        assert_eq!(OutputBuffer::default().start_for(10), 0);
    }
}

/// Receives one frame (see [`frame`]); returns false once the receiver is gone.
pub type FrameSink = Arc<dyn Fn(Vec<u8>) -> bool + Send + Sync>;

/// A coalesced batch is sent 8 ms after its first byte, or at once at 256 KiB.
/// Every frame costs the page an IPC round trip, so a flood sends few large ones.
pub(super) const FLUSH_AFTER: Duration = Duration::from_millis(8);
pub(super) const FLUSH_BYTES: usize = 256 * 1024;
/// The reader pauses while more than this is sent but not acknowledged...
pub(super) const HIGH_WATER: u64 = 1024 * 1024;
/// ...until it falls under this.
pub(super) const LOW_WATER: u64 = 256 * 1024;

/// One output frame: the sequence number of its last chunk (little-endian u64),
/// then the raw bytes.
pub fn frame(seq: u64, data: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(8 + data.len());
    frame.extend_from_slice(&seq.to_le_bytes());
    frame.extend_from_slice(data);
    frame
}

#[derive(Default)]
struct StreamState {
    /// The attached receiver, if any. Without one nothing is queued or throttled.
    sink: Option<FrameSink>,
    /// Increases with every attach, so stale detaches and flushers are ignored.
    subscription: u64,
    pending: Vec<u8>,
    pending_seq: u64,
    pending_since: Option<Instant>,
    /// (sequence number, bytes sent up to and including that frame).
    in_flight: VecDeque<(u64, u64)>,
    sent: u64,
    acked: u64,
    paused: bool,
    closed: bool,
}

impl StreamState {
    fn outstanding(&self) -> u64 {
        self.sent.saturating_sub(self.acked) + self.pending.len() as u64
    }
}

/// A session's live output to an attached frontend: a coalescer that a flusher
/// thread drains, plus flow control the reader thread obeys.
#[derive(Default)]
pub(super) struct OutputStream {
    state: Mutex<StreamState>,
    changed: Condvar,
}

impl OutputStream {
    /// Queues bytes for the attached receiver. Called with the output buffer
    /// locked, so nothing falls between a snapshot and the live stream.
    pub(super) fn push(&self, seq: u64, data: &[u8]) {
        let mut state = self.state.lock();
        if state.sink.is_none() || state.closed {
            return;
        }
        state.pending.extend_from_slice(data);
        state.pending_seq = seq;
        state.pending_since.get_or_insert_with(Instant::now);
        drop(state);
        self.changed.notify_all();
    }

    /// Replaces the receiver. `snapshot` is the (sequence number, length) of the
    /// history frame the caller sends next. Returns the new subscription.
    pub(super) fn attach(&self, sink: FrameSink, snapshot: Option<(u64, usize)>) -> u64 {
        let mut state = self.state.lock();
        let subscription = state.subscription + 1;
        let closed = state.closed;
        *state = StreamState {
            sink: Some(sink),
            subscription,
            closed,
            ..StreamState::default()
        };
        if let Some((seq, length)) = snapshot {
            state.sent = length as u64;
            state.in_flight.push_back((seq, length as u64));
        }
        drop(state);
        self.changed.notify_all();
        subscription
    }

    /// Detaches `subscription`, or whatever is attached when `None`.
    pub(super) fn detach(&self, subscription: Option<u64>) {
        let mut state = self.state.lock();
        if subscription.is_none_or(|s| s == state.subscription) {
            state.sink = None;
            state.pending = Vec::new();
            state.pending_since = None;
            state.in_flight.clear();
            state.sent = 0;
            state.acked = 0;
        }
        drop(state);
        self.changed.notify_all();
    }

    /// The receiver has processed every frame up to `seq`.
    pub(super) fn ack(&self, seq: u64) {
        let mut state = self.state.lock();
        while let Some(&(frame_seq, total)) = state.in_flight.front() {
            if frame_seq > seq {
                break;
            }
            state.acked = total;
            state.in_flight.pop_front();
        }
        drop(state);
        self.changed.notify_all();
    }

    /// The session is gone: release the reader and end the flusher.
    pub(super) fn close(&self) {
        self.state.lock().closed = true;
        self.changed.notify_all();
    }

    /// Blocks the reader while too much is unacknowledged. Never blocks when
    /// nothing is attached.
    pub(super) fn wait_for_room(&self) {
        let mut state = self.state.lock();
        loop {
            if state.closed || state.sink.is_none() {
                state.paused = false;
                return;
            }
            let outstanding = state.outstanding();
            if state.paused {
                if outstanding < LOW_WATER {
                    state.paused = false;
                    return;
                }
            } else if outstanding > HIGH_WATER {
                state.paused = true;
            } else {
                return;
            }
            self.changed.wait(&mut state);
        }
    }

    /// The flusher thread of one subscription: sends coalesced frames in order
    /// until the subscription is replaced, detached or the session closes.
    pub(super) fn run_flusher(&self, subscription: u64) {
        loop {
            let mut state = self.state.lock();
            loop {
                if state.closed || state.sink.is_none() || state.subscription != subscription {
                    return;
                }
                if let Some(since) = state.pending_since {
                    let due = since + FLUSH_AFTER;
                    if state.pending.len() >= FLUSH_BYTES || Instant::now() >= due {
                        break;
                    }
                    self.changed.wait_until(&mut state, due);
                } else {
                    self.changed.wait(&mut state);
                }
            }
            let data = std::mem::take(&mut state.pending);
            let seq = state.pending_seq;
            state.pending_since = None;
            state.sent += data.len() as u64;
            let sent = state.sent;
            state.in_flight.push_back((seq, sent));
            let sink = state.sink.clone();
            drop(state);
            let delivered = sink.is_some_and(|sink| sink(frame(seq, &data)));
            if !delivered {
                self.detach(Some(subscription));
                return;
            }
        }
    }

    #[cfg(test)]
    pub(super) fn paused(&self) -> bool {
        self.state.lock().paused
    }
}
