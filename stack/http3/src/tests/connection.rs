use super::{Numbers, protected};
use crate::quic::connection::{Arrival, Config, Connection, MAX_FORGED, MAX_QUIET, Start, StartError};
use crate::quic::error::ErrorCode;
use crate::quic::frame::{Direction, Frame};
use crate::quic::handshake::MAX_WAITING;
use crate::quic::header::{self, Kind, Packet};
use crate::quic::lifetime::{Cause, Phase};
use crate::quic::params::Params;
use crate::quic::receive::Read;
use crate::quic::recovery::Space;
use crate::quic::token::{self, MAX_TOKEN, Tokens, Verdict};
use crate::quic::{Side, frame, ids, protect};
use crate::rfc9001_vectors::{CLIENT_PACKET, SERVER_PACKET};
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;
use tls::client::{CertError, CertVerifier, ClientConfig, Presented, ServerName};
use tls::connection::{EcdsaP256, Random, RandomError, ServerConfig};
use tls::quic::QuicHandshake;

const LEAF: &[u8] = b"not a certificate, since tls reads none";
pub(super) const CLIENT_ID: &[u8] = b"client";
pub(super) const SERVER_ID: &[u8] = b"server-id";
const ORIGINAL: &[u8] = b"original";
const MS: u64 = 1000;

struct Seeded(Numbers);

impl Random for Seeded {
    fn fill(&mut self, out: &mut [u8]) -> Result<(), RandomError> {
        out.copy_from_slice(&self.0.bytes(out.len()));
        Ok(())
    }
}

struct Pinned(crypto::p256::VerifyingKey);

impl CertVerifier for Pinned {
    fn schemes(&self) -> &[u16] {
        &[0x0403]
    }

    fn verify(&self, it: &Presented<'_>) -> Result<(), CertError> {
        let signature = crypto::p256::Signature::from_der(it.signature).map_err(|_| CertError::BadSignature)?;
        if it.chain != [LEAF] {
            return Err(CertError::UnknownIssuer);
        }
        self.0.verify(it.signed, &signature).map_err(|_| CertError::BadSignature)
    }
}

fn key() -> crypto::p256::SigningKey {
    crypto::p256::SigningKey::from_bytes(&[7; 32]).unwrap()
}

pub(super) fn client_tls(alpn: &[u8]) -> Arc<ClientConfig> {
    let verifier = Box::new(Pinned(key().verifying_key()));
    let mut config = ClientConfig::new(ServerName::parse("example.test").unwrap(), verifier);
    config.alpn = vec![alpn.to_vec()];
    Arc::new(config)
}

pub(super) fn server_tls() -> Arc<ServerConfig> {
    let signer = Box::new(EcdsaP256(key()));
    let mut config = ServerConfig::new(vec![LEAF.to_vec()], signer);
    config.alpn = vec![b"h3".to_vec()];
    Arc::new(config)
}

pub(super) fn random(seed: u64) -> Box<dyn Random> {
    Box::new(Seeded(Numbers(seed)))
}

pub(super) fn config() -> Config {
    let params = Params {
        max_idle_timeout: 30_000,
        initial_max_data: 1 << 16,
        initial_max_stream_data_bidi_local: 1 << 14,
        initial_max_stream_data_bidi_remote: 1 << 14,
        initial_max_stream_data_uni: 1 << 14,
        initial_max_streams_bidi: 8,
        initial_max_streams_uni: 3,
        ..Params::default()
    };
    Config { params, max_datagram: 1252, send_buffer: 1 << 14, update_after: u64::MAX }
}

/// The one address of the other side, where a test has no more.
pub(super) fn home() -> SocketAddr {
    "192.0.2.1:4000".parse().unwrap()
}

pub(super) fn start(source: &[u8]) -> Start {
    Start { config: config(), source: source.to_vec(), original: ORIGINAL.to_vec(), peer: home(), now: 0 }
}

/// A client without a token.
pub(super) fn arrival(id: &[u8]) -> Arrival {
    Arrival { id: id.to_vec(), retry: None, is_validated: false }
}

fn client() -> Connection {
    Connection::client(start(CLIENT_ID), Vec::new(), client_tls(b"h3"), random(1)).unwrap()
}

fn server() -> Connection {
    Connection::server(start(SERVER_ID), arrival(CLIENT_ID), server_tls(), random(2)).unwrap()
}

pub(super) fn first_packet(datagram: &[u8]) -> header::Protected {
    match header::split(datagram, SERVER_ID.len()).swap_remove(0).0 {
        Packet::Protected(it) => it,
        other => panic!("{other:?}"),
    }
}

const RETRY_ID: &[u8] = b"after-retry";

/// The Retry packet to the client that sent this datagram.
fn retry_to(datagram: &[u8], token: &[u8]) -> Vec<u8> {
    token::retry(&first_packet(datagram), RETRY_ID, token).unwrap()
}

/// The client follows a Retry packet, and the server starts from the token in the answer.
fn through_retry(mut c: Connection, seed: u64) -> (Connection, Connection) {
    let from = home();
    let mut tokens = Tokens::new([7; 32]);
    let token = tokens.for_retry(from, ORIGINAL, RETRY_ID, [1; 16], 0).unwrap();
    let hello = all(&mut c, 0);
    c.receive(&retry_to(&hello[0], &token), home(), None, 0);
    let again = all(&mut c, 0);
    let packet = first_packet(&again[0]);
    let Verdict::Retried { original, is_validated } = tokens.check(&packet.token, from, &packet.dcid, 0) else {
        panic!("a good token");
    };
    let arrival = Arrival { id: packet.scid, retry: Some(packet.dcid), is_validated };
    let start = Start { original, ..start(SERVER_ID) };
    let mut s = Connection::server(start, arrival, server_tls(), random(seed + 100)).unwrap();
    give(&mut s, &again, 0);
    (c, s)
}

pub(super) fn all(from: &mut Connection, now: u64) -> Vec<Vec<u8>> {
    std::iter::from_fn(|| from.send(now)).map(|it| it.1).collect()
}

pub(super) fn give(to: &mut Connection, datagrams: &[Vec<u8>], now: u64) {
    for it in datagrams {
        to.receive(it, home(), None, now);
    }
}

/// Everything goes both ways until both are silent.
fn settle(a: &mut Connection, b: &mut Connection, now: u64) {
    loop {
        let (up, down) = (all(a, now), all(b, now));
        if up.is_empty() && down.is_empty() {
            return;
        }
        give(b, &up, now);
        give(a, &down, now);
    }
}

fn connected() -> (Connection, Connection) {
    let (mut c, mut s) = (client(), server());
    settle(&mut c, &mut s, MS);
    // Late acknowledgments, so that both are silent.
    for it in [&mut c, &mut s] {
        it.on_timeout(40 * MS);
    }
    settle(&mut c, &mut s, 40 * MS);
    assert!(c.is_confirmed() && s.is_confirmed());
    (c, s)
}

pub(super) fn encoded(frames: &[Frame]) -> Vec<u8> {
    let mut out = Vec::new();
    frames.iter().for_each(|it| it.encode(&mut out).unwrap());
    out
}

/// The code that this side closed with.
fn code(it: &Connection) -> Option<ErrorCode> {
    match it.cause() {
        Some(Cause::Ours(Frame::Close { code, .. })) => Some(*code),
        None => None,
        other => panic!("{other:?}"),
    }
}

fn kinds(datagram: &[u8], id_len: usize) -> Vec<Kind> {
    let kind = |it: &(Packet, _)| match &it.0 {
        Packet::Protected(it) => it.kind,
        other => panic!("{other:?}"),
    };
    header::split(datagram, id_len).iter().map(kind).collect()
}

/// A path that drops, repeats and reorders, with an application on each side: the
/// client sends data on some streams, and the server sends it back.
struct Net {
    now: u64,
    numbers: Numbers,
    /// Of 100 datagrams.
    dropped: usize,
    repeated: usize,
    late: usize,
    flying: BTreeMap<(u64, u64), (Side, Vec<u8>)>,
    count: u64,
    client: Connection,
    server: Connection,
    /// What the client still has to write, and what came back, by stream.
    asked: BTreeMap<u64, (Vec<u8>, bool)>,
    answered: BTreeMap<u64, (Vec<u8>, bool)>,
    echo: BTreeMap<u64, (Vec<u8>, bool)>,
}

/// Writes what waits, and finishes a stream whose bytes are all there.
fn write_out(to: &mut Connection, waiting: &mut BTreeMap<u64, (Vec<u8>, bool)>) {
    waiting.retain(|stream, (bytes, is_whole)| {
        let count = to.streams().write(*stream, bytes).unwrap();
        bytes.drain(..count);
        let is_done = bytes.is_empty() && *is_whole;
        if is_done {
            to.streams().finish(*stream).unwrap();
        }
        !is_done
    });
}

fn read_in(from: &mut Connection, into: &mut BTreeMap<u64, (Vec<u8>, bool)>) {
    while let Some(stream) = from.streams().next_readable() {
        loop {
            let (bytes, is_whole) = into.entry(stream).or_default();
            match from.streams().read(stream, 3000).unwrap() {
                Read::Data(data) => bytes.extend(data),
                Read::End => {
                    *is_whole = true;
                    break;
                }
                Read::Waiting => break,
                Read::Reset(code) => panic!("reset with {code}"),
            }
        }
    }
}

impl Net {
    fn new(seed: u64, client: Connection, server: Connection) -> Net {
        let mut numbers = Numbers(seed);
        let (dropped, repeated, late) = (numbers.below(30), numbers.below(30), numbers.below(50));
        Net {
            now: 0,
            numbers,
            dropped,
            repeated,
            late,
            flying: BTreeMap::new(),
            count: 0,
            client,
            server,
            asked: BTreeMap::new(),
            answered: BTreeMap::new(),
            echo: BTreeMap::new(),
        }
    }

    fn put(&mut self, to: Side, datagram: Vec<u8>) {
        let copies = if self.numbers.below(100) < self.repeated { 2 } else { 1 };
        for _ in 0..copies {
            if self.numbers.below(100) >= self.dropped {
                let extra = if self.numbers.below(100) < self.late { self.numbers.below(60) as u64 * MS } else { 0 };
                self.count += 1;
                self.flying.insert((self.now + 20 * MS + extra, self.count), (to, datagram.clone()));
            }
        }
    }

    fn step(&mut self) {
        write_out(&mut self.client, &mut self.asked);
        read_in(&mut self.client, &mut self.answered);
        read_in(&mut self.server, &mut self.echo);
        write_out(&mut self.server, &mut self.echo);
        for datagram in all(&mut self.client, self.now) {
            self.put(Side::Server, datagram);
        }
        for datagram in all(&mut self.server, self.now) {
            self.put(Side::Client, datagram);
        }
        let timers = [self.client.timer(), self.server.timer()];
        // A timer that stays in the past would keep the caller busy for ever.
        assert!(timers.iter().flatten().all(|it| *it > self.now), "{timers:?} at {}", self.now);
        let arrival = self.flying.first_key_value().map(|it| it.0.0);
        self.now = timers.into_iter().flatten().chain(arrival).min().unwrap_or(self.now);
        if arrival == Some(self.now) {
            let (to, datagram) = self.flying.pop_first().unwrap().1;
            let side = if to == Side::Client { &mut self.client } else { &mut self.server };
            side.receive(&datagram, home(), None, self.now);
        }
        self.client.on_timeout(self.now);
        self.server.on_timeout(self.now);
    }

    fn run_until(&mut self, what: &str, is_there: impl Fn(&Net) -> bool) {
        for _ in 0..60_000 {
            if is_there(self) {
                return;
            }
            self.step();
        }
        panic!("not {what} at {}: {:?} {:?}", self.now, self.client.cause(), self.server.cause());
    }
}

#[test]
fn both_sides_talk_over_a_path_that_drops_repeats_and_reorders() {
    for seed in 1..=60 {
        let (mut ours, mut theirs) = (start(CLIENT_ID), start(SERVER_ID));
        // Many key updates in some of the runs, from one side or from both.
        ours.config.update_after = if seed % 3 == 0 { 7 } else { u64::MAX };
        theirs.config.update_after = if seed % 2 == 0 { 11 } else { u64::MAX };
        let c = Connection::client(ours, Vec::new(), client_tls(b"h3"), random(seed)).unwrap();
        let s = Connection::server(theirs, arrival(CLIENT_ID), server_tls(), random(seed + 100)).unwrap();
        let (c, s) = if seed % 4 == 0 { through_retry(c, seed) } else { (c, s) };
        let mut net = Net::new(seed * 7919, c, s);
        net.run_until("complete", |it| it.client.is_complete());
        let mut sent = BTreeMap::new();
        for _ in 0..4 {
            let len = net.numbers.below(40_000);
            let bytes = net.numbers.bytes(len);
            let stream = net.client.streams().open(Direction::Bidirectional).unwrap();
            sent.insert(stream, (bytes, true));
        }
        net.asked = sent.clone();
        net.run_until("answered", |it| it.answered.len() == 4 && it.answered.values().all(|it| it.1));
        assert!(net.answered == sent, "seed {seed}");
        assert!(net.client.is_confirmed() && net.server.is_confirmed());
        net.client.close(7, "bye", net.now);
        net.run_until("over", |it| it.client.phase() == Phase::Over && it.server.phase() == Phase::Over);
        assert!(matches!(net.client.cause(), Some(Cause::Ours(_))));
        let is_told = |it: Option<&Cause>| {
            matches!(it, Some(Cause::Theirs(Frame::CloseApplication { code: 7, .. }) | Cause::Idle))
        };
        assert!(is_told(net.server.cause()), "{:?}", net.server.cause());
    }
}

#[test]
fn a_handshake_takes_the_fewest_datagrams_and_throws_its_keys_away() {
    let (mut c, mut s) = (client(), server());
    let hello = all(&mut c, 0);
    assert_eq!((hello.len(), hello[0].len()), (1, 1200));
    give(&mut s, &hello, 0);
    let flight = all(&mut s, 0);
    assert_eq!(kinds(&flight[0], CLIENT_ID.len()), [Kind::Initial, Kind::Handshake]);
    assert!(flight.len() == 1 && flight[0].len() >= 1200);
    assert!(!s.is_complete() && s.has_keys(Space::Initial));
    give(&mut c, &flight, 0);
    assert!(c.is_complete() && !c.is_confirmed() && c.has_keys(Space::Initial));
    // RFC 9001 section 4.9.1: a client is done with Initial packets when it sends a
    // Handshake packet, and a server when one comes.
    let finish = all(&mut c, 0);
    assert!(finish[0].len() >= 1200);
    assert_eq!(kinds(&finish[0], SERVER_ID.len()), [Kind::Initial, Kind::Handshake]);
    assert!(!c.has_keys(Space::Initial) && c.has_keys(Space::Handshake));
    give(&mut s, &finish, 0);
    assert!(s.is_complete() && s.is_confirmed());
    assert!(!s.has_keys(Space::Initial) && !s.has_keys(Space::Handshake));
    let done = all(&mut s, 0);
    give(&mut c, &done, 0);
    assert!(c.is_confirmed() && !c.has_keys(Space::Handshake));
    assert_eq!((c.alpn(), s.alpn()), (Some(&b"h3"[..]), Some(&b"h3"[..])));
    assert_eq!((c.cause(), s.cause()), (None, None));
}

#[test]
fn a_server_sends_at_most_three_times_what_came() {
    let (mut c, mut s) = (client(), server());
    let mut hello = all(&mut c, 0);
    // What else is in a datagram counts too (RFC 9000 section 8.1).
    hello[0].resize(1260, 0);
    let mut now = 0;
    give(&mut s, &hello, 0);
    for received in [1260, 2520, 3780] {
        let mut sent = 0;
        for _ in 0..8 {
            sent += all(&mut s, now).iter().map(Vec::len).sum::<usize>();
            // While it may send nothing, only the end of the connection has a time.
            let timer = s.timer().unwrap();
            if timer < 20_000 * MS {
                now = timer.max(now);
                s.on_timeout(now);
            }
        }
        assert!((2400..=3780).contains(&sent), "{sent} after {received}");
        give(&mut s, &hello, now);
    }
}

#[test]
fn a_client_that_answered_gets_more_than_three_times_what_it_sent() {
    // RFC 9000 section 8.1: a Handshake packet shows that the address is the client's.
    let (mut c, mut s) = connected();
    let now = 50 * MS;
    let stream = c.streams().open(Direction::Bidirectional).unwrap();
    c.streams().write(stream, b"please").unwrap();
    give(&mut s, &all(&mut c, now), now);
    s.streams().write(stream, &[7; 1 << 14]).unwrap();
    let sent: usize = all(&mut s, now).iter().map(Vec::len).sum();
    assert!(sent > 10_000, "{sent}");
}

#[test]
fn packets_that_are_not_of_the_connection_change_nothing() {
    // RFC 9000 section 14.1: an Initial packet in a datagram under 1200 bytes.
    let (mut c, mut s) = (client(), server());
    let hello = all(&mut c, 0).remove(0);
    let keys = crate::quic::protect::initial_keys(ORIGINAL).0;
    let seal_to = |dcid: &[u8], scid: &[u8], len: usize| {
        let (dcid, scid) = (dcid.to_vec(), scid.to_vec());
        let header = header::Header::Initial { dcid, scid, token: Vec::new() };
        let overhead = header.write(5, 1, 0).unwrap().len() + 16;
        let mut payload = vec![0; len - overhead];
        payload[0] = 1;
        keys.seal(&header, 5, 1, &payload).unwrap()
    };
    let seal = |scid: &[u8], len: usize| seal_to(ORIGINAL, scid, len);
    s.receive(&seal(CLIENT_ID, 1199), home(), None, 0);
    assert!(all(&mut s, 0).is_empty());
    // Section 7.2: another Source Connection ID than that of the first packet.
    s.receive(&seal(b"other!", 1200), home(), None, 0);
    assert!(all(&mut s, 0).is_empty());
    // Section 5.2: an ID that this side never gave, though the packet opens.
    s.receive(&seal_to(b"somebody", CLIENT_ID, 1200), home(), None, 0);
    assert!(all(&mut s, 0).is_empty());
    s.receive(&seal(CLIENT_ID, 1200), home(), None, 0);
    assert_eq!(all(&mut s, 0).len(), 1);

    // Another connection's ID, and any changed bit.
    let mut other = Connection::server(start(SERVER_ID), arrival(CLIENT_ID), server_tls(), random(2)).unwrap();
    for at in [0, 1, 6, 20, 40, 700, 1199] {
        let mut bad = hello.clone();
        bad[at] ^= 0x20;
        other.receive(&bad, home(), None, 0);
        assert!(all(&mut other, 0).is_empty() && other.phase() == Phase::Open, "{at}");
    }
    other.receive(&hello, home(), None, 0);
    assert!(!all(&mut other, 0).is_empty());

    // Section 17.2.2: an Initial packet of a server with a token.
    let keys = crate::quic::protect::initial_keys(ORIGINAL).1;
    for (token, expected) in [(vec![1], 0), (Vec::new(), 1)] {
        let header = header::Header::Initial { dcid: CLIENT_ID.to_vec(), scid: SERVER_ID.to_vec(), token };
        c.receive(&keys.seal(&header, 0, 1, &[1, 0, 0, 0]).unwrap(), home(), None, 0);
        assert_eq!(all(&mut c, 0).len(), expected);
    }
    // From then on the server's ID is known.
    let header = header::Header::Initial { dcid: CLIENT_ID.to_vec(), scid: ORIGINAL.to_vec(), token: Vec::new() };
    c.receive(&keys.seal(&header, 1, 1, &[1, 0, 0, 0]).unwrap(), home(), None, 0);
    assert!(all(&mut c, 0).is_empty());
}

#[test]
fn a_packet_that_comes_twice_is_taken_once() {
    let (mut c, mut s) = connected();
    let now = 50 * MS;
    let asks = c.forge(Space::Application, &encoded(&[Frame::PathChallenge([5; 8])]), now);
    s.receive(&asks, home(), None, now);
    let answer = all(&mut s, now);
    // Section 8.2.2: the answer is in a full datagram.
    assert_eq!((answer.len(), answer[0].len()), (1, 1200));
    s.receive(&asks, home(), None, now);
    assert!(all(&mut s, now).is_empty());
}

#[test]
fn a_server_reads_no_data_before_the_handshake_is_complete() {
    let (mut c, mut s) = (client(), server());
    give(&mut s, &all(&mut c, 0), 0);
    give(&mut c, &all(&mut s, 0), 0);
    let finish = all(&mut c, 0);
    let stream = c.streams().open(Direction::Bidirectional).unwrap();
    c.streams().write(stream, b"early").unwrap();
    let data = all(&mut c, 0);
    assert_eq!(kinds(&data[0], SERVER_ID.len()), [Kind::OneRtt]);
    give(&mut s, &data, 0);
    assert_eq!((s.streams().next_readable(), s.streams().accept(Direction::Bidirectional)), (None, None));
    give(&mut s, &finish, 0);
    assert!(s.is_complete());
    give(&mut s, &data, 0);
    assert_eq!(s.streams().accept(Direction::Bidirectional), Some(stream));
}

#[test]
fn a_server_of_another_version_ends_the_connection() {
    let answer =
        |dcid: &[u8], scid: &[u8], versions: &[u32]| header::write_version_negotiation(scid, dcid, versions).unwrap();
    let mut c = client();
    all(&mut c, 0);
    // Not an answer to this client, or one that lists the version that it speaks.
    c.receive(&answer(b"nobody", ORIGINAL, &[2]), home(), None, 0);
    c.receive(&answer(CLIENT_ID, SERVER_ID, &[2]), home(), None, 0);
    c.receive(&answer(CLIENT_ID, ORIGINAL, &[2, 1]), home(), None, 0);
    assert_eq!(c.phase(), Phase::Open);
    c.receive(&answer(CLIENT_ID, ORIGINAL, &[2, 3]), home(), None, 0);
    assert_eq!((c.phase(), c.cause()), (Phase::Over, Some(&Cause::Versions(vec![2, 3]))));
    assert!(all(&mut c, 0).is_empty() && c.timer().is_none());

    // Section 6.2: once any packet came it is a lie.
    let (mut c, mut s) = (client(), server());
    give(&mut s, &all(&mut c, 0), 0);
    give(&mut c, &all(&mut s, 0), 0);
    c.receive(&answer(CLIENT_ID, ORIGINAL, &[2, 3]), home(), None, 0);
    assert_eq!(c.phase(), Phase::Open);
    // A server has no use for one.
    s.receive(&answer(SERVER_ID, ORIGINAL, &[2, 3]), home(), None, 0);
    assert_eq!(s.phase(), Phase::Open);
}

#[test]
fn handshake_bytes_are_limited_and_never_come_too_late() {
    let crypto = |offset, len| encoded(&[Frame::Crypto { offset, data: vec![1; len] }]);
    // RFC 9000 section 7.5: too far ahead of what can be read.
    for (offset, expected) in [(MAX_WAITING - 9, None), (MAX_WAITING - 8, Some(ErrorCode::CRYPTO_BUFFER_EXCEEDED))] {
        let (mut c, mut s) = (client(), server());
        let bad = c.forge(Space::Initial, &crypto(offset, 9), 0);
        s.receive(&bad, home(), None, 0);
        assert_eq!(code(&s), expected);
    }
    // RFC 9001 section 4.1.3: bytes after the end of a level, before it is over or later.
    let (mut c, mut s) = (client(), server());
    let hello = all(&mut c, 0);
    let ahead = c.forge(Space::Initial, &crypto(5000, 1), 0);
    s.receive(&ahead, home(), None, 0);
    give(&mut s, &hello, 0);
    assert_eq!(code(&s), Some(ErrorCode::PROTOCOL_VIOLATION));
    let mut s = server();
    give(&mut s, &hello, 0);
    assert_eq!(code(&s), None);
    // What came before is fine, as when the acknowledgment was lost.
    s.receive(&c.forge(Space::Initial, &crypto(0, 9), 0), home(), None, 0);
    assert_eq!(code(&s), None);
    s.receive(&ahead, home(), None, 0);
    assert_eq!(code(&s), Some(ErrorCode::PROTOCOL_VIOLATION));
    // Two versions of the same bytes.
    let (mut c, mut s) = (client(), server());
    for byte in [1, 2] {
        let frame = Frame::Crypto { offset: 100, data: vec![byte] };
        s.receive(&c.forge(Space::Initial, &encoded(&[frame]), 0), home(), None, 0);
    }
    assert_eq!(code(&s), Some(ErrorCode::PROTOCOL_VIOLATION));
}

#[test]
fn an_alert_of_tls_closes_the_connection_with_its_code() {
    let mut c = Connection::client(start(CLIENT_ID), Vec::new(), client_tls(b"h2"), random(1)).unwrap();
    let mut s = server();
    give(&mut s, &all(&mut c, 0), 0);
    // no_application_protocol, RFC 9001 section 8.1.
    assert_eq!(code(&s), Some(ErrorCode(0x178)));
    give(&mut c, &all(&mut s, 0), 0);
    assert_eq!(c.phase(), Phase::Draining);
    assert!(matches!(c.cause(), Some(Cause::Theirs(Frame::Close { code: ErrorCode(0x178), frame_type: 6, .. }))));
    assert!(all(&mut c, 0).is_empty());
}

#[test]
fn transport_parameters_must_name_the_ids_of_the_handshake() {
    let right = Params {
        initial_source_connection_id: Some(SERVER_ID.to_vec()),
        original_destination_connection_id: Some(ORIGINAL.to_vec()),
        ..config().params
    };
    let cases = [
        (right.clone(), None),
        (Params { initial_source_connection_id: Some(b"another".to_vec()), ..right.clone() }, Some(())),
        (Params { original_destination_connection_id: Some(b"another".to_vec()), ..right.clone() }, Some(())),
        (Params { retry_source_connection_id: Some(b"another".to_vec()), ..right.clone() }, Some(())),
    ];
    for (params, expected) in cases {
        let bytes = params.encode(Side::Server).unwrap();
        let tls = QuicHandshake::server(server_tls(), random(2), bytes).unwrap();
        let mut c = client();
        let mut s = Connection::new(start(SERVER_ID), Side::Server, params, Some(arrival(CLIENT_ID)), tls, [3; 32]);
        give(&mut s, &all(&mut c, 0), 0);
        give(&mut c, &all(&mut s, 0), 0);
        assert_eq!(code(&c), expected.map(|()| ErrorCode::TRANSPORT_PARAMETER_ERROR));
    }
}

#[test]
fn frames_that_break_a_rule_close_the_connection() {
    let cases = [
        // Packets that were never sent, and no frame at all in the packet's place.
        (Space::Application, encoded(&[Frame::Ack { ranges: vec![(900, 900)], delay: 0, ecn: None }]), 0xa),
        (Space::Application, encoded(&[Frame::HandshakeDone]), 0xa),
        (Space::Application, vec![0x21, 0, 0, 0], 0x7),
        (Space::Application, encoded(&[Frame::RetireConnectionId { sequence: 9 }]), 0xa),
        (Space::Application, encoded(&[Frame::MaxStreamData { stream: 1, limit: 5 }]), 0x5),
    ];
    for (space, payload, expected) in cases {
        let (mut c, mut s) = connected();
        s.receive(&c.forge(space, &payload, 50 * MS), home(), None, 50 * MS);
        assert_eq!(code(&s), Some(ErrorCode(expected)), "{payload:?}");
        give(&mut c, &all(&mut s, 50 * MS), 50 * MS);
        assert_eq!(c.phase(), Phase::Draining);
    }
    // A frame of the wrong kind of packet.
    let (mut c, mut s) = (client(), server());
    s.receive(&c.forge(Space::Initial, &encoded(&[Frame::MaxData { limit: 1 }]), 0), home(), None, 0);
    assert_eq!(code(&s), Some(ErrorCode::PROTOCOL_VIOLATION));
}

/// A frame of a client that knows the rules, but not always where the limits are.
fn some_frame(numbers: &mut Numbers) -> Frame {
    let small = numbers.below(12) as u64;
    let stream = [0, 0, 4, 8, 2, 6, 12, 28][numbers.below(8)];
    let direction = if small % 2 == 0 { Direction::Bidirectional } else { Direction::Unidirectional };
    let offset = numbers.below(3000) as u64;
    match numbers.below(300) {
        0..80 => {
            let data = vec![0; numbers.below(900)];
            Frame::Stream { stream, offset, fin: small == 0, data }
        }
        80..150 => Frame::Ack { ranges: vec![(small, small + offset % 3)], delay: offset, ecn: None },
        150..170 => Frame::MaxData { limit: offset * offset },
        170..190 => Frame::MaxStreamData { stream: stream & !2, limit: offset * 9 },
        190..200 => Frame::MaxStreams { direction, limit: small * offset },
        200..210 => Frame::DataBlocked { limit: offset },
        210..220 => Frame::StreamDataBlocked { stream, limit: offset },
        220..230 => Frame::StreamsBlocked { direction, limit: small },
        230..250 => Frame::PathChallenge([small as u8; 8]),
        250..260 => Frame::PathResponse([small as u8; 8]),
        260..270 => Frame::StopSending { stream: stream & !2, code: small },
        270..275 => Frame::ResetStream { stream, code: small, final_size: 3000 + offset },
        275..280 => {
            let id = vec![small as u8; 6];
            Frame::NewConnectionId { sequence: small, retire_prior_to: small / 2, id, reset_token: [small as u8; 16] }
        }
        280..285 => Frame::RetireConnectionId { sequence: small % 3 },
        285..287 => Frame::Crypto { offset, data: vec![0; numbers.below(50)] },
        _ => Frame::Ping,
    }
}

#[test]
fn random_frames_are_taken_or_end_the_connection() {
    let mut numbers = Numbers(77);
    let (mut taken, mut longest) = (0, 0);
    for _ in 0..600 {
        let (mut c, mut s) = connected();
        let mut now = 50 * MS;
        let mut count = 0;
        while s.phase() == Phase::Open && count < 400 {
            let frames: Vec<Frame> = (0..=numbers.below(2)).map(|_| some_frame(&mut numbers)).collect();
            s.receive(&c.forge(Space::Application, &encoded(&frames), now), home(), None, now);
            count += 1;
            while let Some(stream) = s.streams().accept(Direction::Bidirectional) {
                let _ = s.streams().write(stream, &[1; 9000]);
            }
            while let Some(stream) = s.streams().next_readable() {
                while matches!(s.streams().read(stream, 500), Ok(Read::Data(_))) {}
            }
            assert!(all(&mut s, now).iter().all(|it| it.len() <= 1252));
            now += numbers.below(20) as u64 * MS;
            s.on_timeout(now);
            assert!(s.kept() < 2 * MAX_QUIET);
        }
        taken += count;
        longest = longest.max(count);
    }
    assert!(taken > 4000 && longest > 60, "{taken} {longest}");
}

#[test]
fn random_bytes_in_a_packet_end_the_connection() {
    let mut numbers = Numbers(78);
    for round in 0..150 {
        let ((mut c, mut s), space) = match round % 3 {
            0 => ((client(), server()), Space::Initial),
            _ => (connected(), Space::Application),
        };
        let now = 50 * MS;
        // A type that no version has at the end, so that few frames can take all of it.
        let len = 1 + numbers.below(40);
        let payload = [numbers.bytes(len), vec![0x3f; 9000 / 8]].concat();
        s.receive(&c.forge(space, &payload, now), home(), None, now);
        assert!(s.phase() != Phase::Open && all(&mut s, now).len() <= 1, "{round}");
    }
}

#[test]
fn closing_tells_the_peer_in_every_packet_that_it_may_open() {
    // RFC 9000 section 10.2.3: the application's code stays hidden until the peer is
    // known.
    let (mut c, mut s) = (client(), server());
    give(&mut s, &all(&mut c, 0), 0);
    s.close(77, "a secret", 0);
    let close = all(&mut s, 0);
    assert_eq!(close.len(), 1);
    assert_eq!(kinds(&close[0], CLIENT_ID.len()), [Kind::Initial, Kind::Handshake, Kind::OneRtt]);
    give(&mut c, &close, 0);
    let hidden = Frame::Close { code: ErrorCode::APPLICATION_ERROR, frame_type: 0, reason: Vec::new() };
    assert_eq!(c.cause(), Some(&Cause::Theirs(hidden)));

    let (mut c, mut s) = connected();
    let now = 50 * MS;
    let late = c.forge(Space::Application, &[1, 0, 0, 0], now);
    s.close(77, "a secret", now);
    let close = all(&mut s, now);
    // A packet that crosses the close is answered with it, and one after that isn't.
    s.receive(&late, home(), None, now);
    assert_eq!(all(&mut s, now).len(), 1);
    s.receive(&late, home(), None, now);
    assert!(all(&mut s, now).is_empty());
    give(&mut c, &close, now);
    let shown = Frame::CloseApplication { code: 77, reason: b"a secret".to_vec() };
    assert_eq!((c.phase(), c.cause()), (Phase::Draining, Some(&Cause::Theirs(shown))));
    // Both closed at once: the peer's close is heard while closing.
    let (mut c, mut s) = connected();
    s.close(1, "", now);
    c.close(2, "", now);
    let close = all(&mut c, now);
    give(&mut s, &close, now);
    assert_eq!(s.phase(), Phase::Draining);
    let end = s.timer().unwrap();
    s.on_timeout(end);
    assert_eq!((s.phase(), s.timer()), (Phase::Over, None));
}

#[test]
fn a_connection_ends_when_a_key_was_used_too_often() {
    // RFC 9001 section 6.6: packets that don't open count over the whole connection.
    let (mut c, mut s) = connected();
    let now = 50 * MS;
    let mut forged = c.forge(Space::Application, &[1, 0, 0, 0], now);
    *forged.last_mut().unwrap() ^= 1;
    s.forged = MAX_FORGED - 2;
    s.receive(&forged, home(), None, now);
    assert_eq!((s.forged, code(&s)), (MAX_FORGED - 1, None));
    s.receive(&forged, home(), None, now);
    assert_eq!(code(&s), Some(ErrorCode::AEAD_LIMIT_REACHED));

    // And so do the Initial packets that this side seals.
    let (mut c, mut s) = (client(), server());
    s.max_initial = 3;
    for sent in 0..3 {
        s.receive(&c.forge(Space::Initial, &[1, 0, 0, 0], 0), home(), None, 0);
        // The last packet that the keys may seal is the one that closes.
        assert_eq!(all(&mut s, 0).len(), if sent == 2 { 2 } else { 1 });
        assert_eq!(code(&s).is_some(), sent == 2, "{sent}");
    }
    assert_eq!(code(&s), Some(ErrorCode::AEAD_LIMIT_REACHED));
}

#[test]
fn keys_are_updated_once_the_handshake_is_confirmed_and_the_last_ones_were_used() {
    let (mut c, mut s) = (client(), server());
    give(&mut s, &all(&mut c, 0), 0);
    give(&mut c, &all(&mut s, 0), 0);
    let finish = all(&mut c, 0);
    let stream = c.streams().open(Direction::Bidirectional).unwrap();
    c.streams().write(stream, b"first").unwrap();
    // RFC 9001 section 6.1: not before the handshake is confirmed, even if the peer has
    // a packet with these keys.
    let data = all(&mut c, 0);
    let ack = Frame::Ack { ranges: vec![(0, 0)], delay: 0, ecn: None };
    c.receive(&s.forge(Space::Application, &encoded(&[ack]), 0), home(), None, 0);
    assert!(!c.is_confirmed() && !c.update_keys());
    give(&mut s, &finish, 0);
    give(&mut s, &data, 0);
    // The server is confirmed, but the client has none of its packets yet.
    assert!(s.is_confirmed() && !s.update_keys());
    settle(&mut c, &mut s, MS);
    for it in [&mut c, &mut s] {
        it.on_timeout(30 * MS);
    }
    settle(&mut c, &mut s, 30 * MS);

    let mut now = 100 * MS;
    for round in 0..6 {
        let (from, to) = if round % 2 == 0 { (&mut c, &mut s) } else { (&mut s, &mut c) };
        assert!(from.update_keys(), "{round}");
        assert!(!from.update_keys(), "{round}");
        settle(from, to, now);
        // Both sides send data, as only that is acknowledged.
        from.streams().write(stream, b"more").unwrap();
        settle(from, to, now);
        to.streams().write(stream, b"more").unwrap();
        settle(from, to, now);
        // First the late acknowledgments, then the end of the old keys.
        for wait in [30, 3000] {
            now += wait * MS;
            to.on_timeout(now);
            from.on_timeout(now);
            settle(from, to, now);
        }
        assert_eq!((from.cause(), to.cause()), (None, None));
        for it in [&mut *from, &mut *to] {
            it.streams().next_readable();
            assert!(matches!(it.streams().read(stream, 100), Ok(Read::Data(_))));
        }
    }
}

#[test]
fn keys_are_updated_after_so_many_packets() {
    let mut often = start(CLIENT_ID);
    often.config.update_after = 5;
    let (mut c, mut s) = (Connection::client(often, Vec::new(), client_tls(b"h3"), random(1)).unwrap(), server());
    settle(&mut c, &mut s, 0);
    let stream = c.streams().open(Direction::Bidirectional).unwrap();
    let mut phases = Vec::new();
    for round in 1..=12 {
        c.streams().write(stream, b"more").unwrap();
        for wait in [0, 30] {
            let now = (round * 1000 + wait) * MS;
            c.on_timeout(now);
            s.on_timeout(now);
            settle(&mut c, &mut s, now);
        }
        phases.push(c.key_phase().unwrap());
    }
    assert_eq!((c.cause(), s.cause()), (None, None));
    let changes = phases.windows(2).filter(|it| it[0] != it[1]).count();
    assert!((2..=3).contains(&changes), "{phases:?}");
}

#[test]
fn a_server_is_done_with_initial_packets_at_the_first_handshake_packet() {
    let (mut c, mut s) = (client(), server());
    give(&mut s, &all(&mut c, 0), 0);
    give(&mut c, &all(&mut s, 0), 0);
    s.receive(&c.forge(Space::Handshake, &[1, 0, 0, 0], 0), home(), None, 0);
    assert!(!s.has_keys(Space::Initial) && s.has_keys(Space::Handshake) && !s.is_complete());
}

#[test]
fn a_peer_that_never_acknowledges_does_not_fill_the_memory() {
    let (mut c, mut s) = connected();
    let now = 50 * MS;
    let mut sent = s.kept();
    for _ in 0..3 * MAX_QUIET {
        // Two packets, so that they are acknowledged at once.
        for _ in 0..2 {
            s.receive(&c.forge(Space::Application, &[1, 0, 0, 0], now), home(), None, now);
        }
        sent += all(&mut s, now).len();
    }
    // The rest are packets that ask, as many as the congestion window lets go.
    assert!(s.kept() >= MAX_QUIET && s.kept() < MAX_QUIET + 800, "{}", s.kept());
    assert_eq!(sent, s.kept());
    assert!(s.timer().is_some_and(|it| it > now));
    assert_eq!(s.phase(), Phase::Open);
}

#[test]
fn a_side_that_only_acknowledges_asks_now_and_then() {
    let (mut c, mut s) = connected();
    let now = 50 * MS;
    for _ in 0..500 {
        for _ in 0..2 {
            s.receive(&c.forge(Space::Application, &[1, 0, 0, 0], now), home(), None, now);
        }
        settle(&mut c, &mut s, now);
        assert!(s.kept() < 40, "{}", s.kept());
    }
}

#[test]
fn new_ids_go_to_the_peer_and_come_back_when_it_is_done_with_them() {
    let (mut c, mut s) = connected();
    let now = 50 * MS;
    assert_eq!(s.needed_ids(), 1);
    // All IDs of a side have one length, as a short header doesn't tell it.
    assert!(!s.issue_id(b"shorter", [1; 16]));
    let id = b"server-2!";
    assert!(s.issue_id(id, [9; 16]));
    assert_eq!(s.needed_ids(), 0);
    settle(&mut c, &mut s, now);
    assert_eq!(s.next_retired_id(), None);
    let retire = encoded(&[Frame::RetireConnectionId { sequence: 1 }]);
    s.receive(&c.forge(Space::Application, &retire, now), home(), None, now);
    assert!(s.next_retired_id().is_some());
    assert_eq!((s.next_retired_id(), s.needed_ids(), s.cause()), (None, 1, None));
}

#[test]
fn a_stateless_reset_ends_the_connection() {
    let token = [0x5a; 16];
    let mut theirs = start(SERVER_ID);
    theirs.config.params.stateless_reset_token = Some(token);
    let (mut c, mut s) = (client(), Connection::server(theirs, arrival(CLIENT_ID), server_tls(), random(2)).unwrap());
    settle(&mut c, &mut s, 0);
    let data = c.forge(Space::Application, &[0; 60], MS);
    let reset = |token| ids::write_reset(token, data.len(), &[0x33; ids::MAX_RESET]).unwrap();
    c.receive(&reset(&[0x5b; 16]), home(), None, MS);
    assert_eq!(c.phase(), Phase::Open);
    c.receive(&reset(&token), home(), None, MS);
    assert_eq!((c.phase(), c.cause()), (Phase::Draining, Some(&Cause::Reset)));
}

#[test]
fn a_full_window_goes_out_spread_over_time() {
    let (mut c, mut s) = connected();
    let mut now = 60 * MS;
    let fill = |c: &mut Connection| {
        let stream = c.streams().open(Direction::Bidirectional).unwrap();
        c.streams().write(stream, &[7; 1 << 14]).unwrap();
    };
    // The window grows, over a path of 40 ms each way.
    for _ in 0..4 {
        fill(&mut c);
        for _ in 0..4 {
            let up = all(&mut c, now);
            now += 40 * MS;
            give(&mut s, &up, now);
            read_in(&mut s, &mut BTreeMap::new());
            let down = all(&mut s, now);
            now += 40 * MS;
            give(&mut c, &down, now);
        }
    }
    for _ in 0..3 {
        fill(&mut c);
    }
    let burst = all(&mut c, now).len();
    assert!((9..=11).contains(&burst), "{burst}");
    // Then one after the other, long before an acknowledgment can come.
    for _ in 0..5 {
        let next = c.timer().unwrap();
        assert!(next > now && next < now + 10 * MS, "{next} {now}");
        now = next;
        c.on_timeout(now);
        assert!((1..=2).contains(&all(&mut c, now).len()));
    }
}

#[test]
fn a_silent_server_is_asked_again_and_then_given_up() {
    let mut c = client();
    let first = all(&mut c, 0);
    let mut probes = 0;
    for _ in 0..100 {
        if c.phase() != Phase::Open {
            break;
        }
        let now = c.timer().unwrap();
        c.on_timeout(now);
        let mut sent = Vec::new();
        for datagram in all(&mut c, now) {
            assert_eq!((datagram.len(), kinds(&datagram, 0)), (1200, vec![Kind::Initial]));
            assert_eq!(protected(&datagram).dcid, protected(&first[0]).dcid);
            sent.push(datagram);
        }
        // The first of each two has the hello again, so that it is enough.
        if let Some(datagram) = sent.first() {
            let mut s = server();
            s.receive(datagram, home(), None, now);
            assert_eq!(kinds(&all(&mut s, now)[0], CLIENT_ID.len()).len(), 2);
        }
        probes += sent.len();
    }
    assert!((8..=14).contains(&probes), "{probes}");
    assert_eq!(c.cause(), Some(&Cause::Idle));
}

#[test]
fn a_connection_starts_only_from_what_can_be_sent() {
    let begin = |change: &dyn Fn(&mut Start)| {
        let mut it = start(CLIENT_ID);
        change(&mut it);
        Connection::client(it, Vec::new(), client_tls(b"h3"), random(1)).err()
    };
    assert_eq!(begin(&|_| {}), None);
    assert_eq!(begin(&|it| it.original.truncate(7)), Some(StartError::Id));
    assert_eq!(begin(&|it| it.source = vec![0; 21]), Some(StartError::Id));
    assert_eq!(begin(&|it| it.config.max_datagram = 1199), Some(StartError::Datagram));
    assert_eq!(begin(&|it| it.config.params.ack_delay_exponent = 21), Some(StartError::Params));
    assert_eq!(begin(&|it| it.config.params.stateless_reset_token = Some([1; 16])), Some(StartError::Params));
}

#[test]
fn the_initial_packets_of_rfc_9001_reach_tls() {
    // Appendix A.2: the server opens the packet, and TLS refuses a hello without the
    // cipher that it speaks. Appendix A.3: the answer is not to this client's hello.
    let example = |source: &[u8]| Start { original: super::unhex("8394c8f03e515708"), ..start(source) };
    let mut s = Connection::server(example(SERVER_ID), arrival(b""), server_tls(), random(2)).unwrap();
    s.receive(&super::unhex(CLIENT_PACKET), home(), None, 0);
    assert_eq!((s.forged, code(&s)), (0, Some(ErrorCode(0x128))));
    let mut c = Connection::client(example(b""), Vec::new(), client_tls(b"h3"), random(1)).unwrap();
    all(&mut c, 0);
    c.receive(&super::unhex(SERVER_PACKET), home(), None, 0);
    assert_eq!(c.forged, 0);
    assert!(code(&c).is_some_and(|it| it.0 >= 0x100));
}

#[test]
fn a_client_follows_a_retry_packet_with_the_same_hello() {
    let mut c = client();
    let hello = all(&mut c, 0);
    // A probe, so that the next timeout would be twice as long.
    c.on_timeout(999 * MS);
    let probe = all(&mut c, 999 * MS);
    c.receive(&retry_to(&hello[0], b"token"), home(), None, 1100 * MS);
    let again = all(&mut c, 1100 * MS);
    assert_eq!((again.len(), again[0].len()), (1, 1200));
    let packet = first_packet(&again[0]);
    assert_eq!((&packet.dcid[..], &packet.scid[..], &packet.token[..]), (RETRY_ID, CLIENT_ID, &b"token"[..]));
    // RFC 9002 section 6.3: recovery starts over.
    assert_eq!(c.timer(), Some((1100 + 999) * MS));
    // The keys come from the new ID (RFC 9001 section 5.2). The number of the packet goes
    // on (RFC 9000 section 17.2.5.3), and the hello is the same.
    let read = |datagram: &[u8]| {
        let packet = first_packet(datagram);
        let keys = protect::initial_keys(&packet.dcid).0;
        let unmasked = keys.unmask(datagram, packet.number_at).unwrap();
        let opened = keys.open(datagram, &unmasked, None).unwrap();
        (opened.number, frame::decode_all(&opened.payload, Kind::Initial, Side::Client).unwrap()[0].clone())
    };
    let first = read(&hello[0]);
    assert!(matches!(first, (0, Frame::Crypto { offset: 0, .. })));
    assert_eq!(read(&again[0]), (hello.len() as u64 + probe.len() as u64, first.1));
}

#[test]
fn a_client_takes_only_a_true_and_early_retry_packet() {
    let is_followed = |packet: &[u8]| {
        let mut c = client();
        all(&mut c, 0);
        c.receive(packet, home(), None, 0);
        assert_eq!(c.phase(), Phase::Open);
        !all(&mut c, 0).is_empty()
    };
    let hello = all(&mut client(), 0).swap_remove(0);
    let packet = first_packet(&hello);
    let good = retry_to(&hello, b"token");
    assert!(is_followed(&good));
    let mut forged = good.clone();
    *forged.last_mut().unwrap() ^= 1;
    assert!(!is_followed(&forged));
    // To another client, or about another first packet.
    let other = header::Protected { scid: b"nobody".to_vec(), ..packet.clone() };
    assert!(!is_followed(&token::retry(&other, RETRY_ID, b"token").unwrap()));
    let other = header::Protected { dcid: b"another-one".to_vec(), ..packet };
    assert!(!is_followed(&token::retry(&other, RETRY_ID, b"token").unwrap()));
    // Section 17.2.5.2: with the ID that the client chose itself.
    let mut same = header::write_retry(CLIENT_ID, ORIGINAL, b"token").unwrap();
    let tag = protect::retry_tag(ORIGINAL, &same).unwrap();
    same.extend_from_slice(&tag);
    assert!(!is_followed(&same));
    assert!(is_followed(&retry_to(&hello, &[1; MAX_TOKEN])));
    assert!(!is_followed(&retry_to(&hello, &[1; MAX_TOKEN + 1])));

    // Only one, and no Version Negotiation after it.
    let mut c = client();
    all(&mut c, 0);
    c.receive(&good, home(), None, 0);
    all(&mut c, 0);
    c.receive(&good, home(), None, 0);
    c.receive(&retry_to(&hello, b"another"), home(), None, 0);
    c.receive(&header::write_version_negotiation(ORIGINAL, CLIENT_ID, &[2, 3]).unwrap(), home(), None, 0);
    assert!(all(&mut c, 0).is_empty() && c.phase() == Phase::Open);

    // None once the server's own packet came. A server takes none at all, and neither
    // does a client that is closing.
    let (mut c, mut s) = (client(), server());
    give(&mut s, &all(&mut c, 0), 0);
    let flight = all(&mut s, 0);
    let to_server = header::Protected { scid: SERVER_ID.to_vec(), dcid: ORIGINAL.to_vec(), ..first_packet(&hello) };
    s.receive(&token::retry(&to_server, RETRY_ID, b"token").unwrap(), home(), None, 0);
    assert!(all(&mut s, 0).is_empty());
    give(&mut c, &flight[..1], 0);
    c.receive(&good, home(), None, 0);
    assert!(all(&mut c, 0).iter().all(|it| first_packet(it).token.is_empty()));
    let mut c = client();
    all(&mut c, 0);
    c.close(1, "", 0);
    let last = all(&mut c, 0);
    c.receive(&good, home(), None, 0);
    assert!(last.len() == 1 && all(&mut c, 0).iter().all(|it| first_packet(it).token.is_empty()));
}

#[test]
fn a_server_names_its_retry_packet_in_its_parameters() {
    let right = Params {
        initial_source_connection_id: Some(SERVER_ID.to_vec()),
        original_destination_connection_id: Some(ORIGINAL.to_vec()),
        retry_source_connection_id: Some(RETRY_ID.to_vec()),
        ..config().params
    };
    let cases = [
        (right.clone(), None),
        (Params { retry_source_connection_id: None, ..right.clone() }, Some(())),
        (Params { retry_source_connection_id: Some(b"another".to_vec()), ..right.clone() }, Some(())),
        (Params { original_destination_connection_id: Some(RETRY_ID.to_vec()), ..right.clone() }, Some(())),
    ];
    for (params, expected) in cases {
        let tls = QuicHandshake::server(server_tls(), random(2), params.encode(Side::Server).unwrap()).unwrap();
        let after = Arrival { retry: Some(RETRY_ID.to_vec()), ..arrival(CLIENT_ID) };
        let mut c = client();
        let mut s = Connection::new(start(SERVER_ID), Side::Server, params, Some(after), tls, [3; 32]);
        let hello = all(&mut c, 0);
        c.receive(&retry_to(&hello[0], b"token"), home(), None, 0);
        // The first packet has the wrong keys and ID by now.
        give(&mut s, &hello, 0);
        assert!(all(&mut s, 0).is_empty() && s.forged == 0);
        give(&mut s, &all(&mut c, 0), 0);
        give(&mut c, &all(&mut s, 0), 0);
        assert_eq!(
            (c.is_complete(), code(&c)),
            match expected {
                None => (true, None),
                Some(()) => (c.is_complete(), Some(ErrorCode::TRANSPORT_PARAMETER_ERROR)),
            }
        );
    }
    let (mut c, mut s) = through_retry(client(), 1);
    settle(&mut c, &mut s, MS);
    assert!(c.is_confirmed() && s.is_confirmed());
}

#[test]
fn a_validated_client_gets_more_than_three_times_what_it_sent() {
    let sent_to = |is_validated| {
        let (mut c, it) = (client(), Arrival { is_validated, ..arrival(CLIENT_ID) });
        let mut s = Connection::server(start(SERVER_ID), it, server_tls(), random(2)).unwrap();
        give(&mut s, &all(&mut c, 0), 0);
        let mut size = all(&mut s, 0).iter().map(Vec::len).sum::<usize>();
        for _ in 0..4 {
            let Some(now) = s.timer() else { break };
            s.on_timeout(now);
            size += all(&mut s, now).iter().map(Vec::len).sum::<usize>();
        }
        size
    };
    assert!(sent_to(false) <= 3600);
    assert!(sent_to(true) > 3600);
}

#[test]
fn a_bad_retry_token_ends_the_connection_at_once() {
    let mut c = client();
    let hello = all(&mut c, 0);
    c.receive(&retry_to(&hello[0], b"\x01 not made by this server"), home(), None, 0);
    let again = all(&mut c, 0);
    let packet = first_packet(&again[0]);
    let from = "192.0.2.1:4000".parse().unwrap();
    assert_eq!(Tokens::new([7; 32]).check(&packet.token, from, &packet.dcid, 0), Verdict::Refused);
    c.receive(&token::refusal(&packet, &again[0], ErrorCode::INVALID_TOKEN, "a bad token").unwrap(), home(), None, 0);
    assert_eq!(c.phase(), Phase::Draining);
    assert!(matches!(c.cause(), Some(Cause::Theirs(Frame::Close { code: ErrorCode::INVALID_TOKEN, .. }))));
}

#[test]
fn a_token_for_a_later_connection_goes_in_its_initial_packets() {
    let (mut c, mut s) = (client(), server());
    assert!(!c.offer_token(b"mine".to_vec()));
    assert!(!s.offer_token(Vec::new()) && !s.offer_token(vec![1; MAX_TOKEN + 1]));
    // It waits for the end of the handshake.
    assert!(s.offer_token(vec![1; MAX_TOKEN]));
    settle(&mut c, &mut s, 0);
    assert_eq!((c.take_token(), c.take_token()), (Some(vec![1; MAX_TOKEN]), None));

    let (mut c, mut s) = (client(), server());
    assert!(s.offer_token(b"early".to_vec()));
    give(&mut s, &all(&mut c, 0), 0);
    give(&mut c, &all(&mut s, 0), 0);
    assert!(c.is_complete() && c.take_token().is_none());
    settle(&mut c, &mut s, 0);
    assert_eq!(c.take_token(), Some(b"early".to_vec()));

    // The first one arrives when the second has not gone out yet.
    let (mut c, mut s) = connected();
    s.offer_token(b"first".to_vec());
    give(&mut c, &all(&mut s, 50 * MS), 50 * MS);
    c.on_timeout(90 * MS);
    let ack = all(&mut c, 90 * MS);
    s.offer_token(b"second".to_vec());
    give(&mut s, &ack, 90 * MS);
    settle(&mut c, &mut s, 90 * MS);
    assert_eq!(c.take_token(), Some(b"second".to_vec()));

    // Sent again if it is lost, but not in place of a newer one.
    for newer in [false, true] {
        let (mut c, mut s) = connected();
        assert!(s.offer_token(b"first".to_vec()));
        assert_eq!(all(&mut s, 50 * MS).len(), 1);
        if newer {
            s.offer_token(b"second".to_vec());
        }
        let now = s.timer().unwrap();
        s.on_timeout(now);
        settle(&mut c, &mut s, now);
        assert_eq!(c.take_token(), Some(if newer { b"second".to_vec() } else { b"first".to_vec() }));
    }

    // The last one counts. One that is too long for an Initial packet isn't kept.
    let (mut c, mut s) = connected();
    for token in [b"a".to_vec(), b"b".to_vec(), vec![1; MAX_TOKEN + 1]] {
        let datagram = s.forge(Space::Application, &encoded(&[Frame::NewToken { token }]), 50 * MS);
        c.receive(&datagram, home(), None, 50 * MS);
    }
    assert_eq!((c.take_token(), c.cause()), (Some(b"b".to_vec()), None));

    let begin = |token| Connection::client(start(CLIENT_ID), token, client_tls(b"h3"), random(1));
    assert_eq!(begin(vec![1; MAX_TOKEN + 1]).err(), Some(StartError::Token));
    for token in [b"b".to_vec(), vec![1; MAX_TOKEN]] {
        let mut c = begin(token.clone()).unwrap();
        let hello = all(&mut c, 0);
        assert!(hello.iter().all(|it| it.len() >= 1200 && first_packet(it).token == token));
        let mut s = server();
        give(&mut s, &hello, 0);
        settle(&mut c, &mut s, 0);
        assert!(c.is_confirmed());
    }
}
