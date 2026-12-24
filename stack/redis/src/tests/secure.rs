//! TLS, against a fake server that speaks TLS 1.3 from the first byte with `tls::ServerConnection`, as Redis does
//! on its `tls-port`, with certificates that the tests make themselves (no network beyond loopback, no `openssl`).
//!
//! What is kept: the certificate is checked (name, chain, time) before the password or a command goes out; a
//! server that does not do TLS is an error and never plain text; a cut connection is an error and never a short
//! reply; the deadlines hold as they do over plain TCP.

use super::*;
use crate::Tls;
use crypto::p256::SigningKey;
use std::io;
use std::sync::Arc;
use std::time::Instant;
use tls::connection::{EcdsaP256, ServerConfig, ServerConnection, Status, SystemRandom};
use tls::stream::Error as TlsError;
use tls::AlertDescription;
use x509::oid;
use x509::trust::Roots;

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
pub(super) struct Pki {
    root: Vec<u8>,
    chain: Vec<Vec<u8>>,
}

impl Pki {
    /// For `redis.example.test` and `127.0.0.1`.
    pub(super) fn new() -> Pki {
        Pki::with(&[dns("redis.example.test"), address(&[127, 0, 0, 1])], (FROM, TO), 1)
    }

    fn with(names: &[Vec<u8>], validity: (&str, &str), signer: u8) -> Pki {
        let root = certificate("Test Root", "Test Root", &key(1), &key(1), None, (FROM, TO));
        let leaf = certificate("redis", "Test Root", &key(9), &key(signer), Some(names), validity);
        Pki { root, chain: vec![leaf] }
    }

    pub(super) fn roots(&self) -> Arc<Roots> {
        Arc::new(Roots::from_der([self.root.as_slice()]).unwrap())
    }
}

// ---- the server's end of TLS ----

/// TLS on the server's side of a socket, as the `Channel` that `Peer` talks through.
pub(super) struct Secure {
    pub(super) tcp: TcpStream,
    pub(super) conn: ServerConnection,
}

/// The settings of the server's end, made here only.
fn server_config(pki: &Pki) -> ServerConfig {
    ServerConfig {
        chain: pki.chain.clone(),
        alpn: Vec::new(),
        signer: Box::new(EcdsaP256(key(9))),
        limits: tls::connection::Limits::default(),
    }
}

impl Secure {
    pub(super) fn new(tcp: TcpStream, pki: &Pki) -> Secure {
        Secure { tcp, conn: ServerConnection::new(Arc::new(server_config(pki)), Box::new(SystemRandom)) }
    }

    fn send(&mut self) -> io::Result<()> {
        let out = self.conn.output();
        self.tcp.write_all(&out)
    }

    /// One read from the socket, given to the connection. `Ok(0)` is the end of the socket.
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

    /// Runs the handshake; an error if the client leaves or refuses.
    pub(super) fn handshake(&mut self) -> io::Result<()> {
        // (`Closing`: the client's `Finished` and its `close_notify` came in one read)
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
            // The end of the socket without a `close_notify` is not the end of the data.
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

impl Channel for Secure {
    fn set_timeout(&mut self, timeout: Duration) {
        self.tcp.set_timeout(timeout);
    }
    fn cut(&mut self) {
        self.tcp.cut();
    }
}

/// A server whose first bytes from the client have to be a TLS handshake record: it runs the handshake with
/// `pki`'s chain and gives the script the secured connection.
pub(super) fn serve(pki: Pki, script: impl FnOnce(&mut Peer) + Send + 'static) -> Fake {
    Fake::raw(move |tcp| {
        let mut first = [0u8; 1];
        assert_eq!(tcp.peek(&mut first).unwrap(), 1);
        assert_eq!(first[0], 0x16, "the first byte is a TLS handshake record");
        let mut secure = Secure::new(tcp, &pki);
        secure.handshake().expect("the TLS handshake");
        script(&mut Peer::new(secure));
    })
}

/// A server whose handshake has to fail: the client refuses the certificate, so no command can have been sent.
fn serve_refused(pki: Pki) -> Fake {
    Fake::raw(move |tcp| {
        let mut secure = Secure::new(tcp, &pki);
        assert!(secure.handshake().is_err(), "the client went on after a bad certificate");
    })
}

/// With a password, so that there is something to give away.
fn secure(fake: &Fake, roots: Arc<Roots>) -> Config {
    fake.config().password("pencil").tls(roots)
}

fn refused_with(result: Result<Connection, Error>, alert: AlertDescription) {
    match result {
        Err(Error::Tls(TlsError::Failed(f))) => {
            assert!(!f.from_peer);
            assert_eq!(f.alert.description, alert, "{}", f.reason);
        }
        Err(e) => panic!("{e:?}"),
        Ok(_) => panic!("connected"),
    }
}

/// Runs `script` as a plain server and as one over TLS, and `check` on the client's connection to each, so that
/// both have to give the same results. No password: the script starts with the first command.
fn over_both(options: Options, script: fn(&mut Peer), check: fn(Connection)) {
    let fake = Fake::start(script);
    check(Connection::connect(&fake.config(), &options).unwrap());
    fake.finish();

    let pki = Pki::new();
    let roots = pki.roots();
    let fake = serve(pki, script);
    check(Connection::connect(&fake.config().tls(roots), &options).unwrap());
    fake.finish();
}

/// Reads until the client is gone, however it goes.
pub(super) fn wait_for_the_end(p: &mut Peer) {
    let mut chunk = [0u8; 4096];
    while matches!(p.stream.read(&mut chunk), Ok(n) if n > 0) {}
}

pub(super) fn short(timeout: Duration) -> Options {
    Options { timeout, ..options() }
}

// ---- the certificate ----

#[test]
fn a_session_over_tls_checks_the_certificate_then_signs_in_and_ends_with_close_notify() {
    let pki = Pki::new();
    let roots = pki.roots();
    let fake = serve(pki, |p| {
        assert_eq!(p.read_command(), vec![b"AUTH".to_vec(), b"pencil".to_vec()]);
        p.send(&simple("OK"));
        assert_eq!(p.read_command(), vec![b"HELLO".to_vec(), b"3".to_vec()]);
        p.send(b"%1\r\n$5\r\nproto\r\n:3\r\n");
        assert_eq!(p.read_command(), vec![b"SELECT".to_vec(), b"2".to_vec()]);
        p.send(&simple("OK"));
        assert_eq!(p.read_command(), vec![b"GET".to_vec(), b"name".to_vec()]);
        p.send(&bulk(b"alice"));
        // Over TLS this is true only after the client's `close_notify`.
        assert!(p.closed());
    });
    // The host is an address, and the certificate has it among its names: that is the name that is checked.
    let mut conn = Connection::connect(&secure(&fake, roots).resp3().database(2), &options()).unwrap();
    assert_eq!(conn.get("name").unwrap(), Some(b"alice".to_vec()));
    conn.close().unwrap();
    fake.finish();
}

#[test]
fn the_name_to_check_is_the_host_unless_another_is_given() {
    // A certificate for a host name only: the address in `host` is not in it.
    let only_name = || Pki::with(&[dns("redis.example.test")], (FROM, TO), 1);
    let named = |name: &str| Tls { server_name: Some(name.to_string()), ..Tls::new(only_name().roots()) };
    let fake = serve_refused(only_name());
    refused_with(Connection::connect(&secure(&fake, only_name().roots()), &options()), AlertDescription::BadCertificate);
    fake.finish();

    let fake = serve(only_name(), |p| assert!(p.closed()));
    drop(Connection::connect(&fake.config().with_tls(named("redis.example.test")), &options()).unwrap());
    fake.finish();

    let fake = serve_refused(only_name());
    let config = fake.config().password("pencil").with_tls(named("other.example.test"));
    refused_with(Connection::connect(&config, &options()), AlertDescription::BadCertificate);
    fake.finish();
}

#[test]
fn a_certificate_that_does_not_verify_is_refused_before_the_password_is_sent() {
    // Not signed by a root that we trust.
    let other_root = certificate("Other Root", "Other Root", &key(5), &key(5), None, (FROM, TO));
    let roots = Arc::new(Roots::from_der([other_root.as_slice()]).unwrap());
    let fake = serve_refused(Pki::new());
    refused_with(Connection::connect(&secure(&fake, roots), &options()), AlertDescription::UnknownCa);
    fake.finish();

    // No roots: nothing is trusted.
    let fake = serve_refused(Pki::new());
    refused_with(Connection::connect(&secure(&fake, Arc::new(Roots::new())), &options()), AlertDescription::UnknownCa);
    fake.finish();

    // Signed by a key that is not the root's, with the root's name on it.
    let fake = serve_refused(Pki::with(&[address(&[127, 0, 0, 1])], (FROM, TO), 7));
    let result = Connection::connect(&secure(&fake, Pki::new().roots()), &options());
    assert!(matches!(result, Err(Error::Tls(TlsError::Failed(_)))), "{:?}", result.err());
    fake.finish();

    // Out of its time: it ended in 2001.
    let old = Pki::with(&[address(&[127, 0, 0, 1])], ("000101000000Z", "010101000000Z"), 1);
    let roots = old.roots();
    let fake = serve_refused(old);
    refused_with(Connection::connect(&secure(&fake, roots), &options()), AlertDescription::CertificateExpired);
    fake.finish();
}

#[test]
fn a_name_that_no_certificate_can_be_for_is_refused_before_connecting() {
    // Nothing listens on port 1: a refused call must not even try.
    // (The last three look like addresses, and the system's lookup may take them for one.)
    for host in ["", "a b", "x\0y", "2130706433", "0x7f000001", "cache.123"] {
        let config = Config::new(host, 1).tls(Arc::new(Roots::new()));
        assert!(matches!(Connection::connect(&config, &options()), Err(Error::BadRequest(_))), "{host:?}");
    }
}

#[test]
fn a_server_that_does_not_do_tls_is_an_error_and_gets_nothing_in_plain_text() {
    // A server that answers the hello in plain text, and one that says nothing and closes.
    for answer in [&b"-ERR unknown command\r\n"[..], b""] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let config = Config::new("127.0.0.1", listener.local_addr().unwrap().port()).password("pencil").tls(Pki::new().roots());
        let server = std::thread::spawn(move || {
            let (mut tcp, _) = listener.accept().unwrap();
            tcp.set_timeout(Duration::from_secs(10));
            let mut got = vec![0u8; 4096];
            let n = tcp.read(&mut got).unwrap();
            got.truncate(n);
            tcp.write_all(answer).unwrap();
            tcp.cut();
            let _ = tcp.read_to_end(&mut got);
            (got, listener)
        });
        let result = Connection::connect(&config, &options());
        assert!(matches!(result, Err(Error::Tls(_))), "{:?}", result.err());
        let (got, listener) = server.join().unwrap();
        assert_eq!(got[0], 0x16, "the client began with something that is not TLS");
        assert!(!got.windows(6).any(|w| w == b"pencil"), "the password went out in plain text");
        // Nor did it try again on a new connection.
        listener.set_nonblocking(true).unwrap();
        assert_eq!(listener.accept().err().map(|e| e.kind()), Some(io::ErrorKind::WouldBlock));
    }
}

// ---- a connection that breaks ----

#[test]
fn a_connection_cut_in_the_middle_of_a_reply_is_an_error_and_never_a_short_reply() {
    over_both(
        options(),
        |p| {
            p.read_command();
            p.send(b"$10\r\nhello");
            p.stream.cut();
            wait_for_the_end(p);
        },
        |mut conn| {
            assert_eq!(conn.get("key"), Err(Error::Io(io::ErrorKind::UnexpectedEof)));
            assert_eq!(conn.get("key"), Err(Error::Unusable));
        },
    );
}

#[test]
fn a_pipeline_cut_after_its_first_reply_gives_no_replies() {
    over_both(
        options(),
        |p| {
            p.read_command();
            p.read_command();
            p.send(&bulk(b"first"));
            p.stream.cut();
            wait_for_the_end(p);
        },
        |mut conn| {
            assert_eq!(conn.pipe(&[&[b"GET", b"a"], &[b"GET", b"b"]]), Err(Error::Io(io::ErrorKind::UnexpectedEof)));
            assert!(!conn.is_usable());
        },
    );
}

#[test]
fn a_connection_cut_between_replies_is_the_same_closed_connection_as_over_plain_tcp() {
    over_both(
        options(),
        |p| {
            p.read_command();
            p.send(&bulk(b"value"));
            p.stream.cut();
            wait_for_the_end(p);
        },
        |mut conn| {
            assert_eq!(conn.get("key"), Ok(Some(b"value".to_vec())));
            assert_eq!(conn.get("key"), Err(Error::Io(io::ErrorKind::UnexpectedEof)));
            assert_eq!(conn.get("key"), Err(Error::Unusable));
        },
    );
}

#[test]
fn a_server_that_says_close_notify_and_goes_is_the_same_closed_connection() {
    let pki = Pki::new();
    let roots = pki.roots();
    let fake = Fake::raw(move |tcp| {
        let mut secure = Secure::new(tcp, &pki);
        secure.handshake().unwrap();
        secure.conn.close();
        secure.send().unwrap();
        secure.tcp.cut();
        wait_for_the_end(&mut Peer::new(secure));
    });
    let mut conn = Connection::connect(&fake.config().tls(roots), &options()).unwrap();
    assert_eq!(conn.get("key"), Err(Error::Io(io::ErrorKind::UnexpectedEof)));
    assert_eq!(conn.get("key"), Err(Error::Unusable));
    fake.finish();
}

#[test]
fn a_record_that_was_changed_on_the_way_is_a_tls_error_and_the_connection_unusable() {
    let pki = Pki::new();
    let roots = pki.roots();
    let fake = Fake::raw(move |tcp| {
        let mut secure = Secure::new(tcp, &pki);
        secure.handshake().unwrap();
        // An application data record that nobody with the keys has written.
        let mut forged = vec![0x17, 3, 3, 0, 32];
        forged.extend([0u8; 32]);
        secure.tcp.write_all(&forged).unwrap();
        wait_for_the_end(&mut Peer::new(secure));
    });
    let mut conn = Connection::connect(&fake.config().tls(roots), &options()).unwrap();
    let result = conn.get("key");
    let Err(Error::Tls(TlsError::Failed(failed))) = result else { panic!("{result:?}") };
    assert_eq!(failed.alert.description, AlertDescription::BadRecordMac);
    assert_eq!(conn.get("key"), Err(Error::Unusable));
    fake.finish();
}

// ---- the deadlines and long replies, as over plain TCP ----

#[test]
fn a_server_that_goes_quiet_ends_in_a_timeout_over_both() {
    over_both(
        short(Duration::from_millis(300)),
        |p| {
            p.read_command();
            wait_for_the_end(p);
        },
        |mut conn| {
            let started = Instant::now();
            assert_eq!(conn.get("key"), Err(Error::Timeout));
            assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
            assert_eq!(conn.get("key"), Err(Error::Unusable));
        },
    );
}

#[test]
fn a_server_that_sends_a_byte_now_and_then_cannot_hold_the_caller_over_both() {
    // Each byte comes in time and the whole reply does not: one deadline covers it.
    over_both(
        short(Duration::from_millis(400)),
        |p| {
            p.read_command();
            for byte in bulk(&[b'x'; 100]) {
                std::thread::sleep(Duration::from_millis(50));
                if p.stream.write_all(&[byte]).is_err() {
                    return; // the client gave up and closed
                }
            }
        },
        |mut conn| assert_eq!(conn.get("key"), Err(Error::Timeout)),
    );
}

#[test]
fn a_server_that_reads_nothing_cannot_hold_a_write_over_both() {
    over_both(
        short(Duration::from_millis(500)),
        |p| {
            // The first byte only, then nothing for 4 s, or until the client is gone: then a write fails.
            let mut one = [0u8; 1];
            p.stream.read_exact(&mut one).unwrap();
            for _ in 0..40 {
                std::thread::sleep(Duration::from_millis(100));
                if p.stream.write_all(b"+").is_err() {
                    return;
                }
            }
        },
        |mut conn| {
            let started = Instant::now();
            assert_eq!(conn.set("key", &vec![0u8; 32 * 1024 * 1024], None), Err(Error::Timeout));
            assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
        },
    );
}

#[test]
fn an_empty_pipeline_after_a_quiet_time_leaves_the_connection_usable_over_both() {
    over_both(
        short(Duration::from_millis(300)),
        |p| {
            for _ in 0..2 {
                p.read_command();
                p.send(&integer(1));
            }
        },
        |mut conn| {
            assert_eq!(conn.incr("key"), Ok(1));
            // Past the deadline of that command: it must not count for the next call.
            std::thread::sleep(Duration::from_millis(400));
            assert_eq!(conn.pipe(&[]), Ok(vec![]));
            assert_eq!(conn.incr("key"), Ok(1));
        },
    );
}

#[test]
fn a_connection_dropped_after_a_quiet_time_still_ends_in_good_order_over_both() {
    over_both(
        short(Duration::from_millis(300)),
        |p| {
            p.read_command();
            p.send(&integer(1));
            assert!(p.closed());
        },
        |mut conn| {
            assert_eq!(conn.incr("key"), Ok(1));
            std::thread::sleep(Duration::from_millis(400));
        },
    );
}

#[test]
fn a_handshake_that_never_ends_stops_at_the_connect_deadline() {
    // As on the plain port of a Redis, which takes the hello for a command and waits for the end of its line.
    let fake = Fake::raw(|tcp| wait_for_the_end(&mut Peer::new(tcp)));
    let options = Options { connect_timeout: Duration::from_millis(300), ..options() };
    let started = Instant::now();
    assert_eq!(Connection::connect(&secure(&fake, Pki::new().roots()), &options).err(), Some(Error::Timeout));
    assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
    fake.finish();
}

#[test]
fn a_server_that_never_answers_auth_is_given_up_at_the_connect_deadline() {
    let pki = Pki::new();
    let roots = pki.roots();
    let fake = serve(pki, |p| {
        assert_eq!(p.read_command()[0], b"AUTH");
        wait_for_the_end(p);
    });
    // The start-up commands are part of connecting: the longer `timeout` is for the commands after them.
    let options = Options { connect_timeout: Duration::from_secs(1), timeout: Duration::from_secs(8), ..options() };
    let started = Instant::now();
    assert_eq!(Connection::connect(&secure(&fake, roots), &options).err(), Some(Error::Timeout));
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    fake.finish();
}

#[test]
fn a_command_and_a_reply_of_many_records_arrive_whole_over_both() {
    over_both(
        options(),
        |p| {
            // More than one TLS record (16 KiB) and more than one `write` of the client (64 KiB).
            let args = p.read_command();
            assert_eq!(args[1], vec![b'v'; 200_000]);
            p.send(&bulk(&args[1]));
        },
        |mut conn| {
            let value = vec![b'v'; 200_000];
            assert_eq!(conn.command(&[b"ECHO", &value]), Ok(Value::BulkString(Some(value.clone()))));
        },
    );
}

#[test]
fn the_debug_form_shows_the_tls_settings_and_no_password() {
    let text = format!("{:?}", Config::new("cache", 6380).password("pencil").tls(Pki::new().roots()));
    assert!(text.contains("Tls { roots: 1, server_name: None }"), "{text}");
    assert!(!text.contains("pencil"), "{text}");
}
