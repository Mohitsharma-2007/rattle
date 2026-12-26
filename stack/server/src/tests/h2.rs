//! HTTP/2 with prior knowledge on the same port: the client's bytes (preface,
//! SETTINGS, HEADERS, DATA) go in, and the frames that come back are read
//! with a client's HPACK decoder. Most cases run over an in-memory stream;
//! flow control and the shared port run over real loopback sockets.

use super::{start, Pipe, Signals};
use crate::{handle, run, Call, Handler, Life, MAX_BODY, MAX_STREAMS};
use http::response::Response;
use http::router::Router;
use http2::frame::{self, setting, ErrorCode, Frame};
use http2::hpack::{Decoder, Encoder, Header};
use crate::Transport;
use std::io::{Cursor, Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(super) const LONG: Duration = Duration::from_secs(30);

fn pieces(parts: Vec<std::io::Result<Vec<u8>>>) -> impl Iterator<Item = std::io::Result<Vec<u8>>> + Send + 'static {
    parts.into_iter()
}

fn router(calls: Arc<AtomicUsize>) -> Router<Handler> {
    let counted = Arc::clone(&calls);
    let who = |call: &Call| {
        let r = call.request;
        let text = format!(
            "{} {} query={:?} host={:?} cookie={:?} version={:?} peer={}",
            r.method,
            r.path,
            r.query,
            r.header("host"),
            r.header("cookie"),
            r.version,
            call.peer.is_some()
        );
        Response::text(200, &text)
    };
    let fail = || std::io::Error::other("a piece failed");
    Router::new()
        .route("POST", "/echo/:name", Box::new(move |call: &Call| {
            counted.fetch_add(1, Ordering::SeqCst);
            Response::text(200, &format!("{} {}", call.param("name").unwrap(), String::from_utf8_lossy(call.body)))
        }) as Handler)
        .route("POST", "/ignore", Box::new({
            let calls = Arc::clone(&calls);
            move |_: &Call| {
                calls.fetch_add(1, Ordering::SeqCst);
                Response::text(200, "ignored")
            }
        }) as Handler)
        .route("GET", "/hi", Box::new({
            let calls = Arc::clone(&calls);
            move |_: &Call| {
                calls.fetch_add(1, Ordering::SeqCst);
                Response::text(200, "hi")
            }
        }) as Handler)
        .route("GET", "/who", Box::new(who) as Handler)
        .route("GET", "/boom", Box::new(|_: &Call| -> Response { panic!("handler bug") }) as Handler)
        .route("GET", "/nocontent", Box::new(|_: &Call| Response::text(204, "x")) as Handler)
        .route("GET", "/unchanged", Box::new(|_: &Call| Response::text(304, "x")) as Handler)
        .route("GET", "/plain", Box::new(|_: &Call| {
            Response::text(200, "plain")
                .header("Connection", "close")
                .unwrap()
                .header("Keep-Alive", "timeout=5")
                .unwrap()
                .header("X-Mixed", "Case")
                .unwrap()
                .header("Set-Cookie", "a=b")
                .unwrap()
        }) as Handler)
        .route("GET", "/big", Box::new(|_: &Call| Response::text(200, &"x".repeat(200_000))) as Handler)
        .route("GET", "/sized", Box::new(|_: &Call| {
            Response::streaming_sized(200, 6, pieces(vec![Ok(b"ab".to_vec()), Ok(Vec::new()), Ok(b"cd".to_vec()), Ok(b"ef".to_vec())]))
        }) as Handler)
        .route("GET", "/chunks", Box::new(|_: &Call| Response::streaming(200, pieces(vec![Ok(b"ab".to_vec()), Ok(b"cd".to_vec())]))) as Handler)
        .route("GET", "/cut", Box::new(move |_: &Call| Response::streaming(200, pieces(vec![Ok(b"ab".to_vec()), Err(fail())]))) as Handler)
        .route("GET", "/short", Box::new(|_: &Call| Response::streaming_sized(200, 10, pieces(vec![Ok(b"abcd".to_vec())]))) as Handler)
        .route("GET", "/long", Box::new(|_: &Call| Response::streaming_sized(200, 2, pieces(vec![Ok(b"abcd".to_vec())]))) as Handler)
        .route("GET", "/firstfail", Box::new(move |_: &Call| Response::streaming(200, pieces(vec![Err(fail())]))) as Handler)
        .route("GET", "/up", Box::new(|_: &Call| Response::new(101).header("Upgrade", "x").unwrap().switching(|_, _| {})) as Handler)
        .route("GET", "/bigstream", Box::new(|_: &Call| {
            Response::streaming_sized(200, 300_000, pieces(vec![Ok(vec![b'y'; 100_000]), Ok(vec![b'y'; 100_000]), Ok(vec![b'y'; 100_000])]))
        }) as Handler)
}

/// What the client sends: the preface, its SETTINGS, then whatever frames
/// the test adds.
pub(super) struct Client {
    enc: Encoder,
    pub(super) sent: Vec<u8>,
}

impl Client {
    pub(super) fn new() -> Client {
        let mut client = Client { enc: Encoder::new(true), sent: frame::PREFACE.to_vec() };
        client.frame(Frame::Settings { ack: false, params: vec![] });
        client
    }

    pub(super) fn frame(&mut self, f: Frame) -> &mut Client {
        frame::encode(&f, &mut self.sent);
        self
    }

    pub(super) fn headers(&mut self, stream: u32, fields: &[(&str, &str)], end_stream: bool) -> &mut Client {
        let list: Vec<Header> = fields.iter().map(|(n, v)| Header::new(n.as_bytes(), v.as_bytes())).collect();
        let mut block = Vec::new();
        self.enc.encode(&list, &mut block);
        self.frame(Frame::Headers { stream, end_stream, end_headers: true, priority: None, block })
    }

    /// A request with no body.
    pub(super) fn get(&mut self, stream: u32, path: &str) -> &mut Client {
        self.headers(stream, &[(":method", "GET"), (":scheme", "http"), (":path", path), (":authority", "a")], true)
    }

    /// The head of a request whose body follows.
    pub(super) fn post(&mut self, stream: u32, path: &str, extra: &[(&str, &str)]) -> &mut Client {
        let mut fields = vec![(":method", "POST"), (":scheme", "http"), (":path", path), (":authority", "a")];
        fields.extend_from_slice(extra);
        self.headers(stream, &fields, false)
    }

    pub(super) fn data(&mut self, stream: u32, data: &[u8], end_stream: bool) -> &mut Client {
        self.frame(Frame::Data { stream, end_stream, data: data.to_vec() })
    }

    /// What the server answers when `sent` reaches it `step` bytes at a time.
    fn run(&self, router: &Router<Handler>, step: usize) -> Out {
        let mut pipe = Pipe { step, input: Cursor::new(self.sent.clone()), output: Vec::new() };
        handle(&mut pipe, router).unwrap();
        Out::new(&pipe.output)
    }

    /// Answered over bytes a few at a time and over all at once: the same.
    fn answer(&self, router: &Router<Handler>) -> Out {
        let slow = self.run(router, 7);
        let fast = self.run(router, usize::MAX);
        // The frames may come in another order, and the windows be given back in other pieces.
        assert_eq!(format!("{:?}", slow.replies), format!("{:?}", fast.replies));
        assert_eq!(slow.goaway, fast.goaway);
        fast
    }
}

/// What came back on one stream.
#[derive(Debug, Default)]
struct Reply {
    status: u16,
    fields: Vec<(String, String)>,
    body: Vec<u8>,
    ended: bool,
    reset: Option<ErrorCode>,
}

impl Reply {
    fn text(&self) -> String {
        String::from_utf8(self.body.clone()).unwrap()
    }

    fn field(&self, name: &str) -> Option<&str> {
        self.fields.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

struct Out {
    frames: Vec<Frame>,
    replies: Vec<(u32, Reply)>,
    goaway: Option<(u32, ErrorCode)>,
}

impl Out {
    fn new(bytes: &[u8]) -> Out {
        let mut frames = Vec::new();
        let mut at = 0;
        while at < bytes.len() {
            let (f, used) = frame::decode(&bytes[at..], frame::LARGEST_MAX_FRAME_SIZE).unwrap().unwrap();
            frames.push(f);
            at += used;
        }
        let mut dec = Decoder::new(4096, 1 << 20);
        let mut out = Out { frames: frames.clone(), replies: Vec::new(), goaway: None };
        for f in frames {
            match f {
                Frame::Headers { stream, end_stream, end_headers, block, .. } => {
                    assert!(end_headers, "the tests keep heads short");
                    let list = dec.decode(&block).unwrap();
                    let reply = out.reply(stream);
                    for h in list {
                        let (name, value) = (String::from_utf8(h.name).unwrap(), String::from_utf8(h.value).unwrap());
                        if name == ":status" {
                            reply.status = value.parse().unwrap();
                        } else {
                            reply.fields.push((name, value));
                        }
                    }
                    reply.ended |= end_stream;
                }
                Frame::Data { stream, end_stream, data } => {
                    let reply = out.reply(stream);
                    reply.body.extend(data);
                    reply.ended |= end_stream;
                }
                Frame::RstStream { stream, code } => {
                    out.reply(stream).reset.get_or_insert(code);
                }
                Frame::GoAway { last_stream, code, .. } => out.goaway = Some((last_stream, code)),
                _ => {}
            }
        }
        out
    }

    fn reply(&mut self, stream: u32) -> &mut Reply {
        if !self.replies.iter().any(|(id, _)| *id == stream) {
            self.replies.push((stream, Reply::default()));
        }
        &mut self.replies.iter_mut().find(|(id, _)| *id == stream).unwrap().1
    }

    fn on(&self, stream: u32) -> &Reply {
        &self.replies.iter().find(|(id, _)| *id == stream).unwrap_or_else(|| panic!("no frame on stream {stream}: {:?}", self.frames)).1
    }

    fn has(&self, stream: u32) -> bool {
        self.replies.iter().any(|(id, _)| *id == stream)
    }

    /// The streams in the order that their answers began.
    fn order(&self) -> Vec<u32> {
        self.replies.iter().map(|(id, _)| *id).collect()
    }
}

fn counted() -> (Arc<AtomicUsize>, Router<Handler>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let router = router(Arc::clone(&calls));
    (calls, router)
}

#[test]
fn a_read_that_a_signal_interrupts_is_made_again_in_http2() {
    let (_, router) = counted();
    let mut client = Client::new();
    client.get(1, "/hi").post(3, "/echo/n", &[]).data(3, b"hel", false).data(3, b"lo", true);
    let expected = client.answer(&router);
    assert_eq!((expected.on(1).text(), expected.on(3).text()), ("hi".into(), "n hello".into()));
    for step in [7, usize::MAX] {
        let mut stream = Signals::new(&client.sent, step, true);
        handle(&mut stream, &router).unwrap();
        assert_eq!(format!("{:?}", Out::new(&stream.pipe.output).replies), format!("{:?}", expected.replies), "{step}");
    }
}

#[test]
fn a_get_gets_its_response_over_http2() {
    let (_, router) = counted();
    let out = Client::new().get(1, "/hi").answer(&router);
    // The server's own SETTINGS lead, with its limits, then its answer to the client's.
    let Frame::Settings { ack: false, params } = &out.frames[0] else { panic!("{:?}", out.frames) };
    assert!(params.contains(&(setting::MAX_CONCURRENT_STREAMS, MAX_STREAMS)));
    assert!(out.frames.contains(&Frame::Settings { ack: true, params: vec![] }));
    let reply = out.on(1);
    assert_eq!(reply.status, 200);
    assert_eq!(reply.field("content-type"), Some("text/plain; charset=utf-8"));
    assert_eq!(reply.field("content-length"), Some("2"));
    assert_eq!(reply.text(), "hi");
    assert!(reply.ended && reply.reset.is_none());
    // Nothing is left to say when the client has gone.
    assert_eq!(out.goaway, None);
}

#[test]
fn a_request_with_a_body_reaches_its_handler_whole() {
    let (calls, router) = counted();
    let out = Client::new()
        .post(1, "/echo/a%20b", &[("content-length", "5")])
        .data(1, b"hel", false)
        .data(1, b"lo", true)
        .answer(&router);
    assert_eq!(out.on(1).status, 200);
    assert_eq!(out.on(1).text(), "a b hello");
    // Once for each way of reading it.
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    // The body's bytes are handed back, so that the client may send more.
    assert!(out.frames.iter().all(|f| !matches!(f, Frame::GoAway { .. })));
}

#[test]
fn a_handler_sees_the_same_request_as_over_http_1() {
    let (_, router) = counted();
    let mut client = Client::new();
    client.headers(
        1,
        &[
            (":method", "GET"),
            (":scheme", "http"),
            (":path", "/who?a=b&c"),
            (":authority", "example.com:8080"),
            ("cookie", "a=1"),
            ("cookie", "b=2"),
            ("accept", "*/*"),
        ],
        true,
    );
    let out = client.answer(&router);
    assert_eq!(
        out.on(1).text(),
        "GET /who query=Some(\"a=b&c\") host=Some(\"example.com:8080\") cookie=Some(\"a=1; b=2\") version=(1, 1) peer=false"
    );
    // A `host` field alone, as an HTTP/1.1 client would send, is the same.
    let mut client = Client::new();
    client.headers(1, &[(":method", "GET"), (":scheme", "http"), (":path", "/who"), ("host", "h.example")], true);
    assert!(client.answer(&router).on(1).text().contains("host=Some(\"h.example\")"));
}

#[test]
fn two_streams_on_one_connection_are_answered_in_the_order_they_complete() {
    let (calls, router) = counted();
    let out = Client::new().get(1, "/hi").post(3, "/echo/x", &[]).data(3, b"three", true).answer(&router);
    assert_eq!(out.order(), vec![1, 3]);
    assert_eq!(out.on(1).text(), "hi");
    assert_eq!(out.on(3).text(), "x three");
    assert_eq!(calls.load(Ordering::SeqCst), 4);
    // Stream 1 is begun first and ends last: stream 3 is answered while it waits.
    let out = Client::new().post(1, "/echo/y", &[]).get(3, "/hi").data(1, b"one", true).answer(&router);
    assert_eq!(out.order(), vec![3, 1]);
    assert_eq!(out.on(1).text(), "y one");
    assert_eq!(out.on(3).text(), "hi");
}

#[test]
fn streams_past_the_limit_are_refused() {
    let (_, router) = counted();
    let mut client = Client::new();
    for i in 0..=MAX_STREAMS {
        client.post(2 * i + 1, "/echo/z", &[]);
    }
    let out = client.run(&router, usize::MAX);
    let refused = 2 * MAX_STREAMS + 1;
    assert_eq!(out.on(refused).reset, Some(ErrorCode::REFUSED_STREAM));
    assert_eq!(out.goaway, None);
    assert!((0..MAX_STREAMS).all(|i| !out.has(2 * i + 1)));
}

/// Each case is a header list that RFC 9113 sections 8.2 and 8.3 call
/// malformed, with one thing wrong: all have a host unless the case is about it.
fn malformed() -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
    let ok = [(":method", "GET"), (":scheme", "http"), (":path", "/hi"), (":authority", "a")];
    let with = |extra: &[(&'static str, &'static str)]| {
        let mut list = ok.to_vec();
        list.extend_from_slice(extra);
        list
    };
    let without = |name: &str| ok.iter().copied().filter(|(n, _)| *n != name).collect::<Vec<_>>();
    vec![
        ("an upper-case name", with(&[("X-Up", "1")])),
        ("connection", with(&[("connection", "close")])),
        ("keep-alive", with(&[("keep-alive", "5")])),
        ("proxy-connection", with(&[("proxy-connection", "x")])),
        ("transfer-encoding", with(&[("transfer-encoding", "chunked")])),
        ("upgrade", with(&[("upgrade", "h2c")])),
        ("te other than trailers", with(&[("te", "gzip")])),
        ("a pseudo-field after a regular one", vec![(":method", "GET"), (":scheme", "http"), (":authority", "a"), ("x", "1"), (":path", "/hi")]),
        ("a pseudo-field twice", {
            let mut l = ok.to_vec();
            l.push((":path", "/hi"));
            l
        }),
        ("an unknown pseudo-field", {
            let mut l = ok.to_vec();
            l.insert(1, (":foo", "x"));
            l
        }),
        ("a response pseudo-field", {
            let mut l = ok.to_vec();
            l.insert(1, (":status", "200"));
            l
        }),
        ("no :method", without(":method")),
        ("no :scheme", without(":scheme")),
        ("no :path", without(":path")),
        ("a :path that is not absolute", vec![(":method", "GET"), (":scheme", "http"), (":path", "hi"), (":authority", "a")]),
        ("a :path with a blank", vec![(":method", "GET"), (":scheme", "http"), (":path", "/a b"), (":authority", "a")]),
        ("a method that is not a token", vec![(":method", "GE T"), (":scheme", "http"), (":path", "/hi"), (":authority", "a")]),
        ("an empty name", with(&[("", "x")])),
        ("a name with a space", with(&[("a b", "x")])),
        ("a value that ends in a blank", with(&[("x", "a ")])),
        ("a value that starts with a tab", with(&[("x", "\ta")])),
        ("a value with a line feed", with(&[("x", "a\nb")])),
        ("a value with a NUL", with(&[("x", "a\0b")])),
        ("a host that differs from :authority", with(&[("host", "b")])),
        ("two hosts", vec![(":method", "GET"), (":scheme", "http"), (":path", "/hi"), ("host", "a"), ("host", "a")]),
        ("an :authority with a user", vec![(":method", "GET"), (":scheme", "http"), (":path", "/hi"), (":authority", "u@a")]),
        ("a content-length that is not a number", with(&[("content-length", "x")])),
        ("an empty content-length", with(&[("content-length", "")])),
        ("two content-lengths that differ", with(&[("content-length", "0"), ("content-length", "1")])),
        ("a content-length that the body does not fill", with(&[("content-length", "3")])),
        // CONNECT has an :authority and no :scheme or :path (section 8.5).
        ("a CONNECT with :scheme", vec![(":method", "CONNECT"), (":scheme", "http"), (":authority", "a:1")]),
        ("a CONNECT with :path", vec![(":method", "CONNECT"), (":authority", "a:1"), (":path", "/hi")]),
        ("a CONNECT with no :authority", vec![(":method", "CONNECT")]),
        ("a CONNECT with no :authority but a host", vec![(":method", "CONNECT"), ("host", "a:1")]),
        ("a CONNECT whose :authority is not a host", vec![(":method", "CONNECT"), (":authority", "u@a:1")]),
    ]
}

#[test]
fn malformed_requests_are_reset_and_never_reach_a_handler() {
    let (calls, router) = counted();
    for (what, fields) in malformed() {
        let out = Client::new().headers(1, &fields, true).get(3, "/hi").answer(&router);
        assert_eq!(out.on(1).reset, Some(ErrorCode::PROTOCOL_ERROR), "{what}: {:?}", out.frames);
        assert_eq!(out.on(1).status, 0, "{what}");
        // The connection goes on.
        assert_eq!(out.on(3).text(), "hi", "{what}");
        assert_eq!(out.goaway, None, "{what}");
    }
    // Only the good request of each case ran, twice each.
    assert_eq!(calls.load(Ordering::SeqCst), malformed().len() * 2);
}

#[test]
fn a_body_that_is_not_as_long_as_content_length_says_is_reset() {
    let (calls, router) = counted();
    // Shorter, at the end of the stream; longer, as soon as it passes.
    let out = Client::new().post(1, "/echo/x", &[("content-length", "5")]).data(1, b"abc", true).answer(&router);
    assert_eq!(out.on(1).reset, Some(ErrorCode::PROTOCOL_ERROR));
    let out = Client::new().post(1, "/echo/x", &[("content-length", "2")]).data(1, b"abc", false).answer(&router);
    assert_eq!(out.on(1).reset, Some(ErrorCode::PROTOCOL_ERROR));
    // The trailers end a request, too.
    let out = Client::new()
        .post(1, "/echo/x", &[("content-length", "5")])
        .data(1, b"abc", false)
        .headers(1, &[("x-trailer", "1")], true)
        .answer(&router);
    assert_eq!(out.on(1).reset, Some(ErrorCode::PROTOCOL_ERROR));
    // Two lengths that differ are refused even when the body fits the last one.
    let out = Client::new().post(1, "/echo/x", &[("content-length", "4"), ("content-length", "3")]).data(1, b"abc", true).answer(&router);
    assert_eq!(out.on(1).reset, Some(ErrorCode::PROTOCOL_ERROR));
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    let out = Client::new().post(1, "/echo/x", &[("content-length", "3")]).data(1, b"abc", false).headers(1, &[("x-trailer", "1")], true).answer(&router);
    assert_eq!(out.on(1).text(), "x abc");
}

#[test]
fn a_body_over_the_limit_is_answered_413_and_the_rest_of_the_request_is_stopped() {
    let (calls, router) = counted();
    // Promised, before any of it comes.
    let length = (MAX_BODY + 1).to_string();
    let out = Client::new().post(1, "/ignore", &[("content-length", &length)]).run(&router, usize::MAX);
    assert_eq!(out.on(1).status, 413);
    assert!(out.on(1).ended);
    assert_eq!(out.on(1).reset, Some(ErrorCode::NO_ERROR));
    // Not promised: the 413 comes as the body passes the limit.
    let mut client = Client::new();
    client.post(1, "/ignore", &[]);
    for _ in 0..=MAX_BODY / 16_384 {
        client.data(1, &[b'x'; 16_384], false);
    }
    let out = client.run(&router, usize::MAX);
    assert_eq!(out.on(1).status, 413, "{:?}", out.replies);
    assert_eq!(out.on(1).reset, Some(ErrorCode::NO_ERROR));
    assert_eq!(out.goaway, None);
    // A request that has ended gets its 413 with no reset after it.
    let out = Client::new().headers(1, &[(":method", "POST"), (":scheme", "http"), (":path", "/ignore"), (":authority", "a"), ("content-length", &length)], true).run(&router, usize::MAX);
    assert_eq!(out.on(1).status, 413);
    assert_eq!(out.on(1).reset, None);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    // A body of just the limit is taken.
    let mut client = Client::new();
    client.post(1, "/ignore", &[]);
    for _ in 0..MAX_BODY / 16_384 {
        client.data(1, &[b'x'; 16_384], false);
    }
    client.data(1, b"", true);
    assert_eq!(client.run(&router, usize::MAX).on(1).status, 200);
}

#[test]
fn a_request_with_too_many_fields_is_answered_431_and_connect_501() {
    let (_, router) = counted();
    let names: Vec<String> = (0..120).map(|i| format!("x-{i}")).collect();
    let mut fields = vec![(":method", "GET"), (":scheme", "http"), (":path", "/hi"), (":authority", "a")];
    fields.extend(names.iter().map(|n| (n.as_str(), "v")));
    let out = Client::new().headers(1, &fields, true).answer(&router);
    assert_eq!(out.on(1).status, 431);
    let out = Client::new().headers(1, &[(":method", "CONNECT"), (":authority", "a:1")], true).answer(&router);
    assert_eq!(out.on(1).status, 501);
}

#[test]
fn an_early_answer_to_head_has_no_body() {
    let (calls, router) = counted();
    let names: Vec<String> = (0..120).map(|i| format!("x-{i}")).collect();
    let length = (MAX_BODY + 1).to_string();
    for method in ["GET", "HEAD"] {
        let fields = [(":method", method), (":scheme", "http"), (":path", "/hi"), (":authority", "a")];
        let mut many = fields.to_vec();
        many.extend(names.iter().map(|n| (n.as_str(), "v")));
        let mut client = Client::new();
        client.headers(1, &many, true);
        client.headers(3, &[&fields[..], &[("content-length", &length)]].concat(), false);
        // Not promised: the answer comes as the body passes the limit.
        client.headers(5, &fields, false);
        for _ in 0..=MAX_BODY / 16_384 {
            client.data(5, &[b'x'; 16_384], false);
        }
        let out = client.run(&router, usize::MAX);
        for (stream, status, text) in [(1, 431, "too many header fields"), (3, 413, "body too large"), (5, 413, "body too large")] {
            let reply = out.on(stream);
            assert_eq!((reply.status, reply.ended), (status, true), "{method} {stream}");
            assert_eq!(reply.text(), if method == "HEAD" { "" } else { text }, "{method} {stream}");
            // The fields are the same for both.
            assert_eq!(reply.field("content-length"), Some(text.len().to_string().as_str()), "{method} {stream}");
        }
    }
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[test]
fn a_client_that_breaks_the_protocol_gets_goaway_and_nothing_more() {
    let (calls, router) = counted();
    // DATA on stream 0, and a request after it that is not answered.
    let out = Client::new().data(0, b"x", false).get(1, "/hi").answer(&router);
    assert_eq!(out.goaway, Some((0, ErrorCode::PROTOCOL_ERROR)));
    assert!(!out.has(1));
    // A first frame that is not SETTINGS.
    let mut bytes = frame::PREFACE.to_vec();
    frame::encode(&Frame::Ping { ack: false, data: [0; 8] }, &mut bytes);
    let mut pipe = Pipe { step: usize::MAX, input: Cursor::new(bytes), output: Vec::new() };
    handle(&mut pipe, &router).unwrap();
    assert_eq!(Out::new(&pipe.output).goaway, Some((0, ErrorCode::PROTOCOL_ERROR)));
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[test]
fn only_the_whole_preface_makes_it_http2() {
    let (_, router) = counted();
    let mut pipe = Pipe { step: usize::MAX, input: Cursor::new(b"PRI * HTTP/2.0\r\n\r\nXX".to_vec()), output: Vec::new() };
    handle(&mut pipe, &router).unwrap();
    assert!(String::from_utf8(pipe.output).unwrap().starts_with("HTTP/1.1 400 "));
    // A prefix of it that ends, even one byte short, is an HTTP/1.1 request that ended early.
    for length in [16, frame::PREFACE.len() - 1] {
        let mut pipe = Pipe { step: 1, input: Cursor::new(frame::PREFACE[..length].to_vec()), output: Vec::new() };
        handle(&mut pipe, &router).unwrap();
        assert!(String::from_utf8(pipe.output).unwrap().starts_with("HTTP/1.1 400 "), "{length}");
    }
    // And an HTTP/1.1 request on the same stream, a byte at a time, is as it was.
    let mut pipe = Pipe { step: 1, input: Cursor::new(b"GET /hi HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n".to_vec()), output: Vec::new() };
    handle(&mut pipe, &router).unwrap();
    assert!(String::from_utf8(pipe.output).unwrap().ends_with("hi"));
}

#[test]
fn the_server_answers_errors_as_over_http_1() {
    let (calls, router) = counted();
    let mut client = Client::new();
    client.get(1, "/nope").get(3, "/echo/x").get(5, "/boom").get(7, "/hi");
    client.headers(9, &[(":method", "HEAD"), (":scheme", "http"), (":path", "/hi"), (":authority", "a")], true);
    client.get(11, "/nocontent").get(13, "/unchanged");
    let out = client.answer(&router);
    assert_eq!(out.on(1).status, 404);
    assert_eq!(out.on(3).status, 405);
    assert_eq!(out.on(3).field("allow"), Some("POST"));
    // The panic is a 500 on its stream, and the connection goes on.
    assert_eq!(out.on(5).status, 500);
    assert_eq!(out.on(7).text(), "hi");
    // HEAD: the head a GET would have, no body.
    assert_eq!(out.on(9).status, 200);
    assert_eq!(out.on(9).field("content-length"), Some("2"));
    assert!(out.on(9).ended && out.on(9).body.is_empty());
    // 204 and 304 have no body and no length.
    for id in [11, 13] {
        assert!(out.on(id).ended && out.on(id).body.is_empty(), "{id}");
        assert_eq!(out.on(id).field("content-length"), None);
    }
    assert_eq!(calls.load(Ordering::SeqCst), 2 * 2);
}

#[test]
fn connection_fields_stay_out_of_a_response_and_names_are_lower_case() {
    let (_, router) = counted();
    let out = Client::new().get(1, "/plain").answer(&router);
    let reply = out.on(1);
    assert_eq!(reply.text(), "plain");
    for name in ["connection", "keep-alive", "transfer-encoding", "upgrade"] {
        assert_eq!(reply.field(name), None, "{name}");
    }
    assert_eq!(reply.field("x-mixed"), Some("Case"));
    assert_eq!(reply.field("set-cookie"), Some("a=b"));
    assert_eq!(reply.field("content-length"), Some("5"));
    assert!(reply.fields.iter().all(|(n, _)| *n == n.to_ascii_lowercase()));
}

#[test]
fn a_streamed_body_is_sent_as_it_comes_and_a_failing_one_is_cut() {
    let (_, router) = counted();
    let mut client = Client::new();
    for (i, path) in ["/sized", "/chunks", "/cut", "/short", "/long", "/firstfail", "/up", "/hi"].iter().enumerate() {
        client.get(2 * i as u32 + 1, path);
    }
    let out = client.answer(&router);
    let sized = out.on(1);
    assert_eq!((sized.status, sized.text().as_str(), sized.ended, sized.field("content-length")), (200, "abcdef", true, Some("6")));
    let chunks = out.on(3);
    assert_eq!((chunks.text().as_str(), chunks.ended, chunks.field("content-length")), ("abcd", true, None));
    // A piece that fails: what came is kept, no END_STREAM, a reset.
    let cut = out.on(5);
    assert_eq!((cut.text().as_str(), cut.ended, cut.reset), ("ab", false, Some(ErrorCode::INTERNAL_ERROR)));
    // Shorter or longer than promised: never a body that looks whole.
    let short = out.on(7);
    assert!(!short.ended && short.reset == Some(ErrorCode::INTERNAL_ERROR), "{short:?}");
    let long = out.on(9);
    assert!(!long.ended && long.reset == Some(ErrorCode::INTERNAL_ERROR), "{long:?}");
    assert!(long.body.is_empty());
    // A first piece that fails is a clean 500.
    assert_eq!(out.on(11).status, 500);
    assert!(out.on(11).ended);
    // There is no upgrade in HTTP/2.
    assert_eq!(out.on(13).status, 501);
    assert_eq!(out.on(15).text(), "hi");
    assert_eq!(out.goaway, None);
}

#[test]
fn an_interim_status_from_a_handler_is_answered_501() {
    let router = Router::new()
        .route("GET", "/101", Box::new(|_: &Call| Response::new(101)) as Handler)
        .route("GET", "/103", Box::new(|_: &Call| Response::new(103)) as Handler);
    let out = Client::new().get(1, "/101").get(3, "/103").answer(&router);
    for stream in [1, 3] {
        assert_eq!((out.on(stream).status, out.on(stream).ended), (501, true), "{stream}");
    }
}

#[test]
fn a_stream_that_the_client_resets_before_it_is_answered_is_dropped() {
    let (calls, router) = counted();
    // Both arrive in one read, so the reset is seen before the request is begun.
    let out = Client::new().get(1, "/hi").frame(Frame::RstStream { stream: 1, code: ErrorCode::CANCEL }).get(3, "/hi").run(&router, usize::MAX);
    assert!(!out.has(1));
    assert_eq!(out.on(3).text(), "hi");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn a_stop_ends_the_connection_after_what_is_in_hand() {
    let (_, router) = counted();
    let stopping = AtomicBool::new(true);
    let life = Life { stopping: &stopping, set_timeout: None, set_write_timeout: None, timeout: Duration::from_secs(10), peer: None, can_switch: false, prior_knowledge: true, reserve: None, reserve_tunnel: None, release_tunnel: None };
    // The client stays, so a server that did not look at the stop would wait for it.
    let mut stalled = Stalled::new(&Client::new().get(1, "/hi").sent, Duration::from_secs(3));
    run(&mut stalled, &router, &life).map(drop).unwrap();
    let out = Out::new(&stalled.output);
    assert_eq!(out.on(1).text(), "hi");
    assert_eq!(out.goaway, Some((1, ErrorCode::NO_ERROR)));
}

/// A connection whose client says its piece and then says nothing, as a
/// socket that waits does: reads time out until `limit`, then the peer is
/// gone.
struct Stalled {
    input: Cursor<Vec<u8>>,
    output: Vec<u8>,
    born: Instant,
    limit: Duration,
}

impl Stalled {
    fn new(input: &[u8], limit: Duration) -> Stalled {
        Stalled { input: Cursor::new(input.to_vec()), output: Vec::new(), born: Instant::now(), limit }
    }
}

impl Read for Stalled {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.input.read(buf)?;
        if n > 0 {
            return Ok(n);
        }
        if self.born.elapsed() >= self.limit {
            return Ok(0);
        }
        std::thread::sleep(Duration::from_millis(10));
        Err(std::io::ErrorKind::TimedOut.into())
    }
}

impl Write for Stalled {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.output.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// What `run` makes of `client`, with `timeout` for a request, a wait and idling.
fn serve_stalled(client: &mut Stalled, router: &Router<Handler>, timeout: Duration) -> std::io::Result<()> {
    let never = AtomicBool::new(false);
    run(client, router, &Life { stopping: &never, set_timeout: None, set_write_timeout: None, timeout, peer: None, can_switch: false, prior_knowledge: true, reserve: None, reserve_tunnel: None, release_tunnel: None }).map(drop)
}

const SHORT: Duration = Duration::from_millis(300);
/// How long a `Stalled` client stays when the server does not end the connection, and the most that one with a
/// deadline of `SHORT` may take: many times the deadline, for a busy machine, and far below the wait it rules out.
const PATIENCE: Duration = Duration::from_secs(10);
const WELL_UNDER: Duration = Duration::from_secs(5);

#[test]
fn a_connection_with_no_request_in_progress_is_ended_after_the_timeout() {
    let (_, router) = counted();
    let mut client = Stalled::new(&Client::new().get(1, "/hi").sent, PATIENCE);
    let start = Instant::now();
    serve_stalled(&mut client, &router, SHORT).unwrap();
    assert!(start.elapsed() >= SHORT && start.elapsed() < WELL_UNDER, "{:?}", start.elapsed());
    let out = Out::new(&client.output);
    assert_eq!(out.on(1).text(), "hi");
    assert_eq!(out.goaway, Some((1, ErrorCode::NO_ERROR)));
    // A client that only idles is the same.
    let mut client = Stalled::new(&Client::new().sent, PATIENCE);
    serve_stalled(&mut client, &router, SHORT).unwrap();
    assert_eq!(Out::new(&client.output).goaway, Some((0, ErrorCode::NO_ERROR)));
    // Pings do not keep it open.
    let mut ping = Client::new();
    ping.frame(Frame::Ping { ack: false, data: [1; 8] });
    let mut client = Stalled::new(&ping.sent, PATIENCE);
    serve_stalled(&mut client, &router, SHORT).unwrap();
    assert_eq!(Out::new(&client.output).goaway, Some((0, ErrorCode::NO_ERROR)));
}

#[test]
fn a_client_that_says_goaway_is_answered_and_then_left() {
    let (_, router) = counted();
    let mut client = Stalled::new(&Client::new().get(1, "/hi").frame(Frame::GoAway { last_stream: 0, code: ErrorCode::NO_ERROR, debug: vec![] }).sent, PATIENCE);
    let start = Instant::now();
    serve_stalled(&mut client, &router, PATIENCE * 3).unwrap();
    assert!(start.elapsed() < WELL_UNDER, "{:?}", start.elapsed());
    assert_eq!(Out::new(&client.output).on(1).text(), "hi");
}

#[test]
fn a_request_that_is_not_complete_in_time_is_reset() {
    let (calls, router) = counted();
    let mut client = Stalled::new(&Client::new().post(1, "/echo/x", &[]).data(1, b"part", false).sent, PATIENCE);
    serve_stalled(&mut client, &router, SHORT).unwrap();
    let out = Out::new(&client.output);
    assert_eq!(out.on(1).reset, Some(ErrorCode::CANCEL), "{:?}", out.frames);
    assert_eq!(out.goaway, Some((1, ErrorCode::NO_ERROR)));
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[test]
fn a_client_that_leaves_the_window_shut_ends_the_connection() {
    let (_, router) = counted();
    let mut client = Stalled::new(&Client::new().get(1, "/big").sent, PATIENCE);
    let start = Instant::now();
    let error = serve_stalled(&mut client, &router, SHORT).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
    assert!(start.elapsed() < WELL_UNDER, "{:?}", start.elapsed());
    // What the window allowed went, and no more.
    let out = Out::new(&client.output);
    assert_eq!(out.on(1).body.len(), 65_535);
    assert!(!out.on(1).ended);
}

#[test]
fn a_short_http_1_request_is_not_held_back_by_the_look_for_a_preface() {
    let (_, router) = counted();
    // 18 bytes: fewer than the preface, and the connection stays open.
    let mut client = Stalled::new(b"GET /hi HTTP/1.0\r\n\r\n", PATIENCE);
    let start = Instant::now();
    serve_stalled(&mut client, &router, PATIENCE).unwrap();
    assert!(start.elapsed() < WELL_UNDER, "{:?}", start.elapsed());
    assert!(String::from_utf8(client.output).unwrap().ends_with("hi"));
}

// ---------------------------------------------------------------------------
// Over real sockets.
// ---------------------------------------------------------------------------

/// A client over a socket: frames in, frames out.
pub(super) struct Wire {
    pub(super) stream: TcpStream,
    pub(super) client: Client,
    pub(super) dec: Decoder,
}

impl Wire {
    pub(super) fn open(address: std::net::SocketAddr) -> Wire {
        let stream = TcpStream::connect(address).unwrap();
        stream.set_read_timeout(Some(LONG)).unwrap();
        let mut wire = Wire { stream, client: Client::new(), dec: Decoder::new(4096, 1 << 20) };
        wire.send();
        wire
    }

    /// Sends what the client has built since the last time.
    pub(super) fn send(&mut self) {
        let bytes = std::mem::take(&mut self.client.sent);
        self.stream.write_all(&bytes).unwrap();
    }

    pub(super) fn frame(&mut self) -> Frame {
        let mut first = [0u8; 1];
        self.stream.read_exact(&mut first).unwrap();
        self.rest_of_frame(first[0])
    }

    /// The frame whose first byte is `first`.
    pub(super) fn rest_of_frame(&mut self, first: u8) -> Frame {
        let mut head = [first, 0, 0, 0, 0, 0, 0, 0, 0];
        self.stream.read_exact(&mut head[1..]).unwrap();
        let length = u32::from_be_bytes([0, head[0], head[1], head[2]]) as usize;
        let mut bytes = head.to_vec();
        bytes.resize(9 + length, 0);
        self.stream.read_exact(&mut bytes[9..]).unwrap();
        frame::decode(&bytes, frame::LARGEST_MAX_FRAME_SIZE).unwrap().unwrap().0
    }

    /// The next frame, or none if nothing comes for a moment.
    pub(super) fn quiet_frame(&mut self) -> Option<Frame> {
        self.stream.set_read_timeout(Some(Duration::from_millis(400))).unwrap();
        let mut first = [0u8; 1];
        let read = self.stream.read(&mut first);
        self.stream.set_read_timeout(Some(LONG)).unwrap();
        match read {
            Ok(1) => Some(self.rest_of_frame(first[0])),
            Ok(_) => panic!("the server closed the connection"),
            Err(_) => None,
        }
    }

    /// The response head of the next HEADERS frame, skipping what is not one.
    pub(super) fn status(&mut self, stream: u32) -> u16 {
        loop {
            if let Frame::Headers { stream: s, block, .. } = self.frame() {
                assert_eq!(s, stream);
                let list = self.dec.decode(&block).unwrap();
                return String::from_utf8(list[0].value.clone()).unwrap().parse().unwrap();
            }
        }
    }
}

#[test]
fn a_response_waits_for_the_clients_window_and_goes_on_when_it_opens() {
    let (_, router) = counted();
    let address = start(router);
    let mut wire = Wire::open(address);
    wire.client.get(1, "/big");
    wire.send();
    assert_eq!(wire.status(1), 200);
    let mut got = 0;
    // The default window of 65,535 bytes fills, and the server waits.
    while let Some(f) = wire.quiet_frame() {
        if let Frame::Data { data, .. } = f {
            got += data.len();
        }
    }
    assert_eq!(got, 65_535);
    // While it waits it still reads: a PING is answered at once.
    wire.client.frame(Frame::Ping { ack: false, data: [7; 8] });
    wire.send();
    assert_eq!(wire.frame(), Frame::Ping { ack: true, data: [7; 8] });
    // Room on the stream and the connection: the rest comes, ending the stream.
    wire.client.frame(Frame::WindowUpdate { stream: 0, increment: 200_000 }).frame(Frame::WindowUpdate { stream: 1, increment: 200_000 });
    wire.send();
    loop {
        match wire.frame() {
            Frame::Data { data, end_stream, .. } => {
                assert!(data.len() <= 16_384);
                got += data.len();
                if end_stream {
                    break;
                }
            }
            _ => {}
        }
    }
    assert_eq!(got, 200_000);
}

#[test]
fn a_client_that_resets_a_stream_that_waits_for_window_frees_the_connection() {
    let (_, router) = counted();
    let address = start(router);
    let mut wire = Wire::open(address);
    wire.client.get(1, "/bigstream");
    wire.send();
    assert_eq!(wire.status(1), 200);
    while wire.quiet_frame().is_some() {}
    // The server waits on stream 1, reading: a reset and a new request get through. What
    // stream 1 took of the connection's window is gone, so the client gives it back.
    wire.client.frame(Frame::RstStream { stream: 1, code: ErrorCode::CANCEL }).frame(Frame::WindowUpdate { stream: 0, increment: 65_535 }).get(3, "/hi");
    wire.send();
    let mut text = Vec::new();
    loop {
        match wire.frame() {
            Frame::Data { stream: 3, data, end_stream, .. } => {
                text.extend(data);
                if end_stream {
                    break;
                }
            }
            Frame::Data { stream: 1, .. } => panic!("data on a reset stream"),
            _ => {}
        }
    }
    assert_eq!(text, b"hi");
}

#[test]
fn http_1_and_http_2_clients_share_a_port() {
    let (_, router) = counted();
    let address = start(router);
    let mut one = TcpStream::connect(address).unwrap();
    one.set_read_timeout(Some(LONG)).unwrap();
    let mut wire = Wire::open(address);
    wire.client.get(1, "/hi");
    wire.send();
    one.write_all(b"GET /hi HTTP/1.1\r\nHost: a\r\n\r\n").unwrap();
    let mut answer = [0u8; 19];
    one.read_exact(&mut answer).unwrap();
    assert_eq!(&answer[..15], b"HTTP/1.1 200 OK");
    assert_eq!(wire.status(1), 200);
    // The HTTP/1.1 connection is kept and still answers.
    one.write_all(b"GET /hi HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n").unwrap();
    let mut rest = String::new();
    one.read_to_string(&mut rest).unwrap();
    assert!(rest.ends_with("hi"), "{rest}");
}

/// A transport that sets nothing up and says, as ALPN does for TLS, whether its connections speak HTTP/2.
struct Agreed(bool);

impl Transport for Agreed {
    type Stream = crate::PlainStream;
    const RAW: bool = false;

    fn accept(&self, socket: &Arc<TcpStream>, deadline: Instant) -> std::io::Result<crate::PlainStream> {
        crate::Plain.accept(socket, deadline)
    }

    fn is_secure(&self) -> bool {
        true
    }

    fn speaks_http2(&self, _stream: &crate::PlainStream) -> bool {
        self.0
    }

    fn abandon(&self, stream: crate::PlainStream) {
        crate::Plain.abandon(stream);
    }
}

fn start_agreed(agreed: bool, router: Router<Handler>) -> std::net::SocketAddr {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = crate::Server::with_transport(listener, Agreed(agreed)).unwrap();
    std::thread::spawn(move || server.serve(router));
    address
}

#[test]
fn a_transport_that_agreed_on_http2_is_served_it_with_the_same_handlers() {
    let (_, router) = counted();
    let address = start_agreed(true, router);
    let mut wire = Wire::open(address);
    wire.client.get(1, "/hi");
    wire.send();
    assert_eq!(wire.status(1), 200);
    // (the transport is not raw: the server did not look at the first bytes to know it)
    loop {
        if let Frame::Data { data, end_stream, .. } = wire.frame() {
            assert_eq!(data, b"hi");
            assert!(end_stream);
            break;
        }
    }
}

#[test]
fn a_transport_that_agreed_on_http2_does_not_take_an_http_1_request_for_one() {
    let (_, router) = counted();
    let address = start_agreed(true, router);
    let mut stream = TcpStream::connect(address).unwrap();
    stream.set_read_timeout(Some(LONG)).unwrap();
    stream.write_all(b"GET /hi HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n").unwrap();
    // The 24 bytes of the preface are not there: not HTTP/1.1 answers, and the connection ends.
    let mut out = Vec::new();
    let _ = stream.read_to_end(&mut out);
    assert!(!String::from_utf8_lossy(&out).contains("HTTP/1.1"), "{}", String::from_utf8_lossy(&out));
}

#[test]
fn a_transport_that_did_not_agree_on_http2_serves_http_1() {
    let (_, router) = counted();
    let address = start_agreed(false, router);
    let mut stream = TcpStream::connect(address).unwrap();
    stream.set_read_timeout(Some(LONG)).unwrap();
    stream.write_all(b"GET /hi HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n").unwrap();
    let mut out = String::new();
    stream.read_to_string(&mut out).unwrap();
    assert!(out.starts_with("HTTP/1.1 200 OK") && out.ends_with("hi"), "{out}");
}

/// The end of HTTP/2 on a transport that is not raw is the end of any other connection: drained, not reset.
#[test]
fn a_connection_that_agreed_on_http2_and_is_given_up_reads_the_last_frames_and_a_clean_end() {
    let (_, router) = counted();
    let address = start_agreed(true, router);
    let mut stream = TcpStream::connect(address).unwrap();
    stream.set_read_timeout(Some(LONG)).unwrap();
    // No preface, so the server gives the connection up at once, while more comes than the socket holds.
    let sent = stream.write_all(&vec![b'x'; 1024 * 1024]);
    assert!(sent.is_ok(), "{sent:?}");
    let mut out = Vec::new();
    let end = stream.read_to_end(&mut out);
    assert!(end.is_ok() && !out.is_empty(), "{end:?} after {} bytes", out.len());
}

// ---------------------------------------------------------------------------
// What one connection can make the server hold.
// ---------------------------------------------------------------------------

/// Counts what each thread holds, so that a test can ask for the most that a call held at once.
#[cfg(panic = "unwind")]
struct Counting;

thread_local! {
    static HELD: std::cell::Cell<(isize, isize)> = const { std::cell::Cell::new((0, 0)) };
}

fn held(change: isize) {
    let _ = HELD.try_with(|cell| {
        let (now, most) = cell.get();
        cell.set((now + change, most.max(now + change)));
    });
}

// SAFETY: every call goes to the system's allocator unchanged; the counting allocates nothing.
#[cfg(panic = "unwind")]
unsafe impl std::alloc::GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        held(layout.size() as isize);
        // SAFETY: the caller keeps the contract of `alloc`, which is the same one.
        unsafe { std::alloc::System.alloc(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: std::alloc::Layout) {
        held(-(layout.size() as isize));
        // SAFETY: `at` came from `alloc` above, with this layout.
        unsafe { std::alloc::System.dealloc(at, layout) }
    }
}

#[cfg(panic = "unwind")]
#[global_allocator]
static COUNTING: Counting = Counting;

/// The most bytes that this thread held during `call`, over what it held before.
fn most_held(call: impl FnOnce()) -> usize {
    let before = HELD.with(|cell| {
        let (now, _) = cell.get();
        cell.set((now, now));
        now
    });
    call();
    HELD.with(|cell| (cell.get().1 - before) as usize)
}

/// Requests whose heads are small to send and large to hold: each names one large field many times.
fn small_blocks_of_large_heads(client: &mut Client, first: u32, count: u32, reset: bool) {
    // GET / over http, then `a: xxx...` (4000 bytes), which goes into the table as its newest entry.
    let mut seed = vec![0x82, 0x86, 0x84, 0x40, 1, b'a', 0x7f, 0xa1, 30];
    seed.extend([b'x'; 4000]);
    let mut block = vec![0x82, 0x86, 0x84];
    block.extend([0xbe; 15]);
    for i in 0..count {
        let stream = first + 2 * i;
        let block = if i == 0 { seed.clone() } else { block.clone() };
        client.frame(Frame::Headers { stream, end_stream: true, end_headers: true, priority: None, block });
        if reset {
            client.frame(Frame::RstStream { stream, code: ErrorCode::CANCEL });
        }
    }
}

/// A client that opens the window of stream 1 by one byte each time the server reads.
struct Dribbles {
    stalled: Stalled,
}

impl Read for Dribbles {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self.stalled.read(buf) {
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {
                let mut more = Vec::new();
                frame::encode(&Frame::WindowUpdate { stream: 0, increment: 1 }, &mut more);
                frame::encode(&Frame::WindowUpdate { stream: 1, increment: 1 }, &mut more);
                buf[..more.len()].copy_from_slice(&more);
                Ok(more.len())
            }
            other => other,
        }
    }
}

impl Write for Dribbles {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.stalled.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_client_that_opens_the_window_a_byte_at_a_time_ends_the_connection() {
    let (_, router) = counted();
    let mut client = Dribbles { stalled: Stalled::new(&Client::new().get(1, "/big").sent, PATIENCE) };
    let never = AtomicBool::new(false);
    let life = Life { stopping: &never, set_timeout: None, set_write_timeout: None, timeout: SHORT, peer: None, can_switch: false, prior_knowledge: true, reserve: None, reserve_tunnel: None, release_tunnel: None };
    let start = Instant::now();
    let error = run(&mut client, &router, &life).map(drop).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
    assert!(start.elapsed() < WELL_UNDER, "{:?}", start.elapsed());
}

#[test]
fn a_request_that_http_1_refuses_is_refused_over_http_2() {
    let (calls, router) = counted();
    let head = |host: Option<&'static str>, value: &'static str| {
        let mut fields = vec![(":method", "GET"), (":scheme", "http"), (":path", "/hi")];
        fields.extend(host.map(|host| (":authority", host)));
        fields.push(("x-note", value));
        fields
    };
    let bad = [
        (Some("a"), "a\u{1}b"),
        (Some("a"), "a\u{1b}[2Jb"),
        (Some("a"), "a\u{7f}b"),
        (Some("a:b:c"), "x"),
        (Some("]"), "x"),
        (Some("[::1"), "x"),
        (Some("a:80:80"), "x"),
        (None, "x"),
    ];
    let mut wrong = Vec::new();
    for (host, value) in bad {
        let out = Client::new().headers(1, &head(host, value), true).run(&router, usize::MAX);
        if out.on(1).reset != Some(ErrorCode::PROTOCOL_ERROR) {
            wrong.push((host, value));
        }
        let host = host.map(|host| format!("Host: {host}\r\n")).unwrap_or_default();
        let mut one = Pipe { step: usize::MAX, input: Cursor::new(format!("GET /hi HTTP/1.1\r\n{host}X-Note: {value}\r\n\r\n").into_bytes()), output: Vec::new() };
        let _ = handle(&mut one, &router);
        assert!(one.output.starts_with(b"HTTP/1.1 400"), "{}", String::from_utf8_lossy(&one.output));
    }
    assert!(wrong.is_empty(), "taken: {wrong:?}");
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    // What HTTP/1.1 takes is still taken.
    for (host, value) in [("a:80", "a\tb"), ("[::1]:80", "x"), ("10.0.0.1", "x"), ("a:", "\u{e9}")] {
        assert_eq!(Client::new().headers(1, &head(Some(host), value), true).answer(&router).on(1).text(), "hi");
    }
}

#[cfg(panic = "unwind")]
#[test]
fn a_connection_that_waits_for_window_holds_no_more_for_what_the_client_goes_on_to_send() {
    let (_, router) = counted();
    let mut client = Client::new();
    client.get(1, "/big");
    small_blocks_of_large_heads(&mut client, 3, 3000, true);
    let sent = client.sent.len();
    let mut pipe = Pipe { step: usize::MAX, input: Cursor::new(client.sent), output: Vec::new() };
    let most = most_held(|| {
        let _ = handle(&mut pipe, &router);
    });
    println!("sent {sent} bytes, held at most {most}");
    assert!(most < 8 << 20, "{sent} bytes sent made the server hold {most}");
}
