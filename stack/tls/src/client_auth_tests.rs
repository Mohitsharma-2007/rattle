//! The tests of a server that asks for the client's certificate (`client_auth.rs`, and its states in `connection.rs`),
//! with the client of `connection_tests.rs`, which here sends what a test tells it to. The verifier of these tests knows
//! one certificate and one key: chains, dates and roots are tested where they are judged, in `x509`, and all of it
//! together with `openssl s_client` in `client/src/tests/client_auth.rs`.

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use crate::AlertDescription as A;
    use crate::client::{CertError, ECDSA_SECP256R1_SHA256};
    use crate::client_auth::harness::Known;
    use crate::client_auth::{ClientAuth, ClientCertVerifier, PresentedByClient};
    use crate::connection::harness::{config, connection};
    use crate::connection::{ServerConnection, Status};
    use crate::connection_tests::tests::{Client, alert_of, feed, run};
    use crate::error::Alert;
    use crate::extension::{self, Extension, types};
    use crate::handshake::{self, types as ht};
    use crate::plaintext::ContentType;
    use crate::server::{self, CertificateEntryOut};

    /// The client's certificate, which this crate never reads, and one of whoever issued it.
    const LEAF: &[u8] = &[0x30, 3, 7, 7, 7];
    const ISSUER: &[u8] = &[0x30, 2, 8, 8];

    fn client_key() -> crypto::p256::SigningKey {
        crypto::p256::SigningKey::from_bytes(&[21; 32]).unwrap()
    }

    fn known() -> Box<dyn ClientCertVerifier> {
        Box::new(Known { leaf: LEAF.to_vec(), key: client_key().verifying_key() })
    }

    type Setting = fn(Box<dyn ClientCertVerifier>) -> ClientAuth;
    const BOTH: [(&str, Setting); 2] = [("optional", ClientAuth::Optional), ("required", ClientAuth::Required)];

    /// A server that has sent its flight, and the client that has read it and said nothing yet.
    fn waiting(client_auth: ClientAuth) -> (ServerConnection, Client) {
        let mut config = config();
        config.client_auth = client_auth;
        let mut conn = connection(config);
        let mut client = Client::new();
        client.hold = true;
        let hello = client.hello();
        feed(&mut conn, &hello, 1 << 20).unwrap();
        let flight = conn.output();
        client.process(&flight, 1 << 20);
        assert_eq!(conn.status(), Status::Handshaking);
        (conn, client)
    }

    fn certificate(chain: &[&[u8]]) -> Vec<u8> {
        if chain.is_empty() {
            // (`write_certificate` is a server's, whose list is never empty)
            return handshake::write_message(ht::CERTIFICATE, &[0, 0, 0, 0]).unwrap();
        }
        let entries: Vec<_> = chain.iter().map(|c| CertificateEntryOut { cert_data: c, extensions: &[] }).collect();
        server::write_certificate(&[], &entries).unwrap()
    }

    /// The client's CertificateVerify over what it has said and heard so far.
    fn proof(client: &Client) -> Vec<u8> {
        proof_by(&client_key(), &server::certificate_verify_input(false, &client.hash()))
    }

    fn proof_by(key: &crypto::p256::SigningKey, signed: &[u8]) -> Vec<u8> {
        server::write_certificate_verify(ECDSA_SECP256R1_SHA256, &key.sign(signed).to_der()).unwrap()
    }

    /// `waiting`, and then the first `said` of the client's three messages: its certificate, the proof.
    fn waiting_after(said: usize, client_auth: ClientAuth) -> (ServerConnection, Client) {
        let (mut conn, mut client) = waiting(client_auth);
        if said > 0 {
            let sent = client.say(&certificate(&[LEAF]));
            feed(&mut conn, &sent, 1 << 20).unwrap();
        }
        if said > 1 {
            let verify = proof(&client);
            let sent = client.say(&verify);
            feed(&mut conn, &sent, 1 << 20).unwrap();
        }
        (conn, client)
    }

    /// The alert that ends the connection when `bytes` come: ours, sent to the client, and no client is known after it.
    fn refused(conn: &mut ServerConnection, client: &mut Client, bytes: &[u8]) -> A {
        let failed = feed(conn, bytes, 1 << 20).expect_err("the server refuses it");
        assert!(!failed.from_peer);
        assert_eq!(alert_of(conn), failed);
        assert_eq!(conn.client_certificate(), None);
        assert!(conn.read(1 << 20).is_empty(), "data of a client that was refused");
        assert!(conn.write(b"data for it").is_err());
        // The client has not switched its read keys (that comes with its Finished): then it cannot read the alert.
        if client.done {
            let out = conn.output();
            client.process(&out, 1 << 20);
            assert_eq!(client.alerts, [failed.alert]);
        }
        failed.alert.description
    }

    // ----- the clients that are let in -----

    #[test]
    fn a_client_with_a_good_certificate_is_known_once_its_finished_has_been_checked() {
        for (name, setting) in BOTH {
            for chunk in [1, 100, 1 << 20] {
                let (mut conn, mut client) = waiting(setting(known()));
                assert_eq!(client.types, [2, 8, 13, 11, 15, 20], "the request follows EncryptedExtensions");
                let sent = client.say(&certificate(&[LEAF, ISSUER]));
                feed(&mut conn, &sent, chunk).unwrap();
                assert_eq!((conn.write(b"early").unwrap(), conn.client_certificate()), (0, None));
                let verify = proof(&client);
                let sent = client.say(&verify);
                feed(&mut conn, &sent, chunk).unwrap();
                assert_eq!((conn.write(b"early").unwrap(), conn.client_certificate()), (0, None));
                assert_eq!(conn.status(), Status::Handshaking);
                let sent = client.finish();
                feed(&mut conn, &sent, chunk).unwrap();
                assert!(matches!(conn.status(), Status::Connected { .. }), "{name} {chunk}");
                assert_eq!(conn.client_certificate(), Some(LEAF), "{name} {chunk}");
                // Data both ways, under the application keys that the client's messages do not change.
                let sent = client.protected(ContentType::ApplicationData, b"up");
                feed(&mut conn, &sent, chunk).unwrap();
                assert_eq!(conn.read(10), b"up");
                conn.write(b"down").unwrap();
                let out = conn.output();
                client.process(&out, chunk);
                assert_eq!(client.data, b"down");
                // It stays known until the end.
                conn.close();
                assert_eq!((conn.status(), conn.client_certificate()), (Status::Closing, Some(LEAF)));
            }
        }
    }

    #[test]
    fn the_three_messages_may_come_in_one_record_and_after_a_retry() {
        let mut config = config();
        config.client_auth = ClientAuth::Required(known());
        let mut conn = connection(config);
        let mut client = Client::new();
        client.hold = true;
        let hello = client.hello_for_retry(&[0xaa; 32]);
        feed(&mut conn, &hello, 1 << 20).unwrap();
        run(&mut conn, &mut client, 1 << 20);
        assert_eq!(client.types, [2, 2, 8, 13, 11, 15, 20]);
        let (cert, before) = (certificate(&[LEAF]), client.hash());
        client.say(&cert);
        assert_ne!(client.hash(), before);
        let verify = proof(&client);
        client.say(&verify);
        let finished = client.client_hs.as_ref().unwrap().finished_key().verify_data(&client.hash());
        let finished = server::write_finished(&finished).unwrap();
        // (`say` has used two sequence numbers: a sealer that starts again makes the one record)
        let mut sealer = crate::record::Sealer::new(client.client_hs.as_ref().unwrap());
        let sent = sealer.seal(ContentType::Handshake, &[cert, verify, finished].concat(), 0).unwrap();
        feed(&mut conn, &sent, 1 << 20).unwrap();
        assert_eq!(conn.client_certificate(), Some(LEAF));
    }

    #[test]
    fn a_client_without_a_certificate_is_let_in_or_refused_as_the_server_was_told() {
        let (mut conn, mut client) = waiting(ClientAuth::Optional(known()));
        let mut sent = client.say(&certificate(&[]));
        sent.extend(client.finish());
        feed(&mut conn, &sent, 1 << 20).unwrap();
        assert!(matches!(conn.status(), Status::Connected { .. }));
        assert_eq!(conn.client_certificate(), None, "nobody knows who this is");

        let (mut conn, mut client) = waiting(ClientAuth::Required(known()));
        let mut sent = client.say(&certificate(&[]));
        sent.extend(client.finish());
        sent.extend(client.protected(ContentType::ApplicationData, b"let me in"));
        assert_eq!(refused(&mut conn, &mut client, &sent), A::CertificateRequired);
    }

    #[test]
    fn a_server_that_was_not_told_to_ask_does_not_and_takes_no_certificate() {
        assert!(matches!(config().client_auth, ClientAuth::Off));
        let (mut conn, mut client) = waiting(ClientAuth::Off);
        assert_eq!((&client.types[..], &client.request), (&[2, 8, 11, 15, 20][..], &None));
        let sent = client.say(&certificate(&[LEAF]));
        assert_eq!(refused(&mut conn, &mut client, &sent), A::UnexpectedMessage);
        let (mut conn, mut client) = waiting(ClientAuth::Off);
        let sent = client.finish();
        feed(&mut conn, &sent, 1 << 20).unwrap();
        assert!(matches!(conn.status(), Status::Connected { .. }));
        assert_eq!(conn.client_certificate(), None);
    }

    // ----- the request, and what the verifier is given -----

    /// Says `verdict`, whatever it is given, and keeps that.
    struct Scripted {
        verdict: Result<(), CertError>,
        schemes: Vec<u16>,
        for_certificates: Vec<u16>,
        seen: Arc<Mutex<Vec<Seen>>>,
    }

    #[derive(Debug, PartialEq)]
    struct Seen {
        chain: Vec<Vec<u8>>,
        scheme: u16,
        signature: Vec<u8>,
        signed: Vec<u8>,
    }

    impl ClientCertVerifier for Scripted {
        fn schemes(&self) -> &[u16] {
            &self.schemes
        }
        fn certificate_schemes(&self) -> &[u16] {
            &self.for_certificates
        }
        fn verify(&self, p: &PresentedByClient<'_>) -> Result<(), CertError> {
            let chain = p.chain.iter().map(|c| c.to_vec()).collect();
            let (scheme, signature, signed) = (p.scheme, p.signature.to_vec(), p.signed.to_vec());
            self.seen.lock().unwrap().push(Seen { chain, scheme, signature, signed });
            self.verdict
        }
    }

    fn scripted(verdict: Result<(), CertError>) -> (Box<dyn ClientCertVerifier>, Arc<Mutex<Vec<Seen>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (schemes, for_certificates) = (vec![0x0403, 0x0804], vec![0x0403, 0x0401]);
        (Box::new(Scripted { verdict, schemes, for_certificates, seen: Arc::clone(&seen) }), seen)
    }

    #[test]
    fn the_request_has_no_context_and_the_schemes_of_the_verifier() {
        let extensions = |client: &Client| -> Vec<(u16, Vec<u8>)> {
            let (context, list) = server::parse_certificate_request(client.request.as_ref().unwrap()).unwrap();
            assert!(context.is_empty());
            list.iter().map(|e| (e.kind, e.data.to_vec())).collect()
        };
        let (_, client) = waiting(ClientAuth::Optional(scripted(Ok(())).0));
        let list = |schemes: &[u16]| extension::write_u16_list(schemes).unwrap();
        let both = [
            (types::SIGNATURE_ALGORITHMS, list(&[0x0403, 0x0804])),
            (types::SIGNATURE_ALGORITHMS_CERT, list(&[0x0403, 0x0401])),
        ];
        assert_eq!(extensions(&client), both);
        // A verifier that does not name any for certificates: one list.
        let (_, client) = waiting(ClientAuth::Optional(known()));
        assert_eq!(extensions(&client), [(types::SIGNATURE_ALGORITHMS, list(&[0x0403]))]);
    }

    #[test]
    fn a_verifier_without_a_scheme_fails_the_handshake_before_the_flight() {
        let mut config = config();
        let (schemes, seen) = (Vec::new(), Arc::default());
        config.client_auth =
            ClientAuth::Optional(Box::new(Scripted { verdict: Ok(()), schemes, for_certificates: vec![0x0403], seen }));
        let mut conn = connection(config);
        let hello = Client::new().hello();
        assert_eq!(feed(&mut conn, &hello, 1 << 20).unwrap_err().alert, Alert::fatal(A::InternalError));
        assert_eq!(conn.output(), [21, 3, 3, 0, 2, 2, 80]);
    }

    #[test]
    fn the_verifier_gets_the_chain_and_the_proof_as_they_came_and_its_refusal_is_the_alert() {
        let refusals = [
            (CertError::Bad, A::BadCertificate),
            (CertError::Unsupported, A::UnsupportedCertificate),
            (CertError::Expired, A::CertificateExpired),
            (CertError::UnknownIssuer, A::UnknownCa),
            (CertError::BadSignature, A::DecryptError),
            (CertError::Unknown, A::CertificateUnknown),
        ];
        for (name, setting) in BOTH {
            for (why, alert) in refusals {
                let (verifier, seen) = scripted(Err(why));
                let (mut conn, mut client) = waiting(setting(verifier));
                let mut sent = client.say(&certificate(&[LEAF, ISSUER]));
                feed(&mut conn, &sent, 1 << 20).unwrap();
                assert!(seen.lock().unwrap().is_empty(), "nothing to judge before the proof");
                let signed = server::certificate_verify_input(false, &client.hash());
                sent = client.say(&server::write_certificate_verify(0x0804, b"a signature").unwrap());
                sent.extend(client.finish());
                assert_eq!(refused(&mut conn, &mut client, &sent), alert, "{name}");
                let (chain, signature) = (vec![LEAF.to_vec(), ISSUER.to_vec()], b"a signature".to_vec());
                assert_eq!(*seen.lock().unwrap(), [Seen { chain, scheme: 0x0804, signature, signed }]);
            }
        }
    }

    // ----- a proof that proves nothing -----

    #[test]
    fn a_signature_by_another_key_or_over_other_bytes_is_decrypt_error() {
        type Proof = fn(&Client, [u8; 32]) -> Vec<u8>;
        let wrong: [(&str, Proof); 5] = [
            ("another key", |client, _| {
                let other = crypto::p256::SigningKey::from_bytes(&[22; 32]).unwrap();
                proof_by(&other, &server::certificate_verify_input(false, &client.hash()))
            }),
            ("the context string of a server", |client, _| {
                proof_by(&client_key(), &server::certificate_verify_input(true, &client.hash()))
            }),
            ("the transcript without the certificate", |_, before| {
                proof_by(&client_key(), &server::certificate_verify_input(false, &before))
            }),
            ("a changed byte", |client, _| {
                let mut verify = proof(client);
                *verify.last_mut().unwrap() ^= 1;
                verify
            }),
            ("no signature", |_, _| server::write_certificate_verify(ECDSA_SECP256R1_SHA256, &[]).unwrap()),
        ];
        for (_, setting) in BOTH {
            for (what, wrong) in wrong {
                let (mut conn, mut client) = waiting(setting(known()));
                let before = client.hash();
                let mut sent = client.say(&certificate(&[LEAF]));
                let verify = wrong(&client, before);
                sent.extend(client.say(&verify));
                // (no Finished: its refusal has the same alert)
                assert_eq!(refused(&mut conn, &mut client, &sent), A::DecryptError, "{what}");
            }
        }
    }

    #[test]
    fn after_a_retry_a_proof_over_the_transcript_without_the_certificate_is_refused() {
        let mut config = config();
        config.client_auth = ClientAuth::Required(known());
        let mut conn = connection(config);
        let mut client = Client::new();
        client.hold = true;
        let hello = client.hello_for_retry(&[0xaa; 32]);
        feed(&mut conn, &hello, 1 << 20).unwrap();
        run(&mut conn, &mut client, 1 << 20);
        assert_eq!(client.types, [2, 2, 8, 13, 11, 15, 20]);
        let before = client.hash();
        let mut sent = client.say(&certificate(&[LEAF]));
        sent.extend(client.say(&proof_by(&client_key(), &server::certificate_verify_input(false, &before))));
        // (no Finished: its refusal has the same alert)
        assert_eq!(refused(&mut conn, &mut client, &sent), A::DecryptError);
    }

    #[test]
    fn a_scheme_that_was_not_asked_for_is_illegal_parameter_and_is_not_judged() {
        // Ed25519, SHA-1, and one that the list for certificates has and the other does not.
        for scheme in [0x0807, 0x0203, 0x0401] {
            let (verifier, seen) = scripted(Ok(()));
            let (mut conn, mut client) = waiting(ClientAuth::Required(verifier));
            let mut sent = client.say(&certificate(&[LEAF]));
            sent.extend(client.say(&server::write_certificate_verify(scheme, b"a signature").unwrap()));
            sent.extend(client.finish());
            assert_eq!(refused(&mut conn, &mut client, &sent), A::IllegalParameter, "{scheme:#06x}");
            assert!(seen.lock().unwrap().is_empty());
        }
    }

    #[test]
    fn a_finished_that_leaves_out_the_clients_messages_is_decrypt_error() {
        for chain in [&[][..], &[LEAF]] {
            let (mut conn, mut client) = waiting(ClientAuth::Optional(known()));
            // What the Finished of a client that was not asked would be.
            let stale = client.client_hs.as_ref().unwrap().finished_key().verify_data(&client.hash());
            let mut sent = client.say(&certificate(chain));
            if !chain.is_empty() {
                let verify = proof(&client);
                sent.extend(client.say(&verify));
            }
            // (first, so that a refused proof, whose alert is the same, is not taken for a refused Finished)
            feed(&mut conn, &sent, 1 << 20).unwrap();
            let sent = client.say(&server::write_finished(&stale).unwrap());
            assert_eq!(refused(&mut conn, &mut client, &sent), A::DecryptError, "{}", chain.len());
        }
    }

    // ----- the order of the messages -----

    #[test]
    fn a_message_that_is_skipped_doubled_or_out_of_place_is_unexpected_message() {
        // 'c' a certificate, 'e' an empty Certificate, 'v' its proof, 'f' the Finished over all of that, 'k' a KeyUpdate,
        // 'h' a ClientHello. The last one of each is the one that is refused.
        let orders = ["f", "v", "cf", "cc", "ce", "ev", "ee", "ec", "cvv", "cvc", "cve", "k", "ck", "cvk", "h", "ch", "cvh"];
        for (name, setting) in BOTH {
            for order in orders {
                if name == "required" && order.starts_with('e') {
                    continue; // (refused at the first message)
                }
                let (mut conn, mut client) = waiting(setting(known()));
                for (i, message) in order.chars().enumerate() {
                    let sent = match message {
                        'c' => client.say(&certificate(&[LEAF])),
                        'e' => client.say(&certificate(&[])),
                        'v' => {
                            let verify = proof(&client);
                            client.say(&verify)
                        }
                        'k' => client.say(&handshake::write_message(ht::KEY_UPDATE, &[0]).unwrap()),
                        'h' => client.say(&crate::builder::Hello::tls13().message()),
                        _ => client.finish(),
                    };
                    if i + 1 < order.len() {
                        feed(&mut conn, &sent, 1 << 20).unwrap();
                        assert_eq!(conn.status(), Status::Handshaking, "{name} {order}");
                    } else {
                        let alert = refused(&mut conn, &mut client, &sent);
                        assert_eq!(alert, A::UnexpectedMessage, "{name} {order}");
                    }
                }
            }
        }
    }

    #[test]
    fn application_data_before_the_finished_is_refused_in_each_state_of_a_client_that_was_asked() {
        for (_, setting) in BOTH {
            for said in 0..3 {
                let (mut conn, mut client) = waiting_after(said, setting(known()));
                let sent = client.protected(ContentType::ApplicationData, b"early");
                assert_eq!(refused(&mut conn, &mut client, &sent), A::UnexpectedMessage, "after {said}");
            }
        }
    }

    /// That `conn` has let nobody in, and has nothing for or from the client.
    fn nobody_is_in(conn: &mut ServerConnection, what: &str) {
        assert_eq!(conn.client_certificate(), None, "{what}");
        assert!(!matches!(conn.status(), Status::Connected { .. }), "{what}");
        assert_eq!(conn.write(b"secret").unwrap_or(0), 0, "{what}");
        assert!(conn.read(1 << 20).is_empty(), "{what}");
    }

    #[test]
    fn a_client_that_says_goodbye_in_the_handshake_is_never_known() {
        for (name, setting) in BOTH {
            for said in 0..3 {
                let what = format!("{name}, after {said}");
                let (mut conn, mut client) = waiting_after(said, setting(known()));
                let bye = client.protected(ContentType::Alert, &[1, 0]);
                feed(&mut conn, &bye, 1 << 20).unwrap();
                assert_eq!(conn.status(), Status::Closing, "{what}");
                nobody_is_in(&mut conn, &what);
                // What comes after the goodbye changes nothing, a good rest of the handshake included.
                let mut rest = Vec::new();
                if said < 1 {
                    rest.extend(client.say(&certificate(&[LEAF])));
                }
                if said < 2 {
                    let verify = proof(&client);
                    rest.extend(client.say(&verify));
                }
                rest.extend(client.finish());
                rest.extend(client.protected(ContentType::ApplicationData, b"let me in"));
                feed(&mut conn, &rest, 1 << 20).unwrap();
                nobody_is_in(&mut conn, &what);
            }
        }
    }

    #[test]
    fn the_end_of_input_in_the_handshake_lets_nobody_in() {
        for (name, setting) in BOTH {
            for said in 0..3 {
                let (mut conn, _) = waiting_after(said, setting(known()));
                assert!(conn.end_of_input().is_err());
                nobody_is_in(&mut conn, &format!("{name}, after {said}"));
            }
        }
    }

    #[test]
    fn nobody_becomes_another_client_after_the_handshake() {
        // One that was let in without a certificate cannot show one later.
        let (mut conn, mut client) = waiting(ClientAuth::Optional(known()));
        let mut sent = client.say(&certificate(&[]));
        sent.extend(client.finish());
        feed(&mut conn, &sent, 1 << 20).unwrap();
        let late = client.protected(ContentType::Handshake, &certificate(&[LEAF]));
        assert_eq!(refused(&mut conn, &mut client, &late), A::UnexpectedMessage);
        // One that is known cannot show another certificate or none, or send its proof or Finished again.
        for (name, setting) in BOTH {
            for again in ["another", "none", "proof", "Finished"] {
                let (mut conn, mut client) = waiting_after(2, setting(known()));
                let finished = client.client_hs.as_ref().unwrap().finished_key().verify_data(&client.hash());
                let sent = client.finish();
                feed(&mut conn, &sent, 1 << 20).unwrap();
                assert_eq!(conn.client_certificate(), Some(LEAF));
                let message = match again {
                    "another" => certificate(&[ISSUER]),
                    "none" => certificate(&[]),
                    "proof" => proof(&client),
                    _ => server::write_finished(&finished).unwrap(),
                };
                let late = client.protected(ContentType::Handshake, &message);
                let failed = feed(&mut conn, &late, 1 << 20).expect_err("the server refuses it");
                assert_eq!(failed.alert.description, A::UnexpectedMessage, "{name} {again}");
                assert!(conn.write(b"more").is_err(), "{name} {again}");
            }
        }
    }

    // ----- a Certificate that is not right -----

    #[test]
    fn a_certificate_with_a_context_an_extension_or_a_wrong_length_is_refused_with_its_alert() {
        let ocsp = [Extension { kind: 5, data: &[1] }];
        let with_status = CertificateEntryOut { cert_data: ISSUER, extensions: &ocsp };
        let plain = CertificateEntryOut { cert_data: LEAF, extensions: &[] };
        let good = certificate(&[LEAF]);
        let mut cases = vec![
            (server::write_certificate(&[1], &[plain]).unwrap(), A::IllegalParameter),
            (handshake::write_message(ht::CERTIFICATE, &[1, 1, 0, 0, 0]).unwrap(), A::IllegalParameter),
            (server::write_certificate(&[], &[plain, with_status]).unwrap(), A::UnsupportedExtension),
            (server::write_certificate(&[], &[with_status, plain]).unwrap(), A::UnsupportedExtension),
            (server::write_certificate(&[], &[with_status]).unwrap(), A::UnsupportedExtension),
            // An entry with no bytes, and a byte after the list.
            (handshake::write_message(ht::CERTIFICATE, &[0, 0, 0, 5, 0, 0, 0, 0, 0]).unwrap(), A::DecodeError),
            (handshake::write_message(ht::CERTIFICATE, &[&good[4..], &[0]].concat()).unwrap(), A::DecodeError),
        ];
        for cut in 0..good.len() - 4 {
            cases.push((handshake::write_message(ht::CERTIFICATE, &good[4..4 + cut]).unwrap(), A::DecodeError));
        }
        for (_, setting) in BOTH {
            for (message, alert) in &cases {
                let (mut conn, mut client) = waiting(setting(known()));
                let sent = client.say(message);
                assert_eq!(refused(&mut conn, &mut client, &sent), *alert, "{message:?}");
            }
        }
    }

    #[test]
    fn a_certificate_verify_that_is_cut_or_too_long_is_decode_error() {
        let (_, client) = waiting(ClientAuth::Off);
        let good = proof(&client)[4..].to_vec();
        let bodies = (0..good.len()).map(|cut| good[..cut].to_vec()).chain([[&good[..], &[0]].concat()]);
        for body in bodies {
            let (mut conn, mut client) = waiting(ClientAuth::Required(known()));
            let mut sent = client.say(&certificate(&[LEAF]));
            sent.extend(client.say(&handshake::write_message(ht::CERTIFICATE_VERIFY, &body).unwrap()));
            assert_eq!(refused(&mut conn, &mut client, &sent), A::DecodeError, "{} bytes", body.len());
        }
    }

    #[test]
    fn a_chain_longer_than_the_limit_is_refused_at_its_header() {
        let mut config = config();
        config.limits.max_message = 1000;
        config.client_auth = ClientAuth::Required(known());
        let mut conn = connection(config);
        let mut client = Client::new();
        client.hold = true;
        let hello = client.hello();
        feed(&mut conn, &hello, 1 << 20).unwrap();
        let flight = conn.output();
        client.process(&flight, 1 << 20);
        // The header alone: 1001 bytes would follow.
        let sent = client.protected(ContentType::Handshake, &[ht::CERTIFICATE, 0, 3, 0xe9]);
        assert_eq!(refused(&mut conn, &mut client, &sent), A::DecodeError);
    }
}
