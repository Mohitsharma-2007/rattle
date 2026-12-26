//! Tests of `quic.rs`: the client and the server of this crate against each other without records, and each side
//! against messages that the test changes. Below TLS nothing is encrypted here, so a test can put any message at any
//! level by hand.

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use crate::builder::Hello;
    use crate::client::harness::{self as client_harness, Pinned};
    use crate::client::{ClientConfig, StartError};
    use crate::client_auth::ClientAuth;
    use crate::client_auth::harness::Known;
    use crate::client_hello::ClientHello;
    use crate::connection::ServerConfig;
    use crate::connection::harness::{self as server_harness, Scripted};
    use crate::error::AlertDescription as A;
    use crate::extension::{Extension, types};
    use crate::handshake::{self, types as ht};
    use crate::quic::{Level, Output, QuicHandshake, Refusal};
    use crate::schedule::TrafficSecret;
    use crate::server;
    use crate::testing::Rng;

    const CLIENT_PARAMS: &[u8] = b"the client's parameters";
    const SERVER_PARAMS: &[u8] = b"the server's parameters";

    fn client_config() -> ClientConfig {
        let key = server_harness::key().verifying_key();
        client_harness::config(Box::new(Pinned { leaf: server_harness::chain()[0].clone(), key }))
    }

    fn client_with(config: ClientConfig) -> QuicHandshake {
        QuicHandshake::client(Arc::new(config), Box::new(Scripted::new(90)), CLIENT_PARAMS.to_vec()).unwrap()
    }

    fn server_with(config: ServerConfig) -> QuicHandshake {
        QuicHandshake::server(Arc::new(config), Box::new(Scripted::new(40)), SERVER_PARAMS.to_vec()).unwrap()
    }

    fn client() -> QuicHandshake {
        client_with(client_config())
    }

    fn server() -> QuicHandshake {
        server_with(server_harness::config())
    }

    /// An output as a value that can be compared.
    #[derive(Clone, Debug, PartialEq)]
    enum Out {
        Bytes(Level, Vec<u8>),
        Read(Level, [u8; 32]),
        Write(Level, [u8; 32]),
    }

    fn drain(side: &mut QuicHandshake) -> Vec<Out> {
        let mut all = Vec::new();
        while let Some(output) = side.next_output() {
            all.push(match output {
                Output::Crypto { level, bytes } => Out::Bytes(level, bytes),
                Output::ReadSecret { level, secret } => Out::Read(level, *secret.as_bytes()),
                Output::WriteSecret { level, secret } => Out::Write(level, *secret.as_bytes()),
            });
        }
        all
    }

    /// Gives `to` the bytes that are in `outputs`, in pieces of `chunk`.
    fn give(to: &mut QuicHandshake, outputs: &[Out], chunk: usize) -> Result<(), Refusal> {
        for output in outputs {
            if let Out::Bytes(level, bytes) = output {
                for piece in bytes.chunks(chunk) {
                    to.receive(*level, piece)?;
                }
            }
        }
        Ok(())
    }

    /// Runs the handshake to its end and gives all outputs of the client and of the server.
    fn run(client: &mut QuicHandshake, server: &mut QuicHandshake, chunk: usize) -> (Vec<Out>, Vec<Out>) {
        let (mut ours, mut theirs) = (Vec::new(), Vec::new());
        loop {
            let up = drain(client);
            give(server, &up, chunk).expect("the server takes it");
            let down = drain(server);
            give(client, &down, chunk).expect("the client takes it");
            let is_over = up.is_empty() && down.is_empty();
            ours.extend(up);
            theirs.extend(down);
            if is_over {
                return (ours, theirs);
            }
        }
    }

    fn connected() -> (QuicHandshake, QuicHandshake) {
        let (mut c, mut s) = (client(), server());
        run(&mut c, &mut s, 1 << 20);
        assert!(c.is_complete() && s.is_complete());
        (c, s)
    }

    /// The messages at `level` in `outputs`, each whole.
    fn messages(outputs: &[Out], level: Level) -> Vec<Vec<u8>> {
        let mut bytes: Vec<u8> = Vec::new();
        for output in outputs {
            if let Out::Bytes(at, more) = output {
                if *at == level {
                    bytes.extend(more);
                }
            }
        }
        let mut all = Vec::new();
        while !bytes.is_empty() {
            let len = 4 + (usize::from(bytes[1]) << 16 | usize::from(bytes[2]) << 8 | usize::from(bytes[3]));
            all.push(bytes.drain(..len).collect());
        }
        all
    }

    fn alert(result: Result<(), Refusal>) -> A {
        match result {
            Err(Refusal::Alert(alert, _)) => alert,
            other => panic!("no alert but {other:?}"),
        }
    }

    fn is_violation(result: Result<(), Refusal>) -> bool {
        matches!(result, Err(Refusal::Violation(_)))
    }

    /// A hello that the server takes over QUIC.
    fn hello() -> Hello {
        let mut hello = Hello::tls13();
        hello.session_id.clear();
        hello.set(types::QUIC_TRANSPORT_PARAMETERS, CLIENT_PARAMS.to_vec());
        hello
    }

    /// A client that has the ServerHello, and the messages of the server's flight after it.
    fn after_server_hello() -> (QuicHandshake, Vec<Vec<u8>>) {
        let (mut c, mut s) = (client(), server());
        give(&mut s, &drain(&mut c), 1 << 20).unwrap();
        let down = drain(&mut s);
        for message in messages(&down, Level::Initial) {
            c.receive(Level::Initial, &message).unwrap();
        }
        (c, messages(&down, Level::Handshake))
    }

    #[test]
    fn a_handshake_ends_with_the_same_secrets_the_protocol_and_the_parameters_in_any_piece_size() {
        for chunk in [1, 7, 300, 1 << 20] {
            let (mut c, mut s) = (client(), server());
            let (ours, theirs) = run(&mut c, &mut s, chunk);
            assert!(c.is_complete() && s.is_complete(), "chunk {chunk}");
            assert_eq!((c.alpn(), s.alpn()), (Some(&b"h2"[..]), Some(&b"h2"[..])));
            assert_eq!((c.peer_params(), s.peer_params()), (Some(SERVER_PARAMS), Some(CLIENT_PARAMS)));
            let mut secrets = 0;
            for (from, to) in [(&ours, &theirs), (&theirs, &ours)] {
                for output in from.iter() {
                    if let Out::Write(level, secret) = output {
                        assert!(to.contains(&Out::Read(*level, *secret)), "the other side reads with it");
                        secrets += 1;
                    }
                }
            }
            assert_eq!(secrets, 4);
        }
    }

    /// The kinds of `outputs` in order: which level, and bytes (b), a read secret (r) or a write secret (w).
    fn shape(outputs: &[Out]) -> Vec<(char, Level)> {
        outputs
            .iter()
            .map(|output| match output {
                Out::Bytes(level, _) => ('b', *level),
                Out::Read(level, _) => ('r', *level),
                Out::Write(level, _) => ('w', *level),
            })
            .collect()
    }

    #[test]
    fn the_secrets_come_in_the_order_of_the_handshake() {
        use Level::{Application, Handshake, Initial};
        let (mut c, mut s) = (client(), server());
        let up = drain(&mut c);
        assert_eq!(shape(&up), [('b', Initial)]);
        give(&mut s, &up, 1 << 20).unwrap();
        let down = drain(&mut s);
        // (section 5.7: no read secret for the Application level before the client's Finished)
        let flight = [('r', Handshake), ('b', Initial), ('w', Handshake), ('b', Handshake), ('w', Application)];
        assert_eq!(shape(&down), flight);
        assert!(!s.is_complete() && s.alpn().is_none());
        give(&mut c, &down[..2], 1 << 20).unwrap();
        // The client can acknowledge packets of the Handshake level before its Finished.
        assert_eq!(shape(&drain(&mut c)), [('r', Handshake), ('w', Handshake)]);
        give(&mut c, &down[2..], 1 << 20).unwrap();
        let end = drain(&mut c);
        assert_eq!(shape(&end), [('b', Handshake), ('w', Application), ('r', Application)]);
        assert!(c.is_complete());
        give(&mut s, &end, 1 << 20).unwrap();
        assert_eq!(shape(&drain(&mut s)), [('r', Application)]);
        assert!(s.is_complete());
    }

    #[test]
    fn the_hello_has_no_session_id_and_both_sides_send_their_parameters_and_no_compatibility_record() {
        let (mut c, mut s) = (client(), server());
        let (ours, theirs) = run(&mut c, &mut s, 1 << 20);
        let hellos = messages(&ours, Level::Initial);
        let hello = ClientHello::parse_message(&hellos[0]).unwrap();
        assert!(hello.legacy_session_id.is_empty());
        let extensions = hello.extensions.as_ref().unwrap();
        assert_eq!(extensions.get(types::QUIC_TRANSPORT_PARAMETERS), Some(CLIENT_PARAMS));
        let kinds = |outputs: &[Out], level| -> Vec<u8> { messages(outputs, level).iter().map(|m| m[0]).collect() };
        assert_eq!(kinds(&ours, Level::Initial), [ht::CLIENT_HELLO]);
        assert_eq!(kinds(&ours, Level::Handshake), [ht::FINISHED]);
        assert_eq!(kinds(&theirs, Level::Initial), [ht::SERVER_HELLO]);
        let flight = [ht::ENCRYPTED_EXTENSIONS, ht::CERTIFICATE, ht::CERTIFICATE_VERIFY, ht::FINISHED];
        assert_eq!(kinds(&theirs, Level::Handshake), flight);
        let flight = messages(&theirs, Level::Handshake);
        let list = server::parse_encrypted_extensions(&flight[0][4..]).unwrap();
        assert_eq!(list.get(types::QUIC_TRANSPORT_PARAMETERS), Some(SERVER_PARAMS));
    }

    #[test]
    fn a_retry_request_stays_at_the_initial_level_and_the_second_hello_has_the_parameters_too() {
        let mut config = client_config();
        config.ask_for_retry = true;
        let (mut c, mut s) = (client_with(config), server());
        let (ours, theirs) = run(&mut c, &mut s, 5);
        assert!(c.is_complete() && s.is_complete());
        let hellos = messages(&ours, Level::Initial);
        assert_eq!((hellos.len(), messages(&theirs, Level::Initial).len()), (2, 2));
        for bytes in &hellos {
            let hello = ClientHello::parse_message(bytes).unwrap();
            assert!(hello.legacy_session_id.is_empty());
            assert_eq!(hello.extensions.as_ref().unwrap().get(types::QUIC_TRANSPORT_PARAMETERS), Some(CLIENT_PARAMS));
        }
    }

    /// The packet protection of `quic` is written for one suite, so nothing else is offered or taken here.
    #[test]
    fn over_quic_only_chacha20_is_offered_and_a_client_with_aes_alone_is_refused() {
        let up = messages(&drain(&mut client()), Level::Initial);
        let offered = ClientHello::parse_message(&up[0]).unwrap();
        assert_eq!(offered.cipher_suites.iter().collect::<Vec<_>>(), [0x1303]);
        for (suites, expected) in [(vec![0x13, 1], Some(A::HandshakeFailure)), (vec![0x13, 1, 0x13, 3], None)] {
            let mut hello = hello();
            hello.suites = suites;
            let result = server().receive(Level::Initial, &hello.message());
            assert_eq!(result.is_err().then(|| alert(result)), expected);
        }
    }

    #[test]
    fn a_session_id_in_the_hello_is_a_violation_with_and_without_a_retry() {
        let mut s = server();
        assert_eq!(s.receive(Level::Initial, &hello().message()), Ok(()));
        for has_share in [true, false] {
            let mut hello = hello();
            hello.session_id = vec![1];
            if !has_share {
                hello.set(types::KEY_SHARE, vec![0, 0]);
            }
            let mut s = server();
            assert!(is_violation(s.receive(Level::Initial, &hello.message())));
            assert!(drain(&mut s).is_empty());
        }
    }

    #[test]
    fn a_hello_without_parameters_is_missing_extension() {
        let mut hello = hello();
        hello.remove(types::QUIC_TRANSPORT_PARAMETERS);
        let mut s = server();
        assert_eq!(alert(s.receive(Level::Initial, &hello.message())), A::MissingExtension);
        assert!(drain(&mut s).is_empty());
        assert_eq!(s.peer_params(), None);
    }

    #[test]
    fn a_hello_without_a_protocol_or_with_another_one_is_no_application_protocol() {
        let mut without = hello();
        without.remove(types::ALPN);
        let mut other = hello();
        other.set(types::ALPN, crate::extension::write_alpn(&[b"smtp"]).unwrap());
        for hello in [without, other] {
            let mut s = server();
            assert_eq!(alert(s.receive(Level::Initial, &hello.message())), A::NoApplicationProtocol);
            assert!(drain(&mut s).is_empty());
        }
    }

    #[test]
    fn encrypted_extensions_without_parameters_or_a_protocol_are_refused() {
        let alpn = crate::extension::write_alpn_selected(b"h2").unwrap();
        let alpn = Extension { kind: types::ALPN, data: &alpn };
        let params = Extension { kind: types::QUIC_TRANSPORT_PARAMETERS, data: SERVER_PARAMS };
        let cases: [(&[Extension<'_>], Option<A>); 3] = [
            (&[alpn], Some(A::MissingExtension)),
            (&[params], Some(A::NoApplicationProtocol)),
            (&[alpn, params], None),
        ];
        for (list, refusal) in cases {
            let (mut c, _) = after_server_hello();
            let result = c.receive(Level::Handshake, &server::write_encrypted_extensions(list).unwrap());
            match refusal {
                Some(expected) => assert_eq!(alert(result), expected),
                None => assert_eq!(result, Ok(())),
            }
        }
    }

    #[test]
    fn a_configuration_that_can_only_fail_starts_nothing() {
        let mut config = client_config();
        config.alpn.clear();
        let made = QuicHandshake::client(Arc::new(config), Box::new(Scripted::new(1)), Vec::new());
        assert!(matches!(made.err(), Some(StartError::BadConfig(_))));
        let mut config = server_harness::config();
        config.alpn.clear();
        let made = QuicHandshake::server(Arc::new(config), Box::new(Scripted::new(1)), Vec::new());
        assert!(matches!(made.err(), Some(StartError::BadConfig(_))));
        for (len, is_fine) in [(65_535, true), (65_536, false)] {
            let config = Arc::new(server_harness::config());
            assert_eq!(QuicHandshake::server(config, Box::new(Scripted::new(1)), vec![0; len]).is_ok(), is_fine);
        }
    }

    #[test]
    fn bytes_left_over_when_the_level_ends_are_a_violation() {
        // The server's first level ends with the ClientHello.
        let mut s = server();
        let mut bytes = hello().message();
        bytes.push(1);
        assert!(is_violation(s.receive(Level::Initial, &bytes)));
        assert!(messages(&drain(&mut s), Level::Initial).is_empty(), "no ServerHello");
        // The client's with the ServerHello, and its second with the server's Finished.
        let (mut c, mut s) = (client(), server());
        give(&mut s, &drain(&mut c), 1 << 20).unwrap();
        let mut bytes = messages(&drain(&mut s), Level::Initial).concat();
        bytes.push(8);
        assert!(is_violation(c.receive(Level::Initial, &bytes)));
        let (mut c, flight) = after_server_hello();
        let mut bytes = flight.concat();
        bytes.push(4);
        assert!(is_violation(c.receive(Level::Handshake, &bytes)));
        assert!(!c.is_complete());
    }

    #[test]
    fn bytes_at_a_level_that_is_finished_are_a_violation() {
        let mut s = server();
        s.receive(Level::Initial, &hello().message()).unwrap();
        assert_eq!(s.read_level(), Level::Handshake);
        assert!(is_violation(s.receive(Level::Initial, &[1])));
        for level in [Level::Initial, Level::Handshake] {
            let (mut c, mut s) = connected();
            assert_eq!((c.read_level(), s.read_level()), (Level::Application, Level::Application));
            assert!(is_violation(c.receive(level, &[1])));
            assert!(is_violation(s.receive(level, &[1])));
        }
    }

    #[test]
    fn bytes_at_a_level_that_has_not_begun_are_the_callers_mistake() {
        for level in [Level::Handshake, Level::Application] {
            assert_eq!(alert(server().receive(level, &hello().message())), A::InternalError);
        }
    }

    #[test]
    fn a_key_update_is_unexpected_message_at_either_side() {
        let update = handshake::write_message(ht::KEY_UPDATE, &[0]).unwrap();
        let (mut c, mut s) = connected();
        assert_eq!(alert(c.receive(Level::Application, &update)), A::UnexpectedMessage);
        assert_eq!(alert(s.receive(Level::Application, &update)), A::UnexpectedMessage);
        assert!(drain(&mut c).is_empty() && drain(&mut s).is_empty());
    }

    #[test]
    fn a_certificate_request_after_the_handshake_is_a_violation_for_a_client() {
        let request = handshake::write_message(ht::CERTIFICATE_REQUEST, &[0, 0, 0]).unwrap();
        let (mut c, mut s) = connected();
        assert!(is_violation(c.receive(Level::Application, &request)));
        // A client that sends one is wrong in the way of TLS, and so is a server that sends one too early.
        assert_eq!(alert(s.receive(Level::Application, &request)), A::UnexpectedMessage);
        let (mut c, _) = after_server_hello();
        assert_eq!(alert(c.receive(Level::Handshake, &request)), A::UnexpectedMessage);
    }

    /// A server that asks its client for a certificate and has sent its flight, the messages so far, and the client's
    /// handshake secret. Nothing is encrypted here, so the client is what the test sends.
    fn asked(client_auth: ClientAuth) -> (QuicHandshake, Vec<Vec<u8>>, TrafficSecret) {
        let mut config = server_harness::config();
        config.client_auth = client_auth;
        let mut server = server_with(config);
        let hello = hello().message();
        server.receive(Level::Initial, &hello).unwrap();
        let outputs = drain(&mut server);
        let secret = outputs.iter().find_map(|o| if let Out::Read(Level::Handshake, s) = o { Some(*s) } else { None });
        let mut said = vec![hello];
        said.extend(messages(&outputs, Level::Initial));
        said.extend(messages(&outputs, Level::Handshake));
        assert_eq!(said.iter().map(|m| m[0]).collect::<Vec<_>>(), [1, 2, 8, 13, 11, 15, 20]);
        (server, said, TrafficSecret::from_bytes(secret.unwrap()))
    }

    #[test]
    fn a_server_that_asks_for_a_certificate_knows_the_client_when_the_handshake_is_complete() {
        let key = crypto::p256::SigningKey::from_bytes(&[21; 32]).unwrap();
        let leaf = vec![0x30, 1, 7];
        let known = || Box::new(Known { leaf: leaf.clone(), key: key.verifying_key() });
        let none = handshake::write_message(ht::CERTIFICATE, &[0, 0, 0, 0]).unwrap();
        let entry = server::CertificateEntryOut { cert_data: &leaf, extensions: &[] };
        let certificate = server::write_certificate(&[], &[entry]).unwrap();

        // A certificate, its proof and the Finished: the client is known, and not before the last of them.
        let (mut s, mut said, secret) = asked(ClientAuth::Required(known()));
        let hash = |said: &[Vec<u8>]| crypto::sha256(&said.concat());
        said.push(certificate);
        let signature = key.sign(&server::certificate_verify_input(false, &hash(&said))).to_der();
        said.push(server::write_certificate_verify(0x0403, &signature).unwrap());
        let finished = server::write_finished(&secret.finished_key().verify_data(&hash(&said))).unwrap();
        s.receive(Level::Handshake, &said[7..].concat()).unwrap();
        assert!(!s.is_complete() && s.client_certificate().is_none());
        s.receive(Level::Handshake, &finished).unwrap();
        assert!(s.is_complete());
        assert_eq!(s.client_certificate(), Some(&leaf[..]));

        // No certificate: let in, or refused.
        let (mut s, mut said, secret) = asked(ClientAuth::Optional(known()));
        said.push(none.clone());
        let finished = server::write_finished(&secret.finished_key().verify_data(&hash(&said))).unwrap();
        s.receive(Level::Handshake, &[&none[..], &finished].concat()).unwrap();
        assert!(s.is_complete() && s.client_certificate().is_none());
        let (mut s, _, _) = asked(ClientAuth::Required(known()));
        assert_eq!(alert(s.receive(Level::Handshake, &none)), A::CertificateRequired);
        assert!(!s.is_complete());
        // The client's side has nobody to name.
        assert!(connected().0.client_certificate().is_none());
    }

    /// A NewSessionTicket with the given ticket and extension list.
    fn ticket(ticket: &[u8], extensions: &[u8]) -> Vec<u8> {
        let mut body = vec![0, 0, 14, 16, 1, 2, 3, 4, 1, 0];
        body.extend((ticket.len() as u16).to_be_bytes());
        body.extend(ticket);
        body.extend((extensions.len() as u16).to_be_bytes());
        body.extend(extensions);
        handshake::write_message(ht::NEW_SESSION_TICKET, &body).unwrap()
    }

    #[test]
    fn a_ticket_is_dropped_and_one_with_a_wrong_early_data_size_is_a_violation() {
        let early = |size: [u8; 4]| [&[0, 42, 0, 4][..], &size].concat();
        let (mut c, mut s) = connected();
        for _ in 0..100 {
            assert_eq!(c.receive(Level::Application, &ticket(b"t", &[])), Ok(()));
            assert_eq!(c.receive(Level::Application, &ticket(b"t", &early([255; 4]))), Ok(()));
        }
        assert!(drain(&mut c).is_empty());
        assert!(is_violation(c.receive(Level::Application, &ticket(b"t", &early([255, 255, 255, 254])))));
        assert_eq!(alert(s.receive(Level::Application, &ticket(b"t", &[]))), A::UnexpectedMessage);
        assert!(is_violation(connected().0.receive(Level::Application, &ticket(b"t", &early([0; 4])))));
    }

    #[test]
    fn a_ticket_that_does_not_parse_is_decode_error() {
        let whole = ticket(b"t", &[]);
        let mut longer = whole[4..].to_vec();
        longer.push(0);
        let bodies = [
            ticket(b"", &[])[4..].to_vec(),
            ticket(b"t", &[0, 42, 0, 3, 255, 255, 255])[4..].to_vec(),
            whole[4..whole.len() - 1].to_vec(),
            longer,
            Vec::new(),
        ];
        for body in bodies {
            let message = handshake::write_message(ht::NEW_SESSION_TICKET, &body).unwrap();
            assert_eq!(alert(connected().0.receive(Level::Application, &message)), A::DecodeError, "{body:?}");
        }
    }

    #[test]
    fn a_wrong_finished_is_decrypt_error_and_gives_no_application_read_secret() {
        let (mut c, mut s) = (client(), server());
        give(&mut s, &drain(&mut c), 1 << 20).unwrap();
        give(&mut c, &drain(&mut s), 1 << 20).unwrap();
        let mut finished = messages(&drain(&mut c), Level::Handshake).concat();
        *finished.last_mut().unwrap() ^= 1;
        assert_eq!(alert(s.receive(Level::Handshake, &finished)), A::DecryptError);
        assert!(!s.is_complete() && drain(&mut s).is_empty());
    }

    #[test]
    fn a_refusal_stays_and_writes_nothing() {
        let mut s = server();
        let first = s.receive(Level::Initial, &[2, 0, 0, 0]);
        assert_eq!(alert(first), A::UnexpectedMessage);
        assert_eq!(s.receive(Level::Initial, &hello().message()), first);
        assert!(drain(&mut s).is_empty());
    }

    #[test]
    fn a_message_over_the_limit_is_refused_by_its_header() {
        assert_eq!(alert(server().receive(Level::Initial, &[1, 1, 0, 1])), A::DecodeError);
        assert_eq!(server().receive(Level::Initial, &[1, 1, 0, 0]), Ok(()));
    }

    #[test]
    fn transport_parameters_over_records_are_unsupported_extension() {
        let mut hello = hello();
        let message = hello.message();
        let mut record = vec![22, 3, 1, (message.len() >> 8) as u8, message.len() as u8];
        record.extend(&message);
        let mut conn = server_harness::connection(server_harness::config());
        assert_eq!(conn.receive(&record).unwrap_err().alert.description, A::UnsupportedExtension);
        hello.remove(types::QUIC_TRANSPORT_PARAMETERS);
        let message = hello.message();
        let mut record = vec![22, 3, 1, (message.len() >> 8) as u8, message.len() as u8];
        record.extend(&message);
        let mut conn = server_harness::connection(server_harness::config());
        assert_eq!(conn.receive(&record), Ok(record.len()));
    }

    #[test]
    fn a_secret_does_not_print_itself() {
        let mut s = server();
        s.receive(Level::Initial, &hello().message()).unwrap();
        let Some(output) = s.next_output() else { panic!("a secret") };
        assert_eq!(format!("{output:?}"), "ReadSecret { level: Handshake, secret: Secret(..) }");
    }

    #[test]
    fn a_changed_byte_anywhere_never_completes_the_handshake_and_never_panics() {
        let mut rng = Rng(0x273);
        for _ in 0..400 {
            let (mut c, mut s) = (client(), server());
            let turn = rng.below(3);
            let up = drain(&mut c);
            let mut change = |outputs: &[Out]| -> Vec<Out> {
                let mut outputs = outputs.to_vec();
                let spots: Vec<usize> = (0..outputs.len()).filter(|i| matches!(outputs[*i], Out::Bytes(..))).collect();
                if let Out::Bytes(_, bytes) = &mut outputs[spots[rng.below(spots.len())]] {
                    let at = rng.below(bytes.len());
                    bytes[at] ^= 1 << rng.below(8);
                }
                outputs
            };
            let up = if turn == 0 { change(&up) } else { up };
            if give(&mut s, &up, 100).is_err() {
                continue;
            }
            let down = drain(&mut s);
            let down = if turn == 1 && !down.is_empty() { change(&down) } else { down };
            if give(&mut c, &down, 100).is_err() {
                continue;
            }
            let end = drain(&mut c);
            let has_bytes = end.iter().any(|o| matches!(o, Out::Bytes(..)));
            let end = if turn == 2 && has_bytes { change(&end) } else { end };
            let _ = give(&mut s, &end, 100);
            assert!(!s.is_complete(), "turn {turn}");
        }
    }
}
