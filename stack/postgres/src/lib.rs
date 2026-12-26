//! `postgres`: a blocking PostgreSQL client for the Rattle back end. See
//! issue #282.
//!
//! Owns: `Connection`, which connects, signs in with SCRAM-SHA-256, runs
//! statements through the extended query protocol with parameters in text
//! format, copies data in and out in text format (`copy_from_stdin` and
//! `copy_to_stdout`), listens on channels and delivers their notifications
//! (`LISTEN`/`NOTIFY`), and ends the session with `Terminate`. Protocol 3.0 over plain
//! TCP, or TLS 1.3 when `Config::tls` gives the roots to trust (`SSLRequest`, or
//! `sslnegotiation=direct`): the certificate is always checked, against the
//! roots and the host name, and a server that does not do TLS is an error,
//! never a fall back to plain text. Over TLS the password proof is bound to that
//! certificate when the server offers it (`binding`), and
//! `Tls::require_channel_binding` insists on it. Without `Config::tls` the connection is
//! plain: use that on a private network only. Clear-text and MD5 password
//! requests are refused.
//!
//! Everything it decides is in the pure modules: `message` decodes what the
//! server sends, `frontend` writes what we send, `scram`, `binding` and `login` sign
//! in, `exchange` reads one answer, `copy` runs the COPY operations, `row`
//! and `param` are the values, `notify` quotes channel names and holds the
//! notifications in a bounded queue, and `value` is the text form of the rest
//! (`f64`, `bytea`, `date`, `timestamptz`, arrays). What stays here is
//! trusted I/O: the socket, the deadlines and the system's random bytes (Unix
//! only for now). `upgrade` decides what the answer to `SSLRequest` allows.
//!
//! The properties it keeps, tested in `tests.rs`, `tests/copy_tests.rs`,
//! `notify_tests.rs` and `value_tests.rs`:
//! the same answer whether bytes arrive whole or one at a time; every length
//! checked before it allocates; no panic on what a server sends; SQL and
//! values travel apart; the server must prove it knows the password; after a
//! server error the connection is read up to `ReadyForQuery` and is usable
//! again, and after any other failure (a broken read, a timeout, a protocol
//! error) it is marked unusable and every later call says `Error::Unusable`; a
//! transaction guard that is dropped rolls back; the connect deadline also
//! covers looking up the host; COPY in text format runs in and out with its
//! limits, its middle errors read to `ReadyForQuery`, and a `CopyFail` abort
//! that leaves the connection usable; a wait for a notification that runs out
//! of time between two messages is not a failure: it says `Ok(None)` and the
//! connection stays usable; notifications are held bounded, in count and in
//! bytes, and delivered in order, also when they arrive in the middle of a
//! COPY; a raw `LISTEN` or `UNLISTEN` in `query` is refused, `listen` and
//! `unlisten` are refused while a transaction is open (PostgreSQL applies them
//! at commit), and a connection that listens is never handed out by the pool.
//!
//! `Pool` (module `pool`, decisions in `reuse`) keeps connections to use again;
//! its doc lists what it keeps and the test of each.
//!
//! With `Options::max_statements` above 0 a connection keeps statements
//! prepared on the server between calls (module `statements`, which lists
//! what it keeps; the tests are in `tests/kept.rs`): a bounded number, never
//! a name twice, the columns asked for on every call, and a call sent a
//! second time only when the server never read its `Bind` and `Execute`. It
//! is off by default, and then the bytes sent are the same as before.
//!
//! Like `ui`, these files are Rattle's Rust dialect (`.rs`), so rustc builds
//! them today; contracts come when a file is renamed to `.rt`.

pub mod base64;
pub mod binding;
pub mod copy;
pub mod error;
pub mod exchange;
pub mod frontend;
pub mod login;
pub mod message;
pub mod migrate;
pub mod notify;
pub mod param;
pub mod pool;
pub mod reuse;
pub mod row;
pub mod scram;
pub mod statements;
pub mod upgrade;
pub mod value;

pub use copy::{CopyIn, CopyOut};
pub use error::{Error, ServerError};
pub use message::{Column, TxStatus};
pub use notify::Notification;
pub use param::ToParam;
pub use pool::{Pool, PoolError, PooledConnection, Stats};
pub use reuse::PoolOptions;
pub use row::{Row, Rows};
pub use x509::trust::Roots;
pub use value::{Bytea, CivilTime, Date, DateDay, FromText, TimestampTz};

use exchange::{Exchange, Limits, Outcome, Stage};
use statements::{Plan, Statements};
use login::{Login, Step};
use message::{Backend, Decoder};
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tls::client::{ClientConfig, ServerName};
use tls::stream::TlsStream;
use x509::trust::RootVerifier;

/// The protocol name that PostgreSQL 17 sends and expects in ALPN.
const ALPN: &[u8] = b"postgresql";

/// Fills the buffer with random bytes. The caller can replace it, so a test
/// can fix the nonce of SCRAM.
pub type NonceSource = fn(&mut [u8]) -> io::Result<()>;

/// Random bytes from the operating system, through `crypto::random::fill`: `/dev/urandom` on Unix and
/// `ProcessPrng` on Windows. On any other system `fill` has no source and says `Unsupported`, so this fails with
/// that error and sign-in fails with it: "this system has no source of random bytes here". A test or a caller that has a
/// source of its own sets `Options::nonce`.
pub fn urandom(buf: &mut [u8]) -> io::Result<()> {
    crypto::random::fill(buf).map_err(io::Error::other)
}

/// Where and who. The password is kept out of `Debug`.
#[derive(Clone)]
pub struct Config {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: Option<String>,
    /// Defaults to the user name on the server.
    pub database: Option<String>,
    /// TLS, or none (plain text). See `Tls`.
    pub tls: Option<Tls>,
}

/// What it takes to talk TLS to the server. This is libpq's `sslmode=verify-full`: the chain must lead to one of
/// `roots` and the certificate must be for `name`, or the connection is refused before the start-up message, a
/// password or a statement is sent. There is no default set of roots, and no setting that skips a check
/// (`sslmode=require` and `prefer` are not here on purpose: they encrypt, but they talk to anyone).
#[derive(Clone)]
pub struct Tls {
    /// The certificates that are trusted (`sslrootcert`). An empty set trusts nothing, so no server passes.
    pub roots: Arc<Roots>,
    /// The name the certificate has to be for, a host name or an IP address. `None`: `Config::host`.
    pub server_name: Option<String>,
    /// `sslnegotiation=direct` (PostgreSQL 17 and later): the TLS handshake starts at once, with ALPN `postgresql`,
    /// and no `SSLRequest` is sent. Otherwise `SSLRequest` is sent first, as before.
    pub direct: bool,
    /// `channel_binding=require`: sign in only with a password that is bound to the server's certificate
    /// (`SCRAM-SHA-256-PLUS`), and refuse a server that does not offer that or asks for no password. Otherwise
    /// (`prefer`) it is used when the server offers it, and someone in the middle whose certificate `roots` trust can
    /// still get around it (see the README).
    pub require_channel_binding: bool,
}

impl Tls {
    pub fn new(roots: Arc<Roots>) -> Tls {
        Tls { roots, server_name: None, direct: false, require_channel_binding: false }
    }
}

impl Config {
    pub fn new(host: &str, port: u16, user: &str) -> Config {
        Config { host: host.to_string(), port, user: user.to_string(), password: None, database: None, tls: None }
    }
    pub fn password(mut self, password: &str) -> Config {
        self.password = Some(password.to_string());
        self
    }
    pub fn database(mut self, database: &str) -> Config {
        self.database = Some(database.to_string());
        self
    }
    /// Asks for TLS with the roots to trust; the name checked is `host`.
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
            .field("user", &self.user)
            .field("password", &self.password.as_ref().map(|_| "..."))
            .field("database", &self.database)
            .field("tls", &self.tls)
            .finish()
    }
}

impl std::fmt::Debug for Tls {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tls")
            .field("roots", &self.roots.len())
            .field("server_name", &self.server_name)
            .field("direct", &self.direct)
            .field("require_channel_binding", &self.require_channel_binding)
            .finish()
    }
}

/// The limits and the clock.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// For connecting and signing in together.
    pub connect_timeout: Duration,
    /// For one statement: writing it and reading its whole answer. One
    /// deadline, so a server that sends a byte now and then cannot hold the
    /// caller. When it passes the connection is unusable.
    pub timeout: Duration,
    /// The largest single message from the server.
    pub max_message: usize,
    /// The most rows in one answer.
    pub max_rows: usize,
    /// The most bytes of values in one answer.
    pub max_result_bytes: usize,
    /// The most PBKDF2 iterations we do for a server (PostgreSQL's default is 4096).
    pub max_iterations: u32,
    /// The most notifications one connection holds at once. A notification
    /// that arrives when the queue is full is `Error::TooLarge` and makes
    /// the connection unusable.
    pub max_notifications: usize,
    /// The most bytes of channel and payload text one connection's
    /// notification queue holds at once, counted the way `max_result_bytes`
    /// counts the bytes of a result. A notification that would pass the bound
    /// is `Error::TooLarge` and makes the connection unusable.
    pub max_notification_bytes: usize,
    /// The most statements one connection keeps prepared on the server
    /// between calls, so that a statement sent again is not parsed again
    /// (`statements` has the rules, the README what to know before turning
    /// it on). 0, the default, keeps none: every call is sent as it always
    /// was. Do not set it behind a pooler in transaction or statement mode.
    pub max_statements: usize,
    pub nonce: NonceSource,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            connect_timeout: Duration::from_secs(10),
            timeout: Duration::from_secs(30),
            max_message: 16 * 1024 * 1024,
            max_rows: 1_000_000,
            max_result_bytes: 64 * 1024 * 1024,
            max_iterations: 600_000,
            max_notifications: 1000,
            max_notification_bytes: 64 * 1024 * 1024,
            max_statements: 0,
            nonce: urandom,
        }
    }
}

/// The settings of the TLS client: the roots to trust and the name to check, `host` unless `tls` says another.
/// The name is parsed here, so that one that cannot be in a certificate is refused before anything is connected.
fn secure_config(config: &Config, tls: &Tls) -> Result<Arc<ClientConfig>, Error> {
    let host = tls.server_name.as_deref().unwrap_or(&config.host);
    let name = ServerName::parse(host)
        .map_err(|_| Error::BadRequest("the host is not a name that a certificate can be for"))?;
    let mut client = ClientConfig::new(name, Box::new(RootVerifier::new(tls.roots.clone())));
    client.alpn = vec![ALPN.to_vec()];
    Ok(Arc::new(client))
}

fn failure(e: io::Error) -> Error {
    match e.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => Error::Timeout,
        kind => Error::Io(kind),
    }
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

/// Gives a TLS stream the deadline of the call about to be made: every read and write of the socket under it is
/// then given a timeout of what is left.
fn arm(stream: &mut TlsStream<TcpStream>, deadline: Instant) {
    stream.set_deadline(Some(deadline));
}

/// The socket, bare or inside TLS.
enum Transport {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

/// The transport and the decoder: reads and writes that stop at a deadline.
struct Wire {
    transport: Transport,
    decoder: Decoder,
}

impl Wire {
    fn left(deadline: Instant) -> Result<Duration, Error> {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() { Err(Error::Timeout) } else { Ok(left) }
    }

    /// What an `io::Error` of the transport means: a failure of the secure channel (a refused certificate, an
    /// alert, a cut without `close_notify`) has its own error, the rest is the socket's.
    fn failed(&self, e: io::Error) -> Error {
        if let Transport::Tls(stream) = &self.transport
            && let Some(tls) = stream.error()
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
        while !bytes.is_empty() {
            let slice = &bytes[..bytes.len().min(WRITE_SLICE)];
            let result = match &mut self.transport {
                Transport::Plain(stream) => {
                    stream.set_write_timeout(Some(Self::left(deadline)?)).map_err(failure)?;
                    stream.write(slice)
                }
                Transport::Tls(stream) => {
                    arm(stream, deadline);
                    stream.write(slice)
                }
            };
            match result {
                Ok(0) => return Err(Error::Io(io::ErrorKind::WriteZero)),
                Ok(n) => bytes = &bytes[n..],
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {} // by a signal: try again
                Err(e) => return Err(self.failed(e)),
            }
        }
        // What a TLS stream has taken but not given to the socket yet goes out now.
        let flushed = match &mut self.transport {
            Transport::Plain(_) => Ok(()),
            Transport::Tls(stream) => {
                arm(stream, deadline);
                stream.flush()
            }
        };
        flushed.map_err(|e| self.failed(e))
    }

    fn read_message(&mut self, deadline: Instant) -> Result<Backend, Error> {
        let mut chunk = [0u8; 32 * 1024];
        loop {
            if let Some(message) = self.decoder.next_message()? {
                return Ok(message);
            }
            let result = match &mut self.transport {
                Transport::Plain(stream) => {
                    stream.set_read_timeout(Some(Self::left(deadline)?)).map_err(failure)?;
                    stream.read(&mut chunk)
                }
                Transport::Tls(stream) => {
                    arm(stream, deadline);
                    stream.read(&mut chunk)
                }
            };
            match result {
                Ok(0) => return Err(Error::Io(io::ErrorKind::UnexpectedEof)),
                Ok(n) => self.decoder.feed(&chunk[..n]),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {} // by a signal: try again
                Err(e) => return Err(self.failed(e)),
            }
        }
    }

    /// Puts the socket under the transport in or out of nonblocking mode, for a read of what the server has
    /// already sent (COPY looks at that between two writes).
    fn set_nonblocking(&self, on: bool) -> io::Result<()> {
        match &self.transport {
            Transport::Plain(stream) => stream.set_nonblocking(on),
            Transport::Tls(stream) => stream.get_ref().set_nonblocking(on),
        }
    }

    /// One read of what is there now, through TLS when the connection has it: with the socket nonblocking, a
    /// read that finds nothing is `WouldBlock`. What a TLS stream has already taken off the socket and decrypted
    /// comes first, and the bytes read are the stream's plain text, never the encrypted bytes of the socket.
    fn read_now(&mut self, buf: &mut [u8], deadline: Instant) -> io::Result<usize> {
        match &mut self.transport {
            Transport::Plain(stream) => stream.read(buf),
            Transport::Tls(stream) => {
                arm(stream, deadline);
                stream.read(buf)
            }
        }
    }

    /// Ends the transport: a TLS stream says `close_notify` first (best effort, within a few seconds), then the
    /// socket is shut down.
    fn shut_down(&mut self) {
        match &mut self.transport {
            Transport::Plain(stream) => drop(stream.shutdown(Shutdown::Both)),
            Transport::Tls(stream) => {
                stream.set_deadline(Instant::now().checked_add(Duration::from_secs(5)));
                let _ = stream.close();
                let _ = stream.get_ref().shutdown(Shutdown::Both);
            }
        }
    }
}

/// Asks the server for TLS on a plain socket (`SSLRequest`) and checks the answer. Only `S` goes on. The answer is
/// read one byte at a time and the socket is looked at afterwards: a byte that is already waiting there came from
/// someone on the path and is refused (see `upgrade`).
fn request_tls(stream: &mut TcpStream, deadline: Instant) -> Result<(), Error> {
    let request = frontend::ssl_request();
    let mut at = 0;
    while at < request.len() {
        stream.set_write_timeout(Some(Wire::left(deadline)?)).map_err(failure)?;
        match stream.write(&request[at..]) {
            Ok(0) => return Err(Error::Io(io::ErrorKind::WriteZero)),
            Ok(n) => at += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(failure(e)),
        }
    }
    let mut byte = [0u8; 1];
    loop {
        stream.set_read_timeout(Some(Wire::left(deadline)?)).map_err(failure)?;
        match stream.read(&mut byte) {
            Ok(0) => return Err(Error::Io(io::ErrorKind::UnexpectedEof)),
            Ok(_) => break,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(failure(e)),
        }
    }
    upgrade::answer(byte[0])?;
    // Nothing may be waiting: the server speaks again only after our `ClientHello`.
    stream.set_nonblocking(true).map_err(failure)?;
    let waiting = match stream.peek(&mut byte) {
        Ok(n) => Ok(if n == 0 { None } else { Some(n) }),
        Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(Some(0)),
        Err(e) => Err(failure(e)),
    };
    stream.set_nonblocking(false).map_err(failure)?;
    upgrade::quiet(waiting?)
}

/// One session. Not for sharing between threads without a lock: one
/// statement at a time.
pub struct Connection {
    wire: Wire,
    options: Options,
    tx: TxStatus,
    /// The statements kept prepared on the server (none unless `Options::max_statements` says so).
    statements: Statements,
    unusable: bool,
    ended: bool,
    params: Vec<(String, String)>,
    key: Option<(i32, Vec<u8>)>,
    notifications: notify::Queue,
    channels: Vec<String>,
}

impl Connection {
    /// Connects and signs in.
    pub fn connect(config: &Config, options: &Options) -> Result<Connection, Error> {
        // The TLS settings are checked first: a name that no certificate can be for is refused before any
        // connection is made.
        let secure = config.tls.as_ref().map(|tls| secure_config(config, tls)).transpose()?;
        let deadline = Instant::now().checked_add(options.connect_timeout).ok_or(Error::BadRequest("the timeout is too long"))?;
        let startup = {
            let mut pairs = vec![("user", config.user.as_str()), ("client_encoding", "UTF8")];
            if let Some(database) = &config.database {
                pairs.push(("database", database));
            }
            frontend::startup(&pairs)?
        };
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
        // TLS comes first and carries everything else: the start-up message, which names the user, and the
        // password proof only go out once the server's certificate has been checked.
        let mut login = Login::new(config.password.clone(), options.nonce, options.max_iterations);
        let transport = match (secure, &config.tls) {
            (Some(secure), Some(tls)) => {
                let mut stream = stream;
                if !tls.direct {
                    request_tls(&mut stream, deadline)?;
                }
                match TlsStream::connect(stream, secure, Some(deadline)) {
                    Ok(stream) => {
                        // `sslnegotiation=direct` is only for a server that has said it speaks PostgreSQL.
                        if tls.direct && stream.alpn().as_deref() != Some(ALPN) {
                            return Err(Error::Protocol("the server did not agree to the ALPN name postgresql"));
                        }
                        let certificate = stream.peer_certificate().ok_or(Error::Protocol("the server presented no certificate"))?;
                        login = login.over_tls(certificate.to_vec(), tls.require_channel_binding);
                        Transport::Tls(Box::new(stream))
                    }
                    Err(tls::stream::ConnectError::Tls(e)) => return Err(Error::Tls(e)),
                    Err(tls::stream::ConnectError::Io(e)) => return Err(failure(e)),
                }
            }
            _ => Transport::Plain(stream),
        };
        let mut wire = Wire { transport, decoder: Decoder::new(options.max_message) };
        wire.write(&startup, deadline)?;
        let mut notifications = notify::Queue::new(options.max_notifications, options.max_notification_bytes);
        let tx = loop {
            let message = match wire.read_message(deadline)? {
                Backend::Notification { pid, channel, payload } => {
                    notifications.push(Notification { pid, channel, payload })?;
                    continue;
                }
                message => message,
            };
            match login.on_message(message)? {
                Step::Send(bytes) => wire.write(&bytes, deadline)?,
                Step::Continue => {}
                Step::Ready(status) => break status,
            }
        };
        // The names of kept statements carry random bytes of this connection (and a hash of their SQL), so that no
        // two connections share a name. Without a source of random bytes nothing is kept.
        let mut token = [0u8; 8];
        let max_statements = if options.max_statements > 0 && (options.nonce)(&mut token).is_ok() { options.max_statements } else { 0 };
        let statements = Statements::new(max_statements, &token);
        Ok(Connection { wire, options: *options, tx, statements, unusable: false, ended: false, params: login.params, key: login.key, notifications, channels: Vec::new() })
    }

    /// Runs one statement. `$1`, `$2`, ... in `sql` stand for `params`; the
    /// values are sent apart from the SQL, so nothing in them can change
    /// what the statement does. Only one statement at a time (the extended
    /// protocol refuses `a; b`). A raw `LISTEN` or `UNLISTEN` is refused:
    /// use `listen` and `unlisten`, so the pool can tell a connection that
    /// listens.
    pub fn query(&mut self, sql: &str, params: &[&dyn ToParam]) -> Result<Rows, Error> {
        if self.unusable {
            return Err(Error::Unusable);
        }
        if notify::is_listen_statement(sql) {
            return Err(Error::BadRequest("LISTEN and UNLISTEN go through listen and unlisten, so the pool can tell a listening connection"));
        }
        self.statement(sql, params)
    }

    /// `query` without the LISTEN refusal: `listen` and `unlisten` build
    /// those statements themselves and track them in `channels`. With
    /// `Options::max_statements` at 0 the bytes sent are those of
    /// `frontend::query`, as they always were.
    fn statement(&mut self, sql: &str, params: &[&dyn ToParam]) -> Result<Rows, Error> {
        let values: Vec<Option<String>> = params.iter().map(|p| p.to_param()).collect();
        let result = if self.statements.is_on() {
            self.keeping(sql, &values)
        } else {
            let bytes = frontend::query(sql, &values)?;
            self.run(&bytes)
        };
        if let Err(e) = &result
            && !e.leaves_connection_usable()
        {
            self.make_unusable();
        }
        result
    }

    /// Runs a statement and gives the count from its tag (0 if it has none).
    pub fn execute(&mut self, sql: &str, params: &[&dyn ToParam]) -> Result<u64, Error> {
        Ok(self.query(sql, params)?.rows_affected().unwrap_or(0))
    }

    /// Listens on `channel`. The name is quoted as a SQL identifier, so it
    /// cannot change the statement. PostgreSQL applies `LISTEN` at commit,
    /// so it is refused while a transaction is open: a rollback would undo
    /// it and the record of what the session listens on could not be
    /// trusted. A pooled connection is closed when it is returned while it
    /// is listening.
    pub fn listen(&mut self, channel: &str) -> Result<(), Error> {
        if self.unusable {
            return Err(Error::Unusable);
        }
        if self.tx != TxStatus::Idle {
            return Err(Error::BadRequest("LISTEN is applied at commit and a rollback would undo it; listen outside a transaction"));
        }
        let sql = notify::listen(channel)?;
        match self.statement(&sql, &[]) {
            Ok(_) => {
                self.remember_channel(channel);
                Ok(())
            }
            Err(e) => {
                // The statement was sent. A server error means the server
                // refused LISTEN, so the session does not listen. Any other
                // failure leaves the connection unusable and the pool closes
                // it; should the connection stay usable without a server
                // error, LISTEN may have taken effect, so the channel is
                // recorded as possibly listened to.
                if self.is_usable() && !matches!(&e, Error::Server(_)) {
                    self.remember_channel(channel);
                }
                Err(e)
            }
        }
    }

    /// Stops listening on `channel`. Refused while a transaction is open,
    /// as `listen` is: PostgreSQL applies `UNLISTEN` at commit, and a
    /// rollback would leave the server listening while the record says it
    /// does not. A failure after the statement was sent keeps the channel
    /// recorded, so the record never says "not listening" while the server
    /// may listen. Leaving the last channel drops the notifications still
    /// queued.
    pub fn unlisten(&mut self, channel: &str) -> Result<(), Error> {
        if self.unusable {
            return Err(Error::Unusable);
        }
        if self.tx != TxStatus::Idle {
            return Err(Error::BadRequest("UNLISTEN is applied at commit and a rollback would leave the server listening; unlisten outside a transaction"));
        }
        let sql = notify::unlisten(channel)?;
        self.statement(&sql, &[])?;
        self.channels.retain(|c| c.as_str() != channel);
        if self.channels.is_empty() {
            self.notifications.clear();
        }
        Ok(())
    }

    /// For the pool: a connection handed to another caller carries no
    /// notification of the one before.
    pub(crate) fn drop_notifications(&mut self) {
        self.notifications.clear();
    }

    /// Records that the session listens on `channel`, once.
    fn remember_channel(&mut self, channel: &str) {
        if !self.channels.iter().any(|c| c.as_str() == channel) {
            self.channels.push(channel.to_string());
        }
    }

    /// Sends `payload` on `channel` with `NOTIFY`.
    pub fn notify(&mut self, channel: &str, payload: &str) -> Result<(), Error> {
        if self.unusable {
            return Err(Error::Unusable);
        }
        let sql = notify::notify(channel, payload)?;
        self.query(&sql, &[]).map(|_| ())
    }

    /// Waits at most `timeout` for the next notification, oldest first.
    /// Notifications already queued are returned without reading the socket.
    /// `Ok(None)` says the time was up: nothing arrived between two
    /// messages, no half statement is on the wire and the decoder keeps the
    /// bytes of a message that has only partly arrived, so the connection
    /// stays usable and the next call can wait again. A timeout while the
    /// connection is being read on to `ReadyForQuery` after a server error
    /// is an error instead, because the state of that answer is then
    /// unknown.
    pub fn next_notification(&mut self, timeout: Duration) -> Result<Option<Notification>, Error> {
        if self.unusable {
            return Err(Error::Unusable);
        }
        if let Some(notification) = self.notifications.pop() {
            return Ok(Some(notification));
        }
        let deadline = Instant::now().checked_add(timeout).ok_or(Error::BadRequest("the notification timeout is too long"))?;
        let result = self.wait_notification(deadline);
        if let Err(e) = &result
            && !e.leaves_connection_usable()
        {
            self.make_unusable();
        }
        result
    }

    /// Whether this session has an active `LISTEN` channel.
    pub fn is_listening(&self) -> bool {
        !self.channels.is_empty()
    }

    /// The number of notifications waiting to be delivered.
    pub fn pending_notifications(&self) -> usize {
        self.notifications.len()
    }

    fn wait_notification(&mut self, deadline: Instant) -> Result<Option<Notification>, Error> {
        // After a non-fatal server error the connection must be read on to
        // `ReadyForQuery` before it can carry on, as the exchange machine does
        // in its `State::Skipping`. Until that arrives, notifications are
        // queued but not returned, and anything else is a protocol error.
        let mut skipping: Option<ServerError> = None;
        loop {
            let message = match self.wire.read_message(deadline) {
                Ok(message) => message,
                // Between two messages there is no half statement on the
                // wire and the decoder keeps the bytes of a message that has
                // only partly arrived, so a wait that simply runs out of time
                // leaves the connection usable. While skipping to
                // `ReadyForQuery` after a server error the state of the
                // answer is unknown, and the timeout is returned as an error
                // so that the connection is marked unusable.
                Err(Error::Timeout) if skipping.is_none() => return Ok(None),
                Err(e) => return Err(e),
            };
            match message {
                Backend::Notification { pid, channel, payload } => {
                    self.notifications.push(Notification { pid, channel, payload })?;
                    if skipping.is_some() {
                        continue;
                    }
                    if let Some(notification) = self.notifications.pop() {
                        return Ok(Some(notification));
                    }
                    return Err(Error::Protocol("the notification queue is empty"));
                }
                Backend::Notice(_) | Backend::ParameterStatus { .. } | Backend::NegotiateProtocolVersion => {}
                Backend::ReadyForQuery(status) => {
                    self.tx = status;
                    if let Some(e) = skipping {
                        return Err(Error::Server(e));
                    }
                }
                Backend::Error(e) => {
                    if e.is_fatal() {
                        return Err(Error::Server(e));
                    }
                    if skipping.is_some() {
                        return Err(Error::Protocol("a second error before ReadyForQuery"));
                    }
                    skipping = Some(e);
                }
                _ => return Err(Error::Protocol("a message that does not belong while waiting for a notification")),
            }
        }
    }

    /// One statement on a connection that keeps statements. `statements`
    /// says what to send: the unnamed statement as ever, a new statement
    /// under a name, or one that is kept. There is one deadline for the whole
    /// call. A call is sent a second time, parsed anew, in one case only
    /// (`statements::may_send_again`): the server no longer knows the kept
    /// statement or its columns changed, it said so in answer to `Describe`,
    /// and the session is outside a transaction, so the server never read
    /// the `Bind` and the `Execute`. The second answer is the
    /// caller's, whatever it is.
    fn keeping(&mut self, sql: &str, values: &[Option<String>]) -> Result<Rows, Error> {
        // Refused before the record of kept statements changes.
        frontend::check(sql, values.len())?;
        let deadline = Instant::now().checked_add(self.options.timeout).ok_or(Error::BadRequest("the timeout is too long"))?;
        let before = self.tx;
        let plan = self.statements.plan(sql, before);
        let (result, failed) = self.attempt(&plan, sql, values, deadline)?;
        let sqlstate = result.as_ref().err().map_or("", |e| e.sqlstate.as_str());
        if !statements::may_send_again(&plan, failed, sqlstate, before, self.tx) {
            return result.map_err(Error::Server);
        }
        // `settle` has dropped the statement, so this parses the SQL under a new name.
        let again = self.statements.plan(sql, self.tx);
        let (result, _) = self.attempt(&again, sql, values, deadline)?;
        result.map_err(Error::Server)
    }

    /// Sends what `plan` says and reads the whole answer, then tells
    /// `statements` what the server acknowledged. `Err` is a failure of the
    /// connection; a server error that left it at `ReadyForQuery` comes back
    /// with the message it answered.
    fn attempt(&mut self, plan: &Plan, sql: &str, values: &[Option<String>], deadline: Instant) -> Result<(Result<Rows, ServerError>, Option<Stage>), Error> {
        let limits = Limits { max_rows: self.options.max_rows, max_bytes: self.options.max_result_bytes };
        let (bytes, mut exchange) = match plan {
            Plan::Plain => (frontend::query(sql, values)?, Exchange::new(limits)),
            Plan::Prepare { name, close } => (frontend::prepare(close, name, sql, values)?, Exchange::named(limits, close.len())),
            Plan::Reuse { name, close } => (frontend::reuse(close, name, values)?, Exchange::kept(limits, close.len())),
        };
        let result = self.converse(&bytes, &mut exchange, deadline)?;
        self.statements.settle(plan, sql, exchange.closed(), exchange.parsed(), exchange.failed());
        Ok((result, exchange.failed()))
    }

    fn run(&mut self, bytes: &[u8]) -> Result<Rows, Error> {
        let deadline = Instant::now().checked_add(self.options.timeout).ok_or(Error::BadRequest("the timeout is too long"))?;
        let mut exchange = Exchange::new(Limits { max_rows: self.options.max_rows, max_bytes: self.options.max_result_bytes });
        self.converse(bytes, &mut exchange, deadline)?.map_err(Error::Server)
    }

    /// Writes `bytes` and reads the answer with `exchange` up to `ReadyForQuery`.
    fn converse(&mut self, bytes: &[u8], exchange: &mut Exchange, deadline: Instant) -> Result<Result<Rows, ServerError>, Error> {
        self.wire.write(bytes, deadline)?;
        loop {
            let message = match self.wire.read_message(deadline)? {
                Backend::Notification { pid, channel, payload } => {
                    self.notifications.push(Notification { pid, channel, payload })?;
                    continue;
                }
                message => message,
            };
            match exchange.on_message(message)? {
                Outcome::More => {}
                Outcome::Fatal(e) => return Err(Error::Server(e)),
                Outcome::Done(result, status) => {
                    self.tx = status;
                    return Ok(result);
                }
            }
        }
    }

    fn make_unusable(&mut self) {
        self.unusable = true;
        self.wire.shut_down();
    }

    /// Whether the connection can run another statement.
    pub fn is_usable(&self) -> bool {
        !self.unusable
    }

    /// What the server said at the last `ReadyForQuery`.
    pub fn tx_status(&self) -> TxStatus {
        self.tx
    }

    /// A run-time parameter the server reported at start-up, such as `server_version`.
    pub fn parameter(&self, name: &str) -> Option<&str> {
        self.params.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    /// The process ID of the server backend.
    pub fn backend_pid(&self) -> Option<i32> {
        self.key.as_ref().map(|(pid, _)| *pid)
    }

    /// Starts a transaction. The guard rolls back when it is dropped without
    /// `commit`.
    pub fn transaction(&mut self) -> Result<Transaction<'_>, Error> {
        if self.unusable {
            return Err(Error::Unusable);
        }
        if self.tx != TxStatus::Idle {
            return Err(Error::BadRequest("already in a transaction"));
        }
        self.query("BEGIN", &[])?;
        Ok(Transaction { conn: self, done: false })
    }

    /// Ends the session with `Terminate` and closes the socket.
    pub fn close(mut self) -> Result<(), Error> {
        self.terminate()
    }

    fn terminate(&mut self) -> Result<(), Error> {
        if self.ended {
            return Ok(());
        }
        self.ended = true;
        let result = if self.unusable {
            Ok(())
        } else {
            let deadline = Instant::now() + Duration::from_secs(5).min(self.options.timeout);
            self.wire.write(&frontend::terminate(), deadline)
        };
        self.make_unusable();
        result
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        let _ = self.terminate();
    }
}

/// A transaction. `commit` ends it; dropping it any other way rolls back.
pub struct Transaction<'a> {
    conn: &'a mut Connection,
    done: bool,
}

impl Transaction<'_> {
    pub fn query(&mut self, sql: &str, params: &[&dyn ToParam]) -> Result<Rows, Error> {
        self.conn.query(sql, params)
    }

    pub fn execute(&mut self, sql: &str, params: &[&dyn ToParam]) -> Result<u64, Error> {
        self.conn.execute(sql, params)
    }

    /// `COMMIT`. If the transaction had failed, the server rolls it back
    /// instead and this says `Error::RolledBack`.
    pub fn commit(mut self) -> Result<(), Error> {
        self.done = true;
        let rows = self.conn.query("COMMIT", &[])?;
        if rows.tag() == "ROLLBACK" { Err(Error::RolledBack) } else { Ok(()) }
    }

    pub fn rollback(mut self) -> Result<(), Error> {
        self.done = true;
        self.conn.query("ROLLBACK", &[]).map(|_| ())
    }
}

impl Drop for Transaction<'_> {
    fn drop(&mut self) {
        // A failure here has made the connection unusable already (see `query`).
        if !self.done && self.conn.is_usable() {
            let _ = self.conn.query("ROLLBACK", &[]);
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod migrate_tests;
#[cfg(test)]
mod notify_tests;

#[cfg(test)]
mod value_tests;
