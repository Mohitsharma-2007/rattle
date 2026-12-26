//! The tests of `connection.rs`, with a client written for them from the formats and the key schedule (so they
//! test this code against the rest of the crate: `connection_openssl.rs` is the check against a stranger).
//! They sit in a file of their own so that `stack/controls.py` counts only the test that a planted change names.

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;

    use crate::builder::{Hello, X25519};
    use crate::connection::harness::*;
    use crate::connection::*;
    use crate::error::Alert;
    use crate::extension::{self, types, KeyShareEntry};
    use crate::handshake;
    use crate::handshake::Message;
    use crate::plaintext::ContentType;
    use crate::record::Sealer;
    use crate::recordlayer::{Event, RecordLayer};
    use crate::schedule::{EarlySecret, TrafficSecret};
    use crate::schedule::{HandshakeSecret, MainSecret};
    use crate::suite::Suite;
    use crate::server;
    use crate::AlertDescription as A;

    fn rec(ty: u8, body: &[u8]) -> Vec<u8> {
        let mut out = vec![ty, 3, 3, (body.len() >> 8) as u8, body.len() as u8];
        out.extend_from_slice(body);
        out
    }

    /// A client made for the tests, from the formats and the key schedule.
    pub(crate) struct Client {
        layer: RecordLayer,
        secret: [u8; 32],
        /// The suite that the server has to choose, in a HelloRetryRequest and in the ServerHello.
        pub(crate) suite: Suite,
        /// Every handshake message so far, as bytes: hashed with SHA-256 from the crypto crate, so that the
        /// `message_hash` of section 4.4.1 is built here by hand and not by `Transcript`.
        transcript: Vec<u8>,
        /// The second hello of a client that starts with a share for P-256, and the first one's message.
        pub(crate) second: Option<Hello>,
        handshake: Option<HandshakeSecret>,
        pub(crate) client_hs: Option<TrafficSecret>,
        server_hs: Option<TrafficSecret>,
        /// The Finished to send in place of the right one.
        finished_override: Option<Vec<u8>>,
        /// Do not send the Finished: the test does it.
        pub(crate) hold: bool,
        held: Option<(Vec<u8>, TrafficSecret, TrafficSecret)>,
        out: Vec<u8>,
        pub(crate) types: Vec<u8>,
        pub(crate) data: Vec<u8>,
        pub(crate) alerts: Vec<Alert>,
        /// The current application secrets of the client, and what it saw of key updates and data.
        read_secret: Option<TrafficSecret>,
        write_secret: Option<TrafficSecret>,
        updates: usize,
        /// The `request_update` byte of each KeyUpdate that the server sent.
        requests: Vec<u8>,
        /// 'D' for a record of data and 'K' for a KeyUpdate, in the order they came from the server.
        events: String,
        alpn: Option<Vec<u8>>,
        pub(crate) done: bool,
        /// The `legacy_session_id_echo` of the ServerHello.
        echoed_id: Vec<u8>,
        /// The session id of the last hello that this client sent.
        sent_id: Vec<u8>,
        /// The body of the server's CertificateRequest.
        pub(crate) request: Option<Vec<u8>>,
        /// The body of each NewSessionTicket that the server sent.
        pub(crate) tickets: Vec<Vec<u8>>,
        /// Whether the hello says that the client could come back with a ticket (`psk_dhe_ke`).
        pub(crate) takes_tickets: bool,
        /// The client's handshake secret, for records that the layer does not write.
        hs_client: Option<TrafficSecret>,
        /// The client's application secret, for records that the layer does not write.
        app_client: Option<TrafficSecret>,
    }

    impl Client {
        pub(crate) fn new() -> Client {
            let mut layer = RecordLayer::new(1 << 16);
            layer.set_ccs_window(true);
            Client {
                layer,
                secret: [0x55; 32],
                suite: Suite::ChaCha20Poly1305,
                transcript: Vec::new(),
                second: None,
                handshake: None,
                client_hs: None,
                server_hs: None,
                finished_override: None,
                hold: false,
                held: None,
                out: Vec::new(),
                types: Vec::new(),
                data: Vec::new(),
                alerts: Vec::new(),
                read_secret: None,
                write_secret: None,
                updates: 0,
                requests: Vec::new(),
                events: String::new(),
                alpn: None,
                done: false,
                echoed_id: Vec::new(),
                sent_id: Vec::new(),
                app_client: None,
                hs_client: None,
                request: None,
                tickets: Vec::new(),
                takes_tickets: false,
            }
        }

        /// The hello message of the test client: its own share, the given session id and ALPN names.
        fn hello_message(&self, session_id: &[u8], alpn: &[&[u8]]) -> Hello {
            let public = crypto::x25519::public_key(&self.secret);
            let mut h = Hello::tls13();
            h.session_id = session_id.to_vec();
            h.set(types::ALPN, extension::write_alpn(alpn).unwrap());
            let entry = KeyShareEntry { group: X25519, key_exchange: &public };
            h.set(types::KEY_SHARE, extension::write_key_share_client(&[entry]).unwrap());
            if self.takes_tickets {
                h.set(types::PSK_KEY_EXCHANGE_MODES, extension::write_psk_modes(&[extension::PSK_DHE_KE]).unwrap());
            }
            h
        }

        /// The first record of the connection: a hello with a session id of 32 bytes, ALPN http/1.1 and h2.
        pub(crate) fn hello(&mut self) -> Vec<u8> {
            let h = self.hello_message(&[0xaa; 32], &[b"http/1.1", b"h2"]);
            self.send_hello(&h)
        }

        fn send_hello(&mut self, h: &Hello) -> Vec<u8> {
            let message = h.message();
            self.transcript.extend_from_slice(&message);
            self.sent_id = h.session_id.clone();
            let mut record = rec(22, &message);
            record[1..3].copy_from_slice(&[3, 1]);
            record
        }

        pub(crate) fn hash(&self) -> [u8; 32] {
            crypto::sha2::sha256(&self.transcript)
        }

        /// A first hello with a share for P-256 only; the second one (a share for X25519) is sent on a retry.
        pub(crate) fn hello_for_retry(&mut self, session_id: &[u8]) -> Vec<u8> {
            let second = self.hello_message(session_id, &[b"http/1.1", b"h2"]);
            let mut first = second.clone();
            let p256 = [0x22u8; 65];
            let entry = KeyShareEntry { group: crate::builder::SECP256R1, key_exchange: &p256 };
            first.set(types::KEY_SHARE, extension::write_key_share_client(&[entry]).unwrap());
            self.second = Some(second);
            self.send_hello(&first)
        }

        pub(crate) fn take_output(&mut self) -> Vec<u8> {
            std::mem::take(&mut self.out)
        }

        /// Takes what the server sent, in pieces of `chunk`.
        pub(crate) fn process(&mut self, bytes: &[u8], chunk: usize) {
            let mut at = 0;
            while at < bytes.len() {
                let n = self.layer.push(&bytes[at..bytes.len().min(at + chunk)]);
                at += n;
                loop {
                    match self.layer.next().expect("the server's records are fine") {
                        None => break,
                        Some(event) => self.on_event(event),
                    }
                }
                assert!(n > 0 || at == bytes.len());
            }
        }

        fn on_event(&mut self, event: Event) {
            match event {
                Event::Message(m) => self.on_message(&m),
                Event::Data(d) => {
                    self.events.push('D');
                    self.data.extend(d)
                }
                Event::Alert(a) | Event::UnprotectedAlert(a) => self.alerts.push(a),
                Event::Ignored => {}
            }
        }

        fn on_message(&mut self, m: &Message) {
            self.types.push(m.msg_type());
            let message = m.as_bytes();
            match m.msg_type() {
                2 => {
                    let hello = server::ServerHello::parse_message(message).unwrap();
                    assert_eq!(hello.cipher_suite, self.suite.id());
                    self.layer.set_suite(self.suite);
                    self.echoed_id = hello.legacy_session_id_echo.to_vec();
                    if hello.is_hello_retry_request() {
                        // Section 4.2.4: a request for X25519, once. Section 4.4.1: the transcript becomes
                        // `message_hash || 00 00 20 || Hash(ClientHello1)`, then the request, then the new hello.
                        assert_eq!(hello.key_share, Some(server::ServerKeyShare::Group(X25519)));
                        assert!(self.second.is_some(), "a second request");
                        assert_eq!(hello.legacy_session_id_echo, self.sent_id, "the request echoes the session id");
                        let mut restarted = vec![254, 0, 0, 32];
                        restarted.extend_from_slice(&self.hash());
                        restarted.extend_from_slice(message);
                        self.transcript = restarted;
                        let second = self.second.take().unwrap();
                        let record = self.send_hello(&second);
                        self.out.extend(record);
                        return;
                    }
                    let Some(server::ServerKeyShare::Entry(entry)) = hello.key_share else { panic!("no share") };
                    let peer: [u8; 32] = entry.key_exchange.try_into().unwrap();
                    let shared = crypto::x25519::shared_secret(&self.secret, &peer).unwrap();
                    self.transcript.extend_from_slice(message);
                    let hs = EarlySecret::without_psk().into_handshake(&shared);
                    let hash = self.hash();
                    let (c, s) = (hs.client_traffic(&hash), hs.server_traffic(&hash));
                    self.hs_client = Some(hs.client_traffic(&hash));
                    self.layer.set_read_keys(&s).unwrap();
                    self.layer.set_write_keys(&c);
                    self.handshake = Some(hs);
                    self.client_hs = Some(c);
                    self.server_hs = Some(s);
                }
                8 => {
                    let body = server::parse_encrypted_extensions(m.body()).unwrap();
                    self.alpn = body.get(types::ALPN).map(|d| extension::parse_alpn_selected(d).unwrap().to_vec());
                    self.transcript.extend_from_slice(message);
                }
                13 => {
                    self.request = Some(m.body().to_vec());
                    self.transcript.extend_from_slice(message);
                }
                11 => {
                    let certificate = server::Certificate::parse(m.body()).unwrap();
                    let got: Vec<Vec<u8>> = certificate.entries().map(|e| e.cert_data.to_vec()).collect();
                    assert_eq!(got, chain());
                    self.transcript.extend_from_slice(message);
                }
                15 => {
                    let (algorithm, signature) = server::parse_certificate_verify(m.body()).unwrap();
                    assert_eq!(algorithm, 0x0403);
                    let signed = server::certificate_verify_input(true, &self.hash());
                    let public = crypto::p256::VerifyingKey::from_bytes(&key().public_key()).unwrap();
                    let signature = crypto::p256::Signature::from_der(signature).unwrap();
                    public.verify(&signed, &signature).expect("the server's CertificateVerify checks out");
                    self.transcript.extend_from_slice(message);
                }
                24 => {
                    // The server's own update: new read keys, and nothing to answer (it never asks).
                    self.requests.push(m.body()[0]);
                    let next = self.read_secret.as_ref().unwrap().next();
                    self.layer.set_read_keys(&next).unwrap();
                    self.read_secret = Some(next);
                    self.updates += 1;
                    self.events.push('K');
                }
                20 => {
                    let given = server::parse_finished(m.body(), 32).unwrap();
                    let server_hs = self.server_hs.as_ref().unwrap();
                    assert!(server_hs.finished_key().verify(&self.hash(), given), "server Finished");
                    self.transcript.extend_from_slice(message);
                    let hash = self.hash();
                    let main: MainSecret = self.handshake.take().unwrap().into_main();
                    let (c, s) = (main.client_traffic(&hash), main.server_traffic(&hash));
                    self.app_client = Some(main.client_traffic(&hash));
                    let verify = self.client_hs.as_ref().unwrap().finished_key().verify_data(&hash);
                    let body = self.finished_override.clone().unwrap_or(verify.to_vec());
                    let finished = handshake::write_message(20, &body).unwrap();
                    if self.hold {
                        self.held = Some((finished, c, s));
                    } else {
                        self.send_finished(finished, c, s);
                    }
                }
                4 => self.tickets.push(m.body().to_vec()),
                other => panic!("a message of type {other}"),
            }
        }

        fn send_finished(&mut self, finished: Vec<u8>, c: TrafficSecret, s: TrafficSecret) {
            self.layer.write_handshake(&finished).unwrap();
            self.out.extend(self.layer.take_output());
            self.layer.set_write_keys(&c);
            self.layer.set_read_keys(&s).unwrap();
            self.write_secret = Some(c);
            self.read_secret = Some(s);
            self.done = true;
        }

        /// A KeyUpdate with `request_update` as given, then the next write keys.
        fn key_update(&mut self, request: u8) -> Vec<u8> {
            let message = handshake::write_message(24, &[request]).unwrap();
            self.layer.write_handshake(&message).unwrap();
            let sent = self.layer.take_output();
            let next = self.write_secret.as_ref().unwrap().next();
            self.layer.set_write_keys(&next);
            self.write_secret = Some(next);
            sent
        }

        /// A handshake message of the client's before its Finished, under its handshake keys: hashed and protected.
        pub(crate) fn say(&mut self, message: &[u8]) -> Vec<u8> {
            self.transcript.extend_from_slice(message);
            self.protected(ContentType::Handshake, message)
        }

        /// The Finished over everything said so far (the held one is over the server's flight alone), and then the
        /// application keys.
        pub(crate) fn finish(&mut self) -> Vec<u8> {
            let (_, c, s) = self.held.take().expect("a held Finished");
            let verify = self.client_hs.as_ref().unwrap().finished_key().verify_data(&self.hash());
            self.send_finished(handshake::write_message(20, &verify).unwrap(), c, s);
            self.take_output()
        }

        /// Sends the held Finished.
        fn release(&mut self) {
            let (finished, c, s) = self.held.take().expect("a held Finished");
            self.send_finished(finished, c, s);
        }

        /// A record under the client's current write keys, as the layer makes it.
        pub(crate) fn protected(&mut self, ty: ContentType, content: &[u8]) -> Vec<u8> {
            match ty {
                ContentType::ApplicationData => self.layer.write_data(content).unwrap(),
                ContentType::Alert => self.layer.write_alert(Alert::parse(content).unwrap()).unwrap(),
                _ => self.layer.write_handshake(content).unwrap(),
            }
            self.layer.take_output()
        }
    }

    /// Offers `bytes` to the server in pieces of `chunk`, as the caller of `receive` does.
    pub(crate) fn feed(conn: &mut ServerConnection, bytes: &[u8], chunk: usize) -> std::result::Result<(), Failed> {
        let mut at = 0;
        while at < bytes.len() {
            let n = conn.receive(&bytes[at..bytes.len().min(at + chunk)])?;
            assert!(n > 0, "the server takes nothing");
            at += n;
        }
        Ok(())
    }

    /// Server and client until neither has anything more to say.
    pub(crate) fn run(conn: &mut ServerConnection, client: &mut Client, chunk: usize) {
        for _ in 0..20 {
            let from_server = conn.output();
            let from_client = client.take_output();
            if from_server.is_empty() && from_client.is_empty() {
                return;
            }
            client.process(&from_server, chunk);
            feed(conn, &from_client, chunk).expect("the server is content");
        }
        panic!("no end");
    }

    fn connected(chunk: usize) -> (ServerConnection, Client) {
        let mut conn = connection(config());
        let mut client = Client::new();
        let hello = client.hello();
        feed(&mut conn, &hello, chunk).unwrap();
        run(&mut conn, &mut client, chunk);
        assert!(client.done);
        (conn, client)
    }

    /// A server that has sent its flight and waits for the Finished, and the client that holds it.
    fn waiting() -> (ServerConnection, Client) {
        let mut conn = connection(config());
        let mut client = Client::new();
        client.hold = true;
        let hello = client.hello();
        feed(&mut conn, &hello, 1 << 20).unwrap();
        let out = conn.output();
        client.process(&out, 1 << 20);
        assert_eq!(conn.status(), Status::Handshaking);
        (conn, client)
    }

    pub(crate) fn alert_of(conn: &ServerConnection) -> Failed {
        match conn.status() {
            Status::Failed(f) => f,
            other => panic!("{other:?}"),
        }
    }

    // ----- the whole handshake -----

    #[test]
    fn a_handshake_and_an_echo_go_through_in_any_piece_size() {
        for chunk in [1, 100, 16_384, 1 << 20] {
            let (mut conn, mut client) = connected(chunk);
            assert_eq!(
                conn.status(),
                Status::Connected { alpn: Some(b"h2".to_vec()), server_name: Some("example.com".into()) },
                "{chunk}"
            );
            assert_eq!(client.alpn.as_deref(), Some(&b"h2"[..]));
            assert_eq!(conn.alpn(), Some(&b"h2"[..]), "{chunk}");
            assert_eq!(client.echoed_id, [0xaa; 32], "the session id is echoed");
            assert_eq!(client.types, [2, 8, 11, 15, 20], "the flight, in its order");
            // 20,000 bytes there and back.
            let data: Vec<u8> = (0..20_000u32).map(|i| (i % 251) as u8).collect();
            let sent = client.protected(ContentType::ApplicationData, &data);
            feed(&mut conn, &sent, chunk).unwrap();
            assert_eq!(conn.read(1 << 20), data);
            assert_eq!(conn.write(&data).unwrap(), data.len());
            let out = conn.output();
            client.process(&out, chunk);
            assert_eq!(client.data, data);
            // The end: the client's close_notify, then ours.
            let bye = client.protected(ContentType::Alert, &Alert::close_notify().to_bytes());
            feed(&mut conn, &bye, chunk).unwrap();
            assert_eq!(conn.status(), Status::Closing);
            assert_eq!(conn.end_of_input(), Ok(()));
            conn.close();
            let out = conn.output();
            client.process(&out, chunk);
            assert_eq!(client.alerts, [Alert::close_notify()]);
        }
    }

    #[test]
    fn the_dummy_change_cipher_spec_follows_the_server_hello_only_for_a_client_with_a_session_id() {
        let first_records = |session_id: &[u8]| {
            let mut conn = connection(config());
            let mut client = Client::new();
            let h = client.hello_message(session_id, &[b"h2"]);
            let hello = client.send_hello(&h);
            feed(&mut conn, &hello, 1 << 20).unwrap();
            let out = conn.output();
            let first = 5 + usize::from(out[3]) * 256 + usize::from(out[4]);
            (out[0], out[first], out[first + 5..first + 6].to_vec(), out[first + 3..first + 5].to_vec())
        };
        // With a session id: 22 (ServerHello), then 20 with the one byte 1.
        let (a, b, body, length) = first_records(&[1; 32]);
        assert_eq!((a, b, body, length), (22, 20, vec![1], vec![0, 1]));
        // Without: the next record is already protected.
        let (a, b, _, _) = first_records(&[]);
        assert_eq!((a, b), (22, 23));
    }

    // ----- the failures of the handshake -----

    #[test]
    fn a_wrong_finished_is_decrypt_error_and_a_short_one_is_decode_error() {
        for (finished, alert) in
            [(vec![0u8; 32], A::DecryptError), (vec![1u8; 31], A::DecodeError), (vec![], A::DecodeError)]
        {
            let mut conn = connection(config());
            let mut client = Client::new();
            client.finished_override = Some(finished);
            let hello = client.hello();
            feed(&mut conn, &hello, 1 << 20).unwrap();
            let out = conn.output();
            client.process(&out, 1 << 20);
            let sent = client.take_output();
            assert_eq!(feed(&mut conn, &sent, 1 << 20).unwrap_err().alert.description, alert);
            assert_eq!(alert_of(&conn).alert, Alert::fatal(alert));
            assert!(!conn.output().is_empty(), "the alert is queued");
            assert_eq!(conn.write(b"x").unwrap_err().alert.description, alert);
        }
    }

    #[test]
    fn a_message_that_the_state_does_not_take_is_unexpected_message() {
        // A second ClientHello where the Finished belongs.
        let (mut conn, mut client) = waiting();
        let again = client.hello_message(&[0xaa; 32], &[b"h2"]).message();
        let sent = client.protected(ContentType::Handshake, &again);
        assert_eq!(feed(&mut conn, &sent, 1 << 20).unwrap_err().alert.description, A::UnexpectedMessage);
        // A Finished where the ClientHello belongs.
        let mut conn = connection(config());
        let finished = handshake::write_message(20, &[0; 32]).unwrap();
        assert_eq!(feed(&mut conn, &rec(22, &finished), 1 << 20).unwrap_err().alert.description, A::UnexpectedMessage);
        // A KeyUpdate before the Finished.
        let (mut conn, mut client) = waiting();
        let update = handshake::write_message(24, &[0]).unwrap();
        let sent = client.protected(ContentType::Handshake, &update);
        assert_eq!(feed(&mut conn, &sent, 1 << 20).unwrap_err().alert.description, A::UnexpectedMessage);
        // Another handshake message when connected (a NewSessionTicket, which no client sends).
        let (mut conn, mut client) = connected(1 << 20);
        let ticket = handshake::write_message(4, &[0; 9]).unwrap();
        let sent = client.protected(ContentType::Handshake, &ticket);
        assert_eq!(feed(&mut conn, &sent, 1 << 20).unwrap_err().alert.description, A::UnexpectedMessage);
    }

    #[test]
    fn application_data_before_the_finished_is_unexpected_message() {
        let (mut conn, mut client) = waiting();
        let sent = client.protected(ContentType::ApplicationData, b"early");
        assert_eq!(feed(&mut conn, &sent, 1 << 20).unwrap_err().alert.description, A::UnexpectedMessage);
        assert!(conn.read(10).is_empty());
        // Empty data is no better: no application data of any length belongs under the handshake keys.
        let (mut conn, client) = waiting();
        let sent = Sealer::new(client.hs_client.as_ref().unwrap()).seal(ContentType::ApplicationData, &[], 0).unwrap();
        assert_eq!(feed(&mut conn, &sent, 1 << 20).unwrap_err().alert.description, A::UnexpectedMessage);
    }

    #[test]
    fn a_message_that_does_not_end_its_record_cannot_come_before_a_key_change() {
        // ClientHello and one more byte in the record.
        let mut conn = connection(config());
        let client = Client::new();
        let message = client.hello_message(&[0xaa; 32], &[b"h2"]).message();
        let mut cut = message.clone();
        cut.push(0);
        let error = feed(&mut conn, &rec(22, &cut), 1 << 20).unwrap_err();
        assert_eq!(error.alert.description, A::UnexpectedMessage);
        // Nothing of a flight was written: the output is the alert, in the clear.
        assert_eq!(conn.output(), [21, 3, 3, 0, 2, 2, 10]);
        // The Finished and one more byte.
        let (mut conn, mut client) = waiting();
        let (mut finished, _, _) = client.held.take().unwrap();
        finished.push(0);
        let sent = client.protected(ContentType::Handshake, &finished);
        assert_eq!(feed(&mut conn, &sent, 1 << 20).unwrap_err().alert.description, A::UnexpectedMessage);
    }

    #[test]
    fn a_hello_that_cannot_be_served_is_refused_with_the_alert_of_negotiate() {
        let client = Client::new();
        // No ALPN of ours.
        let mut conn = connection(config());
        let h = client.hello_message(&[], &[b"spdy/3"]);
        assert_eq!(
            feed(&mut conn, &rec(22, &h.message()), 1 << 20).unwrap_err().alert.description,
            A::NoApplicationProtocol
        );
        // An empty server list answers no ALPN, with no error.
        let mut c = config();
        c.alpn = vec![];
        let mut conn = connection(c);
        let h = client.hello_message(&[], &[b"spdy/3"]);
        feed(&mut conn, &rec(22, &h.message()), 1 << 20).unwrap();
        assert_eq!(conn.status(), Status::Handshaking);
    }

    #[test]
    fn an_all_zero_x25519_result_is_illegal_parameter() {
        let mut conn = connection(config());
        let client = Client::new();
        let mut h = client.hello_message(&[], &[b"h2"]);
        let zero = KeyShareEntry { group: X25519, key_exchange: &[0u8; 32] };
        h.set(types::KEY_SHARE, extension::write_key_share_client(&[zero]).unwrap());
        assert_eq!(
            feed(&mut conn, &rec(22, &h.message()), 1 << 20).unwrap_err().alert.description,
            A::IllegalParameter
        );
        assert_eq!(conn.output(), [21, 3, 3, 0, 2, 2, 47]);
    }

    #[test]
    fn a_failing_random_or_signer_leaves_nothing_of_the_flight_but_the_alert() {
        let client = Client::new();
        let record = rec(22, &client.hello_message(&[0xaa; 32], &[b"h2"]).message());
        for fail_on in [1, 2] {
            let mut random = Scripted::new(40);
            random.fail_on = Some(fail_on);
            let mut conn = ServerConnection::new(Arc::new(config()), Box::new(random));
            assert_eq!(feed(&mut conn, &record, 1 << 20).unwrap_err().alert.description, A::InternalError);
            assert_eq!(conn.output(), [21, 3, 3, 0, 2, 2, 80], "random call {fail_on}");
        }
        let mut c = config();
        c.signer = Box::new(Failing);
        let mut conn = connection(c);
        assert_eq!(feed(&mut conn, &record, 1 << 20).unwrap_err().alert.description, A::InternalError);
        assert_eq!(conn.output(), [21, 3, 3, 0, 2, 2, 80]);
        // An empty chain is the server's fault too.
        let mut c = config();
        c.chain = vec![];
        let mut conn = connection(c);
        assert_eq!(feed(&mut conn, &record, 1 << 20).unwrap_err().alert.description, A::InternalError);
    }

    // ----- the HelloRetryRequest -----

    /// The types of the records in `bytes`.
    fn record_types(bytes: &[u8]) -> Vec<u8> {
        let mut types = Vec::new();
        let mut at = 0;
        while at < bytes.len() {
            types.push(bytes[at]);
            at += 5 + usize::from(bytes[at + 3]) * 256 + usize::from(bytes[at + 4]);
        }
        assert_eq!(at, bytes.len());
        types
    }

    #[test]
    fn a_hello_without_a_share_for_x25519_is_retried_once_and_the_handshake_goes_on() {
        for chunk in [1, 1000, 1 << 20] {
            let mut conn = connection(config());
            let mut client = Client::new();
            let hello = client.hello_for_retry(&[0xaa; 32]);
            feed(&mut conn, &hello, chunk).unwrap();
            // The request, then the compatibility record, in the clear.
            let request = conn.output();
            assert_eq!(record_types(&request), [22, 20], "{chunk}");
            assert!(request.windows(32).any(|w| w == server::HELLO_RETRY_REQUEST_RANDOM));
            assert_eq!(request[request.len() - 6..], [20, 3, 3, 0, 1, 1]);
            assert_eq!(conn.status(), Status::Handshaking);
            client.process(&request, chunk);
            // The client's second hello, with a change_cipher_spec of its own before it, as OpenSSL sends.
            let mut second = rec(20, &[1]);
            second.extend(client.take_output());
            feed(&mut conn, &second, chunk).unwrap();
            // The ServerHello and the rest: no second compatibility record.
            let flight = conn.output();
            let kinds = record_types(&flight);
            assert_eq!(kinds[0], 22, "{kinds:?}");
            assert!(kinds[1..].iter().all(|k| *k == 23), "one compatibility record only: {kinds:?}");
            client.process(&flight, chunk);
            assert_eq!(client.types, [2, 2, 8, 11, 15, 20], "the request, then the flight");
            assert_eq!(client.echoed_id, [0xaa; 32]);
            run(&mut conn, &mut client, chunk);
            assert!(client.done);
            assert_eq!(
                conn.status(),
                Status::Connected { alpn: Some(b"h2".to_vec()), server_name: Some("example.com".into()) }
            );
            let sent = client.protected(ContentType::ApplicationData, b"after a retry");
            feed(&mut conn, &sent, chunk).unwrap();
            assert_eq!(conn.read(100), b"after a retry");
        }
    }

    #[test]
    fn a_client_without_a_session_id_gets_no_compatibility_record_after_a_retry() {
        let mut conn = connection(config());
        let mut client = Client::new();
        let hello = client.hello_for_retry(&[]);
        feed(&mut conn, &hello, 1 << 20).unwrap();
        let request = conn.output();
        assert_eq!(record_types(&request), [22]);
        client.process(&request, 1 << 20);
        let second = client.take_output();
        feed(&mut conn, &second, 1 << 20).unwrap();
        let flight = conn.output();
        assert!(!record_types(&flight).contains(&20));
        client.process(&flight, 1 << 20);
        run(&mut conn, &mut client, 1 << 20);
        assert!(client.done);
    }

    #[test]
    fn a_second_hello_that_is_not_the_first_again_is_refused_and_a_second_retry_is_never_sent() {
        let retried = || {
            let mut conn = connection(config());
            let mut client = Client::new();
            let hello = client.hello_for_retry(&[0xaa; 32]);
            feed(&mut conn, &hello, 1 << 20).unwrap();
            conn.output();
            (conn, client)
        };
        // Another random: not the same hello (section 4.2.2).
        let (mut conn, client) = retried();
        let mut second = client.second.clone().unwrap();
        second.random = vec![9; 32];
        assert_eq!(
            feed(&mut conn, &rec(22, &second.message()), 1 << 20).unwrap_err().alert.description,
            A::IllegalParameter
        );
        // Still a share for P-256 only: no second request.
        let (mut conn, client) = retried();
        let mut second = client.second.clone().unwrap();
        let p256 = [0x22u8; 65];
        let entry = KeyShareEntry { group: crate::builder::SECP256R1, key_exchange: &p256 };
        second.set(types::KEY_SHARE, extension::write_key_share_client(&[entry]).unwrap());
        assert_eq!(
            feed(&mut conn, &rec(22, &second.message()), 1 << 20).unwrap_err().alert.description,
            A::IllegalParameter
        );
        // Anything but a ClientHello where the second one belongs.
        let (mut conn, _) = retried();
        let finished = handshake::write_message(20, &[0; 32]).unwrap();
        assert_eq!(feed(&mut conn, &rec(22, &finished), 1 << 20).unwrap_err().alert.description, A::UnexpectedMessage);
        // A third hello, after the flight.
        let (mut conn, client) = retried();
        let second = client.second.clone().unwrap();
        feed(&mut conn, &rec(22, &second.message()), 1 << 20).unwrap();
        conn.output();
        assert_eq!(
            feed(&mut conn, &rec(22, &second.message()), 1 << 20).unwrap_err().alert.description,
            A::UnexpectedMessage
        );
    }

    // ----- KeyUpdate -----

    /// A client that is connected, its application data under the keys of the epoch it is at.
    fn send_data(conn: &mut ServerConnection, client: &mut Client, data: &[u8]) {
        let sent = client.protected(ContentType::ApplicationData, data);
        feed(conn, &sent, 1 << 20).unwrap();
        assert_eq!(conn.read(1 << 16), data);
    }

    #[test]
    fn a_key_update_of_the_peer_moves_the_read_keys_each_time_and_data_goes_on_both_ways() {
        let (mut conn, mut client) = connected(1 << 20);
        send_data(&mut conn, &mut client, b"epoch 0");
        for round in 1..=3u8 {
            let update = client.key_update(0);
            feed(&mut conn, &update, 1 << 20).unwrap();
            assert!(conn.output().is_empty(), "update_not_requested is not answered");
            send_data(&mut conn, &mut client, &[round; 40]);
        }
        // Our writes are under the keys that they were, and the client reads them.
        assert_eq!(conn.write(b"from the server").unwrap(), 15);
        let out = conn.output();
        client.process(&out, 1 << 20);
        assert_eq!(client.data, b"from the server");
        // A record under the old keys after the update is a bad record.
        let (mut conn, mut client) = connected(1 << 20);
        let stale = client.protected(ContentType::ApplicationData, b"old");
        let update = client.key_update(0);
        let mut both = update;
        both.extend(stale);
        assert_eq!(feed(&mut conn, &both, 1 << 20).unwrap_err().alert.description, A::BadRecordMac);
    }

    #[test]
    fn update_requested_is_answered_once_and_before_our_next_data() {
        let (mut conn, mut client) = connected(1 << 20);
        // Three requests in one offer: one answer.
        let mut sent = client.key_update(1);
        sent.extend(client.key_update(1));
        sent.extend(client.key_update(1));
        feed(&mut conn, &sent, 1 << 20).unwrap();
        let answer = conn.output();
        client.process(&answer, 1 << 20);
        assert_eq!((client.updates, client.events.as_str()), (1, "K"));
        assert_eq!(client.requests, [0], "our update asks for nothing");
        // Data written now is under the new keys, and the client, which switched, reads it.
        conn.write(b"after the answer").unwrap();
        let out = conn.output();
        client.process(&out, 1 << 20);
        assert_eq!((client.data.as_slice(), client.events.as_str()), (&b"after the answer"[..], "KD"));
        // A request in a later call is answered again.
        let update = client.key_update(1);
        feed(&mut conn, &update, 1 << 20).unwrap();
        let out = conn.output();
        client.process(&out, 1 << 20);
        assert_eq!(client.updates, 2);
        // The client's data still reaches the server after all that, and nothing more is owed.
        send_data(&mut conn, &mut client, b"still fine");
        let out = conn.output();
        client.process(&out, 1 << 20);
        assert_eq!(client.updates, 2);
    }

    #[test]
    fn a_key_update_with_another_value_is_illegal_parameter_and_of_another_size_decode_error() {
        for (body, alert) in [
            (vec![2u8], A::IllegalParameter),
            (vec![255], A::IllegalParameter),
            (vec![], A::DecodeError),
            (vec![0, 0], A::DecodeError),
        ] {
            let (mut conn, mut client) = connected(1 << 20);
            let update = handshake::write_message(24, &body).unwrap();
            let sent = client.protected(ContentType::Handshake, &update);
            assert_eq!(feed(&mut conn, &sent, 1 << 20).unwrap_err().alert.description, alert, "{body:?}");
        }
    }

    #[test]
    fn the_limits_default_to_the_documented_values() {
        let limits = Limits::default();
        assert_eq!((limits.max_ignored, limits.max_key_updates, limits.rekey_after), (32, 32, 1 << 24));
        assert_eq!((limits.max_message, limits.read_queue, limits.write_queue), (1 << 16, 1 << 16, 1 << 16));
    }

    #[test]
    fn a_key_update_must_end_its_record() {
        let (mut conn, mut client) = connected(1 << 20);
        let mut update = handshake::write_message(24, &[0]).unwrap();
        update.push(0);
        let sent = client.protected(ContentType::Handshake, &update);
        let error = feed(&mut conn, &sent, 1 << 20).unwrap_err();
        assert_eq!(error.alert.description, A::UnexpectedMessage);
        assert_eq!(error.reason, "a handshake message spans a key change");
    }

    #[test]
    fn our_own_update_comes_before_the_write_key_has_written_its_limit_and_again_after_it() {
        let mut c = config();
        c.limits.rekey_after = 3;
        let mut conn = connection(c);
        let mut client = Client::new();
        let hello = client.hello();
        feed(&mut conn, &hello, 1 << 20).unwrap();
        run(&mut conn, &mut client, 1 << 20);
        for i in 0..8u8 {
            conn.write(&[i; 100]).unwrap();
            let out = conn.output();
            client.process(&out, 1 << 20);
        }
        // Three records, an update, three records, an update, two records.
        assert_eq!(client.events, "DDDKDDDKDD");
        assert_eq!(client.data.len(), 800);
        // A write of several records counts all of them: three at once reach the limit of 3.
        let mut c = config();
        c.limits.rekey_after = 3;
        let mut conn = connection(c);
        let mut client = Client::new();
        let hello = client.hello();
        feed(&mut conn, &hello, 1 << 20).unwrap();
        run(&mut conn, &mut client, 1 << 20);
        conn.write(&[9; 40_000]).unwrap();
        conn.write(&[9; 10]).unwrap();
        let out = conn.output();
        client.process(&out, 1 << 20);
        assert_eq!(client.events, "DDDKD");
        assert_eq!(client.data.len(), 40_010);
    }

    #[test]
    fn at_the_limit_of_the_epoch_we_send_no_update_and_ignore_a_request_for_one() {
        let mut c = config();
        c.limits.rekey_after = 1;
        let mut conn = connection(c);
        let mut client = Client::new();
        let hello = client.hello();
        feed(&mut conn, &hello, 1 << 20).unwrap();
        run(&mut conn, &mut client, 1 << 20);
        set_write_epoch(&mut conn, (1 << 48) - 1);
        for _ in 0..4 {
            conn.write(b"data").unwrap();
        }
        // And a peer's request is not answered, but its own update is taken.
        let update = client.key_update(1);
        feed(&mut conn, &update, 1 << 20).unwrap();
        let out = conn.output();
        client.process(&out, 1 << 20);
        assert_eq!((client.events.as_str(), client.updates), ("DDDD", 0));
        assert!(matches!(conn.status(), Status::Connected { .. }));
        // One below the limit: the update is sent, and it is the last.
        let mut conn = connection({
            let mut c = config();
            c.limits.rekey_after = 1;
            c
        });
        let mut client = Client::new();
        let hello = client.hello();
        feed(&mut conn, &hello, 1 << 20).unwrap();
        run(&mut conn, &mut client, 1 << 20);
        set_write_epoch(&mut conn, (1 << 48) - 2);
        for _ in 0..4 {
            conn.write(b"data").unwrap();
        }
        let out = conn.output();
        client.process(&out, 1 << 20);
        assert_eq!(client.events, "DKDDD");
    }

    #[test]
    fn more_key_updates_in_a_row_than_the_limit_are_unexpected_message_and_data_starts_the_count_again() {
        let (mut conn, mut client) = connected(1 << 20);
        for _ in 0..32 {
            let update = client.key_update(0);
            feed(&mut conn, &update, 1 << 20).unwrap();
        }
        send_data(&mut conn, &mut client, b"x");
        for _ in 0..32 {
            let update = client.key_update(0);
            feed(&mut conn, &update, 1 << 20).unwrap();
        }
        let update = client.key_update(0);
        assert_eq!(feed(&mut conn, &update, 1 << 20).unwrap_err().alert.description, A::UnexpectedMessage);
    }

    #[test]
    fn nothing_is_sent_after_our_close_notify_and_nothing_is_read_after_the_peers() {
        // Our close, then the peer asks for an update: no answer.
        let (mut conn, mut client) = connected(1 << 20);
        conn.close();
        let closing = conn.output();
        let update = client.key_update(1);
        feed(&mut conn, &update, 1 << 20).unwrap();
        assert!(conn.output().is_empty(), "no answer after our close_notify");
        client.process(&closing, 1 << 20);
        assert_eq!(client.alerts, [Alert::close_notify()]);
        // The peer's close_notify, then an update and data in the same offer: dropped, none answered.
        let (mut conn, mut client) = connected(1 << 20);
        let mut sent = client.protected(ContentType::Alert, &Alert::close_notify().to_bytes());
        sent.extend(client.protected(ContentType::ApplicationData, b"dropped"));
        feed(&mut conn, &sent, 1 << 20).unwrap();
        assert!(conn.read(10).is_empty());
        assert_eq!(conn.status(), Status::Closing);
        // Closing before the handshake is done ends it: the hello that follows is not answered.
        let mut conn = connection(config());
        conn.close();
        let closing = conn.output();
        assert_eq!(record_types(&closing), [21]);
        let mut client = Client::new();
        let hello = client.hello();
        feed(&mut conn, &hello, 1 << 20).unwrap();
        assert!(conn.output().is_empty());
        assert_eq!(conn.status(), Status::Closing);
        assert_eq!(conn.end_of_input(), Err(Truncated));
    }

    // ----- alerts, closing, the end of the transport -----

    #[test]
    fn an_alert_from_the_peer_ends_the_connection_and_is_not_answered() {
        // Protected, in the middle of the handshake.
        let (mut conn, mut client) = waiting();
        let sent = client.protected(ContentType::Alert, &[2, 40]);
        let error = feed(&mut conn, &sent, 1 << 20).unwrap_err();
        assert_eq!((error.alert, error.from_peer), (Alert::fatal(A::HandshakeFailure), true));
        assert!(conn.output().is_empty());
        // Plain, from a client that could not process our ServerHello: the peer's alert, never a clean end,
        // even if it says close_notify.
        for alert in [Alert::fatal(A::ProtocolVersion), Alert::close_notify()] {
            let mut conn = connection(config());
            let mut client = Client::new();
            let hello = client.hello();
            feed(&mut conn, &hello, 1 << 20).unwrap();
            conn.output();
            let error = feed(&mut conn, &rec(21, &alert.to_bytes()), 1 << 20).unwrap_err();
            assert_eq!((error.alert, error.from_peer), (alert, true));
            assert!(matches!(conn.status(), Status::Failed(_)));
            assert!(conn.output().is_empty(), "no alert back");
        }
        // Protected, after the handshake, any other alert.
        let (mut conn, mut client) = connected(1 << 20);
        let sent = client.protected(ContentType::Alert, &[1, 109]);
        assert!(feed(&mut conn, &sent, 1 << 20).unwrap_err().from_peer);
        assert!(conn.output().is_empty());
    }

    #[test]
    fn close_notify_ends_reading_after_the_data_and_data_after_it_is_dropped() {
        let (mut conn, mut client) = connected(1 << 20);
        let mut sent = client.protected(ContentType::ApplicationData, b"last words");
        sent.extend(client.protected(ContentType::Alert, &Alert::close_notify().to_bytes()));
        sent.extend(client.protected(ContentType::ApplicationData, b"ignored"));
        assert_eq!(conn.receive(&sent).unwrap(), sent.len(), "everything is taken");
        assert_eq!(conn.status(), Status::Closing);
        assert_eq!(conn.read(100), b"last words");
        assert!(conn.read(100).is_empty());
        // Even bytes that are not a record are dropped, not read.
        assert_eq!(conn.receive(&[255, 3, 3, 0, 1, 0]).unwrap(), 6);
        assert!(conn.read(100).is_empty());
        assert_eq!(conn.end_of_input(), Ok(()));
        // We may still write, until we close.
        assert_eq!(conn.write(b"bye").unwrap(), 3);
        conn.close();
        conn.close();
        assert_eq!(conn.status(), Status::Closing);
        assert_eq!(conn.write(b"more").unwrap(), 0);
        let out = conn.output();
        client.process(&out, 1 << 20);
        assert_eq!((client.data.as_slice(), client.alerts.as_slice()), (&b"bye"[..], &[Alert::close_notify()][..]));
        // Our close alone, with the peer still talking: `Closing`, and not a clean end of input.
        let (mut conn, _) = connected(1 << 20);
        conn.close();
        assert_eq!(conn.status(), Status::Closing);
    }

    #[test]
    fn a_transport_that_ends_without_close_notify_is_truncated() {
        let (mut conn, _) = connected(1 << 20);
        assert_eq!(conn.end_of_input(), Err(Truncated));
        let mut conn = connection(config());
        assert_eq!(conn.end_of_input(), Err(Truncated));
    }

    // ----- records that cost the peer nothing -----

    #[test]
    fn change_cipher_spec_records_are_dropped_inside_the_handshake_and_counted() {
        let ccs = rec(20, &[1]);
        // 32 in a row are dropped, the 33rd is refused.
        let (mut conn, _) = waiting();
        for _ in 0..32 {
            feed(&mut conn, &ccs, 1 << 20).unwrap();
        }
        assert_eq!(feed(&mut conn, &ccs, 1 << 20).unwrap_err().alert.description, A::UnexpectedMessage);
        // The Finished starts the count again: 32 dropped records of nothing in the same row are fine after it.
        let (mut conn, mut client) = waiting();
        for _ in 0..32 {
            feed(&mut conn, &ccs, 1 << 20).unwrap();
        }
        client.release();
        let out = client.take_output();
        feed(&mut conn, &out, 1 << 20).unwrap();
        assert!(matches!(conn.status(), Status::Connected { .. }));
        let mut sealer = Sealer::new(client.app_client.as_ref().unwrap());
        for _ in 0..32 {
            feed(&mut conn, &sealer.seal(ContentType::ApplicationData, &[], 0).unwrap(), 1 << 20).unwrap();
        }
        // The same count holds for user_canceled, in a row, from a client that is connected.
        let (mut conn, mut client) = connected(1 << 20);
        for _ in 0..32 {
            let sent = client.protected(ContentType::Alert, &[1, 90]);
            feed(&mut conn, &sent, 1 << 20).unwrap();
        }
        let sent = client.protected(ContentType::Alert, &[1, 90]);
        assert_eq!(feed(&mut conn, &sent, 1 << 20).unwrap_err().alert.description, A::UnexpectedMessage);
        // After the Finished the window is shut: a change_cipher_spec is unexpected_message at once.
        let (mut conn, mut client) = waiting();
        client.release();
        let out = client.take_output();
        feed(&mut conn, &out, 1 << 20).unwrap();
        assert_eq!(feed(&mut conn, &ccs, 1 << 20).unwrap_err().alert.description, A::UnexpectedMessage);
    }

    #[test]
    fn empty_data_records_are_counted_and_a_record_with_data_starts_the_count_again() {
        let (mut conn, client) = connected(1 << 20);
        let mut sealer = Sealer::new(client.app_client.as_ref().unwrap());
        let mut empty = |n: usize| -> Vec<u8> {
            (0..n).flat_map(|_| sealer.seal(ContentType::ApplicationData, &[], 0).unwrap()).collect()
        };
        feed(&mut conn, &empty(32), 1 << 20).unwrap();
        // (a second connection: 32, one with data, 32 again)
        let (mut conn, client) = connected(1 << 20);
        let mut sealer = Sealer::new(client.app_client.as_ref().unwrap());
        let mut bytes = Vec::new();
        for _ in 0..32 {
            bytes.extend(sealer.seal(ContentType::ApplicationData, &[], 0).unwrap());
        }
        bytes.extend(sealer.seal(ContentType::ApplicationData, b"x", 0).unwrap());
        for _ in 0..32 {
            bytes.extend(sealer.seal(ContentType::ApplicationData, &[], 0).unwrap());
        }
        feed(&mut conn, &bytes, 1 << 20).unwrap();
        assert_eq!(conn.read(10), b"x");
    }

    #[test]
    fn a_user_canceled_alert_is_dropped_and_the_peer_goes_on_until_its_close_notify() {
        // In the handshake too (section 6.1: it is no end).
        let (mut conn, mut client) = waiting();
        let sent = client.protected(ContentType::Alert, &[1, 90]);
        feed(&mut conn, &sent, 1 << 20).unwrap();
        assert_eq!(conn.status(), Status::Handshaking);
        // Connected: data after it still arrives, nothing is sent back, and the end of the transport is a cut.
        let (mut conn, mut client) = connected(1 << 20);
        let mut sent = client.protected(ContentType::Alert, &[1, 90]);
        sent.extend(client.protected(ContentType::ApplicationData, b"after"));
        feed(&mut conn, &sent, 1 << 20).unwrap();
        assert_eq!(conn.read(10), b"after");
        assert_eq!(
            conn.status(),
            Status::Connected { alpn: Some(b"h2".to_vec()), server_name: Some("example.com".into()) }
        );
        assert!(conn.output().is_empty(), "no close_notify of ours: the peer's comes first");
        assert_eq!(conn.end_of_input(), Err(Truncated));
        // Its close_notify ends it.
        let bye = client.protected(ContentType::Alert, &Alert::close_notify().to_bytes());
        feed(&mut conn, &bye, 1 << 20).unwrap();
        assert_eq!(conn.end_of_input(), Ok(()));
    }

    #[test]
    fn receive_stops_when_the_flight_has_not_been_fetched() {
        let mut c = config();
        c.limits.write_queue = 100;
        let mut conn = connection(c);
        let mut client = Client::new();
        let mut bytes = client.hello();
        let first = bytes.len();
        bytes.extend(rec(20, &[1]));
        // The flight is more than 100 bytes: the record after the hello is not taken until `output` is called.
        assert_eq!(conn.receive(&bytes).unwrap(), first);
        conn.output();
        assert_eq!(conn.receive(&bytes[first..]).unwrap(), 6);
    }

    // ----- the bounds -----

    #[test]
    fn receive_stops_at_the_read_queue_and_write_at_the_write_queue() {
        let mut c = config();
        c.limits.read_queue = 1000;
        c.limits.write_queue = 1000;
        let mut conn = connection(c);
        let mut client = Client::new();
        let hello = client.hello();
        feed(&mut conn, &hello, 1 << 20).unwrap();
        let out = conn.output();
        client.process(&out, 1 << 20);
        let fin = client.take_output();
        // Before the handshake is done: no data is taken for writing.
        assert_eq!(conn.write(b"early").unwrap(), 0);
        feed(&mut conn, &fin, 1 << 20).unwrap();
        // Five records of 600 bytes: the first two fill the queue, and receive stops there.
        let mut sent = Vec::new();
        for _ in 0..5 {
            sent.extend(client.protected(ContentType::ApplicationData, &[7; 600]));
        }
        let taken = conn.receive(&sent).unwrap();
        assert!(taken < sent.len() && taken > 0, "{taken}");
        assert_eq!(conn.read(1 << 20).len(), 1200);
        let rest = &sent[taken..];
        assert_eq!(conn.receive(rest).unwrap() > 0, true);
        // Writing: only what fits under the bound.
        assert_eq!(conn.write(&[1; 5000]).unwrap(), 1000);
        assert_eq!(conn.write(&[1; 5000]).unwrap(), 0, "the output has not been fetched");
        conn.output();
        assert_eq!(conn.write(&[1; 600]).unwrap(), 600);
    }

    // ----- the cipher suites -----

    /// The bytes of a list of cipher suites.
    fn suites(ids: &[u16]) -> Vec<u8> {
        ids.iter().flat_map(|id| id.to_be_bytes()).collect()
    }

    /// A server with these limits and a client that offers `offered` and has to get `suite`, both connected.
    fn connected_with(limits: Limits, offered: &[u16], suite: Suite) -> (ServerConnection, Client) {
        let mut conn = connection(ServerConfig { limits, ..config() });
        let mut client = Client::new();
        client.suite = suite;
        let mut hello = client.hello_message(&[0xaa; 32], &[b"h2"]);
        hello.suites = suites(offered);
        let hello = client.send_hello(&hello);
        assert_eq!(conn.cipher_suite(), None);
        feed(&mut conn, &hello, 1 << 20).unwrap();
        run(&mut conn, &mut client, 1 << 20);
        assert_eq!(conn.cipher_suite(), Some(suite));
        (conn, client)
    }

    #[test]
    fn a_client_that_has_only_aes_128_gcm_gets_it_and_data_goes_both_ways_across_key_updates() {
        let limits = Limits { rekey_after: 2, ..Limits::default() };
        let (mut conn, mut client) = connected_with(limits, &[0x1301, 0x1302], Suite::Aes128Gcm);
        for round in 0..5u8 {
            let sent = client.protected(ContentType::ApplicationData, &[round; 300]);
            feed(&mut conn, &sent, 7).unwrap();
            assert_eq!(conn.read(1 << 20), [round; 300]);
            conn.write(&[round; 300]).unwrap();
            let update = client.key_update(0);
            feed(&mut conn, &update, 7).unwrap();
        }
        let out = conn.output();
        client.process(&out, 7);
        assert_eq!((client.events.as_str(), client.data.len()), ("DDKDDKD", 1500));
    }

    #[test]
    fn chacha20_is_taken_whenever_the_client_has_it_whatever_the_client_prefers() {
        for offered in [&[0x1301, 0x1303][..], &[0x1303, 0x1301], &[0x1302, 0x1301, 0x1303], &[0x1303]] {
            connected_with(Limits::default(), offered, Suite::ChaCha20Poly1305);
        }
    }

    #[test]
    fn a_client_that_has_only_aes_128_gcm_is_asked_again_for_that_suite_and_finishes() {
        let mut conn = connection(config());
        let mut client = Client::new();
        client.suite = Suite::Aes128Gcm;
        let mut second = client.hello_message(&[0xaa; 32], &[b"h2"]);
        second.suites = suites(&[0x1301]);
        let mut first = second.clone();
        let entry = KeyShareEntry { group: crate::builder::SECP256R1, key_exchange: &[0x22; 65] };
        first.set(types::KEY_SHARE, extension::write_key_share_client(&[entry]).unwrap());
        client.second = Some(second);
        let hello = client.send_hello(&first);
        feed(&mut conn, &hello, 1 << 20).unwrap();
        run(&mut conn, &mut client, 1 << 20);
        assert!(client.done && client.second.is_none(), "there was no request");
        assert_eq!(conn.cipher_suite(), Some(Suite::Aes128Gcm));
    }

    #[test]
    fn a_changed_bit_in_a_record_of_aes_128_gcm_is_bad_record_mac() {
        // In the data, and in the tag.
        for from_the_end in [17, 1] {
            let (mut conn, mut client) = connected_with(Limits::default(), &[0x1301], Suite::Aes128Gcm);
            let mut sent = client.protected(ContentType::ApplicationData, b"data");
            let at = sent.len() - from_the_end;
            sent[at] ^= 1;
            assert_eq!(feed(&mut conn, &sent, 1 << 20).unwrap_err().alert.description, A::BadRecordMac);
            assert!(conn.read(10).is_empty());
        }
    }

    /// The limit of the caller is far away here, so only the limit of the cipher counts (section 5.5).
    #[test]
    fn a_key_of_aes_128_gcm_is_changed_before_it_protects_more_than_2_to_the_24_records() {
        let limits = || Limits { rekey_after: u64::MAX, ..Limits::default() };
        let (mut conn, mut client) = connected_with(limits(), &[0x1301], Suite::Aes128Gcm);
        // The last record that the key may protect, one after it, and then three at once with room for two.
        set_sent_records(&mut conn, (1 << 24) - 1);
        conn.write(b"a").unwrap();
        conn.write(b"b").unwrap();
        set_sent_records(&mut conn, (1 << 24) - 2);
        conn.write(&[9; 40_000]).unwrap();
        let out = conn.output();
        client.process(&out, 1 << 20);
        assert_eq!(client.events, "DKDKDDD");
        // ChaCha20-Poly1305 has no such limit.
        let (mut conn, mut client) = connected_with(limits(), &[0x1303], Suite::ChaCha20Poly1305);
        set_sent_records(&mut conn, 1 << 30);
        conn.write(b"a").unwrap();
        let out = conn.output();
        client.process(&out, 1 << 20);
        assert_eq!(client.events, "D");
    }

    #[test]
    fn a_key_of_aes_128_gcm_that_is_used_up_and_cannot_be_changed_ends_the_connection() {
        let (mut conn, mut client) = connected_with(Limits::default(), &[0x1301], Suite::Aes128Gcm);
        set_write_epoch(&mut conn, (1 << 48) - 1);
        set_sent_records(&mut conn, (1 << 24) - 1);
        conn.write(b"a").unwrap();
        let failed = conn.write(b"b").unwrap_err();
        assert_eq!(failed.alert.description, A::InternalError);
        assert_eq!(failed.reason, "the write key has protected all that it may");
        let out = conn.output();
        client.process(&out, 1 << 20);
        assert_eq!((client.events.as_str(), client.data.as_slice()), ("D", &b"a"[..]));
        assert_eq!(client.alerts, [Alert::fatal(A::InternalError)]);
    }
}
