//! The properties the module docs claim, checked here until they are
//! contracts.
//!
//! The guards that `stack/controls.py` plants bugs in are each checked by one
//! test alone, since a control names the one test that must fail. The
//! Autobahn cases (`autobahn.rs`) check the behavior of a whole echo server
//! and touch those guards only where a case cannot do without.

mod autobahn;
mod blocking;
mod close;
mod connection;
mod deflate;
mod encode;
mod frames;
mod handshake;
mod hub;
mod pieces;

use crate::close::Error;
use crate::decode::{Decoder, Event, Limits, Message, Role};

/// The masking key of the RFC's example (section 5.7).
pub const KEY: [u8; 4] = [0x37, 0xfa, 0x21, 0x3d];

/// The length bytes of a frame, in their shortest form, with the mask bit.
pub fn length_bytes(len: usize, masked: bool) -> Vec<u8> {
    let bit = if masked { 0x80 } else { 0 };
    match len {
        0..=125 => vec![bit | len as u8],
        126..=65535 => [vec![bit | 126], (len as u16).to_be_bytes().to_vec()].concat(),
        _ => [vec![bit | 127], (len as u64).to_be_bytes().to_vec()].concat(),
    }
}

/// A frame as a client writes it: `first` is FIN, the reserved bits and the
/// opcode, as the byte they make. Written here by hand, apart from the
/// encoder, so that the two can check each other.
pub fn masked(first: u8, payload: &[u8], key: [u8; 4]) -> Vec<u8> {
    let mut out = vec![first];
    out.extend(length_bytes(payload.len(), true));
    out.extend(key);
    out.extend(payload.iter().enumerate().map(|(i, b)| b ^ key[i % 4]));
    out
}

/// A masked frame with the key of the RFC.
pub fn client(first: u8, payload: &[u8]) -> Vec<u8> {
    masked(first, payload, KEY)
}

/// A frame as a server writes it.
pub fn unmasked(first: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![first];
    out.extend(length_bytes(payload.len(), false));
    out.extend_from_slice(payload);
    out
}

pub const TEXT: u8 = 0x81;
pub const TEXT_MORE: u8 = 0x01;
pub const BINARY: u8 = 0x82;
pub const MORE: u8 = 0x00;
pub const LAST: u8 = 0x80;
pub const CLOSE: u8 = 0x88;
pub const PING: u8 = 0x89;
pub const PONG: u8 = 0x8A;

pub fn text(s: &str) -> Event {
    Event::Message(Message::Text(s.to_string()))
}

pub fn binary(b: &[u8]) -> Event {
    Event::Message(Message::Binary(b.to_vec()))
}

/// The events that the chunks give, in order, and the error that stopped
/// them, if one did. Each chunk is fed whole, as a socket would hand it over.
pub fn read(role: Role, limits: Limits, chunks: &[&[u8]]) -> (Vec<Event>, Option<Error>) {
    let mut decoder = Decoder::new(role, limits);
    let mut events = Vec::new();
    for chunk in chunks {
        let mut rest = *chunk;
        while !rest.is_empty() {
            let result = decoder.feed(rest);
            // What the decoder holds is bounded by its limits and a control payload, always.
            assert!(decoder.buffered() <= limits.max_message + 125, "buffered {}", decoder.buffered());
            match result {
                Ok((used, event)) => {
                    assert!(used > 0, "fed {} bytes and used none", rest.len());
                    rest = &rest[used..];
                    events.extend(event);
                }
                Err(error) => return (events, Some(error)),
            }
        }
    }
    (events, None)
}

/// A server's view of what a client sends, in one piece, with big limits.
pub fn from_client(input: &[u8]) -> (Vec<Event>, Option<Error>) {
    read(Role::Server, Limits::new(1 << 20), &[input])
}

/// The same, a byte at a time.
pub fn from_client_by_byte(input: &[u8]) -> (Vec<Event>, Option<Error>) {
    let chunks: Vec<&[u8]> = input.chunks(1).collect();
    read(Role::Server, Limits::new(1 << 20), &chunks)
}

/// A small deterministic generator, so a failure reproduces from its seed.
pub struct Rng(pub u64);

impl Rng {
    pub fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}
