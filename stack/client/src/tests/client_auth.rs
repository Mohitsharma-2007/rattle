//! A server that asks who its clients are, with everything that decides it: `ServerConnection` of `tls` with the
//! `ClientRootVerifier` of `x509`, against `openssl s_client` with certificates that OpenSSL made. (It is here and not in
//! one of those two crates because the tools for that are: `tls.rs`.) A proof that is wrong cannot be had from OpenSSL,
//! which refuses a key that is not that of its certificate: `tls/src/client_auth_tests.rs` has those.

use super::tls::{make_ca, make_intermediate, make_leaf, make_leaf_for, roots_of, why_not, Folder, Issued, Kind, When};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use tls::client_auth::ClientAuth;
use tls::connection::{EcdsaP256, ServerConfig, ServerConnection, Status, SystemRandom};
use tls::error::AlertDescription;
use x509::trust::{ClientRootVerifier, Roots};

const LINE: &str = "who am I\n";

/// How a connection ended for the server: the alert that it refused the client with, or who the client was.
type Outcome = Result<Option<Vec<u8>>, AlertDescription>;

/// The first client. If OpenSSL ends before it connects, the test fails and does not wait for ever.
fn accept(listener: &TcpListener) -> TcpStream {
    listener.set_nonblocking(true).unwrap();
    let started = Instant::now();
    loop {
        match listener.accept() {
            Ok((tcp, _)) => {
                tcp.set_nonblocking(false).unwrap();
                return tcp;
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => {}
            Err(e) => panic!("no client: {e}"),
        }
        assert!(started.elapsed() < Duration::from_secs(20), "openssl s_client did not connect");
        thread::sleep(Duration::from_millis(5));
    }
}

/// Serves one connection: each line comes back to a client that is let in.
fn serve(listener: TcpListener, config: ServerConfig) -> Outcome {
    let mut tcp = accept(&listener);
    tcp.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let mut conn = ServerConnection::new(Arc::new(config), Box::new(SystemRandom));
    let mut buf = [0u8; 4096];
    loop {
        let n = tcp.read(&mut buf).expect("the client says something");
        assert!(n > 0, "the client left: {:?}", conn.status());
        let mut at = 0;
        while at < n {
            match conn.receive(&buf[at..n]) {
                Ok(taken) => at += taken,
                Err(_) => break,
            }
            let data = conn.read(1 << 16);
            conn.write(&data).unwrap();
        }
        let who = conn.client_certificate().map(<[u8]>::to_vec);
        let status = conn.status();
        if status == Status::Closing {
            conn.close();
        }
        // (the client may be gone when it has said goodbye)
        let _ = tcp.write_all(&conn.output());
        match status {
            Status::Closing => return Ok(who),
            Status::Failed(failed) => {
                assert!(!failed.from_peer && who.is_none(), "{failed:?}");
                return Err(failed.alert.description);
            }
            _ => {}
        }
    }
}

/// The files and roots of one test.
struct World {
    folder: Folder,
    server: Issued,
    roots: Arc<Roots>,
}

impl World {
    /// Connects `openssl s_client` as `client`, with the certificate of its issuer beside it if one is given.
    fn connect(&self, setting: fn(Box<dyn tls::client_auth::ClientCertVerifier>) -> ClientAuth, client: Option<(&Issued, Option<&Issued>)>) -> Outcome {
        let key = std::fs::read_to_string(self.folder.0.join(&self.server.key)).unwrap();
        let signer = Box::new(EcdsaP256(tls::pem::p256_key(&key).unwrap()));
        let mut config = ServerConfig::new(vec![self.server.der.clone()], signer);
        config.client_auth = setting(Box::new(ClientRootVerifier::new(self.roots.clone())));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let server = thread::spawn(move || serve(listener, config));
        let mut command = Command::new("openssl");
        command.args(["s_client", "-connect", &address, "-tls1_3", "-quiet", "-no_ign_eof"]).current_dir(&self.folder.0);
        if let Some((leaf, issuer)) = client {
            command.args(["-cert", &leaf.pem, "-key", &leaf.key]);
            if let Some(issuer) = issuer {
                command.args(["-cert_chain", &issuer.pem]);
            }
        }
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        // (a client that is refused may be gone already)
        let mut stdin = child.stdin.take().unwrap();
        let _ = stdin.write_all(LINE.as_bytes());
        let _ = stdin.flush();
        // The line comes back, or the end does. Then the end of its input ends OpenSSL.
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
        drop(stdin);
        let said = child.wait_with_output().unwrap().stderr;
        let said = String::from_utf8_lossy(&said);
        let outcome = server.join().unwrap_or_else(|_| panic!("the server failed; openssl said: {said}"));
        assert_eq!(line, if outcome.is_ok() { LINE } else { "" }, "only a client that is let in gets an answer: {said}");
        outcome
    }
}

#[test]
fn openssl_s_client_is_let_in_by_its_certificate_alone_and_each_wrong_one_gets_its_alert() {
    if let Some(why) = why_not() {
        assert!(std::env::var_os("CI").is_none(), "CI must run the live OpenSSL tests, but {why}");
        println!("skipped: {why}");
        return;
    }
    let folder = Folder::new();
    let dir = &folder.0;
    let root = make_ca(dir, "root", "Clients Root");
    let inter = make_intermediate(dir, "inter", "Clients Inter", &root);
    let stranger = make_ca(dir, "stranger", "Somebody Else");
    let server = make_leaf(dir, "server", Kind::P256, "DNS:localhost", When::Valid, &root);
    let person = |name: &str, kind, when, issuer: &Issued| {
        make_leaf_for("clientAuth", dir, name, kind, "email:ann@corp.example", when, issuer)
    };
    // ECDSA P-256 and P-384 and RSA-PSS as the proof.
    let good = [Kind::P256, Kind::P384, Kind::Rsa].map(|kind| {
        let name = match kind {
            Kind::P256 => "p256",
            Kind::P384 => "p384",
            Kind::Rsa => "rsa",
        };
        person(name, kind, When::Valid, &inter)
    });
    let unknown = person("unknown", Kind::P256, When::Valid, &stranger);
    let old = person("old", Kind::P256, When::Expired, &root);
    let early = person("early", Kind::P256, When::NotYet, &root);
    let roots = roots_of(&[&root]);
    let world = World { server, roots, folder };

    for setting in [ClientAuth::Optional, ClientAuth::Required] {
        for leaf in &good {
            assert_eq!(world.connect(setting, Some((leaf, Some(&inter)))), Ok(Some(leaf.der.clone())), "{}", leaf.pem);
        }
        // The same without the certificate that links it to the root, and one of a root that the server does not have.
        assert_eq!(world.connect(setting, Some((&good[0], None))), Err(AlertDescription::UnknownCa));
        assert_eq!(world.connect(setting, Some((&unknown, Some(&stranger)))), Err(AlertDescription::UnknownCa));
        assert_eq!(world.connect(setting, Some((&old, None))), Err(AlertDescription::CertificateExpired));
        assert_eq!(world.connect(setting, Some((&early, None))), Err(AlertDescription::CertificateExpired));
        // A certificate for a server, of the same authority.
        assert_eq!(world.connect(setting, Some((&world.server, None))), Err(AlertDescription::BadCertificate));
    }
    assert_eq!(world.connect(ClientAuth::Optional, None), Ok(None));
    assert_eq!(world.connect(ClientAuth::Required, None), Err(AlertDescription::CertificateRequired));
}
