// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The lines that wait to be sent. A push takes a lock that is only ever held for a moment, and never waits for room.

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The most lines that wait.
pub const MAX_LINES: usize = 8192;
/// The most bytes of them.
pub const MAX_QUEUE: usize = 8 * 1024 * 1024;
/// The longest line that is sent. A longer one is dropped.
pub const MAX_LINE: usize = 64 * 1024;
/// The most lines in one request, and the bytes after which no more are added.
pub(crate) const BATCH: usize = 512;
const BATCH_BYTES: usize = 1024 * 1024;

#[derive(Default)]
struct State {
    lines: VecDeque<String>,
    bytes: usize,
    closing: bool,
    finished: bool,
}

pub(crate) struct Queue {
    state: Mutex<State>,
    changed: Condvar,
}

impl Queue {
    pub(crate) fn new() -> Queue {
        Queue { state: Mutex::new(State::default()), changed: Condvar::new() }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// False if the line is too long, if there is no room, or if nobody will send it any more.
    pub(crate) fn push(&self, line: &str) -> bool {
        let mut state = self.lock();
        let full = state.lines.len() >= MAX_LINES || state.bytes + line.len() > MAX_QUEUE;
        if state.closing || full || line.len() > MAX_LINE {
            return false;
        }
        state.bytes += line.len();
        state.lines.push_back(line.to_string());
        if state.lines.len() == BATCH {
            self.changed.notify_all();
        }
        true
    }

    /// Waits until `ready` or `until`.
    fn wait(&self, until: Instant, ready: impl Fn(&State) -> bool) -> MutexGuard<'_, State> {
        let mut state = self.lock();
        while !ready(&state) {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            state = self.changed.wait_timeout(state, left).unwrap_or_else(|poisoned| poisoned.into_inner()).0;
        }
        state
    }

    /// Waits for a whole batch, `until` or the end. True at the end.
    pub(crate) fn wait_for_batch(&self, until: Instant) -> bool {
        self.wait(until, |state| state.closing || state.lines.len() >= BATCH).closing
    }

    /// Waits for `time` or the end.
    pub(crate) fn pause(&self, time: Duration) {
        drop(self.wait(Instant::now() + time, |state| state.closing));
    }

    pub(crate) fn closing(&self) -> bool {
        self.lock().closing
    }

    /// The lines for one request; none if there are none.
    pub(crate) fn take(&self) -> Vec<String> {
        let mut state = self.lock();
        let (mut batch, mut bytes) = (Vec::new(), 0);
        while batch.len() < BATCH && bytes < BATCH_BYTES {
            let Some(line) = state.lines.pop_front() else { break };
            bytes += line.len();
            batch.push(line);
        }
        state.bytes -= bytes;
        batch
    }

    pub(crate) fn close(&self) {
        self.lock().closing = true;
        self.changed.notify_all();
    }

    /// The sender has ended. Returns how many lines it left.
    pub(crate) fn finish(&self) -> usize {
        let mut state = self.lock();
        (state.closing, state.finished) = (true, true);
        self.changed.notify_all();
        state.lines.len()
    }

    /// Waits for `finish`, at most `limit`.
    pub(crate) fn finished(&self, limit: Duration) -> bool {
        self.wait(Instant::now() + limit, |state| state.finished).finished
    }
}
