//! The claims of `h3`'s doc, against `curl` (whose QUIC and HTTP/3 are ngtcp2 and nghttp3), and against a client made
//! of this repository's own `http3`, which does what no real client does.

use super::*;
use crate::h3::{Bounds, Server, Stopper};
use crypto::p256::{Signature, VerifyingKey};
use http3::frame::{self, Frame, Place, Reader};
use http3::message::{Part, Receiver};
use http3::qpack::{Decoder, Encoder, Header, Section};
use http3::quic::Side;
use http3::quic::connection::{Config, Connection, Start};
use http3::quic::frame::Direction;
use http3::quic::lifetime::{Cause, Phase};
use http3::quic::params::Params;
use http3::quic::receive::Read as Piece;
use http3::quic::streams::StreamError;
use server::MAX_BODY;
use std::collections::BTreeMap;
use std::net::UdpSocket;
use tls::client::{CertError, CertVerifier, ClientConfig, Presented, ServerName};

const MESSAGE_ERROR: u64 = 0x10e;
const INTERNAL_ERROR: u64 = 0x102;
const REQUEST_CANCELLED: u64 = 0x10c;

/// Takes the one certificate that the server has.
struct Pinned(Vec<u8>);

impl CertVerifier for Pinned {
    fn schemes(&self) -> &[u16] {
        &[0x0403]
    }

    fn verify(&self, it: &Presented<'_>) -> Result<(), CertError> {
        if it.chain.first() != Some(&self.0.as_slice()) {
            return Err(CertError::UnknownIssuer);
        }
        let signature = Signature::from_der(it.signature).map_err(|_| CertError::BadSignature)?;
        let key = pem::certificate_p256_key(&self.0).map_err(|_| CertError::BadSignature)?;
        let key = VerifyingKey::from_bytes(&key).map_err(|_| CertError::BadSignature)?;
        key.verify(it.signed, &signature).map_err(|_| CertError::BadSignature)
    }
}

struct Running {
    address: SocketAddr,
    stopper: Stopper,
    served: JoinHandle<io::Result<()>>,
    leaf: Vec<u8>,
}

fn bounds() -> Bounds {
    Bounds { connections: 256, strangers: 64, handshake: LIMIT, timeout: LIMIT }
}

fn serve_h3(pki: &Pki, bounds: Bounds, router: Router<Handler>) -> Running {
    let tls = Tls::from_pem_files(&pki.chain, &pki.key).unwrap();
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let address = socket.local_addr().unwrap();
    let running = Server::with_bounds(socket, &tls, bounds).unwrap();
    let stopper = running.stopper();
    let leaf = pem::certificates(&std::fs::read_to_string(&pki.chain).unwrap()).unwrap().swap_remove(0);
    Running { address, stopper, served: std::thread::spawn(move || running.serve(router)), leaf }
}

impl Running {
    fn stop(self) -> Report {
        let report = self.stopper.stop(LIMIT);
        self.served.join().unwrap().unwrap();
        report
    }

    /// The same, while these clients go on to take and acknowledge what comes.
    fn stop_with(self, clients: &mut [&mut Client]) -> Report {
        let stopping = std::thread::spawn(move || self.stop());
        while !stopping.is_finished() {
            clients.iter_mut().for_each(|it| it.turn());
        }
        stopping.join().unwrap()
    }
}

/// An answer: its status, its fields and its content.
type Answered = (u16, Vec<(String, String)>, Vec<u8>);

struct Client {
    socket: UdpSocket,
    conn: Connection,
    epoch: Instant,
    /// What came on each stream, and how it ended.
    heard: BTreeMap<u64, (Vec<u8>, Option<Piece>)>,
    /// One of so many datagrams is lost, each way.
    lost: usize,
    count: usize,
    /// Reads no stream while it is set.
    is_deaf: bool,
}

impl Client {
    fn new(server: &Running) -> Client {
        Client::with_token(server, Vec::new())
    }

    /// With a token that the server gave it on an earlier connection.
    fn with_token(server: &Running, token: Vec<u8>) -> Client {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.connect(server.address).unwrap();
        socket.set_read_timeout(Some(Duration::from_millis(2))).unwrap();
        let mut tls = ClientConfig::new(ServerName::parse("localhost").unwrap(), Box::new(Pinned(server.leaf.clone())));
        tls.alpn = vec![b"h3".to_vec()];
        let params = Params {
            max_idle_timeout: 60_000,
            initial_max_data: 1 << 20,
            initial_max_stream_data_bidi_local: 1 << 18,
            initial_max_stream_data_uni: 1 << 14,
            initial_max_streams_uni: 3,
            ..Params::default()
        };
        let config = Config { params, max_datagram: 1232, send_buffer: 1 << 21, update_after: u64::MAX };
        let mut ids = [0; 16];
        tls::connection::Random::fill(&mut SystemRandom, &mut ids).unwrap();
        let start = Start { config, source: ids[..8].to_vec(), original: ids[8..].to_vec(), peer: server.address, now: 0 };
        let conn = Connection::client(start, token, Arc::new(tls), Box::new(SystemRandom)).unwrap();
        Client { socket, conn, epoch: Instant::now(), heard: BTreeMap::new(), lost: usize::MAX, count: 0, is_deaf: false }
    }

    /// With the handshake done and the control stream open.
    fn connected(server: &Running) -> Client {
        let mut it = Client::new(server);
        it.set_up();
        it
    }

    fn set_up(&mut self) {
        self.until("the handshake is done", |it| it.conn.is_confirmed());
        let control = self.conn.streams().open(Direction::Unidirectional).unwrap();
        self.conn.streams().write(control, &[0, 4, 0]).unwrap();
    }

    fn now(&self) -> u64 {
        self.epoch.elapsed().as_micros() as u64
    }

    fn is_lost(&mut self) -> bool {
        self.count += 1;
        self.count % self.lost == 0
    }

    fn turn(&mut self) {
        self.conn.on_timeout(self.now());
        while let Some((_, datagram)) = self.conn.send(self.now()) {
            if !self.is_lost() {
                // (A server that is gone is an error here.)
                let _ = self.socket.send(&datagram);
            }
        }
        let mut buffer = [0; 2048];
        if let Ok(len) = self.socket.recv(&mut buffer)
            && !self.is_lost()
        {
            let from = self.socket.peer_addr().unwrap();
            self.conn.receive(&buffer[..len], from, None, self.now());
        }
        while !self.is_deaf && let Some(stream) = self.conn.streams().next_readable() {
            let (bytes, end) = self.heard.entry(stream).or_default();
            loop {
                match self.conn.streams().read(stream, usize::MAX) {
                    Ok(Piece::Data(data)) => bytes.extend(data),
                    Ok(Piece::Waiting) | Err(_) => break,
                    Ok(other) => {
                        *end = Some(other);
                        break;
                    }
                }
            }
        }
    }

    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Client) -> bool) {
        let limit = Instant::now() + LIMIT;
        while !done(self) {
            assert!(Instant::now() < limit, "{what}: {:?} {:?}", self.conn.phase(), self.conn.cause());
            self.turn();
        }
    }

    /// Opens a request and sends these bytes on its stream.
    fn say(&mut self, bytes: &[u8], is_end: bool) -> u64 {
        let stream = self.conn.streams().open(Direction::Bidirectional).expect("room for a stream");
        assert_eq!(self.conn.streams().write(stream, bytes), Ok(bytes.len()));
        if is_end {
            self.conn.streams().finish(stream).unwrap();
        }
        stream
    }

    fn ask(&mut self, method: &str, path: &str, body: &[u8]) -> u64 {
        self.say(&[head(&[(":method", method), (":path", path)]), content(body)].concat(), true)
    }

    fn end(&mut self, stream: u64) -> Piece {
        self.until("the stream ends", |it| it.heard.get(&stream).is_some_and(|it| it.1.is_some()));
        self.heard[&stream].1.clone().unwrap()
    }

    fn answer(&mut self, stream: u64) -> Answered {
        assert_eq!(self.end(stream), Piece::End);
        parsed(&self.heard[&stream].0)
    }

    fn get(&mut self, path: &str) -> Answered {
        let stream = self.ask("GET", path, b"");
        self.answer(stream)
    }

    /// The code that the server closed with.
    fn closed(&mut self) -> u64 {
        self.until("the server closes", |it| it.conn.phase() != Phase::Open);
        match self.conn.cause() {
            Some(Cause::Theirs(http3::quic::frame::Frame::CloseApplication { code, .. })) => *code,
            other => panic!("{other:?}"),
        }
    }
}

fn framed(frame: &Frame) -> Vec<u8> {
    let mut out = Vec::new();
    frame.encode(&mut out).unwrap();
    out
}

fn content(bytes: &[u8]) -> Vec<u8> {
    if bytes.is_empty() { Vec::new() } else { framed(&Frame::Data(bytes.to_vec())) }
}

/// A HEADERS frame with these fields; the pseudo-fields that are missing have the usual values.
fn head(fields: &[(&str, &str)]) -> Vec<u8> {
    let usual = [(":method", "GET"), (":scheme", "https"), (":authority", "localhost"), (":path", "/hi")];
    let missing = usual.into_iter().filter(|it| fields.iter().all(|field| field.0 != it.0));
    let mut all: Vec<_> = missing.chain(fields.iter().copied()).collect();
    all.sort_by_key(|it| !it.0.starts_with(':'));
    let all: Vec<Header> = all.iter().map(|(name, value)| Header::new(name.as_bytes(), value.as_bytes())).collect();
    let mut section = Vec::new();
    Encoder::new(false).encode(0, &all, &mut section);
    framed(&Frame::Headers(section))
}

fn parsed(bytes: &[u8]) -> Answered {
    let mut events = Vec::new();
    let mut reader = Reader::new(Place::Request, Side::Server, 1 << 16);
    reader.read(bytes, &mut events).unwrap();
    reader.end().unwrap();
    // (As for HEAD, whose answer may say a length that isn't there: each test checks the content itself.)
    let (mut receiver, mut decoder) = (Receiver::response(b"HEAD"), Decoder::new(0, 0, 1 << 16));
    let (mut answer, mut content) = (None, Vec::new());
    for event in events {
        match event {
            frame::Event::DataStart(_) => {}
            frame::Event::Data(bytes) => content.extend(bytes),
            frame::Event::Frame(Frame::Headers(section)) => match decoder.decode(0, &section).unwrap() {
                Section::Fields(fields) => match receiver.headers(fields).unwrap() {
                    Part::Response(it) => answer = Some(it),
                    other => panic!("{other:?}"),
                },
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        }
    }
    let it = answer.unwrap();
    let text = |it: Vec<u8>| String::from_utf8(it).unwrap();
    (it.status, it.fields.into_iter().map(|it| (text(it.name), text(it.value))).collect(), content)
}

fn field<'a>(answer: &'a Answered, name: &str) -> Option<&'a str> {
    answer.1.iter().find(|it| it.0 == name).map(|it| it.1.as_str())
}

/// `/wait` says that it was called, and returns once the test lets it.
struct Gate {
    calls: mpsc::Receiver<()>,
    go: mpsc::Sender<()>,
}

fn gated(router: Router<Handler>) -> (Gate, Router<Handler>) {
    let ((called, calls), (go, wait)) = (mpsc::channel(), mpsc::channel());
    let wait = std::sync::Mutex::new(wait);
    let handler = move |_: &Call| {
        let _ = called.send(());
        let _ = wait.lock().unwrap().recv_timeout(LIMIT);
        Response::text(200, "waited")
    };
    (Gate { calls, go }, router.route("GET", "/wait", Box::new(handler) as Handler))
}

fn some_routes() -> Router<Handler> {
    routes(Arc::new(AtomicUsize::new(0)))
}

/// A `curl` that was built with HTTP/3. (The one of macOS isn't; the one of Homebrew isn't on the path.)
fn curl_with_http3() -> Option<&'static str> {
    let has = |curl: &&str| {
        let out = Command::new(curl).arg("--version").output();
        out.is_ok_and(|out| String::from_utf8_lossy(&out.stdout).split_whitespace().any(|word| word == "HTTP3"))
    };
    let found = ["curl", "/opt/homebrew/opt/curl/bin/curl"].into_iter().find(has);
    if found.is_none() {
        eprintln!("skipped: no curl with HTTP/3");
    }
    found
}

#[test]
fn curl_gets_http_3_from_the_same_routes() {
    let Some(tool) = curl_with_http3() else { return };
    let Some(pki) = pki() else { return };
    let calls = Arc::new(AtomicUsize::new(0));
    let running = serve_h3(&pki, bounds(), routes(Arc::clone(&calls)));
    let port = running.address.port();
    let url = |path: &str| format!("https://localhost:{port}{path}");
    let curl = |args: &[&str]| {
        let resolve = format!("localhost:{port}:127.0.0.1");
        let mut command = Command::new(tool);
        command.args(["-sS", "--http3-only", "--max-time", "60", "--resolve", &resolve, "--cacert"]).arg(&pki.ca).args(args);
        let child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let (ok, out) = finish(child);
        assert!(ok, "{args:?}: {}", String::from_utf8_lossy(&out));
        out
    };
    let text = |args: &[&str]| String::from_utf8(curl(args)).unwrap();
    assert_eq!(text(&[&url("/hi"), "-w", "\n%{http_version}\n"]), "hi\n3\n");
    // Two requests share a connection, and so do ten at a time.
    let out = text(&[&url("/who"), "-w", "\n", &url("/who")]);
    let ports: Vec<&str> = out.split_whitespace().collect();
    assert!(ports.len() == 2 && ports[0] == ports[1], "{out}");
    assert_eq!(text(&["-Z", &url("/hi?[1-40]")]), "hi".repeat(40));
    assert_eq!(curl(&[&url("/stream")]), [vec![b'a'; 5000], vec![b'b'; 5000], vec![b'c'; 5000]].concat());
    let head = text(&["--head", &url("/hi")]);
    assert!(head.starts_with("HTTP/3 200") && head.contains("content-length: 2\r\n"), "{head}");
    assert_eq!(text(&[&url("/none"), "-w", " %{http_code}"]), "not found 404");
    // 3,000,000 bytes down.
    let body = curl(&[&url("/big")]);
    assert!(body == big(), "the downloaded body differs ({} bytes)", body.len());
    // The largest body up and back, and one that is larger.
    let mut upload: Vec<u8> = (0..server::MAX_BODY as u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    let file = pki.dir.join("upload.bin");
    std::fs::write(&file, &upload).unwrap();
    let data = format!("@{}", file.display());
    let echo = [&url("/echo"), "--data-binary", &data, "-H", "Content-Type: application/octet-stream"];
    let body = curl(&echo);
    assert!(body == upload, "the echoed body differs ({} bytes)", body.len());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    upload.push(0);
    std::fs::write(&file, &upload).unwrap();
    assert_eq!(text(&[&echo[..], &["-w", " %{http_code}"]].concat()), "body too large 413");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(running.stopper.failed_handshakes(), 0);
    assert_eq!(running.stop(), Report { cut_off: 0, woken: true });
}

#[test]
fn a_client_gets_the_answers_that_it_would_get_over_http_2() {
    let Some(pki) = pki() else { return };
    let running = serve_h3(&pki, bounds(), some_routes());
    let mut it = Client::connected(&running);
    let hi = it.get("/hi");
    assert_eq!((hi.0, field(&hi, "content-length"), &hi.2[..]), (200, Some("2"), &b"hi"[..]));
    let port = it.socket.local_addr().unwrap().port().to_string();
    assert_eq!(it.get("/who").2, port.as_bytes());
    let stream = it.ask("HEAD", "/hi", b"");
    let head = it.answer(stream);
    assert_eq!((head.0, field(&head, "content-length"), head.2.len()), (200, Some("2"), 0));
    let stream = it.ask("POST", "/hi", b"x");
    let refused = it.answer(stream);
    assert_eq!((refused.0, field(&refused, "allow")), (405, Some("GET")));
    assert_eq!(it.get("/none").0, 404);
    // Several at once.
    let streams: Vec<u64> = (0..10u8).map(|i| it.ask("POST", "/echo", &[i; 3000])).collect();
    for (i, stream) in streams.into_iter().enumerate() {
        assert_eq!(it.answer(stream).2, [i as u8; 3000]);
    }
    // The largest body.
    let body = &big()[..MAX_BODY];
    let stream = it.ask("POST", "/echo", body);
    assert!(it.answer(stream).2 == body);
    assert_eq!(running.stop_with(&mut [&mut it]), Report { cut_off: 0, woken: true });
}

#[test]
fn what_is_lost_on_the_way_is_sent_again() {
    let Some(pki) = pki() else { return };
    let running = serve_h3(&pki, bounds(), some_routes());
    let mut it = Client::new(&running);
    it.lost = 7;
    it.set_up();
    let body: Vec<u8> = big()[..200_000].to_vec();
    let stream = it.ask("POST", "/echo", &body);
    assert!(it.answer(stream).2 == body);
    assert_eq!(running.stop_with(&mut [&mut it]).cut_off, 0);
}

#[test]
fn a_request_that_no_handler_may_see_is_refused() {
    let Some(pki) = pki() else { return };
    let calls = Arc::new(AtomicUsize::new(0));
    let running = serve_h3(&pki, bounds(), routes(Arc::clone(&calls)));
    let mut it = Client::connected(&running);
    let post = [(":method", "POST"), (":path", "/echo")];
    let more = |field: (&'static str, &'static str)| head(&[&post[..], &[field]].concat());
    // Malformed ones: only their stream ends.
    // (The last is fine for `http3`, but no path for a handler, as over HTTP/2.)
    for bytes in [more(("host", "other.test")), head(&[(":path", "hi")]), head(&[(":method", "OPTIONS"), (":path", "*")])] {
        let stream = it.say(&bytes, false);
        assert_eq!(it.end(stream), Piece::Reset(MESSAGE_ERROR));
    }
    let many: Vec<(String, String)> = (0..600).map(|i| (format!("x-{i}"), "1".repeat(20))).collect();
    let many: Vec<(&str, &str)> = many.iter().map(|it| (it.0.as_str(), it.1.as_str())).collect();
    let too_long = [head(&post), content(&vec![1; MAX_BODY + 1])].concat();
    for (bytes, status) in [
        (more((":scheme", "http")), 421),
        (more(("content-length", "1048577")), 413),
        (too_long, 413),
        (head(&many), 431),
    ] {
        // (No end: the answer comes before it.)
        let stream = it.say(&bytes, false);
        assert_eq!(it.answer(stream).0, status);
    }
    // The 431 is well formed for a client that sent a GET: a length that it says is that of its content.
    let stream = it.say(&head(&many), false);
    let answer = it.answer(stream);
    assert_eq!((answer.0, answer.2.len()), (431, 0));
    assert!(field(&answer, "content-length").is_none_or(|it| it == "0"), "{answer:?}");
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(it.get("/hi").0, 200);
    // An answer to HEAD has no body, whatever it says.
    let stream = it.say(&head(&[(":method", "HEAD"), (":scheme", "http")]), true);
    let answer = it.answer(stream);
    assert_eq!((answer.0, answer.2.len()), (421, 0));
    running.stop_with(&mut [&mut it]);
}

#[test]
fn a_client_that_breaks_the_protocol_is_told_why() {
    let Some(pki) = pki() else { return };
    let running = serve_h3(&pki, bounds(), some_routes());
    let mut it = Client::connected(&running);
    // A second control stream: H3_STREAM_CREATION_ERROR.
    let stream = it.conn.streams().open(Direction::Unidirectional).unwrap();
    it.conn.streams().write(stream, &[0]).unwrap();
    assert_eq!(it.closed(), 0x103);
    assert_eq!(running.stop().cut_off, 0);
}

#[test]
fn an_answer_that_fails_is_never_taken_for_a_whole_one() {
    let Some(pki) = pki() else { return };
    let pieces = |bad: usize| (0..3).map(move |i| if i == bad { Err(io::Error::other("no")) } else { Ok(vec![b'x'; 10]) });
    let router = some_routes()
        .route("GET", "/first", Box::new(move |_: &Call| Response::streaming(200, pieces(0))) as Handler)
        .route("GET", "/later", Box::new(move |_: &Call| Response::streaming(200, pieces(2))) as Handler)
        .route("GET", "/short", Box::new(move |_: &Call| Response::streaming_sized(200, 31, pieces(9))) as Handler)
        .route("GET", "/long", Box::new(move |_: &Call| Response::streaming_sized(200, 29, pieces(9))) as Handler)
        .route("GET", "/exact", Box::new(move |_: &Call| Response::streaming_sized(200, 30, pieces(9))) as Handler)
        .route("GET", "/panic", Box::new(|_: &Call| -> Response { panic!("a planted panic") }) as Handler)
        .route("GET", "/odd", Box::new(|_: &Call| Response::text(200, "no").header("x", " a").unwrap()) as Handler)
        .route("GET", "/early", Box::new(|_: &Call| Response::new(103)) as Handler);
    let running = serve_h3(&pki, bounds(), router);
    let mut it = Client::connected(&running);
    for path in ["/later", "/short", "/long"] {
        let stream = it.ask("GET", path, b"");
        assert_eq!(it.end(stream), Piece::Reset(INTERNAL_ERROR), "{path}");
    }
    for (path, status) in [("/first", 500), ("/panic", 500), ("/odd", 500), ("/early", 501), ("/hi", 200)] {
        assert_eq!(it.get(path).0, status, "{path}");
    }
    let exact = it.get("/exact");
    assert_eq!((field(&exact, "content-length"), exact.2.len()), (Some("30"), 30));
    running.stop_with(&mut [&mut it]);
}

#[test]
fn a_slow_handler_keeps_only_its_own_connection_waiting() {
    let Some(pki) = pki() else { return };
    let (gate, router) = gated(some_routes());
    let running = serve_h3(&pki, bounds(), router);
    let mut slow = Client::connected(&running);
    let waiting = slow.ask("GET", "/wait", b"");
    slow.until("the handler runs", |_| gate.calls.try_recv().is_ok());
    let mut quick = Client::connected(&running);
    assert_eq!(quick.get("/hi").2, b"hi");
    // Its connection still takes and acknowledges, and answers in order.
    let next = slow.ask("GET", "/hi", b"");
    slow.until("the request arrives", |it| it.conn.streams().has_arrived());
    assert_eq!(slow.heard.get(&next).map(|it| it.0.len()), None);
    gate.go.send(()).unwrap();
    assert_eq!((slow.answer(waiting).2, slow.answer(next).2), (b"waited".to_vec(), b"hi".to_vec()));
    // One that the client gave up is not answered, and the next one is.
    let given_up = slow.ask("GET", "/wait", b"");
    slow.until("the handler runs", |_| gate.calls.try_recv().is_ok());
    slow.conn.streams().stop(given_up, REQUEST_CANCELLED).unwrap();
    let never_run = slow.ask("GET", "/wait", b"");
    slow.until("the request arrives", |it| it.conn.streams().has_arrived());
    slow.conn.streams().stop(never_run, REQUEST_CANCELLED).unwrap();
    let next = slow.ask("GET", "/hi", b"");
    slow.until("the server knows", |it| [given_up, never_run].iter().all(|id| it.conn.streams().read(*id, 1) == Err(StreamError::Closed)));
    gate.go.send(()).unwrap();
    assert_eq!(slow.answer(next).2, b"hi");
    assert!(!slow.heard.contains_key(&given_up) && gate.calls.try_recv().is_err());
    running.stop_with(&mut [&mut slow, &mut quick]);
}

#[test]
fn a_connection_keeps_its_place_until_its_handler_is_done() {
    let Some(pki) = pki() else { return };
    let (gate, router) = gated(some_routes());
    let running = serve_h3(&pki, Bounds { connections: 1, ..bounds() }, router);
    let mut first = Client::connected(&running);
    first.ask("GET", "/wait", b"");
    first.until("the handler runs", |_| gate.calls.try_recv().is_ok());
    let now = first.now();
    first.conn.close(0x100, "", now);
    first.turn();
    // The next client is refused for as long.
    let limit = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < limit {
        let mut next = Client::new(&running);
        next.until("the server refuses", |it| it.conn.phase() != Phase::Open);
        assert!(matches!(next.conn.cause(), Some(Cause::Theirs(_))), "{:?}", next.conn.cause());
        std::thread::sleep(Duration::from_millis(100));
    }
    gate.go.send(()).unwrap();
    wait_for("the place is free", || {
        let mut next = Client::new(&running);
        next.until("an answer", |it| it.conn.is_confirmed() || it.conn.phase() != Phase::Open);
        next.conn.is_confirmed()
    });
    // All of these ended, and none in its handshake.
    assert_eq!(running.stopper.failed_handshakes(), 0);
    running.stopper.stop(Duration::ZERO);
}

#[test]
fn clients_that_do_not_finish_the_handshake_are_dropped_and_counted() {
    let Some(pki) = pki() else { return };
    let bounds = Bounds { strangers: 1, handshake: Duration::from_millis(1500), ..bounds() };
    let running = serve_h3(&pki, bounds, some_routes());
    let begun = Instant::now();
    let mut silent = Client::new(&running);
    let hello = silent.conn.send(0).unwrap().1;
    silent.socket.send(&hello).unwrap();
    // Something comes back, so it has the only place for a stranger.
    silent.socket.set_read_timeout(Some(LIMIT)).unwrap();
    silent.socket.recv(&mut [0; 2048]).unwrap();
    // The next one has to show its address first, and is served.
    let mut next = Client::new(&running);
    let hello = next.conn.send(0).unwrap().1;
    next.socket.send(&hello).unwrap();
    next.socket.set_read_timeout(Some(LIMIT)).unwrap();
    let mut buffer = [0; 2048];
    let len = next.socket.recv(&mut buffer).unwrap();
    assert_eq!(buffer[0] & 0xf0, 0xf0, "a Retry packet");
    next.conn.receive(&buffer[..len], running.address, None, 0);
    next.socket.set_read_timeout(Some(Duration::from_millis(2))).unwrap();
    next.set_up();
    assert_eq!(next.get("/hi").2, b"hi");
    assert_eq!(running.stopper.failed_handshakes(), 0);
    wait_for("the silent one is dropped", || running.stopper.failed_handshakes() == 1);
    // (Not by QUIC's own limit of 30 s.)
    assert!(begun.elapsed() < Duration::from_secs(20), "{:?}", begun.elapsed());
    running.stop_with(&mut [&mut next]);
}

#[test]
fn a_client_that_was_here_before_is_no_stranger() {
    let Some(pki) = pki() else { return };
    let running = serve_h3(&pki, Bounds { strangers: 1, ..bounds() }, some_routes());
    let first_answer = |it: &mut Client| {
        let hello = it.conn.send(0).unwrap().1;
        it.socket.send(&hello).unwrap();
        it.socket.set_read_timeout(Some(LIMIT)).unwrap();
        let mut buffer = [0; 2048];
        it.socket.recv(&mut buffer).unwrap();
        buffer[0] & 0xf0
    };
    let mut known = Client::connected(&running);
    let mut token = None;
    known.until("a token comes", |it| {
        token = it.conn.take_token();
        token.is_some()
    });
    // It has shown its address, so the only place for a stranger is free again.
    let mut silent = Client::new(&running);
    assert_ne!(first_answer(&mut silent), 0xf0, "no Retry packet");
    let mut stranger = Client::new(&running);
    assert_eq!(first_answer(&mut stranger), 0xf0, "a Retry packet");
    // The token shows the address too.
    let mut again = Client::with_token(&running, token.unwrap());
    assert_ne!(first_answer(&mut again), 0xf0, "no Retry packet");
    running.stopper.stop(Duration::ZERO);
}

#[test]
fn a_client_whose_address_changes_goes_on() {
    let Some(pki) = pki() else { return };
    let peer = |it: &Call| Response::text(200, &it.peer.unwrap().to_string());
    let router = some_routes().route("GET", "/peer", Box::new(peer) as Handler);
    let running = serve_h3(&pki, bounds(), router);
    let mut it = Client::connected(&running);
    let token = |it: &mut Client| {
        let mut token = None;
        it.until("a token comes", |it| {
            token = it.conn.take_token();
            token.is_some()
        });
        token.unwrap()
    };
    let first = token(&mut it);
    let address = |it: &Client| it.socket.local_addr().unwrap().to_string();
    let last = address(&it);
    assert_eq!(it.get("/peer").2, last.as_bytes());
    // As after a NAT forgot it, in the middle of an answer that is longer than what may go
    // to an address that hasn't been shown.
    let stream = it.ask("GET", "/big", b"");
    it.until("the answer begins", |it| it.heard.get(&stream).is_some_and(|it| !it.0.is_empty()));
    let next = UdpSocket::bind("127.0.0.1:0").unwrap();
    next.connect(running.address).unwrap();
    next.set_read_timeout(Some(Duration::from_millis(2))).unwrap();
    let silent = std::mem::replace(&mut it.socket, next);
    assert!(it.answer(stream).2 == big());
    assert_ne!(address(&it), last);
    // Once it has shown that it is there, it gets a token for there, and handlers know it.
    assert_ne!(token(&mut it), first);
    assert_eq!(it.get("/peer").2, address(&it).as_bytes());
    drop(silent);
    running.stop_with(&mut [&mut it]);
}

#[test]
fn what_takes_too_long_is_given_up() {
    let Some(pki) = pki() else { return };
    let bounds = Bounds { timeout: Duration::from_millis(1000), ..bounds() };
    let running = serve_h3(&pki, bounds, some_routes());
    let mut it = Client::connected(&running);
    // A request that is never whole.
    let stream = it.say(&head(&[(":method", "POST"), (":path", "/echo"), ("content-length", "5")]), false);
    assert_eq!(it.end(stream), Piece::Reset(REQUEST_CANCELLED));
    // An answer that nobody reads: more than its window.
    it.is_deaf = true;
    let stream = it.ask("GET", "/big", b"");
    let begun = Instant::now();
    // (It is cut after one timeout, and the connection would be closed after two.)
    it.until("some time goes by", |_| begun.elapsed() > Duration::from_millis(1500));
    it.is_deaf = false;
    assert_eq!(it.end(stream), Piece::Reset(REQUEST_CANCELLED));
    // And a connection with nothing to do: GOAWAY, then the close.
    assert_eq!(it.get("/hi").0, 200);
    let begun = Instant::now();
    assert_eq!(it.closed(), 0x100);
    assert!(begun.elapsed() > Duration::from_millis(700), "{:?}", begun.elapsed());
    assert_eq!(it.heard[&3].0.last_chunk::<3>(), Some(&[7, 1, 12]), "GOAWAY for the next request");
    let stopper = running.stopper.clone();
    assert_eq!(running.stop().cut_off, 0);
    assert_eq!(stopper.failed_handshakes(), 0);
}

#[test]
fn a_stop_lets_the_answers_out_and_takes_no_new_client() {
    let Some(pki) = pki() else { return };
    let (gate, router) = gated(some_routes());
    let running = serve_h3(&pki, bounds(), router);
    let mut it = Client::connected(&running);
    let waiting = it.ask("GET", "/wait", b"");
    it.until("the handler runs", |_| gate.calls.try_recv().is_ok());
    let big_one = it.ask("GET", "/big", b"");
    it.until("the request arrives", |it| it.conn.streams().has_arrived());
    let stopper = running.stopper.clone();
    let stopping = std::thread::spawn(move || stopper.stop(LIMIT));
    it.until("the GOAWAY comes", |it| it.heard.get(&3).is_some_and(|it| it.0.ends_with(&[7, 1, 8])));
    // A request after it is rejected, and a new client hears nothing.
    let late = it.ask("GET", "/hi", b"");
    assert_eq!(it.end(late), Piece::Reset(0x10b));
    let mut next = Client::new(&running);
    let hello = next.conn.send(0).unwrap().1;
    next.socket.send(&hello).unwrap();
    next.socket.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
    assert!(next.socket.recv(&mut [0; 2048]).is_err());
    gate.go.send(()).unwrap();
    assert_eq!(it.answer(waiting).2, b"waited");
    assert!(it.answer(big_one).2 == big());
    assert_eq!(it.closed(), 0x100);
    assert_eq!(stopping.join().unwrap(), Report { cut_off: 0, woken: true });
    // Again, it says the same.
    assert_eq!(running.stop(), Report { cut_off: 0, woken: true });
}

#[test]
fn a_stop_cuts_what_is_open_at_its_deadline() {
    let Some(pki) = pki() else { return };
    let (gate, router) = gated(some_routes());
    let running = serve_h3(&pki, bounds(), router);
    let mut it = Client::connected(&running);
    it.ask("GET", "/wait", b"");
    it.until("the handler runs", |_| gate.calls.try_recv().is_ok());
    let begun = Instant::now();
    assert_eq!(running.stopper.stop(Duration::from_millis(200)), Report { cut_off: 1, woken: true });
    assert!(begun.elapsed() < Duration::from_secs(4));
    assert_eq!(it.closed(), 0x100);
    running.served.join().unwrap().unwrap();
}

#[test]
fn a_stop_before_serve_ends_it_at_once() {
    let Some(pki) = pki() else { return };
    let tls = Tls::from_pem_files(&pki.chain, &pki.key).unwrap();
    let running = Server::new(UdpSocket::bind("127.0.0.1:0").unwrap(), &tls).unwrap();
    let stopper = running.stopper();
    assert!(!stopper.is_stopping());
    assert_eq!(stopper.stop(LIMIT), Report { cut_off: 0, woken: true });
    assert!(stopper.is_stopping());
    running.serve(some_routes()).unwrap();
}

#[test]
fn datagrams_of_anything_change_nothing() {
    let Some(pki) = pki() else { return };
    let running = serve_h3(&pki, bounds(), some_routes());
    let mut it = Client::connected(&running);
    let other = UdpSocket::bind("127.0.0.1:0").unwrap();
    let noise = big();
    for i in 0..300 {
        let len = [0, 1, 21, 40, 1200, 1500, 1501, 9000][i % 8];
        let mut bytes = noise[i * 9000..][..len].to_vec();
        if i % 3 == 0 && len > 5 {
            // Long headers of version 1.
            bytes[..5].copy_from_slice(&[0xc0, 0, 0, 0, 1]);
        }
        other.send_to(&bytes, running.address).unwrap();
        it.socket.send(&bytes).unwrap();
    }
    assert_eq!(it.get("/hi").2, b"hi");
    assert_eq!(running.stop_with(&mut [&mut it]).cut_off, 0);
}
