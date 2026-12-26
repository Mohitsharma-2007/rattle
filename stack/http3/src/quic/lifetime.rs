//! How a connection ends (RFC 9000 section 10): it falls silent, one side closes
//! it, or the peer has lost its state.
//!
//! | Phase | What this side does |
//! |---|---|
//! | `Open` | everything |
//! | `Closing` | answers some of the packets that still come with its CONNECTION_CLOSE |
//! | `Draining` | sends nothing at all |
//! | `Over` | the caller drops the connection |
//!
//! It reads no clock: each call takes `now` in microseconds, as `recovery` does.
//! `period` is `Recovery::probe_period` at that time.
//!
//! Never absorbs what is sent to keep a connection alive, nor how a stateless
//! reset is told from other datagrams, which is `ids`.

use super::error::{ErrorCode, TransportError};
use super::frame::Frame;
use super::header::Kind;
use super::params::Params;

/// How many probe periods a closed connection stays known, so that late packets
/// don't look like those of an unknown one (section 10.2). A connection is also
/// never given up as idle before as many (section 10.1).
const PERIODS: u64 = 3;

/// The most bytes of a reason that are sent. It is for people who read a log.
pub const MAX_REASON: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Open,
    Closing,
    Draining,
    Over,
}

/// Why a connection isn't open any more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cause {
    /// Nothing came for too long. The peer isn't told.
    Idle,
    /// This side closed it with this frame.
    Ours(Frame),
    /// The peer closed it with this frame.
    Theirs(Frame),
    /// The peer doesn't know the connection any more.
    Reset,
    /// The server speaks only these versions of QUIC.
    Versions(Vec<u32>),
}

/// The end of one connection, from the start on.
#[derive(Clone, Debug)]
pub struct Lifetime {
    phase: Phase,
    cause: Option<Cause>,
    /// What this side allows, in milliseconds. 0 is no limit.
    ours: u64,
    /// The smaller limit of both sides, in microseconds.
    idle: Option<u64>,
    /// When the idle time started.
    since: u64,
    /// A packet that asks for an acknowledgment was sent since the last one came.
    has_asked: bool,
    /// When `Closing` or `Draining` ends.
    end: u64,
    /// How many packets came in `Closing` since the last answer, and how many it
    /// takes for the next.
    heard: u32,
    threshold: u32,
    is_close_due: bool,
}

impl Lifetime {
    /// `ours` are the transport parameters that this side sends. Until the peer's
    /// are known, only this side's idle timeout counts.
    pub fn new(ours: &Params, now: u64) -> Lifetime {
        let mut it = Lifetime {
            phase: Phase::Open,
            cause: None,
            ours: ours.max_idle_timeout,
            idle: None,
            since: now,
            has_asked: false,
            end: 0,
            heard: 0,
            threshold: 1,
            is_close_due: false,
        };
        it.set_idle(0);
        it
    }

    /// The smaller of both limits, where 0 is none.
    fn set_idle(&mut self, theirs: u64) {
        let least = [self.ours, theirs].into_iter().filter(|it| *it > 0).min();
        self.idle = least.map(|it| it.saturating_mul(1_000));
    }

    /// The peer's transport parameters came.
    pub fn on_params(&mut self, theirs: &Params) {
        self.set_idle(theirs.max_idle_timeout);
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// Why the connection ended or is ending. `None` while it is open.
    pub fn cause(&self) -> Option<&Cause> {
        self.cause.as_ref()
    }

    /// A packet was opened and its frames were taken. In `Closing` any packet of
    /// this connection counts, opened or not.
    pub fn on_received(&mut self, now: u64) {
        match self.phase {
            Phase::Open => (self.since, self.has_asked) = (now, false),
            Phase::Closing => {
                // Section 10.2.1: ever fewer answers, so that two sides, or one
                // with a forged address, don't keep each other busy.
                self.heard += 1;
                if self.heard >= self.threshold {
                    (self.heard, self.threshold) = (0, self.threshold.saturating_mul(2));
                    self.is_close_due = true;
                }
            }
            Phase::Draining | Phase::Over => {}
        }
    }

    /// A packet was sent. Only the first that asks for an acknowledgment since a
    /// packet came starts the idle time again (section 10.1): probes that nobody
    /// answers don't keep a connection alive.
    pub fn on_sent(&mut self, is_asking: bool, now: u64) {
        if is_asking && !self.has_asked {
            (self.since, self.has_asked) = (now, true);
        }
    }

    /// Closes because of an error of the transport or, with `NO_ERROR`, without
    /// one. Only the first close counts.
    pub fn close(&mut self, error: TransportError, reason: &str, now: u64, period: u64) {
        let TransportError { code, frame_type } = error;
        self.start_close(Frame::Close { code, frame_type, reason: cut(reason) }, now, period);
    }

    /// Closes for the application, with a code of its protocol.
    pub fn close_application(&mut self, code: u64, reason: &str, now: u64, period: u64) {
        self.start_close(Frame::CloseApplication { code, reason: cut(reason) }, now, period);
    }

    fn start_close(&mut self, frame: Frame, now: u64, period: u64) {
        if self.phase == Phase::Open {
            self.leave(Phase::Closing, Cause::Ours(frame), now, period);
            self.is_close_due = true;
        }
    }

    fn leave(&mut self, phase: Phase, cause: Cause, now: u64, period: u64) {
        (self.phase, self.cause) = (phase, Some(cause));
        self.end = now.saturating_add(period.saturating_mul(PERIODS));
    }

    /// The peer's CONNECTION_CLOSE came, of either type. It isn't answered. A side
    /// that is closing itself falls silent, but no longer than it would have
    /// waited (section 10.2.2), and its own cause stays.
    pub fn on_close(&mut self, frame: &Frame, now: u64, period: u64) {
        match self.phase {
            Phase::Open => self.leave(Phase::Draining, Cause::Theirs(frame.clone()), now, period),
            Phase::Closing => (self.phase, self.is_close_due) = (Phase::Draining, false),
            Phase::Draining | Phase::Over => {}
        }
    }

    /// A stateless reset of this connection came (section 10.3.1).
    pub fn on_reset(&mut self, now: u64, period: u64) {
        match self.phase {
            Phase::Open => self.leave(Phase::Draining, Cause::Reset, now, period),
            Phase::Closing => (self.phase, self.is_close_due) = (Phase::Draining, false),
            Phase::Draining | Phase::Over => {}
        }
    }

    /// The server doesn't speak this version (section 6.2). There is no connection that
    /// could be closed, so it is over at once.
    pub fn on_versions(&mut self, versions: Vec<u32>) {
        if self.phase == Phase::Open {
            (self.phase, self.cause) = (Phase::Over, Some(Cause::Versions(versions)));
        }
    }

    /// Whether to send CONNECTION_CLOSE now, in a packet of each kind that the peer
    /// may have keys for (section 10.2.3), all in one datagram.
    pub fn is_close_due(&self) -> bool {
        self.is_close_due
    }

    /// The datagram with `close_frame` was sent.
    pub fn on_close_sent(&mut self) {
        self.is_close_due = false;
    }

    /// The CONNECTION_CLOSE for a packet of this kind. The application's code and
    /// reason aren't shown before the handshake protects them (section 10.2.3).
    /// `None` if this side isn't closing.
    pub fn close_frame(&self, packet: Kind) -> Option<Frame> {
        let (Phase::Closing, Some(Cause::Ours(frame))) = (self.phase, &self.cause) else {
            return None;
        };
        if frame.may_be_in(packet) {
            return Some(frame.clone());
        }
        Some(Frame::Close { code: ErrorCode::APPLICATION_ERROR, frame_type: 0, reason: Vec::new() })
    }

    /// When to call `on_timeout`. `period` leaves out the doubling after each
    /// probe: with it a connection to a silent peer would never end.
    pub fn timer(&self, period: u64) -> Option<u64> {
        match self.phase {
            Phase::Open => {
                let idle = self.idle?.max(period.saturating_mul(PERIODS));
                Some(self.since.saturating_add(idle))
            }
            Phase::Closing | Phase::Draining => Some(self.end),
            Phase::Over => None,
        }
    }

    /// Ends the connection if its time has come, and says whether it is over.
    pub fn on_timeout(&mut self, now: u64, period: u64) -> bool {
        if self.timer(period).is_some_and(|it| it <= now) {
            self.cause.get_or_insert(Cause::Idle);
            (self.phase, self.is_close_due) = (Phase::Over, false);
        }
        self.phase == Phase::Over
    }
}

/// At most `MAX_REASON` bytes, and no part of a character.
fn cut(reason: &str) -> Vec<u8> {
    reason.as_bytes()[..reason.floor_char_boundary(MAX_REASON)].to_vec()
}
