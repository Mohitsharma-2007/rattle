//! The connection IDs of one connection (RFC 9000 section 5.1): those that the
//! peer puts on its packets, which this side issues, and those that this side puts
//! on its own, which the peer issues. Also stateless resets (section 10.3), since
//! their tokens come with the IDs.
//!
//! It makes no random numbers: the caller gives each new ID and its token.
//!
//! A hostile peer can't make it keep more IDs than this side's
//! `active_connection_id_limit`, nor more than four times as many RETIRE_CONNECTION_ID
//! frames.
//!
//! Never absorbs which connection an ID belongs to, nor which path uses which ID.

use super::error::{ErrorCode, TransportError};
use super::frame::Frame;
use super::params::Params;
use super::{MAX_CONNECTION_ID, Side};
use std::collections::{BTreeMap, BTreeSet};

/// The most IDs that this side has out at a time, whatever the peer would take.
pub const MAX_ISSUED: usize = 4;

/// The bytes of a stateless reset token.
pub const TOKEN_LEN: usize = 16;

/// The shortest datagram that can be a stateless reset (section 10.3).
const MIN_RESET: usize = 5 + TOKEN_LEN;

/// The longest that is sent: as long as a short packet with the longest ID, so that
/// it doesn't stand out.
pub const MAX_RESET: usize = 1 + MAX_CONNECTION_ID + 5 + TOKEN_LEN;

const NEW_CONNECTION_ID: u64 = 0x18;
const RETIRE_CONNECTION_ID: u64 = 0x19;

fn error(code: ErrorCode, frame_type: u64) -> TransportError {
    TransportError { code, frame_type }
}

/// An ID that this side issued.
#[derive(Clone, Debug)]
struct Issued {
    id: Vec<u8>,
    /// For the NEW_CONNECTION_ID frame. `None` if the handshake told the peer.
    token: Option<[u8; TOKEN_LEN]>,
    /// The frame has to be sent, for the first time or again.
    is_waiting: bool,
}

/// An ID that the peer issued.
#[derive(Clone, Debug)]
struct Given {
    id: Vec<u8>,
    token: Option<[u8; TOKEN_LEN]>,
    /// This side has sent packets with it.
    is_used: bool,
}

/// All connection IDs of a connection.
#[derive(Clone, Debug)]
pub struct Ids {
    /// Those on the packets that come, by their sequence number.
    ours: BTreeMap<u64, Issued>,
    next_ours: u64,
    /// The peer was told of the sequence numbers before this one.
    told: u64,
    id_len: usize,
    /// How many the peer wants to have. 0 until its parameters came.
    wanted: usize,

    /// Those for the packets that go out, by their sequence number.
    theirs: BTreeMap<u64, Given>,
    current: u64,
    /// The peer wants those before this one retired.
    first: u64,
    /// One more than the highest sequence number that came.
    next: u64,
    /// Sequence numbers from `first` to `next` that never came.
    missing: BTreeSet<u64>,
    /// This side's `active_connection_id_limit`.
    limit: usize,
    /// Those to retire, until the peer has acknowledged it, and whether the frame
    /// has to be sent.
    retired: BTreeMap<u64, bool>,
}

impl Ids {
    /// Both IDs are those that the handshake settled on: each side's Source
    /// Connection ID. `ours` are the transport parameters that this side sends.
    pub fn new(ours: &Params, our_id: &[u8], their_id: &[u8]) -> Ids {
        let known = |id: &[u8]| Issued { id: id.to_vec(), token: None, is_waiting: false };
        let mut issued = BTreeMap::from([(0, known(our_id))]);
        if let Some(it) = &ours.preferred_address {
            issued.insert(1, known(&it.id));
        }
        let next_ours = issued.len() as u64;
        Ids {
            ours: issued,
            next_ours,
            told: next_ours,
            id_len: our_id.len(),
            wanted: 0,
            theirs: BTreeMap::from([(0, Given { id: their_id.to_vec(), token: None, is_used: true })]),
            current: 0,
            first: 0,
            next: 1,
            missing: BTreeSet::new(),
            limit: usize::try_from(ours.active_connection_id_limit).unwrap_or(usize::MAX),
            retired: BTreeMap::new(),
        }
    }

    /// The peer's transport parameters came, before any NEW_CONNECTION_ID frame.
    pub fn on_params(&mut self, theirs: &Params) -> Result<(), TransportError> {
        self.wanted = theirs.active_connection_id_limit.min(MAX_ISSUED as u64) as usize;
        if let Some(it) = self.theirs.get_mut(&0) {
            it.token = theirs.stateless_reset_token;
        }
        if let Some(it) = &theirs.preferred_address {
            // Section 18.2 forbids it to a server with an ID of no bytes.
            let bad = |_| error(ErrorCode::TRANSPORT_PARAMETER_ERROR, 0);
            self.on_new(1, 0, &it.id, it.reset_token).map_err(bad)?;
        }
        Ok(())
    }

    /// The sequence number of an ID on a packet that came. `None` if it isn't one of
    /// this connection's any more: then the packet is dropped.
    pub fn sequence_of(&self, id: &[u8]) -> Option<u64> {
        self.ours.iter().find(|it| it.1.id == id).map(|it| *it.0)
    }

    /// How many IDs the peer is short of. Give it new ones with `issue`.
    pub fn needed(&self) -> usize {
        if self.id_len == 0 { 0 } else { self.wanted.saturating_sub(self.ours.len()) }
    }

    /// Gives the peer a new ID, and tells its sequence number. The ID has to be
    /// random, so that nobody can link two of them, and as long as the first, since a
    /// short header doesn't tell the length. The token has to be one that only this
    /// side can work out (section 10.3.2). `None` if none is needed, or if this one
    /// can't be used.
    pub fn issue(&mut self, id: &[u8], token: [u8; TOKEN_LEN]) -> Option<u64> {
        if self.needed() == 0 || id.len() != self.id_len || self.sequence_of(id).is_some() {
            return None;
        }
        let sequence = self.next_ours;
        self.ours.insert(sequence, Issued { id: id.to_vec(), token: Some(token), is_waiting: true });
        self.next_ours += 1;
        Some(sequence)
    }

    /// The ID for the packets on the path in use.
    pub fn destination(&self) -> &[u8] {
        self.id(self.current).unwrap_or_default()
    }

    /// The sequence number of `destination`.
    pub fn current(&self) -> u64 {
        self.current
    }

    /// The peer's ID with this sequence number, or `None` if it was retired: then the
    /// path that uses it needs another.
    pub fn id(&self, sequence: u64) -> Option<&[u8]> {
        self.theirs.get(&sequence).map(|it| it.id.as_slice())
    }

    /// The sequence number of an ID that no packet has had yet, for a new path
    /// (section 9.5). From now on it counts as used.
    pub fn take_unused(&mut self) -> Option<u64> {
        let (sequence, it) = self.theirs.iter_mut().find(|it| !it.1.is_used)?;
        it.is_used = true;
        Some(*sequence)
    }

    /// Uses this ID for the path in use from now on. The old one stays until
    /// `retire`. `false` if the peer has retired it meanwhile.
    pub fn switch_to(&mut self, sequence: u64) -> bool {
        let Some(it) = self.theirs.get_mut(&sequence) else {
            return false;
        };
        it.is_used = true;
        self.current = sequence;
        true
    }

    /// Gives up an ID that isn't in use any more. `false` if it is, or if there is no
    /// such ID.
    pub fn retire(&mut self, sequence: u64) -> Result<bool, TransportError> {
        if sequence == self.current || self.theirs.remove(&sequence).is_none() {
            return Ok(false);
        }
        self.leave(sequence)?;
        Ok(true)
    }

    fn leave(&mut self, sequence: u64) -> Result<(), TransportError> {
        self.retired.entry(sequence).or_insert(true);
        if self.retired.len() > self.limit.saturating_mul(4) {
            // The peer doesn't acknowledge them, or asks for ever more (section 5.1.2).
            return Err(error(ErrorCode::CONNECTION_ID_LIMIT_ERROR, NEW_CONNECTION_ID));
        }
        Ok(())
    }

    /// Takes a NEW_CONNECTION_ID or RETIRE_CONNECTION_ID frame. `via` is the sequence
    /// number of the ID on the packet that it came in. Tells the ID that no packet
    /// will have any more, if there is one. Other frames are ignored.
    pub fn on_frame(&mut self, frame: &Frame, via: u64) -> Result<Option<Vec<u8>>, TransportError> {
        match frame {
            Frame::NewConnectionId { sequence, retire_prior_to, id, reset_token } => {
                self.on_new(*sequence, *retire_prior_to, id, *reset_token).map(|()| None)
            }
            Frame::RetireConnectionId { sequence } => self.on_retire(*sequence, via),
            _ => Ok(None),
        }
    }

    /// Section 19.15.
    fn on_new(&mut self, sequence: u64, first: u64, id: &[u8], token: [u8; 16]) -> Result<(), TransportError> {
        let violation = error(ErrorCode::PROTOCOL_VIOLATION, NEW_CONNECTION_ID);
        if self.destination().is_empty() {
            return Err(violation);
        }
        // The same frame may come twice. The same ID or token with another number, or
        // another ID with the same number, may not.
        for (number, it) in &self.theirs {
            let (is_id, is_token) = (it.id == id, it.token.is_some_and(|it| crypto::eq(&it, &token)));
            let is_right = if *number == sequence { is_id && is_token } else { !is_id && !is_token };
            if !is_right {
                return Err(violation);
            }
        }
        if first > self.first {
            self.first = first;
            self.missing.retain(|it| *it >= first);
            let kept = self.theirs.split_off(&first);
            for number in std::mem::replace(&mut self.theirs, kept).into_keys() {
                self.leave(number)?;
            }
        }
        if sequence < self.first {
            self.leave(sequence)?;
        } else if sequence >= self.next {
            // The peer counts up by one, so it has issued all those before as well.
            // They count, even if their frames are still on their way.
            let from = self.next.max(self.first);
            let active = (self.theirs.len() + self.missing.len()) as u64;
            if active.saturating_add(sequence - from) >= self.limit as u64 {
                return Err(error(ErrorCode::CONNECTION_ID_LIMIT_ERROR, NEW_CONNECTION_ID));
            }
            self.missing.extend(from..sequence);
            self.next = sequence + 1;
            self.theirs.insert(sequence, Given { id: id.to_vec(), token: Some(token), is_used: false });
        } else if self.missing.remove(&sequence) {
            self.theirs.insert(sequence, Given { id: id.to_vec(), token: Some(token), is_used: false });
        }
        if !self.theirs.contains_key(&self.current) {
            // Better one that no path has shown yet.
            let next = self.take_unused().or(self.theirs.keys().next().copied()).ok_or(violation)?;
            self.current = next;
        }
        Ok(())
    }

    /// Section 19.16.
    fn on_retire(&mut self, sequence: u64, via: u64) -> Result<Option<Vec<u8>>, TransportError> {
        if self.id_len == 0 || sequence >= self.told || sequence == via {
            return Err(error(ErrorCode::PROTOCOL_VIOLATION, RETIRE_CONNECTION_ID));
        }
        Ok(self.ours.remove(&sequence).map(|it| it.id))
    }

    /// The next frame about IDs, in at most `room` bytes. It counts as sent.
    pub fn next_frame(&mut self, room: usize) -> Option<Frame> {
        let fits = |frame: &Frame| {
            let mut out = Vec::new();
            frame.encode(&mut out).is_ok() && out.len() <= room
        };
        if let Some((sequence, is_waiting)) = self.retired.iter_mut().find(|it| *it.1) {
            let frame = Frame::RetireConnectionId { sequence: *sequence };
            if fits(&frame) {
                *is_waiting = false;
                return Some(frame);
            }
        }
        let (sequence, it) = self.ours.iter_mut().find(|it| it.1.is_waiting)?;
        let (sequence, reset_token) = (*sequence, it.token?);
        let frame = Frame::NewConnectionId { sequence, retire_prior_to: 0, id: it.id.clone(), reset_token };
        if !fits(&frame) {
            return None;
        }
        it.is_waiting = false;
        self.told = self.told.max(sequence + 1);
        Some(frame)
    }

    /// A packet with this frame was acknowledged.
    pub fn on_acked(&mut self, frame: &Frame) {
        if let Frame::RetireConnectionId { sequence } = frame {
            self.retired.remove(sequence);
        }
    }

    /// A packet with this frame was lost. It is sent again if it still matters.
    pub fn on_lost(&mut self, frame: &Frame) {
        match frame {
            Frame::RetireConnectionId { sequence } => {
                self.retired.entry(*sequence).and_modify(|it| *it = true);
            }
            Frame::NewConnectionId { sequence, .. } => {
                self.ours.entry(*sequence).and_modify(|it| it.is_waiting = true);
            }
            _ => {}
        }
    }

    /// Whether a datagram that no key opens is the peer's stateless reset (section
    /// 10.3.1). Only the tokens of IDs in use count. The time that it takes tells
    /// nothing about them.
    pub fn is_reset(&self, datagram: &[u8]) -> bool {
        if datagram.len() < MIN_RESET {
            return false;
        }
        let end = &datagram[datagram.len() - TOKEN_LEN..];
        let tokens = self.theirs.values().filter(|it| it.is_used).filter_map(|it| it.token);
        tokens.fold(false, |found, token| found | crypto::eq(&token, end))
    }
}

/// A stateless reset (section 10.3) for a datagram of `received` bytes with an unknown
/// connection ID. `token` is the one that belongs to that ID, and `random` are new
/// random bytes. `None` if the datagram is too short: a reset is always shorter than
/// what it answers, so that two sides don't reset each other for ever.
pub fn write_reset(token: &[u8; TOKEN_LEN], received: usize, random: &[u8; MAX_RESET]) -> Option<Vec<u8>> {
    let len = received.saturating_sub(1).min(MAX_RESET);
    if len < MIN_RESET {
        return None;
    }
    let mut out = random[..len - TOKEN_LEN].to_vec();
    // The first two bits of a packet with a short header.
    out[0] = out[0] & 0x3f | 0x40;
    out.extend_from_slice(token);
    Some(out)
}

/// The connection IDs on the packets of a handshake, as this side saw them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    /// The Source Connection ID of the peer's packets.
    pub source: Vec<u8>,
    /// The Destination Connection ID of the client's very first packet.
    pub original: Vec<u8>,
    /// The Source Connection ID of the server's Retry packet, if there was one.
    pub retry: Option<Vec<u8>>,
}

/// Whether the transport parameters that `from` sent name the IDs of the packets
/// (section 7.3). The handshake protects the parameters, so a mismatch means that
/// somebody changed a packet on the way.
pub fn check_params(params: &Params, from: Side, seen: &Seen) -> Result<(), TransportError> {
    let is_source = params.initial_source_connection_id.as_ref() == Some(&seen.source);
    let is_original = params.original_destination_connection_id.as_ref() == Some(&seen.original);
    let is_retry = params.retry_source_connection_id == seen.retry;
    if is_source && (from == Side::Client || is_original && is_retry) {
        return Ok(());
    }
    Err(error(ErrorCode::TRANSPORT_PARAMETER_ERROR, 0))
}
