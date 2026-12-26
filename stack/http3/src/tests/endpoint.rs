//! Which connection a datagram belongs to: clients that talk to a server through its
//! endpoint, and datagrams that no connection wants.

use super::connection::{all, client_tls, config, first_packet, give, home, random, server_tls};
use super::{Numbers, unhex};
use crate::quic::connection::{Connection, Start};
use crate::quic::endpoint::{Endpoint, ID_LEN, Limits, Route};
use crate::quic::error::ErrorCode;
use crate::quic::frame::{Direction, Frame};
use crate::quic::header::{self, Packet};
use crate::quic::lifetime::Cause;
use crate::quic::path::FULL_DATAGRAM;
use crate::quic::{VERSION, ids, token};
use std::collections::BTreeMap;
use std::net::SocketAddr;
use tls::connection::{Random, RandomError};

const MANY: Limits = Limits { connections: 100, strangers: 100 };

/// A server with its connections, but no socket.
struct Host {
    endpoint: Endpoint,
    connections: BTreeMap<u64, Connection>,
    random: Box<dyn Random>,
}

impl Host {
    fn new(limits: Limits) -> Host {
        Host { endpoint: Endpoint::new(limits, [1; 32], [2; 32]), connections: BTreeMap::new(), random: random(77) }
    }

    fn route(&mut self, datagram: &[u8], from: SocketAddr) -> Route {
        self.endpoint.route(datagram, from, 0, &mut *self.random)
    }

    /// Takes a datagram and gives what goes back.
    fn take(&mut self, datagram: &[u8], from: SocketAddr) -> Vec<Vec<u8>> {
        let connection = match self.route(datagram, from) {
            Route::To(it) => it,
            Route::New(it) => {
                let mut config = config();
                config.params.stateless_reset_token = Some(it.reset_token);
                let start = Start { config, source: it.id, original: it.original, peer: from, now: 0 };
                let new = Connection::server(start, it.arrival, server_tls(), random(it.connection + 9)).unwrap();
                self.connections.insert(it.connection, new);
                it.connection
            }
            Route::Answer(bytes) => return vec![bytes],
            Route::Drop => return Vec::new(),
        };
        let it = self.connections.get_mut(&connection).unwrap();
        it.receive(datagram, from, None, 0);
        while it.needed_ids() > 0 {
            let (id, token) = self.endpoint.new_id(connection, &mut *self.random).unwrap();
            assert!(it.issue_id(&id, token));
        }
        while let Some(id) = it.next_retired_id() {
            self.endpoint.retire(connection, &id);
        }
        all(it, 0)
    }

    /// Everything goes both ways until nothing is left.
    fn talk(&mut self, client: &mut Connection, from: SocketAddr) {
        for _ in 0..50 {
            let sent = all(client, 0);
            if sent.is_empty() {
                return;
            }
            let answers: Vec<Vec<u8>> = sent.iter().flat_map(|it| self.take(it, from)).collect();
            give(client, &answers, 0);
        }
        panic!("they never stop");
    }
}

fn away() -> SocketAddr {
    "192.0.2.2:4000".parse().unwrap()
}

/// A client that made up `first` for the server's ID.
fn client(first: &[u8], token: Vec<u8>) -> Connection {
    let start = Start { config: config(), source: b"client".to_vec(), original: first.to_vec(), peer: home(), now: 0 };
    Connection::client(start, token, client_tls(b"h3"), random(5)).unwrap()
}

/// The first datagram of such a client.
fn hello(first: &[u8]) -> Vec<u8> {
    all(&mut client(first, Vec::new()), 0).swap_remove(0)
}

/// The code that the server closed with.
fn told(it: &Connection) -> ErrorCode {
    match it.cause() {
        Some(Cause::Theirs(Frame::Close { code, .. })) => *code,
        other => panic!("{other:?}"),
    }
}

fn is_dropped(it: Route) -> bool {
    matches!(it, Route::Drop)
}

/// The Retry packet that has to be the answer.
fn retried(it: Route) -> Vec<u8> {
    let Route::Answer(bytes) = it else { panic!("{it:?}") };
    assert!(matches!(header::read(&bytes, 0), Ok((Packet::Retry { .. }, _))));
    bytes
}

#[test]
fn a_connection_gets_the_datagrams_to_each_of_its_ids() {
    let mut host = Host::new(MANY);
    let mut c = client(b"original", Vec::new());
    let first = all(&mut c, 0);
    let answers: Vec<Vec<u8>> = first.iter().flat_map(|it| host.take(it, home())).collect();
    assert_eq!((host.endpoint.len(), host.endpoint.is_empty()), (1, false));
    // The client sends its first datagram again, before it knows the server's ID.
    assert!(matches!(host.route(&first[0], home()), Route::To(0)));
    give(&mut c, &answers, 0);
    host.talk(&mut c, home());
    assert!(c.is_complete() && host.connections[&0].is_complete());
    // It has another ID by now, and each reaches the connection.
    let (id, _) = host.endpoint.new_id(0, &mut *host.random).unwrap();
    assert_eq!(id.len(), ID_LEN);
    let packet = [&[0x40][..], &id, &[0; 40]].concat();
    assert!(matches!(host.route(&packet, home()), Route::To(0)));
    // Only its own connection can give an ID up.
    host.endpoint.retire(1, &id);
    assert!(matches!(host.route(&packet, home()), Route::To(0)));
    host.endpoint.retire(0, &id);
    assert!(matches!(host.route(&packet, home()), Route::Answer(_)));
    // A connection that is over is known by none of them.
    let (id, _) = host.endpoint.new_id(0, &mut *host.random).unwrap();
    let packet = [&[0x40][..], &id, &[0; 40]].concat();
    host.endpoint.forget(0);
    host.endpoint.forget(0);
    assert!(host.endpoint.is_empty());
    assert!(matches!(host.route(&packet, home()), Route::Answer(_)));
    assert!(matches!(host.route(&first[0], home()), Route::New(it) if it.connection == 1));
    assert!(host.endpoint.new_id(0, &mut *host.random).is_none());
}

#[test]
fn two_clients_may_make_up_the_same_id() {
    let mut host = Host::new(MANY);
    let hello = hello(b"original");
    for (from, connection) in [(home(), 0), (away(), 1)] {
        assert!(matches!(host.route(&hello, from), Route::New(it) if it.connection == connection));
        assert!(matches!(host.route(&hello, from), Route::To(it) if it == connection));
    }
    host.endpoint.forget(0);
    assert!(matches!(host.route(&hello, away()), Route::To(1)));
}

#[test]
fn a_connection_is_found_from_every_address() {
    let mut host = Host::new(MANY);
    let mut c = client(b"original", Vec::new());
    host.talk(&mut c, home());
    let stream = c.streams().open(Direction::Bidirectional).unwrap();
    c.streams().write(stream, b"a").unwrap();
    let datagram = all(&mut c, 0).swap_remove(0);
    // Whether its client has moved is for the connection to say.
    for from in [home(), away()] {
        assert!(matches!(host.route(&datagram, from), Route::To(0)));
    }
}

#[test]
fn a_client_that_moved_gets_a_token_for_where_it_is() {
    let mut host = Host::new(MANY);
    host.talk(&mut client(b"original", Vec::new()), home());
    let token = host.endpoint.settle(0, away(), 0, &mut *host.random).unwrap();
    for (first, from) in [(b"original", home()), (b"another1", away())] {
        host.endpoint.forget(0);
        let hello = all(&mut client(first, token.clone()), 0).swap_remove(0);
        let Route::New(it) = host.route(&hello, from) else { panic!("{from}") };
        assert_eq!(it.arrival.is_validated, from == away());
    }
}

#[test]
fn a_client_starts_only_with_a_full_datagram_that_opens() {
    let mut host = Host::new(MANY);
    let good = hello(b"original");
    assert_eq!(good.len(), FULL_DATAGRAM.max(good.len()));
    let len = header::read(&good, 0).unwrap().1;
    // The packet is whole, but the datagram isn't full.
    let short = &hello_of(1199)[..];
    assert_eq!(short.len(), 1199);
    assert!(is_dropped(host.route(short, home())));
    let mut forged = good.clone();
    forged[len - 1] ^= 1;
    assert!(is_dropped(host.route(&forged, home())));
    // Bytes after the packet, which nobody reads yet, don't matter.
    let padded = [&good[..], &[0; 10]].concat();
    assert!(host.endpoint.is_empty());
    assert!(matches!(host.route(&padded, home()), Route::New(_)));
    // An ID that could be guessed.
    assert!(is_dropped(host.route(&hello_to(b"origina", 1200), home())));
    assert!(matches!(host.route(&hello_to(b"originaa", 1200), home()), Route::New(_)));
    assert_eq!(host.endpoint.len(), 2);
}

/// An Initial packet that opens, in a datagram of this length.
fn hello_of(len: usize) -> Vec<u8> {
    hello_to(b"original", len)
}

fn hello_to(first: &[u8], len: usize) -> Vec<u8> {
    let header = header::Header::Initial { dcid: first.to_vec(), scid: b"client".to_vec(), token: Vec::new() };
    let (keys, _) = crate::quic::protect::initial_keys(first);
    let short = keys.seal(&header, 0, 1, &[1; 100]).unwrap();
    // One byte of a PING frame each.
    let bytes = keys.seal(&header, 0, 1, &vec![1; 100 + len - short.len()]).unwrap();
    // The length field is a byte longer in the long one.
    let extra = bytes.len() - len;
    if extra == 0 { bytes } else { keys.seal(&header, 0, 1, &vec![1; 100 + len - short.len() - extra]).unwrap() }
}

#[test]
fn another_version_is_answered_with_ours() {
    let mut host = Host::new(MANY);
    let mut packet = unhex("c0 0a0a0a0a 03 010203 02 0405");
    packet.resize(FULL_DATAGRAM, 0);
    let Route::Answer(answer) = host.route(&packet, home()) else { panic!("no answer") };
    let expected = Packet::VersionNegotiation { dcid: vec![4, 5], scid: vec![1, 2, 3], versions: vec![VERSION] };
    assert_eq!(header::read(&answer, 0), Ok((expected, answer.len())));
    // Not to a small datagram, and never to such an answer (section 6.1).
    assert!(is_dropped(host.route(&packet[..FULL_DATAGRAM - 1], home())));
    let mut answer = answer;
    answer.resize(FULL_DATAGRAM, 0);
    assert!(is_dropped(host.route(&answer, home())));
}

#[test]
fn a_busy_server_wants_a_token_first() {
    let mut host = Host::new(Limits { connections: 100, strangers: 1 });
    // One stranger is let in, and the next has to show its address.
    assert!(matches!(host.route(&hello(b"stranger"), away()), Route::New(_)));
    let mut c = client(b"original", Vec::new());
    let first = all(&mut c, 0);
    let retry = retried(host.route(&first[0], home()));
    assert!(retry.len() < first[0].len());
    assert_eq!(host.endpoint.len(), 1);
    give(&mut c, &[retry], 0);
    let again = all(&mut c, 0);
    let Route::New(it) = host.route(&again[0], home()) else { panic!("it has a token") };
    assert!(it.arrival.is_validated);
    assert_eq!((&it.original[..], it.arrival.retry), (&b"original"[..], Some(first_packet(&again[0]).dcid)));
    // The same token again shows nothing, and there can be no second Retry packet.
    host.endpoint.forget(it.connection);
    assert!(is_dropped(host.route(&again[0], home())));
    // Without the crowd, the connection can start all the same.
    host.endpoint.forget(0);
    assert!(matches!(host.route(&again[0], home()), Route::New(it) if !it.arrival.is_validated));
}

#[test]
fn a_client_that_follows_a_retry_packet_gets_its_connection() {
    let mut host = Host::new(Limits { connections: 100, strangers: 0 });
    let mut c = client(b"original", Vec::new());
    host.talk(&mut c, home());
    assert!(c.is_complete() && c.is_confirmed());
    assert_eq!(host.connections.len(), 1);
    // The token that it gets then spares it the Retry packet the next time.
    let later = host.endpoint.settle(0, home(), 0, &mut *host.random).unwrap();
    let hello = |token| all(&mut client(b"the next", token), 0).swap_remove(0);
    retried(host.route(&hello(later.clone()), away()));
    assert!(matches!(host.route(&hello(later.clone()), home()), Route::New(it) if it.arrival.is_validated));
    host.endpoint.forget(1);
    retried(host.route(&hello(later), home()));
    retried(host.route(&hello(b"unknown".to_vec()), home()));
}

#[test]
fn a_client_counts_as_a_stranger_until_it_is_done() {
    let mut host = Host::new(Limits { connections: 100, strangers: 1 });
    assert!(matches!(host.route(&hello(b"original"), home()), Route::New(_)));
    retried(host.route(&hello(b"the next"), home()));
    host.endpoint.settle(0, home(), 0, &mut *host.random).unwrap();
    assert!(matches!(host.route(&hello(b"the next"), home()), Route::New(_)));
    // It is counted out once.
    host.endpoint.settle(0, home(), 0, &mut *host.random).unwrap();
    host.endpoint.forget(0);
    retried(host.route(&hello(b"original"), home()));
    host.endpoint.forget(1);
    assert!(matches!(host.route(&hello(b"original"), home()), Route::New(_)));
    assert!(host.endpoint.settle(7, home(), 0, &mut *host.random).is_none());
}

#[test]
fn a_bad_retry_token_is_refused() {
    let mut host = Host::new(MANY);
    let mut c = client(b"original", Vec::new());
    let first = all(&mut c, 0);
    // From another server.
    let mut other =
        Host { endpoint: Endpoint::new(Limits { strangers: 0, ..MANY }, [3; 32], [2; 32]), ..Host::new(MANY) };
    let retry = retried(other.route(&first[0], home()));
    give(&mut c, &[retry], 0);
    let again = all(&mut c, 0);
    let Route::Answer(answer) = host.route(&again[0], home()) else { panic!("no answer") };
    c.receive(&answer, home(), None, 0);
    assert_eq!(told(&c), ErrorCode::INVALID_TOKEN);
}

#[test]
fn a_full_server_refuses_the_next_client() {
    let mut host = Host::new(Limits { connections: 1, strangers: 0 });
    let later = token::Tokens::new([1; 32]).for_later(home(), [9; 16], 0).unwrap();
    let hello_with = |first: &[u8]| {
        let mut c = client(first, later.clone());
        (all(&mut c, 0).swap_remove(0), c)
    };
    assert!(matches!(host.route(&hello_with(b"original").0, home()), Route::New(_)));
    let (datagram, mut c) = hello_with(b"the next");
    let Route::Answer(answer) = host.route(&datagram, home()) else { panic!("no answer") };
    assert!(answer.len() < datagram.len());
    c.receive(&answer, home(), None, 0);
    assert_eq!(told(&c), ErrorCode::CONNECTION_REFUSED);
    host.endpoint.forget(0);
    assert_eq!(host.endpoint.len(), 0);
}

#[test]
fn a_lost_connection_is_ended_by_a_reset() {
    let mut host = Host::new(MANY);
    let mut c = client(b"original", Vec::new());
    host.talk(&mut c, home());
    let stream = c.streams().open(Direction::Bidirectional).unwrap();
    c.streams().write(stream, &[1; 100]).unwrap();
    let datagram = all(&mut c, 0).swap_remove(0);
    // The server starts again, with the same key.
    let mut host = Host::new(MANY);
    let Route::Answer(reset) = host.route(&datagram, home()) else { panic!("no answer") };
    assert_eq!(reset.len(), ids::MAX_RESET);
    c.receive(&reset, home(), None, 0);
    assert!(matches!(c.cause(), Some(Cause::Reset)), "{:?}", c.cause());
    // Without the key nobody can make one, though the ID is in plain sight.
    let mut c = client(b"original", Vec::new());
    let mut first = Host::new(MANY);
    first.talk(&mut c, home());
    let mut other = Host { endpoint: Endpoint::new(MANY, [1; 32], [3; 32]), ..Host::new(MANY) };
    let Route::Answer(forged) = other.route(&datagram, home()) else { panic!("no answer") };
    c.receive(&forged, home(), None, 0);
    assert!(c.cause().is_none());
    // It is shorter than what it answers, and a small one gets none.
    let Route::Answer(reset) = host.route(&datagram[..38], home()) else { panic!("no answer") };
    assert_eq!(reset.len(), 37);
    // No other packet gets one.
    let handshake = unhex("e0 00000001 08 0102030405060708 00 4028");
    assert!(is_dropped(host.route(&[handshake, vec![0; 1200]].concat(), home())));
}

/// Gives this byte for ever, or fails.
struct Broken(Option<u8>);

impl Random for Broken {
    fn fill(&mut self, out: &mut [u8]) -> Result<(), RandomError> {
        out.fill(self.0.ok_or(RandomError)?);
        Ok(())
    }
}

#[test]
fn nothing_starts_without_random_bytes() {
    let mut host = Host::new(MANY);
    host.random = Box::new(Broken(None));
    let lost = [&[0x40][..], &[0; 60]].concat();
    assert!(is_dropped(host.route(&hello(b"original"), home())));
    assert!(is_dropped(host.route(&lost, home())));
    assert!(host.endpoint.is_empty());
    // An ID that is there already is given to nobody else.
    host.random = Box::new(Broken(Some(3)));
    let Route::New(first) = host.route(&hello(b"original"), home()) else { panic!("it can start") };
    assert_eq!(first.id, [3; ID_LEN]);
    assert!(is_dropped(host.route(&hello(b"the next"), home())));
    assert_eq!(host.endpoint.len(), 1);
    let packet = [&[0x40][..], &[3; ID_LEN], &[0; 40]].concat();
    assert!(matches!(host.route(&packet, home()), Route::To(it) if it == first.connection));
}

#[test]
fn any_bytes_are_routed_or_dropped() {
    let mut numbers = Numbers(11);
    let mut host = Host::new(Limits { connections: 20, strangers: 5 });
    let good = hello(b"original");
    for round in 0..3000 {
        let mut datagram = if round % 2 == 0 { good.clone() } else { numbers.bytes(1200) };
        for _ in 0..numbers.below(4) {
            let at = numbers.below(60);
            datagram[at] = numbers.next() as u8;
        }
        datagram.truncate(numbers.below(3000).max(1));
        if let Route::Answer(answer) = host.route(&datagram, home()) {
            assert!(answer.len() < datagram.len());
        }
        assert!(host.endpoint.len() <= 20);
    }
}
