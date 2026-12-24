//! The key schedule of TLS 1.3 (RFC 9846 section 7) and the transcript hash (section 4.1), for the cipher suites
//! `TLS_CHACHA20_POLY1305_SHA256` and `TLS_AES_128_GCM_SHA256`: the hash is SHA-256 (32 bytes), the key 32 or 16 bytes,
//! the IV 12 bytes. Only the last step, from a traffic secret to the key, differs between the two.
//!
//! # The picture
//!
//! A handshake makes three secrets in a row, each from the one before and one new input (RFC 9846 figure 5):
//!
//! ```text
//! PSK --> [Extract] = EarlySecret            ---> "res binder"  (no PSK: 32 zero bytes in its place)
//!             |  Derive-Secret(., "derived", "")
//!   ECDHE --> [Extract] = HandshakeSecret    ---> "c hs traffic" / "s hs traffic"  (hash: ..ServerHello)
//!             |  Derive-Secret(., "derived", "")
//!   0 --> [Extract] = MainSecret             ---> "c ap traffic" / "s ap traffic"  (hash: ..server Finished)
//!                                        ---> "res master"  (hash: ..client Finished)
//! ```
//!
//! `[Extract]` is HKDF-Extract with the secret above as the salt. `Derive-Secret(S, L, M)` is
//! `HKDF-Expand-Label(S, L, Hash(M), 32)`. A traffic secret then gives a [`Keys`] (`"key"`, `"iv"`, section 7.3), a
//! finished key (`"finished"`, section 4.5.3) and, after a key update, the next traffic secret (`"traffic upd"`,
//! section 7.2). The secret of `"res master"`, a [`ResumptionSecret`], gives the [`Psk`] of a ticket (`"resumption"` and
//! the ticket's nonce, section 4.7.1), and that starts the schedule of the next connection. The binder that proves the PSK
//! is made as a Finished is, with the key of `"res binder"` ([`EarlySecret::binder_key`], section 4.3.11.2) over a
//! hello that is cut off before its binders ([`Transcript::hash_with`]). The RFC's name "Main Secret" is "master secret" in the labels and in RFC 8448.
//!
//! # What the types do
//!
//! One type for each secret, and the step to the next consumes the one before: [`EarlySecret::into_handshake`]
//! takes `self`, so the early secret cannot be used again, and a handshake secret cannot be asked for application
//! traffic secrets, since only a [`MainSecret`] has that method. The order of the calls is the order of the picture.
//! RFC 9846 section 7.1 says a secret SHOULD be erased once everything is derived from it; consuming it is as
//! much as safe Rust can say. **The bytes are not wiped from memory** (that needs `unsafe` or a promise from the
//! compiler), as in the rest of the crate. No secret type prints its bytes (`Debug` shows `..`), none can be copied
//! or compared, and a secret is made only by the functions here (the tests have a back door).
//!
//! # Left out, on purpose
//!
//! No early traffic secret and no early exporter: 0-RTT is neither offered nor taken. A PSK comes only from a ticket, never
//! from outside, so there is no `ext binder`. The `exp master` secret is not made either: there are no exporters.
//! Another hash (SHA-384) is not here, and so neither is
//! `TLS_AES_256_GCM_SHA384`: the 32 bytes of a hash and of a secret are SHA-256's.
//!
//! # The transcript
//!
//! [`Transcript`] is a running SHA-256 of the handshake messages, each **with its 4 byte header** (type and 24 bit
//! length) and **without any record header**. `hash()` reads the hash so far and the transcript goes on. One case
//! is special (section 4.1): after a HelloRetryRequest, the first ClientHello is not hashed as it is but replaced
//! by a synthetic message `message_hash`: type 254, length 32, body `Hash(ClientHello1)`. The transcript is then
//! `message_hash || HelloRetryRequest || ClientHello2 || ServerHello ...`. [`Transcript::after_retry`] starts a
//! transcript that way from `Hash(ClientHello1)`: that hash is all a stateless server has to keep in its cookie
//! (section 4.3.2). [`Transcript::add`] refuses what is not one whole handshake message, and `message_hash`
//! itself, which only the constructor may make.
//!
//! # Bounds
//!
//! Every length is a constant: 32 bytes of hash or secret, 12 of IV, labels of at most 12 bytes (`"c hs traffic"`
//! is the longest), a context of 0 or 32 bytes, or the nonce of a ticket, which one length byte limits to 255. `hkdf::expand_label` can only fail for a label over 249 bytes, a
//! context over 255, an output over 8160 or a secret under 32 bytes, so the calls below cannot fail and use
//! `expect` with that reason. Every call is made in the tests. The transcript counts bytes in a `u128` (inside
//! `Sha256`) and cannot overflow. A handshake message is at most 2^24 + 3 bytes, a number that `add` never
//! needs to hold.
//!
//! # Secrets, branches and indexes
//!
//! No branch and no index here depends on a secret. The branches are on the lengths and the type byte of a
//! message given to `add` (public), and on the verdict of `FinishedKey::verify`, which compares with
//! `crypto::ct::eq`. Nothing checks the timing by machine.
//!
//! Status: plain Rust, tested on the key schedule of RFC 8448 (sections 3, 5, 6 and 7: the simple handshake, the
//! HelloRetryRequest, client authentication and compatibility mode; and section 4, the resumption: PSK, binder and secrets), on two sessions of
//! OpenSSL and on an independent HKDF in Python (see the README). Not proved.

use crypto::hkdf;
use crypto::hmac::HmacSha256;
use crypto::sha2::{sha256, Sha256};
use std::fmt;

/// The length of the hash, of every secret and of a finished key.
pub const HASH_LEN: usize = 32;
/// The length of a write key of ChaCha20-Poly1305.
pub const KEY_LEN: usize = 32;
/// The length of a write key of AES-128-GCM.
pub const AES_128_KEY_LEN: usize = 16;
/// The length of a write IV of either cipher (the size of its nonce).
pub const IV_LEN: usize = 12;

/// A SHA-256 hash: of a transcript, or of the empty string.
pub type Hash = [u8; HASH_LEN];

/// The `HandshakeType` of the synthetic message that stands for ClientHello1 after a HelloRetryRequest.
const MESSAGE_HASH: u8 = 254;
/// The length of the header of a handshake message: type and a 24 bit length.
const MESSAGE_HEADER: usize = 4;

const DERIVED: &[u8] = b"derived";
const CLIENT_HANDSHAKE_TRAFFIC: &[u8] = b"c hs traffic";
const SERVER_HANDSHAKE_TRAFFIC: &[u8] = b"s hs traffic";
const CLIENT_APPLICATION_TRAFFIC: &[u8] = b"c ap traffic";
const SERVER_APPLICATION_TRAFFIC: &[u8] = b"s ap traffic";
const FINISHED: &[u8] = b"finished";
const KEY: &[u8] = b"key";
const IV: &[u8] = b"iv";
const TRAFFIC_UPDATE: &[u8] = b"traffic upd";
const RESUMPTION_BINDER: &[u8] = b"res binder";
const RESUMPTION_MASTER: &[u8] = b"res master";
const RESUMPTION: &[u8] = b"resumption";

/// What `HKDF-Expand-Label` cannot refuse here: see "Bounds" above.
const FIXED_LENGTHS: &str = "the lengths of the key schedule are fixed and within the limits of HKDF";

/// `HKDF-Expand-Label(secret, label, context, out.len())`.
fn expand(secret: &[u8; HASH_LEN], label: &[u8], context: &[u8], out: &mut [u8]) {
    hkdf::expand_label(secret, label, context, out).expect(FIXED_LENGTHS);
}

/// `Derive-Secret(secret, label, Messages)` with the hash of the messages given: `HKDF-Expand-Label(secret,
/// label, hash, 32)` (RFC 9846 section 7.1).
fn derive_secret(secret: &[u8; HASH_LEN], label: &[u8], transcript_hash: &Hash) -> [u8; HASH_LEN] {
    let mut out = [0u8; HASH_LEN];
    expand(secret, label, transcript_hash, &mut out);
    out
}

/// `HKDF-Extract(salt, ikm)` where both are 32 bytes.
fn extract(salt: &[u8; HASH_LEN], ikm: &[u8; HASH_LEN]) -> [u8; HASH_LEN] {
    hkdf::extract(salt, ikm)
}

/// The hash of the empty string, the context of the `derived` secrets.
fn empty_hash() -> Hash {
    sha256(&[])
}

/// Why a message was not added to a transcript.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranscriptError {
    /// Fewer than 4 bytes, or the 24 bit length in the header is not the number of bytes after the header.
    /// What was given is not one whole handshake message (a record, or a body without its header).
    NotOneMessage,
    /// The type is 254, `message_hash`: only [`Transcript::after_retry`] may make that one.
    MessageHashType,
}

impl fmt::Display for TranscriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TranscriptError::NotOneMessage => write!(f, "not exactly one handshake message with its header"),
            TranscriptError::MessageHashType => write!(f, "the message_hash message is made by the transcript itself"),
        }
    }
}

impl std::error::Error for TranscriptError {}

/// The hash of the handshake messages so far (RFC 9846 section 4.1).
#[derive(Clone)]
pub struct Transcript {
    hash: Sha256,
}

impl Transcript {
    /// An empty transcript: the start of a handshake without a HelloRetryRequest.
    pub fn new() -> Transcript {
        Transcript { hash: Sha256::new() }
    }

    /// The transcript of a handshake after a HelloRetryRequest, given `Hash(ClientHello1)`: it holds the synthetic
    /// message `message_hash || 00 00 20 || hash`. Add the HelloRetryRequest, then ClientHello2, and so on.
    pub fn after_retry(client_hello_1_hash: &Hash) -> Transcript {
        let mut hash = Sha256::new();
        hash.update(&[MESSAGE_HASH, 0, 0, HASH_LEN as u8]);
        hash.update(client_hello_1_hash);
        Transcript { hash }
    }

    /// [`Transcript::after_retry`] for a ClientHello1 that is at hand: `message` is the whole message, with its
    /// 4 byte header, and must be exactly one handshake message (and not a `message_hash`).
    pub fn after_retry_of(client_hello_1: &[u8]) -> Result<Transcript, TranscriptError> {
        check_message(client_hello_1)?;
        Ok(Transcript::after_retry(&sha256(client_hello_1)))
    }

    /// Adds one handshake message: its type, its 24 bit length and its body, and nothing of the record around it.
    pub fn add(&mut self, message: &[u8]) -> Result<(), TranscriptError> {
        check_message(message)?;
        self.hash.update(message);
        Ok(())
    }

    /// The hash of everything added so far. The transcript is not changed and can be added to.
    pub fn hash(&self) -> Hash {
        self.hash.clone().finish()
    }

    /// The hash of everything added so far and then `part`, which may be a piece of a message: what a PSK binder covers is
    /// a ClientHello without its binders (section 4.3.11.2). The transcript is not changed.
    pub fn hash_with(&self, part: &[u8]) -> Hash {
        let mut hash = self.hash.clone();
        hash.update(part);
        hash.finish()
    }
}

impl Default for Transcript {
    fn default() -> Transcript {
        Transcript::new()
    }
}

/// One whole handshake message, and not `message_hash`.
fn check_message(message: &[u8]) -> Result<(), TranscriptError> {
    let Some(body) = message.len().checked_sub(MESSAGE_HEADER) else {
        return Err(TranscriptError::NotOneMessage);
    };
    let declared = (usize::from(message[1]) << 16) | (usize::from(message[2]) << 8) | usize::from(message[3]);
    if declared != body {
        return Err(TranscriptError::NotOneMessage);
    }
    if message[0] == MESSAGE_HASH {
        return Err(TranscriptError::MessageHashType);
    }
    Ok(())
}

/// The key that one session leaves to the next (RFC 9846 section 4.7.1). It is made by [`ResumptionSecret::psk`] and, on a
/// server, read back out of a ticket that it sealed itself.
pub struct Psk([u8; HASH_LEN]);

impl Psk {
    /// The key that was in a ticket.
    pub(crate) fn from_bytes(bytes: [u8; HASH_LEN]) -> Psk {
        Psk(bytes)
    }

    /// The bytes, to be sealed in a ticket.
    pub(crate) fn bytes(&self) -> &[u8; HASH_LEN] {
        &self.0
    }
}

/// The secret that starts the schedule: `HKDF-Extract(0, PSK)`, with 32 zero bytes for a handshake that has no PSK.
pub struct EarlySecret([u8; HASH_LEN]);

impl EarlySecret {
    /// The early secret of a handshake without a PSK.
    pub fn without_psk() -> EarlySecret {
        EarlySecret(extract(&[0u8; HASH_LEN], &[0u8; HASH_LEN]))
    }

    /// The early secret of a handshake that resumes a session.
    pub fn with_psk(psk: &Psk) -> EarlySecret {
        EarlySecret(extract(&[0u8; HASH_LEN], &psk.0))
    }

    /// The key of the binder of a resumption PSK (section 4.3.11.2). It is used as the key of a Finished is.
    pub fn binder_key(&self) -> FinishedKey {
        TrafficSecret(derive_secret(&self.0, RESUMPTION_BINDER, &empty_hash())).finished_key()
    }

    /// Mixes in the shared secret of the key exchange (32 bytes for X25519 and for P-256) and gives the handshake
    /// secret. The early secret is used up.
    ///
    /// The caller must have refused an all-zero X25519 result before: RFC 9846 section 7.4.2 says an
    /// implementation "MUST check whether the computed Diffie-Hellman shared secret is the all-zero value and
    /// abort if so" (RFC 7748 section 6.1). `crypto::x25519::shared_secret` does that and returns
    /// `Error::LowOrderPoint`, and a secret that comes from anywhere else has to pass the same check. This
    /// function does not look at the value.
    pub fn into_handshake(self, shared_secret: &[u8; HASH_LEN]) -> HandshakeSecret {
        let salt = derive_secret(&self.0, DERIVED, &empty_hash());
        HandshakeSecret(extract(&salt, shared_secret))
    }
}

/// The secret of the handshake, which the handshake traffic secrets come from.
pub struct HandshakeSecret([u8; HASH_LEN]);

impl HandshakeSecret {
    /// `client_handshake_traffic_secret`: `hash` is the transcript hash from ClientHello to ServerHello.
    pub fn client_traffic(&self, hash: &Hash) -> TrafficSecret {
        TrafficSecret(derive_secret(&self.0, CLIENT_HANDSHAKE_TRAFFIC, hash))
    }

    /// `server_handshake_traffic_secret`: `hash` is the transcript hash from ClientHello to ServerHello.
    pub fn server_traffic(&self, hash: &Hash) -> TrafficSecret {
        TrafficSecret(derive_secret(&self.0, SERVER_HANDSHAKE_TRAFFIC, hash))
    }

    /// The main secret. The handshake secret is used up.
    pub fn into_main(self) -> MainSecret {
        let salt = derive_secret(&self.0, DERIVED, &empty_hash());
        MainSecret(extract(&salt, &[0u8; HASH_LEN]))
    }
}

/// The main secret ("master" in the labels), which the application traffic secrets come from.
pub struct MainSecret([u8; HASH_LEN]);

impl MainSecret {
    /// `client_application_traffic_secret_0`: `hash` is the transcript hash from ClientHello to the server's
    /// Finished.
    pub fn client_traffic(&self, hash: &Hash) -> TrafficSecret {
        TrafficSecret(derive_secret(&self.0, CLIENT_APPLICATION_TRAFFIC, hash))
    }

    /// `server_application_traffic_secret_0`: `hash` is the transcript hash from ClientHello to the server's
    /// Finished.
    pub fn server_traffic(&self, hash: &Hash) -> TrafficSecret {
        TrafficSecret(derive_secret(&self.0, SERVER_APPLICATION_TRAFFIC, hash))
    }

    /// `resumption_main_secret`: `hash` is the transcript hash from ClientHello to the client's Finished.
    pub fn resumption(&self, hash: &Hash) -> ResumptionSecret {
        ResumptionSecret(derive_secret(&self.0, RESUMPTION_MASTER, hash))
    }
}

/// The secret that the PSKs of a connection's tickets come from.
pub struct ResumptionSecret([u8; HASH_LEN]);

impl ResumptionSecret {
    /// The PSK of the ticket with this `ticket_nonce` (section 4.7.1), which is at most 255 bytes in the message.
    pub fn psk(&self, nonce: &[u8]) -> Psk {
        let mut psk = [0u8; HASH_LEN];
        expand(&self.0, RESUMPTION, nonce, &mut psk);
        Psk(psk)
    }
}

/// A traffic secret of one side and one phase (handshake, or application data of one generation).
pub struct TrafficSecret([u8; HASH_LEN]);

impl TrafficSecret {
    /// The key and IV of ChaCha20-Poly1305 for the records of this secret (section 7.3). Sequence numbers start at 0
    /// with them.
    pub fn keys(&self) -> Keys {
        let mut key = [0u8; KEY_LEN];
        let mut iv = [0u8; IV_LEN];
        expand(&self.0, KEY, &[], &mut key);
        expand(&self.0, IV, &[], &mut iv);
        Keys { key, iv }
    }

    /// As [`keys`](TrafficSecret::keys), for AES-128-GCM. The length of the output is part of what is hashed, so this
    /// key is not a prefix of the other.
    pub fn aes_128_keys(&self) -> Aes128Keys {
        let mut key = [0u8; AES_128_KEY_LEN];
        let mut iv = [0u8; IV_LEN];
        expand(&self.0, KEY, &[], &mut key);
        expand(&self.0, IV, &[], &mut iv);
        Aes128Keys { key, iv }
    }

    /// The key that signs this side's Finished (section 4.5.3): from the handshake traffic secret.
    pub fn finished_key(&self) -> FinishedKey {
        let mut key = [0u8; HASH_LEN];
        expand(&self.0, FINISHED, &[], &mut key);
        FinishedKey(key)
    }

    /// The traffic secret after a key update (section 7.2). This one is not used up: the caller decides when to
    /// stop using it, and the sequence number of the new keys starts at 0.
    pub fn next(&self) -> TrafficSecret {
        let mut next = [0u8; HASH_LEN];
        expand(&self.0, TRAFFIC_UPDATE, &[], &mut next);
        TrafficSecret(next)
    }

    /// A secret from 32 bytes, for the tests.
    #[cfg(test)]
    pub(crate) fn from_bytes(bytes: [u8; HASH_LEN]) -> TrafficSecret {
        TrafficSecret(bytes)
    }

    /// The 32 bytes: QUIC derives its packet keys from them with labels of its own (RFC 9001 section 5.1).
    pub(crate) fn bytes(&self) -> [u8; HASH_LEN] {
        self.0
    }
}

/// The write key and write IV of one direction and one phase, for ChaCha20-Poly1305.
pub struct Keys {
    pub(crate) key: [u8; KEY_LEN],
    pub(crate) iv: [u8; IV_LEN],
}

/// The write key and write IV of one direction and one phase, for AES-128-GCM.
pub struct Aes128Keys {
    pub(crate) key: [u8; AES_128_KEY_LEN],
    pub(crate) iv: [u8; IV_LEN],
}

/// The key of a side's Finished message.
pub struct FinishedKey([u8; HASH_LEN]);

impl FinishedKey {
    /// `verify_data = HMAC(finished_key, transcript_hash)`, where `hash` is the transcript hash up to but not
    /// including the Finished message itself (section 4.5.3).
    pub fn verify_data(&self, hash: &Hash) -> [u8; HASH_LEN] {
        let mut mac = HmacSha256::new(&self.0);
        mac.update(hash);
        mac.finish()
    }

    /// Whether `given` is the verify data for `hash`: all 32 bytes, compared in constant time. A shorter or
    /// longer `given` is false.
    pub fn verify(&self, hash: &Hash, given: &[u8]) -> bool {
        let mut mac = HmacSha256::new(&self.0);
        mac.update(hash);
        mac.verify(given)
    }
}

macro_rules! no_bytes_in_debug {
    ($($name:ident),*) => {$(
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!(stringify!($name), "(..)"))
            }
        }
    )*};
}

no_bytes_in_debug!(
    Psk, EarlySecret, HandshakeSecret, MainSecret, ResumptionSecret, TrafficSecret, Keys, Aes128Keys, FinishedKey
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rfc8448::ITEMS;
    use crate::rfc8448_vectors::{Trace, TRACE_3, TRACE_4, TRACE_5, TRACE_6, TRACE_7};
    use crate::testing::{unhex, unhex32};
    use crypto::hmac::hmac_sha256;

    const TRACES: [&Trace; 4] = [&TRACE_3, &TRACE_5, &TRACE_6, &TRACE_7];

    /// `Transcript-Hash` by its definition: SHA-256 of the messages one after the other.
    fn hash_of(messages: &[Vec<u8>]) -> Hash {
        sha256(&messages.concat())
    }

    /// The handshake messages of a trace in the order of the transcript, each with its name: the handshake
    /// records of the section in `rfc8448.rs`, cut into messages by their headers. A NewSessionTicket (type 4)
    /// comes after the handshake and is not in the transcript. The hellos of a retry are `ClientHello1`,
    /// `HelloRetryRequest` and `ClientHello2` (section 5), and a Certificate, CertificateVerify or Finished is
    /// named for the side that sent it.
    fn messages(trace: &Trace) -> Vec<(String, Vec<u8>)> {
        let mut out: Vec<(String, Vec<u8>)> = Vec::new();
        let retry = trace.section == 5;
        for item in ITEMS.iter().filter(|i| i.section == trace.section && i.kind == "handshake") {
            let mut rest = &unhex(item.payload)[..];
            while !rest.is_empty() {
                let length = (usize::from(rest[1]) << 16) | (usize::from(rest[2]) << 8) | usize::from(rest[3]);
                let (message, after) = rest.split_at(4 + length);
                rest = after;
                let side = if item.from == "client" { "client" } else { "server" };
                let hellos = out.iter().filter(|(n, _)| n.starts_with("ClientHello")).count();
                let name = match message[0] {
                    1 if retry => format!("ClientHello{}", hellos + 1),
                    1 => "ClientHello".to_string(),
                    2 if retry && hellos == 1 => "HelloRetryRequest".to_string(),
                    2 => "ServerHello".to_string(),
                    4 => continue,
                    8 => "EncryptedExtensions".to_string(),
                    13 => "CertificateRequest".to_string(),
                    11 => format!("{side} Certificate"),
                    15 => format!("{side} CertificateVerify"),
                    20 => format!("{side} Finished"),
                    other => panic!("{}: a message of type {other}", trace.name),
                };
                out.push((name, message.to_vec()));
            }
        }
        out
    }

    /// The messages of a trace by name.
    fn message(trace: &Trace, name: &str) -> Vec<u8> {
        let found = messages(trace).into_iter().find(|(n, _)| n == name);
        found.unwrap_or_else(|| panic!("{} has no {name}", trace.name)).1
    }

    fn has(trace: &Trace, name: &str) -> bool {
        messages(trace).iter().any(|(n, _)| n == name)
    }

    /// The messages from the start to the one called `last`, as the transcript has them. After a
    /// HelloRetryRequest, ClientHello1 is the `message_hash` message.
    fn up_to(trace: &Trace, last: &str) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        for (name, bytes) in messages(trace) {
            if name == "ClientHello1" {
                out.push([&[254u8, 0, 0, 32][..], &sha256(&bytes)].concat());
            } else {
                out.push(bytes);
            }
            if name == last {
                return out;
            }
        }
        panic!("{} has no {last}", trace.name);
    }

    #[test]
    fn the_secrets_match_rfc_8448_and_an_independent_implementation() {
        for trace in TRACES {
            let name = trace.name;
            let early = EarlySecret::without_psk();
            assert_eq!(early.0, unhex32(trace.early), "{name}: early secret");
            let derived = derive_secret(&early.0, DERIVED, &empty_hash());
            assert_eq!(derived, unhex32(trace.derived_for_handshake), "{name}: derived");
            let handshake = early.into_handshake(&unhex32(trace.ecdhe));
            assert_eq!(handshake.0, unhex32(trace.handshake), "{name}: handshake secret");
            let hash = unhex32(trace.hash_to_server_hello);
            let client = handshake.client_traffic(&hash);
            assert_eq!(client.0, unhex32(trace.client_handshake_traffic), "{name}: c hs traffic");
            let server = handshake.server_traffic(&hash);
            assert_eq!(server.0, unhex32(trace.server_handshake_traffic), "{name}: s hs traffic");
            let derived = derive_secret(&handshake.0, DERIVED, &empty_hash());
            assert_eq!(derived, unhex32(trace.derived_for_main), "{name}: derived");
            let main = handshake.into_main();
            assert_eq!(main.0, unhex32(trace.main), "{name}: main secret");
            let hash = unhex32(trace.hash_to_server_finished);
            assert_eq!(main.client_traffic(&hash).0, unhex32(trace.client_application_traffic), "{name}: c ap traffic");
            assert_eq!(main.server_traffic(&hash).0, unhex32(trace.server_application_traffic), "{name}: s ap traffic");
        }
        // The same chain with made-up inputs (a second implementation in Python): shared secret 100..131, and
        // two made-up transcript hashes.
        let early = EarlySecret::without_psk();
        let shared = unhex32("6465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f80818283");
        let handshake = early.into_handshake(&shared);
        assert_eq!(handshake.0, unhex32("8476b20ec304f74c4922ea9dbaef5f2be9eddf9b5affed2950cda9614cc2baad"));
        let one = sha256(b"hello transcript one");
        let client = unhex32("ee0d0d4ce82b6a6b6174bec9740d75b2605862aa38d5a91a28161f8fb1b5b289");
        assert_eq!(handshake.client_traffic(&one).0, client);
        let server = unhex32("4e75d6bbfeeff6c3480fdbf9ab22652d5d1636beb34cebd5add38c4f48827993");
        assert_eq!(handshake.server_traffic(&one).0, server);
        let main = handshake.into_main();
        assert_eq!(main.0, unhex32("fc6baf7fb2e361288f8ea67f4ba07675de9f697ed4e203e526984e099f751880"));
        let two = sha256(b"hello transcript two");
        let client = unhex32("720f8046fa9f7bf8045b3ad5d2a179d0379f549bc2e2b654b7e115f5a8640dac");
        assert_eq!(main.client_traffic(&two).0, client);
        let server = unhex32("d93644ad79f663817315f8ad0311fcc9f8d13eee3a0d9ff7a2b5d78e31fa65a5");
        assert_eq!(main.server_traffic(&two).0, server);
    }

    #[test]
    fn the_resumption_of_rfc_8448_section_4_from_the_ticket_to_the_main_secret() {
        // the ticket is made at the end of section 3, whose main secret and messages are at hand
        let whole = hash_of(&up_to(&TRACE_3, "client Finished"));
        assert_eq!(whole, unhex32(TRACE_4.hash_to_client_finished));
        let resumption = MainSecret(unhex32(TRACE_3.main)).resumption(&whole);
        assert_eq!(resumption.0, unhex32(TRACE_4.resumption));
        let psk = resumption.psk(&unhex(TRACE_4.nonce));
        assert_eq!(psk.0, unhex32(TRACE_4.psk));
        assert_ne!(resumption.psk(&[0, 1]).0, psk.0, "each ticket of a connection has its own key");
        let early = EarlySecret::with_psk(&psk);
        assert_eq!(early.0, unhex32(TRACE_4.early));
        assert_eq!(derive_secret(&early.0, RESUMPTION_BINDER, &empty_hash()), unhex32(TRACE_4.binder_key));
        let key = early.binder_key();
        assert_eq!(key.0, unhex32(TRACE_4.binder_finished_key));
        // the binder covers the hello without its last 35 bytes: the list's length, the binder's length and the binder
        let hello = ITEMS.iter().find(|i| i.section == 4 && i.kind == "handshake" && i.from == "client").expect("a hello");
        let hello = unhex(hello.payload);
        let hash = Transcript::new().hash_with(&hello[..hello.len() - 35]);
        assert_eq!(hash, unhex32(TRACE_4.binder_hash));
        assert_eq!(key.verify_data(&hash), unhex32(TRACE_4.binder));
        assert_eq!(hello[hello.len() - 32..], unhex32(TRACE_4.binder), "the RFC's message");
        // and the rest of the schedule stands on the PSK
        assert_eq!(derive_secret(&early.0, DERIVED, &empty_hash()), unhex32(TRACE_4.derived_for_handshake));
        let handshake = early.into_handshake(&unhex32(TRACE_4.ecdhe));
        assert_eq!(handshake.0, unhex32(TRACE_4.handshake));
        let hash = unhex32(TRACE_4.hash_to_server_hello);
        assert_eq!(handshake.client_traffic(&hash).0, unhex32(TRACE_4.client_handshake_traffic));
        assert_eq!(handshake.server_traffic(&hash).0, unhex32(TRACE_4.server_handshake_traffic));
        assert_eq!(handshake.into_main().0, unhex32(TRACE_4.main));
    }

    #[test]
    fn a_part_of_a_message_is_hashed_after_what_was_added_and_leaves_no_trace() {
        let (first, retry) = (message_of(1, &[1; 50]), message_of(2, &[2; 60]));
        let mut transcript = Transcript::after_retry_of(&first).expect("one message");
        transcript.add(&retry).expect("one message");
        let before = transcript.hash();
        let want = sha256(&[&[254u8, 0, 0, 32][..], &sha256(&first), &retry, b"half a mess"].concat());
        assert_eq!(transcript.hash_with(b"half a mess"), want);
        assert_eq!(transcript.hash(), before);
        assert_eq!(transcript.hash_with(&[]), before);
    }

    #[test]
    fn transcripts_hash_to_the_values_of_rfc_8448_and_the_retry_to_an_independent_implementation() {
        for trace in TRACES {
            let name = trace.name;
            let mut transcript = if has(trace, "ClientHello1") {
                Transcript::after_retry_of(&message(trace, "ClientHello1")).expect("one message")
            } else {
                Transcript::new()
            };
            let first = if has(trace, "ClientHello1") { "HelloRetryRequest" } else { "ClientHello" };
            let mut order = vec![first];
            if has(trace, "ClientHello1") {
                order.push("ClientHello2");
            }
            order.push("ServerHello");
            for label in order {
                transcript.add(&message(trace, label)).expect("one message");
            }
            let to_server_hello = hex_of(&transcript.hash());
            assert_eq!(to_server_hello, trace.hash_to_server_hello, "{name}: ClientHello..ServerHello");
            // The same by the definition: the messages, joined, with message_hash for ClientHello1.
            let by_definition = hash_of(&up_to(trace, "ServerHello"));
            assert_eq!(by_definition, unhex32(trace.hash_to_server_hello), "{name}: by definition");
            let flight = ["EncryptedExtensions", "CertificateRequest", "server Certificate"];
            for label in flight.iter().chain(&["server CertificateVerify", "server Finished"]) {
                if has(trace, label) {
                    transcript.add(&message(trace, label)).expect("one message");
                }
            }
            assert_eq!(hex_of(&transcript.hash()), trace.hash_to_server_finished, "{name}: to server Finished");
            let by_definition = hash_of(&up_to(trace, "server Finished"));
            assert_eq!(by_definition, unhex32(trace.hash_to_server_finished), "{name}: by definition");
        }
        // A second implementation in Python (`hmac`, `hashlib`):
        // Hash(message_hash header || Hash(ClientHello1) || HelloRetryRequest || ClientHello2).
        let ch1 = message_of(1, &[b'a'; 10]);
        let hrr = message_of(2, &[b'b'; 20]);
        let ch2 = message_of(1, &[b'c'; 30]);
        let want = unhex32("e9640e410b6611ef2ad679503baa7cf8a2d137d5be923f22a69a32e16784e400");
        assert_eq!(sha256(&ch1), unhex32("bdb82b9c2980b58951df4f477ec831c476f69d8d17b21943aa6b27e8382e0807"));
        let mut from_message = Transcript::after_retry_of(&ch1).expect("one message");
        from_message.add(&hrr).expect("one message");
        from_message.add(&ch2).expect("one message");
        assert_eq!(from_message.hash(), want);
        // A server that kept only the hash gets the same.
        let mut from_hash = Transcript::after_retry(&sha256(&ch1));
        from_hash.add(&hrr).expect("one message");
        from_hash.add(&ch2).expect("one message");
        assert_eq!(from_hash.hash(), want);
        // Without the retry the first ClientHello is hashed as it is, and the hash differs.
        let mut plain = Transcript::new();
        for m in [&ch1, &hrr, &ch2] {
            plain.add(m).expect("one message");
        }
        assert_ne!(plain.hash(), want);
        assert_eq!(plain.hash(), sha256(&[ch1, hrr, ch2].concat()));
    }

    fn hex_of(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn rfc_8448_finished_keys_and_verify_data() {
        for trace in TRACES {
            let name = trace.name;
            let server = TrafficSecret(unhex32(trace.server_handshake_traffic));
            let client = TrafficSecret(unhex32(trace.client_handshake_traffic));
            assert_eq!(server.finished_key().0, unhex32(trace.server_finished_key), "{name}: server finished key");
            assert_eq!(client.finished_key().0, unhex32(trace.client_finished_key), "{name}: client finished key");
            // The server's Finished covers everything before it; the client's, everything before it too.
            let to_certificate_verify = hash_of(&up_to(trace, "server CertificateVerify"));
            let data = server.finished_key().verify_data(&to_certificate_verify);
            assert_eq!(data, unhex32(trace.server_verify_data), "{name}");
            let in_message = message(trace, "server Finished");
            assert_eq!(in_message[4..], unhex32(trace.server_verify_data)[..], "{name}: the RFC's message");
            let client_cv = "client CertificateVerify";
            let last = if has(trace, client_cv) { client_cv } else { "server Finished" };
            let before_client_finished = hash_of(&up_to(trace, last));
            let data = client.finished_key().verify_data(&before_client_finished);
            assert_eq!(data, unhex32(trace.client_verify_data), "{name}");
            let in_message = message(trace, "client Finished");
            assert_eq!(in_message[4..], unhex32(trace.client_verify_data)[..], "{name}: the RFC's message");
        }
    }

    #[test]
    fn rfc_8448_write_ivs_and_keys() {
        // The RFC's traces use AES-128-GCM: the IV is 12 bytes as ours, the key 16 bytes, not 32. The key is made
        // by the same function with another length, so that is what is compared.
        for trace in TRACES {
            for (what, secret, key, iv) in trace.keys {
                let secret = unhex32(secret);
                let mut got_iv = [0u8; IV_LEN];
                expand(&secret, IV, &[], &mut got_iv);
                assert_eq!(got_iv[..], unhex(iv)[..], "{}: {what} iv", trace.name);
                let mut got_key = [0u8; 16];
                expand(&secret, KEY, &[], &mut got_key);
                assert_eq!(got_key[..], unhex(key)[..], "{}: {what} key", trace.name);
            }
        }
    }

    #[test]
    fn keys_and_the_next_secret_match_an_independent_implementation() {
        // Made by a second implementation in Python (`hmac`, `hashlib`), for the secret 00 01 02 .. 1f.
        let secret = TrafficSecret((0u8..32).collect::<Vec<u8>>().try_into().expect("32"));
        let keys = secret.keys();
        assert_eq!(keys.key, unhex32("2ffbc449e87844051c7768f61ffd8ad070830f01ec2c520ef65f08e8296dffa0"));
        assert_eq!(keys.iv[..], unhex("2f41c846a431a163814bcd71")[..]);
        assert_eq!(secret.next().0, unhex32("2cecd0a17506ef5fa73edc062d6e7b5397cf074ec1b4d8f99a120772932f0b45"));
        // The next secret has its own keys, and the one after it again.
        assert_ne!(secret.next().keys().key, keys.key);
        assert_ne!(secret.next().next().0, secret.next().0);
    }

    fn message_of(kind: u8, body: &[u8]) -> Vec<u8> {
        let mut out = vec![kind, (body.len() >> 16) as u8, (body.len() >> 8) as u8, body.len() as u8];
        out.extend_from_slice(body);
        out
    }

    #[test]
    fn reading_the_hash_leaves_the_transcript_to_go_on_and_copies_are_apart() {
        let a = message_of(1, &[1; 100]);
        let b = message_of(2, &[2; 200]);
        let mut transcript = Transcript::new();
        assert_eq!(transcript.hash(), empty_hash());
        transcript.add(&a).expect("one message");
        let after_a = transcript.hash();
        assert_eq!(transcript.hash(), after_a, "reading twice gives the same");
        assert_eq!(after_a, sha256(&a));
        let copy = transcript.clone();
        transcript.add(&b).expect("one message");
        assert_eq!(transcript.hash(), sha256(&[a.clone(), b].concat()));
        assert_eq!(copy.hash(), after_a, "a copy does not see what is added later");
    }

    #[test]
    fn only_one_whole_handshake_message_is_added() {
        let good = message_of(11, &[7; 300]);
        let mut transcript = Transcript::new();
        assert_eq!(transcript.add(&good), Ok(()));
        // A body of more than 65,535 bytes has a length in all three bytes.
        assert_eq!(Transcript::new().add(&message_of(11, &vec![3; 70_000])), Ok(()));
        let before = transcript.hash();
        // No header, a cut header, a length that is too small or too large, a message and a byte more, two messages.
        let mut bad: Vec<Vec<u8>> = vec![vec![], vec![11], vec![11, 0, 0], good[..good.len() - 1].to_vec()];
        bad.push([&good[..], &[0][..]].concat());
        bad.push([good.clone(), good.clone()].concat());
        bad.push(vec![11, 0, 0, 1]);
        bad.push(vec![11, 0, 1, 0, 5]);
        bad.push(vec![11, 1, 0, 0, 5]);
        for m in &bad {
            assert_eq!(transcript.add(m), Err(TranscriptError::NotOneMessage), "{m:?}");
        }
        assert_eq!(transcript.hash(), before, "a refused message left no trace");
        // An empty body is fine when the length says 0.
        assert_eq!(transcript.add(&[24, 0, 0, 0]), Ok(()));
        let kept = transcript.hash();
        // message_hash (254) is made by the transcript only.
        assert_eq!(transcript.add(&message_of(254, &[0; 32])), Err(TranscriptError::MessageHashType));
        assert_eq!(transcript.hash(), kept, "a refused message left no trace");
        let hashed = Transcript::after_retry_of(&message_of(254, &[0; 32]));
        assert_eq!(hashed.err(), Some(TranscriptError::MessageHashType));
        assert_eq!(Transcript::after_retry_of(&[1, 0, 0, 5]).err(), Some(TranscriptError::NotOneMessage));
    }

    #[test]
    fn a_finished_message_is_checked_in_all_32_bytes_and_for_this_hash_only() {
        let key = TrafficSecret((100u8..132).collect::<Vec<u8>>().try_into().expect("32")).finished_key();
        let hash = sha256(b"the handshake so far");
        let good = hmac_sha256(&key.0, &hash);
        assert!(key.verify(&hash, &good));
        for bit in 0..256 {
            let mut bad = good;
            bad[bit / 8] ^= 1 << (bit % 8);
            assert!(!key.verify(&hash, &bad), "bit {bit}");
        }
        assert!(!key.verify(&hash, &good[..31]));
        assert!(!key.verify(&hash, &[&good[..], &[0u8][..]].concat()));
        assert!(!key.verify(&hash, &[]));
        assert!(!key.verify(&sha256(b"another handshake"), &good));
        let other = TrafficSecret([7; 32]).finished_key();
        assert!(!other.verify(&hash, &good));
    }

    #[test]
    fn no_secret_shows_its_bytes() {
        let secret = TrafficSecret([0xAB; 32]);
        let (keys, finished) = (secret.keys(), secret.finished_key());
        let shown = format!("{secret:?} {keys:?} {finished:?} {:?}", EarlySecret::without_psk());
        assert_eq!(shown, "TrafficSecret(..) Keys(..) FinishedKey(..) EarlySecret(..)");
        let shown = format!("{:?} {:?}", Psk([0xAB; 32]), ResumptionSecret([0xAB; 32]));
        assert_eq!(shown, "Psk(..) ResumptionSecret(..)");
    }

    #[test]
    fn every_label_and_context_is_within_what_hkdf_takes() {
        for label in [DERIVED, CLIENT_HANDSHAKE_TRAFFIC, SERVER_HANDSHAKE_TRAFFIC, CLIENT_APPLICATION_TRAFFIC,
                      SERVER_APPLICATION_TRAFFIC, FINISHED, KEY, IV, TRAFFIC_UPDATE,
                      RESUMPTION_BINDER, RESUMPTION_MASTER, RESUMPTION] {
            assert!(label.len() <= hkdf::MAX_LABEL);
            // RFC 9846 section 7.1: a label of 12 bytes or fewer costs no extra hash round.
            assert!(label.len() <= 12, "{}", String::from_utf8_lossy(label));
        }
        assert_eq!((HASH_LEN, KEY_LEN, IV_LEN), (hkdf::HASH_LEN, 32, 12));
    }
}
