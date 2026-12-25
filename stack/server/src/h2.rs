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
//! `; `, `CONNECT` is answered 501 (but for a WebSocket's, below), and more than `MAX_HEADERS` fields 431.
//! A body over `MAX_BODY` is answered 413 and the rest of the request is
//! stopped with RST_STREAM NO_ERROR (section 8.1). Trailers are dropped.
//!
//! What a response is made of: the status and the fields in lower case
//! without the connection-specific ones, `content-length` where the length
//! is known, the body in DATA frames within the client's windows. A status
//! under 200 becomes a 501 (HTTP/2 has no upgrade, and an interim answer can't
//! be the last one; a WebSocket's handshake is the one request whose `101` is
//! served, below). A streamed body that fails,
//! or is not as long as it promised, ends the stream with RST_STREAM
//! INTERNAL_ERROR, never with END_STREAM, so the client sees a cut body, never
//! a wrong one that looks whole. A handler that panics gets 500 and the
//! connection goes on.
//!
//! WebSockets (RFC 8441). A connection that can hand a stream over (`Life::can_switch`) says
//! SETTINGS_ENABLE_CONNECT_PROTOCOL 1, and then takes a `CONNECT` with `:protocol: websocket`, `:scheme` and
//! `:path` (`request_with`; any other `:protocol` is malformed or 501). The request goes to the `GET` route of its
//! path with the method `CONNECT` and the field `:protocol`, and a route that answers with `Response::switching`
//! gets a `Wire` as over HTTP/1.1 (`connect`): the `101` is sent as 200, the stream is marked a tunnel, and what the
//! route handed over runs on a thread of its own (`tunnel.rs`). This thread stays the only one that reads and writes
//! the socket. Each turn of its loop, and each turn of an answer's wait for the client's window, it moves the
//! tunnels' bytes (`pump`) and never waits for a handler: the client's bytes go into a queue that the stream's
//! window bounds and are released when the handler has read them (or never will), the handler's bytes come out of
//! a queue of `tunnel::OUT_ROOM` as the client's windows allow. A handler's write cannot wake this thread out of
//! its read of the socket, so while a tunnel is open the read waits `TUNNEL_TICK` and no longer (`wait`, the one
//! place that waits). A connection has `MAX_TUNNELS` at most, each with a place among the server's switched
//! connections, and keeps both until the handler's thread has ended, whatever became of the stream. A stop says
//! GOAWAY at once and gives open tunnels `Life::timeout` (`leave`); the end of the connection is told to every
//! handler and waits for them (`end_tunnels`). One limit stays: an answer is still made on this thread, so a slow
//! handler of an ordinary request holds up the tunnels of its connection while it runs.
//!
//! A connection ends with GOAWAY when the client breaks the protocol, when
//! the server stops, and after `life.timeout` with no request in progress. A
//! request that is not complete within `life.timeout` of its first frame is
//! reset with CANCEL, and a client that makes room for less than `PROGRESS`
//! bytes of a waiting response in that time ends the connection.

use crate::tunnel::{self, Pipe};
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
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How many streams a client may have open on one connection. Each may hold a
/// body of up to `MAX_BODY`, so this bounds what one connection can make the
/// server keep.
pub const MAX_STREAMS: u32 = 16;

/// How many of a connection's streams may be WebSockets (RFC 8441) at once. One counts from its answer until its
/// handler's thread has ended and its stream is closed, so a client that opens and resets them in a loop has no more.
pub const MAX_TUNNELS: usize = 8;

/// How long the connection's thread waits for the client while a WebSocket is open on the connection. What a
/// handler writes does not end that wait (the thread waits in a read of the socket), so it has to be short:
/// this is the longest that a handler's bytes wait before they are sent. With no WebSocket open the wait is
/// `IDLE_TICK`, as it always was. `Session::wait` is the one place that uses it: a wake-up through `runtime`
/// would replace this constant and that function, and nothing else.
const TUNNEL_TICK: Duration = Duration::from_millis(5);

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

/// A WebSocket on one stream (RFC 8441): its handler runs on a thread of its own, and this thread moves the bytes
/// between the stream and the handler's `Pipe`.
struct Tunnel {
    pipe: Arc<Pipe>,
    /// Nothing more is sent on the stream: it was ended or reset, by either side.
    closed: bool,
    /// Since when the handler's bytes have waited for the client's window without one of them going (a time of
    /// `Session::clock`, as `ended` is).
    stalled: Option<Duration>,
    /// When this side ended the stream, from which the client has `life.timeout` to end its own.
    ended: Option<Duration>,
}

struct Session<'a, S> {
    conn: Connection,
    stream: &'a mut S,
    router: &'a Router<Handler>,
    life: &'a Life<'a>,
    open: BTreeMap<u32, Open>,
    /// The CONNECTs of RFC 8441 that are not answered yet, each with the bytes that came before its answer. They
    /// are not released, so the stream's window bounds them.
    early: BTreeMap<u32, Vec<u8>>,
    /// The WebSockets, from the answer until the handler's thread has ended and the stream is closed.
    tunnels: BTreeMap<u32, Tunnel>,
    /// When the GOAWAY of a stop was sent while WebSockets were open: they have `life.timeout` from then.
    leaving: Option<Instant>,
    /// When the connection began, how much of the time since was spent in reads of the socket, and how much in
    /// handlers of requests, which run on this thread while nothing is read (`clock`).
    born: Instant,
    waited: Duration,
    blind: Duration,
    /// While a task is performed: when that began, and what `waited` was then (`busy`).
    performing: Option<(Instant, Duration)>,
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
    // A WebSocket needs a thread of its own and a place among the switched connections, which only a real
    // connection has (`can_switch`): only there is the client told that it may ask for one (RFC 8441 section 3).
    let config = Config { max_concurrent_streams: MAX_STREAMS, enable_connect_protocol: life.can_switch, ..Config::default() };
    let conn = Connection::new(config).expect("the config is in range");
    let mut session = Session {
        conn,
        stream,
        router,
        life,
        open: BTreeMap::new(),
        early: BTreeMap::new(),
        tunnels: BTreeMap::new(),
        leaving: None,
        born: Instant::now(),
        waited: Duration::ZERO,
        blind: Duration::ZERO,
        performing: None,
        todo: VecDeque::new(),
        peer_gone: false,
        eof: false,
        active: Instant::now(),
    };
    let ran = session.run(early);
    session.end_tunnels();
    ran
}

fn broken(e: FrameError) -> io::Error {
    io::Error::other(format!("http2: {e:?}"))
}

impl<S: Read + Write> Session<'_, S> {
    fn run(&mut self, early: Vec<u8>) -> io::Result<()> {
        self.receive(&early)?;
        loop {
            self.expire();
            self.pump()?;
            self.flush()?;
            if self.conn.is_closed() {
                return Ok(());
            }
            if let Some(task) = self.todo.pop_front() {
                self.performing = Some((Instant::now(), self.waited));
                self.perform(task)?;
                self.blind += self.busy();
                self.performing = None;
                self.active = Instant::now();
                continue;
            }
            let quiet = self.open.is_empty() && self.early.is_empty() && self.tunnels.is_empty();
            if self.eof || (self.peer_gone && quiet) {
                return Ok(());
            }
            let stopping = self.life.stopping.load(Ordering::SeqCst);
            if quiet && (stopping || self.active.elapsed() >= self.life.timeout) {
                // (`leave` has said it already, if the stop came while a WebSocket was open.)
                if self.leaving.is_none() {
                    self.conn.go_away();
                }
                return self.flush();
            }
            self.wait(None)?;
        }
    }

    /// The one place where the connection's thread waits: in a read of the socket, until `deadline` at most
    /// (`TimedOut` when that has passed). Bytes of the client end the wait, what a WebSocket's handler writes
    /// does not, so while a WebSocket is open the wait is `TUNNEL_TICK` at most, and the caller looks at the
    /// handlers' queues when it returns (`pump`). With none open it is what it always was: `IDLE_TICK` between
    /// requests, what is left until `deadline` while an answer waits for the client's window.
    fn wait(&mut self, deadline: Option<Instant>) -> io::Result<()> {
        // (A tunnel whose stream is closed has nothing to send: only its handler's end is waited for.)
        if self.tunnels.values().all(|tunnel| tunnel.closed) {
            match deadline {
                Some(_) => before_read(self.life, deadline)?,
                None => {
                    if let Some(set) = self.life.set_timeout {
                        set(IDLE_TICK);
                    }
                }
            }
        } else {
            let left = deadline.map(|deadline| deadline.saturating_duration_since(Instant::now()));
            if left.is_some_and(|left| left.is_zero()) {
                return Err(ErrorKind::TimedOut.into());
            }
            if let Some(set) = self.life.set_timeout {
                set(left.map_or(TUNNEL_TICK, |left| left.min(TUNNEL_TICK)));
            }
        }
        let began = Instant::now();
        let read = self.read();
        self.waited += began.elapsed();
        read
    }

    /// The time by which a WebSocket's client is judged: the time since the connection began without the time that
    /// this thread spent in the handlers of requests. A handler may run for longer than `life.timeout`, and what the
    /// client sent meanwhile (the WINDOW_UPDATE or the END_STREAM that it was given that long for) is read only
    /// when the handler has returned.
    fn clock(&self) -> Duration {
        self.born.elapsed().saturating_sub(self.blind + self.busy())
    }

    /// How much of the task that is performed now was not a wait for the client, so was a handler's time and not the
    /// client's. (`clock` is asked in the middle of one too: an answer that waits for the client's window looks at
    /// the WebSockets meanwhile.)
    fn busy(&self) -> Duration {
        self.performing.map_or(Duration::ZERO, |(began, waited)| began.elapsed().saturating_sub(self.waited - waited))
    }

    /// The server stops while WebSockets are open. The client is told once that no new stream is taken (GOAWAY;
    /// `http2` drops what comes on one from then on, which can be frames without end). The WebSockets go on for
    /// `life.timeout`, as a request in hand does; then each is reset with CANCEL, and the connection ends when
    /// their handlers have.
    fn leave(&mut self) {
        match self.leaving {
            None => {
                self.conn.go_away();
                self.leaving = Some(Instant::now());
            }
            Some(since) if since.elapsed() >= self.life.timeout => {
                for (id, tunnel) in self.tunnels.iter_mut().filter(|(_, tunnel)| !tunnel.closed) {
                    self.conn.reset(*id, ErrorCode::CANCEL);
                    tunnel.pipe.cut();
                    tunnel.closed = true;
                }
            }
            Some(_) => {}
        }
    }

    /// Moves what there is to move for each WebSocket, without waiting for anything (and first tells the client of a
    /// stop, `leave`, also while an answer waits for the client's window):
    /// - what its handler has read is released, so the stream's window opens again (and bytes that nobody will
    ///   read are released too, or `http2` would keep the stream's place for good);
    /// - what its handler wrote is sent as far as the client's windows allow. If none of it goes for
    ///   `life.timeout`, the stream is reset with CANCEL;
    /// - when the handler has returned and all it wrote has gone, the stream is ended (END_STREAM; RFC 9113
    ///   section 8.5 has that for the end of a tunnel), or reset with INTERNAL_ERROR if it panicked. The client
    ///   then has `life.timeout` to end its side;
    /// - when the handler's thread has ended and the stream is closed, the WebSocket's places are given back.
    fn pump(&mut self) -> io::Result<()> {
        if self.tunnels.is_empty() {
            return Ok(());
        }
        if self.life.stopping.load(Ordering::SeqCst) {
            self.leave();
        }
        // A connection with a WebSocket is not idle: the time that it may sit idle begins when the last one is over.
        self.active = Instant::now();
        let (now, timeout) = (self.clock(), self.life.timeout);
        let ids: Vec<u32> = self.tunnels.keys().copied().collect();
        for id in ids {
            let Some(tunnel) = self.tunnels.get_mut(&id) else { continue };
            let taken = tunnel.pipe.taken();
            if taken > 0 {
                self.conn.release(id, taken as u32).map_err(broken)?;
            }
            let finished = tunnel.pipe.finished();
            if !tunnel.closed {
                let conn = &mut self.conn;
                let (sent, left) = tunnel.pipe.send(|bytes| conn.send_data(id, bytes, false)).map_err(broken)?;
                if left == 0 || sent > 0 {
                    tunnel.stalled = None;
                } else if now.saturating_sub(*tunnel.stalled.get_or_insert(now)) >= timeout {
                    self.conn.reset(id, ErrorCode::CANCEL);
                    tunnel.pipe.cut();
                    tunnel.closed = true;
                }
                if let (0, Some(panicked), false) = (left, finished, tunnel.closed) {
                    if panicked {
                        self.conn.reset(id, ErrorCode::INTERNAL_ERROR);
                    } else {
                        self.conn.send_data(id, &[], true).map_err(broken)?;
                    }
                    tunnel.closed = true;
                    tunnel.ended = Some(now);
                }
            }
            let state = self.conn.state(id);
            if tunnel.closed && state != State::Closed && tunnel.ended.map_or(true, |since| now.saturating_sub(since) >= timeout) {
                self.conn.reset(id, ErrorCode::CANCEL);
            }
            if finished.is_some() && self.conn.state(id) == State::Closed {
                let rest = tunnel.pipe.taken();
                if rest > 0 {
                    self.conn.release(id, rest as u32).map_err(broken)?;
                }
                // (Its thread has ended. An end of the stream that the handler gave to another thread fails from now on.)
                tunnel.pipe.cut();
                self.tunnels.remove(&id);
                self.give_place_back();
            }
        }
        Ok(())
    }

    fn give_place_back(&self) {
        if let Some(release) = self.life.release_tunnel {
            release();
        }
    }

    /// The connection is over: every WebSocket's handler is told (its reads and writes fail from now on), and its
    /// places are given back when its thread has ended. This waits for the handlers, as the connection's thread
    /// of a WebSocket over HTTP/1.1 runs its handler to the end.
    fn end_tunnels(&mut self) {
        for tunnel in self.tunnels.values() {
            tunnel.pipe.cut();
        }
        for tunnel in std::mem::take(&mut self.tunnels).into_values() {
            tunnel.pipe.wait();
            self.give_place_back();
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
                match request_with(headers.into_iter().map(|it| (it.name, it.value)), self.life.can_switch) {
                    Err(Bad::Malformed) => self.conn.reset(stream, ErrorCode::PROTOCOL_ERROR),
                    Err(Bad::Answer(response)) => self.todo.push_back(Task::Send { stream, response, head, stop_body: !end_stream }),
                    // The handshake of a WebSocket (RFC 8441): it is answered when its turn comes (`connect`), and
                    // what the client sends meanwhile is kept, not taken for a request's body.
                    Ok((request, _)) if is_handshake(&request) => {
                        self.early.insert(stream, Vec::new());
                        self.todo.push_back(Task::Run { stream, request, body: Vec::new() });
                    }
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
                // A WebSocket's bytes are released when its handler has read them (`pump`), and those that come
                // before the answer when the answer is known.
                if let Some(tunnel) = self.tunnels.get(&stream) {
                    tunnel.pipe.push(&data, end_stream);
                    return Ok(());
                }
                if let Some(early) = self.early.get_mut(&stream) {
                    early.extend_from_slice(&data);
                    return Ok(());
                }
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
                // A handshake that is followed by a second head, before it is answered, is no tunnel.
                if let Some(early) = self.early.remove(&stream) {
                    self.conn.release(stream, early.len() as u32).map_err(broken)?;
                    self.todo.retain(|task| stream != task.stream());
                    self.conn.reset(stream, ErrorCode::PROTOCOL_ERROR);
                }
            }
            Event::Reset { stream, .. } => {
                self.open.remove(&stream);
                self.todo.retain(|task| task.stream() != stream);
                if let Some(early) = self.early.remove(&stream) {
                    self.conn.release(stream, early.len() as u32).map_err(broken)?;
                }
                // The handler is told, and what it has not read is released by `pump`. The WebSocket keeps its
                // places until the handler's thread has ended.
                if let Some(tunnel) = self.tunnels.get_mut(&stream) {
                    tunnel.pipe.cut();
                    tunnel.closed = true;
                }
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
            Task::Run { stream, request, .. } if self.early.contains_key(&stream) => self.connect(stream, &request),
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

    /// Answers the handshake of a WebSocket (RFC 8441 section 5): the request is routed as the `GET` that it
    /// stands for. If the handler switches protocols (a `101` with a takeover, as over HTTP/1.1) and there is a
    /// place, the answer goes out with the status 200, the stream becomes a tunnel, and what the handler handed
    /// over runs on a thread of its own with the bytes that came early. Any other answer is sent as it is and
    /// the stream is closed, but for one: a 2xx would tell the client that its tunnel is open (section 5), so a
    /// 2xx (or a 1xx) of a handler that did not switch is a 501.
    fn connect(&mut self, stream: u32, request: &Request) -> io::Result<()> {
        let early = self.early.remove(&stream).unwrap_or_default();
        let held = early.len() as u32;
        // The client has ended its side already: there is nothing to tunnel.
        let response = if self.conn.state(stream) != State::Open {
            Response::text(400, "a WebSocket's stream must stay open")
        } else {
            answer_of(self.router, self.life.peer, request, &[])
        };
        let refusal = match () {
            _ if !response.is_switching() && response.status < 300 => Some(Response::text(501, "this is not a WebSocket")),
            _ if !response.is_switching() => Some(response.clone()),
            _ if self.life.stopping.load(Ordering::SeqCst) => Some(Response::text(503, "cannot switch protocols now")),
            _ if self.tunnels.len() >= MAX_TUNNELS => Some(Response::text(503, "too many WebSockets on this connection")),
            _ if self.life.reserve_tunnel.is_some_and(|reserve| !reserve()) => Some(Response::text(503, "too many switched connections")),
            _ => None,
        };
        // From here on a place among the switched connections is held, unless there is a refusal.
        let started = match (&refusal, response.take_over()) {
            (Some(_), _) => None,
            (None, None) => Some(Err(Response::text(500, "internal server error"))),
            (None, Some(then)) => {
                let pipe = Arc::new(Pipe::default());
                Some(tunnel::start(&pipe, then, early, self.life.timeout).map(|()| pipe).map_err(|_| Response::text(503, "busy")))
            }
        };
        let pipe = match started {
            Some(Ok(pipe)) => pipe,
            refused => {
                if refused.is_some() {
                    self.give_place_back();
                }
                let response = refused.and_then(Result::err).or(refusal).expect("one of the two");
                self.conn.release(stream, held).map_err(broken)?;
                self.respond(stream, response, false)?;
                // The client may still send: it is stopped, as a request's body is after an early answer.
                if self.conn.state(stream) == State::HalfClosedLocal {
                    self.conn.reset(stream, ErrorCode::NO_ERROR);
                }
                return Ok(());
            }
        };
        // The handler's `101` is the 200 of HTTP/2, and `Sec-WebSocket-Accept` answers a key that HTTP/2 has not.
        let mut fields = vec![Header::new(b":status", b"200")];
        let kept = fields_of(&response).into_iter().filter(|(name, _)| name != "sec-websocket-accept");
        fields.extend(kept.map(|(name, value)| Header::new(name.as_bytes(), value.as_bytes())));
        let sent = self.conn.send_headers(stream, &fields, false);
        // (The stream was open a moment ago, and nothing was read since.)
        let open = sent.is_ok() && self.conn.tunnel(stream);
        if !open {
            pipe.cut();
        }
        // The handler has the early bytes: the stream's window opens for them.
        let released = self.conn.release(stream, held);
        self.tunnels.insert(stream, Tunnel { pipe, closed: !open, stalled: None, ended: None });
        match sent {
            Err(e @ FrameError::Connection(_)) => return Err(broken(e)),
            _ => released.map_err(broken)?,
        }
        self.flush()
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
            self.wait(deadline)?;
            // (An answer that waits for the client does not hold up the WebSockets beside it.)
            self.pump()?;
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
    // The handshake of a WebSocket over HTTP/2 goes to the route of the `GET` that it stands for (RFC 8441 section 5).
    let method = if request.method == "HEAD" || is_handshake(request) { "GET" } else { request.method.as_str() };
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
    request_with(headers, false)
}

/// The name of the field that a WebSocket's handshake over HTTP/2 has (RFC 8441 section 4). No field of HTTP/1.1
/// has it, since it is not a token, and no other request of HTTP/2 keeps a pseudo-field.
const PROTOCOL: &str = ":protocol";

/// Whether `request` is the handshake of a WebSocket over HTTP/2, as `request_with` makes it: the `CONNECT` with
/// `:protocol: websocket`. (No other `CONNECT` becomes a request.)
fn is_handshake(request: &Request) -> bool {
    request.method == "CONNECT" && request.headers.iter().any(|(name, value)| name == PROTOCOL && value == "websocket")
}

/// `request_of`, and with `connect_protocol` (the client was sent SETTINGS_ENABLE_CONNECT_PROTOCOL) also the
/// `CONNECT` of RFC 8441 section 4. A `:protocol` is malformed unless the setting was sent, the method is
/// `CONNECT`, and `:scheme` and `:path` are there, which a `CONNECT` otherwise must not have. The request it makes
/// has the method `CONNECT`, the path and the host of any request, and `:protocol` as a field, which is how a
/// handler (and `ws::handshake::accept`) knows it. A protocol other than `websocket` is answered 501.
fn request_with(headers: impl IntoIterator<Item = (Vec<u8>, Vec<u8>)>, connect_protocol: bool) -> Result<(Request, Option<usize>), Bad> {
    let (mut method, mut scheme, mut path, mut authority, mut protocol) = (None, None, None, None, None);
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
                "protocol" if connect_protocol => &mut protocol,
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
    if protocol.is_some() && method.as_deref() != Some("CONNECT") {
        return Err(Bad::Malformed);
    }
    if method.as_deref() == Some("CONNECT") && protocol.is_none() {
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
    if protocol.as_ref().is_some_and(|protocol| protocol != "websocket") {
        return Err(Bad::Answer(Response::text(501, "this protocol is not supported")));
    }
    let mut all = vec![("host".to_string(), host)];
    all.extend(protocol.map(|protocol| (PROTOCOL.to_string(), protocol)));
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
