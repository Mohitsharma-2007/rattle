//! The stream that a WebSocket over HTTP/2 (RFC 8441) hands to its handler:
//! two queues between the connection's thread, which alone reads and writes
//! the socket, and the handler's thread, which sees a `Wire` as it does over
//! HTTP/1.1.
//!
//! Owns: `Pipe` (the two queues and what each side has said), `End` (the
//! handler's side, a `Wire`) and `start` (the handler's thread).
//! Never absorbs: HTTP/2. `h2.rs` moves bytes between a `Pipe` and its
//! stream, and decides when the stream ends.
//!
//! The properties it keeps, tested in `tests/tunnel.rs`:
//! - **The connection's thread never waits here.** `push`, `send`, `taken`,
//!   `cut` and `finished` take the lock for a copy and return. Only the
//!   handler's side waits, in `read` for bytes and in `write` for room.
//! - **Both queues are bounded.** What waits for the handler is bounded by
//!   the stream's flow-control window, since no byte is released before the
//!   handler has read it. What the handler wrote and the client has not
//!   taken is at most `OUT_ROOM`: a `write` past that waits, for as long as
//!   the `Wire`'s write timeout says.
//! - **Every byte that is pushed is counted in `taken` once**, whatever
//!   happens to it: read by the handler, thrown away because the handler's
//!   side is gone or the stream was cut, or left in the queue when either
//!   happens. `h2.rs` releases what `taken` gives, so the stream's place is
//!   never held by bytes that nobody will read.
//! - After `cut` a read and a write fail at once (`ConnectionReset`,
//!   `BrokenPipe`), also one that was waiting. After the client's end a read
//!   gives what is left and then 0, and a write still works.

use http::response::{Takeover, Wire};
use std::collections::VecDeque;
use std::io::{self, ErrorKind, Read, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How much a handler may have written that the client has not been sent.
pub(crate) const OUT_ROOM: usize = 64 * 1024;

#[derive(Default)]
struct State {
    /// From the client, not yet read by the handler.
    inbound: VecDeque<u8>,
    /// Bytes of the client that the handler has read, or that will never be
    /// read, since `taken` was last asked.
    taken: usize,
    /// The client has ended its side: a read gives 0 once `inbound` is empty.
    ended: bool,
    /// From the handler, not yet sent to the client.
    outbound: Vec<u8>,
    /// The stream is gone: nothing more comes or goes.
    cut: bool,
    /// The handler's side is gone: nobody reads `inbound` any more.
    dropped: bool,
    /// The handler's thread has ended, and whether by a panic.
    finished: Option<bool>,
    read_timeout: Option<Duration>,
    write_timeout: Option<Duration>,
}

/// The two queues of one WebSocket, shared by the connection's thread and the handler's.
#[derive(Default)]
pub(crate) struct Pipe {
    state: Mutex<State>,
    /// Bytes came, the client ended, or the stream was cut.
    readable: Condvar,
    /// Room was made, or the stream was cut.
    writable: Condvar,
    /// The handler's thread has ended.
    over: Condvar,
}

impl Pipe {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Bytes from the client, and whether they are its last.
    pub(crate) fn push(&self, data: &[u8], end: bool) {
        let mut state = self.state();
        if state.cut || state.dropped {
            state.taken += data.len();
        } else {
            state.inbound.extend(data);
        }
        state.ended |= end;
        self.readable.notify_all();
    }

    /// How many of the client's bytes are done with since the last call: the connection's thread releases them.
    pub(crate) fn taken(&self) -> usize {
        std::mem::take(&mut self.state().taken)
    }

    /// Gives `send` what the handler wrote; it says how much of it went, and that much is gone from the queue. Returns
    /// that, and how much is left.
    pub(crate) fn send<E>(&self, send: impl FnOnce(&[u8]) -> Result<usize, E>) -> Result<(usize, usize), E> {
        let mut state = self.state();
        if state.outbound.is_empty() {
            return Ok((0, 0));
        }
        let sent = send(&state.outbound)?.min(state.outbound.len());
        state.outbound.drain(..sent);
        if sent > 0 {
            self.writable.notify_all();
        }
        Ok((sent, state.outbound.len()))
    }

    /// The stream is gone. What waits in either queue is thrown away, and both sides of the handler fail from now on.
    pub(crate) fn cut(&self) {
        let mut state = self.state();
        state.cut = true;
        state.taken += state.inbound.len();
        state.inbound.clear();
        state.outbound.clear();
        self.readable.notify_all();
        self.writable.notify_all();
    }

    /// Whether the handler's thread has ended, and if so whether by a panic.
    pub(crate) fn finished(&self) -> Option<bool> {
        self.state().finished
    }

    /// Waits until the handler's thread has ended.
    pub(crate) fn wait(&self) {
        let mut state = self.state();
        while state.finished.is_none() {
            state = self.over.wait(state).unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }

    /// The handler's side is gone: what it did not read never will be.
    fn drop_end(&self) {
        let mut state = self.state();
        state.dropped = true;
        state.taken += state.inbound.len();
        state.inbound.clear();
    }

    fn finish(&self, panicked: bool) {
        self.drop_end();
        self.state().finished = Some(panicked);
        self.over.notify_all();
    }
}

/// The handler's side of a `Pipe`: the `Wire` that `Response::switching` hands over.
pub(crate) struct End(Arc<Pipe>);

impl Drop for End {
    fn drop(&mut self) {
        self.0.drop_end();
    }
}

/// Waits on `condition` until it is told or `deadline` has come: false when the deadline came first.
fn wait_on<'a>(condition: &Condvar, state: MutexGuard<'a, State>, deadline: Option<Instant>) -> (MutexGuard<'a, State>, bool) {
    let Some(deadline) = deadline else {
        return (condition.wait(state).unwrap_or_else(|poisoned| poisoned.into_inner()), true);
    };
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return (state, false);
    }
    let (state, _) = condition.wait_timeout(state, left).unwrap_or_else(|poisoned| poisoned.into_inner());
    (state, true)
}

impl Read for End {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut state = self.0.state();
        let deadline = state.read_timeout.and_then(|wait| Instant::now().checked_add(wait));
        loop {
            if state.cut {
                return Err(ErrorKind::ConnectionReset.into());
            }
            if !state.inbound.is_empty() || buf.is_empty() {
                let n = buf.len().min(state.inbound.len());
                for (to, from) in buf.iter_mut().zip(state.inbound.drain(..n)) {
                    *to = from;
                }
                state.taken += n;
                return Ok(n);
            }
            if state.ended {
                return Ok(0);
            }
            let (next, in_time) = wait_on(&self.0.readable, state, deadline);
            if !in_time {
                return Err(ErrorKind::TimedOut.into());
            }
            state = next;
        }
    }
}

impl Write for End {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut state = self.0.state();
        let deadline = state.write_timeout.and_then(|wait| Instant::now().checked_add(wait));
        loop {
            if state.cut {
                return Err(ErrorKind::BrokenPipe.into());
            }
            let room = OUT_ROOM.saturating_sub(state.outbound.len());
            if room > 0 || buf.is_empty() {
                let n = buf.len().min(room);
                state.outbound.extend_from_slice(&buf[..n]);
                return Ok(n);
            }
            let (next, in_time) = wait_on(&self.0.writable, state, deadline);
            if !in_time {
                return Err(ErrorKind::TimedOut.into());
            }
            state = next;
        }
    }

    /// What is written is sent by the connection's thread when it next looks.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Wire for End {
    fn set_read_timeout(&self, wait: Option<Duration>) -> io::Result<()> {
        self.0.state().read_timeout = wait;
        Ok(())
    }

    fn set_write_timeout(&self, wait: Option<Duration>) -> io::Result<()> {
        self.0.state().write_timeout = wait;
        Ok(())
    }
}

/// Starts the handler's thread: `then` runs with its side of `pipe` and the bytes that came before the answer. When
/// it returns or panics the pipe says so (`finished`). `Err` when the system has no thread to give; `then` has not
/// run then.
pub(crate) fn start(pipe: &Arc<Pipe>, then: Takeover, early: Vec<u8>, write_timeout: Duration) -> io::Result<()> {
    pipe.state().write_timeout = Some(write_timeout);
    let (ours, theirs) = (Arc::clone(pipe), Arc::clone(pipe));
    let job = move || {
        let end = End(theirs);
        let panicked = catch_unwind(AssertUnwindSafe(move || then(Box::new(end), early))).is_err();
        ours.finish(panicked);
    };
    std::thread::Builder::new().spawn(job).map(drop)
}
