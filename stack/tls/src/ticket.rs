//! Session tickets (RFC 9846 sections 4.7.1 and 4.3.11): the `NewSessionTicket` message, and the keys that a server
//! seals its tickets with. A client that comes back with a ticket gets a handshake without certificates, **with a
//! fresh key exchange** (`psk_dhe_ke`): the keys of the new connection do not follow from the ticket alone. There is
//! no early data, in either direction: it can be replayed.
//!
//! Nothing is resumed unless the caller asks: a server issues and takes tickets only with `ServerConfig::tickets`
//! set, and a client keeps them only with `ClientConfig::resumption` set. `connection` and `client` say what each side
//! checks; this module has the formats, the clock and the keys.
//!
//! # What a ticket is
//!
//! The server keeps no session. The ticket is the session, sealed:
//!
//! ```text
//!   ticket = key name (8) || counter (8) || ChaCha20-Poly1305(key, nonce = 0^4 || counter, aad, state) || tag (16)
//!   aad    = "rattle tls ticket 1" || key name
//!   state  = hash (1) || first (8) || PSK (32) || length of the server name (1) || server name
//! ```
//!
//! `hash` is the hash of the cipher suite of the session (1: SHA-256, the one that this crate has). `first` is when the
//! full handshake that the session began with was done, in milliseconds since 1970. The server name is the one that
//! the client asked for then (length 0: none). A client cannot read or change any of it, and learns from it only how
//! many tickets the key has sealed (the counter).
//!
//! # How the keys are made, changed and dropped
//!
//! * **Made** from the random source of the [`Tickets`] ([`Tickets::new`]: the system's): 32 bytes of key and 8 of
//!   name, when the first ticket is asked for, never from a file or a configuration value. A key is never written
//!   anywhere: a restart of the program ends every session, and two programs share tickets only if they share one
//!   `Tickets` value. If the random source fails, no ticket is issued, and nothing else fails.
//! * **Changed** on a schedule: a key seals tickets for one `lifetime` (2 hours unless the caller says otherwise, 7
//!   days at most), counted from when it was made. The first ticket that is asked for after that gets a new key.
//! * **Dropped** one `lifetime` later: the old key still opens the tickets that it sealed, for as long as any of
//!   them can be alive, and is then forgotten. So there are two keys at most, and a key that leaks opens the tickets
//!   of at most two lifetimes.
//! * **No nonce twice**: the nonce is a counter of the key, which only goes up, under the lock that guards the keys. A
//!   key that has sealed 2^64 - 1 tickets seals no more.
//! * **A clock that goes back** (it is the wall clock: tickets must outlive nothing that only this process knows) drops
//!   every key at once: nothing says any more how old they are. The sessions end, and full handshakes follow. The
//!   keys remember the latest time that they were asked at, and any reading before that counts, however small the
//!   step. The clock is read with the lock of the keys held, so two connections cannot see it out of order.
//!
//! # How long a session lasts
//!
//! `lifetime` after its full handshake, and no longer, however often it is resumed: a ticket that is issued on a
//! resumed connection carries the `first` of the ticket that the connection came with, and says only what is left
//! as its `ticket_lifetime`. Without this a client that resumes every hour would never show its server a full
//! handshake again. A ticket whose `first` is in the future is not taken.
//!
//! A ticket may be used more than once within that time. (Section C.4 asks clients not to, so that connections
//! cannot be linked by the ticket; our client uses each once.) The server looks at nothing but its own clock: the age
//! that the client reports (`obfuscated_ticket_age`) matters for early data, and there is none.
//!
//! # A ticket that is not taken
//!
//! A ticket that does not open (changed, sealed by a key that is gone, by another server, or not a ticket of ours),
//! one that is too old, and one for another server name or hash all lead to the same thing: a full handshake, as for
//! a client that offered nothing. No alert says which it was. One case ends the connection, because the RFC says
//! so (section 4.3.11: the server "MUST abort"): a ticket that opens, with a binder that is wrong. `connection` checks
//! the binder before it looks at anything else of the ticket.
//!
//! # Bounds
//!
//! A ticket is 74 bytes and the server name (at most 253 bytes). Opening one costs one AEAD over at most the
//! ticket's length, and a ticket whose key name is not that of a key at hand costs nothing. A ticket is opened
//! outside of the lock, and sealed while it is held. A ticket that a client keeps is at most 2^16 - 1 bytes, and one is
//! kept.
//!
//! The comparison of the tag is `crypto::aead`'s, in constant time. Nothing else here depends on a secret.
//!
//! Status: plain Rust, tested, and against OpenSSL in `connection_openssl.rs` and `client_openssl.rs`. Not proved.

use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use crypto::aead;

use crate::connection::{Random, SystemRandom};
use crate::error::{Error, Result};
use crate::extension::Extensions;
use crate::handshake::{self, types as handshake_types};
use crate::reader::{Reader, Writer};
use crate::schedule::{Psk, HASH_LEN};
use crate::suite::HashAlgorithm;

/// The longest that a ticket may live, in seconds: 7 days (section 4.7.1).
pub const MAX_LIFETIME: u32 = 604_800;
/// The lifetime of [`Tickets::new`], in seconds: 2 hours.
pub const DEFAULT_LIFETIME: u32 = 7_200;

const KEY_NAME_LEN: usize = 8;
const COUNTER_LEN: usize = 8;
/// What every ticket of this format is sealed with, beside the name of its key. A change of the format changes it.
const FORMAT: &[u8] = b"rattle tls ticket 1";
/// The longest server name (`extension::parse_server_name`).
const MAX_NAME_LEN: usize = 253;
const SHA256: u8 = 1;

/// The time, for the ages and lifetimes of tickets.
pub trait Clock: Send + Sync {
    /// Milliseconds since 1970-01-01 00:00:00 UTC, or `None` if nobody knows: then no ticket is issued, taken, kept
    /// or offered.
    fn now(&self) -> Option<u64>;
}

/// The clock of the system. It may be set back. A server then drops its ticket keys (see the module doc). A client
/// offers no ticket that is too old, and none of a session that began too long ago, by this clock or by the time that
/// the process itself has measured since then, so a step back gains no more there than the time that the machine slept.
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Option<u64> {
        let since = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
        u64::try_from(since.as_millis()).ok()
    }
}

// ---------------------------------------------------------------------------
// NewSessionTicket

/// A `NewSessionTicket` that has been read (section 4.7.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NewSessionTicket<'a> {
    /// Seconds from when the ticket was issued.
    pub lifetime: u32,
    pub age_add: u32,
    pub nonce: &'a [u8],
    pub ticket: &'a [u8],
    /// `early_data` is the one extension that the RFC has for it. It is not read: no early data is ever sent.
    pub extensions: Extensions<'a>,
}

impl<'a> NewSessionTicket<'a> {
    /// Reads the body: `uint32 ticket_lifetime; uint32 ticket_age_add; opaque ticket_nonce<0..255>; opaque
    /// ticket<1..2^16-1>; Extension extensions<0..2^16-1>`.
    pub fn parse(body: &'a [u8]) -> Result<NewSessionTicket<'a>> {
        let mut r = Reader::new(body);
        let (lifetime, age_add) = (r.u32()?, r.u32()?);
        let nonce = r.vec8()?;
        let ticket = r.vec16()?;
        if ticket.is_empty() {
            return Err(Error::decode("a NewSessionTicket with an empty ticket"));
        }
        let extensions = Extensions::read(&mut r)?;
        r.finish()?;
        Ok(NewSessionTicket { lifetime, age_add, nonce, ticket, extensions })
    }
}

/// A `NewSessionTicket` with no extension: there is no early data.
pub fn write_new_session_ticket(lifetime: u32, age_add: u32, nonce: &[u8], ticket: &[u8]) -> Result<Vec<u8>> {
    let mut w = Writer::new();
    w.u32(lifetime);
    w.u32(age_add);
    w.vec(1, 0, |w| {
        w.bytes(nonce);
        Ok(())
    })?;
    w.vec(2, 1, |w| {
        w.bytes(ticket);
        Ok(())
    })?;
    w.vec(2, 0, |_| Ok(()))?;
    handshake::write_message(handshake_types::NEW_SESSION_TICKET, &w.finish())
}

// ---------------------------------------------------------------------------
// The keys of a server

/// The lifetime is 0 or more than 7 days.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BadLifetime;

struct Key {
    name: [u8; KEY_NAME_LEN],
    key: [u8; aead::KEY_LEN],
    /// When it was made, in milliseconds since 1970.
    made: u64,
    /// How many tickets it has sealed: the nonce of the next one.
    sealed: u64,
}

struct Ring {
    random: Box<dyn Random>,
    /// The newest first: it seals. Two at most.
    keys: Vec<Key>,
    /// The latest time that the keys were asked at. A clock that reads less has gone back.
    latest: u64,
}

/// The session tickets of a server: for how long a session may be resumed, and the keys that seal the tickets (see the
/// module doc). One value serves every connection of a `ServerConfig`. Several configurations may share one, if they
/// are the same server to their clients: a ticket says nothing of the certificate that its session was begun under
/// but the name that the client asked for.
pub struct Tickets {
    lifetime: u32,
    clock: Box<dyn Clock>,
    ring: Mutex<Ring>,
}

/// What a ticket held: the key of its session and what the session is bound to.
pub(crate) struct Opened {
    pub psk: Psk,
    hash: HashAlgorithm,
    /// When the full handshake of the session was done.
    pub first: u64,
    server_name: Option<String>,
    /// When it was opened, by the reading of the clock that the keys were judged with.
    now: u64,
}

impl Tickets {
    /// Sessions of 2 hours, keys from the random source of the system, and its clock.
    pub fn new() -> Tickets {
        let ring = Mutex::new(Ring::new(Box::new(SystemRandom)));
        Tickets { lifetime: DEFAULT_LIFETIME, clock: Box::new(SystemClock), ring }
    }

    /// Sessions of `lifetime` seconds (1 to [`MAX_LIFETIME`]), with a random source and a clock of the caller's.
    pub fn with(
        random: Box<dyn Random>,
        clock: Box<dyn Clock>,
        lifetime: u32,
    ) -> std::result::Result<Tickets, BadLifetime> {
        if lifetime == 0 || lifetime > MAX_LIFETIME {
            return Err(BadLifetime);
        }
        Ok(Tickets { lifetime, clock, ring: Mutex::new(Ring::new(random)) })
    }

    /// How long a session lasts after its full handshake, in seconds.
    pub fn lifetime(&self) -> u32 {
        self.lifetime
    }

    fn lifetime_ms(&self) -> u64 {
        u64::from(self.lifetime) * 1000
    }

    /// A ticket for a session with this key, and the seconds that it has left: its `ticket_lifetime`. `first` is that
    /// of the ticket that the connection was resumed with, `None` after a full handshake. `None` if there is nothing
    /// to issue: no clock, no random bytes, or a session that is over.
    pub(crate) fn issue(
        &self,
        psk: &Psk,
        hash: HashAlgorithm,
        first: Option<u64>,
        server_name: Option<&str>,
    ) -> Option<(u32, Vec<u8>)> {
        let name = server_name.unwrap_or("").as_bytes();
        if name.len() > MAX_NAME_LEN {
            return None;
        }
        let mut ring = self.ring.lock().ok()?;
        let now = ring.read(&*self.clock, self.lifetime_ms())?;
        let first = first.unwrap_or(now);
        let left = self.lifetime_ms().checked_sub(now.checked_sub(first)?)?;
        let seconds = u32::try_from(left / 1000).ok().filter(|seconds| *seconds > 0)?;
        let mut state = Vec::with_capacity(1 + 8 + HASH_LEN + 1 + name.len());
        state.push(match hash {
            HashAlgorithm::Sha256 => SHA256,
        });
        state.extend_from_slice(&first.to_be_bytes());
        state.extend_from_slice(psk.bytes());
        state.push(name.len() as u8);
        state.extend_from_slice(name);
        Some((seconds, self.seal(&mut ring, now, &state)?))
    }

    /// Seals `state` under the key of the moment, which is made if there is none or if it has sealed for a lifetime.
    /// `now` is what `ring` has just read.
    fn seal(&self, ring: &mut Ring, now: u64, state: &[u8]) -> Option<Vec<u8>> {
        let (name, key, counter) = {
            let key = ring.sealing_key(now, self.lifetime_ms())?;
            let counter = key.sealed;
            // (a counter that has no next value is not used: the nonce of each ticket of a key is its own)
            key.sealed = counter.checked_add(1)?;
            (key.name, key.key, counter)
        };
        let mut ticket = Vec::with_capacity(KEY_NAME_LEN + COUNTER_LEN + state.len() + aead::TAG_LEN);
        ticket.extend_from_slice(&name);
        ticket.extend_from_slice(&counter.to_be_bytes());
        ticket.extend_from_slice(&aead::seal(&key, &nonce(counter), &associated(&name), state).ok()?);
        Some(ticket)
    }

    /// What a ticket of ours holds, if one of the keys at hand sealed it and nobody changed it. Nothing is said of why
    /// not. Whether it may still be used is `is_usable`'s to say, after the binder has been checked.
    pub(crate) fn open(&self, ticket: &[u8]) -> Option<Opened> {
        let name: [u8; KEY_NAME_LEN] = ticket.get(..KEY_NAME_LEN)?.try_into().ok()?;
        let counter: [u8; COUNTER_LEN] = ticket.get(KEY_NAME_LEN..KEY_NAME_LEN + COUNTER_LEN)?.try_into().ok()?;
        let sealed = ticket.get(KEY_NAME_LEN + COUNTER_LEN..)?;
        if sealed.len() > 1 + 8 + HASH_LEN + 1 + MAX_NAME_LEN + aead::TAG_LEN {
            return None;
        }
        let (key, now) = {
            let mut ring = self.ring.lock().ok()?;
            let now = ring.read(&*self.clock, self.lifetime_ms())?;
            (ring.keys.iter().find(|key| key.name == name)?.key, now)
        };
        let state = aead::open(&key, &nonce(u64::from_be_bytes(counter)), &associated(&name), sealed).ok()?;
        let mut r = Reader::new(&state);
        let hash = match r.u8().ok()? {
            SHA256 => HashAlgorithm::Sha256,
            _ => return None,
        };
        let first = u64::from_be_bytes(r.take(8).ok()?.try_into().ok()?);
        let psk = Psk::from_bytes(r.take(HASH_LEN).ok()?.try_into().ok()?);
        let name = r.vec8().ok()?;
        r.finish().ok()?;
        let server_name = match name {
            [] => None,
            name => Some(String::from_utf8(name.to_vec()).ok()?),
        };
        Some(Opened { psk, hash, first, server_name, now })
    }

    /// Whether the session of a ticket that was just opened may be resumed, by a hello that asks for `server_name`,
    /// with a suite of `hash`: it is not over (and did not begin in the future), and the name and the hash are those
    /// that it began with. The time is the one that the ticket was opened at.
    pub(crate) fn is_usable(&self, opened: &Opened, server_name: Option<&str>, hash: HashAlgorithm) -> bool {
        let Some(age) = opened.now.checked_sub(opened.first) else { return false };
        age < self.lifetime_ms() && opened.server_name.as_deref() == server_name && opened.hash == hash
    }
}

impl Default for Tickets {
    fn default() -> Tickets {
        Tickets::new()
    }
}

impl std::fmt::Debug for Tickets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Tickets {{ lifetime: {}, .. }}", self.lifetime)
    }
}

impl Ring {
    fn new(random: Box<dyn Random>) -> Ring {
        Ring { random, keys: Vec::new(), latest: 0 }
    }

    /// The time, read here so that the readings that the keys see are in the order of the lock, and the keys that are
    /// left at that time. `None` without a clock.
    fn read(&mut self, clock: &dyn Clock, lifetime: u64) -> Option<u64> {
        let now = clock.now()?;
        self.expire(now, lifetime);
        Some(now)
    }

    /// Forgets the keys that open nothing any more: those of two lifetimes ago, and all of them if `now` is before
    /// the latest time that was seen, since a clock that went back says nothing of their ages.
    fn expire(&mut self, now: u64, lifetime: u64) {
        if now < self.latest {
            self.keys.clear();
        }
        self.latest = now;
        self.keys.retain(|key| now.checked_sub(key.made).is_some_and(|age| age < 2 * lifetime));
    }

    /// The key that seals at `now`: the newest, or a new one if that has sealed for a lifetime.
    fn sealing_key(&mut self, now: u64, lifetime: u64) -> Option<&mut Key> {
        let age = self.keys.first().and_then(|newest| now.checked_sub(newest.made));
        let is_fresh = age.is_some_and(|age| age < lifetime);
        if !is_fresh {
            let (mut name, mut key) = ([0u8; KEY_NAME_LEN], [0u8; aead::KEY_LEN]);
            self.random.fill(&mut name).ok()?;
            self.random.fill(&mut key).ok()?;
            self.keys.insert(0, Key { name, key, made: now, sealed: 0 });
            // (`expire` left one key at most that is younger than two lifetimes and older than one)
            self.keys.truncate(2);
        }
        self.keys.first_mut()
    }
}

fn nonce(counter: u64) -> [u8; aead::NONCE_LEN] {
    let mut nonce = [0u8; aead::NONCE_LEN];
    nonce[aead::NONCE_LEN - COUNTER_LEN..].copy_from_slice(&counter.to_be_bytes());
    nonce
}

fn associated(name: &[u8; KEY_NAME_LEN]) -> Vec<u8> {
    [FORMAT, name].concat()
}

#[cfg(test)]
pub(crate) mod harness {
    use super::*;
    use crate::connection::harness::Scripted;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;

    /// A clock that the test sets. `u64::MAX` is a clock that nobody can read.
    #[derive(Clone)]
    pub(crate) struct Hands(pub Arc<AtomicU64>);

    impl Hands {
        pub(crate) fn at(now: u64) -> Hands {
            Hands(Arc::new(AtomicU64::new(now)))
        }

        pub(crate) fn set(&self, now: u64) {
            self.0.store(now, Ordering::SeqCst);
        }

        pub(crate) fn forward(&self, by: u64) {
            self.0.fetch_add(by, Ordering::SeqCst);
        }

        pub(crate) fn back(&self, by: u64) {
            self.0.fetch_sub(by, Ordering::SeqCst);
        }

        pub(crate) fn stop(&self) {
            self.set(u64::MAX);
        }
    }

    impl Clock for Hands {
        fn now(&self) -> Option<u64> {
            Some(self.0.load(Ordering::SeqCst)).filter(|now| *now != u64::MAX)
        }
    }

    /// The time that the clocks of the tests start at: some day in 2026, in milliseconds.
    pub(crate) const START: u64 = 1_790_000_000_000;

    /// Tickets of an hour with a scripted random source, and the clock that they read.
    pub(crate) fn tickets() -> (Tickets, Hands) {
        let hands = Hands::at(START);
        (Tickets::with(Box::new(Scripted::new(7)), Box::new(hands.clone()), 3600).unwrap(), hands)
    }

    /// A ticket of `tickets` that holds `state`, whatever that is.
    pub(crate) fn seal_state(tickets: &Tickets, state: &[u8]) -> Vec<u8> {
        let mut ring = tickets.ring.lock().unwrap();
        let now = ring.read(&*tickets.clock, tickets.lifetime_ms()).unwrap();
        tickets.seal(&mut ring, now, state).unwrap()
    }

    /// The names of the keys at hand, the newest first.
    pub(crate) fn key_names(tickets: &Tickets) -> Vec<[u8; 8]> {
        tickets.ring.lock().unwrap().keys.iter().map(|key| key.name).collect()
    }

    /// How many tickets the newest key has sealed, 0 without a key.
    pub(crate) fn sealed(tickets: &Tickets) -> u64 {
        tickets.ring.lock().unwrap().keys.first().map_or(0, |key| key.sealed)
    }

    /// Sets the count of the tickets that the newest key has sealed.
    pub(crate) fn set_sealed(tickets: &Tickets, sealed: u64) {
        tickets.ring.lock().unwrap().keys[0].sealed = sealed;
    }
}

#[cfg(test)]
mod tests {
    use super::harness::*;
    use super::*;
    use crate::connection::harness::Scripted;
    use crate::connection::RandomError;
    use crate::AlertDescription as A;

    const HOUR: u64 = 3_600_000;

    fn psk() -> Psk {
        Psk::from_bytes([0x5a; 32])
    }

    fn issue(tickets: &Tickets, name: Option<&str>) -> (u32, Vec<u8>) {
        tickets.issue(&psk(), HashAlgorithm::Sha256, None, name).expect("a ticket")
    }

    #[test]
    fn a_new_session_ticket_is_written_and_read_back_and_a_bad_one_is_decode_error() {
        let message = write_new_session_ticket(7200, 0x01020304, &[0], b"ticket").unwrap();
        let want = [4, 0, 0, 20, 0, 0, 0x1c, 0x20, 1, 2, 3, 4, 1, 0, 0, 6, b't', b'i', b'c', b'k', b'e', b't', 0, 0];
        assert_eq!(message, want);
        let body = &message[4..];
        let read = NewSessionTicket::parse(body).unwrap();
        assert_eq!((read.lifetime, read.age_add, read.nonce, read.ticket), (7200, 0x01020304, &[0u8][..], &b"ticket"[..]));
        assert_eq!(read.extensions.iter().count(), 0);
        for cut in 0..body.len() {
            assert_eq!(NewSessionTicket::parse(&body[..cut]).unwrap_err().alert(), A::DecodeError, "cut at {cut}");
        }
        assert_eq!(NewSessionTicket::parse(&[body, &[0]].concat()).unwrap_err().alert(), A::DecodeError);
        // an empty ticket, and one that is too long to write
        let empty = [0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(NewSessionTicket::parse(&empty).unwrap_err().alert(), A::DecodeError);
        assert!(write_new_session_ticket(1, 0, &[], b"").is_err());
        assert!(write_new_session_ticket(1, 0, &[0; 256], b"t").is_err());
        assert!(write_new_session_ticket(1, 0, &[], &[0; 1 << 16]).is_err());
        // the nonce may be empty, and an extension (early_data, of a server that has it) is read past
        let with = [&message[4..message.len() - 2], &[0, 8, 0, 42, 0, 4, 0, 0, 64, 0]].concat();
        let read = NewSessionTicket::parse(&with).unwrap();
        assert_eq!(read.extensions.get(42), Some(&[0u8, 0, 64, 0][..]));
        let body = write_new_session_ticket(1, 0, &[], b"t").unwrap();
        assert_eq!(NewSessionTicket::parse(&body[4..]).unwrap().nonce, b"");
    }

    #[test]
    fn a_lifetime_is_from_a_second_to_seven_days() {
        let with = |lifetime| Tickets::with(Box::new(Scripted::new(1)), Box::new(Hands::at(START)), lifetime);
        assert_eq!(with(0).unwrap_err(), BadLifetime);
        assert_eq!(with(604_801).unwrap_err(), BadLifetime);
        assert_eq!(with(1).unwrap().lifetime(), 1);
        assert_eq!(with(604_800).unwrap().lifetime(), MAX_LIFETIME);
        assert_eq!((Tickets::new().lifetime(), Tickets::default().lifetime()), (7200, DEFAULT_LIFETIME));
        assert_eq!(format!("{:?}", Tickets::new()), "Tickets { lifetime: 7200, .. }");
    }

    #[test]
    fn a_ticket_opens_to_what_was_sealed_and_says_how_long_the_session_has_left() {
        let (tickets, hands) = tickets();
        let (seconds, ticket) = issue(&tickets, Some("example.com"));
        assert_eq!(seconds, 3600);
        assert_eq!(ticket.len(), 74 + "example.com".len());
        let opened = tickets.open(&ticket).expect("our own ticket");
        assert_eq!((opened.psk.bytes(), opened.first, opened.server_name.as_deref()), (&[0x5a; 32], START, Some("example.com")));
        assert!(tickets.is_usable(&opened, Some("example.com"), HashAlgorithm::Sha256));
        // a ticket of a resumed connection has what is left of the session, and none is issued for a session that is over
        hands.forward(HOUR / 4);
        let (seconds, again) = tickets.issue(&psk(), HashAlgorithm::Sha256, Some(START), None).unwrap();
        assert_eq!(seconds, 2700);
        assert_eq!(tickets.open(&again).unwrap().first, START);
        hands.forward(HOUR * 3 / 4 - 1000);
        assert_eq!(tickets.issue(&psk(), HashAlgorithm::Sha256, Some(START), None).unwrap().0, 1);
        hands.forward(1);
        assert!(tickets.issue(&psk(), HashAlgorithm::Sha256, Some(START), None).is_none(), "less than a second left");
        hands.forward(999);
        assert!(tickets.issue(&psk(), HashAlgorithm::Sha256, Some(START), None).is_none(), "the session is over");
        assert!(tickets.issue(&psk(), HashAlgorithm::Sha256, Some(START + 2 * HOUR), None).is_none(), "from the future");
        assert_eq!(issue(&tickets, None).0, 3600, "a full handshake begins a session");
    }

    #[test]
    fn a_ticket_is_usable_for_its_lifetime_and_for_its_name_only() {
        let (tickets, hands) = tickets();
        let (_, ticket) = issue(&tickets, Some("example.com"));
        let usable = |name| tickets.is_usable(&tickets.open(&ticket).expect("it opens"), name, HashAlgorithm::Sha256);
        assert!(usable(Some("example.com")));
        assert!(!usable(Some("example.org")), "another name");
        assert!(!usable(None), "no name");
        hands.forward(HOUR - 1);
        assert!(usable(Some("example.com")), "the last millisecond");
        hands.forward(1);
        assert!(!usable(Some("example.com")), "too old");
        // a ticket that says that its session begins a millisecond from now opens, and is not usable until then
        let (tickets, hands) = super::harness::tickets();
        let state = |first: u64| [&[SHA256][..], &first.to_be_bytes(), &[0x5a; 32], &[0]].concat();
        let ticket = seal_state(&tickets, &state(START + 1));
        let opened = tickets.open(&ticket).expect("our own key sealed it");
        assert!(!tickets.is_usable(&opened, None, HashAlgorithm::Sha256), "a session from the future");
        hands.forward(1);
        let opened = tickets.open(&ticket).unwrap();
        assert!(tickets.is_usable(&opened, None, HashAlgorithm::Sha256));
        // a session without a name is for a hello without one
        assert!(!tickets.is_usable(&opened, Some("example.com"), HashAlgorithm::Sha256));
        // what is judged is the moment at which the ticket was opened, with the keys of that moment
        hands.forward(HOUR);
        assert!(tickets.is_usable(&opened, None, HashAlgorithm::Sha256));
        assert!(!tickets.is_usable(&tickets.open(&ticket).unwrap(), None, HashAlgorithm::Sha256));
        // and with no clock nothing is issued or opened
        hands.stop();
        assert!(tickets.open(&ticket).is_none());
        assert!(tickets.issue(&psk(), HashAlgorithm::Sha256, None, None).is_none());
    }

    #[test]
    fn a_ticket_with_any_byte_changed_cut_short_or_made_longer_does_not_open() {
        let (tickets, _) = tickets();
        let (_, ticket) = issue(&tickets, Some("example.com"));
        assert!(tickets.open(&ticket).is_some());
        for at in 0..ticket.len() {
            for bit in [0x01, 0x80] {
                let mut changed = ticket.clone();
                changed[at] ^= bit;
                assert!(tickets.open(&changed).is_none(), "byte {at} changed");
            }
            assert!(tickets.open(&ticket[..at]).is_none(), "cut at {at}");
        }
        assert!(tickets.open(&[&ticket[..], &[0]].concat()).is_none());
        assert!(tickets.open(&[&ticket[..], &[0; 400]].concat()).is_none());
        assert!(tickets.open(b"").is_none() && tickets.open(b"a ticket of somebody else").is_none());
        // the same session sealed by another server's key, with the same name by chance of the script
        let (others, _) = harness::tickets();
        let (_, theirs) = issue(&others, Some("example.com"));
        assert_eq!(theirs, ticket, "the scripts are the same, and so are the keys");
        let other = Tickets::with(Box::new(Scripted::new(8)), Box::new(Hands::at(START)), 3600).unwrap();
        let (_, theirs) = issue(&other, Some("example.com"));
        assert!(tickets.open(&theirs).is_none() && other.open(&ticket).is_none());
    }

    #[test]
    fn a_ticket_whose_state_is_not_of_this_format_does_not_open() {
        let (tickets, _) = tickets();
        let state = |hash: u8, name: &[u8], more: &[u8]| {
            [&[hash][..], &START.to_be_bytes(), &[0x5a; 32], &[name.len() as u8], name, more].concat()
        };
        assert!(tickets.open(&seal_state(&tickets, &state(1, b"example.com", b""))).is_some());
        assert!(tickets.open(&seal_state(&tickets, &state(1, b"", b""))).is_some());
        assert!(tickets.open(&seal_state(&tickets, &state(2, b"example.com", b""))).is_none(), "another hash");
        assert!(tickets.open(&seal_state(&tickets, &state(0, b"example.com", b""))).is_none(), "no hash");
        assert!(tickets.open(&seal_state(&tickets, &state(1, b"example.com", b"x"))).is_none(), "bytes left over");
        assert!(tickets.open(&seal_state(&tickets, &state(1, &[0xff, 0xfe], b""))).is_none(), "a name that is no text");
        assert!(tickets.open(&seal_state(&tickets, &state(1, b"", b"")[..41])).is_none(), "cut short");
        assert!(tickets.open(&seal_state(&tickets, b"")).is_none());
        // a name that is longer than a server name can be gets no ticket
        let long = "a".repeat(254);
        assert!(tickets.issue(&psk(), HashAlgorithm::Sha256, None, Some(&long)).is_none());
        assert!(tickets.issue(&psk(), HashAlgorithm::Sha256, None, Some(&long[..253])).is_some());
    }

    #[test]
    fn a_key_seals_for_one_lifetime_opens_for_two_and_is_then_dropped() {
        let (tickets, hands) = tickets();
        assert!(key_names(&tickets).is_empty(), "no key before the first ticket");
        let (_, first) = issue(&tickets, None);
        let one = key_names(&tickets);
        assert_eq!(one.len(), 1);
        assert_eq!(first[..8], one[0]);
        // the last millisecond of the first key's lifetime: it still seals
        hands.forward(HOUR - 1);
        let (_, late) = issue(&tickets, None);
        assert_eq!(key_names(&tickets), one);
        // then a new key seals, and the old one opens what it sealed
        hands.forward(1);
        let (_, second) = issue(&tickets, None);
        let two = key_names(&tickets);
        assert_eq!((two.len(), two[1]), (2, one[0]));
        assert_ne!(two[0], one[0]);
        assert_eq!(second[..8], two[0]);
        assert!(tickets.open(&late).is_some() && tickets.open(&second).is_some());
        // two lifetimes after it was made the old key is gone, whether a ticket is opened or issued then
        hands.forward(HOUR - 1);
        assert!(tickets.open(&late).is_some());
        assert_eq!(key_names(&tickets).len(), 2);
        hands.forward(1);
        assert!(tickets.open(&late).is_none());
        assert_eq!(key_names(&tickets), [two[0]]);
        // a server that issued nothing for a long time has one key afterwards, a new one
        hands.forward(10 * HOUR);
        let (_, third) = issue(&tickets, None);
        let three = key_names(&tickets);
        assert_eq!(three.len(), 1);
        assert_ne!(three[0], two[0]);
        assert!(tickets.open(&third).is_some() && tickets.open(&second).is_none());
        // and there are never more than two
        for _ in 0..5 {
            hands.forward(HOUR);
            issue(&tickets, None);
            assert_eq!(key_names(&tickets).len(), 2);
        }
    }

    #[test]
    fn a_clock_that_goes_back_drops_every_key() {
        let (tickets, hands) = tickets();
        let (_, first) = issue(&tickets, None);
        hands.forward(HOUR);
        let (_, second) = issue(&tickets, None);
        assert_eq!(key_names(&tickets).len(), 2);
        // to before the newest key was made: nothing says how old the keys are
        hands.back(1);
        assert!(tickets.open(&second).is_none() && tickets.open(&first).is_none());
        assert!(key_names(&tickets).is_empty());
        let (_, third) = issue(&tickets, None);
        assert_eq!(key_names(&tickets).len(), 1);
        assert!(tickets.open(&third).is_some());
        // the same when the next thing asked for is a ticket
        hands.back(1);
        let before = key_names(&tickets);
        issue(&tickets, None);
        let after = key_names(&tickets);
        assert_eq!(after.len(), 1);
        assert_ne!(after, before);
        // And a step back that ends after the keys were made: the times since then are not to be trusted, and a
        // session that had 10 minutes left would have 40.
        let (tickets, hands) = super::harness::tickets();
        let (_, ticket) = issue(&tickets, None);
        hands.forward(50 * HOUR / 60);
        assert!(tickets.open(&ticket).is_some());
        hands.back(30 * HOUR / 60);
        assert!(tickets.open(&ticket).is_none(), "the clock went back by half an hour");
        assert!(key_names(&tickets).is_empty());
        // the same when the step is seen by a ticket that is asked for, and the time goes on from there
        let (tickets, hands) = super::harness::tickets();
        let (_, ticket) = issue(&tickets, None);
        hands.forward(50 * HOUR / 60);
        issue(&tickets, None);
        hands.back(1);
        let (_, after) = issue(&tickets, None);
        assert!(tickets.open(&ticket).is_none() && tickets.open(&after).is_some());
        hands.forward(HOUR - 1);
        assert!(tickets.open(&after).is_some());
    }

    #[test]
    fn no_nonce_is_used_twice_and_a_key_that_has_no_nonce_left_seals_nothing() {
        let (tickets, hands) = tickets();
        let counters: Vec<u64> =
            (0..5).map(|_| u64::from_be_bytes(issue(&tickets, None).1[8..16].try_into().unwrap())).collect();
        assert_eq!(counters, [0, 1, 2, 3, 4]);
        // the same session twice: two tickets
        assert_ne!(issue(&tickets, None).1, issue(&tickets, None).1);
        // the counter is the nonce: a ticket with another counter does not open
        let (_, mut ticket) = issue(&tickets, None);
        ticket[15] ^= 1;
        assert!(tickets.open(&ticket).is_none());
        set_sealed(&tickets, u64::MAX - 1);
        let (_, last) = issue(&tickets, None);
        assert_eq!(last[8..16], (u64::MAX - 1).to_be_bytes());
        assert!(tickets.issue(&psk(), HashAlgorithm::Sha256, None, None).is_none(), "the counter would wrap");
        assert!(tickets.issue(&psk(), HashAlgorithm::Sha256, None, None).is_none());
        assert!(tickets.open(&last).is_some());
        // the next key starts at 0 again
        hands.forward(HOUR);
        assert_eq!(issue(&tickets, None).1[8..16], [0; 8]);
    }

    struct Broken;

    impl Random for Broken {
        fn fill(&mut self, _: &mut [u8]) -> std::result::Result<(), RandomError> {
            Err(RandomError)
        }
    }

    #[test]
    fn without_random_bytes_there_is_no_key_and_no_ticket() {
        let tickets = Tickets::with(Box::new(Broken), Box::new(Hands::at(START)), 3600).unwrap();
        assert!(tickets.issue(&psk(), HashAlgorithm::Sha256, None, None).is_none());
        assert!(key_names(&tickets).is_empty());
        // the second fill fails: no key with a name and no bytes
        let mut script = Scripted::new(3);
        script.fail_on = Some(2);
        let tickets = Tickets::with(Box::new(script), Box::new(Hands::at(START)), 3600).unwrap();
        assert!(tickets.issue(&psk(), HashAlgorithm::Sha256, None, None).is_none());
        assert!(key_names(&tickets).is_empty());
        assert!(tickets.issue(&psk(), HashAlgorithm::Sha256, None, None).is_some(), "the source works again");
    }

    #[test]
    fn the_keys_of_the_system_differ_from_one_server_to_the_next_and_its_clock_is_after_2025() {
        if crypto::random::array::<1>().is_err() {
            println!("skipped: the system has no random bytes here");
            return;
        }
        let (a, b) = (Tickets::new(), Tickets::new());
        let (_, ticket) = issue(&a, None);
        assert!(a.open(&ticket).is_some() && b.open(&ticket).is_none());
        issue(&b, None);
        assert_ne!(key_names(&a), key_names(&b));
        assert!(SystemClock.now().unwrap() > 1_735_689_600_000);
    }
}
