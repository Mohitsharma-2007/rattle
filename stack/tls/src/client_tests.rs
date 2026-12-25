//! Tests of `client.rs`. The happy paths run against `ServerConnection`; every fault runs against a server
//! written here from the RFC (`Fake`), which can send each message wrong in one way, and which checks what the
//! client sends back (its `Finished`, its answer to a `KeyUpdate`). The traces of RFC 8448 run the client
//! machine on the messages of section 3, and the key that signs is pinned: no test accepts every certificate.

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use crate::builder::unhex;
    use crate::client::harness::{self, Pinned};
    use crate::client::*;
    use crate::client_hello::ClientHello;
    use crate::connection::harness::{self as server_harness, Scripted};
    use crate::connection::{EcdsaP256, Limits, ServerConfig, ServerConnection, Status as ServerStatus};
    use crate::error::{Alert, AlertDescription as A};
    use crate::extension::{self, Extension, KeyShareEntry, types};
    use crate::handshake::{self, MessageReader, types as ht};
    use crate::recordlayer::{Event, RecordLayer};
    use crate::schedule::{EarlySecret, TrafficSecret, Transcript};
    use crate::server::{self, CertificateEntryOut};
    use crate::suite::Suite;

    const CHUNKS: [usize; 3] = [1, 100, 1 << 20];

    fn key() -> crypto::p256::SigningKey {
        server_harness::key()
    }

    fn leaf() -> Vec<u8> {
        server_harness::chain()[0].clone()
    }

    fn pinned() -> Box<dyn CertVerifier> {
        Box::new(Pinned { leaf: leaf(), key: key().verifying_key() })
    }

    fn client_with(config: ClientConfig) -> ClientConnection {
        ClientConnection::new(Arc::new(config), Box::new(Scripted::new(90))).unwrap()
    }

    fn client() -> ClientConnection {
        client_with(harness::config(pinned()))
    }

    /// Offers `bytes` until all of it has been taken, in pieces of `chunk`.
    fn feed(client: &mut ClientConnection, bytes: &[u8], chunk: usize) -> Result<(), Failed> {
        for piece in bytes.chunks(chunk) {
            let mut at = 0;
            while at < piece.len() {
                let taken = client.receive(&piece[at..])?;
                assert!(taken > 0, "a client that takes nothing");
                at += taken;
            }
        }
        Ok(())
    }

    fn failed(client: &ClientConnection) -> Failed {
        match client.status() {
            Status::Failed(f) => f,
            other => panic!("expected a failure, got {other:?}"),
        }
    }

    // ---------------------------------------------------------------------------
    // A server written for the tests

    #[derive(Clone)]
    struct Opts {
        suite: u16,
        /// The suite of the HelloRetryRequest: None is that of the ServerHello.
        retry_suite: Option<u16>,
        group: u16,
        /// The version that `supported_versions` of the ServerHello selects.
        version: u16,
        /// None: the session id of the hello. Some: this.
        echo: Option<Vec<u8>>,
        /// How many HelloRetryRequests to send, one for each hello that comes.
        retries: u32,
        retry_group: Option<u16>,
        retry_cookie: Option<Vec<u8>>,
        /// The key share of the ServerHello: None is the honest one.
        share: Option<Vec<u8>>,
        no_share: bool,
        psk: bool,
        /// The index that `pre_shared_key` names.
        psk_index: u16,
        /// The PSK that the key schedule starts with: None is a handshake without one.
        early: Option<[u8; 32]>,
        /// The messages after the ServerHello, in order. `Fin` is the `Finished`.
        order: Vec<Msg>,
        ee_extra: Option<(u16, Vec<u8>)>,
        alpn: Option<Vec<u8>>,
        context: Vec<u8>,
        cert_extension: bool,
        empty_chain: bool,
        scheme: u16,
        bad_signature: bool,
        bad_finished: bool,
        short_finished: bool,
        /// After the first message of the flight: this, and nothing more of the flight.
        stop_with: Option<Stop>,
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum Stop {
        Alert(A),
        Data,
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum Msg {
        Ee,
        Cert,
        Cv,
        Fin,
        /// A `KeyUpdate` and a `NewSessionTicket`, which are not for this place.
        Update,
        Ticket,
    }

    impl Opts {
        fn honest() -> Opts {
            Opts {
                suite: CIPHER_SUITE,
                retry_suite: None,
                group: GROUP,
                version: 0x0304,
                echo: None,
                retries: 0,
                retry_group: Some(GROUP),
                retry_cookie: None,
                share: None,
                no_share: false,
                psk: false,
                psk_index: 0,
                early: None,
                order: vec![Msg::Ee, Msg::Cert, Msg::Cv, Msg::Fin],
                ee_extra: None,
                alpn: Some(b"h2".to_vec()),
                context: Vec::new(),
                cert_extension: false,
                empty_chain: false,
                scheme: 0x0403,
                bad_signature: false,
                bad_finished: false,
                short_finished: false,
                stop_with: None,
            }
        }
    }

    #[derive(PartialEq, Eq)]
    enum Phase {
        Hello,
        WaitFinished,
        Done,
    }

    struct Fake {
        layer: RecordLayer,
        o: Opts,
        transcript: Transcript,
        retries_left: u32,
        first_hello: Vec<u8>,
        phase: Phase,
        /// Every handshake message in the order sent or received, for the independent hash of the tests.
        log: Vec<Vec<u8>>,
        client_hs: Option<TrafficSecret>,
        application_client: Option<TrafficSecret>,
        application_server: Option<TrafficSecret>,
        read_secret: Option<TrafficSecret>,
        write_secret: Option<TrafficSecret>,
        /// What the client's `Finished` was: Some(true) if right.
        client_finished: Option<bool>,
        /// The types of the handshake messages that the client sent (after its first hello).
        client_messages: Vec<u8>,
        data: Vec<u8>,
        alerts: Vec<Alert>,
        ccs_seen: usize,
    }

    impl Fake {
        fn new(o: Opts) -> Fake {
            let mut layer = RecordLayer::new(1 << 16);
            layer.set_ccs_window(true);
            Fake {
                layer,
                retries_left: o.retries,
                o,
                transcript: Transcript::new(),
                first_hello: Vec::new(),
                phase: Phase::Hello,
                log: Vec::new(),
                client_hs: None,
                application_client: None,
                application_server: None,
                read_secret: None,
                write_secret: None,
                client_finished: None,
                client_messages: Vec::new(),
                data: Vec::new(),
                alerts: Vec::new(),
                ccs_seen: 0,
            }
        }

        /// Takes the client's bytes and returns what the server answers.
        fn on_bytes(&mut self, bytes: &[u8]) -> Vec<u8> {
            let mut at = 0;
            while at < bytes.len() {
                at += self.layer.push(&bytes[at..]);
                while let Some(event) = self.layer.next().expect("the client's records are good") {
                    self.on_event(event);
                }
            }
            self.layer.take_output()
        }

        fn on_event(&mut self, event: Event) {
            match event {
                Event::Ignored => self.ccs_seen += 1,
                Event::Data(data) => self.data.extend(data),
                Event::Alert(alert) | Event::UnprotectedAlert(alert) => self.alerts.push(alert),
                Event::Message(message) => match self.phase {
                    Phase::Hello => self.on_hello(message.as_bytes()),
                    Phase::WaitFinished => {
                        self.client_messages.push(message.msg_type());
                        assert_eq!(message.msg_type(), ht::FINISHED);
                        let hash = self.transcript.hash();
                        let ok = self.client_hs.as_ref().unwrap().finished_key().verify(&hash, message.body());
                        self.client_finished = Some(ok);
                        self.layer.set_read_keys(self.application_client.as_ref().unwrap()).unwrap();
                        self.read_secret = self.application_client.take();
                        self.phase = Phase::Done;
                    }
                    Phase::Done => {
                        self.client_messages.push(message.msg_type());
                        if message.msg_type() == ht::KEY_UPDATE {
                            let next = self.read_secret.as_ref().unwrap().next();
                            self.layer.set_read_keys(&next).unwrap();
                            self.read_secret = Some(next);
                        }
                    }
                },
            }
        }

        fn on_hello(&mut self, hello_bytes: &[u8]) {
            let hello = ClientHello::parse_message(hello_bytes).unwrap();
            self.layer.set_ccs_window(true);
            let echo = self.o.echo.clone().unwrap_or_else(|| hello.legacy_session_id.to_vec());
            if self.retries_left > 0 {
                self.retries_left -= 1;
                if self.first_hello.is_empty() {
                    self.first_hello = hello_bytes.to_vec();
                    self.transcript = Transcript::after_retry_of(hello_bytes).unwrap();
                } else {
                    self.transcript.add(hello_bytes).unwrap();
                }
                let request = server::write_hello_retry_request(
                    &echo,
                    self.o.retry_suite.unwrap_or(self.o.suite),
                    self.o.retry_group,
                    self.o.retry_cookie.as_deref(),
                )
                .unwrap();
                self.transcript.add(&request).unwrap();
                self.layer.write_handshake(&request).unwrap();
                return;
            }
            self.transcript.add(hello_bytes).unwrap();
            let secret = [0x42u8; 32];
            let shares = hello.key_shares.unwrap();
            // (a client that sent no share is answered with a share anyway: the test is about its refusal)
            let (public, shared) = if self.o.group == SECP256R1 {
                let key = crypto::ecdh_p256::SecretKey::from_bytes(&secret).unwrap();
                let shared = match shares.find(SECP256R1) {
                    Some(entry) => key.shared_secret(entry.key_exchange).unwrap(),
                    None => [1; 32],
                };
                (key.public_key().to_vec(), shared)
            } else {
                let shared = match shares.find(GROUP) {
                    Some(entry) => {
                        crypto::x25519::shared_secret(&secret, entry.key_exchange.try_into().unwrap()).unwrap()
                    }
                    None => [1; 32],
                };
                (crypto::x25519::public_key(&secret).to_vec(), shared)
            };
            let share = self.o.share.clone().unwrap_or(public);
            let key_share =
                extension::write_key_share_server(&KeyShareEntry { group: self.o.group, key_exchange: &share })
                    .unwrap();
            let versions = self.o.version.to_be_bytes();
            let psk = self.o.psk_index.to_be_bytes();
            let mut list = vec![Extension { kind: types::SUPPORTED_VERSIONS, data: &versions }];
            if !self.o.no_share {
                list.push(Extension { kind: types::KEY_SHARE, data: &key_share });
            }
            if self.o.psk {
                list.push(Extension { kind: types::PRE_SHARED_KEY, data: &psk });
            }
            let mut body = crate::reader::Writer::new();
            body.u16(0x0303);
            body.bytes(&[0x33; 32]);
            body.vec(1, 0, |w| {
                w.bytes(&echo);
                Ok(())
            })
            .unwrap();
            body.u16(self.o.suite);
            body.u8(0);
            extension::write_extensions(&mut body, &list).unwrap();
            let server_hello = handshake::write_message(ht::SERVER_HELLO, &body.finish()).unwrap();
            self.transcript.add(&server_hello).unwrap();
            self.log.push(server_hello.clone());
            let early = match self.o.early {
                Some(psk) => EarlySecret::with_psk(&crate::schedule::Psk::from_bytes(psk)),
                None => EarlySecret::without_psk(),
            };
            let handshake = early.into_handshake(&shared);
            let hash = self.transcript.hash();
            let (client_hs, server_hs) = (handshake.client_traffic(&hash), handshake.server_traffic(&hash));
            self.layer.write_handshake(&server_hello).unwrap();
            self.layer.write_compatibility_ccs().unwrap();
            // (a number that is no suite of ours is for the client to refuse)
            self.layer.set_suite(Suite::from_id(self.o.suite).unwrap_or(Suite::ChaCha20Poly1305));
            self.layer.set_write_keys(&server_hs);
            self.layer.set_read_keys(&client_hs).unwrap();
            let mut finished_hash = None;
            for msg in self.o.order.clone() {
                let message = match msg {
                    Msg::Ee => {
                        let alpn = self.o.alpn.as_ref().map(|n| extension::write_alpn_selected(n).unwrap());
                        let mut list: Vec<Extension<'_>> =
                            alpn.iter().map(|d| Extension { kind: types::ALPN, data: d }).collect();
                        if let Some((kind, data)) = &self.o.ee_extra {
                            list.push(Extension { kind: *kind, data });
                        }
                        server::write_encrypted_extensions(&list).unwrap()
                    }
                    Msg::Cert => {
                        let chain = server_harness::chain();
                        let empty = [Extension { kind: 0x0005, data: &[0] }];
                        let entries: Vec<CertificateEntryOut<'_>> = chain
                            .iter()
                            .map(|c| CertificateEntryOut {
                                cert_data: c,
                                extensions: if self.o.cert_extension { &empty } else { &[] },
                            })
                            .collect();
                        if self.o.empty_chain {
                            let mut w = crate::reader::Writer::new();
                            w.u8(0);
                            w.vec(3, 0, |_| Ok(())).unwrap();
                            handshake::write_message(ht::CERTIFICATE, &w.finish()).unwrap()
                        } else {
                            server::write_certificate(&self.o.context, &entries).unwrap()
                        }
                    }
                    Msg::Cv => {
                        let signed = server::certificate_verify_input(true, &self.transcript.hash());
                        let signer = if self.o.bad_signature {
                            crypto::p256::SigningKey::from_bytes(&[9u8; 32]).unwrap()
                        } else {
                            key()
                        };
                        server::write_certificate_verify(self.o.scheme, &signer.sign(&signed).to_der()).unwrap()
                    }
                    Msg::Update => handshake::write_message(ht::KEY_UPDATE, &[0]).unwrap(),
                    Msg::Ticket => handshake::write_message(ht::NEW_SESSION_TICKET, &[0; 20]).unwrap(),
                    Msg::Fin => {
                        let mut data = server_hs.finished_key().verify_data(&self.transcript.hash());
                        if self.o.bad_finished {
                            data[0] ^= 1;
                        }
                        let data = if self.o.short_finished { &data[..31] } else { &data[..] };
                        handshake::write_message(ht::FINISHED, data).unwrap()
                    }
                };
                self.transcript.add(&message).unwrap();
                self.log.push(message.clone());
                if msg == Msg::Fin {
                    finished_hash = Some(self.transcript.hash());
                }
                self.layer.write_handshake(&message).unwrap();
                match self.o.stop_with {
                    Some(Stop::Alert(alert)) => return self.layer.write_alert(Alert::fatal(alert)).unwrap(),
                    Some(Stop::Data) => return self.layer.write_data(b"too early").unwrap(),
                    None => {}
                }
            }
            let hash = finished_hash.unwrap_or_else(|| self.transcript.hash());
            let main = handshake.into_main();
            let (application_client, application_server) = (main.client_traffic(&hash), main.server_traffic(&hash));
            self.layer.set_write_keys(&application_server);
            self.write_secret = Some(application_server);
            self.application_server = None;
            self.application_client = Some(application_client);
            self.client_hs = Some(client_hs);
            self.phase = Phase::WaitFinished;
        }

        fn send_message(&mut self, message_type: u8, body: &[u8]) {
            let message = handshake::write_message(message_type, body).unwrap();
            self.layer.write_handshake(&message).unwrap();
        }

        fn send_data(&mut self, data: &[u8]) {
            self.layer.write_data(data).unwrap();
        }

        /// A `KeyUpdate` from the server with this value, and then the new write keys.
        fn send_update(&mut self, request: u8) {
            self.send_message(ht::KEY_UPDATE, &[request]);
            let next = self.write_secret.as_ref().unwrap().next();
            self.layer.set_write_keys(&next);
            self.write_secret = Some(next);
        }

        fn take(&mut self) -> Vec<u8> {
            self.layer.take_output()
        }
    }

    /// Runs the hello and the flight between a client and a fake server, in pieces of `chunk`. Returns the client's
    /// result: Ok if it took everything the server wrote.
    fn handshake_with(client: &mut ClientConnection, fake: &mut Fake, chunk: usize) -> Result<(), Failed> {
        for _ in 0..8 {
            let out = client.output();
            if out.is_empty() {
                return Ok(());
            }
            let answer = fake.on_bytes(&out);
            feed(client, &answer, chunk)?;
        }
        Ok(())
    }

    /// A client that has finished its handshake with a fake server, and the server.
    fn connected() -> (ClientConnection, Fake) {
        let mut c = client();
        let mut f = Fake::new(Opts::honest());
        handshake_with(&mut c, &mut f, 1 << 20).unwrap();
        assert_eq!(c.status(), Status::Connected { alpn: Some(b"h2".to_vec()) });
        assert_eq!(f.client_finished, Some(true));
        (c, f)
    }

    /// Runs a handshake with this server and returns the client's failure.
    fn refusal(o: Opts) -> Failed {
        let mut c = client();
        let mut f = Fake::new(o);
        let result = handshake_with(&mut c, &mut f, 1 << 20);
        let failed = result.expect_err("the client must refuse");
        assert_eq!(failed, self::failed(&c));
        // The alert went out (in the clear: the client has no keys of its own before its Finished), and the
        // connection takes nothing more.
        f.on_bytes(&c.output());
        assert_eq!(f.alerts, [failed.alert], "{failed:?}");
        assert_eq!(c.receive(b"more"), Err(failed));
        failed
    }

    fn alert_of(o: Opts) -> A {
        refusal(o).alert.description
    }

    // ---------------------------------------------------------------------------
    // The hello

    #[test]
    fn the_first_hello_has_the_extensions_and_nothing_else() {
        let mut c = client();
        // Nothing can be written before the handshake is done.
        assert_eq!(c.write(b"x"), Ok(0));
        let out = c.output();
        let hello = ClientHello::parse_message(&out[5..]).expect("the strict reader takes it");
        assert_eq!((out[0], out[1..3].to_vec()), (22, vec![3, 3]));
        assert_eq!(hello.cipher_suites.iter().collect::<Vec<_>>(), [CIPHER_SUITE, 0x1301]);
        assert_eq!(hello.supported_versions.unwrap().iter().collect::<Vec<_>>(), [0x0304]);
        assert_eq!(hello.supported_groups.unwrap().iter().collect::<Vec<_>>(), [GROUP, SECP256R1]);
        assert_eq!(hello.signature_algorithms.unwrap().iter().collect::<Vec<_>>(), [ECDSA_SECP256R1_SHA256]);
        assert_eq!(hello.server_name, Some("example.test"));
        let alpn = hello.alpn.unwrap();
        assert_eq!(alpn.iter().collect::<Vec<_>>(), [&b"h2"[..], &b"http/1.1"[..]]);
        let shares: Vec<(u16, usize)> =
            hello.key_shares.unwrap().iter().map(|e| (e.group, e.key_exchange.len())).collect();
        assert_eq!(shares, [(GROUP, 32), (SECP256R1, 65)]);
        assert_eq!(hello.legacy_session_id.len(), 32);
        assert_eq!(hello.cookie, None);
        assert!(hello.pre_shared_key.is_none() && hello.psk_modes.is_none());
        // The record is the whole output.
        assert_eq!(out.len(), 5 + u16::from_be_bytes([out[3], out[4]]) as usize);
    }

    #[test]
    fn an_address_is_not_sent_as_a_server_name_and_a_name_is_checked() {
        let config = ClientConfig::new(ServerName::parse("192.0.2.7").unwrap(), pinned());
        assert_eq!(config.server_name, ServerName::Ip("192.0.2.7".parse().unwrap()));
        let out = client_with(config).output();
        let hello = ClientHello::parse_message(&out[5..]).unwrap();
        assert_eq!(hello.server_name, None);
        assert_eq!(ServerName::parse("::1").unwrap(), ServerName::Ip("::1".parse().unwrap()));
        assert_eq!(ServerName::parse("a.b-c_d.example").unwrap(), ServerName::Dns("a.b-c_d.example".into()));
        for bad in ["", "a b", "exa\0mple.test", "a..b", ".a", "a.", "münchen.test"] {
            assert_eq!(ServerName::parse(bad), Err(NameError), "{bad:?}");
        }
    }

    #[test]
    fn a_failing_random_source_or_a_bad_protocol_name_starts_no_connection() {
        for fail_on in 1..=4 {
            let mut random = Scripted::new(1);
            random.fail_on = Some(fail_on);
            let config = Arc::new(harness::config(pinned()));
            assert_eq!(ClientConnection::new(config, Box::new(random)).unwrap_err(), StartError::NoRandom, "{fail_on}");
        }
        let mut config = harness::config(pinned());
        config.alpn = vec![Vec::new()];
        let error = ClientConnection::new(Arc::new(config), Box::new(Scripted::new(1))).unwrap_err();
        assert!(matches!(error, StartError::BadConfig(_)), "{error:?}");
    }

    #[test]
    fn the_hello_that_asks_for_a_retry_has_no_share() {
        let mut config = harness::config(pinned());
        config.ask_for_retry = true;
        let out = client_with(config).output();
        let hello = ClientHello::parse_message(&out[5..]).unwrap();
        assert!(hello.key_shares.unwrap().is_empty());
        assert_eq!(hello.supported_groups.unwrap().iter().collect::<Vec<_>>(), [GROUP, SECP256R1]);
    }

    // ---------------------------------------------------------------------------
    // Against the server of this crate

    fn server_config() -> Arc<ServerConfig> {
        let mut config = ServerConfig::new(server_harness::chain(), Box::new(EcdsaP256(key())));
        config.alpn = vec![b"h2".to_vec()];
        Arc::new(config)
    }

    /// Carries bytes between the two until neither has more to say.
    fn pump(client: &mut ClientConnection, server: &mut ServerConnection, chunk: usize) {
        for _ in 0..16 {
            let out = client.output();
            let back = server.output();
            if out.is_empty() && back.is_empty() {
                return;
            }
            for piece in out.chunks(chunk) {
                let mut at = 0;
                while at < piece.len() {
                    at += server.receive(&piece[at..]).expect("the server takes it");
                }
            }
            feed(client, &back, chunk).expect("the client takes it");
        }
    }

    #[test]
    fn a_client_and_a_server_connection_finish_the_handshake_in_any_piece_size_and_send_data_both_ways() {
        for chunk in CHUNKS {
            let mut c = client();
            let mut s = ServerConnection::new(server_config(), Box::new(Scripted::new(40)));
            pump(&mut c, &mut s, chunk);
            assert_eq!(c.status(), Status::Connected { alpn: Some(b"h2".to_vec()) }, "chunk {chunk}");
            assert!(matches!(s.status(), ServerStatus::Connected { .. }));
            let up: Vec<u8> = (0..20_000u32).map(|i| i as u8).collect();
            let down: Vec<u8> = (0..30_000u32).map(|i| (i * 7) as u8).collect();
            let (mut sent_up, mut sent_down, mut got_up, mut got_down) = (0, 0, Vec::new(), Vec::new());
            while got_up.len() < up.len() || got_down.len() < down.len() {
                sent_up += c.write(&up[sent_up..]).unwrap();
                sent_down += s.write(&down[sent_down..]).unwrap();
                pump(&mut c, &mut s, chunk);
                got_up.extend(s.read(1 << 20));
                got_down.extend(c.read(1 << 20));
            }
            assert_eq!((got_up, got_down), (up, down), "chunk {chunk}");
        }
    }

    #[test]
    fn the_servers_certificate_can_be_read_once_the_handshake_is_done_and_not_before() {
        let mut c = client();
        let mut s = ServerConnection::new(server_config(), Box::new(Scripted::new(40)));
        assert_eq!(c.peer_certificate(), None);
        pump(&mut c, &mut s, 1 << 20);
        // The first of the chain, which has two; and still there after the end.
        assert_eq!(c.peer_certificate(), Some(&leaf()[..]));
        s.close();
        pump(&mut c, &mut s, 1 << 20);
        assert_eq!((c.status(), c.peer_certificate()), (Status::Closing, Some(&leaf()[..])));
        // One that the verifier refused is not given.
        let mut c = client_with(harness::config(Box::new(Pinned { leaf: vec![0x30, 0], key: key().verifying_key() })));
        let mut s = ServerConnection::new(server_config(), Box::new(Scripted::new(40)));
        s.receive(&c.output()).unwrap();
        assert!(c.receive(&s.output()).is_err());
        assert_eq!(c.peer_certificate(), None);
    }

    #[test]
    fn a_hello_without_a_share_gets_a_retry_request_from_the_server_and_the_second_hello_finishes() {
        let mut config = harness::config(pinned());
        config.ask_for_retry = true;
        let mut c = client_with(config);
        let mut s = ServerConnection::new(server_config(), Box::new(Scripted::new(40)));
        pump(&mut c, &mut s, 1 << 20);
        assert_eq!(c.status(), Status::Connected { alpn: Some(b"h2".to_vec()) });
        assert!(matches!(s.status(), ServerStatus::Connected { .. }));
        c.write(b"after the retry").unwrap();
        pump(&mut c, &mut s, 7);
        assert_eq!(s.read(100), b"after the retry");
    }

    #[test]
    fn the_key_updates_of_the_server_connection_and_our_own_go_through() {
        let mut config = harness::config(pinned());
        config.limits.rekey_after = 2;
        let mut c = client_with(config);
        let mut limits = Limits::default();
        limits.rekey_after = 2;
        let config = Arc::new(ServerConfig { limits, ..Arc::try_unwrap(server_config()).ok().unwrap() });
        let mut s = ServerConnection::new(config, Box::new(Scripted::new(40)));
        pump(&mut c, &mut s, 1 << 20);
        for round in 0..7u8 {
            c.write(&[round; 10]).unwrap();
            s.write(&[round; 20]).unwrap();
            pump(&mut c, &mut s, 1 << 20);
            assert_eq!(s.read(100), vec![round; 10], "round {round}");
            assert_eq!(c.read(100), vec![round; 20], "round {round}");
        }
        assert!(matches!(c.status(), Status::Connected { .. }), "{:?}", c.status());
    }

    #[test]
    fn a_close_notify_ends_both_sides_cleanly_and_a_cut_is_a_truncation() {
        let mut c = client();
        let mut s = ServerConnection::new(server_config(), Box::new(Scripted::new(40)));
        pump(&mut c, &mut s, 1 << 20);
        c.write(b"bye").unwrap();
        pump(&mut c, &mut s, 1 << 20);
        assert_eq!(c.end_of_input(), Err(crate::connection::Truncated));
        s.close();
        pump(&mut c, &mut s, 1 << 20);
        assert_eq!(c.status(), Status::Closing);
        assert_eq!(c.end_of_input(), Ok(()));
        // Our side is still open (a half close) until we close it.
        assert_eq!(c.write(b"more"), Ok(4));
        c.close();
        assert_eq!(c.write(b"more"), Ok(0));
        // The same, cut before the close_notify.
        let (mut c, mut f) = connected();
        f.send_data(b"x");
        let wire = f.take();
        feed(&mut c, &wire[..wire.len() - 3], 1 << 20).unwrap();
        assert_eq!(c.read(10), Vec::<u8>::new());
        assert_eq!(c.end_of_input(), Err(crate::connection::Truncated));
    }

    // ---------------------------------------------------------------------------
    // What the verifier is given, and what its answer does

    #[derive(Default)]
    struct Seen {
        chain: Vec<Vec<u8>>,
        name: Option<ServerName>,
        scheme: u16,
        signature: Vec<u8>,
        signed: Vec<u8>,
    }

    struct Recording {
        seen: Arc<Mutex<Seen>>,
        answer: Result<(), CertError>,
    }

    impl CertVerifier for Recording {
        fn schemes(&self) -> &[u16] {
            &[0x0403, 0x0804]
        }

        fn verify(&self, p: &Presented<'_>) -> Result<(), CertError> {
            let mut seen = self.seen.lock().unwrap();
            seen.chain = p.chain.iter().map(|c| c.to_vec()).collect();
            seen.name = Some(p.name.clone());
            seen.scheme = p.scheme;
            seen.signature = p.signature.to_vec();
            seen.signed = p.signed.to_vec();
            self.answer
        }
    }

    /// A verifier that names other schemes for the certificates than for the handshake.
    struct TwoLists;

    impl CertVerifier for TwoLists {
        fn schemes(&self) -> &[u16] {
            &[0x0403, 0x0804]
        }

        fn certificate_schemes(&self) -> &[u16] {
            &[0x0403, 0x0401]
        }

        fn verify(&self, _: &Presented<'_>) -> Result<(), CertError> {
            Err(CertError::Unknown)
        }
    }

    /// The body of each extension of this type in a hello.
    fn bodies(hello: &[u8], kind: u16) -> Vec<Vec<u8>> {
        let hello = ClientHello::parse_message(hello).unwrap();
        hello.extensions.unwrap().iter().filter(|e| e.kind == kind).map(|e| e.data.to_vec()).collect()
    }

    #[test]
    fn the_schemes_for_certificates_go_into_an_extension_of_their_own_in_both_hellos() {
        let mut config = harness::config(Box::new(TwoLists));
        config.ask_for_retry = true;
        let mut c = client_with(config);
        let first = c.output();
        let mut o = Opts::honest();
        o.retries = 1;
        let answer = Fake::new(o).on_bytes(&first);
        feed(&mut c, &answer, 1 << 20).unwrap();
        let second = c.output();
        for hello in [&first[5..], &second[5..]] {
            assert_eq!(bodies(hello, types::SIGNATURE_ALGORITHMS), [[0, 4, 4, 3, 8, 4]]);
            assert_eq!(bodies(hello, types::SIGNATURE_ALGORITHMS_CERT), [[0, 4, 4, 3, 4, 1]]);
        }
        // A verifier that names none sends none: an empty list is not allowed.
        let out = client().output();
        assert!(bodies(&out[5..], types::SIGNATURE_ALGORITHMS_CERT).is_empty());
    }

    fn recording(answer: Result<(), CertError>) -> (ClientConfig, Arc<Mutex<Seen>>) {
        let seen = Arc::new(Mutex::new(Seen::default()));
        (harness::config(Box::new(Recording { seen: Arc::clone(&seen), answer })), seen)
    }

    #[test]
    fn the_verifier_is_given_the_chain_the_name_the_scheme_the_signature_and_the_bytes_that_were_signed() {
        let (config, seen) = recording(Ok(()));
        let mut c = client_with(config);
        let mut f = Fake::new(Opts::honest());
        handshake_with(&mut c, &mut f, 1 << 20).unwrap();
        let seen = seen.lock().unwrap();
        assert_eq!(seen.chain, server_harness::chain());
        assert_eq!(seen.name, Some(ServerName::Dns("example.test".into())));
        assert_eq!(seen.scheme, 0x0403);
        // The signature is over 64 spaces, the context, a zero, and the hash of the hello, the ServerHello,
        // EncryptedExtensions and Certificate: made here with the hash function and no `Transcript`.
        let mut messages = harness::first_hello(&c);
        for m in &f.log[..3] {
            messages.extend_from_slice(m);
        }
        let mut expected = vec![0x20; 64];
        expected.extend_from_slice(b"TLS 1.3, server CertificateVerify\0");
        expected.extend_from_slice(&crypto::sha2::sha256(&messages));
        assert_eq!(seen.signed, expected);
        assert!(crypto::p256::Signature::from_der(&seen.signature).is_ok());
    }

    #[test]
    fn each_refusal_of_the_verifier_is_its_alert_and_a_yes_is_needed_to_go_on() {
        let table = [
            (CertError::Bad, A::BadCertificate),
            (CertError::NotForName, A::BadCertificate),
            (CertError::Unsupported, A::UnsupportedCertificate),
            (CertError::Expired, A::CertificateExpired),
            (CertError::UnknownIssuer, A::UnknownCa),
            (CertError::BadSignature, A::DecryptError),
            (CertError::Unknown, A::CertificateUnknown),
        ];
        for (error, alert) in table {
            let (config, _) = recording(Err(error));
            let mut c = client_with(config);
            let mut f = Fake::new(Opts::honest());
            let failed = handshake_with(&mut c, &mut f, 1 << 20).unwrap_err();
            assert_eq!((failed.alert.description, failed.from_peer), (alert, false), "{error:?}");
            assert_eq!(c.write(b"x"), Err(failed));
            // The alert was sent, and no `Finished` was.
            assert!(f.client_finished.is_none());
        }
    }

    #[test]
    fn the_pinned_verifier_refuses_another_certificate_and_a_wrong_signature() {
        let other = Pinned { leaf: vec![0x30, 0, 0], key: key().verifying_key() };
        let mut c = client_with(harness::config(Box::new(other)));
        let mut f = Fake::new(Opts::honest());
        let failed = handshake_with(&mut c, &mut f, 1 << 20).unwrap_err();
        assert_eq!(failed.alert.description, A::UnknownCa);
        let mut o = Opts::honest();
        o.bad_signature = true;
        assert_eq!(refusal(o).alert.description, A::DecryptError);
    }

    // ---------------------------------------------------------------------------
    // Faults of the server's messages

    #[test]
    fn a_finished_with_a_wrong_value_is_decrypt_error_and_a_short_one_is_decode_error() {
        let mut o = Opts::honest();
        o.bad_finished = true;
        assert_eq!(alert_of(o), A::DecryptError);
        let mut o = Opts::honest();
        o.short_finished = true;
        assert_eq!(alert_of(o), A::DecodeError);
    }

    #[test]
    fn messages_in_the_wrong_order_or_missing_are_unexpected_message() {
        use Msg::*;
        for order in [
            vec![Cert, Ee, Cv, Fin],
            vec![Ee, Cv, Cert, Fin],
            vec![Ee, Cert, Fin],
            vec![Fin],
            vec![Ee, Ee, Cert, Cv, Fin],
            vec![Ee, Cert, Cv, Cv, Fin],
            vec![Ee, Cert, Cert, Cv, Fin],
            vec![Ee, Update, Cert, Cv, Fin],
            vec![Ee, Ticket, Cert, Cv, Fin],
            vec![Update, Ee, Cert, Cv, Fin],
        ] {
            let mut o = Opts::honest();
            o.order = order.clone();
            assert_eq!(alert_of(o), A::UnexpectedMessage, "{order:?}");
        }
    }

    #[test]
    fn a_flight_that_stops_leaves_the_client_waiting_and_a_cut_is_a_truncation() {
        let mut c = client();
        let mut f = Fake::new(Opts::honest());
        let answer = f.on_bytes(&c.output());
        feed(&mut c, &answer[..answer.len() - 5], 1 << 20).unwrap();
        assert_eq!(c.status(), Status::Handshaking);
        assert_eq!(c.end_of_input(), Err(crate::connection::Truncated));
        assert!(c.output().len() > 0 || c.write(b"x") == Ok(0));
    }

    #[test]
    fn a_server_hello_with_a_bad_field_is_refused_with_the_alert_of_that_field() {
        let cases: [(&str, Box<dyn Fn(&mut Opts)>, A); 9] = [
            ("a suite that was not offered", Box::new(|o| o.suite = 0x1302), A::IllegalParameter),
            ("a group that was not sent", Box::new(|o| o.group = 0x0018), A::IllegalParameter),
            ("a short share", Box::new(|o| o.share = Some(vec![5; 31])), A::IllegalParameter),
            ("an all-zero share", Box::new(|o| o.share = Some(vec![0; 32])), A::IllegalParameter),
            ("another session id", Box::new(|o| o.echo = Some(vec![1; 32])), A::IllegalParameter),
            ("no session id", Box::new(|o| o.echo = Some(Vec::new())), A::IllegalParameter),
            ("TLS 1.2 selected", Box::new(|o| o.version = 0x0303), A::ProtocolVersion),
            ("no share", Box::new(|o| o.no_share = true), A::MissingExtension),
            ("a pre_shared_key", Box::new(|o| o.psk = true), A::UnsupportedExtension),
        ];
        for (what, change, alert) in cases {
            let mut o = Opts::honest();
            change(&mut o);
            assert_eq!(alert_of(o), alert, "{what}");
        }
    }

    #[test]
    fn the_encrypted_extensions_that_were_not_asked_for_are_refused() {
        let mut o = Opts::honest();
        o.ee_extra = Some((types::EARLY_DATA, vec![]));
        assert_eq!(alert_of(o), A::UnsupportedExtension);
        let mut o = Opts::honest();
        o.ee_extra = Some((types::SERVER_NAME, vec![1]));
        assert_eq!(alert_of(o), A::UnsupportedExtension);
        let mut o = Opts::honest();
        o.alpn = Some(b"spdy/3".to_vec());
        assert_eq!(alert_of(o), A::IllegalParameter);
        // Allowed: the empty server_name answer, the server's own groups, and no protocol at all.
        for extra in [Some((types::SERVER_NAME, vec![])), Some((types::SUPPORTED_GROUPS, vec![0, 2, 0, 0x1d])), None] {
            let mut o = Opts::honest();
            o.ee_extra = extra;
            o.alpn = None;
            let mut c = client();
            let mut f = Fake::new(o);
            handshake_with(&mut c, &mut f, 1 << 20).unwrap();
            assert_eq!(c.status(), Status::Connected { alpn: None });
        }
        // An ALPN answer when none was offered.
        let mut config = harness::config(pinned());
        config.alpn.clear();
        let mut c = client_with(config);
        let mut f = Fake::new(Opts::honest());
        assert_eq!(handshake_with(&mut c, &mut f, 1 << 20).unwrap_err().alert.description, A::IllegalParameter);
    }

    #[test]
    fn a_certificate_message_with_a_context_extensions_or_nothing_in_it_is_refused() {
        let mut o = Opts::honest();
        o.context = vec![1];
        assert_eq!(alert_of(o), A::IllegalParameter);
        let mut o = Opts::honest();
        o.cert_extension = true;
        assert_eq!(alert_of(o), A::UnsupportedExtension);
        let mut o = Opts::honest();
        o.empty_chain = true;
        assert_eq!(alert_of(o), A::DecodeError);
    }

    #[test]
    fn a_signature_scheme_that_was_not_offered_is_refused_before_the_verifier_is_asked() {
        let seen = Arc::new(Mutex::new(Seen::default()));
        let config = harness::config(Box::new(Recording { seen: Arc::clone(&seen), answer: Ok(()) }));
        let mut o = Opts::honest();
        o.scheme = 0x0805;
        let mut c = client_with(config);
        let mut f = Fake::new(o);
        let failed = handshake_with(&mut c, &mut f, 1 << 20).unwrap_err();
        assert_eq!(failed.alert.description, A::IllegalParameter);
        assert!(seen.lock().unwrap().chain.is_empty(), "the verifier was asked");
    }

    // ---------------------------------------------------------------------------
    // HelloRetryRequest

    fn asking() -> ClientConnection {
        let mut config = harness::config(pinned());
        config.ask_for_retry = true;
        client_with(config)
    }

    #[test]
    fn a_retry_request_gets_a_second_hello_that_differs_only_in_the_share_and_the_cookie() {
        let mut c = asking();
        let first = c.output();
        let mut o = Opts::honest();
        o.retries = 1;
        o.retry_cookie = Some(vec![0xc0, 0x0c, 0x1e]);
        let mut f = Fake::new(o);
        let answer = f.on_bytes(&first);
        feed(&mut c, &answer, 1 << 20).unwrap();
        let second = c.output();
        let (one, two) =
            (ClientHello::parse_message(&first[5..]).unwrap(), ClientHello::parse_message(&second[5..]).unwrap());
        assert_eq!((one.random, one.legacy_session_id), (two.random, two.legacy_session_id));
        assert!(one.key_shares.unwrap().is_empty());
        let shares = two.key_shares.unwrap();
        assert_eq!(shares.iter().map(|e| (e.group, e.key_exchange.len())).collect::<Vec<_>>(), [(GROUP, 32)]);
        assert_eq!(two.supported_groups.unwrap().iter().collect::<Vec<_>>(), [GROUP, SECP256R1]);
        assert_eq!(two.cookie, Some(&[0xc0, 0x0c, 0x1e][..]));
        assert_eq!(one.server_name, two.server_name);
        // And the handshake goes on to the end, with the transcript of section 4.4.1.
        let answer = f.on_bytes(&second);
        feed(&mut c, &answer, 1 << 20).unwrap();
        let wire = c.output();
        f.on_bytes(&wire);
        assert_eq!(c.status(), Status::Connected { alpn: Some(b"h2".to_vec()) });
        assert_eq!(f.client_finished, Some(true));
    }

    #[test]
    fn a_second_retry_request_is_unexpected_message() {
        let mut c = asking();
        let mut o = Opts::honest();
        o.retries = 2;
        let mut f = Fake::new(o);
        let failed = handshake_with(&mut c, &mut f, 1 << 20).unwrap_err();
        assert_eq!(failed.alert.description, A::UnexpectedMessage);
    }

    #[test]
    fn a_retry_request_that_changes_nothing_or_asks_for_a_group_we_cannot_use_is_illegal_parameter() {
        for (group, cookie, asked_for_retry, reason) in [
            (None, None, true, "asks for nothing"),
            (Some(0x0018), None, true, "not new and offered"),
            (Some(GROUP), None, false, "not new and offered"),
            (Some(GROUP), Some(vec![1]), false, "not new and offered"),
            (Some(SECP256R1), None, false, "not new and offered"),
            (Some(SECP256R1), Some(vec![1]), false, "not new and offered"),
            (Some(0x0018), None, false, "not new and offered"),
        ] {
            let mut config = harness::config(pinned());
            config.ask_for_retry = asked_for_retry;
            let mut c = client_with(config);
            let mut o = Opts::honest();
            o.retries = 1;
            o.retry_group = group;
            o.retry_cookie = cookie;
            let mut f = Fake::new(o);
            let failed = handshake_with(&mut c, &mut f, 1 << 20).unwrap_err();
            assert_eq!(failed.alert.description, A::IllegalParameter, "{group:?} {asked_for_retry}");
            // (a request that asks for nothing would otherwise fail later, at the ServerHello, with the same alert)
            assert!(failed.reason.contains(reason), "{failed:?}");
        }
    }

    #[test]
    fn a_retry_request_with_only_a_cookie_keeps_the_share_and_answers_with_the_cookie() {
        let mut c = client();
        let first = c.output();
        let mut o = Opts::honest();
        o.retries = 1;
        o.retry_group = None;
        o.retry_cookie = Some(vec![7, 7]);
        let mut f = Fake::new(o);
        let answer = f.on_bytes(&first);
        feed(&mut c, &answer, 1 << 20).unwrap();
        let second = c.output();
        let (hello_one, hello_two) =
            (ClientHello::parse_message(&first[5..]).unwrap(), ClientHello::parse_message(&second[5..]).unwrap());
        let (one, two) = (hello_one.key_shares.unwrap(), hello_two.key_shares.unwrap());
        for group in [GROUP, SECP256R1] {
            assert_eq!(one.find(group).unwrap().key_exchange, two.find(group).unwrap().key_exchange, "{group:#06x}");
        }
        assert_eq!(two.iter().count(), 2);
        assert_eq!(hello_two.cookie, Some(&[7, 7][..]));
    }

    // ---------------------------------------------------------------------------
    // P-256 key exchange

    /// The honest share of the fake server for secp256r1.
    fn server_p256_share() -> Vec<u8> {
        crypto::ecdh_p256::SecretKey::from_bytes(&[0x42; 32]).unwrap().public_key().to_vec()
    }

    fn picks_p256() -> Opts {
        let mut o = Opts::honest();
        o.group = SECP256R1;
        o
    }

    #[test]
    fn a_server_that_picks_secp256r1_from_the_first_hello_finishes_the_handshake_with_no_retry() {
        for chunk in CHUNKS {
            let mut c = client();
            let mut f = Fake::new(picks_p256());
            handshake_with(&mut c, &mut f, chunk).unwrap();
            assert_eq!(c.status(), Status::Connected { alpn: Some(b"h2".to_vec()) }, "chunk {chunk}");
            // The Finished of the client is computed from the x coordinate that the fake derived on its side.
            assert_eq!(f.client_finished, Some(true), "chunk {chunk}");
            assert!(!harness::retried(&c));
            assert!(f.first_hello.is_empty());
            c.write(b"over P-256").unwrap();
            f.on_bytes(&c.output());
            assert_eq!(f.data, b"over P-256");
        }
    }

    #[test]
    fn the_p256_share_of_the_hello_is_a_point_on_the_curve_and_its_key_is_the_one_the_secret_uses() {
        let mut c = client();
        let out = c.output();
        let hello = ClientHello::parse_message(&out[5..]).unwrap();
        let share = hello.key_shares.unwrap().find(SECP256R1).unwrap().key_exchange;
        // The fake server's key takes it (65 bytes, uncompressed, on the curve) and the two sides agree.
        let theirs = crypto::ecdh_p256::SecretKey::from_bytes(&[0x42; 32]).unwrap();
        assert_eq!(share.len(), 65);
        assert_eq!(share[0], 4);
        let shared = theirs.shared_secret(share).unwrap();
        // (the fourth draw of `Scripted::new(90)`: the byte i is 90 + 4 + i)
        let secret: [u8; 32] = std::array::from_fn(|i| 94u8.wrapping_add(i as u8));
        let mine = crypto::ecdh_p256::SecretKey::from_bytes(&secret).unwrap();
        assert_eq!(mine.public_key()[..], *share);
        assert_eq!(mine.shared_secret(&server_p256_share()).unwrap(), shared);
    }

    #[test]
    fn a_retry_request_for_secp256r1_gets_a_second_hello_with_one_p256_share_and_finishes() {
        let mut c = asking();
        let first = c.output();
        let mut o = picks_p256();
        o.retries = 1;
        o.retry_group = Some(SECP256R1);
        o.retry_cookie = Some(vec![9, 8, 7]);
        let mut f = Fake::new(o);
        let answer = f.on_bytes(&first);
        feed(&mut c, &answer, 1 << 20).unwrap();
        let second = c.output();
        let two = ClientHello::parse_message(&second[5..]).unwrap();
        let shares = two.key_shares.unwrap();
        assert_eq!(shares.iter().map(|e| (e.group, e.key_exchange.len())).collect::<Vec<_>>(), [(SECP256R1, 65)]);
        assert_eq!(two.supported_groups.unwrap().iter().collect::<Vec<_>>(), [GROUP, SECP256R1]);
        assert_eq!(two.cookie, Some(&[9, 8, 7][..]));
        let answer = f.on_bytes(&second);
        feed(&mut c, &answer, 1 << 20).unwrap();
        f.on_bytes(&c.output());
        assert_eq!(c.status(), Status::Connected { alpn: Some(b"h2".to_vec()) });
        assert_eq!(f.client_finished, Some(true));
        assert!(harness::retried(&c));
    }

    #[test]
    fn a_retry_request_for_x25519_after_a_hello_with_no_share_still_gets_one_x25519_share() {
        let mut c = asking();
        let first = c.output();
        let mut o = Opts::honest();
        o.retries = 1;
        let mut f = Fake::new(o);
        let answer = f.on_bytes(&first);
        feed(&mut c, &answer, 1 << 20).unwrap();
        let second = c.output();
        let shares = ClientHello::parse_message(&second[5..]).unwrap().key_shares.unwrap();
        assert_eq!(shares.iter().map(|e| (e.group, e.key_exchange.len())).collect::<Vec<_>>(), [(GROUP, 32)]);
    }

    #[test]
    fn a_server_share_for_secp256r1_that_is_not_a_point_of_the_curve_is_illegal_parameter() {
        let good = server_p256_share();
        let mut off_curve = good.clone();
        off_curve[64] ^= 1;
        let mut x_too_big = good.clone();
        x_too_big[1..33].copy_from_slice(&[0xff; 32]);
        let mut compressed = vec![2u8];
        compressed.extend_from_slice(&good[1..33]);
        let mut hybrid = good.clone();
        hybrid[0] = 6;
        let mut infinity = vec![4u8];
        infinity.extend_from_slice(&[0; 64]);
        for (what, share) in [
            ("a point off the curve", off_curve),
            ("a coordinate that is at least p", x_too_big),
            ("a compressed point", compressed),
            ("a hybrid prefix", hybrid),
            ("all zeros", infinity),
        ] {
            let mut o = picks_p256();
            o.share = Some(share);
            let failed = refusal(o);
            assert_eq!(failed.alert.description, A::IllegalParameter, "{what}");
            assert!(failed.reason.contains("not a point of the curve"), "{what}: {failed:?}");
        }
    }

    #[test]
    fn a_server_share_for_secp256r1_of_the_wrong_length_is_illegal_parameter() {
        let good = server_p256_share();
        for n in [1, 32, 33, 64, 66, 97] {
            let mut share = good.clone();
            share.resize(n, 0x04);
            let mut o = picks_p256();
            o.share = Some(share);
            let failed = refusal(o);
            assert_eq!(failed.alert.description, A::IllegalParameter, "{n} bytes");
        }
        // An X25519 share for the group secp256r1 is one of them: 32 bytes.
        let mut o = picks_p256();
        o.share = Some(crypto::x25519::public_key(&[0x42; 32]).to_vec());
        assert_eq!(alert_of(o), A::IllegalParameter);
        // And a P-256 point for X25519 is 65 bytes where 32 are due.
        let mut o = Opts::honest();
        o.share = Some(good);
        assert_eq!(alert_of(o), A::IllegalParameter);
    }

    #[test]
    fn a_server_that_picks_a_group_that_was_not_offered_is_illegal_parameter_in_hello_and_retry() {
        // secp384r1 is in neither list.
        let mut o = Opts::honest();
        o.group = 0x0018;
        o.share = Some(vec![4; 97]);
        assert_eq!(alert_of(o), A::IllegalParameter);
        // After a retry that asked for secp256r1, a ServerHello with X25519 is for a group that was not sent.
        let mut c = asking();
        let mut o = Opts::honest();
        o.retries = 1;
        o.retry_group = Some(SECP256R1);
        let mut f = Fake::new(o);
        let failed = handshake_with(&mut c, &mut f, 1 << 20).unwrap_err();
        assert_eq!(failed.alert.description, A::IllegalParameter);
        assert!(failed.reason.contains("group that was not sent"), "{failed:?}");
        // And the other way round.
        let mut c = asking();
        let mut o = picks_p256();
        o.retries = 1;
        o.retry_group = Some(GROUP);
        let mut f = Fake::new(o);
        let failed = handshake_with(&mut c, &mut f, 1 << 20).unwrap_err();
        assert_eq!(failed.alert.description, A::IllegalParameter);
        assert!(failed.reason.contains("group that was not sent"), "{failed:?}");
    }

    /// Gives the bytes that it was told to, in order, and then fails.
    struct Fixed(std::collections::VecDeque<[u8; 32]>);

    impl crate::connection::Random for Fixed {
        fn fill(&mut self, buf: &mut [u8]) -> Result<(), crate::connection::RandomError> {
            buf.copy_from_slice(&self.0.pop_front().ok_or(crate::connection::RandomError)?);
            Ok(())
        }
    }

    #[test]
    fn a_p256_secret_of_zero_or_n_or_more_is_replaced_by_the_next_32_bytes() {
        let n = unhex("ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551");
        let n: [u8; 32] = n.try_into().unwrap();
        let mut above = n;
        above[31] = 0x52;
        let good = [0x11u8; 32];
        let random = Fixed([[1; 32], [2; 32], [3; 32], [0; 32], n, above, [0xff; 32], good].into());
        let config = Arc::new(harness::config(pinned()));
        let mut c = ClientConnection::new(config, Box::new(random)).unwrap();
        let out = c.output();
        let hello = ClientHello::parse_message(&out[5..]).unwrap();
        let share = hello.key_shares.unwrap().find(SECP256R1).unwrap().key_exchange;
        assert_eq!(share, crypto::ecdh_p256::SecretKey::from_bytes(&good).unwrap().public_key());
        // n - 1 is the largest that is taken.
        let mut below = n;
        below[31] = 0x50;
        let random = Fixed([[1; 32], [2; 32], [3; 32], below].into());
        let mut c = ClientConnection::new(Arc::new(harness::config(pinned())), Box::new(random)).unwrap();
        let out = c.output();
        let hello = ClientHello::parse_message(&out[5..]).unwrap();
        let share = hello.key_shares.unwrap().find(SECP256R1).unwrap().key_exchange;
        assert_eq!(share, crypto::ecdh_p256::SecretKey::from_bytes(&below).unwrap().public_key());
    }

    #[test]
    fn a_random_source_that_never_gives_a_p256_key_starts_no_connection() {
        // 64 candidates in a row that are not keys, and then a good one: the source counts as broken.
        let mut bytes = vec![[1; 32], [2; 32], [3; 32]];
        bytes.extend(std::iter::repeat([0u8; 32]).take(64));
        bytes.push([0x11; 32]);
        let config = Arc::new(harness::config(pinned()));
        assert_eq!(ClientConnection::new(config, Box::new(Fixed(bytes.into()))).unwrap_err(), StartError::NoRandom);
        // 63 of them and a good one is still a key.
        let mut bytes = vec![[1; 32], [2; 32], [3; 32]];
        bytes.extend(std::iter::repeat([0u8; 32]).take(63));
        bytes.push([0x11; 32]);
        let config = Arc::new(harness::config(pinned()));
        assert!(ClientConnection::new(config, Box::new(Fixed(bytes.into()))).is_ok());
    }

    #[test]
    fn a_failing_random_source_at_the_retry_ends_the_connection_with_internal_error() {
        // hello random, session id and the X25519 secret; the P-256 secret is not drawn when no share is sent,
        // and the retry needs one.
        for group in [GROUP, SECP256R1] {
            let mut config = harness::config(pinned());
            config.ask_for_retry = true;
            let random = Fixed([[1; 32], [2; 32], [3; 32]].into());
            let mut c = ClientConnection::new(Arc::new(config), Box::new(random)).unwrap();
            let first = c.output();
            let mut o = Opts::honest();
            o.retries = 1;
            o.retry_group = Some(group);
            let mut f = Fake::new(o);
            let answer = f.on_bytes(&first);
            let failed = feed(&mut c, &answer, 1 << 20).unwrap_err();
            assert_eq!(failed.alert.description, A::InternalError, "{group:#06x}");
        }
    }

    // ---------------------------------------------------------------------------
    // Alerts and records

    #[test]
    fn an_alert_from_the_server_in_the_middle_of_the_handshake_ends_it_and_none_goes_back() {
        // In the clear, instead of the ServerHello.
        let mut c = client();
        c.output();
        let failed = feed(&mut c, &[21, 3, 3, 0, 2, 2, 40], 1 << 20).unwrap_err();
        assert_eq!((failed.alert.description, failed.from_peer), (A::HandshakeFailure, true));
        assert!(c.output().is_empty());
        // Protected, after the EncryptedExtensions; and a warning-level close_notify is not an end that is clean.
        let mut o = Opts::honest();
        o.stop_with = Some(Stop::Alert(A::InternalError));
        let mut c = client();
        let mut f = Fake::new(o);
        let failed = handshake_with(&mut c, &mut f, 1).unwrap_err();
        assert_eq!((failed.alert.description, failed.from_peer), (A::InternalError, true));
        assert!(c.output().is_empty(), "an alert was answered with an alert");
        assert_eq!(c.write(b"x"), Err(failed));
    }

    #[test]
    fn application_data_before_the_handshake_is_done_is_unexpected_message() {
        let mut o = Opts::honest();
        o.stop_with = Some(Stop::Data);
        assert_eq!(alert_of(o), A::UnexpectedMessage);
    }

    // ---------------------------------------------------------------------------
    // Connected

    #[test]
    fn data_goes_both_ways_and_new_session_tickets_are_dropped() {
        let (mut c, mut f) = connected();
        f.send_message(ht::NEW_SESSION_TICKET, &[0; 20]);
        f.send_data(b"from the server");
        feed(&mut c, &f.take(), 1).unwrap();
        assert_eq!(c.read(100), b"from the server");
        c.write(b"from the client").unwrap();
        f.on_bytes(&c.output());
        assert_eq!(f.data, b"from the client");
    }

    // ---------------------------------------------------------------------------
    // Tickets, and a server that answers a resumption wrongly

    use crate::ticket::harness::{Hands, START};

    /// A client that keeps tickets, connected to a fake server, and the clock that it reads.
    fn keeping() -> (ClientConnection, Fake, Hands) {
        let hands = Hands::at(START);
        let mut config = harness::config(pinned());
        config.resumption = Some(Box::new(hands.clone()));
        let mut c = client_with(config);
        let mut f = Fake::new(Opts::honest());
        handshake_with(&mut c, &mut f, 1 << 20).unwrap();
        assert_eq!(f.client_finished, Some(true));
        (c, f, hands)
    }

    fn ticket_body(lifetime: u32, ticket: &[u8]) -> Vec<u8> {
        crate::ticket::write_new_session_ticket(lifetime, 5, &[0, 1], ticket).unwrap()[4..].to_vec()
    }

    /// What `take_session` gives after this ticket came: the ticket and its lifetime in milliseconds.
    fn kept(lifetime: u32, ticket: &[u8]) -> Option<(Vec<u8>, u64)> {
        let (mut c, mut f, _) = keeping();
        f.send_message(ht::NEW_SESSION_TICKET, &ticket_body(lifetime, ticket));
        feed(&mut c, &f.take(), 1 << 20).unwrap();
        let mut session = c.take_session()?;
        let (ticket, lifetime, received) = harness::session_parts(&mut session);
        assert_eq!(*received, START);
        Some((ticket.clone(), *lifetime))
    }

    #[test]
    fn a_ticket_is_kept_for_its_lifetime_and_seven_days_at_most_and_not_at_all_with_a_lifetime_of_zero() {
        assert_eq!(kept(3600, b"a ticket"), Some((b"a ticket".to_vec(), 3_600_000)));
        assert_eq!(kept(1, b"t"), Some((b"t".to_vec(), 1000)));
        assert_eq!(kept(0, b"a ticket"), None, "a lifetime of zero: to be dropped at once (section 4.7.1)");
        assert_eq!(kept(604_800, b"a ticket").unwrap().1, 604_800_000);
        assert_eq!(kept(604_801, b"a ticket").unwrap().1, 604_800_000, "more than 7 days is 7 days");
        assert_eq!(kept(u32::MAX, b"a ticket").unwrap().1, 604_800_000);
        // a ticket that would not fit into a hello is not kept
        assert_eq!(kept(3600, &[7; 1 << 14]).map(|(ticket, _)| ticket.len()), Some(1 << 14));
        assert_eq!(kept(3600, &[7; (1 << 14) + 1]), None);
    }

    #[test]
    fn the_newest_ticket_is_the_one_kept_and_a_client_without_a_clock_keeps_none() {
        let (mut c, mut f, hands) = keeping();
        assert!(c.take_session().is_none(), "no ticket has come");
        f.send_message(ht::NEW_SESSION_TICKET, &ticket_body(3600, b"first"));
        f.send_message(ht::NEW_SESSION_TICKET, &ticket_body(3600, b"second"));
        feed(&mut c, &f.take(), 1).unwrap();
        let mut session = c.take_session().expect("a session");
        assert_eq!(harness::session_parts(&mut session).0, b"second");
        assert!(c.take_session().is_none());
        // a ticket with a lifetime of zero after a good one does not take the good one away
        f.send_message(ht::NEW_SESSION_TICKET, &ticket_body(3600, b"third"));
        f.send_message(ht::NEW_SESSION_TICKET, &ticket_body(0, b"fourth"));
        feed(&mut c, &f.take(), 1).unwrap();
        let mut session = c.take_session().expect("a session");
        assert_eq!(harness::session_parts(&mut session).0, b"third");
        hands.stop();
        f.send_message(ht::NEW_SESSION_TICKET, &ticket_body(3600, b"fifth"));
        feed(&mut c, &f.take(), 1).unwrap();
        assert!(c.take_session().is_none(), "nobody knows when it came");
    }

    #[test]
    fn a_ticket_that_does_not_parse_is_decode_error_only_for_a_client_that_keeps_tickets() {
        let (mut c, mut f, _) = keeping();
        f.send_message(ht::NEW_SESSION_TICKET, &[0; 20]);
        assert_eq!(feed(&mut c, &f.take(), 1 << 20).unwrap_err().alert.description, A::DecodeError);
        let (mut c, mut f, _) = keeping();
        f.send_message(ht::NEW_SESSION_TICKET, &[ticket_body(3600, b"t"), vec![0]].concat());
        assert_eq!(feed(&mut c, &f.take(), 1 << 20).unwrap_err().alert.description, A::DecodeError);
        // the client that keeps none reads none (the test above this section)
        let (mut c, mut f) = connected();
        f.send_message(ht::NEW_SESSION_TICKET, &ticket_body(3600, b"t"));
        feed(&mut c, &f.take(), 1 << 20).unwrap();
        assert!(c.take_session().is_none());
    }

    #[test]
    fn more_tickets_in_a_row_than_the_limit_are_unexpected_message_and_data_starts_the_count_again() {
        let (mut c, mut f, _) = keeping();
        for round in 0..2 {
            for _ in 0..32 {
                f.send_message(ht::NEW_SESSION_TICKET, &ticket_body(3600, b"t"));
            }
            f.send_data(b"x");
            feed(&mut c, &f.take(), 1 << 20).unwrap_or_else(|failed| panic!("round {round}: {failed:?}"));
        }
        for _ in 0..33 {
            f.send_message(ht::NEW_SESSION_TICKET, &ticket_body(3600, b"t"));
        }
        assert_eq!(feed(&mut c, &f.take(), 1 << 20).unwrap_err().alert.description, A::UnexpectedMessage);
    }

    /// A session of a real server connection (with tickets), its key, and the clock of the client.
    fn session() -> (Session, [u8; 32]) {
        let (mut config, _) = server_harness::config_with_tickets();
        config.alpn = vec![b"h2".to_vec()];
        let mut client_config = harness::config(pinned());
        client_config.resumption = Some(Box::new(Hands::at(START)));
        let mut c = client_with(client_config);
        let mut s = ServerConnection::new(Arc::new(config), Box::new(Scripted::new(40)));
        pump(&mut c, &mut s, 1 << 20);
        let session = c.take_session().expect("a ticket");
        let psk = harness::session_psk(&session);
        (session, psk)
    }

    /// The handshake of a client that offers a session with a fake server that knows the key of the session.
    fn resumed_with(change: impl FnOnce(&mut Opts)) -> (ClientConnection, Fake, Result<(), Failed>) {
        let (session, psk) = session();
        let mut o = Opts::honest();
        (o.psk, o.early, o.order) = (true, Some(psk), vec![Msg::Ee, Msg::Fin]);
        change(&mut o);
        let mut c = ClientConnection::resume(session, Box::new(Scripted::new(91))).unwrap();
        let mut f = Fake::new(o);
        let result = handshake_with(&mut c, &mut f, 1 << 20);
        (c, f, result)
    }

    #[test]
    fn a_server_that_takes_the_psk_and_proves_the_key_by_its_finished_is_resumed_without_certificates() {
        let (mut c, mut f, result) = resumed_with(|_| {});
        assert_eq!(result, Ok(()));
        assert_eq!(c.status(), Status::Connected { alpn: Some(b"h2".to_vec()) });
        assert!(c.is_resumed());
        assert_eq!(f.client_finished, Some(true), "the client's Finished stands on the PSK too");
        assert_eq!(harness::chain(&c), server_harness::chain(), "the certificates of the first handshake");
        f.send_data(b"from the server");
        feed(&mut c, &f.take(), 1).unwrap();
        assert_eq!(c.read(100), b"from the server");
        // a server that does not take it and sends its certificates: a full handshake, with the same hello
        let (c, f, result) = resumed_with(|o| {
            (o.psk, o.early, o.order) = (false, None, vec![Msg::Ee, Msg::Cert, Msg::Cv, Msg::Fin]);
        });
        assert_eq!(result, Ok(()));
        assert!(matches!(c.status(), Status::Connected { .. }) && !c.is_resumed());
        assert_eq!(f.client_finished, Some(true));
    }

    #[test]
    fn a_server_that_answers_a_resumption_wrongly_is_refused() {
        let alert = |change: &dyn Fn(&mut Opts)| {
            let (c, _, result) = resumed_with(change);
            assert!(!c.is_resumed());
            result.expect_err("the client must refuse").alert.description
        };
        // a PSK that was not offered: there is one, number 0
        assert_eq!(alert(&|o| o.psk_index = 1), A::IllegalParameter);
        assert_eq!(alert(&|o| o.psk_index = u16::MAX), A::IllegalParameter);
        // the PSK without a key exchange (psk_ke), which the hello did not offer
        assert_eq!(alert(&|o| o.no_share = true), A::IllegalParameter);
        // certificates in a resumed handshake, and a handshake that ends before its Finished
        assert_eq!(alert(&|o| o.order = vec![Msg::Ee, Msg::Cert, Msg::Cv, Msg::Fin]), A::UnexpectedMessage);
        assert_eq!(alert(&|o| o.order = vec![Msg::Fin]), A::UnexpectedMessage);
        assert_eq!(alert(&|o| o.bad_finished = true), A::DecryptError);
        // a server that says yes to the PSK and does not have its key: nothing that it sends can be opened
        assert_eq!(alert(&|o| o.early = Some([1; 32])), A::BadRecordMac);
        assert_eq!(alert(&|o| o.early = None), A::BadRecordMac);
        // a server that has the key and says nothing of the PSK: the same, and no certificate of its is believed
        let (c, _, result) = resumed_with(|o| (o.psk, o.order) = (false, vec![Msg::Ee, Msg::Cert, Msg::Cv, Msg::Fin]));
        assert_eq!(result.unwrap_err().alert.description, A::BadRecordMac);
        assert!(!matches!(c.status(), Status::Connected { .. }));
    }

    #[test]
    fn a_server_that_takes_a_session_which_the_second_hello_left_out_is_refused() {
        for is_over in [false, true] {
            let (session, psk) = session();
            let mut o = Opts::honest();
            (o.psk, o.early, o.order) = (true, Some(psk), vec![Msg::Ee, Msg::Fin]);
            (o.retries, o.retry_group, o.retry_cookie) = (1, None, Some(vec![1]));
            let mut c = ClientConnection::resume(session, Box::new(Scripted::new(91))).unwrap();
            let mut f = Fake::new(o);
            let request = f.on_bytes(&c.output());
            if is_over {
                *harness::session_parts(harness::offered_session(&mut c)).1 = 0;
            }
            feed(&mut c, &request, 1 << 20).unwrap();
            let result = handshake_with(&mut c, &mut f, 1 << 20);
            assert_eq!(c.is_resumed(), !is_over);
            let want = if is_over { Err(A::UnsupportedExtension) } else { Ok(()) };
            assert_eq!(result.map_err(|failed| failed.alert.description), want);
        }
    }

    #[test]
    fn a_key_update_of_the_server_moves_the_read_keys_and_a_request_is_answered_once() {
        let (mut c, mut f) = connected();
        f.send_update(0);
        f.send_data(b"one");
        f.send_update(1);
        f.send_update(1);
        f.send_data(b"two");
        feed(&mut c, &f.take(), 1 << 20).unwrap();
        assert_eq!(c.read(100), b"onetwo");
        // one answer, under the old keys, then the client writes under new ones
        c.write(b"after").unwrap();
        f.on_bytes(&c.output());
        assert_eq!(f.client_messages, [ht::FINISHED, ht::KEY_UPDATE]);
        assert_eq!(f.data, b"after");
        // and the debt is paid: more data from the server asks for no second answer
        f.send_data(b"y");
        feed(&mut c, &f.take(), 1 << 20).unwrap();
        f.on_bytes(&c.output());
        assert_eq!(f.client_messages, [ht::FINISHED, ht::KEY_UPDATE]);
        // an update that asks for nothing is not answered
        let (mut c, mut f) = connected();
        f.send_update(0);
        feed(&mut c, &f.take(), 1 << 20).unwrap();
        assert!(c.output().is_empty());
    }

    #[test]
    fn a_key_update_with_another_value_or_size_or_too_many_in_a_row_is_refused() {
        for (body, alert) in [(vec![2u8], A::IllegalParameter), (vec![], A::DecodeError), (vec![0, 0], A::DecodeError)]
        {
            let (mut c, mut f) = connected();
            f.send_message(ht::KEY_UPDATE, &body);
            assert_eq!(feed(&mut c, &f.take(), 1 << 20).unwrap_err().alert.description, alert, "{body:?}");
        }
        let (mut c, mut f) = connected();
        for _ in 0..32 {
            f.send_update(0);
        }
        feed(&mut c, &f.take(), 1 << 20).unwrap();
        f.send_data(b"x");
        f.send_update(0);
        feed(&mut c, &f.take(), 1 << 20).unwrap();
        for _ in 0..31 {
            f.send_update(0);
        }
        feed(&mut c, &f.take(), 1 << 20).unwrap();
        f.send_update(0);
        f.send_update(0);
        assert_eq!(feed(&mut c, &f.take(), 1 << 20).unwrap_err().alert.description, A::UnexpectedMessage);
    }

    #[test]
    fn our_own_key_update_comes_after_the_limit_and_at_the_limit_of_the_epoch_none_is_sent() {
        let mut config = harness::config(pinned());
        config.limits.rekey_after = 3;
        let mut c = client_with(config);
        let mut f = Fake::new(Opts::honest());
        handshake_with(&mut c, &mut f, 1 << 20).unwrap();
        for i in 0..7u8 {
            c.write(&[i; 5]).unwrap();
            f.on_bytes(&c.output());
        }
        assert_eq!(f.client_messages, [ht::FINISHED, ht::KEY_UPDATE, ht::KEY_UPDATE]);
        assert_eq!(f.data.len(), 35);
        let mut config = harness::config(pinned());
        config.limits.rekey_after = 1;
        let mut c = client_with(config);
        let mut f = Fake::new(Opts::honest());
        handshake_with(&mut c, &mut f, 1 << 20).unwrap();
        harness::set_write_epoch(&mut c, (1 << 48) - 1);
        c.write(b"a").unwrap();
        c.write(b"b").unwrap();
        f.on_bytes(&c.output());
        assert_eq!(f.client_messages, [ht::FINISHED]);
        harness::set_write_epoch(&mut c, (1 << 48) - 2);
        c.write(b"c").unwrap();
        f.on_bytes(&c.output());
        assert_eq!(f.client_messages, [ht::FINISHED, ht::KEY_UPDATE]);
        // That was the last one (the epoch is at its limit now): none after it.
        c.write(b"d").unwrap();
        f.on_bytes(&c.output());
        assert_eq!(f.client_messages, [ht::FINISHED, ht::KEY_UPDATE]);
        // A request for an update at the limit is not answered either.
        harness::set_write_epoch(&mut c, (1 << 48) - 1);
        f.send_update(1);
        feed(&mut c, &f.take(), 1 << 20).unwrap();
        assert!(c.output().is_empty());
    }

    #[test]
    fn a_handshake_message_when_connected_other_than_an_update_or_a_ticket_is_unexpected_message() {
        for kind in [ht::CERTIFICATE, ht::FINISHED, ht::ENCRYPTED_EXTENSIONS, ht::CERTIFICATE_REQUEST, ht::SERVER_HELLO]
        {
            let (mut c, mut f) = connected();
            f.send_message(kind, &[0, 0, 0, 0]);
            assert_eq!(feed(&mut c, &f.take(), 1 << 20).unwrap_err().alert.description, A::UnexpectedMessage, "{kind}");
        }
    }

    #[test]
    fn nothing_is_sent_after_our_close_notify_and_nothing_is_read_after_the_peers() {
        let (mut c, mut f) = connected();
        c.close();
        f.send_update(1);
        feed(&mut c, &f.take(), 1 << 20).unwrap();
        f.on_bytes(&c.output());
        assert_eq!(f.alerts, [Alert::close_notify()]);
        assert_eq!(f.client_messages, [ht::FINISHED]);
        assert_eq!(c.write(b"x"), Ok(0));
        let (mut c, mut f) = connected();
        f.layer.write_alert(Alert::close_notify()).unwrap();
        feed(&mut c, &f.take(), 1 << 20).unwrap();
        // data after it, in a later call, is dropped
        f.send_data(b"late");
        feed(&mut c, &f.take(), 1 << 20).unwrap();
        assert_eq!(c.read(10), Vec::<u8>::new());
        assert_eq!(c.end_of_input(), Ok(()));
        // Closing before the end of the handshake ends it.
        let mut c = client();
        let mut f = Fake::new(Opts::honest());
        let answer = f.on_bytes(&c.output());
        c.close();
        feed(&mut c, &answer, 1 << 20).unwrap();
        assert_eq!(c.status(), Status::Closing);
        // nothing of the flight was read: no Finished, only the close_notify
        f.on_bytes(&c.output());
        assert_eq!((f.client_finished, f.alerts.len()), (None, 1));
    }

    #[test]
    fn more_than_32_records_that_carry_nothing_in_a_row_are_unexpected_message() {
        let (mut c, mut f) = connected();
        for _ in 0..32 {
            f.layer.write_alert(Alert::fatal(A::UserCanceled)).unwrap();
        }
        feed(&mut c, &f.take(), 1 << 20).unwrap();
        f.send_data(b"x");
        for _ in 0..32 {
            f.layer.write_alert(Alert::fatal(A::UserCanceled)).unwrap();
        }
        feed(&mut c, &f.take(), 1 << 20).unwrap();
        f.layer.write_alert(Alert::fatal(A::UserCanceled)).unwrap();
        assert_eq!(feed(&mut c, &f.take(), 1 << 20).unwrap_err().alert.description, A::UnexpectedMessage);
    }

    #[test]
    fn the_defaults_of_the_limits_are_the_servers() {
        let config = harness::config(pinned());
        assert_eq!(config.limits, Limits::default());
    }

    #[test]
    fn a_server_name_answer_is_refused_for_an_address_and_a_share_is_refused_when_none_was_sent() {
        let config = harness::config_for("192.0.2.7", pinned());
        let mut c = client_with(config);
        let mut o = Opts::honest();
        o.ee_extra = Some((types::SERVER_NAME, vec![]));
        let mut f = Fake::new(o);
        let failed = handshake_with(&mut c, &mut f, 1 << 20).unwrap_err();
        assert_eq!(failed.alert.description, A::UnsupportedExtension);
        // A client that sent no share gets a ServerHello with one: the share is for a group that was not sent.
        let mut c = asking();
        let mut f = Fake::new(Opts::honest());
        let failed = handshake_with(&mut c, &mut f, 1 << 20);
        assert_eq!(failed.unwrap_err().alert.description, A::IllegalParameter);
    }

    #[test]
    fn the_compatibility_record_comes_before_the_finished_and_none_is_taken_after_the_handshake() {
        let (mut c, f) = connected();
        assert_eq!(f.ccs_seen, 1, "ours, before the Finished");
        let mut g = Fake::new(Opts::honest());
        let mut d = client();
        handshake_with(&mut d, &mut g, 1 << 20).unwrap();
        // One more `change_cipher_spec` now: the window of Appendix E.4 is closed.
        let failed = feed(&mut c, &[20, 3, 3, 0, 1, 1], 1 << 20).unwrap_err();
        assert_eq!(failed.alert.description, A::UnexpectedMessage);
    }

    #[test]
    fn a_message_ends_a_run_of_records_that_carry_nothing() {
        let (mut c, mut f) = connected();
        for _ in 0..2 {
            for _ in 0..32 {
                f.layer.write_alert(Alert::fatal(A::UserCanceled)).unwrap();
            }
            f.send_update(0);
        }
        feed(&mut c, &f.take(), 1 << 20).unwrap();
    }

    #[test]
    fn the_queues_are_bounded_and_a_write_of_many_records_counts_them_all() {
        let mut config = harness::config(pinned());
        config.limits.read_queue = 100;
        config.limits.write_queue = 1000;
        let mut c = client_with(config);
        let mut f = Fake::new(Opts::honest());
        handshake_with(&mut c, &mut f, 1 << 20).unwrap();
        for _ in 0..3 {
            f.send_data(&[7; 60]);
        }
        let wire = f.take();
        let taken = c.receive(&wire).unwrap();
        assert!(taken < wire.len(), "{taken} of {}", wire.len());
        assert!(c.read(1 << 20).len() >= 100);
        assert_eq!(c.write(&[1; 5000]), Ok(1000));
        // The output has not been fetched: more than `write_queue` waits, so nothing more is taken.
        f.send_data(b"more");
        assert_eq!(c.receive(&f.take()), Ok(0));
        c.output();
        assert!(c.receive(&f.take()).is_ok());
        // Records under one key: a write of three records, then a small one, with a limit of 3.
        let mut config = harness::config(pinned());
        config.limits.rekey_after = 3;
        let mut c = client_with(config);
        let mut f = Fake::new(Opts::honest());
        handshake_with(&mut c, &mut f, 1 << 20).unwrap();
        assert_eq!(c.write(&vec![0; 40_000]), Ok(40_000));
        f.on_bytes(&c.output());
        assert_eq!(f.client_messages, [ht::FINISHED]);
        c.write(b"x").unwrap();
        f.on_bytes(&c.output());
        assert_eq!(f.client_messages, [ht::FINISHED, ht::KEY_UPDATE]);
    }

    // ---------------------------------------------------------------------------
    // The cipher suites

    /// A client with this configuration that has finished its handshake with a server that takes AES-128-GCM.
    fn connected_with_aes(config: ClientConfig) -> (ClientConnection, Fake) {
        let mut c = client_with(config);
        let mut o = Opts::honest();
        o.suite = 0x1301;
        let mut f = Fake::new(o);
        assert_eq!(c.cipher_suite(), None);
        handshake_with(&mut c, &mut f, 1 << 20).unwrap();
        assert_eq!(f.client_finished, Some(true));
        assert_eq!(c.cipher_suite(), Some(Suite::Aes128Gcm));
        (c, f)
    }

    #[test]
    fn a_server_that_takes_aes_128_gcm_gets_it_and_data_goes_both_ways_across_key_updates() {
        let mut config = harness::config(pinned());
        config.limits.rekey_after = 2;
        let (mut c, mut f) = connected_with_aes(config);
        for round in 0..5u8 {
            f.send_data(&[round; 300]);
            f.send_update(0);
            feed(&mut c, &f.take(), 7).unwrap();
            assert_eq!(c.read(1 << 20), [round; 300]);
            c.write(&[round; 300]).unwrap();
            f.on_bytes(&c.output());
        }
        assert_eq!(f.data.len(), 1500);
        assert_eq!(f.client_messages, [ht::FINISHED, ht::KEY_UPDATE, ht::KEY_UPDATE]);
    }

    #[test]
    fn our_own_client_and_server_take_chacha20() {
        let mut c = client();
        let mut s = ServerConnection::new(server_config(), Box::new(Scripted::new(40)));
        pump(&mut c, &mut s, 1 << 20);
        let chacha = Some(Suite::ChaCha20Poly1305);
        assert_eq!((c.cipher_suite(), s.cipher_suite()), (chacha, chacha));
    }

    #[test]
    fn a_retry_request_with_aes_128_gcm_is_answered_and_the_server_hello_has_to_keep_that_suite() {
        for suite in [0x1301, 0x1303] {
            let mut o = Opts::honest();
            (o.retries, o.suite) = (1, suite);
            let mut c = asking();
            let mut f = Fake::new(o);
            handshake_with(&mut c, &mut f, 1 << 20).unwrap();
            assert_eq!(f.client_finished, Some(true));
            assert_eq!(c.cipher_suite().map(Suite::id), Some(suite));
            // The other suite was offered too, but it is not the one of the request (section 4.1.4).
            let mut o = Opts::honest();
            (o.retries, o.suite, o.retry_suite) = (1, suite, Some(if suite == 0x1301 { 0x1303 } else { 0x1301 }));
            let failed = handshake_with(&mut asking(), &mut Fake::new(o), 1 << 20).unwrap_err();
            assert_eq!(failed.alert.description, A::IllegalParameter);
            assert!(failed.reason.contains("not that of its retry request"), "{failed:?}");
        }
    }

    #[test]
    fn a_changed_bit_in_a_record_of_aes_128_gcm_is_bad_record_mac() {
        // In the data, and in the tag.
        for from_the_end in [17, 1] {
            let (mut c, mut f) = connected_with_aes(harness::config(pinned()));
            f.send_data(b"data");
            let mut sent = f.take();
            let at = sent.len() - from_the_end;
            sent[at] ^= 1;
            assert_eq!(feed(&mut c, &sent, 1 << 20).unwrap_err().alert.description, A::BadRecordMac);
            assert!(c.read(10).is_empty());
        }
    }

    /// The limit of the caller is far away here, so only the limit of the cipher counts (section 5.5).
    #[test]
    fn a_key_of_aes_128_gcm_is_changed_before_it_protects_more_than_2_to_the_24_records() {
        let config = || {
            let mut config = harness::config(pinned());
            config.limits.rekey_after = u64::MAX;
            config
        };
        let (mut c, mut f) = connected_with_aes(config());
        // The last record that the key may protect: no update. One after it: an update. Three with room for two too.
        harness::set_sent_records(&mut c, (1 << 24) - 1);
        for (data, updates) in [(&[1u8][..], 0), (&[2], 1), (&[9; 40_000], 2)] {
            if data.len() > 1 {
                harness::set_sent_records(&mut c, (1 << 24) - 2);
            }
            c.write(data).unwrap();
            f.on_bytes(&c.output());
            assert_eq!(f.client_messages.len(), 1 + updates, "{} bytes", data.len());
        }
        assert_eq!(f.data.len(), 40_002);
        // ChaCha20-Poly1305 has no such limit.
        let mut c = client_with(config());
        let mut f = Fake::new(Opts::honest());
        handshake_with(&mut c, &mut f, 1 << 20).unwrap();
        harness::set_sent_records(&mut c, 1 << 30);
        c.write(b"a").unwrap();
        f.on_bytes(&c.output());
        assert_eq!(f.client_messages, [ht::FINISHED]);
    }

    #[test]
    fn a_key_of_aes_128_gcm_that_is_used_up_and_cannot_be_changed_ends_the_connection() {
        let (mut c, mut f) = connected_with_aes(harness::config(pinned()));
        harness::set_write_epoch(&mut c, (1 << 48) - 1);
        harness::set_sent_records(&mut c, (1 << 24) - 1);
        c.write(b"a").unwrap();
        let failed = c.write(b"b").unwrap_err();
        assert_eq!(failed.alert.description, A::InternalError);
        assert_eq!(failed.reason, "the write key has protected all that it may");
        f.on_bytes(&c.output());
        assert_eq!(f.data, b"a");
        assert_eq!(f.alerts, [failed.alert]);
    }

    // ---------------------------------------------------------------------------
    // RFC 8448 section 3, the client's side

    fn items(section: u32, from: &str) -> Vec<&'static crate::rfc8448::Item> {
        crate::rfc8448::ITEMS
            .iter()
            .filter(|i| i.section == section && i.from == from && i.kind == "handshake")
            .collect()
    }

    fn messages(payload: &[u8]) -> Vec<Vec<u8>> {
        let mut reader = MessageReader::new(1 << 20);
        reader.feed(payload).unwrap();
        let mut out = Vec::new();
        while let Some(m) = reader.next_message().unwrap() {
            out.push(m.as_bytes().to_vec());
        }
        out
    }

    /// Accepts the chain of the trace (an RSA key that `crypto` cannot check) and keeps what it was shown. This is
    /// what a verifier that checks nothing looks like; it exists in this one test, which is about the client's own
    /// bytes.
    struct Trace(Arc<Mutex<Vec<u8>>>);

    impl CertVerifier for Trace {
        fn schemes(&self) -> &[u16] {
            &[0x0804, 0x0403]
        }

        fn verify(&self, p: &Presented<'_>) -> Result<(), CertError> {
            *self.0.lock().unwrap() = p.signed.to_vec();
            Ok(())
        }
    }

    #[test]
    fn the_client_of_rfc_8448_section_3_derives_the_same_secrets_and_writes_the_same_finished() {
        let trace = &crate::rfc8448_vectors::TRACE_3;
        let hello = unhex(items(3, "client")[0].payload);
        let server_hello = unhex(items(3, "server")[0].payload);
        let flight = unhex(items(3, "server")[1].payload);
        let finished = unhex(items(3, "client")[1].payload);
        // The client's private key, from the RFC: its public key is the share in the trace's ClientHello.
        let private: [u8; 32] =
            unhex("49af42ba7f7994852d713ef2784bcbcaa7911de26adc5642cb634540e7ea5005").try_into().unwrap();
        let parsed = ClientHello::parse_message(&hello).unwrap();
        assert_eq!(parsed.key_shares.unwrap().find(GROUP).unwrap().key_exchange, crypto::x25519::public_key(&private));
        let signed = Arc::new(Mutex::new(Vec::new()));
        let mut config = ClientConfig::new(ServerName::parse("server").unwrap(), Box::new(Trace(Arc::clone(&signed))));
        config.alpn = Vec::new();
        let mut c =
            harness::from_hello(config, Box::new(Scripted::new(1)), hello.clone(), Vec::new(), private, vec![0x1301]);
        // (the trace's ClientHello also offers record_size_limit, which the server answers; nothing else is extra)
        harness::also_allow(&mut c, 0x001c);
        // The hello goes out as the trace has it (the record header of the trace says 3.1, ours 3.3).
        assert_eq!(c.output()[5..], hello[..]);
        for message in [server_hello.clone()].into_iter().chain(messages(&flight)) {
            let mut reader = MessageReader::new(1 << 20);
            reader.feed(&message).unwrap();
            c.on_message(reader.next_message().unwrap().unwrap()).unwrap();
        }
        assert_eq!(c.status(), Status::Connected { alpn: None });
        // The bytes that were signed: the hash is made here from the messages of the trace.
        let parts = messages(&flight);
        let mut transcript = hello.clone();
        for m in [&server_hello, &parts[0], &parts[1]] {
            transcript.extend_from_slice(m);
        }
        let mut expected = vec![0x20; 64];
        expected.extend_from_slice(b"TLS 1.3, server CertificateVerify\0");
        expected.extend_from_slice(&crypto::sha2::sha256(&transcript));
        assert_eq!(*signed.lock().unwrap(), expected);
        // Our Finished, opened with the client handshake traffic secret of the RFC, is the Finished of the trace.
        let secret = TrafficSecret::from_bytes(unhex(trace.client_handshake_traffic).try_into().unwrap());
        let out = c.output();
        let mut opener = crate::record::Opener::for_suite(Suite::Aes128Gcm, &secret);
        let opened = opener.open(&out).unwrap();
        assert_eq!(opened.content_type, crate::plaintext::ContentType::Handshake);
        assert_eq!(opened.content, finished);
        // And the whole record is the one of the trace: `TLS_AES_128_GCM_SHA256`, header and tag included.
        assert_eq!(out, unhex(items(3, "client")[1].record));
        assert_eq!(5 + u16::from_be_bytes([out[3], out[4]]) as usize, out.len());
        // The application secrets are those of the RFC, for the client's writing and the server's.
        let (write, read) = harness::secrets(&c).unwrap();
        assert_eq!(write[..], unhex(trace.client_application_traffic)[..]);
        assert_eq!(read[..], unhex(trace.server_application_traffic)[..]);
    }
}
