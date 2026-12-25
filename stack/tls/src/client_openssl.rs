//! A live OpenSSL server against `ClientConnection`: `openssl s_server` listens on the loopback address, the
//! client connects, the whole handshake runs, lines go both ways, the server's `KeyUpdate` (`K`: it asks for an
//! answer) and our own come in between, and our `close_notify` ends it. The key that signs `CertificateVerify`
//! is pinned: the test verifier takes the certificate that `openssl` made for the run and no other.
//!
//! The key and the certificate are made by `openssl` for each run and are thrown away with it. Where `openssl`
//! is not installed the test prints why and passes: a skip, not a check (under `CI` it fails). RSA certificates are not tried: `crypto`
//! has no RSA yet, so the verifier here is for P-256 only.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use crate::client::harness::{self, Pinned};
use crate::client::{ClientConnection, Status};
use crate::connection::harness::Scripted;
use crate::connection_openssl::openssl_is_usable;
use crate::suite::Suite;

const LIMIT: Duration = Duration::from_secs(30);
const CHACHA20: &str = "TLS_CHACHA20_POLY1305_SHA256";
const AES_128: &str = "TLS_AES_128_GCM_SHA256";

fn openssl(args: &[&str]) -> Option<Vec<u8>> {
    let out = Command::new("openssl").args(args).output().ok()?;
    out.status.success().then_some(out.stdout)
}

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Server {
    child: Child,
    lines: mpsc::Receiver<String>,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Moves bytes between the client and the socket until `done` says so.
fn pump(stream: &mut TcpStream, conn: &mut ClientConnection, mut done: impl FnMut(&mut ClientConnection) -> bool) {
    let started = Instant::now();
    let mut buf = [0u8; 4096];
    while started.elapsed() < LIMIT {
        let out = conn.output();
        if !out.is_empty() {
            stream.write_all(&out).expect("the server takes our bytes");
        }
        if done(conn) {
            return;
        }
        match stream.read(&mut buf) {
            Ok(0) => {
                assert!(done(conn), "the server closed the connection; the client is {:?}", conn.status());
                return;
            }
            Ok(n) => {
                let mut at = 0;
                while at < n {
                    at += conn.receive(&buf[at..n]).unwrap_or_else(|f| panic!("the client failed: {f:?}"));
                }
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(e) => panic!("{e}"),
        }
    }
    panic!("no result in time; the client is {:?}", conn.status());
}

fn line(server: &Server, wanted: &str) {
    let started = Instant::now();
    while started.elapsed() < LIMIT {
        match server.lines.recv_timeout(Duration::from_millis(200)) {
            Ok(heard) if heard.trim_end() == wanted => return,
            Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    panic!("the server did not print {wanted:?}");
}

/// The port `s_server` bound, from the `ACCEPT 127.0.0.1:PORT` line it prints once it listens.
fn listening_port(server: &Server) -> u16 {
    let started = Instant::now();
    while started.elapsed() < LIMIT {
        match server.lines.recv_timeout(Duration::from_millis(200)) {
            Ok(heard) => {
                if let Some(port) = heard.trim_end().strip_prefix("ACCEPT ").and_then(|at| at.rsplit_once(':')) {
                    return port.1.parse().expect("ACCEPT names a port");
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    panic!("s_server never said which port it listens on");
}

#[test]
fn the_client_finishes_with_openssl_s_server_and_sends_lines_across_key_updates() {
    live(CHACHA20, false, None);
}

/// The same with a server that has only AES-128-GCM, as some large services do.
#[test]
fn the_client_finishes_with_an_openssl_s_server_that_has_only_aes_128_gcm() {
    live(AES_128, false, None);
}

/// And through a HelloRetryRequest that names AES-128-GCM, for the other group.
#[test]
fn the_client_answers_the_retry_request_of_an_openssl_s_server_that_has_only_aes_128_gcm() {
    live(AES_128, true, Some("P-256"));
}

/// A server that prefers AES and lets its own order decide takes AES, though the client's list has ChaCha20 first.
#[test]
fn the_client_takes_the_suite_that_an_openssl_s_server_with_both_prefers() {
    live("TLS_AES_128_GCM_SHA256:TLS_CHACHA20_POLY1305_SHA256", false, None);
}

/// A server that has only P-256 (`-groups P-256`, as PostgreSQL before 18 has one group): the first hello has a
/// share for it, so there is no HelloRetryRequest.
#[test]
fn the_client_finishes_with_an_openssl_s_server_that_has_only_p256_without_a_retry() {
    live(CHACHA20, false, Some("P-256"));
}

/// The same server and a hello with no share: it asks for P-256, and the client answers with a P-256 share.
#[test]
fn the_client_that_sends_no_share_answers_the_retry_request_of_a_p256_only_openssl() {
    live(CHACHA20, true, Some("P-256"));
}

/// The hello has no share: `s_server` has to send a HelloRetryRequest (section 4.2.8), and the client answers it.
#[test]
fn the_client_that_sends_no_share_answers_the_hello_retry_request_of_openssl() {
    live(CHACHA20, true, None);
}

/// `s_server` gives tickets and takes them: the client keeps the session of a first connection and comes back with it,
/// and the second handshake is resumed (a key share goes with the PSK: `s_server` takes no other kind from this hello).
/// A line goes through on each, so both sides have the same keys.
#[test]
fn the_client_resumes_a_session_with_openssl_s_server() {
    if !openssl_is_usable() {
        return;
    }
    let folder = Folder(std::env::temp_dir().join(format!("rattle-tls-client-resume-{}", std::process::id())));
    std::fs::create_dir_all(&folder.0).unwrap();
    let (key_path, cert_path) = (folder.0.join("key.der"), folder.0.join("cert.der"));
    let (key_arg, cert_arg) = (key_path.to_str().unwrap(), cert_path.to_str().unwrap());
    let key = openssl(&["ecparam", "-name", "prime256v1", "-genkey", "-noout", "-outform", "DER"]);
    std::fs::write(&key_path, key.expect("OpenSSL makes a P-256 key")).unwrap();
    let request = ["req", "-new", "-x509", "-key", key_arg, "-keyform", "DER", "-subj", "/CN=localhost", "-days", "1"];
    let made = openssl(&[&request[..], &["-outform", "DER", "-out", cert_arg]].concat());
    assert!(made.is_some(), "openssl made no certificate");
    let spki = openssl(&["pkey", "-in", key_arg, "-inform", "DER", "-pubout", "-outform", "DER"]).expect("a public key");
    assert_eq!(spki.len(), 91);
    let public = crypto::p256::VerifyingKey::from_bytes(&spki[26..]).expect("a P-256 point");
    let mut child = Command::new("openssl")
        .args(["s_server", "-accept", "127.0.0.1:0", "-tls1_3", "-alpn", "h2,http/1.1"])
        .args(["-cert", cert_arg, "-certform", "DER", "-key", key_arg, "-keyform", "DER"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("openssl starts");
    let _stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let (sender, lines) = mpsc::channel();
    thread::spawn(move || {
        for heard in BufReader::new(stdout).lines().map_while(Result::ok) {
            if sender.send(heard).is_err() {
                break;
            }
        }
    });
    let server = Server { child, lines };
    let port = listening_port(&server);
    let connect = || {
        let stream = TcpStream::connect(("127.0.0.1", port)).expect("s_server listens");
        stream.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        stream
    };
    let mut config = harness::config(Box::new(Pinned { leaf: std::fs::read(&cert_path).unwrap(), key: public }));
    config.server_name = crate::client::ServerName::parse("localhost").unwrap();
    config.resumption = Some(Box::new(crate::ticket::SystemClock));

    // The first connection: a full handshake, a line, and the ticket that comes after our Finished.
    let mut stream = connect();
    let mut conn = ClientConnection::new(Arc::new(config), Box::new(Scripted::new(77))).unwrap();
    pump(&mut stream, &mut conn, |c| matches!(c.status(), Status::Connected { .. }));
    assert!(!conn.is_resumed());
    conn.write(b"the first connection\n").unwrap();
    pump(&mut stream, &mut conn, |_| true);
    line(&server, "the first connection");
    let mut session = None;
    pump(&mut stream, &mut conn, |c| {
        session = session.take().or_else(|| c.take_session());
        session.is_some()
    });
    let session = session.expect("a ticket from s_server");
    conn.close();
    pump(&mut stream, &mut conn, |_| true);
    drop(stream);

    // The second: its hello offers the session, and OpenSSL takes it.
    let mut stream = connect();
    let mut conn = ClientConnection::resume(session, Box::new(Scripted::new(78))).unwrap();
    pump(&mut stream, &mut conn, |c| matches!(c.status(), Status::Connected { .. }));
    assert!(conn.is_resumed(), "s_server did not take the session");
    assert_eq!(conn.status(), Status::Connected { alpn: Some(b"h2".to_vec()) });
    assert_eq!(harness::chain(&conn), [std::fs::read(&cert_path).unwrap()], "the certificate of the first handshake");
    conn.write(b"the second connection\n").unwrap();
    pump(&mut stream, &mut conn, |_| true);
    line(&server, "the second connection");
    // And the session of the resumed connection resumes again.
    let mut session = None;
    pump(&mut stream, &mut conn, |c| {
        session = session.take().or_else(|| c.take_session());
        session.is_some()
    });
    conn.close();
    pump(&mut stream, &mut conn, |_| true);
    drop(stream);
    let mut stream = connect();
    let mut conn = ClientConnection::resume(session.unwrap(), Box::new(Scripted::new(79))).unwrap();
    pump(&mut stream, &mut conn, |c| matches!(c.status(), Status::Connected { .. }));
    assert!(conn.is_resumed(), "s_server did not take the session of a resumed connection");
    conn.write(b"the third connection\n").unwrap();
    pump(&mut stream, &mut conn, |_| true);
    line(&server, "the third connection");
    conn.close();
    pump(&mut stream, &mut conn, |_| true);
}

/// `suites` is the server's list, in its order of preference: the first one is what it has to choose.
fn live(suites: &str, ask_for_retry: bool, groups: Option<&str>) {
    if !openssl_is_usable() {
        return;
    }
    let (process, group, names) = (std::process::id(), groups.unwrap_or("any"), suites.replace(':', "-"));
    let name = format!("rattle-tls-client-{process}-{ask_for_retry}-{group}-{names}");
    let folder = Folder(std::env::temp_dir().join(name));
    std::fs::create_dir_all(&folder.0).unwrap();
    let (key_path, cert_path) = (folder.0.join("key.der"), folder.0.join("cert.der"));
    let (key_arg, cert_arg) = (key_path.to_str().unwrap(), cert_path.to_str().unwrap());
    let key = openssl(&["ecparam", "-name", "prime256v1", "-genkey", "-noout", "-outform", "DER"]);
    let key = key.expect("OpenSSL makes a P-256 key");
    std::fs::write(&key_path, &key).unwrap();
    let made = openssl(&[
        "req",
        "-new",
        "-x509",
        "-key",
        key_arg,
        "-keyform",
        "DER",
        "-subj",
        "/CN=localhost",
        "-days",
        "1",
        "-outform",
        "DER",
        "-out",
        cert_arg,
    ]);
    assert!(made.is_some(), "openssl made no certificate");
    let spki = openssl(&["pkey", "-in", key_arg, "-inform", "DER", "-pubout", "-outform", "DER"]);
    let spki = spki.expect("a public key");
    // SubjectPublicKeyInfo of a P-256 key: 26 bytes of header, then the 65 bytes of the point.
    assert_eq!(spki.len(), 91);
    let public = crypto::p256::VerifyingKey::from_bytes(&spki[26..]).expect("a P-256 point");

    // `s_server` binds port 0 itself and prints `ACCEPT 127.0.0.1:PORT` once it listens. Picking a free port here
    // and handing it over raced: the two tests run at once, and between our probe closing the port and `s_server`
    // binding it the other test could take it, so one server took both clients and reset one (MISTAKES.yaml
    // test-port-picked-then-dropped). Without `-quiet` the server also prints its session details; `line` skips them.
    let mut child = Command::new("openssl")
        .args(["s_server", "-accept", "127.0.0.1:0", "-tls1_3"])
        .args(["-ciphersuites", suites, "-serverpref", "-alpn", "h2,http/1.1"])
        .args(["-cert", cert_arg, "-certform", "DER", "-key", key_arg, "-keyform", "DER"])
        .args(groups.map(|g| ["-groups", g]).iter().flatten())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("openssl starts");
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let (sender, lines) = mpsc::channel();
    thread::spawn(move || {
        for heard in BufReader::new(stdout).lines().map_while(Result::ok) {
            if sender.send(heard).is_err() {
                break;
            }
        }
    });
    let server = Server { child, lines };
    let port = listening_port(&server);

    let started = Instant::now();
    let mut stream = loop {
        match TcpStream::connect(("127.0.0.1", port)) {
            Ok(stream) => break stream,
            Err(_) if started.elapsed() < Duration::from_secs(10) => thread::sleep(Duration::from_millis(50)),
            Err(e) => panic!("no connection to s_server: {e}"),
        }
    };
    stream.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    let mut config = harness::config(Box::new(Pinned { leaf: std::fs::read(&cert_path).unwrap(), key: public }));
    config.server_name = crate::client::ServerName::parse("localhost").unwrap();
    config.ask_for_retry = ask_for_retry;
    // Our own update comes after two records under one key.
    config.limits.rekey_after = 2;
    let mut conn = ClientConnection::new(Arc::new(config), Box::new(Scripted::new(77))).unwrap();
    pump(&mut stream, &mut conn, |c| matches!(c.status(), Status::Connected { .. }));
    assert_eq!(conn.status(), Status::Connected { alpn: Some(b"h2".to_vec()) });
    let suite = if suites.starts_with(AES_128) { Suite::Aes128Gcm } else { Suite::ChaCha20Poly1305 };
    assert_eq!(conn.cipher_suite(), Some(suite));
    let expected = if ask_for_retry { "" } else { "not " };
    assert_eq!(harness::retried(&conn), ask_for_retry, "a HelloRetryRequest was {expected}expected");

    // Lines from the client, across our own updates (every second record).
    for text in ["hello server", "second line", "third line", "fourth line"] {
        conn.write(format!("{text}\n").as_bytes()).unwrap();
        pump(&mut stream, &mut conn, |_| true);
        line(&server, text);
    }
    // A line from the server, then two more, each under the keys that its next KeyUpdate (`K` asks for an answer)
    // made: the second update shows that the secret moved on too, not only the keys. A line goes in only when the
    // KeyUpdate is here: `s_server` takes `K` as a command only when it is alone in one read of its input. And the
    // client got exactly the line: with `-quiet` the server sent the letter K as data instead of a KeyUpdate, and a
    // test that looked only at the end of what came passed.
    let sent = [(None, "hello client"), (Some("K"), "after the update"), (Some("K"), "after the second update")];
    for (command, text) in sent {
        if let Some(command) = command {
            stdin.write_all(format!("{command}\n").as_bytes()).unwrap();
            stdin.flush().unwrap();
            pump(&mut stream, &mut conn, |c| harness::updates_since_data(c) > 0);
            assert_eq!(harness::updates_since_data(&conn), 1, "one KeyUpdate for one command");
        }
        stdin.write_all(format!("{text}\n").as_bytes()).unwrap();
        stdin.flush().unwrap();
        let mut got = Vec::new();
        pump(&mut stream, &mut conn, |c| {
            got.extend(c.read(1 << 16));
            got.len() > text.len()
        });
        assert_eq!(String::from_utf8_lossy(&got), format!("{text}\n"));
    }
    // Our answers to those updates worked: the server reads a line under the keys that came after it.
    conn.write(b"last line\n").unwrap();
    pump(&mut stream, &mut conn, |_| true);
    line(&server, "last line");
    conn.close();
    pump(&mut stream, &mut conn, |_| true);
    assert_eq!(conn.status(), Status::Closing);
    drop(stdin);
    drop(server);
}
