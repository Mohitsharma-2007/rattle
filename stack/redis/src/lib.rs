//! `redis`: a blocking Redis client for the Rattle back end.
//!
//! Owns: `Connection`, which connects over plain TCP, or TLS 1.3 when
//! `Config::tls` gives the roots to trust, optionally signs in with `AUTH`
//! and picks a database with `SELECT`, sends commands as arrays of bulk
//! strings, and reads the replies with an incremental parser for RESP2 and
//! RESP3 (after `HELLO 3`). Typed helpers cover `GET`, `SET` with expiry,
//! `DEL`, `INCR` and `EXPIRE`; `pipe` sends several commands in one write and
//! reads all the replies. On Unix a local socket can carry the same session.
//!
//! And `Subscriber`, which a connection becomes with `into_subscriber`: it
//! subscribes to channels, waits for their messages and does nothing else
//! (`SUBSCRIBE`, `UNSUBSCRIBE`, `PING`). What it decides is in `subscribe`.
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
pub mod subscribe;

pub use error::Error;
pub use resp::{Limits, Parser, Value};
pub use subscribe::{Message, QueueLimits};
pub use x509::trust::Roots;

use resp::command;
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
#[cfg(unix)]
use std::os::unix::net::{SocketAddr as UnixAddr, UnixStream};
#[cfg(unix)]
use std::path::Path;
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::Arc;
#[cfg(unix)]
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};
use subscribe::{Call, Queue, Step, Subscriptions};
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

/// Waits for a blocking system call, such as address lookup, until the
/// deadline. If it takes longer, the thread finishes on its own.
fn connect_before<T: Send + 'static>(
    deadline: Instant,
    call: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> Result<T, Error> {
    let (done, answer) = channel();
    std::thread::Builder::new().spawn(move || drop(done.send(call()))).map_err(|e| Error::Connect(e.kind()))?;
    match answer.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        Ok(found) => found.map_err(|e| Error::Connect(e.kind())),
        Err(RecvTimeoutError::Timeout) => Err(Error::Timeout),
        Err(RecvTimeoutError::Disconnected) => Err(Error::Connect(io::ErrorKind::Other)),
    }
}

#[cfg(unix)]
struct Slots {
    free: Mutex<usize>,
    returned: Condvar,
}

#[cfg(unix)]
impl Slots {
    const fn new(capacity: usize) -> Self {
        Self { free: Mutex::new(capacity), returned: Condvar::new() }
    }

    fn take(&self, deadline: Instant) -> Result<Slot<'_>, Error> {
        let free = self.free.lock().unwrap_or_else(PoisonError::into_inner);
        let wait = deadline.saturating_duration_since(Instant::now());
        let (mut free, _) = self.returned.wait_timeout_while(free, wait, |free| *free == 0)
            .unwrap_or_else(PoisonError::into_inner);
        if *free == 0 {
            return Err(Error::Timeout);
        }
        if Instant::now() >= deadline {
            // The slot we woke for is still free. Let another waiter take it.
            self.returned.notify_one();
            return Err(Error::Timeout);
        }
        *free -= 1;
        Ok(Slot(self))
    }
}

#[cfg(unix)]
struct Slot<'a>(&'a Slots);

#[cfg(unix)]
impl Drop for Slot<'_> {
    fn drop(&mut self) {
        *self.0.free.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        self.0.returned.notify_one();
    }
}

#[cfg(unix)]
fn open_unix(path: &Path, deadline: Instant) -> Result<UnixStream, Error> {
    static PENDING: Slots = Slots::new(16);

    Wire::left(deadline)?;
    let address = UnixAddr::from_pathname(path).map_err(|e| Error::Connect(e.kind()))?;
    let stream = open_in(&PENDING, deadline, move || UnixStream::connect_addr(&address))?;
    Wire::left(deadline)?;
    Ok(stream)
}

/// Opens in one of the `slots`. The system can keep `open` blocked past the
/// caller's deadline, and the slot is held until it returns.
#[cfg(unix)]
fn open_in<T: Send + 'static>(
    slots: &'static Slots,
    deadline: Instant,
    open: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> Result<T, Error> {
    let pending = slots.take(deadline)?;
    connect_before(deadline, move || {
        let _pending = pending;
        open()
    })
}

/// What setting a timeout on a Unix socket gave. On macOS that fails once the
/// server has closed. No read or write waits then, so go on: a read still gets
/// what the server said before, such as why it closed.
#[cfg(unix)]
fn unless_closed(set: io::Result<()>) -> io::Result<()> {
    set.or_else(|e| if e.kind() == io::ErrorKind::InvalidInput { Ok(()) } else { Err(e) })
}

/// The most that ending a connection waits for the socket to take the
/// `close_notify` of TLS.
const END_WAIT: Duration = Duration::from_millis(100);

/// The socket, bare or inside TLS.
enum Transport {
    Plain(TcpStream),
    #[cfg(unix)]
    Unix(UnixStream),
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
                #[cfg(unix)]
                Transport::Unix(stream) => unless_closed(stream.set_write_timeout(Some(left))).and_then(|()| stream.write(slice)),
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
            #[cfg(unix)]
            Transport::Unix(_) => Ok(()),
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
                #[cfg(unix)]
                Transport::Unix(stream) => unless_closed(stream.set_read_timeout(Some(left))).and_then(|()| stream.read(&mut chunk)),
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
        let _ = match &self.transport {
            Transport::Plain(stream) => stream.shutdown(Shutdown::Both),
            #[cfg(unix)]
            Transport::Unix(stream) => stream.shutdown(Shutdown::Both),
            Transport::Tls(stream) => stream.get_ref().shutdown(Shutdown::Both),
        };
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
        let addresses: Vec<SocketAddr> = connect_before(deadline, move || (host.as_str(), port).to_socket_addrs().map(Iterator::collect))?;
        let mut addresses = addresses.into_iter();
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
        Self::start(transport, config, options, deadline)
    }

    /// Connects to a Unix socket. Uses the password, protocol and database
    /// from `config`. The path takes the place of the host and port.
    /// One deadline covers connecting and the start-up commands.
    #[cfg(unix)]
    pub fn connect_unix(path: impl AsRef<Path>, config: &Config, options: &Options) -> Result<Connection, Error> {
        if config.tls.is_some() {
            return Err(Error::BadRequest("TLS requires a TCP connection"));
        }
        let deadline = Instant::now().checked_add(options.connect_timeout).ok_or(Error::BadRequest("the timeout is too long"))?;
        let stream = open_unix(path.as_ref(), deadline)?;
        Self::start(Transport::Unix(stream), config, options, deadline)
    }

    fn start(transport: Transport, config: &Config, options: &Options, deadline: Instant) -> Result<Connection, Error> {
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

    /// Makes this connection one that subscribes. Nothing is sent. The
    /// subscriber uses the deadlines and the parser limits the connection was
    /// made with, and holds at most `queue` of messages that come while one of
    /// its calls waits for its confirmation.
    pub fn into_subscriber(self, queue: QueueLimits) -> Subscriber {
        Subscriber { conn: self, state: Subscriptions::new(), queue: Queue::new(queue) }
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

/// A connection that subscribes to channels (`Connection::into_subscriber`).
/// It only changes its channels, waits for messages and sends `PING`: a RESP2
/// server takes nothing else from a connection with subscriptions.
///
/// One call at a time, as on a `Connection`. `subscribe` and `unsubscribe`
/// return when the server has confirmed every channel; a message that comes
/// before that is kept in a bounded queue and `next_message` gives it first.
/// Redis delivers a message at most once and keeps none for a subscriber that
/// is away, so a connection that is lost is an error for the caller and never
/// made again here: whoever connects again knows that messages may be missing.
pub struct Subscriber {
    conn: Connection,
    state: Subscriptions,
    queue: Queue,
}

impl Subscriber {
    /// `SUBSCRIBE channel ...`, and waits for the confirmation of each
    /// channel. One deadline, `options.timeout`, covers all of it.
    ///
    /// An error reply of the server (no permission for a channel, say) is
    /// `Error::Server`: nothing was subscribed and the subscriber stays
    /// usable. A timeout, a lost connection, a full queue or an answer that
    /// does not fit the command makes it unusable.
    pub fn subscribe(&mut self, channels: &[&[u8]]) -> Result<(), Error> {
        self.call(Call::Subscribe, b"SUBSCRIBE", channels)
    }

    /// `UNSUBSCRIBE channel ...`, and waits for the confirmation of each
    /// channel. A channel that is not subscribed is confirmed too. Messages
    /// of the channel that were on their way before the server confirmed are
    /// still delivered.
    pub fn unsubscribe(&mut self, channels: &[&[u8]]) -> Result<(), Error> {
        self.call(Call::Unsubscribe, b"UNSUBSCRIBE", channels)
    }

    /// Unsubscribes from every channel, by name. With no channel subscribed
    /// nothing is sent.
    pub fn unsubscribe_all(&mut self) -> Result<(), Error> {
        let channels = self.channels();
        if channels.is_empty() {
            return if self.conn.unusable { Err(Error::Unusable) } else { Ok(()) };
        }
        let names: Vec<&[u8]> = channels.iter().map(|channel| channel.as_slice()).collect();
        self.unsubscribe(&names)
    }

    /// `PING`, and waits for its answer under `options.timeout`. A wait for
    /// messages cannot tell a quiet channel from a server that is gone
    /// without a word: this can. Messages that come first are queued.
    pub fn ping(&mut self) -> Result<(), Error> {
        self.call(Call::Ping, b"PING", &[])
    }

    /// The next message, oldest first: one from the queue if there is one,
    /// also after a failure; else it waits at most `timeout` for one to come.
    ///
    /// `Ok(None)` when the time is up: that is not an error and the
    /// subscriber stays usable. The bytes of a message that has partly come
    /// are kept, and the next call reads on. A connection that is lost, a
    /// message over a parser limit or anything that is not a message is an
    /// error, after which every call says `Error::Unusable`. A `timeout` too
    /// long to be a time (`Duration::MAX`) is `BadRequest`.
    pub fn next_message(&mut self, timeout: Duration) -> Result<Option<Message>, Error> {
        if let Some(message) = self.queue.pop() {
            return Ok(Some(message));
        }
        if self.conn.unusable {
            return Err(Error::Unusable);
        }
        let deadline = Instant::now().checked_add(timeout).ok_or(Error::BadRequest("the timeout is too long"))?;
        let result = self.wait(deadline);
        if let Err(e) = &result {
            if !e.leaves_connection_usable() {
                self.conn.make_unusable();
            }
        }
        result
    }

    /// The channels that the server has confirmed, in the order of their bytes.
    pub fn channels(&self) -> Vec<Vec<u8>> {
        self.state.channels().iter().cloned().collect()
    }

    /// How many messages wait in the queue.
    pub fn pending_messages(&self) -> usize {
        self.queue.len()
    }

    /// Whether the subscriber can still read from its connection. Messages
    /// in the queue can be taken either way.
    pub fn is_usable(&self) -> bool {
        !self.conn.unusable
    }

    /// The ordinary connection again. Only when nothing can be on its way:
    /// the server has confirmed that no channel is left and no message waits
    /// in the queue. Then a `PING` is sent, and its answer has to be the next
    /// thing that comes and the last byte that came: whatever the server
    /// sent before it has then been read, and it was nothing. Else the
    /// subscriber comes back with the reason. After `BadRequest` nothing was
    /// sent and it can go on; after any other error it is unusable and can
    /// only be dropped, also when the server refused the `PING`: a second
    /// try could take what is left of the first for its answer.
    pub fn into_connection(mut self) -> Result<Connection, (Subscriber, Error)> {
        let refused = if self.conn.unusable {
            Some(Error::Unusable)
        } else if !self.state.channels().is_empty() {
            Some(Error::BadRequest("channels are still subscribed"))
        } else if !self.queue.is_empty() {
            Some(Error::BadRequest("messages are still in the queue"))
        } else {
            match self.ping() {
                Ok(()) if !self.conn.wire.parser.has_pending() => None,
                Ok(()) => {
                    self.conn.make_unusable();
                    Some(Error::Protocol("bytes after the answer to PING"))
                }
                Err(error @ Error::Server(_)) => {
                    self.conn.make_unusable();
                    Some(error)
                }
                Err(error) => Some(error),
            }
        };
        match refused {
            Some(error) => Err((self, error)),
            None => Ok(self.conn),
        }
    }

    /// Ends the connection. Messages in the queue are dropped.
    pub fn close(self) -> Result<(), Error> {
        drop(self);
        Ok(())
    }

    fn call(&mut self, call: Call, word: &[u8], channels: &[&[u8]]) -> Result<(), Error> {
        if self.conn.unusable {
            return Err(Error::Unusable);
        }
        if channels.is_empty() && call != Call::Ping {
            return Err(Error::BadRequest("no channel is named"));
        }
        let deadline = Instant::now().checked_add(self.conn.options.timeout).ok_or(Error::BadRequest("the timeout is too long"))?;
        let result = self.exchange(call, word, channels, deadline);
        if let Err(e) = &result {
            if !e.leaves_connection_usable() {
                self.conn.make_unusable();
            }
        }
        result
    }

    /// Sends one command and reads until it has all its answers.
    fn exchange(&mut self, call: Call, word: &[u8], channels: &[&[u8]], deadline: Instant) -> Result<(), Error> {
        let mut args: Vec<&[u8]> = vec![word];
        args.extend_from_slice(channels);
        self.state.begin(call, channels);
        self.conn.wire.write(&command(&args), deadline)?;
        let Some(refusal) = self.settle(deadline)? else { return Ok(()) };
        if call != Call::Ping {
            // The error came before any confirmation. That the server did no
            // part of the command is what Redis does, but its documentation
            // does not promise it. A `PING` has exactly one reply: when that
            // is the next thing to come, nothing of the refused command is on
            // its way, and no later call can be given a confirmation of it.
            self.state.begin(Call::Marker, &[]);
            self.conn.wire.write(&command(&[b"PING"]), deadline)?;
            self.settle(deadline)?;
        }
        Err(Error::Server(refusal))
    }

    /// Reads until the call that waits is done (`None`) or refused (the
    /// server's text). Messages that come first go to the queue; one that
    /// does not fit ends the call with `Error::TooLarge`.
    fn settle(&mut self, deadline: Instant) -> Result<Option<String>, Error> {
        loop {
            let event = self.read(deadline)?;
            match self.state.take(event)? {
                Step::Deliver(message) => self.queue.push(message)?,
                Step::More => {}
                Step::Done => return Ok(None),
                Step::Refused(text) => return Ok(Some(text)),
            }
        }
    }

    /// Reads until a message comes or the deadline passes (`None`).
    fn wait(&mut self, deadline: Instant) -> Result<Option<Message>, Error> {
        loop {
            let event = match self.read(deadline) {
                Ok(event) => event,
                // No call waits for an answer, and the parser (and under it
                // the TLS stream) keeps the bytes that have come, so nothing
                // is lost and the next wait reads on.
                Err(Error::Timeout) => return Ok(None),
                Err(e) => return Err(e),
            };
            // No call waits: anything but a message is refused in `take`.
            if let Step::Deliver(message) = self.state.take(event)? {
                return Ok(Some(message));
            }
        }
    }

    /// One value from the server, without its RESP3 attributes, as an event.
    fn read(&mut self, deadline: Instant) -> Result<subscribe::Event, Error> {
        let mut value = self.conn.wire.read_value(deadline)?;
        while let Value::Attribute { reply, .. } = value {
            value = *reply;
        }
        subscribe::classify(value)
    }
}

/// The channels and the state, never a payload.
impl std::fmt::Debug for Subscriber {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Subscriber")
            .field("channels", &self.state.channels().len())
            .field("pending_messages", &self.queue.len())
            .field("usable", &!self.conn.unusable)
            .finish()
    }
}

#[cfg(test)]
mod tests;
