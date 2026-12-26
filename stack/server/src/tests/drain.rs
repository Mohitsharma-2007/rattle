//! The end of a connection after its last answer (`Drain`, RFC 9112 section 9.6), in both modes: whatever the client
//! still sends, it reads the whole answer and then a clean end, never a reset. And the limits of that courtesy:
//! its time, its bytes, a stop, a cut, and a place in the count of open connections until it is over.
//!
//! No test here depends on who is faster: the clients send more than they are answered for, before the server can
//! close or in greater number than the socket holds.

use super::{answers, exchange, router, status, streams};
use crate::asynch::{drain, Gate};
use crate::{accept_connections, discard, AsyncConfig, Call, Drain, Handler, Patience, Server, Shared, Stopper};
use crate::{DRAIN_TIME, IDLE_TICK, MAX_BODY, MAX_CONNECTIONS, MAX_DRAIN, MAX_DRAINS, MAX_REQUESTS};
use http::response::Response;
use http::router::Router;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const LONG: Duration = Duration::from_secs(60);
const GET: &[u8] = b"GET /hi HTTP/1.1\r\nHost: a\r\n\r\n";
const LAST: &[u8] = b"GET /hi HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n";

fn plain() -> Router<Handler> {
    router(Arc::new(AtomicUsize::new(0)))
}

/// A server of one of the modes, stopped when it is dropped.
struct Up {
    mode: &'static str,
    address: SocketAddr,
    shared: Arc<Shared>,
    stopper: Stopper,
}

impl Drop for Up {
    fn drop(&mut self) {
        self.stopper.stop(Duration::from_secs(2));
    }
}

fn config(max_connections: usize) -> AsyncConfig {
    AsyncConfig { loops: 1, workers: 2, max_connections, timeout: LONG, name: "drain".to_owned() }
}

/// Serves on `listener`, whose backlog may already hold clients.
fn serve_on(listener: TcpListener, router: Router<Handler>, asynch: Option<AsyncConfig>) -> Up {
    let address = listener.local_addr().unwrap();
    let server = Server::new(listener).unwrap();
    let (shared, stopper) = (Arc::clone(&server.shared), server.stopper());
    let mode = if asynch.is_some() { "async" } else { "threads" };
    std::thread::spawn(move || match asynch {
        Some(config) => server.serve_async(router, config),
        None => server.serve(router),
    });
    Up { mode, address, shared, stopper }
}

fn listen() -> TcpListener {
    TcpListener::bind("127.0.0.1:0").unwrap()
}

/// One server of each mode.
fn both(make: &dyn Fn() -> Router<Handler>) -> [Up; 2] {
    [serve_on(listen(), make(), None), serve_on(listen(), make(), Some(config(1000)))]
}

fn connect(address: SocketAddr) -> TcpStream {
    let stream = TcpStream::connect(address).unwrap();
    stream.set_read_timeout(Some(LONG)).unwrap();
    stream
}

/// Reads to the end, which must be a clean one.
fn whole(client: &mut TcpStream, what: &str) -> String {
    let mut out = Vec::new();
    let end = client.read_to_end(&mut out);
    let out = String::from_utf8_lossy(&out).into_owned();
    assert!(end.is_ok(), "{what}: {end:?} after {out:?}");
    out
}

/// Waits for something that another thread is about to do.
fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let limit = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < limit, "{what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn what_a_client_sends_after_its_last_request_does_not_cost_it_the_answer() {
    let (began_tx, began) = channel();
    let (release, release_rx) = channel::<()>();
    let held = Arc::new((Mutex::new(began_tx), Mutex::new(release_rx)));
    let servers = both(&|| {
        let held = Arc::clone(&held);
        Router::new().route("GET", "/slow", Box::new(move |_: &Call| {
            held.0.lock().unwrap().send(()).unwrap();
            let _ = held.1.lock().unwrap().recv();
            Response::text(200, &"answer ".repeat(1000))
        }) as Handler)
    });
    for server in &servers {
        let mut client = connect(server.address);
        client.write_all(b"GET /slow HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n").unwrap();
        began.recv().unwrap();
        // The request is read and its handler runs: what comes now is in the socket when the server answers.
        client.write_all(&[b'x'; 20_000]).unwrap();
        release.send(()).unwrap();
        // And it goes on for more than the socket holds, so bytes also come after the answer, whoever is faster.
        let sent = client.write_all(&vec![b'x'; MAX_BODY]);
        assert!(sent.is_ok(), "{}: {sent:?}", server.mode);
        let out = whole(&mut client, server.mode);
        assert_eq!(status(&out), "200", "{}", server.mode);
        assert!(out.ends_with(&format!("\r\n\r\n{}", "answer ".repeat(1000))), "{}: {} bytes", server.mode, out.len());
    }
}

/// Sends `request` and 64 KiB more, which the server does not read as a request, and reads the answer.
fn with_more(server: &Up, request: &[u8]) -> String {
    let what = format!("{}: {}", server.mode, String::from_utf8_lossy(&request[..request.len().min(80)]));
    let mut client = connect(server.address);
    let sent = client.write_all(&[request, &[b'x'; 64 * 1024]].concat());
    assert!(sent.is_ok(), "{what}: {sent:?}");
    whole(&mut client, &what)
}

#[test]
fn every_kind_of_last_answer_arrives_whole_with_bytes_behind_the_request() {
    let long = format!("GET /hi HTTP/1.1\r\nHost: a\r\nX: {}\r\n\r\n", "y".repeat(20_000));
    let big = format!("POST /echo/x HTTP/1.1\r\nHost: a\r\nContent-Length: {}\r\n\r\n", MAX_BODY + 1);
    let servers = both(&plain);
    for (want, request) in [
        ("200", LAST.to_vec()),
        ("400", b"GET /hi HTTP/1.1\r\n\r\n".to_vec()),
        ("404", b"POST /nope HTTP/1.1\r\nHost: a\r\nContent-Length: 70000\r\n\r\n".to_vec()),
        ("413", big.into_bytes()),
        ("431", long.into_bytes()),
        ("200", GET.repeat(MAX_REQUESTS)),
    ] {
        let expected = exchange(&plain(), &request);
        assert_eq!(status(&expected), want);
        for server in &servers {
            assert_eq!(with_more(server, &request), expected, "{}", server.mode);
        }
    }
    // The end of a streamed answer.
    let streamed = b"GET /pieces HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n";
    let make = || streams(Arc::new(AtomicUsize::new(0)));
    let expected = exchange(&make(), streamed);
    for server in &both(&make) {
        assert_eq!(with_more(server, streamed), expected, "{}", server.mode);
    }
}

fn switching() -> Router<Handler> {
    Router::new().route("GET", "/up", Box::new(|_: &Call| Response::new(101).switching(|_, _| {})) as Handler)
}

#[test]
fn a_refused_switch_is_answered_whole_with_bytes_behind_the_request() {
    for server in &both(&switching) {
        let out = with_more(server, b"GET /up HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n");
        assert_eq!((status(&out), answers(&out)), ("503", 1), "{}: {out}", server.mode);
    }
}

#[test]
fn a_switch_that_gets_no_thread_is_answered_whole_in_the_async_mode() {
    let server = serve_on(listen(), switching(), Some(config(10)));
    server.shared.fail_switches.store(true, Ordering::SeqCst);
    let out = with_more(&server, b"GET /up HTTP/1.1\r\nHost: a\r\n\r\n");
    assert!(status(&out) == "503" && out.ends_with("busy"), "{out}");
}

/// A client that has written `request` (nothing, if empty), and waits in the backlog of `listener`.
fn waiting(listener: &TcpListener, request: &[u8]) -> TcpStream {
    let mut client = connect(listener.local_addr().unwrap());
    client.write_all(request).unwrap();
    client
}

/// Runs the accept loop of the thread mode on `streams`, then `last`, and ends it. Returns how long it took.
fn accept_all(server: &Server, streams: Vec<TcpStream>, last: &dyn Fn(&Shared)) -> Duration {
    let mut script = streams.into_iter();
    let shared = Arc::clone(&server.shared);
    let mut accept = move || {
        script.next().ok_or_else(|| {
            last(&shared);
            shared.stopping.store(true, Ordering::SeqCst);
            io::Error::other("the script is done")
        })
    };
    let spawn = |job: Box<dyn FnOnce() + Send + 'static>| {
        std::thread::spawn(job);
        Ok(())
    };
    let patience = Patience { wait: Duration::ZERO, failures: 5 };
    let started = Instant::now();
    accept_connections(&mut accept, &spawn, patience, &Arc::new(plain()), &server.shared, &server.transport).unwrap();
    started.elapsed()
}

#[test]
fn a_client_that_is_turned_away_reads_its_503_and_silent_ones_do_not_hold_the_accept_loop() {
    let listener = listen();
    let server = Server::new(listen()).unwrap();
    server.shared.state().open = MAX_CONNECTIONS;
    let mut clients: Vec<TcpStream> = [&b""[..], b"", b"", GET].iter().map(|request| waiting(&listener, request)).collect();
    let streams = (0..clients.len()).map(|_| listener.accept().unwrap().0).collect();
    let took = accept_all(&server, streams, &|_| {});
    assert!(took < DRAIN_TIME, "the loop waited {took:?} for its clients");
    let out = whole(&mut clients[3], "threads");
    assert!(status(&out) == "503" && out.ends_with("busy"), "{out}");
    wait_for("the drains never gave their places back", || server.shared.drains.load(Ordering::SeqCst) == 0);

    // The async mode: the first takes the one place, the others are turned away.
    let listener = listen();
    let mut clients: Vec<TcpStream> = [GET, b"", b"", b"", GET].iter().map(|request| waiting(&listener, request)).collect();
    let started = Instant::now();
    let _server = serve_on(listener, plain(), Some(config(1)));
    let out = whole(&mut clients[4], "async");
    assert!(status(&out) == "503" && out.ends_with("busy"), "{out}");
    assert!(started.elapsed() < DRAIN_TIME, "the loop waited {:?} for its clients", started.elapsed());
}

#[test]
fn past_max_drains_a_client_that_is_turned_away_is_still_answered_whole_but_not_waited_for() {
    let listener = listen();
    let server = Server::new(listen()).unwrap();
    server.shared.state().open = MAX_CONNECTIONS;
    server.shared.drains.store(MAX_DRAINS, Ordering::SeqCst);
    let mut wrote = waiting(&listener, GET);
    let _silent = waiting(&listener, b"");
    let streams = (0..2).map(|_| listener.accept().unwrap().0).collect();
    accept_all(&server, streams, &|shared| assert_eq!(shared.drains.load(Ordering::SeqCst), MAX_DRAINS, "one more is drained"));
    assert_eq!(status(&whole(&mut wrote, "threads")), "503");

    let listener = listen();
    let mut clients: Vec<TcpStream> = [GET, b"", GET].iter().map(|request| waiting(&listener, request)).collect();
    let address = listener.local_addr().unwrap();
    let server = Server::new(listener).unwrap();
    let shared = Arc::clone(&server.shared);
    shared.drains.store(MAX_DRAINS, Ordering::SeqCst);
    let _up = Up { mode: "async", address, shared: Arc::clone(&shared), stopper: server.stopper() };
    std::thread::spawn(move || server.serve_async(plain(), config(1)));
    assert_eq!(status(&whole(&mut clients[2], "async")), "503");
    assert_eq!(shared.drains.load(Ordering::SeqCst), MAX_DRAINS, "one more is drained");
}

#[test]
fn the_client_that_a_stop_turns_away_reads_its_503_before_the_loop_ends() {
    for request in [GET, b""] {
        let listener = listen();
        let server = Server::new(listen()).unwrap();
        let mut client = waiting(&listener, request);
        let stream = listener.accept().unwrap().0;
        server.shared.stopping.store(true, Ordering::SeqCst);
        let took = accept_all(&server, vec![stream], &|_| {});
        // Drained by the loop itself, for a tick: `serve` may return now, and the program end.
        assert!(took >= IDLE_TICK && took < DRAIN_TIME, "the loop took {took:?}");
        let out = whole(&mut client, "threads");
        assert!(status(&out) == "503" && out.ends_with("shutting down"), "{out}");
    }
}

#[test]
fn a_connection_keeps_its_place_until_it_is_drained_and_a_stop_does_not_wait_for_it() {
    // An attempt is timed from before its request, so a drain that runs its whole time always lies within: a stop that
    // waits for it is never under `DRAIN_TIME`, however slow or fast the machine is. One that doesn't wait can still be
    // slow on a busy machine, so the best of three attempts counts.
    for mode in 0..2 {
        let quick = (0..3).any(|_| {
            let servers = both(&plain);
            let server = &servers[mode];
            let begun = Instant::now();
            let mut client = connect(server.address);
            client.write_all(LAST).unwrap();
            assert_eq!(status(&whole(&mut client, server.mode)), "200");
            // Answered, and told so; but the client has not closed, so the server still reads from it.
            // (Time for the server to begin its wait, which a stop that comes earlier ends in any case, and to let the
            // connection go if it doesn't wait at all.)
            std::thread::sleep(DRAIN_TIME / 8);
            let open = server.shared.state().open;
            if begun.elapsed() >= DRAIN_TIME {
                return false;
            }
            assert_eq!(open, 1, "{}", server.mode);
            let report = server.stopper.stop(LONG);
            let quick = begun.elapsed() < DRAIN_TIME;
            assert_eq!(report.cut_off, 0, "{}", server.mode);
            assert_eq!(server.shared.state().open, 0, "{}", server.mode);
            quick
        });
        assert!(quick, "{}: every stop waited for the drain", ["threads", "async"][mode]);
    }
}

#[test]
fn a_client_that_never_closes_loses_its_place_after_the_drain_time() {
    for server in &both(&plain) {
        let mut client = connect(server.address);
        client.write_all(LAST).unwrap();
        assert_eq!(status(&whole(&mut client, server.mode)), "200");
        wait_for("the place was never given back", || server.shared.state().open == 0);
    }
}

/// A client that never stops: each read gives all that it may, or one byte after `pause`.
struct Endless {
    pause: Option<Duration>,
    read: usize,
    since: Instant,
}

impl Read for Endless {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        assert!(self.since.elapsed() < Duration::from_secs(10), "still reading after {} bytes", self.read);
        let n = match self.pause {
            Some(pause) => {
                std::thread::sleep(pause);
                1
            }
            None => buf.len(),
        };
        self.read += n;
        Ok(n)
    }
}

fn endless(pause: Option<Duration>) -> Endless {
    Endless { pause, read: 0, since: Instant::now() }
}

#[test]
fn a_drain_ends_at_its_limit_of_bytes_and_at_its_limit_of_time() {
    let going = AtomicBool::new(false);
    let mut fast = endless(None);
    discard(&mut fast, &|_| {}, &going, Drain::new(LONG, 10_000));
    assert_eq!(fast.read, 10_000);
    // One byte at a time, forever: each read makes progress, and the time is still counted for all of them.
    let mut slow = endless(Some(Duration::from_millis(1)));
    let waits = Mutex::new(Vec::new());
    discard(&mut slow, &|wait| waits.lock().unwrap().push(wait), &going, Drain::new(Duration::from_millis(200), MAX_DRAIN));
    assert!(slow.since.elapsed() >= Duration::from_millis(200) && slow.read > 0, "{:?}", slow.since.elapsed());
    assert!(waits.lock().unwrap().iter().all(|wait| *wait <= IDLE_TICK), "a wait past the tick would not see a stop");
}

/// Runs the `drain` of the async mode on a new connection whose client has written `sent` and stays open. Returns
/// how many bytes it left unread.
fn drained(sent: usize, stopping: bool, limits: Drain, then: impl FnOnce(&Gate) + Send) -> usize {
    let listener = listen();
    let _client = waiting(&listener, &vec![b'x'; sent]);
    let socket = listener.accept().unwrap().0;
    let mut rest = socket.try_clone().unwrap();
    // (All of it has arrived before the drain begins.)
    let mut all = vec![0; sent + 1];
    socket.set_read_timeout(Some(LONG)).unwrap();
    wait_for("the bytes never came", || sent == 0 || socket.peek(&mut all).unwrap() == sent);
    let gate = Gate::new();
    let (done, ended) = channel();
    std::thread::scope(|scope| {
        let ours = &gate;
        scope.spawn(move || {
            runtime::block_on(async {
                let stream = runtime::net::TcpStream::from_std(socket).unwrap();
                drain(&stream, ours, &AtomicBool::new(stopping), limits).await;
            });
            let _ = done.send(());
        });
        then(&gate);
        let in_time = ended.recv_timeout(Duration::from_secs(10)).is_ok();
        if !in_time {
            // (Lets the thread end, so that this is a failure and not a hang.)
            gate.cut();
            let _ = rest.shutdown(Shutdown::Both);
        }
        assert!(in_time, "the drain never ended");
    });
    rest.set_nonblocking(true).unwrap();
    let mut left = 0;
    loop {
        match rest.read(&mut all) {
            Ok(0) => return left,
            Ok(n) => left += n,
            Err(e) if e.kind() == ErrorKind::WouldBlock => return left,
            Err(e) => panic!("{e}"),
        }
    }
}

#[test]
fn a_drain_of_the_async_mode_ends_at_its_limits_at_a_stop_and_at_a_cut() {
    let quiet = |_: &Gate| {};
    let patient = |bytes| Drain { tick: LONG, ..Drain::new(LONG, bytes) };
    assert_eq!(drained(20_000, false, patient(10_000), quiet), 10_000);
    let _ = drained(0, false, Drain::new(Duration::from_millis(100), MAX_DRAIN), quiet);
    let _ = drained(0, true, patient(MAX_DRAIN), quiet);
    let _ = drained(0, false, patient(MAX_DRAIN), |gate| gate.cut());
}
