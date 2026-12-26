//! One connection of QUIC version 1 (RFC 9000, RFC 9001): the modules beside it, and
//! the handshake of `tls`, joined. Datagrams go in and come out as bytes.
//!
//! | Rule | Where |
//! |---|---|
//! | three packet number spaces, each with its own keys (9000 section 12.3) | `Space` |
//! | which packets are dropped without an answer (9000 sections 5.2, 7.2, 14.1) | `is_for_us` |
//! | a level's keys are thrown away once it is over (9001 section 4.9) | `discard` |
//! | the handshake is confirmed (9001 section 4.1.2) | `confirm` |
//! | limits on the use of a key (9001 section 6.6) | `MAX_FORGED`, `MAX_INITIAL` |
//! | several packets in a datagram, and full datagrams (9000 sections 12.2, 14.1) | `send` |
//! | a datagram from another address counts only once the handshake is confirmed (9000 section 9) | `receive` |
//! | another network has another round-trip time and window (9000 section 9.4) | `on_moved` |
//!
//! It is pure: each call takes `now` in microseconds, as `recovery` does, and random
//! bytes come from the caller. After every call that takes `now`, call `send` until
//! it gives nothing, and set one timer to `timer`.
//!
//! A hostile peer can't make it grow: besides the bounds of the modules, `handshake`
//! holds 64 KiB for each level, a packet that no key opens yet is dropped and comes
//! again, and a peer that never acknowledges is not answered for ever (`MAX_QUIET`).
//!
//! A client follows one Retry packet and carries tokens; `token` makes and checks them.
//!
//! A server follows a client that comes from another address (`places`).
//!
//! Never absorbs sockets, which connection a datagram belongs to, 0-RTT, or a move of a
//! client that is its own wish.

use super::acks::{Acks, Ecn};
use super::error::{Discard, ErrorCode, TransportError};
use super::frame::Frame;
use super::handshake::Handshake;
use super::header::{self, Header, Kind, Packet, Protected, TAG_LEN};
use super::ids::{self, Ids, Seen};
use super::lifetime::{Cause, Lifetime, Phase};
use super::number;
use super::params::{self, Params};
use super::path::{FULL_DATAGRAM, LEAST_DATAGRAM};
use super::phases::Phases;
use super::places::{Came, Places, Probe};
use super::protect::{self, Keys, OpenError, Opened, Suite};
use super::recovery::{Content, INITIAL_RTT, Recovery, Sent, Space, Timeout};
use super::streams::{SentFrame, Streams};
use super::token::MAX_TOKEN;
use super::{MAX_CONNECTION_ID, Side, VERSION};
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;
use tls::client::{self, ClientConfig};
use tls::connection::{Random, ServerConfig};
use tls::quic::{Level, Output, QuicHandshake, Refusal};

/// How many packets may fail to open, over all keys of a connection: the integrity
/// limit of ChaCha20-Poly1305 (RFC 9001 section 6.6). That of AES-128-GCM, which
/// protects only Initial packets, is higher.
pub const MAX_FORGED: u64 = 1 << 36;

/// How many Initial packets this side seals. The confidentiality limit of AES-128-GCM
/// is 2^23 (RFC 9001 section 6.6); a few are left for CONNECTION_CLOSE. The other
/// packets have ChaCha20-Poly1305, whose limit is above the highest packet number.
pub const MAX_INITIAL: u64 = (1 << 23) - 64;

/// Once so many packets wait in a space that asked for no acknowledgment, the next
/// ones ask (RFC 9000 section 13.2.4). Otherwise this side would never forget them.
const ASK_AFTER: usize = 32;

/// How many of them wait at most. After that the peer gets no ACK frame in a packet of
/// its own until it acknowledges some itself.
pub const MAX_QUIET: usize = 1024;

/// The shortest ID that a client may choose for the server (RFC 9000 section 7.2).
pub const MIN_ORIGINAL: usize = 8;

/// A packet's length then always takes two bytes.
const MAX_DATAGRAM: usize = 0x3fff;

/// How many full datagrams may go at once before pacing spreads them (RFC 9002
/// section 7.7).
const BURST: u64 = 10;

/// A packet with less room for its frames isn't worth its header.
const MIN_ROOM: usize = 32;

/// How many packets a probe sends (RFC 9002 section 6.2.4).
const PROBES: u8 = 2;

/// The type of a CRYPTO frame, for the errors of TLS.
const CRYPTO: u64 = 0x06;

const SPACES: [Space; 3] = [Space::Initial, Space::Handshake, Space::Application];

/// What the program decides about its connections.
#[derive(Clone, Debug)]
pub struct Config {
    /// The transport parameters to send. The connection fills in the IDs.
    pub params: Params,
    /// The largest datagram to send, from 1200 bytes on. Nothing here finds out
    /// whether the path takes more.
    pub max_datagram: usize,
    /// How many bytes of each stream wait for the peer.
    pub send_buffer: usize,
    /// After how many packets the 1-RTT keys are updated.
    pub update_after: u64,
}

/// What a connection starts from.
#[derive(Clone, Debug)]
pub struct Start {
    pub config: Config,
    /// The ID of this side. The peer sends it in each packet.
    pub source: Vec<u8>,
    /// The Destination Connection ID of the client's very first packet: at least 8
    /// bytes that nobody can guess.
    pub original: Vec<u8>,
    /// Where the other side is.
    pub peer: SocketAddr,
    pub now: u64,
}

/// The client that a server starts a connection for.
#[derive(Clone, Debug)]
pub struct Arrival {
    /// The Source Connection ID of its packet.
    pub id: Vec<u8>,
    /// The ID that a Retry packet gave it, if it answers one: the packet's destination.
    pub retry: Option<Vec<u8>>,
    /// A token showed that it is at its address.
    pub is_validated: bool,
}

/// Why a connection can't start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartError {
    /// An ID is over 20 bytes, or the client's first one under 8.
    Id,
    /// `max_datagram` is under 1200 bytes.
    Datagram,
    /// A transport parameter that can't be sent.
    Params,
    /// The token is over `MAX_TOKEN` bytes.
    Token,
    Tls(client::StartError),
}

/// What a packet carried that matters after it was sent.
#[derive(Clone, Debug)]
enum Carried {
    Handshake { offset: u64, len: u64 },
    Stream(SentFrame),
    Id(Frame),
    Done,
    /// The token with this number.
    Token(u64),
    /// An ACK frame, with what `Acks::on_ack_arrived` wants to know.
    Told(u64),
}

/// A packet that was sent and is neither acknowledged nor lost.
#[derive(Clone, Debug)]
struct Kept {
    is_asking: bool,
    carried: Vec<Carried>,
}

/// A token for a later connection of the client.
struct Offered {
    token: Vec<u8>,
    number: u64,
    /// It has to be sent, or sent again.
    is_due: bool,
}

/// The keys of Initial or of Handshake packets.
#[derive(Clone, Default)]
struct Pair {
    reading: Option<Keys>,
    writing: Option<Keys>,
}

/// A packet that is about to be sealed.
struct Plan {
    space: Space,
    header: Header,
    number: u64,
    number_len: usize,
    /// Of the header and the tag.
    overhead: usize,
    frames: Vec<Frame>,
    payload: Vec<u8>,
    carried: Vec<Carried>,
}

pub struct Connection {
    side: Side,
    ours: Params,
    source: Vec<u8>,
    original: Vec<u8>,
    /// The Source Connection ID of the server's Retry packet, if there was one.
    retry: Option<Vec<u8>>,
    /// What a client puts in its Initial packets.
    token: Vec<u8>,
    /// What a server gives the client for a later connection, until it arrives.
    offered: Option<Offered>,
    /// How many there were.
    offers: u64,
    /// The last that a client got for a later connection.
    given: Option<Vec<u8>>,
    /// The Source Connection ID of the peer. A client learns it from the first packet.
    peer: Option<Vec<u8>>,
    max_datagram: usize,
    update_after: u64,
    tls: QuicHandshake,
    levels: [Handshake; 3],
    /// Of Initial and of Handshake packets.
    pairs: [Pair; 2],
    phases: Phases,
    pub(crate) forged: u64,
    pub(crate) max_initial: u64,
    recovery: Recovery,
    acks: Acks,
    ids: Ids,
    places: Places,
    lifetime: Lifetime,
    streams: Streams,
    sent: [BTreeMap<u64, Kept>; 3],
    /// How many packets in `sent` ask for no acknowledgment.
    quiet: [usize; 3],
    largest_acked: [Option<u64>; 3],
    /// How many probes are to be sent, whatever the congestion window says.
    probes: [u8; 3],
    /// The peer's `ack_delay_exponent`, once its transport parameters came.
    delay_exponent: Option<u64>,
    is_confirmed: bool,
    /// A HANDSHAKE_DONE frame has to be sent.
    wants_done: bool,
    /// How many bytes went faster than the pace, up to the time `paced_at`.
    ahead: u64,
    paced_at: u64,
    /// Data waits for this time.
    pace_timer: Option<u64>,
    /// IDs of this side that the peer has given up.
    retired: Vec<Vec<u8>>,
}

fn level(space: Space) -> Level {
    match space {
        Space::Initial => Level::Initial,
        Space::Handshake => Level::Handshake,
        Space::Application => Level::Application,
    }
}

fn error(code: ErrorCode, frame_type: u64) -> TransportError {
    TransportError { code, frame_type }
}

impl Connection {
    /// A client that is about to send its first packet. `token` is empty, or one that an
    /// earlier connection to this server got (`take_token`). It should be used once.
    pub fn client(
        start: Start,
        token: Vec<u8>,
        config: Arc<ClientConfig>,
        mut random: Box<dyn Random>,
    ) -> Result<Connection, StartError> {
        if token.len() > MAX_TOKEN {
            return Err(StartError::Token);
        }
        let ours = Connection::check(&start)?;
        let bytes = ours.encode(Side::Client).ok_or(StartError::Params)?;
        let secret = Connection::secret(&mut *random)?;
        let tls = QuicHandshake::client(config, random, bytes).map_err(StartError::Tls)?;
        let mut it = Connection::new(start, Side::Client, ours, None, tls, secret);
        it.token = token;
        Ok(it)
    }

    /// A server for the client that `arrival` tells of. Its packet still goes to
    /// `receive`. `start.original` is that packet's destination, or after a Retry packet
    /// what the token says (`Verdict::Retried`).
    ///
    /// The streams that this side opens can be sent before the client's `Finished` has come. So with a
    /// `ServerConfig` whose `client_auth` asks for a certificate, whoever sends before `is_complete` sends to a
    /// stranger, also under `ClientAuth::Required`. Who the client is cannot be read here yet.
    pub fn server(
        start: Start,
        arrival: Arrival,
        config: Arc<ServerConfig>,
        mut random: Box<dyn Random>,
    ) -> Result<Connection, StartError> {
        let mut ours = Connection::check(&start)?;
        if arrival.id.len() > MAX_CONNECTION_ID || arrival.retry.as_ref().is_some_and(|it| it.len() > MAX_CONNECTION_ID)
        {
            return Err(StartError::Id);
        }
        ours.original_destination_connection_id = Some(start.original.clone());
        ours.retry_source_connection_id = arrival.retry.clone();
        let bytes = ours.encode(Side::Server).ok_or(StartError::Params)?;
        let secret = Connection::secret(&mut *random)?;
        let tls = QuicHandshake::server(config, random, bytes).map_err(StartError::Tls)?;
        Ok(Connection::new(start, Side::Server, ours, Some(arrival), tls, secret))
    }

    /// What the challenges of `places` come from.
    fn secret(random: &mut dyn Random) -> Result<[u8; 32], StartError> {
        let mut secret = [0; 32];
        random.fill(&mut secret).map_err(|_| StartError::Tls(client::StartError::NoRandom))?;
        Ok(secret)
    }

    /// The transport parameters to send, if the connection can start.
    fn check(start: &Start) -> Result<Params, StartError> {
        if start.source.len() > MAX_CONNECTION_ID || !(MIN_ORIGINAL..=MAX_CONNECTION_ID).contains(&start.original.len())
        {
            return Err(StartError::Id);
        }
        if start.config.max_datagram < FULL_DATAGRAM {
            return Err(StartError::Datagram);
        }
        let mut ours = start.config.params.clone();
        // No socket here has a second address to prefer.
        if ours.preferred_address.is_some() {
            return Err(StartError::Params);
        }
        ours.initial_source_connection_id = Some(start.source.clone());
        Ok(ours)
    }

    pub(crate) fn new(
        start: Start,
        side: Side,
        ours: Params,
        arrival: Option<Arrival>,
        tls: QuicHandshake,
        secret: [u8; 32],
    ) -> Connection {
        let Start { config, source, original, peer: address, now } = start;
        let is_validated = arrival.as_ref().is_none_or(|it| it.is_validated);
        let (peer, retry) = arrival.map_or((None, None), |it| (Some(it.id), it.retry));
        let (client_keys, server_keys) = protect::initial_keys(retry.as_ref().unwrap_or(&original));
        let (reading, writing) = match side {
            Side::Client => (server_keys, client_keys),
            Side::Server => (client_keys, server_keys),
        };
        let max_datagram = config.max_datagram.min(MAX_DATAGRAM);
        let mut it = Connection {
            side,
            max_datagram,
            update_after: config.update_after,
            tls,
            levels: Default::default(),
            pairs: [Pair { reading: Some(reading), writing: Some(writing) }, Pair::default()],
            phases: Phases::default(),
            forged: 0,
            max_initial: MAX_INITIAL,
            recovery: Recovery::new(side, max_datagram as u64, INITIAL_RTT),
            acks: Acks::new(&ours),
            // The client writes to an ID of its own making until it has the server's.
            ids: Ids::new(&ours, &source, peer.as_ref().unwrap_or(&original)),
            places: Places::new(address, is_validated, secret),
            lifetime: Lifetime::new(&ours, now),
            streams: Streams::new(side, &ours, config.send_buffer),
            sent: Default::default(),
            largest_acked: [None; 3],
            probes: [0; 3],
            quiet: [0; 3],
            delay_exponent: None,
            is_confirmed: false,
            wants_done: false,
            ahead: 0,
            paced_at: now,
            pace_timer: None,
            retired: Vec::new(),
            ours,
            source,
            original,
            retry,
            token: Vec::new(),
            offered: None,
            offers: 0,
            given: None,
            peer,
        };
        // A client's hello. A server has nothing to say yet.
        if let Err(error) = it.take_outputs(now) {
            it.fail(error, "", now);
        }
        it.set_blocked(now);
        it
    }

    pub fn side(&self) -> Side {
        self.side
    }

    /// Whether the connection is open, or how far its end is.
    pub fn phase(&self) -> Phase {
        self.lifetime.phase()
    }

    /// Why the connection ended or is ending.
    pub fn cause(&self) -> Option<&Cause> {
        self.lifetime.cause()
    }

    /// TLS is done: the peer is who it says, and has the same transcript.
    pub fn is_complete(&self) -> bool {
        self.tls.is_complete()
    }

    /// This side knows that the peer is done too (RFC 9001 section 4.1.2).
    pub fn is_confirmed(&self) -> bool {
        self.is_confirmed
    }

    /// The protocol of the application that both sides chose.
    pub fn alpn(&self) -> Option<&[u8]> {
        self.tls.alpn()
    }

    /// The last address that the peer has shown to be at. While it moves, or while somebody
    /// claims so, packets may go to another.
    pub fn peer_address(&self) -> SocketAddr {
        self.places.shown()
    }

    /// The streams: to open, accept, read, write and end them. Their frames are this
    /// module's to give and to take.
    pub fn streams(&mut self) -> &mut Streams {
        &mut self.streams
    }

    /// How many new IDs the peer still wants from this side.
    pub fn needed_ids(&self) -> usize {
        self.ids.needed()
    }

    /// Gives the peer another ID of this side, as long as the first, with the token of
    /// its stateless reset. Returns whether it was taken.
    pub fn issue_id(&mut self, id: &[u8], token: [u8; ids::TOKEN_LEN]) -> bool {
        self.ids.issue(id, token).is_some()
    }

    /// The next ID of this side that no packet will have any more.
    pub fn next_retired_id(&mut self) -> Option<Vec<u8>> {
        self.retired.pop()
    }

    /// Gives the client a token for a later connection (RFC 9000 section 8.1.3), once the
    /// handshake is confirmed. A second one takes the place of the first, which isn't
    /// sent again. Returns whether it was taken.
    pub fn offer_token(&mut self, token: Vec<u8>) -> bool {
        let is_good = self.side == Side::Server && (1..=MAX_TOKEN).contains(&token.len());
        if is_good {
            self.offers += 1;
            self.offered = Some(Offered { token, number: self.offers, is_due: true });
        }
        is_good
    }

    /// The last token that the server gave, for one later connection to it.
    pub fn take_token(&mut self) -> Option<Vec<u8>> {
        self.given.take()
    }

    /// Closes the connection with a code of the application's protocol.
    pub fn close(&mut self, code: u64, reason: &str, now: u64) {
        self.lifetime.close_application(code, reason, now, self.recovery.probe_period());
    }

    /// Updates the 1-RTT keys now, and returns whether it could.
    pub fn update_keys(&mut self) -> bool {
        self.is_confirmed && self.phases.update()
    }

    fn fail(&mut self, error: TransportError, reason: &str, now: u64) {
        self.lifetime.close(error, reason, now, self.recovery.probe_period());
    }

    /// Throws away all of a level that is over (RFC 9001 section 4.9).
    fn discard(&mut self, space: Space, now: u64) {
        let Some(pair) = self.pairs.get_mut(space as usize).filter(|it| it.reading.is_some()) else {
            return;
        };
        *pair = Pair::default();
        self.levels[space as usize] = Handshake::default();
        self.sent[space as usize] = BTreeMap::new();
        self.quiet[space as usize] = 0;
        self.probes[space as usize] = 0;
        self.recovery.discard(space, now);
        self.acks.discard(space);
    }

    fn confirm(&mut self, now: u64) {
        if !self.is_confirmed {
            self.is_confirmed = true;
            self.recovery.on_confirmed(now);
            self.discard(Space::Initial, now);
            self.discard(Space::Handshake, now);
        }
    }

    /// Whether the peer's address allows no more now (RFC 9000 section 8.1). During the
    /// handshake a datagram that isn't full could go, but would seldom help.
    fn is_blocked(&self) -> bool {
        let least = if self.is_confirmed { LEAST_DATAGRAM } else { FULL_DATAGRAM as u64 };
        self.places.path().room() < least
    }

    fn set_blocked(&mut self, now: u64) {
        self.recovery.set_blocked(self.is_blocked(), now);
    }

    /// Packets go to another address from now on. With the same IP address but another
    /// port it is most likely the same path (section 9.4).
    fn on_moved(&mut self, is_new_network: bool, now: u64) {
        if is_new_network {
            self.recovery.on_new_path(self.max_datagram as u64, now);
            (self.ahead, self.pace_timer) = (0, None);
        }
        self.set_blocked(now);
    }
}

/// What comes in.
impl Connection {
    /// Takes a datagram that came for this connection, and the address that it came from.
    /// `mark` is what the network's ECN bits say, if the socket tells.
    pub fn receive(&mut self, datagram: &[u8], from: SocketAddr, mark: Option<Ecn>, now: u64) {
        if matches!(self.phase(), Phase::Draining | Phase::Over) {
            return;
        }
        let was_open = self.phase() == Phase::Open;
        // Only a client moves, and not before the handshake is confirmed (section 9).
        let may_move = self.side == Side::Server && self.is_confirmed && was_open;
        let is_known_address = self.places.on_datagram(from, datagram.len() as u64);
        if !is_known_address && !may_move {
            return;
        }
        let mut is_known = false;
        for (packet, range) in header::split(datagram, self.source.len()) {
            match packet {
                Packet::Protected(it) if self.is_for_us(&it, datagram.len()) => {
                    is_known |= self.on_protected(&it, &datagram[range], (from, datagram.len()), mark, now);
                }
                Packet::VersionNegotiation { dcid, scid, versions } => self.on_versions(&dcid, &scid, versions),
                Packet::Retry { dcid, scid, token, tag } if dcid == self.source => {
                    is_known |= self.on_retry(scid, token, tag, &datagram[range], now);
                }
                _ => {}
            }
            if was_open && self.phase() != Phase::Open {
                break;
            }
        }
        if !is_known && is_known_address && self.ids.is_reset(datagram) {
            self.lifetime.on_reset(now, self.recovery.probe_period());
        }
        if !was_open {
            self.lifetime.on_received(now);
        }
        self.set_blocked(now);
    }

    /// Whether a packet has the IDs of this connection, and may be looked at.
    fn is_for_us(&self, packet: &Protected, datagram: usize) -> bool {
        let first = self.retry.as_ref().unwrap_or(&self.original);
        let is_first = self.side == Side::Server && packet.kind == Kind::Initial && packet.dcid == *first;
        if !is_first && self.ids.sequence_of(&packet.dcid).is_none() {
            return false;
        }
        // Section 7.2: the peer's own ID never changes during the handshake.
        if packet.kind != Kind::OneRtt && self.peer.as_ref().is_some_and(|it| *it != packet.scid) {
            return false;
        }
        match (packet.kind, self.side) {
            // Section 14.1: a client shows that the path takes full datagrams, and that
            // it pays for what the server answers.
            (Kind::Initial, Side::Server) => datagram >= FULL_DATAGRAM,
            // Section 17.2.2: a server has no token to give back.
            (Kind::Initial, Side::Client) => packet.token.is_empty(),
            _ => true,
        }
    }

    /// Sections 8.1.2 and 17.2.5: the server wants its token in a new Initial packet
    /// first. A client does so once, and only before anything else came. Returns whether
    /// the packet is really the answer to this client.
    fn on_retry(&mut self, id: Vec<u8>, token: Vec<u8>, tag: [u8; TAG_LEN], packet: &[u8], now: u64) -> bool {
        let is_early = self.side == Side::Client && self.peer.is_none() && self.retry.is_none();
        let is_open = self.phase() == Phase::Open;
        if !is_early || !is_open || id == self.original || token.len() > MAX_TOKEN {
            return false;
        }
        let covered = &packet[..packet.len() - TAG_LEN];
        if protect::retry_tag(&self.original, covered) != Some(tag) {
            return false;
        }
        let (client_keys, server_keys) = protect::initial_keys(&id);
        self.pairs[0] = Pair { reading: Some(server_keys), writing: Some(client_keys) };
        self.ids = Ids::new(&self.ours, &self.source, &id);
        self.retry = Some(id);
        self.token = token;
        // The same hello goes again, under the new keys.
        self.recovery.on_retry(self.max_datagram as u64, now);
        (self.ahead, self.pace_timer) = (0, None);
        self.quiet[0] = 0;
        self.probes[0] = 0;
        for it in std::mem::take(&mut self.sent[0]).into_values() {
            it.carried.iter().for_each(|it| self.send_again(Space::Initial, it));
        }
        self.lifetime.on_received(now);
        true
    }

    /// Section 6.2: a server that doesn't speak this version says which it does. That
    /// is protected by nothing, so it only counts before anything else came.
    fn on_versions(&mut self, dcid: &[u8], scid: &[u8], versions: Vec<u32>) {
        let is_early = self.peer.is_none() && self.retry.is_none();
        let is_answer = is_early && dcid == self.source && scid == self.original;
        if is_answer && !versions.contains(&VERSION) {
            self.lifetime.on_versions(versions);
        }
    }

    fn open(&mut self, space: Space, packet: &[u8], number_at: usize, now: u64) -> Result<(Opened, u64), OpenError> {
        let largest = self.acks.largest(space);
        let Some(pair) = self.pairs.get(space as usize) else {
            return self.phases.open(packet, number_at, largest, now, self.recovery.probe_period());
        };
        let keys = pair.reading.as_ref().ok_or(OpenError::Discard(Discard::NoKeys))?;
        let unmasked = keys.unmask(packet, number_at).map_err(OpenError::Discard)?;
        Ok((keys.open(packet, &unmasked, largest)?, 0))
    }

    /// Takes one packet, and returns whether it is really the peer's. `origin` is the
    /// address and the size of its datagram.
    fn on_protected(
        &mut self,
        it: &Protected,
        packet: &[u8],
        origin: (SocketAddr, usize),
        mark: Option<Ecn>,
        now: u64,
    ) -> bool {
        let space = match it.kind {
            Kind::Initial => Space::Initial,
            Kind::Handshake => Space::Handshake,
            Kind::OneRtt => Space::Application,
            // This side never offers or accepts early data.
            Kind::ZeroRtt => return false,
        };
        let (opened, generation) = match self.open(space, packet, it.number_at, now) {
            Ok(it) => it,
            Err(OpenError::Close(error)) => {
                self.fail(error, "", now);
                return true;
            }
            Err(OpenError::Discard(why)) => {
                self.forged += u64::from(why == Discard::Forged);
                if self.forged >= MAX_FORGED {
                    self.fail(error(ErrorCode::AEAD_LIMIT_REACHED, 0), "too many forged packets", now);
                }
                return false;
            }
        };
        if !self.acks.is_new(space, opened.number) {
            return true;
        }
        let frames = match super::frame::decode_all(&opened.payload, it.kind, self.their_side()) {
            Ok(frames) => frames,
            Err(error) => {
                self.fail(error, "", now);
                return true;
            }
        };
        if self.phase() == Phase::Closing {
            for frame in frames.iter().filter(|it| matches!(it, Frame::Close { .. } | Frame::CloseApplication { .. })) {
                self.lifetime.on_close(frame, now, self.recovery.probe_period());
            }
            return true;
        }
        self.lifetime.on_received(now);
        if self.peer.is_none() {
            self.peer = Some(it.scid.clone());
            self.ids = Ids::new(&self.ours, &self.source, &it.scid);
        }
        if self.side == Side::Server && space == Space::Handshake {
            // Only who got this side's Initial packets has these keys (section 8.1).
            self.places.path_mut().on_validated();
            self.discard(Space::Initial, now);
        }
        let via = self.ids.sequence_of(&it.dcid).unwrap_or(0);
        for frame in &frames {
            if let Err((error, reason)) = self.on_frame(space, generation, via, frame, now) {
                self.fail(error, reason, now);
            }
            if self.phase() != Phase::Open {
                return true;
            }
        }
        if space == Space::Application {
            let came = Came { from: origin.0, size: origin.1 as u64, number: opened.number, via, frames: &frames };
            let last = self.places.address();
            match self.places.on_packet(came, &mut self.ids, now, self.recovery.probe_period()) {
                Ok(is_new_network) if self.places.address() != last => self.on_moved(is_new_network, now),
                Ok(_) => {}
                Err(error) => {
                    self.fail(error, "", now);
                    return true;
                }
            }
        }
        // The frames may have ended the level that the packet came at.
        if self.pairs.get(space as usize).is_none_or(|it| it.reading.is_some()) {
            let is_asking = frames.iter().any(Frame::is_ack_eliciting);
            self.acks.on_packet(space, opened.number, is_asking, mark, now);
        }
        true
    }

    fn their_side(&self) -> Side {
        if self.side == Side::Client { Side::Server } else { Side::Client }
    }

    /// Takes one frame. `generation` is that of the packet's keys, and `via` the
    /// sequence number of the ID that it was sent to.
    fn on_frame(
        &mut self,
        space: Space,
        generation: u64,
        via: u64,
        frame: &Frame,
        now: u64,
    ) -> Result<(), (TransportError, &'static str)> {
        let plain = |error| (error, "");
        match frame {
            Frame::Ack { ranges, delay, .. } => self.on_ack(space, generation, ranges, *delay, now).map_err(plain),
            Frame::Crypto { offset, data } => self.on_crypto(space, *offset, data, now),
            Frame::Close { .. } | Frame::CloseApplication { .. } => {
                self.lifetime.on_close(frame, now, self.recovery.probe_period());
                Ok(())
            }
            Frame::NewConnectionId { .. } | Frame::RetireConnectionId { .. } => {
                self.retired.extend(self.ids.on_frame(frame, via).map_err(plain)?);
                Ok(())
            }
            Frame::HandshakeDone => {
                self.confirm(now);
                Ok(())
            }
            Frame::NewToken { token } => {
                // A longer one would leave no room for the hello.
                if token.len() <= MAX_TOKEN {
                    self.given = Some(token.clone());
                }
                Ok(())
            }
            // `places` takes the first two, with the address.
            Frame::PathChallenge(_) | Frame::PathResponse(_) | Frame::Padding(_) | Frame::Ping => Ok(()),
            Frame::ResetStream { .. }
            | Frame::StopSending { .. }
            | Frame::Stream { .. }
            | Frame::MaxData { .. }
            | Frame::MaxStreamData { .. }
            | Frame::MaxStreams { .. }
            | Frame::DataBlocked { .. }
            | Frame::StreamDataBlocked { .. }
            | Frame::StreamsBlocked { .. } => self.streams.on_frame(frame).map_err(plain),
        }
    }

    fn on_ack(
        &mut self,
        space: Space,
        generation: u64,
        ranges: &[(u64, u64)],
        delay: u64,
        now: u64,
    ) -> Result<(), TransportError> {
        // Section 13.2.5: during the handshake the delay means nothing.
        let exponent = self.delay_exponent.filter(|_| space == Space::Application);
        let delay = exponent.map_or(0, |it| delay.saturating_mul(1 << it));
        // This side marks no packet for ECN, so what the peer counts isn't about them.
        let outcome = self.recovery.on_ack(space, ranges, delay, None, now)?;
        let largest = ranges.iter().map(|it| it.1).max();
        if let Some(largest) = largest.filter(|_| space == Space::Application) {
            self.phases.on_ack(largest, generation)?;
        }
        let known = &mut self.largest_acked[space as usize];
        *known = largest.max(*known);
        for it in &outcome.acked {
            for carried in self.forget(space, it.number) {
                self.on_arrived(space, &carried);
            }
        }
        self.on_lost(space, &outcome.lost);
        Ok(())
    }

    /// Takes a packet out of those that wait, and gives what it carried.
    fn forget(&mut self, space: Space, number: u64) -> Vec<Carried> {
        let Some(it) = self.sent[space as usize].remove(&number) else {
            return Vec::new();
        };
        self.quiet[space as usize] -= usize::from(!it.is_asking);
        it.carried
    }

    fn on_arrived(&mut self, space: Space, carried: &Carried) {
        match carried {
            Carried::Handshake { offset, len } => self.levels[space as usize].on_acked(*offset, *len),
            Carried::Stream(frame) => self.streams.on_acked(frame),
            Carried::Id(frame) => self.ids.on_acked(frame),
            Carried::Done => {}
            Carried::Token(number) => self.offered = self.offered.take().filter(|it| it.number != *number),
            Carried::Told(told) => self.acks.on_ack_arrived(space, *told),
        }
    }

    fn on_lost(&mut self, space: Space, lost: &[Sent]) {
        for it in lost {
            for carried in self.forget(space, it.number) {
                self.send_again(space, &carried);
            }
        }
    }

    fn send_again(&mut self, space: Space, carried: &Carried) {
        match carried {
            Carried::Handshake { offset, len } => self.levels[space as usize].on_lost(*offset, *len),
            Carried::Stream(frame) => self.streams.on_lost(frame),
            Carried::Id(frame) => self.ids.on_lost(frame),
            Carried::Done => self.wants_done = true,
            Carried::Token(number) => {
                if let Some(it) = self.offered.as_mut().filter(|it| it.number == *number) {
                    it.is_due = true;
                }
            }
            // The next ACK frame says the same and more.
            Carried::Told(_) => {}
        }
    }

    fn on_crypto(
        &mut self,
        space: Space,
        offset: u64,
        data: &[u8],
        now: u64,
    ) -> Result<(), (TransportError, &'static str)> {
        let bytes = self.levels[space as usize].on_frame(offset, data).map_err(|code| (error(code, CRYPTO), ""))?;
        if bytes.is_empty() {
            return Ok(());
        }
        let taken = self.tls.receive(level(space), &bytes).map_err(|refusal| match refusal {
            Refusal::Alert(alert, reason) => (error(ErrorCode::from_alert(alert.to_u8()), CRYPTO), reason),
            Refusal::Violation(reason) => (error(ErrorCode::PROTOCOL_VIOLATION, CRYPTO), reason),
        });
        // What TLS made before it refused may be what the peer needs to read why.
        let outputs = self.take_outputs(now).map_err(|error| (error, ""));
        taken.and(outputs)
    }

    /// Takes what TLS has for this side: bytes for the peer, keys, and how far it is.
    fn take_outputs(&mut self, now: u64) -> Result<(), TransportError> {
        while let Some(output) = self.tls.next_output() {
            match output {
                Output::Crypto { level, bytes } => self.levels[level as usize].write(&bytes),
                Output::ReadSecret { level, secret } => {
                    let keys = Keys::new(Suite::ChaCha20Poly1305, secret.as_bytes());
                    match self.pairs.get_mut(level as usize) {
                        Some(pair) => pair.reading = Some(keys),
                        None => self.phases.set_reading(keys),
                    }
                }
                Output::WriteSecret { level, secret } => {
                    let keys = Keys::new(Suite::ChaCha20Poly1305, secret.as_bytes());
                    match self.pairs.get_mut(level as usize) {
                        Some(pair) => {
                            pair.writing = Some(keys);
                            self.recovery.on_handshake_keys(now);
                        }
                        None => self.phases.set_writing(keys),
                    }
                }
            }
        }
        if self.delay_exponent.is_none() {
            self.take_params(now)?;
        }
        for space in SPACES.into_iter().filter(|it| level(*it) < self.tls.read_level()) {
            self.levels[space as usize].on_over().map_err(|code| error(code, CRYPTO))?;
        }
        if self.side == Side::Server && self.tls.is_complete() && !self.is_confirmed {
            self.wants_done = true;
            self.confirm(now);
        }
        Ok(())
    }

    fn take_params(&mut self, now: u64) -> Result<(), TransportError> {
        let (Some(bytes), Some(peer)) = (self.tls.peer_params(), &self.peer) else {
            return Ok(());
        };
        let theirs = params::decode(bytes, self.their_side())?;
        let seen = Seen { source: peer.clone(), original: self.original.clone(), retry: self.retry.clone() };
        ids::check_params(&theirs, self.their_side(), &seen)?;
        self.ids.on_params(&theirs)?;
        self.streams.on_params(&theirs)?;
        self.lifetime.on_params(&theirs);
        self.recovery.set_max_ack_delay(theirs.max_ack_delay.saturating_mul(1000), now);
        let limit = usize::try_from(theirs.max_udp_payload_size).unwrap_or(usize::MAX);
        self.max_datagram = self.max_datagram.min(limit);
        self.delay_exponent = Some(theirs.ack_delay_exponent);
        Ok(())
    }
}

/// What goes out.
impl Connection {
    /// The next datagram to send now, if there is one, and where to.
    pub fn send(&mut self, now: u64) -> Option<(SocketAddr, Vec<u8>)> {
        if self.pairs[0].writing.is_some() && self.recovery.next_number(Space::Initial) >= self.max_initial {
            self.fail(error(ErrorCode::AEAD_LIMIT_REACHED, 0), "too many Initial packets", now);
        }
        while self.phase() == Phase::Open
            && let Some(probe) = self.places.next_probe(&mut self.ids, now)
        {
            let to = probe.to;
            if let Some(datagram) = self.send_probe(probe, now) {
                return Some((to, datagram));
            }
        }
        if self.is_blocked() {
            return None;
        }
        let datagram = if self.lifetime.is_close_due() { self.send_close(now) } else { self.send_next(now) };
        datagram.map(|it| (self.places.address(), it))
    }

    /// A packet that asks whether the peer is at an address, or that answers there. It
    /// goes whatever the congestion window says, as a probe does.
    fn send_probe(&mut self, probe: Probe, now: u64) -> Option<Vec<u8>> {
        let room = self.max_datagram.min(usize::try_from(probe.room).unwrap_or(usize::MAX));
        let (mut plan, _) = self.start_with(Space::Application, probe.id, room)?;
        for frame in probe.frames {
            plan.add(frame, None);
        }
        plan.pad(probe.size.saturating_sub(plan.len()));
        let datagram = self.phases.sealing()?.0.seal(&plan.header, plan.number, plan.number_len, &plan.payload).ok()?;
        self.recovery.on_probe_sent(plan.space);
        self.phases.on_sent(plan.number, false);
        self.lifetime.on_sent(true, now);
        self.places.on_sent(probe.to, datagram.len() as u64);
        self.set_blocked(now);
        Some(datagram)
    }

    fn send_next(&mut self, now: u64) -> Option<Vec<u8>> {
        if self.phase() != Phase::Open {
            return None;
        }
        if self.phases.sealed() >= self.update_after {
            // It does nothing while it can't, and is tried again.
            self.update_keys();
        }
        let limit = self.room();
        let is_paced = self.is_paced(now);
        let fits = self.recovery.congestion.may_send(limit as u64);
        let next = self.recovery.pace(self.max_datagram as u64).max(1);
        self.pace_timer = (fits && !is_paced).then(|| now.saturating_add(next));
        let (mut plans, mut used) = (Vec::new(), 0);
        for space in SPACES {
            if let Some(plan) = self.plan(space, limit - used, fits && is_paced, now) {
                used += plan.len();
                plans.push(plan);
            }
        }
        let is_idle = !plans.iter().any(Plan::is_asking);
        self.recovery.congestion.set_app_limited(is_idle && fits && is_paced);
        self.seal(plans, now)
    }

    /// Whether fewer than `BURST` full datagrams went faster than the pace. It counts
    /// bytes, not time, so that a new round-trip time counts at once.
    fn is_paced(&mut self, now: u64) -> bool {
        let burst = BURST * self.max_datagram as u64;
        let time = self.recovery.pace(burst).max(1);
        let made_up = burst as u128 * now.saturating_sub(self.paced_at) as u128 / time as u128;
        if made_up > 0 {
            self.ahead = self.ahead.saturating_sub(u64::try_from(made_up).unwrap_or(u64::MAX));
            self.paced_at = now;
        }
        self.ahead < burst
    }

    /// The most bytes of the next datagram.
    fn room(&self) -> usize {
        self.max_datagram.min(usize::try_from(self.places.path().room()).unwrap_or(usize::MAX))
    }

    /// The header of a packet, if this side has the keys to seal it.
    fn header(&self, space: Space, dcid: Vec<u8>) -> Option<Header> {
        let scid = self.source.clone();
        match space {
            Space::Application => {
                let key_phase = self.phases.sealing()?.1;
                Some(Header::OneRtt { dcid, spin: false, key_phase })
            }
            Space::Initial => {
                self.pairs[0].writing.as_ref().map(|_| Header::Initial { dcid, scid, token: self.token.clone() })
            }
            Space::Handshake => self.pairs[1].writing.as_ref().map(|_| Header::Handshake { dcid, scid }),
        }
    }

    /// An empty packet, if at least `MIN_ROOM` bytes of frames would fit.
    fn start(&self, space: Space, room: usize) -> Option<(Plan, usize)> {
        self.start_with(space, self.ids.destination().to_vec(), room)
    }

    /// The same, to this ID of the peer.
    fn start_with(&self, space: Space, dcid: Vec<u8>, room: usize) -> Option<(Plan, usize)> {
        let header = self.header(space, dcid)?;
        let number = self.recovery.next_number(space);
        let number_len = number::len(number, self.largest_acked[space as usize])?;
        let overhead = header.write(number, number_len, 0).ok()?.len() + TAG_LEN;
        let room = room.checked_sub(overhead).filter(|it| *it >= MIN_ROOM)?;
        let (frames, payload, carried) = (Vec::new(), Vec::new(), Vec::new());
        Some((Plan { space, header, number, number_len, overhead, frames, payload, carried }, room))
    }

    /// Whether a packet may go that has only an ACK frame.
    fn may_ack(&self, space: Space) -> bool {
        self.quiet[space as usize] < MAX_QUIET
    }

    /// The next packet of a space, of at most `room` bytes. `may_ask` says whether the
    /// congestion window has room for one that asks for an acknowledgment.
    fn plan(&mut self, space: Space, room: usize, may_ask: bool, now: u64) -> Option<Plan> {
        let (mut plan, room) = self.start(space, room)?;
        let is_probe = self.probes[space as usize] > 0;
        let is_due = self.acks.is_due(space, now) && self.may_ack(space);
        if is_due {
            self.add_ack(&mut plan, room, now);
        }
        if may_ask || is_probe {
            while let Some((frame, carried)) = self.next_frame(space, room - plan.payload.len()) {
                plan.add(frame, carried);
            }
        }
        let is_quiet = self.quiet[space as usize] >= ASK_AFTER && !plan.frames.is_empty();
        let wants_ping = is_probe || may_ask && is_quiet;
        if wants_ping && !plan.is_asking() && plan.payload.len() < room {
            plan.add(Frame::Ping, None);
        }
        if plan.frames.is_empty() {
            return None;
        }
        if !is_due {
            // The packet goes anyway, so it can say what came. With that, an answer to a
            // challenge isn't only a probe, and shows that this address is in use (section
            // 9.3.3).
            self.add_ack(&mut plan, room, now);
        }
        // Too short a packet has no sample for header protection.
        let missing = header::MAX_NUMBER_LEN.saturating_sub(plan.number_len + plan.payload.len());
        plan.pad(missing);
        Some(plan)
    }

    fn add_ack(&mut self, plan: &mut Plan, room: usize, now: u64) {
        if let Some(ack) = self.acks.next_frame(plan.space, room - plan.payload.len(), now) {
            plan.add(ack.frame, ack.told.map(Carried::Told));
        }
    }

    /// The next frame that asks for an acknowledgment, and what to remember of it.
    fn next_frame(&mut self, space: Space, room: usize) -> Option<(Frame, Option<Carried>)> {
        if let Some(frame) = self.levels[space as usize].next_frame(room) {
            let Frame::Crypto { offset, data } = &frame else {
                return None;
            };
            let carried = Carried::Handshake { offset: *offset, len: data.len() as u64 };
            return Some((frame, Some(carried)));
        }
        if space != Space::Application || room == 0 {
            return None;
        }
        if std::mem::take(&mut self.wants_done) {
            return Some((Frame::HandshakeDone, Some(Carried::Done)));
        }
        // The type of the frame, and two bytes at most for the length.
        let is_fit = |it: &&mut Offered| it.is_due && it.token.len() + 3 <= room;
        if let Some(it) = self.offered.as_mut().filter(|_| self.is_confirmed).filter(is_fit) {
            it.is_due = false;
            return Some((Frame::NewToken { token: it.token.clone() }, Some(Carried::Token(it.number))));
        }
        // An answer that is lost isn't sent again: the peer asks again (section 13.3).
        if let Some(frame) = self.places.path_mut().next_response(room) {
            return Some((frame, None));
        }
        if let Some(frame) = self.ids.next_frame(room) {
            return Some((frame.clone(), Some(Carried::Id(frame))));
        }
        let frame = self.streams.next_frame(room)?;
        let carried = SentFrame::of(&frame).map(Carried::Stream);
        Some((frame, carried))
    }

    /// CONNECTION_CLOSE in a packet of each kind that the peer may have keys for (RFC
    /// 9000 section 10.2.3).
    fn send_close(&mut self, now: u64) -> Option<Vec<u8>> {
        let (limit, mut plans, mut used) = (self.room(), Vec::new(), 0);
        for space in SPACES {
            let Some((mut plan, room)) = self.start(space, limit - used) else {
                continue;
            };
            if let Some(frame) = self.lifetime.close_frame(plan.header.kind()) {
                plan.add(frame, None);
            }
            if !plan.frames.is_empty() && plan.payload.len() <= room {
                used += plan.len();
                plans.push(plan);
            }
        }
        self.lifetime.on_close_sent();
        self.seal(plans, now)
    }

    /// Seals packets into one datagram and remembers what was in them.
    fn seal(&mut self, mut plans: Vec<Plan>, now: u64) -> Option<Vec<u8>> {
        let used: usize = plans.iter().map(Plan::len).sum();
        // Section 14.1, and section 8.2.2 for the answer to a challenge.
        let may_fill = self.places.path().room() >= FULL_DATAGRAM as u64;
        let must_fill = plans.iter().any(|it| match it.space {
            Space::Initial => self.side == Side::Client || it.is_asking(),
            _ => may_fill && it.frames.iter().any(|it| matches!(it, Frame::PathResponse(_))),
        });
        if must_fill {
            plans.last_mut()?.pad(FULL_DATAGRAM.saturating_sub(used));
        }
        let mut datagram = Vec::new();
        let mut is_paced = false;
        let mut is_past_initial = false;
        for plan in plans {
            let place = plan.space as usize;
            let keys = match self.pairs.get(place) {
                Some(pair) => pair.writing.as_ref()?,
                None => self.phases.sealing()?.0,
            };
            let packet = keys.seal(&plan.header, plan.number, plan.number_len, &plan.payload).ok()?;
            datagram.extend_from_slice(&packet);
            let content = Content::of(&plan.frames);
            self.recovery.on_sent(plan.space, packet.len() as u64, content, now);
            self.lifetime.on_sent(plan.is_asking(), now);
            if plan.space == Space::Application {
                let has_ack = plan.frames.iter().any(|it| matches!(it, Frame::Ack { .. }));
                self.phases.on_sent(plan.number, has_ack);
            }
            let is_asking = plan.is_asking();
            if is_asking {
                self.probes[place] = self.probes[place].saturating_sub(1);
            } else {
                self.quiet[place] += 1;
            }
            self.sent[place].insert(plan.number, Kept { is_asking, carried: plan.carried });
            is_paced |= content != Content::Free;
            is_past_initial |= plan.space == Space::Handshake && self.side == Side::Client;
        }
        if datagram.is_empty() {
            return None;
        }
        self.places.path_mut().on_sent(datagram.len() as u64);
        if is_paced {
            self.ahead = self.ahead.saturating_add(datagram.len() as u64);
        }
        if is_past_initial {
            self.discard(Space::Initial, now);
        }
        self.set_blocked(now);
        Some(datagram)
    }
}

/// What time brings.
impl Connection {
    /// Sends something that asks for an acknowledgment, and best what the peer may miss.
    fn probe(&mut self, space: Space) {
        self.probes[space as usize] = PROBES;
        let oldest = self.sent[space as usize].values().filter(|it| it.is_asking).take(PROBES as usize);
        for carried in oldest.flat_map(|it| &it.carried).cloned().collect::<Vec<Carried>>() {
            self.send_again(space, &carried);
        }
    }

    /// When to call `on_timeout`. A time that has passed means now.
    pub fn timer(&self) -> Option<u64> {
        let end = self.lifetime.timer(self.recovery.probe_period());
        if self.phase() != Phase::Open {
            return end;
        }
        let may_ack = !self.is_blocked() && SPACES.into_iter().all(|it| self.may_ack(it));
        let acks = self.acks.timer().filter(|_| may_ack);
        [end, self.recovery.timer(), acks, self.phases.timer(), self.pace_timer, self.places.timer()]
            .into_iter()
            .flatten()
            .min()
    }

    /// Does what is due. Calling it early does no harm.
    pub fn on_timeout(&mut self, now: u64) {
        if self.lifetime.on_timeout(now, self.recovery.probe_period()) || self.phase() != Phase::Open {
            return;
        }
        self.phases.on_timeout(now);
        self.pace_timer = self.pace_timer.filter(|it| *it > now);
        let last = self.places.address();
        match self.places.on_timeout(&mut self.ids, now) {
            Ok(is_new_network) if self.places.address() != last => self.on_moved(is_new_network, now),
            Ok(_) => {}
            Err(error) => return self.fail(error, "", now),
        }
        match self.recovery.on_timeout(now) {
            Timeout::Nothing => {}
            Timeout::Lost(space, lost) => self.on_lost(space, &lost),
            Timeout::Probe(space) => {
                // RFC 9002 section 6.2.4: one datagram also has room for the other level of
                // the handshake, if something of it waits.
                for other in SPACES {
                    let is_waiting = self.sent[other as usize].values().any(|it| it.is_asking);
                    if other == space || other != Space::Application && is_waiting {
                        self.probe(other);
                    }
                }
            }
        }
    }
}

impl Plan {
    fn len(&self) -> usize {
        self.overhead + self.payload.len()
    }

    fn is_asking(&self) -> bool {
        self.frames.iter().any(Frame::is_ack_eliciting)
    }

    fn add(&mut self, frame: Frame, carried: Option<Carried>) {
        // Every frame that this side makes can be written.
        if frame.encode(&mut self.payload).is_ok() {
            self.frames.push(frame);
            self.carried.extend(carried);
        }
    }

    fn pad(&mut self, count: usize) {
        if count > 0 {
            self.payload.resize(self.payload.len() + count, 0);
            self.frames.push(Frame::Padding(count));
        }
    }
}

/// What the tests need to play a peer that breaks the rules, and to look inside.
#[cfg(test)]
impl Connection {
    /// A datagram with these bytes as the payload of one packet, rightly sealed.
    pub(crate) fn forge(&mut self, space: Space, payload: &[u8], now: u64) -> Vec<u8> {
        let (mut plan, _) = self.start(space, self.max_datagram).expect("a key to seal with");
        plan.frames = super::frame::decode_all(payload, plan.header.kind(), self.side).unwrap_or_default();
        plan.payload = payload.to_vec();
        plan.pad(4_usize.saturating_sub(payload.len()));
        self.seal(vec![plan], now).expect("a datagram")
    }

    pub(crate) fn has_keys(&self, space: Space) -> bool {
        self.pairs.get(space as usize).map_or(self.phases.sealing().is_some(), |it| it.reading.is_some())
    }

    /// The key phase of the next 1-RTT packet.
    pub(crate) fn key_phase(&self) -> Option<bool> {
        self.phases.sealing().map(|it| it.1)
    }

    /// What is in a 1-RTT packet to this side: the ID that it goes to, and its frames.
    pub(crate) fn peek(&self, datagram: &[u8]) -> (Vec<u8>, Vec<Frame>) {
        let packets = header::split(datagram, self.source.len());
        let Some((Packet::Protected(it), range)) = packets.into_iter().next() else {
            panic!("no packet that is protected");
        };
        let (largest, period) = (self.acks.largest(Space::Application), self.recovery.probe_period());
        let opened = self.phases.clone().open(&datagram[range], it.number_at, largest, 0, period).expect("right keys");
        (it.dcid, super::frame::decode_all(&opened.0.payload, it.kind, self.their_side()).expect("good frames"))
    }

    /// Goes on with another ID of the peer, if there is one, as a client does that moves.
    /// Returns the sequence number of the last one.
    pub(crate) fn change_id(&mut self) -> Option<u64> {
        let (last, next) = (self.ids.current(), self.ids.take_unused()?);
        assert!(self.ids.switch_to(next));
        Some(last)
    }

    pub(crate) fn give_up_id(&mut self, sequence: u64) {
        assert_eq!(self.ids.retire(sequence), Ok(true));
    }

    pub(crate) fn recovery(&self) -> &Recovery {
        &self.recovery
    }

    /// How many packets wait for an acknowledgment, over all spaces.
    pub(crate) fn kept(&self) -> usize {
        self.sent.iter().map(BTreeMap::len).sum()
    }
}
