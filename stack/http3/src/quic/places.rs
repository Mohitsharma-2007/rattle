//! Where the peer is (RFC 9000 section 9): the address that packets go to, and what
//! happens when a client comes from another one, because it changed its network or a
//! NAT gave it another port.
//!
//! | Rule | Where |
//! |---|---|
//! | only the newest packet that isn't a probe moves the connection (section 9.3) | `on_packet` |
//! | a new address has to be shown, and so has the last one again (sections 9.3 and 9.3.3) | `follow` |
//! | until then it gets at most three times what came from it (section 9.3.1) | `path` |
//! | if it isn't shown in time, packets go to the last one that was (section 9.3.2) | `on_timeout` |
//! | a challenge is answered at the address that it came from (section 8.2.2) | `next_probe` |
//! | another address gets another ID of the peer (section 9.5) | `id_for` |
//!
//! It is pure: it takes the time from the caller, and its challenges come from a secret
//! that the caller made up.
//!
//! A hostile client can't make it grow: it holds three addresses at most.
//!
//! Never absorbs a move of this side: a server stays, and a client here has no other
//! address to go to. Nor does it say what a new path means for `recovery`, but whether
//! there is one.

use super::error::TransportError;
use super::frame::Frame;
use super::ids::Ids;
use super::path::{FULL_DATAGRAM, LEAST_DATAGRAM, Path};
use crypto::hmac::hmac_sha256;
use std::net::SocketAddr;

/// An address of the peer.
#[derive(Clone, Debug)]
struct Place {
    address: SocketAddr,
    path: Path,
    /// The sequence number of the peer's ID for packets that go there. For the place in
    /// use, `Ids::current` counts.
    id: u64,
    /// That of this side's ID on the newest packet that came from there.
    via: u64,
}

impl Place {
    /// The peer is there, and full datagrams reach it.
    fn is_proven(&self) -> bool {
        self.path.is_validated() && !self.path.is_checking()
    }

    fn has_room(&self) -> bool {
        self.path.room() >= LEAST_DATAGRAM
    }

    /// Without room no challenge can go, so its time says nothing.
    fn timer(&self) -> Option<u64> {
        if self.has_room() { self.path.timer() } else { self.path.end() }
    }

    /// Whether the peer's ID for this place can be used. One that the peer has retired
    /// is replaced, if there is another.
    fn has_id(&mut self, ids: &mut Ids) -> bool {
        if ids.id(self.id).is_none() {
            let Some(id) = ids.take_unused() else {
                return false;
            };
            self.id = id;
        }
        true
    }
}

/// A 1-RTT packet that was opened, is new, and whose other frames were taken.
#[derive(Clone, Copy, Debug)]
pub struct Came<'a> {
    pub from: SocketAddr,
    /// The bytes of its datagram.
    pub size: u64,
    pub number: u64,
    /// The sequence number of the ID that it was sent to.
    pub via: u64,
    pub frames: &'a [Frame],
}

/// What goes in a packet of its own, outside of recovery: a lost one isn't sent again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Probe {
    pub to: SocketAddr,
    /// The Destination Connection ID.
    pub id: Vec<u8>,
    /// The most bytes of the datagram.
    pub room: u64,
    /// How long to make it.
    pub size: usize,
    pub frames: Vec<Frame>,
}

/// The addresses of the peer that matter.
#[derive(Clone, Debug)]
pub struct Places {
    /// Where packets go.
    here: Place,
    /// The one before it: the last that was proven. There always is one while `here`
    /// isn't.
    home: Option<Place>,
    /// Where the last probe came from, if from neither.
    probed: Option<Place>,
    /// The last address that was proven.
    shown: SocketAddr,
    /// The highest number of a packet that wasn't a probe.
    newest: Option<u64>,
    secret: [u8; 32],
    /// How many challenges were made.
    asked: u64,
}

impl Places {
    /// `secret` are random bytes that nobody else knows. For `is_validated` see
    /// `Path::new`.
    pub fn new(address: SocketAddr, is_validated: bool, secret: [u8; 32]) -> Places {
        let here = Place { address, path: Path::new(is_validated), id: 0, via: 0 };
        Places { here, home: None, probed: None, shown: address, newest: None, secret, asked: 0 }
    }

    /// Where packets go.
    pub fn address(&self) -> SocketAddr {
        self.here.address
    }

    /// The last address that the peer has shown to be at.
    pub fn shown(&self) -> SocketAddr {
        self.shown
    }

    /// The path to `address`.
    pub fn path(&self) -> &Path {
        &self.here.path
    }

    pub fn path_mut(&mut self) -> &mut Path {
        &mut self.here.path
    }

    fn find(&mut self, address: SocketAddr) -> Option<&mut Place> {
        [Some(&mut self.here), self.home.as_mut(), self.probed.as_mut()]
            .into_iter()
            .flatten()
            .find(|it| it.address == address)
    }

    /// A datagram came, whether or not its packets can be opened. Returns whether its
    /// address is known.
    pub fn on_datagram(&mut self, from: SocketAddr, size: u64) -> bool {
        let place = self.find(from);
        let is_known = place.is_some();
        if let Some(it) = place {
            it.path.on_datagram(size);
        }
        is_known
    }

    /// A datagram was sent.
    pub fn on_sent(&mut self, to: SocketAddr, size: u64) {
        if let Some(it) = self.find(to) {
            it.path.on_sent(size);
        }
    }

    /// Takes a packet, after `ids` has taken its frames. Returns whether packets go to
    /// another network from now on, whose round-trip time and window nobody knows
    /// (section 9.4). `period` is `Recovery::probe_period`.
    pub fn on_packet(&mut self, came: Came<'_>, ids: &mut Ids, now: u64, period: u64) -> Result<bool, TransportError> {
        let is_probe = came.frames.iter().all(Frame::is_probing);
        let is_newest = !is_probe && self.newest.is_none_or(|it| came.number > it);
        let mut is_new_network = false;
        if is_newest {
            self.newest = Some(came.number);
            if came.from == self.here.address {
                self.here.via = came.via;
            } else {
                is_new_network = self.follow(came, ids, now, period)?;
            }
        }
        for frame in came.frames {
            match frame {
                Frame::PathChallenge(data) => {
                    if let Some(it) = self.place_of(came, ids)? {
                        it.path.on_challenge(*data);
                    }
                }
                // Section 8.2.3: it may come from any address.
                Frame::PathResponse(data) => {
                    for it in [Some(&mut self.here), self.home.as_mut()].into_iter().flatten() {
                        it.path.on_response(*data, now, period);
                    }
                }
                _ => {}
            }
        }
        self.settle(ids)?;
        Ok(is_new_network)
    }

    /// The peer has moved to where this packet came from.
    fn follow(&mut self, came: Came<'_>, ids: &mut Ids, now: u64, period: u64) -> Result<bool, TransportError> {
        self.here.id = ids.current();
        let is_there = |it: &mut Place| it.address == came.from;
        let known = self.home.take_if(is_there).or_else(|| self.probed.take_if(is_there));
        let mut next = match known {
            Some(it) => it,
            None => match self.id_for(came.via, ids) {
                Some(id) => Place::arrived(came, id),
                // The next packet asks again, and may bring an ID.
                None => return Ok(false),
            },
        };
        if next.has_id(ids) {
            ids.switch_to(next.id);
        }
        next.via = came.via;
        if next.path.is_validated() {
            // It was home. What it may have answered meanwhile doesn't matter.
            next.path.stop();
        } else {
            next.path.start(now, period);
        }
        let mut last = std::mem::replace(&mut self.here, next);
        let is_new_network = last.address.ip() != self.here.address.ip();
        let probed = self.probed.take();
        // Somebody else may have sent the packet on from there, faster than the peer's own
        // way. Asked at its last address, the peer answers and is followed back.
        let given_up = if last.is_proven() {
            last.path.start(now, period);
            self.home.replace(last)
        } else {
            Some(last)
        };
        for it in [probed, given_up].into_iter().flatten() {
            self.leave(it, ids)?;
        }
        Ok(is_new_network)
    }

    /// The peer's ID for another address. A peer whose own ID is the same as before
    /// doesn't know that its address changed, or can't have another (section 9.5).
    /// Otherwise nobody may see that both are the same peer.
    fn id_for(&self, via: u64, ids: &mut Ids) -> Option<u64> {
        let is_same = via == self.here.via || ids.destination().is_empty();
        if is_same { Some(ids.current()) } else { ids.take_unused() }
    }

    /// The place that this packet came from, to answer it there. `None` if there is no ID
    /// for it: then the peer asks again.
    fn place_of(&mut self, came: Came<'_>, ids: &mut Ids) -> Result<Option<&mut Place>, TransportError> {
        if self.find(came.from).is_none() {
            let Some(id) = self.id_for(came.via, ids) else {
                return Ok(None);
            };
            if let Some(last) = self.probed.replace(Place::arrived(came, id)) {
                self.leave(last, ids)?;
            }
        }
        Ok(self.find(came.from))
    }

    /// Nothing goes there any more, so the peer may have its ID back.
    fn leave(&mut self, last: Place, ids: &mut Ids) -> Result<(), TransportError> {
        if [&self.home, &self.probed].into_iter().flatten().all(|it| it.id != last.id) {
            // (The one in use isn't retired.)
            ids.retire(last.id)?;
        }
        Ok(())
    }

    /// Once the peer has shown where it is, the place before is only kept for as long as
    /// it is asked too.
    fn settle(&mut self, ids: &mut Ids) -> Result<(), TransportError> {
        if self.here.is_proven() {
            self.shown = self.here.address;
            if let Some(last) = self.home.take_if(|it| !it.path.is_checking()) {
                self.leave(last, ids)?;
            }
        }
        Ok(())
    }

    /// When to call `on_timeout` and `next_probe`.
    pub fn timer(&self) -> Option<u64> {
        [Some(&self.here), self.home.as_ref()].into_iter().flatten().filter_map(Place::timer).min()
    }

    /// Ends the checks that took too long. Returns what `on_packet` does.
    pub fn on_timeout(&mut self, ids: &mut Ids, now: u64) -> Result<bool, TransportError> {
        if let Some(it) = &mut self.home {
            it.path.on_timeout(now);
        }
        let mut is_new_network = false;
        if self.here.path.on_timeout(now)
            && let Some(mut home) = self.home.take()
        {
            // (Its own check began earlier or at the same time, so it is over too.)
            self.here.id = ids.current();
            if home.has_id(ids) {
                ids.switch_to(home.id);
            }
            let last = std::mem::replace(&mut self.here, home);
            is_new_network = last.address.ip() != self.here.address.ip();
            self.leave(last, ids)?;
        }
        self.settle(ids)?;
        Ok(is_new_network)
    }

    /// The next packet with a challenge, or with an answer to an address that isn't in
    /// use. An answer to the one in use goes with other frames (`Path::next_response`).
    pub fn next_probe(&mut self, ids: &mut Ids, now: u64) -> Option<Probe> {
        self.here.id = ids.current();
        let others = [self.home.as_mut(), self.probed.as_mut()].into_iter().flatten().map(|it| (it, false));
        for (place, is_here) in std::iter::once((&mut self.here, true)).chain(others) {
            if !place.has_room() {
                continue;
            }
            let room = place.path.room();
            // Section 8.2.1: a full one, but not more than may go there.
            let size = if room >= FULL_DATAGRAM as u64 { FULL_DATAGRAM } else { 0 };
            let answer = if is_here { None } else { place.path.next_response(usize::MAX) };
            let mut frames = Vec::from_iter(answer);
            if place.path.is_challenge_due(now) {
                self.asked += 1;
                let mut data = [0; 8];
                data.copy_from_slice(&hmac_sha256(&self.secret, &self.asked.to_be_bytes())[..8]);
                frames.extend(place.path.challenge(data, size, now));
            }
            // Without an ID it counts as lost.
            if !frames.is_empty() && place.has_id(ids) {
                let id = ids.id(place.id)?.to_vec();
                return Some(Probe { to: place.address, id, room, size, frames });
            }
        }
        None
    }
}

impl Place {
    fn arrived(came: Came<'_>, id: u64) -> Place {
        let mut path = Path::new(false);
        path.on_datagram(came.size);
        Place { address: came.from, path, id, via: came.via }
    }
}
