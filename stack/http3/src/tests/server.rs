//! The server's side of HTTP/3 over the streams of a client that does what the test says.

use super::{Numbers, unhex};
use crate::error::ErrorCode;
use crate::frame::{self, Frame, Place, Reader};
use crate::message::{Part, Receiver, Request, Response};
use crate::qpack::{Decoder, Encoder, Header, Section};
use crate::quic::Side;
use crate::quic::frame::{Direction, Frame as Quic};
use crate::quic::params::Params;
use crate::quic::receive::Read;
use crate::quic::streams::{SentFrame, Streams};
use crate::server::{Event, SendError, Server};
use crate::settings::Settings;

use Direction::{Bidirectional, Unidirectional};

const MAX_SECTION: u32 = 300;
/// No loop here takes as many rounds, unless it would never end.
const ROUNDS: usize = 10_000;
/// A control stream with an empty SETTINGS frame.
const CONTROL: &str = "00 0400";

fn params() -> Params {
    Params {
        initial_max_data: 1 << 16,
        initial_max_stream_data_bidi_local: 1 << 14,
        initial_max_stream_data_bidi_remote: 1 << 15,
        initial_max_stream_data_uni: 1 << 14,
        initial_max_streams_bidi: 8,
        initial_max_streams_uni: 4,
        ..Params::default()
    }
}

/// A client's streams, and a server on the other end.
struct Pair {
    client: Streams,
    server: Streams,
    http: Server,
    /// The streams that the server asked the client to stop, with its codes.
    stops: Vec<(u64, u64)>,
}

impl Pair {
    /// With nothing sent yet, and these limits of the client.
    fn silent(limits: Params) -> Pair {
        let mut client = Streams::new(Side::Client, &limits, 1 << 14);
        let mut server = Streams::new(Side::Server, &params(), 1 << 14);
        client.on_params(&params()).unwrap();
        server.on_params(&limits).unwrap();
        Pair { client, server, http: Server::new(MAX_SECTION), stops: Vec::new() }
    }

    fn new() -> Pair {
        let mut it = Pair::silent(params());
        assert_eq!(it.uni(CONTROL), 2);
        assert_eq!(it.events(), []);
        it
    }

    /// Everything that waits goes both ways and is acknowledged.
    fn carry(&mut self) {
        for _ in 0..ROUNDS {
            let up = move_frames(&mut self.client, &mut self.server);
            let down = move_frames(&mut self.server, &mut self.client);
            if up.is_empty() && down.is_empty() {
                return;
            }
            self.stops.extend(down.iter().filter_map(|it| match it {
                Quic::StopSending { stream, code } => Some((*stream, *code)),
                _ => None,
            }));
        }
        panic!("the frames never end");
    }

    /// The client opens a stream and sends this on it.
    fn uni(&mut self, bytes: &str) -> u64 {
        let stream = self.client.open(Unidirectional).unwrap();
        self.say(stream, &unhex(bytes));
        stream
    }

    fn say(&mut self, stream: u64, bytes: &[u8]) {
        assert_eq!(self.client.write(stream, bytes), Ok(bytes.len()));
        self.carry();
    }

    /// The client opens a request's stream and sends this on it, and maybe its end.
    fn ask(&mut self, bytes: &[u8], is_end: bool) -> u64 {
        let stream = self.client.open(Bidirectional).unwrap();
        self.say(stream, bytes);
        if is_end {
            self.end(stream);
        }
        stream
    }

    fn end(&mut self, stream: u64) {
        self.client.finish(stream).unwrap();
        self.carry();
    }

    fn next(&mut self) -> Result<Option<Event>, ErrorCode> {
        let event = self.http.next_event(&mut self.server);
        self.carry();
        event
    }

    fn events(&mut self) -> Vec<Event> {
        let events: Vec<Event> = std::iter::from_fn(|| self.next().unwrap()).take(ROUNDS).collect();
        assert!(events.len() < ROUNDS, "the events never end");
        events
    }

    /// The code that the connection has to be closed with.
    fn failure(&mut self) -> ErrorCode {
        let code = loop {
            match self.next() {
                Ok(Some(_)) => {}
                Ok(None) => panic!("no failure"),
                Err(code) => break code,
            }
        };
        assert_eq!(self.next(), Err(code));
        code
    }

    fn respond(&mut self, stream: u64, response: &Response, is_end: bool) -> Result<(), SendError> {
        let result = self.http.respond(stream, response, is_end, &mut self.server);
        self.carry();
        result
    }

    fn send(&mut self, stream: u64, data: &[u8]) -> Result<usize, SendError> {
        let result = self.http.send(stream, data, &mut self.server);
        self.carry();
        result
    }

    fn finish(&mut self, stream: u64) -> Result<(), SendError> {
        let result = self.http.finish(stream, &mut self.server);
        self.carry();
        result
    }

    /// What came to the client on a stream, and how it ended, if it did.
    fn heard(&mut self, stream: u64) -> (Vec<u8>, Option<Read>) {
        let mut bytes = Vec::new();
        for _ in 0..ROUNDS {
            match self.client.read(stream, usize::MAX).unwrap() {
                Read::Data(data) => bytes.extend(data),
                Read::Waiting => return (bytes, None),
                end => return (bytes, Some(end)),
            }
            self.carry();
        }
        panic!("the stream never ends");
    }

    /// What comes until the stream ends, with no more news for the program.
    fn rest(&mut self, stream: u64) -> (Vec<u8>, Read) {
        let mut heard = Vec::new();
        for _ in 0..ROUNDS {
            self.carry();
            assert_eq!(self.events(), []);
            let (bytes, end) = self.heard(stream);
            heard.extend(bytes);
            if let Some(end) = end {
                return (heard, end);
            }
        }
        panic!("the stream never ends");
    }

    /// The code that the server asked the client with to send no more.
    fn stopped(&self, stream: u64) -> Option<ErrorCode> {
        self.stops.iter().find(|it| it.0 == stream).map(|it| ErrorCode(it.1))
    }
}

/// Moves everything that waits, and tells what that was.
fn move_frames(from: &mut Streams, to: &mut Streams) -> Vec<Quic> {
    let mut moved = Vec::new();
    while let Some(frame) = from.next_frame(1200) {
        assert!(moved.len() < ROUNDS, "the frames never end");
        to.on_frame(&frame).unwrap();
        from.on_acked(&SentFrame::of(&frame).unwrap());
        moved.push(frame);
    }
    moved
}

fn field(name: &str, value: &str) -> Header {
    Header::new(name.as_bytes(), value.as_bytes())
}

fn headers(fields: &[Header]) -> Vec<u8> {
    let mut section = Vec::new();
    Encoder::new(false).encode(0, fields, &mut section);
    framed(&Frame::Headers(section))
}

fn framed(frame: &Frame) -> Vec<u8> {
    let mut out = Vec::new();
    frame.encode(&mut out).unwrap();
    out
}

fn data(bytes: &[u8]) -> Vec<u8> {
    framed(&Frame::Data(bytes.to_vec()))
}

fn request(fields: &[Header]) -> Request {
    let start = [(":method", "POST"), (":scheme", "https"), (":authority", "example.test"), (":path", "/")];
    let all = start.iter().map(|it| field(it.0, it.1)).chain(fields.iter().cloned());
    Request::from_fields(all.collect()).unwrap()
}

/// A good request's HEADERS frame.
fn head(fields: &[Header]) -> Vec<u8> {
    headers(&request(fields).to_fields().unwrap())
}

fn status(status: u16) -> Response {
    Response { status, fields: vec![field("server", "rattle")] }
}

/// The parts of a response and its content.
fn parsed(bytes: &[u8]) -> (Vec<Part>, Vec<u8>) {
    let mut events = Vec::new();
    let mut reader = Reader::new(Place::Request, Side::Server, 1000);
    reader.read(bytes, &mut events).unwrap();
    reader.end().unwrap();
    let (mut receiver, mut decoder) = (Receiver::response(b"POST"), Decoder::new(0, 0, 1000));
    let (mut parts, mut content) = (Vec::new(), Vec::new());
    for event in events {
        match event {
            frame::Event::DataStart(len) => receiver.data(len).unwrap(),
            frame::Event::Data(bytes) => content.extend(bytes),
            frame::Event::Frame(Frame::Headers(section)) => match decoder.decode(0, &section).unwrap() {
                Section::Fields(fields) => parts.push(receiver.headers(fields).unwrap()),
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        }
    }
    receiver.end().unwrap();
    (parts, content)
}

#[test]
fn a_request_goes_out_and_its_answer_comes_back() {
    let mut it = Pair::new();
    let fields = [field("content-length", "5"), field("cookie", "a=b")];
    let trailers = headers(&[field("checksum", "1")]);
    let stream = it.ask(&[head(&fields), data(b"que"), data(b"ry"), trailers].concat(), true);
    let expected = [
        Event::Request { stream, request: request(&fields) },
        Event::Data { stream, bytes: b"que".to_vec() },
        Event::Data { stream, bytes: b"ry".to_vec() },
        Event::End { stream },
    ];
    assert_eq!(it.events(), expected);
    assert!(!it.http.is_idle());
    let hint = Response { status: 103, fields: vec![field("link", "</style.css>")] };
    it.respond(stream, &hint, false).unwrap();
    it.respond(stream, &status(200), false).unwrap();
    assert_eq!((it.send(stream, b"ans"), it.send(stream, b""), it.send(stream, b"wer")), (Ok(3), Ok(0), Ok(3)));
    it.finish(stream).unwrap();
    assert!(it.http.is_idle());
    let (bytes, end) = it.heard(stream);
    assert_eq!(end, Some(Read::End));
    assert_eq!(parsed(&bytes), (vec![Part::Interim(hint), Part::Response(status(200))], b"answer".to_vec()));
    // One without content, on the next stream.
    let stream = it.ask(&head(&[]), true);
    assert_eq!(it.events().len(), 2);
    it.respond(stream, &status(204), true).unwrap();
    assert!(it.http.is_idle());
    let (bytes, end) = it.heard(stream);
    assert_eq!((parsed(&bytes), end), ((vec![Part::Response(status(204))], Vec::new()), Some(Read::End)));
}

#[test]
fn the_control_stream_comes_first_with_the_settings() {
    // The client lets us open no stream at first.
    let mut it = Pair::silent(Params { initial_max_streams_uni: 0, ..params() });
    assert_eq!(it.events(), []);
    assert_eq!(it.client.accept(Unidirectional), None);
    it.server.on_frame(&Quic::MaxStreams { direction: Unidirectional, limit: 1 }).unwrap();
    assert_eq!(it.http.next_event(&mut it.server), Ok(None));
    let Some(Quic::Stream { stream: 3, offset: 0, fin: false, data }) = it.server.next_frame(1200) else {
        panic!("no control stream");
    };
    let settings = Settings { max_field_section_size: Some(MAX_SECTION.into()), ..Settings::default() };
    assert_eq!(data, [vec![0], framed(&Frame::Settings(settings))].concat());
    assert_eq!(it.events(), []);
    assert_eq!(it.server.next_frame(1200), None);
}

#[test]
fn a_connection_ends_with_a_stream_that_it_needs() {
    for kind in [CONTROL, "02", "03"] {
        for is_reset in [false, true] {
            let mut it = if kind == CONTROL { Pair::silent(params()) } else { Pair::new() };
            let stream = it.uni(kind);
            assert_eq!(it.events(), []);
            if is_reset {
                it.client.reset(stream, 0).unwrap();
            } else {
                it.client.finish(stream).unwrap();
            }
            it.carry();
            assert_eq!(it.failure(), ErrorCode::CLOSED_CRITICAL_STREAM, "{kind} {is_reset}");
        }
    }
    // The client may not refuse ours either.
    let mut it = Pair::new();
    it.client.stop(3, 0).unwrap();
    it.carry();
    assert_eq!(it.failure(), ErrorCode::CLOSED_CRITICAL_STREAM);
}

#[test]
fn a_client_opens_each_stream_once_and_never_a_push() {
    for (bytes, code) in [
        (CONTROL, ErrorCode::STREAM_CREATION_ERROR),
        ("01 00", ErrorCode::STREAM_CREATION_ERROR),
        // An instruction for a table that has no room, and an acknowledgment of nothing.
        ("02 3f01", ErrorCode::QPACK_ENCODER_STREAM_ERROR),
        ("03 80", ErrorCode::QPACK_DECODER_STREAM_ERROR),
    ] {
        let mut it = Pair::new();
        it.uni(bytes);
        assert_eq!(it.failure(), code, "{bytes}");
    }
    for (bytes, code) in [
        // GOAWAY before SETTINGS, SETTINGS twice, and a push that was never promised.
        ("00 070100", ErrorCode::MISSING_SETTINGS),
        ("00 0400 0400", ErrorCode::FRAME_UNEXPECTED),
        ("00 0400 030100", ErrorCode::ID_ERROR),
    ] {
        let mut it = Pair::silent(params());
        it.uni(bytes);
        assert_eq!(it.failure(), code, "{bytes}");
    }
    // Frames about pushes, of which there are none.
    let mut it = Pair::silent(params());
    it.uni("00 0400 0d0105 070100");
    assert_eq!(it.events(), []);
}

#[test]
fn streams_of_an_unknown_kind_are_not_read() {
    let mut it = Pair::new();
    let stream = it.uni("21 ffff");
    assert_eq!(it.events(), []);
    assert_eq!(it.stopped(stream), Some(ErrorCode::STREAM_CREATION_ERROR));
    // Its last byte alone would be that of the QPACK encoder's.
    let stream = it.uni("41");
    it.events();
    it.say(stream, &[0x02]);
    it.events();
    assert_eq!(it.stopped(stream), Some(ErrorCode::STREAM_CREATION_ERROR));
    // The encoder's in two pieces, and one that never comes whole.
    let stream = it.uni("40");
    assert_eq!(it.events(), []);
    it.say(stream, &[0x02]);
    assert_eq!(it.events(), []);
    it.end(stream);
    assert_eq!(it.failure(), ErrorCode::CLOSED_CRITICAL_STREAM);
    for is_reset in [false, true] {
        let mut it = Pair::new();
        let stream = it.uni("40");
        assert_eq!(it.events(), []);
        if is_reset {
            it.client.reset(stream, 0).unwrap();
        } else {
            it.client.finish(stream).unwrap();
        }
        it.carry();
        assert_eq!(it.events(), []);
    }
}

#[test]
fn a_bad_request_ends_only_its_stream() {
    let unnamed = headers(&[field(":method", "GET")]);
    let long = head(&[field("content-length", "2")]);
    let trailers = headers(&[field(":path", "/")]);
    for (bytes, is_told, code) in [
        (Vec::new(), false, ErrorCode::REQUEST_INCOMPLETE),
        (unnamed, false, ErrorCode::MESSAGE_ERROR),
        // Too little content, too much, and bad trailers.
        ([long.clone(), data(b"a")].concat(), true, ErrorCode::MESSAGE_ERROR),
        ([long, data(b"abc")].concat(), true, ErrorCode::MESSAGE_ERROR),
        ([head(&[]), trailers].concat(), true, ErrorCode::MESSAGE_ERROR),
    ] {
        let mut it = Pair::new();
        let stream = it.ask(&bytes, true);
        let events = it.events();
        assert_eq!(events.last() == Some(&Event::Gone { stream }), is_told, "{bytes:?}");
        assert_eq!(events.is_empty(), !is_told, "{bytes:?}");
        assert!(!events.contains(&Event::End { stream }));
        assert!(it.http.is_idle());
        assert_eq!(it.heard(stream), (Vec::new(), Some(Read::Reset(code.0))));
        assert_eq!(it.respond(stream, &status(200), true), Err(SendError::Gone));
        // The next one is answered.
        let next = it.ask(&head(&[]), true);
        assert_eq!(it.events().len(), 2);
        it.respond(next, &status(200), true).unwrap();
        assert_eq!(it.heard(next).1, Some(Read::End));
    }
}

#[test]
fn a_client_that_goes_on_after_a_bad_request_is_told_to_stop() {
    let mut it = Pair::new();
    let stream = it.ask(&headers(&[field(":method", "GET")]), false);
    assert_eq!(it.events(), []);
    assert_eq!(it.stopped(stream), Some(ErrorCode::MESSAGE_ERROR));
}

#[test]
fn a_frame_out_of_place_closes_the_connection() {
    let trailers = headers(&[field("checksum", "1")]);
    for (bytes, code) in [
        (data(b"early"), ErrorCode::FRAME_UNEXPECTED),
        (unhex("0400"), ErrorCode::FRAME_UNEXPECTED),
        ([head(&[]), trailers.clone(), trailers].concat(), ErrorCode::FRAME_UNEXPECTED),
        // The stream ends inside a frame.
        ([head(&[]), unhex("00 05 00")].concat(), ErrorCode::FRAME_ERROR),
        // A field section that refers to the table, which has no room.
        (unhex("01 03 020080"), ErrorCode::QPACK_DECOMPRESSION_FAILED),
        // More than a frame may have, whatever is in it.
        (unhex("01 412d"), ErrorCode::EXCESSIVE_LOAD),
    ] {
        let mut it = Pair::new();
        it.ask(&bytes, true);
        assert_eq!(it.failure(), code, "{bytes:?}");
    }
}

#[test]
fn a_request_with_too_many_fields_can_be_answered() {
    // Each is short on the wire, and counts 32 more.
    let many: Vec<Header> = (0..8).map(|_| field("accept", "*/*")).collect();
    let mut it = Pair::new();
    let stream = it.ask(&[head(&many), data(b"content")].concat(), false);
    assert_eq!(it.events(), [Event::TooLarge { stream }]);
    it.say(stream, &data(b"more"));
    assert_eq!(it.events(), []);
    it.respond(stream, &status(431), true).unwrap();
    let (bytes, end) = it.heard(stream);
    assert_eq!((parsed(&bytes).0, end), (vec![Part::Response(status(431))], Some(Read::End)));
    // Its end is no news, and a reset is.
    let stream = it.ask(&head(&many), true);
    assert_eq!(it.events(), [Event::TooLarge { stream }]);
    let stream = it.ask(&head(&many), false);
    assert_eq!(it.events(), [Event::TooLarge { stream }]);
    it.client.reset(stream, 0).unwrap();
    it.carry();
    assert_eq!(it.events(), [Event::Gone { stream }]);
    // As trailers they end the request.
    let many = [&many[..], &many[..]].concat();
    let stream = it.ask(&[head(&[]), headers(&many)].concat(), true);
    assert_eq!(it.events().last(), Some(&Event::Gone { stream }));
    assert_eq!(it.heard(stream).1, Some(Read::Reset(ErrorCode::EXCESSIVE_LOAD.0)));
}

#[test]
fn an_answer_may_come_before_the_whole_request() {
    let mut it = Pair::new();
    let stream = it.ask(&[head(&[]), data(b"a")].concat(), false);
    assert!(matches!(it.next(), Ok(Some(Event::Request { .. }))));
    it.respond(stream, &status(200), true).unwrap();
    // Neither what waits nor what comes later is news.
    assert_eq!(it.events(), []);
    assert_eq!(it.stopped(stream), Some(ErrorCode::NO_ERROR));
    assert_eq!(it.heard(stream).1, Some(Read::End));
    // After a whole request there is nothing to stop.
    let stream = it.ask(&head(&[]), false);
    assert_eq!(it.events().len(), 1);
    it.client.finish(stream).unwrap();
    it.carry();
    assert_eq!(it.events(), [Event::End { stream }]);
    it.respond(stream, &status(200), true).unwrap();
    assert_eq!(it.stopped(stream), None);
}

#[test]
fn a_client_can_give_up_a_request() {
    // By a reset of its side, and by refusing the answer.
    for is_reset in [true, false] {
        let mut it = Pair::new();
        let stream = it.ask(&head(&[]), !is_reset);
        it.events();
        it.respond(stream, &status(200), false).unwrap();
        if is_reset {
            it.client.reset(stream, ErrorCode::REQUEST_CANCELLED.0).unwrap();
        } else {
            it.client.stop(stream, ErrorCode::REQUEST_CANCELLED.0).unwrap();
        }
        // The server looks before it sends again.
        move_frames(&mut it.client, &mut it.server);
        assert_eq!(it.events(), [Event::Gone { stream }], "{is_reset}");
        assert_eq!(it.send(stream, b"answer"), Err(SendError::Gone));
        assert!(it.http.is_idle());
        if is_reset {
            assert_eq!(it.heard(stream).1, Some(Read::Reset(ErrorCode::REQUEST_CANCELLED.0)));
        }
        assert_eq!(it.events(), []);
    }
    // The program may find out first.
    let mut it = Pair::new();
    let stream = it.ask(&head(&[]), true);
    it.events();
    it.client.stop(stream, 0).unwrap();
    it.carry();
    assert_eq!(it.respond(stream, &status(200), false), Err(SendError::Gone));
    assert!(it.http.is_idle());
    assert_eq!(it.events(), []);
}

#[test]
fn a_long_answer_waits_for_room() {
    let mut it = Pair::new();
    let stream = it.ask(&head(&[]), true);
    it.events();
    it.respond(stream, &status(200), false).unwrap();
    let content = Numbers(7).bytes(200_000);
    let (mut sent, mut heard, mut rounds) = (0, Vec::new(), 0);
    while sent < content.len() {
        let count = it.send(stream, &content[sent..]).unwrap();
        sent += count;
        if sent < content.len() {
            assert_eq!(it.send(stream, &content[sent..]), Ok(0));
            let mut events = it.events();
            if events.is_empty() {
                // The client's window is full too.
                heard.extend(it.heard(stream).0);
                events = it.events();
            }
            assert_eq!(events, [Event::Room { stream }]);
        }
        rounds += 1;
        assert!(count <= 1 << 16, "{count}");
    }
    assert!(rounds > 5, "{rounds}");
    it.finish(stream).unwrap();
    let (rest, end) = it.rest(stream);
    heard.extend(rest);
    assert_eq!(end, Read::End);
    assert!(it.http.is_idle());
    assert!(parsed(&heard).1 == content);
}

#[test]
fn the_end_of_an_answer_waits_for_its_last_bytes() {
    let mut it = Pair::new();
    let stream = it.ask(&head(&[]), true);
    it.events();
    it.respond(stream, &status(200), false).unwrap();
    // The send buffer has room for only a part of the second piece.
    for len in [16_300, 200] {
        assert_eq!(it.http.send(stream, &vec![1; len], &mut it.server), Ok(len));
    }
    assert_eq!(it.http.finish(stream, &mut it.server), Ok(()));
    assert!(!it.http.is_idle());
    assert_eq!(it.http.finish(stream, &mut it.server), Err(SendError::Order));
    let (heard, end) = it.rest(stream);
    assert!(it.http.is_idle());
    assert_eq!((parsed(&heard).1.len(), end), (16_500, Read::End));
}

#[test]
fn room_is_news_only_for_who_waits() {
    let mut it = Pair::new();
    let stream = it.ask(&head(&[]), true);
    it.events();
    it.respond(stream, &status(200), false).unwrap();
    for is_waiting in [true, false] {
        for len in [16_300, 200] {
            assert_eq!(it.http.send(stream, &vec![1; len], &mut it.server), Ok(len));
        }
        if is_waiting {
            assert_eq!(it.http.send(stream, &[1], &mut it.server), Ok(0));
        }
        let mut events = Vec::new();
        for _ in 0..3 {
            it.carry();
            events.extend(it.events());
            it.heard(stream);
        }
        assert_eq!(events, if is_waiting { vec![Event::Room { stream }] } else { Vec::new() });
    }
}

#[test]
fn a_whole_answer_is_not_cut_by_late_news_of_room() {
    let mut it = Pair::new();
    let stream = it.ask(&head(&[]), true);
    it.events();
    it.respond(stream, &status(200), false).unwrap();
    let content = vec![1; 16_300];
    // The send buffer is full, and then empty, and nobody asked for news yet.
    assert_eq!(it.http.send(stream, &content, &mut it.server), Ok(16_300));
    assert_eq!(it.http.send(stream, &content[..200], &mut it.server), Ok(200));
    let frames: Vec<Quic> = std::iter::from_fn(|| it.server.next_frame(1200)).collect();
    for frame in &frames {
        it.client.on_frame(frame).unwrap();
        it.server.on_acked(&SentFrame::of(frame).unwrap());
    }
    let (mut heard, _) = it.heard(stream);
    it.http.finish(stream, &mut it.server).unwrap();
    assert!(it.http.is_idle());
    // The end is still on its way.
    assert_eq!(it.http.next_event(&mut it.server), Ok(None));
    it.carry();
    let (rest, end) = it.heard(stream);
    heard.extend(rest);
    assert_eq!((parsed(&heard).1.len(), end), (16_500, Some(Read::End)));
}

#[test]
fn a_program_can_give_up_a_request() {
    let mut it = Pair::new();
    let stream = it.ask(&[head(&[]), data(b"a")].concat(), false);
    it.next().unwrap();
    it.respond(stream, &status(200), false).unwrap();
    it.http.cancel(stream, ErrorCode::INTERNAL_ERROR, &mut it.server);
    it.carry();
    assert!(it.http.is_idle());
    assert_eq!(it.events(), []);
    assert_eq!(it.stopped(stream), Some(ErrorCode::INTERNAL_ERROR));
    assert_eq!(it.heard(stream).1, Some(Read::Reset(ErrorCode::INTERNAL_ERROR.0)));
    // One that is answered stays so.
    let stream = it.ask(&head(&[]), true);
    it.events();
    it.http.respond(stream, &status(200), true, &mut it.server).unwrap();
    it.http.cancel(stream, ErrorCode::INTERNAL_ERROR, &mut it.server);
    it.carry();
    assert_eq!(it.heard(stream).1, Some(Read::End));
}

#[test]
fn a_response_has_one_head_and_its_parts_in_order() {
    let mut it = Pair::new();
    let stream = it.ask(&head(&[]), true);
    it.events();
    assert_eq!(it.respond(stream + 4, &status(200), true), Err(SendError::Gone));
    assert_eq!((it.send(stream, b"a"), it.finish(stream)), (Err(SendError::Order), Err(SendError::Order)));
    let bad = Response { status: 200, fields: vec![field("connection", "close")] };
    assert_eq!(it.respond(stream, &bad, false), Err(SendError::Malformed));
    assert_eq!(it.respond(stream, &status(103), true), Err(SendError::Malformed));
    it.respond(stream, &status(200), false).unwrap();
    assert_eq!(it.respond(stream, &status(200), false), Err(SendError::Order));
    it.finish(stream).unwrap();
    // What was refused left nothing behind.
    assert_eq!(parsed(&it.heard(stream).0).0, [Part::Response(status(200))]);
    assert_eq!(it.send(stream, b"a"), Err(SendError::Gone));
}

#[test]
fn a_response_keeps_to_the_clients_limit_on_fields() {
    // ":status: 200" and "server: rattle" are 42 and 44 bytes.
    for (limit, expected) in [(86, Ok(())), (85, Err(SendError::TooLarge))] {
        let settings = Settings { max_field_section_size: Some(limit), ..Settings::default() };
        let mut it = Pair::silent(params());
        let control = it.client.open(Unidirectional).unwrap();
        it.say(control, &[vec![0], framed(&Frame::Settings(settings))].concat());
        let stream = it.ask(&head(&[]), true);
        it.events();
        assert_eq!(it.respond(stream, &status(200), true), expected);
        assert_eq!(it.http.is_idle(), expected.is_ok());
    }
}

#[test]
fn requests_after_goaway_are_rejected() {
    let mut it = Pair::new();
    let control = it.client.accept(Unidirectional).unwrap();
    it.heard(control);
    let first = it.ask(&head(&[]), true);
    it.events();
    it.http.go_away();
    it.http.go_away();
    let late = it.ask(&head(&[]), true);
    assert_eq!(it.events(), []);
    assert_eq!(it.heard(control), (framed(&Frame::GoAway(late)), None));
    assert_eq!(it.heard(late), (Vec::new(), Some(Read::Reset(ErrorCode::REQUEST_REJECTED.0))));
    let slow = it.ask(b"", false);
    it.say(slow, &head(&[]));
    assert_eq!(it.events(), []);
    assert_eq!(it.stopped(slow), Some(ErrorCode::REQUEST_REJECTED));
    // The one from before is still answered.
    assert!(!it.http.is_idle());
    it.respond(first, &status(200), true).unwrap();
    assert_eq!(it.heard(first).1, Some(Read::End));
    assert!(it.http.is_idle());
}

#[test]
fn content_comes_only_as_fast_as_it_is_asked_for() {
    let mut it = Pair::new();
    let content = vec![3; 100_000];
    let stream = it.ask(&head(&[]), false);
    let rest = data(&content);
    let mut sent = 0;
    let mut pour = |it: &mut Pair| {
        sent += it.client.write(stream, &rest[sent..]).unwrap();
        it.carry();
        sent
    };
    for _ in 0..10 {
        pour(&mut it);
    }
    // The stream's window here and the client's own buffer.
    assert!(pour(&mut it) <= (1 << 15) + (1 << 14));
    let mut heard = Vec::new();
    for _ in 0..ROUNDS {
        if heard.len() == content.len() {
            break;
        }
        match it.next().unwrap() {
            Some(Event::Data { bytes, .. }) => {
                assert!(!bytes.is_empty() && bytes.len() <= 16 * 1024);
                heard.extend(bytes);
            }
            Some(Event::Request { .. }) | None => {}
            other => panic!("{other:?}"),
        }
        pour(&mut it);
    }
    assert!(heard == content);
}

#[test]
fn no_bytes_make_a_server_panic() {
    let mut numbers = Numbers(0x5eed);
    let (mut closed, mut asked) = (0, 0);
    for _ in 0..400 {
        let mut it = Pair::silent(params());
        let mut open = Vec::new();
        for _ in 0..30 {
            if numbers.below(3) == 0 || open.is_empty() {
                let direction = [Bidirectional, Unidirectional][numbers.below(2)];
                open.extend(it.client.open(direction));
            }
            let stream = open[numbers.below(open.len())];
            let bytes = match numbers.below(6) {
                0 => unhex(CONTROL),
                1 | 2 => head(&[]),
                3 => data(b"some"),
                4 => vec![numbers.below(16) as u8],
                _ => {
                    let len = numbers.below(8);
                    numbers.bytes(len)
                }
            };
            let _ = it.client.write(stream, &bytes);
            match numbers.below(12) {
                0 => drop(it.client.finish(stream)),
                1 => drop(it.client.reset(stream, 0)),
                2 => drop(it.client.stop(stream, 0)),
                _ => {}
            }
            it.carry();
            while let Ok(Some(event)) = it.next() {
                if let Event::Request { stream, .. } = event {
                    asked += 1;
                    let _ = it.respond(stream, &status(200), numbers.below(2) == 0);
                    let _ = it.send(stream, b"answer");
                }
            }
        }
        closed += usize::from(it.next().is_err());
    }
    // Both ways to go on were taken often.
    assert!(closed > 100 && asked > 100, "{closed} {asked}");
}
