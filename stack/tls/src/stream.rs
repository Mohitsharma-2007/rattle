//! `TlsStream`: a TLS 1.3 client connection (`ClientConnection`) over a socket, as `Read + Write`.
//!
//! `connect` runs the handshake to the end and then gives a stream. The certificate is judged by the
//! [`CertVerifier`](crate::client::CertVerifier) in the `ClientConfig` that the caller passes: there is none here and no
//! way to leave it out. This module only moves bytes between the socket and the state machine, and keeps the
//! rules that a stream has to keep and a state machine cannot:
//!
//! - **An end of the socket without a `close_notify` is an error** (RFC 9846 section 6.1, "truncation
//!   attack"). A `read` returns `Ok(0)` only after the peer's `close_notify`; before that, the end of the socket is
//!   `ErrorKind::UnexpectedEof` carrying [`Error::Truncated`], also during the handshake. Without this, an attacker
//!   who cuts the connection turns a short answer into what looks like a complete one.
//! - **`close` sends a `close_notify`** and flushes it; dropping a connected stream does the same, best effort.
//!   A drop does not wait: its write gets `DROP_WAIT` (20 ms) at most, whatever the deadline of the stream is, and
//!   a peer that reads nothing, with the send buffer full, loses the `close_notify` and nothing else. (An explicit
//!   `close` waits as long as the deadline of the stream allows: with `None`, as long as the socket does.) Nothing
//!   waits for the peer's `close_notify` (section 6.1 allows that).
//! - **A deadline reaches the socket.** With `Some(deadline)`, every read and write on the socket is given a
//!   timeout of what is left before it (a write of at most 64 KiB at a time, since the timeout of a socket counts
//!   each wait and not the whole call on some systems), and the call fails with `ErrorKind::TimedOut` once it has
//!   passed. A caller that wants each read to wait at most some time sets a new deadline before the read
//!   (`set_deadline`). With `None` the stream does not touch the timeouts of the socket at all.
//! - **A failure stays a failure.** After a handshake or channel error every call gives the same error again;
//!   the alert of ours has been written to the socket if it could be. `connect` gives a [`ConnectError`]; a read
//!   or a write gives an `io::Error` (its text says what happened, and its kind is `UnexpectedEof` for a
//!   truncation and `InvalidData` for a failure), and [`TlsStream::error`] gives the [`Error`] itself, which is
//!   set exactly when the stream gave such an error. (An `io::Error` cannot be taken apart in Rattle's `std`, so
//!   the structured error does not travel inside it.)
//! - **Nothing is lost on a timeout.** Bytes that the state machine wants to send are kept until the socket has
//!   taken them, so a write that timed out does not leave a hole in the stream; bytes that came in and are not yet
//!   handled are kept as well.
//!
//! Nothing here branches on a secret; it handles lengths and statuses. The input is a stranger's: one buffer
//! of 16 KiB is read at a time, and what the state machine does not take yet (its read queue is full) waits in
//! `pending`, at most one buffer.
//!
//! Status: plain Rust, tested against `ServerConnection` over loopback sockets and in the `client` crate against
//! `openssl s_server`. Not proved, no outside review.

use std::fmt;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::client::{ClientConfig, ClientConnection, Session, StartError, Status};
use crate::connection::{Failed, Random, SystemRandom};

/// The most bytes given to the socket in one `write`.
const WRITE_SLICE: usize = 64 * 1024;
/// The bytes read from the socket at a time.
const READ_SIZE: usize = 16 * 1024;
/// The most that dropping a stream waits for the socket to take its `close_notify`.
const DROP_WAIT: Duration = Duration::from_millis(20);

/// What a socket must be able to do for a deadline: the timeouts of `TcpStream`.
pub trait Timeouts {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()>;
    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()>;
}

impl Timeouts for TcpStream {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        TcpStream::set_read_timeout(self, timeout)
    }
    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        TcpStream::set_write_timeout(self, timeout)
    }
}

/// Why the secure channel failed or ended badly. `TlsStream::error` gives it; `connect` gives it in a `ConnectError`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The handshake or the channel failed. `from_peer` says whether the alert is the server's.
    Failed(Failed),
    /// The socket ended without the peer's `close_notify`: the data may have been cut short.
    Truncated,
    /// The connection could not be started (no random numbers, or a configuration that cannot be sent).
    Start(StartError),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Failed(failed) if failed.from_peer => {
                write!(f, "TLS: the server sent the alert {:?}: {}", failed.alert.description, failed.reason)
            }
            Error::Failed(failed) => write!(f, "TLS: {} (alert {:?} sent)", failed.reason, failed.alert.description),
            Error::Truncated => f.write_str("TLS: the connection ended without a close_notify, so the data may be cut short"),
            Error::Start(StartError::NoRandom) => f.write_str("TLS: the system has no random numbers to give"),
            Error::Start(StartError::BadConfig(why)) => write!(f, "TLS: the configuration cannot be used: {why}"),
        }
    }
}

impl std::error::Error for Error {}

/// Why `connect` gave no stream.
#[derive(Debug)]
pub enum ConnectError {
    /// The socket failed (a timeout, a reset): nothing says that the server is to blame.
    Io(io::Error),
    /// The handshake failed or ended badly: a refused certificate, an alert, a truncation.
    Tls(Error),
}

impl ConnectError {
    /// The kind of the `io::Error` that this is, or becomes: `UnexpectedEof` for a truncation, `InvalidData` for a
    /// failure.
    pub fn kind(&self) -> io::ErrorKind {
        match self {
            ConnectError::Io(e) => e.kind(),
            ConnectError::Tls(Error::Truncated) => io::ErrorKind::UnexpectedEof,
            ConnectError::Tls(Error::Failed(_)) => io::ErrorKind::InvalidData,
            ConnectError::Tls(Error::Start(_)) => io::ErrorKind::Other,
        }
    }
}

impl fmt::Display for ConnectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConnectError::Io(e) => write!(f, "{e}"),
            ConnectError::Tls(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ConnectError {}

impl From<ConnectError> for io::Error {
    fn from(error: ConnectError) -> io::Error {
        match error {
            ConnectError::Io(e) => e,
            ConnectError::Tls(e) => io_error(e),
        }
    }
}

fn io_error(error: Error) -> io::Error {
    let kind = match error {
        Error::Truncated => io::ErrorKind::UnexpectedEof,
        Error::Failed(_) => io::ErrorKind::InvalidData,
        Error::Start(_) => io::ErrorKind::Other,
    };
    io::Error::new(kind, error)
}

/// A TLS 1.3 client connection over `S` (see the module doc).
pub struct TlsStream<S: Read + Write + Timeouts> {
    inner: S,
    conn: ClientConnection,
    deadline: Option<Instant>,
    /// Bytes from the socket that the connection has not taken yet.
    pending: Vec<u8>,
    /// Bytes for the socket that it has not taken yet, from `sent` on.
    outbox: Vec<u8>,
    sent: usize,
    failed: Option<Failed>,
    /// The last failure or truncation that a call gave.
    error: Option<Error>,
    /// `close` was called: our `close_notify` is among what was or will be sent.
    closed: bool,
    /// All of it is out, the `close_notify` too.
    finished: bool,
}

impl<S: Read + Write + Timeouts> TlsStream<S> {
    /// Runs the handshake over `inner`, with the system's random numbers, and gives the stream when it is
    /// done. The certificate is judged by `config.verifier`; on a refusal the error says why and the alert has
    /// been sent. `deadline` covers the handshake and, unless changed, what comes after it.
    pub fn connect(inner: S, config: Arc<ClientConfig>, deadline: Option<Instant>) -> Result<TlsStream<S>, ConnectError> {
        TlsStream::connect_with(inner, config, Box::new(SystemRandom), deadline)
    }

    /// `connect` with a random source of the caller's.
    pub fn connect_with(
        inner: S,
        config: Arc<ClientConfig>,
        random: Box<dyn Random>,
        deadline: Option<Instant>,
    ) -> Result<TlsStream<S>, ConnectError> {
        let conn = ClientConnection::new(config, random).map_err(|e| ConnectError::Tls(Error::Start(e)))?;
        TlsStream::run(inner, conn, deadline)
    }

    /// As `connect`, with a hello that offers to resume `session` (`ClientConnection::resume`): with the configuration
    /// that the session came from, and a full handshake if the session is not offered or not taken. `is_resumed` says
    /// which it was.
    pub fn resume(inner: S, session: Session, deadline: Option<Instant>) -> Result<TlsStream<S>, ConnectError> {
        TlsStream::resume_with(inner, session, Box::new(SystemRandom), deadline)
    }

    /// `resume` with a random source of the caller's.
    pub fn resume_with(
        inner: S,
        session: Session,
        random: Box<dyn Random>,
        deadline: Option<Instant>,
    ) -> Result<TlsStream<S>, ConnectError> {
        let conn = ClientConnection::resume(session, random).map_err(|e| ConnectError::Tls(Error::Start(e)))?;
        TlsStream::run(inner, conn, deadline)
    }

    /// The handshake of `conn` over `inner`.
    fn run(inner: S, conn: ClientConnection, deadline: Option<Instant>) -> Result<TlsStream<S>, ConnectError> {
        let mut stream = TlsStream {
            inner,
            conn,
            deadline,
            pending: Vec::new(),
            outbox: Vec::new(),
            sent: 0,
            failed: None,
            error: None,
            closed: false,
            finished: false,
        };
        match stream.handshake() {
            Ok(()) => Ok(stream),
            Err(e) => Err(match stream.error {
                Some(tls) => ConnectError::Tls(tls),
                None => ConnectError::Io(e),
            }),
        }
    }

    fn handshake(&mut self) -> io::Result<()> {
        loop {
            self.flush_output()?;
            match self.conn.status() {
                Status::Connected { .. } => return Ok(()),
                Status::Failed(failed) => return Err(self.fail(failed)),
                // (a `close_notify` of the server's before the handshake is done is read past: the rest of the
                // input is dropped, and the end of the socket after it is a truncation)
                Status::Handshaking | Status::Closing => {}
            }
            if self.read_socket()? == 0 {
                return Err(self.truncated());
            }
        }
    }

    /// The protocol that ALPN agreed on, if any.
    pub fn alpn(&self) -> Option<Vec<u8>> {
        match self.conn.status() {
            Status::Connected { alpn } => alpn,
            _ => None,
        }
    }

    /// Whether the handshake resumed a session (`ClientConnection::is_resumed`).
    pub fn is_resumed(&self) -> bool {
        self.conn.is_resumed()
    }

    /// The session of the newest ticket that the server sent (`ClientConnection::take_session`), for `resume`. A
    /// server sends its tickets after the handshake: they are seen when something has been read.
    pub fn take_session(&mut self) -> Option<Session> {
        self.conn.take_session()
    }

    /// The certificate that the server presented for itself, as `ClientConnection::peer_certificate`.
    pub fn peer_certificate(&self) -> Option<&[u8]> {
        self.conn.peer_certificate()
    }

    /// The failure or truncation that the last call gave as an error, if it was one: what to tell the user. A
    /// timeout and the other errors of the socket are not here.
    pub fn error(&self) -> Option<Error> {
        self.error
    }

    /// The deadline for the reads and writes from now on (`None`: none, and the timeouts of the socket are left
    /// as they are).
    pub fn set_deadline(&mut self, deadline: Option<Instant>) {
        self.deadline = deadline;
    }

    pub fn get_ref(&self) -> &S {
        &self.inner
    }

    /// The socket. Reading or writing it directly breaks the stream.
    pub fn get_mut(&mut self) -> &mut S {
        &mut self.inner
    }

    /// Sends our `close_notify` and flushes. Nothing is read: the peer's own `close_notify` is not waited for.
    /// `Ok` says that the socket has taken everything. After an error of the socket (a timeout, say) the next call
    /// goes on with what is left.
    pub fn close(&mut self) -> io::Result<()> {
        if self.finished || self.failed.is_some() {
            return Ok(());
        }
        if !self.closed {
            self.closed = true;
            self.conn.close();
        }
        self.flush()?;
        self.finished = true;
        Ok(())
    }

    fn truncated(&mut self) -> io::Error {
        self.error = Some(Error::Truncated);
        io_error(Error::Truncated)
    }

    /// The error that a failure of the connection is, kept for `error`.
    fn failure(&mut self, failed: Failed) -> io::Error {
        self.error = Some(Error::Failed(failed));
        io_error(Error::Failed(failed))
    }

    fn fail(&mut self, failed: Failed) -> io::Error {
        self.failed = Some(failed);
        // The alert that we sent, if it did not go yet: best effort, the error is the one to report.
        let _ = self.flush_output();
        self.failure(failed)
    }

    fn left(&self) -> io::Result<Option<Duration>> {
        match self.deadline {
            None => Ok(None),
            Some(deadline) => {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() { Err(io::ErrorKind::TimedOut.into()) } else { Ok(Some(left)) }
            }
        }
    }

    fn arm_read(&self) -> io::Result<()> {
        match self.left()? {
            Some(left) => self.inner.set_read_timeout(Some(left)),
            None => Ok(()),
        }
    }

    fn arm_write(&self) -> io::Result<()> {
        match self.left()? {
            Some(left) => self.inner.set_write_timeout(Some(left)),
            None => Ok(()),
        }
    }

    /// Gives the socket what the connection has to send.
    fn flush_output(&mut self) -> io::Result<()> {
        let more = self.conn.output();
        if self.sent == self.outbox.len() {
            self.outbox.clear();
            self.sent = 0;
        }
        self.outbox.extend_from_slice(&more);
        while self.sent < self.outbox.len() {
            self.arm_write()?;
            let end = self.outbox.len().min(self.sent + WRITE_SLICE);
            match self.inner.write(&self.outbox[self.sent..end]) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(n) => self.sent += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Hands what is in `pending` to the connection, as far as it takes it.
    fn feed(&mut self) -> io::Result<()> {
        while !self.pending.is_empty() {
            match self.conn.receive(&self.pending) {
                Ok(0) => break,
                Ok(n) => {
                    self.pending.drain(..n);
                }
                Err(failed) => return Err(self.fail(failed)),
            }
        }
        // An answer to a `KeyUpdate`, say, goes out before anything else is read.
        self.flush_output()
    }

    /// One read from the socket, handed to the connection. The number of bytes read: 0 is the end of the socket.
    fn read_socket(&mut self) -> io::Result<usize> {
        // Never more than one buffer waits: what is left of the last read goes in first.
        self.feed()?;
        if !self.pending.is_empty() {
            return Err(io::Error::new(io::ErrorKind::Other, "TLS: the connection takes no more input"));
        }
        let mut buf = [0u8; READ_SIZE];
        let n = loop {
            self.arm_read()?;
            match self.inner.read(&mut buf) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                result => break result?,
            }
        };
        self.pending.extend_from_slice(&buf[..n]);
        self.feed()?;
        Ok(n)
    }
}

impl<S: Read + Write + Timeouts> Read for TlsStream<S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if let Some(failed) = self.failed {
            return Err(self.failure(failed));
        }
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            let data = self.conn.read(buf.len());
            if !data.is_empty() {
                buf[..data.len()].copy_from_slice(&data);
                // What was waiting for room in the read queue can come in now. A failed flush of an
                // answer (a passed deadline, a socket that takes no more) must not lose what was just
                // taken: the plaintext is the caller's, and the unsent bytes stay in `outbox` for the
                // next call, which flushes them or gives the same error again. A failure of the
                // connection itself is kept in `failed`, and the next call gives it.
                let _ = self.feed();
                return Ok(data.len());
            }
            if let Status::Failed(failed) = self.conn.status() {
                return Err(self.fail(failed));
            }
            if self.conn.end_of_input().is_ok() {
                return Ok(0);
            }
            if !self.pending.is_empty() {
                let before = self.pending.len();
                self.feed()?;
                if self.pending.len() < before {
                    continue;
                }
            }
            // (`read_socket` refuses to read while input is left over, so this cannot grow without bound)
            if self.read_socket()? == 0 {
                // The socket ended: only a `close_notify` that came before makes this an end of the data.
                return match self.conn.end_of_input() {
                    Ok(()) => Ok(0),
                    Err(_) => Err(self.truncated()),
                };
            }
        }
    }
}

impl<S: Read + Write + Timeouts> Write for TlsStream<S> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if let Some(failed) = self.failed {
            return Err(self.failure(failed));
        }
        if buf.is_empty() {
            return Ok(0);
        }
        if self.closed {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "the TLS stream was closed"));
        }
        // A deadline that has passed refuses the data before the connection takes it.
        self.left()?;
        self.flush_output()?;
        let n = match self.conn.write(buf) {
            Ok(0) => return Err(io::Error::new(io::ErrorKind::BrokenPipe, "the TLS connection takes no more data")),
            Ok(n) => n,
            Err(failed) => return Err(self.fail(failed)),
        };
        // The `n` bytes are the connection's now. If the socket does not take them yet, they wait in `outbox` and
        // the next call says why: failing here would make the caller send them again.
        let _ = self.flush_output();
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.flush_output()?;
        self.arm_write()?;
        self.inner.flush()
    }
}

impl<S: Read + Write + Timeouts> Drop for TlsStream<S> {
    fn drop(&mut self) {
        // Best effort: a stream that was never connected, failed or is finished has nothing to say. One whose
        // `close` failed still has the rest.
        if self.closed || matches!(self.conn.status(), Status::Connected { .. }) {
            // Never wait: with no deadline the write would block as long as the peer reads nothing, and a deadline
            // that is far away would hold the drop until then. What the socket does not take in `DROP_WAIT` is lost.
            let soon = Instant::now().checked_add(DROP_WAIT).unwrap_or_else(Instant::now);
            self.deadline = Some(self.deadline.map_or(soon, |deadline| deadline.min(soon)));
            let _ = self.close();
        }
    }
}

impl<S: Read + Write + Timeouts> fmt::Debug for TlsStream<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TlsStream {{ {:?}, .. }}", self.conn.status())
    }
}
