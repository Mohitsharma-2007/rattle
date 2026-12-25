//! The connection under the SMTP client, bare or inside TLS 1.3, and the
//! rules for getting from one to the other.
//!
//! Owns: `Tls` and `TlsMode` (what the caller asks for) and, inside the
//! crate, `Transport`. Never absorbs: the TLS protocol (`tls`), the check
//! of a certificate (`x509`), the SMTP conversation (`smtp`).
//!
//! The rules, tested in `tests/secure.rs`:
//! - The certificate must lead to one of the caller's roots, be valid now
//!   and be for the host. No setting skips a part of that;
//! - Whoever asks for TLS gets it or an error. `STARTTLS` that is missing
//!   or refused and a handshake that fails all end the connection, since
//!   someone on the path can cause each of them (RFC 3207 section 6);
//! - Nothing may follow the `220` that answers `STARTTLS`. A server speaks
//!   again only after our `ClientHello`, so bytes that are there already
//!   were added by someone on the path, to be read later as if they had
//!   come encrypted (the class of CVE-2011-0411). Bytes that come a moment
//!   later are read as TLS, which they are not, and the handshake fails;
//! - An end of the connection without `close_notify` is an error: in the
//!   handshake `Error::Tls`, after it the same `Error::Io` as over plain
//!   TCP, since a reply says itself where it ends.

use crate::smtp::Error;
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tls::client::{ClientConfig, ServerName};
use tls::stream::{ConnectError, TlsStream};
use x509::trust::{RootVerifier, Roots};

/// Where in the conversation TLS begins. The server's port decides it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TlsMode {
    /// From the first byte ("implicit TLS", RFC 8314): port 465.
    Implicit,
    /// After `EHLO`, with the command `STARTTLS` (RFC 3207): port 587, or 25.
    StartTls,
}

/// What it takes to talk TLS to the server. There is no default set of
/// roots, and no setting that skips the check of the certificate.
#[derive(Clone)]
pub struct Tls {
    /// The certificates that are trusted. An empty set trusts nothing, so
    /// no server passes.
    pub roots: Arc<Roots>,
    /// The name the certificate has to be for, a host name or an IP
    /// address. `None`: the host given to `Client::connect`.
    pub server_name: Option<String>,
    pub mode: TlsMode,
}

impl Tls {
    /// TLS from the first byte, as on port 465.
    pub fn implicit(roots: Arc<Roots>) -> Tls {
        Tls { roots, server_name: None, mode: TlsMode::Implicit }
    }

    /// `STARTTLS`, as on port 587.
    pub fn starttls(roots: Arc<Roots>) -> Tls {
        Tls { roots, server_name: None, mode: TlsMode::StartTls }
    }
}

/// The number of roots, not their bytes.
impl std::fmt::Debug for Tls {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tls")
            .field("roots", &self.roots.len())
            .field("server_name", &self.server_name)
            .field("mode", &self.mode)
            .finish()
    }
}

/// The settings of the TLS client: the roots to trust and the name to
/// check, `host` unless `tls` gives another.
pub(crate) fn client_config(host: &str, tls: &Tls) -> Result<Arc<ClientConfig>, Error> {
    let name = ServerName::parse(tls.server_name.as_deref().unwrap_or(host))
        .map_err(|_| Error::BadRequest("the host is not a name that a certificate can be for"))?;
    Ok(Arc::new(ClientConfig::new(name, Box::new(RootVerifier::new(tls.roots.clone())))))
}

/// Whether a line of the answer to `EHLO` lists `STARTTLS`: its first word,
/// in any letter case (RFC 5321 section 2.4).
pub(crate) fn is_starttls(line: &str) -> bool {
    line.split(' ').next().is_some_and(|word| word.eq_ignore_ascii_case("STARTTLS"))
}

/// The most that ending a connection waits for the socket to take the
/// `close_notify` of TLS.
const END_WAIT: Duration = Duration::from_millis(100);

/// The socket, bare or inside TLS. Reads and writes stop at the deadline
/// they are given; the client has one for the whole conversation.
pub(crate) enum Transport {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

impl Transport {
    pub(crate) fn is_encrypted(&self) -> bool {
        matches!(self, Transport::Tls(_))
    }

    /// Refuses a plain socket on which something is waiting to be read, or
    /// that the server has closed.
    pub(crate) fn nothing_waiting(&self) -> Result<(), Error> {
        let Transport::Plain(stream) = self else {
            return Err(Error::Protocol("the connection is encrypted already"));
        };
        stream.set_nonblocking(true).map_err(failure)?;
        let waiting = stream.peek(&mut [0u8; 1]);
        stream.set_nonblocking(false).map_err(failure)?;
        match waiting {
            Ok(0) => Err(Error::Io(io::ErrorKind::UnexpectedEof)),
            Ok(_) => Err(Error::Protocol("the server sent bytes after its answer to STARTTLS, before the TLS handshake")),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(()),
            Err(e) => Err(failure(e)),
        }
    }

    /// Runs the TLS handshake, the check of the certificate included.
    pub(crate) fn encrypted(self, config: Arc<ClientConfig>, deadline: Instant) -> Result<Transport, Error> {
        let Transport::Plain(stream) = self else {
            return Err(Error::Protocol("the connection is encrypted already"));
        };
        match TlsStream::connect(stream, config, Some(deadline)) {
            Ok(stream) => Ok(Transport::Tls(Box::new(stream))),
            Err(ConnectError::Tls(e)) => Err(Error::Tls(e)),
            Err(ConnectError::Io(e)) => Err(failure(e)),
        }
    }

    /// One read. `Ok(0)` is the end of the connection.
    pub(crate) fn read(&mut self, buf: &mut [u8], deadline: Instant) -> Result<usize, Error> {
        loop {
            let result = match self {
                Transport::Plain(stream) => {
                    stream.set_read_timeout(Some(left(deadline)?)).map_err(failure)?;
                    stream.read(buf)
                }
                Transport::Tls(stream) => {
                    stream.set_deadline(Some(deadline));
                    stream.read(buf)
                }
            };
            match result {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                result => return result.map_err(|e| self.failed(e)),
            }
        }
    }

    pub(crate) fn write_all(&mut self, mut bytes: &[u8], deadline: Instant) -> Result<(), Error> {
        while !bytes.is_empty() {
            let slice = &bytes[..bytes.len().min(64 * 1024)];
            let result = match self {
                Transport::Plain(stream) => {
                    stream.set_write_timeout(Some(left(deadline)?)).map_err(failure)?;
                    stream.write(slice)
                }
                Transport::Tls(stream) => {
                    stream.set_deadline(Some(deadline));
                    stream.write(slice)
                }
            };
            match result {
                Ok(0) => return Err(Error::Io(io::ErrorKind::WriteZero)),
                Ok(n) => bytes = &bytes[n..],
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(self.failed(e)),
            }
        }
        // What a TLS stream has taken but not given to the socket yet goes
        // out now, or says why not.
        if let Transport::Tls(stream) = self {
            let flushed = stream.flush();
            flushed.map_err(|e| self.failed(e))?;
        }
        Ok(())
    }

    /// Ends the connection, with TLS's `close_notify` first: best effort and
    /// within `END_WAIT`, also when the deadline of the conversation has
    /// passed.
    pub(crate) fn shut_down(&mut self) {
        let socket = match self {
            Transport::Plain(stream) => stream,
            Transport::Tls(stream) => {
                stream.set_deadline(Some(Instant::now() + END_WAIT));
                let _ = stream.close();
                stream.get_mut()
            }
        };
        let _ = socket.shutdown(Shutdown::Both);
    }

    /// What an `io::Error` of the connection means: a failure of TLS has its
    /// own error, the rest is the socket's. The end of the socket without a
    /// `close_notify` is the socket's too: the stream still names it when a
    /// later call fails for another reason, such as the deadline.
    fn failed(&self, e: io::Error) -> Error {
        if let Transport::Tls(stream) = self
            && let Some(tls @ tls::stream::Error::Failed(_)) = stream.error()
        {
            return Error::Tls(tls);
        }
        failure(e)
    }
}

fn left(deadline: Instant) -> Result<Duration, Error> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() { Err(Error::Timeout) } else { Ok(left) }
}

fn failure(e: io::Error) -> Error {
    match e.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => Error::Timeout,
        kind => Error::Io(kind),
    }
}
