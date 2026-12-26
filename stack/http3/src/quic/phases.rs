//! The keys of 1-RTT packets and their updates (RFC 9001 section 6).
//!
//! Each update gives both directions a new pair of keys, which this file numbers
//! from 0: the generation. A packet shows only the lowest bit of its own, the key
//! phase, so its packet number says which of the older and newer keys to try.
//!
//! Never absorbs when to update, nor the count of packets that didn't open, which
//! goes over all keys of a connection: both are `connection`.

use super::error::{Discard, ErrorCode, TransportError};
use super::protect::{Keys, OpenError, Opened};

/// How many probe periods the keys before an update are kept, for packets that
/// come late (section 6.5).
const PERIODS: u64 = 3;

/// What this side seals with.
#[derive(Clone)]
struct Writing {
    keys: Keys,
    generation: u64,
    /// The first packet that was sealed with these keys.
    first: Option<u64>,
    sealed: u64,
    /// The peer has a packet that was sealed with these keys.
    is_acked: bool,
}

/// The keys before the last update.
#[derive(Clone)]
struct Old {
    keys: Keys,
    /// The highest packet that they opened.
    highest: Option<u64>,
    /// When to forget them.
    until: u64,
}

/// What this side opens with.
#[derive(Clone)]
struct Reading {
    keys: Keys,
    generation: u64,
    /// The keys after the peer's next update. They are made before they are needed,
    /// so that the time to open a packet doesn't tell its key phase (section 6.3).
    next: Keys,
    /// The lowest and the highest packet that `keys` opened.
    opened: Option<(u64, u64)>,
    old: Option<Old>,
    /// An ACK frame was sent since `keys` came into use.
    has_told: bool,
}

/// The keys of both directions. Each comes when the handshake gives its secret.
#[derive(Clone, Default)]
pub struct Phases {
    writing: Option<Writing>,
    reading: Option<Reading>,
}

fn violation() -> TransportError {
    TransportError { code: ErrorCode::KEY_UPDATE_ERROR, frame_type: 0 }
}

fn phase(generation: u64) -> bool {
    generation % 2 == 1
}

impl Phases {
    pub fn set_writing(&mut self, keys: Keys) {
        self.writing = Some(Writing { keys, generation: 0, first: None, sealed: 0, is_acked: false });
    }

    pub fn set_reading(&mut self, keys: Keys) {
        let next = keys.next();
        self.reading = Some(Reading { keys, generation: 0, next, opened: None, old: None, has_told: true });
    }

    /// The keys to seal the next packet with, and its key phase.
    pub fn sealing(&self) -> Option<(&Keys, bool)> {
        self.writing.as_ref().map(|it| (&it.keys, phase(it.generation)))
    }

    /// How many packets the keys in use have sealed.
    pub fn sealed(&self) -> u64 {
        self.writing.as_ref().map_or(0, |it| it.sealed)
    }

    /// A packet was sealed. `has_ack` says whether an ACK frame is in it.
    pub fn on_sent(&mut self, number: u64, has_ack: bool) {
        if let Some(it) = &mut self.writing {
            it.first.get_or_insert(number);
            it.sealed += 1;
        }
        if let Some(it) = self.reading.as_mut().filter(|_| has_ack) {
            it.has_told = true;
        }
    }

    /// Starts an update, once the handshake is confirmed. Returns whether it did: not
    /// while the last one goes on, nor before the peer has a packet with the keys in
    /// use (section 6.1), nor while late packets may need the keys before them.
    pub fn update(&mut self) -> bool {
        let (Some(writing), Some(reading)) = (&mut self.writing, &self.reading) else {
            return false;
        };
        let is_settled = writing.generation == reading.generation && reading.old.is_none();
        let may_update = is_settled && writing.is_acked;
        if may_update {
            writing.update();
        }
        may_update
    }

    /// Opens a 1-RTT packet, and tells the generation of its keys. `largest` is the
    /// highest number that was opened, and `period` is `Recovery::probe_period`.
    pub fn open(
        &mut self,
        packet: &[u8],
        number_at: usize,
        largest: Option<u64>,
        now: u64,
        period: u64,
    ) -> Result<(Opened, u64), OpenError> {
        let it = self.reading.as_mut().ok_or(OpenError::Discard(Discard::NoKeys))?;
        let unmasked = it.keys.unmask(packet, number_at).map_err(OpenError::Discard)?;
        if unmasked.key_phase() == Some(phase(it.generation)) {
            let opened = it.keys.open(packet, &unmasked, largest)?;
            // Section 6.4: a higher number never has older keys. Here the older
            // keys were seen on a higher one before.
            if it.old.as_ref().is_some_and(|old| old.highest > Some(opened.number)) {
                return Err(OpenError::Close(violation()));
            }
            let (low, high) = it.opened.unwrap_or((opened.number, opened.number));
            it.opened = Some((low.min(opened.number), high.max(opened.number)));
            return Ok((opened, it.generation));
        }
        let is_late = it.opened.is_some_and(|(low, _)| unmasked.number(largest) < low);
        if let Some(old) = it.old.as_mut().filter(|_| is_late) {
            let opened = old.keys.open(packet, &unmasked, largest)?;
            old.highest = old.highest.max(Some(opened.number));
            return Ok((opened, it.generation - 1));
        }
        match it.next.open(packet, &unmasked, largest) {
            Ok(opened) => {
                it.update(opened.number, now, period).map_err(OpenError::Close)?;
                let generation = it.generation;
                if let Some(writing) = self.writing.as_mut().filter(|it| it.generation < generation) {
                    writing.update();
                }
                Ok((opened, generation))
            }
            // Keys that the peer gave up may not seal a packet after the update.
            Err(OpenError::Discard(_))
                if it.old.as_ref().is_some_and(|old| old.keys.open(packet, &unmasked, largest).is_ok()) =>
            {
                Err(OpenError::Close(violation()))
            }
            Err(error) => Err(error),
        }
    }

    /// The peer acknowledged packets up to `largest` in a packet that keys of this
    /// generation opened. Whoever has a packet with new keys has to answer with keys
    /// that are as new (section 6.2).
    pub fn on_ack(&mut self, largest: u64, generation: u64) -> Result<(), TransportError> {
        let Some(it) = self.writing.as_mut().filter(|it| it.first.is_some_and(|first| largest >= first)) else {
            return Ok(());
        };
        if generation < it.generation {
            return Err(violation());
        }
        it.is_acked = true;
        Ok(())
    }

    /// When to call `on_timeout`.
    pub fn timer(&self) -> Option<u64> {
        self.reading.as_ref()?.old.as_ref().map(|it| it.until)
    }

    /// Forgets the keys before the last update if their time is over.
    pub fn on_timeout(&mut self, now: u64) {
        if let Some(it) = self.reading.as_mut().filter(|it| it.old.as_ref().is_some_and(|old| old.until <= now)) {
            it.old = None;
        }
    }
}

impl Writing {
    fn update(&mut self) {
        let keys = self.keys.next();
        *self = Writing { keys, generation: self.generation + 1, first: None, sealed: 0, is_acked: false };
    }
}

impl Reading {
    /// The packet `number` is the first that the next keys opened.
    fn update(&mut self, number: u64, now: u64, period: u64) -> Result<(), TransportError> {
        let highest = self.opened.map(|it| it.1);
        // Twice without waiting for an answer to the first, or new keys on a lower
        // number than older ones (sections 6.2 and 6.4).
        if !self.has_told || highest > Some(number) {
            return Err(violation());
        }
        let next = self.next.next();
        let keys = std::mem::replace(&mut self.keys, std::mem::replace(&mut self.next, next));
        self.old = Some(Old { keys, highest, until: now.saturating_add(period.saturating_mul(PERIODS)) });
        self.generation += 1;
        self.opened = Some((number, number));
        self.has_told = false;
        Ok(())
    }
}
