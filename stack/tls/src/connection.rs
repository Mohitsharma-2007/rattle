//! The server side of one TLS 1.3 connection (RFC 9846) with `TLS_CHACHA20_POLY1305_SHA256` or, for a client
//! that does not have it, `TLS_AES_128_GCM_SHA256`; X25519 and one signature key, as a state machine: bytes in,
//! bytes out, application data both ways. No socket, no clock, no randomness of its own: the caller gives bytes
//! and a [`Random`], and the key signs through a [`Signer`].
//!
//! ```text
//!   receive(bytes) -> RecordLayer -> events -> this machine -> RecordLayer -> output()
//!   read(max)      <- decrypted application data            write(data) -> records
//! ```
//!
//! # States
//!
//! `Start` (a `ClientHello` may come) -> `WaitFinished` (our flight is written; the client's `Finished` may come)
//! or, for a hello without a share for X25519, -> `RetryWait` (a HelloRetryRequest is written; the second
//! `ClientHello` may come) -> `WaitFinished`; then `Connected` (application data); `Failed` from anywhere. A server
//! that asks for the client's certificate (`ServerConfig::client_auth`) goes to `WaitCertificate` with its flight, ->
//! `WaitCertificateVerify` (unless the client has none) -> `WaitFinished`. The
//! flight (ServerHello, the dummy `change_cipher_spec` of Appendix E.4 if the client's session id was not empty
//! and none was written after a HelloRetryRequest, EncryptedExtensions, a CertificateRequest if the server asks,
//! Certificate, CertificateVerify, Finished) is made whole before any of it is written, so a failing `Random` or
//! `Signer` leaves nothing of it in `output` but the alert. No application data is sent before the client's
//! `Finished` has been checked (a choice: RFC 9846 Appendix A.2 would allow it, but the client is not yet
//! authenticated and `write` takes nothing until then).
//!
//! # Resumption (sections 4.3.11 and 4.7.1; `ticket` has the keys and the lifetimes)
//!
//! With `ServerConfig::tickets` set, one `NewSessionTicket` follows the `Finished` of a client whose hello named
//! `psk_dhe_ke` in `psk_key_exchange_modes` (section 4.3.9: no ticket for a client that could not use it), and a
//! client that comes back with it, with `psk_dhe_ke` among its modes, gets a short flight: ServerHello (with `pre_shared_key` and a
//! `key_share`: there is always a fresh key exchange), EncryptedExtensions, Finished. The rules, in the order in which
//! they are applied to a hello that a full handshake could answer too:
//!
//! 1. No tickets at all, issued or taken, while `client_auth` is not `Off`: a resumed handshake cannot ask for a
//!    certificate (section 4.4.2), so it would let a client in that nobody has looked at. And none over QUIC.
//! 2. Only the first PSK of the hello is looked at, and only if the hello has `psk_dhe_ke`. `psk_ke` alone is never
//!    taken. `early_data` is ignored: there is no 0-RTT, and none is announced in a ticket.
//! 3. A ticket that does not open is no ticket: the full handshake follows, and nothing tells the client why.
//! 4. The binder of a ticket that opens is checked, in constant time, over the transcript up to the hello without
//!    its binders (after a HelloRetryRequest: the first hello and the request too). A wrong one is `decrypt_error`
//!    (section 4.3.11: "MUST abort").
//! 5. Then the session has to be alive, for the server name of this hello and for the hash of the suite that was
//!    chosen; if not, the full handshake follows.
//!
//! The application protocol is chosen anew in each handshake (the RFC binds it to a session only for early data).
//! `is_resumed` says which handshake it was. A resumed connection has no `client_certificate`, by rule 1.
//!
//! One HelloRetryRequest at most (section 4.2.4): the transcript starts again as `message_hash || 00 00 20 ||
//! Hash(ClientHello1)` (section 4.4.1), then the request, then the second hello; the compatibility record
//! (Appendix E.4) follows the request and not the ServerHello then; no cookie is sent.
//!
//! # KeyUpdate (section 4.7.3) and the end of a connection
//!
//! Both directions. The peer's update moves the read keys to the next secret (section 7.2), at a record boundary,
//! and an `update_requested` is answered once, however many came in one `receive`, before any application data of
//! ours. Our own update (`update_not_requested`) is sent before a write that would be the `rekey_after`-th record
//! or later under one key (2^24: far below 2^64, a margin and not a need for ChaCha20-Poly1305, which section 5.5
//! gives no earlier limit); a write of several records counts all of them. **For AES-128-GCM it is a need**:
//! section 5.5 allows 2^24.5 records of full size under one key, so whatever `rekey_after` says, an update goes out
//! before a write that would pass 2^24 ([`Suite::record_limit`]). At 2^48 - 1 updates of ours no more is sent: no
//! update of our own and no answer; a key of AES-128-GCM that is then used up ends the connection with
//! `internal_error`. `close()` before the handshake is done ends it (nothing more is read, no flight is written);
//! after the peer's `close_notify` everything is dropped; after ours no `KeyUpdate` is sent.
//!
//! # What each state takes
//!
//! | State | Event | Result |
//! |---|---|---|
//! | `Start` | a `ClientHello` | `negotiate::first_hello`, then the flight, or a HelloRetryRequest |
//! | `Start`, `RetryWait` | a `ClientHello` with a ticket of ours and a wrong binder | `decrypt_error` |
//! | `RetryWait` | a `ClientHello` | `second_hello`: the first again but for the share, else `illegal_parameter` |
//! | `WaitCertificate` | `Certificate` | its chain is kept, and judged with the `CertificateVerify` |
//! | `WaitCertificate` | an empty `Certificate` | `WaitFinished`, or `certificate_required` if the server lets nobody in without one |
//! | `WaitCertificate` | `Certificate` with a request context / with an extension in an entry | `illegal_parameter` / `unsupported_extension` |
//! | `WaitCertificateVerify` | `CertificateVerify` in a scheme that was not in the request | `illegal_parameter` |
//! | `WaitCertificateVerify` | `CertificateVerify` | the verifier's verdict on the chain and the signature: `WaitFinished`, or its alert (`CertError::alert`) |
//! | `WaitFinished` | `Finished`, right `verify_data` | `Connected`; read keys: the client's application keys; a `NewSessionTicket` is written if there are tickets |
//! | `WaitFinished` | `Finished` with a wrong value (section 4.5.3) | `decrypt_error` |
//! | `WaitFinished` | `Finished` that is not 32 bytes | `decode_error` |
//! | `Connected` | application data | queued for `read` |
//! | `Connected` | `KeyUpdate`, 0 or 1 | new read keys; an answer (once) if 1 |
//! | `Connected` | `KeyUpdate` of another value / of another size | `illegal_parameter` / `decode_error` |
//! | `Connected` | `KeyUpdate` and then more bytes in its record | `unexpected_message` (section 5.1) |
//! | `Connected` | more than 32 `KeyUpdate` in a row with no data (empty records are no data) | `unexpected_message` |
//! | any | any other handshake message; application data, even empty, before `Connected` | `unexpected_message` |
//! | any | a protected `close_notify` | the peer's end: data after it is dropped, `read` yields the rest |
//! | any | a protected `user_canceled` (section 6.1) | dropped like an empty record, and counted; reading goes on |
//! | any | a protected alert, not `close_notify` or `user_canceled` | `Failed` with that alert; none is sent back |
//! | any | a plain alert (before the client's keys opened a record) | `Failed`, never a clean end; none sent back |
//! | any | more than 32 dropped `change_cipher_spec` or empty data records in a row | `unexpected_message` |
//!
//! A refusal by `negotiate` or by the record layer is `Failed` with the alert that it names, which is queued in
//! `output` (protected if the write keys are set) and is the last thing `output` ever holds.
//!
//! # Bounds
//!
//! * The record layer holds one record (16,645 bytes) and one handshake message (`limits.max_message`, 2^16); after
//! a HelloRetryRequest the first hello is kept too (at most the same 2^16) until the second one has come.
//! * The client's `Certificate` is kept as the message that it came in, at most `limits.max_message`, until its
//!   `CertificateVerify` has come; after that its first certificate is kept for as long as the connection. How much work
//!   a chain may make is for the verifier to bound.
//! * `read` queue: `receive` stops taking bytes when `limits.read_queue` (2^16) bytes wait; it says how many it
//!   took and the caller offers the rest again after `read`. It also stops when `output` holds more than
//!   `limits.write_queue` (2^16), so that a peer that only sends records that we answer cannot make us queue
//!   without bound. A record that is being taken may pass the limit by at most 2^14.
//! * `write` takes only what fits under `limits.write_queue` and says how many bytes; none before `Connected`.
//! * The flight is under 2^16 + 1 KB for a chain of at most 2^16 - 1 bytes (the chain is the caller's: it is
//!   written as it is, and a longer one only makes a longer flight).
//! * Every sum is of constants below 2^20 and of lengths of buffers that exist, in `usize`.
//!
//! Nothing here branches on a secret value. The `Finished` check and that of a binder are `FinishedKey::verify`, constant time; the
//! all-zero X25519 result is refused by `crypto::x25519::shared_secret` (section 7.4.2).
//!
//! Status: plain Rust, tested with a client written for the tests and against `openssl s_client`. Not proved,
//! no outside review: do not put it in front of the internet.

use std::collections::VecDeque;
use std::sync::Arc;

use crate::client_auth::{ClientAuth, ClientCertVerifier, PresentedByClient};
use crate::client_hello::ClientHello;
use crate::error::{Alert, AlertDescription, Error, Result};
use crate::extension::{self, types, Extension, KeyShareEntry};
use crate::handshake::{self, types as handshake_types, Message};
use crate::negotiate::{self, Choice, Outcome, Policy};
use crate::quic::Layer;
use crate::recordlayer::{Event, RecordLayer};
use crate::schedule::{EarlySecret, FinishedKey, Hash, MainSecret, Psk, TrafficSecret, Transcript};
use crate::server::{self, CertificateEntryOut, ServerHelloOut};
use crate::suite::Suite;
use crate::ticket::{self, Tickets};

/// A source of random bytes, per connection (see [`SystemRandom`]; the tests script one).
pub trait Random: Send {
    fn fill(&mut self, buf: &mut [u8]) -> std::result::Result<(), RandomError>;
}

/// The random source failed: the connection fails with `internal_error` and uses no half-random value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RandomError;

/// The random source of the operating system (`crypto::random`).
pub struct SystemRandom;

impl Random for SystemRandom {
    fn fill(&mut self, buf: &mut [u8]) -> std::result::Result<(), RandomError> {
        crypto::random::fill(buf).map_err(|_| RandomError)
    }
}

/// The key of the server's certificate, which signs `CertificateVerify`.
pub trait Signer: Send + Sync {
    /// The `SignatureScheme` of the key (section 4.2.3), such as 0x0403 for `ecdsa_secp256r1_sha256`.
    fn algorithm(&self) -> u16;
    /// The signature over `message`, in the form that `CertificateVerify` carries (for ECDSA: DER).
    fn sign(&self, message: &[u8]) -> std::result::Result<Vec<u8>, SignError>;
}

/// The signer failed: the connection fails with `internal_error`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SignError;

/// `ecdsa_secp256r1_sha256` with a key from `crypto::p256`.
pub struct EcdsaP256(pub crypto::p256::SigningKey);

impl Signer for EcdsaP256 {
    fn algorithm(&self) -> u16 {
        0x0403
    }

    fn sign(&self, message: &[u8]) -> std::result::Result<Vec<u8>, SignError> {
        Ok(self.0.sign(message).to_der())
    }
}

/// The bounds of section "Bounds" of the module doc.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub max_message: usize,
    pub read_queue: usize,
    pub write_queue: usize,
    /// How many dropped `change_cipher_spec` or empty data records may come in a row.
    pub max_ignored: usize,
    /// How many `KeyUpdate` messages may come in a row with no application data between them.
    pub max_key_updates: usize,
    /// After how many records under one write key our own `KeyUpdate` is sent (before the next write). The limit of
    /// the cipher ([`Suite::record_limit`]) holds as well, whatever this says.
    pub rekey_after: u64,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            max_message: 1 << 16,
            read_queue: 1 << 16,
            write_queue: 1 << 16,
            max_ignored: 32,
            max_key_updates: 32,
            rekey_after: 1 << 24,
        }
    }
}

/// What every connection of a server shares.
pub struct ServerConfig {
    /// The DER certificates, the server's own first. Written as they are; this crate does not read X.509.
    pub chain: Vec<Vec<u8>>,
    /// The protocol names that the server speaks, preferred first. Empty: ALPN is not answered.
    pub alpn: Vec<Vec<u8>>,
    pub signer: Box<dyn Signer>,
    pub limits: Limits,
    /// Whether the clients are asked for a certificate, who judges it, and whether one without is let in.
    pub client_auth: ClientAuth,
    /// Session tickets (`ticket`): with `Some`, a client is given a ticket after its handshake and may come back with it
    /// for a handshake without certificates. `None`: no ticket is issued and none is taken. Whatever is here, there are
    /// no tickets while `client_auth` is not `Off`, and none over QUIC (see "Resumption" in the module doc).
    pub tickets: Option<Arc<Tickets>>,
}

impl ServerConfig {
    /// A server with this chain and key, no ALPN, the limits of `Limits::default()`, no question to
    /// the client for a certificate and no session tickets. Start from this and set the fields that differ: a field that is added later then
    /// changes nothing for the caller.
    pub fn new(chain: Vec<Vec<u8>>, signer: Box<dyn Signer>) -> ServerConfig {
        let (limits, client_auth) = (Limits::default(), ClientAuth::Off);
        ServerConfig { chain, alpn: Vec::new(), signer, limits, client_auth, tickets: None }
    }
}

/// What a connection ended with: the alert, a fixed text for the log, and whether it was the peer's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Failed {
    pub alert: Alert,
    pub reason: &'static str,
    /// True if the alert is the peer's: then none was sent.
    pub from_peer: bool,
}

/// The transport ended without a `close_notify`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Truncated;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Handshaking,
    Connected {
        alpn: Option<Vec<u8>>,
        server_name: Option<String>,
    },
    /// A `close_notify` has been received or sent.
    Closing,
    Failed(Failed),
}

/// What waits for the client's `Finished`.
struct Pending {
    key: FinishedKey,
    /// The transcript hash that the client's `Finished` is over: up to the last message before it.
    hash: Hash,
    application: TrafficSecret,
    alpn: Option<Vec<u8>>,
    server_name: Option<String>,
    /// The client's certificate, once the verifier has said yes to it.
    client_certificate: Option<Vec<u8>>,
    /// The handshake stands on the PSK of a ticket.
    resumed: bool,
    /// What the ticket for the client will be made from, if it gets one.
    ticket: Option<TicketPlan>,
}

/// What a ticket is made from once the client's `Finished` has come.
struct TicketPlan {
    main: MainSecret,
    /// When the session began, if this connection resumed one: its tickets end with it.
    first: Option<u64>,
}

/// The session that a hello resumes: the key of its ticket, with a binder that has been checked.
struct Resumed {
    psk: Psk,
    first: u64,
}

/// The `ticket_nonce` of the one ticket of a connection.
const TICKET_NONCE: [u8; 1] = [0];

enum State {
    Start,
    /// After our HelloRetryRequest, with the first hello (a whole message, at most `max_message` bytes).
    RetryWait(Vec<u8>),
    /// After a flight with a `CertificateRequest`.
    WaitCertificate(Pending),
    /// With the client's `Certificate` (a whole message, at most `max_message` bytes), which nobody has judged yet.
    WaitCertificateVerify(Pending, Message),
    WaitFinished(Pending),
    Connected {
        alpn: Option<Vec<u8>>,
        server_name: Option<String>,
        client_certificate: Option<Vec<u8>>,
        resumed: bool,
    },
}

/// One connection (see the module doc).
pub struct ServerConnection {
    config: Arc<ServerConfig>,
    random: Box<dyn Random>,
    pub(crate) layer: Layer,
    state: State,
    transcript: Transcript,
    queue: VecDeque<u8>,
    ignored: usize,
    /// The compatibility `change_cipher_spec` has been written (after a HelloRetryRequest).
    ccs_written: bool,
    /// The current application secrets: the next ones come from them (section 7.2).
    read_secret: Option<TrafficSecret>,
    write_secret: Option<TrafficSecret>,
    /// `KeyUpdate` messages in a row with no application data between them.
    updates_in_row: usize,
    /// A `KeyUpdate` with `update_requested` is waiting for its answer (one, however many came).
    owe_update: bool,
    /// Our own updates so far (section 4.7.3: the epoch must not pass 2^48 - 1).
    write_epoch: u64,
    /// Records written under the current write key.
    sent_records: u64,
    /// The input is dropped (the peer's `close_notify`, or our `close` before the handshake was done).
    deaf: bool,
    peer_closed: bool,
    we_closed: bool,
    failed: Option<Failed>,
    /// The alert that the peer sent, if that is what ended the connection.
    from_peer: Option<Alert>,
}

/// The most application bytes in a record (section 5.1).
const MAX_RECORD: usize = 1 << 14;

/// Section 4.7.3: the epoch of a write key "MUST NOT" pass 2^48 - 1.
const MAX_EPOCH: u64 = (1 << 48) - 1;

fn internal(reason: &'static str) -> Error {
    Error::internal(reason)
}

fn unexpected(reason: &'static str) -> Error {
    Error::new(AlertDescription::UnexpectedMessage, reason)
}

impl ServerConnection {
    pub fn new(config: Arc<ServerConfig>, random: Box<dyn Random>) -> ServerConnection {
        let layer = Layer::Records(RecordLayer::new(config.limits.max_message));
        ServerConnection::with_layer(config, random, layer)
    }

    /// The machine over records or, for `quic`, over CRYPTO frames.
    pub(crate) fn with_layer(config: Arc<ServerConfig>, random: Box<dyn Random>, layer: Layer) -> ServerConnection {
        ServerConnection {
            config,
            random,
            layer,
            state: State::Start,
            transcript: Transcript::new(),
            queue: VecDeque::new(),
            ignored: 0,
            ccs_written: false,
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

    /// Bytes from the network. Takes as many as it can use and says how many; the caller offers the rest again
    /// after `read` and `output` (see the bounds). After the peer's `close_notify` everything is taken and
    /// dropped.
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
                // (the record layer always takes a byte of a non-empty offer unless it has failed, which `next`
                // reports: this stops a loop that would otherwise never end)
                return Err(self.fail(internal("the record layer took nothing")));
            }
        }
        Ok(at)
    }

    /// Bytes for the network (records, protected once the keys are set). It takes everything: the caller owns
    /// them after the call. After a failure it holds the alert, once, and then nothing.
    pub fn output(&mut self) -> Vec<u8> {
        self.layer.take_output()
    }

    /// Application data that has arrived, up to `max` bytes.
    pub fn read(&mut self, max: usize) -> Vec<u8> {
        let n = max.min(self.queue.len());
        self.queue.drain(..n).collect()
    }

    /// Application data to send. Takes what fits under the write bound and says how many bytes (none before
    /// `Connected`, none after `close`).
    pub fn write(&mut self, data: &[u8]) -> std::result::Result<usize, Failed> {
        if let Some(failed) = self.failed {
            return Err(failed);
        }
        if !matches!(self.state, State::Connected { .. }) || self.we_closed {
            return Ok(0);
        }
        let room = self.config.limits.write_queue.saturating_sub(self.layer.output_len());
        let n = data.len().min(room);
        if n > 0 {
            // Our own update, before the key has written `rekey_after` records (a write of several records may
            // pass that by at most `write_queue / 2^14`).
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

    /// Ends our side: queues `close_notify` (section 6.1) and takes no more `write`. Reading goes on.
    pub fn close(&mut self) {
        if self.failed.is_some() || self.we_closed {
            return;
        }
        self.we_closed = true;
        if !matches!(self.state, State::Connected { .. }) {
            // Closing before the handshake is done ends it: nothing more is read, and no flight is written.
            self.deaf = true;
        }
        // (a write can fail only for a used up sequence number: the connection is over anyway)
        let _ = self.layer.write_alert(Alert::close_notify());
    }

    /// The transport ended: `Ok` if the peer's `close_notify` came first.
    pub fn end_of_input(&mut self) -> std::result::Result<(), Truncated> {
        if self.peer_closed {
            Ok(())
        } else {
            Err(Truncated)
        }
    }

    /// The application protocol that the handshake chose (RFC 7301), once it is done: also after the peer's
    /// `close_notify`, when `status` says `Closing` and no longer says what was chosen.
    pub fn alpn(&self) -> Option<&[u8]> {
        match &self.state {
            State::Connected { alpn, .. } => alpn.as_deref(),
            _ => None,
        }
    }

    /// Who the client is: its certificate (DER), once the handshake is done. The verifier of `ServerConfig::client_auth`
    /// has judged its chain, and the client has proved that it holds the key. `None` if the client presented none, or
    /// was not asked, and as long as the handshake is not done: a client that leaves before that is `Status::Closing`
    /// with no certificate, also under `ClientAuth::Required`. The other certificates that the client sent are not here: nothing says that all of them were
    /// needed for the verdict.
    pub fn client_certificate(&self) -> Option<&[u8]> {
        match &self.state {
            State::Connected { client_certificate, .. } => client_certificate.as_deref(),
            _ => None,
        }
    }

    /// Whether the handshake resumed a session: the client came with a ticket of ours, and no certificate was sent.
    /// False until the handshake is done.
    pub fn is_resumed(&self) -> bool {
        matches!(self.state, State::Connected { resumed: true, .. })
    }

    /// The cipher suite of the connection, once the handshake is done.
    pub fn cipher_suite(&self) -> Option<Suite> {
        matches!(self.state, State::Connected { .. }).then(|| self.layer.suite())
    }

    pub fn status(&self) -> Status {
        match (&self.failed, &self.state) {
            (Some(failed), _) => Status::Failed(*failed),
            _ if self.peer_closed || self.we_closed => Status::Closing,
            (None, State::Connected { alpn, server_name, .. }) => {
                Status::Connected { alpn: alpn.clone(), server_name: server_name.clone() }
            }
            _ => Status::Handshaking,
        }
    }

    /// Ends the connection with `error`: its alert is queued unless it is the peer's.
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
            Event::Data(_) if !matches!(self.state, State::Connected { .. }) => {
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
            // Section 6.1: `user_canceled` "MUST be followed by a close_notify" and the receiver goes on reading
            // until that comes, so it is a record that carries nothing, counted like the others (not
            // `is_closure`, which covers both).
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

    /// One more record that costs the peer nothing: allowed a few times in a row.
    fn ignore(&mut self) -> Result<()> {
        self.ignored += 1;
        if self.ignored > self.config.limits.max_ignored {
            return Err(unexpected("too many records that carry nothing"));
        }
        Ok(())
    }

    fn on_message(&mut self, message: Message) -> Result<()> {
        if matches!(self.state, State::Connected { .. }) {
            // The one message of a connected server (section 4.7.3). `NewSessionTicket`, `Certificate` and the
            // rest are unexpected_message: this server asked for none of them.
            if message.msg_type() == handshake_types::KEY_UPDATE {
                return self.on_key_update(&message);
            }
            return Err(unexpected("a handshake message that this state does not take"));
        }
        match std::mem::replace(&mut self.state, State::Start) {
            State::Start => {
                // (the window of change_cipher_spec opens with the first message and closes with the Finished;
                // another message than a ClientHello is refused by `parse_message`: unexpected_message)
                self.layer.set_ccs_window(true);
                self.on_client_hello(&message)
            }
            State::RetryWait(first) => self.on_second_hello(&message, &first),
            State::WaitCertificate(pending) if message.msg_type() == handshake_types::CERTIFICATE => {
                self.on_client_certificate(message, pending)
            }
            State::WaitCertificateVerify(pending, certificate)
                if message.msg_type() == handshake_types::CERTIFICATE_VERIFY =>
            {
                self.on_client_certificate_verify(&message, pending, &certificate)
            }
            State::WaitFinished(pending) if message.msg_type() == handshake_types::FINISHED => {
                self.on_finished(&message, pending)
            }
            _ => Err(unexpected("a handshake message that this state does not take")),
        }
    }

    /// `KeyUpdate` (section 4.7.3): one byte, 0 or 1. The read keys move to the next secret (section 7.2) with the
    /// sequence number at 0; the record layer refuses it unless the message ends its record (section 5.1).
    fn on_key_update(&mut self, message: &Message) -> Result<()> {
        let [request] = *message.body() else {
            return Err(Error::decode("a KeyUpdate that is not one byte"));
        };
        if request > 1 {
            return Err(Error::illegal("a KeyUpdate with a request_update that is not 0 or 1"));
        }
        // Each one costs two HKDF expansions: only so many in a row, with no data between them.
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

    /// Our own `KeyUpdate(update_not_requested)` under the old write keys, then the next write keys. Nothing is
    /// sent after our `close_notify` (section 6.1) and none once the epoch is at its limit (section 4.7.3: "MUST NOT
    /// allow the epoch to exceed 2^48-1"; the peer's `update_requested` is then not answered, which it may take
    /// as it likes).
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

    fn on_client_hello(&mut self, message: &Message) -> Result<()> {
        let config = Arc::clone(&self.config);
        let hello = ClientHello::parse_message(message.as_bytes())?;
        let policy = self.policy(&config);
        let outcome = negotiate::first_hello(&hello, &policy)?;
        self.layer.check_client_hello(&hello)?;
        match outcome {
            Outcome::Proceed(choice) => {
                let resumed = self.resumption(&config, &hello, message, &choice)?;
                self.transcript
                    .add(message.as_bytes())
                    .map_err(|_| internal("the transcript refused a ClientHello"))?;
                self.flight(&config, &hello, &choice, resumed)
            }
            Outcome::Retry(group) => self.retry(message, &hello, negotiate::choose_suite(&hello, &policy)?, group),
        }
    }

    fn policy<'c>(&self, config: &'c ServerConfig) -> Policy<'c> {
        let signature_algorithm = config.signer.algorithm();
        Policy { alpn: &config.alpn, signature_algorithm, suites: self.layer.suites() }
    }

    /// A HelloRetryRequest (section 4.2.4), once: the transcript starts again as `message_hash` of the first hello
    /// (section 4.4.1), the request is added, and the compatibility record follows it if the client asked for that
    /// mode (Appendix E.4: after the server's first handshake message, and then not again after the ServerHello).
    fn retry(&mut self, message: &Message, hello: &ClientHello<'_>, suite: Suite, group: u16) -> Result<()> {
        let mut transcript = Transcript::after_retry_of(message.as_bytes())
            .map_err(|_| internal("the transcript refused a ClientHello"))?;
        let request = server::write_hello_retry_request(hello.legacy_session_id, suite.id(), Some(group), None)?;
        transcript.add(&request).map_err(|_| internal("the transcript refused a HelloRetryRequest"))?;
        self.layer.write_handshake(&request)?;
        if !hello.legacy_session_id.is_empty() {
            self.layer.write_compatibility_ccs()?;
            self.ccs_written = true;
        }
        self.transcript = transcript;
        self.state = State::RetryWait(message.as_bytes().to_vec());
        Ok(())
    }

    /// The hello after our request: the first one again, but for the share, then the flight as for a first hello.
    fn on_second_hello(&mut self, message: &Message, first: &[u8]) -> Result<()> {
        let config = Arc::clone(&self.config);
        let first = ClientHello::parse_message(first).map_err(|_| internal("the first hello does not parse again"))?;
        let second = ClientHello::parse_message(message.as_bytes())?;
        let policy = self.policy(&config);
        let choice = negotiate::second_hello(&first, &second, &policy)?;
        // (the binders of a second hello are over the first hello and our request too: the transcript has them)
        let resumed = self.resumption(&config, &second, message, &choice)?;
        self.transcript.add(message.as_bytes()).map_err(|_| internal("the transcript refused a ClientHello"))?;
        self.flight(&config, &second, &choice, resumed)
    }

    /// Whether this server has session tickets at all: it is set up for them, asks no client who it is, and is not
    /// the TLS of a QUIC connection (see "Resumption" in the module doc).
    fn tickets<'c>(&self, config: &'c ServerConfig) -> Option<&'c Tickets> {
        match config.client_auth {
            ClientAuth::Off if !self.layer.is_quic() => config.tickets.as_deref(),
            _ => None,
        }
    }

    /// The session that `hello` resumes, if it does (section 4.3.11). `hello` is one that a full handshake can answer,
    /// and the transcript holds what came before `message`, which it was read from. `Ok(None)` is that full handshake:
    /// for a hello that offers no PSK, or none with a key exchange, and for a ticket that does not open or may not be
    /// used. The one refusal is a ticket of ours with a wrong binder.
    fn resumption(
        &self,
        config: &ServerConfig,
        hello: &ClientHello<'_>,
        message: &Message,
        choice: &Choice<'_>,
    ) -> Result<Option<Resumed>> {
        let Some(tickets) = self.tickets(config) else { return Ok(None) };
        let (Some(offered), Some(modes)) = (hello.pre_shared_key, hello.psk_modes) else { return Ok(None) };
        // A PSK with no key exchange (`psk_ke`) is never taken: the keys would follow from the ticket alone.
        if !modes.contains(&extension::PSK_DHE_KE) {
            return Ok(None);
        }
        // One ticket is looked at, the one that the client prefers: what a stranger can make us do is one opening.
        let Some(offer) = offered.iter().next() else { return Ok(None) };
        let Some(opened) = tickets.open(offer.identity) else { return Ok(None) };
        // The binder first: until it has checked out, nothing says that the sender knows the key of the ticket, and
        // nothing else of the ticket is looked at.
        let Some(covered) = hello.before_binders(message.as_bytes()) else {
            return Err(internal("a hello with a PSK and no binders"));
        };
        let binder_key = EarlySecret::with_psk(&opened.psk).binder_key();
        if !binder_key.verify(&self.transcript.hash_with(covered), offer.binder) {
            return Err(Error::new(AlertDescription::DecryptError, "the binder of the PSK does not check out"));
        }
        if !tickets.is_usable(&opened, choice.server_name, choice.cipher_suite.hash()) {
            return Ok(None);
        }
        Ok(Some(Resumed { psk: opened.psk, first: opened.first }))
    }

    /// The flight, made whole before any of it is written. The transcript holds everything up to the hello.
    ///
    /// With `resumed` the PSK of the ticket starts the key schedule and stands in for the certificate: the flight has no
    /// `Certificate` and no `CertificateVerify` (section 4.5), and the key exchange is made all the same.
    fn flight(
        &mut self,
        config: &ServerConfig,
        hello: &ClientHello<'_>,
        choice: &Choice<'_>,
        resumed: Option<Resumed>,
    ) -> Result<()> {
        // A resumed handshake cannot ask who the client is (section 4.4.2), so a server that asks resumes nothing.
        // `resumption` sees to that; this is the same rule again, where the certificates would be left out.
        if resumed.is_some() && config.client_auth.verifier().is_some() {
            return Err(internal("a resumed session on a server that asks for certificates"));
        }
        let mut server_random = [0u8; 32];
        let mut secret = [0u8; 32];
        self.random.fill(&mut server_random).map_err(|_| internal("no random bytes"))?;
        self.random.fill(&mut secret).map_err(|_| internal("no random bytes"))?;
        let public = crypto::x25519::public_key(&secret);
        let shared = crypto::x25519::shared_secret(&secret, &choice.share)
            .map_err(|_| Error::illegal("the X25519 result is all zeros"))?;

        let server_hello = server::write_server_hello(&ServerHelloOut {
            random: &server_random,
            legacy_session_id_echo: hello.legacy_session_id,
            cipher_suite: choice.cipher_suite.id(),
            key_share: Some(KeyShareEntry { group: choice.group, key_exchange: &public }),
            // (the first identity is the one that `resumption` looks at)
            pre_shared_key: resumed.as_ref().map(|_| 0),
        })?;
        self.transcript.add(&server_hello).map_err(|_| internal("the transcript refused a ServerHello"))?;
        let early = match &resumed {
            Some(resumed) => EarlySecret::with_psk(&resumed.psk),
            None => EarlySecret::without_psk(),
        };
        let handshake = early.into_handshake(&shared);
        let hash = self.transcript.hash();
        let client_secret = handshake.client_traffic(&hash);
        let server_secret = handshake.server_traffic(&hash);

        // The rest of the flight, whole, before anything is written.
        self.layer.check_alpn(choice.alpn)?;
        let alpn_data = match choice.alpn {
            Some(name) => Some(extension::write_alpn_selected(name)?),
            None => None,
        };
        let mut extensions: Vec<Extension<'_>> =
            alpn_data.iter().map(|d| Extension { kind: types::ALPN, data: d }).collect();
        if let Some(data) = self.layer.our_params() {
            extensions.push(Extension { kind: types::QUIC_TRANSPORT_PARAMETERS, data });
        }
        let mut flight = vec![server::write_encrypted_extensions(&extensions)?];
        if resumed.is_none() {
            if let Some(verifier) = config.client_auth.verifier() {
                flight.push(certificate_request(verifier)?);
            }
            let entries: Vec<CertificateEntryOut<'_>> =
                config.chain.iter().map(|c| CertificateEntryOut { cert_data: c, extensions: &[] }).collect();
            flight.push(server::write_certificate(&[], &entries)?);
        }
        for message in &flight {
            self.transcript.add(message).map_err(|_| internal("the transcript refused a message"))?;
        }
        if resumed.is_none() {
            let signed = server::certificate_verify_input(true, &self.transcript.hash());
            let signature = config.signer.sign(&signed).map_err(|_| internal("the signer failed"))?;
            let verify = server::write_certificate_verify(choice.signature_algorithm, &signature)?;
            self.transcript.add(&verify).map_err(|_| internal("the transcript refused a message"))?;
            flight.push(verify);
        }
        let finished = server::write_finished(&server_secret.finished_key().verify_data(&self.transcript.hash()))?;
        self.transcript.add(&finished).map_err(|_| internal("the transcript refused a message"))?;
        flight.push(finished);
        let hash = self.transcript.hash();
        let main = handshake.into_main();
        let application_client = main.client_traffic(&hash);
        let application_server = main.server_traffic(&hash);

        // Writing: the hello in the clear, the compatibility record if the client asked for that mode, then the
        // rest under the handshake keys, then the application keys.
        self.layer.set_suite(choice.cipher_suite);
        self.layer.set_read_keys(&client_secret)?;
        self.layer.write_handshake(&server_hello)?;
        if !hello.legacy_session_id.is_empty() && !self.ccs_written {
            self.layer.write_compatibility_ccs()?;
        }
        self.layer.set_write_keys(&server_secret);
        for message in &flight {
            self.layer.write_handshake(message)?;
        }
        self.layer.set_write_keys(&application_server);
        self.write_secret = Some(application_server);
        let first = resumed.as_ref().map(|resumed| resumed.first);
        // Section 4.3.9: no ticket for a client that could not come back with it, since only `psk_dhe_ke` is taken.
        let comes_back = hello.psk_modes.is_some_and(|modes| modes.contains(&extension::PSK_DHE_KE));
        let ticket = self.tickets(config).filter(|_| comes_back).map(|_| TicketPlan { main, first });
        let pending = Pending {
            key: client_secret.finished_key(),
            hash,
            application: application_client,
            alpn: choice.alpn.map(|a| a.to_vec()),
            server_name: choice.server_name.map(String::from),
            client_certificate: None,
            resumed: resumed.is_some(),
            ticket,
        };
        self.state = match config.client_auth {
            ClientAuth::Off => State::WaitFinished(pending),
            ClientAuth::Optional(_) | ClientAuth::Required(_) => State::WaitCertificate(pending),
        };
        Ok(())
    }

    /// The client's `Certificate` (section 4.5.1), the answer to our request. Its chain is judged when the
    /// `CertificateVerify` has come. An empty one means that the client has none: no `CertificateVerify` follows then.
    fn on_client_certificate(&mut self, message: Message, mut pending: Pending) -> Result<()> {
        let certificate = server::Certificate::parse(message.body())?;
        if !certificate.request_context.is_empty() {
            return Err(Error::illegal("a request context in the client's Certificate that the request did not have"));
        }
        // Status and timestamps were not asked for (sections 4.5.1 and 4.3).
        if certificate.entries().any(|entry| !entry.extensions.is_empty()) {
            let reason = "a certificate extension that the request did not have";
            return Err(Error::new(AlertDescription::UnsupportedExtension, reason));
        }
        let has_none = certificate.is_empty();
        if has_none && self.config.client_auth.is_required() {
            let reason = "the client has no certificate, and this server lets nobody in without one";
            return Err(Error::new(AlertDescription::CertificateRequired, reason));
        }
        self.transcript.add(message.as_bytes()).map_err(|_| internal("the transcript refused a message"))?;
        self.state = if has_none {
            pending.hash = self.transcript.hash();
            State::WaitFinished(pending)
        } else {
            State::WaitCertificateVerify(pending, message)
        };
        Ok(())
    }

    /// The client's `CertificateVerify` (section 4.5.2): the verifier judges the chain of `certificate` and the
    /// signature together.
    fn on_client_certificate_verify(
        &mut self,
        message: &Message,
        mut pending: Pending,
        certificate: &Message,
    ) -> Result<()> {
        let (scheme, signature) = server::parse_certificate_verify(message.body())?;
        let config = Arc::clone(&self.config);
        let Some(verifier) = config.client_auth.verifier() else {
            return Err(internal("a client's certificate and nobody to judge it"));
        };
        if !verifier.schemes().contains(&scheme) {
            return Err(Error::illegal("a signature scheme that the CertificateRequest did not have"));
        }
        let certificate = server::Certificate::parse(certificate.body())?;
        let chain: Vec<&[u8]> = certificate.entries().map(|entry| entry.cert_data).collect();
        let Some(first) = chain.first() else { return Err(internal("a proof for no certificate")) };
        let signed = server::certificate_verify_input(false, &self.transcript.hash());
        let presented = PresentedByClient { chain: &chain, scheme, signature, signed: &signed };
        verifier.verify(&presented).map_err(|refused| Error::new(refused.alert(), refused.reason()))?;
        pending.client_certificate = Some(first.to_vec());
        self.transcript.add(message.as_bytes()).map_err(|_| internal("the transcript refused a message"))?;
        pending.hash = self.transcript.hash();
        self.state = State::WaitFinished(pending);
        Ok(())
    }

    fn on_finished(&mut self, message: &Message, pending: Pending) -> Result<()> {
        let given = server::parse_finished(message.body(), pending.hash.len())?;
        if !pending.key.verify(&pending.hash, given) {
            return Err(Error::new(AlertDescription::DecryptError, "the client's Finished does not check out"));
        }
        self.layer.set_read_keys(&pending.application)?;
        self.read_secret = Some(pending.application);
        self.layer.set_ccs_window(false);
        if let Some(plan) = &pending.ticket {
            self.issue_ticket(message, plan, pending.server_name.as_deref())?;
        }
        self.state = State::Connected {
            alpn: pending.alpn,
            server_name: pending.server_name,
            client_certificate: pending.client_certificate,
            resumed: pending.resumed,
        };
        Ok(())
    }

    /// One `NewSessionTicket` (section 4.7.1), under the application keys, as the first thing after the handshake. Its
    /// PSK comes from the whole handshake, the client's `Finished` included, so it is of this connection alone. If
    /// there is no ticket to give (no clock, no random bytes, a session that is over), none is sent, and the
    /// connection is as good without.
    fn issue_ticket(&mut self, finished: &Message, plan: &TicketPlan, server_name: Option<&str>) -> Result<()> {
        let config = Arc::clone(&self.config);
        let Some(tickets) = self.tickets(&config) else { return Ok(()) };
        self.transcript.add(finished.as_bytes()).map_err(|_| internal("the transcript refused a message"))?;
        let psk = plan.main.resumption(&self.transcript.hash()).psk(&TICKET_NONCE);
        let mut age_add = [0u8; 4];
        if self.random.fill(&mut age_add).is_err() {
            return Ok(());
        }
        let hash = self.layer.suite().hash();
        let Some((lifetime, sealed)) = tickets.issue(&psk, hash, plan.first, server_name) else { return Ok(()) };
        let message = ticket::write_new_session_ticket(lifetime, u32::from_be_bytes(age_add), &TICKET_NONCE, &sealed)?;
        self.layer.write_handshake(&message)?;
        self.sent_records += 1;
        Ok(())
    }
}

/// The `CertificateRequest` for `verifier` (section 4.4.2), with no context, as in every handshake.
fn certificate_request(verifier: &dyn ClientCertVerifier) -> Result<Vec<u8>> {
    let mut data = vec![(types::SIGNATURE_ALGORITHMS, extension::write_u16_list(verifier.schemes())?)];
    if !verifier.certificate_schemes().is_empty() {
        data.push((types::SIGNATURE_ALGORITHMS_CERT, extension::write_u16_list(verifier.certificate_schemes())?));
    }
    let list: Vec<Extension<'_>> = data.iter().map(|(kind, d)| Extension { kind: *kind, data: d }).collect();
    server::write_certificate_request(&[], &list)
}

impl std::fmt::Debug for ServerConnection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ServerConnection {{ {:?}, .. }}", self.status())
    }
}

#[cfg(test)]
pub(crate) mod harness {
    use super::*;

    /// A random source with a script: counts up from a seed, and can fail on the n-th call.
    pub(crate) struct Scripted {
        pub seed: u8,
        pub calls: usize,
        pub fail_on: Option<usize>,
    }

    impl Scripted {
        pub(crate) fn new(seed: u8) -> Scripted {
            Scripted { seed, calls: 0, fail_on: None }
        }
    }

    impl Random for Scripted {
        fn fill(&mut self, buf: &mut [u8]) -> std::result::Result<(), RandomError> {
            self.calls += 1;
            if self.fail_on == Some(self.calls) {
                return Err(RandomError);
            }
            for (i, b) in buf.iter_mut().enumerate() {
                *b = self.seed.wrapping_add(self.calls as u8).wrapping_add(i as u8);
            }
            Ok(())
        }
    }

    pub(crate) struct Failing;

    impl Signer for Failing {
        fn algorithm(&self) -> u16 {
            0x0403
        }
        fn sign(&self, _: &[u8]) -> std::result::Result<Vec<u8>, SignError> {
            Err(SignError)
        }
    }

    /// Sets the count of our updates, to reach the limit of the epoch without 2^48 of them.
    pub(crate) fn set_write_epoch(conn: &mut ServerConnection, epoch: u64) {
        conn.write_epoch = epoch;
    }

    /// Sets the count of the records under the write key, to reach the limit of a cipher without 2^24 of them.
    pub(crate) fn set_sent_records(conn: &mut ServerConnection, records: u64) {
        conn.sent_records = records;
    }

    pub(crate) fn key() -> crypto::p256::SigningKey {
        crypto::p256::SigningKey::from_bytes(&[7u8; 32]).expect("a key")
    }

    pub(crate) fn chain() -> Vec<Vec<u8>> {
        vec![vec![0x30, 3, 1, 2, 3], vec![0x30, 2, 9, 9]]
    }

    /// A server with session tickets of an hour, and the clock that they read.
    pub(crate) fn config_with_tickets() -> (ServerConfig, crate::ticket::harness::Hands) {
        let (tickets, hands) = crate::ticket::harness::tickets();
        let mut config = config();
        config.tickets = Some(Arc::new(tickets));
        (config, hands)
    }

    pub(crate) fn config() -> ServerConfig {
        let mut config = ServerConfig::new(chain(), Box::new(EcdsaP256(key())));
        config.alpn = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        config
    }

    pub(crate) fn connection(config: ServerConfig) -> ServerConnection {
        ServerConnection::new(Arc::new(config), Box::new(Scripted::new(40)))
    }
}
