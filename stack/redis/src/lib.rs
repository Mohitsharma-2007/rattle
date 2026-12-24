//! `redis`: a blocking Redis client for the Rattle back end.
//!
//! Owns: `Connection`, which connects over plain TCP, optionally signs in with
//! `AUTH` and picks a database with `SELECT`, sends commands as arrays of bulk
//! strings, and reads the replies with an incremental parser for RESP2 and
//! RESP3 (after `HELLO 3`). Typed helpers cover `GET`, `SET` with expiry,
//! `DEL`, `INCR` and `EXPIRE`; `pipe` sends several commands in one write and
//! reads all the replies.
//!
//! There is no TLS: everything crosses the network readable, so use it on a
//! private network, never across the internet.
//!
//! Everything it decides is in the pure modules: `resp` parses what the
//! server sends and writes what we send, with limits on the nesting depth,
//! the element count, the bulk size, the line length and the total size of
//! a reply. What stays here is trusted I/O: the socket and the deadlines.
//!
//! The properties it keeps, tested in `tests.rs`: the same reply whether
//! bytes arrive whole or one at a time; every length checked before it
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

use resp::command;
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::{Duration, Instant};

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
}

impl Config {
    pub fn new(host: &str, port: u16) -> Config {
        Config { host: host.to_string(), port, password: None, database: None, resp3: false }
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
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("password", &self.password.as_ref().map(|_| "..."))
            .field("database", &self.database)
            .field("resp3", &self.resp3)
            .finish()
    }
}

/// The deadlines and the parser limits.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// For connecting and the start-up commands (`HELLO`, `AUTH`, `SELECT`)
    /// together.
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

/// The socket and the parser: reads and writes that stop at a deadline.
struct Wire {
    stream: TcpStream,
    parser: Parser,
}

impl Wire {
    fn left(deadline: Instant) -> Result<Duration, Error> {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() { Err(Error::Timeout) } else { Ok(left) }
    }

    /// Writes all of `bytes`. The timeout of a socket counts for each single
    /// `write`, and a slow reader lets each one make a little progress, so
    /// `write_all` could run on far past the deadline. The timeout is set to
    /// what is left before every `write` instead. And each `write` is given
    /// at most `WRITE_SLICE` bytes: on macOS the timeout counts each wait for
    /// room in the buffer, not the whole call, so one large `write` to a slow
    /// reader would never time out.
    fn write(&mut self, mut bytes: &[u8], deadline: Instant) -> Result<(), Error> {
        const WRITE_SLICE: usize = 64 * 1024;
        while !bytes.is_empty() {
            self.stream.set_write_timeout(Some(Self::left(deadline)?)).map_err(failure)?;
            match self.stream.write(&bytes[..bytes.len().min(WRITE_SLICE)]) {
                Ok(0) => return Err(Error::Io(io::ErrorKind::WriteZero)),
                Ok(n) => bytes = &bytes[n..],
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {} // by a signal: try again
                Err(e) => return Err(failure(e)),
            }
        }
        Ok(())
    }

    /// Reads one whole reply value, stopping at the deadline.
    fn read_value(&mut self, deadline: Instant) -> Result<Value, Error> {
        let mut chunk = [0u8; 32 * 1024];
        loop {
            if let Some(value) = self.parser.next_value()? {
                return Ok(value);
            }
            self.stream.set_read_timeout(Some(Self::left(deadline)?)).map_err(failure)?;
            match self.stream.read(&mut chunk) {
                Ok(0) => return Err(Error::Io(io::ErrorKind::UnexpectedEof)),
                Ok(n) => self.parser.feed(&chunk[..n]),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {} // by a signal: try again
                Err(e) => return Err(failure(e)),
            }
        }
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
    /// Connects, then sends `AUTH` (when a password is set), `HELLO 3` (when
    /// `config.resp3`) and `SELECT` (when a database is set), in that order.
    /// One deadline, `connect_timeout`, covers connecting and all of them.
    pub fn connect(config: &Config, options: &Options) -> Result<Connection, Error> {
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
        let mut conn = Connection {
            wire: Wire { stream, parser: Parser::new(options.limits) },
            options: *options,
            unusable: false,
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
        let _ = self.wire.stream.shutdown(Shutdown::Both);
    }

    /// Whether the connection can run another command.
    pub fn is_usable(&self) -> bool {
        !self.unusable
    }

    /// Ends the connection.
    pub fn close(mut self) -> Result<(), Error> {
        self.make_unusable();
        Ok(())
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.make_unusable();
    }
}

#[cfg(test)]
mod tests;
