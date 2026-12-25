//! HTTP/2 over cleartext with prior knowledge (RFC 9113 section 3.3), on the
//! same port as HTTP/1.1. `sniff` looks at the first 24 bytes of a
//! connection: the client preface means HTTP/2, anything else is HTTP/1.1
//! and is parsed as before. `serve` then runs one `http2::conn::Connection`
//! over the stream and hands each request to the same router and handler
//! that HTTP/1.1 uses, so a handler cannot tell which version it serves.
//!
//! The model is the simplest correct one. Streams are received side by
//! side (up to `MAX_STREAMS` open at once) but a connection answers them one
//! at a time, on its own thread, in the order they are complete: a slow
//! handler holds up the other streams of its connection, never another
//! connection. While a response waits for the client's flow-control window,
//! the connection keeps reading frames, so a WINDOW_UPDATE, a PING or a
//! reset is seen at once. What the client sends is looked at as it comes and
//! never queued, so all that a connection holds for its client is what its
//! `MAX_STREAMS` open streams may hold, however long an answer waits.
//!
//! What a request is made of (sections 8.2 and 8.3): a field name with an
//! upper-case letter, a connection-specific field (`connection`,
//! `keep-alive`, `proxy-connection`, `transfer-encoding`, `upgrade`, or `te`
//! with anything but `trailers`), a pseudo-field after a regular one or
//! twice, a missing `:method`, `:scheme` or `:path`, a `:path` that is not an
//! absolute path, a value that has a control character other than a tab or
//! starts or ends with blank, no `:authority` and no `host`, one that is not a
//! host by the rule of HTTP/1.1, a `host` that differs from `:authority`, or a
//! `content-length` that the body does not match makes the request
//! malformed, and it is reset with PROTOCOL_ERROR (the handler never runs).
//! `:authority` becomes `Host`, several `cookie` fields become one joined by
//! `; `, `CONNECT` is answered 501, and more than `MAX_HEADERS` fields 431.
//! A body over `MAX_BODY` is answered 413 and the rest of the request is
//! stopped with RST_STREAM NO_ERROR (section 8.1). Trailers are dropped.
//!
//! What a response is made of: the status and the fields in lower case
//! without the connection-specific ones, `content-length` where the length
//! is known, the body in DATA frames within the client's windows. A status
//! under 200 becomes a 501 (HTTP/2 has no upgrade, and an interim answer can't
//! be the last one). A streamed body that fails,
//! or is not as long as it promised, ends the stream with RST_STREAM
//! INTERNAL_ERROR, never with END_STREAM, so the client sees a cut body, never
//! a wrong one that looks whole. A handler that panics gets 500 and the
//! connection goes on.
//!
//! A connection ends with GOAWAY when the client breaks the protocol, when
//! the server stops, and after `life.timeout` with no request in progress. A
//! request that is not complete within `life.timeout` of its first frame is
//! reset with CANCEL, and a client that makes room for less than `PROGRESS`
//! bytes of a waiting response in that time ends the connection.

use crate::{before_read, pull, put, Call, Handler, Life, IDLE_TICK, MAX_BODY};
use http::request::{is_host_value, Request, MAX_HEADERS};
use http::response::Response;
use http::router::{Found, Router};
use http2::conn::{Config, Connection, Event};
use http2::frame::{ErrorCode, FrameError, PREFACE};
use http2::hpack::Header;
use http2::stream::State;
use std::collections::{BTreeMap, VecDeque};
use std::io::{self, ErrorKind, Read, Write};
use std::net::SocketAddr;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::Ordering;
use std::time::Instant;

/// How many streams a client may have open on one connection. Each may hold a
/// body of up to `MAX_BODY`, so this bounds what one connection can make the
/// server keep.
pub const MAX_STREAMS: u32 = 16;

/// How much of what the client sent is read before its events are looked at.
/// A header block of a few bytes may stand for 64 KiB of fields, so a whole
/// read at once could stand for many megabytes.
const PART: usize = 1024;

/// How many bytes of a response have to go within `life.timeout` for its wait
/// to start again: a client that opens its window a byte at a time must not
/// hold a connection for as long as it likes.
const PROGRESS: usize = 64 * 1024;

/// What the first bytes of a connection say.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Sniff {
    /// The whole client preface is in the buffer.
    Http2,
    /// Something else is: parse it as HTTP/1.1.
    Http1,
    /// The client left, or sat idle, before it sent a byte.
    Idle,
}

/// Reads until the first bytes of the connection show whether it is HTTP/2:
/// it is only when all 24 bytes of the preface are there. A byte that
/// differs ends the wait, so a short HTTP/1.1 request is never held back.
/// What was read stays in `buffer`, for whichever parser comes next. The wait
/// for the first byte is the one `answer` has (a tick to look at a stop,
/// `TIMEOUT` of idling), and a preface that dribbles in is a request that
/// must be complete within `life.timeout` of its first byte.
pub(crate) fn sniff(stream: &mut impl Read, life: &Life, buffer: &mut Vec<u8>) -> io::Result<Sniff> {
    let mut chunk = [0u8; 4096];
    let idle_since = Instant::now();
    let mut deadline = None;
    if buffer.is_empty() {
        if let Some(set) = life.set_timeout {
            set(IDLE_TICK);
        }
    }
    loop {
        let n = buffer.len().min(PREFACE.len());
        if buffer[..n] != PREFACE[..n] {
            return Ok(Sniff::Http1);
        }
        if n == PREFACE.len() {
            return Ok(Sniff::Http2);
        }
        if !buffer.is_empty() {
            before_read(life, deadline)?;
        }
        let n = match stream.read(&mut chunk) {
            Ok(n) => n,
            Err(e) if buffer.is_empty() && matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                let again = life.set_timeout.is_some() || e.kind() == ErrorKind::Interrupted;
                if again && !life.stopping.load(Ordering::SeqCst) && idle_since.elapsed() < life.timeout {
                    continue;
                }
                0
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => continue, // by a signal: `before_read` looks at the deadline
            Err(e) => return Err(e),
        };
        match (n, buffer.is_empty()) {
            (0, true) => return Ok(Sniff::Idle),
            // Cut off inside the preface: `answer` finds what is left to say.
            (0, false) => return Ok(Sniff::Http1),
            (_, true) => deadline = Instant::now().checked_add(life.timeout),
            _ => {}
        }
        buffer.extend_from_slice(&chunk[..n]);
    }
}

/// A request whose end has not come yet.
struct Open {
    request: Request,
    /// What `content-length` promised.
    declared: Option<usize>,
    body: Vec<u8>,
    since: Instant,
}

/// What to do next on the connection.
enum Task {
    /// Call the handler.
    Run { stream: u32, request: Request, body: Vec<u8> },
    /// Send this answer. `stop_body` is set while the client may still send
    /// the request's body: it is stopped after the answer (section 8.1).
    Send { stream: u32, response: Response, head: bool, stop_body: bool },
}

impl Task {
    fn stream(&self) -> u32 {
        match self {
            Task::Run { stream, .. } | Task::Send { stream, .. } => *stream,
        }
    }
}

/// Why a request was not taken.
pub enum Bad {
    /// Malformed (section 8.1.1): reset with PROTOCOL_ERROR (HTTP/3: H3_MESSAGE_ERROR).
    Malformed,
    /// Answered with this response.
    Answer(Response),
}

struct Session<'a, S> {
    conn: Connection,
    stream: &'a mut S,
    router: &'a Router<Handler>,
    life: &'a Life<'a>,
    open: BTreeMap<u32, Open>,
    todo: VecDeque<Task>,
    /// The client sent GOAWAY: no new request will come.
    peer_gone: bool,
    eof: bool,
    /// The last time a request began or an answer ended.
    active: Instant,
}

/// Serves the connection to its end. `early` are the bytes already read,
/// which start with the preface (none: the stream gives it). This is the whole
/// of HTTP/2 for a stream that is known to speak it, however that was found
/// out: the sniff of `run`, or `Transport::speaks_http2` (ALPN `h2`).
pub(crate) fn serve(stream: &mut (impl Read + Write), router: &Router<Handler>, life: &Life, early: Vec<u8>) -> io::Result<()> {
    let config = Config { max_concurrent_streams: MAX_STREAMS, ..Config::default() };
    let conn = Connection::new(config).expect("the config is in range");
    let mut session = Session {
        conn,
        stream,
        router,
        life,
        open: BTreeMap::new(),
        todo: VecDeque::new(),
        peer_gone: false,
        eof: false,
        active: Instant::now(),
    };
    session.run(early)
}

fn broken(e: FrameError) -> io::Error {
    io::Error::other(format!("http2: {e:?}"))
}

impl<S: Read + Write> Session<'_, S> {
    fn run(&mut self, early: Vec<u8>) -> io::Result<()> {
        self.receive(&early)?;
        loop {
            self.expire();
            self.flush()?;
            if self.conn.is_closed() {
                return Ok(());
            }
            if let Some(task) = self.todo.pop_front() {
                self.perform(task)?;
                self.active = Instant::now();
                continue;
            }
            let quiet = self.open.is_empty();
            if self.eof || (self.peer_gone && quiet) {
                return Ok(());
            }
            let stopping = self.life.stopping.load(Ordering::SeqCst);
            if quiet && (stopping || self.active.elapsed() >= self.life.timeout) {
                self.conn.go_away();
                return self.flush();
            }
            if let Some(set) = self.life.set_timeout {
                set(IDLE_TICK);
            }
            self.read()?;
        }
    }

    /// Writes what the connection has queued.
    fn flush(&mut self) -> io::Result<()> {
        let out = self.conn.take_output();
        if out.is_empty() {
            return Ok(());
        }
        put(self.stream, self.life, &out)?;
        self.stream.flush()
    }

    /// Looks at the frames in `bytes`, a part at a time.
    fn receive(&mut self, bytes: &[u8]) -> io::Result<()> {
        for part in bytes.chunks(PART) {
            for event in self.conn.recv(part) {
                self.take(event)?;
            }
        }
        Ok(())
    }

    /// One read from the stream, and a look at its frames. A wait that
    /// ran out of time, or that a signal ended, with nothing read is not an
    /// error here.
    fn read(&mut self) -> io::Result<()> {
        let mut chunk = [0u8; 16 * 1024];
        match self.stream.read(&mut chunk) {
            Ok(0) => self.eof = true,
            Ok(n) => self.receive(&chunk[..n])?,
            Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
            Err(e) => return Err(e),
        }
        Ok(())
    }

    /// Resets the streams whose request is not complete in time.
    fn expire(&mut self) {
        let late: Vec<u32> = self.open.iter().filter(|(_, open)| open.since.elapsed() >= self.life.timeout).map(|(id, _)| *id).collect();
        for id in late {
            self.open.remove(&id);
            self.conn.reset(id, ErrorCode::CANCEL);
        }
    }

    /// Looks at one thing the client did.
    fn take(&mut self, event: Event) -> io::Result<()> {
        match event {
            Event::Request { stream, headers, end_stream } => {
                self.active = Instant::now();
                let head = headers.iter().any(|it| it.name == b":method" && it.value == b"HEAD");
                match request_of(headers.into_iter().map(|it| (it.name, it.value))) {
                    Err(Bad::Malformed) => self.conn.reset(stream, ErrorCode::PROTOCOL_ERROR),
                    Err(Bad::Answer(response)) => self.todo.push_back(Task::Send { stream, response, head, stop_body: !end_stream }),
                    Ok((_, declared)) if declared.is_some_and(|n| n > MAX_BODY) => {
                        let response = Response::text(413, "body too large");
                        self.todo.push_back(Task::Send { stream, response, head, stop_body: !end_stream });
                    }
                    Ok((request, declared)) => {
                        let open = Open { request, declared, body: Vec::new(), since: Instant::now() };
                        if end_stream {
                            self.finish(stream, open);
                        } else {
                            self.open.insert(stream, open);
                        }
                    }
                }
            }
            Event::Data { stream, data, end_stream } => {
                // The bytes are taken now, so the client may send more.
                self.conn.release(stream, data.len() as u32).map_err(broken)?;
                let Some(open) = self.open.get_mut(&stream) else { return Ok(()) };
                open.body.extend_from_slice(&data);
                if open.body.len() > MAX_BODY {
                    let head = open.request.method == "HEAD";
                    self.open.remove(&stream);
                    let response = Response::text(413, "body too large");
                    self.todo.push_back(Task::Send { stream, response, head, stop_body: true });
                } else if open.declared.is_some_and(|n| open.body.len() > n) {
                    self.open.remove(&stream);
                    self.conn.reset(stream, ErrorCode::PROTOCOL_ERROR);
                } else if end_stream {
                    let open = self.open.remove(&stream).expect("found above");
                    self.finish(stream, open);
                }
            }
            // The trailers are dropped, as those of a chunked body are.
            Event::Trailers { stream, .. } => {
                if let Some(open) = self.open.remove(&stream) {
                    self.finish(stream, open);
                }
            }
            Event::Reset { stream, .. } => {
                self.open.remove(&stream);
                self.todo.retain(|task| task.stream() != stream);
            }
            Event::GoAway { .. } => self.peer_gone = true,
        }
        Ok(())
    }

    /// The request is whole: queue it, if its body is as long as promised.
    fn finish(&mut self, stream: u32, open: Open) {
        if open.declared.is_some_and(|n| n != open.body.len()) {
            self.conn.reset(stream, ErrorCode::PROTOCOL_ERROR);
        } else {
            self.todo.push_back(Task::Run { stream, request: open.request, body: open.body });
        }
    }

    fn perform(&mut self, task: Task) -> io::Result<()> {
        match task {
            Task::Run { stream, request, body } => {
                let head = request.method == "HEAD";
                let response = answer_of(self.router, self.life.peer, &request, &body);
                self.respond(stream, response, head)
            }
            Task::Send { stream, response, head, stop_body } => {
                self.respond(stream, response, head)?;
                if stop_body && self.conn.state(stream) == State::HalfClosedLocal {
                    self.conn.reset(stream, ErrorCode::NO_ERROR);
                }
                Ok(())
            }
        }
    }

    /// Sends `response` on `stream`. A stream that the client has reset on
    /// the way is dropped without a word.
    fn respond(&mut self, stream: u32, response: Response, head: bool) -> io::Result<()> {
        // HTTP/2 has no 101, and no other status under 200 ends an answer (RFC 9113 sections 8.1 and 8.6).
        let response = if response.status < 200 { Response::text(501, "this connection cannot switch protocols") } else { response };
        let streamed = response.is_streamed();
        let has_body = !head && response.has_body();
        // As for HTTP/1.1, the first piece is read before the head is sent,
        // so that its failure is a clean 500.
        let mut next = if streamed && has_body { Some(pull(&response)) } else { None };
        if let Some(Some(Err(_))) = next {
            return self.respond(stream, Response::text(500, "internal server error"), head);
        }
        let mut fields = vec![Header::new(b":status", response.status.to_string().as_bytes())];
        fields.extend(fields_of(&response).iter().map(|(name, value)| Header::new(name.as_bytes(), value.as_bytes())));
        let bodyless = !has_body || (!streamed && response.body.is_empty());
        match self.conn.send_headers(stream, &fields, bodyless) {
            Ok(()) => {}
            Err(FrameError::Stream(..)) => return Ok(()),
            Err(e) => return Err(broken(e)),
        }
        if bodyless {
            return self.flush();
        }
        if !streamed {
            self.send_body(stream, &response.body, true)?;
            return Ok(());
        }
        let promised = response.promised_length();
        let mut sent: u64 = 0;
        loop {
            match next.take().unwrap_or_else(|| pull(&response)) {
                Some(Ok(piece)) => {
                    sent += piece.len() as u64;
                    if promised.is_some_and(|promised| sent > promised) {
                        break;
                    }
                    if !piece.is_empty() && !self.send_body(stream, &piece, false)? {
                        return Ok(());
                    }
                }
                None if !promised.is_some_and(|promised| sent != promised) => {
                    self.send_body(stream, &[], true)?;
                    return Ok(());
                }
                // A body that fails or is not as long as promised is cut.
                _ => break,
            }
        }
        if self.live(stream) {
            self.conn.reset(stream, ErrorCode::INTERNAL_ERROR);
        }
        Ok(())
    }

    /// Whether the server may still send on `stream`.
    fn live(&self, stream: u32) -> bool {
        matches!(self.conn.state(stream), State::Open | State::HalfClosedRemote)
    }

    /// Sends `data` on `stream`, waiting for the client's windows as long as
    /// they are short, but not past `life.timeout` for `PROGRESS` bytes. False when
    /// the stream or the connection ended before all of it went.
    fn send_body(&mut self, stream: u32, data: &[u8], end: bool) -> io::Result<bool> {
        let mut sent = 0;
        // When the wait began, and how much had gone by then.
        let (mut waiting, mut before) = (Instant::now(), 0);
        loop {
            if !self.live(stream) || self.conn.is_closed() {
                return Ok(false);
            }
            let n = self.conn.send_data(stream, &data[sent..], end).map_err(broken)?;
            sent += n;
            self.flush()?;
            if sent == data.len() {
                return Ok(true);
            }
            if sent - before >= PROGRESS {
                (waiting, before) = (Instant::now(), sent);
            }
            let deadline = waiting.checked_add(self.life.timeout);
            before_read(self.life, deadline)?;
            self.read()?;
            if self.eof {
                return Err(ErrorKind::UnexpectedEof.into());
            }
        }
    }
}

/// Fields that HTTP/2 does not carry (section 8.2.2).
const CONNECTION_FIELDS: [&str; 5] = ["connection", "keep-alive", "proxy-connection", "transfer-encoding", "upgrade"];

/// The router and the handler, as `answer` in `lib.rs` has them:
/// `HEAD` is a `GET` whose body is not sent. For HTTP/3 too (`https::h3`).
pub fn answer_of(router: &Router<Handler>, peer: Option<SocketAddr>, request: &Request, body: &[u8]) -> Response {
    let method = if request.method == "HEAD" { "GET" } else { request.method.as_str() };
    let (found, params) = match router.find(method, &request.path) {
        Found::Route(handler, params) => (handler, params),
        Found::NotFound => return Response::text(404, "not found"),
        Found::NotAllowed(methods) => {
            let allow = methods.join(", ");
            return Response::text(405, "method not allowed").header("Allow", &allow).expect("tokens");
        }
    };
    let call = Call { request, params, body, peer };
    catch_unwind(AssertUnwindSafe(|| found(&call))).unwrap_or_else(|_| Response::text(500, "internal server error"))
}

/// The fields of a response in lower case, without the connection-specific
/// ones, and with its `content-length` where the length is known. For HTTP/3
/// too (RFC 9114 section 4.2 has the same rules).
pub fn fields_of(response: &Response) -> Vec<(String, String)> {
    let streamed = response.is_streamed();
    let mut fields = Vec::new();
    for (name, value) in response.headers() {
        let name = name.to_ascii_lowercase();
        if !CONNECTION_FIELDS.contains(&name.as_str()) {
            fields.push((name, value.clone()));
        }
    }
    let length = if !response.has_body() { None } else if streamed { response.promised_length() } else { Some(response.body.len() as u64) };
    fields.extend(length.map(|length| ("content-length".to_string(), length.to_string())));
    fields
}

/// Reads a request's header list (sections 8.2 and 8.3): the request, and
/// the length that `content-length` promises. The list is that of HTTP/3 too
/// (RFC 9114 sections 4.2 and 4.3), so a handler sees the same from both.
pub fn request_of(headers: impl IntoIterator<Item = (Vec<u8>, Vec<u8>)>) -> Result<(Request, Option<usize>), Bad> {
    let (mut method, mut scheme, mut path, mut authority) = (None, None, None, None);
    let (mut fields, mut cookies, mut hosts) = (Vec::new(), Vec::new(), Vec::new());
    let mut declared: Option<usize> = None;
    let mut regular = false;
    for (name, value) in headers {
        let name = String::from_utf8(name).map_err(|_| Bad::Malformed)?;
        let value = String::from_utf8(value).map_err(|_| Bad::Malformed)?;
        if name.is_empty()
            || name.bytes().any(|b| b.is_ascii_uppercase())
            || value.bytes().any(|b| (b < b' ' && b != b'\t') || b == 0x7f)
            || value.starts_with([' ', '\t'])
            || value.ends_with([' ', '\t'])
        {
            return Err(Bad::Malformed);
        }
        if let Some(pseudo) = name.strip_prefix(':') {
            let slot = match pseudo {
                _ if regular => return Err(Bad::Malformed),
                "method" => &mut method,
                "scheme" => &mut scheme,
                "path" => &mut path,
                "authority" => &mut authority,
                _ => return Err(Bad::Malformed),
            };
            if slot.replace(value).is_some() {
                return Err(Bad::Malformed);
            }
            continue;
        }
        regular = true;
        if !name.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)) {
            return Err(Bad::Malformed);
        }
        match name.as_str() {
            _ if CONNECTION_FIELDS.contains(&name.as_str()) => return Err(Bad::Malformed),
            "te" if value != "trailers" => return Err(Bad::Malformed),
            "host" => hosts.push(value),
            "cookie" => cookies.push(value),
            "content-length" => {
                if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(Bad::Malformed);
                }
                // A number too large for `usize` is larger than `MAX_BODY` too.
                let n = value.parse().unwrap_or(usize::MAX);
                if declared.is_some_and(|d| d != n) {
                    return Err(Bad::Malformed);
                }
                declared = Some(n);
                fields.push((name, value));
            }
            _ => fields.push((name, value)),
        }
    }
    // `CONNECT` has no `:scheme` or `:path`, and its `:authority` is the host and port (section 8.5). A malformed
    // one is a stream error, not the answer that a well-formed one gets.
    if method.as_deref() == Some("CONNECT") {
        let Some(authority) = authority.as_deref() else { return Err(Bad::Malformed) };
        if scheme.is_some() || path.is_some() || !is_host_value(authority.as_bytes()) {
            return Err(Bad::Malformed);
        }
        return Err(Bad::Answer(Response::text(501, "CONNECT is not supported")));
    }
    let (Some(method), Some(_scheme), Some(path)) = (method, scheme, path) else { return Err(Bad::Malformed) };
    if method.is_empty() || !method.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)) {
        return Err(Bad::Malformed);
    }
    // As the HTTP/1.1 reader has it: an absolute path of visible ASCII.
    if !path.starts_with('/') || path.bytes().any(|b| b <= b' ' || b >= 0x7f) {
        return Err(Bad::Malformed);
    }
    // `:authority` is the host (section 8.3.1); a `host` field beside it must say the same.
    if hosts.len() > 1 || hosts.first().is_some_and(|host| authority.as_ref().is_some_and(|a| a != host)) {
        return Err(Bad::Malformed);
    }
    // As the HTTP/1.1 reader has it: there is a host, and it is `uri-host [ ":" port ]`.
    let Some(host) = authority.or(hosts.pop()).filter(|host| is_host_value(host.as_bytes())) else { return Err(Bad::Malformed) };
    if fields.len() + cookies.len() + 1 > MAX_HEADERS {
        return Err(Bad::Answer(Response::text(431, "too many header fields")));
    }
    let mut all = vec![("host".to_string(), host)];
    all.extend(fields);
    // Cookies were split in HTTP/2 for compression, and are one again here (section 8.2.3).
    if !cookies.is_empty() {
        all.push(("cookie".to_string(), cookies.join("; ")));
    }
    let (path, query) = match path.split_once('?') {
        Some((path, query)) => (path.to_string(), Some(query.to_string())),
        None => (path, None),
    };
    Ok((Request { method, path, query, version: (1, 1), headers: all }, declared))
}
