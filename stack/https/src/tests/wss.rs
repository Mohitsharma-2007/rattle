//! A WebSocket upgrade over TLS (`wss`, the server side): a route answers `101` and the stream that it is handed is
//! the `TlsStream`. The client is `openssl s_client` as a bare TLS pipe, with the WebSocket client of `ws` on top, so
//! that nothing in this repository made both ends. Where `openssl` is not installed the tests print why and pass.
//!
//! The last test is the same route over HTTP/2 (RFC 8441): ALPN picks `h2`, and the WebSocket is one stream of the
//! connection, with a request beside it. Its HTTP/2 client is written out here, frame by frame, with none of the
//! code that the server uses.

use super::*;
use std::process::ChildStdin;
use std::process::ChildStdout;
use std::sync::Mutex;
use ws::blocking::Socket;
use ws::close::CloseCode;
use ws::connection::Connection;
use ws::decode::{Limits, Message};
use ws::handshake::{accept, Opening};

/// `GET /echo` switches to a WebSocket that sends each message back until the client closes; `GET /hi` is plain.
fn router() -> Router<Handler> {
    let echo = |call: &Call| match accept(call.request, &[]) {
        Ok(handshake) => handshake.response().switching(|stream, early| {
            let mut socket = Socket::new(stream, Connection::server(Limits::new(1 << 22)), early);
            while let Ok(Some(message)) = socket.recv() {
                let sent = match message {
                    Message::Text(text) => socket.send_text(&text),
                    Message::Binary(data) => socket.send_binary(&data),
                };
                if sent.is_err() {
                    return;
                }
            }
        }),
        Err(_) => Response::text(400, "not a websocket"),
    };
    Router::new()
        .route("GET", "/echo", Box::new(echo) as Handler)
        .route("GET", "/hi", Box::new(|_: &Call| Response::text(200, "hi")) as Handler)
}

fn start(pki: &Pki) -> Up {
    let tls = Tls::from_pem_files(&pki.chain, &pki.key).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let running = server(listener, tls).unwrap();
    let stopper = running.stopper();
    Up { address, stopper, served: std::thread::spawn(move || running.serve(router())), calls: Arc::new(AtomicUsize::new(0)) }
}

/// The two ends of a pipe to `openssl s_client`: what is written goes to the server, what is read comes from it.
struct Pipe {
    to: ChildStdin,
    from: ChildStdout,
}

impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.from.read(buf)
    }
}

impl Write for Pipe {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.to.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.to.flush()
    }
}

/// `openssl s_client` connected to `port`, killed after `LIMIT` whatever happens (a hung test must not hang the run).
fn tls_pipe(pki: &Pki, port: u16) -> (Pipe, Arc<Mutex<Child>>) {
    tls_pipe_with(pki, port, &[])
}

/// The same, with more arguments (`-alpn h2`).
fn tls_pipe_with(pki: &Pki, port: u16, more: &[&str]) -> (Pipe, Arc<Mutex<Child>>) {
    let mut child = Command::new("openssl")
        .args(["s_client", "-quiet", "-connect", &format!("127.0.0.1:{port}"), "-servername", "localhost", "-CAfile"])
        .arg(&pki.ca)
        .args(["-verify_return_error", "-verify_hostname", "localhost", "-tls1_3"])
        .args(more)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("openssl s_client starts");
    let pipe = Pipe { to: child.stdin.take().unwrap(), from: child.stdout.take().unwrap() };
    let child = Arc::new(Mutex::new(child));
    let watched = Arc::clone(&child);
    std::thread::spawn(move || {
        std::thread::sleep(LIMIT);
        let _ = watched.lock().unwrap().kill();
    });
    (pipe, child)
}

/// The upgrade of RFC 6455 over `pipe`: the head of the answer, and a WebSocket client on top of the pipe.
fn upgrade(mut pipe: Pipe, port: u16, target: &str) -> (u16, Option<Socket<Pipe>>) {
    let opening = Opening::new([7; 16], &[]).unwrap();
    pipe.write_all(&opening.request(&format!("localhost:{port}"), target, &[]).unwrap()).unwrap();
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0u8];
        if pipe.read(&mut byte).unwrap() == 0 {
            panic!("the answer ended inside its head: {}", String::from_utf8_lossy(&head));
        }
        head.push(byte[0]);
    }
    let text = String::from_utf8(head).unwrap();
    let status: u16 = text.split(' ').nth(1).unwrap().parse().unwrap();
    let headers: Vec<(String, String)> =
        text.lines().skip(1).filter_map(|line| line.split_once(':')).map(|(n, v)| (n.trim().to_string(), v.trim().to_string())).collect();
    if status != 101 {
        return (status, None);
    }
    assert_eq!(opening.check(status, &headers), Ok(None), "{text}");
    let mut count = 0u32;
    let keys = Box::new(move || {
        count += 1;
        count.to_le_bytes()
    });
    (status, Some(Socket::new(pipe, Connection::client(Limits::new(1 << 22), keys), Vec::new())))
}

#[test]
fn a_websocket_upgrade_over_tls_echoes_text_and_a_large_binary_message_both_ways_and_closes_cleanly() {
    if !installed("openssl") {
        return;
    }
    let Some(pki) = pki() else { return };
    let running = start(&pki);
    let port = running.address.port();
    let (pipe, child) = tls_pipe(&pki, port);
    let (status, socket) = upgrade(pipe, port, "/echo");
    assert_eq!(status, 101);
    let mut socket = socket.unwrap();
    socket.send_text("hello over tls").unwrap();
    assert_eq!(socket.recv().unwrap(), Some(Message::Text("hello over tls".into())));
    socket.send_text("grüße \u{1F980}").unwrap();
    assert_eq!(socket.recv().unwrap(), Some(Message::Text("grüße \u{1F980}".into())));
    // 300,000 bytes are about 19 TLS records each way, and the same bytes come back
    let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8 ^ (i / 4093) as u8).collect();
    socket.send_binary(&data).unwrap();
    assert!(socket.recv().unwrap() == Some(Message::Binary(data)), "the large message came back different");
    // an empty message, and one more after it: the stream is still in step
    socket.send_binary(&[]).unwrap();
    assert_eq!(socket.recv().unwrap(), Some(Message::Binary(Vec::new())));
    socket.send_text("last").unwrap();
    assert_eq!(socket.recv().unwrap(), Some(Message::Text("last".into())));
    // the closing handshake of the WebSocket (that the connection then ends with a `close_notify` is the test of
    // the stream's end, above)
    socket.close(CloseCode::NORMAL, "").unwrap();
    drop(socket);
    let _ = child.lock().unwrap().wait();
    let report = running.stop();
    assert_eq!(report.cut_off, 0);
}

#[test]
fn a_route_that_does_not_switch_answers_over_tls_and_the_connection_is_plain_http() {
    if !installed("openssl") {
        return;
    }
    let Some(pki) = pki() else { return };
    let running = start(&pki);
    let port = running.address.port();
    // `/hi` answers 200 to an upgrade request: that is no switch, and the connection stays plain HTTP
    let (pipe, child) = tls_pipe(&pki, port);
    let (status, socket) = upgrade(pipe, port, "/hi");
    assert_eq!(status, 200);
    assert!(socket.is_none());
    let _ = child.lock().unwrap().kill();
    let _ = child.lock().unwrap().wait();
    running.stop();
}

#[test]
fn a_switched_connection_over_tls_waits_for_a_silent_client_until_a_stop_cuts_it_at_its_deadline() {
    if !installed("openssl") {
        return;
    }
    let Some(pki) = pki() else { return };
    let running = start(&pki);
    let port = running.address.port();
    let (pipe, child) = tls_pipe(&pki, port);
    let (_, socket) = upgrade(pipe, port, "/echo");
    let mut socket = socket.unwrap();
    socket.send_text("up").unwrap();
    assert_eq!(socket.recv().unwrap(), Some(Message::Text("up".into())));
    // the client says nothing more, for longer than the 50 ms tick that the server reads with while it waits for a
    // request (a `101` takes that timeout off); the stop then does not wait for it for ever
    std::thread::sleep(Duration::from_millis(400));
    let begun = Instant::now();
    let report = running.stopper.stop(Duration::from_millis(300));
    running.served.join().unwrap().unwrap();
    assert_eq!(report.cut_off, 1);
    assert!(begun.elapsed() < Duration::from_secs(10), "{:?}", begun.elapsed());
    // the client sees the connection end (an `Ok(None)` or an error, not a wait for ever)
    assert!(!matches!(socket.recv(), Ok(Some(_))));
    drop(socket);
    let _ = child.lock().unwrap().wait();
}

// ---------------------------------------------------------------------------
// Over HTTP/2 (RFC 8441).
// ---------------------------------------------------------------------------

/// One frame of HTTP/2: type, flags, stream, payload (RFC 9113 section 4.1).
fn h2_frame(kind: u8, flags: u8, stream: u32, payload: &[u8]) -> Vec<u8> {
    let mut frame = (payload.len() as u32).to_be_bytes()[1..].to_vec();
    frame.extend([kind, flags]);
    frame.extend(stream.to_be_bytes());
    frame.extend(payload);
    frame
}

/// A header block of literal fields that are not indexed, with no Huffman coding (RFC 7541 section 6.2.2).
fn h2_block(fields: &[(&str, &str)]) -> Vec<u8> {
    let mut block = Vec::new();
    for (name, value) in fields {
        assert!(name.len() < 127 && value.len() < 127);
        block.push(0);
        block.push(name.len() as u8);
        block.extend(name.as_bytes());
        block.push(value.len() as u8);
        block.extend(value.as_bytes());
    }
    block
}

const DATA: u8 = 0;
const HEADERS: u8 = 1;
const RST_STREAM: u8 = 3;
const SETTINGS: u8 = 4;
const PING: u8 = 6;
const GOAWAY: u8 = 7;
const END_STREAM: u8 = 1;
const END_HEADERS: u8 = 4;
const ACK: u8 = 1;

/// Stream 1 of an HTTP/2 connection as a stream of bytes, which is what a WebSocket over HTTP/2 is: what is written
/// goes out as its DATA, what is read is its DATA. The frames of other streams are kept in `beside`. It gives the
/// server's bytes back to both windows as they come, and sends less in all than the server's first windows hold.
struct Tunnel {
    pipe: Pipe,
    inbound: std::collections::VecDeque<u8>,
    ended: bool,
    /// The setting of RFC 8441, if the server's SETTINGS had it.
    may_connect: Option<u32>,
    beside: Vec<(u8, u8, u32, Vec<u8>)>,
}

impl Tunnel {
    /// Reads one frame and does what a client must.
    fn step(&mut self) -> io::Result<(u8, u8, u32)> {
        let mut head = [0u8; 9];
        self.pipe.from.read_exact(&mut head)?;
        let mut payload = vec![0u8; u32::from_be_bytes([0, head[0], head[1], head[2]]) as usize];
        self.pipe.from.read_exact(&mut payload)?;
        let (kind, flags, stream) = (head[3], head[4], u32::from_be_bytes([head[5], head[6], head[7], head[8]]));
        match kind {
            SETTINGS if flags & ACK == 0 => {
                for entry in payload.chunks(6) {
                    if entry[..2] == [0, 8] {
                        self.may_connect = Some(u32::from_be_bytes([entry[2], entry[3], entry[4], entry[5]]));
                    }
                }
                self.pipe.write_all(&h2_frame(SETTINGS, ACK, 0, &[]))?;
            }
            PING if flags & ACK == 0 => self.pipe.write_all(&h2_frame(PING, ACK, 0, &payload))?,
            DATA => {
                if !payload.is_empty() {
                    let back = (payload.len() as u32).to_be_bytes();
                    self.pipe.write_all(&h2_frame(8, 0, 0, &back))?;
                    if flags & END_STREAM == 0 {
                        self.pipe.write_all(&h2_frame(8, 0, stream, &back))?;
                    }
                }
                if stream == 1 {
                    self.inbound.extend(&payload);
                    self.ended |= flags & END_STREAM != 0;
                } else {
                    self.beside.push((kind, flags, stream, payload));
                }
            }
            RST_STREAM if stream == 1 => return Err(io::Error::other(format!("the stream was reset: {payload:?}"))),
            GOAWAY => return Err(io::Error::other(format!("the connection was given up: {payload:?}"))),
            HEADERS | RST_STREAM => self.beside.push((kind, flags, stream, payload)),
            _ => {}
        }
        self.pipe.flush()?;
        Ok((kind, flags, stream))
    }
}

impl Read for Tunnel {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.inbound.is_empty() && !self.ended {
            self.step()?;
        }
        let n = buf.len().min(self.inbound.len());
        for (to, from) in buf.iter_mut().zip(self.inbound.drain(..n)) {
            *to = from;
        }
        Ok(n)
    }
}

impl Write for Tunnel {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        // (16,384 bytes are the largest frame that a server must take.)
        let n = buf.len().min(16_384);
        self.pipe.write_all(&h2_frame(DATA, 0, 1, &buf[..n]))?;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.pipe.flush()
    }
}

#[test]
fn a_websocket_over_http2_and_tls_echoes_on_one_stream_with_a_request_beside_it() {
    if !installed("openssl") {
        return;
    }
    let Some(pki) = pki() else { return };
    let running = start(&pki);
    let port = running.address.port();
    let (pipe, child) = tls_pipe_with(&pki, port, &["-alpn", "h2"]);
    let mut tunnel = Tunnel { pipe, inbound: Default::default(), ended: false, may_connect: None, beside: Vec::new() };
    // The preface and the client's SETTINGS; the server's SETTINGS say that it takes the CONNECT of RFC 8441
    // (section 3), and only then may a client send one.
    tunnel.pipe.write_all(b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n").unwrap();
    tunnel.pipe.write_all(&h2_frame(SETTINGS, 0, 0, &[])).unwrap();
    tunnel.pipe.flush().unwrap();
    while tunnel.step().unwrap().0 != SETTINGS {}
    assert_eq!(tunnel.may_connect, Some(1));
    // The handshake of section 5.1, for the route that the tests above reach with `GET` and `Upgrade`.
    let authority = format!("localhost:{port}");
    let handshake = [
        (":method", "CONNECT"),
        (":protocol", "websocket"),
        (":scheme", "https"),
        (":path", "/echo"),
        (":authority", authority.as_str()),
        ("sec-websocket-version", "13"),
        ("origin", "https://localhost"),
    ];
    tunnel.pipe.write_all(&h2_frame(HEADERS, END_HEADERS, 1, &h2_block(&handshake))).unwrap();
    tunnel.pipe.flush().unwrap();
    while tunnel.beside.is_empty() {
        tunnel.step().unwrap();
    }
    // `:status: 200` is one byte, the entry 8 of the static table (RFC 7541 appendix A), and the stream stays open.
    let (kind, flags, stream, block) = tunnel.beside.remove(0);
    assert_eq!((kind, flags & END_STREAM, stream, block[0]), (HEADERS, 0, 1, 0x88), "{block:?}");
    let text = String::from_utf8_lossy(&block).to_ascii_lowercase();
    assert!(!text.contains("sec-websocket-accept") && !text.contains("upgrade"), "{text}");
    // A WebSocket client of `ws` on the stream, as on the socket above.
    let mut count = 0u32;
    let keys = Box::new(move || {
        count += 1;
        count.to_le_bytes()
    });
    let mut socket = Socket::new(tunnel, Connection::client(Limits::new(1 << 22), keys), Vec::new());
    socket.send_text("hello over http/2").unwrap();
    assert_eq!(socket.recv().unwrap(), Some(Message::Text("hello over http/2".into())));
    // A request on the same connection, while the WebSocket is open: it is answered, and the WebSocket goes on.
    let get = [(":method", "GET"), (":scheme", "https"), (":path", "/hi"), (":authority", authority.as_str())];
    let mut tunnel = socket.into_inner();
    tunnel.pipe.write_all(&h2_frame(HEADERS, END_HEADERS | END_STREAM, 3, &h2_block(&get))).unwrap();
    tunnel.pipe.flush().unwrap();
    while !tunnel.beside.iter().any(|(kind, flags, stream, _)| (*kind, flags & END_STREAM, *stream) == (DATA, END_STREAM, 3)) {
        tunnel.step().unwrap();
    }
    assert_eq!(tunnel.beside[0].3[0], 0x88);
    assert_eq!(tunnel.beside.last().unwrap().3, b"hi");
    tunnel.beside.clear();
    let mut count = 100u32;
    let keys = Box::new(move || {
        count += 1;
        count.to_le_bytes()
    });
    let mut socket = Socket::new(tunnel, Connection::client(Limits::new(1 << 22), keys), Vec::new());
    // 200,000 bytes are 13 frames up and, for the echo, as many down, through both windows.
    let data: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8 ^ (i / 4093) as u8).collect();
    socket.send_binary(&data).unwrap();
    assert!(socket.recv().unwrap() == Some(Message::Binary(data)), "the large message came back different");
    socket.send_text("last").unwrap();
    assert_eq!(socket.recv().unwrap(), Some(Message::Text("last".into())));
    // The closing handshake of the WebSocket; then the handler returns, and the server ends the stream (RFC 9113
    // section 8.5), which the client answers with the end of its side. The connection is still there.
    socket.close(CloseCode::NORMAL, "").unwrap();
    let mut tunnel = socket.into_inner();
    while !tunnel.ended {
        tunnel.step().unwrap();
    }
    tunnel.pipe.write_all(&h2_frame(DATA, END_STREAM, 1, &[])).unwrap();
    tunnel.pipe.write_all(&h2_frame(HEADERS, END_HEADERS | END_STREAM, 5, &h2_block(&get))).unwrap();
    tunnel.pipe.flush().unwrap();
    while !tunnel.beside.iter().any(|(kind, flags, stream, _)| (*kind, flags & END_STREAM, *stream) == (DATA, END_STREAM, 5)) {
        tunnel.step().unwrap();
    }
    assert!(!tunnel.beside.iter().any(|(kind, ..)| *kind == RST_STREAM), "{:?}", tunnel.beside);
    drop(tunnel);
    let _ = child.lock().unwrap().kill();
    let _ = child.lock().unwrap().wait();
    let report = running.stop();
    assert_eq!(report.cut_off, 0);
}
