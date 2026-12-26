//! The async mode (`Server::serve_async`): the same questions as the tests of `tests.rs`, asked over a real
//! loopback socket, and the ones that only this mode has to answer (how many threads, how many connections).
//!
//! The answers of the thread mode are the reference: `parity` sends each request to a `handle` on an in-memory
//! pipe (which `exchange` checks one byte at a time and all at once) and to a server of this mode, and the two
//! answers must be the same bytes.

use super::{answers, asks_for_an_interim_status_then_hi, dechunk, exchange_to_its_end, interim, interim_exchanges, own_listener, read_answer, router, sized, status, streams};
use crate::{AsyncConfig, Call, Handler, Report, Server, Stopper, MAX_BODY, MAX_REQUESTS, MAX_UPGRADED};
use http::response::Response;
use http::router::Router;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const LONG: Duration = Duration::from_secs(60);

/// How long a test waits for the server to send something that it must send (or to close), before it fails.
const READ: Duration = Duration::from_secs(20);

/// A timeout short enough to wait out, long enough for a loaded machine to answer within it.
const SHORT: Duration = Duration::from_millis(800);

fn config(timeout: Duration) -> AsyncConfig {
    AsyncConfig { loops: 2, workers: 4, max_connections: 1000, timeout, name: "t270".to_owned() }
}

/// A running server of this mode. Dropping it stops it. (The tests look at how many connections a stop cut off, and
/// at what `serve_async` returned; `Report::woken` is about the wake-up connection of the thread mode, which the
/// tasks of this one do not need, and it is checked in the tests of that mode.)
struct Up {
    address: SocketAddr,
    stopper: Stopper,
    /// What `serve_async` returned, once it has.
    served: Option<Receiver<io::Result<()>>>,
}

fn up(router: Router<Handler>, config: AsyncConfig) -> Up {
    let listener = own_listener();
    let address = listener.local_addr().unwrap();
    let server = Server::new(listener).unwrap();
    let stopper = server.stopper();
    let (done, served) = channel();
    std::thread::spawn(move || {
        let _ = done.send(server.serve_async(router, config));
    });
    Up { address, stopper, served: Some(served) }
}

impl Up {
    /// Stops it and returns what `serve_async` returned.
    fn finish(mut self, deadline: Duration) -> (Report, io::Result<()>) {
        let report = self.stopper.stop(deadline);
        // (A server that does not return is a failure, not a test that waits for it.)
        (report, self.served.take().unwrap().recv_timeout(READ).expect("serve_async did not return"))
    }
}

impl Drop for Up {
    fn drop(&mut self) {
        if self.served.take().is_some() {
            self.stopper.stop(Duration::from_secs(2));
        }
    }
}

fn connect(address: SocketAddr) -> TcpStream {
    let stream = TcpStream::connect(address).unwrap();
    stream.set_read_timeout(Some(READ)).unwrap();
    stream
}

/// Reads to the end of the connection. A reset (Windows says `ConnectionAborted`) ends the read as well: a connection
/// that is cut at a deadline may end so. An answer that it cut off shows as a wrong text, and the tests of `drain.rs`
/// ask for a clean end after every last answer.
fn read_all(stream: &mut TcpStream) -> String {
    let mut out = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => out.extend_from_slice(&chunk[..n]),
            Err(e) if matches!(e.kind(), ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted) => break,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => panic!("{e}"),
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Sends `request`, closes the sending side, and reads what comes back until the server closes.
fn ask(address: SocketAddr, request: &[u8]) -> String {
    let mut stream = connect(address);
    // (A server that has answered and closed before the client is done is not a failure of the client: what it
    // answered is what the test looks at.)
    let _ = stream.write_all(request);
    let _ = stream.shutdown(std::net::Shutdown::Write);
    read_all(&mut stream)
}

fn lossy(request: &[u8]) -> String {
    let text = String::from_utf8_lossy(request);
    text.chars().take(300).collect()
}

/// Every request must get the answer, byte for byte, that the thread mode gives.
fn parity(make: &dyn Fn(Arc<AtomicUsize>) -> Router<Handler>, requests: &[Vec<u8>]) {
    let pipe_router = make(Arc::new(AtomicUsize::new(0)));
    let server = up(make(Arc::new(AtomicUsize::new(0))), config(LONG));
    for request in requests {
        // (An answer that breaks off is the same bytes too.)
        let (want, _) = exchange_to_its_end(&pipe_router, request);
        let got = ask(server.address, request);
        assert_eq!(got, want, "{}", lossy(request));
    }
}

fn bytes(texts: &[&str]) -> Vec<Vec<u8>> {
    texts.iter().map(|text| text.as_bytes().to_vec()).collect()
}

/// A panic in a handler or a producer is caught and answered; the message it prints is not wanted in the output.
fn quietly<T>(run: impl FnOnce() -> T) -> T {
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let result = run();
    std::panic::set_hook(hook);
    result
}

#[test]
fn a_request_gets_the_answer_of_the_thread_mode_for_every_kind_of_request_and_refusal() {
    let big = format!("POST /echo/x HTTP/1.1\r\nHost: a\r\nContent-Length: {}\r\n\r\n", MAX_BODY + 1);
    let long = format!("POST /echo/x HTTP/1.1\r\nHost: a\r\nX: {}\r\n\r\n", "y".repeat(20_000));
    let lookalike = "POST /echo/evil HTTP/1.1\r\nHost: a\r\nContent-Length: 0\r\n\r\n";
    let n = lookalike.len();
    let mut requests = bytes(&[
        // A routed request, with its params decoded and its body, and more bytes after it than it says.
        "POST /echo/a%20b HTTP/1.1\r\nHost: a\r\nConnection: close\r\nContent-Length: 5\r\n\r\nhelloEXTRA",
        // A head that is refused: no Host, two, an invalid one, a bad line, a long head, another coding, another version.
        "POST /echo/x HTTP/1.1\r\n\r\n",
        "POST /echo/x HTTP/1.1\r\nHost: a\r\nHost: a\r\n\r\n",
        "POST /echo/x HTTP/1.1\r\nHost: a@b\r\n\r\n",
        "POST /echo/x HTTP/1.1\r\nHost: a\r\nbad header\r\n\r\n",
        "POST /echo/x HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: gzip\r\n\r\n",
        "POST /echo/x HTTP/3.0\r\n\r\n",
        "POST /nope HTTP/1.1\r\nHost: a\r\n\r\n",
        "GET /echo/x HTTP/1.1\r\nHost: a\r\n\r\n",
        "POST /echo/x HTTP/1.1\r\nHost: a\r\nContent-Length: 9\r\n\r\nshort",
        "POST /echo/x HTTP/1.1\r\nHost: a\r\n",
        // Pipelined requests are answered in order.
        "POST /echo/a HTTP/1.1\r\nHost: a\r\nContent-Length: 1\r\n\r\n1GET /hi HTTP/1.1\r\nHost: a\r\n\r\nPOST /echo/c HTTP/1.1\r\nHost: a\r\nContent-Length: 1\r\n\r\n3",
        // HEAD is answered as GET without the body, and 204 and 304 have none.
        "HEAD /hi HTTP/1.1\r\nHost: a\r\n\r\nGET /nocontent HTTP/1.1\r\nHost: a\r\n\r\nGET /unchanged HTTP/1.1\r\nHost: a\r\n\r\nGET /hi HTTP/1.1\r\nHost: a\r\n\r\n",
        // HTTP/1.0 closes, even when it asks to stay.
        "GET /hi HTTP/1.0\r\n\r\nGET /hi HTTP/1.1\r\nHost: a\r\n\r\n",
        "GET /hi HTTP/1.0\r\nConnection: keep-alive\r\n\r\nGET /hi HTTP/1.1\r\nHost: a\r\n\r\n",
        // A body that the handler ignores is read in full, so it is never taken for the next request.
        "POST /ignore HTTP/1.1\r\nHost: a\r\nContent-Length: 35\r\n\r\nGET /echo/x HTTP/1.1\r\nHost: a\r\n\r\nPOST /echo/n HTTP/1.1\r\nHost: a\r\nContent-Length: 1\r\n\r\nz",
        // Refused, or answered without reading the body: the connection closes, and what follows is not answered.
        "GET /nope HTTP/1.1\r\nHost: a\r\n\r\nGET /hi HTTP/1.1\r\nHost: a\r\n\r\n",
        // A chunked body is decoded, with its extensions and trailers dropped, and a request inside it stays data.
        "POST /echo/c HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\n\r\n3;x=y\r\nhe\n\r\n5\r\nllo\r\n\r\n0\r\nX-T: 1\r\n\r\nGET /hi HTTP/1.1\r\nHost: a\r\n\r\n",
        "POST /echo/c HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nGET\r\n0\r\n\r\nPOST /echo/d HTTP/1.1\r\nHost: a\r\nContent-Length: 1\r\n\r\nz",
    ]);
    for line in ["Connection: close", "Connection: keep-alive, CLOSE", "connection:\tClose ,x", "Connection: x\r\nConnection: close", "Connection: closed", "Connection: x-close", "Connection: keep-alive", "Close: 1"] {
        requests.push(format!("GET /hi HTTP/1.1\r\nHost: a\r\n{line}\r\n\r\nGET /hi HTTP/1.1\r\nHost: a\r\n\r\n").into_bytes());
    }
    requests.push(long.into_bytes());
    requests.push(big.clone().into_bytes());
    requests.push(format!("{big}{lookalike}").into_bytes());
    for (head, _) in [
        (format!("POST /nope HTTP/1.1\r\nHost: a\r\nContent-Length: {n}\r\n\r\n"), "404"),
        (format!("GET /echo/x HTTP/1.1\r\nHost: a\r\nContent-Length: {n}\r\n\r\n"), "405"),
        ("POST /echo/x HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: gzip\r\n\r\n0\r\n\r\n".to_string(), "501"),
        ("POST /nope HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n".to_string(), "404"),
        ("POST /echo/x HTTP/1.1\r\nHost: a\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\n".to_string(), "400"),
        ("POST /echo/x HTTP/2.0\r\n\r\n".to_string(), "505"),
    ] {
        requests.push(format!("{head}{lookalike}").into_bytes());
    }
    // The last allowed request is answered with close, and the one after it is not.
    requests.push("GET /hi HTTP/1.1\r\nHost: a\r\n\r\n".repeat(MAX_REQUESTS + 1).into_bytes());
    // Chunked bodies that are refused or end early.
    let head = "POST /echo/x HTTP/1.1\r\nHost: a\r\n";
    let te = "Transfer-Encoding: chunked\r\n";
    let over = format!("{:x}", MAX_BODY + 1);
    let trailers = "T: 1\r\n".repeat(40);
    let next = "GET /hi HTTP/1.1\r\nHost: a\r\n\r\n";
    for body in [
        "zz\r\n0\r\n\r\n".to_string(),
        "5\nhello\r\n0\r\n\r\n".to_string(),
        "5\r\nhelloX\r\n0\r\n\r\n".to_string(),
        "0\r\nbad trailer\r\n\r\n".to_string(),
        format!("{over}\r\n"),
        "ffffffffffffffffffff\r\n".to_string(),
        format!("0\r\n{trailers}\r\n"),
        format!("{}\r\n", "0".repeat(2000)),
        String::new(),
        "5\r\nhel".to_string(),
        "5\r\nhello\r\n0\r\n\r".to_string(),
    ] {
        requests.push(format!("{head}{te}\r\n{body}{next}").into_bytes());
    }
    requests.push(format!("{head}{te}Content-Length: 5\r\n\r\n5\r\nhello\r\n0\r\n\r\n{next}").into_bytes());
    requests.push(format!("{head}Transfer-Encoding: chunked, chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n{next}").into_bytes());
    // Exactly the limit is taken, in two chunks.
    let half = MAX_BODY / 2;
    let body = "x".repeat(half);
    requests.push(format!("POST /echo/c HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\n\r\n{half:x}\r\n{body}\r\n{half:x}\r\n{body}\r\n0\r\n\r\n").into_bytes());
    parity(&router, &requests);
}

#[test]
fn a_streamed_response_gets_the_answer_of_the_thread_mode() {
    let requests = bytes(&[
        "GET /pieces HTTP/1.1\r\nHost: a\r\n\r\nGET /pieces HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n",
        "GET /pieces HTTP/1.0\r\n\r\nGET /pieces HTTP/1.1\r\nHost: a\r\n\r\n",
        "GET /cut HTTP/1.0\r\n\r\n",
        "GET /to-close HTTP/1.1\r\nHost: a\r\n\r\nGET /pieces HTTP/1.1\r\nHost: a\r\n\r\n",
        "HEAD /to-close HTTP/1.1\r\nHost: a\r\n\r\nGET /pieces HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n",
        "HEAD /pieces HTTP/1.1\r\nHost: a\r\n\r\nGET /nocontent HTTP/1.1\r\nHost: a\r\n\r\nGET /unchanged HTTP/1.1\r\nHost: a\r\n\r\n",
        "GET /cut HTTP/1.1\r\nHost: a\r\n\r\nGET /hi HTTP/1.1\r\nHost: a\r\n\r\n",
        "GET /boom HTTP/1.1\r\nHost: a\r\n\r\nGET /hi HTTP/1.1\r\nHost: a\r\n\r\n",
        "GET /cut-first HTTP/1.1\r\nHost: a\r\n\r\nGET /pieces HTTP/1.1\r\nHost: a\r\n\r\n",
        "GET /cut-first HTTP/1.0\r\nHost: a\r\n\r\nGET /pieces HTTP/1.1\r\nHost: a\r\n\r\n",
        "GET /boom-first HTTP/1.1\r\nHost: a\r\n\r\nGET /pieces HTTP/1.1\r\nHost: a\r\n\r\n",
        "GET /empty HTTP/1.1\r\nHost: a\r\n\r\n",
    ]);
    quietly(|| parity(&streams, &requests));
    let requests = bytes(&[
        "GET /five HTTP/1.1\r\nHost: a\r\n\r\nGET /hi HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n",
        "GET /five HTTP/1.0\r\n\r\n",
        "GET /short HTTP/1.1\r\nHost: a\r\n\r\nGET /hi HTTP/1.1\r\nHost: a\r\n\r\n",
        "GET /long HTTP/1.1\r\nHost: a\r\n\r\nGET /hi HTTP/1.1\r\nHost: a\r\n\r\n",
    ]);
    parity(&|_| sized(), &requests);
}

#[test]
fn a_status_under_200_that_hands_nothing_over_is_answered_501() {
    let pulled = Arc::new(AtomicUsize::new(0));
    let server = up(interim(Arc::clone(&pulled)), config(LONG));
    for (request, want) in interim_exchanges() {
        assert_eq!(ask(server.address, request.as_bytes()), want, "{request}");
    }
    assert_eq!(pulled.load(Ordering::SeqCst), 0, "no piece is read");
    asks_for_an_interim_status_then_hi(server.address);
}

/// No panic is involved, so this test runs the same under rustc and Rattle.
#[test]
fn a_head_request_gets_no_body_after_a_body_error() {
    // A malformed or short body: the thread mode answers a HEAD with its head only (it still knows the method),
    // and this mode must send the same bytes.
    let requests = bytes(&[
        "HEAD /hi HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n0\r\n\r\n",
        "HEAD /hi HTTP/1.1\r\nHost: a\r\nContent-Length: 5\r\n\r\nab",
    ]);
    parity(&router, &requests);
}

#[test]
fn a_head_request_gets_no_body_after_a_panicking_handler() {
    // The thread mode catches the panic and answers a HEAD with its head only; this mode must send the same bytes.
    quietly(|| parity(&router, &bytes(&["HEAD /panic HTTP/1.1\r\nHost: a\r\n\r\n"])));
}

#[test]
fn a_panicking_handler_gets_500_and_the_server_keeps_serving() {
    let calls = Arc::new(AtomicUsize::new(0));
    let server = up(router(Arc::clone(&calls)), config(LONG));
    // (The panic's message is not printed: the hook of the test run is the one that the other tests also use.)
    let out = quietly(|| ask(server.address, b"GET /panic HTTP/1.1\r\nHost: a\r\n\r\nGET /hi HTTP/1.1\r\nHost: a\r\n\r\n"));
    assert_eq!((answers(&out), status(&out)), (1, "500"), "{out}");
    assert!(out.contains("Connection: close\r\n"), "{out}");
    let out = ask(server.address, b"POST /echo/z HTTP/1.1\r\nHost: a\r\nConnection: close\r\nContent-Length: 2\r\n\r\nhi");
    assert!(out.ends_with("z hi"), "{out}");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn refused_requests_never_reach_a_handler() {
    let calls = Arc::new(AtomicUsize::new(0));
    let server = up(router(Arc::clone(&calls)), config(LONG));
    let big = format!("POST /echo/x HTTP/1.1\r\nHost: a\r\nContent-Length: {}\r\n\r\n", MAX_BODY + 1);
    let long = format!("POST /echo/x HTTP/1.1\r\nHost: a\r\nX: {}\r\n\r\n", "y".repeat(20_000));
    let cases: [(&[u8], &str); 12] = [
        (b"POST /echo/x HTTP/1.1\r\n\r\n", "400"),
        (b"POST /echo/x HTTP/1.1\r\nHost: a\r\nHost: a\r\n\r\n", "400"),
        (b"POST /echo/x HTTP/1.1\r\nHost: a@b\r\n\r\n", "400"),
        (b"POST /echo/x HTTP/1.1\r\nHost: a\r\nbad header\r\n\r\n", "400"),
        (long.as_bytes(), "431"),
        (b"POST /echo/x HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: gzip\r\n\r\n", "501"),
        (b"POST /echo/x HTTP/3.0\r\n\r\n", "505"),
        (big.as_bytes(), "413"),
        (b"POST /nope HTTP/1.1\r\nHost: a\r\n\r\n", "404"),
        (b"GET /echo/x HTTP/1.1\r\nHost: a\r\n\r\n", "405"),
        (b"POST /echo/x HTTP/1.1\r\nHost: a\r\nContent-Length: 9\r\n\r\nshort", "400"),
        (b"POST /echo/x HTTP/1.1\r\nHost: a\r\n", "400"),
    ];
    for (request, want) in cases {
        let out = ask(server.address, request);
        assert_eq!(status(&out), want, "{}", lossy(request));
    }
    assert!(ask(server.address, b"GET /echo/x HTTP/1.1\r\nHost: a\r\n\r\n").contains("Allow: POST\r\n"));
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[test]
fn the_preface_of_http2_is_refused_with_400_and_closed_and_no_handler_runs() {
    // `serve` speaks HTTP/2 with prior knowledge on its port; this mode is HTTP/1.1 only and says so.
    let calls = Arc::new(AtomicUsize::new(0));
    let server = up(router(Arc::clone(&calls)), config(LONG));
    let out = ask(server.address, b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n");
    assert_eq!(status(&out), "400", "{out}");
    assert!(out.contains("Connection: close\r\n"), "{out}");
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    // The server goes on serving.
    assert_eq!(status(&ask(server.address, b"GET /echo/x HTTP/1.1\r\nHost: a\r\n\r\n")), "405");
}

#[test]
fn a_handler_sees_the_clients_address() {
    let (seen, seen_rx) = channel();
    let seen = Mutex::new(seen);
    let router = Router::new().route("GET", "/who", Box::new(move |call: &Call| {
        seen.lock().unwrap().send(call.peer).unwrap();
        Response::text(200, "ok")
    }) as Handler);
    let server = up(router, config(LONG));
    let mut stream = connect(server.address);
    stream.write_all(b"GET /who HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n").unwrap();
    assert_eq!(read_all(&mut stream).lines().next(), Some("HTTP/1.1 200 OK"));
    assert_eq!(seen_rx.recv().unwrap(), Some(stream.local_addr().unwrap()));
}

#[test]
fn a_connection_is_kept_for_many_requests_one_after_the_other_and_closed_after_the_last() {
    let server = up(router(Arc::new(AtomicUsize::new(0))), config(LONG));
    let mut stream = connect(server.address);
    for i in 1..=MAX_REQUESTS {
        stream.write_all(b"GET /hi HTTP/1.1\r\nHost: a\r\n\r\n").unwrap();
        let out = read_answer(&mut stream);
        assert_eq!(status(&out), "200", "{i}: {out}");
        assert_eq!(out.contains("Connection: close"), i == MAX_REQUESTS, "{i}: {out}");
    }
    assert_eq!(read_all(&mut stream), "", "the connection is closed after the last allowed request");
}

#[test]
fn past_the_connection_limit_a_new_connection_gets_503_and_a_place_that_is_freed_is_used_again() {
    let server = up(router(Arc::new(AtomicUsize::new(0))), AsyncConfig { max_connections: 3, ..config(LONG) });
    // Three connections that have been served and are kept.
    let mut held: Vec<TcpStream> = (0..3)
        .map(|_| {
            let mut stream = connect(server.address);
            stream.write_all(b"GET /hi HTTP/1.1\r\nHost: a\r\n\r\n").unwrap();
            assert_eq!(status(&read_answer(&mut stream)), "200");
            stream
        })
        .collect();
    let mut extra = connect(server.address);
    extra.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let out = read_all(&mut extra);
    assert_eq!(status(&out), "503", "{out}");
    assert!(out.contains("Connection: close"), "{out}");
    // One goes; the server notices, and the next connection is served.
    drop(held.pop());
    let limit = Instant::now() + Duration::from_secs(10);
    loop {
        let out = ask(server.address, b"GET /hi HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n");
        if status(&out) == "200" {
            break;
        }
        assert!(Instant::now() < limit, "the freed place was never given again: {out}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_quiet_connection_is_closed_after_the_timeout_and_blocks_no_one() {
    let server = up(router(Arc::new(AtomicUsize::new(0))), config(SHORT));
    let mut idle = connect(server.address);
    idle.write_all(b"GET /hi HTTP/1.1\r\nHost: a\r\n\r\n").unwrap();
    read_answer(&mut idle);
    let began = Instant::now();
    let out = ask(server.address, b"GET /hi HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n");
    assert_eq!(status(&out), "200");
    assert!(began.elapsed() < SHORT / 2, "{:?}", began.elapsed());
    // Silence, then the end of the connection with nothing written: no 400 for an idle line.
    idle.set_read_timeout(Some(SHORT * 8)).unwrap();
    assert_eq!(read_all(&mut idle), "");
    assert!(began.elapsed() >= SHORT - Duration::from_millis(100), "{:?}", began.elapsed());
    // A connection that never sent anything is closed the same way.
    let mut silent = connect(server.address);
    silent.set_read_timeout(Some(SHORT * 8)).unwrap();
    assert_eq!(read_all(&mut silent), "");
}

/// Sends `pieces` with `gap` between them and returns what the server says before it closes, and how long it took.
fn trickle(address: SocketAddr, pieces: &[&[u8]], gap: Duration) -> (String, Duration) {
    let mut stream = connect(address);
    stream.set_read_timeout(Some(SHORT * 8)).unwrap();
    let began = Instant::now();
    for piece in pieces {
        if stream.write_all(piece).is_err() {
            break;
        }
        std::thread::sleep(gap);
    }
    let out = read_all(&mut stream);
    (out, began.elapsed())
}

#[test]
fn a_client_that_trickles_its_head_its_body_or_a_chunked_body_is_cut_at_the_timeout() {
    let calls = Arc::new(AtomicUsize::new(0));
    let server = up(router(Arc::clone(&calls)), config(SHORT));
    let gap = SHORT / 8;
    let head: &[&[u8]] = &[b"G", b"E", b"T", b" ", b"/", b"h", b"i", b" ", b"H", b"T", b"T", b"P", b"/", b"1", b".", b"1", b"\r", b"\n", b"H", b"o", b"s", b"t", b":", b" ", b"a", b"\r", b"\n", b"\r", b"\n"];
    let body: &[&[u8]] = &[b"POST /echo/x HTTP/1.1\r\nHost: a\r\nContent-Length: 40\r\n\r\n", b"1234", b"1234", b"1234", b"1234", b"1234", b"1234", b"1234", b"1234", b"1234", b"1234"];
    let chunked: &[&[u8]] = &[b"POST /echo/x HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\n\r\n", b"1\r\na\r\n", b"1\r\na\r\n", b"1\r\na\r\n", b"1\r\na\r\n", b"1\r\na\r\n", b"1\r\na\r\n", b"1\r\na\r\n", b"1\r\na\r\n", b"1\r\na\r\n", b"1\r\na\r\n", b"0\r\n\r\n"];
    for (name, pieces) in [("head", head), ("body", body), ("chunked body", chunked)] {
        let (out, took) = trickle(server.address, pieces, gap);
        assert_eq!(out, "", "{name}: nothing was answered");
        assert!(took < SHORT * 4, "{name}: {took:?}");
    }
    assert_eq!(calls.load(Ordering::SeqCst), 0, "no handler ran");
    // The same client, quick enough to be within the timeout, is served.
    let (out, _) = trickle(server.address, &[b"GET /hi HTTP/1.1\r\n", b"Host: a\r\nConnection: close\r\n", b"\r\n"], gap);
    assert_eq!(status(&out), "200", "{out}");
}

// Not on Windows: its socket takes a large write into buffers of its own, however slowly the other end reads, so
// a response of any size that a test can hold is written in full at once and there is nothing for a deadline to cut.
#[cfg(not(windows))]
#[test]
fn a_client_that_takes_a_response_too_slowly_is_cut_at_the_timeout() {
    let size = 96 << 20;
    let router = Router::new()
        .route("GET", "/big", Box::new(move |_: &Call| Response::text(200, &"x".repeat(size))) as Handler)
        .route("GET", "/stream", Box::new(move |_: &Call| {
            let mut left = 96;
            Response::streaming(200, std::iter::from_fn(move || {
                left -= 1;
                (left >= 0).then(|| Ok(vec![b'x'; 1 << 20]))
            }))
        }) as Handler);
    let server = up(router, config(SHORT));
    for path in ["big", "stream"] {
        let mut stream = connect(server.address);
        stream.write_all(format!("GET /{path} HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n").as_bytes()).unwrap();
        // The client reads nothing for three timeouts; the socket's buffers take some of the answer, never all of it.
        std::thread::sleep(SHORT * 3);
        let mut taken = 0;
        let mut chunk = vec![0u8; 1 << 16];
        loop {
            match stream.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => taken += n,
                Err(_) => break,
            }
        }
        assert!(taken > 0 && taken < size, "{path}: {taken} of {size} bytes");
    }
}

#[test]
fn a_slow_reader_does_not_hold_the_event_loop() {
    // One loop and one worker: a reader that takes nothing must not keep another connection from being served.
    let router = router(Arc::new(AtomicUsize::new(0)))
        .route("GET", "/big", Box::new(|_: &Call| Response::text(200, &"x".repeat(64 << 20))) as Handler);
    let server = up(router, AsyncConfig { loops: 1, workers: 1, ..config(LONG) });
    let mut slow = connect(server.address);
    slow.write_all(b"GET /big HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let began = Instant::now();
    let out = ask(server.address, b"GET /hi HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n");
    assert_eq!(status(&out), "200");
    assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
}

/// Reads what the server sends until it holds `needle`, within a few seconds, and returns all of it.
fn read_until(stream: &mut TcpStream, needle: &str) -> String {
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut out = Vec::new();
    let mut chunk = [0u8; 256];
    while !String::from_utf8_lossy(&out).contains(needle) {
        let n = stream.read(&mut chunk).unwrap();
        assert!(n > 0, "the connection ended: {}", String::from_utf8_lossy(&out));
        out.extend_from_slice(&chunk[..n]);
    }
    String::from_utf8(out).unwrap()
}

#[test]
fn expect_100_continue_gets_100_before_the_body_unless_the_final_answer_comes_at_once() {
    let calls = Arc::new(AtomicUsize::new(0));
    let server = up(router(Arc::clone(&calls)), config(LONG));
    // The client waits for the 100, then sends the body.
    let mut stream = connect(server.address);
    stream.write_all(b"POST /echo/c HTTP/1.1\r\nHost: a\r\nContent-Length: 5\r\nExpect: 100-continue\r\nConnection: close\r\n\r\n").unwrap();
    assert_eq!(read_until(&mut stream, "\r\n\r\n"), "HTTP/1.1 100 Continue\r\n\r\n");
    stream.write_all(b"hello").unwrap();
    let out = read_all(&mut stream);
    assert!(out.starts_with("HTTP/1.1 200 OK") && out.ends_with("c hello"), "{out}");
    // A chunked body is the same.
    let mut stream = connect(server.address);
    stream.write_all(b"POST /echo/c HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\nExpect: 100-continue\r\nConnection: close\r\n\r\n").unwrap();
    assert_eq!(read_until(&mut stream, "\r\n\r\n"), "HTTP/1.1 100 Continue\r\n\r\n");
    stream.write_all(b"2\r\nhi\r\n0\r\n\r\n").unwrap();
    assert!(read_all(&mut stream).ends_with("c hi"));
    // Answered at once with its final status: no 100.
    for (request, want) in [
        ("POST /nope HTTP/1.1\r\nHost: a\r\nContent-Length: 5\r\nExpect: 100-continue\r\n\r\n".to_string(), "404"),
        ("GET /echo/x HTTP/1.1\r\nHost: a\r\nContent-Length: 5\r\nExpect: 100-continue\r\n\r\n".to_string(), "405"),
        (format!("POST /echo/x HTTP/1.1\r\nHost: a\r\nContent-Length: {}\r\nExpect: 100-continue\r\n\r\n", MAX_BODY + 1), "413"),
    ] {
        let mut stream = connect(server.address);
        stream.write_all(request.as_bytes()).unwrap();
        let out = read_all(&mut stream);
        assert_eq!(status(&out), want, "{out}");
        assert!(!out.contains("100 Continue"), "{out}");
    }
    // Some of the body has come already: no 100 either.
    let out = ask(server.address, b"POST /echo/c HTTP/1.1\r\nHost: a\r\nContent-Length: 5\r\nExpect: 100-continue\r\nConnection: close\r\n\r\nhello");
    assert!(out.starts_with("HTTP/1.1 200 OK") && !out.contains("100 Continue"), "{out}");
    assert_eq!(calls.load(Ordering::SeqCst), 3);
}

/// A route at `GET /up` that switches to a protocol that echoes each byte it reads, upper-cased, until the peer
/// closes; `GET /boom` switches and panics.
fn switching() -> Router<Handler> {
    let up = |_: &Call| {
        Response::new(101).header("Upgrade", "upper").unwrap().switching(|mut socket, early| {
            let _ = socket.write_all(&early.to_ascii_uppercase());
            let mut byte = [0u8; 1];
            while let Ok(1) = socket.read(&mut byte) {
                if socket.write_all(&byte.to_ascii_uppercase()).is_err() {
                    return;
                }
            }
        })
    };
    let boom = |_: &Call| Response::new(101).switching(|_, _| panic!("takeover bug"));
    Router::new()
        .route("GET", "/up", Box::new(up) as Handler)
        .route("GET", "/boom", Box::new(boom) as Handler)
        .route("GET", "/hi", Box::new(|_: &Call| Response::text(200, "hi")) as Handler)
}

fn read_head(stream: &mut TcpStream) -> String {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0u8];
        stream.read_exact(&mut byte).unwrap();
        head.push(byte[0]);
    }
    String::from_utf8(head).unwrap()
}

#[test]
fn a_101_hands_the_socket_over_and_a_switch_that_cannot_be_served_is_refused() {
    let server = up(switching(), config(LONG));
    let mut stream = connect(server.address);
    stream.write_all(b"GET /up HTTP/1.1\r\nHost: h\r\n\r\nearly ").unwrap();
    assert_eq!(read_head(&mut stream), "HTTP/1.1 101 \r\nUpgrade: upper\r\n\r\n");
    let mut early = [0u8; 6];
    stream.read_exact(&mut early).unwrap();
    assert_eq!(&early, b"EARLY ");
    stream.write_all(b"later").unwrap();
    let mut later = [0u8; 5];
    stream.read_exact(&mut later).unwrap();
    assert_eq!(&later, b"LATER");
    // A takeover that panics ends its own connection; the server serves on.
    let mut boom = connect(server.address);
    boom.write_all(b"GET /boom HTTP/1.1\r\nHost: h\r\n\r\n").unwrap();
    assert!(read_head(&mut boom).starts_with("HTTP/1.1 101 "));
    assert_eq!(boom.read(&mut [0u8; 1]).unwrap_or(0), 0, "closed after the panic");
    let out = ask(server.address, b"GET /hi HTTP/1.1\r\nHost: h\r\nConnection: close\r\n\r\n");
    assert!(out.starts_with("HTTP/1.1 200 "), "{out}");
    // A connection that is closing anyway, or a HEAD, cannot be switched.
    for request in ["GET /up HTTP/1.1\r\nHost: h\r\nConnection: close\r\n\r\n", "HEAD /up HTTP/1.1\r\nHost: h\r\n\r\n", "GET /up HTTP/1.0\r\n\r\n"] {
        let out = ask(server.address, request.as_bytes());
        assert_eq!(status(&out), "503", "{request}: {out}");
        assert!(out.contains("Connection: close"), "{out}");
        // A refused switch still answers a HEAD with no body.
        assert!(!request.starts_with("HEAD") || out.ends_with("\r\n\r\n"), "a HEAD gets no body: {out}");
    }
}

#[test]
fn switched_connections_have_their_own_limit_and_do_not_count_in_the_connection_limit() {
    // Hundreds of files, and a stop that may never end when the server is wrong: in a process of its own, so that
    // nothing is left over for the tests beside it.
    wide("tests::asynch::switched_connections_have_their_own_limit_and_do_not_count_in_the_connection_limit", || {
        let server = up(switching(), AsyncConfig { max_connections: 2, ..config(LONG) });
        let mut switched = Vec::new();
        for _ in 0..MAX_UPGRADED {
            let mut stream = connect(server.address);
            stream.write_all(b"GET /up HTTP/1.1\r\nHost: h\r\n\r\n").unwrap();
            assert!(read_head(&mut stream).starts_with("HTTP/1.1 101 "));
            switched.push(stream);
        }
        // MAX_UPGRADED of them are open, with a limit of 2 for requests: a request is still served.
        let out = ask(server.address, b"GET /hi HTTP/1.1\r\nHost: h\r\nConnection: close\r\n\r\n");
        assert_eq!(status(&out), "200", "{out}");
        // One more is refused.
        let out = ask(server.address, b"GET /up HTTP/1.1\r\nHost: h\r\n\r\n");
        assert_eq!(status(&out), "503", "{out}");
        assert!(out.contains("too many switched connections"), "{out}");
        // A stop cuts them at its deadline, like any other.
        let (report, result) = server.finish(Duration::from_millis(500));
        result.unwrap();
        assert_eq!(report.cut_off, MAX_UPGRADED);
        for stream in &mut switched {
            stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            assert_eq!(stream.read(&mut [0u8; 1]).unwrap(), 0, "it was cut");
        }
    });
}

/// `GET /slow` says it began (on `began`), then waits for `release`.
fn slow_router() -> (Router<Handler>, Receiver<()>, Sender<()>) {
    let (began_tx, began) = channel();
    let (release, release_rx) = channel();
    let (began_tx, release_rx) = (Mutex::new(began_tx), Mutex::new(release_rx));
    let router = router(Arc::new(AtomicUsize::new(0))).route("GET", "/slow", Box::new(move |_: &Call| {
        began_tx.lock().unwrap().send(()).unwrap();
        let _ = release_rx.lock().unwrap().recv();
        Response::text(200, "slow")
    }) as Handler);
    (router, began, release)
}

fn stop_in_thread(stopper: &Stopper, deadline: Duration) -> JoinHandle<Report> {
    let stopper = stopper.clone();
    std::thread::spawn(move || stopper.stop(deadline))
}

/// Waits until a `stop` has begun, however long its thread takes to run.
fn begun(stopper: &Stopper) {
    let limit = Instant::now() + LONG;
    while !stopper.is_stopping() {
        assert!(Instant::now() < limit, "stop never began");
        std::thread::yield_now();
    }
}

/// What a client of a stopped server may see: a refused connection, or one that answers 503 or closes, but never
/// one that hangs.
fn refused_not_hanging(address: SocketAddr) {
    match TcpStream::connect_timeout(&address, LONG) {
        Err(_) => {}
        Ok(mut stream) => {
            // (macOS says `InvalidInput` for a connection that is over. One can come about after the listener was
            // closed: a process that another test starts at that moment may have inherited it.)
            if let Err(e) = stream.set_read_timeout(Some(LONG)) {
                assert_eq!(e.kind(), ErrorKind::InvalidInput, "{e}");
                return;
            }
            let _ = stream.write_all(b"GET /hi HTTP/1.1\r\nHost: a\r\n\r\n");
            let mut out = Vec::new();
            match stream.read_to_end(&mut out) {
                Ok(_) => assert!(out.is_empty() || out.starts_with(b"HTTP/1.1 503"), "{}", String::from_utf8_lossy(&out)),
                Err(e) => assert!(!matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock), "the connection was left hanging"),
            }
        }
    }
}

#[test]
fn an_idle_server_stops_and_refuses_what_comes_after() {
    let server = up(router(Arc::new(AtomicUsize::new(0))), config(LONG));
    let address = server.address;
    assert!(!server.stopper.is_stopping());
    let stopper = server.stopper.clone();
    let (report, result) = server.finish(LONG);
    result.unwrap();
    assert_eq!(report.cut_off, 0);
    assert!(stopper.is_stopping());
    refused_not_hanging(address);
    // Again, from another handle: harmless, and nothing is left to cut off.
    assert_eq!(stopper.stop(LONG).cut_off, 0);
}

/// The loops wait on one listener, so one connection wakes both, and the one that comes too late must go back to
/// waiting. With a handle for each loop it did not on Windows: now and then its accept never returned, and the stop
/// waited for it (issue #1632). No other system shows that, so there this test says only that the rounds work.
#[test]
fn many_rounds_of_one_connection_leave_no_loop_behind() {
    for round in 0..100 {
        let server = up(router(Arc::new(AtomicUsize::new(0))), config(LONG));
        let mut client = connect(server.address);
        client.write_all(b"GET /hi HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n").unwrap();
        assert_eq!(status(&read_answer(&mut client)), "200", "round {round}");
        drop(client);
        let (report, served) = server.finish(READ);
        assert_eq!(report, Report { cut_off: 0, woken: true }, "round {round}");
        served.unwrap();
    }
}

/// The accept tasks are woken, so `stop` need not connect to the listener as it does for `serve`: where it would,
/// another listener stands here, and nobody comes.
#[test]
fn a_stop_wakes_the_loops_without_a_connection() {
    let nobody_comes = own_listener();
    let mut server = Server::new(own_listener()).unwrap();
    Arc::get_mut(&mut server.shared).unwrap().wake = vec![nobody_comes.local_addr().unwrap()];
    let address = server.listener.local_addr().unwrap();
    let stopper = server.stopper();
    let serving = std::thread::spawn(move || server.serve_async(router(Arc::new(AtomicUsize::new(0))), config(LONG)));
    let mut client = connect(address);
    client.write_all(b"GET /hi HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n").unwrap();
    assert_eq!(status(&read_answer(&mut client)), "200", "the loops run");
    assert_eq!(stopper.stop(LONG), Report { cut_off: 0, woken: true });
    serving.join().unwrap().unwrap();
    nobody_comes.set_nonblocking(true).unwrap();
    assert_eq!(nobody_comes.accept().unwrap_err().kind(), ErrorKind::WouldBlock, "the stop connected");
}

#[test]
fn a_stop_with_no_deadline_at_all_waits_and_does_not_overflow() {
    let server = up(router(Arc::new(AtomicUsize::new(0))), config(LONG));
    let (report, result) = server.finish(Duration::MAX);
    result.unwrap();
    assert_eq!(report.cut_off, 0);
}

#[test]
fn a_stop_before_serve_began_ends_serve_at_once() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let server = Server::new(listener).unwrap();
    let stopper = server.stopper();
    let stopped = stop_in_thread(&stopper, LONG);
    begun(&stopper);
    let (done, served) = channel();
    std::thread::spawn(move || {
        let _ = done.send(server.serve_async(router(Arc::new(AtomicUsize::new(0))), config(LONG)));
    });
    served.recv_timeout(READ).expect("serve_async did not return").unwrap();
    assert_eq!(stopped.join().unwrap().cut_off, 0);
}

#[test]
fn an_idle_kept_connection_is_closed_at_once_not_after_the_timeout() {
    let server = up(router(Arc::new(AtomicUsize::new(0))), config(LONG));
    let mut idle = connect(server.address);
    idle.write_all(b"GET /hi HTTP/1.1\r\nHost: a\r\n\r\n").unwrap();
    let first = read_answer(&mut idle);
    assert!(!first.contains("Connection: close"), "{first}");
    let began = Instant::now();
    let (report, result) = server.finish(Duration::from_secs(5));
    result.unwrap();
    assert_eq!(report.cut_off, 0);
    assert!(began.elapsed() < Duration::from_secs(3), "{:?}", began.elapsed());
    assert_eq!(read_all(&mut idle), "", "no answer is owed to an idle line");
}

#[test]
fn a_request_in_flight_is_finished_and_closed_and_pipelined_ones_are_not_started() {
    let (router, began, release) = slow_router();
    let server = up(router, config(LONG));
    let mut client = connect(server.address);
    client.write_all(b"GET /slow HTTP/1.1\r\nHost: a\r\n\r\nGET /hi HTTP/1.1\r\nHost: a\r\n\r\n").unwrap();
    began.recv().unwrap();
    let stopped = stop_in_thread(&server.stopper, LONG);
    begun(&server.stopper);
    release.send(()).unwrap();
    let out = read_all(&mut client);
    assert_eq!((answers(&out), status(&out)), (1, "200"), "{out}");
    assert!(out.contains("Connection: close\r\n") && out.ends_with("slow"), "{out}");
    assert_eq!(stopped.join().unwrap().cut_off, 0);
}

#[test]
fn what_never_ends_is_cut_off_at_the_deadline_and_counted() {
    let (router, began, _release) = slow_router();
    let server = up(router, config(LONG));
    let mut client = connect(server.address);
    client.write_all(b"GET /slow HTTP/1.1\r\nHost: a\r\n\r\n").unwrap();
    client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    began.recv().unwrap();
    // A connection that is waiting for a request too: it is closed at once, not cut off.
    let mut idle = connect(server.address);
    idle.write_all(b"GET /hi HTTP/1.1\r\nHost: a\r\n\r\n").unwrap();
    read_answer(&mut idle);
    let asked = Instant::now();
    let (report, result) = server.finish(Duration::from_millis(400));
    result.unwrap();
    assert_eq!(report.cut_off, 1, "{report:?}");
    assert!(asked.elapsed() >= Duration::from_millis(400) && asked.elapsed() < Duration::from_secs(10), "{:?}", asked.elapsed());
    assert_eq!(read_all(&mut client), "", "no answer is owed to a request that was cut off");
}

#[test]
fn a_stop_ends_every_waiting_connection_whatever_their_number() {
    // As above: 300 clients and 300 server ends, in a process of their own.
    wide("tests::asynch::a_stop_ends_every_waiting_connection_whatever_their_number", || {
        let server = up(router(Arc::new(AtomicUsize::new(0))), config(LONG));
        let mut idle: Vec<TcpStream> = (0..300)
            .map(|_| {
                let mut stream = connect(server.address);
                stream.write_all(b"GET /hi HTTP/1.1\r\nHost: a\r\n\r\n").unwrap();
                read_answer(&mut stream);
                stream
            })
            .collect();
        let (report, result) = server.finish(Duration::from_secs(5));
        result.unwrap();
        assert_eq!(report.cut_off, 0);
        for stream in &mut idle {
            assert_eq!(read_all(stream), "");
        }
    });
}

#[test]
fn an_accept_that_fails_is_tried_again_and_the_next_connection_is_served() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = Server::new(listener).unwrap();
    let stopper = server.stopper();
    // The next five accepts fail as if no descriptor were left, five that may fail in a row.
    stopper.0.fail_accepts.store(5, Ordering::SeqCst);
    let patience = crate::Patience { wait: Duration::from_millis(5), failures: 5 };
    let served = std::thread::spawn(move || server.serve_async_with(router(Arc::new(AtomicUsize::new(0))), AsyncConfig { loops: 1, ..config(LONG) }, patience));
    let out = ask(address, b"GET /hi HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n");
    assert_eq!(status(&out), "200", "{out}");
    assert_eq!(stopper.0.fail_accepts.load(Ordering::SeqCst), 0);
    stopper.stop(LONG);
    served.join().unwrap().unwrap();
}

#[test]
fn accepts_that_keep_failing_end_the_server_with_the_last_error_after_the_patience() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let server = Server::new(listener).unwrap();
    let stopper = server.stopper();
    stopper.0.fail_accepts.store(1_000, Ordering::SeqCst);
    let patience = crate::Patience { wait: Duration::ZERO, failures: 3 };
    let ended = server.serve_async_with(router(Arc::new(AtomicUsize::new(0))), AsyncConfig { loops: 1, ..config(LONG) }, patience);
    assert_eq!(ended.unwrap_err().to_string(), "no file descriptors left");
    // three may fail, the fourth ends it
    assert_eq!(stopper.0.fail_accepts.load(Ordering::SeqCst), 1_000 - 4);
}

#[test]
fn a_configuration_that_cannot_run_is_refused() {
    for config in [
        AsyncConfig { loops: 0, ..config(LONG) },
        AsyncConfig { workers: 0, ..config(LONG) },
        AsyncConfig { max_connections: 0, ..config(LONG) },
        AsyncConfig { timeout: Duration::ZERO, ..config(LONG) },
    ] {
        let server = Server::new(TcpListener::bind("127.0.0.1:0").unwrap()).unwrap();
        // (A server that started instead of refusing would never return: the test says so, and does not wait for it.)
        let (result, refused) = channel();
        std::thread::spawn(move || {
            let _ = result.send(server.serve_async(router(Arc::new(AtomicUsize::new(0))), config));
        });
        let error = refused.recv_timeout(Duration::from_secs(5)).expect("it started instead of refusing").unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
    }
}

#[test]
fn the_defaults_are_a_few_threads_and_ten_thousand_connections() {
    let config = AsyncConfig::default();
    assert_eq!((config.loops, config.workers, config.max_connections), (2, 8, 10_000));
    assert_eq!((config.timeout, config.name.as_str()), (crate::TIMEOUT, "server"));
    assert_eq!(crate::MAX_ASYNC_CONNECTIONS, 10_000);
    // `serve_async` with no configuration is there for a program that needs nothing else.
    let _: fn(TcpListener, Router<Handler>) -> io::Result<()> = crate::serve_async;
}

#[test]
fn a_handler_that_waits_holds_a_worker_not_the_event_loop() {
    // One worker, and it is in a handler that waits: everything that needs no handler is still answered at once.
    let (router, began, release) = slow_router();
    let server = up(router, AsyncConfig { loops: 1, workers: 1, ..config(LONG) });
    let mut slow = connect(server.address);
    slow.write_all(b"GET /slow HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n").unwrap();
    began.recv().unwrap();
    let asked = Instant::now();
    let out = ask(server.address, b"GET /nope HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n");
    assert_eq!(status(&out), "404", "{out}");
    let out = ask(server.address, b"POST /echo/x HTTP/1.1\r\n\r\n");
    assert_eq!(status(&out), "400", "{out}");
    assert!(asked.elapsed() < Duration::from_secs(5), "{:?}", asked.elapsed());
    // A request that needs the worker waits for it, and is answered when the handler before it is done.
    let mut queued = connect(server.address);
    queued.write_all(b"GET /hi HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n").unwrap();
    std::thread::sleep(Duration::from_millis(200));
    queued.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
    assert!(queued.read(&mut [0u8; 1]).is_err(), "answered before a worker was free");
    release.send(()).unwrap();
    queued.set_read_timeout(Some(LONG)).unwrap();
    assert_eq!(status(&read_all(&mut queued)), "200");
    assert!(read_all(&mut slow).ends_with("slow"));
}

#[test]
fn as_many_handlers_run_at_once_as_there_are_workers_and_no_more() {
    let (now, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (inside, peak) = (Arc::clone(&now), Arc::clone(&most));
    let router = Router::new().route("GET", "/work", Box::new(move |_: &Call| {
        let here = inside.fetch_add(1, Ordering::SeqCst) + 1;
        peak.fetch_max(here, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(60));
        inside.fetch_sub(1, Ordering::SeqCst);
        Response::text(200, "done")
    }) as Handler);
    let server = up(router, AsyncConfig { workers: 3, ..config(LONG) });
    let address = server.address;
    let clients: Vec<_> = (0..24)
        .map(|_| std::thread::spawn(move || status(&ask(address, b"GET /work HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n")).to_owned()))
        .collect();
    assert!(clients.into_iter().all(|client| client.join().unwrap() == "200"));
    assert_eq!(most.load(Ordering::SeqCst), 3, "three workers, and they were all busy at once");
}

/// A streamed answer whose producer waits, and an answer with a long body, are written piece by piece, and the
/// pieces of one connection do not hold the others.
#[test]
fn a_streamed_answer_with_a_producer_that_waits_does_not_hold_the_other_connections() {
    let (release, release_rx) = channel::<()>();
    let release_rx = Arc::new(Mutex::new(release_rx));
    let router = router(Arc::new(AtomicUsize::new(0))).route("GET", "/waiting", Box::new(move |_: &Call| {
        let release_rx = Arc::clone(&release_rx);
        let mut step = 0;
        Response::streaming(200, std::iter::from_fn(move || {
            step += 1;
            match step {
                1 => Some(Ok(b"first ".to_vec())),
                2 => {
                    let _ = release_rx.lock().unwrap().recv();
                    Some(Ok(b"second".to_vec()))
                }
                _ => None,
            }
        }))
    }) as Handler);
    let server = up(router, AsyncConfig { loops: 1, workers: 2, ..config(LONG) });
    let mut stream = connect(server.address);
    stream.write_all(b"GET /waiting HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n").unwrap();
    // The first piece is on its way while the producer waits for the second.
    let head = read_until(&mut stream, "6\r\nfirst \r\n");
    let out = ask(server.address, b"GET /hi HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n");
    assert_eq!(status(&out), "200");
    release.send(()).unwrap();
    let mut rest = head;
    rest.push_str(&read_all(&mut stream));
    assert_eq!(dechunk(&rest), "first second");
}

/// The threads of this process that are named `prefix-...`, from `/proc`. None where there is no `/proc`.
fn threads_named(prefix: &str) -> Option<usize> {
    let mut found = 0;
    for task in std::fs::read_dir("/proc/self/task").ok()? {
        let name = std::fs::read_to_string(task.ok()?.path().join("comm")).unwrap_or_default();
        if name.trim_end().starts_with(prefix) {
            found += 1;
        }
    }
    Some(found)
}

/// All the threads of this process, from `/proc`.
fn threads_of_process() -> Option<usize> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    status.lines().find_map(|line| line.strip_prefix("Threads:")?.trim().parse().ok())
}

const WIDE: &str = "STACK_SERVER_WIDE";

/// Runs `body` in a process that may open as many files as it needs: a test that holds thousands of
/// connections would run into the limit of 1024 that many systems give a program, and its client sockets
/// count with the server's. On Unix the test binary starts itself again through the shell with the limit
/// raised (up to what the system allows), running this test alone, so that the threads it counts are its own.
fn wide(name: &str, body: fn()) {
    if std::env::var_os(WIDE).is_some() || !cfg!(unix) {
        return body();
    }
    let me = std::env::current_exe().unwrap();
    let run = std::process::Command::new("sh")
        .args(["-c", "ulimit -n 20000 2>/dev/null || ulimit -n \"$(ulimit -Hn)\"; exec \"$0\" --exact \"$1\" --nocapture --test-threads 1", me.to_str().unwrap(), name])
        .env(WIDE, "1")
        .output()
        .unwrap();
    let text = format!("{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
    print!("{text}");
    assert!(run.status.success(), "the test failed in its own process:\n{text}");
    assert!(text.contains("1 passed"), "the test did not run:\n{text}");
}

#[test]
fn two_thousand_idle_connections_and_active_requests_are_served_by_a_fixed_number_of_threads() {
    wide("tests::asynch::two_thousand_idle_connections_and_active_requests_are_served_by_a_fixed_number_of_threads", || {
        const IDLE: usize = 2000;
        const CLIENTS: usize = 8;
        const EACH: usize = 100;
        let config = AsyncConfig { loops: 2, workers: 4, max_connections: IDLE + 200, name: "wide".to_owned(), ..config(LONG) };
        let fixed = config.loops + config.workers;
        let before = threads_of_process();
        let server = up(router(Arc::new(AtomicUsize::new(0))), config);
        // 2,000 connections, each served one request and kept open and idle.
        let began = Instant::now();
        let mut idle: Vec<TcpStream> = (0..IDLE)
            .map(|_| {
                let mut stream = connect(server.address);
                stream.write_all(b"GET /hi HTTP/1.1\r\nHost: a\r\n\r\n").unwrap();
                let out = read_answer(&mut stream);
                assert_eq!(status(&out), "200", "{out}");
                stream
            })
            .collect();
        println!("{IDLE} connections served and kept open in {:?}", began.elapsed());
        assert_eq!(server.stopper.0.state().open, IDLE);
        // Measured: the server's own count, the threads that carry its names, and every thread of the process.
        assert_eq!(server.stopper.async_threads(), fixed);
        if let Some(named) = threads_named("wide-") {
            println!("threads named wide-*: {named}");
            assert_eq!(named, fixed, "a thread for each connection would be {IDLE}");
        }
        if let (Some(before), Some(now)) = (before, threads_of_process()) {
            println!("threads of the process: {before} before the server, {now} with {IDLE} connections open");
            // The server's threads, and the one that runs `serve_async` (the test's `up`).
            assert_eq!(now - before, fixed + 1, "a thread for each connection would be {IDLE} more");
        }
        // Active requests beside them, from several clients at once, on connections of their own.
        let address = server.address;
        let began = Instant::now();
        let clients: Vec<_> = (0..CLIENTS)
            .map(|_| {
                std::thread::spawn(move || {
                    (0..EACH).all(|_| status(&ask(address, b"GET /hi HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n")) == "200")
                })
            })
            .collect();
        assert!(clients.into_iter().all(|client| client.join().unwrap()), "an active request was not answered");
        let took = began.elapsed();
        println!("{} requests on new connections beside {IDLE} idle ones: {took:?} ({:.0} per second)", CLIENTS * EACH, (CLIENTS * EACH) as f64 / took.as_secs_f64());
        assert_eq!(server.stopper.async_threads(), fixed, "the threads did not grow with the requests");
        // The idle ones were not lost: each answers a second request.
        for stream in &mut idle {
            stream.write_all(b"GET /hi HTTP/1.1\r\nHost: a\r\n\r\n").unwrap();
            assert_eq!(status(&read_answer(stream)), "200");
        }
        // The same count of connections, one thread each, as a contrast of what is measured.
        let (before, held) = (threads_of_process(), 200);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let per_thread = Server::new(listener).unwrap();
        let stopper = per_thread.stopper();
        let served = std::thread::spawn(move || per_thread.serve(router(Arc::new(AtomicUsize::new(0)))));
        let kept: Vec<TcpStream> = (0..held)
            .map(|_| {
                let mut stream = connect(address);
                stream.write_all(b"GET /hi HTTP/1.1\r\nHost: a\r\n\r\n").unwrap();
                read_answer(&mut stream);
                stream
            })
            .collect();
        if let (Some(before), Some(now)) = (before, threads_of_process()) {
            println!("one thread for each connection: {before} threads before, {now} with {held} connections open");
            assert!(now - before >= held, "the way of counting would not have seen them");
        }
        drop(kept);
        stopper.stop(LONG);
        served.join().unwrap().unwrap();
        // Stopped: every one of the idle connections is closed, none cut off, and the threads end.
        let (report, result) = server.finish(Duration::from_secs(10));
        result.unwrap();
        assert_eq!(report.cut_off, 0);
        for stream in &mut idle {
            assert_eq!(read_all(stream), "");
        }
    });
}
