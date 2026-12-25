//! `https`: HTTPS for `server`. It joins three crates that know nothing of each other: `tls` (the protocol, as
//! bytes in and bytes out), `server` (HTTP over a stream, with its limits and its stop) and the operating system's
//! socket. See [the plan](../../rfcs/0398-https.md), step 8.
//!
//! ```text
//!   let tls = https::Tls::from_pem_files(chain_path, key_path)?;      // read once, at start
//!   https::serve(TcpListener::bind("0.0.0.0:8443")?, router, tls)?;  // or https::server(..) for a Stopper
//! ```
//!
//! [`Tls`] is a `server::Transport`: it makes each connection's [`TlsStream`], which is `Read + Write`, so the
//! server's reading, timeouts and limits work on it as on a socket. Nothing here parses HTTP, nothing in `server`
//! knows TLS.
//!
//! # What it keeps
//!
//! Tested in `tests.rs`, against `openssl s_client` and `curl` and over relays that cut and slow the bytes:
//!
//! * A handshake is done by [`Tls::accept`] within the `deadline` that `server` gives (a total, not per read) and
//!   fails with `TimedOut` when it is not. A client that fails it gets the alert that `tls` queued, written within
//!   one second; the connection is closed and counted by the server (`Stopper::handshakes`).
//! * `TlsStream::read` returns `Ok(0)` only after the peer's `close_notify`. A connection that ends without one is
//!   `UnexpectedEof`, so a body that was cut is never taken for a whole one. The same for a connection that the peer
//!   ended with an alert (`ConnectionAborted`) or with bytes that are not TLS (`InvalidData`).
//! * A client may close its side as soon as it has sent, even in the same flight as its `Finished` (TLS 1.3 allows
//!   it, RFC 8446 section 6.1): what it sent before its `close_notify` is read, then `Ok(0)`. A client that closes
//!   before it has sent any data has not made a connection: `accept` says `UnexpectedEof`.
//! * A timeout, from the socket's read or write timeout, is passed on as it is (`TimedOut` or `WouldBlock`), and
//!   nothing is lost: the stream keeps the half record that it has read and the bytes that the socket did not take,
//!   and goes on when the call is made again. So the server's own timeouts and ticks work on it unchanged.
//! * `write` takes what the connection takes (at most 2^16 bytes at a time) and says how many; the records are
//!   written before it returns, unless the socket times out first, then they are written by the next call or by
//!   `flush`.
//! * Dropping a stream that was set up says `close_notify` (best effort, with one second to write it), after what is
//!   still unsent. Not when the last answer broke off or could not be written (`Transport::abandon`), nor in a
//!   panic: then the connection just ends, so the client knows that the body was cut.
//! * The ALPN list is `h2`, then `http/1.1`: the server picks, and it prefers `h2` (RFC 7301 section 3.2). A
//!   client that offers `h2` gets HTTP/2 from `server` on the decrypted stream, with no look for the preface
//!   (RFC 9113 sections 3.2 and 3.4); one that offers `http/1.1` and not `h2` gets HTTP/1.1. A client that offers
//!   ALPN with neither is refused (`no_application_protocol`); one that offers none is served HTTP/1.1.
//!   HTTP/3 is not chosen here: it has a socket of its own, in [`h3`].
//! * The rules of RFC 9113 section 9.2 that the code can see. TLS 1.3 only (`tls` refuses an older hello with
//!   `protocol_version`), so the TLS 1.2 rules (9.2.1: no renegotiation; 9.2.2: the cipher suite blocklist) have
//!   nothing to apply to, and TLS 1.3 has no renegotiation and no compression (`tls` takes the one null method).
//!   Section 9.2.3: the server never sends a post-handshake `CertificateRequest`; it asks for no client
//!   certificate at all.
//! * The certificate and the key are checked together at start: a key that is not the one in the first
//!   certificate is `ConfigError::KeyDoesNotMatch`, not a failed handshake in every browser.
//!
//! A `101` hands over the `TlsStream` itself (a `Wire`), so a WebSocket route works over TLS as over plain HTTP.
//!
//! Not here: a TLS client (`wss://` from `client`), reloading a certificate (restart), client
//! certificates, resumption, SNI-based choice of certificate (one is served), OCSP stapling, keys that are not P-256. `tls` is plain Rust, tested and not proved, and has had no
//! outside review: put a proxy in front of a public server until it has.

use std::fmt;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub mod h3;

use crypto::p256::SigningKey;
use http::response::Wire;
use http::router::Router;
use server::{Handler, Server, Transport};
use tls::connection::{EcdsaP256, Failed, Limits, ServerConfig, ServerConnection, Status, SystemRandom};
use tls::pem::{self, PemError};

/// The largest PEM file that `from_pem_files` reads.
pub const MAX_PEM_FILE: u64 = 1 << 20;
/// The most bytes in the chain, all certificates together: what `tls` documents as the size that the flight is
/// planned for.
pub const MAX_CHAIN: usize = (1 << 16) - 1;
/// How long a close, or the alert of a failed handshake, may take to be written.
const FAREWELL: Duration = Duration::from_secs(1);
/// How much is read from the socket at once: a record and a bit.
const READ_SIZE: usize = 16 * 1024 + 512;

/// Why a certificate and a key could not be made into a [`Tls`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigError {
    /// The PEM text is not what it should be.
    Pem(PemError),
    /// A file could not be read: why, and which. (Too large is `InvalidData`.)
    Read(ErrorKind, PathBuf),
    /// The key is not the one of the first certificate.
    KeyDoesNotMatch,
    /// The certificates are over [`MAX_CHAIN`] bytes together.
    ChainTooBig,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::Pem(error) => write!(f, "{error}"),
            ConfigError::Read(kind, path) => write!(f, "cannot read {}: {kind}", path.display()),
            ConfigError::KeyDoesNotMatch => f.write_str("the private key is not the key of the first certificate"),
            ConfigError::ChainTooBig => write!(f, "the certificate chain is over {MAX_CHAIN} bytes"),
        }
    }
}

impl std::error::Error for ConfigError {}

impl From<PemError> for ConfigError {
    fn from(error: PemError) -> ConfigError {
        ConfigError::Pem(error)
    }
}

/// A certificate chain and its key, ready to serve: cheap to clone (the clones share it).
#[derive(Clone)]
pub struct Tls {
    config: Arc<ServerConfig>,
    /// The same for HTTP/3.
    quic: Arc<ServerConfig>,
}

impl Tls {
    /// From the DER of the certificates (the server's own first) and the P-256 key of the first.
    pub fn new(chain: Vec<Vec<u8>>, key: SigningKey) -> Result<Tls, ConfigError> {
        let first = chain.first().ok_or(PemError::NoBlock("CERTIFICATE"))?;
        if chain.iter().map(Vec::len).sum::<usize>() > MAX_CHAIN {
            return Err(ConfigError::ChainTooBig);
        }
        if pem::certificate_p256_key(first)? != key.public_key() {
            return Err(ConfigError::KeyDoesNotMatch);
        }
        let config = |chain, alpn, key| {
            let mut config = ServerConfig::new(chain, Box::new(EcdsaP256(key)));
            config.alpn = alpn;
            // (a hello is a few kilobytes; nothing else that is read before the handshake is done is larger)
            config.limits = Limits { max_message: 16 * 1024, ..Limits::default() };
            config
        };
        // (HTTP/3 has a list of its own, since it is spoken over QUIC and nowhere else: RFC 9114 section 3.1)
        let quic = config(chain.clone(), vec![b"h3".to_vec()], key.clone());
        // (in the order of our preference: RFC 7301 section 3.2 lets the server choose)
        let config = config(chain, vec![b"h2".to_vec(), b"http/1.1".to_vec()], key);
        Ok(Tls { config: Arc::new(config), quic: Arc::new(quic) })
    }

    /// From the text of a chain file (`fullchain.pem`) and of a key file (`privkey.pem`).
    pub fn from_pem(chain: &str, key: &str) -> Result<Tls, ConfigError> {
        Tls::new(pem::certificates(chain)?, pem::p256_key(key)?)
    }

    /// The same, from two files, read once.
    pub fn from_pem_files(chain: &Path, key: &Path) -> Result<Tls, ConfigError> {
        Tls::from_pem(&read_text(chain)?, &read_text(key)?)
    }
}

fn read_text(path: &Path) -> Result<String, ConfigError> {
    let failed = |kind: ErrorKind| ConfigError::Read(kind, path.to_path_buf());
    let file = std::fs::File::open(path).map_err(|e| failed(e.kind()))?;
    let mut text = String::new();
    // One byte more than allowed, to see that there is more.
    file.take(MAX_PEM_FILE + 1).read_to_string(&mut text).map_err(|e| failed(e.kind()))?;
    if text.len() as u64 > MAX_PEM_FILE {
        return Err(failed(ErrorKind::InvalidData));
    }
    Ok(text)
}

impl Transport for Tls {
    type Stream = TlsStream;
    const RAW: bool = false;

    fn accept(&self, socket: &Arc<TcpStream>, deadline: Instant) -> io::Result<TlsStream> {
        let connection = ServerConnection::new(Arc::clone(&self.config), Box::new(SystemRandom));
        let mut stream = TlsStream { socket: Arc::clone(socket), connection, unread: Vec::new(), unsent: Vec::new(), early: Vec::new(), eof: false, http2: false, abandoned: false };
        // The handshake sets the socket's timeouts to the time left; the socket goes back as it was found.
        let before = (socket.read_timeout().ok().flatten(), socket.write_timeout().ok().flatten());
        let done = stream.handshake(deadline);
        let _ = socket.set_read_timeout(before.0);
        let _ = socket.set_write_timeout(before.1);
        match done {
            Ok(()) => Ok(stream),
            // (a read that waited out its timeout says `WouldBlock` on some systems)
            Err(e) if e.kind() == ErrorKind::WouldBlock => Err(ErrorKind::TimedOut.into()),
            Err(e) => Err(e),
        }
    }

    fn is_secure(&self) -> bool {
        true
    }

    fn speaks_http2(&self, stream: &TlsStream) -> bool {
        stream.http2
    }

    fn abandon(&self, mut stream: TlsStream) {
        stream.abandoned = true;
    }
}

/// A server with TLS, from a listener and a [`Tls`]. Take a `Stopper` from it, as from a plain `server::Server`.
pub fn server(listener: TcpListener, tls: Tls) -> io::Result<Server<Tls>> {
    Server::with_transport(listener, tls)
}

/// `server::serve` for HTTPS: serves `router` until accepting fails.
pub fn serve(listener: TcpListener, router: Router<Handler>, tls: Tls) -> io::Result<()> {
    server(listener, tls)?.serve(router)
}

/// One TLS connection over a socket that the server shares: `Read + Write` on the application data.
pub struct TlsStream {
    socket: Arc<TcpStream>,
    connection: ServerConnection,
    /// What the socket gave and the connection has not taken yet.
    unread: Vec<u8>,
    /// What the connection wants written and the socket has not taken yet.
    unsent: Vec<u8>,
    /// Application data that came before a `close_notify` in the handshake's last flight: read first.
    early: Vec<u8>,
    /// The socket has ended.
    eof: bool,
    /// ALPN chose `h2`.
    http2: bool,
    /// The last answer broke off (`Transport::abandon`): the end must not look like the end of a whole one.
    abandoned: bool,
}

/// The time left until `deadline`, or `TimedOut`.
fn time_left(deadline: Instant) -> io::Result<Duration> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        Err(ErrorKind::TimedOut.into())
    } else {
        Ok(left)
    }
}

impl TlsStream {
    /// Writes what the connection has queued, and what the socket did not take before. With a `deadline`, each
    /// write waits at most what is left of it. On an error nothing is lost: what was not written stays.
    fn send(&mut self, deadline: Option<Instant>) -> io::Result<()> {
        self.unsent.extend(self.connection.output());
        let mut at = 0;
        let result = loop {
            if at == self.unsent.len() {
                break Ok(());
            }
            if let Some(deadline) = deadline {
                match time_left(deadline) {
                    Ok(left) => {
                        let _ = self.socket.set_write_timeout(Some(left));
                    }
                    Err(e) => break Err(e),
                }
            }
            match (&*self.socket).write(&self.unsent[at..]) {
                Ok(0) => break Err(ErrorKind::WriteZero.into()),
                Ok(n) => at += n,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => break Err(e),
            }
        };
        self.unsent.drain(..at);
        result
    }

    /// Reads once from the socket into `unread`. With a `deadline`, waits at most what is left of it.
    fn fill(&mut self, deadline: Option<Instant>) -> io::Result<()> {
        if let Some(deadline) = deadline {
            let _ = self.socket.set_read_timeout(Some(time_left(deadline)?));
        }
        let mut chunk = [0u8; READ_SIZE];
        loop {
            match (&*self.socket).read(&mut chunk) {
                Ok(0) => self.eof = true,
                Ok(n) => self.unread.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
            return Ok(());
        }
    }

    /// Gives `unread` to the connection. Whatever it takes is gone from `unread`. A connection that failed has
    /// queued its alert: it is written (within `FAREWELL`) before the error is returned.
    fn process(&mut self) -> io::Result<()> {
        let taken = match self.connection.receive(&self.unread) {
            Ok(taken) => taken,
            Err(failed) => return Err(self.failure(failed)),
        };
        self.unread.drain(..taken);
        if taken == 0 && !self.unread.is_empty() {
            // (not reached: with nothing waiting to be read or sent, the connection takes at least a byte)
            return Err(io::Error::other("tls: the connection took no bytes"));
        }
        Ok(())
    }

    fn failure(&mut self, failed: Failed) -> io::Error {
        // The alert is the connection's own, queued once; the peer's is not answered.
        let _ = self.send(Some(Instant::now() + FAREWELL));
        let kind = if failed.from_peer { ErrorKind::ConnectionAborted } else { ErrorKind::InvalidData };
        io::Error::new(kind, format!("tls: {}", failed.reason))
    }

    /// Runs the handshake until the connection is set up or `deadline` has passed.
    fn handshake(&mut self, deadline: Instant) -> io::Result<()> {
        loop {
            match self.connection.status() {
                Status::Connected { .. } => {
                    self.http2 = self.connection.alpn() == Some(b"h2".as_slice());
                    return self.send(Some(deadline));
                }
                // (`Closing`: the client's `close_notify` came with its `Finished`, or before it. With data before
                // it, the handshake was done and the client closed its side at once: the data is served, and
                // reading ends with `Ok(0)` after it. Without, a client that leaves while it sets the connection up
                // is not a connection to serve. Either way the stream's drop answers the `close_notify`.)
                Status::Closing => {
                    self.early = self.connection.read(usize::MAX);
                    self.http2 = self.connection.alpn() == Some(b"h2".as_slice());
                    if self.early.is_empty() {
                        return Err(io::Error::new(ErrorKind::UnexpectedEof, "tls: the client closed the connection during the handshake"));
                    }
                    return self.send(Some(deadline));
                }
                Status::Failed(failed) => return Err(self.failure(failed)),
                Status::Handshaking => {}
            }
            self.send(Some(deadline))?;
            if !self.unread.is_empty() {
                self.process()?;
            } else if self.eof {
                return Err(io::Error::new(ErrorKind::UnexpectedEof, "tls: the client left during the handshake"));
            } else {
                self.fill(Some(deadline))?;
            }
        }
    }
}

impl Read for TlsStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if !self.early.is_empty() {
            let n = buf.len().min(self.early.len());
            buf[..n].copy_from_slice(&self.early[..n]);
            self.early.drain(..n);
            return Ok(n);
        }
        loop {
            let data = self.connection.read(buf.len());
            if !data.is_empty() {
                buf[..data.len()].copy_from_slice(&data);
                return Ok(data.len());
            }
            if let Status::Failed(failed) = self.connection.status() {
                return Err(self.failure(failed));
            }
            // What the connection queued (an answer to a `KeyUpdate`) goes out before we wait for more.
            self.send(None)?;
            if !self.unread.is_empty() {
                self.process()?;
            } else if self.connection.end_of_input().is_ok() {
                return Ok(0);
            } else if self.eof {
                return Err(io::Error::new(ErrorKind::UnexpectedEof, "tls: the connection ended without a close_notify"));
            } else {
                self.fill(None)?;
            }
        }
    }
}

/// What a `101` hands over: the stream, and the timeouts of the socket under it, which the stream's reads and
/// writes already obey (a timed-out call loses nothing).
impl Wire for TlsStream {
    fn set_read_timeout(&self, wait: Option<Duration>) -> io::Result<()> {
        self.socket.set_read_timeout(wait)
    }

    fn set_write_timeout(&self, wait: Option<Duration>) -> io::Result<()> {
        self.socket.set_write_timeout(wait)
    }
}

impl Write for TlsStream {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.is_empty() {
            return Ok(0);
        }
        // What is still unsent is first: a stream that the socket does not drain takes no more.
        self.send(None)?;
        let mut taken = self.connection.write(data).map_err(|failed| self.failure(failed))?;
        if taken == 0 {
            // No room under the write bound, or no data allowed any more.
            self.send(None)?;
            taken = self.connection.write(data).map_err(|failed| self.failure(failed))?;
            if taken == 0 {
                return Err(io::Error::new(ErrorKind::BrokenPipe, "tls: the connection is closed"));
            }
        }
        match self.send(None) {
            // The bytes are accepted and are kept: `flush`, or the next call, writes them.
            Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => {}
            Err(e) => return Err(e),
            Ok(()) => {}
        }
        Ok(taken)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.send(None)
    }
}

impl Drop for TlsStream {
    fn drop(&mut self) {
        // (a connection that was never set up, or that failed, has said what it had to say: its alert)
        // A `close_notify` says that all that was to be said was said (RFC 8446 section 6.1): not after an answer
        // that broke off, nor when a panic takes the stream down.
        let cut = self.abandoned || std::thread::panicking();
        if !cut && matches!(self.connection.status(), Status::Connected { .. } | Status::Closing) {
            self.connection.close();
            let _ = self.socket.set_write_timeout(Some(FAREWELL));
            let _ = self.send(Some(Instant::now() + FAREWELL));
        }
    }
}

#[cfg(test)]
mod tests;
