//! Stream states and flow control for the server side of one HTTP/2
//! connection (RFC 9113 sections 5.1, 5.1.1, 5.1.2, 5.2 and 6.9).
//!
//! Pure bookkeeping: the caller decodes frames with `crate::frame`, tells
//! `Streams` what arrived or what it wants to send, and acts on the answer.
//! A `FrameError::Stream` closes that stream here, and the caller sends
//! RST_STREAM with its code; a `FrameError::Connection` ends the connection
//! with GOAWAY. Nothing here reads a clock or a socket.
//!
//! The server never pushes (it advertises SETTINGS_ENABLE_PUSH 0 and a client
//! cannot push), so the reserved states never occur: only client-opened,
//! odd-numbered streams exist. A closed stream is forgotten: one numbered at
//! or below the highest stream the client opened reads as closed.

use std::collections::BTreeMap;

use crate::frame::{ErrorCode, Frame, FrameError, MAX_WINDOW};

/// The initial size of every window until SETTINGS change it, and of the
/// connection windows for good (section 6.9.2).
pub const DEFAULT_WINDOW: u32 = 65_535;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    Open,
    /// The server has sent END_STREAM; the client may still send.
    HalfClosedLocal,
    /// The client has sent END_STREAM; the server may still send.
    HalfClosedRemote,
    Closed,
}

/// A flow-control window. It may go below zero when SETTINGS shrink the
/// initial size after data was sent (section 6.9.2), and never above 2^31-1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Window(i64);

impl Window {
    fn take(&mut self, n: u32) -> bool {
        if n as i64 > self.0 {
            return false;
        }
        self.0 -= n as i64;
        true
    }

    fn grow(&mut self, by: i64) -> bool {
        let next = self.0 + by;
        if next > MAX_WINDOW as i64 {
            return false;
        }
        self.0 = next;
        true
    }
}

#[derive(Debug)]
struct Stream {
    state: State,
    /// What the server may still send on this stream.
    send: Window,
    /// What the client may still send on this stream.
    recv: Window,
    /// Bytes received on this stream and not yet given back with `release`.
    unreleased: u32,
}

#[derive(Debug)]
pub struct Streams {
    streams: BTreeMap<u32, Stream>,
    /// The highest stream identifier the client has used (section 5.1.1).
    last_peer: u32,
    /// Our SETTINGS_MAX_CONCURRENT_STREAMS.
    max_concurrent: u32,
    /// Our SETTINGS_INITIAL_WINDOW_SIZE: the client's send window per stream.
    local_initial: u32,
    /// The client's SETTINGS_INITIAL_WINDOW_SIZE: our send window per stream.
    peer_initial: u32,
    send: Window,
    recv: Window,
    /// Bytes received on the connection and not yet given back.
    unreleased: u32,
}

impl Streams {
    /// `max_concurrent` and `local_initial` are the values this server
    /// advertises in its SETTINGS frame.
    pub fn new(max_concurrent: u32, local_initial: u32) -> Streams {
        Streams {
            streams: BTreeMap::new(),
            last_peer: 0,
            max_concurrent,
            local_initial,
            peer_initial: DEFAULT_WINDOW,
            send: Window(DEFAULT_WINDOW as i64),
            recv: Window(DEFAULT_WINDOW as i64),
            unreleased: 0,
        }
    }

    pub fn state(&self, id: u32) -> State {
        match self.streams.get(&id) {
            Some(s) => s.state,
            None if id % 2 == 1 && id <= self.last_peer => State::Closed,
            None => State::Idle,
        }
    }

    /// The highest stream the client opened, for GOAWAY's last stream.
    pub fn last_peer(&self) -> u32 {
        self.last_peer
    }

    /// Streams that count against SETTINGS_MAX_CONCURRENT_STREAMS: open or
    /// half-closed (section 5.1.2).
    pub fn active(&self) -> usize {
        self.streams.len()
    }

    /// Closes `id` and returns the stream error the caller answers with
    /// RST_STREAM.
    fn fail(&mut self, id: u32, code: ErrorCode) -> FrameError {
        self.streams.remove(&id);
        FrameError::Stream(id, code)
    }

    fn close_if_done(&mut self, id: u32) {
        if self.streams.get(&id).map(|s| s.state) == Some(State::Closed) {
            self.streams.remove(&id);
        }
    }

    /// A HEADERS frame (with its CONTINUATIONs) arrived on `id`: a new request,
    /// or trailers, which must end the stream (section 8.1).
    pub fn recv_headers(&mut self, id: u32, end_stream: bool) -> Result<(), FrameError> {
        let Some(s) = self.streams.get_mut(&id) else {
            if id % 2 == 0 || id <= self.last_peer {
                // A client stream must be odd and higher than every one before it;
                // a closed one is never reopened (section 5.1.1).
                return Err(FrameError::Connection(ErrorCode::PROTOCOL_ERROR));
            }
            // Opening `id` closes every idle stream below it.
            self.last_peer = id;
            if self.streams.len() as u64 >= self.max_concurrent as u64 {
                return Err(FrameError::Stream(id, ErrorCode::REFUSED_STREAM));
            }
            let state = if end_stream { State::HalfClosedRemote } else { State::Open };
            let stream = Stream {
                state,
                send: Window(self.peer_initial as i64),
                recv: Window(self.local_initial as i64),
                unreleased: 0,
            };
            self.streams.insert(id, stream);
            return Ok(());
        };
        match s.state {
            State::Open | State::HalfClosedLocal if !end_stream => Err(self.fail(id, ErrorCode::PROTOCOL_ERROR)),
            State::Open => {
                s.state = State::HalfClosedRemote;
                Ok(())
            }
            State::HalfClosedLocal => {
                s.state = State::Closed;
                self.close_if_done(id);
                Ok(())
            }
            _ => Err(self.fail(id, ErrorCode::STREAM_CLOSED)),
        }
    }

    /// A DATA frame arrived on `id`. `flow_len` is its whole payload length,
    /// padding included (section 6.9.1): the frame's length field, which is
    /// what `frame::decode` used minus `frame::HEADER_LEN`.
    ///
    /// The connection window is charged even when the stream is refused, so
    /// the caller gives those bytes back with `release`.
    pub fn recv_data(&mut self, id: u32, flow_len: u32, end_stream: bool) -> Result<(), FrameError> {
        if self.state(id) == State::Idle {
            return Err(FrameError::Connection(ErrorCode::PROTOCOL_ERROR));
        }
        if !self.recv.take(flow_len) {
            return Err(FrameError::Connection(ErrorCode::FLOW_CONTROL_ERROR));
        }
        self.unreleased += flow_len;
        let Some(s) = self.streams.get_mut(&id) else {
            return Err(FrameError::Stream(id, ErrorCode::STREAM_CLOSED));
        };
        match s.state {
            State::Open | State::HalfClosedLocal => {}
            _ => return Err(self.fail(id, ErrorCode::STREAM_CLOSED)),
        }
        if !s.recv.take(flow_len) {
            return Err(self.fail(id, ErrorCode::FLOW_CONTROL_ERROR));
        }
        s.unreleased += flow_len;
        if end_stream {
            s.state = if s.state == State::Open { State::HalfClosedRemote } else { State::Closed };
            self.close_if_done(id);
        }
        Ok(())
    }

    /// DATA of `flow_len` octets arrived on a stream that is not kept (one
    /// above the last stream of a GOAWAY that was sent): it still counts
    /// against the connection's window (section 6.8), and is given straight
    /// back, so the caller sends a WINDOW_UPDATE of `flow_len` for stream 0.
    pub(crate) fn recv_dropped_data(&mut self, flow_len: u32) -> Result<(), FrameError> {
        if !self.recv.take(flow_len) {
            return Err(FrameError::Connection(ErrorCode::FLOW_CONTROL_ERROR));
        }
        self.recv.grow(flow_len as i64);
        Ok(())
    }

    /// The application has taken `n` bytes of `id`'s data (or, for `id` 0 or
    /// a stream already gone, bytes the connection was charged for). Returns
    /// the WINDOW_UPDATE frames that give the room back.
    pub fn release(&mut self, id: u32, n: u32) -> Result<Vec<Frame>, FrameError> {
        if n == 0 {
            return Ok(Vec::new());
        }
        if n > self.unreleased {
            return Err(FrameError::Connection(ErrorCode::INTERNAL_ERROR));
        }
        let mut frames = Vec::new();
        if let Some(s) = self.streams.get_mut(&id) {
            if n > s.unreleased {
                return Err(FrameError::Connection(ErrorCode::INTERNAL_ERROR));
            }
            s.unreleased -= n;
            // Once the client has ended the stream it sends nothing more, so its
            // window needs no update.
            if s.state != State::HalfClosedRemote {
                s.recv.grow(n as i64);
                frames.push(Frame::WindowUpdate { stream: id, increment: n });
            }
        }
        self.unreleased -= n;
        self.recv.grow(n as i64);
        frames.insert(0, Frame::WindowUpdate { stream: 0, increment: n });
        Ok(frames)
    }

    /// Opens the connection's receive window by `by` beyond the 65,535 every
    /// connection starts with; the caller sends the matching WINDOW_UPDATE.
    pub fn widen_recv(&mut self, by: u32) {
        self.recv.grow(by as i64);
    }

    /// RST_STREAM arrived on `id`.
    pub fn recv_reset(&mut self, id: u32) -> Result<(), FrameError> {
        if self.state(id) == State::Idle {
            return Err(FrameError::Connection(ErrorCode::PROTOCOL_ERROR));
        }
        self.streams.remove(&id);
        Ok(())
    }

    /// WINDOW_UPDATE arrived; `id` 0 is the connection.
    pub fn recv_window_update(&mut self, id: u32, increment: u32) -> Result<(), FrameError> {
        if id == 0 {
            return match self.send.grow(increment as i64) {
                true => Ok(()),
                false => Err(FrameError::Connection(ErrorCode::FLOW_CONTROL_ERROR)),
            };
        }
        match self.state(id) {
            State::Idle => Err(FrameError::Connection(ErrorCode::PROTOCOL_ERROR)),
            // Allowed for a short while after the stream closed; ignored.
            State::Closed => Ok(()),
            _ => {
                let s = self.streams.get_mut(&id).expect("an open stream is stored");
                if s.send.grow(increment as i64) {
                    Ok(())
                } else {
                    Err(self.fail(id, ErrorCode::FLOW_CONTROL_ERROR))
                }
            }
        }
    }

    /// The client's SETTINGS changed SETTINGS_INITIAL_WINDOW_SIZE: every
    /// stream's send window moves by the difference (section 6.9.2).
    pub fn recv_initial_window(&mut self, size: u32) -> Result<(), FrameError> {
        let delta = size as i64 - self.peer_initial as i64;
        for s in self.streams.values_mut() {
            if !s.send.grow(delta) {
                return Err(FrameError::Connection(ErrorCode::FLOW_CONTROL_ERROR));
            }
        }
        self.peer_initial = size;
        Ok(())
    }

    /// How many DATA bytes the server may send on `id` now.
    pub fn send_capacity(&self, id: u32) -> u32 {
        match self.streams.get(&id) {
            Some(s) if matches!(s.state, State::Open | State::HalfClosedRemote) => {
                s.send.0.min(self.send.0).max(0) as u32
            }
            _ => 0,
        }
    }

    fn sending(&mut self, id: u32) -> Result<&mut Stream, FrameError> {
        match self.streams.get_mut(&id) {
            Some(s) if matches!(s.state, State::Open | State::HalfClosedRemote) => Ok(s),
            _ => Err(FrameError::Connection(ErrorCode::INTERNAL_ERROR)),
        }
    }

    fn end_local(&mut self, id: u32) {
        if let Some(s) = self.streams.get_mut(&id) {
            s.state = if s.state == State::Open { State::HalfClosedLocal } else { State::Closed };
        }
        self.close_if_done(id);
    }

    /// The server sends HEADERS on `id`: the response head, or trailers.
    pub fn send_headers(&mut self, id: u32, end_stream: bool) -> Result<(), FrameError> {
        self.sending(id)?;
        if end_stream {
            self.end_local(id);
        }
        Ok(())
    }

    /// The server sends `len` DATA bytes on `id`; `len` must fit
    /// `send_capacity(id)`.
    pub fn send_data(&mut self, id: u32, len: u32, end_stream: bool) -> Result<(), FrameError> {
        if len > self.send_capacity(id) {
            return Err(FrameError::Connection(ErrorCode::INTERNAL_ERROR));
        }
        let s = self.sending(id)?;
        s.send.take(len);
        self.send.take(len);
        if end_stream {
            self.end_local(id);
        }
        Ok(())
    }

    /// The server resets `id` (after a stream error of its own).
    pub fn send_reset(&mut self, id: u32) {
        self.streams.remove(&id);
    }
}
