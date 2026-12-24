//! A `Connection` run over any blocking stream: send a message, wait for
//! the next one, close.
//!
//! Owns: `Socket`.
//! Never absorbs: opening the stream or the handshake (the `server` and
//! `client` crates), a clock (the stream's own timeouts are the deadline),
//! or what a message means.
//! The properties it keeps, tested in `tests.rs`: `recv` gives the data
//! messages in the order they came and answers what is owed on the way (a
//! pong for each ping, the close that ends the handshake), so the peer
//! never waits for one; it gives `None` once the peer's close has come and
//! been answered, and after that and after our own close nothing more is
//! read; a fault of the peer sends the close frame for it once and is an
//! `InvalidData` error, as is a stream that ends before a close; `close`
//! sends our close and reads until the peer's, dropping messages that come
//! in between (section 7.1.2), so both ends finish the closing handshake.
//!
//! `recv_piece` reads a message in pieces, for one that should not be held
//! whole. **Its pieces are not a message until one with `last` has come: an
//! error after the first pieces means the message never was.** It answers
//! what `recv` answers; once a piece of a message was given it never gives
//! `None` before the piece with `last`: the peer's close there, the end of
//! the stream, and every call after either or after a fault is an
//! `UnexpectedEof` error, until `skip_message` gives the message up; `recv`
//! in the middle of such a message is an `InvalidInput` error that reads
//! nothing and closes nothing; `skip_message` drops the rest of it, and
//! `close` does that by itself. A read of the stream that fails, with a
//! timeout too, leaves everything as it was, so the same call can be made
//! again; the socket never holds more than one piece and one read of the
//! stream, and for a compressed message its inflater (`decode`).

use crate::close::{CloseCode, Error};
use crate::connection::{Connection, State};
use crate::decode::{Event, Message, Part, Piece};
use crate::encode::SendError;
use std::io::{self, ErrorKind, Read, Write};

/// One end of a WebSocket over `S`, after the handshake.
pub struct Socket<S: Read + Write> {
    stream: S,
    connection: Connection,
    /// Bytes read and not yet given to the connection.
    buffer: Vec<u8>,
    /// Whether `recv_piece` gave a piece of a message and not yet its last.
    unfinished: bool,
}

impl<S: Read + Write> Socket<S> {
    /// A socket over `stream`, whose handshake is done. `early` are bytes
    /// read past the handshake: the first of the frames.
    pub fn new(stream: S, connection: Connection, early: Vec<u8>) -> Socket<S> {
        Socket { stream, connection, buffer: early, unfinished: false }
    }

    /// The stream, to set its timeouts, say.
    pub fn get_ref(&self) -> &S {
        &self.stream
    }

    /// The stream, given back.
    pub fn into_inner(self) -> S {
        self.stream
    }

    pub fn state(&self) -> State {
        self.connection.state()
    }

    /// Sends a whole text message.
    pub fn send_text(&mut self, text: &str) -> io::Result<()> {
        let frame = self.connection.text(text, true).map_err(refused)?;
        self.write(&frame)
    }

    /// Sends a whole binary message.
    pub fn send_binary(&mut self, data: &[u8]) -> io::Result<()> {
        let frame = self.connection.binary(data, true).map_err(refused)?;
        self.write(&frame)
    }

    /// Waits for the next data message. `None` when the peer has closed and
    /// our answer is sent, or when the connection was closed before. In the
    /// middle of a message that `recv_piece` is reading it is an
    /// `InvalidInput` error and reads nothing: finish that message, or call
    /// `skip_message`.
    pub fn recv(&mut self) -> io::Result<Option<Message>> {
        loop {
            if matches!(self.connection.state(), State::Closed | State::CloseReceived) {
                return Ok(None);
            }
            let (used, event) = match self.connection.receive(&self.buffer) {
                Ok(found) => found,
                Err(error) => return Err(self.fault(error)),
            };
            self.buffer.drain(..used);
            match event {
                Some(Event::Message(message)) => return Ok(Some(message)),
                Some(event) => {
                    if let Some(frame) = self.connection.answer(&event) {
                        self.write(&frame)?;
                    }
                }
                None => self.fill()?,
            }
        }
    }

    /// **The pieces it gives are not a message until one with `last` has
    /// come: an error after them means the message never was, and what was
    /// done with them is to be undone.**
    ///
    /// Waits for the next piece of a data message, at most
    /// `PieceLimits::max_piece` bytes (`Connection::with_pieces`), and
    /// answers pings and the close on the way as `recv` does. `None` when
    /// the peer has closed and our answer is sent, or when the connection
    /// was closed before, and no message was cut by it. After a piece that
    /// is not the last there is no `None`: the peer's close there is
    /// answered and is an `UnexpectedEof` error, as is the end of the
    /// stream, and a fault of the peer is `InvalidData`, as for `recv`;
    /// every call after such a close or fault is `UnexpectedEof` again,
    /// until `skip_message` gives the message up. Whole messages and
    /// messages in pieces may follow one another on a connection, but not
    /// inside one message: see `recv` and `skip_message`. A call that gave
    /// nothing (a timeout of the stream) may have read the first bytes of
    /// a message, which is then this way's: make the same call again.
    ///
    /// A compressed message (`permessage-deflate`) comes in pieces like any
    /// other, of at most `max_piece` decompressed bytes each, and what
    /// waits of it is given before the stream is read again.
    pub fn recv_piece(&mut self) -> io::Result<Option<Piece>> {
        loop {
            if matches!(self.connection.state(), State::Closed | State::CloseReceived) {
                // A message whose pieces were given and that never ended
                // is never passed off as a clean end.
                if self.unfinished {
                    return Err(io::Error::new(ErrorKind::UnexpectedEof, "the connection closed in the middle of a message"));
                }
                return Ok(None);
            }
            let (used, part) = match self.connection.receive_piece(&self.buffer) {
                Ok(found) => found,
                Err(error) => return Err(self.fault(error)),
            };
            self.buffer.drain(..used);
            match part {
                Some(Part::Piece(piece)) => {
                    self.unfinished = !piece.is_last();
                    return Ok(Some(piece));
                }
                Some(Part::Cut(close)) => {
                    // The answer is owed, but the cut is what the caller
                    // must hear of, also when the answer cannot be written.
                    if let Some(frame) = self.connection.answer_part(&Part::Cut(close)) {
                        let _ = self.write(&frame);
                    }
                    return Err(io::Error::new(ErrorKind::UnexpectedEof, "the peer closed in the middle of a message"));
                }
                Some(part) => {
                    if let Some(frame) = self.connection.answer_part(&part) {
                        self.write(&frame)?;
                    }
                }
                None => self.fill()?,
            }
        }
    }

    /// Gives up the message that is being read: the calls that follow read
    /// the rest of it and drop it, and `recv` or `recv_piece` then gives the
    /// next message. Between messages this does nothing. The rest is still
    /// read, up to the limit on a message: to be rid of a peer at once,
    /// drop the socket.
    pub fn skip_message(&mut self) {
        self.connection.skip_message();
        self.unfinished = false;
    }

    /// Starts the closing handshake with `code` and `reason`, and reads
    /// until the peer's close comes. Nothing more is sent or given after it.
    /// A message that was being read in pieces is given up.
    pub fn close(&mut self, code: CloseCode, reason: &str) -> io::Result<()> {
        // A message in pieces is open if reading nothing the other way is
        // refused: it is dropped with what else comes before the close.
        if let Err(Error::Misuse(_)) = self.connection.receive(&[]) {
            self.skip_message();
        }
        if self.connection.state() == State::Open {
            let frame = self.connection.close(code, reason).map_err(refused)?;
            self.write(&frame)?;
        }
        while self.connection.state() == State::CloseSent {
            let (used, event) = match self.connection.receive(&self.buffer) {
                Ok(found) => found,
                Err(error) => return Err(io::Error::new(ErrorKind::InvalidData, error.reason())),
            };
            self.buffer.drain(..used);
            if event.is_none() {
                self.fill()?;
            }
        }
        Ok(())
    }

    /// What a `receive` error is for the caller. A fault of the peer sends
    /// its close frame; the caller's own mix of the two ways sends nothing
    /// and leaves the connection as it was.
    fn fault(&mut self, error: Error) -> io::Error {
        if let Error::Misuse(reason) = error {
            return io::Error::new(ErrorKind::InvalidInput, reason);
        }
        if let Some(frame) = self.connection.fail(error) {
            let _ = self.write(&frame);
        }
        io::Error::new(ErrorKind::InvalidData, error.reason())
    }

    /// Reads more of the stream. Its end before a close is an error.
    fn fill(&mut self) -> io::Result<()> {
        let mut chunk = [0u8; 8192];
        let n = loop {
            match self.stream.read(&mut chunk) {
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                result => break result?,
            }
        };
        if n == 0 {
            return Err(io::Error::new(ErrorKind::UnexpectedEof, "the connection ended before a close"));
        }
        self.buffer.extend_from_slice(&chunk[..n]);
        Ok(())
    }

    fn write(&mut self, frame: &[u8]) -> io::Result<()> {
        self.stream.write_all(frame)?;
        self.stream.flush()
    }
}

fn refused(error: SendError) -> io::Error {
    io::Error::new(ErrorKind::NotConnected, format!("{error:?}"))
}
