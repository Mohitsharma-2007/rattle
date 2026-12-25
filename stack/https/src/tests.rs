//! The claims of the crate doc, against `openssl s_client` and `curl` (nothing in this repository made their bytes),
//! over relays that cut and slow the stream, and over raw sockets that do what no real client does.
//!
//! The certificates are made by `openssl` for each test and thrown away with it: a CA, and a leaf for `localhost`
//! and 127.0.0.1 that the CA signed, with a P-256 key. Where a tool is not installed the test prints why and
//! passes: a skip, not a check.

use super::*;
use http::response::{Response, Wire};
use server::{Call, Report, Stopper};
use std::net::SocketAddr;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;

mod h3;
mod wss;

const LIMIT: Duration = Duration::from_secs(60);

fn installed(tool: &str) -> bool {
    // (`openssl version` and `curl --version` print a version and connect to nothing; `curl version` would look
    // up a host named `version`)
    let flag = if tool == "openssl" { "version" } else { "--version" };
    let present = Command::new(tool).arg(flag).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok();
    if !present {
        eprintln!("skipped: {tool} is not installed");
    }
    present
}

/// A folder of certificates and keys, removed when it goes.
struct Pki {
    dir: PathBuf,
    /// The leaf and the CA, in this order, as `fullchain.pem` has them.
    chain: PathBuf,
    key: PathBuf,
    ca: PathBuf,
}

impl Drop for Pki {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn openssl_in(dir: &Path, args: &[&str]) {
    let out = Command::new("openssl").args(args).current_dir(dir).output().expect("openssl runs");
    assert!(out.status.success(), "openssl {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

fn pki() -> Option<Pki> {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    if !installed("openssl") {
        return None;
    }
    let dir = std::env::temp_dir().join(format!("https-test-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::SeqCst)));
    std::fs::create_dir_all(&dir).unwrap();
    let pki = Pki { chain: dir.join("chain.pem"), key: dir.join("key.pem"), ca: dir.join("ca.pem"), dir };
    std::fs::write(pki.dir.join("ext.cnf"), "subjectAltName=DNS:localhost,IP:127.0.0.1\nbasicConstraints=CA:FALSE\n").unwrap();
    let d = &pki.dir;
    openssl_in(d, &["ecparam", "-name", "prime256v1", "-genkey", "-noout", "-out", "key.pem"]);
    openssl_in(d, &["req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes", "-keyout", "ca-key.pem", "-out", "ca.pem", "-days", "2", "-subj", "/CN=Test CA", "-addext", "basicConstraints=critical,CA:TRUE"]);
    openssl_in(d, &["req", "-new", "-key", "key.pem", "-out", "leaf.csr", "-subj", "/CN=localhost"]);
    openssl_in(d, &["x509", "-req", "-in", "leaf.csr", "-CA", "ca.pem", "-CAkey", "ca-key.pem", "-CAcreateserial", "-out", "leaf.pem", "-days", "2", "-extfile", "ext.cnf"]);
    let mut chain = std::fs::read(d.join("leaf.pem")).unwrap();
    chain.extend(std::fs::read(d.join("ca.pem")).unwrap());
    std::fs::write(&pki.chain, chain).unwrap();
    Some(pki)
}

fn routes(calls: Arc<AtomicUsize>) -> Router<Handler> {
    Router::new()
        .route("GET", "/hi", Box::new(|_: &Call| Response::text(200, "hi")) as Handler)
        .route("GET", "/who", Box::new(|call: &Call| Response::text(200, &call.peer.unwrap().port().to_string())) as Handler)
        .route("POST", "/echo", Box::new(move |call: &Call| {
            calls.fetch_add(1, Ordering::SeqCst);
            let mut response = Response::new(200);
            response.body = call.body.to_vec();
            response.header("Content-Type", "application/octet-stream").unwrap()
        }) as Handler)
        .route("GET", "/stream", Box::new(|_: &Call| Response::streaming(200, (0..3u8).map(|i| Ok(vec![b'a' + i; 5000])))) as Handler)
        .route("GET", "/broken", Box::new(|_: &Call| broken()) as Handler)
        .route("GET", "/broken-to-close", Box::new(|_: &Call| broken().until_close()) as Handler)
        .route("GET", "/big", Box::new(|_: &Call| {
            let mut response = Response::new(200);
            response.body = big();
            response.header("Content-Type", "application/octet-stream").unwrap()
        }) as Handler)
}

/// A body that fails after its first piece.
fn broken() -> Response {
    Response::streaming(200, [Ok(b"half".to_vec()), Err(io::Error::other("disk gone"))].into_iter())
}

/// 3,000,000 bytes that are not periodic in a record.
fn big() -> Vec<u8> {
    (0..3_000_000u32).map(|i| (i % 251) as u8 ^ (i / 4093) as u8).collect()
}

struct Up {
    address: SocketAddr,
    stopper: Stopper,
    served: JoinHandle<io::Result<()>>,
    calls: Arc<AtomicUsize>,
}

fn up(pki: &Pki) -> Up {
    let tls = Tls::from_pem_files(&pki.chain, &pki.key).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let running = server(listener, tls).unwrap();
    let stopper = running.stopper();
    let router = routes(Arc::clone(&calls));
    Up { address, stopper, served: std::thread::spawn(move || running.serve(router)), calls }
}

impl Up {
    fn stop(self) -> Report {
        let report = self.stopper.stop(LIMIT);
        self.served.join().unwrap().unwrap();
        report
    }
}

/// Runs `child` to its end, or kills it after `LIMIT`: its output and whether it succeeded.
fn finish(mut child: Child) -> (bool, Vec<u8>) {
    let (mut out, mut err) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let readers: Vec<JoinHandle<Vec<u8>>> = vec![
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = out.read_to_end(&mut bytes);
            bytes
        }),
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = err.read_to_end(&mut bytes);
            bytes
        }),
    ];
    let started = Instant::now();
    let success = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status.success();
        }
        if started.elapsed() > LIMIT {
            let _ = child.kill();
            let _ = child.wait();
            break false;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let mut all = Vec::new();
    for reader in readers {
        all.extend(reader.join().unwrap());
    }
    (success, all)
}

/// `openssl s_client` with `args` against `port`, verifying the chain and the name, sending `input` (kept open
/// until the server ends the connection): whether it succeeded, and everything it printed.
fn s_client(pki: &Pki, port: u16, args: &[&str], input: &[u8]) -> (bool, String) {
    let mut child = Command::new("openssl")
        .args(["s_client", "-connect", &format!("127.0.0.1:{port}"), "-servername", "localhost", "-verify_hostname", "localhost", "-CAfile"])
        .arg(&pki.ca)
        .args(["-verify_return_error", "-ign_eof"])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let input = input.to_vec();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
        // (stdin is held until the program ends: `-ign_eof` ignores its end anyway)
        std::thread::sleep(LIMIT);
    });
    let (success, out) = finish(child);
    drop(writer); // (it ends with the test process)
    (success, String::from_utf8_lossy(&out).into_owned())
}

/// `curl` with the CA of `pki`, `localhost` taken to be 127.0.0.1, HTTP/1.1 over TLS 1.3. (The server speaks no other
/// version; the option `--tlsv1.3` is not given, since the curl of macOS speaks 1.3 and yet refuses that option.)
fn curl(pki: &Pki, port: u16, args: &[&str]) -> (bool, Vec<u8>) {
    curl_as(pki, port, "--http1.1", args)
}

/// The same with the HTTP version that `version` (`--http1.1` or `--http2`) asks for.
fn curl_as(pki: &Pki, port: u16, version: &str, args: &[&str]) -> (bool, Vec<u8>) {
    let child = Command::new("curl")
        .args(["-sS", "--max-time", "60", version, "--cacert"])
        .arg(&pki.ca)
        .arg("--resolve")
        .arg(format!("localhost:{port}:127.0.0.1"))
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    finish(child)
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let limit = Instant::now() + LIMIT;
    while !done() {
        assert!(Instant::now() < limit, "{what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn openssl_s_client_verifies_the_chain_gets_http_1_1_and_an_answer() {
    let Some(pki) = pki() else { return };
    let running = up(&pki);
    let request = b"GET /hi HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n";
    // (its exit status says nothing here: it is not 0 when the server ends the connection with no `close_notify`,
    // which another test is for)
    let (_, out) = s_client(&pki, running.address.port(), &["-alpn", "http/1.1", "-tls1_3"], request);
    assert!(out.contains("Verify return code: 0 (ok)"), "{out}");
    assert!(out.contains("ALPN protocol: http/1.1"), "{out}");
    assert!(out.contains("TLSv1.3") && out.contains("TLS_CHACHA20_POLY1305_SHA256"), "{out}");
    assert!(out.contains("HTTP/1.1 200 OK") && out.contains("\r\n\r\nhi"), "{out}");
    // the chain that it verified is the one in the file: leaf, then the CA
    assert!(out.contains("0 s:CN=localhost") && out.contains("1 s:CN=Test CA"), "{out}");
    assert_eq!(running.stop(), Report { cut_off: 0, woken: true });
}

#[test]
fn a_client_that_has_only_aes_128_gcm_gets_an_answer() {
    let Some(pki) = pki() else { return };
    let running = up(&pki);
    let request = b"GET /hi HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n";
    let only = ["-tls1_3", "-ciphersuites", "TLS_AES_128_GCM_SHA256"];
    let (_, out) = s_client(&pki, running.address.port(), &only, request);
    assert!(out.contains("TLSv1.3") && out.contains("TLS_AES_128_GCM_SHA256"), "{out}");
    assert!(out.contains("HTTP/1.1 200 OK") && out.contains("\r\n\r\nhi"), "{out}");
    running.stop();
}

#[test]
fn the_server_picks_h2_when_it_is_offered_http_1_1_when_that_is_and_refuses_a_client_with_neither() {
    let Some(pki) = pki() else { return };
    let running = up(&pki);
    let port = running.address.port();
    let request = b"GET /hi HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n";
    // no ALPN: HTTP/1.1, as before
    let (_, out) = s_client(&pki, port, &[], request);
    assert!(out.contains("\r\n\r\nhi") && out.contains("No ALPN negotiated"), "{out}");
    // http/1.1 alone: HTTP/1.1
    let (_, out) = s_client(&pki, port, &["-alpn", "http/1.1"], request);
    assert!(out.contains("ALPN protocol: http/1.1") && out.contains("\r\n\r\nhi"), "{out}");
    // h2 offered, in either order: the server's choice is h2 (RFC 7301 section 3.2). HTTP/1.1 text is not an answer
    // on an HTTP/2 connection (the client preface is missing), so none comes back.
    for list in ["h2,http/1.1", "http/1.1,h2", "h2"] {
        let (_, out) = s_client(&pki, port, &["-alpn", list], request);
        assert!(out.contains("ALPN protocol: h2"), "{list}: {out}");
        assert!(!out.contains("HTTP/1.1 ") && !out.contains("\r\n\r\nhi"), "{list}: {out}");
    }
    assert_eq!(running.stopper.handshakes().failed, 0);
    // neither of ours: refused, and counted
    let (ok, out) = s_client(&pki, port, &["-alpn", "spdy/3,h2c"], request);
    assert!(!ok && !out.contains("HTTP/1.1"), "{out}");
    assert!(out.to_lowercase().contains("no application protocol"), "{out}");
    wait_for("the failed handshake counted", || running.stopper.handshakes().failed == 1);
    running.stop();
}

#[test]
fn a_client_that_offers_only_tls_1_2_is_refused_even_with_h2_since_rfc_9113_section_9_2_wants_1_2_or_later_and_we_serve_1_3() {
    let Some(pki) = pki() else { return };
    let running = up(&pki);
    let request = b"GET /hi HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n";
    let (ok, out) = s_client(&pki, running.address.port(), &["-tls1_2", "-alpn", "h2,http/1.1"], request);
    assert!(!ok && !out.contains("ALPN protocol: h2") && !out.contains("HTTP/1.1 "), "{out}");
    wait_for("the failed handshake counted", || running.stopper.handshakes().failed == 1);
    running.stop();
}

#[test]
fn curl_gets_answers_over_one_connection_and_a_large_body_goes_both_ways() {
    if !installed("curl") {
        return;
    }
    let Some(pki) = pki() else { return };
    let running = up(&pki);
    let port = running.address.port();
    let url = |path: &str| format!("https://localhost:{port}{path}");
    // two requests of one command share a connection: the server sees one client port
    let (ok, out) = curl(&pki, port, &[&url("/who"), "-w", "\n", &url("/who")]);
    let out = String::from_utf8(out).unwrap();
    assert!(ok, "{out}");
    let ports: Vec<&str> = out.split_whitespace().collect();
    assert_eq!(ports.len(), 2, "{out}");
    assert_eq!(ports[0], ports[1], "the second request used a new connection: {out}");
    assert!(ports[0].parse::<u16>().is_ok());
    // 3,000,000 bytes down
    let (ok, body) = curl(&pki, port, &[&url("/big")]);
    assert!(ok);
    assert!(body == big(), "the downloaded body differs ({} bytes)", body.len());
    // the largest body that `server` takes (1 MiB) up, and back
    let upload: Vec<u8> = (0..server::MAX_BODY as u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    let file = pki.dir.join("upload.bin");
    std::fs::write(&file, &upload).unwrap();
    let (ok, body) = curl(&pki, port, &["--data-binary", &format!("@{}", file.display()), "-H", "Content-Type: application/octet-stream", &url("/echo")]);
    assert!(ok);
    assert!(body == upload, "the echoed body differs ({} bytes)", body.len());
    assert_eq!(running.calls.load(Ordering::SeqCst), 1);
    assert_eq!(running.stopper.handshakes(), server::Handshakes::default());
    assert_eq!(running.stop(), Report { cut_off: 0, woken: true });
}

/// Whether `curl` was built with HTTP/2 (its `--version` lists the feature `HTTP2`).
fn curl_has_http2() -> bool {
    let has = installed("curl")
        && Command::new("curl").arg("--version").output().is_ok_and(|out| String::from_utf8_lossy(&out.stdout).split_whitespace().any(|word| word == "HTTP2"));
    if !has {
        eprintln!("skipped: curl has no HTTP/2");
    }
    has
}

#[test]
fn curl_gets_http_2_over_tls_from_the_same_routes_and_http_1_1_when_it_asks_for_that() {
    if !curl_has_http2() {
        return;
    }
    let Some(pki) = pki() else { return };
    let running = up(&pki);
    let port = running.address.port();
    let url = |path: &str| format!("https://localhost:{port}{path}");
    // the version that curl reports is the one that ALPN chose
    let (ok, out) = curl_as(&pki, port, "--http2", &[&url("/hi"), "-w", "\n%{http_version}\n"]);
    assert!(ok, "{}", String::from_utf8_lossy(&out));
    assert_eq!(String::from_utf8(out).unwrap(), "hi\n2\n");
    let (ok, out) = curl_as(&pki, port, "--http1.1", &[&url("/hi"), "-w", "\n%{http_version}\n"]);
    assert!(ok);
    assert_eq!(String::from_utf8(out).unwrap(), "hi\n1.1\n");
    // two requests of one command are two streams of one connection
    let (ok, out) = curl_as(&pki, port, "--http2", &[&url("/who"), "-w", "\n", &url("/who")]);
    let out = String::from_utf8(out).unwrap();
    assert!(ok, "{out}");
    let ports: Vec<&str> = out.split_whitespace().collect();
    assert_eq!(ports.len(), 2, "{out}");
    assert_eq!(ports[0], ports[1], "the second request used a new connection: {out}");
    // a streamed body, 3,000,000 bytes down through the windows of the stream and the connection
    let (ok, body) = curl_as(&pki, port, "--http2", &[&url("/stream")]);
    assert!(ok);
    assert_eq!(body, [vec![b'a'; 5000], vec![b'b'; 5000], vec![b'c'; 5000]].concat());
    let (ok, body) = curl_as(&pki, port, "--http2", &[&url("/big")]);
    assert!(ok);
    assert!(body == big(), "the downloaded body differs ({} bytes)", body.len());
    // 1 MiB up, and back
    let upload: Vec<u8> = (0..server::MAX_BODY as u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    let file = pki.dir.join("upload.bin");
    std::fs::write(&file, &upload).unwrap();
    let (ok, body) = curl_as(&pki, port, "--http2", &["--data-binary", &format!("@{}", file.display()), "-H", "Content-Type: application/octet-stream", &url("/echo")]);
    assert!(ok);
    assert!(body == upload, "the echoed body differs ({} bytes)", body.len());
    assert_eq!(running.calls.load(Ordering::SeqCst), 1);
    assert_eq!(running.stopper.handshakes(), server::Handshakes::default());
    assert_eq!(running.stop(), Report { cut_off: 0, woken: true });
}

/// A client that connects and says a part of a record header, then nothing: a handshake that never ends.
fn stalled(address: SocketAddr) -> TcpStream {
    let mut stream = TcpStream::connect(address).unwrap();
    stream.set_read_timeout(Some(LIMIT)).unwrap();
    // a handshake record of 240 bytes, of which 20 come
    stream.write_all(&[22, 3, 1, 0, 240]).unwrap();
    stream.write_all(&[0; 20]).unwrap();
    stream
}

fn until_closed(stream: &mut TcpStream) -> Vec<u8> {
    let mut out = Vec::new();
    let _ = stream.read_to_end(&mut out);
    out
}

#[test]
fn a_client_that_stops_in_the_middle_of_the_handshake_does_not_keep_others_out_and_a_stop_cuts_it() {
    if !installed("curl") {
        return;
    }
    let Some(pki) = pki() else { return };
    let running = up(&pki);
    let port = running.address.port();
    let mut stuck: Vec<TcpStream> = (0..3).map(|_| stalled(running.address)).collect();
    // a real client is served meanwhile
    let (ok, body) = curl(&pki, port, &[&format!("https://localhost:{port}/hi")]);
    assert!(ok && body == b"hi");
    // a stop does not wait for the ten seconds of the handshake
    let begun = Instant::now();
    let report = running.stop();
    assert!(begun.elapsed() < Duration::from_secs(5), "{:?}", begun.elapsed());
    assert_eq!(report, Report { cut_off: 0, woken: true });
    for stream in &mut stuck {
        assert_eq!(until_closed(stream), b"", "the server says nothing to a client that has not finished a record");
    }
}

#[test]
fn with_max_handshakes_stalled_the_next_client_is_closed_at_once_and_served_when_they_have_gone() {
    if !installed("curl") {
        return;
    }
    let Some(pki) = pki() else { return };
    let running = up(&pki);
    let port = running.address.port();
    let stuck: Vec<TcpStream> = (0..server::MAX_HANDSHAKES).map(|_| stalled(running.address)).collect();
    // (the server may not have seen all of them yet: ask until one is turned away)
    let url = format!("https://localhost:{port}/hi");
    wait_for("a connection turned away", || {
        let (ok, _) = curl(&pki, port, &[&url]);
        !ok && running.stopper.handshakes().refused > 0
    });
    drop(stuck);
    wait_for("the places given back", || curl(&pki, port, &[&url]) == (true, b"hi".to_vec()));
    running.stop();
}

#[test]
fn accept_gives_up_at_its_deadline_even_when_the_client_says_nothing() {
    let Some(pki) = pki() else { return };
    let tls = Tls::from_pem_files(&pki.chain, &pki.key).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let silent = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (socket, _) = listener.accept().unwrap();
    let socket = Arc::new(socket);
    let begun = Instant::now();
    let error = tls.accept(&socket, begun + Duration::from_millis(300)).err().expect("no handshake with a silent client");
    assert_eq!(error.kind(), ErrorKind::TimedOut);
    assert!(begun.elapsed() >= Duration::from_millis(250) && begun.elapsed() < Duration::from_secs(5), "{:?}", begun.elapsed());
    // and a deadline that has passed is not waited for at all, whatever the socket's own timeout says
    socket.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let begun = Instant::now();
    assert_eq!(tls.accept(&socket, begun).err().unwrap().kind(), ErrorKind::TimedOut);
    assert!(begun.elapsed() < Duration::from_secs(5), "{:?}", begun.elapsed());
    drop(silent);
    // a total, not a wait for each read: a client that sends a byte every 100 ms is not waited for past it
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut trickler = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (socket, _) = listener.accept().unwrap();
    let socket = Arc::new(socket);
    let sender = std::thread::spawn(move || {
        // the head of a handshake record of 240 bytes, and then a byte at a time
        let mut bytes = vec![22, 3, 1, 0, 240];
        bytes.extend([0u8; 100]);
        for byte in bytes {
            if trickler.write_all(&[byte]).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    });
    let begun = Instant::now();
    let error = tls.accept(&socket, begun + Duration::from_millis(600)).err().expect("no handshake with a trickling client");
    assert_eq!(error.kind(), ErrorKind::TimedOut);
    assert!(begun.elapsed() >= Duration::from_millis(550) && begun.elapsed() < Duration::from_secs(3), "{:?}", begun.elapsed());
    drop(socket);
    sender.join().unwrap();
}

#[test]
fn plain_http_sent_to_a_tls_port_is_closed_and_counted() {
    let Some(pki) = pki() else { return };
    let running = up(&pki);
    let mut client = TcpStream::connect(running.address).unwrap();
    client.set_read_timeout(Some(LIMIT)).unwrap();
    client.write_all(b"GET /hi HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
    // (what it is told is in the test of a handshake that fails)
    until_closed(&mut client);
    wait_for("the failure counted", || running.stopper.handshakes().failed == 1);
    running.stop();
}

#[test]
fn a_handshake_that_fails_says_why_and_the_alert_of_the_peer_is_not_answered() {
    let Some(pki) = pki() else { return };
    let tls = Tls::from_pem_files(&pki.chain, &pki.key).unwrap();
    let accept = |bytes: &[u8]| {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        client.set_read_timeout(Some(LIMIT)).unwrap();
        client.write_all(bytes).unwrap();
        if bytes.is_empty() {
            client.shutdown(std::net::Shutdown::Write).unwrap();
        }
        let (socket, _) = listener.accept().unwrap();
        let socket = Arc::new(socket);
        let error = tls.accept(&socket, Instant::now() + LIMIT).err().expect("no handshake");
        drop(socket);
        (error, until_closed(&mut client))
    };
    // bytes that are no TLS: ours is the failure, and the client is told
    let (error, heard) = accept(b"GET / HTTP/1.1\r\n\r\n");
    assert_eq!(error.kind(), ErrorKind::InvalidData);
    assert!(error.to_string().starts_with("tls: "), "{error}");
    // (what the client is told is looked at in the test of ALPN)
    let _ = heard;
    // a plain alert (fatal, handshake_failure) from the client: its failure, and nothing is sent back
    let (error, heard) = accept(&[21, 3, 3, 0, 2, 2, 40]);
    assert_eq!(error.kind(), ErrorKind::ConnectionAborted);
    assert_eq!(heard, b"");
    // a client that goes without a word
    let (error, heard) = accept(b"");
    assert_eq!(error.kind(), ErrorKind::UnexpectedEof);
    assert_eq!(heard, b"");
}

#[test]
fn a_body_that_ends_with_the_connection_is_ended_by_a_close_notify_so_that_it_is_known_to_be_whole() {
    if !installed("curl") {
        return;
    }
    let Some(pki) = pki() else { return };
    let running = up(&pki);
    let port = running.address.port();
    // HTTP/1.0 has no chunks: the body is as long as the connection lasts, and curl takes a connection that ends
    // with no `close_notify` for a cut body
    let (ok, body) = curl(&pki, port, &["--http1.0", &format!("https://localhost:{port}/stream")]);
    let want: Vec<u8> = (0..3u8).flat_map(|i| vec![b'a' + i; 5000]).collect();
    assert!(ok, "curl: {}", String::from_utf8_lossy(&body));
    assert!(body == want, "{} bytes", body.len());
    // (the curl of macOS does not say that the `close_notify` is missing; `s_client` does, by its exit status)
    let (ok, out) = s_client(&pki, port, &[], b"GET /stream HTTP/1.0\r\nHost: localhost\r\n\r\n");
    assert!(ok && out.contains(std::str::from_utf8(&want).unwrap()), "{out}");
    running.stop();
}

#[test]
fn an_answer_that_breaks_off_ends_with_no_close_notify_so_that_it_is_not_taken_for_whole() {
    let Some(pki) = pki() else { return };
    let running = up(&pki);
    let port = running.address.port();
    // (`s_client` says `closed` after a `close_notify`, and that the end was unexpected without one)
    for (request, whole) in [
        ("GET /stream HTTP/1.0\r\n\r\n", true),
        ("GET /broken HTTP/1.0\r\n\r\n", false),
        ("GET /broken-to-close HTTP/1.1\r\nHost: localhost\r\n\r\n", false),
    ] {
        let (ok, out) = s_client(&pki, port, &[], request.as_bytes());
        // What was sent before the fault arrives in each case; only the end differs.
        assert!(out.contains(if whole { "ccccc" } else { "half" }), "{request}: {out}");
        assert_eq!(ok, whole, "{request}: {out}");
    }
    running.stop();
}

/// What a TLS server that echoes nothing saw of one connection: the bytes, and how its reading ended.
type Seen = (Vec<u8>, io::Result<usize>);

/// A server that makes one `TlsStream` of the first connection and reads it to its end. `heard` gets a line for
/// each read that returned data.
fn reader(pki: &Pki) -> (u16, mpsc::Receiver<()>, JoinHandle<Seen>) {
    let tls = Tls::from_pem_files(&pki.chain, &pki.key).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (heard, heard_rx) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        let socket = Arc::new(socket);
        let mut stream = tls.accept(&socket, Instant::now() + LIMIT).unwrap();
        let (mut data, mut buf) = (Vec::new(), [0u8; 100]);
        loop {
            match stream.read(&mut buf) {
                Ok(0) => return (data, Ok(0)),
                Ok(n) => {
                    data.extend_from_slice(&buf[..n]);
                    let _ = heard.send(());
                }
                Err(e) => return (data, Err(e)),
            }
        }
    });
    (port, heard_rx, thread)
}

#[test]
fn a_read_ends_with_zero_only_after_close_notify_and_a_connection_that_just_goes_is_an_unexpected_eof() {
    let Some(pki) = pki() else { return };
    // the client says goodbye: at the end of its input `s_client` sends a `close_notify` (`-quiet` and `-ign_eof`
    // would not). Its input ends after the server has read the line, so the goodbye comes on its own (the test
    // below has it in the flight of the `Finished`).
    let (port, heard, thread) = reader(&pki);
    let mut client = Command::new("openssl")
        .args(["s_client", "-connect", &format!("127.0.0.1:{port}"), "-CAfile"])
        .arg(&pki.ca)
        .args(["-servername", "localhost"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = client.stdin.take().unwrap();
    stdin.write_all(b"hello\n").unwrap();
    heard.recv_timeout(LIMIT).unwrap();
    drop(stdin);
    let (data, end) = thread.join().unwrap();
    assert_eq!(data, b"hello\n");
    assert_eq!(end.unwrap(), 0);
    let _ = client.wait();
    // the client is killed after it has sent: its socket closes, and nothing says that it was the end
    let (port, heard, thread) = reader(&pki);
    let mut client = Command::new("openssl")
        .args(["s_client", "-quiet", "-ign_eof", "-connect", &format!("127.0.0.1:{port}"), "-CAfile"])
        .arg(&pki.ca)
        .args(["-servername", "localhost"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = client.stdin.take().unwrap();
    stdin.write_all(b"hello\n").unwrap();
    heard.recv_timeout(LIMIT).unwrap();
    client.kill().unwrap();
    let _ = client.wait();
    drop(stdin);
    let (data, end) = thread.join().unwrap();
    assert_eq!(data, b"hello\n");
    assert_eq!(end.unwrap_err().kind(), ErrorKind::UnexpectedEof);
}

#[test]
fn a_request_cut_off_in_its_body_never_reaches_the_handler_and_the_connection_ends() {
    let Some(pki) = pki() else { return };
    let running = up(&pki);
    let mut client = Command::new("openssl")
        .args(["s_client", "-quiet", "-ign_eof", "-connect", &format!("127.0.0.1:{}", running.address.port()), "-CAfile"])
        .arg(&pki.ca)
        .args(["-servername", "localhost"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = client.stdin.take().unwrap();
    // 100,000 bytes promised, 10 sent, and the connection is dropped
    stdin.write_all(b"POST /echo HTTP/1.1\r\nHost: localhost\r\nContent-Length: 100000\r\n\r\n0123456789").unwrap();
    stdin.flush().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    client.kill().unwrap();
    let _ = client.wait();
    drop(stdin);
    let begun = Instant::now();
    let report = running.stopper.stop(Duration::from_secs(20));
    running.served.join().unwrap().unwrap();
    assert_eq!(report, Report { cut_off: 0, woken: true }, "the cut connection was still open at the deadline");
    assert!(begun.elapsed() < Duration::from_secs(10), "{:?}", begun.elapsed());
    assert_eq!(running.calls.load(Ordering::SeqCst), 0, "a body that was cut reached the handler");
}

/// Forwards one connection to `target`. From the first protected record of the client on (type 23: in TLS 1.3 that
/// is its `Finished` and all that follows), each record is passed in two parts with `pause` between them.
fn relay(target: SocketAddr, pause: Duration) -> (SocketAddr, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let thread = std::thread::spawn(move || {
        let (mut client, _) = listener.accept().unwrap();
        let mut server = TcpStream::connect(target).unwrap();
        let (mut from_server, mut to_client) = (server.try_clone().unwrap(), client.try_clone().unwrap());
        let back = std::thread::spawn(move || {
            let _ = io::copy(&mut from_server, &mut to_client);
            let _ = to_client.shutdown(std::net::Shutdown::Write);
        });
        let mut protected = false;
        'records: loop {
            let mut header = [0u8; 5];
            if client.read_exact(&mut header).is_err() {
                break;
            }
            let length = u16::from_be_bytes([header[3], header[4]]) as usize;
            let mut body = vec![0u8; length];
            if client.read_exact(&mut body).is_err() {
                break;
            }
            protected |= header[0] == 23;
            let mut record = header.to_vec();
            record.extend(body);
            let parts: Vec<&[u8]> = if protected { vec![&record[..7.min(record.len())], &record[7.min(record.len())..]] } else { vec![&record[..]] };
            for part in parts {
                if protected {
                    std::thread::sleep(pause);
                }
                if server.write_all(part).is_err() {
                    break 'records;
                }
            }
        }
        let _ = server.shutdown(std::net::Shutdown::Write);
        let _ = back.join();
    });
    (address, thread)
}

/// A relay that joins the first record that the client sends under the keys (its `Finished`) and the one after it
/// into one write, so that the server finds both in one read.
fn relay_joining(target: SocketAddr) -> (SocketAddr, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let thread = std::thread::spawn(move || {
        let (mut client, _) = listener.accept().unwrap();
        let mut server = TcpStream::connect(target).unwrap();
        let (mut from_server, mut to_client) = (server.try_clone().unwrap(), client.try_clone().unwrap());
        let back = std::thread::spawn(move || {
            let _ = io::copy(&mut from_server, &mut to_client);
            let _ = to_client.shutdown(std::net::Shutdown::Write);
        });
        let record = |client: &mut TcpStream| -> Option<Vec<u8>> {
            let mut header = [0u8; 5];
            client.read_exact(&mut header).ok()?;
            let mut body = vec![0u8; u16::from_be_bytes([header[3], header[4]]) as usize];
            client.read_exact(&mut body).ok()?;
            let mut all = header.to_vec();
            all.extend(body);
            Some(all)
        };
        let mut held: Option<Vec<u8>> = None;
        let mut joined = false;
        while let Some(mut next) = record(&mut client) {
            if let Some(mut first) = held.take() {
                first.append(&mut next);
                next = first;
                joined = true;
            } else if next[0] == 23 && !joined {
                held = Some(next);
                continue;
            }
            if server.write_all(&next).is_err() {
                break;
            }
        }
        if let Some(rest) = held {
            let _ = server.write_all(&rest);
        }
        let _ = server.shutdown(std::net::Shutdown::Write);
        let _ = back.join();
    });
    (address, thread)
}

#[test]
fn a_client_that_says_close_notify_with_its_finished_has_not_made_a_connection() {
    let Some(pki) = pki() else { return };
    let tls = Tls::from_pem_files(&pki.chain, &pki.key).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let (relay, relayed) = relay_joining(listener.local_addr().unwrap());
    // (an empty input: `s_client` sends its `close_notify` as soon as it has finished the handshake)
    let client = Command::new("openssl")
        .args(["s_client", "-connect", &relay.to_string(), "-CAfile"])
        .arg(&pki.ca)
        .args(["-servername", "localhost"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let (socket, _) = listener.accept().unwrap();
    let socket = Arc::new(socket);
    let error = tls.accept(&socket, Instant::now() + LIMIT).err().expect("a client that has left is not a connection");
    assert_eq!(error.kind(), ErrorKind::UnexpectedEof, "{error}");
    drop(socket);
    let mut client = client;
    let _ = client.kill();
    let _ = client.wait();
    relayed.join().unwrap();
}

/// A relay that holds what the client sends under the keys (its `Finished` and all after it) until the client has
/// ended its side, and then passes it in one write: the server finds the `Finished`, the data and the
/// `close_notify` in one read.
fn relay_holding(target: SocketAddr) -> (SocketAddr, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let thread = std::thread::spawn(move || {
        let (mut client, _) = listener.accept().unwrap();
        let mut server = TcpStream::connect(target).unwrap();
        let (mut from_server, mut to_client) = (server.try_clone().unwrap(), client.try_clone().unwrap());
        let back = std::thread::spawn(move || {
            let _ = io::copy(&mut from_server, &mut to_client);
            let _ = to_client.shutdown(std::net::Shutdown::Write);
        });
        let mut held = Vec::new();
        loop {
            let mut record = vec![0u8; 5];
            if client.read_exact(&mut record).is_err() {
                break;
            }
            record.resize(5 + u16::from_be_bytes([record[3], record[4]]) as usize, 0);
            if client.read_exact(&mut record[5..]).is_err() {
                break;
            }
            if held.is_empty() && record[0] != 23 {
                if server.write_all(&record).is_err() {
                    break;
                }
            } else {
                held.extend(record);
            }
        }
        let _ = server.write_all(&held);
        let _ = server.shutdown(std::net::Shutdown::Write);
        let _ = back.join();
    });
    (address, thread)
}

#[test]
fn a_client_that_sends_and_closes_its_side_with_its_finished_is_read_to_the_end() {
    let Some(pki) = pki() else { return };
    let (port, _, thread) = reader(&pki);
    let (relay, relayed) = relay_holding(SocketAddr::from(([127, 0, 0, 1], port)));
    // (`s_client` sends the line, and at the end of its input a `close_notify`, and ends its side; the relay holds
    // them and the `Finished` until then. TLS 1.3 lets a client close its side at once, RFC 8446 section 6.1.)
    let mut client = Command::new("openssl")
        .args(["s_client", "-connect", &relay.to_string(), "-CAfile"])
        .arg(&pki.ca)
        .args(["-servername", "localhost"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    client.stdin.take().unwrap().write_all(b"hello\n").unwrap();
    let (data, end) = thread.join().unwrap();
    assert_eq!(data, b"hello\n");
    assert_eq!(end.unwrap(), 0);
    let _ = client.wait();
    relayed.join().unwrap();
}

/// The first connection to a listener, accepted by `tls` directly: whether its stream says that it speaks HTTP/2.
/// The client is `s_client` with `alpn`, through `relay_holding` when `closing` (it ends its side in the flight of
/// its `Finished`, so that `Status` says `Closing` and not `Connected`).
fn chosen_http2(pki: &Pki, alpn: &str, closing: bool) -> bool {
    let tls = Tls::from_pem_files(&pki.chain, &pki.key).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let thread = std::thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        let socket = Arc::new(socket);
        let mut stream = tls.accept(&socket, Instant::now() + LIMIT).unwrap();
        let mut hello = [0u8; 6];
        assert_eq!(stream.read(&mut hello).unwrap(), 6);
        tls.speaks_http2(&stream)
    });
    let server = SocketAddr::from(([127, 0, 0, 1], port));
    let (through, relayed) = if closing { relay_holding(server) } else { (server, std::thread::spawn(|| {})) };
    let mut client = Command::new("openssl")
        .args(["s_client", "-connect", &through.to_string(), "-servername", "localhost", "-alpn", alpn, "-CAfile"])
        .arg(&pki.ca)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    client.stdin.take().unwrap().write_all(b"hello\n").unwrap();
    let chosen = thread.join().unwrap();
    let _ = client.wait();
    relayed.join().unwrap();
    chosen
}

#[test]
fn a_stream_says_it_speaks_http_2_when_alpn_chose_h2_also_when_the_client_closed_in_its_last_flight() {
    let Some(pki) = pki() else { return };
    for closing in [false, true] {
        assert!(chosen_http2(&pki, "h2,http/1.1", closing), "closing: {closing}");
        assert!(!chosen_http2(&pki, "http/1.1", closing), "closing: {closing}");
    }
}

/// `Tls` that counts the reads of its streams that ended in a timeout.
struct Counting {
    tls: Tls,
    timeouts: Arc<AtomicUsize>,
}

struct Counted {
    inner: TlsStream,
    timeouts: Arc<AtomicUsize>,
}

impl Read for Counted {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let result = self.inner.read(buf);
        if matches!(&result, Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock)) {
            self.timeouts.fetch_add(1, Ordering::SeqCst);
        }
        result
    }
}

impl Wire for Counted {
    fn set_read_timeout(&self, wait: Option<Duration>) -> io::Result<()> {
        self.inner.set_read_timeout(wait)
    }

    fn set_write_timeout(&self, wait: Option<Duration>) -> io::Result<()> {
        self.inner.set_write_timeout(wait)
    }
}

impl Write for Counted {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.inner.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

impl Transport for Counting {
    type Stream = Counted;
    const RAW: bool = false;

    fn accept(&self, socket: &Arc<TcpStream>, deadline: Instant) -> io::Result<Counted> {
        Ok(Counted { inner: self.tls.accept(socket, deadline)?, timeouts: Arc::clone(&self.timeouts) })
    }

    fn is_secure(&self) -> bool {
        true
    }

    fn abandon(&self, stream: Counted) {
        self.tls.abandon(stream.inner);
    }
}

#[test]
fn a_read_that_times_out_in_the_middle_of_a_record_loses_nothing_when_it_is_made_again() {
    if !installed("curl") {
        return;
    }
    let Some(pki) = pki() else { return };
    let timeouts = Arc::new(AtomicUsize::new(0));
    let transport = Counting { tls: Tls::from_pem_files(&pki.chain, &pki.key).unwrap(), timeouts: Arc::clone(&timeouts) };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let counting = Server::with_transport(listener, transport).unwrap();
    let stopper = counting.stopper();
    let router = routes(Arc::clone(&calls));
    let served = std::thread::spawn(move || counting.serve(router));
    let running = Up { address, stopper, served, calls };
    // each record of the request is cut in two with 120 ms between the parts, more than the 50 ms that the
    // server waits for the first byte of a request: its read times out with half a record in hand
    let (through, relayed) = relay(running.address, Duration::from_millis(120));
    let port = through.port();
    let upload: Vec<u8> = (0..70_000u32).map(|i| (i % 253) as u8).collect();
    let file = pki.dir.join("upload.bin");
    std::fs::write(&file, &upload).unwrap();
    let (ok, body) = curl(&pki, port, &["--data-binary", &format!("@{}", file.display()), &format!("https://localhost:{port}/echo")]);
    assert!(ok);
    assert!(body == upload, "the echoed body differs ({} bytes)", body.len());
    assert_eq!(running.calls.load(Ordering::SeqCst), 1);
    // (the reads that the pauses made time out: the server waits 50 ms for the first byte of a request)
    assert!(timeouts.load(Ordering::SeqCst) >= 2, "{} reads timed out", timeouts.load(Ordering::SeqCst));
    relayed.join().unwrap();
    assert_eq!(running.stop(), Report { cut_off: 0, woken: true });
}

#[test]
fn the_chain_and_the_key_are_checked_together_and_every_fault_in_them_is_named() {
    let Some(pki) = pki() else { return };
    let chain = std::fs::read_to_string(&pki.chain).unwrap();
    let key = std::fs::read_to_string(&pki.key).unwrap();
    assert!(Tls::from_pem(&chain, &key).is_ok());
    // a clone is the same chain (and it is what the server shares between its connections)
    let tls = Tls::from_pem(&chain, &key).unwrap();
    assert!(Arc::ptr_eq(&tls.config, &tls.clone().config));
    assert!(server(TcpListener::bind("127.0.0.1:0").unwrap(), tls).unwrap().is_secure());
    // another key
    openssl_in(&pki.dir, &["ecparam", "-name", "prime256v1", "-genkey", "-noout", "-out", "other.pem"]);
    let other = std::fs::read_to_string(pki.dir.join("other.pem")).unwrap();
    assert_eq!(Tls::from_pem(&chain, &other).err(), Some(ConfigError::KeyDoesNotMatch));
    // an encrypted key, one of another kind, none, no certificate
    openssl_in(&pki.dir, &["pkcs8", "-topk8", "-in", "key.pem", "-out", "enc.pem", "-passout", "pass:secret"]);
    let encrypted = std::fs::read_to_string(pki.dir.join("enc.pem")).unwrap();
    assert_eq!(Tls::from_pem(&chain, &encrypted).err(), Some(ConfigError::Pem(PemError::Encrypted)));
    openssl_in(&pki.dir, &["genpkey", "-algorithm", "ed25519", "-out", "ed.pem"]);
    let ed = std::fs::read_to_string(pki.dir.join("ed.pem")).unwrap();
    assert_eq!(Tls::from_pem(&chain, &ed).err(), Some(ConfigError::Pem(PemError::Unsupported("Ed25519 key".into()))));
    assert_eq!(Tls::from_pem(&chain, "").err(), Some(ConfigError::Pem(PemError::NoBlock("PRIVATE KEY"))));
    assert_eq!(Tls::from_pem("", &key).err(), Some(ConfigError::Pem(PemError::NoBlock("CERTIFICATE"))));
    // the key of the CA is not the key of the leaf: the order of the chain matters
    let reversed: String = pem::certificates(&chain).unwrap().iter().rev().map(|der| format!("-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n", base64(der))).collect();
    assert_eq!(Tls::from_pem(&reversed, &key).err(), Some(ConfigError::KeyDoesNotMatch));
    // too long a chain
    let leaf = pem::certificates(&chain).unwrap().remove(0);
    let many = vec![leaf.clone(); MAX_CHAIN / leaf.len() + 2];
    assert_eq!(Tls::new(many, pem::p256_key(&key).unwrap()).err(), Some(ConfigError::ChainTooBig));
    // files
    let files = |c: &str, k: &str| Tls::from_pem_files(&pki.dir.join(c), &pki.dir.join(k)).err();
    assert!(files("chain.pem", "key.pem").is_none());
    assert_eq!(files("none.pem", "key.pem"), Some(ConfigError::Read(ErrorKind::NotFound, pki.dir.join("none.pem"))));
    assert_eq!(files("chain.pem", "none.pem"), Some(ConfigError::Read(ErrorKind::NotFound, pki.dir.join("none.pem"))));
    std::fs::write(pki.dir.join("large.pem"), vec![b'#'; MAX_PEM_FILE as usize + 1]).unwrap();
    assert_eq!(files("large.pem", "key.pem"), Some(ConfigError::Read(ErrorKind::InvalidData, pki.dir.join("large.pem"))));
    std::fs::write(pki.dir.join("exact.pem"), format!("{chain}{}", "#".repeat(MAX_PEM_FILE as usize - chain.len()))).unwrap();
    assert!(files("exact.pem", "key.pem").is_none(), "a file of exactly the largest size is read");
    std::fs::write(pki.dir.join("binary.pem"), [0xff, 0xfe]).unwrap();
    assert_eq!(files("binary.pem", "key.pem"), Some(ConfigError::Read(ErrorKind::InvalidData, pki.dir.join("binary.pem"))));
    // every error says what is wrong, and names no key
    for error in [ConfigError::KeyDoesNotMatch, ConfigError::ChainTooBig, ConfigError::Pem(PemError::Encrypted), ConfigError::Read(ErrorKind::NotFound, "x.pem".into())] {
        assert!(!error.to_string().is_empty());
    }
    assert_eq!(ConfigError::Read(ErrorKind::NotFound, "x.pem".into()).to_string(), "cannot read x.pem: entity not found");
}

/// Standard base64 with padding, in lines of 64, for building a PEM block in a test.
fn base64(bytes: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for group in bytes.chunks(3) {
        let n = group.iter().enumerate().fold(0u32, |n, (i, b)| n | (*b as u32) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= group.len() { A[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out.as_bytes().chunks(64).map(|line| std::str::from_utf8(line).unwrap()).collect::<Vec<_>>().join("\n")
}

/// A relay that holds what the client sends under the keys until it has `enough` bytes, and then passes them in one
/// write: the server gives its last answer with most of them unread. The thread returns how that write went, and how
/// the server's side ended.
fn relay_flooding(target: SocketAddr, enough: usize) -> (SocketAddr, JoinHandle<(io::Result<()>, io::Result<()>)>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let thread = std::thread::spawn(move || {
        let (mut client, _) = listener.accept().unwrap();
        let mut server = TcpStream::connect(target).unwrap();
        server.set_read_timeout(Some(LIMIT)).unwrap();
        let (mut from_server, mut to_client) = (server.try_clone().unwrap(), client.try_clone().unwrap());
        let back = std::thread::spawn(move || {
            let mut chunk = [0u8; 4096];
            let end = loop {
                match from_server.read(&mut chunk) {
                    Ok(0) => break Ok(()),
                    Ok(n) => {
                        let _ = to_client.write_all(&chunk[..n]);
                    }
                    Err(e) if e.kind() == ErrorKind::Interrupted => {}
                    Err(e) => break Err(e),
                }
            };
            let _ = to_client.shutdown(std::net::Shutdown::Write);
            end
        });
        let mut held = Vec::new();
        while held.len() < enough {
            let mut record = vec![0u8; 5];
            client.read_exact(&mut record).unwrap();
            record.resize(5 + u16::from_be_bytes([record[3], record[4]]) as usize, 0);
            client.read_exact(&mut record[5..]).unwrap();
            if held.is_empty() && record[0] != 23 {
                server.write_all(&record).unwrap();
            } else {
                held.extend(record);
            }
        }
        let sent = server.write_all(&held);
        // (what the client still sends is read here, so that its own end is no reset either)
        let _ = io::copy(&mut client, &mut io::sink());
        (sent, back.join().unwrap())
    });
    (address, thread)
}

#[test]
fn the_last_answer_over_tls_arrives_whole_with_its_close_notify_while_the_client_still_sends() {
    let Some(pki) = pki() else { return };
    let running = up(&pki);
    // An error (no `Host`) and more behind it than the socket holds; and the same bytes where HTTP/2 was agreed on,
    // which are no preface, so that the server gives the connection up.
    let input = [b"GET /hi HTTP/1.1\r\n\r\n".as_slice(), &vec![b'x'; 1024 * 1024]].concat();
    for (alpn, answer) in [("http/1.1", "HTTP/1.1 400 "), ("h2", "ALPN protocol: h2")] {
        let (relay, relayed) = relay_flooding(running.address, input.len());
        let (_, out) = s_client(&pki, relay.port(), &["-alpn", alpn], &input);
        let (sent, end) = relayed.join().unwrap();
        assert!(sent.is_ok() && end.is_ok(), "{alpn}: the server reset the connection: {sent:?}, {end:?}");
        assert!(out.contains(answer), "{alpn}: {out}");
        // (`s_client` says `closed` after a `close_notify`, and `read:errno` after an end without one)
        assert!(out.contains("closed") && !out.contains("errno"), "{alpn}: {out}");
    }
    assert_eq!(running.stop(), Report { cut_off: 0, woken: true });
}
