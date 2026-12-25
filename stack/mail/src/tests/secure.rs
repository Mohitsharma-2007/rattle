//! TLS from the first byte and by `STARTTLS`, against a fake server that speaks SMTP and TLS 1.3 with
//! `tls::ServerConnection`, with certificates that the tests make themselves (no network beyond loopback, no
//! `openssl`).
//!
//! What is kept: the certificate is checked (name, chain, time) before a password or a message goes out; a server
//! without `STARTTLS` is an error and never plain text; bytes after the `220` before the handshake are refused; what
//! the server said before the handshake decides nothing after it; and when a password may be sent.

use crate::secure::{client_config, Transport};
use crate::smtp::{cleartext_auth_allowed, Client, Error, Options};
use crate::{Tls, TlsMode};
use crypto::p256::SigningKey;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tls::connection::{EcdsaP256, Limits, ServerConfig, ServerConnection, Status, SystemRandom};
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
struct Pki {
    root: Vec<u8>,
    chain: Vec<Vec<u8>>,
}

impl Pki {
    /// For `mail.example.test` and `127.0.0.1`.
    fn new() -> Pki {
        Pki::with(&[dns("mail.example.test"), address(&[127, 0, 0, 1])], (FROM, TO), 1)
    }

    fn with(names: &[Vec<u8>], validity: (&str, &str), signer: u8) -> Pki {
        let root = certificate("Test Root", "Test Root", &key(1), &key(1), None, (FROM, TO));
        let leaf = certificate("mail", "Test Root", &key(9), &key(signer), Some(names), validity);
        Pki { root, chain: vec![leaf] }
    }

    fn roots(&self) -> Arc<Roots> {
        Arc::new(Roots::from_der([self.root.as_slice()]).unwrap())
    }
}

// ---- the server's end ----

/// The one place where the fake server's TLS settings are made.
fn server_config(pki: &Pki) -> Arc<ServerConfig> {
    Arc::new(ServerConfig {
        chain: pki.chain.clone(),
        alpn: Vec::new(),
        signer: Box::new(EcdsaP256(key(9))),
        limits: Limits::default(),
    })
}

/// TLS on the server's side of a socket.
struct Secure {
    tcp: TcpStream,
    conn: ServerConnection,
}

impl Secure {
    fn new(tcp: TcpStream, pki: &Pki) -> Secure {
        Secure { tcp, conn: ServerConnection::new(server_config(pki), Box::new(SystemRandom)) }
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
    fn handshake(&mut self) -> io::Result<()> {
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

fn say(peer: &mut impl Write, lines: &str) {
    peer.write_all(format!("{lines}\r\n").as_bytes()).unwrap();
}

/// One line of the client's, without its CRLF.
fn line(peer: &mut impl Read) -> String {
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    while !line.ends_with(b"\r\n") {
        assert_eq!(peer.read(&mut byte).expect("a line from the client"), 1, "the client left after {line:?}");
        line.push(byte[0]);
    }
    line.truncate(line.len() - 2);
    String::from_utf8(line).unwrap()
}

/// The client has to say `wanted` next, and gets `reply`.
fn step(peer: &mut (impl Read + Write), wanted: &str, reply: &str) {
    assert_eq!(line(peer), wanted);
    say(peer, reply);
}

/// The client leaves without another byte.
fn nothing_more(tcp: &mut TcpStream) {
    let mut rest = Vec::new();
    let _ = tcp.read_to_end(&mut rest);
    assert!(rest.is_empty(), "the client sent {:?}", String::from_utf8_lossy(&rest));
}

struct Fake {
    port: u16,
    thread: JoinHandle<()>,
}

impl Fake {
    /// The script gets the socket as it is.
    fn raw(script: impl FnOnce(TcpStream) + Send + 'static) -> Fake {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let thread = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            script(stream);
        });
        Fake { port, thread }
    }

    /// A server that greets, lists `extensions` (the lines after the first one of its answer to `EHLO`), answers
    /// `STARTTLS` with `answer` and gives the script the socket, still plain.
    fn upgrading(extensions: &'static str, answer: &'static [u8], script: impl FnOnce(TcpStream) + Send + 'static) -> Fake {
        Fake::raw(move |mut tcp| {
            say(&mut tcp, "220 mail.example.test ESMTP");
            step(&mut tcp, EHLO, extensions);
            assert_eq!(line(&mut tcp), "STARTTLS");
            tcp.write_all(answer).unwrap();
            script(tcp);
        })
    }

    /// A server that goes into TLS the way `mode` says and gives the script the secured connection. In both modes
    /// the client's `EHLO` is what comes next, after the greeting of a server that had none yet.
    fn secured(mode: TlsMode, pki: Pki, script: impl FnOnce(&mut Secure) + Send + 'static) -> Fake {
        let inside = move |tcp: TcpStream| {
            let mut secure = Secure::new(tcp, &pki);
            secure.handshake().expect("the TLS handshake");
            if mode == TlsMode::Implicit {
                say(&mut secure, "220 mail.example.test ESMTP");
            }
            script(&mut secure);
        };
        match mode {
            TlsMode::Implicit => Fake::raw(inside),
            TlsMode::StartTls => Fake::upgrading(LISTED, GO, inside),
        }
    }

    /// A server whose handshake has to fail: the client refuses the certificate, and nothing of SMTP follows.
    fn refused(mode: TlsMode, pki: Pki) -> Fake {
        let inside = move |tcp: TcpStream| {
            let mut secure = Secure::new(tcp, &pki);
            assert!(secure.handshake().is_err(), "the client went on after a bad certificate");
            nothing_more(&mut secure.tcp);
        };
        match mode {
            TlsMode::Implicit => Fake::raw(inside),
            TlsMode::StartTls => Fake::upgrading(LISTED, GO, inside),
        }
    }

    fn connect(&self, options: Options) -> Result<Client, Error> {
        Client::connect("127.0.0.1", self.port, options)
    }

    /// Waits for the script, so that its assertions count.
    fn finish(self) {
        self.thread.join().expect("the script of the fake server failed");
    }
}

const EHLO: &str = "EHLO openrattle.mail";
const LISTED: &str = "250-mail.example.test\r\n250 STARTTLS";
const GO: &[u8] = b"220 go ahead\r\n";
/// base64 of `\0user\0hunter2`.
const AUTH: &str = "AUTH PLAIN AHVzZXIAaHVudGVyMg==";
const MODES: [TlsMode; 2] = [TlsMode::Implicit, TlsMode::StartTls];

/// With a password, and with leave to send it in clear text: a client that fell back to plain text would.
fn options(tls: Tls) -> Options {
    Options {
        timeout: Duration::from_secs(10),
        auth: Some(("user".to_string(), "hunter2".to_string())),
        allow_cleartext_auth: true,
        tls: Some(tls),
    }
}

fn tls(mode: TlsMode, roots: Arc<Roots>) -> Tls {
    match mode {
        TlsMode::Implicit => Tls::implicit(roots),
        TlsMode::StartTls => Tls::starttls(roots),
    }
}

fn refused_with(result: Result<Client, Error>, alert: AlertDescription) {
    match result.err() {
        Some(Error::Tls(TlsError::Failed(f))) => {
            assert!(!f.from_peer);
            assert_eq!(f.alert.description, alert, "{}", f.reason);
        }
        other => panic!("{other:?}"),
    }
}

// ---- a whole conversation ----

#[test]
fn a_message_goes_over_tls_from_the_first_byte_and_by_starttls() {
    // Larger than one TLS record, and with a line to stuff.
    let mut message = b"Subject: x\r\n\r\n.dot\r\n".to_vec();
    message.extend(b"0123456789\r\n".repeat(5000));
    let sent = [b"Subject: x\r\n\r\n..dot\r\n".to_vec(), b"0123456789\r\n".repeat(5000), b".\r\n".to_vec()].concat();
    for mode in MODES {
        let pki = Pki::new();
        let roots = pki.roots();
        let sent = sent.clone();
        let fake = Fake::secured(mode, pki, move |p| {
            step(p, EHLO, "250-mail.example.test\r\n250 AUTH PLAIN");
            step(p, AUTH, "235 signed in");
            step(p, "MAIL FROM:<a@b.c>", "250 ok");
            step(p, "RCPT TO:<d@e.f>", "250 ok");
            step(p, "DATA", "354 go");
            let mut data = vec![0u8; sent.len()];
            p.read_exact(&mut data).unwrap();
            assert!(data == sent, "the message changed on its way");
            say(p, "250 accepted");
            step(p, "QUIT", "221 bye");
            // The stream ends the way TLS says, with the client's `close_notify`.
            assert_eq!(p.read(&mut [0u8; 1]).unwrap(), 0);
        });
        let mut client = fake.connect(options(tls(mode, roots))).unwrap();
        client.send("a@b.c", &["d@e.f".to_string()], &message).unwrap();
        client.quit().unwrap();
        fake.finish();
    }
}

#[test]
fn implicit_tls_says_nothing_before_the_handshake() {
    let pki = Pki::new();
    let roots = pki.roots();
    let fake = Fake::raw(move |tcp| {
        let mut first = [0u8; 1];
        assert_eq!(tcp.peek(&mut first).unwrap(), 1);
        assert_eq!(first[0], 0x16, "the first byte is a TLS handshake record");
        Secure::new(tcp, &pki).handshake().unwrap();
    });
    // (the server leaves without a greeting)
    let error = fake.connect(options(Tls::implicit(roots))).err();
    assert_eq!(error, Some(Error::Io(io::ErrorKind::UnexpectedEof)));
    fake.finish();
}

#[test]
fn starttls_is_found_in_any_letter_case_and_place() {
    let lists = [
        "250-mail.example.test\r\n250-SIZE 1000\r\n250-StartTls\r\n250 HELP",
        "250-mail.example.test hello\r\n250-starttls\r\n250 8BITMIME",
        "250-mail.example.test\r\n250-PIPELINING\r\n250 STARTTLS",
    ];
    for list in lists {
        let pki = Pki::new();
        let roots = pki.roots();
        let fake = Fake::upgrading(list, GO, move |tcp| {
            let mut secure = Secure::new(tcp, &pki);
            secure.handshake().unwrap();
            step(&mut secure, EHLO, "250 mail.example.test");
            step(&mut secure, AUTH, "235 signed in");
        });
        fake.connect(options(Tls::starttls(roots))).unwrap();
        fake.finish();
    }
}

// ---- the certificate ----

#[test]
fn the_name_to_check_is_the_host_unless_another_is_given() {
    // A certificate for a host name only: the address that is connected to is not in it.
    let only_name = || Pki::with(&[dns("mail.example.test")], (FROM, TO), 1);
    for mode in MODES {
        let fake = Fake::refused(mode, only_name());
        refused_with(fake.connect(options(tls(mode, only_name().roots()))), AlertDescription::BadCertificate);
        fake.finish();

        let fake = Fake::refused(mode, only_name());
        let mut other = tls(mode, only_name().roots());
        other.server_name = Some("other.example.test".to_string());
        refused_with(fake.connect(options(other)), AlertDescription::BadCertificate);
        fake.finish();

        let fake = Fake::secured(mode, only_name(), |p| {
            step(p, EHLO, "250 mail.example.test");
            step(p, AUTH, "235 signed in");
        });
        let mut right = tls(mode, only_name().roots());
        right.server_name = Some("mail.example.test".to_string());
        fake.connect(options(right)).unwrap();
        fake.finish();
    }
}

#[test]
fn a_certificate_that_does_not_verify_is_refused_before_anything_is_sent() {
    let names = [address(&[127, 0, 0, 1])];
    let other_root = certificate("Other Root", "Other Root", &key(5), &key(5), None, (FROM, TO));
    for mode in MODES {
        // Not signed by a root that we trust.
        let fake = Fake::refused(mode, Pki::new());
        let roots = Arc::new(Roots::from_der([other_root.as_slice()]).unwrap());
        refused_with(fake.connect(options(tls(mode, roots))), AlertDescription::UnknownCa);
        fake.finish();

        // No roots: nothing is trusted.
        let fake = Fake::refused(mode, Pki::new());
        refused_with(fake.connect(options(tls(mode, Arc::new(Roots::new())))), AlertDescription::UnknownCa);
        fake.finish();

        // Signed by a key that is not the root's, with the root's name on it.
        let fake = Fake::refused(mode, Pki::with(&names, (FROM, TO), 7));
        let result = fake.connect(options(tls(mode, Pki::new().roots())));
        assert!(matches!(result, Err(Error::Tls(TlsError::Failed(_)))), "{:?}", result.err());
        fake.finish();

        // Out of its time: it ended in 2001.
        let fake = Fake::refused(mode, Pki::with(&names, ("000101000000Z", "010101000000Z"), 1));
        refused_with(fake.connect(options(tls(mode, Pki::new().roots()))), AlertDescription::CertificateExpired);
        fake.finish();
    }
}

#[test]
fn a_name_that_no_certificate_can_be_for_is_refused_before_connecting() {
    // Nobody can listen on port 0: a call that tried it would say `Connect`.
    for host in ["", "a b", "x\0y"] {
        let result = Client::connect(host, 0, options(Tls::starttls(Pki::new().roots())));
        assert!(matches!(result, Err(Error::BadRequest(_))), "{host:?}: {:?}", result.err());
    }
}

// ---- no way back to plain text ----

#[test]
fn a_server_without_starttls_is_an_error_and_nothing_follows_the_ehlo() {
    let lists = [
        "250 mail.example.test",
        "250-mail.example.test\r\n250 AUTH PLAIN",
        // The first line is a name and a greeting, not an extension.
        "250 STARTTLS",
        "250-mail.example.test\r\n250-XSTARTTLS\r\n250-STARTTLS2\r\n250 X STARTTLS",
    ];
    for list in lists {
        let fake = Fake::raw(move |mut tcp| {
            say(&mut tcp, "220 mail.example.test ESMTP");
            step(&mut tcp, EHLO, list);
            nothing_more(&mut tcp);
        });
        assert_eq!(fake.connect(options(Tls::starttls(Pki::new().roots()))).err(), Some(Error::NoTls), "{list}");
        fake.finish();
    }
}

#[test]
fn a_refused_starttls_is_an_error_and_nothing_follows_it() {
    for (answer, refused) in [
        (&b"454 TLS not available\r\n"[..], true),
        (b"501 no\r\n", true),
        (b"502 what\r\n", true),
        (b"250 ok\r\n", false),
        (b"221 bye\r\n", false),
        (b"354 go\r\n", false),
        (b"TLS\r\n", false),
    ] {
        let fake = Fake::upgrading(LISTED, answer, |mut tcp| nothing_more(&mut tcp));
        let error = fake.connect(options(Tls::starttls(Pki::new().roots()))).err();
        let text = String::from_utf8_lossy(answer);
        assert_eq!(error == Some(Error::NoTls), refused, "{text}: {error:?}");
        assert!(refused || matches!(error, Some(Error::Protocol(_))), "{text}: {error:?}");
        fake.finish();
    }
}

#[test]
fn a_refusal_before_starttls_keeps_its_code_and_not_its_text() {
    // Anybody on the path can have sent it, so it is not the server's refusal and its text goes nowhere.
    for (greeting, answer, code) in [
        ("554 never write again", None, 554),
        ("421-never write\r\n421 never write again", None, 421),
        ("220 mail.example.test ESMTP", Some("550 never write again"), 550),
    ] {
        let fake = Fake::raw(move |mut tcp| {
            say(&mut tcp, greeting);
            if let Some(answer) = answer {
                step(&mut tcp, EHLO, answer);
            }
            nothing_more(&mut tcp);
        });
        let error = fake.connect(options(Tls::starttls(Pki::new().roots()))).err().unwrap();
        assert_eq!(error, Error::RefusedBeforeTls(code));
        assert_eq!(error.code(), None);
        let shown = format!("{error} {error:?}");
        assert!(shown.contains(&code.to_string()) && !shown.contains("never"), "{shown}");
        fake.finish();
    }
}

#[test]
fn a_refusal_without_starttls_is_the_servers_with_its_text() {
    let refused = Some(Error::Server(554, "not you".to_string()));
    let fake = Fake::raw(|mut tcp| say(&mut tcp, "554 not you"));
    assert_eq!(fake.connect(Options::default()).err(), refused);
    fake.finish();

    // With TLS from the first byte the server has proved who it is before it greets.
    let pki = Pki::new();
    let roots = pki.roots();
    let fake = Fake::raw(move |tcp| {
        let mut secure = Secure::new(tcp, &pki);
        secure.handshake().unwrap();
        say(&mut secure, "554 not you");
    });
    assert_eq!(fake.connect(options(Tls::implicit(roots))).err(), refused);
    fake.finish();
}

#[test]
fn a_server_that_leaves_after_its_220_is_an_error() {
    let fake = Fake::upgrading(LISTED, GO, drop);
    let error = fake.connect(options(Tls::starttls(Pki::new().roots()))).err();
    // Whether the end is there before the handshake starts or after is a matter of time.
    let ended = matches!(error, Some(Error::Io(_) | Error::Tls(TlsError::Truncated)));
    assert!(ended, "{error:?}");
    fake.finish();

    // The look at the socket alone, once the end has come: not the same as nothing waiting.
    let fake = Fake::raw(drop);
    let stream = TcpStream::connect(("127.0.0.1", fake.port)).unwrap();
    assert_eq!(stream.peek(&mut [0u8; 1]).unwrap(), 0);
    assert_eq!(Transport::Plain(stream).nothing_waiting(), Err(Error::Io(io::ErrorKind::UnexpectedEof)));
    fake.finish();
}

#[test]
fn a_server_that_answers_the_handshake_in_plain_text_is_an_error() {
    // On the TLS port, a server that greets at once, and after `STARTTLS` replies that come just too late to be
    // seen before the handshake starts: they are read as TLS and never as SMTP.
    let plain = |mut tcp: TcpStream| {
        let mut first = [0u8; 1];
        assert_eq!(tcp.peek(&mut first).unwrap(), 1);
        assert_eq!(first[0], 0x16, "the first byte is a TLS handshake record");
        say(&mut tcp, "220 mail.example.test ESMTP\r\n250-mail.example.test\r\n250 AUTH PLAIN\r\n235 signed in");
        let mut rest = Vec::new();
        let _ = tcp.read_to_end(&mut rest);
        for word in ["EHLO", "AUTH"] {
            assert!(!rest.windows(4).any(|w| w == word.as_bytes()), "{word} in plain text");
        }
    };
    for mode in MODES {
        let fake = match mode {
            TlsMode::Implicit => Fake::raw(plain),
            TlsMode::StartTls => Fake::upgrading(LISTED, GO, plain),
        };
        let error = fake.connect(options(tls(mode, Pki::new().roots()))).err();
        assert!(matches!(error, Some(Error::Tls(TlsError::Failed(_)))), "{mode:?}: {error:?}");
        fake.finish();
    }
}

// ---- what came before the handshake ----

#[test]
fn bytes_after_the_220_are_refused_and_no_handshake_starts() {
    // The class of CVE-2011-0411: someone on the path adds replies to the `220`, to be read after the handshake as
    // if the server had sent them encrypted. One write, one segment: they are there when the `220` has been read.
    for answer in [
        &b"220 go ahead\r\n250-mail.example.test\r\n250 AUTH PLAIN\r\n235 signed in\r\n"[..],
        b"220 go ahead\r\n220 go ahead\r\n",
        b"220 go ahead\r\n\x16\x03\x03\x00\x05hello",
        b"220 go ahead\r\n\n",
    ] {
        let fake = Fake::upgrading(LISTED, answer, |mut tcp| nothing_more(&mut tcp));
        let error = fake.connect(options(Tls::starttls(Pki::new().roots()))).err();
        assert!(matches!(error, Some(Error::Protocol(_))), "{error:?}");
        fake.finish();
    }
}

#[test]
fn what_the_server_listed_before_the_handshake_decides_nothing_after_it() {
    // An `EHLO` that is refused inside TLS is not made good by the one from before: no password is sent.
    let pki = Pki::new();
    let roots = pki.roots();
    let fake = Fake::upgrading("250-mail.example.test\r\n250-AUTH PLAIN\r\n250 STARTTLS", GO, move |tcp| {
        let mut secure = Secure::new(tcp, &pki);
        secure.handshake().unwrap();
        step(&mut secure, EHLO, "550 not you");
        assert_eq!(secure.read(&mut [0u8; 1]).unwrap(), 0);
    });
    assert_eq!(fake.connect(options(Tls::starttls(roots))).err(), Some(Error::Server(550, "not you".to_string())));
    fake.finish();
}

// ---- when a password may be sent ----

/// The conversation over a loopback socket, with a client that takes its peer for one on the network.
fn begin_as_remote(fake: &Fake, options: Options) -> Result<Client, Error> {
    let remote: SocketAddr = "192.0.2.1:587".parse().unwrap();
    assert!(!cleartext_auth_allowed(remote.ip(), false));
    let secure = options.tls.as_ref().map(|tls| (tls.mode, client_config("127.0.0.1", tls).unwrap()));
    let stream = TcpStream::connect(("127.0.0.1", fake.port)).unwrap();
    Client::begin(stream, remote, options, secure, Instant::now() + Duration::from_secs(10))
}

#[test]
fn a_password_goes_over_the_network_inside_tls_only_or_with_the_opt_in() {
    // Inside TLS: no opt-in is needed.
    for mode in MODES {
        let pki = Pki::new();
        let roots = pki.roots();
        let fake = Fake::secured(mode, pki, |p| {
            step(p, EHLO, "250 mail.example.test");
            step(p, AUTH, "235 signed in");
        });
        begin_as_remote(&fake, Options { allow_cleartext_auth: false, ..options(tls(mode, roots)) }).unwrap();
        fake.finish();
    }

    // In plain text, whatever the server offers: only with the opt-in.
    for allowed in [false, true] {
        let fake = Fake::raw(move |mut tcp| {
            say(&mut tcp, "220 mail.example.test ESMTP");
            step(&mut tcp, EHLO, "250-mail.example.test\r\n250-STARTTLS\r\n250 AUTH PLAIN");
            if allowed {
                step(&mut tcp, AUTH, "235 signed in");
            }
            nothing_more(&mut tcp);
        });
        let plain = Options { tls: None, allow_cleartext_auth: allowed, ..options(Tls::starttls(Pki::new().roots())) };
        let error = begin_as_remote(&fake, plain).err();
        assert_eq!(error, if allowed { None } else { Some(Error::AuthNotAllowed) });
        fake.finish();
    }
}

// ---- the end, and the time ----

#[test]
fn a_connection_cut_without_close_notify_is_an_error_and_not_the_reason_of_later_ones() {
    let pki = Pki::new();
    let roots = pki.roots();
    let fake = Fake::secured(TlsMode::StartTls, pki, |p| {
        step(p, EHLO, "250 mail.example.test");
        step(p, AUTH, "235 signed in");
        assert_eq!(line(p), "MAIL FROM:<a@b.c>");
        // Gone, as an attacker would cut it: no `close_notify`.
    });
    let started = Instant::now();
    let timeout = Duration::from_millis(1500);
    let mut client = fake.connect(Options { timeout, ..options(Tls::starttls(roots)) }).unwrap();
    let mut send = || client.send("a@b.c", &["d@e.f".to_string()], b"x");
    assert_eq!(send(), Err(Error::Io(io::ErrorKind::UnexpectedEof)));
    // The next call fails for a reason of its own.
    std::thread::sleep(timeout.saturating_sub(started.elapsed()) + Duration::from_millis(20));
    assert_eq!(send(), Err(Error::Timeout));
    fake.finish();
}

#[test]
fn a_record_that_was_changed_on_the_way_is_a_tls_error() {
    let pki = Pki::new();
    let roots = pki.roots();
    let fake = Fake::raw(move |tcp| {
        let mut secure = Secure::new(tcp, &pki);
        secure.handshake().unwrap();
        // An application data record that nobody with the keys has written, in place of the greeting.
        let mut forged = vec![0x17, 3, 3, 0, 32];
        forged.extend([0u8; 32]);
        secure.tcp.write_all(&forged).unwrap();
        let _ = secure.tcp.read_to_end(&mut Vec::new());
    });
    refused_with(fake.connect(options(Tls::implicit(roots))), AlertDescription::BadRecordMac);
    fake.finish();
}

#[test]
fn quit_after_the_timeout_still_says_close_notify() {
    for mode in MODES {
        let pki = Pki::new();
        let roots = pki.roots();
        let fake = Fake::secured(mode, pki, |p| {
            step(p, EHLO, "250 mail.example.test");
            step(p, AUTH, "235 signed in");
            // No `QUIT`, and the clean end that TLS has: a cut would be an error here.
            assert_eq!(p.read(&mut [0u8; 1]).unwrap(), 0);
        });
        let started = Instant::now();
        let timeout = Duration::from_millis(1500);
        let client = fake.connect(Options { timeout, ..options(tls(mode, roots)) }).unwrap();
        std::thread::sleep(timeout.saturating_sub(started.elapsed()) + Duration::from_millis(20));
        assert_eq!(client.quit(), Err(Error::Timeout));
        fake.finish();
    }
}

#[test]
fn the_timeout_counts_the_handshake_and_what_comes_after_it() {
    for silent_handshake in [true, false] {
        let pki = Pki::new();
        let roots = pki.roots();
        let fake = Fake::upgrading(LISTED, GO, move |tcp| {
            let mut secure = Secure::new(tcp, &pki);
            if !silent_handshake {
                secure.handshake().unwrap();
                assert_eq!(line(&mut secure), EHLO);
            }
            // Nothing more comes from here; the client has to leave.
            let _ = secure.tcp.read_to_end(&mut Vec::new());
        });
        let started = Instant::now();
        let options = Options { timeout: Duration::from_millis(800), ..options(Tls::starttls(roots)) };
        assert_eq!(fake.connect(options).err(), Some(Error::Timeout), "silent handshake: {silent_handshake}");
        assert!(started.elapsed() < Duration::from_secs(5));
        fake.finish();
    }
}

/// Writes `bytes` one at a time, 50 ms apart, until the client has gone.
fn drip(peer: &mut impl Write, bytes: &[u8]) {
    for byte in bytes {
        std::thread::sleep(Duration::from_millis(50));
        if peer.write_all(&[*byte]).is_err() {
            return;
        }
    }
}

#[test]
fn a_server_that_sends_a_byte_now_and_then_cannot_hold_the_client() {
    // Each byte comes in time and the whole does not (5 s or more): one deadline covers the conversation.
    let reply = format!("250 {}\r\n", "x".repeat(100));
    for stage in ["greeting", "handshake", "inside TLS"] {
        let pki = Pki::new();
        let roots = pki.roots();
        let reply = reply.clone();
        let fake = match stage {
            "greeting" => Fake::raw(move |mut tcp| drip(&mut tcp, reply.as_bytes())),
            "handshake" => Fake::upgrading(LISTED, GO, move |mut tcp| {
                // The answer that the server's end of TLS has for the `ClientHello`, a byte at a time.
                let mut conn = ServerConnection::new(server_config(&pki), Box::new(SystemRandom));
                let mut answer = Vec::new();
                while answer.is_empty() {
                    let mut hello = [0u8; 4096];
                    let n = tcp.read(&mut hello).unwrap();
                    assert_eq!(conn.receive(&hello[..n]).unwrap(), n);
                    answer = conn.output();
                }
                assert!(answer.len() > 100, "{} bytes take less than 5 s", answer.len());
                drip(&mut tcp, &answer);
            }),
            _ => Fake::upgrading(LISTED, GO, move |tcp| {
                let mut secure = Secure::new(tcp, &pki);
                secure.handshake().unwrap();
                assert_eq!(line(&mut secure), EHLO);
                drip(&mut secure, reply.as_bytes());
            }),
        };
        let started = Instant::now();
        let options = Options { timeout: Duration::from_millis(1000), ..options(Tls::starttls(roots)) };
        assert_eq!(fake.connect(options).err(), Some(Error::Timeout), "{stage}");
        assert!(started.elapsed() < Duration::from_secs(3), "{stage}: {:?}", started.elapsed());
        fake.finish();
    }
}

#[test]
fn the_debug_form_shows_the_tls_settings_and_no_password() {
    let text = format!("{:?}", options(Tls::starttls(Pki::new().roots())));
    assert!(text.contains("tls: Some(Tls { roots: 1, server_name: None, mode: StartTls })"), "{text}");
    assert!(!text.contains("hunter2"), "{text}");
}
