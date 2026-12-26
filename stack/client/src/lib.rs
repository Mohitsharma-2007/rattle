//! `client`: an HTTP/1.1 client for the Rattle back end. See issue #280.
//!
//! Owns: `send`, which connects, writes one request and reads the answer,
//! and `open`, which gives the head and leaves the body to be read as it
//! arrives (a stream of events).
//! `websocket::connect` opens a WebSocket over the same connecting code.
//! `pool::Pool` keeps idle connections and sends over them, reusing a
//! connection only when the answer was read whole, is HTTP/1.1, neither
//! side said `close`, no byte came after the end of the answer, and the
//! body did not end at the connection close (a write that failed, or a
//! request that carried a body with an error answer, is never pooled), and
//! retrying once on a fresh connection when a reused one dies before any
//! byte of the answer. `send` takes `&self`, so several threads can share
//! one pool; an idle connection is peeked before reuse: a byte already
//! waiting or an end of file means it is dropped and a fresh one is taken.
//! `http://` is plain: use it for services on a private network, never across
//! the internet. `https://` and `wss://` are TLS 1.3 (#271) and need
//! `Options.tls`, the roots to trust: without them the URL is refused, never
//! sent in the clear and never sent unchecked. The certificate is checked
//! (chain to one of those roots, the URL's host as the name, the system clock
//! read once for each handshake) before a byte of the request leaves; see
//! `tls::stream` for what the stream keeps (an end of the connection without
//! `close_notify` is an error, so a cut-off answer is never taken for a whole
//! one). `send` and `open` use one request for each connection, always with
//! `Connection: close`; the pool leaves the connection open. Redirects are not followed:
//! where a 3xx answer leads is for the caller to judge, and a client that
//! follows blindly can be sent to a place the caller never named.
//!
//! `send` sends a request that opts into `Expect: 100-continue` (RFC 9110
//! section 10.1.1, `Request::expect_continue`) in two parts: the head first,
//! then a wait for `100 Continue` with a short deadline (`CONTINUE_WAIT`,
//! never past the overall `Options.timeout`), then the body. A final status
//! instead of `100` (a `401` or `417` say) is returned without the body
//! being sent; other interim `1xx` answers are skipped; if no answer arrives
//! in time the body is sent anyway. `open` writes the head and the body
//! together: the field is written, but no wait for `100` happens there.
//! `pool::Pool::send` does the same wait on a pooled connection, and keeps
//! the connection only when the body was sent and the answer ended it
//! cleanly: after a final status that came instead of `100` the body was
//! never sent, so the server may still wait for it, and the connection is
//! dropped.
//!
//! Everything it decides is in the pure modules: `url` reads a URL,
//! `request` writes the request bytes, `response` reads the head and finds the
//! end of the body; chunks are decoded by `http::chunked`. `cookie` keeps a
//! jar of `Set-Cookie` answers and sends `Cookie` on later requests, off
//! unless the caller creates one; `public_suffix` reads the public suffix
//! list, with which the jar refuses a cookie for all of `co.uk`. What stays
//! here is trusted I/O.
//!
//! The properties it keeps, tested in `tests.rs`: the answer is the same
//! whether bytes arrive all at once or one at a time; a body that ends early
//! is an error, never a short answer; head, fields and body each have a
//! limit; one deadline covers the whole exchange, so a server that sends a
//! byte now and then cannot hold the caller; the error tells a bad URL, a
//! bad request, no connection, a timeout, a malformed answer and an answer
//! that is too large apart. The deadline holds in each part of the exchange:
//! looking up the host, connecting, and a write of any size to a peer that
//! reads slowly (the timeout of a socket counts each wait, not the whole
//! call, so each write is given at most `WRITE_SLICE` bytes).
//!
//! Like `ui`, these files are Rattle's Rust dialect (`.rs`), so rustc builds
//! them today; contracts come when a file is renamed to `.rt`.

pub mod cookie;
pub mod pool;
pub mod public_suffix;
mod punycode;
pub mod request;
pub mod response;
pub mod url;
pub mod websocket;

use request::Request;
use url::Url;
use http::chunked::{Decoder, Limits};
use response::{chunk_error, chunk_limits, framing, parse_head, Framing, Head, Parsed};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tls::client::{ClientConfig, ServerName};
use tls::stream::TlsStream;
use x509::trust::RootVerifier;

pub use x509::trust::Roots;

/// How many 1xx answers are skipped before the final one.
pub const MAX_INTERIM: usize = 8;

/// How long `send` waits for `100 Continue` before sending the body anyway
/// (RFC 9110 section 10.1.1). Never past the overall `Options.timeout`.
pub const CONTINUE_WAIT: Duration = Duration::from_millis(500);

/// The limits of one exchange.
#[derive(Clone, Debug)]
pub struct Options {
    /// For the whole exchange: connecting, writing and reading.
    pub timeout: Duration,
    /// The longest head, blank line included; also the limit of the size
    /// line of a chunk, and of the trailer section.
    pub max_head: usize,
    /// The most fields in a head, and in the trailers.
    pub max_headers: usize,
    /// The largest body, after any chunked coding is removed.
    pub max_body: usize,
    /// The certificates to trust for `https://` and `wss://`: the chain of the server has to end in one of
    /// them, and be for the host of the URL. `None` (the default): those URLs are refused with `BadUrl`. There
    /// is no way to ask for no check. An `http://` URL ignores this.
    pub tls: Option<Arc<Roots>>,
}

impl Default for Options {
    fn default() -> Options {
        Options { timeout: Duration::from_secs(30), max_head: 16 * 1024, max_headers: 100, max_body: 10 * 1024 * 1024, tls: None }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    /// Names as sent; look them up with `header`, which ignores case.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    /// The first field named `name`, ignoring case.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Not a URL this client reads.
    BadUrl(&'static str),
    /// A method or a field the caller gave, which would break the request.
    BadRequest(&'static str),
    /// The host did not resolve or nothing accepted the connection.
    Connect(io::ErrorKind),
    /// The deadline passed.
    Timeout,
    /// The connection failed after it was made.
    Io(io::ErrorKind),
    /// Not an answer this client can read, or one cut short.
    Malformed(&'static str),
    /// The head, the fields or the body is over its limit.
    TooLarge(&'static str),
    /// The TLS handshake or channel failed: a certificate that was refused (the text says which: not for the
    /// name, expired, no path to a trusted root, ...), an alert, or the connection ended without `close_notify`.
    Tls(tls::stream::Error),
}

const BODY_ENDED: &str = "the body ended early";
const CHUNKS_ENDED: &str = "the chunked body ended early";

impl Error {
    /// Whether the connection ended before the body did: the answer was cut
    /// off, and what came of it could be read.
    pub fn is_cut_off(&self) -> bool {
        matches!(self, Error::Malformed(BODY_ENDED | CHUNKS_ENDED) | Error::Tls(tls::stream::Error::Truncated))
    }
}

/// Sends `request` and reads the final answer.
pub fn send(request: &Request, options: &Options) -> Result<Response, Error> {
    let deadline = Instant::now().checked_add(options.timeout).ok_or(Error::BadRequest("the timeout is too long"))?;
    let mut conn = dial(request.url(), options, deadline)?;
    // A server may answer, with 413 say, and close before it has read the
    // whole body. The writing fails then, but the answer is there to read.
    // (a secure connection says goodbye with a `close_notify` when it is dropped here)
    let (written, answer, _) = converse(&mut conn, request, options, deadline, false);
    match answer {
        Ok(answered) => Ok(answered.response),
        Err(error) => written.and(Err(error)),
    }
}

/// A connection with a deadline that can be moved, which `converse` needs
/// to bound the wait for `100 Continue`.
pub(crate) trait Link: Read + Write + Explain {
    fn set_deadline(&mut self, deadline: Instant);
}

impl Link for Conn {
    fn set_deadline(&mut self, deadline: Instant) {
        Conn::set_deadline(self, deadline);
    }
}

/// Writes `request` on `link` and reads the final answer. `keep_alive`
/// leaves out `Connection: close` (the pool's). Gives the result of the
/// writing, the answer, and whether the body was withheld: a request that
/// opted into `Expect: 100-continue` (RFC 9110 section 10.1.1) writes its
/// head first and waits for `100 Continue` with a short deadline (never past
/// the overall one) before the body; other 1xx answers are skipped on the
/// way; a final status instead of `100` is the answer and the body is never
/// sent (so the connection cannot be kept: the server may still wait for it);
/// if no answer comes in time the body is sent anyway. Bytes read during the
/// wait are kept, since they may be the start of the answer.
pub(crate) fn converse<L: Link>(link: &mut L, request: &Request, options: &Options, deadline: Instant, keep_alive: bool) -> (Result<(), Error>, Result<Answered, Error>, bool) {
    let method = request.method();
    if !(request.expects_continue() && !request.body_bytes().is_empty()) {
        // A server may answer, with 413 say, and close before it has read the
        // whole body. The writing fails then, but the answer is there to read.
        let bytes = if keep_alive { request.to_bytes_keep_alive() } else { request.to_bytes() };
        let written = link.write_all(&bytes).map_err(|e| link.explain(e));
        return (written, receive_framed(link, method, options), false);
    }
    let head = if keep_alive { request.head_bytes_keep_alive() } else { request.head_bytes() };
    let head_written = link.write_all(&head).map_err(|e| link.explain(e));
    // Wait for the interim answer with a short deadline, never past the
    // overall one. Other 1xx answers are skipped on the way.
    link.set_deadline((Instant::now() + CONTINUE_WAIT).min(deadline));
    let mut interim_count = 0;
    let interim = read_interim(link, options, &mut interim_count);
    link.set_deadline(deadline);
    match interim {
        Ok(Interim::Continue(early)) | Ok(Interim::Timeout(early)) => {
            // `Continue`: the server is ready for the body. `Timeout`: no
            // answer in time, so the body is sent anyway.
            if let Err(error) = head_written {
                return (Err(error), Err(error), false);
            }
            let body_written = link.write_all(request.body_bytes()).map_err(|e| link.explain(e));
            (body_written, receive_early(link, method, options, early, interim_count), false)
        }
        Ok(Interim::Final(head, version, early)) => {
            // A final status instead of 100: it is the answer, and the body is not sent.
            (head_written, receive_body_framed(link, method, options, head, version, early), true)
        }
        // No answer at all. A failed head write is the closer cause.
        Err(error) => (head_written, Err(head_written.err().unwrap_or(error)), false),
    }
}

/// One connection of this client, plain or secured: what an exchange reads and writes.
enum Conn {
    Plain(Within),
    Tls(TlsStream<TcpStream>),
}

impl Conn {
    /// The time by which the next reads and writes have to be done.
    fn set_deadline(&mut self, deadline: Instant) {
        match self {
            Conn::Plain(within) => within.deadline = deadline,
            Conn::Tls(stream) => stream.set_deadline(Some(deadline)),
        }
    }
}

impl Read for Conn {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Conn::Plain(within) => within.read(buf),
            Conn::Tls(stream) => stream.read(buf),
        }
    }
}

impl Write for Conn {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Conn::Plain(within) => within.write(buf),
            Conn::Tls(stream) => stream.write(buf),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Conn::Plain(within) => within.flush(),
            Conn::Tls(stream) => stream.flush(),
        }
    }
}

/// Connects to the host of `url` by `deadline` and, for `https`, runs the TLS handshake in the time that is
/// left. Nothing is sent before the certificate has been checked.
fn dial(url: &Url, options: &Options, deadline: Instant) -> Result<Conn, Error> {
    if !url.secure {
        return Ok(Conn::Plain(Within { stream: connect(url, deadline)?, deadline }));
    }
    // Before any traffic: a secure URL without roots is refused outright, so no connection is made that
    // could not be checked.
    let secure = secure_config(url, options)?;
    let stream = connect(url, deadline)?;
    TlsStream::connect(stream, secure, Some(deadline)).map(Conn::Tls).map_err(connect_failure)
}

/// What the TLS client of a secure `url` needs: the name to check and the roots to trust. No check can be left
/// out: a `None` of `options.tls` is an error.
fn secure_config(url: &Url, options: &Options) -> Result<Arc<ClientConfig>, Error> {
    let roots = options.tls.clone().ok_or(Error::BadUrl("an https:// or wss:// URL needs Options.tls, the roots to trust"))?;
    // The host of the URL is the name that the certificate has to be for, as written there.
    let name = ServerName::parse(&url.host).map_err(|_| Error::BadUrl("the host is not a name that a certificate can be for"))?;
    let mut config = ClientConfig::new(name, Box::new(RootVerifier::new(roots)));
    // This client speaks HTTP/1.1 and nothing else: a server that offers both says so.
    config.alpn = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(config))
}

/// Connects to the host of `url` by `deadline`, trying each address.
fn connect(url: &Url, deadline: Instant) -> Result<TcpStream, Error> {
    let (host, port) = (url.host.clone(), url.port);
    let mut addresses = resolve(deadline, move || (host.as_str(), port).to_socket_addrs().map(Iterator::collect))?.into_iter();
    let mut failed = io::ErrorKind::NotFound;
    loop {
        let Some(address) = addresses.next() else { return Err(Error::Connect(failed)) };
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Error::Timeout);
        }
        match TcpStream::connect_timeout(&address, left) {
            Ok(stream) => return Ok(stream),
            Err(e) if e.kind() == io::ErrorKind::TimedOut => return Err(Error::Timeout),
            Err(e) => failed = e.kind(),
        }
    }
}

/// An answer whose body is read as it arrives, not held whole: from `open`.
pub struct Opened {
    pub head: Head,
    pub body: Body,
}

/// The body of an `Opened` answer. Each read waits at most the timeout of
/// its options, so a stream may last as long as data keeps coming. It ends
/// where the framing says: after `Content-Length` bytes or the last chunk (a
/// close before that is an `UnexpectedEof` error), or when the server closes.
/// The chunked coding is removed; one that is broken is an `InvalidData`
/// error.
pub struct Body {
    stream: Option<Conn>,
    /// Bytes of the body that were read and not given yet.
    early: Vec<u8>,
    /// Bytes still to come, when the length is known.
    left: Option<usize>,
    /// Reads the chunks, when the body is sent in them.
    chunks: Option<Decoder>,
    idle: Duration,
}

impl Read for Body {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let room = self.left.map_or(buf.len(), |left| left.min(buf.len()));
        if room == 0 {
            return Ok(0);
        }
        if self.early.is_empty() && self.chunks.is_some() {
            self.read_chunks()?;
        }
        let n = if !self.early.is_empty() {
            let n = room.min(self.early.len());
            buf[..n].copy_from_slice(&self.early[..n]);
            self.early.drain(..n);
            n
        } else if self.chunks.is_some() {
            return Ok(0);
        } else {
            let Some(stream) = self.stream.as_mut() else { return Ok(0) };
            // Each read waits at most `idle`, whatever is left of the first deadline.
            stream.set_deadline(Instant::now().checked_add(self.idle).ok_or(io::ErrorKind::InvalidInput)?);
            let n = stream.read(&mut buf[..room])?;
            if n == 0 && self.left.is_some() {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            n
        };
        if let Some(left) = self.left.as_mut() {
            *left -= n;
        }
        Ok(n)
    }
}

impl Body {
    /// Reads until some data of a chunk is in `early`, or the last chunk was
    /// read. All of it together waits at most `idle`, so a server that sends
    /// a size line a byte at a time cannot hold the caller.
    fn read_chunks(&mut self) -> io::Result<()> {
        let (Some(chunks), Some(stream)) = (self.chunks.as_mut(), self.stream.as_mut()) else { return Ok(()) };
        stream.set_deadline(Instant::now().checked_add(self.idle).ok_or(io::ErrorKind::InvalidInput)?);
        let mut buf = [0u8; 4096];
        while self.early.is_empty() && !chunks.is_done() {
            let n = stream.read(&mut buf)?;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            chunks.feed(&buf[..n]).map_err(|_| io::ErrorKind::InvalidData)?;
            self.early = chunks.take_body();
        }
        Ok(())
    }
}

/// Sends `request` and gives the head of the answer once it is read, with
/// a body to read as it arrives: for a stream of events, say. Connecting,
/// writing and the head share one deadline, `options.timeout`; then each
/// read of the body waits at most that long. `max_body` bounds a body whose
/// length is told; a stream that is chunked or lasts until the server closes
/// has no limit here, since it is not held: count what you read.
pub fn open(request: &Request, options: &Options) -> Result<Opened, Error> {
    let deadline = Instant::now().checked_add(options.timeout).ok_or(Error::BadRequest("the timeout is too long"))?;
    let mut conn = dial(request.url(), options, deadline)?;
    conn.write_all(&request.to_bytes()).map_err(|e| conn.explain(e))?;
    let (head, _, early) = read_head(&mut conn, options, 0)?;
    let mut chunks = None;
    let (stream, left) = match framing(request.method(), &head, options)? {
        Framing::None => (None, Some(0)),
        Framing::Length(n) => (Some(conn), Some(n)),
        Framing::UntilClose => (Some(conn), None),
        Framing::Chunked => {
            // (no more of it is held than one read brings, so its size needs no limit)
            chunks = Some(Decoder::new(Limits { max_body: usize::MAX, ..chunk_limits(options) }));
            (Some(conn), None)
        }
    };
    let early = match (left, chunks.as_mut()) {
        (Some(n), _) => early.into_iter().take(n).collect(),
        (None, Some(chunks)) => {
            chunks.feed(&early).map_err(chunk_error)?;
            chunks.take_body()
        }
        (None, None) => early,
    };
    Ok(Opened { head, body: Body { stream, early, left, chunks, idle: options.timeout } })
}

/// Runs `look`, a lookup of a host's addresses, and waits for it only until
/// `deadline`. The system's lookup cannot be given a time limit, so it runs
/// in a thread of its own; one that is too slow is left to finish alone.
fn resolve(deadline: Instant, look: impl FnOnce() -> io::Result<Vec<SocketAddr>> + Send + 'static) -> Result<Vec<SocketAddr>, Error> {
    let (done, answer) = channel();
    std::thread::Builder::new().spawn(move || drop(done.send(look()))).map_err(|e| Error::Connect(e.kind()))?;
    match answer.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        Ok(found) => found.map_err(|e| Error::Connect(e.kind())),
        Err(RecvTimeoutError::Timeout) => Err(Error::Timeout),
        Err(RecvTimeoutError::Disconnected) => Err(Error::Connect(io::ErrorKind::Other)),
    }
}

/// The most that one `write` is given. The timeout of a socket is meant for
/// one wait, and on macOS it counts each wait for room in the buffer, not
/// the whole call: one large `write` to a slow reader would never time out.
const WRITE_SLICE: usize = 64 * 1024;

/// A connection whose every read and write waits only until the deadline.
struct Within {
    stream: TcpStream,
    deadline: Instant,
}

impl Within {
    fn left(&self) -> io::Result<Duration> {
        let left = self.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() { Err(io::ErrorKind::TimedOut.into()) } else { Ok(left) }
    }
}

impl Read for Within {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.stream.set_read_timeout(Some(self.left()?))?;
        self.stream.read(buf)
    }
}

impl Write for Within {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.stream.set_write_timeout(Some(self.left()?))?;
        self.stream.write(&buf[..buf.len().min(WRITE_SLICE)])
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn failure(e: io::Error) -> Error {
    match e.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => Error::Timeout,
        kind => Error::Io(kind),
    }
}

/// Says what an `io::Error` of a connection means. A secure stream knows why it failed (a refused certificate is
/// not "invalid data"), and an `io::Error` cannot carry that, so the stream is asked.
trait Explain {
    fn explain(&self, e: io::Error) -> Error {
        failure(e)
    }
}

impl Explain for Within {}

impl Explain for TlsStream<TcpStream> {
    fn explain(&self, e: io::Error) -> Error {
        match (e.kind(), self.error()) {
            (io::ErrorKind::UnexpectedEof | io::ErrorKind::InvalidData, Some(tls)) => Error::Tls(tls),
            _ => failure(e),
        }
    }
}

impl Explain for Conn {
    fn explain(&self, e: io::Error) -> Error {
        match self {
            Conn::Plain(within) => within.explain(e),
            Conn::Tls(stream) => stream.explain(e),
        }
    }
}

/// A reader that nothing is known about: the errors are what `failure` says.
struct Unknown<'a, R>(&'a mut R);

impl<R: Read> Read for Unknown<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl<R> Explain for Unknown<'_, R> {}

fn connect_failure(e: tls::stream::ConnectError) -> Error {
    match e {
        tls::stream::ConnectError::Tls(tls) => Error::Tls(tls),
        tls::stream::ConnectError::Io(e) => failure(e),
    }
}

/// Reads more from `stream` onto `buf`; 0 means the other side closed.
fn read_more(stream: &mut (impl Read + Explain), buf: &mut Vec<u8>) -> Result<usize, Error> {
    let mut chunk = [0u8; 8192];
    let n = loop {
        match stream.read(&mut chunk) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {} // by a signal: try again
            result => break result.map_err(|e| stream.explain(e))?,
        }
    };
    buf.extend_from_slice(&chunk[..n]);
    Ok(n)
}

/// Reads the head of the final answer, skipping 1xx ones, and gives the
/// head, the answer's HTTP version, and the bytes read after it.
fn read_head(stream: &mut (impl Read + Explain), options: &Options, mut interim: usize) -> Result<(Head, (u8, u8), Vec<u8>), Error> {
    let mut buf = Vec::new();
    let (head, used) = loop {
        match parse_head(&buf, options)? {
            Parsed::Done(head, used) if head.status < 200 => {
                interim += 1;
                if interim > MAX_INTERIM {
                    return Err(Error::TooLarge("interim answers"));
                }
                buf.drain(..used);
            }
            Parsed::Done(head, used) => break (head, used),
            Parsed::Incomplete => {
                if read_more(stream, &mut buf)? == 0 {
                    return Err(Error::Malformed("the answer ended inside its head"));
                }
            }
        }
    };
    let version = response::version_of(&buf[..used]);
    Ok((head, version, buf.split_off(used)))
}

/// What a read of a final answer gives: the answer, how its body ended, its HTTP version, and whether any bytes
/// came after its end (see `receive_framed`).
pub(crate) struct Answered {
    pub(crate) response: Response,
    pub(crate) framing: Framing,
    pub(crate) version: (u8, u8),
    pub(crate) surplus: bool,
}

/// What `read_interim` found while `send` waits for `100 Continue`.
enum Interim {
    /// `100 Continue`: the server is ready for the body. Carries any bytes
    /// read after the interim head, the start of the final answer.
    Continue(Vec<u8>),
    /// A final status instead of `100`: its head, its HTTP version and any
    /// body bytes already read. The body is not sent.
    Final(Head, (u8, u8), Vec<u8>),
    /// No answer in time: the bytes read so far, which may be the start of
    /// the final answer or of a `100 Continue`. The body is sent anyway.
    Timeout(Vec<u8>),
}

/// Reads answer heads while waiting for `100 Continue`: other 1xx answers
/// are skipped, and it stops at `100 Continue` or at the final one. The
/// caller's deadline bounds every read. When the wait runs out, the bytes
/// read so far come back in `Interim::Timeout`: they may be the start of
/// the answer, and dropping them would lose it.
fn read_interim(stream: &mut (impl Read + Explain), options: &Options, skipped: &mut usize) -> Result<Interim, Error> {
    let mut buf = Vec::new();
    loop {
        match parse_head(&buf, options)? {
            Parsed::Done(head, used) if head.status == 100 => {
                return Ok(Interim::Continue(buf.split_off(used)));
            }
            Parsed::Done(head, used) if head.status < 200 => {
                *skipped += 1;
                if *skipped > MAX_INTERIM {
                    return Err(Error::TooLarge("interim answers"));
                }
                buf.drain(..used);
            }
            Parsed::Done(head, used) => {
                let version = response::version_of(&buf[..used]);
                return Ok(Interim::Final(head, version, buf.split_off(used)));
            }
            Parsed::Incomplete => {
                match read_more(stream, &mut buf) {
                    Ok(0) => return Err(Error::Malformed("the answer ended inside its head")),
                    Ok(_) => {}
                    // The wait is over. Keep what was read: it may be the
                    // start of the final answer.
                    Err(Error::Timeout) => return Ok(Interim::Timeout(buf)),
                    Err(error) => return Err(error),
                }
            }
        }
    }
}

/// A reader that yields `early` bytes first, then reads from `stream`. Used
/// when bytes were read while waiting for `100 Continue`, before the body
/// was sent.
struct Early<'a, R> {
    early: io::Cursor<Vec<u8>>,
    stream: &'a mut R,
}

impl<R: Explain> Explain for Early<'_, R> {
    fn explain(&self, e: io::Error) -> Error {
        self.stream.explain(e)
    }
}

impl<R: Read> Read for Early<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.early.read(buf)?;
        if n == 0 {
            return self.stream.read(buf);
        }
        Ok(n)
    }
}

/// Reads the final answer, starting from `early` bytes read while waiting
/// for `100 Continue`.
fn receive_early(stream: &mut (impl Read + Explain), method: &str, options: &Options, early: Vec<u8>, interim: usize) -> Result<Answered, Error> {
    if early.is_empty() {
        receive_framed_after(stream, method, options, interim)
    } else {
        let mut chained = Early { early: io::Cursor::new(early), stream };
        receive_framed_after(&mut chained, method, options, interim)
    }
}

/// Reads the final answer to a `method` request from `stream`.
pub fn receive(stream: &mut impl Read, method: &str, options: &Options) -> Result<Response, Error> {
    receive_framed(&mut Unknown(stream), method, options).map(|answered| answered.response)
}

/// Like `receive`, but also says how the body ended, the answer's HTTP
/// version, and whether any bytes came after the end of the answer.
/// `UntilClose` means the server closed the connection to end the body, so
/// the connection is done and cannot be pooled; every other framing leaves
/// it synchronized. `surplus` is true when bytes were read after the answer
/// ended (after the `Content-Length` bytes, after the last chunk, or after
/// a head without a body): the connection is then not reusable, because
/// those bytes would stand in the socket and be taken as the next answer.
fn receive_framed(stream: &mut (impl Read + Explain), method: &str, options: &Options) -> Result<Answered, Error> {
    receive_framed_after(stream, method, options, 0)
}

/// Like `receive_framed`, after `interim` answers were already skipped while
/// waiting for `100 Continue`.
fn receive_framed_after(stream: &mut (impl Read + Explain), method: &str, options: &Options, interim: usize) -> Result<Answered, Error> {
    let (head, version, body) = read_head(stream, options, interim)?;
    receive_body_framed(stream, method, options, head, version, body)
}

/// The body of the answer to `method`, from a head already read and the
/// bytes already read after it. Shared by `receive_framed` and by the
/// `Expect: 100-continue` path of `converse`, which reads a final head
/// while it waits for `100 Continue`.
fn receive_body_framed(stream: &mut (impl Read + Explain), method: &str, options: &Options, head: Head, version: (u8, u8), mut body: Vec<u8>) -> Result<Answered, Error> {
    let framing = framing(method, &head, options)?;
    let mut surplus = false;
    match framing {
        Framing::None => {
            surplus = !body.is_empty();
            body.clear();
        }
        Framing::Length(n) => {
            while body.len() < n {
                if read_more(stream, &mut body)? == 0 {
                    return Err(Error::Malformed(BODY_ENDED));
                }
            }
            surplus = body.len() > n;
            body.truncate(n);
        }
        Framing::Chunked => {
            let mut decoder = Decoder::new(chunk_limits(options));
            let mut raw = body;
            loop {
                let used = decoder.feed(&raw).map_err(chunk_error)?;
                if decoder.is_done() {
                    surplus = used < raw.len();
                    break;
                }
                raw.clear();
                // A chunk that would pass `max_body` is refused at its size line, so the
                // data kept never passes it. But we refuse only after the read that held
                // that line, so up to one buffer (8 KiB) more than `max_body` can have been
                // read from the socket. That is bounded, and fine: nothing keeps it.
                if read_more(stream, &mut raw)? == 0 {
                    return Err(Error::Malformed(CHUNKS_ENDED));
                }
            }
            body = decoder.into_body();
        }
        Framing::UntilClose => loop {
            // Checked before each read, so up to one buffer (8 KiB) more than `max_body` can
            // be read before we refuse. That is bounded, and fine: the answer is an error.
            if body.len() > options.max_body {
                return Err(Error::TooLarge("the body"));
            }
            if read_more(stream, &mut body)? == 0 {
                break;
            }
        },
    }
    Ok(Answered { response: Response { status: head.status, headers: head.headers, body }, framing, version, surplus })
}

#[cfg(test)]
mod tests;
