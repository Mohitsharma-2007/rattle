//! One connection after the handshake, a server's or a client's, as a state machine with
//! no socket: bytes in, events out, and the frames to write.
//!
//! Owns: `Connection` and `State`.
//! Never absorbs: reading or writing a socket, a clock (a peer that never
//! answers a close is the caller's timeout), or what a message means.
//! The properties it keeps, tested in `tests.rs`:
//!
//! | State | May send | May receive |
//! |---|---|---|
//! | `Open` | everything | everything |
//! | `CloseSent` (we sent a close) | nothing (section 5.5.1) | everything, until the peer's close |
//! | `CloseReceived` (the peer sent one) | data and our close, no ping or pong (the peer will not read them, and section 5.5.2 owes no pong after a close) | nothing: any byte is an error |
//! | `Closed` (both, or a failure) | nothing | nothing: close the TCP connection now |
//!
//! A ping is answered with a pong of the same payload while the state is
//! `Open`, and a close with a close that echoes its code, once. A fault of
//! the peer, once reported to `fail`, sends one close frame with the code of
//! `Error` unless one went out already, and the connection reads no more
//! (section 7.1.7). This type never sends a second close frame.
//!
//! A message may be read in pieces: `receive_piece` and `answer_part` are
//! `receive` and `answer` for that way, with the same states and the same
//! answers owed. **The pieces are not a message until one with `last` has
//! come** (`decode::Piece`); `decode` has the rules, and what is not done
//! for a compressed message.

use crate::close::{CloseCode, Error};
use crate::decode::{Decoder, Event, Limits, Part, PieceLimits, Role};
use crate::encode::{Encoder, Keys, SendError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Open,
    CloseSent,
    CloseReceived,
    Closed,
}

/// One end of a WebSocket connection.
#[derive(Debug)]
pub struct Connection {
    decoder: Decoder,
    encoder: Encoder,
    received_close: bool,
    failed: bool,
}

impl Connection {
    pub fn server(limits: Limits) -> Connection {
        Connection {
            decoder: Decoder::new(Role::Server, limits),
            encoder: Encoder::new(),
            received_close: false,
            failed: false,
        }
    }

    /// A server's end for a connection that negotiated `permessage-deflate`
    /// (RFC 7692): RSV1 is accepted and compressed messages are decompressed
    /// on the way in, and data messages are compressed on the way out. The
    /// `max_message` limit applies after decompression.
    pub fn server_deflate(limits: Limits) -> Connection {
        Connection {
            decoder: Decoder::new_deflate(Role::Server, limits),
            encoder: Encoder::deflate(),
            received_close: false,
            failed: false,
        }
    }

    /// A client's end: it reads unmasked frames and masks what it writes
    /// with `keys` (see `Keys`).
    pub fn client(limits: Limits, keys: Keys) -> Connection {
        Connection {
            decoder: Decoder::new(Role::Client, limits),
            encoder: Encoder::client(keys),
            received_close: false,
            failed: false,
        }
    }

    /// A client's end for a connection that negotiated `permessage-deflate`
    /// (RFC 7692): see `server_deflate`.
    pub fn client_deflate(limits: Limits, keys: Keys) -> Connection {
        Connection {
            decoder: Decoder::new_deflate(Role::Client, limits),
            encoder: Encoder::client_deflate(keys),
            received_close: false,
            failed: false,
        }
    }

    /// The same connection with `pieces` as the limits of a message that is
    /// read with `receive_piece`; see `Decoder::with_pieces`.
    pub fn with_pieces(self, pieces: PieceLimits) -> Connection {
        Connection { decoder: self.decoder.with_pieces(pieces), ..self }
    }

    pub fn state(&self) -> State {
        match (self.encoder.is_closed(), self.received_close) {
            _ if self.failed => State::Closed,
            (true, true) => State::Closed,
            (true, false) => State::CloseSent,
            (false, true) => State::CloseReceived,
            (false, false) => State::Open,
        }
    }

    /// How many bytes the decoder holds; see `Decoder::buffered`.
    pub fn buffered(&self) -> usize {
        self.decoder.buffered()
    }

    /// Reads bytes of the peer; see `Decoder::feed`. Call `answer` with each
    /// event, and `fail` with an error. `Error::Misuse` (the message in
    /// progress was begun with `receive_piece`) need not fail the
    /// connection: nothing was read.
    pub fn receive(&mut self, input: &[u8]) -> Result<(usize, Option<Event>), Error> {
        if self.failed {
            return Err(Error::Protocol("the connection has failed"));
        }
        let (used, event) = self.decoder.feed(input)?;
        if matches!(event, Some(Event::Close(_))) {
            self.received_close = true;
        }
        Ok((used, event))
    }

    /// **The pieces it gives are not a message until one with `last` has
    /// come**; see `Decoder::feed_piece`, which this is. Call `answer_part`
    /// with each part, and `fail` with an error. `Error::Misuse` (the
    /// message in progress was begun with `receive`) need not fail the
    /// connection: nothing was read.
    pub fn receive_piece(&mut self, input: &[u8]) -> Result<(usize, Option<Part>), Error> {
        if self.failed {
            return Err(Error::Protocol("the connection has failed"));
        }
        let (used, part) = self.decoder.feed_piece(input)?;
        if matches!(part, Some(Part::Close(_) | Part::Cut(_))) {
            self.received_close = true;
        }
        Ok((used, part))
    }

    /// Gives up the message in progress, so that the next one can be read;
    /// see `Decoder::skip_message`.
    pub fn skip_message(&mut self) {
        self.decoder.skip_message();
    }

    /// The frame to write in answer to `event`, if one is owed: a pong for a
    /// ping while the state is `Open`, the close that completes the handshake
    /// for a close that came first. Nothing for the rest.
    pub fn answer(&mut self, event: &Event) -> Option<Vec<u8>> {
        match event {
            Event::Ping(data) if self.state() == State::Open => self.encoder.pong(data).ok(),
            Event::Close(Some(close)) => self.encoder.close(close.code, "").ok(),
            Event::Close(None) => self.encoder.close_without_code().ok(),
            _ => None,
        }
    }

    /// `answer` for a part: the same pong for a ping, the same close for a
    /// close, whether it is `Part::Close` or `Part::Cut`. Nothing for a piece.
    pub fn answer_part(&mut self, part: &Part) -> Option<Vec<u8>> {
        match part {
            Part::Ping(data) if self.state() == State::Open => self.encoder.pong(data).ok(),
            Part::Close(Some(close)) | Part::Cut(Some(close)) => self.encoder.close(close.code, "").ok(),
            Part::Close(None) | Part::Cut(None) => self.encoder.close_without_code().ok(),
            _ => None,
        }
    }

    /// The peer broke the protocol: the close frame that says so (once; none
    /// if a close went out already), after which the state is `Closed`.
    pub fn fail(&mut self, error: Error) -> Option<Vec<u8>> {
        self.failed = true;
        self.encoder
            .close(error.code(), error.reason())
            .or_else(|_| self.encoder.close_without_code())
            .ok()
    }

    /// A text fragment; `text(s, true)` is a whole message. See `Encoder::text`.
    pub fn text(&mut self, text: &str, last: bool) -> Result<Vec<u8>, SendError> {
        self.encoder.text(text, last)
    }

    /// A binary fragment; see `text`.
    pub fn binary(&mut self, data: &[u8], last: bool) -> Result<Vec<u8>, SendError> {
        self.encoder.binary(data, last)
    }

    pub fn ping(&mut self, data: &[u8]) -> Result<Vec<u8>, SendError> {
        // After the peer's close nobody reads a ping: refuse it before the
        // encoder, so a client's mask key is not consumed for a frame that
        // is not written (the encoder stays as it was, see `SendError`).
        if self.received_close && !self.encoder.is_closed() {
            return Err(SendError::PeerClosed);
        }
        self.encoder.ping(data)
    }

    pub fn pong(&mut self, data: &[u8]) -> Result<Vec<u8>, SendError> {
        if self.received_close && !self.encoder.is_closed() {
            return Err(SendError::PeerClosed);
        }
        self.encoder.pong(data)
    }

    /// Starts the closing handshake with a code and a reason of ours.
    pub fn close(&mut self, code: CloseCode, reason: &str) -> Result<Vec<u8>, SendError> {
        self.encoder.close(code, reason)
    }
}
