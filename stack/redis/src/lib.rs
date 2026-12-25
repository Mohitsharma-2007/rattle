//! `redis`: a blocking Redis client for the Rattle back end.
//!
//! Owns: `Connection`, which connects over plain TCP, or TLS 1.3 when
//! `Config::tls` gives the roots to trust, optionally signs in with `AUTH`
//! and picks a database with `SELECT`, sends commands as arrays of bulk
//! strings, and reads the replies with an incremental parser for RESP2 and
//! RESP3 (after `HELLO 3`). Typed helpers cover `GET`, `SET` with expiry,
//! `DEL`, `INCR` and `EXPIRE`; `pipe` sends several commands in one write and
//! reads all the replies.
//!
//! With `Config::tls` the certificate is always checked, against the roots
//! and the host name, before a password or a command is sent, and a server
//! that does not do TLS is an error, never a fall back to plain text. Without
//! it everything crosses the network readable: use that on a private network
//! only, never across the internet.
//!
//! Everything it decides is in the pure modules: `resp` parses what the
//! server sends and writes what we send, with limits on the nesting depth,
//! the element count, the bulk size, the line length and the total size of
//! a reply. What stays here is trusted I/O: the socket and the deadlines.
//!
//! The properties it keeps, tested in `tests.rs` and `tests/secure.rs`: the
//! same reply whether bytes arrive whole or one at a time; every length checked before it
//! allocates; no panic on what a server sends; a server error reply is
//! returned as an error that leaves the connection usable; a push message
//! is read and dropped, never taken for a reply; a reply of a type a typed
//! helper does not expect is a protocol error; a timeout or a protocol
//! error makes the connection unusable and every later call says
//! `Error::Unusable`; one deadline covers the whole reply, so a server that
//! sends a byte now and then cannot hold the caller.
//!
//! Like `ui`, these files are Rattle's Rust dialect (`.rs`), so rustc builds
//! them today; contracts come when a file is renamed to `.rt`.

pub mod error;
pub mod resp;

pub use error::Error;
pub use resp::{Limits, Parser, Value};
pub use x509::trust::Roots;

use resp::command;
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tls::client::{ClientConfig, ServerName};
use tls::stream::{ConnectError, TlsStream};
use x509::trust::RootVerifier;

/// Where and who.
#[derive(Clone)]
pub struct Config {
    pub host: String,
    pub port: u16,
    /// The password for `AUTH`, if the server requires one.
    pub password: Option<String>,
    /// The database for `SELECT`, if not the default 0.
    pub database: Option<u32>,
    /// Send `HELLO 3` on connect and read RESP3 replies. The default is
    /// RESP2, which every Redis server speaks without a handshake.
    pub resp3: bool,
    /// TLS, or none (plain text). See `Tls`.
    pub tls: Option<Tls>,
}

/// What it takes to talk TLS to the server. The chain must lead to one of
/// `roots` and the certificate must be for the name, or the connection is
/// refused before a password or a command is sent. There is no default set of
/// roots, and no setting that skips a check.
#[derive(Clone)]
pub struct Tls {
    /// The certificates that are trusted. An empty set trusts nothing, so no
    /// server passes.
    pub roots: Arc<Roots>,
    /// The name the certificate has to be for, a host name or an IP address.
    /// `None`: `Config::host`.
    pub server_name: Option<String>,
}

impl Tls {
    pub fn new(roots: Arc<Roots>) -> Tls {
        Tls { roots, server_name: None }
    }
}

impl std::fmt::Debug for Tls {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tls").field("roots", &self.roots.len()).field("server_name", &self.server_name).finish()
    }
}

impl Config {
    pub fn new(host: &str, port: u16) -> Config {
        Config { host: host.to_string(), port, password: None, database: None, resp3: false, tls: None }
    }
    pub fn password(mut self, password: &str) -> Config {
        self.password = Some(password.to_string());
        self
    }
    pub fn database(mut self, database: u32) -> Config {
        self.database = Some(database);
        self
    }
    pub fn resp3(mut self) -> Config {
        self.resp3 = true;
        self
    }
    /// Asks for TLS with the roots to trust; the name checked is `host`. The
    /// port has to be the server's TLS port (`tls-port`).
    pub fn tls(mut self, roots: Arc<Roots>) -> Config {
        self.tls = Some(Tls::new(roots));
        self
    }
    /// Asks for TLS with `tls` as it is.
    pub fn with_tls(mut self, tls: Tls) -> Config {
        self.tls = Some(tls);
        self
    }
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("password", &self.password.as_ref().map(|_| "..."))
            .field("database", &self.database)
            .field("resp3", &self.resp3)
            .field("tls", &self.tls)
            .finish()
    }
}

/// The deadlines and the parser limits.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// For connecting, the TLS handshake and the start-up commands (`HELLO`,
    /// `AUTH`, `SELECT`) together.
    pub connect_timeout: Duration,
    /// For one command, or for a whole `pipe` batch: writing and reading the
    /// replies under one deadline, so a server that sends a byte now and
    /// then cannot hold the caller. When it passes the connection is
    /// unusable.
    pub timeout: Duration,
    /// The limits of one reply: nesting depth, element count, bulk size,
    /// line length and total reply size.
    pub limits: Limits,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            connect_timeout: Duration::from_secs(10),
            timeout: Duration::from_secs(30),
            limits: Limits::default(),
        }
    }
}

/// The settings of the TLS client: the roots to trust and the name to check.
/// The name is parsed here, so that one that cannot be in a certificate is
/// refused before anything is connected.
fn secure_config(config: &Config, tls: &Tls) -> Result<Arc<ClientConfig>, Error> {
    let host = tls.server_name.as_deref().unwrap_or(&config.host);
    let name = ServerName::parse(host)
        .ok()
        .filter(can_be_certified)
        .ok_or(Error::BadRequest("the host is not a name that a certificate can be for"))?;
    Ok(Arc::new(ClientConfig::new(name, Box::new(RootVerifier::new(tls.roots.clone())))))
}

/// Whether the certificate check takes the name. `tls` lets through a host name
/// that looks like an address (`2130706433`, `0x7f000001`, `cache.123`), which
/// `x509` refuses, but only once the server has sent its certificate.
fn can_be_certified(name: &ServerName) -> bool {
    match name {
        ServerName::Dns(host) => x509::verify::ServerName::dns(host).is_ok(),
        ServerName::Ip(_) => true,
    }
}

fn failure(e: io::Error) -> Error {
    match e.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => Error::Timeout,
        kind => Error::Io(kind),
    }
}

/// The error of a start-up `AUTH` that the server refused. Of the server's own
/// words only the code stays (`WRONGPASS`): a server that does not know the
/// command repeats what it was sent, and an error may be written to a log.
fn refused_sign_in(error: Error) -> Error {
    let Error::Server(text) = error else { return error };
    let code = text.split(' ').next().filter(|word| !word.is_empty() && word.bytes().all(|b| b.is_ascii_uppercase()));
    Error::Server(format!("{} the server refused AUTH", code.unwrap_or("ERR")))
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

/// The most that ending a connection waits for the socket to take the
/// `close_notify` of TLS.
const END_WAIT: Duration = Duration::from_millis(100);

/// The socket, bare or inside TLS.
enum Transport {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

/// The transport and the parser: reads and writes that stop at a deadline.
struct Wire {
    transport: Transport,
    parser: Parser,
}

impl Wire {
    fn left(deadline: Instant) -> Result<Duration, Error> {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() { Err(Error::Timeout) } else { Ok(left) }
    }

    /// What an `io::Error` of the transport means. A failure of the secure
    /// channel (a changed record, an alert) has its own error. The end of the
    /// socket without a `close_notify` is the same `Io(UnexpectedEof)` as over
    /// plain TCP: a reply says where it ends, so a cut one is never returned.
    fn failed(&self, e: io::Error) -> Error {
        if let Transport::Tls(stream) = &self.transport
            && let Some(tls @ tls::stream::Error::Failed(_)) = stream.error()
        {
            return Error::Tls(tls);
        }
        failure(e)
    }

    /// Writes all of `bytes`. The timeout of a socket counts for each single
    /// `write`, and a slow reader lets each one make a little progress, so
    /// `write_all` could run on far past the deadline. The timeout is set to
    /// what is left before every `write` instead. And each `write` is given
    /// at most `WRITE_SLICE` bytes: on macOS the timeout counts each wait for
    /// room in the buffer, not the whole call, so one large `write` to a slow
    /// reader would never time out. (A TLS stream does the same with the
    /// deadline it is given.)
    fn write(&mut self, mut bytes: &[u8], deadline: Instant) -> Result<(), Error> {
        const WRITE_SLICE: usize = 64 * 1024;
        // Also for no bytes at all (an empty `pipe`): the flush below must not
        // meet the deadline of the call before.
        if let Transport::Tls(stream) = &mut self.transport {
            stream.set_deadline(Some(deadline));
        }
        while !bytes.is_empty() {
            let left = Self::left(deadline)?;
            let slice = &bytes[..bytes.len().min(WRITE_SLICE)];
            let result = match &mut self.transport {
                Transport::Plain(stream) => stream.set_write_timeout(Some(left)).and_then(|()| stream.write(slice)),
                Transport::Tls(stream) => stream.write(slice),
            };
            match result {
                Ok(0) => return Err(Error::Io(io::ErrorKind::WriteZero)),
                Ok(n) => bytes = &bytes[n..],
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {} // by a signal: try again
                Err(e) => return Err(self.failed(e)),
            }
        }
        // A TLS stream may have taken bytes that the socket has not: they go
        // out now, or the call fails.
        let flushed = match &mut self.transport {
            Transport::Plain(_) => Ok(()),
            Transport::Tls(stream) => stream.flush(),
        };
        flushed.map_err(|e| self.failed(e))
    }

    /// Reads one whole reply value, stopping at the deadline.
    fn read_value(&mut self, deadline: Instant) -> Result<Value, Error> {
        let mut chunk = [0u8; 32 * 1024];
        loop {
            if let Some(value) = self.parser.next_value()? {
                return Ok(value);
            }
            let left = Self::left(deadline)?;
            let result = match &mut self.transport {
                Transport::Plain(stream) => stream.set_read_timeout(Some(left)).and_then(|()| stream.read(&mut chunk)),
                Transport::Tls(stream) => {
                    stream.set_deadline(Some(deadline));
                    stream.read(&mut chunk)
                }
            };
            match result {
                Ok(0) => return Err(Error::Io(io::ErrorKind::UnexpectedEof)),
                Ok(n) => self.parser.feed(&chunk[..n]),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {} // by a signal: try again
                Err(e) => return Err(self.failed(e)),
            }
        }
    }

    /// Tells the server that no more comes, where the transport has a way to
    /// say it: TLS sends `close_notify`, best effort and within `END_WAIT`.
    fn say_end(&mut self) {
        if let Transport::Tls(stream) = &mut self.transport {
            stream.set_deadline(Some(Instant::now() + END_WAIT));
            let _ = stream.close();
        }
    }

    fn shut_down(&self) {
        let socket = match &self.transport {
            Transport::Plain(stream) => stream,
            Transport::Tls(stream) => stream.get_ref(),
        };
        let _ = socket.shutdown(Shutdown::Both);
    }

    /// Reads the reply to one command, stopping at the deadline. A push
    /// message is not a reply to a command: RESP3 allows one at any time, so
    /// it is read and dropped until a real reply arrives. One deadline
    /// covers the whole wait, pushes included.
    fn read_reply(&mut self, deadline: Instant) -> Result<Value, Error> {
        loop {
            let mut value = self.read_value(deadline)?;
            // RESP3 attributes are metadata in front of the real reply.
            while let Value::Attribute { reply, .. } = value {
                value = *reply;
            }
            if !matches!(value, Value::Push(_)) {
                return Ok(value);
            }
        }
    }
}

/// One session. Not for sharing between threads without a lock: one command
/// at a time.
pub struct Connection {
    wire: Wire,
    options: Options,
    unusable: bool,
}

impl Connection {
    /// Connects, runs the TLS handshake (when `config.tls` is set), then sends
    /// `AUTH` (when a password is set), `HELLO 3` (when `config.resp3`) and
    /// `SELECT` (when a database is set), in that order. One deadline,
    /// `connect_timeout`, covers connecting and all of them.
    pub fn connect(config: &Config, options: &Options) -> Result<Connection, Error> {
        let secure = config.tls.as_ref().map(|tls| secure_config(config, tls)).transpose()?;
        let deadline = Instant::now().checked_add(options.connect_timeout).ok_or(Error::BadRequest("the timeout is too long"))?;
        let (host, port) = (config.host.clone(), config.port);
        let mut addresses = resolve(deadline, move || (host.as_str(), port).to_socket_addrs().map(Iterator::collect))?.into_iter();
        let mut failed = io::ErrorKind::NotFound;
        let stream = loop {
            let Some(address) = addresses.next() else { return Err(Error::Connect(failed)) };
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Error::Timeout);
            }
            match TcpStream::connect_timeout(&address, left) {
                Ok(stream) => break stream,
                Err(e) if e.kind() == io::ErrorKind::TimedOut => return Err(Error::Timeout),
                Err(e) => failed = e.kind(),
            }
        };
        let _ = stream.set_nodelay(true);
        // TLS comes first and carries everything else: the password goes out
        // only once the server's certificate has been checked.
        let transport = match secure {
            None => Transport::Plain(stream),
            Some(secure) => match TlsStream::connect(stream, secure, Some(deadline)) {
                Ok(stream) => Transport::Tls(Box::new(stream)),
                Err(ConnectError::Tls(e)) => return Err(Error::Tls(e)),
                Err(ConnectError::Io(e)) => return Err(failure(e)),
            },
        };
        let mut conn = Connection {
            wire: Wire { transport, parser: Parser::new(options.limits) },
            options: *options,
            // Until it has signed in: a start-up that fails ends at once, with
            // no wait past the deadline for a `close_notify`.
            unusable: true,
        };
        // `AUTH` first: a server with a password answers `NOAUTH` to a
        // `HELLO` that comes before it.
        if let Some(password) = &config.password {
            conn.round_trip(&[b"AUTH", password.as_bytes()], deadline).map_err(refused_sign_in)?;
        }
        if config.resp3 {
            conn.round_trip(&[b"HELLO", b"3"], deadline)?;
        }
        if let Some(database) = config.database {
            let db = database.to_string();
            conn.round_trip(&[b"SELECT", db.as_bytes()], deadline)?;
        }
        conn.unusable = false;
        Ok(conn)
    }

    /// Sends one command and reads its one reply. A server error reply comes
    /// back as `Error::Server` and the connection stays usable; a timeout, a
    /// protocol error or an I/O error makes it unusable. A push message is
    /// not a reply: it is read and dropped while waiting.
    pub fn command(&mut self, args: &[&[u8]]) -> Result<Value, Error> {
        if self.unusable {
            return Err(Error::Unusable);
        }
        let deadline = Instant::now().checked_add(self.options.timeout).ok_or(Error::BadRequest("the timeout is too long"))?;
        let result = self.round_trip(args, deadline);
        if let Err(e) = &result {
            if !e.leaves_connection_usable() {
                self.make_unusable();
            }
        }
        result
    }

    /// Sends several commands in one write and reads all their replies, in
    /// order. One deadline, `options.timeout`, covers the whole batch: the
    /// write and every reply. A server error reply stays in its place in
    /// the vector as a `Value::Error` or `Value::BlobError`; the other
    /// replies are still read, so the connection stays in step. A push
    /// message is not a reply: it is read and dropped, and never shifts the
    /// replies. A timeout, a protocol error or an I/O error makes the
    /// connection unusable.
    pub fn pipe(&mut self, commands: &[&[&[u8]]]) -> Result<Vec<Value>, Error> {
        if self.unusable {
            return Err(Error::Unusable);
        }
        let deadline = Instant::now().checked_add(self.options.timeout).ok_or(Error::BadRequest("the timeout is too long"))?;
        let mut bytes = Vec::new();
        for args in commands {
            bytes.extend_from_slice(&command(args));
        }
        let result = (|| -> Result<Vec<Value>, Error> {
            self.wire.write(&bytes, deadline)?;
            let mut values = Vec::with_capacity(commands.len());
            for _ in 0..commands.len() {
                values.push(self.wire.read_reply(deadline)?);
            }
            Ok(values)
        })();
        if let Err(e) = &result {
            if !e.leaves_connection_usable() {
                self.make_unusable();
            }
        }
        result
    }

    /// Writes one command and reads its one reply, without checking
    /// `unusable`. Used by `connect` for the start-up commands.
    fn round_trip(&mut self, args: &[&[u8]], deadline: Instant) -> Result<Value, Error> {
        self.wire.write(&command(args), deadline)?;
        let value = self.wire.read_reply(deadline)?;
        match &value {
            Value::Error(message) => Err(Error::Server(message.clone())),
            Value::BlobError(bytes) => Err(Error::Server(String::from_utf8_lossy(bytes).into_owned())),
            _ => Ok(value),
        }
    }

    /// `GET key`: the value, or `None` when the key does not exist.
    pub fn get(&mut self, key: &str) -> Result<Option<Vec<u8>>, Error> {
        match self.command(&[b"GET", key.as_bytes()])? {
            Value::BulkString(Some(bytes)) => Ok(Some(bytes)),
            Value::BulkString(None) | Value::Null => Ok(None),
            other => Err(self.protocol_error(match other {
                Value::SimpleString(_) => "GET replied with a simple string",
                Value::Integer(_) => "GET replied with an integer",
                Value::Array(_) => "GET replied with an array",
                _ => "GET replied with an unexpected type",
            })),
        }
    }

    /// `SET key value`, with an optional expiry (`PX` milliseconds). An
    /// expiry under one millisecond is refused as `BadRequest` before
    /// anything is sent: it would be sent as `PX 0`, which the server
    /// rejects.
    pub fn set(&mut self, key: &str, value: &[u8], expiry: Option<Duration>) -> Result<(), Error> {
        let expiry_text = match expiry {
            Some(d) => {
                let millis = d.as_millis();
                if millis == 0 {
                    return Err(Error::BadRequest("the expiry is shorter than one millisecond"));
                }
                Some(millis.to_string())
            }
            None => None,
        };
        let mut args: Vec<&[u8]> = vec![b"SET", key.as_bytes(), value];
        if let Some(text) = &expiry_text {
            args.push(b"PX");
            args.push(text.as_bytes());
        }
        match self.command(&args)? {
            Value::SimpleString(_) => Ok(()),
            other => Err(self.protocol_error(match other {
                Value::Error(_) | Value::BlobError(_) => "SET replied with an error",
                _ => "SET replied with an unexpected type",
            })),
        }
    }

    /// `DEL key ...`: how many keys were removed.
    pub fn del(&mut self, keys: &[&str]) -> Result<i64, Error> {
        let mut args: Vec<&[u8]> = vec![b"DEL"];
        args.extend(keys.iter().map(|k| k.as_bytes()));
        match self.command(&args)? {
            Value::Integer(n) => Ok(n),
            other => Err(self.protocol_error(match other {
                Value::SimpleString(_) => "DEL replied with a simple string",
                _ => "DEL replied with an unexpected type",
            })),
        }
    }

    /// `INCR key`: the value after the increment.
    pub fn incr(&mut self, key: &str) -> Result<i64, Error> {
        match self.command(&[b"INCR", key.as_bytes()])? {
            Value::Integer(n) => Ok(n),
            other => Err(self.protocol_error(match other {
                Value::SimpleString(_) => "INCR replied with a simple string",
                Value::BulkString(_) => "INCR replied with a bulk string",
                _ => "INCR replied with an unexpected type",
            })),
        }
    }

    /// `EXPIRE key seconds`: whether the expiry was set (the key exists).
    pub fn expire(&mut self, key: &str, seconds: i64) -> Result<bool, Error> {
        let seconds = seconds.to_string();
        match self.command(&[b"EXPIRE", key.as_bytes(), seconds.as_bytes()])? {
            Value::Integer(0) => Ok(false),
            Value::Integer(1) => Ok(true),
            other => Err(self.protocol_error(match other {
                Value::Integer(_) => "EXPIRE replied with an unexpected integer",
                _ => "EXPIRE replied with an unexpected type",
            })),
        }
    }

    /// A protocol error from a typed helper: the reply to the command had a
    /// type the helper does not expect. Like every protocol error, it makes
    /// the connection unusable, so the stream can never be read out of step.
    fn protocol_error(&mut self, what: &'static str) -> Error {
        self.make_unusable();
        Error::Protocol(what)
    }

    fn make_unusable(&mut self) {
        self.unusable = true;
        self.wire.shut_down();
    }

    /// Whether the connection can run another command.
    pub fn is_usable(&self) -> bool {
        !self.unusable
    }

    /// Ends the connection.
    pub fn close(self) -> Result<(), Error> {
        drop(self);
        Ok(())
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        if !self.unusable {
            self.wire.say_end();
        }
        self.make_unusable();
    }
}

#[cfg(test)]
mod tests;
