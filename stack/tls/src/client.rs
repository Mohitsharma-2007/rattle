//! The client side of one TLS 1.3 connection (RFC 9846) with `TLS_CHACHA20_POLY1305_SHA256` or
//! `TLS_AES_128_GCM_SHA256`, X25519 and P-256 key exchange, as a state machine: bytes in, bytes out, application
//! data both ways. No socket, no clock, no randomness of its own: the caller gives bytes and a [`Random`], and the
//! certificate is judged by a [`CertVerifier`] that the caller must pass in.
//!
//! **This client does not check certificate chains.** It reads the chain and the `CertificateVerify` and hands
//! them, with the name that the caller asked for, to the [`CertVerifier`]; it connects only if that says yes.
//! Nothing in this crate says yes (a verifier that pins one key is in the tests only), and there is no default:
//! until a verifier that builds a path to a trusted root exists, this client is not usable against real servers.
//!
//! ```text
//!   new() -> output()      the ClientHello
//!   receive(bytes) -> RecordLayer -> events -> this machine -> RecordLayer -> output()
//!   read(max)      <- decrypted application data            write(data) -> records
//! ```
//!
//! # What is offered, and what is missing
//!
//! Two suites, `TLS_CHACHA20_POLY1305_SHA256` and `TLS_AES_128_GCM_SHA256` (over QUIC only the first), and two groups:
//! X25519 and secp256r1 (P-256), both in that order of preference. `suite` says why ChaCha20 comes first and why
//! `TLS_AES_256_GCM_SHA384` is missing. The ClientHello has `server_name` (not for an IP address, RFC 6066
//! section 3), `supported_versions` (1.3 only), `supported_groups`, `key_share`, `signature_algorithms` (what the
//! verifier says it can check in a `CertificateVerify`), `signature_algorithms_cert` (what it can check on a
//! certificate, if it says so) and `ALPN` if names were given; no 0-RTT, no client certificate, no
//! compression. A PSK only from [`ClientConnection::resume`].
//!
//! # Resumption (sections 4.3.11 and 4.7.1)
//!
//! Off unless the caller asks. With `ClientConfig::resumption` set, the newest ticket of the server is kept, and
//! `take_session` gives a [`Session`] that `resume` uses up for one new connection: its hello has
//! `psk_key_exchange_modes` with `psk_dhe_ke` alone and `pre_shared_key` as its last extension, and always the key
//! shares of a full handshake, so the server may answer with either. Every hello of such a client has the modes,
//! also the first, since a server gives no ticket to a client that names none (section 4.3.9). The rules:
//!
//! - A session is its configuration: the name, the verifier and the protocols of the connection that it came from
//!   are in it, and `resume` takes no others.
//! - Before it is offered, the ticket's age is checked: under its lifetime, 7 days at most, by the clock of the
//!   configuration and also by the time that this process has counted since the ticket came. A session ends 7 days
//!   after its full handshake, by the same two measures, whatever tickets came on resumed connections since: the
//!   certificate has to be shown again. So a clock that was set back gains no more than the time that the machine
//!   slept, which the process may not count. And the verifier is asked whether it still takes the certificates of the
//!   first handshake for the name (`CertVerifier::verify_again`: by default no). So no session outlives its certificate.
//! - The server takes it with `pre_shared_key` 0 and a `key_share`. Without the share (`psk_ke`), with another index or
//!   with a suite of another hash: `illegal_parameter`. A server that does not take it sends its certificates, and the
//!   handshake is a full one, judged as any other.
//! - The second hello, after a HelloRetryRequest, is an offer of its own: the session is checked again, the age is the
//!   one that the ticket has then, and the binder is over the first hello and the request too. A session that may not
//!   be offered any more is left out, and the handshake goes on as a full one.
//! - A resumed handshake has no `Certificate`: the server shows that it is the one of the session by its `Finished`,
//!   which stands on the PSK. The connection remembers the certificates of the session's first handshake.
//! - No early data is sent, and none is taken. Nothing is resumed over QUIC.
//!
//! **Both groups get a key share in the first hello** (section 4.3.8, 4.2.8 of RFC 8446, allows as many shares as
//! supported groups, in the order of `supported_groups`): X25519 with 32 bytes and secp256r1 with 65. A server that
//! does only one of them, such as PostgreSQL before 18, which has one group and by default `prime256v1`, answers the
//! first hello and no round trip is lost; a HelloRetryRequest costs one, and the cost here is 69 bytes more and one
//! more key made. The P-256 key is made from the same [`Random`] as the rest (a candidate that is 0 or at least the
//! group order is replaced by the next 32 bytes, FIPS 186-5 appendix A.2.2). A server's share for secp256r1 is checked
//! by `crypto::ecdh_p256` (65 bytes, uncompressed, on the curve: `illegal_parameter` otherwise) and the secret is the x
//! coordinate (section 7.4.2).
//! `ClientConfig::ask_for_retry` sends no key share at all, so that the server answers with a HelloRetryRequest
//! (section 4.2.8: allowed), for either group: the way to run that path against a server that would take the
//! first share.
//!
//! # States
//!
//! `WaitServerHello` -> (`HelloRetryRequest`: a second `ClientHello`, once) -> `WaitEncryptedExtensions` ->
//! `WaitCertificate` -> `WaitCertificateVerify` -> `WaitFinished` -> `Connected`; `Failed` from anywhere
//! (Appendix A.1). The client's `Finished` is written when the server's has been checked, before any
//! application data; the dummy `change_cipher_spec` of Appendix E.4 goes before it (the hello has a session id).
//!
//! | State | Message | Result |
//! |---|---|---|
//! | `WaitServerHello` | `ServerHello` | suite, version, session id echo, group and key share checked; keys derived |
//! | `WaitServerHello` | `HelloRetryRequest`, the first | a second hello with a share for that group and the cookie |
//! | `WaitServerHello` | a second `HelloRetryRequest` | `unexpected_message` (section 4.1.4) |
//! | `WaitServerHello` | a request that asks for nothing, or for a group not offered or sent | `illegal_parameter` |
//! | `WaitEncryptedExtensions` | `EncryptedExtensions` | ALPN kept; another extension: `unsupported_extension` |
//! | `WaitCertificate` | `Certificate` | a context: `illegal_parameter`; entry extensions: `unsupported_extension` |
//! | `WaitCertificate` | `Certificate` with no certificate | `decode_error` |
//! | `WaitCertificateVerify` | `CertificateVerify` | scheme not offered: `illegal_parameter`; the verifier's alert |
//! | `WaitFinished` | `Finished`, right `verify_data` | `Connected`; our `Finished` is written |
//! | `WaitFinished` | `Finished` with a wrong value | `decrypt_error` |
//! | any other state | any other handshake message | `unexpected_message` |
//! | `Connected` | `KeyUpdate`, 0 or 1 | new read keys; an answer (once) if 1 |
//! | `Connected` | `NewSessionTicket` | dropped unread, or kept with `ClientConfig::resumption` (one that does not parse: `decode_error`) |
//! | `WaitServerHello` | `ServerHello` that takes the PSK of `resume` | as above, and then `WaitEncryptedExtensions` -> `WaitFinished`: no certificates |
//! | `WaitServerHello` | `ServerHello` with a PSK that was not offered / another index than 0, or no `key_share` with it | `unsupported_extension` / `illegal_parameter` |
//! | `Connected` | any other handshake message | `unexpected_message` |
//! | any | a protected `close_notify` | the peer's end |
//! | any | any other alert, protected or not | `Failed` with that alert; none is sent back |
//!
//! The verifier's refusals become alerts as `CertError::alert` says (sections 6.2 and 4.4.2.4). A server that
//! chooses a suite, a group or a signature scheme that was not offered is `illegal_parameter`, and so is one
//! whose ServerHello names another suite than its HelloRetryRequest did (sections 4.1.3, 4.1.4,
//! 4.2.8 and 4.4.3).
//!
//! # Bounds
//!
//! The same as `connection`: one record and one handshake message (`limits.max_message`) in the record layer;
//! `read` and `write` queues; at most `max_ignored` records that carry nothing in a row; at most
//! `max_key_updates` `KeyUpdate` messages in a row with no data. The chain is kept as it came, at most one
//! message long. Every sum is of constants below 2^20 and of lengths of buffers that exist, in `usize`.
//!
//! Nothing here branches on a secret value. The `Finished` check is `FinishedKey::verify`, constant time; the
//! all-zero X25519 result is refused by `crypto::x25519::shared_secret` and the P-256 result by
//! `crypto::ecdh_p256::SecretKey::shared_secret` (section 7.4.2).
//!
//! Status: plain Rust, tested against a server written for the tests, `ServerConnection`, the traces of RFC 8448
//! and `openssl s_server`. Not proved, no outside review.

use std::collections::VecDeque;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Instant;

pub use crate::connection::Failed;
use crate::connection::{Limits, Random, Truncated};
use crate::error::{Alert, AlertDescription, Error, Result};
use crate::extension::{self, Extension, KeyShareEntry, types};
use crate::handshake::{self, Message, types as handshake_types};
use crate::quic::Layer;
use crate::reader::Writer;
use crate::recordlayer::{Event, RecordLayer};
use crate::schedule::{EarlySecret, HandshakeSecret, Psk, ResumptionSecret, TrafficSecret, Transcript};
use crate::server::{self, ServerHello, ServerKeyShare};
use crate::suite::{HashAlgorithm, Suite};
use crate::ticket::{Clock, NewSessionTicket, MAX_LIFETIME};

/// The suite that is offered first.
pub const CIPHER_SUITE: u16 = 0x1303;
/// X25519, the group of preference.
pub const GROUP: u16 = 0x001d;
/// secp256r1 (P-256): the group that RFC 9846 section 9.1 makes a MUST, and the one of PostgreSQL before 18.
pub const SECP256R1: u16 = 0x0017;
/// The groups that are offered in `supported_groups`, in the order of preference, and the order of the shares.
const GROUPS: [u16; 2] = [GROUP, SECP256R1];
/// How many candidates for a P-256 secret to take before the random source counts as broken.
const P256_CANDIDATES: usize = 64;
const TLS_1_2: u16 = 0x0303;
const TLS_1_3: u16 = 0x0304;
/// `ecdsa_secp256r1_sha256`, the one signature scheme that `crypto` can verify so far.
pub const ECDSA_SECP256R1_SHA256: u16 = 0x0403;

/// The most application bytes in a record (section 5.1).
const MAX_RECORD: usize = 1 << 14;
/// The longest ticket that is kept: it goes into a hello, which has to fit into what a server reads.
const MAX_TICKET: usize = 1 << 14;
/// The longest that a session is resumed after its full handshake, in milliseconds: the 7 days that one ticket may
/// be kept (section 4.7.1). A server may give a new ticket on each resumed connection; they do not add up.
const LONGEST_SESSION: u64 = MAX_LIFETIME as u64 * 1000;
/// What the binders of a hello with one PSK take at its end: the length of the list, that of the binder, the binder.
const BINDERS_LEN: usize = 2 + 1 + crate::schedule::HASH_LEN;
/// Section 4.7.3: the epoch of a write key "MUST NOT" pass 2^48 - 1.
const MAX_EPOCH: u64 = (1 << 48) - 1;

/// The name that the caller wants to reach, and that the certificate has to be for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServerName {
    /// A host name: ASCII letters, digits, `-` and `_` in labels; sent in `server_name`.
    Dns(String),
    /// An address: not sent (RFC 6066 section 3: literal addresses are not allowed), but checked.
    Ip(IpAddr),
}

/// A connection could not be started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartError {
    NoRandom,
    /// The configuration cannot be written as a ClientHello; the text says why.
    BadConfig(&'static str),
}

/// The text is neither an address nor a host name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NameError;

impl ServerName {
    /// An address if the text is one, else a host name (checked as `server_name` is).
    pub fn parse(text: &str) -> std::result::Result<ServerName, NameError> {
        if let Ok(ip) = text.parse::<IpAddr>() {
            return Ok(ServerName::Ip(ip));
        }
        if extension::write_server_name(text).is_err() {
            return Err(NameError);
        }
        Ok(ServerName::Dns(text.to_string()))
    }
}

/// Why a certificate was refused. Each has the alert that goes with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CertError {
    /// Malformed, or not usable (a CA rule broken, a wrong key usage, a chain too long).
    Bad,
    /// A good certificate, but not for the name that the caller asked for.
    NotForName,
    /// A kind of certificate or key that the verifier does not take.
    Unsupported,
    Expired,
    /// No path to a trusted root.
    UnknownIssuer,
    /// The `CertificateVerify` signature is wrong.
    BadSignature,
    /// Anything else.
    Unknown,
}

impl CertError {
    /// The alert for the refusal (sections 4.4.2.4 and 6.2).
    pub fn alert(self) -> AlertDescription {
        match self {
            CertError::Bad | CertError::NotForName => AlertDescription::BadCertificate,
            CertError::Unsupported => AlertDescription::UnsupportedCertificate,
            CertError::Expired => AlertDescription::CertificateExpired,
            CertError::UnknownIssuer => AlertDescription::UnknownCa,
            CertError::BadSignature => AlertDescription::DecryptError,
            CertError::Unknown => AlertDescription::CertificateUnknown,
        }
    }

    pub(crate) fn reason(self) -> &'static str {
        match self {
            CertError::Bad => "the verifier refused the certificate",
            CertError::NotForName => "the certificate is not valid for the name that was asked for",
            CertError::Unsupported => "the verifier does not take this certificate",
            CertError::Expired => "a certificate in the chain has expired or is not valid yet",
            CertError::UnknownIssuer => "the certificate has no path to a trusted root",
            CertError::BadSignature => "the CertificateVerify signature is wrong",
            CertError::Unknown => "the verifier refused the certificate for another reason",
        }
    }
}

/// What the server presented, for the verifier to judge.
#[derive(Clone, Copy, Debug)]
pub struct Presented<'a> {
    /// The `Certificate` message's list, DER, the server's own first.
    pub chain: &'a [&'a [u8]],
    /// What the caller asked for.
    pub name: &'a ServerName,
    /// The `SignatureScheme` of `CertificateVerify`; it is one of `CertVerifier::schemes`.
    pub scheme: u16,
    pub signature: &'a [u8],
    /// The bytes that the signature is over (section 4.4.3): 64 spaces, the context string, a zero byte and the
    /// transcript hash up to the `Certificate`. The key of the first certificate must have signed them.
    pub signed: &'a [u8],
}

/// Judges a certificate chain and the signature that proves the server holds its key. The handshake goes on
/// only if `verify` says `Ok`; there is no verifier that this crate supplies.
pub trait CertVerifier: Send + Sync {
    /// The signature schemes that `verify` can check, in the order of preference: they go into
    /// `signature_algorithms`, and a `CertificateVerify` with another scheme is refused before `verify` runs.
    fn schemes(&self) -> &[u16];
    /// The schemes that `verify` can check on the certificates of the chain, for `signature_algorithms_cert`. They
    /// differ from `schemes`: TLS 1.3 takes no PKCS#1 v1.5 signature in a `CertificateVerify`, and most chains have
    /// them. If the list is empty (as here), the extension is not sent, and by RFC 8446 section 4.2.3 `schemes`
    /// then speaks for the certificates too, so that a strict server may end the handshake.
    fn certificate_schemes(&self) -> &[u16] {
        &[]
    }
    /// Both the chain (to a root, for the name) and the signature over `presented.signed`: neither is done
    /// anywhere else.
    fn verify(&self, presented: &Presented<'_>) -> std::result::Result<(), CertError>;
    /// Whether `chain`, which `verify` took for `name` in an earlier handshake, would still be taken now: asked before
    /// each hello that offers a session for resumption, where the server presents no certificate again. The chain (to a
    /// root, for the name, at this time) and no signature: there is none. A session is offered only on `Ok`, so that none
    /// outlives its certificate or a change of the roots. The default says no: a verifier that was not written with
    /// resumption in mind resumes nothing.
    fn verify_again(&self, _chain: &[&[u8]], _name: &ServerName) -> std::result::Result<(), CertError> {
        Err(CertError::Unknown)
    }
}

/// What every connection of a client shares. There is no `Default`: a verifier has to be named.
pub struct ClientConfig {
    pub server_name: ServerName,
    /// The protocol names to offer, preferred first. Empty: no ALPN extension.
    pub alpn: Vec<Vec<u8>>,
    pub verifier: Box<dyn CertVerifier>,
    pub limits: Limits,
    /// Send no key share, so that the server must send a HelloRetryRequest.
    pub ask_for_retry: bool,
    /// With `Some`, the tickets that the server sends are kept, for `take_session` and `resume`; the clock says how old
    /// one is (`ticket::SystemClock` is the system's). `None`: tickets are dropped unread, and nothing is resumed.
    pub resumption: Option<Box<dyn Clock>>,
}

impl ClientConfig {
    pub fn new(server_name: ServerName, verifier: Box<dyn CertVerifier>) -> ClientConfig {
        let (alpn, limits) = (Vec::new(), Limits::default());
        ClientConfig { server_name, alpn, verifier, limits, ask_for_retry: false, resumption: None }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Handshaking,
    Connected {
        alpn: Option<Vec<u8>>,
    },
    /// A `close_notify` has been received or sent.
    Closing,
    Failed(Failed),
}

/// The secrets of the handshake phase.
struct Flight {
    handshake: HandshakeSecret,
    client: TrafficSecret,
    server: TrafficSecret,
}

/// A session that can be resumed once: what a connection learned from a ticket of its server, with the configuration
/// that the server's certificate was judged under. [`ClientConnection::take_session`] gives it and
/// [`ClientConnection::resume`] uses it up. It cannot be copied, and there is no way to use it with another name,
/// verifier or list of protocols than those of its first connection: they are in it.
///
/// It holds a key of the session. Keep it in memory, and no longer than the program runs.
pub struct Session {
    config: Arc<ClientConfig>,
    psk: Psk,
    ticket: Vec<u8>,
    age_add: u32,
    /// How long the ticket may be used, in milliseconds, and when it came, by the clock of the configuration and
    /// by the clock of this process, which cannot be set back.
    lifetime: u64,
    received: u64,
    received_at: Instant,
    /// When the full handshake of the session was done, by the same two clocks.
    first: u64,
    first_at: Instant,
    hash: HashAlgorithm,
    /// The certificates of the server, as the full handshake of the session had them.
    chain: Vec<Vec<u8>>,
}

impl Session {
    /// What to put into a hello, if the session may be offered now: the ticket is not too old, the session did not
    /// begin more than 7 days ago however many tickets it has had since, and the verifier still takes the chain for
    /// the name.
    fn into_offer(self) -> Option<Offer> {
        let now = self.config.resumption.as_ref()?.now()?;
        let age = now.checked_sub(self.received).filter(|age| *age < self.lifetime)?;
        // A clock that was set back makes that age too small. What this process has counted since the ticket came
        // cannot go back (it may stand still while the machine sleeps, so it is not the only measure).
        if self.received_at.elapsed().as_millis() >= u128::from(self.lifetime) {
            return None;
        }
        now.checked_sub(self.first).filter(|age| *age < LONGEST_SESSION)?;
        // The same for the session: its newest ticket may have come long after its full handshake.
        if self.first_at.elapsed().as_millis() >= u128::from(LONGEST_SESSION) {
            return None;
        }
        let chain: Vec<&[u8]> = self.chain.iter().map(|c| &c[..]).collect();
        self.config.verifier.verify_again(&chain, &self.config.server_name).ok()?;
        // Section 4.3.11.1: the age in milliseconds plus `ticket_age_add`, modulo 2^32. (A lifetime is at most 7 days,
        // which is under 2^32 milliseconds.)
        let obfuscated_age = u32::try_from(age).ok()?.wrapping_add(self.age_add);
        Some(Offer { session: self, obfuscated_age })
    }
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Session {{ {:?}, .. }}", self.config.server_name)
    }
}

/// The session that a hello offers to resume, and the age of its ticket in that hello. It is good for one hello:
/// `Session::into_offer` makes it, and is asked again before the next one.
struct Offer {
    session: Session,
    obfuscated_age: u32,
}

/// The newest ticket of the server, as it came.
struct Kept {
    nonce: Vec<u8>,
    ticket: Vec<u8>,
    age_add: u32,
    lifetime: u64,
    received: u64,
    received_at: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    WaitServerHello,
    WaitEncryptedExtensions,
    WaitCertificate,
    WaitCertificateVerify,
    WaitFinished,
    Connected,
}

/// One connection (see the module doc).
pub struct ClientConnection {
    config: Arc<ClientConfig>,
    random: Box<dyn Random>,
    pub(crate) layer: Layer,
    state: State,
    transcript: Transcript,
    queue: VecDeque<u8>,
    ignored: usize,
    // What the first hello said.
    hello: Vec<u8>,
    hello_random: [u8; 32],
    session_id: Vec<u8>,
    /// The suites that a ServerHello may name: those that were offered, and after a HelloRetryRequest only its own.
    suites: Vec<u16>,
    /// The private key of each share that was sent, and its group.
    shares: Vec<([u8; 32], u16)>,
    retried: bool,
    /// Extension types that `EncryptedExtensions` may also carry (for the traces: none in real use).
    also_allowed: Vec<u16>,
    flight: Option<Flight>,
    alpn: Option<Vec<u8>>,
    /// The certificates of the server: of this handshake, or of the one that began the session that was resumed.
    chain: Vec<Vec<u8>>,
    /// The session that the hello offers.
    offer: Option<Offer>,
    /// The server took the session that was offered.
    resumed: bool,
    /// When the session of this connection began, if tickets are kept: at the end of this handshake, or of the full
    /// one that a resumed session goes back to. By the clock of the configuration, and by the clock of this process.
    began: Option<(u64, Instant)>,
    /// What the PSK of a ticket comes from, if tickets are kept.
    resumption: Option<ResumptionSecret>,
    kept: Option<Kept>,
    read_secret: Option<TrafficSecret>,
    write_secret: Option<TrafficSecret>,
    updates_in_row: usize,
    owe_update: bool,
    write_epoch: u64,
    sent_records: u64,
    deaf: bool,
    peer_closed: bool,
    we_closed: bool,
    failed: Option<Failed>,
    from_peer: Option<Alert>,
}

fn internal(reason: &'static str) -> Error {
    Error::internal(reason)
}

fn unexpected(reason: &'static str) -> Error {
    Error::new(AlertDescription::UnexpectedMessage, reason)
}

/// A private key for `group` from the random source: 32 bytes, and for P-256 a number in `1..n`.
fn new_secret(random: &mut dyn Random, group: u16) -> Option<[u8; 32]> {
    for _ in 0..P256_CANDIDATES {
        let mut secret = [0u8; 32];
        random.fill(&mut secret).ok()?;
        if group != SECP256R1 || crypto::ecdh_p256::SecretKey::from_bytes(&secret).is_ok() {
            return Some(secret);
        }
    }
    None
}

/// The public value of the share for `group`, in the order of the shares.
fn public_value(secret: &[u8; 32], group: u16) -> Result<Vec<u8>> {
    match group {
        GROUP => Ok(crypto::x25519::public_key(secret).to_vec()),
        SECP256R1 => crypto::ecdh_p256::SecretKey::from_bytes(secret)
            .map(|key| key.public_key().to_vec())
            .map_err(|_| internal("a P-256 key out of range")),
        _ => Err(internal("a share for a group that is not offered")),
    }
}

/// The ClientHello message (section 4.2.2). `shares` are the public values to send, each with its group,
/// `suites` the cipher suites, `params` the transport parameters of QUIC, `cookie` what a HelloRetryRequest gave.
/// `psk` is a session to offer, with the transcript of what came before this hello: `psk_key_exchange_modes` then has
/// `psk_dhe_ke` and nothing else, `pre_shared_key` is the last extension (section 4.3.11), and its binder is over that
/// transcript and this hello up to the binders (section 4.3.11.2). No `early_data`, ever.
#[allow(clippy::too_many_arguments)]
fn write_hello(
    config: &ClientConfig,
    suites: &[Suite],
    params: Option<&[u8]>,
    random: &[u8; 32],
    session_id: &[u8],
    shares: &[(u16, Vec<u8>)],
    cookie: Option<&[u8]>,
    psk: Option<(&Offer, &Transcript)>,
) -> Result<Vec<u8>> {
    let mut data: Vec<(u16, Vec<u8>)> = Vec::new();
    if let ServerName::Dns(host) = &config.server_name {
        data.push((types::SERVER_NAME, extension::write_server_name(host)?));
    }
    data.push((types::SUPPORTED_VERSIONS, extension::write_supported_versions(&[TLS_1_3])?));
    data.push((types::SUPPORTED_GROUPS, extension::write_u16_list(&GROUPS)?));
    let entries: Vec<KeyShareEntry<'_>> =
        shares.iter().map(|(group, key)| KeyShareEntry { group: *group, key_exchange: &key[..] }).collect();
    data.push((types::KEY_SHARE, extension::write_key_share_client(&entries)?));
    data.push((types::SIGNATURE_ALGORITHMS, extension::write_u16_list(config.verifier.schemes())?));
    if !config.verifier.certificate_schemes().is_empty() {
        let list = extension::write_u16_list(config.verifier.certificate_schemes())?;
        data.push((types::SIGNATURE_ALGORITHMS_CERT, list));
    }
    if !config.alpn.is_empty() {
        let names: Vec<&[u8]> = config.alpn.iter().map(|n| &n[..]).collect();
        data.push((types::ALPN, extension::write_alpn(&names)?));
    }
    if let Some(params) = params {
        data.push((types::QUIC_TRANSPORT_PARAMETERS, params.to_vec()));
    }
    if let Some(cookie) = cookie {
        data.push((types::COOKIE, extension::write_cookie(cookie)?));
    }
    // Section 4.3.9: the modes say how a ticket of this connection could be used, so they go with every hello of a
    // client that keeps tickets, and a server that would have none for us need not send one. (Not over QUIC.)
    if psk.is_some() || (config.resumption.is_some() && params.is_none()) {
        data.push((types::PSK_KEY_EXCHANGE_MODES, extension::write_psk_modes(&[extension::PSK_DHE_KE])?));
    }
    if let Some((offer, _)) = psk {
        // The binder is over the hello, so it is written last: zeros hold its place.
        let binder = [0u8; crate::schedule::HASH_LEN];
        let entry = extension::PskOffer {
            identity: &offer.session.ticket,
            obfuscated_ticket_age: offer.obfuscated_age,
            binder: &binder,
        };
        // Nothing may be pushed after this one.
        data.push((types::PRE_SHARED_KEY, extension::write_offered_psks(&[entry])?));
    }
    let list: Vec<Extension<'_>> = data.iter().map(|(kind, d)| Extension { kind: *kind, data: d }).collect();
    let mut w = Writer::new();
    w.u16(TLS_1_2);
    w.bytes(random);
    w.vec(1, 0, |w| {
        w.bytes(session_id);
        Ok(())
    })?;
    w.vec(2, 2, |w| {
        for suite in suites {
            w.u16(suite.id());
        }
        Ok(())
    })?;
    w.vec(1, 1, |w| {
        w.u8(0);
        Ok(())
    })?;
    extension::write_extensions(&mut w, &list)?;
    let mut hello = handshake::write_message(handshake_types::CLIENT_HELLO, &w.finish())?;
    if let Some((offer, before)) = psk {
        let covered = hello.len().checked_sub(BINDERS_LEN).ok_or_else(|| internal("a hello shorter than its binders"))?;
        let key = EarlySecret::with_psk(&offer.session.psk).binder_key();
        let binder = key.verify_data(&before.hash_with(&hello[..covered]));
        hello[covered + 3..].copy_from_slice(&binder);
    }
    Ok(hello)
}

impl ClientConnection {
    /// A connection whose first hello is in `output`. Fails if the random source does, or if the configuration
    /// cannot be written as a hello (an empty or too long protocol name): then nothing is written.
    pub fn new(
        config: Arc<ClientConfig>,
        random: Box<dyn Random>,
    ) -> std::result::Result<ClientConnection, StartError> {
        let layer = Layer::Records(RecordLayer::new(config.limits.max_message));
        ClientConnection::with_layer(config, random, layer)
    }

    /// A connection to the server of `session`, with the configuration of the connection that the session came from
    /// (its name, verifier and protocols), whose hello offers to resume the session with a fresh key exchange. The
    /// session is used up, whatever follows.
    ///
    /// The session is offered only if its ticket is not too old (by the clock of `ClientConfig::resumption`; a clock
    /// that went back offers nothing) and the verifier still takes the certificates of its first handshake for the
    /// name (`CertVerifier::verify_again`), in a second hello as in the first. Otherwise, and whenever the server does
    /// not take the session, this is an ordinary connection with a full handshake: `is_resumed` says which it was. No
    /// early data is sent.
    pub fn resume(session: Session, random: Box<dyn Random>) -> std::result::Result<ClientConnection, StartError> {
        let config = Arc::clone(&session.config);
        let layer = Layer::Records(RecordLayer::new(config.limits.max_message));
        let offer = session.into_offer();
        ClientConnection::begin(config, random, layer, offer)
    }

    /// The machine over records or, for `quic`, over CRYPTO frames. (Nothing is resumed over QUIC.)
    pub(crate) fn with_layer(
        config: Arc<ClientConfig>,
        random: Box<dyn Random>,
        layer: Layer,
    ) -> std::result::Result<ClientConnection, StartError> {
        ClientConnection::begin(config, random, layer, None)
    }

    fn begin(
        config: Arc<ClientConfig>,
        mut random: Box<dyn Random>,
        layer: Layer,
        offer: Option<Offer>,
    ) -> std::result::Result<ClientConnection, StartError> {
        let mut hello_random = [0u8; 32];
        // RFC 9001 section 8.4: QUIC has no compatibility mode, and so no session id.
        let mut session_id = vec![0u8; if layer.is_quic() { 0 } else { 32 }];
        let mut secret = [0u8; 32];
        for buf in [&mut hello_random[..], &mut session_id[..], &mut secret[..]] {
            random.fill(buf).map_err(|_| StartError::NoRandom)?;
        }
        let mut shares = Vec::new();
        if !config.ask_for_retry {
            shares.push((secret, GROUP));
            shares.push((new_secret(&mut *random, SECP256R1).ok_or(StartError::NoRandom)?, SECP256R1));
        }
        let mut public = Vec::new();
        for (secret, group) in &shares {
            public.push((*group, public_value(secret, *group).map_err(|e| StartError::BadConfig(e.reason()))?));
        }
        let nothing = Transcript::new();
        let psk = offer.as_ref().map(|offer| (offer, &nothing));
        let (suites, params) = (layer.suites(), layer.our_params());
        let hello = write_hello(&config, suites, params, &hello_random, &session_id, &public, None, psk)
            .map_err(|e| StartError::BadConfig(e.reason()))?;
        let suites = layer.suites().iter().map(|suite| suite.id()).collect();
        Ok(ClientConnection::start(config, random, layer, hello, hello_random, session_id, shares, suites, offer))
    }

    #[allow(clippy::too_many_arguments)]
    fn start(
        config: Arc<ClientConfig>,
        random: Box<dyn Random>,
        mut layer: Layer,
        hello: Vec<u8>,
        hello_random: [u8; 32],
        session_id: Vec<u8>,
        shares: Vec<([u8; 32], u16)>,
        suites: Vec<u16>,
        offer: Option<Offer>,
    ) -> ClientConnection {
        // The server may answer with the dummy change_cipher_spec of Appendix E.4 at any point of the handshake.
        layer.set_ccs_window(true);
        let mut transcript = Transcript::new();
        // (a hello that this function made, or the test's: both are whole messages)
        let _ = transcript.add(&hello);
        let _ = layer.write_handshake(&hello);
        ClientConnection {
            config,
            random,
            layer,
            state: State::WaitServerHello,
            transcript,
            queue: VecDeque::new(),
            ignored: 0,
            hello,
            hello_random,
            session_id,
            suites,
            shares,
            retried: false,
            also_allowed: Vec::new(),
            flight: None,
            alpn: None,
            chain: Vec::new(),
            offer,
            resumed: false,
            began: None,
            resumption: None,
            kept: None,
            read_secret: None,
            write_secret: None,
            updates_in_row: 0,
            owe_update: false,
            write_epoch: 0,
            sent_records: 0,
            deaf: false,
            peer_closed: false,
            we_closed: false,
            failed: None,
            from_peer: None,
        }
    }

    /// Bytes from the network, as `ServerConnection::receive`.
    pub fn receive(&mut self, bytes: &[u8]) -> std::result::Result<usize, Failed> {
        let taken = self.receive_bytes(bytes)?;
        // A `KeyUpdate` that asked for an answer is answered once, whatever number of them came, and before any
        // application data of ours (section 4.7.3).
        if self.owe_update {
            if let Err(error) = self.send_update() {
                return Err(self.fail(error));
            }
        }
        Ok(taken)
    }

    fn receive_bytes(&mut self, bytes: &[u8]) -> std::result::Result<usize, Failed> {
        if let Some(failed) = self.failed {
            return Err(failed);
        }
        if self.peer_closed || self.deaf {
            return Ok(bytes.len());
        }
        let limits = self.config.limits;
        let mut at = 0;
        while at < bytes.len() {
            if self.queue.len() >= limits.read_queue || self.layer.output_len() > limits.write_queue {
                break;
            }
            let taken = self.layer.push(&bytes[at..]);
            at += taken;
            loop {
                match self.layer.next() {
                    Ok(None) => break,
                    Ok(Some(event)) => {
                        if let Err(error) = self.on_event(event) {
                            return Err(self.fail(error));
                        }
                        if self.peer_closed {
                            return Ok(bytes.len());
                        }
                    }
                    Err(error) => return Err(self.fail(error)),
                }
            }
            if taken == 0 {
                return Err(self.fail(internal("the record layer took nothing")));
            }
        }
        Ok(at)
    }

    /// The bytes to send to the server: the hello first.
    pub fn output(&mut self) -> Vec<u8> {
        self.layer.take_output()
    }

    /// Up to `max` bytes of application data that have come.
    pub fn read(&mut self, max: usize) -> Vec<u8> {
        let n = max.min(self.queue.len());
        self.queue.drain(..n).collect()
    }

    /// Sends application data; takes what fits (see `ServerConnection::write`), none before `Connected`.
    pub fn write(&mut self, data: &[u8]) -> std::result::Result<usize, Failed> {
        if let Some(failed) = self.failed {
            return Err(failed);
        }
        if self.state != State::Connected || self.we_closed {
            return Ok(0);
        }
        let room = self.config.limits.write_queue.saturating_sub(self.layer.output_len());
        let n = data.len().min(room);
        if n > 0 {
            if self.sent_records >= self.config.limits.rekey_after {
                if let Err(error) = self.send_update() {
                    return Err(self.fail(error));
                }
            }
            if let Err(error) = self.keep_record_limit(n.div_ceil(MAX_RECORD) as u64) {
                return Err(self.fail(error));
            }
            if let Err(error) = self.layer.write_data(&data[..n]) {
                return Err(self.fail(error));
            }
            self.sent_records += n.div_ceil(MAX_RECORD) as u64;
        }
        Ok(n)
    }

    /// Ends our side with a `close_notify`. Before the handshake is done it ends the connection: nothing more is
    /// read.
    pub fn close(&mut self) {
        if self.failed.is_some() || self.we_closed {
            return;
        }
        self.we_closed = true;
        if self.state != State::Connected {
            self.deaf = true;
        }
        // (a write can fail only for a used up sequence number: the connection is over anyway)
        let _ = self.layer.write_alert(Alert::close_notify());
    }

    /// `Ok` only after the peer's `close_notify`: an end of the transport before it is a truncation.
    pub fn end_of_input(&mut self) -> std::result::Result<(), Truncated> {
        if self.peer_closed { Ok(()) } else { Err(Truncated) }
    }

    /// The application protocol that the server chose, once the handshake is done: as `ServerConnection::alpn`.
    pub fn alpn(&self) -> Option<&[u8]> {
        if self.state == State::Connected { self.alpn.as_deref() } else { None }
    }

    /// Whether the handshake resumed a session: the server took the ticket of `resume`, and its certificates are
    /// those of the handshake that began the session. False until the handshake is done.
    pub fn is_resumed(&self) -> bool {
        self.state == State::Connected && self.resumed
    }

    /// The session of the newest ticket that the server sent, to come back with (`resume`), once. `None` before the
    /// handshake is done, after a failure, when no ticket has come since the last call, and always unless
    /// `ClientConfig::resumption` is set. A server sends its tickets after the handshake, so ask when the connection
    /// has read something, or at its end.
    pub fn take_session(&mut self) -> Option<Session> {
        if self.state != State::Connected || self.failed.is_some() || self.chain.is_empty() {
            return None;
        }
        let (first, first_at) = self.began?;
        let psk = self.resumption.as_ref()?.psk(&self.kept.as_ref()?.nonce);
        let kept = self.kept.take()?;
        Some(Session {
            config: Arc::clone(&self.config),
            psk,
            ticket: kept.ticket,
            age_add: kept.age_add,
            lifetime: kept.lifetime,
            received: kept.received,
            received_at: kept.received_at,
            first,
            first_at,
            hash: self.layer.suite().hash(),
            chain: self.chain.clone(),
        })
    }

    /// The certificate that the server presented for itself (DER, the first of its chain), once the handshake is
    /// done: the verifier has taken it, and the server has shown that it holds its key. `None` before that. On a
    /// resumed connection both happened in the handshake that began the session, and this is its certificate.
    pub fn peer_certificate(&self) -> Option<&[u8]> {
        if self.state == State::Connected { self.chain.first().map(|leaf| &leaf[..]) } else { None }
    }

    /// The cipher suite of the connection, once the handshake is done.
    pub fn cipher_suite(&self) -> Option<Suite> {
        (self.state == State::Connected).then(|| self.layer.suite())
    }

    pub fn status(&self) -> Status {
        match (&self.failed, self.state) {
            (Some(failed), _) => Status::Failed(*failed),
            _ if self.peer_closed || self.we_closed => Status::Closing,
            (None, State::Connected) => Status::Connected { alpn: self.alpn.clone() },
            _ => Status::Handshaking,
        }
    }

    fn fail(&mut self, error: Error) -> Failed {
        let from_peer = self.from_peer.is_some();
        let alert = self.from_peer.unwrap_or_else(|| Alert::from_error(&error));
        let failed = Failed { alert, reason: error.reason(), from_peer };
        if !from_peer {
            // (a refusal that the record layer made leaves it usable for writing: see its doc)
            let _ = self.layer.write_alert(alert);
        }
        self.failed = Some(failed);
        failed
    }

    fn on_event(&mut self, event: Event) -> Result<()> {
        match event {
            Event::Ignored => self.ignore(),
            Event::Data(_) if self.state != State::Connected => {
                Err(unexpected("application data before the handshake is done"))
            }
            Event::Data(data) if data.is_empty() => self.ignore(),
            Event::Data(data) => {
                self.ignored = 0;
                self.updates_in_row = 0;
                self.queue.extend(data);
                Ok(())
            }
            Event::UnprotectedAlert(alert) => {
                self.from_peer = Some(alert);
                Err(Error::new(alert.description, "an unprotected alert from the peer"))
            }
            Event::Alert(alert) if alert.description == AlertDescription::CloseNotify => {
                self.peer_closed = true;
                Ok(())
            }
            // Section 6.1: `user_canceled` is followed by a `close_notify`; until it comes, it carries nothing.
            Event::Alert(alert) if alert.description == AlertDescription::UserCanceled => self.ignore(),
            Event::Alert(alert) => {
                self.from_peer = Some(alert);
                Err(Error::new(alert.description, "an alert from the peer"))
            }
            Event::Message(message) => {
                self.ignored = 0;
                self.on_message(message)
            }
        }
    }

    fn ignore(&mut self) -> Result<()> {
        self.ignored += 1;
        if self.ignored > self.config.limits.max_ignored {
            return Err(unexpected("too many records that carry nothing"));
        }
        Ok(())
    }

    pub(crate) fn on_message(&mut self, message: Message) -> Result<()> {
        let kind = message.msg_type();
        match (self.state, kind) {
            (State::WaitServerHello, handshake_types::SERVER_HELLO) => self.on_server_hello(&message),
            (State::WaitEncryptedExtensions, handshake_types::ENCRYPTED_EXTENSIONS) => self.on_extensions(&message),
            (State::WaitCertificate, handshake_types::CERTIFICATE) => self.on_certificate(&message),
            (State::WaitCertificateVerify, handshake_types::CERTIFICATE_VERIFY) => self.on_certificate_verify(&message),
            (State::WaitFinished, handshake_types::FINISHED) => self.on_finished(&message),
            (State::Connected, handshake_types::KEY_UPDATE) => self.on_key_update(&message),
            (State::Connected, handshake_types::NEW_SESSION_TICKET) => self.on_ticket(&message),
            _ => Err(unexpected("a handshake message that this state does not take")),
        }
    }

    fn add(&mut self, message: &Message) -> Result<()> {
        self.transcript.add(message.as_bytes()).map_err(|_| internal("the transcript refused a message"))
    }

    fn on_server_hello(&mut self, message: &Message) -> Result<()> {
        let hello = ServerHello::parse_message(message.as_bytes())?;
        // Section 4.2.1: a server that does not select 1.3 is not talked to; this client has nothing else.
        if hello.selected_version != TLS_1_3 {
            return Err(Error::new(AlertDescription::ProtocolVersion, "the server did not select TLS 1.3"));
        }
        if hello.legacy_session_id_echo != self.session_id {
            return Err(Error::illegal("the session id is not echoed"));
        }
        if !self.suites.contains(&hello.cipher_suite) {
            let reason = "the server chose a cipher suite that was not offered, or not that of its retry request";
            return Err(Error::illegal(reason));
        }
        let suite = Suite::from_id(hello.cipher_suite).ok_or_else(|| internal("a suite that this client lacks"))?;
        if hello.is_hello_retry_request() {
            return self.on_retry(message, &hello);
        }
        // The session that was offered is used up here, taken or not.
        let resumed = match (hello.pre_shared_key, self.offer.take()) {
            (None, _) => None,
            (Some(_), None) => {
                let reason = "a pre_shared_key that was not offered";
                return Err(Error::new(AlertDescription::UnsupportedExtension, reason));
            }
            // Section 4.3.11: one PSK was offered, the first, and the suite must have the hash of its session.
            (Some(0), Some(offer)) if offer.session.hash == suite.hash() => Some(offer.session),
            (Some(_), Some(_)) => {
                return Err(Error::illegal("the server chose a PSK that was not offered, or a suite of another hash"));
            }
        };
        // Only `psk_dhe_ke` was offered (section 4.3.9): a server that takes the PSK and sends no share has chosen a
        // mode without a key exchange.
        if resumed.is_some() && hello.key_share.is_none() {
            return Err(Error::illegal("the server took the PSK without a key exchange, which was not offered"));
        }
        let Some(ServerKeyShare::Entry(entry)) = hello.key_share else {
            return Err(Error::new(AlertDescription::MissingExtension, "no key_share in the ServerHello"));
        };
        if self.shares.is_empty() {
            return Err(Error::illegal("a key share for a group that was not sent"));
        }
        let Some(&(secret, group)) = self.shares.iter().find(|(_, group)| *group == entry.group) else {
            return Err(Error::illegal("the key share is for a group that was not sent"));
        };
        let shared = if group == SECP256R1 {
            // Section 4.3.8.2: 65 bytes of an uncompressed point; `ecdh_p256` refuses what is not on the curve.
            let key =
                crypto::ecdh_p256::SecretKey::from_bytes(&secret).map_err(|_| internal("a P-256 key out of range"))?;
            key.shared_secret(entry.key_exchange)
                .map_err(|_| Error::illegal("the P-256 share is not a point of the curve"))?
        } else {
            let peer: [u8; 32] =
                entry.key_exchange.try_into().map_err(|_| Error::illegal("an X25519 share that is not 32 bytes"))?;
            crypto::x25519::shared_secret(&secret, &peer)
                .map_err(|_| Error::illegal("the X25519 result is all zeros"))?
        };
        self.shares.clear();
        self.add(message)?;
        let early = match resumed {
            Some(session) => {
                // The server is who it was: only the one that sealed the ticket has its key, and its `Finished`
                // will show that it has. Its certificates are those of the session.
                self.chain = session.chain;
                self.began = Some((session.first, session.first_at));
                self.resumed = true;
                EarlySecret::with_psk(&session.psk)
            }
            None => EarlySecret::without_psk(),
        };
        let handshake = early.into_handshake(&shared);
        let hash = self.transcript.hash();
        let (client, server) = (handshake.client_traffic(&hash), handshake.server_traffic(&hash));
        self.layer.set_suite(suite);
        self.layer.set_read_keys(&server)?;
        self.layer.prepare_write_keys(&client);
        self.flight = Some(Flight { handshake, client, server });
        self.state = State::WaitEncryptedExtensions;
        Ok(())
    }

    fn on_retry(&mut self, message: &Message, request: &ServerHello<'_>) -> Result<()> {
        if self.retried {
            return Err(unexpected("a second HelloRetryRequest"));
        }
        let group = match request.key_share {
            Some(ServerKeyShare::Group(group)) => Some(group),
            Some(ServerKeyShare::Entry(_)) => return Err(internal("a retry request with a share entry")),
            None => None,
        };
        // Section 4.1.4: it must change something, and the group must be one that we listed and did not send.
        if let Some(group) = group {
            if !GROUPS.contains(&group) || self.shares.iter().any(|(_, sent)| *sent == group) {
                return Err(Error::illegal("a HelloRetryRequest for a group that is not new and offered"));
            }
        } else if request.cookie.is_none() {
            return Err(Error::illegal("a HelloRetryRequest that asks for nothing"));
        }
        let mut transcript =
            Transcript::after_retry_of(&self.hello).map_err(|_| internal("the transcript refused a ClientHello"))?;
        transcript.add(message.as_bytes()).map_err(|_| internal("the transcript refused a HelloRetryRequest"))?;
        // The share of the second hello: one, for the group asked for (section 4.3.8). A request with only a
        // cookie keeps the shares that were sent.
        if let Some(group) = group {
            let secret = new_secret(&mut *self.random, group).ok_or_else(|| internal("no random bytes"))?;
            self.shares = vec![(secret, group)];
        }
        let mut shares = Vec::new();
        for (secret, group) in &self.shares {
            shares.push((*group, public_value(secret, *group)?));
        }
        // Section 4.3.11: a PSK that does not fit the hash of the suite that the request names is not offered again.
        // The others may be, with the age of now (section 4.2.2). The request may have taken its time, so what is asked
        // before an offer is asked again: section 4.3.11.1 forbids to use a ticket after its lifetime, and a hello
        // without one leads to a full handshake. The binder of the second hello is over the first hello and the request
        // too (section 4.3.11.2).
        let hash = Suite::from_id(request.cipher_suite).map(Suite::hash);
        let offer = self.offer.take().filter(|offer| Some(offer.session.hash) == hash);
        self.offer = offer.and_then(|offer| offer.session.into_offer());
        let psk = self.offer.as_ref().map(|offer| (offer, &transcript));
        let (suites, params) = (self.layer.suites(), self.layer.our_params());
        let (random, id) = (&self.hello_random, &self.session_id);
        let second = write_hello(&self.config, suites, params, random, id, &shares, request.cookie, psk)?;
        transcript.add(&second).map_err(|_| internal("the transcript refused a ClientHello"))?;
        self.layer.write_handshake(&second)?;
        self.transcript = transcript;
        // Section 4.1.4: the ServerHello that follows must name the same suite.
        self.suites = vec![request.cipher_suite];
        self.retried = true;
        Ok(())
    }

    fn on_extensions(&mut self, message: &Message) -> Result<()> {
        let list = server::parse_encrypted_extensions(message.body())?;
        let mut params = None;
        for e in list.iter() {
            match e.kind {
                types::ALPN => {
                    let name = extension::parse_alpn_selected(e.data)?;
                    if !self.config.alpn.iter().any(|offered| offered == name) {
                        return Err(Error::illegal("a protocol that was not offered"));
                    }
                    self.alpn = Some(name.to_vec());
                }
                types::SERVER_NAME => {
                    if !e.data.is_empty() || !matches!(self.config.server_name, ServerName::Dns(_)) {
                        return Err(Error::new(
                            AlertDescription::UnsupportedExtension,
                            "a server_name answer not asked for",
                        ));
                    }
                }
                // Section 4.2.7: a server may tell its own groups.
                types::SUPPORTED_GROUPS => {}
                types::QUIC_TRANSPORT_PARAMETERS if self.layer.is_quic() => params = Some(e.data),
                kind if self.also_allowed.contains(&kind) => {}
                _ => {
                    return Err(Error::new(
                        AlertDescription::UnsupportedExtension,
                        "an extension that was not asked for",
                    ));
                }
            }
        }
        self.layer.check_server_params(params)?;
        self.layer.check_alpn(self.alpn.as_deref())?;
        self.add(message)?;
        // A resumed handshake has no certificates (section 4.5): the `Finished` is next.
        self.state = if self.resumed { State::WaitFinished } else { State::WaitCertificate };
        Ok(())
    }

    fn on_certificate(&mut self, message: &Message) -> Result<()> {
        let certificate = server::Certificate::parse(message.body())?;
        if !certificate.request_context.is_empty() {
            return Err(Error::illegal("a request context in the server's Certificate"));
        }
        if certificate.is_empty() {
            return Err(Error::decode("a Certificate with no certificates"));
        }
        let mut chain = Vec::new();
        for entry in certificate.entries() {
            // Status and timestamps were not asked for (sections 4.4.2 and 4.2).
            if !entry.extensions.is_empty() {
                return Err(Error::new(
                    AlertDescription::UnsupportedExtension,
                    "a certificate extension not asked for",
                ));
            }
            chain.push(entry.cert_data.to_vec());
        }
        self.chain = chain;
        self.add(message)?;
        self.state = State::WaitCertificateVerify;
        Ok(())
    }

    fn on_certificate_verify(&mut self, message: &Message) -> Result<()> {
        let (scheme, signature) = server::parse_certificate_verify(message.body())?;
        let config = Arc::clone(&self.config);
        if !config.verifier.schemes().contains(&scheme) {
            return Err(Error::illegal("a signature scheme that was not offered"));
        }
        let signed = server::certificate_verify_input(true, &self.transcript.hash());
        let chain: Vec<&[u8]> = self.chain.iter().map(|c| &c[..]).collect();
        let presented = Presented { chain: &chain, name: &config.server_name, scheme, signature, signed: &signed };
        config.verifier.verify(&presented).map_err(|refused| Error::new(refused.alert(), refused.reason()))?;
        self.add(message)?;
        self.state = State::WaitFinished;
        Ok(())
    }

    fn on_finished(&mut self, message: &Message) -> Result<()> {
        let Some(flight) = self.flight.take() else { return Err(internal("no handshake secrets")) };
        let given = server::parse_finished(message.body(), crate::schedule::HASH_LEN)?;
        if !flight.server.finished_key().verify(&self.transcript.hash(), given) {
            return Err(Error::new(AlertDescription::DecryptError, "the server's Finished does not check out"));
        }
        self.add(message)?;
        let hash = self.transcript.hash();
        let main = flight.handshake.into_main();
        let (application_client, application_server) = (main.client_traffic(&hash), main.server_traffic(&hash));
        let finished = server::write_finished(&flight.client.finished_key().verify_data(&hash))?;
        if !self.session_id.is_empty() {
            self.layer.write_compatibility_ccs()?;
        }
        self.layer.set_write_keys(&flight.client);
        self.layer.write_handshake(&finished)?;
        self.layer.set_write_keys(&application_client);
        self.write_secret = Some(application_client);
        self.layer.set_read_keys(&application_server)?;
        self.read_secret = Some(application_server);
        self.layer.set_ccs_window(false);
        let config = Arc::clone(&self.config);
        if let Some(clock) = config.resumption.as_ref().filter(|_| !self.layer.is_quic()) {
            // `resumption_main_secret` is over the handshake with our own `Finished` (section 7.1).
            self.transcript.add(&finished).map_err(|_| internal("the transcript refused a message"))?;
            self.resumption = Some(main.resumption(&self.transcript.hash()));
            // A session begins with its full handshake, and a resumed connection goes on with the one it came with.
            self.began = self.began.or_else(|| Some((clock.now()?, Instant::now())));
        }
        self.state = State::Connected;
        Ok(())
    }

    /// A `NewSessionTicket` (section 4.7.1). Without `ClientConfig::resumption`, and over QUIC, it is dropped unread, as
    /// a client may. With it the newest ticket is kept, for `take_session`: one, not longer than `MAX_TICKET`, for at
    /// most 7 days whatever it says, and not at all with a lifetime of 0. Its `early_data` is not read. Tickets
    /// count as `KeyUpdate` messages do: only so many in a row with no data between them.
    fn on_ticket(&mut self, message: &Message) -> Result<()> {
        let config = Arc::clone(&self.config);
        let (Some(clock), Some(_)) = (config.resumption.as_ref(), self.resumption.as_ref()) else { return Ok(()) };
        let ticket = NewSessionTicket::parse(message.body())?;
        self.updates_in_row += 1;
        if self.updates_in_row > config.limits.max_key_updates {
            return Err(unexpected("too many NewSessionTicket messages without data"));
        }
        let lifetime = u64::from(ticket.lifetime.min(MAX_LIFETIME)) * 1000;
        if lifetime == 0 || ticket.ticket.len() > MAX_TICKET {
            return Ok(());
        }
        let Some(received) = clock.now() else { return Ok(()) };
        let (nonce, age_add, received_at) = (ticket.nonce.to_vec(), ticket.age_add, Instant::now());
        self.kept = Some(Kept { nonce, ticket: ticket.ticket.to_vec(), age_add, lifetime, received, received_at });
        Ok(())
    }

    fn on_key_update(&mut self, message: &Message) -> Result<()> {
        let [request] = *message.body() else {
            return Err(Error::decode("a KeyUpdate that is not one byte"));
        };
        if request > 1 {
            return Err(Error::illegal("a KeyUpdate with a request_update that is not 0 or 1"));
        }
        self.updates_in_row += 1;
        if self.updates_in_row > self.config.limits.max_key_updates {
            return Err(unexpected("too many KeyUpdate messages without data"));
        }
        let next = match &self.read_secret {
            Some(secret) => secret.next(),
            None => return Err(internal("no read secret when connected")),
        };
        self.layer.set_read_keys(&next)?;
        self.read_secret = Some(next);
        if request == 1 {
            self.owe_update = true;
        }
        Ok(())
    }

    /// Section 5.5: one key protects only so many records of a cipher. Before `records` more would pass that, a
    /// `KeyUpdate` goes out; if there can be none (the epoch is at its limit), the connection ends.
    fn keep_record_limit(&mut self, records: u64) -> Result<()> {
        let limit = self.layer.suite().record_limit();
        if self.sent_records.saturating_add(records) > limit {
            self.send_update()?;
        }
        if self.sent_records.saturating_add(records) > limit {
            return Err(internal("the write key has protected all that it may"));
        }
        Ok(())
    }

    fn send_update(&mut self) -> Result<()> {
        self.owe_update = false;
        if self.we_closed || self.write_epoch >= MAX_EPOCH {
            return Ok(());
        }
        let message = handshake::write_message(handshake_types::KEY_UPDATE, &[0])?;
        self.layer.write_handshake(&message)?;
        let next = match &self.write_secret {
            Some(secret) => secret.next(),
            None => return Err(internal("no write secret when connected")),
        };
        self.layer.set_write_keys(&next);
        self.write_secret = Some(next);
        self.write_epoch += 1;
        self.sent_records = 0;
        Ok(())
    }
}

impl std::fmt::Debug for ClientConnection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ClientConnection {{ {:?}, .. }}", self.status())
    }
}

#[cfg(test)]
pub(crate) mod harness {
    use super::*;

    /// Judges nothing but the key: the chain's first certificate must be exactly the pinned bytes, and the
    /// signature must verify under the pinned P-256 key. For the tests only.
    pub(crate) struct Pinned {
        pub leaf: Vec<u8>,
        pub key: crypto::p256::VerifyingKey,
    }

    impl CertVerifier for Pinned {
        fn schemes(&self) -> &[u16] {
            &[ECDSA_SECP256R1_SHA256]
        }

        fn verify(&self, p: &Presented<'_>) -> std::result::Result<(), CertError> {
            if p.chain.first() != Some(&&self.leaf[..]) {
                return Err(CertError::UnknownIssuer);
            }
            if p.scheme != ECDSA_SECP256R1_SHA256 {
                return Err(CertError::Unsupported);
            }
            let signature = crypto::p256::Signature::from_der(p.signature).map_err(|_| CertError::BadSignature)?;
            self.key.verify(p.signed, &signature).map_err(|_| CertError::BadSignature)
        }

        fn verify_again(&self, chain: &[&[u8]], _: &ServerName) -> std::result::Result<(), CertError> {
            if chain.first() == Some(&&self.leaf[..]) { Ok(()) } else { Err(CertError::UnknownIssuer) }
        }
    }

    pub(crate) fn config(verifier: Box<dyn CertVerifier>) -> ClientConfig {
        let mut config = ClientConfig::new(ServerName::parse("example.test").unwrap(), verifier);
        config.alpn = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        config
    }

    pub(crate) fn config_for(name: &str, verifier: Box<dyn CertVerifier>) -> ClientConfig {
        let mut config = config(verifier);
        config.server_name = ServerName::parse(name).unwrap();
        config
    }

    /// A connection that starts from the bytes of a hello that the test chose (RFC 8448), offering `suites`.
    pub(crate) fn from_hello(
        config: ClientConfig,
        random: Box<dyn Random>,
        hello: Vec<u8>,
        session_id: Vec<u8>,
        secret: [u8; 32],
        suites: Vec<u16>,
    ) -> ClientConnection {
        let layer = Layer::Records(RecordLayer::new(config.limits.max_message));
        let shares = vec![(secret, GROUP)];
        ClientConnection::start(Arc::new(config), random, layer, hello, [0; 32], session_id, shares, suites, None)
    }

    pub(crate) fn also_allow(conn: &mut ClientConnection, kind: u16) {
        conn.also_allowed.push(kind);
    }

    /// The `KeyUpdate` messages that came since the last data.
    pub(crate) fn updates_since_data(conn: &ClientConnection) -> usize {
        conn.updates_in_row
    }

    /// The certificates of the server, as the connection remembers them.
    pub(crate) fn chain(conn: &ClientConnection) -> &[Vec<u8>] {
        &conn.chain
    }

    /// The ticket of a session, how long it may be used and when it came, for a test to change as no caller can.
    pub(crate) fn session_parts(session: &mut Session) -> (&mut Vec<u8>, &mut u64, &mut u64) {
        (&mut session.ticket, &mut session.lifetime, &mut session.received)
    }

    /// When the session began, for a test to change as no caller can.
    pub(crate) fn session_first(session: &mut Session) -> &mut u64 {
        &mut session.first
    }

    /// The same by the clock of this process.
    pub(crate) fn session_first_at(session: &mut Session) -> &mut Instant {
        &mut session.first_at
    }

    /// Makes the ticket of a session `by` older by the clock of this process, as if it had come that much earlier.
    pub(crate) fn make_older(session: &mut Session, by: std::time::Duration) {
        session.received_at = session.received_at.checked_sub(by).expect("the machine has been up for longer");
    }

    /// Whether a connection has what a session is made of: the secret, or a ticket.
    pub(crate) fn keeps_tickets(conn: &ClientConnection) -> bool {
        conn.resumption.is_some() || conn.kept.is_some()
    }

    /// The key of a session, for a server of the tests that plays the one that issued it.
    pub(crate) fn session_psk(session: &Session) -> [u8; 32] {
        *session.psk.bytes()
    }

    /// The session that the last hello offered, for a test to change before the next one.
    pub(crate) fn offered_session(conn: &mut ClientConnection) -> &mut Session {
        &mut conn.offer.as_mut().expect("a hello that offers a session").session
    }

    pub(crate) fn session_chain(session: &mut Session) -> &mut Vec<Vec<u8>> {
        &mut session.chain
    }

    pub(crate) fn retried(conn: &ClientConnection) -> bool {
        conn.retried
    }

    pub(crate) fn first_hello(conn: &ClientConnection) -> Vec<u8> {
        conn.hello.clone()
    }

    pub(crate) fn set_write_epoch(conn: &mut ClientConnection, epoch: u64) {
        conn.write_epoch = epoch;
    }

    pub(crate) fn set_sent_records(conn: &mut ClientConnection, records: u64) {
        conn.sent_records = records;
    }

    pub(crate) fn secrets(conn: &ClientConnection) -> Option<([u8; 32], [u8; 32])> {
        Some((conn.write_secret.as_ref()?.bytes(), conn.read_secret.as_ref()?.bytes()))
    }
}
