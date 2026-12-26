//! The sending part of one stream (RFC 9000 sections 2.2, 3.1 and 4): the bytes
//! that the program wrote, cut into frames, and kept until the peer has them.
//!
//! Never absorbs the limits of the connection: `streams` gives how many new
//! bytes may go, and chooses which stream is next.

use super::frame::Frame;
use super::marks::{Marks, trim};
use super::varint;
use std::collections::VecDeque;

/// Why the program can't write to a stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteError {
    /// The program finished the stream or gave it up before.
    Ended,
    /// The peer doesn't want the rest, for this reason of the application.
    Stopped(u64),
}

/// How far a frame that has to arrive has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Delivery {
    /// It has to be sent, or sent again.
    Waiting,
    Sent,
    Acked,
}

/// The sending part of one stream.
#[derive(Clone, Debug)]
pub struct Sender {
    /// The peer has all bytes before it.
    start: u64,
    /// The bytes from `start` on that were written.
    bytes: VecDeque<u8>,
    /// How many bytes `bytes` may hold.
    capacity: usize,
    /// The first byte that was never sent.
    next: u64,
    /// The peer's limit.
    limit: u64,
    acked: Marks,
    /// What was sent, and lost since.
    lost: Marks,
    /// Set once the program finished the stream.
    fin: Option<Delivery>,
    /// Set once the stream was given up, with the code for the peer.
    reset: Option<(u64, Delivery)>,
    stopped: Option<u64>,
    /// The last limit that the peer was told is in the way.
    blocked_at: Option<u64>,
    /// A STREAM_DATA_BLOCKED frame has to be sent.
    pub(super) wants_blocked: bool,
    /// A write took less than the program had.
    is_short: bool,
}

impl Sender {
    pub fn new(limit: u64, capacity: usize) -> Sender {
        Sender {
            start: 0,
            bytes: VecDeque::new(),
            capacity,
            next: 0,
            limit,
            acked: Marks::default(),
            lost: Marks::default(),
            fin: None,
            reset: None,
            stopped: None,
            blocked_at: None,
            wants_blocked: false,
            is_short: false,
        }
    }

    /// The end of what was written.
    fn end(&self) -> u64 {
        self.start + self.bytes.len() as u64
    }

    /// The end of the bytes that the stream's limit lets go.
    fn allowed(&self) -> u64 {
        self.end().min(self.limit)
    }

    /// Takes as many bytes as there is room for, and tells how many.
    pub fn write(&mut self, data: &[u8]) -> Result<usize, WriteError> {
        if let Some(code) = self.stopped {
            return Err(WriteError::Stopped(code));
        }
        if self.fin.is_some() || self.reset.is_some() {
            return Err(WriteError::Ended);
        }
        let count = data.len().min(self.capacity.saturating_sub(self.bytes.len()));
        self.bytes.extend(&data[..count]);
        self.is_short = count < data.len();
        self.note_blocked();
        Ok(count)
    }

    /// No more bytes come after those that were written.
    pub fn finish(&mut self) -> Result<(), WriteError> {
        self.write(&[])?;
        self.fin = Some(Delivery::Waiting);
        Ok(())
    }

    /// Gives the stream up. Nothing happens if it was given up before, or if the
    /// peer has all of it.
    pub fn reset(&mut self, code: u64) {
        if self.reset.is_some() || self.is_done() {
            return;
        }
        self.reset = Some((code, Delivery::Waiting));
        self.bytes = VecDeque::new();
        (self.acked, self.lost) = (Marks::default(), Marks::default());
        self.wants_blocked = false;
    }

    /// The peer sent STOP_SENDING: gives the stream up with its code, as section
    /// 3.5 asks. Returns whether that is news for the program.
    pub fn on_stop(&mut self, code: u64) -> bool {
        if self.reset.is_some() || self.is_done() {
            return false;
        }
        self.stopped = Some(code);
        self.reset(code);
        true
    }

    /// The peer has everything, or knows that the stream was given up.
    pub fn is_done(&self) -> bool {
        match self.reset {
            Some((_, delivery)) => delivery == Delivery::Acked,
            None => self.fin == Some(Delivery::Acked) && self.bytes.is_empty(),
        }
    }

    /// Whether nothing is on its way: the peer has all that was written so far, and
    /// the end or the reset if there is one.
    pub fn has_arrived(&self) -> bool {
        self.is_done() || self.reset.is_none() && self.fin.is_none() && self.bytes.is_empty()
    }

    /// The peer raised the stream's limit. A lower one came late, and is ignored.
    pub fn on_limit(&mut self, limit: u64) {
        self.limit = self.limit.max(limit);
        self.note_blocked();
    }

    /// Remembers to tell the peer, once for each limit, that it is in the way.
    fn note_blocked(&mut self) {
        let is_blocked = self.reset.is_none() && self.next == self.limit && self.end() > self.limit;
        if !is_blocked {
            self.wants_blocked = false;
        } else if self.blocked_at != Some(self.limit) {
            self.blocked_at = Some(self.limit);
            self.wants_blocked = true;
        }
    }

    pub(super) fn limit(&self) -> u64 {
        self.limit
    }

    /// A STREAM_DATA_BLOCKED frame with this limit was lost.
    pub(super) fn on_blocked_lost(&mut self, limit: u64) {
        if limit == self.limit {
            self.blocked_at = None;
            self.note_blocked();
        }
    }

    /// Whether something that was sent before has to be sent again.
    pub fn has_lost(&self) -> bool {
        self.reset.is_none() && self.lost.next(self.start).is_some()
    }

    /// Whether there are bytes that were never sent and that the stream's limit
    /// lets go.
    pub fn has_new(&self) -> bool {
        self.reset.is_none() && self.next < self.allowed()
    }

    fn has_lone_fin(&self) -> bool {
        self.reset.is_none() && self.fin == Some(Delivery::Waiting) && self.next == self.end()
    }

    /// Whether `next_frame` has something to send. `credit` is how many new bytes
    /// the connection's limit lets go.
    pub fn can_send(&self, credit: u64) -> bool {
        self.has_lost() || self.has_lone_fin() || credit > 0 && self.has_new()
    }

    /// The next STREAM frame of at most `room` bytes, and how many of its bytes are
    /// new. What was lost comes first (section 13.3).
    pub fn next_frame(&mut self, stream: u64, room: usize, credit: u64) -> Option<(Frame, u64)> {
        if !self.can_send(credit) {
            return None;
        }
        let (from, to) = match self.lost.next(self.start) {
            Some(from) => (from, self.lost.run(from)),
            None => (self.next, self.allowed().min(self.next.saturating_add(credit))),
        };
        let offset_len = if from > 0 { varint::len(from).ok()? } else { 0 };
        let left = room.checked_sub(1 + varint::len(stream).ok()? + offset_len + 1)? + 1;
        let to = to.min(from + data_room(left));
        let fin = self.fin.is_some() && to == self.end();
        if from == to && !fin {
            return None;
        }
        let place = (from - self.start) as usize..(to - self.start) as usize;
        let data = self.bytes.range(place).copied().collect();
        self.lost.clear(from..to);
        let new = to.saturating_sub(self.next);
        self.next += new;
        if fin && self.fin == Some(Delivery::Waiting) {
            self.fin = Some(Delivery::Sent);
        }
        self.note_blocked();
        Some((Frame::Stream { stream, offset: from, fin, data }, new))
    }

    /// The peer has these bytes, and the end of the stream if `fin`. Returns
    /// whether a program that had more to write can go on.
    pub(super) fn on_acked(&mut self, offset: u64, len: u64, fin: bool) -> bool {
        if self.reset.is_some() {
            return false;
        }
        let end = (offset + len).min(self.next);
        self.acked.set(offset..end);
        self.lost.clear(offset..end);
        if fin {
            self.fin = Some(Delivery::Acked);
        }
        let start = self.acked.run(self.start);
        if start == self.start {
            return false;
        }
        self.bytes.drain(..(start - self.start) as usize);
        trim(&mut self.bytes);
        self.start = start;
        self.acked.forget_to(start);
        self.lost.forget_to(start);
        self.fin.is_none() && std::mem::take(&mut self.is_short)
    }

    /// A frame with these bytes was lost. Those that also went in a frame that
    /// arrived aren't sent again.
    pub(super) fn on_lost(&mut self, offset: u64, len: u64, fin: bool) {
        if self.reset.is_some() {
            return;
        }
        let end = (offset + len).min(self.next);
        self.lost.set(offset..end);
        let mut at = offset;
        while let Some(from) = self.acked.next(at).filter(|it| *it < end) {
            at = self.acked.run(from);
            self.lost.clear(from..at);
        }
        if fin && self.fin == Some(Delivery::Sent) {
            self.fin = Some(Delivery::Waiting);
        }
    }

    pub(super) fn wants_reset(&self) -> bool {
        self.reset.is_some_and(|it| it.1 == Delivery::Waiting)
    }

    /// The RESET_STREAM frame to send. Its final size is what was sent, since the
    /// peer has to count that against its limits (section 4.5).
    pub(super) fn reset_frame(&mut self, stream: u64) -> Option<Frame> {
        let (code, delivery) = self.reset.as_mut()?;
        *delivery = Delivery::Sent;
        Some(Frame::ResetStream { stream, code: *code, final_size: self.next })
    }

    pub(super) fn on_reset_end(&mut self, is_acked: bool) {
        if let Some((_, delivery)) = self.reset.as_mut().filter(|it| it.1 != Delivery::Acked) {
            *delivery = if is_acked { Delivery::Acked } else { Delivery::Waiting };
        }
    }
}

/// The most bytes that fit in `left` together with their own length.
fn data_room(left: usize) -> u64 {
    let room = |(width, most): (usize, usize)| left.saturating_sub(width).min(most);
    [(1, 0x3f), (2, 0x3fff), (4, 0x3fff_ffff)].map(room).into_iter().max().unwrap_or(0) as u64
}
