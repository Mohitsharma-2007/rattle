//! What a server answers to a `ClientHello`, as a function: the parsed hello and the server's policy in, the
//! choice (or a refusal with its alert) out. No I/O, no state, no randomness.
//!
//! The server of this stack speaks one thing: TLS 1.3 (RFC 9846) with the suites of the [`Policy`]
//! (`TLS_CHACHA20_POLY1305_SHA256`, 0x1303, and over TCP also `TLS_AES_128_GCM_SHA256`, 0x1301), the group X25519
//! (0x001d), and one signature algorithm that the caller names in [`Policy`] (the one its `Signer` makes;
//! `ecdsa_secp256r1_sha256`, 0x0403, is the one that `crypto` has). There is no PSK and no
//! 0-RTT, so `pre_shared_key`, `psk_key_exchange_modes` and `early_data` are ignored
//! (section 4.2.9: a server may ignore a PSK), and no cookie is sent: this version of the module never asks a
//! client for one.
//!
//! * [`first_hello`] answers the first `ClientHello` of a connection: [`Outcome::Proceed`] with what to put into
//!   the `ServerHello` and the rest of the flight, [`Outcome::Retry`] with the group for a `HelloRetryRequest`
//!   (the client offered X25519 in `supported_groups` and sent no share for it, section 4.2.4), or an error.
//! * [`second_hello`] checks the `ClientHello` that follows a `HelloRetryRequest`: it must be the first one
//!   again with only the changes of section 4.2.2, and then it is answered like a first one, except that it
//!   can no longer ask for a retry (section 4.2.4: one `HelloRetryRequest` per connection).
//!
//! The caller keeps the bytes of the first hello until the second arrives (at most the 2^16 of the handshake
//! limit), because the second is compared with it.
//!
//! # What is refused, and the alert
//!
//! The formats have refused syntax already (`decode_error`, `illegal_parameter` for a doubled extension, a
//! share for a group that is not offered, ...). These are the decisions on a well-formed hello, in the order
//! they are made:
//!
//! | Hello | Alert | RFC 9846 |
//! |---|---|---|
//! | second only: a field that may not change differs, or a `cookie` | `illegal_parameter` | 4.2.2, 4.3.2 |
//! | no `supported_versions` with 0x0304 | `protocol_version` | 4.2.1, 4.3.1 |
//! | first only: has a `cookie` | `illegal_parameter` (a choice: the RFC names no alert) | 4.3.2 |
//! | no `signature_algorithms`, `supported_groups` or `key_share`, even with a PSK | `missing_extension` | 9.2 |
//! | no cipher suite of the policy offered | `handshake_failure` | 4.2.1 |
//! | X25519 not in `supported_groups` | `handshake_failure` | 4.2.1 |
//! | our signature algorithm not in `signature_algorithms` | `handshake_failure` | 4.2.1, 4.3.3 |
//! | ALPN offered, our list is not empty and none of ours is in it | `no_application_protocol` | RFC 7301 3.2 |
//! | a share for X25519 that is not 32 bytes | `illegal_parameter` | 4.3.8 |
//! | second only: its `key_share` is not exactly one entry, for X25519 | `illegal_parameter` | 4.2.8, 4.2.4 |
//!
//! No ALPN extension in the hello is never an error and never answered, whatever the policy holds; and an
//! empty policy list means "do not answer ALPN" and is never an error either (RFC 7301 section 3.2 makes the
//! alert the answer of a server that supports ALPN and shares no protocol with the client). The server's
//! preference decides: the first name of the policy that the client offered. The cipher suite is chosen the same way,
//! so a client that prefers AES-GCM and also has ChaCha20-Poly1305 gets the latter.
//!
//! The order of the client's lists (suites, groups, signature algorithms, ALPN, extensions) never changes the
//! choice, because the choices are of the server's: a test shuffles each list. Nothing here depends on a
//! secret; the hello is public.
//!
//! Status: plain Rust, tested against the hellos of OpenSSL and curl and of RFC 8448. Not proved.

use crate::client_hello::ClientHello;
use crate::error::{AlertDescription, Error, Result};
use crate::extension::{types, KeyShareEntry, KeyShares};
use crate::suite::Suite;

/// `TLS_CHACHA20_POLY1305_SHA256`, the preferred suite, and the one of QUIC (RFC 9846 appendix B.4).
pub const CIPHER_SUITE: u16 = 0x1303;
/// X25519, the one group (RFC 9846 section 4.2.7).
pub const GROUP: u16 = 0x001d;
/// The length of an X25519 public value.
pub const SHARE_LEN: usize = 32;
/// The `padding` extension (RFC 7685), which a client may change in its second hello.
const PADDING: u16 = 21;
/// The `encrypted_client_hello` extension (RFC 9849). This server never accepts it. A server that did not accept
/// it "proceeds with the connection as usual" and "does not decrypt the second ClientHello's
/// ECHClientHello.payload value, if there is one" (RFC 9849 section 7.1.1), so a difference in that extension
/// between the two hellos is no reason to refuse. RFC 9846 section 4.2.2 lists, as its last allowed change,
/// "other modifications that may be allowed by an extension defined in the future and present in the
/// HelloRetryRequest"; ours never has one, so this is more lenient than the text of 4.2.2 alone, on purpose.
const ENCRYPTED_CLIENT_HELLO: u16 = 0xfe0d;

/// What the server is set up to do.
#[derive(Clone, Copy, Debug)]
pub struct Policy<'p> {
    /// The protocol names that the server speaks, the one it prefers first. Empty: no ALPN answer.
    pub alpn: &'p [Vec<u8>],
    /// The signature algorithm of the server's key (a `SignatureScheme` of section 4.2.3).
    pub signature_algorithm: u16,
    /// The cipher suites that the server takes, the one it prefers first.
    pub suites: &'p [Suite],
}

/// What a server puts into its `ServerHello` and flight. The fields borrow from the hello.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice<'a> {
    pub cipher_suite: Suite,
    pub group: u16,
    /// The client's public value for `group`.
    pub share: [u8; SHARE_LEN],
    pub signature_algorithm: u16,
    /// The protocol to answer with, if the answer has an `application_layer_protocol_negotiation` extension.
    pub alpn: Option<&'a [u8]>,
    /// The name the client asked for, if any. Nothing is decided by it here.
    pub server_name: Option<&'a str>,
}

/// The answer to a first hello that was not refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome<'a> {
    /// Send a `HelloRetryRequest` for this group.
    Retry(u16),
    Proceed(Choice<'a>),
}

fn refuse(alert: AlertDescription, reason: &'static str) -> Error {
    Error::new(alert, reason)
}

/// The decisions that both hellos have in common: the suite, the key shares for the caller to look at, the protocol.
type Found<'a> = (Suite, KeyShares<'a>, Option<&'a [u8]>);

/// The first suite of the policy that the client offered (the server's preference decides). A second hello has the
/// same list as the first, so it gets the same suite, as section 4.2.4 wants.
pub fn choose_suite(hello: &ClientHello<'_>, policy: &Policy<'_>) -> Result<Suite> {
    let mut ours = policy.suites.iter().copied();
    ours.find(|suite| hello.cipher_suites.contains(suite.id()))
        .ok_or_else(|| refuse(AlertDescription::HandshakeFailure, "no cipher suite in common"))
}

fn common<'a>(hello: &ClientHello<'a>, policy: &Policy<'_>) -> Result<Found<'a>> {
    if !hello.offers_tls13() {
        return Err(refuse(AlertDescription::ProtocolVersion, "the client does not offer TLS 1.3"));
    }
    let missing = |reason| refuse(AlertDescription::MissingExtension, reason);
    let signatures = hello.signature_algorithms.ok_or_else(|| missing("no signature_algorithms"))?;
    let groups = hello.supported_groups.ok_or_else(|| missing("no supported_groups"))?;
    let shares = hello.key_shares.ok_or_else(|| missing("no key_share"))?;
    let suite = choose_suite(hello, policy)?;
    if !groups.contains(GROUP) {
        return Err(refuse(AlertDescription::HandshakeFailure, "no group in common"));
    }
    if !signatures.contains(policy.signature_algorithm) {
        return Err(refuse(AlertDescription::HandshakeFailure, "no signature algorithm in common"));
    }
    Ok((suite, shares, select_alpn(hello, policy)?))
}

/// The first protocol of the policy that the client offered (the server's preference decides).
fn select_alpn<'a>(hello: &ClientHello<'a>, policy: &Policy<'_>) -> Result<Option<&'a [u8]>> {
    let offered = match hello.alpn {
        Some(offered) if !policy.alpn.is_empty() => offered,
        _ => return Ok(None),
    };
    for ours in policy.alpn {
        if let Some(found) = offered.iter().find(|name| *name == ours.as_slice()) {
            return Ok(Some(found));
        }
    }
    Err(refuse(AlertDescription::NoApplicationProtocol, "no application protocol in common"))
}

fn choice<'a>(
    hello: &ClientHello<'a>,
    policy: &Policy<'_>,
    suite: Suite,
    share: &[u8],
    alpn: Option<&'a [u8]>,
) -> Result<Choice<'a>> {
    let share: [u8; SHARE_LEN] =
        share.try_into().map_err(|_| refuse(AlertDescription::IllegalParameter, "an X25519 share is not 32 bytes"))?;
    Ok(Choice {
        cipher_suite: suite,
        group: GROUP,
        share,
        signature_algorithm: policy.signature_algorithm,
        alpn,
        server_name: hello.server_name,
    })
}

/// Answers the first `ClientHello` of a connection (see the module doc).
pub fn first_hello<'a>(hello: &ClientHello<'a>, policy: &Policy<'_>) -> Result<Outcome<'a>> {
    if hello.offers_tls13() && hello.cookie.is_some() {
        return Err(refuse(AlertDescription::IllegalParameter, "a cookie in a first ClientHello"));
    }
    let (suite, shares, alpn) = common(hello, policy)?;
    match shares.find(GROUP) {
        Some(KeyShareEntry { key_exchange, .. }) => {
            Ok(Outcome::Proceed(choice(hello, policy, suite, key_exchange, alpn)?))
        }
        None => Ok(Outcome::Retry(GROUP)),
    }
}

/// Answers the `ClientHello` that follows our `HelloRetryRequest` for `first`, which `first_hello` answered
/// with `Outcome::Retry`.
pub fn second_hello<'a>(first: &ClientHello<'_>, second: &ClientHello<'a>, policy: &Policy<'_>) -> Result<Choice<'a>> {
    same_but_the_share(first, second)?;
    let (suite, shares, alpn) = common(second, policy)?;
    let mut entries = shares.iter();
    match (entries.next(), entries.next()) {
        (Some(entry), None) if entry.group == GROUP => choice(second, policy, suite, entry.key_exchange, alpn),
        _ => Err(refuse(AlertDescription::IllegalParameter, "the second hello has not one share, for the group asked")),
    }
}

/// The extensions of a hello that may not change in a second one, by type (a type is there once).
fn kept<'h>(hello: &ClientHello<'h>) -> Vec<(u16, &'h [u8])> {
    let changeable =
        [types::KEY_SHARE, types::EARLY_DATA, types::COOKIE, types::PRE_SHARED_KEY, PADDING, ENCRYPTED_CLIENT_HELLO];
    let mut list: Vec<(u16, &[u8])> = hello
        .extensions
        .into_iter()
        .flat_map(|extensions| extensions.iter())
        .filter(|e| !changeable.contains(&e.kind))
        .map(|e| (e.kind, e.data))
        .collect();
    list.sort_unstable();
    list
}

/// Section 4.2.2: the second hello is the first, with a single share in the place of the shares, no
/// `early_data`, an updated `pre_shared_key`, a changed `padding` and (a leniency, see the constant) a changed
/// `encrypted_client_hello`; a cookie is added if the retry request had one, and ours never does, so there is
/// none. The order of the extensions is not part of it (the extensions are a set: a type is there once).
fn same_but_the_share(first: &ClientHello<'_>, second: &ClientHello<'_>) -> Result<()> {
    let differs = |reason| refuse(AlertDescription::IllegalParameter, reason);
    if first.random != second.random {
        return Err(differs("the random of the second hello changed"));
    }
    if first.legacy_session_id != second.legacy_session_id {
        return Err(differs("the session id of the second hello changed"));
    }
    if first.cipher_suites.as_bytes() != second.cipher_suites.as_bytes() {
        return Err(differs("the cipher suites of the second hello changed"));
    }
    if second.cookie.is_some() {
        return Err(differs("a cookie that we did not send"));
    }
    if kept(first) != kept(second) {
        return Err(differs("an extension of the second hello changed"));
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod harness {
    use super::*;
    use crate::builder::{Hello, SECP256R1, X25519};
    use crate::extension::{self, types};
    use crate::real_hellos::RECORDS;
    use crate::testing::unhex;
    use crate::AlertDescription as A;

    pub(crate) const SIGN: u16 = 0x0403;

    /// An answer, owned.
    #[derive(Debug, PartialEq)]
    pub(crate) enum Out {
        Retry(u16),
        Proceed { share: [u8; 32], alpn: Option<Vec<u8>>, name: Option<String> },
    }

    pub(crate) fn policy(alpn: &[&[u8]]) -> Vec<Vec<u8>> {
        alpn.iter().map(|n| n.to_vec()).collect()
    }

    pub(crate) fn own(choice: Choice<'_>) -> Out {
        let chosen = (choice.cipher_suite, choice.group, choice.signature_algorithm);
        assert_eq!(chosen, (Suite::ChaCha20Poly1305, 0x001d, SIGN));
        let alpn = choice.alpn.map(|a| a.to_vec());
        Out::Proceed { share: choice.share, alpn, name: choice.server_name.map(String::from) }
    }

    /// The answer to a first hello (the message), or the alert.
    pub(crate) fn first_of(message: &[u8], ours: &[&[u8]]) -> std::result::Result<Out, A> {
        let ours = policy(ours);
        let hello = ClientHello::parse_message(message).expect("a hello that the formats accept");
        match first_hello(&hello, &Policy { alpn: &ours, signature_algorithm: SIGN, suites: Suite::preferred(false) }) {
            Ok(Outcome::Retry(group)) => Ok(Out::Retry(group)),
            Ok(Outcome::Proceed(choice)) => Ok(own(choice)),
            Err(error) => Err(error.alert()),
        }
    }

    pub(crate) fn first_h(h: &Hello) -> std::result::Result<Out, A> {
        first_of(&h.message(), &[b"h2"])
    }

    pub(crate) fn second_of(first: &[u8], second: &[u8]) -> std::result::Result<Out, A> {
        let ours = policy(&[b"h2"]);
        let first = ClientHello::parse_message(first).expect("a hello that the formats accept");
        let second = ClientHello::parse_message(second).expect("a hello that the formats accept");
        let policy = Policy { alpn: &ours, signature_algorithm: SIGN, suites: Suite::preferred(false) };
        second_hello(&first, &second, &policy).map(own).map_err(|e| e.alert())
    }

    pub(crate) fn shares(entries: &[(u16, usize, u8)]) -> Vec<u8> {
        let owned: Vec<(u16, Vec<u8>)> = entries.iter().map(|&(g, n, b)| (g, vec![b; n])).collect();
        let refs: Vec<_> = owned.iter().map(|(g, k)| extension::KeyShareEntry { group: *g, key_exchange: k }).collect();
        extension::write_key_share_client(&refs).unwrap()
    }

    /// A hello that offers a pre_shared_key (the last extension), whatever its bytes.
    pub(crate) fn with_psk(mut h: Hello) -> Hello {
        h.set(types::PSK_KEY_EXCHANGE_MODES, vec![1, 1]);
        h.set(types::PRE_SHARED_KEY, vec![0, 0, 0, 0]);
        h
    }

    pub(crate) fn proceed(share: u8, alpn: Option<&[u8]>, name: Option<&str>) -> Out {
        Out::Proceed { share: [share; 32], alpn: alpn.map(|a| a.to_vec()), name: name.map(String::from) }
    }

    pub(crate) fn real_hellos() -> Vec<(&'static str, Vec<u8>)> {
        let mut out = Vec::new();
        for (name, from, record) in RECORDS {
            let record = unhex(record);
            if *from == "client" && record[0] == 22 && record[5] == 1 {
                out.push((*name, record[5..].to_vec()));
            }
        }
        out
    }

    /// The builder form of a hello that was read.
    pub(crate) fn builder_of(message: &[u8]) -> Hello {
        let hello = ClientHello::parse_message(message).unwrap();
        Hello {
            legacy_version: 0x0303,
            random: hello.random.to_vec(),
            session_id: hello.legacy_session_id.to_vec(),
            suites: hello.cipher_suites.as_bytes().to_vec(),
            compression: vec![0],
            extensions: hello.extensions.unwrap().iter().map(|e| (e.kind, e.data.to_vec())).collect(),
            extension_block: true,
            trailing: vec![],
        }
    }

    /// The first hello and the second that a client makes after our retry request: one share, for X25519.
    pub(crate) fn a_pair() -> (Hello, Hello) {
        let mut first = Hello::tls13();
        first.set(types::KEY_SHARE, shares(&[(SECP256R1, 65, 0x22)]));
        first.set(types::SUPPORTED_GROUPS, extension::write_u16_list(&[SECP256R1, X25519]).unwrap());
        let mut second = first.clone();
        second.set(types::KEY_SHARE, shares(&[(X25519, 32, 0x44)]));
        (first, second)
    }
}

#[cfg(test)]
mod tests {
    use super::harness::*;
    use super::*;
    use crate::builder::{Hello, SECP256R1, X25519};
    use crate::extension::{self, types};
    use crate::AlertDescription as A;

    // ----- the first hello -----

    #[test]
    fn a_hello_of_a_tls_13_client_proceeds_with_the_servers_choices() {
        let h = Hello::tls13();
        assert_eq!(first_h(&h), Ok(proceed(0x11, Some(b"h2"), Some("example.com"))));
        // A pre_shared_key, its modes and early_data are ignored: the answer is the same.
        let mut h = h;
        h.set(types::EARLY_DATA, vec![]);
        let h = with_psk(h);
        assert_eq!(first_h(&h), Ok(proceed(0x11, Some(b"h2"), Some("example.com"))));
        // No server name: none is passed on.
        let mut h = Hello::tls13();
        h.remove(types::SERVER_NAME);
        assert_eq!(first_h(&h), Ok(proceed(0x11, Some(b"h2"), None)));
    }

    #[test]
    fn a_hello_that_does_not_offer_tls_13_is_protocol_version() {
        let mut h = Hello::tls13();
        h.remove(types::SUPPORTED_VERSIONS);
        assert_eq!(first_h(&h), Err(A::ProtocolVersion));
        h.set(types::SUPPORTED_VERSIONS, extension::write_supported_versions(&[0x0303, 0x0302]).unwrap());
        assert_eq!(first_h(&h), Err(A::ProtocolVersion));
        // The version is judged before everything else: a hello with nothing of TLS 1.3 at all.
        let mut h = Hello::tls13();
        h.remove(types::SUPPORTED_VERSIONS);
        h.remove(types::SIGNATURE_ALGORITHMS);
        h.suites = vec![0x00, 0x2f];
        assert_eq!(first_h(&h), Err(A::ProtocolVersion));
    }

    #[test]
    fn a_cookie_in_a_first_hello_is_illegal_parameter() {
        let mut h = Hello::tls13();
        h.set(types::COOKIE, extension::write_cookie(&[1, 2, 3]).unwrap());
        assert_eq!(first_h(&h), Err(A::IllegalParameter));
    }

    #[test]
    fn missing_extensions_are_missing_extension_even_when_a_pre_shared_key_is_offered() {
        // (the formats refuse these without a PSK; with one they are fine as hellos, but not for this server)
        let mut h = with_psk(Hello::tls13());
        h.remove(types::SIGNATURE_ALGORITHMS);
        assert_eq!(first_h(&h), Err(A::MissingExtension));
        let mut h = with_psk(Hello::tls13());
        h.remove(types::SUPPORTED_GROUPS);
        h.remove(types::KEY_SHARE);
        assert_eq!(first_h(&h), Err(A::MissingExtension));
    }

    #[test]
    fn no_common_cipher_suite_is_handshake_failure() {
        for suites in [vec![0x13, 0x02], vec![0x13, 0x05, 0xc0, 0x2f], vec![0x00, 0x2f]] {
            let mut h = Hello::tls13();
            h.suites = suites;
            assert_eq!(first_h(&h), Err(A::HandshakeFailure));
        }
    }

    #[test]
    fn no_x25519_in_supported_groups_is_handshake_failure() {
        let mut h = Hello::tls13();
        h.set(types::SUPPORTED_GROUPS, extension::write_u16_list(&[SECP256R1, 0x0018]).unwrap());
        h.set(types::KEY_SHARE, shares(&[(SECP256R1, 65, 0x22)]));
        assert_eq!(first_h(&h), Err(A::HandshakeFailure));
    }

    #[test]
    fn our_signature_algorithm_not_offered_is_handshake_failure() {
        let mut h = Hello::tls13();
        h.set(types::SIGNATURE_ALGORITHMS, extension::write_u16_list(&[0x0804, 0x0503]).unwrap());
        assert_eq!(first_h(&h), Err(A::HandshakeFailure));
        // The policy's algorithm is the one asked for: with 0x0804 in the policy the same hello is fine.
        let message = h.message();
        let hello = ClientHello::parse_message(&message).unwrap();
        let ours: Vec<Vec<u8>> = vec![b"h2".to_vec()];
        let policy = Policy { alpn: &ours, signature_algorithm: 0x0804, suites: Suite::preferred(false) };
        let sure = first_hello(&hello, &policy).unwrap();
        assert!(matches!(sure, Outcome::Proceed(c) if c.signature_algorithm == 0x0804));
    }

    // ----- ALPN -----

    #[test]
    fn alpn_offered_with_none_of_ours_is_no_application_protocol() {
        let mut h = Hello::tls13();
        h.set(types::ALPN, extension::write_alpn(&[b"spdy/3", b"h3"]).unwrap());
        assert_eq!(first_h(&h), Err(A::NoApplicationProtocol));
        assert_eq!(first_of(&h.message(), &[b"h2"]), Err(A::NoApplicationProtocol));
        // A name that only starts like ours is not ours.
        h.set(types::ALPN, extension::write_alpn(&[b"h2c", b"http/1.0"]).unwrap());
        assert_eq!(first_h(&h), Err(A::NoApplicationProtocol));
    }

    #[test]
    fn no_alpn_extension_gets_no_answer_and_no_alert() {
        let mut h = Hello::tls13();
        h.remove(types::ALPN);
        assert_eq!(first_h(&h), Ok(proceed(0x11, None, Some("example.com"))));
        assert_eq!(first_of(&h.message(), &[]), Ok(proceed(0x11, None, Some("example.com"))));
    }

    #[test]
    fn an_empty_list_of_ours_never_answers_alpn_and_never_refuses() {
        let mut h = Hello::tls13();
        assert_eq!(first_of(&h.message(), &[]), Ok(proceed(0x11, None, Some("example.com"))));
        h.set(types::ALPN, extension::write_alpn(&[b"spdy/3"]).unwrap());
        assert_eq!(first_of(&h.message(), &[]), Ok(proceed(0x11, None, Some("example.com"))));
    }

    #[test]
    fn the_servers_preference_decides_the_protocol_and_the_clients_order_does_not() {
        let mut h = Hello::tls13();
        h.set(types::ALPN, extension::write_alpn(&[b"http/1.1", b"h2"]).unwrap());
        assert_eq!(first_of(&h.message(), &[b"h2", b"http/1.1"]), Ok(proceed(0x11, Some(b"h2"), Some("example.com"))));
        assert_eq!(
            first_of(&h.message(), &[b"http/1.1", b"h2"]),
            Ok(proceed(0x11, Some(b"http/1.1"), Some("example.com")))
        );
        h.set(types::ALPN, extension::write_alpn(&[b"h2", b"http/1.1"]).unwrap());
        assert_eq!(
            first_of(&h.message(), &[b"http/1.1", b"h2"]),
            Ok(proceed(0x11, Some(b"http/1.1"), Some("example.com")))
        );
        // Only the second of the client's names is ours.
        h.set(types::ALPN, extension::write_alpn(&[b"spdy/3", b"http/1.1"]).unwrap());
        assert_eq!(
            first_of(&h.message(), &[b"h2", b"http/1.1"]),
            Ok(proceed(0x11, Some(b"http/1.1"), Some("example.com")))
        );
    }

    // ----- the share -----

    #[test]
    fn a_share_for_x25519_that_is_not_32_bytes_is_illegal_parameter() {
        for n in [1, 31, 33, 65] {
            let mut h = Hello::tls13();
            h.set(types::KEY_SHARE, shares(&[(X25519, n, 7), (SECP256R1, 65, 8)]));
            assert_eq!(first_h(&h), Err(A::IllegalParameter), "{n}");
        }
    }

    #[test]
    fn no_share_for_x25519_is_a_retry_for_it() {
        let mut h = Hello::tls13();
        h.set(types::KEY_SHARE, shares(&[(SECP256R1, 65, 8)]));
        assert_eq!(first_h(&h), Ok(Out::Retry(0x001d)));
        h.set(types::KEY_SHARE, shares(&[]));
        assert_eq!(first_h(&h), Ok(Out::Retry(0x001d)));
        // But a share for another group is not needed when there is one for X25519, wherever it stands.
        h.set(types::SUPPORTED_GROUPS, extension::write_u16_list(&[SECP256R1, X25519]).unwrap());
        h.set(types::KEY_SHARE, shares(&[(SECP256R1, 65, 8), (X25519, 32, 9)]));
        assert_eq!(first_h(&h), Ok(proceed(9, Some(b"h2"), Some("example.com"))));
    }

    #[test]
    fn the_order_of_the_clients_lists_never_changes_the_choice() {
        let want = Ok(proceed(0x11, Some(b"h2"), Some("example.com")));
        let mut h = Hello::tls13();
        h.suites = vec![0x13, 0x01, 0x13, 0x03];
        assert_eq!(first_h(&h), want);
        h.set(types::SIGNATURE_ALGORITHMS, extension::write_u16_list(&[0x0804, 0x0403]).unwrap());
        assert_eq!(first_h(&h), want);
        h.set(types::ALPN, extension::write_alpn(&[b"http/1.1", b"h2"]).unwrap());
        assert_eq!(first_h(&h), want);
        // The groups and their shares reversed together.
        h.set(types::SUPPORTED_GROUPS, extension::write_u16_list(&[SECP256R1, X25519]).unwrap());
        h.set(types::KEY_SHARE, shares(&[(SECP256R1, 65, 0x22), (X25519, 32, 0x11)]));
        assert_eq!(first_h(&h), want);
        // The extensions themselves in the opposite order.
        h.extensions.reverse();
        assert_eq!(first_h(&h), want);
    }

    // ----- the second hello -----

    #[test]
    fn the_second_hello_is_the_first_with_one_share_and_is_answered_like_a_first() {
        let (first, second) = a_pair();
        assert!(matches!(first_h(&first), Ok(Out::Retry(_))));
        assert_eq!(second_of(&first.message(), &second.message()), Ok(proceed(0x44, Some(b"h2"), Some("example.com"))));
        // Made from a real hello of OpenSSL, as a client would make it.
        let (_, real) = real_hellos().into_iter().find(|h| h.0 == "openssl-p256-then-x25519").unwrap();
        assert!(matches!(first_of(&real, &[]), Ok(Out::Retry(_))));
        let mut again = builder_of(&real);
        again.set(types::KEY_SHARE, shares(&[(X25519, 32, 0x55)]));
        assert_eq!(second_of(&real, &again.message()), Ok(proceed(0x55, None, None)));
    }

    #[test]
    fn a_second_hello_that_changes_a_field_that_may_not_change_is_illegal_parameter() {
        let (first, second) = a_pair();
        let mut changed: Vec<(&str, Hello)> = Vec::new();
        let mut h = second.clone();
        h.random[0] ^= 1;
        changed.push(("random", h));
        let mut h = second.clone();
        h.session_id = vec![0xbb; 32];
        changed.push(("session id", h));
        let mut h = second.clone();
        h.session_id = vec![];
        changed.push(("session id emptied", h));
        let mut h = second.clone();
        h.suites = vec![0x13, 0x03];
        changed.push(("suites", h));
        let mut h = second.clone();
        h.suites = vec![0x13, 0x01, 0x13, 0x03];
        changed.push(("suites reordered", h));
        let mut h = second.clone();
        h.set(types::SERVER_NAME, extension::write_server_name("example.org").unwrap());
        changed.push(("server name", h));
        let mut h = second.clone();
        h.remove(types::SERVER_NAME);
        changed.push(("server name removed", h));
        let mut h = second.clone();
        h.set(types::ALPN, extension::write_alpn(&[b"h2"]).unwrap());
        changed.push(("alpn", h));
        let mut h = second.clone();
        h.set(types::SIGNATURE_ALGORITHMS, extension::write_u16_list(&[0x0403]).unwrap());
        changed.push(("signature algorithms", h));
        let mut h = second.clone();
        h.set(types::SUPPORTED_GROUPS, extension::write_u16_list(&[X25519]).unwrap());
        changed.push(("groups", h));
        let mut h = second.clone();
        h.set(types::SUPPORTED_VERSIONS, extension::write_supported_versions(&[0x0304]).unwrap());
        changed.push(("versions", h));
        let mut h = second.clone();
        h.set(types::PSK_KEY_EXCHANGE_MODES, vec![1, 1]);
        changed.push(("an extension added", h));
        let mut h = second.clone();
        h.set(0x4a4a, vec![1]);
        changed.push(("an unknown extension added", h));
        let mut h = second.clone();
        h.set(types::COOKIE, extension::write_cookie(&[1, 2, 3]).unwrap());
        changed.push(("a cookie that we did not send", h));
        for (what, h) in changed {
            assert_eq!(second_of(&first.message(), &h.message()), Err(A::IllegalParameter), "{what}");
        }
        // An unknown extension of the first that the second leaves out.
        let mut with = first.clone();
        with.set(0x4a4a, vec![1]);
        assert_eq!(second_of(&with.message(), &second.message()), Err(A::IllegalParameter));
        // And one that changed (with a changed encrypted_client_hello beside it, which does not excuse it).
        let mut other = second.clone();
        other.set(0x4a4a, vec![2]);
        other.set(ENCRYPTED_CLIENT_HELLO, vec![9]);
        with.set(ENCRYPTED_CLIENT_HELLO, vec![8]);
        assert_eq!(second_of(&with.message(), &other.message()), Err(A::IllegalParameter));
    }

    #[test]
    fn a_second_hello_may_change_what_section_4_2_2_allows() {
        let (mut first, second) = a_pair();
        first.set(types::EARLY_DATA, vec![]);
        first.set(PADDING, vec![0; 10]);
        first.set(types::PSK_KEY_EXCHANGE_MODES, vec![1, 1]);
        first.set(types::PRE_SHARED_KEY, vec![0, 0, 0, 1]);
        let want = Ok(proceed(0x44, Some(b"h2"), Some("example.com")));
        // early_data gone, padding changed, a new pre_shared_key.
        let mut h = second.clone();
        h.set(types::PSK_KEY_EXCHANGE_MODES, vec![1, 1]);
        h.set(PADDING, vec![0; 3]);
        h.set(types::PRE_SHARED_KEY, vec![9, 9, 9, 9, 9]);
        assert_eq!(second_of(&first.message(), &h.message()), want);
        // Padding gone, or added where there was none, early_data kept (the server ignores it), no PSK.
        let mut h = second.clone();
        h.set(types::PSK_KEY_EXCHANGE_MODES, vec![1, 1]);
        h.set(types::EARLY_DATA, vec![]);
        assert_eq!(second_of(&first.message(), &h.message()), want);
        let mut h = first.clone();
        h.set(types::KEY_SHARE, shares(&[(X25519, 32, 0x44)]));
        h.remove(PADDING);
        assert_eq!(second_of(&first.message(), &h.message()), want);
        // The extensions in another order are the same hello.
        let mut h = second.clone();
        h.set(types::PSK_KEY_EXCHANGE_MODES, vec![1, 1]);
        h.extensions.reverse();
        assert_eq!(second_of(&first.message(), &h.message()), want);
    }

    #[test]
    fn a_second_hello_may_change_encrypted_client_hello() {
        let (mut first, second) = a_pair();
        first.set(ENCRYPTED_CLIENT_HELLO, vec![0, 1, 2, 3]);
        first.set(0x4a4a, vec![1]);
        let want = Ok(proceed(0x44, Some(b"h2"), Some("example.com")));
        let mut h = second.clone();
        h.set(0x4a4a, vec![1]);
        h.set(ENCRYPTED_CLIENT_HELLO, vec![9, 9]);
        assert_eq!(second_of(&first.message(), &h.message()), want);
        // Left out, or added where the first had none, is as good.
        let mut h = second.clone();
        h.set(0x4a4a, vec![1]);
        assert_eq!(second_of(&first.message(), &h.message()), want);
    }

    #[test]
    fn a_second_hello_has_exactly_one_share_and_it_is_for_x25519_and_32_bytes() {
        let (first, second) = a_pair();
        for (what, key_share) in [
            ("none", shares(&[])),
            ("again P-256", shares(&[(SECP256R1, 65, 0x22)])),
            ("two", shares(&[(SECP256R1, 65, 0x22), (X25519, 32, 0x44)])),
            ("P-256 with 32 bytes", shares(&[(SECP256R1, 32, 0x44)])),
        ] {
            let mut h = second.clone();
            h.set(types::KEY_SHARE, key_share);
            assert_eq!(second_of(&first.message(), &h.message()), Err(A::IllegalParameter), "{what}");
        }
        // With X25519 first among the groups two shares are two shares, whichever comes first.
        let mut first = Hello::tls13();
        first.set(types::KEY_SHARE, shares(&[(SECP256R1, 65, 0x22)]));
        first.set(types::SUPPORTED_GROUPS, extension::write_u16_list(&[X25519, SECP256R1]).unwrap());
        let mut second = first.clone();
        second.set(types::KEY_SHARE, shares(&[(X25519, 32, 0x44), (SECP256R1, 65, 0x22)]));
        assert_eq!(second_of(&first.message(), &second.message()), Err(A::IllegalParameter), "two");
    }

    #[test]
    fn the_real_second_hello_of_openssl_is_the_first_but_for_the_share() {
        let hellos = real_hellos();
        let get = |n: &str| ClientHello::parse_message(&hellos.iter().find(|h| h.0 == n).unwrap().1).unwrap();
        let (one, five) = (get("openssl-retry-1"), get("openssl-retry-5"));
        assert!(same_but_the_share(&one, &five).is_ok());
        assert!(same_but_the_share(&one, &one).is_ok());
        let other = get("openssl-sni-alpn");
        assert_eq!(same_but_the_share(&one, &other).unwrap_err().alert(), A::IllegalParameter);
    }
}
