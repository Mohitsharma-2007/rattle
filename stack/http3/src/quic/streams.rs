//! All streams of a connection (RFC 9000 sections 2 to 4 and 19): which exist,
//! how many each side may open, and how many bytes may go on each and on all of
//! them together.
//!
//! The caller gives it the frames of each packet that it opened (`on_frame`),
//! asks it for the frames of the next packet (`next_frame`), and keeps a
//! `SentFrame` of each until it knows whether the packet arrived.
//!
//! Its memory is limited by what this side allows, whatever the peer does: the
//! streams by the limits on their number, unread bytes by `initial_max_data`, and
//! bytes on their way by the send buffer of each stream.
//!
//! Never absorbs CRYPTO frames, which belong to no stream, nor what the bytes of
//! a stream mean.

use super::Side;
use super::error::{ErrorCode, TransportError};
use super::frame::{Direction, Frame, MAX_STREAMS};
use super::params::Params;
use super::receive::{Counted, Read, Receiver, is_worth_telling};
use super::send::{Sender, WriteError};
use super::varint;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;

const DIRECTIONS: [Direction; 2] = [Direction::Bidirectional, Direction::Unidirectional];

/// The most bytes of a frame that isn't a STREAM frame: a type and three integers.
const CONTROL_ROOM: usize = 1 + 3 * 8;

/// Who opened a stream (section 2.1).
pub fn initiator(stream: u64) -> Side {
    if stream & 1 == 0 { Side::Client } else { Side::Server }
}

pub fn direction(stream: u64) -> Direction {
    if stream & 2 == 0 { Direction::Bidirectional } else { Direction::Unidirectional }
}

fn id(initiator: Side, direction: Direction, index: u64) -> u64 {
    index << 2 | (direction as u64) << 1 | (initiator == Side::Server) as u64
}

/// Why the program can't do something with a stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamError {
    /// There is no such stream, or both sides are done with it.
    Closed,
    /// The stream goes only the other way.
    WrongDirection,
    /// The program finished the stream or gave it up before.
    Ended,
    /// The peer doesn't want the rest, for this reason of the application.
    Stopped(u64),
}

impl std::fmt::Display for StreamError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StreamError::Closed => f.write_str("the stream is closed"),
            StreamError::WrongDirection => f.write_str("the stream goes only the other way"),
            StreamError::Ended => f.write_str("the stream was finished or given up"),
            StreamError::Stopped(code) => write!(f, "the peer stopped the stream with code {code:#x}"),
        }
    }
}

impl std::error::Error for StreamError {}

impl From<WriteError> for StreamError {
    fn from(error: WriteError) -> StreamError {
        match error {
            WriteError::Ended => StreamError::Ended,
            WriteError::Stopped(code) => StreamError::Stopped(code),
        }
    }
}

/// What to remember of a frame until its packet arrives or is lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SentFrame {
    Data { stream: u64, offset: u64, len: u64, fin: bool },
    ResetStream { stream: u64 },
    StopSending { stream: u64, code: u64 },
    MaxData { limit: u64 },
    MaxStreamData { stream: u64, limit: u64 },
    MaxStreams { direction: Direction, limit: u64 },
    DataBlocked { limit: u64 },
    StreamDataBlocked { stream: u64, limit: u64 },
    StreamsBlocked { direction: Direction, limit: u64 },
}

impl SentFrame {
    /// `None` for a frame that isn't about streams.
    pub fn of(frame: &Frame) -> Option<SentFrame> {
        Some(match *frame {
            Frame::Stream { stream, offset, fin, ref data } => {
                SentFrame::Data { stream, offset, len: data.len() as u64, fin }
            }
            Frame::ResetStream { stream, .. } => SentFrame::ResetStream { stream },
            Frame::StopSending { stream, code } => SentFrame::StopSending { stream, code },
            Frame::MaxData { limit } => SentFrame::MaxData { limit },
            Frame::MaxStreamData { stream, limit } => SentFrame::MaxStreamData { stream, limit },
            Frame::MaxStreams { direction, limit } => SentFrame::MaxStreams { direction, limit },
            Frame::DataBlocked { limit } => SentFrame::DataBlocked { limit },
            Frame::StreamDataBlocked { stream, limit } => SentFrame::StreamDataBlocked { stream, limit },
            Frame::StreamsBlocked { direction, limit } => SentFrame::StreamsBlocked { direction, limit },
            _ => return None,
        })
    }
}

/// One stream. A part that the stream doesn't have, or that is over, is `None`.
#[derive(Clone, Debug)]
struct Stream {
    sender: Option<Sender>,
    receiver: Option<Receiver>,
}

impl Stream {
    fn has_control(&self) -> bool {
        self.sender.as_ref().is_some_and(|it| it.wants_reset() || it.wants_blocked)
            || self.receiver.as_ref().is_some_and(|it| it.stop.is_some() || it.wants_limit)
    }

    fn control(&mut self, stream: u64) -> Option<Frame> {
        if let Some(it) = &mut self.receiver {
            if let Some(code) = it.stop.take() {
                return Some(Frame::StopSending { stream, code });
            }
            if it.wants_limit {
                return Some(Frame::MaxStreamData { stream, limit: it.raise_limit() });
            }
        }
        let it = self.sender.as_mut()?;
        if it.wants_reset() {
            return it.reset_frame(stream);
        }
        std::mem::take(&mut it.wants_blocked).then(|| Frame::StreamDataBlocked { stream, limit: it.limit() })
    }
}

/// The streams of one direction that this side opens.
#[derive(Clone, Copy, Debug, Default)]
struct Local {
    opened: u64,
    /// The peer's limit.
    limit: u64,
    /// The last limit that the peer was told is in the way.
    blocked_at: Option<u64>,
    wants_blocked: bool,
}

/// The streams of one direction that the peer opens.
#[derive(Clone, Copy, Debug, Default)]
struct Remote {
    opened: u64,
    /// How many the program has taken with `accept`.
    accepted: u64,
    closed: u64,
    /// How many may be open at once.
    most: u64,
    /// The limit that the peer was told.
    limit: u64,
    wants_limit: bool,
}

/// How many bytes the peer may send on all streams together.
#[derive(Clone, Copy, Debug)]
struct Incoming {
    received: u64,
    /// Read by the program, or dropped.
    consumed: u64,
    window: u64,
    /// The limit that the peer was told.
    limit: u64,
    wants_limit: bool,
}

/// How many bytes this side may send on all streams together.
#[derive(Clone, Copy, Debug)]
struct Outgoing {
    sent: u64,
    /// The peer's limit.
    limit: u64,
    /// The last limit that the peer was told is in the way.
    blocked_at: Option<u64>,
}

/// The streams of a connection.
#[derive(Clone, Debug)]
pub struct Streams {
    side: Side,
    ours: Params,
    theirs: Params,
    send_buffer: usize,
    streams: BTreeMap<u64, Stream>,
    local: [Local; 2],
    remote: [Remote; 2],
    incoming: Incoming,
    outgoing: Outgoing,
    /// Streams with a frame to send that isn't a STREAM frame.
    control: BTreeSet<u64>,
    /// Streams with a STREAM frame to send, if the connection's limit allows it.
    sendable: BTreeSet<u64>,
    /// The stream that sent last. The next in turn comes after it.
    last_sent: u64,
    readable: BTreeSet<u64>,
    writable: BTreeSet<u64>,
}

impl Streams {
    /// `ours` are the transport parameters that this side sends. Their limits are
    /// also how many streams the peer may have open at once, and how many unread
    /// bytes it may send, at any time. `send_buffer` is how many bytes each stream
    /// holds that the peer hasn't acknowledged.
    ///
    /// Until `on_params` nothing may be sent.
    pub fn new(side: Side, ours: &Params, send_buffer: usize) -> Streams {
        let remote = |most: u64| Remote { most, limit: most, ..Remote::default() };
        let window = ours.initial_max_data;
        Streams {
            side,
            ours: ours.clone(),
            theirs: Params::default(),
            send_buffer,
            streams: BTreeMap::new(),
            local: [Local::default(); 2],
            remote: [remote(ours.initial_max_streams_bidi), remote(ours.initial_max_streams_uni)],
            incoming: Incoming { received: 0, consumed: 0, window, limit: window, wants_limit: false },
            outgoing: Outgoing { sent: 0, limit: 0, blocked_at: None },
            control: BTreeSet::new(),
            sendable: BTreeSet::new(),
            last_sent: 0,
            readable: BTreeSet::new(),
            writable: BTreeSet::new(),
        }
    }

    /// The peer's transport parameters came. A client that sends 0-RTT first gives
    /// those it remembers, and then the new ones. A new limit under a remembered
    /// one closes the connection (section 7.4.1).
    pub fn on_params(&mut self, theirs: &Params) -> Result<(), TransportError> {
        let limits = |it: &Params| {
            [
                it.initial_max_data,
                it.initial_max_stream_data_bidi_local,
                it.initial_max_stream_data_bidi_remote,
                it.initial_max_stream_data_uni,
                it.initial_max_streams_bidi,
                it.initial_max_streams_uni,
            ]
        };
        if limits(&self.theirs).iter().zip(limits(theirs)).any(|(old, new)| new < *old) {
            return Err(TransportError { code: ErrorCode::PROTOCOL_VIOLATION, frame_type: 0 });
        }
        self.theirs = theirs.clone();
        self.outgoing.limit = self.outgoing.limit.max(theirs.initial_max_data);
        self.raise_streams(Direction::Bidirectional, theirs.initial_max_streams_bidi);
        self.raise_streams(Direction::Unidirectional, theirs.initial_max_streams_uni);
        for stream in self.streams.keys().copied().collect::<Vec<_>>() {
            let limit = self.first_send_limit(stream);
            self.with_sender(stream, |it| it.on_limit(limit));
        }
        Ok(())
    }

    /// The peer's limit for a new stream. "Local" in a parameter's name means
    /// opened by the side that sent it (section 18.2).
    fn first_send_limit(&self, stream: u64) -> u64 {
        match direction(stream) {
            Direction::Unidirectional => self.theirs.initial_max_stream_data_uni,
            Direction::Bidirectional if initiator(stream) == self.side => {
                self.theirs.initial_max_stream_data_bidi_remote
            }
            Direction::Bidirectional => self.theirs.initial_max_stream_data_bidi_local,
        }
    }

    fn receive_window(&self, stream: u64) -> u64 {
        match direction(stream) {
            Direction::Unidirectional => self.ours.initial_max_stream_data_uni,
            Direction::Bidirectional if initiator(stream) == self.side => self.ours.initial_max_stream_data_bidi_local,
            Direction::Bidirectional => self.ours.initial_max_stream_data_bidi_remote,
        }
    }

    fn can_be_sent_on(&self, stream: u64) -> bool {
        direction(stream) == Direction::Bidirectional || initiator(stream) == self.side
    }

    fn can_be_received_on(&self, stream: u64) -> bool {
        direction(stream) == Direction::Bidirectional || initiator(stream) != self.side
    }

    fn insert(&mut self, stream: u64) {
        let sender = Sender::new(self.first_send_limit(stream), self.send_buffer);
        let sender = self.can_be_sent_on(stream).then_some(sender);
        let receiver = self.can_be_received_on(stream).then(|| Receiver::new(self.receive_window(stream)));
        self.streams.insert(stream, Stream { sender, receiver });
    }

    // What the program does.

    /// Opens a stream. `None` if the peer allows no more now; it is told once that
    /// this side wants more.
    pub fn open(&mut self, direction: Direction) -> Option<u64> {
        let local = &mut self.local[direction as usize];
        if local.opened >= local.limit {
            if local.blocked_at != Some(local.limit) {
                local.blocked_at = Some(local.limit);
                local.wants_blocked = true;
            }
            return None;
        }
        let stream = id(self.side, direction, local.opened);
        local.opened += 1;
        self.insert(stream);
        Some(stream)
    }

    /// The next stream that the peer opened, in the order of their numbers.
    pub fn accept(&mut self, direction: Direction) -> Option<u64> {
        let remote = &mut self.remote[direction as usize];
        if remote.accepted == remote.opened {
            return None;
        }
        remote.accepted += 1;
        Some(id(other(self.side), direction, remote.accepted - 1))
    }

    /// Takes as many bytes as the stream's send buffer has room for, and tells how
    /// many. After fewer than all, `next_writable` names the stream when there is
    /// room again.
    pub fn write(&mut self, stream: u64, data: &[u8]) -> Result<usize, StreamError> {
        let count = self.sender(stream)?.write(data)?;
        self.refresh(stream);
        Ok(count)
    }

    /// The stream ends after what was written.
    pub fn finish(&mut self, stream: u64) -> Result<(), StreamError> {
        self.sender(stream)?.finish()?;
        self.refresh(stream);
        Ok(())
    }

    /// Gives up sending on a stream, with a code of the application. Bytes that
    /// didn't arrive yet may never do.
    pub fn reset(&mut self, stream: u64, code: u64) -> Result<(), StreamError> {
        self.sender(stream)?.reset(code);
        self.refresh(stream);
        Ok(())
    }

    /// The next bytes of a stream in order, at most `limit`, or how it ended.
    pub fn read(&mut self, stream: u64, limit: usize) -> Result<Read, StreamError> {
        let read = self.receiver(stream)?.read(limit);
        if let Read::Data(bytes) = &read {
            self.consume(bytes.len() as u64);
        }
        self.refresh(stream);
        Ok(read)
    }

    /// Reads no more of a stream, and asks the peer to stop, with a code of the
    /// application.
    pub fn stop(&mut self, stream: u64, code: u64) -> Result<(), StreamError> {
        let dropped = self.receiver(stream)?.stop(code);
        self.consume(dropped);
        self.readable.remove(&stream);
        self.refresh(stream);
        Ok(())
    }

    /// A stream with something new to read: bytes, its end or a reset. Read it
    /// until it says `Waiting`, since it is named only when something new comes.
    pub fn next_readable(&mut self) -> Option<u64> {
        self.readable.pop_first()
    }

    /// A stream that has room after a write that took less than it was given, or
    /// that the peer stopped, which the next write tells.
    pub fn next_writable(&mut self) -> Option<u64> {
        self.writable.pop_first()
    }

    fn sender(&mut self, stream: u64) -> Result<&mut Sender, StreamError> {
        if !self.can_be_sent_on(stream) {
            return Err(StreamError::WrongDirection);
        }
        self.streams.get_mut(&stream).and_then(|it| it.sender.as_mut()).ok_or(StreamError::Closed)
    }

    fn receiver(&mut self, stream: u64) -> Result<&mut Receiver, StreamError> {
        if !self.can_be_received_on(stream) {
            return Err(StreamError::WrongDirection);
        }
        self.streams.get_mut(&stream).and_then(|it| it.receiver.as_mut()).ok_or(StreamError::Closed)
    }

    /// Changes the sending part of a stream, if it is still there.
    fn with_sender(&mut self, stream: u64, change: impl FnOnce(&mut Sender)) {
        if let Some(it) = self.streams.get_mut(&stream).and_then(|it| it.sender.as_mut()) {
            change(it);
            self.refresh(stream);
        }
    }

    /// Changes the receiving part of a stream, if it is still there.
    fn with_receiver(&mut self, stream: u64, change: impl FnOnce(&mut Receiver)) {
        if let Some(it) = self.streams.get_mut(&stream).and_then(|it| it.receiver.as_mut()) {
            change(it);
            self.refresh(stream);
        }
    }

    /// Brings what is known about a stream up to date after a change to it, and
    /// forgets it once both parts are done.
    fn refresh(&mut self, stream: u64) {
        let Some(it) = self.streams.get_mut(&stream) else {
            return;
        };
        it.sender.take_if(|it| it.is_done());
        if it.receiver.take_if(|it| it.is_done()).is_some() {
            self.readable.remove(&stream);
        }
        put(&mut self.control, stream, it.has_control());
        put(&mut self.sendable, stream, it.sender.as_ref().is_some_and(|it| it.can_send(u64::MAX)));
        if it.sender.is_some() || it.receiver.is_some() {
            return;
        }
        self.streams.remove(&stream);
        self.writable.remove(&stream);
        if initiator(stream) != self.side {
            let remote = &mut self.remote[direction(stream) as usize];
            remote.closed += 1;
            remote.wants_limit = (remote.closed + remote.most).min(MAX_STREAMS) > remote.limit;
        }
    }

    fn consume(&mut self, count: u64) {
        let it = &mut self.incoming;
        it.consumed += count;
        it.wants_limit |= is_worth_telling(it.limit, next_limit(it), it.window);
    }

    // What the peer does.

    /// A frame of a packet that was opened. Frames that aren't about streams change
    /// nothing. An error closes the connection.
    pub fn on_frame(&mut self, frame: &Frame) -> Result<(), TransportError> {
        self.apply(frame).map_err(|code| TransportError { code, frame_type: frame.kind() })
    }

    fn apply(&mut self, frame: &Frame) -> Result<(), ErrorCode> {
        match *frame {
            Frame::Stream { stream, offset, fin, ref data } => {
                self.on_receiver(stream, |it, credit| it.on_data(offset, data, fin, credit))?
            }
            Frame::ResetStream { stream, code, final_size } => {
                self.on_receiver(stream, |it, credit| it.on_reset(code, final_size, credit))?
            }
            // These only say why the peer waits. The limits grow as the program reads.
            Frame::StreamDataBlocked { stream, .. } => self.check_receiving(stream)?,
            Frame::MaxStreamData { stream, limit } => {
                self.check_sending(stream)?;
                self.with_sender(stream, |it| it.on_limit(limit));
            }
            Frame::StopSending { stream, code } => {
                self.check_sending(stream)?;
                let mut is_news = false;
                self.with_sender(stream, |it| is_news = it.on_stop(code));
                if is_news {
                    self.writable.insert(stream);
                }
            }
            Frame::MaxData { limit } => self.outgoing.limit = self.outgoing.limit.max(limit),
            Frame::MaxStreams { direction, limit } => self.raise_streams(direction, limit),
            _ => {}
        }
        Ok(())
    }

    fn raise_streams(&mut self, direction: Direction, limit: u64) {
        let local = &mut self.local[direction as usize];
        if limit > local.limit {
            local.limit = limit;
            local.wants_blocked = false;
        }
    }

    fn check_receiving(&mut self, stream: u64) -> Result<(), ErrorCode> {
        if !self.can_be_received_on(stream) {
            return Err(ErrorCode::STREAM_STATE_ERROR);
        }
        self.check_exists(stream)
    }

    fn check_sending(&mut self, stream: u64) -> Result<(), ErrorCode> {
        if !self.can_be_sent_on(stream) {
            return Err(ErrorCode::STREAM_STATE_ERROR);
        }
        self.check_exists(stream)
    }

    /// Refuses a stream of this side that it never opened. The peer opens one of
    /// its own by naming it, and all of the same kind before it (section 3.2).
    fn check_exists(&mut self, stream: u64) -> Result<(), ErrorCode> {
        let (index, direction) = (stream >> 2, direction(stream));
        if initiator(stream) == self.side {
            let is_open = index < self.local[direction as usize].opened;
            return if is_open { Ok(()) } else { Err(ErrorCode::STREAM_STATE_ERROR) };
        }
        if index >= self.remote[direction as usize].limit {
            return Err(ErrorCode::STREAM_LIMIT_ERROR);
        }
        while self.remote[direction as usize].opened <= index {
            self.insert(id(other(self.side), direction, self.remote[direction as usize].opened));
            self.remote[direction as usize].opened += 1;
        }
        Ok(())
    }

    /// Gives a frame to the receiving part of a stream. One for a part that is over
    /// came late, and is ignored.
    fn on_receiver(
        &mut self,
        stream: u64,
        take: impl FnOnce(&mut Receiver, u64) -> Result<Counted, ErrorCode>,
    ) -> Result<(), ErrorCode> {
        self.check_receiving(stream)?;
        let credit = self.incoming.limit - self.incoming.received;
        let Ok(it) = self.receiver(stream) else {
            return Ok(());
        };
        let before = it.progress();
        let counted = take(it, credit)?;
        let is_news = it.is_readable() && it.progress() != before;
        self.incoming.received += counted.received;
        self.consume(counted.dropped);
        if is_news {
            self.readable.insert(stream);
        }
        self.refresh(stream);
        Ok(())
    }

    // What goes out.

    fn credit(&self) -> u64 {
        self.outgoing.limit - self.outgoing.sent
    }

    /// Whether the connection's limit holds bytes back that a stream's would let go.
    fn is_blocked(&self) -> bool {
        self.credit() == 0 && self.sendable.iter().any(|it| self.sender_at(*it).is_some_and(Sender::has_new))
    }

    fn sender_at(&self, stream: u64) -> Option<&Sender> {
        self.streams.get(&stream)?.sender.as_ref()
    }

    /// The next frame to send, of at most `room` bytes. `None` if there is nothing
    /// to send or if it doesn't fit; try again with the next packet.
    ///
    /// Limits and resets come before data, lost data before new data, and streams
    /// take turns.
    pub fn next_frame(&mut self, room: usize) -> Option<Frame> {
        let is_newly_blocked = self.outgoing.blocked_at != Some(self.outgoing.limit) && self.is_blocked();
        if room >= CONTROL_ROOM
            && let Some(frame) = self.next_control(is_newly_blocked)
        {
            return Some(frame);
        }
        let stream = self.next_sendable()?;
        let credit = self.credit();
        let (frame, new) = self.streams.get_mut(&stream)?.sender.as_mut()?.next_frame(stream, room, credit)?;
        self.outgoing.sent += new;
        self.last_sent = stream;
        self.refresh(stream);
        Some(frame)
    }

    fn next_control(&mut self, is_newly_blocked: bool) -> Option<Frame> {
        if std::mem::take(&mut self.incoming.wants_limit) {
            self.incoming.limit = next_limit(&self.incoming);
            return Some(Frame::MaxData { limit: self.incoming.limit });
        }
        for direction in DIRECTIONS {
            let remote = &mut self.remote[direction as usize];
            if std::mem::take(&mut remote.wants_limit) {
                remote.limit = (remote.closed + remote.most).min(MAX_STREAMS);
                return Some(Frame::MaxStreams { direction, limit: remote.limit });
            }
            let local = &mut self.local[direction as usize];
            if std::mem::take(&mut local.wants_blocked) {
                return Some(Frame::StreamsBlocked { direction, limit: local.limit });
            }
        }
        if is_newly_blocked {
            self.outgoing.blocked_at = Some(self.outgoing.limit);
            return Some(Frame::DataBlocked { limit: self.outgoing.limit });
        }
        let stream = self.control.first().copied()?;
        let frame = self.streams.get_mut(&stream)?.control(stream);
        self.refresh(stream);
        frame
    }

    /// The stream whose turn it is.
    fn next_sendable(&self) -> Option<u64> {
        let after = self.sendable.range((Bound::Excluded(self.last_sent), Bound::Unbounded));
        let in_turn = || after.clone().chain(self.sendable.range(..=self.last_sent)).copied();
        let credit = self.credit();
        in_turn()
            .find(|it| self.sender_at(*it).is_some_and(Sender::has_lost))
            .or_else(|| in_turn().find(|it| self.sender_at(*it).is_some_and(|it| it.can_send(credit))))
    }

    /// Whether `next_frame` with enough room has a frame.
    pub fn has_frames(&self) -> bool {
        self.incoming.wants_limit
            || self.remote.iter().any(|it| it.wants_limit)
            || self.local.iter().any(|it| it.wants_blocked)
            || !self.control.is_empty()
            || self.next_sendable().is_some()
            || self.outgoing.blocked_at != Some(self.outgoing.limit) && self.is_blocked()
    }

    /// Whether the peer has everything that was written so far. Then a program that
    /// has no more to say can close the connection and cuts nothing.
    pub fn has_arrived(&self) -> bool {
        self.streams.values().filter_map(|it| it.sender.as_ref()).all(Sender::has_arrived)
    }

    /// The packet with this frame was acknowledged.
    pub fn on_acked(&mut self, frame: &SentFrame) {
        match *frame {
            SentFrame::Data { stream, offset, len, fin } => {
                let mut has_room = false;
                self.with_sender(stream, |it| has_room = it.on_acked(offset, len, fin));
                if has_room {
                    self.writable.insert(stream);
                }
            }
            SentFrame::ResetStream { stream } => self.with_sender(stream, |it| it.on_reset_end(true)),
            _ => {}
        }
    }

    /// The packet with this frame was lost. What it said is sent again, unless it
    /// was overtaken by something newer (section 13.3).
    pub fn on_lost(&mut self, frame: &SentFrame) {
        match *frame {
            SentFrame::Data { stream, offset, len, fin } => {
                self.with_sender(stream, |it| it.on_lost(offset, len, fin))
            }
            SentFrame::ResetStream { stream } => self.with_sender(stream, |it| it.on_reset_end(false)),
            SentFrame::StopSending { stream, code } => self.with_receiver(stream, |it| it.on_stop_lost(code)),
            SentFrame::MaxStreamData { stream, limit } => self.with_receiver(stream, |it| it.on_limit_lost(limit)),
            SentFrame::StreamDataBlocked { stream, limit } => self.with_sender(stream, |it| it.on_blocked_lost(limit)),
            SentFrame::MaxData { limit } => self.incoming.wants_limit |= limit == self.incoming.limit,
            SentFrame::MaxStreams { direction, limit } => {
                let remote = &mut self.remote[direction as usize];
                remote.wants_limit |= limit == remote.limit;
            }
            SentFrame::DataBlocked { limit } => {
                if self.outgoing.blocked_at == Some(limit) {
                    self.outgoing.blocked_at = None;
                }
            }
            SentFrame::StreamsBlocked { direction, limit } => {
                let local = &mut self.local[direction as usize];
                local.wants_blocked |= limit == local.limit;
            }
        }
    }
}

fn other(side: Side) -> Side {
    match side {
        Side::Client => Side::Server,
        Side::Server => Side::Client,
    }
}

fn next_limit(it: &Incoming) -> u64 {
    it.consumed.saturating_add(it.window).min(varint::MAX)
}

fn put(set: &mut BTreeSet<u64>, stream: u64, is_in: bool) {
    if is_in {
        set.insert(stream);
    } else {
        set.remove(&stream);
    }
}
