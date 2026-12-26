//! TLS 1.3 for QUIC (RFC 9001): the handshake of `connection` and `client` with its messages carried by the CRYPTO
//! frames of the caller in place of TLS records. The handshake code is the same; what differs is below it, in
//! [`Layer`]: over a stream it is the record layer, for QUIC it is [`CryptoLayer`], which seals nothing and hands the
//! traffic secrets out.
//!
//! ```text
//!   receive(level, bytes) -> CryptoLayer -> messages -> the machine -> CryptoLayer -> next_output()
//! ```
//!
//! The caller gives the bytes of each encryption level in order, without holes and without repeats (CRYPTO frames
//! come in any order: the caller joins them), and takes [`Output`]s in the order in which they happened: bytes to
//! send at a level, and secrets to install. A secret for a level comes before the bytes that need it.
//!
//! # Levels (section 4.1.4)
//!
//! | Level | Server | Client |
//! |---|---|---|
//! | `Initial` | reads the `ClientHello`, writes the ServerHello or a HelloRetryRequest | the other way round |
//! | `Handshake` | secrets for both directions with the ServerHello | the same, when the ServerHello has come |
//! | `Application` | write secret with its flight, read secret with the client's `Finished` (section 5.7) | both with the server's `Finished` |
//!
//! A server may ask for the client's certificate (`ServerConfig::client_auth`), in the handshake and as over records: the
//! request and the answer are bytes of the `Handshake` level. After the handshake nobody may ask (section 4.4).
//! The write secret of the `Application` level comes before the client has said who it is: whoever sends with it before
//! `is_complete` sends to a stranger, also if the server lets nobody in without a certificate.
//!
//! There is no 0-RTT: no ticket is sent or kept, and none is offered. The AEAD is always that of
//! [`CIPHER_SUITE`]. The key update of QUIC (section 6) needs nothing from here.
//!
//! # What is refused
//!
//! What the machines refuse over records is refused here with the same alert, which is a CRYPTO_ERROR for the caller
//! (section 4.8: 0x0100 plus the alert). No alert is ever written. And what only QUIC refuses:
//!
//! | Input | Refusal |
//! |---|---|
//! | Bytes at a level that TLS has moved past, or left over when it moves on (section 4.1.3) | `Violation` |
//! | A `ClientHello` with a session id: the compatibility mode (section 8.4) | `Violation` |
//! | A `CertificateRequest` after the handshake (section 4.4) | `Violation` |
//! | A `NewSessionTicket` whose `early_data` is not 0xffffffff (section 4.6.1) | `Violation` |
//! | A `NewSessionTicket` that does not parse | `decode_error` |
//! | A `KeyUpdate` (section 6) | `unexpected_message` |
//! | A hello or EncryptedExtensions without transport parameters (section 8.2) | `missing_extension` |
//! | No application protocol agreed on (section 8.1), at either side | `no_application_protocol` |
//!
//! Over records the transport parameters extension is `unsupported_extension` (section 8.2), for a server and a client.
//!
//! # Bounds
//!
//! One message (`limits.max_message`) and one piece of at most 2^14 bytes wait for the rest of a message. The
//! outputs are those of one handshake: at most a HelloRetryRequest or second hello, one flight and four secrets. After
//! the handshake nothing is kept and nothing is written. The peer's transport parameters are at most 2^16 - 1 bytes
//! and are not read here: `http3::quic::params` does that.
//!
//! # Status
//!
//! Tested and not proved, with no outside review, as the rest of the crate. The secrets are not wiped from memory.

use std::collections::VecDeque;
use std::sync::Arc;

use crate::client::{ClientConfig, ClientConnection, StartError};
use crate::client_hello::ClientHello;
use crate::connection::{Failed, Random, ServerConfig, ServerConnection};
use crate::error::{Alert, AlertDescription, Error, Result};
use crate::extension::{Extensions, types};
use crate::handshake::{Message, MessageReader, types as handshake_types};
use crate::reader::Reader;
use crate::recordlayer::{Event, RecordLayer};
use crate::schedule::TrafficSecret;
use crate::suite::Suite;

pub use crate::negotiate::CIPHER_SUITE;

/// The most bytes that go to the message reader at once.
const MAX_PIECE: usize = 1 << 14;

/// The encryption level of handshake bytes or of a secret (section 4.1.4; 0-RTT is never used).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Initial,
    Handshake,
    Application,
}

/// A traffic secret for one direction of one level. The packet keys come from it with the labels of RFC 9001
/// section 5.1, not with those of TLS records.
pub struct Secret([u8; 32]);

impl Secret {
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(..)")
    }
}

/// What the handshake wants done, in order.
#[derive(Debug)]
pub enum Output {
    /// Bytes for the CRYPTO frames of a level, after all that came before at that level.
    Crypto { level: Level, bytes: Vec<u8> },
    /// Packets of this level can be opened from now on.
    ReadSecret { level: Level, secret: Secret },
    /// Packets of this level can be sealed from now on.
    WriteSecret { level: Level, secret: Secret },
}

/// Why the handshake failed, and so with what error code the connection closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// CRYPTO_ERROR: 0x0100 plus this alert (section 4.8).
    Alert(AlertDescription, &'static str),
    /// PROTOCOL_VIOLATION.
    Violation(&'static str),
}

/// What carries the messages of a machine: TLS records or CRYPTO frames. The methods are those of `RecordLayer`.
pub(crate) enum Layer {
    Records(RecordLayer),
    Quic(CryptoLayer),
}

impl Layer {
    pub(crate) fn push(&mut self, bytes: &[u8]) -> usize {
        match self {
            Layer::Records(records) => records.push(bytes),
            Layer::Quic(crypto) => crypto.push(bytes),
        }
    }

    pub(crate) fn next(&mut self) -> Result<Option<Event>> {
        match self {
            Layer::Records(records) => records.next(),
            Layer::Quic(crypto) => crypto.next(),
        }
    }

    /// The suites that this side offers or takes, the preferred one first.
    pub(crate) fn suites(&self) -> &'static [Suite] {
        Suite::preferred(self.is_quic())
    }

    /// The suite that the handshake chose. (QUIC has one, and protects its packets itself.)
    pub(crate) fn set_suite(&mut self, suite: Suite) {
        if let Layer::Records(records) = self {
            records.set_suite(suite);
        }
    }

    pub(crate) fn suite(&self) -> Suite {
        match self {
            Layer::Records(records) => records.suite(),
            Layer::Quic(_) => Suite::ChaCha20Poly1305,
        }
    }

    pub(crate) fn output_len(&self) -> usize {
        match self {
            Layer::Records(records) => records.output_len(),
            Layer::Quic(_) => 0,
        }
    }

    pub(crate) fn take_output(&mut self) -> Vec<u8> {
        match self {
            Layer::Records(records) => records.take_output(),
            Layer::Quic(_) => Vec::new(),
        }
    }

    pub(crate) fn set_ccs_window(&mut self, open: bool) {
        if let Layer::Records(records) = self {
            records.set_ccs_window(open);
        }
    }

    pub(crate) fn set_read_keys(&mut self, secret: &TrafficSecret) -> Result<()> {
        match self {
            Layer::Records(records) => records.set_read_keys(secret),
            Layer::Quic(crypto) => crypto.set_read_secret(secret),
        }
    }

    /// The client's handshake keys, as soon as they are known. A client over records starts to use them with its
    /// `Finished`, but QUIC must acknowledge packets of the Handshake level before that.
    pub(crate) fn prepare_write_keys(&mut self, secret: &TrafficSecret) {
        if let Layer::Quic(crypto) = self {
            crypto.set_write_secret(secret);
            crypto.is_prepared = true;
        }
    }

    pub(crate) fn set_write_keys(&mut self, secret: &TrafficSecret) {
        match self {
            Layer::Records(records) => records.set_write_keys(secret),
            // (the secret that `prepare_write_keys` gave already)
            Layer::Quic(crypto) if crypto.is_prepared => crypto.is_prepared = false,
            Layer::Quic(crypto) => crypto.set_write_secret(secret),
        }
    }

    pub(crate) fn write_handshake(&mut self, message: &[u8]) -> Result<()> {
        match self {
            Layer::Records(records) => records.write_handshake(message),
            Layer::Quic(crypto) => {
                crypto.write(message);
                Ok(())
            }
        }
    }

    /// (QUIC has no alerts: the caller of [`QuicHandshake`] gets the [`Refusal`])
    pub(crate) fn write_alert(&mut self, alert: Alert) -> Result<()> {
        match self {
            Layer::Records(records) => records.write_alert(alert),
            Layer::Quic(_) => Ok(()),
        }
    }

    pub(crate) fn write_data(&mut self, data: &[u8]) -> Result<()> {
        match self {
            Layer::Records(records) => records.write_data(data),
            Layer::Quic(_) => Err(Error::internal("application data through the TLS of a QUIC connection")),
        }
    }

    pub(crate) fn write_compatibility_ccs(&mut self) -> Result<()> {
        match self {
            Layer::Records(records) => records.write_compatibility_ccs(),
            Layer::Quic(_) => Err(Error::internal("a change_cipher_spec in QUIC")),
        }
    }

    pub(crate) fn is_quic(&self) -> bool {
        matches!(self, Layer::Quic(_))
    }

    /// Our transport parameters, for the hello or the EncryptedExtensions.
    pub(crate) fn our_params(&self) -> Option<&[u8]> {
        match self {
            Layer::Records(_) => None,
            Layer::Quic(crypto) => Some(&crypto.ours),
        }
    }

    /// The rules of QUIC for a hello that TLS accepts (sections 8.2 and 8.4). A second hello is the first again but
    /// for its share, so the first is the one to judge.
    pub(crate) fn check_client_hello(&mut self, hello: &ClientHello<'_>) -> Result<()> {
        let theirs = hello.extensions.as_ref().and_then(|list| list.get(types::QUIC_TRANSPORT_PARAMETERS));
        match self {
            Layer::Records(_) if theirs.is_some() => Err(Error::new(
                AlertDescription::UnsupportedExtension,
                "QUIC transport parameters on a connection that is not QUIC",
            )),
            Layer::Records(_) => Ok(()),
            Layer::Quic(crypto) => {
                if !hello.legacy_session_id.is_empty() {
                    return Err(crypto.violate("a session id in the ClientHello of a QUIC connection"));
                }
                crypto.set_theirs(theirs)
            }
        }
    }

    /// The rules of QUIC for EncryptedExtensions (section 8.2): `theirs` is what the extension held, if it was there.
    pub(crate) fn check_server_params(&mut self, theirs: Option<&[u8]>) -> Result<()> {
        match self {
            Layer::Records(_) => Ok(()),
            Layer::Quic(crypto) => crypto.set_theirs(theirs),
        }
    }

    /// Section 8.1: QUIC goes on only with an application protocol that both sides named.
    pub(crate) fn check_alpn(&self, alpn: Option<&[u8]>) -> Result<()> {
        if self.is_quic() && alpn.is_none() {
            return Err(Error::new(AlertDescription::NoApplicationProtocol, "no application protocol for QUIC"));
        }
        Ok(())
    }
}

/// The messages of one QUIC connection, by level (see the module doc).
pub(crate) struct CryptoLayer {
    reader: MessageReader,
    /// The level of the bytes that `push` is given.
    offered: Level,
    read_level: Level,
    write_level: Level,
    is_client: bool,
    is_prepared: bool,
    outputs: VecDeque<Output>,
    ours: Vec<u8>,
    theirs: Option<Vec<u8>>,
    /// What `push` refused: `next` reports it.
    refused: Option<Error>,
    /// Set if the failure is a PROTOCOL_VIOLATION and not an alert.
    violation: Option<&'static str>,
}

impl CryptoLayer {
    fn new(max_message: usize, ours: Vec<u8>, is_client: bool) -> CryptoLayer {
        CryptoLayer {
            reader: MessageReader::new(max_message),
            offered: Level::Initial,
            read_level: Level::Initial,
            write_level: Level::Initial,
            is_client,
            is_prepared: false,
            outputs: VecDeque::new(),
            ours,
            theirs: None,
            refused: None,
            violation: None,
        }
    }

    /// The error that ends the machine; the alert in it is not used.
    fn violate(&mut self, reason: &'static str) -> Error {
        self.violation = Some(reason);
        Error::new(AlertDescription::UnexpectedMessage, reason)
    }

    fn push(&mut self, bytes: &[u8]) -> usize {
        let piece = &bytes[..bytes.len().min(MAX_PIECE)];
        if self.offered < self.read_level {
            self.refused = Some(self.violate("handshake bytes at a level that is finished"));
        } else if self.offered > self.read_level {
            // (the caller has no secret for such a level yet)
            self.refused = Some(Error::internal("handshake bytes at a level that has not begun"));
        } else if let Err(error) = self.reader.feed(piece) {
            self.refused = Some(error);
        }
        piece.len()
    }

    fn next(&mut self) -> Result<Option<Event>> {
        if let Some(error) = self.refused.take() {
            return Err(error);
        }
        let Some(message) = self.reader.next_message()? else { return Ok(None) };
        self.check(&message)?;
        Ok(Some(Event::Message(message)))
    }

    /// The messages that QUIC takes differently from TLS over records.
    fn check(&mut self, message: &Message) -> Result<()> {
        let is_done = self.read_level == Level::Application;
        match message.msg_type() {
            handshake_types::KEY_UPDATE => {
                Err(Error::new(AlertDescription::UnexpectedMessage, "a TLS KeyUpdate in a QUIC connection"))
            }
            handshake_types::CERTIFICATE_REQUEST if is_done && self.is_client => {
                Err(self.violate("a CertificateRequest after the handshake"))
            }
            handshake_types::NEW_SESSION_TICKET if is_done && self.is_client => match ticket_early_data(message)? {
                None | Some(u32::MAX) => Ok(()),
                Some(_) => Err(self.violate("a ticket whose max_early_data_size is not 0xffffffff")),
            },
            _ => Ok(()),
        }
    }

    fn set_read_secret(&mut self, secret: &TrafficSecret) -> Result<()> {
        if !self.reader.at_boundary() {
            return Err(self.violate("handshake bytes left over at a level that is finished"));
        }
        self.read_level = above(self.read_level)?;
        self.outputs.push_back(Output::ReadSecret { level: self.read_level, secret: Secret(secret.bytes()) });
        Ok(())
    }

    fn set_write_secret(&mut self, secret: &TrafficSecret) {
        // (a machine sets two write secrets and no more: its own updates come only from `write` and from a
        // `KeyUpdate`, which `check` refuses)
        if let Ok(level) = above(self.write_level) {
            self.write_level = level;
            self.outputs.push_back(Output::WriteSecret { level, secret: Secret(secret.bytes()) });
        }
    }

    fn write(&mut self, message: &[u8]) {
        if let Some(Output::Crypto { level, bytes }) = self.outputs.back_mut() {
            if *level == self.write_level {
                bytes.extend_from_slice(message);
                return;
            }
        }
        self.outputs.push_back(Output::Crypto { level: self.write_level, bytes: message.to_vec() });
    }

    fn set_theirs(&mut self, theirs: Option<&[u8]>) -> Result<()> {
        let Some(theirs) = theirs else {
            return Err(Error::new(AlertDescription::MissingExtension, "no QUIC transport parameters"));
        };
        self.theirs = Some(theirs.to_vec());
        Ok(())
    }
}

fn above(level: Level) -> Result<Level> {
    match level {
        Level::Initial => Ok(Level::Handshake),
        Level::Handshake => Ok(Level::Application),
        Level::Application => Err(Error::internal("a secret after those of the last level")),
    }
}

/// The `max_early_data_size` of a `NewSessionTicket` (RFC 9846 section 4.7.1), if it has one. The ticket is not kept.
fn ticket_early_data(message: &Message) -> Result<Option<u32>> {
    let mut r = Reader::new(message.body());
    r.take(8)?; // ticket_lifetime, ticket_age_add
    r.vec8()?; // ticket_nonce
    if r.vec16()?.is_empty() {
        return Err(Error::decode("a NewSessionTicket with an empty ticket"));
    }
    let extensions = Extensions::read(&mut r)?;
    r.finish()?;
    match extensions.get(types::EARLY_DATA) {
        None => Ok(None),
        Some(data) => match <[u8; 4]>::try_from(data) {
            Ok(size) => Ok(Some(u32::from_be_bytes(size))),
            Err(_) => Err(Error::decode("an early_data in a NewSessionTicket that is not four bytes")),
        },
    }
}

enum Machine {
    Server(ServerConnection),
    Client(ClientConnection),
}

/// The TLS of one QUIC connection (see the module doc).
pub struct QuicHandshake {
    machine: Machine,
}

#[cfg(test)]
impl QuicHandshake {
    /// Whether a client has what a session is made of. (It never has: nothing is resumed over QUIC.)
    pub(crate) fn keeps_tickets(&self) -> bool {
        match &self.machine {
            Machine::Client(client) => crate::client::harness::keeps_tickets(client),
            Machine::Server(_) => false,
        }
    }
}

fn check_config(alpn: &[Vec<u8>], params: &[u8]) -> std::result::Result<(), StartError> {
    if alpn.is_empty() {
        return Err(StartError::BadConfig("QUIC needs an application protocol"));
    }
    if params.len() > u16::MAX as usize {
        return Err(StartError::BadConfig("transport parameters longer than an extension"));
    }
    Ok(())
}

impl QuicHandshake {
    /// The server's side. `params` are its encoded transport parameters. Refused if the configuration names no
    /// application protocol: every handshake would fail.
    pub fn server(
        config: Arc<ServerConfig>,
        random: Box<dyn Random>,
        params: Vec<u8>,
    ) -> std::result::Result<QuicHandshake, StartError> {
        check_config(&config.alpn, &params)?;
        let layer = Layer::Quic(CryptoLayer::new(config.limits.max_message, params, false));
        Ok(QuicHandshake { machine: Machine::Server(ServerConnection::with_layer(config, random, layer)) })
    }

    /// The client's side, with its `ClientHello` as the first output.
    pub fn client(
        config: Arc<ClientConfig>,
        random: Box<dyn Random>,
        params: Vec<u8>,
    ) -> std::result::Result<QuicHandshake, StartError> {
        check_config(&config.alpn, &params)?;
        let layer = Layer::Quic(CryptoLayer::new(config.limits.max_message, params, true));
        Ok(QuicHandshake { machine: Machine::Client(ClientConnection::with_layer(config, random, layer)?) })
    }

    /// The next bytes of a level (see the module doc). After a refusal every call gives the same one.
    pub fn receive(&mut self, level: Level, bytes: &[u8]) -> std::result::Result<(), Refusal> {
        self.crypto_mut().offered = level;
        for piece in bytes.chunks(MAX_PIECE) {
            let result = match &mut self.machine {
                Machine::Server(machine) => machine.receive(piece),
                Machine::Client(machine) => machine.receive(piece),
            };
            result.map_err(|failed| self.refusal(failed))?;
        }
        Ok(())
    }

    fn refusal(&self, failed: Failed) -> Refusal {
        match self.crypto().violation {
            Some(reason) => Refusal::Violation(reason),
            None => Refusal::Alert(failed.alert.description, failed.reason),
        }
    }

    pub fn next_output(&mut self) -> Option<Output> {
        self.crypto_mut().outputs.pop_front()
    }

    /// The level whose bytes TLS waits for. Bytes of an earlier level are refused.
    pub fn read_level(&self) -> Level {
        self.crypto().read_level
    }

    /// The peer's transport parameters, not decoded, once its hello or EncryptedExtensions has come. **They are the
    /// peer's word only when `is_complete`** (section 8.2).
    pub fn peer_params(&self) -> Option<&[u8]> {
        self.crypto().theirs.as_deref()
    }

    /// Section 4.1.1: our `Finished` is made and the peer's has been checked.
    pub fn is_complete(&self) -> bool {
        self.crypto().read_level == Level::Application
    }

    /// The application protocol, once `is_complete`.
    pub fn alpn(&self) -> Option<&[u8]> {
        match &self.machine {
            Machine::Server(machine) => machine.alpn(),
            Machine::Client(machine) => machine.alpn(),
        }
    }

    /// Who the client is, for a server that asked (`ServerConnection::client_certificate`), once `is_complete`. Always
    /// `None` at the client's side.
    pub fn client_certificate(&self) -> Option<&[u8]> {
        match &self.machine {
            Machine::Server(machine) => machine.client_certificate(),
            Machine::Client(_) => None,
        }
    }

    fn crypto(&self) -> &CryptoLayer {
        let layer = match &self.machine {
            Machine::Server(machine) => &machine.layer,
            Machine::Client(machine) => &machine.layer,
        };
        match layer {
            Layer::Quic(crypto) => crypto,
            Layer::Records(_) => unreachable!("a QuicHandshake is made with a CryptoLayer"),
        }
    }

    fn crypto_mut(&mut self) -> &mut CryptoLayer {
        let layer = match &mut self.machine {
            Machine::Server(machine) => &mut machine.layer,
            Machine::Client(machine) => &mut machine.layer,
        };
        match layer {
            Layer::Quic(crypto) => crypto,
            Layer::Records(_) => unreachable!("a QuicHandshake is made with a CryptoLayer"),
        }
    }
}
