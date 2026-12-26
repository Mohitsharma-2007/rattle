//! Address validation with tokens (RFC 9000 sections 8.1.2 to 8.1.4): the tokens of a
//! server, and the two packets that it sends without keeping a connection: Retry, and
//! the refusal of a Retry token that is no good.
//!
//! A token is one byte for its kind, 16 random bytes, and the time and the ID that the
//! server wants back, sealed. The address isn't in it, but it opens for no other. Each
//! has a key of its own, from the server's secret and the random bytes, so that no
//! nonce can come twice under one key.
//!
//! Never absorbs when a server wants a token, nor where the client keeps one: that is
//! the caller's, and `connection` carries them.

use super::error::ErrorCode;
use super::frame::Frame;
use super::header::{self, Header, Kind, Protected};
use super::protect;
use crypto::{aead, hmac};
use std::collections::BTreeSet;
use std::net::SocketAddr;

/// The longest token that a client sends back: an Initial packet has to have room for
/// the handshake too.
pub const MAX_TOKEN: usize = 1024;

/// How long the token of a Retry packet is good, in microseconds: the client answers
/// at once, or after a probe or two.
pub const RETRY_LIFE: u64 = 15_000_000;

/// How long a token for a later connection is good: a day.
pub const LATER_LIFE: u64 = 86_400_000_000;

/// How many tokens a server remembers as used.
pub const MAX_USED: usize = 1 << 16;

pub const RANDOM_LEN: usize = 16;

/// The first byte of a token (section 8.1.1: a server must be able to tell them apart).
const RETRY: u8 = 1;
const LATER: u8 = 2;

/// A sealed token needs no nonce, since its key is used once.
const NONCE: [u8; aead::NONCE_LEN] = [0; aead::NONCE_LEN];

/// What a client's token says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Nothing: go on as if it had none, with a Retry packet or without.
    Unknown,
    /// The client is at its address.
    Validated,
    /// It answers a Retry packet. `original` is the Destination Connection ID of its
    /// very first packet. A token that was used before validates nothing more, but the
    /// connection can start.
    Retried { original: Vec<u8>, is_validated: bool },
    /// It answers a Retry packet with a bad token, and would follow no other. `refusal`
    /// tells it, so that it need not wait (section 8.1.3).
    Refused,
}

/// Makes the tokens of a server, and checks them.
pub struct Tokens {
    secret: [u8; 32],
    /// Those that came, by when they end.
    used: BTreeSet<(u64, [u8; RANDOM_LEN])>,
}

impl Tokens {
    /// `secret` is 32 random bytes that nobody else knows.
    pub fn new(secret: [u8; 32]) -> Tokens {
        Tokens { secret, used: BTreeSet::new() }
    }

    /// The token of a Retry packet that gives the client the ID `id`. `original` is the
    /// destination of the client's packet. No `random` may be used twice.
    pub fn for_retry(
        &self,
        client: SocketAddr,
        original: &[u8],
        id: &[u8],
        random: [u8; RANDOM_LEN],
        now: u64,
    ) -> Option<Vec<u8>> {
        self.seal(RETRY, &retry_place(client, id), original, random, now)
    }

    /// The token of a NEW_TOKEN frame, for a later connection from the same address.
    pub fn for_later(&self, client: SocketAddr, random: [u8; RANDOM_LEN], now: u64) -> Option<Vec<u8>> {
        self.seal(LATER, &later_place(client), b"", random, now)
    }

    /// Checks the token of an Initial packet that belongs to no connection yet. `id` is
    /// the packet's destination. A good token is good once (section 8.1.4).
    pub fn check(&mut self, token: &[u8], client: SocketAddr, id: &[u8], now: u64) -> Verdict {
        match token.first() {
            Some(&RETRY) => match self.open(token, &retry_place(client, id), RETRY_LIFE, now) {
                Some((end, random, original)) => {
                    Verdict::Retried { original, is_validated: self.is_first_use(end, random, now) }
                }
                None => Verdict::Refused,
            },
            Some(&LATER) => match self.open(token, &later_place(client), LATER_LIFE, now) {
                Some((end, random, _)) if self.is_first_use(end, random, now) => Verdict::Validated,
                _ => Verdict::Unknown,
            },
            _ => Verdict::Unknown,
        }
    }

    fn key(&self, random: &[u8; RANDOM_LEN]) -> [u8; aead::KEY_LEN] {
        hmac::hmac_sha256(&self.secret, random)
    }

    fn seal(&self, kind: u8, place: &[u8], id: &[u8], random: [u8; RANDOM_LEN], now: u64) -> Option<Vec<u8>> {
        let mut plain = now.to_be_bytes().to_vec();
        plain.extend_from_slice(id);
        let mut token = vec![kind];
        token.extend_from_slice(&random);
        token.extend_from_slice(&aead::seal(&self.key(&random), &NONCE, &bound(kind, place), &plain).ok()?);
        Some(token)
    }

    /// When the token ends, its random bytes and the ID in it, if it is this server's,
    /// from this place, and not too old.
    fn open(&self, token: &[u8], place: &[u8], life: u64, now: u64) -> Option<(u64, [u8; RANDOM_LEN], Vec<u8>)> {
        let (kind, rest) = token.split_first()?;
        let (random, sealed) = rest.split_first_chunk::<RANDOM_LEN>()?;
        let plain = aead::open(&self.key(random), &NONCE, &bound(*kind, place), sealed).ok()?;
        let (made, id) = plain.split_first_chunk::<8>()?;
        let made = u64::from_be_bytes(*made);
        let end = made.saturating_add(life);
        (made <= now && now < end).then(|| (end, *random, id.to_vec()))
    }

    /// Remembers a token until it ends. If there is no room for it, it doesn't count.
    fn is_first_use(&mut self, end: u64, random: [u8; RANDOM_LEN], now: u64) -> bool {
        while self.used.first().is_some_and(|it| it.0 <= now) {
            self.used.pop_first();
        }
        self.used.len() < MAX_USED && self.used.insert((end, random))
    }
}

/// What a token is sealed with but doesn't say.
fn bound(kind: u8, place: &[u8]) -> Vec<u8> {
    let mut out = vec![kind];
    out.extend_from_slice(place);
    out
}

/// An address without its port, which may be another one by the next connection.
fn later_place(client: SocketAddr) -> Vec<u8> {
    let ip = match client.ip() {
        std::net::IpAddr::V4(it) => it.to_ipv6_mapped(),
        std::net::IpAddr::V6(it) => it,
    };
    ip.octets().to_vec()
}

/// The answer to a Retry packet comes from the same port, to the ID in that packet.
fn retry_place(client: SocketAddr, id: &[u8]) -> Vec<u8> {
    let mut out = later_place(client);
    out.extend_from_slice(&client.port().to_be_bytes());
    out.extend_from_slice(id);
    out
}

/// The Retry packet that answers a client's Initial packet and gives it the ID `id`. The
/// ID must be another than the packet's destination (section 17.2.5.1).
pub fn retry(packet: &Protected, id: &[u8], token: &[u8]) -> Option<Vec<u8>> {
    if packet.kind != Kind::Initial || id == packet.dcid {
        return None;
    }
    let mut out = header::write_retry(&packet.scid, id, token).ok()?;
    let tag = protect::retry_tag(&packet.dcid, &out)?;
    out.extend_from_slice(&tag);
    Some(out)
}

/// Whether a client's Initial packet that belongs to no connection opens. `bytes` are
/// those of the packet.
pub fn opens(packet: &Protected, bytes: &[u8]) -> bool {
    if packet.kind != Kind::Initial {
        return false;
    }
    let (client, _) = protect::initial_keys(&packet.dcid);
    client.unmask(bytes, packet.number_at).is_ok_and(|it| client.open(bytes, &it, None).is_ok())
}

/// The answer to a client's Initial packet that starts no connection: CONNECTION_CLOSE,
/// with INVALID_TOKEN after `Verdict::Refused`. It is made only if the packet opens.
pub fn refusal(packet: &Protected, bytes: &[u8], code: ErrorCode, reason: &str) -> Option<Vec<u8>> {
    if !opens(packet, bytes) {
        return None;
    }
    let (_, server) = protect::initial_keys(&packet.dcid);
    let mut payload = Vec::new();
    Frame::Close { code, frame_type: 0, reason: reason.as_bytes().to_vec() }.encode(&mut payload).ok()?;
    let header = Header::Initial { dcid: packet.scid.clone(), scid: packet.dcid.clone(), token: Vec::new() };
    server.seal(&header, 0, 1, &payload).ok()
}
