//! `server`: the I/O half of the Rattle back end. See issue #69 (B1).
//!
//! Owns: the socket. It reads a request, routes it with `http::router`,
//! calls the handler and writes the response, and does so again while the
//! connection may be kept (RFC 9112 section 9.3). What HTTP decides is in
//! the pure `http` crate; what stays here is trusted I/O, kept small so it
//! is easy to read.
//!
//! The properties it keeps, tested in `tests.rs`: a refused head gets its
//! status (400, 431, 501, 505) and the handler never runs; a body larger
//! than `MAX_BODY` gets 413 before it is read (a chunked one, as soon as it
//! passes it), and a chunked body is decoded in full, with its trailers
//! dropped, before the handler runs; an unknown path gets 404 and
//! a known path with another method gets 405 with `Allow`; a handler that
//! panics gets 500 and the server keeps serving (under rustc only: a
//! program built with Rattle aborts on a panic, so a handler that can fail
//! returns `Err(Failure)` through `fallible`, which gets the same 500 under
//! both); past `MAX_CONNECTIONS`
//! open at once (not counting the switched ones, which have `MAX_UPGRADED` of
//! their own), a new connection gets 503 at once; an HTTP/1.1 connection
//! serves up to `MAX_REQUESTS` requests, one after the other, and answers
//! pipelined ones in order; it closes, and says `Connection: close`, after
//! `Connection: close` or HTTP/1.0, after a body that ends with the
//! connection (`Response::until_close`), after a refused request, a request
//! whose body was not read in full, a panic, the last allowed request or
//! `TIMEOUT` of silence, so no body is ever parsed as the next request;
//! a request (head and body) that is not read in full within `TIMEOUT` of its
//! first byte, and a response (or one piece of a streamed one) that is not
//! written in full within `TIMEOUT`, close the connection too, however
//! slowly the client keeps sending or reading: the timeout of a socket
//! counts each wait, not the whole operation, so the deadline is kept here;
//! a client that still sends when it has its last answer gets that answer whole
//! and then a clean end: the write side is shut down, and what comes is read
//! and dropped for at most `DRAIN_TIME` and `MAX_DRAIN` bytes (`Drain`,
//! the tests in `tests/drain.rs`);
//! `HEAD` is answered as `GET` without the body. An HTTP/1.1 request with
//! `Expect: 100-continue` gets `100 Continue` before its body is read, unless
//! it is answered at once with its final status (413, 404, 405) or some of
//! its body has come already, so a client that waits for the 100 never
//! waits out `TIMEOUT` (RFC 9110 section 10.1.1). A streamed response
//! (`Response::streaming`) is written piece by piece, chunked for HTTP/1.1
//! and until the connection closes for HTTP/1.0, with no body for `HEAD`,
//! 204 and 304; if a piece fails (an error or a panic) no end is written and
//! the connection closes, so the body is cut, never complete. A streamed
//! response of known length (`Response::streaming_sized`) is written as it
//! is, and exactly that long: pieces that end short of the length, or would
//! run past it, cut the body and close the connection, so the client sees
//! a short body (or none) against its `Content-Length`, never a wrong one.
//!
//! A handler must return an error, not panic. What is said here of a panic
//! holds under rustc only: a program built with Rattle aborts on a panic, so
//! one bad request would end the server (issue #1162).
//!
//! A shortage of the system costs the connection that meets it, never the
//! server: an `accept` that fails (no file descriptors left, no memory) is
//! tried again after `ACCEPT_WAIT`, and a connection for which no thread can
//! be started is answered 503 and gives its place back. Only
//! `ACCEPT_FAILURES` failed accepts in a row, a minute, end `serve`, with the
//! last error.
//!
//! The same port speaks HTTP/2 with prior knowledge (RFC 9113 section 3.3),
//! chosen by the first 24 bytes (`h2.rs` has the rules and the tests in
//! `tests/h2.rs`): the client preface means HTTP/2, anything else is
//! HTTP/1.1 as above. A handler is the same for both.
//!
//! `Server` adds a clean stop (issue #279). `Stopper::stop(deadline)`, from
//! any thread, refuses new connections from then on (the listener is
//! closed), closes a connection that is waiting for a request within
//! `IDLE_TICK`, finishes a request in hand and answers it with
//! `Connection: close` (pipelined requests behind it are not started), and
//! cuts off what is still open at `deadline`, saying how many in its
//! `Report`. `serve` returns after that. How it wakes `accept`: a connection
//! to the listener's own address (loopback for 0.0.0.0 and ::). That fails
//! only when nothing can connect there, and `Report::woken` says so. A full
//! connection limit does not matter, the stop is checked before the limit.
//! (The async mode needs no such connection, its tasks are woken.)
//!
//! A `Transport` is what `Server<T>` leaves open: how a socket becomes the stream that requests are read from
//! (`Plain` is the socket itself; the `https` crate has TLS). `Transport::accept` runs on the connection's own
//! thread before its first request, with a deadline of `HANDSHAKE_TIMEOUT` in total. For a transport that is not
//! `RAW`, at most `MAX_HANDSHAKES` connections are in `accept` at once (a new one is closed at once, with no
//! answer, since its protocol has not begun), a connection that fails is closed and counted
//! (`Stopper::handshakes`), a `stop` cuts the ones that are still in `accept` at once, and a connection that is
//! turned away for the limit of `MAX_CONNECTIONS` is closed, not answered in HTTP. For `Plain` none of this is
//! there: it behaves as it did before the trait. A `101` works on every transport: the stream (a `Wire`) is
//! what `Response::switching` hands over.
//!
//! One case is lost on purpose: a request still in transit at the very
//! moment of the stop may be dropped, as if it had come a moment later.
//!
//! `Server::serve_async` (issue #270, `asynch.rs`) serves the same requests with the same answers, limits and
//! timeouts on a fixed number of threads, `loops + workers` of its `AsyncConfig`, however many connections are
//! open: the event loops of `runtime` wait for all of them, and a handler runs on a worker. `serve` stays as it is,
//! one thread per connection. Plain HTTP only, since a `Transport` sets a connection up with blocking calls.

#[cfg(any(unix, windows))]
mod asynch;
#[cfg(any(unix, windows))]
pub use asynch::{serve_async, AsyncConfig, MAX_ASYNC_CONNECTIONS};

mod h2;
mod tunnel;

pub use h2::{answer_of, fields_of, request_of, Bad, MAX_STREAMS, MAX_TUNNELS};

use http::chunked::{self, Decoder};
use http::request::{parse, Framing, Parsed, Refused, Request, MAX_HEAD};
use http::response::{Response, Takeover, Wire, LAST_CHUNK};
use http::router::{Found, Router};
use std::cell::Cell;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, Shutdown as How, SocketAddr, TcpListener, TcpStream};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The largest body a request may carry.
pub const MAX_BODY: usize = 1024 * 1024;
/// How many connections may be open at once.
pub const MAX_CONNECTIONS: usize = 256;
/// How many connections that a `101` handed over may be open at once. They
/// do not count in `MAX_CONNECTIONS`, so that connections that stay open for
/// hours cannot use up the room for plain requests; past this a switch is
/// refused with a 503.
pub const MAX_UPGRADED: usize = 256;
/// How many requests one connection may carry before it is closed.
pub const MAX_REQUESTS: usize = 100;
/// How long the accept loop waits after an `accept` that failed (no file
/// descriptors left, no memory) before it tries again: the connections that
/// are open give theirs back as they end.
const ACCEPT_WAIT: Duration = Duration::from_millis(100);
/// How many `accept`s in a row may fail before the loop gives up and `serve`
/// returns the error: a minute, which no shortage of descriptors lasts, but a
/// listener that is broken for good does.
const ACCEPT_FAILURES: u32 = 600;
/// How long a slow client may take to send one request or to read one
/// response (one piece of a streamed one), each as a whole, and how long a
/// kept connection may sit idle between requests.
pub const TIMEOUT: Duration = Duration::from_secs(10);

/// How long a connection of a transport that is not [`Transport::RAW`] may take to be set up (for TLS: the
/// handshake), as a total from the start of its thread. The transport is given the time (`accept`'s deadline), and
/// the connection is closed if it is not done.
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// How many connections of a transport that is not [`Transport::RAW`] may be between `accept` and the end of
/// `Transport::accept` at once. They count in `MAX_CONNECTIONS` too. A client that is slow to set up a connection
/// can then take only this many of the places, and established connections keep theirs. One more is closed at once.
pub const MAX_HANDSHAKES: usize = 64;

/// How long a connection that is over is still read from after its last answer, in all: see `Drain`.
const DRAIN_TIME: Duration = Duration::from_secs(2);
/// The most bytes that are read, and thrown away, in that time.
const MAX_DRAIN: usize = 8 * MAX_BODY;
/// How many connections that were turned away with a 503 may be drained at once. They have no place among the
/// open ones, so they have this limit of their own; one more is closed after what has already come is read.
const MAX_DRAINS: usize = 64;

/// What a handler is given.
pub struct Call<'a> {
    pub request: &'a Request,
    /// The `:name` parts of the route, decoded.
    pub params: Vec<(String, String)>,
    pub body: &'a [u8],
    /// The client's address, when the stream is a socket (`serve`), and
    /// `None` for `handle` on a stream of another kind.
    pub peer: Option<SocketAddr>,
}

impl Call<'_> {
    pub fn param(&self, name: &str) -> Option<&str> {
        self.params.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

/// Answers one request. It must return an error (a 500, say), not panic: under
/// Rattle a panic ends the program.
pub type Handler = Box<dyn Fn(&Call) -> Response + Send + Sync>;

mod fallible;
pub use fallible::{fallible, Failure};

/// How often a connection that waits for a new request looks at whether the
/// server is stopping. This is the longest an idle connection outlives a stop.
const IDLE_TICK: Duration = Duration::from_millis(50);
/// How long `Stopper::stop` tries to reach the listener, and how long it then
/// waits for the accept loop to end if it could not.
const WAKE_TIMEOUT: Duration = Duration::from_secs(5);

/// What `Stopper::stop` found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Report {
    /// Connections that were still open at the deadline and were cut off.
    pub cut_off: usize,
    /// The accept loop ended. False only when `stop` could not connect to the
    /// listener, so the loop waits for the next connection from anyone. (The
    /// async mode needs no connection: its accept tasks are woken.)
    pub woken: bool,
}

struct State {
    /// Connections open now. Those that are not switched are what
    /// `MAX_CONNECTIONS` limits.
    open: usize,
    /// Of `open`, the ones that a `101` handed over (or is about to): what
    /// `MAX_UPGRADED` limits.
    switched: usize,
    /// WebSockets over HTTP/2 (RFC 8441), each with a thread of its own: they share `MAX_UPGRADED` with the
    /// switched connections. Their connections are not switched: one still serves requests, and is one of
    /// `MAX_CONNECTIONS`. (Always 0 in the async mode, which has no HTTP/2.)
    tunnels: usize,
    /// The accept loop still owns the listener.
    accepting: bool,
    next: u64,
    /// Of `open`, the ones that are being set up by `Transport::accept`: what `MAX_HANDSHAKES` limits.
    handshaking: usize,
    /// Each open connection, shared with its thread, to cut it off at a
    /// deadline. One socket, so no second file descriptor per connection.
    conns: Vec<Conn>,
    /// Set when `stop` is done, which is when `serve` may return.
    report: Option<Report>,
}

/// An open connection, as `stop` sees it.
struct Conn {
    id: u64,
    handle: Handle,
    /// Still in `Transport::accept`: `stop` cuts it at once, since it has no request to finish.
    handshaking: bool,
}

/// How `stop` reaches a connection.
enum Handle {
    /// One thread per connection: the socket, which `stop` shuts down.
    Socket(Arc<TcpStream>),
    /// The async mode: the connection's task, which `stop` wakes and tells to end.
    #[cfg(any(unix, windows))]
    Task(Arc<asynch::Gate>),
}

impl Conn {
    fn cut(&self) {
        match &self.handle {
            Handle::Socket(socket) => {
                let _ = socket.shutdown(How::Both);
            }
            #[cfg(any(unix, windows))]
            Handle::Task(gate) => gate.cut(),
        }
    }
}

struct Shared {
    stopping: AtomicBool,
    /// How many `Transport::accept` calls failed, and how many connections were closed at once for
    /// `MAX_HANDSHAKES`.
    failed: AtomicU64,
    refused: AtomicU64,
    state: Mutex<State>,
    changed: Condvar,
    /// Where `stop` connects to wake the `accept` of the thread mode.
    wake: Vec<SocketAddr>,
    /// The accept tasks of the async mode (`serve_async`), which `stop` wakes without a connection.
    #[cfg(any(unix, windows))]
    acceptors: Mutex<Vec<Arc<asynch::Gate>>>,
    /// Threads that the async mode runs now.
    threads: AtomicUsize,
    /// Connections that were turned away and are being drained: what `MAX_DRAINS` limits.
    drains: AtomicUsize,
    /// Test seam: how many of the next accepts of the async mode fail as if no descriptor were left.
    #[cfg(test)]
    fail_accepts: std::sync::atomic::AtomicU32,
    /// Test seam: no thread can be started for a switched connection of the async mode.
    #[cfg(test)]
    fail_switches: AtomicBool,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn stopping(&self) -> bool {
        self.stopping.load(Ordering::SeqCst)
    }
}

/// What a connection is made of between the socket and the requests: the one thing that differs between plain HTTP
/// and HTTPS. `Server<T>` accepts sockets, counts and limits connections, times requests and stops; a `Transport`
/// turns a socket into the stream that requests are read from and answers are written to.
///
/// What a transport may rely on: `accept` runs on the connection's own thread, once per connection, before its
/// first request. The server sets the socket's timeouts itself afterwards (and at each request), and `stop` cuts
/// the socket at a deadline, so a stream that shares the socket sees `TimedOut`, `WouldBlock` or an end as any
/// stream of a socket does, and must keep what it has read so far when a call is tried again (the server's own
/// ticks of `IDLE_TICK` read with a short timeout and try again).
pub trait Transport: Send + Sync + 'static {
    /// What a connection reads requests from and writes answers to once it is set up. A `Wire` because a `101`
    /// hands it over as it is, with the timeouts of the socket under it (which `stop` cuts).
    type Stream: Wire + 'static;

    /// The stream is the socket itself: nothing is set up before the first request, and its bytes are the socket's.
    /// Then there is no handshake to time or to limit (`HANDSHAKE_TIMEOUT` and `MAX_HANDSHAKES` do not apply, a
    /// connection that is turned away is answered with its 503). A transport that sets something up, or changes the
    /// bytes, is not raw.
    const RAW: bool;

    /// Sets the connection up, on its own thread. It must be done by `deadline`, which is a total (the time left
    /// is what each wait is given), or fail with `TimedOut`. An `Err` closes the connection and is counted in
    /// `Stopper::handshakes`; nothing else is done for it, so the transport sends whatever its protocol says (an
    /// alert) before it returns. A panic is an `Err`. Whatever timeouts it leaves on the socket, the server sets
    /// its own (`TIMEOUT`) when `accept` is done.
    fn accept(&self, socket: &Arc<TcpStream>, deadline: Instant) -> io::Result<Self::Stream>;

    /// Whether what a client sends and reads is protected on the way (`Server::is_secure`). The server does
    /// nothing with it: a program that sets `Secure` on cookies, or redirects to `https://`, asks.
    fn is_secure(&self) -> bool;

    /// Whether `stream`, once set up, was agreed by the transport itself to carry HTTP/2: for TLS, the ALPN name
    /// `h2` (RFC 9113 sections 3.2 and 9.2). Then the server runs HTTP/2 on it at once, with no look for the
    /// client preface (a cleartext port has to look: section 3.3, and only a `RAW` transport does), and a
    /// client that does not send the preface is a connection error (section 3.4). HTTP/1.1 otherwise.
    fn speaks_http2(&self, _stream: &Self::Stream) -> bool {
        false
    }

    /// Ends a connection whose last answer broke off, or that failed: the client must be able to tell that end from
    /// the end of a whole answer, which dropping `stream` says. (A body with no length and no chunks ends where the
    /// connection does.) So a transport with a goodbye of its own, such as the `close_notify` of TLS, leaves it out
    /// here. One without drops the stream.
    fn abandon(&self, stream: Self::Stream);
}

/// Plain HTTP: the socket as it is.
pub struct Plain;

/// The stream of [`Plain`]: the socket, read and written through a shared reference.
pub struct PlainStream(Arc<TcpStream>);

impl Read for PlainStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        (&*self.0).read(buf)
    }
}

impl Write for PlainStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        (&*self.0).write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        (&*self.0).flush()
    }
}

impl Wire for PlainStream {
    fn set_read_timeout(&self, wait: Option<Duration>) -> io::Result<()> {
        self.0.set_read_timeout(wait)
    }

    fn set_write_timeout(&self, wait: Option<Duration>) -> io::Result<()> {
        self.0.set_write_timeout(wait)
    }
}

impl Transport for Plain {
    type Stream = PlainStream;
    const RAW: bool = true;

    fn accept(&self, socket: &Arc<TcpStream>, _deadline: Instant) -> io::Result<PlainStream> {
        Ok(PlainStream(Arc::clone(socket)))
    }

    fn is_secure(&self) -> bool {
        false
    }

    // (a socket has one way to end)
    fn abandon(&self, stream: PlainStream) {
        drop(stream);
    }
}

/// A listener ready to serve. Take a `Stopper` from it before `serve`, and
/// give that to whatever decides when to stop (a signal thread, a test).
/// `Server` is plain HTTP; `Server::with_transport` serves another transport
/// (the `https` crate has TLS).
pub struct Server<T: Transport = Plain> {
    listener: TcpListener,
    shared: Arc<Shared>,
    transport: Arc<T>,
}

/// Asks a running `Server` to stop. Clone it and use it from any thread.
#[derive(Clone)]
pub struct Stopper(Arc<Shared>);

/// What `Stopper::handshakes` counts, from the start of the server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Handshakes {
    /// Connections whose `Transport::accept` returned an error or panicked.
    pub failed: u64,
    /// Connections closed at once because `MAX_HANDSHAKES` were being set up already.
    pub refused: u64,
}

impl Server {
    /// A plain HTTP server.
    pub fn new(listener: TcpListener) -> io::Result<Server> {
        Server::with_transport(listener, Plain)
    }
}

impl<T: Transport> Server<T> {
    pub fn with_transport(listener: TcpListener, transport: T) -> io::Result<Server<T>> {
        let local = listener.local_addr()?;
        // A listener on 0.0.0.0 or :: has no address to connect to; its own
        // machine is reached by loopback.
        let wake = match local.ip() {
            ip if !ip.is_unspecified() => vec![local],
            IpAddr::V4(_) => vec![SocketAddr::new(Ipv4Addr::LOCALHOST.into(), local.port())],
            IpAddr::V6(_) => vec![
                SocketAddr::new(Ipv6Addr::LOCALHOST.into(), local.port()),
                SocketAddr::new(Ipv4Addr::LOCALHOST.into(), local.port()),
            ],
        };
        let state = State { open: 0, switched: 0, tunnels: 0, handshaking: 0, accepting: true, next: 0, conns: Vec::new(), report: None };
        let shared = Shared {
            stopping: AtomicBool::new(false),
            failed: AtomicU64::new(0),
            refused: AtomicU64::new(0),
            state: Mutex::new(state),
            changed: Condvar::new(),
            wake,
            #[cfg(any(unix, windows))]
            acceptors: Mutex::new(Vec::new()),
            threads: AtomicUsize::new(0),
            drains: AtomicUsize::new(0),
            #[cfg(test)]
            fail_accepts: std::sync::atomic::AtomicU32::new(0),
            #[cfg(test)]
            fail_switches: AtomicBool::new(false),
        };
        Ok(Server { listener, shared: Arc::new(shared), transport: Arc::new(transport) })
    }

    pub fn stopper(&self) -> Stopper {
        Stopper(Arc::clone(&self.shared))
    }

    /// Whether the transport protects the connection (see `Transport::is_secure`).
    pub fn is_secure(&self) -> bool {
        self.transport.is_secure()
    }

    /// Serves `router` until `Stopper::stop` has finished (then `Ok`), or
    /// until `ACCEPT_FAILURES` accepts in a row have failed (then the last
    /// error is returned: the listener is broken, not short of descriptors).
    /// One thread per connection.
    pub fn serve(self, router: Router<Handler>) -> io::Result<()> {
        let Server { listener, shared, transport } = self;
        let router = Arc::new(router);
        let result = accept_loop(&listener, &router, &shared, &transport);
        // Close the listener before telling anyone: from here on a new
        // connection is refused by the system, not left in its queue.
        drop(listener);
        shared.state().accepting = false;
        shared.changed.notify_all();
        result?;
        let mut state = shared.state();
        while state.report.is_none() {
            state = shared.changed.wait(state).unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        Ok(())
    }
}

/// Starts a thread for one connection: `Err` when the system has none to give.
type Spawn<'a> = &'a dyn Fn(Box<dyn FnOnce() + Send>) -> io::Result<()>;

fn new_thread(job: Box<dyn FnOnce() + Send>) -> io::Result<()> {
    std::thread::Builder::new().spawn(job).map(drop)
}

/// How the accept loop answers an `accept` that fails.
#[derive(Clone, Copy)]
struct Patience {
    wait: Duration,
    failures: u32,
}

/// The end of a connection after its last answer (RFC 9112 section 9.6). A socket that is closed while bytes of
/// the client are unread sends a reset, and a reset makes the client's system throw away what it has not taken
/// yet: the end of the answer, or all of it. So the write side is shut down first, which tells the client that no
/// more comes, and what still arrives is read and thrown away until the client closes, or `DRAIN_TIME` or
/// `MAX_DRAIN` is used up, whichever is first. A stop shortens it to one `IDLE_TICK`.
struct Drain {
    until: Instant,
    /// How many bytes may still be read.
    left: usize,
    /// The longest single wait: how soon a stop is seen by one whom nothing wakes for it.
    tick: Duration,
    stopping: bool,
}

impl Drain {
    fn new(time: Duration, bytes: usize) -> Drain {
        Drain { until: Instant::now() + time, left: bytes, tick: IDLE_TICK, stopping: false }
    }

    /// How long the next read may wait, or None: it is over.
    fn wait(&mut self, stopping: bool) -> Option<Duration> {
        let now = Instant::now();
        if stopping && !self.stopping {
            self.stopping = true;
            self.until = self.until.min(now + IDLE_TICK);
        }
        let left = self.until.saturating_duration_since(now);
        (self.left > 0 && !left.is_zero()).then(|| left.min(self.tick))
    }
}

/// Ends `socket` as `Drain` says. The caller closes it afterwards.
fn drain(socket: &TcpStream, stopping: &AtomicBool) {
    if socket.shutdown(How::Write).is_ok() {
        let set_timeout = |wait| {
            let _ = socket.set_read_timeout(Some(wait));
        };
        discard(&mut &*socket, &set_timeout, stopping, Drain::new(DRAIN_TIME, MAX_DRAIN));
    }
}

/// Reads and throws away what comes, as long as `drain` allows.
fn discard(stream: &mut impl Read, set_timeout: &dyn Fn(Duration), stopping: &AtomicBool, mut drain: Drain) {
    let mut chunk = [0u8; 4096];
    while let Some(wait) = drain.wait(stopping.load(Ordering::SeqCst)) {
        set_timeout(wait);
        let most = drain.left.min(chunk.len());
        match stream.read(&mut chunk[..most]) {
            Ok(0) => return,
            Ok(n) => drain.left -= n,
            Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
            Err(_) => return,
        }
    }
}

/// The end of a connection that cannot be waited for: what has already come is read, at most 64 KiB of it.
fn sweep(socket: &TcpStream) {
    if socket.shutdown(How::Write).is_err() || socket.set_nonblocking(true).is_err() {
        return;
    }
    let mut chunk = [0u8; 4096];
    for _ in 0..16 {
        if !matches!((&*socket).read(&mut chunk), Ok(n) if n > 0) {
            return;
        }
    }
}

/// One of the places of `MAX_DRAINS`, given back when it is dropped.
struct DrainPlace(Arc<Shared>);

impl DrainPlace {
    fn take(shared: &Arc<Shared>) -> Option<DrainPlace> {
        // (Counted first, and given back by the drop when it was one too many.)
        let before = shared.drains.fetch_add(1, Ordering::SeqCst);
        let place = DrainPlace(Arc::clone(shared));
        (before < MAX_DRAINS).then_some(place)
    }
}

impl Drop for DrainPlace {
    fn drop(&mut self) {
        self.0.drains.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Turns a connection away. A raw transport answers it in HTTP; any other would only send bytes that its own
/// protocol cannot read, so the socket is closed at once. The accept loop does not wait for the client: the
/// connection is drained on a thread of its own, or only swept when there is no place or no thread for that. At a
/// stop the loop takes no more connections, and `serve` may return and the program end before such a thread is
/// done, so the last one is drained here, for the one `IDLE_TICK` that a stop leaves.
fn turn_away<T: Transport>(socket: &Arc<TcpStream>, response: Response, shared: &Arc<Shared>) {
    if !T::RAW {
        return;
    }
    // (This short answer fits in the empty buffer of a new connection, so it cannot wait for a slow reader.)
    let _ = (&**socket).write_all(&closing(response).to_bytes());
    if shared.stopping() {
        return drain(socket, &shared.stopping);
    }
    let drained = DrainPlace::take(shared).is_some_and(|place| {
        let socket = Arc::clone(socket);
        new_thread(Box::new(move || drain(&socket, &place.0.stopping))).is_ok()
    });
    if !drained {
        sweep(socket);
    }
}

fn accept_loop<T: Transport>(listener: &TcpListener, router: &Arc<Router<Handler>>, shared: &Arc<Shared>, transport: &Arc<T>) -> io::Result<()> {
    let patience = Patience { wait: ACCEPT_WAIT, failures: ACCEPT_FAILURES };
    accept_connections(&mut || listener.accept().map(|(stream, _)| stream), &new_thread, patience, router, shared, transport)
}

/// Takes connections from `accept` and gives each a thread from `spawn`, until
/// the server stops. A shortage of the system (no descriptor for the new
/// connection, no thread for it) costs that connection, never the server: an
/// `accept` that fails is tried again after `patience.wait`, and a connection
/// that gets no thread is answered 503 (turned away, for a transport that is
/// not raw). Only `patience.failures` failed `accept`s in a row end the loop,
/// with the last error.
fn accept_connections<T: Transport>(
    accept: &mut dyn FnMut() -> io::Result<TcpStream>,
    spawn: Spawn,
    patience: Patience,
    router: &Arc<Router<Handler>>,
    shared: &Arc<Shared>,
    transport: &Arc<T>,
) -> io::Result<()> {
    let mut failed = 0;
    loop {
        let stream = match accept() {
            Ok(stream) => stream,
            // The client went away while it waited, or a signal came: nothing was lost.
            Err(e) if matches!(e.kind(), ErrorKind::Interrupted | ErrorKind::ConnectionAborted | ErrorKind::ConnectionReset) => continue,
            Err(e) => {
                if shared.stopping() {
                    return Ok(());
                }
                failed += 1;
                if failed > patience.failures {
                    return Err(e);
                }
                std::thread::sleep(patience.wait);
                continue;
            }
        };
        failed = 0;
        // A connection that cannot be set up (its peer may have gone already,
        // which some systems report here) is dropped, and the loop goes on.
        if stream.set_read_timeout(Some(TIMEOUT)).and_then(|()| stream.set_write_timeout(Some(TIMEOUT))).is_err() {
            continue;
        }
        let socket = Arc::new(stream);
        // Counted under the lock that `stop` also takes, after it has set the
        // flag: a connection is either refused here or counted before `stop`
        // looks, never missed in between.
        let mut state = shared.state();
        if shared.stopping() {
            drop(state);
            // This is `stop`'s own wake-up, or a client that came too late.
            turn_away::<T>(&socket, Response::text(503, "shutting down"), shared);
            return Ok(());
        }
        if state.open.saturating_sub(state.switched) >= MAX_CONNECTIONS {
            drop(state);
            turn_away::<T>(&socket, Response::text(503, "busy"), shared);
            continue;
        }
        if !T::RAW && state.handshaking >= MAX_HANDSHAKES {
            drop(state);
            shared.refused.fetch_add(1, Ordering::SeqCst);
            continue;
        }
        let cut = Arc::clone(&socket);
        let id = state.next;
        state.next += 1;
        state.open += 1;
        if !T::RAW {
            state.handshaking += 1;
        }
        state.conns.push(Conn { id, handle: Handle::Socket(cut), handshaking: !T::RAW });
        drop(state);
        let (router, shared, transport) = (Arc::clone(router), Arc::clone(shared), Arc::clone(transport));
        let (refuse, server) = (Arc::clone(&socket), Arc::clone(&shared));
        let job = move || {
            let reserved = serve_connection(&socket, &router, &shared, &*transport, id);
            let mut state = shared.state();
            state.open -= 1;
            if reserved {
                state.switched -= 1;
            }
            state.conns.retain(|conn| conn.id != id);
            drop(state);
            shared.changed.notify_all();
        };
        if spawn(Box::new(job)).is_err() {
            // No thread to serve it: give its place back (a stop waits for the
            // open ones to end; the handshake was never begun) and tell the
            // client, as for a full house.
            let mut state = server.state();
            state.open -= 1;
            if !T::RAW {
                state.handshaking -= 1;
            }
            state.conns.retain(|conn| conn.id != id);
            drop(state);
            server.changed.notify_all();
            turn_away::<T>(&refuse, Response::text(503, "busy"), &server);
        }
    }
}

/// One connection, from its thread's start to its end. True if it took one of the places of `MAX_UPGRADED`, which
/// the caller gives back with the connection's own.
fn serve_connection<T: Transport>(socket: &Arc<TcpStream>, router: &Router<Handler>, shared: &Shared, transport: &T, id: u64) -> bool {
    let Some(mut stream) = set_up(socket, shared, transport, id) else { return false };
    let set_timeout = |wait| {
        let _ = socket.set_read_timeout(Some(wait));
    };
    let set_write_timeout = |wait| {
        let _ = socket.set_write_timeout(Some(wait));
    };
    // Whether this connection took one of the places of `MAX_UPGRADED`.
    let reserved = Cell::new(false);
    let reserve = || {
        let mut state = shared.state();
        let free = state.switched + state.tunnels < MAX_UPGRADED;
        if free {
            state.switched += 1;
            reserved.set(true);
        }
        free
    };
    // How many of those places the WebSockets of this connection hold, if it speaks HTTP/2. The connection is not
    // switched by them: it still serves requests, and counts as one of `MAX_CONNECTIONS`.
    let tunnels = Cell::new(0usize);
    let reserve_tunnel = || {
        let mut state = shared.state();
        let room = state.tunnels + state.switched < MAX_UPGRADED;
        if room {
            state.tunnels += 1;
            tunnels.set(tunnels.get() + 1);
        }
        room
    };
    let release_tunnel = || {
        if tunnels.get() > 0 {
            shared.state().tunnels -= 1;
            tunnels.set(tunnels.get() - 1);
        }
    };
    // A client that hangs up early is its own problem, not ours.
    let life = Life {
        stopping: &shared.stopping,
        set_timeout: Some(&set_timeout),
        set_write_timeout: Some(&set_write_timeout),
        timeout: TIMEOUT,
        peer: socket.peer_addr().ok(),
        can_switch: true,
        prior_knowledge: T::RAW,
        reserve: Some(&reserve),
        reserve_tunnel: Some(&reserve_tunnel),
        release_tunnel: Some(&release_tunnel),
    };
    // (HTTP/2 ends with its last answer or its GOAWAY, as it does when `run` finds the preface.)
    let ran = if transport.speaks_http2(&stream) { h2::serve(&mut stream, router, &life, Vec::new()).map(|()| End::Answered) } else { run(&mut stream, router, &life) };
    match ran {
        Ok(End::Switch(then, early)) => {
            // The new protocol waits as long as it likes for the peer;
            // a write still may not hang. `stop` cuts it at its deadline
            // (the socket under the stream is the one it cuts).
            let _ = stream.set_read_timeout(None);
            let _ = stream.set_write_timeout(Some(TIMEOUT));
            // A panic there ends this connection, not the count of
            // open ones, which `stop` waits on.
            let _ = catch_unwind(AssertUnwindSafe(move || then(Box::new(stream), early)));
        }
        Ok(End::Answered) => {
            // The transport says goodbye first (TLS: its `close_notify`), while the socket can still be written.
            // The connection keeps its place meanwhile, and a stop that cuts it ends the wait.
            drop(stream);
            drain(socket, &shared.stopping);
        }
        // (What the client has of the answer is worth a drain too.)
        Ok(End::Cut) => {
            transport.abandon(stream);
            drain(socket, &shared.stopping);
        }
        Ok(End::Quiet) => {}
        // Also in the middle of an answer that could not be written.
        Err(_) => transport.abandon(stream),
    }
    // (HTTP/2 gives each WebSocket's place back before it returns; this is for the day that it does not.)
    shared.state().tunnels -= tunnels.get();
    reserved.get()
}

/// `Transport::accept` for one connection, within its `HANDSHAKE_TIMEOUT`: the stream, or None when it failed (it
/// is counted, and its place is free again).
fn set_up<T: Transport>(socket: &Arc<TcpStream>, shared: &Shared, transport: &T, id: u64) -> Option<T::Stream> {
    let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
    let accepted = catch_unwind(AssertUnwindSafe(|| transport.accept(socket, deadline))).unwrap_or_else(|_| Err(io::Error::other("accept panicked")));
    if !T::RAW {
        let mut state = shared.state();
        state.handshaking -= 1;
        if let Some(conn) = state.conns.iter_mut().find(|conn| conn.id == id) {
            conn.handshaking = false;
        }
    }
    match accepted {
        Ok(stream) => {
            if !T::RAW {
                // A transport waits in short steps and leaves its last one on the socket: a write that a read
                // causes (TLS answering a key update) would time out at once. Back to what the accept loop set.
                let _ = socket.set_read_timeout(Some(TIMEOUT));
                let _ = socket.set_write_timeout(Some(TIMEOUT));
            }
            Some(stream)
        }
        Err(_) => {
            shared.failed.fetch_add(1, Ordering::SeqCst);
            None
        }
    }
}

impl Stopper {
    /// True once `stop` was called. A handler may look at it, for instance to
    /// fail a readiness check.
    pub fn is_stopping(&self) -> bool {
        self.0.stopping()
    }

    /// How many threads the async mode (`serve_async`) runs now: its event loops, its workers and one for each
    /// connection that a `101` handed over. Zero for the mode of one thread per connection.
    pub fn async_threads(&self) -> usize {
        self.0.threads.load(Ordering::SeqCst)
    }

    /// How many connections failed to be set up by the transport and how many were turned away for
    /// `MAX_HANDSHAKES`, since the server started. (Always zero for plain HTTP.)
    pub fn handshakes(&self) -> Handshakes {
        Handshakes { failed: self.0.failed.load(Ordering::SeqCst), refused: self.0.refused.load(Ordering::SeqCst) }
    }

    /// Stops the server and waits up to `deadline` for it to finish.
    ///
    /// New connections are refused from now on. A connection waiting for its
    /// next request is closed within `IDLE_TICK`: it looks at the flag, since
    /// Windows can't wake a blocked read from another thread. A request being
    /// read or answered is finished, and its answer says `Connection: close`.
    /// A connection handed over by a `101` (a WebSocket) is not looked at:
    /// it is cut at `deadline` like the rest, unless it ends first.
    /// What is still open when `deadline` ends is cut off, and counted. The
    /// handlers of cut-off connections may still run to their end: when the
    /// program must not wait for them, it exits after `serve` returns.
    ///
    /// Calling it again, from any thread, is harmless.
    pub fn stop(&self, deadline: Duration) -> Report {
        let shared = &*self.0;
        // A deadline past what the clock can hold is none.
        let until = Instant::now().checked_add(deadline);
        // The flag first, then the wake-up: the connection that wakes
        // `accept` must find the flag set.
        shared.stopping.store(true, Ordering::SeqCst);
        // A connection that is still being set up has no request to finish: cut it now, not at the deadline.
        // (The accept loop counts a connection under this lock after looking at the flag, so none is missed.)
        let state = shared.state();
        for conn in state.conns.iter().filter(|conn| conn.handshaking) {
            conn.cut();
        }
        // The async mode has no thread that looks at the flag every `IDLE_TICK`: its tasks are woken to look now.
        #[cfg(any(unix, windows))]
        let nudged = {
            for conn in &state.conns {
                if let Handle::Task(gate) = &conn.handle {
                    gate.nudge();
                }
            }
            let acceptors = shared.acceptors.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            for gate in acceptors.iter() {
                gate.nudge();
            }
            !acceptors.is_empty()
        };
        #[cfg(not(any(unix, windows)))]
        let nudged = false;
        let accepting = state.accepting;
        drop(state);
        // An accept task that was woken needs no connection. (By now its listener may be closed, and Windows takes two
        // seconds to refuse a connection.)
        let connect = || shared.wake.iter().any(|address| TcpStream::connect_timeout(address, WAKE_TIMEOUT).is_ok());
        let reached = accepting && (nudged || connect());
        // Not reached can also mean that a client came first: it ended the
        // loop, and the listener is closed. The loop says so in a moment.
        let patience = Instant::now() + WAKE_TIMEOUT;
        let mut state = shared.state();
        while state.accepting || state.open > 0 {
            let now = Instant::now();
            let mut left = until.map_or(Duration::from_secs(3600), |until| until.saturating_duration_since(now));
            if state.open == 0 && !reached {
                left = left.min(patience.saturating_duration_since(now));
            }
            if left.is_zero() {
                break;
            }
            state = shared.changed.wait_timeout(state, left).unwrap_or_else(|poisoned| poisoned.into_inner()).0;
        }
        let woken = reached || !state.accepting;
        let cut_off = state.open;
        for conn in &state.conns {
            conn.cut();
        }
        let report = *state.report.get_or_insert(Report { cut_off, woken });
        drop(state);
        shared.changed.notify_all();
        report
    }
}

/// Serves `router` on `listener` until the listener is broken for good (see
/// `Server::serve`), one thread per connection. A program that wants to stop
/// it cleanly uses `Server`.
pub fn serve(listener: TcpListener, router: Router<Handler>) -> io::Result<()> {
    Server::new(listener)?.serve(router)
}

/// What a connection needs to know about the server around it.
struct Life<'a> {
    stopping: &'a AtomicBool,
    /// Sets the read timeout of the socket. None for a stream that is not
    /// one, or whose owner set its own timeout: then there is no ticking.
    set_timeout: Option<&'a dyn Fn(Duration)>,
    /// The same for writes.
    set_write_timeout: Option<&'a dyn Fn(Duration)>,
    /// How long one request may take to arrive and one response (or piece)
    /// to leave, as a whole. `TIMEOUT` but in tests.
    timeout: Duration,
    /// The client's address, for `Call::peer`.
    peer: Option<SocketAddr>,
    /// The connection is a real one, whose stream a `101` can hand over (not the stream of `handle`).
    can_switch: bool,
    /// The first bytes may be the preface of HTTP/2 (RFC 9113 section 3.3): a cleartext
    /// transport. A transport that knows by other means (ALPN `h2`) says so with `Transport::speaks_http2`.
    prior_knowledge: bool,
    /// Asked before a `101` is written: whether there is a place for one more
    /// switched connection, which this call then holds. None: no limit.
    reserve: Option<&'a dyn Fn() -> bool>,
    /// Asked before a WebSocket over HTTP/2 is answered: whether there is a place for it among those of the
    /// switched connections, which it then holds. None: no limit.
    reserve_tunnel: Option<&'a dyn Fn() -> bool>,
    /// Gives back a place that `reserve_tunnel` gave: the WebSocket is over, and its handler's thread has ended.
    release_tunnel: Option<&'a dyn Fn()>,
}

/// The most that one `write` is given. The timeout of a socket is meant for
/// one wait, and on macOS it counts each wait for room in the buffer, not
/// the whole call: one large `write` to a slow reader would never time out.
const WRITE_SLICE: usize = 64 * 1024;

/// The interim answer to a request that says `Expect: 100-continue`.
const CONTINUE: &[u8] = b"HTTP/1.1 100 Continue\r\n\r\n";

/// Makes the next read wait at most until `deadline`: sets the socket's
/// timeout to what is left, or fails with `TimedOut` when nothing is. The
/// socket's own timeout counts each wait, so a client that sends a byte every
/// few seconds would never trip it; this is called before every read of a
/// request.
fn before_read(life: &Life, deadline: Option<Instant>) -> io::Result<()> {
    let Some(deadline) = deadline else { return Ok(()) };
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(ErrorKind::TimedOut.into());
    }
    if let Some(set) = life.set_timeout {
        set(left);
    }
    Ok(())
}

/// Writes all of `bytes` within `life.timeout` of now, in slices, setting the
/// socket's timeout to what is left before each. Fails with `TimedOut` when
/// the client has not taken it all by then.
fn put(stream: &mut impl Write, life: &Life, mut bytes: &[u8]) -> io::Result<()> {
    let deadline = Instant::now().checked_add(life.timeout);
    while !bytes.is_empty() {
        if let Some(deadline) = deadline {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(ErrorKind::TimedOut.into());
            }
            if let Some(set) = life.set_write_timeout {
                set(left);
            }
        }
        match stream.write(&bytes[..bytes.len().min(WRITE_SLICE)]) {
            Ok(0) => return Err(ErrorKind::WriteZero.into()),
            Ok(n) => bytes = &bytes[n..],
            Err(e) if e.kind() == ErrorKind::Interrupted => {} // by a signal: try again
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Answers the requests on `stream`, one after the other, until one of them
/// closes the connection or the client stops. An answer that broke off (a
/// piece of a streamed body failed) is an error, `UnexpectedEof`: what was
/// written of it may look whole.
pub fn handle(stream: &mut (impl Read + Write), router: &Router<Handler>) -> io::Result<()> {
    let never = AtomicBool::new(false);
    let life = Life { stopping: &never, set_timeout: None, set_write_timeout: None, timeout: TIMEOUT, peer: None, can_switch: false, prior_knowledge: true, reserve: None, reserve_tunnel: None, release_tunnel: None };
    match run(stream, router, &life)? {
        End::Cut => Err(io::Error::new(ErrorKind::UnexpectedEof, "the answer broke off")),
        End::Quiet | End::Answered | End::Switch(..) => Ok(()),
    }
}

/// How a connection ended without an error.
enum End<T> {
    /// Between requests: the client left, sat idle, or the server stops. Nothing it sent is unread.
    Quiet,
    /// With an answer that is the last one, whatever the client still sends: it is drained.
    Answered,
    /// In the middle of an answer whose body failed: the client must not take the end for the body's.
    Cut,
    /// Handed over by a `101`: what serves it, and the bytes read past the request.
    Switch(T, Vec<u8>),
}

fn run(stream: &mut (impl Read + Write), router: &Router<Handler>, life: &Life) -> io::Result<End<Takeover>> {
    // Bytes read past the end of the last request: the start of the next.
    let mut buffer = Vec::new();
    // The client preface of HTTP/2 with prior knowledge (RFC 9113 section 3.3),
    // on the same port: whatever else comes first is HTTP/1.1.
    if life.prior_knowledge {
        match h2::sniff(stream, life, &mut buffer)? {
            h2::Sniff::Http2 => return h2::serve(stream, router, life, buffer).map(|()| End::Answered),
            h2::Sniff::Idle => return Ok(End::Quiet),
            h2::Sniff::Http1 => {}
        }
    }
    for served in 1..=MAX_REQUESTS {
        let Some(mut answer) = answer(stream, router, &mut buffer, life)? else { return Ok(End::Quiet) };
        answer.response = final_answer(answer.response);
        // A stop closes the connection after the request in hand; pipelined
        // requests behind it are not answered (RFC 9112 section 9.3.2: the
        // client may send them again).
        let keep = answer.keep && served < MAX_REQUESTS && !life.stopping.load(Ordering::SeqCst);
        // A body that ends with the connection (`until_close`, HTTP/1.0) has
        // nothing else to tell the client where it ends (RFC 9112 section
        // 6.3), so the connection must close after it.
        let keep = keep && !ends_at_close(&answer.response, answer.head);
        if answer.response.is_switching() {
            // Only a request that ended cleanly, on a socket, while the
            // server runs, is switched: otherwise the bytes that follow are
            // not the new protocol's, or nobody could serve them.
            let refusal = match () {
                _ if !life.can_switch => Response::text(501, "this connection cannot switch protocols"),
                _ if !keep || answer.head => Response::text(503, "cannot switch protocols now"),
                _ if life.reserve.is_some_and(|reserve| !reserve()) => Response::text(503, "too many switched connections"),
                _ => {
                    put(stream, life, &answer.response.to_head_bytes())?;
                    stream.flush()?;
                    return Ok(answer.response.take_over().map_or(End::Answered, |then| End::Switch(then, buffer)));
                }
            };
            let refusal = closing(refusal);
            // A refused switch still answers a `HEAD` with no body.
            put(stream, life, &if answer.head { refusal.to_head_bytes() } else { refusal.to_bytes() })?;
            stream.flush()?;
            return Ok(End::Answered);
        }
        let response = if keep { answer.response } else { closing(answer.response) };
        if response.is_streamed() {
            match send_streamed(stream, life, &response, answer.head)? {
                Sent::Whole if keep => continue,
                Sent::Whole | Sent::Refused => return Ok(End::Answered),
                // The client has what it has, and no more may follow it.
                Sent::Cut => return Ok(End::Cut),
            }
        }
        put(stream, life, &if answer.head { response.to_head_bytes() } else { response.to_bytes() })?;
        stream.flush()?;
        if !keep {
            break;
        }
    }
    Ok(End::Answered)
}

struct Answer {
    response: Response,
    /// The request was `HEAD`: send the head only.
    head: bool,
    /// The request ended exactly where `buffer` now starts, and nobody asked
    /// to close: the connection may carry another.
    keep: bool,
}

/// `parse` for a head that is still arriving: `seen` is how much of `buffer` the last call looked at, 0 before
/// the first. Until the blank line is there or the head is too long, `parse` can only ask for more, so only the
/// new bytes are searched for that line: a client that sends a head byte by byte costs its length, not the
/// square of it.
fn parse_more(buffer: &[u8], seen: &mut usize) -> Result<Parsed, Refused> {
    // The line may have begun in the last three bytes of the part that was looked at.
    let from = seen.saturating_sub(3);
    *seen = buffer.len();
    if buffer.len() < MAX_HEAD && !buffer[from..].windows(4).any(|end| end == b"\r\n\r\n") {
        return Ok(Parsed::Incomplete);
    }
    parse(buffer)
}

/// Reads one request, leaving what follows it in `buffer`. None when the
/// client left, or sat idle, between requests.
fn answer(stream: &mut (impl Read + Write), router: &Router<Handler>, buffer: &mut Vec<u8>, life: &Life) -> io::Result<Option<Answer>> {
    let end = |response| Ok(Some(Answer { response, head: false, keep: false }));
    let mut chunk = [0u8; 4096];
    // Waiting for the first byte of a request: look up every `IDLE_TICK`.
    let idle_since = Instant::now();
    let mut ticking = buffer.is_empty() && life.set_timeout.is_some();
    // When the request must be in: `timeout` after its first byte, or from
    // now when the start of it is in `buffer` already.
    let mut deadline = if buffer.is_empty() { None } else { Instant::now().checked_add(life.timeout) };
    if let (true, Some(set)) = (ticking, life.set_timeout) {
        set(IDLE_TICK);
    }
    let mut seen = 0;
    let (request, used) = loop {
        match parse_more(buffer, &mut seen) {
            Ok(Parsed::Done(request, used)) => break (request, used),
            Ok(Parsed::Incomplete) => {}
            Err(refused) => return end(refusal(refused)),
        }
        before_read(life, deadline)?;
        let n = match stream.read(&mut chunk) {
            Ok(n) => n,
            Err(e) if buffer.is_empty() && matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                let again = ticking || e.kind() == ErrorKind::Interrupted;
                if again && !life.stopping.load(Ordering::SeqCst) && idle_since.elapsed() < TIMEOUT {
                    continue;
                }
                0
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => continue, // by a signal: `before_read` looks at the deadline
            Err(e) => return Err(e),
        };
        if n == 0 && buffer.is_empty() {
            return Ok(None);
        }
        if n == 0 {
            return end(Response::text(400, "the request ended early"));
        }
        if buffer.is_empty() {
            // A request has begun: the slow-client timeout applies, and a stop
            // waits for it.
            deadline = Instant::now().checked_add(life.timeout);
        }
        buffer.extend_from_slice(&chunk[..n]);
        ticking = false;
    };
    *buffer = buffer.split_off(used);
    let framing = request.framing().expect("parse checked it");
    let length = if let Framing::Length(n) = framing { n } else { 0 };
    // Past this line the body counts as unread, so each early answer below
    // keeps the connection only when there is no body to leave behind.
    let keep = framing == Framing::Length(0) && !request.wants_close();
    let head = request.method == "HEAD";
    let answer = |response| Ok(Some(Answer { response, head, keep }));
    // Past the parsing, an error still answers a `HEAD` with no body; the
    // connection closes, since the body was not read in full or the handler
    // panicked. `end` above is only for errors before the method could be
    // read.
    let failed = |response| Ok(Some(Answer { response, head, keep: false }));
    if length > MAX_BODY {
        return Ok(Some(Answer { response: Response::text(413, "body too large"), head, keep: false }));
    }
    let method = if head { "GET" } else { request.method.as_str() };
    let (found, params) = match router.find(method, &request.path) {
        Found::Route(handler, params) => (handler, params),
        Found::NotFound => return answer(Response::text(404, "not found")),
        Found::NotAllowed(methods) => {
            let allow = methods.join(", ");
            return answer(Response::text(405, "method not allowed").header("Allow", &allow).expect("tokens"));
        }
    };
    // A client that waits for `100 Continue` before it sends the body gets
    // it now, once the head is known to be answerable (the early answers
    // above are the final status it may get instead), and only when none of
    // the body is here yet (RFC 9110 section 10.1.1).
    let has_body = framing == Framing::Chunked || length > 0;
    if has_body && buffer.is_empty() && request.expects_continue() {
        put(stream, life, CONTINUE)?;
        stream.flush()?;
    }
    let body = if framing == Framing::Chunked {
        match read_chunked(stream, buffer, life, deadline)? {
            Ok(body) => body,
            Err(response) => return failed(response),
        }
    } else {
        let mut body = std::mem::take(buffer);
        *buffer = if body.len() > length { body.split_off(length) } else { Vec::new() };
        while body.len() < length {
            before_read(life, deadline)?;
            let n = match stream.read(&mut chunk[..(length - body.len()).min(4096)]) {
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                read => read?,
            };
            if n == 0 {
                return failed(Response::text(400, "the body ended early"));
            }
            body.extend_from_slice(&chunk[..n]);
        }
        body
    };
    let call = Call { request: &request, params, body: &body, peer: life.peer };
    match catch_unwind(AssertUnwindSafe(|| found(&call))) {
        Ok(response) => {
            // HTTP/1.0 has no chunks: a streamed body there ends with the connection.
            let response = if request.version == (1, 0) { response.until_close() } else { response };
            Ok(Some(Answer { response, head, keep: !request.wants_close() }))
        }
        Err(_) => failed(Response::text(500, "internal server error")),
    }
}

/// Reads a chunked body, leaving what follows it in `buffer`. The answer to
/// send instead when it is refused, too large or ends early.
fn read_chunked(stream: &mut impl Read, buffer: &mut Vec<u8>, life: &Life, deadline: Option<Instant>) -> io::Result<Result<Vec<u8>, Response>> {
    let mut decoder = Decoder::new(chunked::Limits::new(MAX_BODY));
    let mut chunk = [0u8; 4096];
    loop {
        match decoder.feed(buffer) {
            Ok(used) => buffer.drain(..used),
            Err(chunked::Error::Malformed) => return Ok(Err(Response::text(400, "bad chunked body"))),
            Err(chunked::Error::BodyTooLarge) => return Ok(Err(Response::text(413, "body too large"))),
            Err(chunked::Error::LineTooLong) => return Ok(Err(Response::text(431, "chunk line or trailers too large"))),
        };
        if decoder.is_done() {
            return Ok(Ok(decoder.into_body()));
        }
        before_read(life, deadline)?;
        let n = match stream.read(&mut chunk) {
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            read => read?,
        };
        if n == 0 {
            return Ok(Err(Response::text(400, "the body ended early")));
        }
        buffer.extend_from_slice(&chunk[..n]);
    }
}

/// The next piece of a streamed body; a panic in the producer is an error.
pub fn pull(response: &Response) -> Option<io::Result<Vec<u8>>> {
    catch_unwind(AssertUnwindSafe(|| response.next_piece())).unwrap_or_else(|_| Some(Err(io::Error::other("a piece panicked"))))
}

/// What became of a streamed response.
enum Sent {
    /// All of it was written.
    Whole,
    /// Its first piece failed: a whole 500 was written in its place, and the connection closes.
    Refused,
    /// It broke off after its head: a later piece failed, or the pieces are not as long as promised.
    Cut,
}

/// Writes a streamed response. The
/// first piece is read before the head is written, so that its failure is
/// a clean 500, not a 200 that stops.
fn send_streamed(stream: &mut impl Write, life: &Life, response: &Response, head: bool) -> io::Result<Sent> {
    let has_body = !head && response.has_body();
    let mut next = if has_body { Some(pull(response)) } else { None };
    if let Some(Some(Err(_))) = next {
        put(stream, life, &closing(Response::text(500, "internal server error")).to_bytes())?;
        stream.flush()?;
        return Ok(Sent::Refused);
    }
    put(stream, life, &response.to_head_bytes())?;
    stream.flush()?;
    if !has_body {
        return Ok(Sent::Whole);
    }
    let promised = response.promised_length();
    let mut sent: u64 = 0;
    loop {
        match next.take().unwrap_or_else(|| pull(response)) {
            Some(Ok(piece)) => {
                sent += piece.len() as u64;
                if promised.is_some_and(|promised| sent > promised) {
                    return Ok(Sent::Cut);
                }
                let bytes = if response.is_chunked() { http::response::chunk(&piece) } else { piece };
                if !bytes.is_empty() {
                    put(stream, life, &bytes)?;
                    stream.flush()?;
                }
            }
            None => {
                if promised.is_some_and(|promised| sent < promised) {
                    return Ok(Sent::Cut);
                }
                if response.is_chunked() {
                    put(stream, life, LAST_CHUNK)?;
                    stream.flush()?;
                }
                return Ok(Sent::Whole);
            }
            Some(Err(_)) => return Ok(Sent::Cut),
        }
    }
}

fn refusal(refused: Refused) -> Response {
    match refused {
        Refused::Malformed => Response::text(400, "bad request"),
        Refused::TooLarge => Response::text(431, "request head too large"),
        Refused::Unsupported => Response::text(501, "that transfer coding is not supported"),
        Refused::Version => Response::text(505, "use HTTP/1.1"),
    }
}

/// Whether the body of `response`, as sent, ends only where the connection
/// does: streamed with no chunks and no promised length. A `HEAD` answer, a
/// 204 or a 304 sends no body, so nothing ends there.
fn ends_at_close(response: &Response, head: bool) -> bool {
    response.is_streamed() && !response.is_chunked() && response.promised_length().is_none() && !head && response.has_body()
}

/// `response`, or a 501 for a status under 200 that does not hand the connection over. A 1xx is an interim answer
/// that another must follow (RFC 9110 section 15), so a client would take the answer to its next request for the
/// one to this. Under 100 there is no valid status.
fn final_answer(response: Response) -> Response {
    if response.status < 200 && !response.is_switching() {
        return Response::text(501, "this connection cannot switch protocols");
    }
    response
}

fn closing(response: Response) -> Response {
    response.header("Connection", "close").expect("valid header")
}

#[cfg(test)]
mod tests;
