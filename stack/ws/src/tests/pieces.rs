//! A message read in pieces (`Decoder::feed_piece`, `Connection::receive_piece`,
//! `Socket::recv_piece`): the claims of the "A message in pieces" part of
//! `decode`'s module doc, and of `blocking`'s. Issue #1793.
//!
//! Text other than ASCII is only in the tests that are about UTF-8, and a
//! piece's size is only looked at where a test is about it, so that a
//! planted fault fails the tests that `stack/controls.py` names and no other.

use super::*;
use crate::blocking::Socket;
use crate::close::{Close, CloseCode};
use crate::connection::{Connection, State};
use crate::decode::{Part, Piece, PieceLimits, PIECE};
use crate::deflate;
use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};

/// The first byte of a binary frame that is not the last of its message.
const BINARY_MORE: u8 = 0x02;

/// Characters of one, two, three and four bytes: 11 bytes.
const MIXED: &str = "a\u{e9}\u{20ac}\u{1F600}z";

fn piece_limits(max_piece: usize, limits: Limits) -> PieceLimits {
    PieceLimits { max_piece, ..PieceLimits::new(limits) }
}

fn server(max_piece: usize) -> Decoder {
    let limits = Limits::new(1 << 20);
    Decoder::new(Role::Server, limits).with_pieces(piece_limits(max_piece, limits))
}

/// What reading in pieces gave.
#[derive(Debug, PartialEq)]
struct Seen {
    /// Each message whose last piece came, joined, and the control frames,
    /// in the order they were given: what `feed` gives for the same bytes.
    events: Vec<Event>,
    error: Option<Error>,
    /// The bytes given of a message whose last piece did not come.
    open: Vec<u8>,
    /// Whether the close was a `Part::Cut`.
    cut: bool,
    /// The longest piece.
    longest: usize,
}

/// Feeds each chunk whole to `feed_piece`, as a socket would hand it over.
fn in_pieces(mut decoder: Decoder, chunks: &[&[u8]]) -> Seen {
    let mut seen = Seen { events: Vec::new(), error: None, open: Vec::new(), cut: false, longest: 0 };
    let mut kind: Option<bool> = None;
    for chunk in chunks {
        let mut rest = *chunk;
        while !rest.is_empty() {
            let (used, part) = match decoder.feed_piece(rest) {
                Ok(found) => found,
                Err(error) => {
                    seen.error = Some(error);
                    return seen;
                }
            };
            assert!(used > 0, "fed {} bytes and used none", rest.len());
            rest = &rest[used..];
            match part {
                None => assert!(rest.is_empty(), "no part, and input left"),
                Some(Part::Piece(piece)) => {
                    assert_eq!(*kind.get_or_insert(piece.is_text()), piece.is_text(), "one kind for a message");
                    seen.longest = seen.longest.max(piece.as_bytes().len());
                    seen.open.extend_from_slice(piece.as_bytes());
                    if piece.is_last() {
                        let data = std::mem::take(&mut seen.open);
                        seen.events.push(match kind.take() {
                            Some(true) => text(&String::from_utf8(data).expect("text pieces join to text")),
                            _ => binary(&data),
                        });
                    }
                }
                Some(Part::Ping(data)) => seen.events.push(Event::Ping(data)),
                Some(Part::Pong(data)) => seen.events.push(Event::Pong(data)),
                Some(Part::Close(close)) => seen.events.push(Event::Close(close)),
                Some(Part::Cut(close)) => {
                    seen.cut = true;
                    seen.events.push(Event::Close(close));
                }
            }
        }
    }
    seen
}

/// The same chunks through `feed`.
fn whole(mut decoder: Decoder, chunks: &[&[u8]]) -> (Vec<Event>, Option<Error>) {
    let mut events = Vec::new();
    for chunk in chunks {
        let mut rest = *chunk;
        while !rest.is_empty() {
            match decoder.feed(rest) {
                Ok((used, event)) => {
                    rest = &rest[used..];
                    events.extend(event);
                }
                Err(error) => return (events, Some(error)),
            }
        }
    }
    (events, None)
}

/// Every way of feeding `stream` that the tests use: in one piece, cut in
/// two at every place, and a byte at a time.
fn cuts(stream: &[u8]) -> Vec<Vec<&[u8]>> {
    let mut all = vec![vec![stream], stream.chunks(1).collect()];
    for at in 1..stream.len() {
        all.push(vec![&stream[..at], &stream[at..]]);
    }
    all
}

/// Messages of every shape, written with `frame` (a client's or a server's).
fn corpus(frame: fn(u8, &[u8]) -> Vec<u8>) -> (Vec<u8>, Vec<Event>) {
    let mixed = MIXED.as_bytes();
    let bytes: Vec<u8> = (0..=255).collect();
    let mut frames = vec![
        // One frame each: text with characters of every length, binary long
        // enough for a two-byte length, and the two empty messages.
        frame(TEXT, mixed),
        frame(BINARY, &bytes),
        frame(TEXT, b""),
        frame(BINARY, b""),
    ];
    // A frame for each byte, so that a frame border cuts every character.
    for (i, byte) in mixed.iter().enumerate() {
        let first = [TEXT_MORE, MORE, LAST][(i > 0) as usize + (i == mixed.len() - 1) as usize];
        frames.push(frame(first, &[*byte]));
    }
    // Empty frames and control frames between the fragments, and an empty last one.
    frames.extend([
        frame(BINARY_MORE, b""),
        frame(MORE, &bytes[..5]),
        frame(MORE, b""),
        frame(PING, b"between"),
        frame(MORE, &bytes[5..9]),
        frame(PONG, b""),
        frame(LAST, b""),
    ]);
    // Only empty frames.
    frames.extend([frame(TEXT_MORE, b""), frame(MORE, b""), frame(LAST, b"")]);
    frames.push(frame(PING, b"alone"));
    // A border inside the three-byte character, and a ping right there.
    frames.extend([frame(TEXT_MORE, &mixed[..5]), frame(PING, b""), frame(LAST, &mixed[5..])]);
    frames.push(frame(CLOSE, b"\x03\xE8bye"));
    let events = vec![
        text(MIXED),
        binary(&bytes),
        text(""),
        binary(b""),
        text(MIXED),
        Event::Ping(b"between".to_vec()),
        Event::Pong(Vec::new()),
        binary(&bytes[..9]),
        text(""),
        Event::Ping(b"alone".to_vec()),
        Event::Ping(Vec::new()),
        text(MIXED),
        Event::Close(Some(Close { code: CloseCode::NORMAL, reason: "bye".into() })),
    ];
    (frames.concat(), events)
}

#[test]
fn every_cut_of_the_stream_gives_the_bytes_that_whole_messages_have() {
    let limits = Limits::new(1 << 20);
    for (role, frame) in [(Role::Server, client as fn(u8, &[u8]) -> Vec<u8>), (Role::Client, unmasked)] {
        let (stream, events) = corpus(frame);
        // The whole-message way is the measure, and it gives what was written.
        assert_eq!(whole(Decoder::new(role, limits), &[&stream]), (events.clone(), None));
        // A piece size under 4 counts as 4; 5 and 7 cut inside characters.
        for max_piece in [0, 1, 3, 4, 5, 7, 64, PIECE] {
            for chunks in cuts(&stream) {
                let decoder = Decoder::new(role, limits).with_pieces(piece_limits(max_piece, limits));
                let seen = in_pieces(decoder, &chunks);
                assert_eq!((&seen.events, seen.error), (&events, None), "max_piece {max_piece}, first chunk {}", chunks[0].len());
                assert!(seen.open.is_empty() && !seen.cut);
                assert!(seen.longest <= max_piece.max(4), "a piece of {} bytes with max_piece {max_piece}", seen.longest);
            }
        }
    }
}

#[test]
fn random_cuts_give_the_same_bytes_too() {
    let (stream, events) = corpus(client);
    let mut rng = Rng(0x1793);
    for _ in 0..300 {
        let mut chunks = Vec::new();
        let mut rest = &stream[..];
        while !rest.is_empty() {
            let (chunk, after) = rest.split_at(1 + rng.below(40.min(rest.len() as u64)) as usize);
            chunks.push(chunk);
            rest = after;
        }
        let seen = in_pieces(server(1 + rng.below(40) as usize), &chunks);
        assert_eq!((seen.events, seen.error), (events.clone(), None));
    }
}

#[test]
fn a_piece_says_its_kind_and_only_the_last_one_ends_the_message() {
    let mut decoder = server(PIECE);
    let first = client(BINARY_MORE, &[1, 2, 3]);
    assert_eq!(decoder.feed_piece(&first), Ok((first.len(), Some(Part::Piece(Piece::Binary { data: vec![1, 2, 3], last: false })))));
    // A frame that ends without FIN ends nothing, and gives nothing if it is empty.
    let empty = client(MORE, b"");
    assert_eq!(decoder.feed_piece(&empty), Ok((empty.len(), None)));
    let last = client(LAST, &[4]);
    assert_eq!(decoder.feed_piece(&last), Ok((last.len(), Some(Part::Piece(Piece::Binary { data: vec![4], last: true })))));
    // An empty message is one empty piece, the last.
    let nothing = client(TEXT, b"");
    let piece = Piece::Text { text: String::new(), last: true };
    assert!(piece.is_last() && piece.is_text() && piece.as_bytes().is_empty());
    assert_eq!(decoder.feed_piece(&nothing), Ok((nothing.len(), Some(Part::Piece(piece)))));
    // A last frame that is empty still ends the message, with an empty piece.
    let (first, last) = (client(TEXT_MORE, b"ab"), client(LAST, b""));
    assert_eq!(decoder.feed_piece(&first), Ok((first.len(), Some(Part::Piece(Piece::Text { text: "ab".into(), last: false })))));
    assert_eq!(decoder.feed_piece(&last), Ok((last.len(), Some(Part::Piece(Piece::Text { text: String::new(), last: true })))));
}

#[test]
fn a_character_cut_anywhere_is_held_back_so_every_text_piece_is_text() {
    // Cut by the reads: nothing is given until the character is whole.
    let euro = "\u{20ac}".as_bytes();
    let frame = client(TEXT, euro);
    let head = frame.len() - euro.len();
    let mut decoder = server(PIECE);
    assert_eq!(decoder.feed_piece(&frame[..head + 1]), Ok((head + 1, None)));
    assert_eq!(decoder.feed_piece(&frame[head + 1..head + 2]), Ok((1, None)));
    assert_eq!(decoder.buffered(), 2, "the two bytes wait");
    assert_eq!(decoder.feed_piece(&frame[head + 2..]), Ok((1, Some(Part::Piece(Piece::Text { text: "\u{20ac}".into(), last: true })))));
    // Cut by the reads after whole characters: those go out, the rest waits.
    let frame = client(TEXT, MIXED.as_bytes());
    let head = frame.len() - MIXED.len();
    let mut decoder = server(PIECE);
    let (used, part) = decoder.feed_piece(&frame[..head + 8]).unwrap(); // a, é, € and two bytes of the last
    assert_eq!((used, part), (head + 8, Some(Part::Piece(Piece::Text { text: "a\u{e9}\u{20ac}".into(), last: false }))));
    assert_eq!(decoder.buffered(), 2);
    assert_eq!(decoder.feed_piece(&frame[head + 8..]), Ok((3, Some(Part::Piece(Piece::Text { text: "\u{1F600}z".into(), last: true })))));
    // Cut by a frame border.
    let stream = [client(TEXT_MORE, &euro[..1]), client(MORE, &euro[1..2]), client(LAST, &euro[2..])].concat();
    let mut decoder = server(PIECE);
    let mut parts = Vec::new();
    let mut rest = &stream[..];
    while !rest.is_empty() {
        let (used, part) = decoder.feed_piece(rest).unwrap();
        rest = &rest[used..];
        parts.extend(part);
    }
    assert_eq!(parts, [Part::Piece(Piece::Text { text: "\u{20ac}".into(), last: true })]);
    // Cut by the piece size: four-byte characters and pieces of 5, 6 and 7
    // bytes give one character a piece, never a part of one.
    let faces = "\u{1F600}".repeat(6);
    for max_piece in [5, 6, 7] {
        let mut decoder = server(max_piece);
        let frame = client(TEXT, faces.as_bytes());
        let mut rest = &frame[..];
        let mut texts = Vec::new();
        while !rest.is_empty() {
            let (used, part) = decoder.feed_piece(rest).unwrap();
            rest = &rest[used..];
            match part {
                Some(Part::Piece(Piece::Text { text, .. })) => texts.push(text),
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(texts.concat(), faces);
        assert!(texts.iter().all(|text| text == "\u{1F600}" || text.is_empty()), "{texts:?}");
    }
}

/// A stream with a fault late in a message: the frames, the limits, the
/// error both ways must give, and the payload that is good before the fault.
struct Late {
    name: &'static str,
    frames: Vec<Vec<u8>>,
    limits: Limits,
    error: Error,
    good: &'static [u8],
}

fn late_faults() -> Vec<Late> {
    let big = Limits::new(1 << 20);
    vec![
        Late {
            name: "a byte that is not UTF-8, in the last frame",
            frames: vec![client(TEXT_MORE, b"good text, "), client(LAST, b"then \xFF and more")],
            limits: big,
            error: Error::BadUtf8("invalid UTF-8 in a text message"),
            good: b"good text, then ",
        },
        Late {
            name: "a surrogate, in the third frame",
            frames: vec![client(TEXT_MORE, b"one"), client(MORE, b"two"), client(MORE, b"\xED\xA0\x80"), client(LAST, b"")],
            limits: big,
            error: Error::BadUtf8("invalid UTF-8 in a text message"),
            good: b"onetwo",
        },
        Late {
            name: "a message that ends inside a character",
            frames: vec![client(TEXT_MORE, b"abc"), client(LAST, b"def\xE2\x82")],
            limits: big,
            error: Error::BadUtf8("a text message ends inside a character"),
            good: b"abcdef",
        },
        Late {
            name: "one byte over the message limit, in the third frame",
            frames: vec![client(BINARY_MORE, &[7; 10]), client(MORE, &[7; 10]), client(LAST, &[7])],
            limits: Limits { max_frame: 10, max_message: 20 },
            error: Error::TooBig("a message over the limit"),
            good: &[7; 20],
        },
        Late {
            name: "a frame over the frame limit, after a good one",
            frames: vec![client(BINARY_MORE, &[7; 10]), client(LAST, &[7; 11])],
            limits: Limits { max_frame: 10, max_message: 100 },
            error: Error::TooBig("a frame over the limit"),
            good: &[7; 10],
        },
        Late {
            name: "a new message inside an unfinished one",
            frames: vec![client(TEXT_MORE, b"first"), client(TEXT, b"second")],
            limits: big,
            error: Error::Protocol("a new message inside an unfinished one"),
            good: b"first",
        },
        Late {
            name: "a reserved bit on a later frame",
            frames: vec![client(BINARY_MORE, b"abc"), client(MORE, b"def"), client(LAST | 0x20, b"ghi")],
            limits: big,
            error: Error::Protocol("a reserved bit is set"),
            good: b"abcdef",
        },
        Late {
            name: "a later frame that is not masked",
            frames: vec![client(BINARY_MORE, b"abc"), unmasked(LAST, b"def")],
            limits: big,
            error: Error::Protocol("a client frame is not masked"),
            good: b"abc",
        },
        Late {
            name: "a close frame with a bad code, between the frames",
            frames: vec![client(TEXT_MORE, b"abc"), client(CLOSE, b"\x03\xED")],
            limits: big,
            error: Error::Protocol("a close code that may not be on the wire"),
            good: b"abc",
        },
    ]
}

#[test]
fn a_late_fault_is_the_same_error_in_both_ways_at_every_cut() {
    for late in late_faults() {
        let stream = late.frames.concat();
        let pieces = PieceLimits::new(late.limits);
        for chunks in cuts(&stream) {
            let (events, error) = whole(Decoder::new(Role::Server, late.limits), &chunks);
            assert_eq!((&events, error), (&Vec::new(), Some(late.error)), "{}, whole", late.name);
            let seen = in_pieces(Decoder::new(Role::Server, late.limits).with_pieces(pieces), &chunks);
            assert_eq!((&seen.events, seen.error), (&events, error), "{}, in pieces", late.name);
            // No piece said `last`, and what was given is the start of the good bytes.
            assert!(late.good.starts_with(&seen.open), "{}: {:?}", late.name, seen.open);
        }
        // A byte at a time, the caller has had every good byte when the fault is found.
        let seen = in_pieces(Decoder::new(Role::Server, late.limits).with_pieces(pieces), &stream.chunks(1).collect::<Vec<_>>());
        assert_eq!(seen.open, late.good, "{}", late.name);
        assert_eq!(seen.error.map(|error| error.code()), Some(late.error.code()));
    }
}

#[test]
fn a_fault_is_found_at_its_byte_and_kept() {
    // The byte that cannot be valid is refused by the call that reads it,
    // as `feed` refuses it, although more of the frame is still to come.
    let payload = b"ok \xC3\x28 and a long tail that never needs to come";
    let frame = client(TEXT, payload);
    let head = frame.len() - payload.len();
    for at in [head + 4, head + 5] {
        let mut whole = Decoder::new(Role::Server, Limits::new(1 << 20));
        let mut pieces = server(PIECE);
        let good = at == head + 4;
        assert_eq!(whole.feed(&frame[..at]).is_ok(), good, "{at}");
        assert_eq!(pieces.feed_piece(&frame[..at]).is_ok(), good, "{at}");
        if !good {
            let error = Error::BadUtf8("invalid UTF-8 in a text message");
            assert_eq!(pieces.feed_piece(&frame[at..]), Err(error), "the error is kept");
            assert_eq!(pieces.feed_piece(b""), Err(error));
            assert_eq!(pieces.feed(b""), Err(error), "for both ways");
            assert_eq!(pieces.buffered(), 0, "what was held is let go");
        }
    }
}

#[test]
fn the_limits_of_a_message_in_pieces_are_its_own_and_hold_exactly() {
    // The connection's limits are small; a message in pieces may be larger.
    let limits = Limits::new(10);
    let pieces = PieceLimits { max_piece: 8, max_frame: 100, max_message: 250 };
    let decoder = || Decoder::new(Role::Server, limits).with_pieces(pieces);
    // A frame of exactly `max_frame`, and frames that make exactly `max_message`.
    let exact = [client(BINARY_MORE, &[1; 100]), client(MORE, &[2; 100]), client(LAST, &[3; 50])].concat();
    let seen = in_pieces(decoder(), &[&exact]);
    assert_eq!(seen.error, None);
    assert_eq!(seen.events, [binary(&[vec![1; 100], vec![2; 100], vec![3; 50]].concat())]);
    // One byte more in a frame: refused when its header is read, before the payload.
    let over = client(BINARY, &[1; 101]);
    let mut one = decoder();
    assert_eq!(one.feed_piece(&over[..8]), Err(Error::TooBig("a frame over the limit")));
    // One byte more in the message: refused at the header of the frame that passes it.
    let mut one = decoder();
    let start = [client(BINARY_MORE, &[1; 100]), client(MORE, &[2; 100])].concat();
    let mut rest = &start[..];
    while !rest.is_empty() {
        rest = &rest[one.feed_piece(rest).unwrap().0..];
    }
    let last = client(LAST, &[3; 51]);
    assert_eq!(one.feed_piece(&last[..6]), Err(Error::TooBig("a message over the limit")));
    // The same bytes read whole are held to the connection's limits.
    assert_eq!(whole(decoder(), &[&exact]).1, Some(Error::TooBig("a frame over the limit")));
    // Without `with_pieces` the limits are the connection's: at the limit and one over.
    let at = [client(TEXT_MORE, b"abcdef"), client(LAST, b"ghij")].concat();
    let seen = in_pieces(Decoder::new(Role::Server, limits), &[&at]);
    assert_eq!((seen.events, seen.error), (vec![text("abcdefghij")], None));
    let past = [client(TEXT_MORE, b"abcdef"), client(LAST, b"ghijk")].concat();
    assert_eq!(in_pieces(Decoder::new(Role::Server, limits), &[&past]).error, Some(Error::TooBig("a message over the limit")));
    assert_eq!(PieceLimits::new(limits), PieceLimits { max_piece: PIECE, max_frame: 10, max_message: 10 });
}

/// The header of a client's binary or text frame of `length` bytes with the
/// key of the RFC, and nothing of its payload.
fn header(first: u8, length: u64) -> Vec<u8> {
    let mut out = vec![first, 0x80 | 127];
    out.extend(length.to_be_bytes());
    out.extend(KEY);
    out
}

#[test]
fn a_frame_of_a_gigabyte_is_held_a_piece_at_a_time() {
    // What is checked is what the decoder holds, not how long it takes: the
    // header promises 1 GiB, and the first megabytes of it are read.
    const MAX_PIECE: usize = 4096;
    let limits = Limits::new(1024);
    let pieces = PieceLimits { max_piece: MAX_PIECE, max_frame: 1 << 30, max_message: 1 << 31 };
    for first in [BINARY, TEXT] {
        let mut decoder = Decoder::new(Role::Server, limits).with_pieces(pieces);
        let head = header(first, 1 << 30);
        assert_eq!(decoder.feed_piece(&head), Ok((head.len(), None)));
        // The payload: "é" over and over for text, so that a piece border
        // falls inside a character; any bytes for binary.
        let plain = |i: usize| if first == TEXT { [0xC3, 0xA9][i % 2] } else { (i % 251) as u8 };
        let (mut fed, mut given) = (0usize, 0usize);
        for size in [1usize, 4095, 4096, 4097, 65536, 65535, 1 << 20, 3 << 20] {
            let chunk: Vec<u8> = (fed..fed + size).map(|i| plain(i) ^ KEY[i % 4]).collect();
            fed += size;
            let mut rest = &chunk[..];
            while !rest.is_empty() {
                let (used, part) = decoder.feed_piece(rest).unwrap();
                rest = &rest[used..];
                assert!(decoder.buffered() <= MAX_PIECE, "holds {} bytes", decoder.buffered());
                let Some(Part::Piece(piece)) = part else { continue };
                assert!(!piece.is_last() && piece.is_text() == (first == TEXT));
                assert!(piece.as_bytes().len() <= MAX_PIECE, "a piece of {} bytes", piece.as_bytes().len());
                assert!(piece.as_bytes().iter().enumerate().all(|(i, byte)| *byte == plain(given + i)));
                given += piece.as_bytes().len();
            }
            // Nothing waits between calls but the half of a character.
            assert!(decoder.buffered() <= 1 && fed - given == decoder.buffered(), "fed {fed}, given {given}");
        }
        // The same header read whole is refused: it would have to be held.
        let mut decoder = Decoder::new(Role::Server, limits).with_pieces(pieces);
        assert_eq!(decoder.feed(&head[..10]), Err(Error::TooBig("a frame over the limit")));
    }
    // The limits go up to what a length can say.
    let most = PieceLimits { max_piece: MAX_PIECE, max_frame: u64::MAX, max_message: u64::MAX };
    let mut decoder = Decoder::new(Role::Server, limits).with_pieces(most);
    let head = [header(BINARY, (1 << 63) - 1), vec![0; 10]].concat();
    let (used, part) = decoder.feed_piece(&head).unwrap();
    assert_eq!(used, head.len());
    assert!(matches!(part, Some(Part::Piece(Piece::Binary { last: false, .. }))));
}

#[test]
fn a_piece_that_waits_is_given_before_a_control_frame() {
    // All in one read: the piece of the first frame comes before the ping
    // that followed it on the wire.
    let stream = [client(TEXT_MORE, b"ab"), client(PING, b"p"), client(LAST, b"c"), client(PONG, b"q")].concat();
    let mut decoder = server(PIECE);
    let mut parts = Vec::new();
    let mut rest = &stream[..];
    while !rest.is_empty() {
        let (used, part) = decoder.feed_piece(rest).unwrap();
        rest = &rest[used..];
        parts.extend(part);
    }
    let expected = [
        Part::Piece(Piece::Text { text: "ab".into(), last: false }),
        Part::Ping(b"p".to_vec()),
        Part::Piece(Piece::Text { text: "c".into(), last: true }),
        Part::Pong(b"q".to_vec()),
    ];
    assert_eq!(parts, expected);
    // With a part of a character waiting: the whole characters go first,
    // the ping next, and the character when it is whole.
    let stream = [client(TEXT_MORE, b"a\xE2"), client(PING, b""), client(LAST, b"\x82\xAC")].concat();
    let mut decoder = server(PIECE);
    let mut parts = Vec::new();
    let mut rest = &stream[..];
    while !rest.is_empty() {
        let (used, part) = decoder.feed_piece(rest).unwrap();
        rest = &rest[used..];
        parts.extend(part);
    }
    let expected = [
        Part::Piece(Piece::Text { text: "a".into(), last: false }),
        Part::Ping(Vec::new()),
        Part::Piece(Piece::Text { text: "\u{20ac}".into(), last: true }),
    ];
    assert_eq!(parts, expected);
}

#[test]
fn the_limit_is_on_each_message_and_starts_again_with_the_next() {
    // Three messages of exactly the limit, one after another, the second in
    // fragments: none is counted against the next, in either way.
    let limits = Limits::new(10);
    let stream = [client(BINARY, &[1; 10]), client(BINARY_MORE, &[2; 6]), client(LAST, &[2; 4]), client(BINARY, &[3; 10])].concat();
    let events = vec![binary(&[1; 10]), binary(&[2; 10]), binary(&[3; 10])];
    assert_eq!(whole(Decoder::new(Role::Server, limits), &[&stream]), (events.clone(), None));
    let seen = in_pieces(Decoder::new(Role::Server, limits), &[&stream]);
    assert_eq!((seen.events, seen.error), (events, None));
}

#[test]
fn the_two_ways_cannot_be_mixed_inside_a_message() {
    let first = client(TEXT_MORE, b"abc");
    let last = client(LAST, b"def");
    // Begun in pieces: `feed` gets nothing of it, reads nothing, and the
    // error is not kept, so the message can still be finished in pieces.
    let mut decoder = server(PIECE);
    assert!(matches!(decoder.feed_piece(&first), Ok((_, Some(Part::Piece(_))))));
    let misuse = Error::Misuse("a message that is read in pieces was asked for whole");
    assert_eq!(decoder.feed(&last), Err(misuse));
    assert_eq!(decoder.feed(&last), Err(misuse));
    assert_eq!(misuse.code(), CloseCode::INTERNAL_ERROR);
    assert_eq!(decoder.feed_piece(&last), Ok((last.len(), Some(Part::Piece(Piece::Text { text: "def".into(), last: true })))));
    // Between messages either way may be called, one message whole and the next in pieces.
    let one = client(TEXT, b"whole");
    assert_eq!(decoder.feed(&one), Ok((one.len(), Some(text("whole")))));
    assert!(matches!(decoder.feed_piece(&one), Ok((_, Some(Part::Piece(_))))));
    // A message belongs to a way from its first byte, before anything was given.
    assert_eq!(decoder.feed_piece(&first[..1]), Ok((1, None)));
    assert_eq!(decoder.feed(&first[1..]), Err(misuse));
    // Begun whole: `feed_piece` gets nothing of it, and `feed` still finishes it.
    let mut decoder = server(PIECE);
    assert_eq!(decoder.feed(&first), Ok((first.len(), None)));
    assert_eq!(decoder.feed_piece(&last), Err(Error::Misuse("a message that is read whole was asked for in pieces")));
    assert_eq!(decoder.feed(&last), Ok((last.len(), Some(text("abcdef")))));
}

#[test]
fn skipping_drops_the_rest_of_a_message_and_still_checks_it() {
    for (more, kind) in [(TEXT_MORE, "text"), (BINARY_MORE, "binary")] {
        // The message is given up after its first piece. Its other frames
        // are read and not held, a ping between them is still given, and
        // then the next message comes, whole or in pieces.
        let stream = [client(more, b"abc"), client(MORE, &[b'x'; 300]), client(PING, b"p"), client(LAST, b"end"), client(BINARY, b"next")].concat();
        for whole_after in [false, true] {
            let mut decoder = server(PIECE);
            let first = client(more, b"abc").len();
            assert!(matches!(decoder.feed_piece(&stream[..first]), Ok((_, Some(Part::Piece(_))))), "{kind}");
            decoder.skip_message();
            let mut seen = Vec::new();
            for byte in stream[first..].chunks(1) {
                let found = if whole_after {
                    decoder.feed(byte).unwrap().1.map(|event| format!("{event:?}"))
                } else {
                    decoder.feed_piece(byte).unwrap().1.map(|part| format!("{part:?}"))
                };
                // What is skipped is not held: at most the next message is.
                assert!(decoder.buffered() <= 4, "{kind}: holds {}", decoder.buffered());
                seen.extend(found);
            }
            let expected = if whole_after {
                vec![format!("{:?}", Event::Ping(b"p".to_vec())), format!("{:?}", binary(b"next"))]
            } else {
                let pieces = b"next".iter().enumerate().map(|(i, byte)| Part::Piece(Piece::Binary { data: vec![*byte], last: i == 3 }));
                [Part::Ping(b"p".to_vec())].into_iter().chain(pieces).map(|part| format!("{part:?}")).collect()
            };
            assert_eq!(seen, expected, "{kind}");
        }
    }
    // A fault in the part that is skipped is still a fault.
    let mut decoder = server(PIECE);
    let first = client(TEXT_MORE, b"abc");
    assert!(decoder.feed_piece(&first).is_ok());
    decoder.skip_message();
    assert_eq!(decoder.feed_piece(&client(LAST, b"\xFF")), Err(Error::BadUtf8("invalid UTF-8 in a text message")));
    let limits = Limits::new(5);
    let mut decoder = Decoder::new(Role::Server, limits);
    assert!(decoder.feed_piece(&first).is_ok());
    decoder.skip_message();
    assert_eq!(decoder.feed_piece(&client(LAST, b"def")), Err(Error::TooBig("a message over the limit")));
    // A close while a message is skipped is the close, not a cut.
    let mut decoder = server(PIECE);
    assert!(decoder.feed_piece(&first).is_ok());
    decoder.skip_message();
    let close = client(CLOSE, b"");
    assert_eq!(decoder.feed_piece(&close), Ok((close.len(), Some(Part::Close(None)))));
    // Between messages there is nothing to skip: the next message is given.
    let mut decoder = server(PIECE);
    decoder.skip_message();
    let one = client(TEXT, b"kept");
    assert_eq!(decoder.feed_piece(&one), Ok((one.len(), Some(Part::Piece(Piece::Text { text: "kept".into(), last: true })))));
    // A message begun whole can be given up too.
    assert_eq!(decoder.feed(&first), Ok((first.len(), None)));
    decoder.skip_message();
    assert_eq!(decoder.buffered(), 0);
    let rest = [client(LAST, b"def"), one].concat();
    let seen = in_pieces(decoder, &[&rest]);
    assert_eq!((seen.events, seen.error), (vec![text("kept")], None));
    // Given up at its first header byte, and read on the other way: the
    // message is dropped all the same.
    let mut decoder = server(PIECE);
    assert_eq!(decoder.feed_piece(&first[..1]), Ok((1, None)));
    decoder.skip_message();
    let rest = [first[1..].to_vec(), client(LAST, b"def"), client(TEXT, b"kept")].concat();
    assert_eq!(whole(decoder, &[&rest]), (vec![text("kept")], None));
}

#[test]
fn a_close_inside_a_message_is_a_cut_and_not_a_close() {
    let close = client(CLOSE, b"\x03\xE9");
    let going = Some(Close { code: CloseCode::GOING_AWAY, reason: String::new() });
    // After a piece was given: the message never ends, and the part says so.
    let mut conn = Connection::server(Limits::new(1 << 20));
    let first = client(TEXT_MORE, b"abc");
    assert!(matches!(conn.receive_piece(&first), Ok((_, Some(Part::Piece(_))))));
    let (used, part) = conn.receive_piece(&close).unwrap();
    assert_eq!((used, &part), (close.len(), &Some(Part::Cut(going.clone()))));
    // For the connection it is the peer's close, with the same answer owed.
    assert_eq!(conn.state(), State::CloseReceived);
    assert_eq!(conn.answer_part(&part.unwrap()), Some(unmasked(CLOSE, b"\x03\xE9")));
    assert_eq!(conn.state(), State::Closed);
    // The same bytes read whole: the close, and no message.
    let stream = [first, close.clone()].concat();
    assert_eq!(whole(Decoder::new(Role::Server, Limits::new(1 << 20)), &[&stream]), (vec![Event::Close(going.clone())], None));
    // Between messages, and inside a message of which nothing was given
    // (only a part of a character came), it is the close.
    for before in [Vec::new(), client(TEXT_MORE, b"\xE2\x82")] {
        let stream = [before, close.clone()].concat();
        let seen = in_pieces(server(PIECE), &[&stream]);
        assert_eq!((seen.events, seen.error, seen.cut), (vec![Event::Close(going.clone())], None, false));
    }
}

#[test]
fn answer_part_owes_what_answer_owes() {
    let mut conn = Connection::server(Limits::new(1 << 20));
    let ping = conn.receive_piece(&client(PING, b"x")).unwrap().1.unwrap();
    assert_eq!(conn.answer_part(&ping), Some(unmasked(PONG, b"x")));
    let pong = conn.receive_piece(&client(PONG, b"x")).unwrap().1.unwrap();
    assert_eq!(conn.answer_part(&pong), None);
    assert_eq!(conn.answer_part(&Part::Piece(Piece::Binary { data: vec![1], last: true })), None);
    // Both read before either is answered: no pong after the peer's close.
    let ping = conn.receive_piece(&client(PING, b"y")).unwrap().1.unwrap();
    let close = conn.receive_piece(&client(CLOSE, b"")).unwrap().1.unwrap();
    assert_eq!(close, Part::Close(None));
    assert_eq!(conn.state(), State::CloseReceived);
    assert_eq!(conn.answer_part(&ping), None);
    assert_eq!(conn.answer_part(&close), Some(unmasked(CLOSE, b"")));
    // A failed connection reads nothing in this way either.
    let mut conn = Connection::server(Limits::new(1 << 20));
    let error = conn.receive_piece(&unmasked(TEXT, b"x")).unwrap_err();
    assert!(conn.fail(error).is_some());
    assert_eq!(conn.receive_piece(b""), Err(Error::Protocol("the connection has failed")));
}

#[test]
fn a_compressed_message_comes_whole_as_one_last_piece() {
    // Part of #1793: not in pieces yet. It is held under the connection's
    // `Limits` as `feed` holds it, and given as one piece.
    let message = "compressed, compressed, compressed and compressed again";
    let compressed = deflate::compress(message.as_bytes());
    let mid = compressed.len() / 2;
    let stream = [client(0x40 | TEXT_MORE, &compressed[..mid]), client(LAST, &compressed[mid..])].concat();
    let limits = Limits::new(1 << 20);
    let pieces = PieceLimits { max_piece: 4, max_frame: 4, max_message: 4 };
    for chunks in [vec![&stream[..]], stream.chunks(1).collect()] {
        let mut decoder = Decoder::new_deflate(Role::Server, limits).with_pieces(pieces);
        let mut parts = Vec::new();
        for chunk in chunks {
            let (used, part) = decoder.feed_piece(chunk).unwrap();
            assert_eq!(used, chunk.len());
            parts.extend(part);
        }
        assert_eq!(parts, [Part::Piece(Piece::Text { text: message.into(), last: true })]);
    }
    // The connection's limits hold for it, whatever the limits for pieces say.
    let open = PieceLimits { max_piece: 4, max_frame: u64::MAX, max_message: u64::MAX };
    let small = Limits { max_frame: 1 << 20, max_message: message.len() - 1 };
    let mut decoder = Decoder::new_deflate(Role::Server, small).with_pieces(open);
    assert_eq!(decoder.feed_piece(&stream), Err(Error::TooBig("a message over the limit after decompression")));
    let small = Limits { max_frame: compressed.len() - 1, max_message: 1 << 20 };
    let mut decoder = Decoder::new_deflate(Role::Server, small).with_pieces(open);
    assert_eq!(decoder.feed_piece(&stream), Err(Error::TooBig("a compressed message over the limit")));
    // On the same connection a message that is not compressed comes in pieces.
    let mut decoder = Decoder::new_deflate(Role::Server, limits).with_pieces(piece_limits(4, limits));
    let plain = client(BINARY, b"123456");
    let (used, part) = decoder.feed_piece(&plain).unwrap();
    assert_eq!(part, Some(Part::Piece(Piece::Binary { data: b"1234".to_vec(), last: false })));
    assert_eq!(decoder.feed_piece(&plain[used..]), Ok((2, Some(Part::Piece(Piece::Binary { data: b"56".to_vec(), last: true })))));
}

/// What a stream does at one read.
enum Step {
    Bytes(Vec<u8>),
    /// The read fails with this kind, once: a timeout of the stream.
    Fails(ErrorKind),
    /// From here on every write fails; the read goes on to the next step.
    Stuck,
}

/// A stream that reads what its steps say and then ends, and keeps what is written.
struct Script {
    steps: VecDeque<Step>,
    output: Vec<u8>,
    /// Every write fails, as when the peer reads nothing and a timeout is
    /// set (`Step::Stuck`).
    stuck: bool,
}

impl Read for Script {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self.steps.pop_front() {
            None => Ok(0),
            Some(Step::Fails(kind)) => Err(kind.into()),
            Some(Step::Stuck) => {
                self.stuck = true;
                self.read(buf)
            }
            Some(Step::Bytes(mut bytes)) => {
                let n = bytes.len().min(buf.len());
                buf[..n].copy_from_slice(&bytes[..n]);
                if n < bytes.len() {
                    self.steps.push_front(Step::Bytes(bytes.split_off(n)));
                }
                Ok(n)
            }
        }
    }
}

impl Write for Script {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.stuck {
            return Err(ErrorKind::TimedOut.into());
        }
        self.output.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A server's socket over a stream that gives each of `reads` at one read.
fn socket(reads: Vec<Step>) -> Socket<Script> {
    let script = Script { steps: reads.into(), output: Vec::new(), stuck: false };
    Socket::new(script, Connection::server(Limits::new(1 << 20)), Vec::new())
}

fn bytes(frames: &[Vec<u8>]) -> Step {
    Step::Bytes(frames.concat())
}

fn binary_piece(data: &[u8], last: bool) -> Option<Piece> {
    Some(Piece::Binary { data: data.to_vec(), last })
}

#[test]
fn recv_piece_gives_pieces_in_order_and_answers_pings_and_the_close() {
    let mut socket = socket(vec![
        bytes(&[client(BINARY_MORE, b"one"), client(PING, b"are you there")]),
        bytes(&[client(MORE, b"two")]),
        bytes(&[client(LAST, b""), client(BINARY, b"next")]),
        bytes(&[client(CLOSE, b"\x03\xE8bye")]),
    ]);
    assert_eq!(socket.recv_piece().unwrap(), binary_piece(b"one", false));
    assert_eq!(socket.recv_piece().unwrap(), binary_piece(b"two", false));
    assert_eq!(socket.recv_piece().unwrap(), binary_piece(b"", true));
    assert_eq!(socket.recv_piece().unwrap(), binary_piece(b"next", true));
    assert_eq!(socket.recv_piece().unwrap(), None, "the peer closed between messages");
    assert_eq!(socket.state(), State::Closed);
    assert_eq!(socket.recv_piece().unwrap(), None, "and nothing more is read");
    assert_eq!(socket.into_inner().output, [unmasked(PONG, b"are you there"), unmasked(CLOSE, b"\x03\xE8")].concat());
}

#[test]
fn recv_piece_holds_one_piece_whatever_the_stream_gives() {
    // One read gives a frame far larger than a piece: the pieces are of the
    // size that was asked for, and join to the frame.
    let data: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8).collect();
    let script = Script { steps: vec![bytes(&[client(BINARY, &data)])].into(), output: Vec::new(), stuck: false };
    let limits = Limits::new(1 << 20);
    let connection = Connection::server(limits).with_pieces(piece_limits(1000, limits));
    let mut socket = Socket::new(script, connection, Vec::new());
    let mut joined = Vec::new();
    loop {
        let piece = socket.recv_piece().unwrap().unwrap();
        assert!(piece.as_bytes().len() <= 1000);
        joined.extend_from_slice(piece.as_bytes());
        if piece.is_last() {
            break;
        }
    }
    assert_eq!(joined, data);
}

#[test]
fn recv_in_the_middle_of_a_message_in_pieces_is_refused_and_harmless() {
    let mut socket = socket(vec![bytes(&[client(BINARY_MORE, b"abc")]), bytes(&[client(LAST, b"def"), client(BINARY, b"whole")])]);
    assert_eq!(socket.recv_piece().unwrap(), binary_piece(b"abc", false));
    // The mistake is the caller's: nothing is read, nothing is sent, and
    // the connection stays open.
    assert_eq!(socket.recv().unwrap_err().kind(), ErrorKind::InvalidInput);
    assert_eq!(socket.state(), State::Open);
    assert_eq!(socket.recv_piece().unwrap(), binary_piece(b"def", true));
    // The next message may be read whole.
    assert_eq!(socket.recv().unwrap(), Some(Message::Binary(b"whole".to_vec())));
    assert!(socket.into_inner().output.is_empty());
    // The other way round: `recv` began a message and the stream timed
    // out. `recv_piece` is refused the same way, and `recv` still gets it.
    let frame = client(BINARY, b"whole");
    let mut socket = self::socket(vec![Step::Bytes(frame[..8].to_vec()), Step::Fails(ErrorKind::TimedOut), Step::Bytes(frame[8..].to_vec())]);
    assert_eq!(socket.recv().unwrap_err().kind(), ErrorKind::TimedOut);
    assert_eq!(socket.recv_piece().unwrap_err().kind(), ErrorKind::InvalidInput);
    assert_eq!(socket.state(), State::Open);
    assert_eq!(socket.recv().unwrap(), Some(Message::Binary(b"whole".to_vec())));
    assert!(socket.into_inner().output.is_empty());
}

#[test]
fn a_message_that_never_ends_is_an_error_over_a_socket_and_never_none() {
    // The stream ends inside the message.
    let mut cut = socket(vec![bytes(&[client(BINARY_MORE, b"abc")])]);
    assert_eq!(cut.recv_piece().unwrap(), binary_piece(b"abc", false));
    assert_eq!(cut.recv_piece().unwrap_err().kind(), ErrorKind::UnexpectedEof);
    // The peer closes inside the message: the close is answered, and it is
    // an error, also when asked again, until the message is given up.
    let mut closed = socket(vec![bytes(&[client(BINARY_MORE, b"abc")]), bytes(&[client(CLOSE, b"\x03\xE8")])]);
    assert_eq!(closed.recv_piece().unwrap(), binary_piece(b"abc", false));
    assert_eq!(closed.recv_piece().unwrap_err().kind(), ErrorKind::UnexpectedEof);
    assert_eq!(closed.state(), State::Closed);
    assert_eq!(closed.recv_piece().unwrap_err().kind(), ErrorKind::UnexpectedEof);
    closed.skip_message();
    assert_eq!(closed.recv_piece().unwrap(), None);
    assert_eq!(closed.into_inner().output, unmasked(CLOSE, b"\x03\xE8"));
    // The answer to that close cannot be written: the caller still hears
    // of the cut, not of the write, and never a clean end.
    let mut stuck = socket(vec![bytes(&[client(BINARY_MORE, b"abc")]), Step::Stuck, bytes(&[client(CLOSE, b"")])]);
    assert_eq!(stuck.recv_piece().unwrap(), binary_piece(b"abc", false));
    assert_eq!(stuck.recv_piece().unwrap_err().kind(), ErrorKind::UnexpectedEof);
    assert_eq!(stuck.recv_piece().unwrap_err().kind(), ErrorKind::UnexpectedEof);
    // A fault late in the message: `InvalidData`, and its close frame goes
    // out; asked again, it is still not a clean end.
    let mut faulty = socket(vec![bytes(&[client(TEXT_MORE, b"abc")]), bytes(&[client(LAST, b"\xFF")])]);
    assert_eq!(faulty.recv_piece().unwrap(), Some(Piece::Text { text: "abc".into(), last: false }));
    assert_eq!(faulty.recv_piece().unwrap_err().kind(), ErrorKind::InvalidData);
    assert_eq!(faulty.state(), State::Closed);
    assert_eq!(faulty.recv_piece().unwrap_err().kind(), ErrorKind::UnexpectedEof);
    assert_eq!(faulty.into_inner().output, unmasked(CLOSE, b"\x03\xEFinvalid UTF-8 in a text message"));
    // A close before any piece of a message was given is the plain close.
    let mut early = socket(vec![bytes(&[client(BINARY_MORE, b""), client(CLOSE, b"")])]);
    assert_eq!(early.recv_piece().unwrap(), None);
}

#[test]
fn a_timeout_in_the_middle_of_a_message_loses_nothing() {
    // The stream's own timeout is the deadline. It comes inside a frame's
    // header and inside its payload; the call is made again each time.
    let frames = [client(BINARY_MORE, b"abcdef"), client(LAST, b"ghi")].concat();
    let mut socket = socket(vec![
        Step::Bytes(frames[..1].to_vec()),
        Step::Fails(ErrorKind::WouldBlock),
        Step::Bytes(frames[1..9].to_vec()),
        Step::Fails(ErrorKind::TimedOut),
        Step::Bytes(frames[9..].to_vec()),
    ]);
    let mut joined = Vec::new();
    let mut timeouts = Vec::new();
    loop {
        match socket.recv_piece() {
            Ok(Some(piece)) => {
                joined.extend_from_slice(piece.as_bytes());
                if piece.is_last() {
                    break;
                }
            }
            Ok(None) => panic!("closed"),
            Err(error) => timeouts.push(error.kind()),
        }
    }
    assert_eq!(joined, b"abcdefghi");
    assert_eq!(timeouts, [ErrorKind::WouldBlock, ErrorKind::TimedOut]);
    assert_eq!(socket.state(), State::Open);
}

#[test]
fn a_socket_skips_the_rest_of_a_message_and_close_does_it_by_itself() {
    let mut socket_one = socket(vec![
        bytes(&[client(BINARY_MORE, b"abc")]),
        bytes(&[client(LAST, b"def"), client(BINARY, b"next")]),
    ]);
    assert_eq!(socket_one.recv_piece().unwrap(), binary_piece(b"abc", false));
    socket_one.skip_message();
    assert_eq!(socket_one.recv().unwrap(), Some(Message::Binary(b"next".to_vec())));
    // `close` in the middle of a message: the rest of it is dropped with
    // whatever else comes before the peer's close.
    let mut socket_two = socket(vec![
        bytes(&[client(BINARY_MORE, b"abc")]),
        bytes(&[client(LAST, b"def"), client(BINARY, b"dropped"), client(CLOSE, b"\x03\xE8")]),
    ]);
    assert_eq!(socket_two.recv_piece().unwrap(), binary_piece(b"abc", false));
    socket_two.close(CloseCode::NORMAL, "done").unwrap();
    assert_eq!(socket_two.state(), State::Closed);
    assert_eq!(socket_two.recv_piece().unwrap(), None);
    assert_eq!(socket_two.into_inner().output, unmasked(CLOSE, b"\x03\xE8done"));
}
