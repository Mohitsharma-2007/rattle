//! Streams and flow control (RFC 9000 sections 2 to 4): each limit on both sides
//! of its border, each frame on each kind of stream, and two sides that talk over
//! a path that drops, repeats and reorders.

use super::Numbers;
use crate::quic::Side;
use crate::quic::error::{ErrorCode, TransportError};
use crate::quic::frame::{Direction, Frame, MAX_STREAMS};
use crate::quic::marks::Marks;
use crate::quic::params::Params;
use crate::quic::receive::{Conflict, Read, Reassembly};
use crate::quic::streams::{SentFrame, StreamError, Streams, direction, initiator};
use std::collections::BTreeMap;

use Direction::{Bidirectional, Unidirectional};

/// The first streams of each kind (section 2.1).
const CLIENT_BIDI: u64 = 0;
const SERVER_BIDI: u64 = 1;
const CLIENT_UNI: u64 = 2;
const SERVER_UNI: u64 = 3;

fn params() -> Params {
    Params {
        initial_max_data: 100,
        initial_max_stream_data_bidi_local: 40,
        initial_max_stream_data_bidi_remote: 50,
        initial_max_stream_data_uni: 60,
        initial_max_streams_bidi: 3,
        initial_max_streams_uni: 2,
        ..Params::default()
    }
}

/// One side, whose peer has the same limits as it.
fn side(side: Side) -> Streams {
    let mut it = Streams::new(side, &params(), 1_000);
    it.on_params(&params()).unwrap();
    it
}

fn server() -> Streams {
    side(Side::Server)
}

fn client() -> Streams {
    side(Side::Client)
}

fn data(stream: u64, offset: u64, bytes: &[u8]) -> Frame {
    Frame::Stream { stream, offset, fin: false, data: bytes.to_vec() }
}

fn last(stream: u64, offset: u64, bytes: &[u8]) -> Frame {
    Frame::Stream { stream, offset, fin: true, data: bytes.to_vec() }
}

fn reset(stream: u64, final_size: u64) -> Frame {
    Frame::ResetStream { stream, code: 7, final_size }
}

fn frames(it: &mut Streams) -> Vec<Frame> {
    let mut frames = Vec::new();
    while let Some(frame) = it.next_frame(1_200) {
        frames.push(frame);
        assert!(frames.len() < 1_000, "it never stops");
    }
    assert!(!it.has_frames());
    frames
}

fn code(result: Result<(), TransportError>) -> ErrorCode {
    result.unwrap_err().code
}

fn acked(it: &mut Streams, frame: &Frame) {
    it.on_acked(&SentFrame::of(frame).unwrap());
}

fn lost(it: &mut Streams, frame: &Frame) {
    it.on_lost(&SentFrame::of(frame).unwrap());
}

fn read(it: &mut Streams, stream: u64) -> Read {
    it.read(stream, usize::MAX).unwrap()
}

#[test]
fn marks_are_a_set_of_offsets() {
    let mut random = Numbers(0x1234_5678_9abc_def1);
    for _ in 0..200 {
        let (mut marks, mut model, mut start) = (Marks::default(), vec![false; 400], 0);
        for _ in 0..40 {
            let from = random.below(330);
            let to = from + random.below(70);
            match random.below(5) {
                0..=2 => {
                    marks.set(from as u64..to as u64);
                    model[from..to].fill(true);
                }
                3 => {
                    marks.clear(from as u64..to as u64);
                    model[from..to].fill(false);
                }
                _ => {
                    start = (start + random.below(40)).min(300);
                    marks.forget_to(start as u64);
                }
            }
            for at in start..400 {
                let next = (at..400).find(|it| model[*it]);
                assert_eq!(marks.next(at as u64), next.map(|it| it as u64));
                let end = (at..400).find(|it| !model[*it]).unwrap_or(400);
                assert_eq!(marks.run(at as u64), end as u64);
            }
            // What is forgotten counts as before the start, whatever is asked.
            assert_eq!(marks.next(0), marks.next(start as u64));
            model[..start].fill(false);
        }
    }
}

#[test]
fn marks_far_ahead_are_forgotten_too() {
    let mut marks = Marks::default();
    marks.set(3..200);
    marks.forget_to(1 << 61);
    marks.set(0..100);
    assert_eq!(marks.next(0), None);
    marks.set(1 << 61..(1 << 61) + 65);
    assert_eq!(marks.run(0), (1 << 61) + 65);
}

#[test]
fn bytes_in_any_order_come_out_in_order() {
    let mut random = Numbers(0xfeed_beef_1357_2468);
    for _ in 0..300 {
        let sent = random.bytes(500);
        let (mut it, mut got) = (Reassembly::default(), Vec::new());
        while got.len() < sent.len() {
            let from = random.below(sent.len());
            let to = (from + random.below(90)).min(sent.len());
            it.insert(from as u64, &sent[from..to]).unwrap();
            if random.below(4) == 0 {
                got.extend(it.read(random.below(100)));
            }
            assert_eq!(sent[..got.len()], got);
            assert_eq!(it.read_to(), got.len() as u64);
        }
        assert_eq!(it.ready_to(), 500);
    }
}

#[test]
fn bytes_that_change_are_a_conflict() {
    let mut it = Reassembly::default();
    it.insert(2, b"cd").unwrap();
    it.insert(6, b"gh").unwrap();
    // One other byte in either part, with new bytes around them.
    assert_eq!(it.insert(0, b"abcD"), Err(Conflict));
    assert_eq!(it.insert(0, b"abcdefgH"), Err(Conflict));
    // Nothing of a conflict is kept.
    assert_eq!(it.read(10), b"");
    it.insert(0, b"abcdefgh").unwrap();
    assert_eq!(it.read(3), b"abc");
    // What was read can't be compared, but the rest is.
    it.insert(0, b"xyzd").unwrap();
    assert_eq!(it.insert(0, b"xyzD"), Err(Conflict));
    it.insert(0, b"x").unwrap();
    assert_eq!(it.read(10), b"defgh");
}

#[test]
fn a_stream_that_was_read_gives_its_room_back() {
    let mut it = Reassembly::default();
    it.insert(99_999, b"z").unwrap();
    assert!((100_000..300_000).contains(&it.capacity()));
    it.insert(0, &[1; 99_999]).unwrap();
    assert_eq!(it.read(99_990).len(), 99_990);
    assert!(it.capacity() < 100, "{}", it.capacity());
}

#[test]
fn a_streams_number_tells_who_opened_it_and_its_direction() {
    let all = [CLIENT_BIDI, SERVER_BIDI, CLIENT_UNI, SERVER_UNI].map(|it| (initiator(it + 4), direction(it + 4)));
    let expected = [
        (Side::Client, Bidirectional),
        (Side::Server, Bidirectional),
        (Side::Client, Unidirectional),
        (Side::Server, Unidirectional),
    ];
    assert_eq!(all, expected);
    let (mut client, mut server) = (client(), server());
    assert_eq!([client.open(Bidirectional), client.open(Bidirectional)], [Some(0), Some(4)]);
    assert_eq!([client.open(Unidirectional), client.open(Unidirectional)], [Some(2), Some(6)]);
    assert_eq!([server.open(Bidirectional), server.open(Unidirectional)], [Some(1), Some(3)]);
}

#[test]
fn a_request_and_its_response() {
    let (mut client, mut server) = (client(), server());
    let stream = client.open(Bidirectional).unwrap();
    assert_eq!(client.write(stream, b"question"), Ok(8));
    client.finish(stream).unwrap();
    let sent = frames(&mut client);
    assert_eq!(sent, [last(0, 0, b"question")]);
    server.on_frame(&sent[0]).unwrap();
    acked(&mut client, &sent[0]);

    assert_eq!(server.next_readable(), Some(0));
    assert_eq!(server.next_readable(), None);
    assert_eq!((server.accept(Bidirectional), server.accept(Bidirectional)), (Some(0), None));
    assert_eq!(server.read(0, 5), Ok(Read::Data(b"quest".to_vec())));
    assert_eq!(read(&mut server, 0), Read::Data(b"ion".to_vec()));
    assert_eq!(read(&mut server, 0), Read::End);
    assert_eq!(server.read(0, 1), Err(StreamError::Closed));
    server.write(0, b"answer").unwrap();
    server.finish(0).unwrap();
    let answer = frames(&mut server);
    assert_eq!(answer, [last(0, 0, b"answer")]);

    client.on_frame(&answer[0]).unwrap();
    assert_eq!(read(&mut client, 0), Read::Data(b"answer".to_vec()));
    assert_eq!(read(&mut client, 0), Read::End);
    assert_eq!(client.write(0, b"more"), Err(StreamError::Closed));
    // The stream is over once its last byte is acknowledged: another may come.
    assert_eq!(frames(&mut server), []);
    acked(&mut server, &answer[0]);
    assert_eq!(frames(&mut server), [Frame::MaxStreams { direction: Bidirectional, limit: 4 }]);
    // A copy that comes late changes nothing.
    server.on_frame(&sent[0]).unwrap();
    assert_eq!((server.next_readable(), server.has_frames()), (None, false));
}

#[test]
fn a_stream_is_named_when_it_has_something_new() {
    let mut it = server();
    it.on_frame(&data(0, 2, b"cd")).unwrap();
    assert_eq!(it.next_readable(), None);
    it.on_frame(&data(0, 0, b"ab")).unwrap();
    assert_eq!(it.next_readable(), Some(0));
    // The same bytes again are no news, read or not.
    it.on_frame(&data(0, 0, b"ab")).unwrap();
    assert_eq!(it.next_readable(), None);
    assert_eq!(read(&mut it, 0), Read::Data(b"abcd".to_vec()));
    assert_eq!(read(&mut it, 0), Read::Waiting);
    it.on_frame(&data(0, 1, b"bcd")).unwrap();
    assert_eq!(it.next_readable(), None);
    // An end with no bytes is news.
    it.on_frame(&last(0, 4, b"")).unwrap();
    assert_eq!(it.next_readable(), Some(0));
    assert_eq!(read(&mut it, 0), Read::End);
    // So is a reset, even of a stream with no bytes.
    it.on_frame(&reset(4, 0)).unwrap();
    assert_eq!(it.next_readable(), Some(4));
    assert_eq!(read(&mut it, 4), Read::Reset(7));
    assert_eq!(it.read(4, 1), Err(StreamError::Closed));
    // One that the program read to its end unasked is no longer named.
    it.on_frame(&last(8, 0, b"")).unwrap();
    assert_eq!(read(&mut it, 8), Read::End);
    assert_eq!(it.next_readable(), None);
}

#[test]
fn naming_a_stream_opens_all_before_it() {
    let mut it = server();
    it.on_frame(&data(8, 0, b"")).unwrap();
    assert_eq!([(); 4].map(|_| it.accept(Bidirectional)), [Some(0), Some(4), Some(8), None]);
    assert_eq!(it.accept(Unidirectional), None);
    assert_eq!(it.write(0, b"x"), Ok(1));
    // Each frame that may name a new stream opens it.
    for frame in [
        reset(0, 0),
        Frame::StreamDataBlocked { stream: 0, limit: 0 },
        Frame::MaxStreamData { stream: 0, limit: 1 },
        Frame::StopSending { stream: 0, code: 1 },
    ] {
        let mut it = server();
        it.on_frame(&frame).unwrap();
        assert_eq!(it.accept(Bidirectional), Some(0), "{frame:?}");
    }
}

#[test]
fn a_stream_over_the_limit_is_refused() {
    for (first, count) in [(CLIENT_BIDI, 3), (CLIENT_UNI, 2)] {
        assert_eq!(server().on_frame(&data(first + 4 * (count - 1), 0, b"")), Ok(()));
        assert_eq!(code(server().on_frame(&data(first + 4 * count, 0, b""))), ErrorCode::STREAM_LIMIT_ERROR);
    }
    let far = Frame::MaxStreamData { stream: (1 << 62) - 4, limit: 0 };
    let error = TransportError { code: ErrorCode::STREAM_LIMIT_ERROR, frame_type: 0x11 };
    assert_eq!(server().on_frame(&far), Err(error));
}

#[test]
fn a_frame_for_a_part_that_a_stream_does_not_have_is_refused() {
    let to_receiver =
        |stream| [data(stream, 0, b"x"), reset(stream, 0), Frame::StreamDataBlocked { stream, limit: 0 }];
    let to_sender = |stream| [Frame::MaxStreamData { stream, limit: 9 }, Frame::StopSending { stream, code: 0 }];
    let opened = || {
        let mut it = server();
        it.open(Bidirectional).unwrap();
        it.open(Unidirectional).unwrap();
        it
    };
    for frame in to_receiver(SERVER_UNI).into_iter().chain(to_sender(CLIENT_UNI)) {
        assert_eq!(code(opened().on_frame(&frame)), ErrorCode::STREAM_STATE_ERROR, "{frame:?}");
    }
    for frame in to_receiver(CLIENT_UNI).into_iter().chain(to_sender(SERVER_UNI)) {
        assert_eq!(opened().on_frame(&frame), Ok(()), "{frame:?}");
    }
    for frame in to_receiver(SERVER_BIDI).into_iter().chain(to_sender(SERVER_BIDI)) {
        assert_eq!(opened().on_frame(&frame), Ok(()), "{frame:?}");
        // The same before this side opened the stream.
        assert_eq!(code(server().on_frame(&frame)), ErrorCode::STREAM_STATE_ERROR, "{frame:?}");
    }
    assert_eq!(code(server().on_frame(&to_sender(SERVER_UNI)[0])), ErrorCode::STREAM_STATE_ERROR);
    // The program is told the same way.
    let mut it = opened();
    it.on_frame(&data(CLIENT_UNI, 0, b"x")).unwrap();
    assert_eq!(it.write(CLIENT_UNI, b"x"), Err(StreamError::WrongDirection));
    assert_eq!(it.read(SERVER_UNI, 1), Err(StreamError::WrongDirection));
    assert_eq!(it.read(CLIENT_BIDI, 1), Err(StreamError::Closed));
}

#[test]
fn bytes_over_a_streams_limit_are_refused() {
    let mut opened = server();
    opened.open(Bidirectional).unwrap();
    // "Local" is the side that sent the parameter, which is this one.
    for (stream, limit) in [(SERVER_BIDI, 40), (CLIENT_BIDI, 50), (CLIENT_UNI, 60)] {
        for frame in [data(stream, limit - 1, b"x"), reset(stream, limit)] {
            assert_eq!(opened.clone().on_frame(&frame), Ok(()));
        }
        for frame in [data(stream, limit, b"x"), data(stream, limit - 1, b"xy"), reset(stream, limit + 1)] {
            assert_eq!(code(opened.clone().on_frame(&frame)), ErrorCode::FLOW_CONTROL_ERROR);
        }
    }
}

#[test]
fn bytes_over_the_connections_limit_are_refused() {
    let mut it = server();
    it.on_frame(&data(0, 0, &[1; 50])).unwrap();
    // A gap counts too: 30 more, of which one byte came.
    it.on_frame(&data(4, 29, b"x")).unwrap();
    it.on_frame(&data(4, 0, &[1; 10])).unwrap();
    for frame in [data(8, 0, &[1; 21]), reset(8, 21), reset(4, 51)] {
        assert_eq!(code(it.clone().on_frame(&frame)), ErrorCode::FLOW_CONTROL_ERROR);
    }
    it.on_frame(&data(8, 0, &[1; 20])).unwrap();
    // Everything is used up, but what came before may come again.
    it.on_frame(&data(0, 10, &[1; 40])).unwrap();
    assert_eq!(code(it.on_frame(&data(4, 30, b"x"))), ErrorCode::FLOW_CONTROL_ERROR);
}

#[test]
fn a_final_size_never_changes() {
    let mut known = server();
    known.on_frame(&last(0, 5, b"end")).unwrap();
    for frame in [last(0, 5, b"en"), last(0, 5, b"ends"), data(0, 8, b"x"), reset(0, 7), reset(0, 9)] {
        assert_eq!(code(known.clone().on_frame(&frame)), ErrorCode::FINAL_SIZE_ERROR, "{frame:?}");
    }
    for frame in [last(0, 5, b"end"), last(0, 8, b""), data(0, 0, b"start"), reset(0, 8)] {
        assert_eq!(known.clone().on_frame(&frame), Ok(()), "{frame:?}");
    }
    // It can't be under what came already.
    let mut open = server();
    open.on_frame(&data(0, 5, b"end")).unwrap();
    for frame in [last(0, 0, b"start"), reset(0, 7)] {
        assert_eq!(code(open.clone().on_frame(&frame)), ErrorCode::FINAL_SIZE_ERROR, "{frame:?}");
    }
    // The size of a reset is final too.
    let mut given_up = server();
    given_up.on_frame(&reset(0, 8)).unwrap();
    for frame in [reset(0, 9), data(0, 8, b"x"), last(0, 0, b"x")] {
        assert_eq!(code(given_up.clone().on_frame(&frame)), ErrorCode::FINAL_SIZE_ERROR, "{frame:?}");
    }
    given_up.on_frame(&data(0, 0, b"start")).unwrap();
    assert_eq!(read(&mut given_up, 0), Read::Reset(7));
}

#[test]
fn bytes_that_change_close_the_connection() {
    let mut it = server();
    it.on_frame(&data(0, 0, b"abc")).unwrap();
    let error = TransportError { code: ErrorCode::PROTOCOL_VIOLATION, frame_type: 0x0e };
    assert_eq!(it.on_frame(&data(0, 1, b"bC")), Err(error));
}

#[test]
fn limits_grow_as_the_program_reads() {
    let mut it = server();
    it.on_frame(&data(0, 0, &[1; 50])).unwrap();
    it.on_frame(&data(4, 0, &[1; 50])).unwrap();
    assert_eq!(frames(&mut it), []);
    it.read(0, 24).unwrap();
    assert_eq!(frames(&mut it), []);
    // Half of the stream's window, a quarter of the connection's.
    it.read(0, 1).unwrap();
    assert_eq!(frames(&mut it), [Frame::MaxStreamData { stream: 0, limit: 75 }]);
    it.read(0, 25).unwrap();
    let both = frames(&mut it);
    assert_eq!(both, [Frame::MaxData { limit: 150 }, Frame::MaxStreamData { stream: 0, limit: 100 }]);
    // Now the peer may send up to them.
    let mut full = it.clone();
    full.on_frame(&data(0, 50, &[1; 50])).unwrap();
    assert_eq!(code(full.on_frame(&data(0, 100, b"x"))), ErrorCode::FLOW_CONTROL_ERROR);
    // What is lost is sent again, unless a later one overtook it.
    it.on_lost(&SentFrame::MaxStreamData { stream: 0, limit: 75 });
    it.on_lost(&SentFrame::MaxData { limit: 100 });
    assert_eq!(frames(&mut it), []);
    both.iter().for_each(|frame| lost(&mut it, frame));
    assert_eq!(frames(&mut it), both);
    // Once the size is known, only the connection's limit still matters.
    it.on_frame(&last(0, 50, b"")).unwrap();
    both.iter().for_each(|frame| lost(&mut it, frame));
    assert_eq!(frames(&mut it), both[..1]);
    // Neither does reading the rest ask for more.
    it.on_frame(&data(8, 0, &[1; 25])).unwrap();
    it.on_frame(&last(8, 25, b"x")).unwrap();
    assert_eq!(read(&mut it, 8), Read::Data([vec![1; 25], b"x".to_vec()].concat()));
    assert_eq!(frames(&mut it), []);
}

#[test]
fn a_limit_of_one_byte_still_moves() {
    let small = Params { initial_max_data: 1, initial_max_stream_data_uni: 1, ..params() };
    let mut it = Streams::new(Side::Server, &small, 10);
    for at in 0..5 {
        it.on_frame(&data(2, at, b"x")).unwrap();
        assert_eq!(read(&mut it, 2), Read::Data(b"x".to_vec()));
        let limit = at + 2;
        assert_eq!(frames(&mut it), [Frame::MaxData { limit }, Frame::MaxStreamData { stream: 2, limit }]);
    }
    // A stream without a byte gives nothing back, so there is nothing to tell.
    it.on_frame(&data(6, 0, b"")).unwrap();
    it.stop(6, 1).unwrap();
    assert_eq!(frames(&mut it), [Frame::StopSending { stream: 6, code: 1 }]);
}

#[test]
fn a_reset_gives_back_what_nobody_reads() {
    let mut it = server();
    it.on_frame(&data(0, 0, &[1; 30])).unwrap();
    it.read(0, 10).unwrap();
    it.on_frame(&reset(0, 50)).unwrap();
    // 10 were read and 40 never will be.
    assert_eq!(frames(&mut it), [Frame::MaxData { limit: 150 }]);
    assert_eq!(read(&mut it, 0), Read::Reset(7));
    // The same frame again counts nothing twice.
    it.on_frame(&reset(0, 50)).unwrap();
    it.on_frame(&data(4, 0, &[1; 50])).unwrap();
    it.on_frame(&data(8, 0, &[1; 50])).unwrap();
    assert_eq!(code(it.on_frame(&data(2, 0, b"x"))), ErrorCode::FLOW_CONTROL_ERROR);
}

#[test]
fn a_reset_does_not_take_back_what_arrived_whole() {
    let mut it = server();
    it.on_frame(&last(0, 0, b"whole")).unwrap();
    it.on_frame(&reset(0, 5)).unwrap();
    assert_eq!(read(&mut it, 0), Read::Data(b"whole".to_vec()));
    assert_eq!(read(&mut it, 0), Read::End);
    // With a byte missing, the rest is dropped.
    it.on_frame(&last(4, 1, b"hole")).unwrap();
    it.on_frame(&data(4, 0, b"")).unwrap();
    it.on_frame(&reset(4, 5)).unwrap();
    assert_eq!(read(&mut it, 4), Read::Reset(7));
}

#[test]
fn a_program_can_stop_a_stream() {
    let mut it = server();
    it.on_frame(&data(2, 0, &[1; 20])).unwrap();
    it.stop(2, 9).unwrap();
    let stop = Frame::StopSending { stream: 2, code: 9 };
    assert_eq!(it.next_readable(), None);
    assert_eq!(frames(&mut it), [stop.clone()]);
    // What still comes is dropped, and the connection's limit grows by it.
    it.on_frame(&data(2, 20, &[1; 30])).unwrap();
    assert_eq!((read(&mut it, 2), it.next_readable()), (Read::Waiting, None));
    assert_eq!(frames(&mut it), [Frame::MaxData { limit: 150 }]);
    lost(&mut it, &stop);
    assert_eq!(frames(&mut it), [stop.clone()]);
    // The stream still has its limit, and is over once its size is known.
    assert_eq!(code(it.clone().on_frame(&reset(2, 61))), ErrorCode::FLOW_CONTROL_ERROR);
    it.on_frame(&reset(2, 60)).unwrap();
    assert_eq!(frames(&mut it), [Frame::MaxStreams { direction: Unidirectional, limit: 3 }]);
    lost(&mut it, &stop);
    assert_eq!(frames(&mut it), []);
    assert_eq!(it.stop(2, 9), Err(StreamError::Closed));
}

#[test]
fn a_stream_of_known_size_needs_no_stop() {
    for frame in [last(2, 5, b"end"), reset(2, 8), last(2, 0, b"whole")] {
        let mut it = server();
        it.on_frame(&frame).unwrap();
        it.stop(2, 9).unwrap();
        assert_eq!(frames(&mut it), [Frame::MaxStreams { direction: Unidirectional, limit: 3 }]);
    }
}

#[test]
fn limits_on_sending_are_kept_and_told_once() {
    let mut it = client();
    for _ in 0..3 {
        let stream = it.open(Bidirectional).unwrap();
        assert_eq!(it.write(stream, &[1; 60]), Ok(60));
    }
    // The peer's parameter for streams that the other side opens: 50.
    let blocked = Frame::StreamDataBlocked { stream: 0, limit: 50 };
    let sent = frames(&mut it);
    let expected =
        [data(4, 0, &[1; 50]), Frame::StreamDataBlocked { stream: 4, limit: 50 }, data(8, 0, &[1; 50])];
    assert_eq!(sent[..3], expected);
    assert_eq!(sent[3..], [Frame::DataBlocked { limit: 100 }, Frame::StreamDataBlocked { stream: 8, limit: 50 }]);
    // More of the connection's limit: only the stream that waits for it goes on.
    it.on_frame(&Frame::MaxData { limit: 130 }).unwrap();
    assert_eq!(frames(&mut it), [data(0, 0, &[1; 30]), Frame::DataBlocked { limit: 130 }]);
    // A lower limit came late.
    it.on_frame(&Frame::MaxData { limit: 120 }).unwrap();
    it.on_frame(&Frame::MaxData { limit: 1_000 }).unwrap();
    assert_eq!(frames(&mut it), [data(0, 30, &[1; 20]), blocked.clone()]);
    it.on_frame(&Frame::MaxStreamData { stream: 0, limit: 40 }).unwrap();
    assert_eq!(frames(&mut it), []);
    // It is told again when the frame was lost and it is still true.
    lost(&mut it, &blocked);
    lost(&mut it, &Frame::DataBlocked { limit: 130 });
    assert_eq!(frames(&mut it), [blocked.clone()]);
    it.on_frame(&Frame::MaxStreamData { stream: 0, limit: 55 }).unwrap();
    assert_eq!(frames(&mut it), [data(0, 50, &[1; 5]), Frame::StreamDataBlocked { stream: 0, limit: 55 }]);
    it.on_frame(&Frame::MaxStreamData { stream: 0, limit: 90 }).unwrap();
    lost(&mut it, &blocked);
    assert_eq!(frames(&mut it), [data(0, 55, &[1; 5])]);
}

#[test]
fn a_blocked_connection_says_so_again_if_that_was_lost() {
    let mut it = client();
    for _ in 0..3 {
        let stream = it.open(Bidirectional).unwrap();
        it.write(stream, &[1; 50]).unwrap();
    }
    let blocked = Frame::DataBlocked { limit: 100 };
    assert_eq!(frames(&mut it).last(), Some(&blocked));
    lost(&mut it, &blocked);
    assert!(it.has_frames());
    assert_eq!(frames(&mut it), [blocked]);
}

#[test]
fn each_kind_of_stream_has_its_own_limit_on_sending() {
    let mut it = server();
    it.on_frame(&data(CLIENT_BIDI, 0, b"")).unwrap();
    it.open(Bidirectional).unwrap();
    it.open(Unidirectional).unwrap();
    it.on_frame(&Frame::MaxData { limit: 1_000 }).unwrap();
    for (stream, limit) in [(CLIENT_BIDI, 40), (SERVER_BIDI, 50), (SERVER_UNI, 60)] {
        it.write(stream, &[1; 100]).unwrap();
        let blocked = Frame::StreamDataBlocked { stream, limit: limit as u64 };
        assert_eq!(frames(&mut it), [data(stream, 0, &vec![1; limit]), blocked]);
    }
}

#[test]
fn more_streams_need_the_peers_leave() {
    let mut it = client();
    assert_eq!([(); 3].map(|_| it.open(Unidirectional)), [Some(2), Some(6), None]);
    assert_eq!(it.open(Unidirectional), None);
    let blocked = Frame::StreamsBlocked { direction: Unidirectional, limit: 2 };
    assert_eq!(frames(&mut it), [blocked.clone()]);
    lost(&mut it, &blocked);
    assert_eq!(frames(&mut it), [blocked.clone()]);
    it.on_frame(&Frame::MaxStreams { direction: Unidirectional, limit: 1 }).unwrap();
    assert_eq!(it.open(Unidirectional), None);
    it.on_frame(&Frame::MaxStreams { direction: Bidirectional, limit: 9 }).unwrap();
    assert_eq!(it.open(Unidirectional), None);
    it.on_frame(&Frame::MaxStreams { direction: Unidirectional, limit: 3 }).unwrap();
    it.on_frame(&Frame::MaxStreams { direction: Unidirectional, limit: 2 }).unwrap();
    assert_eq!([(); 2].map(|_| it.open(Unidirectional)), [Some(10), None]);
    assert_eq!(frames(&mut it), [Frame::StreamsBlocked { direction: Unidirectional, limit: 3 }]);
    lost(&mut it, &blocked);
    assert_eq!(frames(&mut it), []);
}

#[test]
fn the_peer_may_open_a_stream_for_each_that_is_over() {
    let mut it = server();
    let more = |limit| Frame::MaxStreams { direction: Unidirectional, limit };
    for index in 0..50 {
        let stream = CLIENT_UNI + 4 * index;
        it.on_frame(&last(stream, 0, b"x")).unwrap();
        // The limit is what was told, not what will be.
        assert_eq!(code(it.clone().on_frame(&data(stream + 8, 0, b""))), ErrorCode::STREAM_LIMIT_ERROR);
        assert_eq!(read(&mut it, stream), Read::Data(b"x".to_vec()));
        assert_eq!(read(&mut it, stream), Read::End);
        assert!(frames(&mut it).contains(&more(index + 3)));
        assert_eq!(it.accept(Unidirectional), Some(stream));
    }
    lost(&mut it, &more(51));
    assert_eq!(frames(&mut it), []);
    lost(&mut it, &more(52));
    assert_eq!(frames(&mut it), [more(52)]);
    // Not over 2^60, which no frame may say.
    let most = Params { initial_max_streams_uni: MAX_STREAMS, ..params() };
    let mut it = Streams::new(Side::Server, &most, 10);
    it.on_frame(&last(2, 0, b"")).unwrap();
    assert_eq!(read(&mut it, 2), Read::End);
    assert_eq!(frames(&mut it), []);
    let mut it = Streams::new(Side::Server, &Params { initial_max_streams_uni: MAX_STREAMS - 1, ..most }, 10);
    for stream in [2, 6] {
        it.on_frame(&last(stream, 0, b"")).unwrap();
        assert_eq!(read(&mut it, stream), Read::End);
    }
    assert_eq!(frames(&mut it), [more(MAX_STREAMS)]);
}

#[test]
fn frames_fit_in_the_room_they_get() {
    for room in 0..200 {
        let mut it = client();
        it.on_params(&Params { initial_max_data: 1 << 40, initial_max_stream_data_uni: 1 << 40, ..params() }).unwrap();
        let stream = it.open(Unidirectional).unwrap();
        let sent: Vec<u8> = (0..1_000).map(|it| it as u8).collect();
        it.write(stream, &sent).unwrap();
        it.finish(stream).unwrap();
        let (mut got, mut ended) = (Vec::new(), false);
        while let Some(frame) = it.next_frame(room) {
            assert!(!ended);
            let mut bytes = Vec::new();
            frame.encode(&mut bytes).unwrap();
            assert!(bytes.len() <= room);
            let Frame::Stream { offset, fin, data, .. } = frame else { panic!("{frame:?}") };
            assert_eq!(offset, got.len() as u64);
            // It is full, but for a byte where the length needs one more.
            assert!(fin || bytes.len() + 1 >= room);
            got.extend(data);
            ended = fin;
        }
        // A byte of type, stream and length each, two of offset, and one of data.
        assert_eq!(ended, room >= 6, "{room}");
        assert!(!ended || got == sent);
    }
}

#[test]
fn a_reset_waits_for_a_packet_with_room() {
    let mut it = client();
    it.open(Unidirectional).unwrap();
    it.reset(2, 7).unwrap();
    assert_eq!(it.next_frame(24), None);
    assert_eq!(it.next_frame(25), Some(reset(2, 0)));
}

#[test]
fn streams_take_turns() {
    let mut it = client();
    it.on_params(&Params { initial_max_data: 1_000, ..params() }).unwrap();
    for _ in 0..3 {
        let stream = it.open(Bidirectional).unwrap();
        it.write(stream, &[1; 20]).unwrap();
    }
    let mut order = Vec::new();
    while let Some(Frame::Stream { stream, .. }) = it.next_frame(14) {
        order.push(stream);
    }
    assert_eq!(order, [4, 8, 0, 4, 8, 0]);
}

#[test]
fn what_is_lost_goes_first_and_once() {
    let mut it = client();
    let stream = it.open(Unidirectional).unwrap();
    it.write(stream, b"abcdefghi").unwrap();
    it.finish(stream).unwrap();
    // Three bytes each: one of type, stream, offset and length.
    let sent: Vec<Frame> = [6, 7, 7].into_iter().filter_map(|room| it.next_frame(room)).collect();
    assert_eq!(sent, [data(2, 0, b"abc"), data(2, 3, b"def"), last(2, 6, b"ghi")]);
    lost(&mut it, &sent[1]);
    let other = it.open(Bidirectional).unwrap();
    it.write(other, b"new").unwrap();
    assert_eq!(it.next_frame(100), Some(data(2, 3, b"def")));
    assert_eq!(frames(&mut it), [data(0, 0, b"new")]);
    // One that was only late isn't sent again.
    lost(&mut it, &sent[1]);
    let mut late = it.clone();
    acked(&mut late, &sent[1]);
    assert_eq!(frames(&mut late), []);
    assert_eq!(frames(&mut it), sent[1..2]);
    // The copy arrived, so the loss of the first is no news.
    acked(&mut it, &sent[1]);
    lost(&mut it, &sent[1]);
    assert_eq!(frames(&mut it), []);
    // Around a part that arrived, both others go again, the last with the end.
    it.on_lost(&SentFrame::Data { stream, offset: 0, len: 9, fin: true });
    assert_eq!(frames(&mut it), [sent[0].clone(), sent[2].clone()]);
    acked(&mut it, &sent[0]);
    lost(&mut it, &sent[2]);
    assert_eq!(it.next_frame(100), Some(sent[2].clone()));
    acked(&mut it, &sent[2]);
    assert_eq!(it.write(stream, b"x"), Err(StreamError::Closed));
}

#[test]
fn a_lone_end_is_sent_again_until_it_arrives() {
    let mut it = client();
    let stream = it.open(Unidirectional).unwrap();
    it.write(stream, b"abc").unwrap();
    assert_eq!(frames(&mut it), [data(2, 0, b"abc")]);
    it.finish(stream).unwrap();
    let end = last(2, 3, b"");
    assert_eq!(frames(&mut it), [end.clone()]);
    lost(&mut it, &end);
    assert_eq!(frames(&mut it), [end.clone()]);
    acked(&mut it, &end);
    // The end arrived; the bytes did not.
    assert_eq!(it.write(stream, b"x"), Err(StreamError::Ended));
    lost(&mut it, &end);
    assert_eq!(frames(&mut it), []);
    lost(&mut it, &data(2, 0, b"abc"));
    assert_eq!(frames(&mut it), [last(2, 0, b"abc")]);
    acked(&mut it, &data(2, 0, b"abc"));
    assert_eq!(it.finish(stream), Err(StreamError::Closed));
}

#[test]
fn a_program_can_tell_whether_all_has_arrived() {
    let mut it = client();
    let (first, second) = (it.open(Unidirectional).unwrap(), it.open(Unidirectional).unwrap());
    assert!(it.has_arrived());
    it.write(first, b"abc").unwrap();
    assert!(!it.has_arrived());
    frames(&mut it);
    assert!(!it.has_arrived(), "sent is not arrived");
    acked(&mut it, &data(first, 0, b"abc"));
    // A stream may stay open.
    assert!(it.has_arrived());
    it.finish(first).unwrap();
    assert!(!it.has_arrived(), "the end counts");
    frames(&mut it);
    acked(&mut it, &last(first, 3, b""));
    assert!(it.has_arrived());
    it.write(second, b"abc").unwrap();
    it.reset(second, 9).unwrap();
    assert!(!it.has_arrived(), "and so does a reset");
    let sent = frames(&mut it);
    assert!(!it.has_arrived());
    sent.iter().for_each(|frame| acked(&mut it, frame));
    assert!(it.has_arrived());
}

#[test]
fn a_full_send_buffer_tells_when_it_has_room() {
    let mut it = Streams::new(Side::Client, &params(), 10);
    it.on_params(&params()).unwrap();
    let stream = it.open(Unidirectional).unwrap();
    assert_eq!(it.write(stream, b"0123456789ab"), Ok(10));
    assert_eq!(it.write(stream, b"ab"), Ok(0));
    let sent: Vec<Frame> = [8, 100].into_iter().filter_map(|room| it.next_frame(room)).collect();
    assert_eq!(sent, [data(2, 0, b"01234"), data(2, 5, b"56789")]);
    // A gap before them keeps the later bytes.
    acked(&mut it, &sent[1]);
    assert_eq!((it.next_writable(), it.write(stream, b"ab")), (None, Ok(0)));
    acked(&mut it, &sent[0]);
    assert_eq!((it.next_writable(), it.next_writable()), (Some(2), None));
    assert_eq!(it.write(stream, b"ab"), Ok(2));
    let sent = frames(&mut it);
    assert_eq!(sent, [data(2, 10, b"ab")]);
    // All of it was taken, so nobody waits for room.
    acked(&mut it, &sent[0]);
    assert_eq!(it.next_writable(), None);
}

#[test]
fn a_reset_ends_a_stream_at_what_was_sent() {
    let mut it = client();
    let stream = it.open(Unidirectional).unwrap();
    it.write(stream, &[1; 20]).unwrap();
    let sent = it.next_frame(9).unwrap();
    assert_eq!(sent, data(2, 0, &[1; 6]));
    it.reset(stream, 7).unwrap();
    it.reset(stream, 8).unwrap();
    assert_eq!(frames(&mut it), [reset(2, 6)]);
    assert_eq!(it.write(stream, b"x"), Err(StreamError::Ended));
    // Its bytes aren't sent again, but the reset is.
    lost(&mut it, &sent);
    assert_eq!(frames(&mut it), []);
    lost(&mut it, &reset(2, 6));
    assert_eq!(frames(&mut it), [reset(2, 6)]);
    acked(&mut it, &reset(2, 6));
    assert_eq!(it.reset(stream, 7), Err(StreamError::Closed));
}

#[test]
fn a_peer_can_stop_a_stream() {
    let mut it = client();
    let stream = it.open(Bidirectional).unwrap();
    it.write(stream, b"abc").unwrap();
    frames(&mut it);
    let stop = Frame::StopSending { stream, code: 7 };
    it.on_frame(&stop).unwrap();
    // The program is told, and the peer gets its own code back.
    assert_eq!((it.next_writable(), it.next_writable()), (Some(0), None));
    assert_eq!(it.write(stream, b"x"), Err(StreamError::Stopped(7)));
    assert_eq!(frames(&mut it), [reset(0, 3)]);
    it.on_frame(&stop).unwrap();
    assert_eq!((it.next_writable(), it.has_frames()), (None, false));
    acked(&mut it, &reset(0, 3));
    assert_eq!(it.write(stream, b"x"), Err(StreamError::Closed));
    // The other way still works.
    it.on_frame(&last(0, 0, b"answer")).unwrap();
    assert_eq!(read(&mut it, 0), Read::Data(b"answer".to_vec()));
}

#[test]
fn nothing_goes_out_before_the_peers_parameters() {
    let mut it = Streams::new(Side::Client, &params(), 100);
    assert_eq!(it.open(Bidirectional), None);
    // With those of an earlier connection (0-RTT), and then with the new ones.
    it.on_params(&params()).unwrap();
    let stream = it.open(Bidirectional).unwrap();
    it.write(stream, &[1; 60]).unwrap();
    assert_eq!(it.next_frame(100), Some(data(0, 0, &[1; 50])));
    let more = Params { initial_max_stream_data_bidi_remote: 55, ..params() };
    it.on_params(&more).unwrap();
    assert_eq!(it.next_frame(100), Some(data(0, 50, &[1; 5])));
    // None may be lower than before.
    for less in [
        Params { initial_max_data: 99, ..more.clone() },
        Params { initial_max_stream_data_bidi_local: 39, ..more.clone() },
        Params { initial_max_stream_data_bidi_remote: 54, ..more.clone() },
        Params { initial_max_stream_data_uni: 59, ..more.clone() },
        Params { initial_max_streams_bidi: 2, ..more.clone() },
        Params { initial_max_streams_uni: 1, ..more.clone() },
    ] {
        assert_eq!(code(it.on_params(&less)), ErrorCode::PROTOCOL_VIOLATION);
    }
}

#[test]
fn frames_about_other_things_change_nothing() {
    let mut it = server();
    for frame in [Frame::Ping, Frame::DataBlocked { limit: 1 }, Frame::HandshakeDone] {
        assert_eq!(it.on_frame(&frame), Ok(()));
    }
    it.on_frame(&Frame::StreamsBlocked { direction: Bidirectional, limit: 1 }).unwrap();
    assert!(!it.has_frames());
    assert_eq!(SentFrame::of(&Frame::Ping), None);
}

/// One side of `two_sides_agree_over_a_bad_path`: what it has yet to write, and
/// what it has read.
struct End {
    streams: Streams,
    to_write: BTreeMap<u64, Vec<u8>>,
    got: BTreeMap<u64, Vec<u8>>,
    ended: usize,
}

/// Whatever a path drops, repeats and reorders, each stream comes out whole, no
/// side breaks the other's limits, and nothing stops for good.
#[test]
fn two_sides_agree_over_a_bad_path() {
    let mut random = Numbers(0x0dd0_beef_cafe_f00d);
    for round in 0..60 {
        let drop = [0, 10, 40][round % 3];
        let mut ends = [Side::Client, Side::Server].map(|side| {
            let mut streams = Streams::new(side, &params(), 1 + random.below(80));
            streams.on_params(&params()).unwrap();
            End { streams, to_write: BTreeMap::new(), got: BTreeMap::new(), ended: 0 }
        });
        let texts: Vec<Vec<u8>> = (0..12).map(|_| random.bytes(1 + round * 5)).collect();
        // Packets on their way: who gets them, and their frames.
        let mut path: Vec<(usize, Vec<Frame>)> = Vec::new();
        let (mut opened, mut steps) = ([0; 2], 0);
        while ends.iter().any(|it| it.ended < 12) {
            steps += 1;
            assert!(steps < 100_000, "round {round} doesn't end");
            let me = random.below(2);
            let end = &mut ends[me];
            let kind = if opened[me] % 2 == 0 { Unidirectional } else { Bidirectional };
            if opened[me] < 12
                && let Some(stream) = end.streams.open(kind)
            {
                end.to_write.insert(stream, texts[opened[me]].clone());
                opened[me] += 1;
                if kind == Bidirectional {
                    end.streams.stop(stream, 0).unwrap();
                }
            }
            end.to_write.retain(|stream, left| {
                let count = end.streams.write(*stream, left).unwrap();
                left.drain(..count);
                if left.is_empty() {
                    end.streams.finish(*stream).unwrap();
                }
                !left.is_empty()
            });
            while let Some(stream) = end.streams.next_readable() {
                loop {
                    match end.streams.read(stream, 1 + random.below(30)) {
                        Ok(Read::Data(bytes)) => end.got.entry(stream).or_default().extend(bytes),
                        Ok(Read::End) => {
                            assert_eq!(end.got[&stream], texts[end_index(stream)]);
                            end.ended += 1;
                            break;
                        }
                        Ok(Read::Waiting) => break,
                        other => panic!("{other:?}"),
                    }
                }
            }
            let mut packet = Vec::new();
            while packet.len() < 4
                && let Some(frame) = end.streams.next_frame(25 + random.below(40))
            {
                packet.push(frame);
            }
            if !packet.is_empty() {
                path.push((1 - me, packet));
            }
            if path.is_empty() || random.below(3) == 0 {
                continue;
            }
            let at = random.below(path.len());
            let (to, packet) = path.swap_remove(at);
            let arrives = random.below(100) >= drop;
            if arrives {
                for frame in &packet {
                    ends[to].streams.on_frame(frame).unwrap();
                }
            }
            // Some that arrive count as lost, since their acknowledgment was.
            let is_acked = arrives && random.below(100) >= drop;
            for frame in packet.iter().filter_map(SentFrame::of) {
                let streams = &mut ends[1 - to].streams;
                if is_acked { streams.on_acked(&frame) } else { streams.on_lost(&frame) }
            }
        }
    }
}

/// Which text a stream carries: each side opens the two kinds in turn.
fn end_index(stream: u64) -> usize {
    let index = 2 * (stream >> 2) as usize;
    if direction(stream) == Unidirectional { index } else { index + 1 }
}

/// Frames with any values are taken only within the limits that were told, what
/// goes out keeps to the peer's, and none of them makes anything panic.
#[test]
fn any_frames_are_taken_or_refused() {
    let mut random = Numbers(0x5151_7272_9393_b4b4);
    let (mut taken, mut refused) = (0, 0);
    for _ in 0..500 {
        let mut it = server();
        it.open(Bidirectional);
        it.open(Unidirectional);
        // The limits told to the peer, those from it, and what went each way.
        let (mut told, mut allowed) = (100, 100);
        let (mut told_streams, mut allowed_streams) = (BTreeMap::new(), BTreeMap::new());
        let (mut received, mut sent) = (BTreeMap::new(), BTreeMap::new());
        for _ in 0..100 {
            let stream = random.below(14) as u64;
            let small = random.below(70) as u64;
            let frame = match random.below(8) {
                0..=2 => {
                    let len = random.below(20);
                    Frame::Stream { stream, offset: small, fin: random.below(4) == 0, data: vec![0; len] }
                }
                3 => reset(stream, small),
                4 => Frame::StopSending { stream, code: small },
                5 => Frame::MaxStreamData { stream, limit: small },
                6 => Frame::MaxData { limit: 2 * small },
                _ => Frame::MaxStreams { direction: Unidirectional, limit: random.below(5) as u64 },
            };
            let before = it.clone();
            if it.on_frame(&frame).is_err() {
                refused += 1;
                it = before;
                continue;
            }
            taken += 1;
            // A frame for a stream that is over is ignored, and counts for nothing.
            let is_over =
                received.contains_key(&stream) && before.clone().read(stream, 0) == Err(StreamError::Closed);
            match &frame {
                Frame::Stream { .. } | Frame::ResetStream { .. } if is_over => {}
                Frame::Stream { offset, data, .. } => raise(&mut received, stream, offset + data.len() as u64),
                Frame::ResetStream { final_size, .. } => raise(&mut received, stream, *final_size),
                Frame::MaxStreamData { limit, .. } => raise(&mut allowed_streams, stream, *limit),
                Frame::MaxData { limit } => allowed = allowed.max(*limit),
                _ => {}
            }
            let _ = it.write(stream, &[0; 30]);
            match random.below(6) {
                0 => drop(it.stop(stream, 1)),
                1 => drop(it.reset(stream, 1)),
                2 => drop(it.finish(stream)),
                _ => drop(it.read(stream, random.below(20))),
            }
            while let Some(frame) = it.next_frame(random.below(60)) {
                match &frame {
                    Frame::Stream { stream, offset, data, .. } => {
                        raise(&mut sent, *stream, offset + data.len() as u64)
                    }
                    Frame::ResetStream { stream, final_size, .. } => {
                        assert_eq!(*final_size, sent.get(stream).copied().unwrap_or(0))
                    }
                    Frame::MaxStreamData { stream, limit } => raise(&mut told_streams, *stream, *limit),
                    Frame::MaxData { limit } => told = told.max(*limit),
                    _ => {}
                }
                let sent = SentFrame::of(&frame).unwrap();
                if random.below(2) == 0 { it.on_acked(&sent) } else { it.on_lost(&sent) }
            }
            assert!(received.values().sum::<u64>() <= told);
            assert!(sent.values().sum::<u64>() <= allowed);
            // What the parameters allow: 60 at most, in either direction.
            let is_kept = |ends: &BTreeMap<u64, u64>, limits: &BTreeMap<u64, u64>| {
                ends.iter().all(|(stream, end)| *end <= limits.get(stream).copied().unwrap_or(0).max(60))
            };
            assert!(is_kept(&received, &told_streams));
            assert!(is_kept(&sent, &allowed_streams));
        }
    }
    assert!(taken > 10_000 && refused > 10_000, "{taken} {refused}");
}

fn raise(ends: &mut BTreeMap<u64, u64>, stream: u64, end: u64) {
    let slot = ends.entry(stream).or_default();
    *slot = end.max(*slot);
}
