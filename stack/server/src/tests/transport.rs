//! `Transport`: a connection is set up by its transport before its first request, within `HANDSHAKE_TIMEOUT`;
//! `MAX_HANDSHAKES` at a time; a stop does not wait for one that is still being set up; a transport that is not
//! raw is handed over by a `101` as it is, and gets no answer in HTTP when it is turned away. The transport here is a small greeting (the
//! client sends `HELLO`, the server answers `WELCOME`), so that a connection can be left half set up.

use super::{read_answer, router, heavy};
use crate::{Call, Handler, Handshakes, Plain, PlainStream, Report, Server, Stopper, Transport, HANDSHAKE_TIMEOUT, MAX_CONNECTIONS, MAX_HANDSHAKES, TIMEOUT};
use http::response::{Response, Wire};
use http::router::Router;
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const LONG: Duration = Duration::from_secs(30);

/// A transport that wants `HELLO` first and answers `WELCOME\n`, then passes the bytes through. `PANIC` makes its
/// `accept` panic. It reads in short waits, so a cut socket ends it within a few milliseconds on every system.
struct Greeting {
    secure: bool,
    /// How many calls of `accept` have begun.
    started: Arc<AtomicUsize>,
    /// The time left that each call was given.
    given: Arc<Mutex<Vec<Duration>>>,
    /// The write timeout that the socket had at the first read of the stream (the outer `Option`: if there was one).
    noted: Arc<Mutex<Option<Option<Duration>>>>,
}

impl Greeting {
    fn new(secure: bool) -> Greeting {
        Greeting { secure, started: Arc::default(), given: Arc::default(), noted: Arc::default() }
    }
}

/// The stream of `Greeting`: the socket, and a note of the write timeout that it had at its first read.
struct Noting {
    inner: PlainStream,
    socket: Arc<TcpStream>,
    write_timeout: Arc<Mutex<Option<Option<Duration>>>>,
}

impl Read for Noting {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.write_timeout.lock().unwrap().get_or_insert(self.socket.write_timeout().unwrap());
        self.inner.read(buf)
    }
}

impl Write for Noting {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.inner.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

impl Wire for Noting {
    fn set_read_timeout(&self, wait: Option<Duration>) -> std::io::Result<()> {
        self.socket.set_read_timeout(wait)
    }

    fn set_write_timeout(&self, wait: Option<Duration>) -> std::io::Result<()> {
        self.socket.set_write_timeout(wait)
    }
}

impl Transport for Greeting {
    type Stream = Noting;
    const RAW: bool = false;

    fn accept(&self, socket: &Arc<TcpStream>, deadline: Instant) -> std::io::Result<Noting> {
        self.started.fetch_add(1, Ordering::SeqCst);
        self.given.lock().unwrap().push(deadline.saturating_duration_since(Instant::now()));
        let mut said = Vec::new();
        while said.len() < 5 {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(ErrorKind::TimedOut.into());
            }
            socket.set_read_timeout(Some(left.min(Duration::from_millis(20))))?;
            let mut byte = [0u8];
            match (&**socket).read(&mut byte) {
                Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
                Ok(_) => said.push(byte[0]),
                Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => {}
                Err(e) => return Err(e),
            }
        }
        match &said[..] {
            b"HELLO" => {}
            b"PANIC" => panic!("transport bug"),
            _ => return Err(ErrorKind::InvalidData.into()),
        }
        (&**socket).write_all(b"WELCOME\n")?;
        // A short write timeout is left on the socket on purpose (see the test of the timeouts).
        socket.set_write_timeout(Some(Duration::from_millis(5)))?;
        Ok(Noting { inner: PlainStream(Arc::clone(socket)), socket: Arc::clone(socket), write_timeout: Arc::clone(&self.noted) })
    }

    fn is_secure(&self) -> bool {
        self.secure
    }

    fn abandon(&self, stream: Noting) {
        drop(stream);
    }
}

struct Running {
    address: SocketAddr,
    stopper: Stopper,
    served: JoinHandle<std::io::Result<()>>,
    started: Arc<AtomicUsize>,
    given: Arc<Mutex<Vec<Duration>>>,
    noted: Arc<Mutex<Option<Option<Duration>>>>,
}

fn routes() -> Router<Handler> {
    router(Arc::new(AtomicUsize::new(0))).route("GET", "/up", Box::new(|_: &Call| Response::new(101).switching(|mut stream, early| {
            // the transport's own stream: it says what it was given, then answers each byte upper-cased
            let _ = stream.write_all(&[b"switched:".as_slice(), &early].concat());
            let mut byte = [0u8; 1];
            while let Ok(1) = stream.read(&mut byte) {
                if stream.write_all(&byte.to_ascii_uppercase()).is_err() {
                    return;
                }
            }
        })) as Handler)
}

fn greeting_server(secure: bool) -> Running {
    let transport = Greeting::new(secure);
    let (started, given, noted) = (Arc::clone(&transport.started), Arc::clone(&transport.given), Arc::clone(&transport.noted));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = Server::with_transport(listener, transport).unwrap();
    let stopper = server.stopper();
    let served = std::thread::spawn(move || server.serve(routes()));
    Running { address, stopper, served, started, given, noted }
}

fn connect(address: SocketAddr) -> TcpStream {
    let stream = TcpStream::connect(address).unwrap();
    stream.set_read_timeout(Some(LONG)).unwrap();
    stream
}

/// A connection that has said `HELLO` and heard `WELCOME`.
fn welcomed(address: SocketAddr) -> TcpStream {
    let mut stream = connect(address);
    stream.write_all(b"HELLO").unwrap();
    let mut welcome = [0u8; 8];
    stream.read_exact(&mut welcome).unwrap();
    assert_eq!(&welcome, b"WELCOME\n");
    stream
}

/// What the server sent before it closed the connection (nothing, if it was closed at once), or the error of a
/// reset.
fn until_closed(stream: &mut TcpStream) -> Vec<u8> {
    let mut out = Vec::new();
    match stream.read_to_end(&mut out) {
        Ok(_) => out,
        Err(e) => {
            assert!(!matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock), "the connection was left open");
            out
        }
    }
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let limit = Instant::now() + LONG;
    while !done() {
        assert!(Instant::now() < limit, "{what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn stop(running: Running) -> Report {
    let report = running.stopper.stop(LONG);
    running.served.join().unwrap().unwrap();
    report
}

#[test]
fn a_connection_is_set_up_by_its_transport_before_its_first_request_and_then_served() {
    let running = greeting_server(true);
    let mut stream = welcomed(running.address);
    for _ in 0..2 {
        stream.write_all(b"GET /hi HTTP/1.1\r\nHost: a\r\n\r\n").unwrap();
        assert!(read_answer(&mut stream).ends_with("\r\n\r\nhi"));
    }
    // a request before the greeting is not a greeting
    let mut early = connect(running.address);
    early.write_all(b"GET /hi HTTP/1.1\r\nHost: a\r\n\r\n").unwrap();
    assert_eq!(until_closed(&mut early), b"");
    assert_eq!(stop(running), Report { cut_off: 0, woken: true });
}

#[test]
fn accept_is_given_the_whole_handshake_time_from_the_start_of_the_connections_thread() {
    let running = greeting_server(false);
    let before = Instant::now();
    let _stream = welcomed(running.address);
    let given = running.given.lock().unwrap().clone();
    assert_eq!(given.len(), 1);
    // the time left on entry is the whole of it, less what passed since the thread began
    assert!(given[0] <= HANDSHAKE_TIMEOUT && given[0] + before.elapsed() >= HANDSHAKE_TIMEOUT, "{:?}", given[0]);
    assert_eq!(HANDSHAKE_TIMEOUT, Duration::from_secs(10));
    drop(_stream);
    stop(running);
}

#[test]
fn a_connection_that_fails_to_set_up_is_closed_unanswered_counted_and_leaves_its_place() {
    let running = greeting_server(false);
    assert_eq!(running.stopper.handshakes(), Handshakes { failed: 0, refused: 0 });
    // an error, a panic, and a client that leaves in the middle
    for first in [&b"WRONG"[..], b"PANIC", b"HEL"] {
        let mut stream = connect(running.address);
        stream.write_all(first).unwrap();
        if first.len() < 5 {
            stream.shutdown(std::net::Shutdown::Write).unwrap();
        }
        assert_eq!(until_closed(&mut stream), b"");
    }
    wait_for("three failures", || running.stopper.handshakes().failed == 3);
    assert_eq!(running.stopper.handshakes().refused, 0);
    // the server serves on, and nothing is left counted as being set up
    let mut stream = welcomed(running.address);
    stream.write_all(b"GET /hi HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n").unwrap();
    assert!(String::from_utf8(until_closed(&mut stream)).unwrap().ends_with("\r\n\r\nhi"));
    assert_eq!(running.stopper.handshakes(), Handshakes { failed: 3, refused: 0 });
    drop(stream);
    assert_eq!(stop(running), Report { cut_off: 0, woken: true });
}

#[test]
fn no_more_than_max_handshakes_are_set_up_at_once_and_one_more_is_closed_unanswered() {
    assert_eq!(MAX_HANDSHAKES, 64);
    let running = greeting_server(false);
    let mut stalled: Vec<TcpStream> = (0..MAX_HANDSHAKES).map(|_| connect(running.address)).collect();
    wait_for("all of them in accept", || running.started.load(Ordering::SeqCst) == MAX_HANDSHAKES);
    // one more: closed at once, with no bytes
    let mut one_more = connect(running.address);
    assert_eq!(until_closed(&mut one_more), b"");
    assert_eq!(running.stopper.handshakes(), Handshakes { failed: 0, refused: 1 });
    assert_eq!(running.started.load(Ordering::SeqCst), MAX_HANDSHAKES, "the refused one was not set up");
    // one of the stalled ones finishes: its place is free, and a new connection is set up
    let mut first = stalled.remove(0);
    first.write_all(b"HELLO").unwrap();
    let mut welcome = [0u8; 8];
    first.read_exact(&mut welcome).unwrap();
    // (its answer to a request is the proof that it is out of `accept`, where its place is given back)
    first.write_all(b"GET /hi HTTP/1.1\r\nHost: a\r\n\r\n").unwrap();
    assert!(read_answer(&mut first).ends_with("\r\n\r\nhi"));
    let mut newcomer = welcomed(running.address);
    // and the two that are set up are served while the rest are still stalled
    newcomer.write_all(b"GET /hi HTTP/1.1\r\nHost: a\r\n\r\n").unwrap();
    assert!(read_answer(&mut newcomer).ends_with("\r\n\r\nhi"));
    first.write_all(b"GET /hi HTTP/1.1\r\nHost: a\r\n\r\n").unwrap();
    assert!(read_answer(&mut first).ends_with("\r\n\r\nhi"));
    assert_eq!(running.stopper.handshakes().refused, 1);
    drop((first, newcomer));
    // a stop cuts what is left (see the next test)
    let report = stop(running);
    assert_eq!(report, Report { cut_off: 0, woken: true });
    for mut stream in stalled {
        assert_eq!(until_closed(&mut stream), b"");
    }
}

#[test]
fn a_stop_does_not_wait_for_a_connection_that_is_still_being_set_up() {
    let running = greeting_server(false);
    let mut stalled: Vec<TcpStream> = (0..3).map(|_| connect(running.address)).collect();
    let mut half = connect(running.address);
    half.write_all(b"HEL").unwrap();
    wait_for("all of them in accept", || running.started.load(Ordering::SeqCst) == 4);
    let begun = Instant::now();
    let report = running.stopper.stop(LONG);
    running.served.join().unwrap().unwrap();
    // far below `HANDSHAKE_TIMEOUT`, and nothing had to be cut at the deadline
    assert!(begun.elapsed() < HANDSHAKE_TIMEOUT / 2, "{:?}", begun.elapsed());
    assert_eq!(report, Report { cut_off: 0, woken: true });
    for stream in stalled.iter_mut().chain([&mut half]) {
        assert_eq!(until_closed(stream), b"");
    }
}

#[test]
fn the_server_sets_its_own_timeouts_on_the_socket_when_the_transport_is_done() {
    let running = greeting_server(false);
    let mut stream = welcomed(running.address);
    stream.write_all(b"GET /hi HTTP/1.1\r\nHost: a\r\n\r\n").unwrap();
    read_answer(&mut stream);
    // `accept` left 5 ms; the stream saw the timeout of the accept loop at its first read
    assert_eq!(*running.noted.lock().unwrap(), Some(Some(TIMEOUT)));
    drop(stream);
    stop(running);
}

#[test]
fn a_server_says_whether_its_transport_protects_the_connection() {
    for secure in [false, true] {
        let transport = Greeting::new(secure);
        let server = Server::with_transport(TcpListener::bind("127.0.0.1:0").unwrap(), transport).unwrap();
        assert_eq!(server.is_secure(), secure);
    }
    assert!(!Server::new(TcpListener::bind("127.0.0.1:0").unwrap()).unwrap().is_secure());
    assert!(!Server::with_transport(TcpListener::bind("127.0.0.1:0").unwrap(), Plain).unwrap().is_secure());
}

#[test]
fn a_stop_lets_a_connection_that_was_set_up_finish_its_request() {
    let (began_tx, began) = channel();
    let (release, release_rx) = channel();
    let (began_tx, release_rx) = (Mutex::new(began_tx), Mutex::new(release_rx));
    let slow = Box::new(move |_: &Call| {
        began_tx.lock().unwrap().send(()).unwrap();
        let _ = release_rx.lock().unwrap().recv();
        Response::text(200, "slow")
    }) as Handler;
    let transport = Greeting::new(true);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = Server::with_transport(listener, transport).unwrap();
    let stopper = server.stopper();
    let served = std::thread::spawn(move || server.serve(Router::new().route("GET", "/slow", slow)));
    let mut stream = welcomed(address);
    stream.write_all(b"GET /slow HTTP/1.1\r\nHost: a\r\n\r\n").unwrap();
    began.recv().unwrap();
    let stopper2 = stopper.clone();
    let stopped = std::thread::spawn(move || stopper2.stop(LONG));
    while !stopper.is_stopping() {
        std::thread::yield_now();
    }
    release.send(()).unwrap();
    let answer = String::from_utf8(until_closed(&mut stream)).unwrap();
    assert!(answer.starts_with("HTTP/1.1 200 ") && answer.ends_with("slow"), "{answer}");
    assert_eq!(stopped.join().unwrap(), Report { cut_off: 0, woken: true });
    served.join().unwrap().unwrap();
}

#[test]
fn a_101_on_a_transport_that_is_not_raw_hands_over_the_stream_of_the_transport_with_its_read_timeout_off() {
    let running = greeting_server(true);
    let mut stream = welcomed(running.address);
    // bytes after the request (the first of the new protocol) reach the takeover as `early`
    stream.write_all(b"GET /up HTTP/1.1\r\nHost: a\r\n\r\nxy").unwrap();
    stream.set_read_timeout(Some(LONG)).unwrap();
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0u8];
        stream.read_exact(&mut byte).unwrap();
        head.push(byte[0]);
    }
    assert!(head.starts_with(b"HTTP/1.1 101 "), "{}", String::from_utf8_lossy(&head));
    let mut said = [0u8; 11];
    stream.read_exact(&mut said).unwrap();
    assert_eq!(&said, b"switched:xy");
    // the read timeout of the server's tick is off: a pause longer than it does not end the new protocol
    std::thread::sleep(Duration::from_millis(300));
    stream.write_all(b"q").unwrap();
    let mut back = [0u8];
    stream.read_exact(&mut back).unwrap();
    assert_eq!(&back, b"Q");
    drop(stream);
    stop(running);
}

#[test]
fn a_connection_turned_away_for_the_limit_is_closed_unanswered_when_the_transport_is_not_raw_and_answered_when_it_is() {
    let _heavy = heavy();
    let running = greeting_server(false);
    let held: Vec<TcpStream> = (0..MAX_CONNECTIONS).map(|_| welcomed(running.address)).collect();
    let mut over = connect(running.address);
    over.write_all(b"HELLO").unwrap();
    assert_eq!(until_closed(&mut over), b"");
    assert_eq!(running.stopper.handshakes(), Handshakes::default(), "a full server is not a failed handshake");
    drop(held);
    stop(running);
    // the same on plain HTTP: a 503 in HTTP
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = Server::with_transport(listener, Plain).unwrap();
    let stopper = server.stopper();
    let served = std::thread::spawn(move || server.serve(routes()));
    let held: Vec<TcpStream> = (0..MAX_CONNECTIONS).map(|_| connect(address)).collect();
    // (the connections are counted when the accept loop has seen them: ask until one is turned away)
    let answer = loop {
        let mut over = connect(address);
        let out = until_closed(&mut over);
        if !out.is_empty() {
            break String::from_utf8(out).unwrap();
        }
    };
    assert!(answer.starts_with("HTTP/1.1 503 ") && answer.ends_with("busy"), "{answer}");
    drop(held);
    stopper.stop(LONG);
    served.join().unwrap().unwrap();
}

#[test]
fn plain_http_has_no_handshake_to_limit() {
    // far more connections than `MAX_HANDSHAKES`, all open at once, all served
    let address = super::start(routes());
    let mut streams: Vec<TcpStream> = (0..MAX_HANDSHAKES * 2).map(|_| connect(address)).collect();
    for stream in &mut streams {
        stream.write_all(b"GET /hi HTTP/1.1\r\nHost: a\r\n\r\n").unwrap();
    }
    for stream in &mut streams {
        assert!(read_answer(stream).ends_with("\r\n\r\nhi"));
    }
    // and its `Stopper` has nothing to say about handshakes
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let server = Server::new(listener).unwrap();
    assert_eq!(server.stopper().handshakes(), Handshakes::default());
}

#[test]
fn a_connection_that_gets_no_thread_is_closed_unanswered_on_a_transport_that_is_not_raw_and_gives_back_its_places() {
    use crate::{accept_connections, Patience};
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = Server::with_transport(TcpListener::bind("127.0.0.1:0").unwrap(), Greeting::new(true)).unwrap();
    let mut client = TcpStream::connect(address).unwrap();
    client.set_read_timeout(Some(LONG)).unwrap();
    let (stream, _) = listener.accept().unwrap();
    let mut script = vec![Ok(stream)].into_iter();
    let shared = Arc::clone(&server.shared);
    let mut accept = move || {
        script.next().unwrap_or_else(|| {
            shared.stopping.store(true, Ordering::SeqCst);
            Err(std::io::Error::other("too many open files"))
        })
    };
    let none = |_job| Err(std::io::Error::from(ErrorKind::WouldBlock));
    let routes = Arc::new(routes());
    accept_connections(&mut accept, &none, Patience { wait: Duration::ZERO, failures: 5 }, &routes, &server.shared, &server.transport).unwrap();
    // closed, with no HTTP bytes that the transport's own protocol could not read
    assert_eq!(until_closed(&mut client), b"");
    let state = server.shared.state();
    assert_eq!((state.open, state.handshaking, state.conns.len()), (0, 0, 0));
    assert_eq!(server.shared.failed.load(Ordering::SeqCst), 0, "no handshake was begun");
}

#[test]
fn a_transport_that_is_not_raw_does_not_look_for_the_preface_of_http2() {
    // Prior knowledge is for cleartext; a transport that speaks HTTP/2 says so itself (ALPN) and calls `h2::serve`.
    let running = greeting_server(true);
    let mut stream = welcomed(running.address);
    stream.write_all(http2::frame::PREFACE).unwrap();
    stream.write_all(b"\r\n").unwrap();
    let out = until_closed(&mut stream);
    assert!(String::from_utf8_lossy(&out).starts_with("HTTP/1.1 400 "), "{}", String::from_utf8_lossy(&out));
    stop(running);
}
