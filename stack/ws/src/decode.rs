//! Reading frames (RFC 6455 section 5) from bytes in any split, and putting
//! the fragments of a message back together.
//!
//! Owns: `Decoder`, `Limits`, `Role`, `Event` and `Message`, and for a
//! message read in pieces `PieceLimits`, `Part` and `Piece`.
//! Never absorbs: the socket, or what to answer to an event (`connection`).
//! The properties it keeps, tested in `tests.rs`: the events are the same
//! however the input is split, down to a byte at a time; a masked frame is
//! required of a client and refused from a server (section 5.1 and 5.3); a
//! reserved bit (RSV1 excepted when `permessage-deflate` is negotiated, see
//! below), a reserved opcode, a length that is not in its shortest
//! form or has its top bit set, a control frame over 125 bytes or without
//! FIN, a continuation with nothing to continue and a new message inside an
//! unfinished one are each refused as soon as the bytes that show them have
//! arrived, before the payload; a control frame may sit between the
//! fragments of a message; a frame or message over its limit is refused
//! when its header is read, before one byte of it is held, so the decoder
//! never holds more than the message limit, one control payload and a
//! header, and for a compressed message the 32 KiB window of its inflater
//! (`deflate::Inflate`); text is checked as UTF-8 byte by byte, across
//! fragment borders, and refused at the first byte that cannot be valid;
//! after a close frame no more bytes are accepted, and after an error none
//! are either.
//!
//! With `permessage-deflate` negotiated (`new_deflate`), RSV1 is accepted on
//! the first frame of a data message, and the payload of such a message is
//! inflated as it arrives; RSV1 on a control or continuation frame, or when
//! the extension was not negotiated, is an error. For a compressed message:
//! - `max_message` counts decompressed bytes, and the message is refused
//!   when its output passes the limit, not when it ends: a small payload
//!   that expands without end is stopped while it runs, and the compressed
//!   bytes are held nowhere;
//! - `max_frame` is on each frame's payload as it is on the wire, and also
//!   on the compressed payloads of all the message's frames together,
//!   checked when a header is read. The second bounds what a peer can make
//!   the inflater read for nothing, since blocks that hold no bytes add
//!   nothing to the output that `max_message` counts;
//! - text is checked as UTF-8 on the decompressed bytes, as they come;
//! - the payload must be whole (see `deflate::Inflate`): one that is cut
//!   short or lacks its end is a protocol error at the message's last
//!   frame, one with bytes after its last block when they come, and
//!   neither gives a message.
//!
//! # A message in pieces
//!
//! **Bytes that `feed_piece` gave are not a message until a piece with
//! `last` has come: a fault found later (bad UTF-8, a message over its
//! limit, a broken frame, a compressed stream that breaks or is not whole,
//! the peer's close, the end of the stream) comes
//! after the caller has had the pieces before it, and what was done with
//! them has to be undone.** A caller that cannot undo reads with `feed`.
//!
//! `feed_piece` is the second way out of the same decoder. It gives the
//! payload of a data message as it arrives, as `Part::Piece`, and holds at
//! most `PieceLimits::max_piece` bytes of it, whatever the sizes of the
//! frames and of the message: one frame of a gigabyte comes in pieces too.
//! The properties it keeps, tested in `tests/pieces.rs`: however the input
//! is cut, down to a byte at a time, the pieces of a message joined are the
//! message that `feed` gives, and the pings, pongs and the close come in the
//! same order between them; a stream with a fault gives the same `Error` as
//! `feed` does, at the same byte, and the bytes read by that call and not
//! given yet are dropped; a text piece is always valid UTF-8, since the
//! bytes of a character that a frame, a read or the piece size cuts are
//! held back (3 at most) and given with the next piece, and a message that
//! ends inside a character is an error at its last frame; a frame and a
//! message are held to `PieceLimits::max_frame` and `max_message` when a
//! header is read; a compressed message (`permessage-deflate`) is inflated
//! as it arrives and comes in pieces of at most `max_piece` decompressed
//! bytes like any other, its limits are the same two with the meaning they
//! have above, and what expands a million times is held a piece at a time
//! and refused when its output passes `max_message`; a piece of such a
//! message with `last` says that the compressed stream was whole, and a
//! stream that is cut short, lacks its end or has bytes after it never
//! gets one; only a piece with `last` ends a message, and an empty
//! message is one empty last piece; a close that the peer sends after pieces
//! of a message and before its last is `Part::Cut`, never `Part::Close`; a
//! piece that waits is given before a control frame is read, so the order on
//! the wire is kept.
//!
//! A message belongs to the way that read its first byte. The other call
//! is refused with `Error::Misuse` and reads nothing, so a tail can never be
//! taken for a message; unlike every other error it is not kept, and the
//! right call still works. `skip_message` gives up the message that is open:
//! the rest of it is read, checked as before and dropped, and after it
//! either way may be called.

use crate::close::{parse_close, Close, Error};
use crate::deflate::Inflate;
use crate::frame::{Opcode, MAX_CONTROL};
use crate::utf8::Utf8;

/// Which end of the connection is reading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Reads frames from a client: they must be masked.
    Server,
    /// Reads frames from a server: they must not be masked.
    Client,
}

/// How much the decoder may hold (RFC 6455 section 10.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The most payload bytes in one data frame, and in all the frames of
    /// one compressed message together.
    pub max_frame: usize,
    /// The most bytes in one message, all its fragments together: for a
    /// compressed message, its bytes after decompression.
    pub max_message: usize,
}

impl Limits {
    /// A message limit of the caller's, and a frame limit that is the same.
    pub fn new(max_message: usize) -> Limits {
        Limits { max_frame: max_message, max_message }
    }
}

/// The most bytes in one piece unless the caller says otherwise: 16 KiB, the
/// size of a TLS record, and twice what `blocking::Socket` reads at a time.
pub const PIECE: usize = 16 * 1024;

/// How much a message that is read in pieces (`Decoder::feed_piece`) may be.
///
/// These are apart from `Limits` because they bound different things:
/// `Limits::max_message` is memory, `max_message` here is only how much a
/// peer may send in one message, and the memory is `max_piece` (and for a
/// compressed message the 32 KiB window of its inflater).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PieceLimits {
    /// The most bytes in one piece, which is also the most the decoder holds
    /// of a message. Less than 4 counts as 4, the longest character. For a
    /// compressed message these are decompressed bytes.
    pub max_piece: usize,
    /// The most payload bytes in one data frame, as they are on the wire.
    /// For a compressed message it is also the most compressed bytes in all
    /// its frames together, as `Limits::max_frame` is: `max_message` cannot
    /// bound those, since a block that holds nothing adds nothing to it.
    pub max_frame: u64,
    /// The most bytes in one message, all its fragments together. For a
    /// compressed message these are its bytes after decompression, counted
    /// as they are inflated: the message is refused when they pass this,
    /// before its end. (Where `usize` is 32 bits, a compressed message is
    /// refused at 4 GiB at the latest.)
    pub max_message: u64,
}

impl PieceLimits {
    /// Pieces of `PIECE` bytes, and the frame and message limits of
    /// `limits`: reading in pieces then refuses exactly what reading whole
    /// refuses. Nothing bigger is let in until the caller raises
    /// `max_frame` and `max_message`, which may go up to `u64::MAX`.
    pub fn new(limits: Limits) -> PieceLimits {
        PieceLimits { max_piece: PIECE, max_frame: limits.max_frame as u64, max_message: limits.max_message as u64 }
    }
}

/// A whole data message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    Text(String),
    Binary(Vec<u8>),
}

/// What the decoder found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The last fragment of a message arrived.
    Message(Message),
    /// The peer asks for a pong with this same payload (section 5.5.2).
    Ping(Vec<u8>),
    Pong(Vec<u8>),
    /// The peer starts the closing handshake: with no body, or a code and a
    /// reason. This is the last event; after it the decoder takes no bytes.
    Close(Option<Close>),
}

/// Some bytes of a data message, in the order they came.
///
/// **Not a message until a piece with `last` has come.** An error, a
/// `Part::Cut` or the end of the stream after this piece means that the
/// message never was: undo what was done with its pieces.
///
/// The pieces of a text message are each valid UTF-8 and join to its text. A
/// piece may be empty; the one piece of an empty message is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Text {
        text: String,
        /// Whether the message ends with this piece.
        last: bool,
    },
    Binary {
        data: Vec<u8>,
        /// Whether the message ends with this piece.
        last: bool,
    },
}

impl Piece {
    /// Whether the message ends with this piece. Until this is true the
    /// pieces so far are not a message.
    pub fn is_last(&self) -> bool {
        match self {
            Piece::Text { last, .. } | Piece::Binary { last, .. } => *last,
        }
    }

    /// Whether the message is text.
    pub fn is_text(&self) -> bool {
        matches!(self, Piece::Text { .. })
    }

    /// The bytes of this piece, of either kind.
    pub fn as_bytes(&self) -> &[u8] {
        match self {
            Piece::Text { text, .. } => text.as_bytes(),
            Piece::Binary { data, .. } => data,
        }
    }
}

/// What `Decoder::feed_piece` found: `Event` for a message that is read in
/// pieces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    /// Bytes of a data message. See `Piece`: they are not a message until
    /// one with `last` has come.
    Piece(Piece),
    /// As `Event::Ping`. It may come between the pieces of a message.
    Ping(Vec<u8>),
    /// As `Event::Pong`.
    Pong(Vec<u8>),
    /// As `Event::Close`, between messages.
    Close(Option<Close>),
    /// The peer's close, which came after pieces of a message were given
    /// and before its last: that message never ends, and its pieces are to
    /// be thrown away. For the connection it is the close, as `Close` is:
    /// the last event, with the same answer owed.
    Cut(Option<Close>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Text,
    Binary,
}

/// Which call a message belongs to: the one that read its first byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// `feed`: kept until its last fragment.
    Whole,
    /// `feed_piece`: given as it comes.
    Pieces,
}

/// What the machine found, for either way. `feed` and `feed_piece` each
/// turn it into their own type.
enum Found {
    /// Bytes of a message: for `Way::Whole` always the whole of it.
    Data(Piece),
    Ping(Vec<u8>),
    Pong(Vec<u8>),
    /// The close, and whether it cut a message whose pieces were given.
    Close(Option<Close>, bool),
}

fn piece_of(kind: Kind, data: Vec<u8>, last: bool) -> Result<Piece, Error> {
    match kind {
        Kind::Text => String::from_utf8(data)
            .map(|text| Piece::Text { text, last })
            .map_err(|_| Error::BadUtf8("invalid UTF-8 in a text message")),
        Kind::Binary => Ok(Piece::Binary { data, last }),
    }
}

/// What a fault of the inflater is. An output over the limit is `TooBig`
/// (section 10.4), found when the output passes it; a payload that does not
/// inflate, or is not a whole stream at its end, is a protocol error.
fn refused(error: compress::Error) -> Error {
    match error {
        compress::Error::TooLarge => Error::TooBig("a message over the limit after decompression"),
        _ => Error::Protocol("a compressed payload that does not inflate"),
    }
}

/// A frame whose header is read and whose payload is coming.
#[derive(Clone, Copy, Debug)]
struct Frame {
    opcode: Opcode,
    fin: bool,
    key: [u8; 4],
    /// Payload bytes not yet read.
    left: u64,
    /// Payload bytes read, modulo 4, which says which byte of the key is next.
    done: usize,
}

#[derive(Clone, Copy, Debug)]
enum Phase {
    Reading,
    /// A close frame was read: nothing may follow.
    Closed,
    Failed(Error),
}

/// Reads frames. See the module doc.
#[derive(Debug)]
pub struct Decoder {
    role: Role,
    limits: Limits,
    phase: Phase,
    /// The header read so far: at most 2 + 8 + 4 bytes.
    head: [u8; 14],
    have: usize,
    frame: Option<Frame>,
    /// The type of the message that is not finished.
    open: Option<Kind>,
    /// The data of the message that is not finished: all of it so far, or
    /// for a message read in pieces what has not been given yet.
    message: Vec<u8>,
    utf8: Utf8,
    /// The payload of the control frame in progress.
    control: Vec<u8>,
    /// Whether `permessage-deflate` is negotiated: RSV1 may be set on the
    /// first frame of a data message, and such a message is decompressed.
    deflate: bool,
    /// Whether the message in progress carries RSV1 (its payload is
    /// compressed). Set when the first frame of the message is read.
    compressed: bool,
    pieces: PieceLimits,
    /// The way that the message in progress belongs to, from its first
    /// header byte to its last payload byte.
    way: Option<Way>,
    /// The payload bytes of the message in progress, by its frame headers.
    total: u64,
    /// Whether a piece of the message in progress was given.
    given: bool,
    /// Whether the rest of the message in progress is dropped (`skip_message`).
    skipping: bool,
    /// The stream of the compressed message in progress, unless it is skipped.
    inflater: Option<Box<Inflate>>,
    /// Whether inflated bytes of a message read in pieces may wait in
    /// `inflater` for room: they are taken before any more input is.
    more: bool,
}

impl Decoder {
    pub fn new(role: Role, limits: Limits) -> Decoder {
        Decoder {
            role,
            limits,
            phase: Phase::Reading,
            head: [0; 14],
            have: 0,
            frame: None,
            open: None,
            message: Vec::new(),
            utf8: Utf8::new(),
            control: Vec::new(),
            deflate: false,
            compressed: false,
            pieces: PieceLimits::new(limits),
            way: None,
            total: 0,
            given: false,
            skipping: false,
            inflater: None,
            more: false,
        }
    }

    /// The same decoder with `pieces` as the limits of a message that is
    /// read with `feed_piece`. Without this they are `PieceLimits::new` of
    /// the decoder's `Limits`.
    pub fn with_pieces(self, pieces: PieceLimits) -> Decoder {
        Decoder { pieces, ..self }
    }

    /// A decoder for a connection that negotiated `permessage-deflate`
    /// (RFC 7692): RSV1 is accepted on the first frame of a data message,
    /// and the payload of such a message is decompressed as it arrives. The
    /// `max_message` limit counts decompressed bytes; see the module doc.
    pub fn new_deflate(role: Role, limits: Limits) -> Decoder {
        Decoder { deflate: true, ..Decoder::new(role, limits) }
    }

    /// How many payload bytes the decoder holds now: the message in
    /// progress — up to `max_message` bytes, decompressed if it came
    /// compressed, or `PieceLimits::max_piece` bytes of a message that is
    /// read in pieces — and one control payload (125 bytes). The inflater
    /// of a compressed message (a window of 32 KiB) is not counted.
    pub fn buffered(&self) -> usize {
        self.message.len() + self.control.len()
    }

    /// Takes bytes from the front of `input` and returns how many it used,
    /// and an event if one is complete. It stops after an event, so call it
    /// again with the rest; with no event it has used all of `input`. After
    /// an `Err` the connection is to be failed (`connection::Connection::fail`)
    /// and the decoder repeats that error and takes nothing.
    ///
    /// `Error::Misuse` if pieces of the message in progress were asked for
    /// with `feed_piece`: nothing is read, and the error is not kept.
    pub fn feed(&mut self, input: &[u8]) -> Result<(usize, Option<Event>), Error> {
        let (used, found) = self.run(Way::Whole, input)?;
        let event = found.map(|found| match found {
            Found::Data(Piece::Text { text, .. }) => Event::Message(Message::Text(text)),
            Found::Data(Piece::Binary { data, .. }) => Event::Message(Message::Binary(data)),
            Found::Ping(data) => Event::Ping(data),
            Found::Pong(data) => Event::Pong(data),
            Found::Close(close, _) => Event::Close(close),
        });
        Ok((used, event))
    }

    /// **The pieces it gives are not a message until one with `last` has
    /// come: a later `Err`, a `Part::Cut` or the end of the stream means the
    /// message never was, and what was done with its pieces is to be
    /// undone.**
    ///
    /// `feed` for a message in pieces: takes bytes from the front of `input`
    /// and returns how many it used, and a part if there is one. It stops
    /// after a part, so call it again with the rest, **also when the rest
    /// is empty**: a compressed message may have more to give than one
    /// piece holds, with no more input. With no part it has used all of
    /// `input` and nothing waits. A piece is given when the input ends, when
    /// `PieceLimits::max_piece` bytes wait, before a control frame and at
    /// the end of the message, so nothing of a message waits after a call
    /// that gave no part but the bytes of a character that is not whole.
    /// Errors are `feed`'s,
    /// at the same byte and kept the same way; the bytes this call read and
    /// has not given are dropped then.
    ///
    /// `Error::Misuse` if the message in progress was begun with `feed`:
    /// nothing is read, and the error is not kept. A message is begun by
    /// the call that reads its first byte, which may be a call that gave
    /// nothing; so after a call that gave nothing, make the same call
    /// again, or `skip_message`.
    pub fn feed_piece(&mut self, input: &[u8]) -> Result<(usize, Option<Part>), Error> {
        let (used, found) = self.run(Way::Pieces, input)?;
        let part = found.map(|found| match found {
            Found::Data(piece) => Part::Piece(piece),
            Found::Ping(data) => Part::Ping(data),
            Found::Pong(data) => Part::Pong(data),
            Found::Close(close, true) => Part::Cut(close),
            Found::Close(close, false) => Part::Close(close),
        });
        Ok((used, part))
    }

    /// Gives up the message in progress, in whichever way it was begun: the
    /// rest of it is read and dropped by the calls that follow, and no more
    /// of it is given. Its frames, its size and, unless it is compressed,
    /// its UTF-8 are checked as before, so a fault in it still fails the
    /// connection; a compressed one is not inflated. After this either way
    /// may be called, and a close that comes before the message ends is a
    /// `Part::Close`. Between messages this does nothing. Skipping is not
    /// free: the rest is still read, up to the limit on a message.
    pub fn skip_message(&mut self) {
        if self.way.is_some() {
            self.skipping = true;
            self.message = Vec::new();
            (self.inflater, self.more) = (None, false);
            // The text of a compressed message was checked as it was
            // inflated, and no more of it is: a character that was cut is
            // not waited for.
            if self.compressed {
                self.utf8 = Utf8::new();
            }
        }
    }

    fn run(&mut self, way: Way, input: &[u8]) -> Result<(usize, Option<Found>), Error> {
        match self.phase {
            Phase::Failed(error) => return Err(error),
            Phase::Closed if !input.is_empty() => {
                return self.fail(Error::Protocol("bytes after a close frame"));
            }
            Phase::Closed => return Ok((0, None)),
            Phase::Reading => {}
        }
        // A message belongs to the way that began it. The other call gets
        // nothing of it, or the tail of a message could pass for a message.
        match self.way {
            Some(Way::Pieces) if way == Way::Whole && !self.skipping => {
                return Err(Error::Misuse("a message that is read in pieces was asked for whole"));
            }
            Some(Way::Whole) if way == Way::Pieces && !self.skipping => {
                return Err(Error::Misuse("a message that is read whole was asked for in pieces"));
            }
            _ => {}
        }
        match self.step(way, input) {
            Ok(done) => Ok(done),
            Err(error) => self.fail(error),
        }
    }

    fn fail<T>(&mut self, error: Error) -> Result<T, Error> {
        self.phase = Phase::Failed(error);
        // Nothing is read after a failure, so nothing needs to be kept.
        self.message = Vec::new();
        self.control = Vec::new();
        (self.inflater, self.more) = (None, false);
        Err(error)
    }

    /// Whether the payload of the message in progress is given out as it
    /// comes.
    fn in_pieces(&self) -> bool {
        self.way == Some(Way::Pieces) && !self.skipping
    }

    fn max_piece(&self) -> usize {
        self.pieces.max_piece.max(4)
    }

    /// The bytes that wait of a message read in pieces, as a piece that is
    /// not its last. The bytes of a character that is not whole stay.
    fn piece(&mut self) -> Result<Option<Found>, Error> {
        let Some(kind) = self.open else { return Ok(None) };
        if !self.in_pieces() {
            return Ok(None);
        }
        let keep = if kind == Kind::Text { self.utf8.pending().min(self.message.len()) } else { 0 };
        let give = self.message.len() - keep;
        if give == 0 {
            return Ok(None);
        }
        let rest = self.message.split_off(give);
        let data = std::mem::replace(&mut self.message, rest);
        self.given = true;
        Ok(Some(Found::Data(piece_of(kind, data, false)?)))
    }

    fn step(&mut self, way: Way, input: &[u8]) -> Result<(usize, Option<Found>), Error> {
        let mut used = 0;
        // With `more`, what waits in the inflater is taken with no input.
        while used < input.len() || (self.more && self.frame.is_some()) {
            let Some(mut frame) = self.frame else {
                // A control frame starts here. What waits of the message
                // goes out first, so that data and control frames reach the
                // caller in the order they came.
                if self.have == 0 && input[used] & 0x08 != 0 {
                    if let Some(found) = self.piece()? {
                        return Ok((used, Some(found)));
                    }
                }
                self.head[self.have] = input[used];
                used += 1;
                self.have += 1;
                if let Some(frame) = self.read_head(way)? {
                    self.have = 0;
                    self.frame = Some(frame);
                    if frame.left == 0 {
                        if let Some(found) = self.finish()? {
                            return Ok((used, Some(found)));
                        }
                    }
                }
                continue;
            };
            // A message in pieces never waits with more than a piece.
            let data = !frame.opcode.is_control();
            let cut = data && self.in_pieces();
            let rest = &input[used..];
            let rest = &rest[..rest.len().min(frame.left.min(usize::MAX as u64) as usize)];
            let take = if data && self.inflater.is_some() {
                self.inflate(rest, frame.key, frame.done)?
            } else {
                let room = if cut { self.max_piece().saturating_sub(self.message.len()) } else { usize::MAX };
                let take = rest.len().min(room);
                self.payload(&rest[..take], frame.key, frame.done)?;
                take
            };
            used += take;
            frame.left -= take as u64;
            frame.done = (frame.done + take) % 4;
            self.frame = Some(frame);
            // A frame has ended when what it inflates to has been taken.
            if frame.left == 0 && !self.more {
                if let Some(found) = self.finish()? {
                    return Ok((used, Some(found)));
                }
            }
            if cut && self.message.len() >= self.max_piece() {
                if let Some(found) = self.piece()? {
                    return Ok((used, Some(found)));
                }
            }
        }
        // The input is used up: a message in pieces gives what it has.
        if let Some(found) = self.piece()? {
            return Ok((used, Some(found)));
        }
        Ok((used, None))
    }

    /// Looks at the header bytes that have come, and refuses whatever they
    /// already show to be wrong. `Some` once the header is whole.
    fn read_head(&mut self, way: Way) -> Result<Option<Frame>, Error> {
        let head = &self.head[..self.have];
        let first = head[0];
        let rsv1 = first & 0x40 != 0;
        if first & 0x30 != 0 || (rsv1 && !self.deflate) {
            return Err(Error::Protocol("a reserved bit is set"));
        }
        let opcode = Opcode::from_bits(first & 0x0F).ok_or(Error::Protocol("a reserved opcode"))?;
        let fin = first & 0x80 != 0;
        if opcode.is_control() && !fin {
            return Err(Error::Protocol("a control frame is fragmented"));
        }
        // RSV1 is only valid on the first frame of a data message.
        if rsv1 && (opcode.is_control() || opcode == Opcode::Continuation) {
            return Err(Error::Protocol("RSV1 on a control or continuation frame"));
        }
        match (opcode, self.open) {
            (Opcode::Continuation, None) => {
                return Err(Error::Protocol("a continuation frame with no message to continue"));
            }
            (Opcode::Text | Opcode::Binary, Some(_)) => {
                return Err(Error::Protocol("a new message inside an unfinished one"));
            }
            _ => {}
        }
        // A new data message: record whether its payload is compressed,
        // and which way of reading it belongs to.
        if self.open.is_none() && !opcode.is_control() {
            self.compressed = rsv1;
            if self.way.is_none() {
                self.way = Some(way);
            }
        }
        let Some(&second) = head.get(1) else { return Ok(None) };
        let masked = second & 0x80 != 0;
        match (self.role, masked) {
            (Role::Server, false) => return Err(Error::Protocol("a client frame is not masked")),
            (Role::Client, true) => return Err(Error::Protocol("a server frame is masked")),
            _ => {}
        }
        let short = (second & 0x7F) as usize;
        if opcode.is_control() && short > MAX_CONTROL {
            return Err(Error::Protocol("a control frame over 125 bytes"));
        }
        let extra = match short {
            126 => 2,
            127 => 8,
            _ => 0,
        };
        if head.len() < 2 + extra {
            return Ok(None);
        }
        let length = match extra {
            0 => short as u64,
            2 => u16::from_be_bytes([head[2], head[3]]) as u64,
            _ => u64::from_be_bytes([head[2], head[3], head[4], head[5], head[6], head[7], head[8], head[9]]),
        };
        if length >> 63 != 0 {
            return Err(Error::Protocol("a length with its top bit set"));
        }
        // The shortest form: 126 and 127 are for lengths the 7 bits cannot hold (section 5.2).
        if (extra == 2 && length < 126) || (extra == 8 && length < 65536) {
            return Err(Error::Protocol("a length not in its shortest form"));
        }
        if !opcode.is_control() {
            // A message in pieces has limits of its own, since they are not
            // what is held.
            let (max_frame, max_message) = if self.way == Some(Way::Pieces) {
                (self.pieces.max_frame, self.pieces.max_message)
            } else {
                (self.limits.max_frame as u64, self.limits.max_message as u64)
            };
            if length > max_frame {
                return Err(Error::TooBig("a frame over the limit"));
            }
            if self.compressed {
                // A compressed payload is bounded by max_frame in total:
                // the message limit counts what it inflates to, and blocks
                // that hold nothing would never reach that.
                if self.total.saturating_add(length) > max_frame {
                    return Err(Error::TooBig("a compressed message over the limit"));
                }
            } else if self.total.saturating_add(length) > max_message {
                return Err(Error::TooBig("a message over the limit"));
            }
        }
        let total = 2 + extra + if masked { 4 } else { 0 };
        if head.len() < total {
            return Ok(None);
        }
        let mut key = [0; 4];
        if masked {
            key.copy_from_slice(&head[2 + extra..total]);
        }
        match opcode {
            Opcode::Text => self.open = Some(Kind::Text),
            Opcode::Binary => self.open = Some(Kind::Binary),
            _ => {}
        }
        if !opcode.is_control() {
            self.total = self.total.saturating_add(length);
        }
        // A compressed message begins: a stream of its own (no context
        // takeover), limited to the message limit of its way.
        if self.compressed && opcode != Opcode::Continuation && !opcode.is_control() && !self.skipping {
            let max = match self.way {
                Some(Way::Pieces) => usize::try_from(self.pieces.max_message).unwrap_or(usize::MAX),
                _ => self.limits.max_message,
            };
            self.inflater = Some(Box::new(Inflate::new(max)));
        }
        Ok(Some(Frame { opcode, fin, key, left: length, done: 0 }))
    }

    /// Takes payload bytes of a compressed message: unmasks them and
    /// inflates them into `message`. Returns how many it took, which for a
    /// message in pieces is as many as a piece has room for: none while
    /// inflated bytes wait.
    fn inflate(&mut self, chunk: &[u8], key: [u8; 4], done: usize) -> Result<usize, Error> {
        // What waits goes first: nothing is unmasked to be left untaken.
        let n = if self.more { 0 } else { chunk.len().min(4096) };
        let block: Vec<u8> = chunk[..n].iter().enumerate().map(|(i, byte)| byte ^ key[(done + i) % 4]).collect();
        self.pump(&block)
    }

    /// Runs the inflater over `bytes` of the payload, into `message`. Text
    /// is checked as it comes out. Returns how many of `bytes` it took: all
    /// of them for a whole message; of a message in pieces `message` holds
    /// a piece at most, and `more` says that the rest waits.
    fn pump(&mut self, bytes: &[u8]) -> Result<usize, Error> {
        let cap = if self.in_pieces() { self.max_piece() } else { usize::MAX };
        let text = self.open == Some(Kind::Text);
        let Some(inflater) = self.inflater.as_mut() else { return Ok(bytes.len()) };
        let mut taken = 0;
        loop {
            let len = self.message.len();
            // Room for what these bytes are likely to make, and for a piece
            // when more than that has come.
            let likely = if self.more { PIECE } else { (bytes.len() - taken).saturating_mul(4).clamp(64, PIECE) };
            let room = cap.saturating_sub(len).min(likely);
            if room == 0 {
                self.more = true;
                return Ok(taken);
            }
            self.message.resize(len + room, 0);
            let (used, written) = inflater.feed(&bytes[taken..], &mut self.message[len..]).map_err(refused)?;
            taken += used;
            self.message.truncate(len + written);
            if text && !self.message[len..].iter().all(|&byte| self.utf8.push(byte)) {
                return Err(Error::BadUtf8("invalid UTF-8 in a text message"));
            }
            // A fault of the stream comes after the bytes before it, in
            // whatever call they were written: so however the input is cut.
            if written > 0 {
                inflater.kept().map_err(refused)?;
            }
            self.more = written == room;
            if !self.more && taken == bytes.len() {
                return Ok(taken);
            }
        }
    }

    /// Takes payload bytes of the current frame: unmasks them, checks text,
    /// and holds them unless the message is being skipped.
    fn payload(&mut self, chunk: &[u8], key: [u8; 4], done: usize) -> Result<(), Error> {
        let Some(frame) = self.frame else { return Ok(()) };
        let unmasked = chunk.iter().enumerate().map(|(i, b)| b ^ key[(done + i) % 4]);
        if frame.opcode.is_control() {
            self.control.extend(unmasked);
        } else if self.open == Some(Kind::Text) && !self.compressed {
            for byte in unmasked {
                if !self.utf8.push(byte) {
                    return Err(Error::BadUtf8("invalid UTF-8 in a text message"));
                }
                if !self.skipping {
                    self.message.push(byte);
                }
            }
        } else if !self.skipping {
            self.message.extend(unmasked);
        }
        Ok(())
    }

    /// The current frame is whole: what it makes, if anything.
    fn finish(&mut self) -> Result<Option<Found>, Error> {
        let Some(frame) = self.frame.take() else { return Ok(None) };
        match frame.opcode {
            Opcode::Ping => Ok(Some(Found::Ping(std::mem::take(&mut self.control)))),
            Opcode::Pong => Ok(Some(Found::Pong(std::mem::take(&mut self.control)))),
            Opcode::Close => {
                let close = parse_close(&self.control)?;
                self.control = Vec::new();
                self.inflater = None;
                self.phase = Phase::Closed;
                Ok(Some(Found::Close(close, self.given && !self.skipping)))
            }
            _ if !frame.fin => Ok(None),
            _ => {
                // A compressed message is one only if its stream is whole.
                if let Some(mut inflater) = self.inflater.take() {
                    inflater.end().map_err(refused)?;
                    // The room that was made for more is given back.
                    if self.message.capacity() > 2 * self.message.len() + 64 {
                        self.message.shrink_to_fit();
                    }
                }
                // The message ends here, for either way: what is still held
                // of it is its last piece, or all of it.
                let data = std::mem::take(&mut self.message);
                let kind = self.open.take();
                let utf8 = std::mem::replace(&mut self.utf8, Utf8::new());
                self.compressed = false;
                let skipping = std::mem::take(&mut self.skipping);
                (self.way, self.total, self.given) = (None, 0, false);
                if kind == Some(Kind::Text) && !utf8.at_boundary() {
                    return Err(Error::BadUtf8("a text message ends inside a character"));
                }
                if skipping {
                    return Ok(None);
                }
                piece_of(kind.unwrap_or(Kind::Binary), data, true).map(|piece| Some(Found::Data(piece)))
            }
        }
    }
}
