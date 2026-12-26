//! A client that comes from another address: each rule of RFC 9000 section 9, with a
//! client and a server that talk through the test.

use super::Numbers;
use super::connection::{CLIENT_ID, SERVER_ID, arrival, client_tls, encoded, home, random, server_tls, start};
use crate::quic::Side;
use crate::quic::connection::Connection;
use crate::quic::frame::{Direction, Frame};
use crate::quic::ids::Ids;
use crate::quic::lifetime::{Cause, Phase};
use crate::quic::params::Params;
use crate::quic::places::{Came, Places};
use crate::quic::receive::Read;
use crate::quic::recovery::{INITIAL_RTT, Space};
use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;

const MS: u64 = 1000;
/// The time between two sides.
const WAY: u64 = 20 * MS;

/// Another network.
fn away() -> SocketAddr {
    "198.51.100.7:4000".parse().unwrap()
}

fn further() -> SocketAddr {
    "[2001:db8::7]:4000".parse().unwrap()
}

/// The same network, after its NAT forgot the port.
fn rebound() -> SocketAddr {
    "192.0.2.1:5000".parse().unwrap()
}

/// A datagram of the server.
#[derive(Clone, Debug)]
struct Seen {
    to: SocketAddr,
    id: Vec<u8>,
    len: usize,
    frames: Vec<Frame>,
    bytes: Vec<u8>,
}

impl Seen {
    fn asks(&self) -> bool {
        self.frames.iter().any(|it| matches!(it, Frame::PathChallenge(_)))
    }

    fn answers(&self) -> bool {
        self.frames.iter().any(|it| matches!(it, Frame::PathResponse(_)))
    }

    fn has_data(&self) -> bool {
        self.frames.iter().any(|it| matches!(it, Frame::Stream { .. }))
    }
}

/// A client with a server, and where the client is.
struct Pair {
    client: Connection,
    server: Connection,
    now: u64,
    at: SocketAddr,
    stream: u64,
    /// How many IDs each side has given the other, besides the first.
    issued: u8,
    /// Says which datagrams get lost, one in eight.
    luck: Option<Numbers>,
}

impl Pair {
    /// Connected, with a stream that is open, IDs to spare and nothing left to say.
    fn new() -> Pair {
        Pair::with_ids(4)
    }

    /// The client takes this many IDs at a time, and gives as many.
    fn with_ids(limit: u64) -> Pair {
        Pair::start(CLIENT_ID, limit)
    }

    fn start(client_id: &[u8], limit: u64) -> Pair {
        let (mut ours, mut theirs) = (start(client_id), start(SERVER_ID));
        for it in [&mut ours, &mut theirs] {
            it.config.params.active_connection_id_limit = limit;
            it.config.params.initial_max_stream_data_bidi_remote = 1 << 20;
            it.config.params.initial_max_stream_data_bidi_local = 1 << 20;
            it.config.params.initial_max_data = 1 << 20;
            it.config.send_buffer = 1 << 20;
        }
        let client = Connection::client(ours, Vec::new(), client_tls(b"h3"), random(1)).unwrap();
        let server = Connection::server(theirs, arrival(client_id), server_tls(), random(2)).unwrap();
        let mut it = Pair { client, server, now: 0, at: home(), stream: 0, issued: 0, luck: None };
        it.settle();
        assert!(it.server.is_confirmed() && it.client.is_confirmed());
        it.give_ids();
        it.stream = it.client.streams().open(Direction::Bidirectional).unwrap();
        it.say(b"hello");
        it.settle();
        it.server.streams().write(it.stream, b"welcome").unwrap();
        it.settle();
        it
    }

    fn give_ids(&mut self) {
        for side in [&mut self.client, &mut self.server] {
            let len = if side.side() == Side::Client { CLIENT_ID.len() } else { SERVER_ID.len() };
            while side.needed_ids() > 0 {
                self.issued += 1;
                assert!(side.issue_id(&vec![self.issued; len], [self.issued; 16]));
            }
        }
    }

    fn say(&mut self, bytes: &[u8]) {
        assert_eq!(self.client.streams().write(self.stream, bytes), Ok(bytes.len()));
    }

    /// What the client sends now.
    fn up(&mut self) -> Vec<Vec<u8>> {
        std::iter::from_fn(|| self.client.send(self.now)).map(|it| it.1).collect()
    }

    fn arrive(&mut self, datagrams: &[Vec<u8>], from: SocketAddr) {
        for it in datagrams {
            self.server.receive(it, from, None, self.now);
        }
    }

    /// The client goes on with another ID of the server. Returns the last one's number.
    fn rename(&mut self) -> u64 {
        self.client.change_id().expect("another ID")
    }

    /// The client says something from where it is.
    fn speak(&mut self) {
        self.say(b"more");
        let sent = self.up();
        self.arrive(&sent, self.at);
    }

    /// A packet of the client with these frames, from this address.
    fn forge(&mut self, frames: &[Frame], from: SocketAddr) {
        let datagram = self.client.forge(Space::Application, &encoded(frames), self.now);
        self.arrive(&[datagram], from);
    }

    /// What the server sends now, before anybody gets it.
    fn down(&mut self) -> Vec<Seen> {
        let sent = std::iter::from_fn(|| self.server.send(self.now)).collect::<Vec<_>>();
        let seen = |(to, bytes): (SocketAddr, Vec<u8>)| {
            let (id, frames) = self.client.peek(&bytes);
            Seen { to, id, len: bytes.len(), frames, bytes }
        };
        sent.into_iter().map(seen).collect()
    }

    /// The client gets what went to its address.
    fn get(&mut self, seen: &[Seen]) {
        for it in seen.iter().filter(|it| it.to == self.at) {
            self.client.receive(&it.bytes, home(), None, self.now);
        }
    }

    fn is_lost(&mut self) -> bool {
        self.luck.as_mut().is_some_and(|it| it.below(8) == 0)
    }

    /// Goes on for this time. Returns what the server sent.
    fn run(&mut self, time: u64) -> Vec<Seen> {
        let (end, mut all) = (self.now + time, Vec::new());
        let mut flying: Vec<(u64, SocketAddr, Vec<u8>)> = Vec::new();
        let mut coming: Vec<(u64, Vec<Seen>)> = Vec::new();
        for _ in 0..100_000 {
            flying.extend(self.up().into_iter().map(|it| (self.now + WAY, self.at, it)));
            if self.client.is_confirmed() && self.server.is_confirmed() {
                let sent = self.down();
                all.extend(sent.clone());
                coming.push((self.now + WAY, sent));
            } else {
                while let Some((to, bytes)) = self.server.send(self.now) {
                    let seen = Seen { to, id: vec![], len: bytes.len(), frames: vec![], bytes };
                    coming.push((self.now + WAY, vec![seen]));
                }
            }
            let timers = [self.client.timer(), self.server.timer()];
            assert!(timers.iter().flatten().all(|it| *it > self.now), "{timers:?} at {}", self.now);
            let next = timers.into_iter().flatten().chain(flying.iter().map(|it| it.0));
            let next = next.chain(coming.iter().filter(|it| !it.1.is_empty()).map(|it| it.0)).min();
            self.now = next.unwrap_or(end).min(end);
            for (_, from, it) in flying.extract_if(.., |it| it.0 <= self.now).collect::<Vec<_>>() {
                if !self.is_lost() {
                    self.arrive(&[it], from);
                }
            }
            for (_, seen) in coming.extract_if(.., |it| it.0 <= self.now).collect::<Vec<_>>() {
                for it in seen {
                    if !self.is_lost() {
                        self.get(&[it]);
                    }
                }
            }
            self.client.on_timeout(self.now);
            self.server.on_timeout(self.now);
            if self.now == end {
                return all;
            }
        }
        panic!("they never stop");
    }

    fn settle(&mut self) -> Vec<Seen> {
        self.run(3000 * MS)
    }
}

fn to(seen: &[Seen], address: SocketAddr) -> Vec<&Seen> {
    seen.iter().filter(|it| it.to == address).collect()
}

/// The sequence numbers that the server gives up.
fn retired(seen: &[Seen]) -> Vec<u64> {
    let number = |it: &Frame| match it {
        Frame::RetireConnectionId { sequence } => Some(*sequence),
        _ => None,
    };
    seen.iter().flat_map(|it| &it.frames).filter_map(number).collect()
}

const ASK: Frame = Frame::PathChallenge([5; 8]);

#[test]
fn a_server_follows_its_client_to_another_network() {
    let mut it = Pair::new();
    it.at = away();
    it.rename();
    it.speak();
    let first = it.down();
    // Sections 9.3 and 9.3.3: both addresses are asked.
    let asked: Vec<SocketAddr> = first.iter().filter(|it| it.asks()).map(|it| it.to).collect();
    assert_eq!(asked, [away(), home()]);
    // Until it has answered, nobody else believes it.
    assert_eq!(it.server.peer_address(), home());
    it.get(&first);
    let answer = it.up();
    it.arrive(&answer, away());
    let later = it.settle();
    assert_eq!(it.server.peer_address(), away());
    // The last address is only asked, never told anything.
    // (More than once: a challenge may be lost.)
    let last = to(&later, home());
    assert!(!last.is_empty() && last.iter().all(|it| it.asks() && !it.has_data()));
    it.server.streams().write(it.stream, &[7; 5000]).unwrap();
    let data = it.settle();
    assert!(data.iter().any(Seen::has_data) && data.iter().all(|it| it.to == away()));
    assert!(it.server.phase() == Phase::Open && it.client.phase() == Phase::Open);
}

#[test]
fn another_network_gets_another_id_and_the_last_one_is_given_back() {
    // Section 9.5: nobody who sees both networks can tell that it is the same client.
    let mut it = Pair::new();
    let last = {
        it.server.streams().write(it.stream, b"x").unwrap();
        it.settle()[0].id.clone()
    };
    it.at = away();
    it.rename();
    it.speak();
    let first = it.down();
    let ids = |address| to(&first, address).iter().map(|it| it.id.clone()).collect::<Vec<_>>();
    assert!(!ids(away()).is_empty() && ids(away()).iter().all(|it| *it != last), "{first:?}");
    assert!(!ids(home()).is_empty() && ids(home()).iter().all(|it| *it == last));
    it.get(&first);
    let later = it.settle();
    assert!(to(&later, away()).iter().all(|it| it.id != last));
    assert_eq!(retired(&later), [0]);
}

#[test]
fn a_client_whose_nat_forgot_its_port_goes_on_as_before() {
    // It doesn't know, so its own ID is the same, and the server's stays too. Section 9.4:
    // so does what is known about the path.
    let mut it = Pair::new();
    let window = it.server.recovery().congestion.window();
    let rtt = *it.server.recovery().rtt();
    assert!(rtt.smoothed < 100 * MS);
    it.at = rebound();
    it.speak();
    assert_eq!(it.server.recovery().congestion.window(), window);
    assert_eq!(*it.server.recovery().rtt(), rtt);
    let seen = it.settle();
    assert!(!to(&seen, rebound()).is_empty() && seen.iter().all(|it| it.id == CLIENT_ID), "{seen:?}");
    assert!(retired(&seen).is_empty());
    assert_eq!(it.server.peer_address(), rebound());
}

#[test]
fn another_network_is_measured_anew() {
    let mut it = Pair::new();
    it.server.streams().write(it.stream, &[7; 100_000]).unwrap();
    it.settle();
    let window = it.server.recovery().congestion.window();
    let new = crate::quic::congestion::Congestion::new(1252).window();
    assert!(window > new);
    it.at = away();
    it.rename();
    it.speak();
    assert_eq!(it.server.recovery().congestion.window(), new);
    assert_eq!(it.server.recovery().rtt().smoothed, INITIAL_RTT);
}

#[test]
fn an_address_that_was_not_shown_gets_three_times_what_came() {
    let mut it = Pair::new();
    it.server.streams().write(it.stream, &[7; 60_000]).unwrap();
    it.rename();
    it.say(b"I am here now");
    let sent = it.up();
    let came: usize = sent.iter().map(Vec::len).sum();
    // It never answers: somebody else may have written down the address.
    it.arrive(&sent, away());
    let mut out = Vec::new();
    for _ in 0..20 {
        out.extend(it.down());
        let Some(timer) = it.server.timer().filter(|at| *at < it.now + 900 * MS) else { break };
        it.now = timer;
        it.server.on_timeout(it.now);
    }
    let there: usize = to(&out, away()).iter().map(|it| it.len).sum();
    assert!(there <= 3 * came && there > came, "{there} for {came}");
    assert!(to(&out, away())[0].asks());
}

#[test]
fn a_small_datagram_shows_the_address_and_then_a_full_one_the_path() {
    // Sections 8.2.1 and 8.2.3.
    let mut it = Pair::new();
    it.at = away();
    it.rename();
    it.speak();
    let first = it.down();
    let there = to(&first, away());
    assert!(there[0].asks() && there[0].len < 1200);
    // The other address needs no such care.
    assert!(to(&first, home()).iter().all(|it| it.len == 1200));
    it.get(&first);
    let answer = it.up();
    it.arrive(&answer, away());
    assert_eq!(it.server.peer_address(), home());
    let second = it.down();
    let full: Vec<&Seen> = to(&second, away()).into_iter().filter(|it| it.asks()).collect();
    assert!(full.len() == 1 && full[0].len == 1200, "{second:?}");
    it.get(&second);
    let answer = it.up();
    it.arrive(&answer, away());
    assert_eq!(it.server.peer_address(), away());
}

#[test]
fn only_the_newest_packet_moves_the_connection() {
    // Section 9.3: one that was late on its old way doesn't take the connection back.
    let mut it = Pair::new();
    it.say(b"late");
    let late = it.up();
    it.at = away();
    it.rename();
    it.say(&[1; 900]);
    let sent = it.up();
    it.arrive(&sent, away());
    it.arrive(&late, home());
    it.down();
    it.server.streams().write(it.stream, b"where are you").unwrap();
    let seen = it.down();
    assert!(seen.iter().any(Seen::has_data) && seen.iter().all(|it| it.to == away()), "{seen:?}");
}

#[test]
fn a_client_that_only_probes_stays_where_it_is() {
    // Sections 8.2.2 and 9.1: the answer goes to where the question came from, once, and
    // everything else to where it went before.
    let mut it = Pair::new();
    // A full datagram is worth a full answer (section 8.2.2), a small one is not. (With an
    // answer in it, that of the client is full.)
    for frames in [vec![ASK], vec![Frame::PathResponse([1; 8]), ASK], vec![ASK, Frame::Padding(1100)]] {
        it.forge(&frames, away());
        it.server.streams().write(it.stream, b"home").unwrap();
        let seen = it.down();
        let there = to(&seen, away());
        assert_eq!(there.len(), 1);
        assert!(there[0].answers() && !there[0].has_data() && !there[0].asks());
        assert_eq!(there[0].len >= 1200, frames != [ASK]);
        assert!(to(&seen, home()).iter().any(|it| it.has_data()));
        assert!(to(&seen, home()).iter().all(|it| !it.answers()));
        assert_eq!(it.server.peer_address(), home());
        it.get(&seen);
    }
    // A new ID may go with it, here one that the server has.
    let len = CLIENT_ID.len();
    let id = Frame::NewConnectionId { sequence: 1, retire_prior_to: 0, id: vec![1; len], reset_token: [1; 16] };
    it.forge(&[id, ASK], away());
    it.server.streams().write(it.stream, b"home").unwrap();
    assert!(it.down().iter().all(|it| it.has_data() == (it.to == home())));
    // Then it moves there.
    it.at = away();
    it.speak();
    assert!(to(&it.down(), away()).iter().any(|it| it.asks()));
}

#[test]
fn a_probe_with_another_id_is_answered_to_another_id() {
    let mut it = Pair::new();
    it.rename();
    it.forge(&[ASK], away());
    let there = it.down().remove(0);
    assert!(there.to == away() && there.answers() && there.id != CLIENT_ID);
    // From a third address the second is forgotten, and its ID is given back.
    it.rename();
    it.forge(&[ASK], further());
    let mut seen = it.down();
    let last = to(&seen, further());
    assert!(last[0].answers() && last[0].id != CLIENT_ID && last[0].id != there.id);
    it.get(&seen);
    seen.extend(it.settle());
    assert_eq!(retired(&seen), [1]);
    it.server.streams().write(it.stream, b"x").unwrap();
    assert!(it.down().iter().all(|it| it.to == home() && it.id == CLIENT_ID));
}

#[test]
fn a_challenge_at_the_address_in_use_is_answered_with_more_than_a_probe() {
    // Section 9.3.3.
    let mut it = Pair::new();
    let asks = it.server.forge(Space::Application, &encoded(&[ASK]), it.now);
    it.client.receive(&asks, home(), None, it.now);
    let answer = it.up();
    assert!(answer.len() == 1 && answer[0].len() >= 1200);
    let frames = it.server.peek(&answer[0]).1;
    assert!(frames.iter().any(|it| matches!(it, Frame::PathResponse(_))));
    assert!(!frames.iter().all(Frame::is_probing), "{frames:?}");
}

#[test]
fn an_address_that_does_not_answer_is_given_up() {
    // Section 9.3.2: somebody sent on a copy of a packet, from their own address, and the
    // client has nothing to say.
    let mut it = Pair::new();
    it.rename();
    it.say(b"copied");
    let copy = it.up();
    it.arrive(&copy, away());
    it.server.streams().write(it.stream, &[7; 9000]).unwrap();
    // The client is deaf for that time, so it doesn't show that it is at home either.
    let start = it.now;
    let mut last = Vec::new();
    while it.now < start + 4000 * MS && !to(&last, home()).iter().any(|it| it.has_data()) {
        it.now = it.server.timer().unwrap();
        it.server.on_timeout(it.now);
        last = it.down();
        assert!(it.server.timer().unwrap() > it.now);
    }
    assert!(to(&last, home()).iter().any(|it| it.has_data()), "{last:?}");
    assert_eq!(it.server.peer_address(), home());
    // From now on the client hears again.
    it.get(&last);
    last.extend(it.settle());
    // The ID that was only for the other address goes back.
    assert_eq!(retired(&last), [1]);
    it.server.streams().write(it.stream, b"!").unwrap();
    let seen = it.settle();
    assert!(seen.iter().any(Seen::has_data) && seen.iter().all(|it| it.to == home()));
    let mut got = Vec::new();
    while let Ok(Read::Data(data)) = it.client.streams().read(it.stream, 1 << 20) {
        got.extend(data);
    }
    assert_eq!(got.len(), 9001 + b"welcome".len());
}

#[test]
fn a_client_whose_packet_was_sent_on_is_found_again_at_once() {
    // Section 9.3.3: the challenge at its last address makes it say something from there.
    let mut it = Pair::new();
    it.say(b"copied");
    let copy = it.up();
    it.arrive(&copy, away());
    let start = it.now;
    it.run(100 * MS);
    assert!(it.now == start + 100 * MS);
    it.server.streams().write(it.stream, b"found").unwrap();
    let seen = it.down();
    assert!(seen.iter().any(Seen::has_data) && seen.iter().all(|it| it.to == home()), "{seen:?}");
    // Nothing asks the other address any more.
    it.get(&seen);
    assert!(to(&it.settle(), away()).is_empty());
    assert_eq!(it.server.peer_address(), home());
}

#[test]
fn a_client_that_has_no_id_left_is_followed_once_it_gives_one() {
    // Section 9.5: with none that is new, the server stays.
    let mut it = Pair::with_ids(2);
    let last = it.rename();
    it.client.give_up_id(last);
    it.at = away();
    it.speak();
    assert!(!to(&it.settle(), away()).is_empty());
    // The server gives another ID in place of the last, the client doesn't.
    assert!(it.server.issue_id(&[200; SERVER_ID.len()], [200; 16]));
    it.settle();
    it.rename();
    it.forge(&[Frame::Ping], further());
    it.server.streams().write(it.stream, b"stay").unwrap();
    let seen = it.down();
    assert!(seen.iter().any(Seen::has_data) && seen.iter().all(|it| it.to == away()), "{seen:?}");
    // A probe gets no answer either.
    it.forge(&[ASK], further());
    assert!(to(&it.down(), further()).is_empty());
    it.at = further();
    it.give_ids();
    it.speak();
    assert!(to(&it.down(), further()).iter().any(|it| it.asks()));
}

#[test]
fn nobody_moves_before_the_handshake_is_confirmed() {
    let client = Connection::client(start(CLIENT_ID), Vec::new(), client_tls(b"h3"), random(1)).unwrap();
    let server = Connection::server(start(SERVER_ID), arrival(CLIENT_ID), server_tls(), random(2)).unwrap();
    let mut it = Pair { client, server, now: 0, at: home(), stream: 0, issued: 0, luck: None };
    let hello = it.up();
    it.arrive(&hello, away());
    assert!(it.server.send(0).is_none());
    it.arrive(&hello, home());
    while let Some((to, bytes)) = it.server.send(0) {
        assert_eq!(to, home());
        // Nor does a server.
        it.client.receive(&bytes, away(), None, 0);
        assert!(!it.client.is_complete());
        it.client.receive(&bytes, home(), None, 0);
    }
    let finish = it.up();
    it.arrive(&finish, away());
    assert!(!it.server.is_complete());
    it.arrive(&finish, home());
    assert!(it.server.is_confirmed());
    // A server never moves.
    let mut it = Pair::new();
    it.server.streams().write(it.stream, b"x").unwrap();
    let sent = it.down();
    it.client.receive(&sent[0].bytes, away(), None, it.now);
    assert!(it.up().is_empty() && it.client.peer_address() == home());
    it.client.receive(&sent[0].bytes, home(), None, it.now);
    assert!(it.client.streams().next_readable().is_some());
}

#[test]
fn a_client_without_ids_can_move_too() {
    // As a browser does: it has none to give, so the server has nothing to change.
    let mut it = Pair::start(b"", 4);
    it.at = away();
    it.rename();
    it.speak();
    let first = it.down();
    assert!(to(&first, away())[0].asks());
    it.get(&first);
    it.settle();
    assert_eq!(it.server.peer_address(), away());
}

#[test]
fn an_id_goes_back_once_no_address_uses_it() {
    let mut it = Pair::new();
    // Asked with the ID in use, the server answers with its own.
    it.forge(&[ASK], further());
    assert_eq!(it.down()[0].id, CLIENT_ID);
    // Then the client moves. Its last address still needs that ID.
    it.at = away();
    it.rename();
    it.speak();
    let first = it.down();
    assert!(retired(&first).is_empty() && to(&first, home())[0].id == CLIENT_ID);
    it.get(&first);
    assert_eq!(retired(&it.run(6000 * MS)), [0]);
    // One for an address that never answers goes back too.
    it.rename();
    it.forge(&[Frame::Ping], further());
    let seen = it.settle();
    assert_eq!((retired(&seen), it.server.peer_address()), (vec![2], away()));
}

#[test]
fn an_id_that_the_client_took_back_is_replaced() {
    let mut it = Pair::new();
    let len = CLIENT_ID.len();
    it.rename();
    it.forge(&[ASK], away());
    assert_eq!(it.down()[0].id, vec![1; len]);
    // (The third ID again, which says now that the first two are over.)
    let id = |n: u8| vec![n; len];
    let over = Frame::NewConnectionId { sequence: 3, retire_prior_to: 2, id: id(3), reset_token: [3; 16] };
    it.forge(&[over.clone(), ASK], away());
    let seen = it.down();
    let there = to(&seen, away());
    assert!(there[0].answers() && [id(2), id(3)].contains(&there[0].id), "{seen:?}");
    let here = to(&seen, home());
    assert!([id(2), id(3)].contains(&here[0].id) && here[0].id != there[0].id);
    assert_eq!(retired(&seen), [0, 1]);
    // Also when the same packet says that it moved: then each address needs one of the two.
    let mut it = Pair::new();
    it.rename();
    it.forge(&[over, Frame::Ping], away());
    let seen = it.down();
    let ids: BTreeSet<_> = seen.iter().filter(|it| it.asks()).map(|it| (it.to, it.id[0])).collect();
    assert_eq!(ids, [(home(), 2), (away(), 3)].into());
}

#[test]
fn packets_go_back_only_to_an_address_that_takes_full_ones() {
    let mut it = Pair::new();
    it.at = away();
    it.rename();
    it.speak();
    let first = it.down();
    it.get(&first);
    // It has answered a small datagram, but not a full one, when it goes on.
    let answer = it.up();
    it.arrive(&answer, away());
    it.rename();
    it.forge(&[Frame::Ping], further());
    it.down();
    let mut seen = Vec::new();
    while !to(&seen, home()).iter().any(|it| it.has_data()) {
        assert!(it.now < 20_000 * MS && to(&seen, away()).is_empty());
        it.server.streams().write(it.stream, b"x").unwrap();
        it.now = it.server.timer().unwrap();
        it.server.on_timeout(it.now);
        seen = it.down();
        assert!(it.server.timer().unwrap() > it.now);
    }
}

#[test]
fn an_address_that_answered_is_asked_no_more() {
    let mut it = Pair::new();
    it.at = away();
    it.rename();
    it.speak();
    let first = it.down();
    let ask = to(&first, home())[0].frames.iter().find_map(|it| match it {
        Frame::PathChallenge(data) => Some(*data),
        _ => None,
    });
    // A client that is on both networks answers from each.
    it.forge(&[Frame::PathResponse(ask.unwrap())], home());
    it.get(&first);
    let later = it.settle();
    assert!(to(&later, home()).is_empty());
    assert_eq!(it.server.peer_address(), away());
}

#[test]
fn an_answer_to_a_new_address_keeps_to_its_limit() {
    let mut it = Pair::new();
    it.rename();
    let datagram = it.client.forge(Space::Application, &encoded(&[Frame::Ping, ASK, Frame::Padding(200)]), it.now);
    it.arrive(std::slice::from_ref(&datagram), away());
    let seen = it.down();
    let there = to(&seen, away());
    assert!(there.iter().any(|it| it.answers()) && there.iter().any(|it| it.asks()));
    assert!(there.iter().map(|it| it.len).sum::<usize>() <= 3 * datagram.len());
}

/// The first challenges of a server with this secret, to a client that moved.
fn challenges(secret: [u8; 32]) -> Vec<[u8; 8]> {
    let params = Params { active_connection_id_limit: 4, ..Params::default() };
    let mut ids = Ids::new(&params, SERVER_ID, CLIENT_ID);
    ids.on_params(&params).unwrap();
    let mut places = Places::new(home(), true, secret);
    let frames = [Frame::Ping];
    let came = Came { from: rebound(), size: 1200, number: 1, via: 0, frames: &frames };
    assert_eq!(places.on_packet(came, &mut ids, 0, 1000 * MS), Ok(false));
    let mut all = Vec::new();
    for now in [0, 500 * MS, 1000 * MS, 2000 * MS] {
        while let Some(it) = places.next_probe(&mut ids, now) {
            assert!(it.id == CLIENT_ID && all.len() < 20);
            places.on_sent(it.to, it.size as u64);
            all.extend(it.frames.iter().map(|it| match it {
                Frame::PathChallenge(data) => *data,
                other => panic!("{other:?}"),
            }));
        }
    }
    all
}

#[test]
fn nobody_can_guess_a_challenge() {
    // Section 8.2.1. Each is another one, and only who knows the secret can tell which.
    let all = challenges([1; 32]);
    assert!(all.len() >= 4);
    assert_eq!(all, challenges([1; 32]));
    let mut other = [1; 32];
    other[31] = 2;
    let both: BTreeSet<[u8; 8]> = all.iter().copied().chain(challenges(other)).collect();
    assert_eq!(both.len(), 2 * all.len());
}

#[test]
fn a_connection_that_ends_stays_where_it_is() {
    let mut it = Pair::new();
    it.server.close(7, "", it.now);
    assert!(it.down().iter().all(|it| it.to == home()));
    it.now += 1000 * MS;
    for _ in 0..5 {
        it.forge(&[Frame::Ping], away());
        assert!(it.down().is_empty());
    }
    it.forge(&[Frame::CloseApplication { code: 1, reason: Vec::new() }], away());
    assert!(it.server.phase() != Phase::Draining);
}

#[test]
fn a_reset_counts_only_from_a_known_address() {
    // Section 10.3.1: the addresses that the ID was used for.
    let mut it = Pair::new();
    let reset = [&[0x41; 40][..], &[1; 16]].concat();
    it.server.receive(&reset, away(), None, it.now);
    assert_eq!(it.server.phase(), Phase::Open);
    // (It has to be the token of an ID that is in use.)
    it.at = away();
    it.rename();
    it.speak();
    it.server.receive(&reset, further(), None, it.now);
    assert_eq!(it.server.phase(), Phase::Open);
    it.server.receive(&reset, away(), None, it.now);
    assert!(matches!(it.server.cause(), Some(Cause::Reset)), "{:?}", it.server.cause());
}

#[test]
fn a_client_that_wanders_loses_nothing() {
    let places = [home(), away(), further(), rebound()];
    for seed in 1..=60 {
        let mut numbers = Numbers(seed * 104_729);
        let mut it = Pair::new();
        it.luck = (seed % 2 == 0).then(|| Numbers(seed * 7919));
        let mut wanted: BTreeMap<bool, Vec<u8>> = BTreeMap::new();
        let mut got: BTreeMap<bool, Vec<u8>> = BTreeMap::new();
        for _ in 0..12 {
            for is_up in [true, false] {
                let len = numbers.below(8000);
                let bytes = numbers.bytes(len);
                let side = if is_up { &mut it.client } else { &mut it.server };
                assert_eq!(side.streams().write(it.stream, &bytes), Ok(len));
                wanted.entry(is_up).or_default().extend(bytes);
            }
            // Most of the time with another ID, as a client does that knows of its move.
            it.at = places[numbers.below(4)];
            it.give_ids();
            if numbers.below(3) > 0 {
                if let Some(last) = it.client.change_id() {
                    it.client.give_up_id(last);
                }
            }
            let time = numbers.below(400) as u64 * MS;
            it.run(time);
            for is_up in [true, false] {
                let side = if is_up { &mut it.server } else { &mut it.client };
                while let Ok(Read::Data(data)) = side.streams().read(it.stream, 1 << 20) {
                    got.entry(is_up).or_default().extend(data);
                }
            }
        }
        it.luck = None;
        // Only an address that something came from is known.
        it.speak();
        it.run(10_000 * MS);
        wanted.get_mut(&true).unwrap().extend(b"more");
        for is_up in [true, false] {
            let side = if is_up { &mut it.server } else { &mut it.client };
            while let Ok(Read::Data(data)) = side.streams().read(it.stream, 1 << 20) {
                got.entry(is_up).or_default().extend(data);
            }
        }
        assert_eq!((it.client.cause(), it.server.cause()), (None, None), "seed {seed}");
        assert!(got[&true].ends_with(&wanted[&true]) && got[&false].ends_with(&wanted[&false]), "seed {seed}");
        assert_eq!(it.server.peer_address(), it.at, "seed {seed}");
    }
}
