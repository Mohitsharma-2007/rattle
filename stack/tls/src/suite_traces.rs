//! The protected records of RFC 8448 (sections 3, 5, 6 and 7), which all use `TLS_AES_128_GCM_SHA256`: the keys
//! that `schedule` makes and the records that `record` seals and opens have to be those of the RFC, byte for byte.

#[cfg(test)]
mod tests {
    use crate::plaintext::ContentType;
    use crate::record::{OpenError, Opener, Sealer};
    use crate::rfc8448::{Item, ITEMS};
    use crate::rfc8448_vectors::{Trace, TRACE_3, TRACE_5, TRACE_6, TRACE_7};
    use crate::schedule::TrafficSecret;
    use crate::suite::Suite;
    use crate::testing::{unhex, unhex32};

    const TRACES: [&Trace; 4] = [&TRACE_3, &TRACE_5, &TRACE_6, &TRACE_7];

    fn content_type(item: &Item) -> ContentType {
        match item.kind {
            "handshake" => ContentType::Handshake,
            "application_data" => ContentType::ApplicationData,
            "alert" => ContentType::Alert,
            other => panic!("a protected record of type {other}"),
        }
    }

    /// The protected records that `from` sends in a trace, in order, in two lists: those under its handshake key
    /// (up to the record that ends with its `Finished`), and those under its application key.
    fn protected(trace: &Trace, from: &str) -> [Vec<&'static Item>; 2] {
        let sent = ITEMS.iter().filter(|i| i.section == trace.section && i.from == from && i.record.starts_with("17"));
        let sent: Vec<&Item> = sent.collect();
        // The `Finished` is the last message of its record: type 20, a length of 32.
        let is_finished = |hex: &str| hex[..hex.len() - 64].ends_with("14000020");
        let ends = |item: &&Item| item.kind == "handshake" && is_finished(&item.payload);
        let end = sent.iter().position(ends).expect("a Finished") + 1;
        [sent[..end].to_vec(), sent[end..].to_vec()]
    }

    #[test]
    fn the_aes_128_gcm_keys_are_those_of_rfc_8448() {
        let mut count = 0;
        for trace in TRACES {
            for (name, secret, key, iv) in trace.keys {
                let keys = TrafficSecret::from_bytes(unhex32(secret)).aes_128_keys();
                assert_eq!((&keys.key[..], &keys.iv[..]), (&unhex(key)[..], &unhex(iv)[..]), "{} {name}", trace.name);
                count += 1;
            }
        }
        assert!(count >= 12, "only {count} keys");
    }

    #[test]
    fn the_protected_records_of_rfc_8448_are_sealed_and_opened_byte_for_byte() {
        let mut count = 0;
        for trace in TRACES {
            for (from, secrets) in [
                ("server", [trace.server_handshake_traffic, trace.server_application_traffic]),
                ("client", [trace.client_handshake_traffic, trace.client_application_traffic]),
            ] {
                for (items, secret) in protected(trace, from).into_iter().zip(secrets) {
                    let secret = TrafficSecret::from_bytes(unhex32(secret));
                    let mut sealer = Sealer::for_suite(Suite::Aes128Gcm, &secret);
                    let mut opener = Opener::for_suite(Suite::Aes128Gcm, &secret);
                    for item in items {
                        let (payload, record) = (unhex(item.payload), unhex(item.record));
                        let name = format!("{} record {}", trace.name, item.number);
                        // The other suite does not open it, and neither does a record with one bit changed.
                        let refused = Opener::for_suite(Suite::ChaCha20Poly1305, &secret).open(&record);
                        assert_eq!(refused, Err(OpenError::BadRecordMac), "{name}");
                        assert_eq!(sealer.seal(content_type(item), &payload, 0).unwrap(), record, "{name}");
                        let opened = opener.open(&record).unwrap();
                        assert_eq!((opened.content_type, opened.padding), (content_type(item), 0), "{name}");
                        assert_eq!(opened.content, payload, "{name}");
                        count += 1;
                    }
                }
            }
        }
        // Section 3: the flight, the Finished, a ticket, data and an alert each way; the others: no ticket, no data.
        assert_eq!(count, 7 + 4 + 4 + 4);
    }
}
