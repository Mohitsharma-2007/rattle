use super::{protected, unhex};
use crate::quic::error::ErrorCode;
use crate::quic::header::{self, Kind, Packet};
use crate::quic::token::{self, LATER_LIFE, MAX_USED, RANDOM_LEN, RETRY_LIFE, Tokens, Verdict};
use crate::rfc9001_vectors::CLIENT_PACKET;
use std::net::SocketAddr;

const NOW: u64 = 1_000_000;

fn at(address: &str) -> SocketAddr {
    address.parse().unwrap()
}

fn tokens() -> Tokens {
    Tokens::new([7; 32])
}

fn random(number: u32) -> [u8; RANDOM_LEN] {
    let mut out = [0; RANDOM_LEN];
    out[..4].copy_from_slice(&number.to_be_bytes());
    out
}

fn retried(is_validated: bool) -> Verdict {
    Verdict::Retried { original: b"original".to_vec(), is_validated }
}

#[test]
fn a_retry_token_is_good_for_one_address_port_and_id() {
    let client = at("192.0.2.1:4000");
    let token = tokens().for_retry(client, b"original", b"new-id", random(1), NOW).unwrap();
    let check = |from: &str, id: &[u8]| tokens().check(&token, at(from), id, NOW);
    assert_eq!(check("192.0.2.1:4000", b"new-id"), retried(true));
    // The same address, as a socket for both versions of IP writes it.
    assert_eq!(check("[::ffff:192.0.2.1]:4000", b"new-id"), retried(true));
    for (from, id) in [
        ("192.0.2.2:4000", &b"new-id"[..]),
        ("192.0.2.1:4001", b"new-id"),
        ("[2001:db8::1]:4000", b"new-id"),
        ("192.0.2.1:4000", b"original"),
        ("192.0.2.1:4000", b""),
    ] {
        assert_eq!(check(from, id), Verdict::Refused, "{from}");
    }
}

#[test]
fn a_later_token_is_good_for_one_address_and_any_port() {
    let token = tokens().for_later(at("[2001:db8::1]:4000"), random(1), NOW).unwrap();
    let check = |from: &str| tokens().check(&token, at(from), b"any", NOW);
    assert_eq!(check("[2001:db8::1]:4000"), Verdict::Validated);
    assert_eq!(check("[2001:db8::1]:9"), Verdict::Validated);
    assert_eq!(check("[2001:db8::2]:4000"), Verdict::Unknown);
    assert_eq!(check("192.0.2.1:4000"), Verdict::Unknown);
}

#[test]
fn a_token_ends() {
    let client = at("192.0.2.1:4000");
    let retry = tokens().for_retry(client, b"original", b"id", random(1), NOW).unwrap();
    let later = tokens().for_later(client, random(2), NOW).unwrap();
    let check = |token: &[u8], now| tokens().check(token, client, b"id", now);
    assert_eq!(check(&retry, NOW + RETRY_LIFE - 1), retried(true));
    assert_eq!(check(&retry, NOW + RETRY_LIFE), Verdict::Refused);
    assert_eq!(check(&later, NOW + LATER_LIFE - 1), Verdict::Validated);
    assert_eq!(check(&later, NOW + LATER_LIFE), Verdict::Unknown);
    // No token comes from the future.
    assert_eq!(check(&retry, NOW - 1), Verdict::Refused);
    assert_eq!(check(&later, NOW - 1), Verdict::Unknown);
}

#[test]
fn a_changed_token_is_not_good() {
    let client = at("192.0.2.1:4000");
    let retry = tokens().for_retry(client, b"original", b"id", random(1), NOW).unwrap();
    let later = tokens().for_later(client, random(2), NOW).unwrap();
    for (token, bad) in [(&retry, Verdict::Refused), (&later, Verdict::Unknown)] {
        for i in 1..token.len() {
            let mut other = token.clone();
            other[i] ^= 1;
            assert_eq!(tokens().check(&other, client, b"id", NOW), bad, "byte {i}");
            assert_eq!(tokens().check(&token[..i], client, b"id", NOW), bad, "{i} bytes");
        }
        assert_eq!(Tokens::new([8; 32]).check(token, client, b"id", NOW), bad);
    }
    // One kind doesn't pass for the other, nor for a kind that there isn't.
    let with = |kind, token: &[u8]| [&[kind], &token[1..]].concat();
    assert_eq!(tokens().check(&with(2, &retry), client, b"id", NOW), Verdict::Unknown);
    assert_eq!(tokens().check(&with(1, &later), client, b"id", NOW), Verdict::Refused);
    assert_eq!(tokens().check(&with(3, &later), client, b"id", NOW), Verdict::Unknown);
    assert_eq!(tokens().check(b"", client, b"id", NOW), Verdict::Unknown);
}

#[test]
fn a_token_says_nothing_to_who_reads_it() {
    let client = at("192.0.2.1:4000");
    let token = |number, now| tokens().for_retry(client, b"original", b"id", random(number), now).unwrap();
    let (a, b) = (token(1, NOW), token(2, NOW));
    assert!(!a.windows(8).any(|it| it == b"original"));
    assert!(!a.windows(4).any(|it| it == [192, 0, 2, 1]));
    // Each has a key of its own: the sealed bytes of the same content differ everywhere.
    let sealed = 1 + RANDOM_LEN;
    let same = a[sealed..].iter().zip(&b[sealed..]).filter(|it| it.0 == it.1).count();
    assert!(same < 5, "{same}");
}

#[test]
fn a_token_validates_once() {
    let client = at("192.0.2.1:4000");
    let mut tokens = tokens();
    let retry = tokens.for_retry(client, b"original", b"id", random(1), NOW).unwrap();
    let later = tokens.for_later(client, random(2), NOW).unwrap();
    assert_eq!(tokens.check(&later, client, b"id", NOW), Verdict::Validated);
    assert_eq!(tokens.check(&later, client, b"id", NOW + 1), Verdict::Unknown);
    assert_eq!(tokens.check(&retry, client, b"id", NOW), retried(true));
    assert_eq!(tokens.check(&retry, client, b"id", NOW + RETRY_LIFE - 1), retried(false));
    // Still known when others have ended.
    assert_eq!(tokens.check(&later, client, b"id", NOW + LATER_LIFE - 1), Verdict::Unknown);
}

#[test]
fn a_server_remembers_so_many_used_tokens_until_they_end() {
    let client = at("192.0.2.1:4000");
    let mut tokens = tokens();
    let retry =
        |tokens: &Tokens, number, now| tokens.for_retry(client, b"original", b"id", random(number), now).unwrap();
    for number in 0..MAX_USED as u32 {
        let token = retry(&tokens, number, NOW);
        assert_eq!(tokens.check(&token, client, b"id", NOW), retried(true));
    }
    // No room to remember it, so it could come again: the client gets its connection,
    // but its address counts as not validated.
    let token = retry(&tokens, u32::MAX, NOW + 1);
    assert_eq!(tokens.check(&token, client, b"id", NOW + 1), retried(false));
    assert_eq!(tokens.check(&token, client, b"id", NOW + RETRY_LIFE), retried(true));
}

#[test]
fn a_retry_packet_is_that_of_rfc_9001() {
    let bytes = unhex(CLIENT_PACKET);
    let packet = protected(&bytes);
    // Appendix A.4.
    let expected = "ff000000010008f067a5502a4262b5746f6b656e04a265ba2eff4d829058fb3f0f2496ba";
    let made = token::retry(&packet, &unhex("f067a5502a4262b5"), b"token").unwrap();
    assert_eq!(made, unhex(expected));
    // Section 17.2.5.1: another ID than the client's own choice. And there is a token.
    assert_eq!(token::retry(&packet, &packet.dcid, b"token"), None);
    assert_eq!(token::retry(&packet, b"another", b""), None);
    let handshake = header::Protected { kind: Kind::Handshake, ..packet };
    assert_eq!(token::retry(&handshake, b"another", b"token"), None);
}

#[test]
fn a_bad_retry_token_is_refused_only_in_a_packet_that_opens() {
    let bytes = unhex(CLIENT_PACKET);
    let packet = protected(&bytes);
    let answer = token::refusal(&packet, &bytes, ErrorCode::INVALID_TOKEN, "no").unwrap();
    assert!(answer.len() < 100);
    let [(Packet::Protected(it), _)] = &header::split(&answer, 0)[..] else { panic!() };
    assert_eq!((it.kind, &it.dcid, &it.scid), (Kind::Initial, &packet.scid, &packet.dcid));
    let mut forged = bytes.clone();
    *forged.last_mut().unwrap() ^= 1;
    assert_eq!(token::refusal(&packet, &forged, ErrorCode::INVALID_TOKEN, "no"), None);
    let handshake = header::Protected { kind: Kind::Handshake, ..packet };
    assert_eq!(token::refusal(&handshake, &bytes, ErrorCode::INVALID_TOKEN, "no"), None);
}
