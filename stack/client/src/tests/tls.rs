//! `https://` and `wss://` against a live `openssl s_server`, over loopback, with a test CA that each test makes
//! with `openssl req` and `openssl x509` and throws away.
//!
//! The server is started with one suite and one group (`-ciphersuites TLS_CHACHA20_POLY1305_SHA256 -groups X25519`),
//! and in one test with `TLS_AES_128_GCM_SHA256` alone. Where `openssl` is not installed (or is not OpenSSL 3.0 or
//! newer) a test prints why and passes: a skip, not a check. The tests need to start a process, which Rattle's `std` cannot,
//! so they are built only where a panic unwinds (as the live tests of `tls`), and only on Unix, for the socket
//! that the server listens on.
//!
//! What is shown here: a GET and an open stream work for an ECDSA P-256 leaf, an ECDSA P-384 leaf, an RSA leaf (the
//! server signs with RSA-PSS) and a chain with an intermediate; a wrong name, an unknown root, an empty set of roots,
//! an expired certificate and one that is not valid yet are each refused with their own text and the right alert,
//! before any request byte is sent; no `Options.tls` refuses the URL without a connection; a server that ends the
//! connection without `close_notify` in the middle of the body, or after all of it, is an error and not a short
//! answer; a `wss://` echo works over `s_server` as a raw pipe, and `ws://` and `wss://` are never mixed up.

use crate::request::Request;
use crate::websocket::connect_secure;
use crate::{open, send, Error, Options, Roots};
use http::request::{parse as parse_request, Parsed};
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use tls::client::CertError;
use tls::error::AlertDescription;
use tls::stream::Error as TlsError;
use ws::connection::Connection;
use ws::decode::{Limits, Message};
use ws::handshake::accept;

// ---------------------------------------------------------------------------------------------------------------
// The tools: `openssl`, a folder, a CA, certificates

fn openssl(args: &[&str], folder: &Path) -> Result<Vec<u8>, String> {
    let out = Command::new("openssl").args(args).current_dir(folder).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(format!("openssl {args:?}: {}", String::from_utf8_lossy(&out.stderr)))
    }
}

/// Why the live tests cannot run here, or `None` if they can.
pub(super) fn why_not() -> Option<String> {
    let version = match Command::new("openssl").arg("version").output() {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).trim().to_string(),
        _ => return Some("no `openssl` program on the path, so no live server to test against".to_string()),
    };
    // `s_server -groups` and `-ciphersuites`, and TLS 1.3 only, are there from OpenSSL 3.0.
    let (major, minor) = version
        .strip_prefix("OpenSSL ")
        .and_then(|v| v.split(' ').next())
        .and_then(|v| v.split_once('.'))
        .map(|(a, rest)| (a.parse::<u32>().unwrap_or(0), rest.split('.').next().and_then(|m| m.parse::<u32>().ok()).unwrap_or(0)))
        .unwrap_or((0, 0));
    if (major, minor) < (3, 0) {
        return Some(format!("`openssl version` says {version:?}; the tests need OpenSSL 3.0 or newer"));
    }
    None
}

macro_rules! live {
    () => {
        if let Some(why) = why_not() {
            println!("skipped: {why}");
            return;
        }
    };
}

pub(super) struct Folder(pub(super) PathBuf);

impl Folder {
    pub(super) fn new() -> Folder {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let name = format!("rattle-client-tls-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::SeqCst));
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&path).unwrap();
        Folder(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone, Copy)]
pub(super) enum Kind {
    P256,
    P384,
    Rsa,
}

#[derive(Clone, Copy)]
pub(super) enum When {
    Valid,
    Expired,
    NotYet,
}

/// A certificate made for the test, as the files that the server and the client need.
pub(super) struct Issued {
    pub(super) key: String,
    pub(super) pem: String,
    pub(super) der: Vec<u8>,
}

fn generate_key(folder: &Path, kind: Kind, file: &str) {
    match kind {
        Kind::P256 => openssl(&["ecparam", "-name", "prime256v1", "-genkey", "-noout", "-out", file], folder),
        Kind::P384 => openssl(&["ecparam", "-name", "secp384r1", "-genkey", "-noout", "-out", file], folder),
        Kind::Rsa => openssl(&["genpkey", "-algorithm", "RSA", "-pkeyopt", "rsa_keygen_bits:2048", "-out", file], folder),
    }
    .unwrap();
}

/// A self-signed CA called `cn`, with its files `NAME.key`, `NAME.pem` and the DER of the certificate.
pub(super) fn make_ca(folder: &Path, name: &str, cn: &str) -> Issued {
    let (key, pem) = (format!("{name}.key"), format!("{name}.pem"));
    generate_key(folder, Kind::P256, &key);
    openssl(
        &[
            "req", "-new", "-x509", "-key", &key, "-subj", &format!("/CN={cn}"), "-days", "2", "-sha256",
            "-addext", "basicConstraints=critical,CA:TRUE", "-addext", "keyUsage=critical,keyCertSign,cRLSign",
            "-out", &pem,
        ],
        folder,
    )
    .unwrap();
    let der = openssl(&["x509", "-in", &pem, "-outform", "DER"], folder).unwrap();
    Issued { key, pem, der }
}

/// An intermediate CA `cn`, signed by `issuer`.
pub(super) fn make_intermediate(folder: &Path, name: &str, cn: &str, issuer: &Issued) -> Issued {
    let (key, pem, csr, ext) = (format!("{name}.key"), format!("{name}.pem"), format!("{name}.csr"), format!("{name}.ext"));
    generate_key(folder, Kind::P256, &key);
    openssl(&["req", "-new", "-key", &key, "-subj", &format!("/CN={cn}"), "-out", &csr], folder).unwrap();
    std::fs::write(folder.join(&ext), "basicConstraints=critical,CA:TRUE,pathlen:0\nkeyUsage=critical,keyCertSign,cRLSign\n").unwrap();
    openssl(
        &["x509", "-req", "-in", &csr, "-CA", &issuer.pem, "-CAkey", &issuer.key, "-CAcreateserial", "-days", "2",
          "-sha256", "-extfile", &ext, "-out", &pem],
        folder,
    )
    .unwrap();
    let der = openssl(&["x509", "-in", &pem, "-outform", "DER"], folder).unwrap();
    Issued { key, pem, der }
}

/// A server certificate for `names` (`DNS:localhost,IP:127.0.0.1`), signed by `issuer`.
pub(super) fn make_leaf(folder: &Path, name: &str, kind: Kind, names: &str, when: When, issuer: &Issued) -> Issued {
    make_leaf_for("serverAuth", folder, name, kind, names, when, issuer)
}

/// `make_leaf` with another `purpose` as the extended key usage: `clientAuth` for a client.
pub(super) fn make_leaf_for(
    purpose: &str,
    folder: &Path,
    name: &str,
    kind: Kind,
    names: &str,
    when: When,
    issuer: &Issued,
) -> Issued {
    let (key, pem, csr, ext) = (format!("{name}.key"), format!("{name}.pem"), format!("{name}.csr"), format!("{name}.ext"));
    generate_key(folder, kind, &key);
    openssl(&["req", "-new", "-key", &key, "-subj", "/CN=server", "-out", &csr], folder).unwrap();
    std::fs::write(
        folder.join(&ext),
        format!("subjectAltName={names}\nbasicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\nextendedKeyUsage={purpose}\n"),
    )
    .unwrap();
    match when {
        When::Valid => {
            openssl(
                &["x509", "-req", "-in", &csr, "-CA", &issuer.pem, "-CAkey", &issuer.key, "-CAcreateserial", "-sha256",
                  "-extfile", &ext, "-days", "2", "-out", &pem],
                folder,
            )
            .unwrap();
        }
        // `openssl x509` cannot start a certificate in the past or the future before OpenSSL 3.4 (`-not_before`);
        // `openssl ca` can say both dates, and it has done so for a long time.
        When::Expired | When::NotYet => {
            let (start, end) = match when {
                When::Expired => ("20200101000000Z", "20200102000000Z"),
                _ => ("20990101000000Z", "20990102000000Z"),
            };
            let (config, database, serial) = (format!("{name}.cnf"), format!("{name}.db"), format!("{name}.serial"));
            std::fs::write(folder.join(&database), "").unwrap();
            std::fs::write(folder.join(&serial), "0A\n").unwrap();
            std::fs::write(
                folder.join(&config),
                format!(
                    "[ca]\ndefault_ca = c\n[c]\ndatabase = {database}\nnew_certs_dir = .\nserial = {serial}\ndefault_md = sha256\n\
                     policy = p\nunique_subject = no\n[p]\ncommonName = supplied\n"
                ),
            )
            .unwrap();
            openssl(
                &["ca", "-batch", "-config", &config, "-in", &csr, "-cert", &issuer.pem, "-keyfile", &issuer.key,
                  "-startdate", start, "-enddate", end, "-extfile", &ext, "-notext", "-out", &pem],
                folder,
            )
            .unwrap();
        }
    }
    let der = openssl(&["x509", "-in", &pem, "-outform", "DER"], folder).unwrap();
    Issued { key, pem, der }
}

pub(super) fn roots_of(certificates: &[&Issued]) -> Arc<Roots> {
    Arc::new(Roots::from_der(certificates.iter().map(|c| &c.der[..])).unwrap())
}

fn options_with(roots: Arc<Roots>) -> Options {
    Options { timeout: Duration::from_secs(30), tls: Some(roots), ..Options::default() }
}

// ---------------------------------------------------------------------------------------------------------------
// The server

/// Where `s_server` listens: on a Unix socket in the test's own folder.
#[cfg(not(target_os = "macos"))]
mod behind {
    use std::path::{Path, PathBuf};
    use std::process::Child;

    pub type Place = PathBuf;
    pub type Stream = std::os::unix::net::UnixStream;

    pub fn args(name: &str) -> [&str; 2] {
        ["-unix", name]
    }

    /// The place, once the server listens there.
    pub fn place(_: &Child, folder: &Path, name: &str) -> Option<Place> {
        let socket = folder.join(name);
        // A connection that closes at once costs the server one failed handshake, and it goes on.
        Stream::connect(&socket).is_ok().then_some(socket)
    }
}

/// Where `s_server` listens: on a loopback port that the system picks for it. (`s_server -unix` ends at once on macOS,
/// with "ai_family not supported".)
#[cfg(target_os = "macos")]
mod behind {
    use std::net::{SocketAddr, TcpStream};
    use std::path::Path;
    use std::process::{Child, Command};

    pub type Place = SocketAddr;
    pub type Stream = TcpStream;

    pub fn args(_: &str) -> [&str; 2] {
        ["-accept", "127.0.0.1:0"]
    }

    /// The place, once the server listens there. `lsof`, which is part of macOS, names the port that this one process
    /// listens on; `s_server` prints it only without `-quiet`, among the bytes of the connection.
    pub fn place(child: &Child, _: &Path, _: &str) -> Option<Place> {
        let out = Command::new("/usr/sbin/lsof")
            .args(["-nP", "-a", "-p", &child.id().to_string(), "-iTCP", "-sTCP:LISTEN", "-Fn"])
            .output()
            .expect("lsof runs");
        let text = String::from_utf8_lossy(&out.stdout);
        text.lines().find_map(|line| line.strip_prefix('n')?.parse().ok())
    }
}

/// `openssl s_server` behind a loopback port. It speaks TLS 1.3 with one suite and one group of those that this
/// client offers. Dropped, it is stopped.
///
/// The server listens where [`behind`] says, and this test holds the port and passes the bytes on. So no test picks a
/// port and gives it up again for a server to take, which another test could take first.
struct Server {
    child: Child,
    port: u16,
    ended: Arc<AtomicBool>,
}

impl Server {
    /// `-WWW`: answers `GET /FILE` with a file of `folder`, as HTTP/1.0 with no length, and ends with `close_notify`.
    fn files(folder: &Path, leaf: &Issued, chain: Option<&Issued>) -> Server {
        Server::start(folder, leaf, chain, &["-WWW"], false)
    }

    fn start(folder: &Path, leaf: &Issued, chain: Option<&Issued>, mode: &[&str], piped: bool) -> Server {
        Server::with_suite("TLS_CHACHA20_POLY1305_SHA256", folder, leaf, chain, mode, piped)
    }

    fn with_suite(
        suite: &str,
        folder: &Path,
        leaf: &Issued,
        chain: Option<&Issued>,
        mode: &[&str],
        piped: bool,
    ) -> Server {
        static NUMBER: AtomicUsize = AtomicUsize::new(0);
        let name = format!("server{}.sock", NUMBER.fetch_add(1, Ordering::Relaxed));
        let mut command = Command::new("openssl");
        command
            .arg("s_server")
            .args(behind::args(&name))
            .args(["-tls1_3", "-quiet"])
            .args(["-ciphersuites", suite, "-groups", "X25519"])
            .args(["-cert", &leaf.pem, "-key", &leaf.key])
            .args(["-alpn", "http/1.1"]);
        if let Some(chain) = chain {
            command.args(["-cert_chain", &chain.pem]);
        }
        let (stdin, stdout) = if piped { (Stdio::piped(), Stdio::piped()) } else { (Stdio::null(), Stdio::null()) };
        let mut child = command.args(mode).current_dir(folder).stdin(stdin).stdout(stdout).stderr(Stdio::null()).spawn().unwrap();
        let started = Instant::now();
        let place = loop {
            if let Some(place) = behind::place(&child, folder, &name) {
                break place;
            }
            assert!(matches!(child.try_wait(), Ok(None)), "openssl s_server ended at once");
            assert!(started.elapsed() < Duration::from_secs(20), "openssl s_server did not listen");
            thread::sleep(Duration::from_millis(20));
        };
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let ended = Arc::new(AtomicBool::new(false));
        let stop = ended.clone();
        thread::spawn(move || {
            for client in listener.incoming() {
                if stop.load(Ordering::SeqCst) {
                    return;
                }
                if let (Ok(client), Ok(server)) = (client, behind::Stream::connect(&place)) {
                    pass_on(client, server);
                }
            }
        });
        Server { child, port, ended }
    }

    fn address(&self) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], self.port))
    }
}

/// Copies both ways until each side has ended, and passes each end on.
fn pass_on(client: TcpStream, server: behind::Stream) {
    let (mut from_client, mut to_client) = (client.try_clone().unwrap(), client);
    let (mut from_server, mut to_server) = (server.try_clone().unwrap(), server);
    thread::spawn(move || {
        let _ = std::io::copy(&mut from_client, &mut to_server);
        let _ = to_server.shutdown(Shutdown::Write);
    });
    thread::spawn(move || {
        let _ = std::io::copy(&mut from_server, &mut to_client);
        let _ = to_client.shutdown(Shutdown::Write);
    });
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        // Wakes the thread that waits for a connection, so that it ends too.
        self.ended.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.address());
    }
}

/// The text of the file that the server serves: lines with a number, `lines` of them.
fn page(lines: usize) -> Vec<u8> {
    (0..lines).flat_map(|i| format!("line {i:06} of the file served over TLS\n").into_bytes()).collect()
}

fn get(url: &str) -> Request {
    Request::new("GET", url).unwrap()
}

/// What a refused handshake says: the alert (ours, not the peer's) and the fixed text.
fn refusal(error: &Error) -> (AlertDescription, &'static str) {
    match error {
        Error::Tls(TlsError::Failed(failed)) => {
            assert!(!failed.from_peer, "the refusal is ours: {error:?}");
            (failed.alert.description, failed.reason)
        }
        other => panic!("not a refusal of the handshake: {other:?}"),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// https://

#[test]
fn a_get_over_https_gives_the_file_for_each_kind_of_leaf_key() {
    live!();
    let folder = Folder::new();
    let ca = make_ca(&folder.0, "ca", "Test CA");
    let body = page(300);
    std::fs::write(folder.0.join("page.txt"), &body).unwrap();
    // The signature of CertificateVerify is the server's proof of its key: ECDSA P-256, ECDSA P-384, RSA-PSS.
    for (kind, name) in [(Kind::P256, "p256"), (Kind::P384, "p384"), (Kind::Rsa, "rsa")] {
        let leaf = make_leaf(&folder.0, name, kind, "DNS:localhost,IP:127.0.0.1", When::Valid, &ca);
        let server = Server::files(&folder.0, &leaf, None);
        let options = options_with(roots_of(&[&ca]));
        // The name is the host of the URL: by name, and by address.
        for host in ["localhost", "127.0.0.1"] {
            let answer = send(&get(&format!("https://{host}:{}/page.txt", server.port)), &options)
                .unwrap_or_else(|e| panic!("{name} {host}: {e:?}"));
            assert_eq!(answer.status, 200, "{name} {host}");
            assert_eq!(answer.body, body, "{name} {host}");
        }
    }
}

#[test]
fn a_server_that_has_only_aes_128_gcm_is_reached_over_https() {
    live!();
    let folder = Folder::new();
    let ca = make_ca(&folder.0, "ca", "Test CA");
    let body = page(3000);
    std::fs::write(folder.0.join("page.txt"), &body).unwrap();
    let leaf = make_leaf(&folder.0, "leaf", Kind::P256, "DNS:localhost", When::Valid, &ca);
    let server = Server::with_suite("TLS_AES_128_GCM_SHA256", &folder.0, &leaf, None, &["-WWW"], false);
    let url = format!("https://localhost:{}/page.txt", server.port);
    let answer = send(&get(&url), &options_with(roots_of(&[&ca]))).unwrap();
    assert_eq!((answer.status, answer.body), (200, body));
}

#[test]
fn a_chain_with_an_intermediate_in_the_order_sent_is_accepted() {
    live!();
    let folder = Folder::new();
    let root = make_ca(&folder.0, "root", "Test Root");
    let inter = make_intermediate(&folder.0, "inter", "Test Intermediate", &root);
    let leaf = make_leaf(&folder.0, "leaf", Kind::P256, "DNS:localhost", When::Valid, &inter);
    std::fs::write(folder.0.join("page.txt"), page(10)).unwrap();
    let server = Server::files(&folder.0, &leaf, Some(&inter));
    let answer = send(&get(&format!("https://localhost:{}/page.txt", server.port)), &options_with(roots_of(&[&root]))).unwrap();
    assert_eq!((answer.status, answer.body), (200, page(10)));
    // The intermediate itself as the only root is not the root that signed it: it is a root of its own.
    let answer = send(&get(&format!("https://localhost:{}/page.txt", server.port)), &options_with(roots_of(&[&inter]))).unwrap();
    assert_eq!(answer.status, 200);
}

#[test]
fn a_chain_without_its_intermediate_is_not_trusted() {
    live!();
    let folder = Folder::new();
    let root = make_ca(&folder.0, "root", "Test Root");
    let inter = make_intermediate(&folder.0, "inter", "Test Intermediate", &root);
    let leaf = make_leaf(&folder.0, "leaf", Kind::P256, "DNS:localhost", When::Valid, &inter);
    // The server sends the leaf alone. The path from it to the root has a gap, and the client builds none.
    let server = Server::files(&folder.0, &leaf, None);
    let error = send(&get(&format!("https://localhost:{}/x", server.port)), &options_with(roots_of(&[&root]))).unwrap_err();
    assert_eq!(refusal(&error).0, AlertDescription::UnknownCa);
}

#[test]
fn a_stream_over_https_is_read_to_the_servers_close_notify() {
    live!();
    let folder = Folder::new();
    let ca = make_ca(&folder.0, "ca", "Test CA");
    let leaf = make_leaf(&folder.0, "leaf", Kind::P256, "DNS:localhost", When::Valid, &ca);
    let body = page(5000);
    std::fs::write(folder.0.join("big.txt"), &body).unwrap();
    let server = Server::files(&folder.0, &leaf, None);
    let opened = open(&get(&format!("https://localhost:{}/big.txt", server.port)), &options_with(roots_of(&[&ca]))).unwrap();
    assert_eq!(opened.head.status, 200);
    let mut got = Vec::new();
    let mut body_reader = opened.body;
    body_reader.read_to_end(&mut got).unwrap();
    assert_eq!(got, body);
}

#[test]
fn a_certificate_for_another_name_is_refused_with_its_own_text() {
    live!();
    let folder = Folder::new();
    let ca = make_ca(&folder.0, "ca", "Test CA");
    // A good certificate from the trusted CA, for a name that is not the one asked for.
    let leaf = make_leaf(&folder.0, "other", Kind::P256, "DNS:other.example", When::Valid, &ca);
    let server = Server::files(&folder.0, &leaf, None);
    let options = options_with(roots_of(&[&ca]));
    for host in ["localhost", "127.0.0.1"] {
        let error = send(&get(&format!("https://{host}:{}/page.txt", server.port)), &options).unwrap_err();
        let (alert, reason) = refusal(&error);
        assert_eq!(alert, AlertDescription::BadCertificate, "{host}");
        assert_eq!(reason, "the certificate is not valid for the name that was asked for", "{host}");
        assert!(error_text(&error).contains("not valid for the name"), "{}", error_text(&error));
    }
}

fn error_text(error: &Error) -> String {
    match error {
        Error::Tls(tls) => tls.to_string(),
        other => format!("{other:?}"),
    }
}

#[test]
fn a_root_that_is_not_the_servers_issuer_is_refused_with_its_own_text() {
    live!();
    let folder = Folder::new();
    let ca = make_ca(&folder.0, "ca", "Test CA");
    let other = make_ca(&folder.0, "other", "Another CA");
    let leaf = make_leaf(&folder.0, "leaf", Kind::P256, "DNS:localhost", When::Valid, &ca);
    let server = Server::files(&folder.0, &leaf, None);
    let url = format!("https://localhost:{}/page.txt", server.port);
    for (roots, what) in [(roots_of(&[&other]), "another CA"), (Arc::new(Roots::new()), "no roots at all")] {
        let error = send(&get(&url), &options_with(roots)).unwrap_err();
        let (alert, reason) = refusal(&error);
        assert_eq!(alert, AlertDescription::UnknownCa, "{what}");
        assert_eq!(reason, "the certificate has no path to a trusted root", "{what}");
    }
    // The server's own certificate is not a root just because it was sent.
    let error = send(&get(&url), &options_with(roots_of(&[]))).unwrap_err();
    assert_eq!(refusal(&error).0, AlertDescription::UnknownCa);
}

#[test]
fn an_expired_certificate_and_one_not_yet_valid_are_refused_with_their_own_text() {
    live!();
    let folder = Folder::new();
    let ca = make_ca(&folder.0, "ca", "Test CA");
    for (when, name) in [(When::Expired, "old"), (When::NotYet, "future")] {
        let leaf = make_leaf(&folder.0, name, Kind::P256, "DNS:localhost", when, &ca);
        let server = Server::files(&folder.0, &leaf, None);
        let error = send(&get(&format!("https://localhost:{}/page.txt", server.port)), &options_with(roots_of(&[&ca]))).unwrap_err();
        let (alert, reason) = refusal(&error);
        assert_eq!(alert, AlertDescription::CertificateExpired, "{name}");
        assert_eq!(reason, "a certificate in the chain has expired or is not valid yet", "{name}");
        // The reason that the verifier has for it is in the one text: see `CertError::Expired`.
        assert_eq!(CertError::Expired.alert(), AlertDescription::CertificateExpired);
    }
}

#[test]
fn nothing_of_the_request_is_sent_to_a_server_that_was_refused() {
    live!();
    let folder = Folder::new();
    let ca = make_ca(&folder.0, "ca", "Test CA");
    let leaf = make_leaf(&folder.0, "leaf", Kind::P256, "DNS:localhost", When::Valid, &ca);
    let server = Server::files(&folder.0, &leaf, None);
    // A recognizable text in the request: through a recording proxy, the server side never sees a byte of it
    // in the clear, and the refused handshake ends before the client writes its (protected) request at all.
    let proxy = Proxy::start(server.address(), Cut::None);
    let marker = "words that must stay inside";
    let request = get(&format!("https://localhost:{}/page.txt", proxy.port)).header("Authorization", marker).unwrap();
    let error = send(&request, &options_with(roots_of(&[&make_ca(&folder.0, "other", "Another CA")]))).unwrap_err();
    assert_eq!(refusal(&error).0, AlertDescription::UnknownCa);
    let seen = proxy.finish();
    // Only the ClientHello and the client's alert went to the server.
    assert!(!seen.from_client.windows(marker.len()).any(|w| w == marker.as_bytes()));
    assert!(seen.from_client.len() < 1024, "{} bytes from the client", seen.from_client.len());
}

// ---------------------------------------------------------------------------------------------------------------
// The connection that is cut

/// What goes wrong on the way back from the server.
#[derive(Clone, Copy)]
enum Cut {
    /// Nothing: a control that the proxy is not the cause.
    None,
    /// The connection is closed (no `close_notify`) after this many bytes from the server.
    After(usize),
    /// Everything arrives but the last 24 bytes, the `close_notify` record, and then the connection is closed (when
    /// the server has been silent for a second).
    DropCloseNotify,
}

/// A TCP proxy to the server that can cut the way back.
struct Proxy {
    port: u16,
    thread: thread::JoinHandle<Seen>,
}

struct Seen {
    from_client: Vec<u8>,
}

impl Proxy {
    fn start(upstream: SocketAddr, cut: Cut) -> Proxy {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let thread = thread::spawn(move || {
            let (mut client, _) = listener.accept().unwrap();
            let mut server = TcpStream::connect(upstream).unwrap();
            let (mut client_in, mut server_in) = (client.try_clone().unwrap(), server.try_clone().unwrap());
            // Client to server: all of it, and what it was.
            let up = thread::spawn(move || {
                let mut seen = Vec::new();
                let mut buf = [0u8; 4096];
                while let Ok(n) = client_in.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    seen.extend_from_slice(&buf[..n]);
                    if server_in.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
                let _ = server_in.shutdown(std::net::Shutdown::Write);
                seen
            });
            // Server to client, with the cut.
            let mut sent = 0usize;
            let mut pending: Vec<u8> = Vec::new();
            let mut buf = [0u8; 4096];
            // `s_server` waits for our `close_notify` before it closes, so the end of its data is a second of
            // silence (it has written everything, its own `close_notify` included, long before).
            server.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
            'relay: loop {
                let n = loop {
                    match server.read(&mut buf) {
                        // (a signal, and no end: a read with a timeout is not started again by the system)
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                        read => break read.unwrap_or(0),
                    }
                };
                if n == 0 {
                    break;
                }
                match cut {
                    Cut::None => {
                        let _ = client.write_all(&buf[..n]);
                    }
                    Cut::After(limit) => {
                        let room = limit.saturating_sub(sent).min(n);
                        let _ = client.write_all(&buf[..room]);
                        sent += room;
                        if sent >= limit {
                            break;
                        }
                    }
                    Cut::DropCloseNotify => {
                        // Whole records are passed on at once, except a protected record of 19 bytes: that is the
                        // `close_notify` (an alert of 2 bytes, its type and a tag of 16), and it is held back for good.
                        pending.extend_from_slice(&buf[..n]);
                        while pending.len() >= 5 {
                            let len = usize::from(pending[3]) << 8 | usize::from(pending[4]);
                            if pending.len() < 5 + len {
                                continue 'relay;
                            }
                            let record: Vec<u8> = pending.drain(..5 + len).collect();
                            if !(record[0] == 0x17 && len == 19) {
                                let _ = client.write_all(&record);
                            }
                        }
                    }
                }
            }
            let _ = client.shutdown(std::net::Shutdown::Both);
            let _ = server.shutdown(std::net::Shutdown::Both);
            Seen { from_client: up.join().unwrap() }
        });
        Proxy { port, thread }
    }

    fn finish(self) -> Seen {
        self.thread.join().unwrap()
    }
}

#[test]
fn a_connection_that_ends_without_close_notify_is_an_error_in_the_middle_of_the_body_and_after_all_of_it() {
    live!();
    let folder = Folder::new();
    let ca = make_ca(&folder.0, "ca", "Test CA");
    let leaf = make_leaf(&folder.0, "leaf", Kind::P256, "DNS:localhost", When::Valid, &ca);
    // The server sends 250 KB with no length: the body ends where the server closes, so a cut cannot be told from
    // the end of the body except by the `close_notify`.
    let body = page(6000);
    std::fs::write(folder.0.join("big.txt"), &body).unwrap();
    let server = Server::files(&folder.0, &leaf, None);
    let options = options_with(roots_of(&[&ca]));

    // Control: the proxy that cuts nothing gives the whole body.
    let proxy = Proxy::start(server.address(), Cut::None);
    let answer = send(&get(&format!("https://localhost:{}/big.txt", proxy.port)), &options).unwrap();
    assert_eq!(answer.body, body);
    proxy.finish();

    // In the middle of the body.
    let proxy = Proxy::start(server.address(), Cut::After(100_000));
    let error = send(&get(&format!("https://localhost:{}/big.txt", proxy.port)), &options).unwrap_err();
    assert_eq!(error, Error::Tls(TlsError::Truncated));
    assert!(error.is_cut_off());
    proxy.finish();

    // After every byte of the body, but without the `close_notify`: this is the cut that looks like a whole answer.
    let proxy = Proxy::start(server.address(), Cut::DropCloseNotify);
    let error = send(&get(&format!("https://localhost:{}/big.txt", proxy.port)), &options).unwrap_err();
    assert_eq!(error, Error::Tls(TlsError::Truncated));
    proxy.finish();

    // The same for a stream that is read as it comes: the bytes before the cut are read, then the error.
    let proxy = Proxy::start(server.address(), Cut::DropCloseNotify);
    let mut opened = open(&get(&format!("https://localhost:{}/big.txt", proxy.port)), &options).unwrap();
    let mut got = Vec::new();
    let error = opened.body.read_to_end(&mut got).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::UnexpectedEof);
    assert!(error.to_string().contains("close_notify"), "{error}");
    assert_eq!(got, body, "every byte before the missing close_notify was read");
    proxy.finish();
}

// ---------------------------------------------------------------------------------------------------------------
// wss://

/// The server's side of a `wss://` test: `openssl s_server` with its standard input and output as the connection,
/// which is a raw pipe to the decrypted bytes. The test is the WebSocket server on that pipe.
struct Pipe {
    from_client: ChildStdout,
    to_client: ChildStdin,
}

impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.from_client.read(buf)
    }
}

impl Write for Pipe {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.to_client.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.to_client.flush()
    }
}

#[test]
fn a_stream_over_https_lasts_while_data_keeps_coming_and_each_read_waits_the_timeout() {
    live!();
    let folder = Folder::new();
    let ca = make_ca(&folder.0, "ca", "Test CA");
    let leaf = make_leaf(&folder.0, "leaf", Kind::P256, "DNS:localhost", When::Valid, &ca);
    let mut server = Server::start(&folder.0, &leaf, None, &[], true);
    let port = server.port;
    let mut pipe = Pipe { from_client: server.child.stdout.take().unwrap(), to_client: server.child.stdin.take().unwrap() };
    // The server: the head at once, then an event every 700 ms, six of them; then its input ends, and `s_server`
    // closes with a `close_notify`.
    let feeder = thread::spawn(move || {
        let mut seen = Vec::new();
        let mut buf = [0u8; 1024];
        while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = pipe.read(&mut buf).unwrap();
            assert!(n > 0, "the client went away before its request was read");
            seen.extend_from_slice(&buf[..n]);
        }
        pipe.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n").unwrap();
        for i in 0..6 {
            thread::sleep(Duration::from_millis(700));
            pipe.write_all(format!("data: {i}\n\n").as_bytes()).unwrap();
        }
    });
    // The timeout is 1.5 s: the whole stream lasts about 4 s, and no read waits longer than 1.5 s.
    let options = Options { timeout: Duration::from_millis(1500), ..options_with(roots_of(&[&ca])) };
    let started = Instant::now();
    let mut opened = open(&get(&format!("https://localhost:{port}/events")), &options).unwrap();
    assert_eq!(opened.head.status, 200);
    let mut got = Vec::new();
    opened.body.read_to_end(&mut got).unwrap();
    assert_eq!(String::from_utf8(got).unwrap(), (0..6).map(|i| format!("data: {i}\n\n")).collect::<String>());
    assert!(started.elapsed() > Duration::from_millis(3500), "{:?}", started.elapsed());
    feeder.join().unwrap();
}

#[test]
fn a_wss_echo_works_over_a_raw_pipe_of_s_server() {
    live!();
    let folder = Folder::new();
    let ca = make_ca(&folder.0, "ca", "Test CA");
    let leaf = make_leaf(&folder.0, "leaf", Kind::P256, "DNS:localhost", When::Valid, &ca);
    let mut server = Server::start(&folder.0, &leaf, None, &[], true);
    let port = server.port;
    let mut pipe = Pipe { from_client: server.child.stdout.take().unwrap(), to_client: server.child.stdin.take().unwrap() };
    // The WebSocket server: reads the upgrade request, answers it, and echoes until the client closes.
    let echo = thread::spawn(move || {
        let mut buf = Vec::new();
        let (request, used) = loop {
            if let Parsed::Done(request, used) = parse_request(&buf).unwrap() {
                break (request, used);
            }
            let mut chunk = [0u8; 512];
            let n = pipe.read(&mut chunk).unwrap();
            assert!(n > 0, "the client went away before the upgrade request");
            buf.extend_from_slice(&chunk[..n]);
        };
        let handshake = accept(&request, &["echo"]).unwrap();
        pipe.write_all(&handshake.response().to_head_bytes()).unwrap();
        let mut socket = ws::blocking::Socket::new(pipe, Connection::server(Limits::new(1 << 16)), buf[used..].to_vec());
        let mut first = true;
        while let Ok(Some(message)) = socket.recv() {
            // The first answer takes longer than the timeout of the options: the read that waits for it has no
            // time limit of that timeout.
            if std::mem::take(&mut first) {
                thread::sleep(Duration::from_millis(2500));
            }
            let sent = match message {
                Message::Text(text) => socket.send_text(&text),
                Message::Binary(data) => socket.send_binary(&data),
            };
            if sent.is_err() {
                break;
            }
        }
    });
    // A timeout of two seconds covers connecting, TLS and the upgrade, and no more: the socket after the upgrade
    // waits for as long as the next message takes, which here is longer.
    let options = Options { timeout: Duration::from_secs(2), ..options_with(roots_of(&[&ca])) };
    let mut connected = connect_secure(&format!("wss://localhost:{port}/echo"), &["chat", "echo"], &options).unwrap();
    assert_eq!(connected.protocol.as_deref(), Some("echo"));
    let socket = &mut connected.socket;
    thread::sleep(Duration::from_secs(3));
    socket.send_text("one").unwrap();
    assert_eq!(socket.recv().unwrap(), Some(Message::Text("one".into())));
    // (from here a missing echo ends the test in half a minute and does not hang it)
    socket.get_ref().get_ref().set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    socket.send_text("one").unwrap();
    let big = vec![0x5Au8; 40_000];
    socket.send_binary(&big).unwrap();
    socket.send_text("three").unwrap();
    assert_eq!(socket.recv().unwrap(), Some(Message::Text("one".into())));
    assert_eq!(socket.recv().unwrap(), Some(Message::Binary(big)));
    assert_eq!(socket.recv().unwrap(), Some(Message::Text("three".into())));
    socket.close(ws::close::CloseCode::NORMAL, "done").unwrap();
    assert_eq!(socket.recv().unwrap(), None);
    drop(connected);
    drop(server);
    echo.join().unwrap();
}

#[test]
fn a_wss_server_with_the_wrong_certificate_is_refused_before_the_upgrade_request_is_sent() {
    live!();
    let folder = Folder::new();
    let ca = make_ca(&folder.0, "ca", "Test CA");
    let leaf = make_leaf(&folder.0, "leaf", Kind::P256, "DNS:other.example", When::Valid, &ca);
    let server = Server::start(&folder.0, &leaf, None, &[], true);
    let proxy = Proxy::start(server.address(), Cut::None);
    let error = match connect_secure(&format!("wss://localhost:{}/echo", proxy.port), &[], &options_with(roots_of(&[&ca]))) {
        Err(error) => error,
        Ok(_) => panic!("connected to a server whose certificate is for another name"),
    };
    assert_eq!(refusal(&error).1, "the certificate is not valid for the name that was asked for");
    assert!(proxy.finish().from_client.len() < 1024);
}
