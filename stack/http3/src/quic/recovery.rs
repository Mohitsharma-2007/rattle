//! Which packets are lost, and when to probe (RFC 9002 sections 5 and 6 and
//! Appendix A): the round-trip time, the packets that wait for an
//! acknowledgment, and the one timer of a connection.
//!
//! It reads no clock: each call takes `now`, in microseconds from any fixed
//! start, and never less than in the call before. After each call the caller
//! sets its timer to `timer()` and calls `on_timeout` when that time comes.
//!
//! Never absorbs what was in a packet: a lost packet is named, and the
//! connection decides what to send again. Nor does it send the probes.

use super::Side;
use super::congestion::Congestion;
use super::error::{ErrorCode, TransportError};
use super::frame::Frame;
use std::collections::{BTreeMap, BTreeSet};

/// A packet is lost when one sent this many later has arrived.
pub const PACKET_THRESHOLD: u64 = 3;

/// The finest step of the timer: 1 ms.
pub const GRANULARITY: u64 = 1_000;

/// The round-trip time assumed before the first sample: 333 ms.
pub const INITIAL_RTT: u64 = 333_000;

/// How many probe periods without any arrival are persistent congestion.
pub const PERSISTENT_PERIODS: u64 = 3;

/// A packet number space. 0-RTT and 1-RTT packets share the last one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Space {
    Initial,
    Handshake,
    Application,
}

const SPACES: [Space; 3] = [Space::Initial, Space::Handshake, Space::Application];

/// What a sent packet means for recovery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Content {
    /// Only frames that nobody acknowledges, and no padding: it doesn't count as
    /// in flight, and the window doesn't hold it back.
    Free,
    /// Padding but nothing to acknowledge: it counts as in flight.
    Padded,
    /// The peer has to acknowledge it.
    AckEliciting,
}

impl Content {
    pub fn of(frames: &[Frame]) -> Content {
        if frames.iter().any(Frame::is_ack_eliciting) {
            Content::AckEliciting
        } else if frames.iter().any(|it| matches!(it, Frame::Padding(_))) {
            Content::Padded
        } else {
            Content::Free
        }
    }
}

/// A packet that was sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sent {
    pub number: u64,
    pub time: u64,
    /// All of the packet's bytes, with its header and tag.
    pub size: u64,
    pub content: Content,
    /// Its place among the packets of all spaces.
    pub(crate) order: u64,
}

/// The round-trip time of a path, in microseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rtt {
    /// The last sample. 0 before the first.
    pub latest: u64,
    pub smoothed: u64,
    pub variation: u64,
    /// The least sample. 0 before the first.
    pub min: u64,
    first_sample: Option<u64>,
}

impl Rtt {
    pub(crate) fn new(initial: u64) -> Rtt {
        Rtt { latest: 0, smoothed: initial, variation: initial / 2, min: 0, first_sample: None }
    }

    /// `delay` is how long the peer says that it held the acknowledgment back.
    pub(crate) fn update(&mut self, latest: u64, delay: u64, now: u64) {
        self.latest = latest;
        if self.first_sample.is_none() {
            *self = Rtt { latest, smoothed: latest, variation: latest / 2, min: latest, first_sample: Some(now) };
            return;
        }
        self.min = self.min.min(latest);
        // A delay that would bring the sample under the least one isn't believed.
        let adjusted = if latest >= self.min.saturating_add(delay) { latest - delay } else { latest };
        // The variation is from the old average, as Appendix A.7 has it.
        self.variation = (3 * self.variation + self.smoothed.abs_diff(adjusted)) / 4;
        self.smoothed = (7 * self.smoothed + adjusted) / 8;
    }

    /// How long to wait for an answer before a probe, without the peer's delay.
    pub(crate) fn period(&self) -> u64 {
        self.smoothed.saturating_add((4 * self.variation).max(GRANULARITY))
    }

    /// How much later than a packet that arrived another may have been sent
    /// before it is lost: 9/8 of a round trip.
    fn loss_delay(&self) -> u64 {
        (self.latest.max(self.smoothed).saturating_mul(9) / 8).max(GRANULARITY)
    }
}

/// The packets of one space.
#[derive(Clone, Debug, Default)]
struct Packets {
    next: u64,
    waiting: BTreeMap<u64, Sent>,
    largest_acked: Option<u64>,
    last_ack_eliciting: u64,
    /// When the next packet is lost if nothing arrives.
    loss_time: Option<u64>,
}

impl Packets {
    fn has_ack_eliciting(&self) -> bool {
        self.waiting.values().any(|it| it.content == Content::AckEliciting)
    }
}

/// What an ACK frame told.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// The packets that it is the first to acknowledge, from the lowest number up.
    pub acked: Vec<Sent>,
    /// The packets that are lost now, from the lowest number up.
    pub lost: Vec<Sent>,
}

/// What to do when the timer goes off.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Timeout {
    /// It went off too early. Set it to `timer()` again.
    Nothing,
    /// These packets of this space are lost.
    Lost(Space, Vec<Sent>),
    /// Send one or two packets that have to be acknowledged in this space, even
    /// over the window: new data, or old data, or a PING. No packet is lost yet.
    Probe(Space),
}

/// Loss detection and congestion control of a connection on one path at a time.
#[derive(Clone, Debug)]
pub struct Recovery {
    side: Side,
    rtt: Rtt,
    /// How much may be in flight. The caller asks it before it sends.
    pub congestion: Congestion,
    spaces: [Packets; 3],
    /// The peer's `max_ack_delay`, in microseconds.
    max_ack_delay: u64,
    /// How many probe timeouts in a row.
    probes: u32,
    timer: Option<u64>,
    has_handshake_keys: bool,
    is_handshake_acked: bool,
    is_confirmed: bool,
    is_blocked: bool,
    ce: [u64; 3],
    sent_count: u64,
    /// The first place of a packet on the path in use.
    path_start: u64,
    /// The places of acknowledged packets that were sent after one that still
    /// waits.
    acked: BTreeSet<u64>,
}

impl Recovery {
    /// `max_datagram` is the largest UDP payload sent. `initial_rtt` is
    /// `INITIAL_RTT`, or what an earlier connection on this path measured.
    pub fn new(side: Side, max_datagram: u64, initial_rtt: u64) -> Recovery {
        Recovery {
            side,
            rtt: Rtt::new(initial_rtt),
            congestion: Congestion::new(max_datagram),
            spaces: Default::default(),
            max_ack_delay: 25_000,
            probes: 0,
            timer: None,
            has_handshake_keys: false,
            is_handshake_acked: false,
            is_confirmed: false,
            is_blocked: false,
            ce: [0; 3],
            sent_count: 0,
            path_start: 0,
            acked: BTreeSet::new(),
        }
    }

    pub fn rtt(&self) -> &Rtt {
        &self.rtt
    }

    /// How long an answer may take, with the peer's delay and without the doubling
    /// after each probe. `lifetime` and `path` count in it.
    pub fn probe_period(&self) -> u64 {
        self.rtt.period().saturating_add(self.max_ack_delay)
    }

    /// When to call `on_timeout`. It may be in the past: then call it at once.
    pub fn timer(&self) -> Option<u64> {
        self.timer
    }

    /// The number of the next packet of this space.
    pub fn next_number(&self, space: Space) -> u64 {
        self.spaces[space as usize].next
    }

    /// How long to wait after a packet of `size` bytes before the next, so that a
    /// window is spread over a round trip (section 7.7), a quarter faster than
    /// the window alone would allow.
    pub fn pace(&self, size: u64) -> u64 {
        let wait = self.rtt.smoothed as u128 * size as u128 * 4 / (self.congestion.window() as u128 * 5);
        u64::try_from(wait).unwrap_or(u64::MAX)
    }

    /// The peer's transport parameter `max_ack_delay`, in microseconds.
    pub fn set_max_ack_delay(&mut self, delay: u64, now: u64) {
        self.max_ack_delay = delay;
        self.set_timer(now);
    }

    pub fn on_handshake_keys(&mut self, now: u64) {
        self.has_handshake_keys = true;
        self.set_timer(now);
    }

    /// The handshake is confirmed (RFC 9001 section 4.1.2).
    pub fn on_confirmed(&mut self, now: u64) {
        self.is_confirmed = true;
        self.set_timer(now);
    }

    /// Tell a server's recovery whether it has sent three times what it got from
    /// an address that isn't validated, so that it can send nothing at all.
    pub fn set_blocked(&mut self, blocked: bool, now: u64) {
        self.is_blocked = blocked;
        self.set_timer(now);
    }

    /// The peer is on another network (RFC 9000 section 9.4): nobody knows its round-trip
    /// time and window. What went to the last one can still be acknowledged or lost, but
    /// says nothing about this one.
    pub fn on_new_path(&mut self, max_datagram: u64, now: u64) {
        self.rtt = Rtt::new(INITIAL_RTT);
        self.congestion = Congestion::new(max_datagram);
        self.path_start = self.sent_count;
        self.probes = 0;
        self.set_timer(now);
    }

    /// The packet with `next_number` was sent for `places`: it isn't missed if it is lost,
    /// and tells nothing about the path in use.
    pub fn on_probe_sent(&mut self, space: Space) {
        self.spaces[space as usize].next += 1;
    }

    /// The packet with `next_number` was sent.
    pub fn on_sent(&mut self, space: Space, size: u64, content: Content, now: u64) {
        let packets = &mut self.spaces[space as usize];
        let number = packets.next;
        packets.next += 1;
        packets.waiting.insert(number, Sent { number, time: now, size, content, order: self.sent_count });
        self.sent_count += 1;
        if content == Content::Free {
            return;
        }
        if content == Content::AckEliciting {
            packets.last_ack_eliciting = now;
        }
        self.congestion.on_sent(size);
        self.set_timer(now);
    }

    /// An ACK frame came in a packet of this space. `ranges` are those of
    /// `Frame::Ack`, `delay` is its delay in microseconds (multiplied as the
    /// peer's `ack_delay_exponent` says), and `ce` is its count of packets with
    /// the ECN mark CE, if the caller finds the frame's counts believable (RFC
    /// 9000 section 13.4.2). An error closes the connection.
    pub fn on_ack(
        &mut self,
        space: Space,
        ranges: &[(u64, u64)],
        delay: u64,
        ce: Option<u64>,
        now: u64,
    ) -> Result<Outcome, TransportError> {
        let packets = &mut self.spaces[space as usize];
        let largest = ranges.iter().map(|it| it.1).max();
        // RFC 9000 section 13.1: a packet that was never sent can't be received.
        let Some(largest) = largest.filter(|it| *it < packets.next && ranges.iter().all(|it| it.0 <= it.1)) else {
            return Err(TransportError { code: ErrorCode::PROTOCOL_VIOLATION, frame_type: 0x02 });
        };
        packets.largest_acked = packets.largest_acked.max(Some(largest));
        // A range may be 2^62 wide, so only the packets that wait are looked at.
        let mut acked: Vec<Sent> =
            ranges.iter().flat_map(|it| packets.waiting.range(it.0..=it.1)).map(|it| *it.1).collect();
        acked.sort_by_key(|it| it.number);
        acked.dedup_by_key(|it| it.number);
        if space == Space::Handshake {
            self.is_handshake_acked = true;
        }
        let Some(newest) = acked.last().copied() else {
            return Ok(Outcome::default());
        };
        for it in &acked {
            packets.waiting.remove(&it.number);
            self.acked.insert(it.order);
        }
        let is_here = |it: &Sent| it.order >= self.path_start;
        if is_here(&newest) && newest.number == largest && acked.iter().any(|it| it.content == Content::AckEliciting) {
            let delay = if self.is_confirmed { delay.min(self.max_ack_delay) } else { delay };
            self.rtt.update(now.saturating_sub(newest.time), delay, now);
        }
        if let Some(ce) = ce.filter(|it| *it > self.ce[space as usize]) {
            self.ce[space as usize] = ce;
            if is_here(&newest) {
                self.congestion.on_congestion(newest.time, now);
            }
        }
        let lost = self.take_lost(space, now);
        for it in acked.iter().filter(|it| it.content != Content::Free && it.order >= self.path_start) {
            self.congestion.on_acked(it.size, it.time);
        }
        if self.is_address_validated() {
            self.probes = 0;
        }
        self.forget_old_places();
        self.set_timer(now);
        Ok(Outcome { acked, lost })
    }

    /// The time of `timer()` has come.
    pub fn on_timeout(&mut self, now: u64) -> Timeout {
        if self.timer.is_none_or(|it| now < it) {
            return Timeout::Nothing;
        }
        let next = SPACES.into_iter().filter_map(|it| Some((self.spaces[it as usize].loss_time?, it)));
        if let Some((_, space)) = next.min_by_key(|it| it.0) {
            let lost = self.take_lost(space, now);
            self.set_timer(now);
            // None is lost if the round-trip time has grown since the timer was set.
            return if lost.is_empty() { Timeout::Nothing } else { Timeout::Lost(space, lost) };
        }
        let Some((_, space)) = self.probe(now) else {
            return Timeout::Nothing;
        };
        self.probes = self.probes.saturating_add(1);
        self.set_timer(now);
        Timeout::Probe(space)
    }

    /// The keys of this space are gone, or for `Application`, the server refused
    /// 0-RTT: nothing sent in it can be acknowledged any more.
    pub fn discard(&mut self, space: Space, now: u64) {
        let packets = &mut self.spaces[space as usize];
        for it in std::mem::take(&mut packets.waiting).into_values().filter(|it| it.content != Content::Free) {
            self.congestion.forget(it.size);
        }
        packets.loss_time = None;
        self.probes = 0;
        self.set_timer(now);
    }

    /// A client starts over after a Retry packet (section 6.3), but for the packet
    /// numbers (RFC 9000 section 17.2.5.3).
    pub fn on_retry(&mut self, max_datagram: u64, now: u64) {
        let next = self.spaces[Space::Initial as usize].next;
        *self = Recovery::new(self.side, max_datagram, INITIAL_RTT);
        self.spaces[Space::Initial as usize].next = next;
        self.set_timer(now);
    }

    /// Whether the peer is sure of this side's address. A server counts as sure
    /// that a client is, and a client learns it from the Handshake space.
    fn is_address_validated(&self) -> bool {
        self.side == Side::Server || self.is_handshake_acked || self.is_confirmed
    }

    /// Takes out the packets that are lost by now, and cuts the window for them.
    fn take_lost(&mut self, space: Space, now: u64) -> Vec<Sent> {
        let delay = self.rtt.loss_delay();
        let packets = &mut self.spaces[space as usize];
        packets.loss_time = None;
        let Some(largest) = packets.largest_acked else {
            return Vec::new();
        };
        let mut lost = Vec::new();
        for it in packets.waiting.range(..largest).map(|it| *it.1) {
            let at = it.time.saturating_add(delay);
            if at <= now || largest - it.number >= PACKET_THRESHOLD {
                lost.push(it);
            } else if packets.loss_time.is_none_or(|time| at < time) {
                packets.loss_time = Some(at);
            }
        }
        for it in &lost {
            packets.waiting.remove(&it.number);
        }
        let path_start = self.path_start;
        let in_flight = lost.iter().filter(|it| it.content != Content::Free && it.order >= path_start);
        in_flight.clone().for_each(|it| self.congestion.forget(it.size));
        if let Some(last) = in_flight.map(|it| it.time).max() {
            self.congestion.on_congestion(last, now);
        }
        let periods = self.rtt.period().saturating_add(self.max_ack_delay).saturating_mul(PERSISTENT_PERIODS);
        if self.rtt.first_sample.is_some_and(|first| is_persistent(&lost, &self.acked, first, periods)) {
            self.congestion.on_persistent();
            self.rtt.min = self.rtt.latest;
        }
        lost
    }

    /// When to probe if nothing arrives, and in which space.
    fn probe(&self, now: u64) -> Option<(u64, Space)> {
        let doubled = |period: u64| period.saturating_mul(1 << self.probes.min(40));
        let period = self.rtt.period();
        let mut first: Option<(u64, Space)> = None;
        for space in SPACES {
            let packets = &self.spaces[space as usize];
            // The peer may not have the keys of 1-RTT packets before.
            let is_early = space == Space::Application && !self.is_confirmed;
            if is_early || !packets.has_ack_eliciting() {
                continue;
            }
            let held = if space == Space::Application { self.max_ack_delay } else { 0 };
            let at = packets.last_ack_eliciting.saturating_add(doubled(period.saturating_add(held)));
            if first.is_none_or(|it| at < it.0) {
                first = Some((at, space));
            }
        }
        // The server may wait for a datagram before it can send more, so a client
        // has to send one even if it waits for nothing itself.
        if first.is_none() && !self.is_address_validated() {
            let space = if self.has_handshake_keys { Space::Handshake } else { Space::Initial };
            first = Some((now.saturating_add(doubled(period)), space));
        }
        first
    }

    fn set_timer(&mut self, now: u64) {
        let loss = self.spaces.iter().filter_map(|it| it.loss_time).min();
        self.timer = match loss {
            Some(_) => loss,
            None if self.is_blocked => None,
            None => self.probe(now).map(|it| it.0),
        };
    }

    /// Only an acknowledged packet that was sent between two that may still be
    /// lost can matter.
    fn forget_old_places(&mut self) {
        let oldest = self.spaces.iter().flat_map(|it| it.waiting.values().next()).map(|it| it.order).min();
        self.acked = match oldest {
            Some(oldest) => self.acked.split_off(&oldest),
            None => BTreeSet::new(),
        };
    }
}

/// Section 7.6.2: whether two of the packets that are lost now had to be
/// acknowledged, were sent more than `periods` apart and after the first sample
/// of the round-trip time, and no packet of any space that was sent between them
/// has arrived.
pub(crate) fn is_persistent(lost: &[Sent], acked: &BTreeSet<u64>, first_sample: u64, periods: u64) -> bool {
    let mut start: Option<&Sent> = None;
    for it in lost.iter().filter(|it| it.content == Content::AckEliciting && it.time > first_sample) {
        match start {
            Some(from) if acked.range(from.order..it.order).next().is_none() => {
                if it.time - from.time > periods {
                    return true;
                }
            }
            _ => start = Some(it),
        }
    }
    false
}
