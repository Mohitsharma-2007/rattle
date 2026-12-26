//! A live OpenSSL client against `ServerConnection`: `openssl s_client` connects over TCP on the loopback
//! address, the whole handshake runs, one line goes to the server and comes back, and the client ends the
//! connection with a `close_notify`. Nothing in this crate made the client's bytes.
//!
//! The key and the certificate are made by `openssl` for each run and are thrown away with it. Where `openssl`
//! is not installed the test prints why and passes: a skip, not a check. Under `CI` a skip fails (`usable`).

use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use crate::client_auth::ClientAuth;
use crate::client_auth::harness::Known;
use crate::connection::{EcdsaP256, Failed, ServerConfig, ServerConnection, Status, SystemRandom};
use crate::error::AlertDescription;
use crate::ticket::harness::{Hands, START};
use crate::ticket::Tickets;

const LIMIT: Duration = Duration::from_secs(30);
const CHACHA20: &str = "TLS_CHACHA20_POLY1305_SHA256";
const AES_128: &str = "TLS_AES_128_GCM_SHA256";

fn openssl(args: &[&str]) -> Option<Vec<u8>> {
    let out = Command::new("openssl").args(args).output().ok()?;
    out.status.success().then_some(out.stdout)
}

/// Whether the live tests can run with the program that says `version` of itself. Only OpenSSL 3 and 4: other
/// programs called `openssl` (LibreSSL on macOS) take other options. Without one the tests are skipped, and a skip
/// passes; so under `ci` it is a failure, or the live tests would go dead one day and stay green.
pub(crate) fn usable(version: Option<&str>, ci: bool) -> bool {
    let why = match version {
        Some(version) if ["OpenSSL 3.", "OpenSSL 4."].iter().any(|known| version.starts_with(known)) => return true,
        Some(version) => format!("`openssl version` says {version:?}, the options here are those of OpenSSL 3 and 4"),
        None => "no `openssl` program on the path, so nothing live to test against".to_string(),
    };
    assert!(!ci, "CI must run the live OpenSSL tests, but {why}");
    println!("skipped: {why}");
    false
}

/// `usable` for the `openssl` on the path.
pub(crate) fn openssl_is_usable() -> bool {
    let version = openssl(&["version"]).map(|v| String::from_utf8_lossy(&v).trim().to_string());
    usable(version.as_deref(), std::env::var_os("CI").is_some())
}

#[test]
fn a_live_test_that_cannot_run_is_skipped_at_home_and_fails_in_ci() {
    for version in ["OpenSSL 3.0.13 30 Jan 2024", "OpenSSL 4.1.1 1 Dec 2026"] {
        assert!(usable(Some(version), true) && usable(Some(version), false), "{version}");
    }
    for version in [None, Some("LibreSSL 3.3.6"), Some("OpenSSL 1.1.1w  11 Sep 2023"), Some("OpenSSL 9.9.0")] {
        assert!(!usable(version, false), "{version:?}");
        assert!(std::panic::catch_unwind(|| usable(version, true)).is_err(), "a skip passed in CI: {version:?}");
    }
}

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Writes `bytes` to the client and keeps a copy.
fn send(stream: &mut TcpStream, sent: &mut Vec<u8>, bytes: Vec<u8>) {
    sent.extend_from_slice(&bytes);
    stream.write_all(&bytes).ok();
}

/// What the server saw of one connection.
struct Seen {
    status: Status,
    echoed: Vec<u8>,
    clean_end: bool,
    /// Who the client was, once it was connected.
    client_certificate: Option<Vec<u8>>,
    failed: Option<Failed>,
    /// Whether a HelloRetryRequest was among the bytes that the server wrote.
    retried: bool,
    /// Whether the handshake resumed a session.
    resumed: bool,
}

/// The first client. If OpenSSL ends before it connects, the test fails and does not wait for ever.
fn accept(listener: &TcpListener) -> TcpStream {
    listener.set_nonblocking(true).unwrap();
    let started = Instant::now();
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                stream.set_nonblocking(false).unwrap();
                return stream;
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => {}
            Err(e) => panic!("no client: {e}"),
        }
        assert!(started.elapsed() < Duration::from_secs(20), "openssl s_client did not connect");
        thread::sleep(Duration::from_millis(5));
    }
}

fn serve(listener: TcpListener, config: Arc<ServerConfig>) -> Seen {
    let mut stream = accept(&listener);
    stream.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    let mut conn = ServerConnection::new(config, Box::new(SystemRandom));
    let started = Instant::now();
    let mut status = conn.status();
    let mut client_certificate = None;
    let mut resumed = false;
    let mut echoed = Vec::new();
    let mut sent = Vec::new();
    let mut buf = [0u8; 4096];
    let mut input_end = false;
    while started.elapsed() < LIMIT {
        match stream.read(&mut buf) {
            Ok(0) => input_end = true,
            Ok(n) => {
                let mut at = 0;
                while at < n {
                    match conn.receive(&buf[at..n]) {
                        Ok(taken) => at += taken,
                        Err(_) => break,
                    }
                    let data = conn.read(1 << 16);
                    echoed.extend_from_slice(&data);
                    conn.write(&data).ok();
                    send(&mut stream, &mut sent, conn.output());
                    if at < n && matches!(conn.status(), Status::Failed(_)) {
                        break;
                    }
                }
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(_) => input_end = true,
        }
        if matches!(conn.status(), Status::Connected { .. }) {
            status = conn.status();
            client_certificate = conn.client_certificate().map(<[u8]>::to_vec);
            resumed = conn.is_resumed();
        }
        send(&mut stream, &mut sent, conn.output());
        match conn.status() {
            Status::Closing => {
                conn.close();
                send(&mut stream, &mut sent, conn.output());
                break;
            }
            Status::Failed(_) => break,
            _ => {}
        }
        if input_end {
            break;
        }
    }
    let clean_end = conn.end_of_input().is_ok();
    let retried = sent.windows(32).any(|w| w == crate::server::HELLO_RETRY_REQUEST_RANDOM);
    let failed = if let Status::Failed(failed) = conn.status() { Some(failed) } else { None };
    Seen { status, echoed, clean_end, client_certificate, failed, retried, resumed }
}

fn client(port: u16, suites: &str, groups: &str) -> Child {
    Command::new("openssl")
        .args(["s_client", "-connect", &format!("127.0.0.1:{port}"), "-tls1_3"])
        .args(["-ciphersuites", suites, "-groups", groups])
        .args(["-alpn", "h2,http/1.1", "-servername", "localhost", "-msg"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("openssl starts")
}

#[test]
fn openssl_s_client_completes_the_handshake_and_gets_its_line_back() {
    live(CHACHA20, "X25519", false);
}

#[test]
fn openssl_s_client_that_has_only_aes_128_gcm_completes_the_handshake_and_gets_its_line_back() {
    live(AES_128, "X25519", false);
}

#[test]
fn openssl_s_client_that_has_only_aes_128_gcm_answers_the_hello_retry_request() {
    live(AES_128, "P-256:X25519", true);
}

/// The client lists AES first and has both: the server takes ChaCha20.
#[test]
fn openssl_s_client_that_prefers_aes_gets_chacha20() {
    live("TLS_AES_256_GCM_SHA384:TLS_AES_128_GCM_SHA256:TLS_CHACHA20_POLY1305_SHA256", "X25519", false);
}

/// With `-groups P-256:X25519` OpenSSL sends a share for P-256 only, so the server has to ask for X25519: a real
/// client that is made to answer a HelloRetryRequest (section 4.2.4), with the transcript of section 4.4.1.
#[test]
fn openssl_s_client_that_sends_a_p256_share_first_answers_the_hello_retry_request() {
    live(CHACHA20, "P-256:X25519", true);
}

/// A P-256 key and a self-signed certificate for it, both made by OpenSSL and written to `folder` as DER.
struct Identity {
    key: crypto::p256::SigningKey,
    certificate: Vec<u8>,
    key_path: PathBuf,
    certificate_path: PathBuf,
}

fn make_identity(folder: &Folder, name: &str) -> Identity {
    let key_path = folder.0.join(format!("{name}-key.der"));
    let certificate_path = folder.0.join(format!("{name}.der"));
    let key = openssl(&["ecparam", "-name", "prime256v1", "-genkey", "-noout", "-outform", "DER"]);
    let key = key.expect("OpenSSL makes a P-256 key");
    std::fs::write(&key_path, &key).unwrap();
    let mut args = vec!["req", "-new", "-x509", "-key", key_path.to_str().unwrap(), "-keyform", "DER"];
    let subject = format!("/CN={name}");
    args.extend(["-subj", &subject, "-days", "1", "-outform", "DER", "-out", certificate_path.to_str().unwrap()]);
    assert!(openssl(&args).is_some(), "openssl made no certificate");
    // SEC1 ECPrivateKey: SEQUENCE { version 1, OCTET STRING (32 bytes of scalar), ... }.
    assert_eq!(key[..7], [0x30, 0x77, 0x02, 0x01, 0x01, 0x04, 0x20], "an unexpected key encoding");
    let scalar: [u8; 32] = key[7..39].try_into().unwrap();
    let key = crypto::p256::SigningKey::from_bytes(&scalar).expect("a usable key");
    let certificate = std::fs::read(&certificate_path).unwrap();
    Identity { key, certificate, key_path, certificate_path }
}

/// OpenSSL as a client that is asked who it is: with the certificate that the server knows, and with none, for a server
/// that lets such a client in and for one that does not. (Chains, dates and roots: `client/src/tests/client_auth.rs`.)
#[test]
fn openssl_s_client_with_a_certificate_is_known_and_without_one_is_let_in_or_refused() {
    if !openssl_is_usable() {
        return;
    }
    let folder = Folder(std::env::temp_dir().join(format!("rattle-tls-client-auth-{}", std::process::id())));
    std::fs::create_dir_all(&folder.0).unwrap();
    let (ours, theirs) = (make_identity(&folder, "localhost"), make_identity(&folder, "somebody"));
    let known = || Box::new(Known { leaf: theirs.certificate.clone(), key: theirs.key.verifying_key() });
    let connect = |client_auth: ClientAuth, has_certificate: bool| {
        let signer = Box::new(EcdsaP256(ours.key.clone()));
        let mut config = ServerConfig::new(vec![ours.certificate.clone()], signer);
        config.client_auth = client_auth;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || serve(listener, Arc::new(config)));
        let mut command = Command::new("openssl");
        command.args(["s_client", "-connect", &format!("127.0.0.1:{port}"), "-tls1_3", "-quiet", "-no_ign_eof"]);
        if has_certificate {
            command.arg("-cert").arg(&theirs.certificate_path).args(["-certform", "DER"]);
            command.arg("-key").arg(&theirs.key_path).args(["-keyform", "DER"]);
        }
        let child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
        let mut child = child.expect("openssl starts");
        // (a client that is refused may be gone already)
        let mut stdin = child.stdin.take().unwrap();
        let _ = stdin.write_all(b"who am I\n");
        let _ = stdin.flush();
        // The line comes back, or the end does. Then our end of the input ends OpenSSL.
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
        drop(stdin);
        let seen = server.join().expect("the server thread ends");
        let said = String::from_utf8_lossy(&child.wait_with_output().unwrap().stderr).to_string();
        (seen, line, said)
    };

    for client_auth in [ClientAuth::Optional(known()), ClientAuth::Required(known())] {
        let (seen, line, said) = connect(client_auth, true);
        assert_eq!((seen.failed, line.as_str()), (None, "who am I\n"), "{said}");
        assert_eq!(seen.client_certificate, Some(theirs.certificate.clone()));
    }
    let (seen, line, said) = connect(ClientAuth::Optional(known()), false);
    assert_eq!((seen.failed, line.as_str()), (None, "who am I\n"), "{said}");
    assert!(matches!(seen.status, Status::Connected { .. }));
    assert_eq!(seen.client_certificate, None);

    let (seen, line, said) = connect(ClientAuth::Required(known()), false);
    assert_eq!(seen.failed.map(|f| f.alert.description), Some(AlertDescription::CertificateRequired));
    assert_eq!((seen.status, seen.echoed.as_slice(), line.as_str()), (Status::Handshaking, &b""[..], ""));
    assert!(said.contains("alert number 116"), "OpenSSL was not told: {said}");
}

/// One connection of `openssl s_client` with the options `extra`: a line goes in and has to come back, then the end of
/// its input ends it. What the server saw, and what OpenSSL printed.
fn one_line(config: &Arc<ServerConfig>, extra: &[&str]) -> (Seen, String) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let config = Arc::clone(config);
    let server = thread::spawn(move || serve(listener, config));
    let mut command = Command::new("openssl");
    command.args(["s_client", "-connect", &format!("127.0.0.1:{port}"), "-tls1_3", "-servername", "localhost"]);
    command.args(extra);
    let child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
    let mut child = child.expect("openssl starts");
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(b"the same line\n").unwrap();
    stdin.flush().unwrap();
    // OpenSSL prints what it knows of the session and then what the server sends: the line, or the end.
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let (mut said, mut line) = (String::new(), String::new());
    while line != "the same line\n" {
        line.clear();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        said.push_str(&line);
    }
    drop(stdin);
    let seen = server.join().expect("the server thread ends");
    let _ = child.kill();
    let _ = child.wait();
    assert_eq!((seen.failed, seen.echoed.as_slice()), (None, &b"the same line\n"[..]), "{said}");
    assert!(said.ends_with("the same line\n"), "the line did not come back: {said}");
    (seen, said)
}

/// OpenSSL keeps the session of a first connection (`-sess_out`) and comes back with it (`-sess_in`): the handshake is
/// resumed, twice with the same ticket, and it is a full one with a server that has other keys for its tickets and
/// after the lifetime of the session, by the server's clock.
#[test]
fn openssl_s_client_resumes_with_its_ticket_and_not_with_other_keys_or_after_the_lifetime() {
    if !openssl_is_usable() {
        return;
    }
    let folder = Folder(std::env::temp_dir().join(format!("rattle-tls-resume-{}", std::process::id())));
    std::fs::create_dir_all(&folder.0).unwrap();
    let ours = make_identity(&folder, "localhost");
    let hands = Hands::at(START);
    let config_with = |tickets: Tickets| {
        let mut config = ServerConfig::new(vec![ours.certificate.clone()], Box::new(EcdsaP256(ours.key.clone())));
        config.tickets = Some(Arc::new(tickets));
        Arc::new(config)
    };
    let tickets = || Tickets::with(Box::new(SystemRandom), Box::new(hands.clone()), 3600).unwrap();
    let (config, other) = (config_with(tickets()), config_with(tickets()));
    let session = folder.0.join("session.pem");
    let session = session.to_str().unwrap();

    // a client that offers nothing: a full handshake, and a ticket to keep
    let (seen, said) = one_line(&config, &["-sess_out", session]);
    assert!(!seen.resumed && said.contains("New, TLSv1.3"), "{said}");
    assert!(std::fs::metadata(session).is_ok_and(|file| file.len() > 0), "OpenSSL kept no session: {said}");
    // a good ticket, and the same one again
    for _ in 0..2 {
        hands.forward(60_000);
        let (seen, said) = one_line(&config, &["-sess_in", session]);
        assert!(seen.resumed && said.contains("Reused, TLSv1.3"), "{said}");
    }
    // a ticket that this server cannot open: sealed with other keys
    let (seen, said) = one_line(&other, &["-sess_in", session]);
    assert!(!seen.resumed && said.contains("New, TLSv1.3"), "{said}");
    // a ticket that is too old: one millisecond before the hour it is good, at the hour it is not
    hands.set(START + 3_600_000 - 1);
    assert!(one_line(&config, &["-sess_in", session]).0.resumed);
    hands.set(START + 3_600_000);
    let (seen, said) = one_line(&config, &["-sess_in", session]);
    assert!(!seen.resumed && said.contains("New, TLSv1.3"), "{said}");
    // and a server without tickets takes none
    let plain = Arc::new(ServerConfig::new(vec![ours.certificate.clone()], Box::new(EcdsaP256(ours.key.clone()))));
    assert!(!one_line(&plain, &["-sess_in", session]).0.resumed);
}

/// `suites` is the client's list. The server has to take ChaCha20 if it is there.
fn live(suites: &str, groups: &str, retry: bool) {
    if !openssl_is_usable() {
        return;
    }
    let name = format!("rattle-tls-live-{}-{retry}-{}", std::process::id(), suites.replace(':', "-"));
    let folder = Folder(std::env::temp_dir().join(name));
    std::fs::create_dir_all(&folder.0).unwrap();
    let ours = make_identity(&folder, "localhost");
    let mut config = ServerConfig::new(vec![ours.certificate], Box::new(EcdsaP256(ours.key)));
    config.alpn = vec![b"h2".to_vec()];
    let config = Arc::new(config);

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || serve(listener, config));
    let mut child = client(port, suites, groups);
    let mut stdin = child.stdin.take().unwrap();
    let (lines, heard) = mpsc::channel();
    let stdout = child.stdout.take().unwrap();
    thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if lines.send(line).is_err() {
                break;
            }
        }
    });
    let started = Instant::now();
    let mut transcript = Vec::new();
    // Reads what OpenSSL prints until a line passes `wanted`; false when none came in time.
    let mut until = |wanted: &dyn Fn(&str) -> bool| {
        while started.elapsed() < LIMIT {
            match heard.recv_timeout(Duration::from_millis(200)) {
                Ok(heard_line) => {
                    let found = wanted(heard_line.trim_end());
                    transcript.push(heard_line);
                    if found {
                        return true;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        false
    };
    // A line goes in, the echo of it comes out. `k` asks OpenSSL for a KeyUpdate that wants no answer, `K` for one
    // that wants one. OpenSSL takes a command only when it is alone in one read of its input, so the next line goes
    // in once `-msg` has shown the KeyUpdate, and goes under the new keys.
    let mut lost = None;
    for (command, line) in [(None, "hello rattle"), (Some("k"), "second line"), (Some("K"), "third line")] {
        if let Some(command) = command {
            stdin.write_all(format!("{command}\n").as_bytes()).unwrap();
            stdin.flush().unwrap();
            if !until(&|heard| heard.starts_with(">>>") && heard.contains("KeyUpdate")) {
                lost = Some(command);
                break;
            }
        }
        stdin.write_all(format!("{line}\n").as_bytes()).unwrap();
        stdin.flush().unwrap();
        if !until(&|heard| heard == line) {
            lost = Some(line);
            break;
        }
    }
    drop(stdin);
    let seen = server.join().expect("the server thread ends");
    let _ = child.kill();
    let _ = child.wait();
    let shown = transcript.join("\n");
    assert_eq!(lost, None, "no answer to this line; openssl said:\n{shown}");
    let expected = if suites.contains(CHACHA20) { CHACHA20 } else { AES_128 };
    assert!(shown.contains(&format!("Cipher is {expected}")), "{shown}");
    assert_eq!(seen.echoed, b"hello rattle\nsecond line\nthird line\n");
    // OpenSSL sent two KeyUpdate messages and got one back, for the one that asked (`-msg` shows them).
    let updates =
        |direction: &str| transcript.iter().filter(|l| l.starts_with(direction) && l.contains("KeyUpdate")).count();
    assert_eq!((updates(">>>"), updates("<<<")), (2, 1), "{shown}");
    assert_eq!(seen.status, Status::Connected { alpn: Some(b"h2".to_vec()), server_name: Some("localhost".into()) });
    assert!(seen.clean_end, "the client's close_notify did not come");
    assert_eq!(seen.retried, retry, "a HelloRetryRequest was {}expected", if retry { "" } else { "not " });
    assert!(shown.contains("X25519"), "the key exchange was not X25519:\n{shown}");
}
