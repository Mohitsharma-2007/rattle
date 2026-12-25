use super::{bulk, options, simple, Channel, Peer};
use crate::resp::{Parser, Value};
use crate::{Config, Connection, Error, Limits, Roots};
use std::fs::{self, DirBuilder};
use std::io::{self, Write};
use std::net::Shutdown;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

impl Channel for UnixStream {
    fn set_timeout(&mut self, timeout: Duration) {
        crate::unless_closed(self.set_read_timeout(Some(timeout))).unwrap();
    }

    fn cut(&mut self) {
        self.shutdown(Shutdown::Write).unwrap();
    }
}

struct SocketDir(PathBuf);

impl SocketDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            // Keep the full socket path short even when TMPDIR is long.
            let dir = PathBuf::from(format!("/tmp/rattle-redis-{}-{id}", std::process::id()));
            match DirBuilder::new().mode(0o700).create(&dir) {
                Ok(()) => return Self(dir),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("cannot create socket directory: {e}"),
            }
        }
    }

    fn path(&self) -> PathBuf {
        self.0.join("redis.sock")
    }

    fn start(&self, script: impl FnOnce(&mut Peer) + Send + 'static) -> JoinHandle<()> {
        let listener = UnixListener::bind(self.path()).unwrap();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_timeout(Duration::from_secs(5));
            script(&mut Peer::new(stream));
        })
    }
}

impl Drop for SocketDir {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.path());
        let _ = fs::remove_dir(&self.0);
    }
}

#[test]
fn unix_socket_runs_startup_and_commands_in_order() {
    let dir = SocketDir::new();
    let server = dir.start(|peer| {
        assert_eq!(peer.read_command(), [b"AUTH".to_vec(), b"pencil".to_vec()]);
        peer.send(&simple("OK"));
        assert_eq!(peer.read_command(), [b"HELLO".to_vec(), b"3".to_vec()]);
        peer.send(b"%0\r\n");
        assert_eq!(peer.read_command(), [b"SELECT".to_vec(), b"2".to_vec()]);
        peer.send(&simple("OK"));
        assert_eq!(peer.read_command(), [b"GET".to_vec(), b"name".to_vec()]);
        peer.send(&bulk(b"alice"));
        assert!(peer.closed());
    });
    let config = Config::new("", 0).password("pencil").resp3().database(2);
    let mut conn = Connection::connect_unix(dir.path(), &config, &options()).unwrap();
    assert_eq!(conn.get("name").unwrap(), Some(b"alice".to_vec()));
    drop(conn);
    server.join().unwrap();
}

#[test]
fn unix_socket_reports_connection_errors_and_refuses_tls() {
    let dir = SocketDir::new();
    let config = Config::new("", 0);
    assert!(matches!(
        Connection::connect_unix(dir.path(), &config, &options()),
        Err(Error::Connect(io::ErrorKind::NotFound))
    ));
    let config = config.tls(Arc::new(Roots::new()));
    assert!(matches!(Connection::connect_unix(dir.path(), &config, &options()), Err(Error::BadRequest(_))));
}

#[test]
fn unix_socket_startup_uses_the_connect_deadline() {
    let dir = SocketDir::new();
    let server = dir.start(|peer| {
        assert_eq!(peer.read_command(), [b"AUTH".to_vec(), b"pencil".to_vec()]);
        assert!(peer.closed());
    });
    let config = Config::new("", 0).password("pencil");
    let settings = crate::Options { connect_timeout: Duration::from_millis(250), ..options() };
    let start = std::time::Instant::now();
    assert!(matches!(Connection::connect_unix(dir.path(), &config, &settings), Err(Error::Timeout)));
    assert!(start.elapsed() < Duration::from_secs(3));
    server.join().unwrap();
}

#[test]
fn unix_socket_enforces_reply_limits() {
    let dir = SocketDir::new();
    let server = dir.start(|peer| {
        assert_eq!(peer.read_command(), [b"PING".to_vec()]);
        peer.send(b"$5\r\nhello\r\n");
        assert!(peer.closed());
    });
    let config = Config::new("", 0);
    let settings = crate::Options { limits: Limits { max_bulk: 4, ..Limits::default() }, ..options() };
    let mut conn = Connection::connect_unix(dir.path(), &config, &settings).unwrap();
    assert!(matches!(conn.command(&[b"PING"]), Err(Error::TooLarge(_))));
    assert_eq!(conn.command(&[b"PING"]), Err(Error::Unusable));
    server.join().unwrap();
}

#[test]
fn unix_socket_command_timeout_closes_the_connection() {
    let dir = SocketDir::new();
    let server = dir.start(|peer| {
        assert_eq!(peer.read_command(), [b"PING".to_vec()]);
        peer.send(b"+PO");
        assert!(peer.closed());
    });
    let config = Config::new("", 0);
    let settings = crate::Options { timeout: Duration::from_millis(250), ..options() };
    let mut conn = Connection::connect_unix(dir.path(), &config, &settings).unwrap();
    assert_eq!(conn.command(&[b"PING"]), Err(Error::Timeout));
    assert_eq!(conn.command(&[b"PING"]), Err(Error::Unusable));
    server.join().unwrap();
}

#[test]
fn what_the_server_said_before_it_closed_is_still_read() {
    let (socket, mut server) = UnixStream::pair().unwrap();
    server.write_all(b"+OK\r\n").unwrap();
    drop(server);
    let mut wire = crate::Wire { transport: crate::Transport::Unix(socket), parser: Parser::new(Limits::default()) };
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    assert_eq!(wire.read_reply(deadline), Ok(Value::SimpleString("OK".into())));
    assert_eq!(wire.read_reply(deadline), Err(Error::Io(io::ErrorKind::UnexpectedEof)));
    assert_eq!(wire.write(b"PING", deadline), Err(Error::Io(io::ErrorKind::BrokenPipe)));
}

#[test]
fn waiting_for_a_socket_slot_uses_the_connect_deadline() {
    let slots = crate::Slots::new(1);
    let _first = slots.take(std::time::Instant::now() + Duration::from_secs(1)).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_millis(25);
    assert!(matches!(slots.take(deadline), Err(Error::Timeout)));
    assert!(std::time::Instant::now() >= deadline);
}

#[test]
fn returning_a_socket_slot_lets_a_waiting_open_go_ahead() {
    let slots = crate::Slots::new(1);
    let first = slots.take(std::time::Instant::now() + Duration::from_secs(2)).unwrap();
    thread::scope(|scope| {
        let (entered, ready) = std::sync::mpsc::channel();
        let (done, result) = std::sync::mpsc::channel();
        let slots = &slots;
        scope.spawn(move || {
            entered.send(()).unwrap();
            done.send(slots.take(std::time::Instant::now() + Duration::from_secs(2)).is_ok()).unwrap();
        });
        ready.recv().unwrap();
        assert!(matches!(result.recv_timeout(Duration::from_millis(25)), Err(std::sync::mpsc::RecvTimeoutError::Timeout)));
        drop(first);
        assert!(result.recv().unwrap());
    });
}
