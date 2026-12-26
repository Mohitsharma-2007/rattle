//! Whether the peer is really at an address (RFC 9000 section 8), for one path: a
//! pair of a local and a remote address. Until that is known, a server sends at
//! most three times what came from there, so that nobody can use it to flood
//! somebody else.
//!
//! It reads no clock and makes no random numbers: the caller gives both. Its
//! memory is a fixed number of challenges, however many a peer sends.
//!
//! Never absorbs which path is in use (section 9, `places`), nor the tokens of Retry and
//! NEW_TOKEN (sections 8.1.2 to 8.1.4).

use super::frame::Frame;
use super::recovery::{INITIAL_RTT, Rtt};

/// A datagram with a PATH_CHALLENGE or a PATH_RESPONSE is padded to this size if
/// `room` allows it (section 8.2.1).
pub const FULL_DATAGRAM: usize = 1200;

/// Less room than this isn't worth a packet: the longest header with a tag, and 32 bytes
/// of frames.
pub const LEAST_DATAGRAM: u64 = 73;

/// How many bytes may be sent for each that came (section 8.1).
const AMPLIFICATION: u64 = 3;

/// A validation fails after this many probe periods (section 8.2.4).
const PERIODS: u64 = 3;

/// How many PATH_RESPONSE frames wait at most. An honest peer sends one challenge in
/// a probe period or so; of a flood only the last ones are answered.
pub const MAX_RESPONSES: usize = 4;

/// The bytes of PATH_CHALLENGE and PATH_RESPONSE frames.
const FRAME_LEN: usize = 9;

/// A PATH_CHALLENGE that was sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Challenge {
    data: [u8; 8],
    is_full: bool,
}

/// A validation that is going on.
#[derive(Clone, Debug)]
struct Check {
    /// The time doubles between two challenges, so there are never more than a few.
    sent: Vec<Challenge>,
    next: u64,
    wait: u64,
    end: u64,
}

/// What a PATH_RESPONSE showed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Nothing: it answers no challenge that waits.
    Unknown,
    /// The peer is at this address, but only a small datagram got through. Another
    /// check for full ones has started (section 8.2.3).
    Address,
    /// The peer is at this address, and full datagrams get through.
    Path,
}

/// One path.
#[derive(Clone, Debug)]
pub struct Path {
    is_validated: bool,
    has_failed: bool,
    received: u64,
    sent: u64,
    check: Option<Check>,
    responses: Vec<[u8; 8]>,
}

impl Path {
    /// `is_validated` says that nothing has to be shown: for a client, the address
    /// that it chose to connect to; for a server, that of a client with a good
    /// token.
    pub fn new(is_validated: bool) -> Path {
        Path { is_validated, has_failed: false, received: 0, sent: 0, check: None, responses: Vec::new() }
    }

    /// A datagram of this connection came from the address, with this many bytes of
    /// payload, whether or not its packets could be opened.
    pub fn on_datagram(&mut self, size: u64) {
        self.received = self.received.saturating_add(size);
    }

    /// A datagram was sent there.
    pub fn on_sent(&mut self, size: u64) {
        self.sent = self.sent.saturating_add(size);
    }

    /// How many bytes may be sent there now. At 0, `Recovery::set_blocked` has to
    /// know.
    pub fn room(&self) -> u64 {
        if self.is_validated {
            return u64::MAX;
        }
        self.received.saturating_mul(AMPLIFICATION).saturating_sub(self.sent)
    }

    /// The handshake showed that the peer is there: a Handshake packet from it was
    /// opened (section 8.1).
    pub fn on_validated(&mut self) {
        self.is_validated = true;
    }

    pub fn is_validated(&self) -> bool {
        self.is_validated
    }

    /// The last check got no answer in time: the path can't be used.
    pub fn has_failed(&self) -> bool {
        self.has_failed
    }

    /// Starts a check, or starts it again. `period` is `Recovery::probe_period`.
    pub fn start(&mut self, now: u64, period: u64) {
        // The new path may be much slower than the one that was measured.
        let wait = period.max(Rtt::new(INITIAL_RTT).period());
        let end = now.saturating_add(wait.saturating_mul(PERIODS));
        self.check = Some(Check { sent: Vec::new(), next: now, wait, end });
        self.has_failed = false;
    }

    /// Ends a check without a result: nobody waits for one any more.
    pub fn stop(&mut self) {
        self.check = None;
    }

    /// Whether a check is going on.
    pub fn is_checking(&self) -> bool {
        self.check.is_some()
    }

    /// When to ask `is_challenge_due` and to call `on_timeout`.
    pub fn timer(&self) -> Option<u64> {
        self.check.as_ref().map(|it| it.next.min(it.end))
    }

    /// When the check fails if no answer comes.
    pub fn end(&self) -> Option<u64> {
        self.check.as_ref().map(|it| it.end)
    }

    /// Whether to send a PATH_CHALLENGE now.
    pub fn is_challenge_due(&self, now: u64) -> bool {
        self.check.as_ref().is_some_and(|it| it.next <= now && now < it.end)
    }

    /// The PATH_CHALLENGE to send now in a datagram of `size` bytes, which are the
    /// bytes after padding. `data` has to be new random bytes each time: who can
    /// guess them needn't be at the address. A lost one isn't sent again; the next
    /// has other bytes.
    pub fn challenge(&mut self, data: [u8; 8], size: usize, now: u64) -> Option<Frame> {
        if !self.is_challenge_due(now) {
            return None;
        }
        let check = self.check.as_mut()?;
        check.sent.push(Challenge { data, is_full: size >= FULL_DATAGRAM });
        check.next = now.saturating_add(check.wait);
        check.wait = check.wait.saturating_mul(2);
        Some(Frame::PathChallenge(data))
    }

    /// A PATH_RESPONSE came, on whatever path (section 8.2.3): the caller asks each
    /// path that is being checked.
    pub fn on_response(&mut self, data: [u8; 8], now: u64, period: u64) -> Answer {
        let found = self.check.as_ref().and_then(|it| it.sent.iter().find(|it| it.data == data));
        let Some(Challenge { is_full, .. }) = found.copied() else {
            return Answer::Unknown;
        };
        self.is_validated = true;
        if !is_full {
            self.start(now, period);
            return Answer::Address;
        }
        self.check = None;
        Answer::Path
    }

    /// Ends a check that took too long, and says whether it has failed.
    pub fn on_timeout(&mut self, now: u64) -> bool {
        let is_late = self.check.as_ref().is_some_and(|it| it.end <= now);
        if is_late {
            (self.check, self.has_failed) = (None, true);
        }
        is_late
    }

    /// A PATH_CHALLENGE came on this path.
    pub fn on_challenge(&mut self, data: [u8; 8]) {
        if self.responses.len() == MAX_RESPONSES {
            self.responses.remove(0);
        }
        self.responses.push(data);
    }

    /// A PATH_RESPONSE to send on this path, and on no other, in a packet with at
    /// least `room` bytes left. Each challenge gets one answer, even if that is lost
    /// (section 8.2.2).
    pub fn next_response(&mut self, room: usize) -> Option<Frame> {
        (room >= FRAME_LEN && !self.responses.is_empty()).then(|| Frame::PathResponse(self.responses.remove(0)))
    }
}
