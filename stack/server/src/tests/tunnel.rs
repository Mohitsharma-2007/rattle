//! WebSockets over HTTP/2 (RFC 8441), as `h2.rs` serves them: the handshake and its refusals, the bytes both ways,
//! what is released and when, the limits and the places, a stop, and the queues of `tunnel.rs` by themselves. The
//! handlers here speak no WebSocket (this crate does not know the protocol): they echo bytes, or do nothing, as
//! a `Wire` lets them. Everything runs over loopback sockets, each connection served by `run` with a `Life` of its
//! own, so that the timeout is short and the places can be counted.

use super::h2::{Client, Wire, LONG};
use crate::tunnel::{self, Pipe, OUT_ROOM};
use crate::{handle, run, Call, Handler, Life, Server, MAX_STREAMS, MAX_TUNNELS, MAX_UPGRADED};
use http::response::Response;
use http::router::Router;
use http2::frame::{setting, ErrorCode, Frame};
use std::io::{Cursor, ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The timeout of the connections here.
const SHORT: Duration = Duration::from_millis(400);

/// What the handlers of `router` look at.
#[derive(Default)]
struct Seen {
    /// The handlers of `/idle` return when this is set.
    go: AtomicBool,
    /// How many handlers have returned.
    returned: AtomicUsize,
    /// The request of the last handshake: method, path, and the `:protocol` and `host` fields.
    request: Mutex<String>,
    /// What the last read or write of `/idle` and `/sink` failed with.
    error: Mutex<Option<ErrorKind>>,
}

fn router(seen: &Arc<Seen>) -> Router<Handler> {
    let switching = |seen: &Arc<Seen>, then: fn(&Seen, Box<dyn http::response::Wire>, Vec<u8>)| {
        let seen = Arc::clone(seen);
        Box::new(move |call: &Call| {
            let r = call.request;
            *seen.request.lock().unwrap() = format!("{} {} {:?} {:?}", r.method, r.path, r.header(":protocol"), r.header("host"));
            let seen = Arc::clone(&seen);
            // Fields that an answer over HTTP/1.1 has and one over HTTP/2 must not have.
            let head = Response::new(101).header("Upgrade", "websocket").unwrap().header("Connection", "Upgrade").unwrap();
            let head = head.header("Sec-WebSocket-Accept", "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=").unwrap().header("Sec-WebSocket-Protocol", "chat").unwrap();
            head.switching(move |wire, early| {
                then(&seen, wire, early);
                seen.returned.fetch_add(1, Ordering::SeqCst);
            })
        }) as Handler
    };
    fn wait(seen: &Seen) {
        while !seen.go.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    Router::new()
        // What comes goes back, the early bytes first, until the client ends its side.
        .route("GET", "/echo", switching(seen, |_, mut wire, early| {
            wire.write_all(&early).unwrap();
            let mut buf = [0u8; 4096];
            loop {
                match wire.read(&mut buf) {
                    Ok(0) | Err(_) => return,
                    Ok(n) => {
                        if wire.write_all(&buf[..n]).is_err() {
                            return;
                        }
                    }
                }
            }
        }))
        // Neither reads nor writes until it is told to go; then one read says what has become of the stream.
        .route("GET", "/idle", switching(seen, |seen, mut wire, _| {
            wait(seen);
            wire.set_read_timeout(Some(Duration::from_millis(1))).unwrap();
            *seen.error.lock().unwrap() = wire.read(&mut [0u8; 1]).err().map(|e| e.kind());
        }))
        // Lets go of the stream at once, and stays until it is told to go.
        .route("GET", "/drop", switching(seen, |seen, wire, _| {
            drop(wire);
            wait(seen);
        }))
        // Reads three bytes and returns.
        .route("GET", "/three", switching(seen, |_, mut wire, _| {
            let _ = wire.read_exact(&mut [0u8; 3]);
            let _ = wire.write_all(b"bye");
        }))
        .route("GET", "/panic", switching(seen, |_, mut wire, _| {
            let _ = wire.read_exact(&mut [0u8; 1]);
            panic!("a handler's bug");
        }))
        // Writes 200,000 bytes, more than a client's first window, and says how that ended.
        .route("GET", "/sink", switching(seen, |seen, mut wire, _| {
            *seen.error.lock().unwrap() = wire.write_all(&[7u8; 200_000]).err().map(|e| e.kind());
        }))
        // Writes 100,000 bytes, which its queue has room for whatever the client does, and stays until the client
        // ends its side.
        .route("GET", "/more", switching(seen, |seen, mut wire, _| {
            *seen.error.lock().unwrap() = wire.write_all(&[7u8; 100_000]).err().map(|e| e.kind());
            let _ = wire.read(&mut [0u8; 1]);
        }))
        .route("GET", "/hi", Box::new(|_: &Call| Response::text(200, "hi")) as Handler)
        // An ordinary handler that takes twice the timeout.
        .route("GET", "/slow", Box::new(|_: &Call| {
            std::thread::sleep(SHORT * 2);
            Response::text(200, "slow")
        }) as Handler)
        // The same, longer, with an answer that is larger than a client's first window.
        .route("GET", "/slow-big", Box::new(|_: &Call| {
            std::thread::sleep(Duration::from_millis(2500));
            Response::text(200, &"x".repeat(100_000))
        }) as Handler)
        .route("GET", "/big", Box::new(|_: &Call| Response::text(200, &"x".repeat(200_000))) as Handler)
        .route("GET", "/no", Box::new(|_: &Call| Response::text(403, "not you")) as Handler)
        .route("POST", "/hi", Box::new(|call: &Call| Response::text(200, &format!("{} bytes", call.body.len()))) as Handler)
}

/// One connection, served by `run` on a thread of its own.
struct Served {
    address: SocketAddr,
    seen: Arc<Seen>,
    stopping: Arc<AtomicBool>,
    /// The places among the switched connections that it holds now.
    places: Arc<AtomicUsize>,
    /// How `run` ended.
    over: Receiver<bool>,
}

/// Serves one connection with the routes above, `timeout`, and `room` places for switched connections.
fn serve_one(timeout: Duration, room: usize) -> Served {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let (seen, stopping, places) = (Arc::new(Seen::default()), Arc::new(AtomicBool::new(false)), Arc::new(AtomicUsize::new(0)));
    let (says, over) = channel();
    let (seen2, stopping2, places2) = (Arc::clone(&seen), Arc::clone(&stopping), Arc::clone(&places));
    std::thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        let mut stream = socket.try_clone().unwrap();
        // (As `serve_connection` has them: a socket that the client has reset may refuse, which macOS does.)
        let set_timeout = |wait| drop(socket.set_read_timeout(Some(wait)));
        let set_write_timeout = |wait| drop(socket.set_write_timeout(Some(wait)));
        // (Both run on this thread alone, as in `serve_connection`.)
        let reserve = || {
            let held = places2.load(Ordering::SeqCst);
            if held < room {
                places2.store(held + 1, Ordering::SeqCst);
            }
            held < room
        };
        let release = || {
            places2.fetch_sub(1, Ordering::SeqCst);
        };
        let life = Life {
            stopping: &stopping2,
            set_timeout: Some(&set_timeout),
            set_write_timeout: Some(&set_write_timeout),
            timeout,
            peer: None,
            can_switch: true,
            prior_knowledge: true,
            reserve: None,
            reserve_tunnel: Some(&reserve),
            release_tunnel: Some(&release),
        };
        let ran = run(&mut stream, &router(&seen2), &life);
        let _ = says.send(ran.is_ok());
    });
    Served { address, seen, stopping, places, over }
}

impl Served {
    /// The connection has ended, and nothing of it is left: every handler has returned and every place is free.
    fn is_over(&self, handlers: usize) {
        self.over.recv_timeout(LONG).expect("the connection has not ended");
        assert_eq!(self.seen.returned.load(Ordering::SeqCst), handlers);
        assert_eq!(self.places.load(Ordering::SeqCst), 0);
    }
}

const HANDSHAKE: [(&str, &str); 5] = [(":method", "CONNECT"), (":protocol", "websocket"), (":scheme", "http"), (":path", "/echo"), (":authority", "a")];

/// The handshake of RFC 8441 for `path`.
fn connect(wire: &mut Wire, stream: u32, path: &str) {
    let fields: Vec<(&str, &str)> = HANDSHAKE.iter().map(|(n, v)| if *n == ":path" { (*n, path) } else { (*n, *v) }).collect();
    wire.client.headers(stream, &fields, false);
    wire.send();
}

/// The frames up to the first that `last` takes, without the acknowledgement of the settings.
fn until(wire: &mut Wire, last: impl Fn(&Frame) -> bool) -> Vec<Frame> {
    let mut frames = Vec::new();
    loop {
        let frame = wire.frame();
        // (Every block is decoded, read or not: the decoder's table has to follow the server's.)
        if let Frame::Headers { block, .. } = &frame {
            wire.dec.decode(block).unwrap();
        }
        let done = last(&frame);
        if frame != (Frame::Settings { ack: true, params: vec![] }) {
            frames.push(frame);
        }
        if done {
            return frames;
        }
    }
}

/// The answer's status and fields on `stream`, and whether it ended the stream.
fn head(wire: &mut Wire, stream: u32) -> (u16, Vec<(String, String)>, bool) {
    loop {
        if let Frame::Headers { stream: s, block, end_stream, .. } = wire.frame() {
            assert_eq!(s, stream);
            let list = wire.dec.decode(&block).unwrap();
            let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).unwrap();
            let fields: Vec<(String, String)> = list.iter().map(|h| (text(&h.name), text(&h.value))).collect();
            assert_eq!(fields[0].0, ":status");
            return (fields[0].1.parse().unwrap(), fields[1..].to_vec(), end_stream);
        }
    }
}

/// Opens a WebSocket on `stream` and reads its 200.
fn open(wire: &mut Wire, stream: u32, path: &str) {
    connect(wire, stream, path);
    assert_eq!(head(wire, stream).0, 200, "stream {stream}");
}

fn data(stream: u32, bytes: &[u8]) -> Frame {
    Frame::Data { stream, end_stream: false, data: bytes.to_vec() }
}

fn update(stream: u32, increment: u32) -> Frame {
    Frame::WindowUpdate { stream, increment }
}

fn reset(stream: u32, code: ErrorCode) -> Frame {
    Frame::RstStream { stream, code }
}

/// Waits until none of the places for switched connections is held.
fn places_are_free(served: &Served) {
    let since = Instant::now();
    while served.places.load(Ordering::SeqCst) > 0 {
        assert!(since.elapsed() < LONG, "{} places are still held", served.places.load(Ordering::SeqCst));
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A `GET /hi` on `stream` is answered: the connection's thread is not held up. The frames that came up to there.
fn get_is_answered(wire: &mut Wire, stream: u32) -> Vec<Frame> {
    wire.client.get(stream, "/hi");
    wire.send();
    let frames = until(wire, |f| matches!(f, Frame::Data { stream: s, end_stream: true, .. } if *s == stream));
    assert_eq!(frames.last(), Some(&Frame::Data { stream, end_stream: true, data: b"hi".to_vec() }));
    frames
}

/// The window of `stream` gets the `n` bytes back that its handler has read and echoed: in `frames`, which end with
/// the echo, or right after them. (The connection's thread looks at what was read first and at what was written then,
/// so when a handler does both in between, the echo goes out and the update follows on the next look.)
fn stream_window_is_given_back(wire: &mut Wire, frames: &[Frame], stream: u32, n: u32) {
    if !frames.contains(&update(stream, n)) {
        assert_eq!(until(wire, |_| true), [update(stream, n)]);
    }
}

/// All the places of the connection's streams are free: `MAX_STREAMS` requests are open at once, and none is
/// refused. (A WebSocket whose bytes were not all released would still hold one.)
fn every_stream_is_free(wire: &mut Wire, first: u32) {
    for n in 0..MAX_STREAMS {
        wire.client.post(first + 2 * n, "/hi", &[]);
    }
    wire.client.frame(Frame::Ping { ack: false, data: [1; 8] });
    wire.send();
    let frames = until(wire, |f| matches!(f, Frame::Ping { ack: true, .. }));
    assert_eq!(frames, vec![Frame::Ping { ack: true, data: [1; 8] }]);
}

#[test]
fn the_client_is_told_that_it_may_ask_only_where_a_websocket_can_be_served() {
    // A real connection: the first frame is the SETTINGS, and it has the setting of RFC 8441 with the value 1.
    let served = serve_one(SHORT, 1);
    let mut wire = Wire::open(served.address);
    let Frame::Settings { ack: false, params } = wire.frame() else { panic!("no settings") };
    assert_eq!(params.iter().filter(|(id, _)| *id == setting::ENABLE_CONNECT_PROTOCOL).collect::<Vec<_>>(), [&(setting::ENABLE_CONNECT_PROTOCOL, 1)]);
    // A stream that cannot be handed over (`handle`): the setting is not sent, and the handshake is malformed.
    let mut client = Client::new();
    client.headers(1, &HANDSHAKE, false);
    let mut pipe = super::Pipe { step: usize::MAX, input: Cursor::new(client.sent.clone()), output: Vec::new() };
    handle(&mut pipe, &router(&Arc::new(Seen::default()))).unwrap();
    let mut at = 0;
    let mut frames = Vec::new();
    while at < pipe.output.len() {
        let (f, used) = http2::frame::decode(&pipe.output[at..], http2::frame::LARGEST_MAX_FRAME_SIZE).unwrap().unwrap();
        frames.push(f);
        at += used;
    }
    let Frame::Settings { ack: false, params } = &frames[0] else { panic!("no settings") };
    assert!(params.iter().all(|(id, _)| *id != setting::ENABLE_CONNECT_PROTOCOL));
    assert!(frames.contains(&reset(1, ErrorCode::PROTOCOL_ERROR)), "{frames:?}");
}

#[test]
fn the_example_of_rfc_8441_is_answered_200_and_its_bytes_go_both_ways() {
    let served = serve_one(SHORT, 1);
    let mut wire = Wire::open(served.address);
    // Section 5.1: the handshake, with the fields of a WebSocket's, and the first bytes right behind it.
    let mut fields = HANDSHAKE.to_vec();
    fields.extend([("sec-websocket-protocol", "chat, superchat"), ("sec-websocket-version", "13"), ("origin", "http://www.example.com")]);
    wire.client.headers(1, &fields, false).frame(data(1, b"early"));
    wire.send();
    // The `101` of the handler is a 200 here, the stream stays open, and nothing of the upgrade of HTTP/1.1 is left.
    assert_eq!(head(&mut wire, 1), (200, vec![("sec-websocket-protocol".to_string(), "chat".to_string())], false));
    assert_eq!(*served.seen.request.lock().unwrap(), "CONNECT /echo Some(\"websocket\") Some(\"a\")");
    assert_eq!(served.places.load(Ordering::SeqCst), 1);
    // The bytes that came before the answer were handed over with it. The connection's window has them back, and
    // the stream's window too, now that the handler has them.
    let frames = until(&mut wire, |f| matches!(f, Frame::Data { .. }));
    assert!(frames.contains(&update(0, 5)), "{frames:?}");
    assert_eq!(frames.last(), Some(&data(1, b"early")));
    stream_window_is_given_back(&mut wire, &frames, 1, 5);
    // Bytes of the tunnel: the connection's window is given back as they come, the stream's as they are read.
    wire.client.frame(data(1, b"hello"));
    wire.send();
    let frames = until(&mut wire, |f| matches!(f, Frame::Data { .. }));
    assert_eq!(frames[0], update(0, 5));
    assert_eq!(frames.last(), Some(&data(1, b"hello")));
    stream_window_is_given_back(&mut wire, &frames, 1, 5);
    // The client ends its side, the handler returns, and the server ends its own (RFC 9113 section 8.5).
    wire.client.frame(Frame::Data { stream: 1, end_stream: true, data: Vec::new() });
    wire.send();
    let frames = until(&mut wire, |f| matches!(f, Frame::Data { end_stream: true, .. }));
    assert_eq!(frames.last(), Some(&Frame::Data { stream: 1, end_stream: true, data: Vec::new() }));
    assert!(!frames.iter().any(|f| matches!(f, Frame::RstStream { .. })), "{frames:?}");
    // Its places are free again, and the connection goes on.
    get_is_answered(&mut wire, 3);
    assert_eq!(served.places.load(Ordering::SeqCst), 0);
    drop(wire);
    served.is_over(1);
}

#[test]
fn a_websocket_and_a_get_share_a_connection_in_both_orders() {
    let served = serve_one(SHORT, 2);
    let mut wire = Wire::open(served.address);
    open(&mut wire, 1, "/echo");
    get_is_answered(&mut wire, 3);
    get_is_answered(&mut wire, 5);
    open(&mut wire, 7, "/echo");
    // Both echo, the one opened before the requests and the one opened after, with a request between.
    for (stream, text) in [(1, &b"first"[..]), (7, b"second")] {
        wire.client.frame(data(stream, text));
        wire.send();
        let frames = until(&mut wire, |f| matches!(f, Frame::Data { .. }));
        assert_eq!(frames.last(), Some(&data(stream, text)));
        get_is_answered(&mut wire, 2 * stream + 7);
    }
    assert_eq!(served.places.load(Ordering::SeqCst), 2);
    drop(wire);
    served.is_over(2);
}

#[test]
fn a_handler_that_neither_reads_nor_writes_holds_up_nothing_beside_it() {
    let served = serve_one(LONG, 2);
    let mut wire = Wire::open(served.address);
    open(&mut wire, 1, "/idle");
    // 65,535 bytes that nobody reads, all that the connection's first window lets a client send. The connection's
    // window is given back for each frame as it comes, all of it and no more; the stream's is not, while the
    // handler has not read.
    for _ in 0..3 {
        wire.client.frame(data(1, &[1; 16_384]));
    }
    wire.client.frame(data(1, &[1; 16_383])).frame(Frame::Ping { ack: false, data: [6; 8] });
    wire.send();
    let mut first = until(&mut wire, |f| matches!(f, Frame::Ping { ack: true, .. }));
    assert_eq!(first.pop(), Some(Frame::Ping { ack: true, data: [6; 8] }));
    let back: Vec<u32> = first.iter().map(|f| if let Frame::WindowUpdate { stream: 0, increment } = f { *increment } else { panic!("{f:?}") }).collect();
    assert_eq!(back.iter().sum::<u32>(), 65_535, "{back:?}");
    // The requests beside it are answered, and the second can only be sent because the window was given back.
    let mut frames = get_is_answered(&mut wire, 3);
    wire.client.post(5, "/hi", &[]).data(5, &[2; 70_000 - 16_384 * 4], false);
    for _ in 0..4 {
        wire.client.data(5, &[2; 16_384], false);
    }
    wire.client.data(5, &[], true);
    wire.send();
    frames.extend(until(&mut wire, |f| matches!(f, Frame::Data { stream: 5, end_stream: true, .. })));
    assert_eq!(frames.last(), Some(&Frame::Data { stream: 5, end_stream: true, data: b"70000 bytes".to_vec() }));
    // An echo beside it works, and still nothing was given back for the stream of the handler that does not read.
    open(&mut wire, 7, "/echo");
    wire.client.frame(data(7, b"beside"));
    wire.send();
    frames.extend(until(&mut wire, |f| matches!(f, Frame::Data { .. })));
    assert_eq!(frames.last(), Some(&data(7, b"beside")));
    assert!(!frames.iter().any(|f| matches!(f, Frame::WindowUpdate { stream: 1, .. })), "{frames:?}");
    served.seen.go.store(true, Ordering::SeqCst);
    drop(wire);
    served.is_over(2);
}

#[test]
fn a_protocol_field_makes_a_handshake_only_as_rfc_8441_has_it() {
    let served = serve_one(SHORT, 8);
    let mut wire = Wire::open(served.address);
    let without = |name: &str| HANDSHAKE.iter().copied().filter(|(n, _)| *n != name).collect::<Vec<_>>();
    let with = |name: &str, value: &'static str| HANDSHAKE.iter().map(|(n, v)| if *n == name { (*n, value) } else { (*n, *v) }).collect::<Vec<_>>();
    // Malformed (section 4): a method other than CONNECT, no `:scheme`, no `:path`, the field twice.
    let twice = [&HANDSHAKE[..], &[(":protocol", "websocket")]].concat();
    for (stream, fields) in [(1, with(":method", "GET")), (3, without(":scheme")), (5, without(":path")), (7, twice), (9, without(":authority"))] {
        wire.client.headers(stream, &fields, false);
        wire.send();
        let frames = until(&mut wire, |f| matches!(f, Frame::RstStream { .. }));
        assert_eq!(frames.last(), Some(&reset(stream, ErrorCode::PROTOCOL_ERROR)), "{fields:?}");
    }
    // Another protocol, and a CONNECT that is none of this: 501.
    wire.client.headers(11, &with(":protocol", "webtransport"), false);
    wire.send();
    assert_eq!(head(&mut wire, 11).0, 501);
    wire.client.headers(13, &[(":method", "CONNECT"), (":authority", "a:443")], false);
    wire.send();
    assert_eq!(head(&mut wire, 13).0, 501);
    // A stream that the handshake itself ends is no tunnel.
    wire.client.headers(15, &HANDSHAKE, true);
    wire.send();
    assert_eq!(head(&mut wire, 15).0, 400);
    // What the routes say that is not a switch: no route, a refusal (the client's side is stopped after it), and
    // a 200, which must not reach the client as one, since there it would mean that the tunnel is open.
    connect(&mut wire, 17, "/nowhere");
    assert_eq!(head(&mut wire, 17).0, 404);
    connect(&mut wire, 19, "/no");
    assert_eq!(head(&mut wire, 19).0, 403);
    let frames = until(&mut wire, |f| matches!(f, Frame::RstStream { .. }));
    assert_eq!(frames.last(), Some(&reset(19, ErrorCode::NO_ERROR)));
    connect(&mut wire, 21, "/hi");
    assert_eq!(head(&mut wire, 21).0, 501);
    // A `101` on a stream that is no handshake is still the 501 it was.
    wire.client.get(23, "/echo");
    wire.send();
    assert_eq!(head(&mut wire, 23).0, 501);
    // None of them took a place or left a thread, and the connection is as good as new.
    until(&mut wire, |f| matches!(f, Frame::Data { stream: 23, end_stream: true, .. }));
    assert_eq!(served.places.load(Ordering::SeqCst), 0);
    open(&mut wire, 25, "/echo");
    drop(wire);
    served.is_over(1);
}

#[test]
fn bytes_that_no_handler_will_read_are_released_all_the_same() {
    let served = serve_one(SHORT, 8);
    let mut wire = Wire::open(served.address);
    // A handler that reads nothing, and the client resets the stream with bytes unread.
    open(&mut wire, 1, "/idle");
    wire.client.frame(data(1, &[1; 1000])).frame(reset(1, ErrorCode::CANCEL));
    // A handler that has let go of its side of the stream, and one that returns after three bytes of many: the
    // client goes on sending, also after the server has ended its side.
    open(&mut wire, 3, "/drop");
    open(&mut wire, 5, "/three");
    wire.client.frame(data(3, &[3; 2000])).frame(data(5, &[5; 3000]));
    wire.send();
    let frames = until(&mut wire, |f| matches!(f, Frame::Data { stream: 5, end_stream: true, .. }));
    assert!(frames.contains(&data(5, b"bye")), "{frames:?}");
    wire.client.frame(data(5, &[5; 500])).frame(Frame::Data { stream: 5, end_stream: true, data: vec![5; 500] });
    // The handlers that wait return: the one that was reset finds its stream broken.
    served.seen.go.store(true, Ordering::SeqCst);
    wire.client.frame(reset(3, ErrorCode::CANCEL));
    wire.send();
    get_is_answered(&mut wire, 9);
    places_are_free(&served);
    assert_eq!(*served.seen.error.lock().unwrap(), Some(ErrorKind::ConnectionReset));
    // Every byte of the three was released: else `http2` would keep the stream's place, and one of these would be
    // refused.
    every_stream_is_free(&mut wire, 11);
    drop(wire);
    served.is_over(3);
}

#[test]
fn bytes_that_come_before_the_answer_are_released_when_the_stream_is_reset_or_refused() {
    let served = serve_one(SHORT, 1);
    let mut wire = Wire::open(served.address);
    // In one write: a handshake, bytes behind it, and a reset before the server can have answered. No handler
    // runs, and the connection's window has the bytes back.
    wire.client.headers(1, &HANDSHAKE, false).frame(data(1, &[1; 1000])).frame(reset(1, ErrorCode::CANCEL));
    wire.send();
    let mut frames = until(&mut wire, |f| *f == update(0, 1000));
    wire.client.frame(Frame::Ping { ack: false, data: [3; 8] });
    wire.send();
    frames.extend(until(&mut wire, |f| matches!(f, Frame::Ping { ack: true, .. })));
    assert_eq!(frames[frames.len() - 2..], [update(0, 1000), Frame::Ping { ack: true, data: [3; 8] }], "{frames:?}");
    assert!(!frames.iter().any(|f| matches!(f, Frame::Headers { .. })), "{frames:?}");
    assert_eq!(*served.seen.request.lock().unwrap(), "");
    // A handshake that the route refuses, with bytes behind it.
    let refused: Vec<(&str, &str)> = HANDSHAKE.iter().map(|(n, v)| if *n == ":path" { (*n, "/no") } else { (*n, *v) }).collect();
    wire.client.headers(3, &refused, false).frame(data(3, &[2; 2000]));
    wire.send();
    let frames = until(&mut wire, |f| matches!(f, Frame::RstStream { .. }));
    assert!(frames.contains(&update(0, 2000)), "{frames:?}");
    assert!(frames.iter().any(|f| matches!(f, Frame::Headers { stream: 3, .. })), "{frames:?}");
    assert_eq!(frames.last(), Some(&reset(3, ErrorCode::NO_ERROR)));
    // A handshake with a second head behind it, which ends the stream: that is no tunnel, and no handler runs.
    wire.client.headers(5, &HANDSHAKE, false).frame(data(5, &[3; 500])).headers(5, &[("x-trailer", "1")], true);
    wire.send();
    let frames = until(&mut wire, |f| matches!(f, Frame::RstStream { .. }));
    assert!(frames.contains(&update(0, 500)), "{frames:?}");
    assert!(!frames.iter().any(|f| matches!(f, Frame::Headers { .. })), "{frames:?}");
    assert_eq!(frames.last(), Some(&reset(5, ErrorCode::PROTOCOL_ERROR)));
    assert_eq!(served.places.load(Ordering::SeqCst), 0);
    every_stream_is_free(&mut wire, 7);
    drop(wire);
    served.is_over(0);
}

#[test]
fn a_second_head_on_a_websockets_stream_resets_it_and_the_handler_is_told() {
    let served = serve_one(LONG, 1);
    let mut wire = Wire::open(served.address);
    open(&mut wire, 1, "/echo");
    // RFC 9113 section 8.5: nothing but DATA on a tunnel. `http2` resets the stream by itself.
    wire.client.headers(1, &[("x-trailer", "1")], true);
    wire.send();
    let frames = until(&mut wire, |f| matches!(f, Frame::RstStream { .. }));
    assert_eq!(frames.last(), Some(&reset(1, ErrorCode::PROTOCOL_ERROR)));
    // The handler's read fails, it returns, and its place is free.
    places_are_free(&served);
    get_is_answered(&mut wire, 3);
    drop(wire);
    served.is_over(1);
}

#[test]
fn a_client_that_never_opens_its_window_has_its_websocket_reset_with_cancel() {
    let served = serve_one(SHORT, 1);
    let mut wire = Wire::open(served.address);
    let began = Instant::now();
    open(&mut wire, 1, "/sink");
    // The first window of a stream is 65,535 bytes: that much comes, and then nothing, since nothing is opened.
    let frames = until(&mut wire, |f| matches!(f, Frame::RstStream { .. }));
    let got: usize = frames.iter().map(|f| if let Frame::Data { data, .. } = f { data.len() } else { 0 }).sum();
    assert_eq!(got, 65_535);
    assert_eq!(frames.last(), Some(&reset(1, ErrorCode::CANCEL)));
    assert!(began.elapsed() >= SHORT, "{:?}", began.elapsed());
    // The handler's write did not wait for ever either, and the connection goes on (once its own window, which
    // the WebSocket's bytes used up, has room again).
    wire.client.frame(update(0, 1000));
    get_is_answered(&mut wire, 3);
    places_are_free(&served);
    assert!(matches!(*served.seen.error.lock().unwrap(), Some(ErrorKind::TimedOut | ErrorKind::BrokenPipe)));
    drop(wire);
    served.is_over(1);
}

#[test]
fn a_client_that_does_not_end_its_side_when_the_handler_has_returned_is_reset_with_cancel() {
    let served = serve_one(SHORT, 1);
    let mut wire = Wire::open(served.address);
    open(&mut wire, 1, "/three");
    wire.client.frame(data(1, b"abc"));
    wire.send();
    // The handler returns: what it wrote comes, and the end of the stream.
    let frames = until(&mut wire, |f| matches!(f, Frame::Data { end_stream: true, .. }));
    assert!(frames.contains(&data(1, b"bye")), "{frames:?}");
    let ended = Instant::now();
    // The client says nothing. Its WebSocket keeps its place for the timeout, and no longer.
    assert_eq!(served.places.load(Ordering::SeqCst), 1);
    let frames = until(&mut wire, |f| matches!(f, Frame::RstStream { .. }));
    assert_eq!(frames.last(), Some(&reset(1, ErrorCode::CANCEL)));
    assert!(ended.elapsed() >= SHORT - Duration::from_millis(50), "{:?}", ended.elapsed());
    get_is_answered(&mut wire, 3);
    places_are_free(&served);
    drop(wire);
    served.is_over(1);
}

#[test]
fn an_answer_that_waits_for_the_clients_window_does_not_hold_up_a_websocket_and_still_has_its_deadline() {
    let served = serve_one(SHORT, 1);
    let mut wire = Wire::open(served.address);
    open(&mut wire, 1, "/echo");
    // 200,000 bytes for a window of 65,535: the answer waits, on the connection's thread.
    let waiting = Instant::now();
    wire.client.get(3, "/big");
    wire.send();
    let mut got = 0;
    while got < 65_535 {
        if let Frame::Data { stream: 3, data, .. } = wire.frame() {
            got += data.len();
        }
    }
    // The connection gets a little room, the answer's stream none: the WebSocket's bytes go both ways meanwhile.
    wire.client.frame(update(0, 1000)).frame(data(1, b"while it waits"));
    wire.send();
    let frames = until(&mut wire, |f| matches!(f, Frame::Data { .. }));
    assert_eq!(frames.last(), Some(&data(1, b"while it waits")));
    // And the answer's wait ends as it always did: the connection is given up after the timeout, though the
    // WebSocket on it is busy all the while, and the handler is told.
    let mut more = 0;
    while served.over.try_recv().is_err() {
        assert!(waiting.elapsed() < LONG / 2, "the connection is still there");
        more += 1;
        wire.client.frame(data(1, b"x"));
        let bytes = std::mem::take(&mut wire.client.sent);
        if wire.stream.write_all(&bytes).is_err() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    // (Well before the WebSocket by itself would have been given up: its echoes have room for seconds.)
    assert!(waiting.elapsed() >= SHORT && waiting.elapsed() < Duration::from_secs(5) && more > 10, "{:?}, {more}", waiting.elapsed());
    let since = Instant::now();
    while served.seen.returned.load(Ordering::SeqCst) < 1 || served.places.load(Ordering::SeqCst) > 0 {
        assert!(since.elapsed() < LONG);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_client_that_opens_its_window_gets_all_that_a_handler_wrote_before_the_end() {
    let served = serve_one(SHORT, 1);
    let mut wire = Wire::open(served.address);
    wire.client.frame(update(0, 1 << 20));
    open(&mut wire, 1, "/sink");
    let mut got = 0;
    loop {
        match wire.frame() {
            Frame::Data { stream: 1, data, end_stream } => {
                got += data.len();
                if end_stream {
                    break;
                }
                wire.client.frame(update(1, data.len() as u32));
                wire.send();
            }
            Frame::RstStream { .. } => panic!("reset after {got} bytes"),
            _ => {}
        }
    }
    assert_eq!(got, 200_000);
    assert_eq!(*served.seen.error.lock().unwrap(), None);
    drop(wire);
    served.is_over(1);
}

#[test]
fn a_client_that_opens_its_window_slowly_keeps_its_websocket_past_the_timeout() {
    let timeout = Duration::from_secs(1);
    let served = serve_one(timeout, 1);
    let mut wire = Wire::open(served.address);
    wire.client.frame(update(0, 1 << 20));
    open(&mut wire, 1, "/more");
    // 65,535 bytes come at once. The rest comes in eight pieces, 150 ms apart: no wait is near the timeout, all of
    // them together are longer, and the timeout is for a wait in which nothing goes.
    let began = Instant::now();
    let mut got = 0;
    let mut room = 65_535;
    while got < 100_000 {
        if got == room {
            std::thread::sleep(Duration::from_millis(150));
            wire.client.frame(update(1, 4_400));
            wire.send();
            room += 4_400;
        }
        match wire.frame() {
            Frame::Data { stream: 1, data, .. } => got += data.len(),
            Frame::RstStream { .. } => panic!("reset after {got} bytes and {:?}", began.elapsed()),
            _ => {}
        }
    }
    assert!(began.elapsed() > timeout, "{:?}", began.elapsed());
    assert_eq!(*served.seen.error.lock().unwrap(), None);
    drop(wire);
    served.is_over(1);
}

#[test]
fn the_time_that_a_slow_request_takes_is_not_counted_against_the_client_of_a_websocket_beside_it() {
    let served = serve_one(SHORT, 2);
    let mut wire = Wire::open(served.address);
    wire.client.frame(update(0, 1 << 20));
    // A handler has written more than the stream's first window: 65,535 bytes come, and the rest waits.
    open(&mut wire, 1, "/more");
    let mut got = 0;
    while got < 65_535 {
        if let Frame::Data { stream: 1, data, .. } = wire.frame() {
            got += data.len();
        }
    }
    std::thread::sleep(Duration::from_millis(50));
    // A request whose handler takes twice the timeout, on the connection's thread. The client opens the window
    // while it runs, long before its own time is up, but the server reads that only when the handler has returned.
    wire.client.get(3, "/slow");
    wire.send();
    std::thread::sleep(SHORT / 2);
    wire.client.frame(update(1, 100_000));
    wire.send();
    let mut slow = false;
    while got < 100_000 || !slow {
        match wire.frame() {
            Frame::Data { stream: 1, data, .. } => got += data.len(),
            Frame::Data { stream: 3, end_stream, .. } => slow = end_stream,
            Frame::Headers { block, .. } => drop(wire.dec.decode(&block).unwrap()),
            Frame::RstStream { stream, code } => panic!("stream {stream} was reset with {code:?} after {got} bytes"),
            _ => {}
        }
    }
    assert_eq!(*served.seen.error.lock().unwrap(), None);
    // The same for a client that is to end its side after the handler has returned: it does, while a slow request
    // runs, and its stream is not reset when that is over.
    open(&mut wire, 5, "/three");
    wire.client.frame(data(5, b"abc"));
    wire.send();
    until(&mut wire, |f| matches!(f, Frame::Data { stream: 5, end_stream: true, .. }));
    std::thread::sleep(Duration::from_millis(50));
    wire.client.get(7, "/slow");
    wire.send();
    std::thread::sleep(SHORT / 2);
    wire.client.frame(Frame::Data { stream: 5, end_stream: true, data: Vec::new() }).frame(Frame::Ping { ack: false, data: [9; 8] });
    wire.send();
    let frames = until(&mut wire, |f| matches!(f, Frame::Ping { ack: true, .. }));
    assert!(frames.contains(&Frame::Data { stream: 7, end_stream: true, data: b"slow".to_vec() }), "{frames:?}");
    assert!(!frames.iter().any(|f| matches!(f, Frame::RstStream { .. })), "{frames:?}");
    // The first WebSocket ends as any does.
    wire.client.frame(Frame::Data { stream: 1, end_stream: true, data: Vec::new() });
    wire.send();
    let frames = until(&mut wire, |f| matches!(f, Frame::Data { stream: 1, end_stream: true, .. }));
    assert!(!frames.iter().any(|f| matches!(f, Frame::RstStream { .. })), "{frames:?}");
    drop(wire);
    served.is_over(2);
}

#[test]
fn a_slow_requests_time_is_not_the_clients_either_while_its_answer_waits_for_the_window() {
    let served = serve_one(Duration::from_secs(2), 1);
    let mut wire = Wire::open(served.address);
    wire.client.frame(update(0, 1 << 20));
    // A handler has written more than its stream's first window: the rest waits, and the client's time runs.
    open(&mut wire, 1, "/more");
    let mut got = [0, 0];
    let mut read = |wire: &mut Wire, stream: u32, all: usize| {
        while got[stream as usize / 2] < all {
            match wire.frame() {
                Frame::Data { stream, data, .. } => got[stream as usize / 2] += data.len(),
                Frame::Headers { block, .. } => drop(wire.dec.decode(&block).unwrap()),
                Frame::RstStream { stream, code } => panic!("stream {stream} was reset with {code:?} after {got:?} bytes"),
                _ => {}
            }
        }
    };
    read(&mut wire, 1, 65_535);
    // A request whose handler takes longer than the timeout, and whose answer waits for its window too. While it
    // waits, the server looks at the WebSocket: only the client's own part of the time counts.
    wire.client.get(3, "/slow-big");
    wire.send();
    read(&mut wire, 3, 65_535);
    std::thread::sleep(Duration::from_millis(200));
    wire.client.frame(update(1, 100_000)).frame(update(3, 100_000));
    wire.send();
    read(&mut wire, 1, 100_000);
    read(&mut wire, 3, 100_000);
    assert_eq!(*served.seen.error.lock().unwrap(), None);
    drop(wire);
    served.is_over(1);
}

#[test]
fn a_connection_has_eight_websockets_at_most_and_each_keeps_its_places_until_its_handler_has_returned() {
    let served = serve_one(SHORT, 100);
    let mut wire = Wire::open(served.address);
    for n in 0..MAX_TUNNELS as u32 {
        open(&mut wire, 1 + 2 * n, "/idle");
    }
    assert_eq!(served.places.load(Ordering::SeqCst), MAX_TUNNELS);
    connect(&mut wire, 17, "/idle");
    assert_eq!(head(&mut wire, 17).0, 503);
    // A client that resets one has no more for it: the handler's thread is still there.
    wire.client.frame(reset(1, ErrorCode::CANCEL));
    connect(&mut wire, 19, "/echo");
    assert_eq!(head(&mut wire, 19).0, 503);
    assert_eq!(served.places.load(Ordering::SeqCst), MAX_TUNNELS);
    // The handlers return. Those whose streams are open end them, and the client ends its side.
    served.seen.go.store(true, Ordering::SeqCst);
    let mut ended = Vec::new();
    while ended.len() < MAX_TUNNELS - 1 {
        match wire.frame() {
            Frame::Data { stream, end_stream: true, data } if stream < 17 => {
                assert!(data.is_empty());
                ended.push(stream);
                wire.client.frame(Frame::Data { stream, end_stream: true, data: Vec::new() });
            }
            Frame::RstStream { stream, code } if stream < 17 => panic!("stream {stream} was reset with {code:?}"),
            _ => {}
        }
    }
    ended.sort();
    assert_eq!(ended, [3, 5, 7, 9, 11, 13, 15]);
    wire.send();
    places_are_free(&served);
    open(&mut wire, 25, "/echo");
    drop(wire);
    served.is_over(MAX_TUNNELS + 1);
}

#[test]
fn a_websocket_takes_a_place_among_the_switched_connections_or_is_refused() {
    let served = serve_one(SHORT, 2);
    let mut wire = Wire::open(served.address);
    open(&mut wire, 1, "/echo");
    open(&mut wire, 3, "/echo");
    connect(&mut wire, 5, "/echo");
    assert_eq!(head(&mut wire, 5).0, 503);
    assert_eq!(served.places.load(Ordering::SeqCst), 2);
    // One ends: its place is there for the next.
    wire.client.frame(Frame::Data { stream: 1, end_stream: true, data: Vec::new() });
    wire.send();
    until(&mut wire, |f| matches!(f, Frame::Data { stream: 1, end_stream: true, .. }));
    get_is_answered(&mut wire, 7);
    open(&mut wire, 9, "/echo");
    drop(wire);
    served.is_over(3);
}

#[test]
fn a_stop_says_goaway_and_gives_open_websockets_the_timeout() {
    let served = serve_one(SHORT, 2);
    let mut wire = Wire::open(served.address);
    open(&mut wire, 1, "/echo");
    open(&mut wire, 3, "/idle");
    served.stopping.store(true, Ordering::SeqCst);
    let said = Instant::now();
    let frames = until(&mut wire, |f| matches!(f, Frame::GoAway { .. }));
    assert_eq!(frames.last(), Some(&Frame::GoAway { last_stream: 3, code: ErrorCode::NO_ERROR, debug: Vec::new() }));
    // The WebSocket goes on, and what a client still sends on new streams is dropped: a request, a handshake.
    wire.client.get(5, "/hi");
    wire.client.headers(7, &HANDSHAKE, false).frame(data(1, b"still here"));
    wire.send();
    let frames = until(&mut wire, |f| matches!(f, Frame::Data { .. }));
    assert_eq!(frames.last(), Some(&data(1, b"still here")));
    assert!(!frames.iter().any(|f| matches!(f, Frame::Headers { .. } | Frame::RstStream { .. })), "{frames:?}");
    // At the end of the timeout both are reset, the one that echoes and the one whose handler does nothing.
    let frames = until(&mut wire, |f| matches!(f, Frame::RstStream { stream: 3, .. }));
    assert!(said.elapsed() >= SHORT, "{:?}", said.elapsed());
    let resets: Vec<&Frame> = frames.iter().filter(|f| matches!(f, Frame::RstStream { .. })).collect();
    assert_eq!(resets, [&reset(1, ErrorCode::CANCEL), &reset(3, ErrorCode::CANCEL)]);
    assert!(!frames.iter().any(|f| matches!(f, Frame::Headers { .. })), "{frames:?}");
    // The connection ends when the handlers have: the one that waits is told to go only now.
    assert!(served.over.recv_timeout(Duration::from_millis(100)).is_err());
    served.seen.go.store(true, Ordering::SeqCst);
    served.is_over(2);
    assert_eq!(*served.seen.error.lock().unwrap(), Some(ErrorKind::ConnectionReset));
}

#[test]
fn a_stop_reaches_the_websockets_while_an_answer_waits_for_the_clients_window() {
    let timeout = Duration::from_secs(2);
    let served = serve_one(timeout, 1);
    let mut wire = Wire::open(served.address);
    wire.client.frame(update(0, 1 << 20));
    open(&mut wire, 1, "/echo");
    // 200,000 bytes for a window of 65,535: the answer waits, on the connection's thread.
    wire.client.get(3, "/big");
    wire.send();
    let mut got = 0;
    while got < 65_535 {
        if let Frame::Data { stream: 3, data, .. } = wire.frame() {
            got += data.len();
        }
    }
    // The client is told of the stop while the answer waits, not when it has gone.
    served.stopping.store(true, Ordering::SeqCst);
    let said = Instant::now();
    let frames = until(&mut wire, |f| matches!(f, Frame::GoAway { .. }));
    assert_eq!(frames, [Frame::GoAway { last_stream: 3, code: ErrorCode::NO_ERROR, debug: Vec::new() }]);
    // A client that takes the answer slowly keeps it waiting past the end of the WebSocket's time.
    std::thread::sleep(timeout / 2);
    wire.client.frame(update(3, 70_000));
    wire.send();
    let frames = until(&mut wire, |f| matches!(f, Frame::RstStream { .. }));
    assert_eq!(frames.last(), Some(&reset(1, ErrorCode::CANCEL)));
    assert!(said.elapsed() >= timeout, "{:?}", said.elapsed());
    // The answer itself comes whole, and then the connection is over.
    wire.client.frame(update(3, 70_000));
    wire.send();
    let rest = until(&mut wire, |f| matches!(f, Frame::Data { stream: 3, end_stream: true, .. }));
    let sizes = frames.iter().chain(&rest).map(|f| if let Frame::Data { data, .. } = f { data.len() } else { 0 });
    assert_eq!(got + sizes.sum::<usize>(), 200_000);
    served.is_over(1);
}

#[test]
fn a_handshake_is_refused_while_the_server_stops() {
    let served = serve_one(SHORT, 2);
    let mut wire = Wire::open(served.address);
    // A request in hand when the stop comes is finished, as ever; a handshake beside it is not begun.
    wire.client.post(1, "/hi", &[]).frame(Frame::Ping { ack: false, data: [2; 8] });
    wire.send();
    until(&mut wire, |f| matches!(f, Frame::Ping { ack: true, .. }));
    served.stopping.store(true, Ordering::SeqCst);
    connect(&mut wire, 3, "/echo");
    assert_eq!(head(&mut wire, 3).0, 503);
    assert_eq!(served.places.load(Ordering::SeqCst), 0);
    wire.client.data(1, b"x", true);
    wire.send();
    let frames = until(&mut wire, |f| matches!(f, Frame::GoAway { .. }));
    assert!(frames.contains(&Frame::Data { stream: 1, end_stream: true, data: b"1 bytes".to_vec() }), "{frames:?}");
    served.is_over(0);
}

#[test]
fn when_the_connection_ends_every_handler_is_told_and_every_place_is_given_back() {
    let served = serve_one(LONG, 3);
    let mut wire = Wire::open(served.address);
    open(&mut wire, 1, "/echo");
    open(&mut wire, 3, "/idle");
    open(&mut wire, 5, "/sink");
    assert_eq!(served.places.load(Ordering::SeqCst), 3);
    // The client is gone, with nothing said. The echo's read fails and the writer's write, though its timeout is
    // long; the connection waits for the handler that waits.
    drop(wire);
    assert!(served.over.recv_timeout(Duration::from_millis(300)).is_err());
    assert!(served.places.load(Ordering::SeqCst) >= 1);
    served.seen.go.store(true, Ordering::SeqCst);
    served.is_over(3);
}

/// Waits until the server's count of connections, switched connections and WebSockets over HTTP/2 is `counts`.
fn counts_become(shared: &crate::Shared, counts: (usize, usize, usize)) {
    let since = Instant::now();
    loop {
        let state = shared.state();
        let now = (state.open, state.switched, state.tunnels);
        drop(state);
        if now == counts {
            return;
        }
        assert!(since.elapsed() < LONG, "{now:?}, and not {counts:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_server_counts_a_websocket_of_http2_among_the_switched_and_its_connection_among_those_for_requests() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = Server::new(listener).unwrap();
    let shared = Arc::clone(&server.shared);
    let seen = Arc::new(Seen::default());
    let routes = router(&seen);
    std::thread::spawn(move || server.serve(routes));
    let mut wire = Wire::open(address);
    open(&mut wire, 1, "/echo");
    open(&mut wire, 3, "/echo");
    // Two places are taken, and the connection is still one of those that serve requests (not a switched one).
    counts_become(&shared, (1, 0, 2));
    // One ends, and its place is back while the connection goes on.
    wire.client.frame(Frame::Data { stream: 1, end_stream: true, data: Vec::new() });
    wire.send();
    counts_become(&shared, (1, 0, 1));
    // The places are the ones of the switched connections: with all but two of those taken (as if by HTTP/1.1
    // connections), there is one more for a WebSocket here, and none after it, over HTTP/2 or HTTP/1.1.
    shared.state().switched = MAX_UPGRADED - 2;
    open(&mut wire, 5, "/echo");
    connect(&mut wire, 7, "/echo");
    assert_eq!(head(&mut wire, 7).0, 503);
    let mut old = TcpStream::connect(address).unwrap();
    old.set_read_timeout(Some(LONG)).unwrap();
    old.write_all(b"GET /echo HTTP/1.1\r\nHost: h\r\n\r\n").unwrap();
    let mut answer = [0u8; 12];
    old.read_exact(&mut answer).unwrap();
    assert_eq!(&answer, b"HTTP/1.1 503");
    drop(old);
    shared.state().switched = 0;
    // Over HTTP/1.1 the same route switches its connection, which then is no longer one for requests.
    let mut old = TcpStream::connect(address).unwrap();
    old.set_read_timeout(Some(LONG)).unwrap();
    old.write_all(b"GET /echo HTTP/1.1\r\nHost: h\r\n\r\n").unwrap();
    old.read_exact(&mut answer).unwrap();
    assert_eq!(&answer, b"HTTP/1.1 101");
    counts_become(&shared, (2, 1, 2));
    // Both connections end: nothing is left of either.
    drop(old);
    drop(wire);
    counts_become(&shared, (0, 0, 0));
}

// ---------------------------------------------------------------------------
// The queues by themselves.
// ---------------------------------------------------------------------------

/// A pipe whose handler is `then`, with `early` and a write timeout.
fn piped(then: impl FnOnce(Box<dyn http::response::Wire>, Vec<u8>) + Send + 'static, wait: Duration) -> Arc<Pipe> {
    let pipe = Arc::new(Pipe::default());
    tunnel::start(&pipe, Box::new(then), b"early".to_vec(), wait).unwrap();
    pipe
}

#[test]
fn every_byte_that_is_pushed_is_counted_once_whatever_becomes_of_it() {
    // Read by the handler: counted when read, not before.
    let (says, read) = channel();
    let (go, stay) = channel::<()>();
    let pipe = piped(
        move |mut wire, early| {
            let mut buf = [0u8; 4];
            let n = wire.read(&mut buf).unwrap();
            says.send((early, buf[..n].to_vec())).unwrap();
            let _ = wire.read(&mut [0u8; 1]);
            // It keeps its side of the stream, with three bytes unread.
            let _ = stay.recv_timeout(LONG);
        },
        LONG,
    );
    assert_eq!(pipe.taken(), 0);
    pipe.push(b"abcdefgh", false);
    assert_eq!(read.recv_timeout(LONG).unwrap(), (b"early".to_vec(), b"abcd".to_vec()));
    let since = Instant::now();
    let mut taken = pipe.taken();
    while taken < 5 {
        assert!(since.elapsed() < LONG);
        std::thread::sleep(Duration::from_millis(1));
        taken += pipe.taken();
    }
    // (four by the first read, one by the second)
    assert_eq!((taken, pipe.taken()), (5, 0));
    // Cut with three bytes in the queue: they are counted, and so is what comes later.
    pipe.cut();
    assert_eq!(pipe.taken(), 3);
    pipe.push(b"late", true);
    assert_eq!(pipe.taken(), 4);
    go.send(()).unwrap();
    pipe.wait();
    assert_eq!(pipe.taken(), 0);
    assert_eq!(pipe.finished(), Some(false));
    // A handler that returns with bytes unread, and bytes that come after it has: all counted.
    let pipe = piped(|_, _| {}, LONG);
    pipe.wait();
    pipe.push(b"nobody", false);
    assert_eq!(pipe.taken(), 6);
    let (says, dropped) = channel();
    let pipe = piped(
        move |wire, _| {
            let _ = dropped.recv_timeout(LONG);
            drop(wire);
        },
        LONG,
    );
    pipe.push(b"unread", false);
    assert_eq!(pipe.taken(), 0);
    says.send(()).unwrap();
    pipe.wait();
    assert_eq!(pipe.taken(), 6);
}

#[test]
fn a_handler_that_panics_has_its_stream_reset_and_its_bytes_released() {
    // With bytes unread: the stream is reset, the connection goes on, and the place and the bytes are given back.
    let served = serve_one(SHORT, 1);
    let mut wire = Wire::open(served.address);
    open(&mut wire, 1, "/panic");
    wire.client.frame(data(1, &[7; 4000]));
    wire.send();
    let frames = until(&mut wire, |f| matches!(f, Frame::RstStream { .. }));
    assert_eq!(frames.last(), Some(&reset(1, ErrorCode::INTERNAL_ERROR)));
    get_is_answered(&mut wire, 3);
    places_are_free(&served);
    every_stream_is_free(&mut wire, 5);
    drop(wire);
    served.is_over(0);
    // The queue by itself: a panic is seen as one.
    let pipe = piped(|_, _| panic!("a handler's bug"), LONG);
    pipe.wait();
    assert_eq!(pipe.finished(), Some(true));
}

#[test]
fn a_handler_waits_for_room_and_for_bytes_and_the_connection_never_does() {
    const ROUNDS: usize = 20;
    let wait = Duration::from_millis(150);
    let (says, said) = channel();
    let pipe = piped(
        move |mut wire, _| {
            // More than the room: the write takes what fits, and the next one waits its timeout out.
            let began = Instant::now();
            let first = wire.write(&vec![1u8; OUT_ROOM + 10]).unwrap();
            let second = wire.write(&[2u8; 10]).map_err(|e| e.kind());
            says.send((first, second, began.elapsed())).unwrap();
            // Room is made: the write goes through. It needs all the room many times, so that it surely waits for
            // some of it, and has to be told, however the two threads run.
            wire.set_write_timeout(Some(LONG)).unwrap();
            wire.write_all(&vec![3u8; ROUNDS * OUT_ROOM]).unwrap();
            // A read with a timeout, with nothing to read.
            wire.set_read_timeout(Some(wait)).unwrap();
            let began = Instant::now();
            let nothing = wire.read(&mut [0u8; 8]).map_err(|e| e.kind());
            says.send((0, nothing, began.elapsed())).unwrap();
            // Bytes come: they are read and sent back.
            wire.set_read_timeout(None).unwrap();
            let mut rest = [0u8; 8];
            wire.read_exact(&mut rest).unwrap();
            wire.write_all(&rest).unwrap();
            // Cut while it waits in a read that has no timeout.
            let cut = wire.read(&mut [0u8; 8]).map_err(|e| e.kind());
            says.send((1, cut, Duration::ZERO)).unwrap();
            says.send((2, wire.write(b"x").map_err(|e| e.kind()), Duration::ZERO)).unwrap();
        },
        wait,
    );
    let (first, second, took) = said.recv_timeout(LONG).unwrap();
    assert_eq!((first, second), (OUT_ROOM, Err(ErrorKind::TimedOut)));
    assert!(took >= wait, "{took:?}");
    // The connection's side: `send` hands over what there is and takes away what went, at once, whatever the handler does.
    assert_eq!(pipe.send(|bytes| Ok::<usize, ()>(bytes.len().min(100))), Ok((100, OUT_ROOM - 100)));
    assert_eq!(pipe.send(|_| Err::<usize, u8>(9)), Err(9));
    let mut all = 100;
    let since = Instant::now();
    while all < (1 + ROUNDS) * OUT_ROOM {
        assert!(since.elapsed() < LONG);
        // (Time for the handler to fill the queue and to wait.)
        std::thread::sleep(Duration::from_millis(1));
        all += pipe.send(|bytes| Ok::<usize, ()>(bytes.len())).unwrap().0;
    }
    assert_eq!(all, (1 + ROUNDS) * OUT_ROOM);
    let (_, nothing, took) = said.recv_timeout(LONG).unwrap();
    assert_eq!(nothing, Err(ErrorKind::TimedOut));
    assert!(took >= wait, "{took:?}");
    pipe.push(b"the last", false);
    let since = Instant::now();
    let mut back = Vec::new();
    while back.len() < 8 {
        assert!(since.elapsed() < LONG);
        pipe.send(|bytes| { back.extend_from_slice(bytes); Ok::<usize, ()>(bytes.len()) }).unwrap();
    }
    assert_eq!(back, b"the last");
    assert!(said.recv_timeout(Duration::from_millis(100)).is_err());
    pipe.cut();
    assert_eq!(said.recv_timeout(LONG).unwrap().1, Err(ErrorKind::ConnectionReset));
    assert_eq!(said.recv_timeout(LONG).unwrap().1, Err(ErrorKind::BrokenPipe));
    pipe.wait();
    // After the client's end a read gives what is left and then 0, and a write still works.
    let pipe = piped(
        |mut wire, _| {
            let mut rest = Vec::new();
            wire.set_read_timeout(Some(LONG)).unwrap();
            wire.read_to_end(&mut rest).unwrap();
            assert_eq!(wire.read(&mut [0u8; 1]).unwrap(), 0);
            wire.write_all(&rest).unwrap();
        },
        wait,
    );
    pipe.push(b"abc", false);
    pipe.push(b"def", true);
    pipe.wait();
    assert_eq!(pipe.finished(), Some(false));
    let mut back = Vec::new();
    pipe.send(|bytes| { back.extend_from_slice(bytes); Ok::<usize, ()>(bytes.len()) }).unwrap();
    assert_eq!((back, pipe.taken()), (b"abcdef".to_vec(), 6));
}
