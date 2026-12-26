//! The server's side of HTTP/3 on the streams of one connection (RFC 9114): requests
//! come out as events, and responses go in.
//!
//! | Rule | Where |
//! |---|---|
//! | the control stream comes first and never ends (sections 6.2.1 and 7.2.4) | `control`, `on_uni` |
//! | streams of an unknown kind are not read (section 6.2) | `on_uni_bytes` |
//! | a malformed request ends its stream, not the connection (section 4.1.2) | `refuse` |
//! | an answer may come before the whole request (section 4.1) | `flush` |
//! | requests after GOAWAY are rejected (section 5.2) | `accept` |
//!
//! It is pure: it holds no socket and no clock, so how long a request may take is the
//! caller's to decide (`cancel`). Once the handshake is complete, and again after each
//! datagram, call `next_event` until it gives nothing.
//!
//! A hostile client can't make it grow. The streams that it may open are limited by the
//! transport parameters, bytes are read from a stream only when no event waits, at most
//! `READ` at a time, and a request's fields are at most `max_section`. Of a response one
//! piece waits here for each stream, and the rest stays with the caller.
//!
//! Field sections use only QPACK's static table, in both directions. So no request ever
//! waits for another stream, and there is no table for an attacker to probe.
//!
//! Never absorbs what a request means, the length of a response's content, server push
//! (which is never used) or datagrams.

use crate::error::{Error, ErrorCode};
use crate::frame::{self, Frame, PeerStreams, Place, Reader, StreamKind};
use crate::message::{Part, Receiver, Request, Response};
use crate::qpack::{Decoder, Encoder, Section};
use crate::quic::Side;
use crate::quic::frame::Direction;
use crate::quic::receive::Read;
use crate::quic::streams::Streams;
use crate::settings::Settings;
use std::collections::{BTreeMap, VecDeque};

/// How many unidirectional streams the transport parameters have to allow the client:
/// for its control stream and the two of QPACK (section 6.2).
pub const MIN_UNI_STREAMS: u64 = 3;

/// How many bytes are read from a stream at a time.
const READ: usize = 16 * 1024;

/// How many bytes of content a DATA frame has at most.
const PIECE: usize = 16 * 1024;

/// The largest frame on the client's control stream. All but SETTINGS are tiny.
const MAX_CONTROL: usize = 4096;

/// What a field adds to the size of its section, besides its name and value (section
/// 4.2.2).
const FIELD_OVERHEAD: u64 = 32;

/// What the client did. All but `Request` and `TooLarge` are about a stream that one of
/// those two named before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// A request's header section. Its content follows.
    Request { stream: u64, request: Request },
    /// A request whose fields are over the limit: answer it with 431. Nothing more of it
    /// comes.
    TooLarge { stream: u64 },
    /// The next bytes of the content, never none.
    Data { stream: u64, bytes: Vec<u8> },
    /// The request is whole. Its trailers were checked and dropped.
    End { stream: u64 },
    /// `send` took less than it was given, and takes more now.
    Room { stream: u64 },
    /// The request is over before its answer was: the client gave it up, or broke a rule.
    Gone { stream: u64 },
}

/// Why a response can't be sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendError {
    /// There is no such request, or no longer.
    Gone,
    /// The final response was given before, or not yet.
    Order,
    /// A client would have to refuse it.
    Malformed,
    /// Its fields are over the client's limit.
    TooLarge,
}

impl std::fmt::Display for SendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            SendError::Gone => "the request is gone",
            SendError::Order => "the parts of the response are out of order",
            SendError::Malformed => "the response is malformed",
            SendError::TooLarge => "the response's fields are over the client's limit",
        })
    }
}

impl std::error::Error for SendError {}

/// A unidirectional stream of the client.
enum Uni {
    /// The start of a kind whose end hasn't come.
    Unnamed(Vec<u8>),
    Control(Reader),
    QpackEncoder,
    QpackDecoder,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    /// Before the final response.
    Start,
    Content,
    Ended,
}

/// Bytes that wait for room in a stream.
#[derive(Default)]
struct Unsent {
    bytes: Vec<u8>,
    done: usize,
}

impl Unsent {
    /// Gives the stream what it has room for. False if the client doesn't want it.
    fn flush(&mut self, stream: u64, streams: &mut Streams) -> bool {
        // An empty write asks whether the client stopped the stream.
        match streams.write(stream, &self.bytes[self.done..]) {
            Ok(count) => self.done += count,
            Err(_) => return false,
        }
        if self.is_empty() {
            *self = Unsent::default();
        }
        true
    }

    fn is_empty(&self) -> bool {
        self.done == self.bytes.len()
    }
}

/// A request that has no whole answer yet.
struct Open {
    reader: Reader,
    receiver: Receiver,
    /// The program knows of it.
    is_told: bool,
    /// What still comes of it is dropped.
    is_skipped: bool,
    /// Its end has come.
    is_whole: bool,
    answer: Answer,
    unsent: Unsent,
    /// The program waits for room.
    is_short: bool,
}

/// HTTP/3 on one connection.
pub struct Server {
    max_section: usize,
    decoder: Decoder,
    encoder: Encoder,
    /// The client's limit on the size of a field section.
    peer_max_section: Option<u64>,
    peer: PeerStreams,
    uni: BTreeMap<u64, Uni>,
    requests: BTreeMap<u64, Open>,
    /// Our control stream, once the client lets us open it.
    control: Option<u64>,
    control_unsent: Unsent,
    /// The first stream whose request wasn't taken.
    next_request: u64,
    is_going_away: bool,
    /// The stream that is read, until it has nothing more.
    current: Option<u64>,
    events: VecDeque<Event>,
    failed: Option<ErrorCode>,
}

impl Server {
    /// The fields of a request may have `max_section` bytes, in the count of
    /// SETTINGS_MAX_FIELD_SECTION_SIZE. A request whose encoded fields alone are longer
    /// closes the connection.
    pub fn new(max_section: u32) -> Server {
        let settings = Settings { max_field_section_size: Some(max_section.into()), ..Settings::default() };
        let mut bytes = Vec::new();
        StreamKind::Control.write(&mut bytes).expect("a small number");
        Frame::Settings(settings).encode(&mut bytes).expect("small numbers");
        Server {
            max_section: max_section as usize,
            decoder: Decoder::new(0, 0, max_section.into()),
            encoder: Encoder::new(true),
            peer_max_section: None,
            peer: PeerStreams::new(Side::Client),
            uni: BTreeMap::new(),
            requests: BTreeMap::new(),
            control: None,
            control_unsent: Unsent { bytes, done: 0 },
            next_request: 0,
            is_going_away: false,
            current: None,
            events: VecDeque::new(),
            failed: None,
        }
    }

    /// Whether every request that was taken has its whole answer.
    pub fn is_idle(&self) -> bool {
        self.requests.is_empty()
    }

    /// What the client did next. An error closes the connection, with this code of the
    /// application, and every later call gives it again.
    pub fn next_event(&mut self, streams: &mut Streams) -> Result<Option<Event>, ErrorCode> {
        loop {
            if let Some(code) = self.failed {
                return Err(code);
            }
            if let Some(event) = self.events.pop_front() {
                return Ok(Some(event));
            }
            match self.step(streams) {
                Ok(true) => {}
                Ok(false) => return Ok(None),
                Err(code) => {
                    self.failed = Some(code);
                    self.events.clear();
                }
            }
        }
    }

    /// Does one thing. False if there is nothing to do.
    fn step(&mut self, streams: &mut Streams) -> Result<bool, ErrorCode> {
        self.control(streams)?;
        self.accept(streams);
        if let Some(stream) = streams.next_writable() {
            self.on_writable(stream, streams);
            return Ok(true);
        }
        let Some(stream) = self.current.or_else(|| streams.next_readable()) else {
            return Ok(false);
        };
        self.current = Some(stream);
        match streams.read(stream, READ) {
            Ok(Read::Waiting) | Err(_) => self.current = None,
            Ok(read) if self.uni.contains_key(&stream) => self.on_uni(stream, read, streams)?,
            Ok(read) => self.on_request(stream, read, streams)?,
        }
        Ok(true)
    }

    /// Opens our control stream, and sends what waits for it.
    fn control(&mut self, streams: &mut Streams) -> Result<(), ErrorCode> {
        if self.control.is_none() {
            self.control = streams.open(Direction::Unidirectional);
        }
        match self.control {
            Some(stream) if !self.control_unsent.flush(stream, streams) => Err(ErrorCode::CLOSED_CRITICAL_STREAM),
            _ => Ok(()),
        }
    }

    fn accept(&mut self, streams: &mut Streams) {
        while let Some(stream) = streams.accept(Direction::Unidirectional) {
            self.uni.insert(stream, Uni::Unnamed(Vec::new()));
        }
        while let Some(stream) = streams.accept(Direction::Bidirectional) {
            if self.is_going_away {
                give_up(stream, ErrorCode::REQUEST_REJECTED, streams);
                continue;
            }
            self.next_request = stream + 4;
            let open = Open {
                reader: Reader::new(Place::Request, Side::Client, self.max_section),
                receiver: Receiver::request(),
                is_told: false,
                is_skipped: false,
                is_whole: false,
                answer: Answer::Start,
                unsent: Unsent::default(),
                is_short: false,
            };
            self.requests.insert(stream, open);
        }
    }

    // The client's unidirectional streams.

    fn on_uni(&mut self, stream: u64, read: Read, streams: &mut Streams) -> Result<(), ErrorCode> {
        match read {
            Read::Data(bytes) => self.on_uni_bytes(stream, &bytes, streams),
            Read::Waiting => Ok(()),
            Read::End | Read::Reset(_) => match self.uni.remove(&stream) {
                Some(Uni::Unnamed(_)) => Ok(()),
                _ => Err(ErrorCode::CLOSED_CRITICAL_STREAM),
            },
        }
    }

    fn on_uni_bytes(&mut self, stream: u64, bytes: &[u8], streams: &mut Streams) -> Result<(), ErrorCode> {
        match self.uni.get_mut(&stream) {
            Some(Uni::Unnamed(start)) => {
                start.extend_from_slice(bytes);
                let Some((kind, len)) = StreamKind::read(start) else {
                    return Ok(());
                };
                let rest = start.split_off(len);
                self.peer.open(kind)?;
                let uni = match kind {
                    StreamKind::Control => Uni::Control(Reader::new(Place::Control, Side::Client, MAX_CONTROL)),
                    StreamKind::QpackEncoder => Uni::QpackEncoder,
                    StreamKind::QpackDecoder => Uni::QpackDecoder,
                    StreamKind::Push(_) | StreamKind::Unknown(_) => {
                        self.uni.remove(&stream);
                        let _ = streams.stop(stream, ErrorCode::STREAM_CREATION_ERROR.0);
                        return Ok(());
                    }
                };
                self.uni.insert(stream, uni);
                self.on_uni_bytes(stream, &rest, streams)
            }
            Some(Uni::Control(reader)) => {
                let mut events = Vec::new();
                reader.read(bytes, &mut events)?;
                for event in events {
                    match event {
                        frame::Event::Frame(Frame::Settings(it)) => self.peer_max_section = it.max_field_section_size,
                        // No push was ever promised (section 7.2.3).
                        frame::Event::Frame(Frame::CancelPush(_)) => return Err(ErrorCode::ID_ERROR),
                        // GOAWAY and MAX_PUSH_ID are only about pushes.
                        _ => {}
                    }
                }
                Ok(())
            }
            Some(Uni::QpackEncoder) => self.decoder.read_encoder_stream(bytes),
            Some(Uni::QpackDecoder) => self.encoder.read_decoder_stream(bytes),
            None => Ok(()),
        }
    }

    // Requests.

    fn on_request(&mut self, stream: u64, read: Read, streams: &mut Streams) -> Result<(), ErrorCode> {
        let result = match read {
            Read::Data(bytes) => self.on_request_bytes(stream, &bytes),
            Read::End => self.on_request_end(stream),
            Read::Reset(_) => Err(Error::Stream(ErrorCode::REQUEST_CANCELLED)),
            Read::Waiting => Ok(()),
        };
        match result {
            Ok(()) => Ok(()),
            Err(Error::Connection(code)) => Err(code),
            Err(Error::Stream(code)) => {
                self.refuse(stream, code, streams);
                Ok(())
            }
        }
    }

    fn on_request_bytes(&mut self, stream: u64, bytes: &[u8]) -> Result<(), Error> {
        let Some(open) = self.requests.get_mut(&stream).filter(|it| !it.is_skipped) else {
            return Ok(());
        };
        let mut events = Vec::new();
        open.reader.read(bytes, &mut events).map_err(Error::Connection)?;
        for event in events {
            let section = match event {
                frame::Event::DataStart(len) => {
                    open.receiver.data(len)?;
                    continue;
                }
                frame::Event::Data(bytes) => {
                    self.events.push_back(Event::Data { stream, bytes });
                    continue;
                }
                frame::Event::Frame(Frame::Headers(section)) => section,
                // The reader has refused it already.
                frame::Event::Frame(_) => return Err(Error::Connection(ErrorCode::FRAME_UNEXPECTED)),
            };
            open.receiver.check_headers()?;
            match self.decoder.decode(stream, &section).map_err(Error::Connection)? {
                Section::Fields(fields) => {
                    if let Part::Request(request) = open.receiver.headers(fields)? {
                        open.is_told = true;
                        self.events.push_back(Event::Request { stream, request });
                    }
                }
                Section::TooLarge if !open.is_told => {
                    (open.is_told, open.is_skipped) = (true, true);
                    self.events.push_back(Event::TooLarge { stream });
                    return Ok(());
                }
                Section::TooLarge => return Err(Error::Stream(ErrorCode::EXCESSIVE_LOAD)),
                // Our table has no room, so nothing can refer to it.
                Section::Blocked(_) => return Err(Error::Connection(ErrorCode::QPACK_DECOMPRESSION_FAILED)),
            }
        }
        Ok(())
    }

    fn on_request_end(&mut self, stream: u64) -> Result<(), Error> {
        let Some(open) = self.requests.get_mut(&stream) else {
            return Ok(());
        };
        if !open.is_skipped {
            open.reader.end().map_err(Error::Connection)?;
            open.receiver.end()?;
            self.events.push_back(Event::End { stream });
        }
        open.is_whole = true;
        Ok(())
    }

    /// Ends a request with this code, and tells the program if it knew of it.
    fn refuse(&mut self, stream: u64, code: ErrorCode, streams: &mut Streams) {
        give_up(stream, code, streams);
        if self.requests.remove(&stream).is_some_and(|it| it.is_told) {
            self.events.push_back(Event::Gone { stream });
        }
    }

    // Responses.

    fn on_writable(&mut self, stream: u64, streams: &mut Streams) {
        // The control stream has its own check, and a whole answer that is still on its
        // way must not be cut.
        if !self.requests.contains_key(&stream) {
            return;
        }
        if self.flush(stream, streams).is_err() {
            self.refuse(stream, ErrorCode::REQUEST_CANCELLED, streams);
        } else if let Some(open) = self.requests.get_mut(&stream).filter(|it| it.is_short && it.unsent.is_empty()) {
            open.is_short = false;
            self.events.push_back(Event::Room { stream });
        }
    }

    /// Sends what waits for room, and forgets the request once its answer is whole.
    fn flush(&mut self, stream: u64, streams: &mut Streams) -> Result<(), SendError> {
        let open = self.requests.get_mut(&stream).ok_or(SendError::Gone)?;
        if !open.unsent.flush(stream, streams) {
            return Err(SendError::Gone);
        }
        if open.answer == Answer::Ended && open.unsent.is_empty() {
            let is_whole = open.is_whole;
            streams.finish(stream).map_err(|_| SendError::Gone)?;
            if !is_whole {
                // The client needs not send the rest.
                let _ = streams.stop(stream, ErrorCode::NO_ERROR.0);
            }
            self.forget(stream);
        }
        Ok(())
    }

    /// The program is done with a request, and hears no more of it.
    fn forget(&mut self, stream: u64) {
        self.requests.remove(&stream);
        self.events.retain(|event| match event {
            Event::Request { stream: other, .. }
            | Event::TooLarge { stream: other }
            | Event::Data { stream: other, .. }
            | Event::End { stream: other }
            | Event::Room { stream: other }
            | Event::Gone { stream: other } => *other != stream,
        });
    }

    /// As `flush`, for a call of the program: the error tells it that the client is gone.
    fn flush_now(&mut self, stream: u64, streams: &mut Streams) -> Result<(), SendError> {
        self.flush(stream, streams).inspect_err(|_| self.cancel(stream, ErrorCode::REQUEST_CANCELLED, streams))
    }

    fn answer(&mut self, stream: u64, expected: Answer) -> Result<&mut Open, SendError> {
        let open = self.requests.get_mut(&stream).ok_or(SendError::Gone)?;
        if open.answer == expected { Ok(open) } else { Err(SendError::Order) }
    }

    /// Sends a response's header section: any number of interim ones, and then the final
    /// one, which with `is_end` is the whole response. An error but `Gone` changes nothing.
    pub fn respond(
        &mut self,
        stream: u64,
        response: &Response,
        is_end: bool,
        streams: &mut Streams,
    ) -> Result<(), SendError> {
        self.answer(stream, Answer::Start)?;
        let fields = response.to_fields().map_err(|_| SendError::Malformed)?;
        if is_end && response.is_interim() {
            return Err(SendError::Malformed);
        }
        let size = fields.iter().map(|it| (it.name.len() + it.value.len()) as u64 + FIELD_OVERHEAD).sum::<u64>();
        if self.peer_max_section.is_some_and(|it| size > it) {
            return Err(SendError::TooLarge);
        }
        let mut section = Vec::new();
        self.encoder.encode(stream, &fields, &mut section);
        let open = self.answer(stream, Answer::Start)?;
        Frame::Headers(section).encode(&mut open.unsent.bytes).map_err(|_| SendError::TooLarge)?;
        if !response.is_interim() {
            open.answer = if is_end { Answer::Ended } else { Answer::Content };
        }
        self.flush_now(stream, streams)
    }

    /// Sends the next bytes of the content, and tells how many it took. After fewer than
    /// all, `Room` tells when to go on.
    pub fn send(&mut self, stream: u64, data: &[u8], streams: &mut Streams) -> Result<usize, SendError> {
        self.answer(stream, Answer::Content)?;
        let mut taken = 0;
        while taken < data.len() {
            let open = self.answer(stream, Answer::Content)?;
            if !open.unsent.is_empty() {
                open.is_short = true;
                break;
            }
            let piece = &data[taken..data.len().min(taken + PIECE)];
            Frame::Data(piece.to_vec()).encode(&mut open.unsent.bytes).map_err(|_| SendError::TooLarge)?;
            taken += piece.len();
            self.flush_now(stream, streams)?;
        }
        Ok(taken)
    }

    /// The response is whole after what `send` took.
    pub fn finish(&mut self, stream: u64, streams: &mut Streams) -> Result<(), SendError> {
        self.answer(stream, Answer::Content)?.answer = Answer::Ended;
        self.flush_now(stream, streams)
    }

    /// Gives up a request and its answer, with this code. The client sees a cut response,
    /// never one that looks whole.
    pub fn cancel(&mut self, stream: u64, code: ErrorCode, streams: &mut Streams) {
        if self.requests.contains_key(&stream) {
            give_up(stream, code, streams);
            self.forget(stream);
        }
    }

    /// Takes no more requests. Those that were taken are still answered: close the
    /// connection once `is_idle`. The client may send all others again elsewhere.
    pub fn go_away(&mut self) {
        if !std::mem::replace(&mut self.is_going_away, true) {
            let frame = Frame::GoAway(self.next_request);
            frame.encode(&mut self.control_unsent.bytes).expect("a stream's number fits");
        }
    }
}

/// Ends both directions of a stream.
fn give_up(stream: u64, code: ErrorCode, streams: &mut Streams) {
    // An error means that a direction is over already.
    let _ = streams.reset(stream, code.0);
    let _ = streams.stop(stream, code.0);
}
