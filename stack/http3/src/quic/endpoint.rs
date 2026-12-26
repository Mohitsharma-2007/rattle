//! Which connection of a server a datagram belongs to (RFC 9000 section 5.2), and what
//! the server answers to one that belongs to none.
//!
//! | Rule | Where |
//! |---|---|
//! | a datagram goes by the ID in its first packet (sections 5.2 and 12.2) | `route` |
//! | a client's first packet counts only in a full datagram, and if it opens (sections 5.2 and 14.1) | `meet` |
//! | a version that isn't spoken here is answered with the one that is (section 6.1) | `route` |
//! | while many clients haven't shown their address, the next needs a token (section 8.1.2) | `ask` |
//! | a full server refuses, and doesn't just say nothing (section 5.2.2) | `meet` |
//! | a packet of a connection that was lost gets a stateless reset (section 10.3) | `reset` |
//!
//! It is pure: it holds no connection, only their IDs and addresses, and random bytes and
//! the time come from the caller.
//!
//! A hostile client can't make it grow: it keeps something only for the connections, whose
//! number is limited, and the tokens that `token` remembers. What it answers to an address
//! that hasn't been shown is always shorter than what came from there.
//!
//! The ID alone says where a datagram belongs, so that a client can move to another address
//! (section 9). Whether it did, its connection finds out (`places`).
//!
//! Never absorbs the socket or the connections themselves.

use super::connection::MIN_ORIGINAL;
use super::error::ErrorCode;
use super::header::{self, Kind, Packet, Protected};
use super::ids::{MAX_RESET, TOKEN_LEN, write_reset};
use super::path::FULL_DATAGRAM;
use super::token::{self, RANDOM_LEN, Tokens, Verdict};
use super::{VERSION, connection::Arrival};
use crypto::hmac;
use std::collections::BTreeMap;
use std::net::SocketAddr;
use tls::connection::Random;

/// How long the IDs are that this side gives out. Nobody can guess one.
pub const ID_LEN: usize = 16;

/// How many clients there may be at a time.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// All connections. The next client is refused.
    pub connections: usize,
    /// Those whose client hasn't shown its address. The next one needs a token.
    pub strangers: usize,
}

/// What to do with a datagram.
#[derive(Clone, Debug)]
pub enum Route {
    /// It is for this connection.
    To(u64),
    /// Start this connection, then give it the datagram.
    New(Newcomer),
    /// Send this back.
    Answer(Vec<u8>),
    Drop,
}

/// A new connection, which counts from now on, until `forget`.
#[derive(Clone, Debug)]
pub struct Newcomer {
    pub connection: u64,
    /// The ID of this side (`Start::source`).
    pub id: Vec<u8>,
    /// For the transport parameter `stateless_reset_token`.
    pub reset_token: [u8; TOKEN_LEN],
    /// `Start::original`.
    pub original: Vec<u8>,
    pub arrival: Arrival,
}

struct Known {
    /// Where its first packet came from.
    from: SocketAddr,
    /// The ID that the client made up for its first packets.
    first: Vec<u8>,
    /// Those of this side.
    ids: Vec<Vec<u8>>,
    is_stranger: bool,
}

pub struct Endpoint {
    limits: Limits,
    tokens: Tokens,
    reset_key: [u8; 32],
    next: u64,
    /// How many of `known` haven't shown their address.
    strangers: usize,
    known: BTreeMap<u64, Known>,
    ids: BTreeMap<Vec<u8>, u64>,
    /// Two clients may make up the same ID, so it only counts with the address.
    firsts: BTreeMap<(SocketAddr, Vec<u8>), u64>,
}

impl Endpoint {
    /// Both secrets are random bytes that nobody else knows. A server that starts again
    /// with the same `reset_key` can end the connections that it lost.
    pub fn new(limits: Limits, token_secret: [u8; 32], reset_key: [u8; 32]) -> Endpoint {
        Endpoint {
            limits,
            tokens: Tokens::new(token_secret),
            reset_key,
            next: 0,
            strangers: 0,
            known: BTreeMap::new(),
            ids: BTreeMap::new(),
            firsts: BTreeMap::new(),
        }
    }

    /// Says what to do with a datagram that came from an address.
    pub fn route(&mut self, datagram: &[u8], from: SocketAddr, now: u64, random: &mut dyn Random) -> Route {
        let Ok((packet, len)) = header::read(datagram, ID_LEN) else {
            return Route::Drop;
        };
        if let Some(connection) = self.ids.get(packet.dcid()) {
            return Route::To(*connection);
        }
        if let Some(connection) = self.firsts.get(&(from, packet.dcid().to_vec())) {
            return Route::To(*connection);
        }
        let answer = match packet {
            Packet::Protected(it) => match it.kind {
                Kind::Initial => return self.meet(&it, datagram, len, from, now, random),
                Kind::OneRtt => self.reset(&it.dcid, datagram.len(), random),
                // Section 10.3: a reset can't end a handshake.
                Kind::Handshake | Kind::ZeroRtt => None,
            },
            Packet::OtherVersion { dcid, scid, .. } if datagram.len() >= FULL_DATAGRAM => {
                header::write_version_negotiation(&dcid, &scid, &[VERSION]).ok()
            }
            _ => None,
        };
        answer.map_or(Route::Drop, Route::Answer)
    }

    /// A client's Initial packet that belongs to no connection.
    fn meet(
        &mut self,
        packet: &Protected,
        datagram: &[u8],
        len: usize,
        from: SocketAddr,
        now: u64,
        random: &mut dyn Random,
    ) -> Route {
        if datagram.len() < FULL_DATAGRAM || packet.dcid.len() < MIN_ORIGINAL {
            return Route::Drop;
        }
        let answer = |it: Option<Vec<u8>>| it.map_or(Route::Drop, Route::Answer);
        let bytes = &datagram[..len];
        if self.known.len() >= self.limits.connections {
            return answer(token::refusal(packet, bytes, ErrorCode::CONNECTION_REFUSED, "the server is full"));
        }
        let is_busy = self.strangers >= self.limits.strangers;
        // This costs the least, for the time when it matters.
        if is_busy && packet.token.is_empty() {
            return answer(self.ask(packet, from, now, random));
        }
        if !token::opens(packet, bytes) {
            return Route::Drop;
        }
        let first = packet.dcid.clone();
        let (original, retry, is_validated) = match self.tokens.check(&packet.token, from, &first, now) {
            Verdict::Refused => {
                return answer(token::refusal(packet, bytes, ErrorCode::INVALID_TOKEN, "the token is not good"));
            }
            Verdict::Unknown if is_busy => return answer(self.ask(packet, from, now, random)),
            // It would follow no second Retry packet.
            Verdict::Retried { is_validated: false, .. } if is_busy => return Route::Drop,
            Verdict::Unknown => (first.clone(), None, false),
            Verdict::Validated => (first.clone(), None, true),
            Verdict::Retried { original, is_validated } => (original, Some(first.clone()), is_validated),
        };
        let connection = self.next;
        self.next += 1;
        self.known
            .insert(connection, Known { from, first: first.clone(), ids: Vec::new(), is_stranger: !is_validated });
        self.firsts.insert((from, first), connection);
        self.strangers += usize::from(!is_validated);
        let Some((id, reset_token)) = self.new_id(connection, random) else {
            self.forget(connection);
            return Route::Drop;
        };
        let arrival = Arrival { id: packet.scid.clone(), retry, is_validated };
        Route::New(Newcomer { connection, id, reset_token, original, arrival })
    }

    /// The Retry packet for a client that has to show its address first.
    fn ask(&self, packet: &Protected, from: SocketAddr, now: u64, random: &mut dyn Random) -> Option<Vec<u8>> {
        let (mut id, mut bytes) = ([0; ID_LEN], [0; RANDOM_LEN]);
        random.fill(&mut id).ok()?;
        random.fill(&mut bytes).ok()?;
        let token = self.tokens.for_retry(from, &packet.dcid, &id, bytes, now)?;
        token::retry(packet, &id, &token)
    }

    fn reset(&self, id: &[u8], received: usize, random: &mut dyn Random) -> Option<Vec<u8>> {
        let mut bytes = [0; MAX_RESET];
        random.fill(&mut bytes).ok()?;
        write_reset(&self.reset_token(id), received, &bytes)
    }

    /// Only who has the key can work it out from the ID (section 10.3.2).
    fn reset_token(&self, id: &[u8]) -> [u8; TOKEN_LEN] {
        let mut token = [0; TOKEN_LEN];
        token.copy_from_slice(&hmac::hmac_sha256(&self.reset_key, id)[..TOKEN_LEN]);
        token
    }

    /// Another ID for a connection, and the token of its reset, for
    /// `Connection::issue_id`. If the connection doesn't take it, `retire` it.
    pub fn new_id(&mut self, connection: u64, random: &mut dyn Random) -> Option<(Vec<u8>, [u8; TOKEN_LEN])> {
        let mut id = vec![0; ID_LEN];
        random.fill(&mut id).ok()?;
        let known = self.known.get_mut(&connection)?;
        if self.ids.contains_key(&id) {
            return None;
        }
        known.ids.push(id.clone());
        self.ids.insert(id.clone(), connection);
        let token = self.reset_token(&id);
        Some((id, token))
    }

    /// No packet will have this ID any more (`Connection::next_retired_id`).
    pub fn retire(&mut self, connection: u64, id: &[u8]) {
        if self.ids.get(id) != Some(&connection) {
            return;
        }
        self.ids.remove(id);
        if let Some(known) = self.known.get_mut(&connection) {
            known.ids.retain(|it| it != id);
        }
    }

    /// The client has shown that it is at `address` (`Connection::peer_address`): the
    /// handshake is complete, or it has moved there. Gives the token for its next
    /// connection from there (`Connection::offer_token`).
    pub fn settle(
        &mut self,
        connection: u64,
        address: SocketAddr,
        now: u64,
        random: &mut dyn Random,
    ) -> Option<Vec<u8>> {
        let known = self.known.get_mut(&connection)?;
        self.strangers -= usize::from(std::mem::take(&mut known.is_stranger));
        let mut bytes = [0; RANDOM_LEN];
        random.fill(&mut bytes).ok()?;
        self.tokens.for_later(address, bytes, now)
    }

    /// The connection is over (`Phase::Over`).
    pub fn forget(&mut self, connection: u64) {
        if let Some(known) = self.known.remove(&connection) {
            self.strangers -= usize::from(known.is_stranger);
            known.ids.iter().for_each(|it| {
                self.ids.remove(it);
            });
            self.firsts.remove(&(known.from, known.first));
        }
    }

    /// How many connections there are.
    pub fn len(&self) -> usize {
        self.known.len()
    }

    pub fn is_empty(&self) -> bool {
        self.known.is_empty()
    }
}
