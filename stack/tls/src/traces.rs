//! Tests that go through several modules: the traces of RFC 8448 byte for
//! byte, hellos and server messages of real programs, every cut and every
//! changed byte of each, doubled and reordered extensions, the largest
//! messages, and a seeded random test of mutated hellos.

#[cfg(test)]
mod tests {

    use crate::builder::{unhex, Hello};
    use crate::client_hello::ClientHello;
    use crate::error::{Alert, AlertDescription as A};
    use crate::extension::{self, types, Extension};
    use crate::handshake::{self, types as ht, MessageReader};
    use crate::plaintext::{self, ContentType, Protection};
    use crate::real_hellos::RECORDS;
    use crate::testing::Rng;
    use crate::rfc8448::{CERTIFICATE_VERIFY_EXAMPLE, ITEMS};
    use crate::server::{self, ServerHello, ServerKeyShare};

    /// The handshake messages of a plaintext handshake record, through the record
    /// layer and the joiner as a server would take them.
    fn messages_of_record(record: &[u8]) -> Vec<Vec<u8>> {
        let r = plaintext::split(record, Protection::None).unwrap().unwrap();
        assert_eq!(r.wire_len(), record.len());
        assert_eq!(r.header.content_type, ContentType::Handshake);
        messages_of_payload(r.fragment)
    }

    fn messages_of_payload(payload: &[u8]) -> Vec<Vec<u8>> {
        let mut reader = MessageReader::new(1 << 20);
        reader.feed(payload).unwrap();
        let mut out = Vec::new();
        while let Some(m) = reader.next_message().unwrap() {
            out.push(m.as_bytes().to_vec());
        }
        assert!(reader.at_boundary());
        out
    }

    /// Writes a message again from what its reader found, by the writers of
    /// `server`, and returns the bytes. `None` for a type that has no writer.
    fn rewrite(message: &[u8]) -> Option<Vec<u8>> {
        let (msg_type, body) = handshake::parse_header(message).unwrap();
        Some(match msg_type {
            ht::CLIENT_HELLO => ClientHello::parse_message(message).unwrap().to_message().unwrap(),
            ht::SERVER_HELLO => {
                let hello = ServerHello::parse_message(message).unwrap();
                assert_eq!(hello.selected_version, 0x0304);
                let random: [u8; 32] = hello.random.try_into().unwrap();
                if hello.is_hello_retry_request() {
                    let group = match hello.key_share {
                        Some(ServerKeyShare::Group(g)) => Some(g),
                        None => None,
                        other => panic!("{other:?}"),
                    };
                    let echo = hello.legacy_session_id_echo;
                    server::write_hello_retry_request(echo, hello.cipher_suite, group, hello.cookie)
                        .unwrap()
                } else {
                    let key_share = match hello.key_share {
                        Some(ServerKeyShare::Entry(e)) => Some(e),
                        None => None,
                        other => panic!("{other:?}"),
                    };
                    server::write_server_hello(&server::ServerHelloOut {
                        random: &random,
                        legacy_session_id_echo: hello.legacy_session_id_echo,
                        cipher_suite: hello.cipher_suite,
                        key_share,
                        pre_shared_key: hello.pre_shared_key,
                    })
                    .unwrap()
                }
            }
            ht::ENCRYPTED_EXTENSIONS => {
                let list = server::parse_encrypted_extensions(body).unwrap();
                let entries: Vec<Extension<'_>> = list.iter().collect();
                server::write_encrypted_extensions(&entries).unwrap()
            }
            ht::CERTIFICATE_REQUEST => {
                let (context, list) = server::parse_certificate_request(body).unwrap();
                let entries: Vec<Extension<'_>> = list.iter().collect();
                server::write_certificate_request(context, &entries).unwrap()
            }
            ht::CERTIFICATE => {
                let cert = server::Certificate::parse(body).unwrap();
                let lists: Vec<Vec<Extension<'_>>> = cert.entries().map(|e| e.extensions.iter().collect()).collect();
                let chain: Vec<server::CertificateEntryOut<'_>> = cert
                    .entries()
                    .zip(&lists)
                    .map(|(e, list)| server::CertificateEntryOut { cert_data: e.cert_data, extensions: list })
                    .collect();
                server::write_certificate(cert.request_context, &chain).unwrap()
            }
            ht::CERTIFICATE_VERIFY => {
                let (algorithm, signature) = server::parse_certificate_verify(body).unwrap();
                server::write_certificate_verify(algorithm, signature).unwrap()
            }
            ht::FINISHED => server::write_finished(server::parse_finished(body, 32).unwrap()).unwrap(),
            _ => return None,
        })
    }

    // ---------------------------------------------------------------------------
    // RFC 8448

    #[test]
    fn the_traces_of_rfc_8448_are_all_read_and_the_messages_are_written_back_byte_for_byte() {
        let mut seen = std::collections::BTreeMap::new();
        for item in ITEMS {
            let payload = unhex(item.payload);
            let record = unhex(item.record);
            let name = format!("section {} record {} from the {}", item.section, item.number, item.from);
            match item.kind {
                "handshake" => {
                    let messages = if record[0] == 22 {
                        // sent in the clear: the record layer finds the same fragment
                        assert_eq!(&record[5..], payload, "{name}");
                        messages_of_record(&record)
                    } else {
                        // sent protected: the record's outer header says application_data, and the
                        // payload (the plaintext of the trace) is several messages in one
                        let r = plaintext::split(&record, Protection::Protected).unwrap().unwrap();
                        assert_eq!(r.header.content_type, ContentType::ApplicationData, "{name}");
                        assert_eq!(r.wire_len(), record.len(), "{name}");
                        messages_of_payload(&payload)
                    };
                    assert_eq!(messages.concat(), payload, "{name}");
                    for m in &messages {
                        *seen.entry(m[0]).or_insert(0) += 1;
                        if let Some(again) = rewrite(m) {
                            assert_eq!(&again, m, "{name}: message type {}", m[0]);
                        }
                    }
                }
                "alert" => {
                    // the trace shows the plaintext of a protected alert: close_notify
                    assert_eq!(Alert::parse(&payload).unwrap(), Alert::close_notify(), "{name}");
                    assert_eq!(Alert::close_notify().to_bytes().to_vec(), payload);
                }
                "change_cipher_spec" => {
                    let r = plaintext::split(&record, Protection::None).unwrap().unwrap();
                    assert_eq!(r.header.content_type, ContentType::ChangeCipherSpec, "{name}");
                    assert_eq!(r.fragment, payload);
                    assert_eq!(r.fragment, [1]);
                }
                "application_data" => {
                    let r = plaintext::split(&record, Protection::Protected).unwrap().unwrap();
                    assert_eq!(r.header.content_type, ContentType::ApplicationData, "{name}");
                    assert_eq!(r.wire_len(), record.len());
                    // unprotected, the same record is refused: it is never sent in the clear
                    assert_eq!(plaintext::split(&record, Protection::None).unwrap_err().alert(), A::UnexpectedMessage);
                }
                other => panic!("kind {other}"),
            }
        }
        // what the traces held: ClientHellos, ServerHellos, and every message the server writes
        let count = |t: u8| seen.get(&t).copied().unwrap_or(0);
        assert!(count(ht::CLIENT_HELLO) >= 6, "{seen:?}");
        assert!(count(ht::SERVER_HELLO) >= 6, "{seen:?}");
        assert!(count(ht::ENCRYPTED_EXTENSIONS) >= 5, "{seen:?}");
        assert!(count(ht::CERTIFICATE_REQUEST) >= 1, "{seen:?}");
        assert!(count(ht::CERTIFICATE) >= 3, "{seen:?}");
        assert!(count(ht::CERTIFICATE_VERIFY) >= 3, "{seen:?}");
        assert!(count(ht::FINISHED) >= 10, "{seen:?}");
    }

    #[test]
    fn the_hello_retry_request_of_rfc_8448_is_one_and_the_rest_are_not() {
        let mut retries = 0;
        for item in ITEMS.iter().filter(|i| i.kind == "handshake" && i.from == "server") {
            let payload = unhex(item.payload);
            if payload[0] != ht::SERVER_HELLO {
                continue;
            }
            let hello = ServerHello::parse_message(&payload).unwrap();
            if hello.is_hello_retry_request() {
                retries += 1;
                assert_eq!(hello.key_share, Some(ServerKeyShare::Group(0x0017)), "asks for P-256");
                assert_eq!(hello.cookie.map(|c| c.len()), Some(0x72));
                assert_eq!((item.section, item.number), (5, 2));
            } else {
                assert!(hello.cookie.is_none());
            }
        }
        assert_eq!(retries, 1);
    }

    #[test]
    fn the_random_of_a_hello_retry_request_is_the_sha_256_of_its_name() {
        // RFC 9846 section 4.2.3
        assert_eq!(crypto::sha256(b"HelloRetryRequest"), server::HELLO_RETRY_REQUEST_RANDOM);
    }

    #[test]
    fn a_server_hello_with_the_random_of_a_retry_request_is_not_written() {
        let e = server::write_server_hello(&server::ServerHelloOut {
            random: &server::HELLO_RETRY_REQUEST_RANDOM,
            legacy_session_id_echo: &[],
            cipher_suite: 0x1303,
            key_share: None,
            pre_shared_key: None,
        })
        .unwrap_err();
        assert_eq!(e.alert(), A::InternalError);
    }

    #[test]
    fn the_certificate_verify_input_is_the_example_of_rfc_9846() {
        let input = server::certificate_verify_input(true, &[1; 32]);
        assert_eq!(input, unhex(CERTIFICATE_VERIFY_EXAMPLE));
        assert_eq!(input.len(), 64 + 33 + 1 + 32);
        let client = server::certificate_verify_input(false, &[1; 32]);
        assert_eq!(&client[64..64 + 33], b"TLS 1.3, client CertificateVerify");
        assert_ne!(client, input);
    }

    #[test]
    fn the_server_flight_of_rfc_8448_is_joined_from_any_split_into_records() {
        // section 3: EncryptedExtensions, Certificate, CertificateVerify and Finished in one 657-byte payload
        let item = ITEMS.iter().find(|i| i.section == 3 && i.from == "server" && i.payload.len() == 2 * 657).unwrap();
        let payload = unhex(item.payload);
        let whole = messages_of_payload(&payload);
        assert_eq!(whole.iter().map(|m| m[0]).collect::<Vec<_>>(), [8, 11, 15, 20]);
        for cut in 1..payload.len() {
            let mut r = MessageReader::new(1 << 16);
            let mut got = Vec::new();
            for part in [&payload[..cut], &payload[cut..]] {
                r.feed(part).unwrap();
                while let Some(m) = r.next_message().unwrap() {
                    got.push(m.as_bytes().to_vec());
                }
            }
            assert_eq!(got, whole, "cut at {cut}");
            assert!(r.at_boundary());
        }
        // a message that ends in the middle of a fragment is not at a boundary, for a key change
        let mut r = MessageReader::new(1 << 16);
        r.feed(&payload[..30]).unwrap();
        assert!(!r.at_boundary());
    }

    // ---------------------------------------------------------------------------
    // Real programs

    fn record_named(name: &str) -> Vec<u8> {
        unhex(RECORDS.iter().find(|r| r.0 == name).unwrap_or_else(|| panic!("no record {name}")).2)
    }

    fn hello_named(name: &str) -> Vec<u8> {
        messages_of_record(&record_named(name)).pop().unwrap()
    }

    fn real_client_hellos() -> Vec<(&'static str, Vec<u8>)> {
        RECORDS
            .iter()
            .filter(|r| r.1 == "client" && unhex(r.2)[0] == 22 && unhex(r.2)[5] == 1)
            .map(|r| (r.0, hello_named(r.0)))
            .collect()
    }

    #[test]
    fn hellos_of_openssl_and_curl_are_read_and_written_back() {
        let hellos = real_client_hellos();
        assert!(hellos.len() >= 11, "{}", hellos.len());
        for (name, message) in &hellos {
            let hello = ClientHello::parse_message(message).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(hello.offers_tls13(), "{name}");
            assert_eq!(hello.to_message().unwrap(), *message, "{name}");
            assert_eq!(hello.legacy_session_id.len(), 32, "compatibility mode: {name}");
            assert!(hello.cipher_suites.contains(0x1301) || hello.cipher_suites.contains(0x1303), "{name}");
            // the first record of a connection carries the version of TLS 1.0 (section 5.1)
            let record = record_named(name);
            if *name != "openssl-retry-5" {
                assert_eq!(&record[1..3], [3, 1], "{name}");
            }
            assert!(hello.signature_algorithms.is_some() && hello.supported_groups.is_some(), "{name}");
            assert!(hello.extensions.unwrap().iter().count() >= 8, "{name}");
        }
    }

    #[test]
    fn the_fields_of_each_real_hello_are_what_the_program_was_told() {
        let m = hello_named("openssl-sni-alpn");
        let h = ClientHello::parse_message(&m).unwrap();
        assert_eq!(h.server_name, Some("example.com"));
        let alpn: Vec<&[u8]> = h.alpn.unwrap().iter().collect();
        assert_eq!(alpn, [&b"h2"[..], &b"http/1.1"[..]]);

        let m = hello_named("openssl-default");
        let h = ClientHello::parse_message(&m).unwrap();
        assert_eq!(h.server_name, None, "an IP address is not sent as a name");
        assert!(h.alpn.is_none());
        // OpenSSL 3.5 offers the hybrid group first and plain X25519 beside it, with a share for each
        let groups: Vec<u16> = h.supported_groups.unwrap().iter().collect();
        let shares: Vec<u16> = h.key_shares.unwrap().iter().map(|e| e.group).collect();
        assert_eq!(&groups[..2], [0x11ec, 0x001d]);
        assert_eq!(shares, [0x11ec, 0x001d]);
        assert_eq!(h.key_shares.unwrap().find(0x11ec).unwrap().key_exchange.len(), 1216);
        assert_eq!(h.key_shares.unwrap().find(0x001d).unwrap().key_exchange.len(), 32);

        let m = hello_named("openssl-x25519-only");
        let h = ClientHello::parse_message(&m).unwrap();
        assert_eq!(h.supported_groups.unwrap().iter().collect::<Vec<_>>(), [0x001d]);
        assert_eq!(h.key_shares.unwrap().iter().count(), 1);

        let m = hello_named("openssl-p256-then-x25519");
        let h = ClientHello::parse_message(&m).unwrap();
        assert_eq!(h.supported_groups.unwrap().iter().collect::<Vec<_>>(), [0x0017, 0x001d]);
        assert_eq!(h.key_shares.unwrap().find(0x0017).unwrap().key_exchange.len(), 65);

        let m = hello_named("openssl-chacha-only");
        let h = ClientHello::parse_message(&m).unwrap();
        assert_eq!(h.cipher_suites.iter().collect::<Vec<_>>(), [0x1303]);

        let m = hello_named("openssl-one-sigalg");
        let h = ClientHello::parse_message(&m).unwrap();
        assert_eq!(h.signature_algorithms.unwrap().iter().collect::<Vec<_>>(), [0x0403]);

        // curl: ALPN h2 and http/1.1 by default, only http/1.1 when told
        let h_bytes = hello_named("curl-default");
        let h = ClientHello::parse_message(&h_bytes).unwrap();
        assert_eq!(h.server_name, Some("example.com"));
        assert!(h.alpn.unwrap().contains(b"h2") && h.alpn.unwrap().contains(b"http/1.1"));
        let h_bytes = hello_named("curl-http1.1");
        let h = ClientHello::parse_message(&h_bytes).unwrap();
        assert_eq!(h.alpn.unwrap().iter().collect::<Vec<_>>(), [&b"http/1.1"[..]]);
        let h_bytes = hello_named("curl-x25519");
        let h = ClientHello::parse_message(&h_bytes).unwrap();
        assert_eq!(h.supported_groups.unwrap().iter().collect::<Vec<_>>(), [0x001d]);
    }

    #[test]
    fn a_real_server_hello_and_hello_retry_request_are_read_and_written_back() {
        let ch_bytes = hello_named("openssl-session-1");
        let ch = ClientHello::parse_message(&ch_bytes).unwrap();
        let sh_message = hello_named("openssl-session-2");
        let sh = ServerHello::parse_message(&sh_message).unwrap();
        assert!(!sh.is_hello_retry_request());
        assert_eq!(sh.legacy_session_id_echo, ch.legacy_session_id);
        assert_eq!(sh.selected_version, 0x0304);
        assert!(ch.cipher_suites.contains(sh.cipher_suite));
        match sh.key_share {
            Some(ServerKeyShare::Entry(e)) => assert!(ch.key_shares.unwrap().find(e.group).is_some()),
            other => panic!("{other:?}"),
        }
        // OpenSSL sends supported_versions first; the writer's order is another, so the bytes differ
        // but what they say is the same
        let again_message = rewrite(&sh_message).unwrap();
        assert_ne!(again_message, sh_message);
        assert_eq!(again_message.len(), sh_message.len());
        let again = ServerHello::parse_message(&again_message).unwrap();
        assert_eq!((again.random, again.cipher_suite, again.key_share), (sh.random, sh.cipher_suite, sh.key_share));
        let mut a: Vec<_> = again.extensions.iter().map(|e| (e.kind, e.data)).collect();
        let mut b: Vec<_> = sh.extensions.iter().map(|e| (e.kind, e.data)).collect();
        a.sort();
        b.sort();
        assert_eq!(a, b);

        // a retry: the server only does P-256, the client offered X25519 first
        let ch1_bytes = hello_named("openssl-retry-1");
        let ch1 = ClientHello::parse_message(&ch1_bytes).unwrap();
        let hrr_message = hello_named("openssl-retry-2");
        let hrr = ServerHello::parse_message(&hrr_message).unwrap();
        assert!(hrr.is_hello_retry_request());
        assert_eq!(hrr.key_share, Some(ServerKeyShare::Group(0x0017)));
        assert_eq!(hrr.legacy_session_id_echo, ch1.legacy_session_id);
        let again_message = rewrite(&hrr_message).unwrap();
        assert_eq!(again_message.len(), hrr_message.len());
        assert_eq!(ServerHello::parse_message(&again_message).unwrap().key_share, hrr.key_share);
        // the second hello is the first with one share, for the group asked for (section 4.2.2)
        let ch2_message = hello_named("openssl-retry-5");
        let ch2 = ClientHello::parse_message(&ch2_message).unwrap();
        assert_eq!(ch2.random, ch1.random);
        assert_eq!(ch2.legacy_session_id, ch1.legacy_session_id);
        assert_eq!(ch2.key_shares.unwrap().iter().map(|e| e.group).collect::<Vec<_>>(), [0x0017]);
        assert_eq!(ch2.supported_groups, ch1.supported_groups);
        assert_eq!(ch2.to_message().unwrap(), ch2_message);
        // and the server hello that ends it
        let sh_bytes = hello_named("openssl-retry-6");
        let sh = ServerHello::parse_message(&sh_bytes).unwrap();
        assert!(!sh.is_hello_retry_request());
        assert_eq!(sh.cipher_suite, hrr.cipher_suite);
        assert_eq!(sh.selected_version, hrr.selected_version);
        match sh.key_share {
            Some(ServerKeyShare::Entry(e)) => assert_eq!((e.group, e.key_exchange.len()), (0x0017, 65)),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_compatibility_records_of_real_programs_are_dropped_records() {
        for name in ["openssl-session-3", "openssl-session-4", "openssl-retry-3", "openssl-retry-4"] {
            let record = record_named(name);
            let r = plaintext::split(&record, Protection::None).unwrap().unwrap();
            assert_eq!(r.header.content_type, ContentType::ChangeCipherSpec, "{name}");
            assert_eq!(r.fragment, [1]);
        }
    }

    // ---------------------------------------------------------------------------
    // Every cut and every changed byte

    /// Every hello message that the tests have: the traces of RFC 8448 and the
    /// recordings of real programs.
    fn all_hellos() -> Vec<(String, Vec<u8>)> {
        let mut out = Vec::new();
        for item in ITEMS.iter().filter(|i| i.kind == "handshake" && i.from == "client") {
            let payload = unhex(item.payload);
            if payload[0] == ht::CLIENT_HELLO {
                out.push((format!("rfc8448 {}.{}", item.section, item.number), payload));
            }
        }
        for (name, message) in real_client_hellos() {
            out.push((name.to_string(), message));
        }
        out
    }

    /// The property that every test of hostile input here checks: no panic, and
    /// either a refusal that names an alert, or a hello that writes back to the
    /// very bytes that were read.
    fn check_body(body: &[u8]) -> bool {
        match ClientHello::parse(body) {
            Ok(hello) => {
                assert_eq!(hello.to_body().unwrap(), body, "an accepted hello must write back to its bytes");
                true
            }
            Err(e) => {
                assert!(!e.reason().is_empty());
                assert!(!Alert::from_error(&e).is_closure());
                false
            }
        }
    }

    #[test]
    fn every_cut_of_every_hello_is_refused_or_is_a_hello_that_writes_back() {
        let hellos = all_hellos();
        assert!(hellos.len() >= 16);
        for (name, message) in &hellos {
            // the whole message with a cut: its header no longer says what is there
            for n in 0..message.len() {
                let e = ClientHello::parse_message(&message[..n]).unwrap_err();
                assert_eq!(e.alert(), A::DecodeError, "{name} cut at {n}");
            }
            // the body alone, cut: only the cut right after the compression methods is a hello
            let body = &message[4..];
            let mut accepted = 0;
            for n in 0..body.len() {
                if check_body(&body[..n]) {
                    accepted += 1;
                }
            }
            assert_eq!(accepted, 1, "{name}: one cut leaves a TLS 1.2 style hello with no extensions");
        }
    }

    #[test]
    fn every_byte_of_every_hello_changed_to_a_set_of_values_is_refused_or_written_back() {
        let mut accepted = 0usize;
        let mut refused = 0usize;
        for (_, message) in all_hellos() {
            let body = message[4..].to_vec();
            let mut changed = body.clone();
            for i in 0..body.len() {
                let original = body[i];
                let values = [
                    0u8,
                    1,
                    2,
                    0x7f,
                    0x80,
                    0xfe,
                    0xff,
                    original ^ 1,
                    original ^ 0x80,
                    original.wrapping_add(1),
                    original.wrapping_sub(1),
                ];
                for value in values {
                    changed[i] = value;
                    if check_body(&changed) {
                        accepted += 1;
                    } else {
                        refused += 1;
                    }
                }
                changed[i] = original;
            }
        }
        // a changed random or session id byte is still a hello; a changed length is almost never one
        assert!(accepted > 50_000, "{accepted}");
        assert!(refused > 5_000, "{refused}");
    }

    #[test]
    #[ignore = "takes a minute: every byte of every hello set to all 256 values"]
    fn every_byte_of_every_hello_changed_to_every_value() {
        for (_, message) in all_hellos() {
            let body = message[4..].to_vec();
            let mut changed = body.clone();
            for i in 0..body.len() {
                for value in 0..=255u8 {
                    changed[i] = value;
                    check_body(&changed);
                }
                changed[i] = body[i];
            }
        }
    }

    #[test]
    fn every_single_bit_flip_of_a_record_is_judged_without_a_panic() {
        for (_, message) in all_hellos().into_iter().take(4) {
            let record = plaintext::write_record(ContentType::Handshake, plaintext::INITIAL_VERSION, &message).unwrap();
            for i in 0..record.len() {
                for bit in 0..8 {
                    let mut changed = record.clone();
                    changed[i] ^= 1 << bit;
                    for protection in [Protection::None, Protection::Protected] {
                        if let Ok(Some(r)) = plaintext::split(&changed, protection) {
                            let mut reader = MessageReader::new(1 << 18);
                            if r.header.content_type == ContentType::Handshake && reader.feed(r.fragment).is_ok() {
                                while let Ok(Some(m)) = reader.next_message() {
                                    let _ = ClientHello::parse_message(m.as_bytes());
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // ---------------------------------------------------------------------------
    // Doubled and reordered extensions

    /// A body made from a hello's own fields with another list of extensions in
    /// their place.
    fn with_extensions(message: &[u8], list: &[(u16, Vec<u8>)]) -> Vec<u8> {
        let hello = ClientHello::parse_message(message).unwrap();
        let mut h = Hello::tls13();
        h.random = hello.random.to_vec();
        h.session_id = hello.legacy_session_id.to_vec();
        h.suites = hello.cipher_suites.as_bytes().to_vec();
        h.extensions = list.to_vec();
        h.body()
    }

    fn extension_list(message: &[u8]) -> Vec<(u16, Vec<u8>)> {
        let hello = ClientHello::parse_message(message).unwrap();
        hello.extensions.unwrap().iter().map(|e| (e.kind, e.data.to_vec())).collect()
    }

    #[test]
    fn a_real_hello_with_any_one_extension_doubled_is_refused() {
        for (name, message) in all_hellos() {
            let list = extension_list(&message);
            // rebuilt with its own extensions, it is the same hello
            assert_eq!(with_extensions(&message, &list), message[4..], "{name}");
            for i in 0..list.len() {
                for place in [list.len(), 0, i + 1] {
                    let mut doubled = list.clone();
                    doubled.insert(place, list[i].clone());
                    // (a psk that is no longer last is refused for that reason too: both are illegal_parameter)
                    let e = ClientHello::parse(&with_extensions(&message, &doubled)).unwrap_err();
                    assert_eq!(e.alert(), A::IllegalParameter, "{name}: {} doubled at {place}", list[i].0);
                }
            }
        }
    }

    #[test]
    fn a_real_hello_with_its_extensions_in_another_order_is_the_same_hello() {
        for (name, message) in all_hellos() {
            let list = extension_list(&message);
            let original = ClientHello::parse_message(&message).unwrap();
            let has_psk = original.pre_shared_key.is_some();
            let mut orders: Vec<Vec<(u16, Vec<u8>)>> = Vec::new();
            let mut reversed = list.clone();
            reversed.reverse();
            orders.push(reversed);
            for k in 1..list.len() {
                let mut rotated = list.clone();
                rotated.rotate_left(k);
                orders.push(rotated);
            }
            for order in orders {
                let body = with_extensions(&message, &order);
                let psk_last = order.last().map(|e| e.0) == Some(types::PRE_SHARED_KEY);
                if has_psk && !psk_last {
                    assert_eq!(ClientHello::parse(&body).unwrap_err().alert(), A::IllegalParameter, "{name}");
                    continue;
                }
                let moved = ClientHello::parse(&body).unwrap_or_else(|e| panic!("{name}: {e}"));
                assert_eq!(moved.to_body().unwrap(), body, "{name}");
                // the fields do not depend on the order
                assert_eq!(moved.server_name, original.server_name);
                assert_eq!(moved.supported_groups, original.supported_groups);
                assert_eq!(moved.key_shares, original.key_shares);
                assert_eq!(moved.signature_algorithms, original.signature_algorithms);
                assert_eq!(moved.alpn, original.alpn);
                assert_eq!(moved.supported_versions, original.supported_versions);
                assert_eq!(moved.cookie, original.cookie);
                assert_eq!(moved.psk_modes, original.psk_modes);
                assert_eq!(moved.pre_shared_key, original.pre_shared_key);
            }
        }
    }

    #[test]
    fn the_extensions_of_a_real_hello_left_out_one_by_one() {
        for (name, message) in all_hellos() {
            let list = extension_list(&message);
            let has_psk = list.iter().any(|e| e.0 == types::PRE_SHARED_KEY);
            for i in 0..list.len() {
                let mut fewer = list.clone();
                let (kind, _) = fewer.remove(i);
                let body = with_extensions(&message, &fewer);
                let needed = matches!(
                    kind,
                    types::SUPPORTED_GROUPS | types::SIGNATURE_ALGORITHMS | types::KEY_SHARE | types::SUPPORTED_VERSIONS
                );
                match ClientHello::parse(&body) {
                    Ok(h) => {
                        assert_eq!(h.to_body().unwrap(), body);
                        if kind == types::SUPPORTED_VERSIONS {
                            assert!(!h.offers_tls13(), "{name}");
                        }
                    }
                    Err(e) => {
                        assert!(needed || has_psk, "{name}: leaving out {kind} was refused: {e}");
                        assert!(matches!(e.alert(), A::MissingExtension | A::IllegalParameter), "{name} {kind}: {e}");
                    }
                }
            }
        }
    }

    // ---------------------------------------------------------------------------
    // The largest and the smallest

    #[test]
    fn a_hello_of_the_greatest_size_goes_through_the_records_of_a_connection() {
        // the greatest ClientHello: every field at its largest, as in `client_hello`'s own test
        let mut h = Hello::tls13();
        h.suites = vec![0x13; 65534];
        h.extensions = vec![
            (types::SUPPORTED_GROUPS, extension::write_u16_list(&[0x001d]).unwrap()),
            (types::SIGNATURE_ALGORITHMS, extension::write_u16_list(&[0x0403]).unwrap()),
            (types::SUPPORTED_VERSIONS, extension::write_supported_versions(&[0x0304]).unwrap()),
            (types::KEY_SHARE, extension::write_key_share_client(&[]).unwrap()),
        ];
        let used: usize = h.extensions.iter().map(|(_, d)| 4 + d.len()).sum();
        h.extensions.push((0x7a7a, vec![0xee; 65535 - used - 4]));
        let message = h.message();
        assert!(message.len() > 131_000);
        // in records of 2^14 bytes, with the tail in a smaller one
        let mut stream = Vec::new();
        for fragment in message.chunks(plaintext::MAX_PLAINTEXT_LEN) {
            let record = plaintext::write_record(ContentType::Handshake, plaintext::LEGACY_VERSION, fragment);
            stream.extend(record.unwrap());
        }
        let mut reader = MessageReader::new(message.len() - 4);
        let mut rest = &stream[..];
        let mut got = None;
        while let Some(r) = plaintext::split(rest, Protection::None).unwrap() {
            reader.feed(r.fragment).unwrap();
            rest = &rest[r.wire_len()..];
            if let Some(m) = reader.next_message().unwrap() {
                assert!(got.is_none());
                got = Some(m);
            }
        }
        assert!(rest.is_empty());
        let m = got.unwrap();
        assert_eq!(m.as_bytes(), message);
        let hello = ClientHello::parse_message(m.as_bytes()).unwrap();
        assert_eq!(hello.cipher_suites.len(), 32767);
        assert_eq!(hello.to_message().unwrap(), message);
        // one byte less of room in the reader refuses it at the header
        let mut small = MessageReader::new(message.len() - 5);
        assert_eq!(small.feed(&message[..plaintext::MAX_PLAINTEXT_LEN]).unwrap_err().alert(), A::DecodeError);
    }

    #[test]
    fn every_field_one_past_its_greatest_is_refused() {
        // (a field that a length field cannot say too long is not representable, only its neighbors)
        let mut h = Hello::tls13();
        h.session_id = vec![0; 33];
        assert!(ClientHello::parse(&h.body()).is_err());
        let mut h = Hello::tls13();
        h.set(types::SUPPORTED_VERSIONS, [vec![255u8], vec![3; 255]].concat());
        assert!(ClientHello::parse(&h.body()).is_err(), "255 bytes of versions: odd");
        let mut h = Hello::tls13();
        h.set(types::SUPPORTED_VERSIONS, [vec![254u8], vec![3; 254]].concat());
        let body = h.body();
        assert_eq!(ClientHello::parse(&body).unwrap().supported_versions.unwrap().len(), 127);
        let mut h = Hello::tls13();
        h.set(types::SERVER_NAME, extension::write_server_name(&"a".repeat(63)).unwrap());
        assert!(ClientHello::parse(&h.body()).is_ok());
        // a name of 64 bytes in one label
        let mut h = Hello::tls13();
        let mut bad = extension::write_server_name(&"a".repeat(63)).unwrap();
        bad.push(b'a');
        bad[1] += 1;
        bad[4] += 1;
        h.set(types::SERVER_NAME, bad);
        assert_eq!(ClientHello::parse(&h.body()).unwrap_err().alert(), A::IllegalParameter);
    }

    // ---------------------------------------------------------------------------
    // Seeded random mutation

    // The generator (xorshift64*) is `crate::testing::Rng`: the same cases for the same seed.

    fn mutate(rng: &mut Rng, bytes: &mut Vec<u8>) {
        for _ in 0..1 + rng.below(4) {
            if bytes.is_empty() {
                bytes.push(rng.next() as u8);
                continue;
            }
            let at = rng.below(bytes.len());
            match rng.below(9) {
                0 => bytes[at] = rng.next() as u8,
                1 => bytes[at] ^= 1 << rng.below(8),
                2 => bytes[at] = [0, 1, 0x7f, 0x80, 0xff][rng.below(5)],
                3 => bytes.insert(at, rng.next() as u8),
                4 => {
                    let end = (at + 1 + rng.below(8)).min(bytes.len());
                    bytes.drain(at..end);
                }
                5 => {
                    let end = (at + 1 + rng.below(40)).min(bytes.len());
                    let copy = bytes[at..end].to_vec();
                    let to = rng.below(bytes.len() + 1);
                    for (k, b) in copy.into_iter().enumerate() {
                        bytes.insert(to + k, b);
                    }
                }
                6 => {
                    let other = rng.below(bytes.len());
                    bytes.swap(at, other);
                }
                7 => bytes.truncate(at),
                _ => {
                    // a length field next to this place set to an extreme
                    let v = [0u8, 1, 0xff][rng.below(3)];
                    bytes[at] = v;
                    if at + 1 < bytes.len() {
                        bytes[at + 1] = v;
                    }
                }
            }
        }
    }

    fn run_mutations(count: usize, seed: u64) -> (usize, usize) {
        let bases: Vec<Vec<u8>> = all_hellos().into_iter().map(|(_, m)| m[4..].to_vec()).collect();
        let mut rng = Rng(seed | 1);
        let (mut accepted, mut refused) = (0, 0);
        for _ in 0..count {
            let mut body = bases[rng.below(bases.len())].clone();
            mutate(&mut rng, &mut body);
            if check_body(&body) {
                accepted += 1;
            } else {
                refused += 1;
            }
        }
        (accepted, refused)
    }

    #[test]
    fn mutated_hellos_never_panic_and_the_accepted_ones_write_back() {
        let (accepted, refused) = run_mutations(40_000, 0x5eed_0001);
        assert!(accepted > 100, "{accepted}");
        assert!(refused > 5_000, "{refused}");
    }

    #[test]
    #[ignore = "run on request: TLS_MUTATIONS=3000000 TLS_SEED=1 tls-tests --ignored millions"]
    fn millions_of_mutated_hellos_never_panic_and_the_accepted_ones_write_back() {
        let count = std::env::var("TLS_MUTATIONS").ok().and_then(|v| v.parse().ok()).unwrap_or(3_000_000);
        let seed = std::env::var("TLS_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
        let (accepted, refused) = run_mutations(count, seed);
        println!("mutations {count}, seed {seed}: {accepted} accepted and written back, {refused} refused");
    }

    #[test]
    fn the_other_readers_never_panic_on_mutated_messages() {
        // the server messages of the traces, cut and changed, through every reader of the crate
        let mut bases: Vec<Vec<u8>> = Vec::new();
        for item in ITEMS.iter().filter(|i| i.kind == "handshake" && i.from == "server" && i.record.starts_with("16")) {
            bases.extend(messages_of_payload(&unhex(item.payload)));
        }
        for item in ITEMS.iter().filter(|i| i.kind == "handshake" && i.payload.len() > 100) {
            bases.extend(messages_of_payload(&unhex(item.payload)));
        }
        bases.push(hello_named("openssl-session-2"));
        bases.push(hello_named("openssl-retry-2"));
        bases.push(vec![21, 0, 0, 2, 1, 0]);
        let mut rng = Rng(0x7e57_0002);
        let mut accepted = 0;
        for _ in 0..20_000 {
            let mut m = bases[rng.below(bases.len())].clone();
            mutate(&mut rng, &mut m);
            let body = if m.len() >= 4 { &m[4..] } else { &m[..] };
            let _ = ServerHello::parse(body);
            let _ = server::parse_finished(body, 32);
            let _ = Alert::parse(body);
            // what is accepted of these writes back to the same bytes
            if let Ok(list) = server::parse_encrypted_extensions(body) {
                let entries: Vec<Extension<'_>> = list.iter().collect();
                assert_eq!(&server::write_encrypted_extensions(&entries).unwrap()[4..], body);
                accepted += 1;
            }
            if let Ok((context, list)) = server::parse_certificate_request(body) {
                let entries: Vec<Extension<'_>> = list.iter().collect();
                assert_eq!(&server::write_certificate_request(context, &entries).unwrap()[4..], body);
                accepted += 1;
            }
            if let Ok(cert) = server::Certificate::parse(body) {
                if !cert.is_empty() {
                    let lists: Vec<Vec<Extension<'_>>> =
                        cert.entries().map(|e| e.extensions.iter().collect()).collect();
                    let chain: Vec<server::CertificateEntryOut<'_>> = cert
                        .entries()
                        .zip(&lists)
                        .map(|(e, l)| server::CertificateEntryOut { cert_data: e.cert_data, extensions: l })
                        .collect();
                    assert_eq!(&server::write_certificate(cert.request_context, &chain).unwrap()[4..], body);
                    accepted += 1;
                }
            }
            if let Ok((a, s)) = server::parse_certificate_verify(body) {
                assert_eq!(&server::write_certificate_verify(a, s).unwrap()[4..], body);
                accepted += 1;
            }
            let mut reader = MessageReader::new(1 << 12);
            if !m.is_empty() && reader.feed(&m).is_ok() {
                while let Ok(Some(_)) = reader.next_message() {}
            }
            let _ = plaintext::split(&m, Protection::None);
            let _ = plaintext::split(&m, Protection::Protected);
            let _ = extension::Extensions::parse(&m).map(|l| l.iter().count());
            let _ = extension::parse_server_name(&m);
            let _ = extension::KeyShares::parse(&m).map(|k| k.iter().count());
            let _ = extension::Protocols::parse(&m).map(|p| p.iter().count());
        }
        assert!(accepted > 0);
    }
}
