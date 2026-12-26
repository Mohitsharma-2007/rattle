// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The pool with `https://`, against a server of the tests' own that speaks plain HTTP or TLS 1.3 on one port (the
//! first byte tells which), counts the connections it accepts and has certificates that the tests make themselves
//! (no `openssl`, no network beyond loopback).
//!
//! What is kept: a connection is reused only for the same scheme, host, port and roots; a plain connection is
//! never handed to an `https://` request, nor one that was checked against other roots; nothing goes back into
//! the pool after a failure of the secure channel or a cut without `close_notify`; `Expect: 100-continue` works
//! over TLS and a pooled secure connection.

use crate::pool::{Limits, Pool};
use crate::request::Request;
use crate::{Error, Options, Roots};
use crypto::p256::SigningKey;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tls::connection::{EcdsaP256, ServerConfig, ServerConnection, Status, SystemRandom};
use x509::oid;

// ---- certificates ----

fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    let n = content.len();
    match n {
        0..=0x7f => out.push(n as u8),
        0x80..=0xff => out.extend([0x81, n as u8]),
        _ => out.extend([0x82, (n >> 8) as u8, n as u8]),
    }
    out.extend_from_slice(content);
    out
}

fn seq(items: &[&[u8]]) -> Vec<u8> {
    tlv(0x30, &items.concat())
}

fn id(content: &[u8]) -> Vec<u8> {
    tlv(0x06, content)
}

fn bits(unused: u8, bytes: &[u8]) -> Vec<u8> {
    tlv(0x03, &[&[unused][..], bytes].concat())
}

fn extension(oid: &[u8], value: &[u8]) -> Vec<u8> {
    seq(&[&id(oid), &tlv(0x01, &[0xFF]), &tlv(0x04, value)])
}

fn key(n: u8) -> SigningKey {
    SigningKey::from_bytes(&[n; 32]).unwrap()
}

fn dns(name: &str) -> Vec<u8> {
    tlv(0x82, name.as_bytes())
}

fn address(octets: &[u8]) -> Vec<u8> {
    tlv(0x87, octets)
}

const ECDSA: &[u8] = oid::ECDSA_WITH_SHA256;
const FROM: &str = "250101000000Z";
const TO: &str = "491231235959Z";

/// A certificate for `subject` (named `cn`) with `subject`'s key, signed by `issuer`'s key. A CA, or a server
/// certificate for `names`.
fn certificate(
    cn: &str,
    issuer_cn: &str,
    subject: &SigningKey,
    issuer: &SigningKey,
    names: Option<&[Vec<u8>]>,
    validity: (&str, &str),
) -> Vec<u8> {
    let name = |cn: &str| seq(&[&tlv(0x31, &seq(&[&id(oid::COMMON_NAME), &tlv(0x0C, cn.as_bytes())]))]);
    let spki = seq(&[&seq(&[&id(oid::EC_PUBLIC_KEY), &id(oid::SECP256R1)]), &bits(0, &subject.public_key())]);
    let extensions = match names {
        None => vec![
            extension(oid::BASIC_CONSTRAINTS, &seq(&[&tlv(0x01, &[0xFF])])),
            extension(oid::KEY_USAGE, &bits(2, &[0x04])),
        ],
        Some(names) => {
            let list: Vec<&[u8]> = names.iter().map(|n| n.as_slice()).collect();
            vec![
                seq(&[&id(oid::SUBJECT_ALT_NAME), &tlv(0x04, &seq(&list))]),
                extension(oid::KEY_USAGE, &bits(7, &[0x80])),
                seq(&[&id(oid::EXT_KEY_USAGE), &tlv(0x04, &seq(&[&id(oid::SERVER_AUTH)]))]),
            ]
        }
    };
    let list: Vec<&[u8]> = extensions.iter().map(|e| e.as_slice()).collect();
    let alg = seq(&[&id(ECDSA)]);
    let dates = seq(&[&tlv(0x17, validity.0.as_bytes()), &tlv(0x17, validity.1.as_bytes())]);
    let tbs = seq(&[
        &tlv(0xA0, &tlv(0x02, &[2])),
        &tlv(0x02, &[1]),
        &alg,
        &name(issuer_cn),
        &dates,
        &name(cn),
        &spki,
        &tlv(0xA3, &seq(&list)),
    ]);
    let signature = issuer.sign(&tbs).to_der();
    seq(&[&tbs, &alg, &bits(0, &signature)])
}

/// A root (key 1) and a server certificate (key 9) from it.
struct Pki {
    root: Vec<u8>,
    chain: Vec<Vec<u8>>,
}

impl Pki {
    /// For `db.example.test` and `127.0.0.1`.
    fn new() -> Pki {
        Pki::with(&[dns("db.example.test"), address(&[127, 0, 0, 1])], (FROM, TO), 1)
    }

    fn with(names: &[Vec<u8>], validity: (&str, &str), signer: u8) -> Pki {
        let root = certificate("Test Root", "Test Root", &key(1), &key(1), None, (FROM, TO));
        let leaf = certificate("db", "Test Root", &key(9), &key(signer), Some(names), validity);
        Pki { root, chain: vec![leaf] }
    }

    fn roots(&self) -> Arc<Roots> {
        Arc::new(Roots::from_der([self.root.as_slice()]).unwrap())
    }
}

// ---- the server's end of TLS ----

struct Secure {
    tcp: TcpStream,
    conn: ServerConnection,
}

impl Secure {
    fn new(tcp: TcpStream, pki: &Pki) -> Secure {
        let mut config = ServerConfig::new(pki.chain.clone(), Box::new(EcdsaP256(key(9))));
        config.alpn = vec![b"http/1.1".to_vec()];
        Secure { tcp, conn: ServerConnection::new(Arc::new(config), Box::new(SystemRandom)) }
    }

    fn send(&mut self) -> io::Result<()> {
        let out = self.conn.output();
        self.tcp.write_all(&out)
    }

    fn step(&mut self) -> io::Result<usize> {
        let mut buf = [0u8; 4096];
        let n = self.tcp.read(&mut buf)?;
        let mut at = 0;
        while at < n {
            match self.conn.receive(&buf[at..n]) {
                Ok(taken) => at += taken,
                Err(failed) => {
                    let _ = self.send();
                    return Err(io::Error::new(io::ErrorKind::InvalidData, format!("{failed:?}")));
                }
            }
        }
        self.send()?;
        Ok(n)
    }

    fn handshake(&mut self) -> io::Result<()> {
        while !matches!(self.conn.status(), Status::Connected { .. } | Status::Closing) {
            if self.step()? == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
        }
        Ok(())
    }
}

impl Read for Secure {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let data = self.conn.read(buf.len());
            if !data.is_empty() {
                buf[..data.len()].copy_from_slice(&data);
                return Ok(data.len());
            }
            if self.conn.end_of_input().is_ok() {
                return Ok(0);
            }
            if self.step()? == 0 {
                return if self.conn.end_of_input().is_ok() { Ok(0) } else { Err(io::ErrorKind::UnexpectedEof.into()) };
            }
        }
    }
}

impl Write for Secure {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.conn.write(buf).map_err(|f| io::Error::new(io::ErrorKind::InvalidData, format!("{f:?}")))?;
        self.send()?;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

// ---- the server: one port, plain or TLS by the first byte ----

/// What the server does with the requests of one connection.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// Answer each request with `200` and a body that says which connection and which request it is.
    Answer,
    /// Send the head of an answer of 100 bytes, then 10 bytes of it, then cut the socket without `close_notify`.
    Cut,
    /// Answer the first request of a connection, then close the socket (no `close_notify`), so an idle
    /// connection is found closed.
    Once,
    /// For a request with `Expect: 100-continue`: send `100 Continue` and read the body, then answer with it.
    Echo,
}

struct Server {
    address: SocketAddr,
    accepted: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn read_head(stream: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        head.push(byte[0]);
    }
    Ok(head)
}

fn content_length(head: &[u8]) -> usize {
    let text = String::from_utf8_lossy(head).to_lowercase();
    text.split("content-length: ").nth(1).map_or(0, |t| t.split("\r\n").next().unwrap().parse().unwrap())
}

fn answer(body: &[u8]) -> Vec<u8> {
    let mut out = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
    out.extend_from_slice(body);
    out
}

/// Serves the requests of one connection until the client leaves.
fn session(stream: &mut (impl Read + Write), number: usize, mode: Mode) -> io::Result<()> {
    for request in 0.. {
        let head = read_head(stream)?;
        match mode {
            Mode::Answer => stream.write_all(&answer(format!("connection {number} request {request}").as_bytes()))?,
            Mode::Once => {
                stream.write_all(&answer(format!("connection {number}").as_bytes()))?;
                return Ok(());
            }
            Mode::Cut => {
                stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n0123456789")?;
                return Ok(()); // the caller drops the socket with no `close_notify`
            }
            Mode::Echo => {
                if String::from_utf8_lossy(&head).to_lowercase().contains("expect: 100-continue") {
                    stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
                }
                let mut body = vec![0u8; content_length(&head)];
                stream.read_exact(&mut body)?;
                stream.write_all(&answer(&body))?;
            }
        }
    }
    Ok(())
}

fn serve(pki: Pki, mode: Mode) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let (accepted, stop) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
    let (count, done) = (accepted.clone(), stop.clone());
    let pki = Arc::new(pki);
    std::thread::spawn(move || {
        while !done.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((tcp, _)) => {
                    let number = count.fetch_add(1, Ordering::SeqCst);
                    let pki = pki.clone();
                    tcp.set_nonblocking(false).unwrap();
                    tcp.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
                    std::thread::spawn(move || {
                        let mut first = [0u8; 1];
                        if tcp.peek(&mut first).unwrap_or(0) == 0 {
                            return;
                        }
                        if first[0] == 0x16 {
                            let mut secure = Secure::new(tcp, &pki);
                            if secure.handshake().is_ok() {
                                let _ = session(&mut secure, number, mode);
                            }
                            // Dropped here, with no `close_notify`: a client that waits for the end sees a cut.
                        } else {
                            let mut tcp = tcp;
                            let _ = session(&mut tcp, number, mode);
                        }
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(5)),
                Err(_) => return,
            }
        }
    });
    Server { address, accepted, stop }
}

impl Server {
    fn url(&self, scheme: &str) -> String {
        format!("{scheme}://127.0.0.1:{}/", self.address.port())
    }

    fn accepted(&self) -> usize {
        // A connection that was accepted is counted at once; give the thread that counts a moment.
        std::thread::sleep(Duration::from_millis(50));
        self.accepted.load(Ordering::SeqCst)
    }
}

fn options_with(roots: Arc<Roots>) -> Options {
    Options { timeout: Duration::from_secs(10), tls: Some(roots), ..Options::default() }
}

fn get(url: &str) -> Request {
    Request::new("GET", url).unwrap()
}

fn text(answer: &crate::Response) -> String {
    String::from_utf8_lossy(&answer.body).into_owned()
}

fn pool() -> Pool<crate::pool::System> {
    Pool::<crate::pool::System>::new(Limits::default())
}

// ---- the tests ----

#[test]
fn a_secure_connection_is_reused_for_the_same_roots_by_content() {
    let pki = Pki::new();
    let first = options_with(pki.roots());
    let again = options_with(pki.roots()); // another `Arc`, the same roots
    let server = serve(pki, Mode::Answer);
    let pool = pool();
    let url = server.url("https");
    assert_eq!(text(&pool.send(&get(&url), &first).unwrap()), "connection 0 request 0");
    assert_eq!(pool.len(), 1);
    assert_eq!(text(&pool.send(&get(&url), &first).unwrap()), "connection 0 request 1");
    assert_eq!(text(&pool.send(&get(&url), &again).unwrap()), "connection 0 request 2");
    assert_eq!(server.accepted(), 1);
}

#[test]
fn a_plain_connection_is_never_handed_to_an_https_request_and_the_other_way_round() {
    let pki = Pki::new();
    let options = options_with(pki.roots());
    let server = serve(pki, Mode::Answer);
    let pool = pool();
    // The same host and the same port: only the scheme differs.
    assert_eq!(text(&pool.send(&get(&server.url("http")), &options).unwrap()), "connection 0 request 0");
    assert_eq!(pool.len(), 1);
    // The idle plain connection is there, and it is not taken: the request makes its own, with TLS.
    assert_eq!(text(&pool.send(&get(&server.url("https")), &options).unwrap()), "connection 1 request 0");
    assert_eq!(server.accepted(), 2);
    assert_eq!(pool.len(), 2);
    // Each is then reused by its own kind.
    assert_eq!(text(&pool.send(&get(&server.url("https")), &options).unwrap()), "connection 1 request 1");
    assert_eq!(text(&pool.send(&get(&server.url("http")), &options).unwrap()), "connection 0 request 1");
    assert_eq!(server.accepted(), 2);
}

#[test]
fn a_connection_checked_against_other_roots_is_not_handed_to_a_request_with_these() {
    let pki = Pki::new();
    let trusted = options_with(pki.roots());
    // Other roots that also trust the server (its root is among them): a different set, so a different key.
    let stranger = certificate("Other Root", "Other Root", &key(5), &key(5), None, (FROM, TO));
    let wider = options_with(Arc::new(Roots::from_der([pki.root.as_slice(), stranger.as_slice()]).unwrap()));
    // Roots that do not trust the server.
    let distrusting = options_with(Arc::new(Roots::from_der([stranger.as_slice()]).unwrap()));
    let server = serve(pki, Mode::Answer);
    let pool = pool();
    let url = server.url("https");
    assert_eq!(text(&pool.send(&get(&url), &trusted).unwrap()), "connection 0 request 0");
    // The idle connection was checked against `trusted`, not against `wider`: a new one is made.
    assert_eq!(text(&pool.send(&get(&url), &wider).unwrap()), "connection 1 request 0");
    assert_eq!(server.accepted(), 2);
    // And the one that does not trust the server gets no answer from either idle connection: it is refused.
    assert!(matches!(pool.send(&get(&url), &distrusting), Err(Error::Tls(_))));
    assert_eq!(server.accepted(), 3);
    // The two connections that were checked are still each served to their own roots.
    assert_eq!(text(&pool.send(&get(&url), &trusted).unwrap()), "connection 0 request 1");
    assert_eq!(text(&pool.send(&get(&url), &wider).unwrap()), "connection 1 request 1");
}

#[test]
fn an_https_url_without_roots_is_refused_even_when_a_plain_connection_is_idle() {
    let pki = Pki::new();
    let options = options_with(pki.roots());
    let server = serve(pki, Mode::Answer);
    let pool = pool();
    pool.send(&get(&server.url("http")), &options).unwrap();
    let before = server.accepted();
    assert!(matches!(pool.send(&get(&server.url("https")), &Options::default()), Err(Error::BadUrl(_))));
    assert_eq!(server.accepted(), before, "a connection was made, or the plain one was used");
    assert_eq!(pool.len(), 1);
}

#[test]
fn a_connection_cut_without_close_notify_is_an_error_and_goes_nowhere() {
    let pki = Pki::new();
    let options = options_with(pki.roots());
    let server = serve(pki, Mode::Cut);
    let pool = pool();
    let started = Instant::now();
    let result = pool.send(&get(&server.url("https")), &options);
    assert!(result.is_err(), "a cut answer is not an answer: {result:?}");
    assert!(started.elapsed() < Duration::from_secs(8), "it ended at the cut, not at the deadline");
    assert_eq!(pool.len(), 0, "a connection that was cut was put back");
}

#[test]
fn an_idle_secure_connection_that_the_server_closed_is_not_reused_and_the_next_request_dials_again() {
    let pki = Pki::new();
    let options = options_with(pki.roots());
    let server = serve(pki, Mode::Once);
    let pool = pool();
    let url = server.url("https");
    assert_eq!(text(&pool.send(&get(&url), &options).unwrap()), "connection 0");
    assert_eq!(pool.len(), 1);
    std::thread::sleep(Duration::from_millis(200)); // the server's end of the socket is closed by now
    assert_eq!(text(&pool.send(&get(&url), &options).unwrap()), "connection 1");
    assert_eq!(server.accepted(), 2);
}

#[test]
fn expect_100_continue_works_over_tls_and_the_connection_is_pooled_after_it() {
    let pki = Pki::new();
    let options = options_with(pki.roots());
    let server = serve(pki, Mode::Echo);
    let pool = pool();
    let url = server.url("https");
    let request = Request::new("POST", &url).unwrap().body(b"the body").expect_continue();
    let answer = pool.send(&request, &options).unwrap();
    assert_eq!((answer.status, answer.body.as_slice()), (200, &b"the body"[..]));
    assert_eq!(pool.len(), 1);
    // The same request again goes over the same secure connection.
    let answer = pool.send(&request, &options).unwrap();
    assert_eq!(answer.body, b"the body");
    assert_eq!(server.accepted(), 1);
    // And `send` of `lib.rs` too, on a connection of its own.
    let answer = crate::send(&request, &options).unwrap();
    assert_eq!(answer.body, b"the body");
}
