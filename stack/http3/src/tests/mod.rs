use crate::quic::header::{self, Packet, Protected};

mod acks;
mod connection;
mod endpoint;
mod http;
mod ids;
mod lifetime;
mod path;
mod phases;
mod places;
mod protect;
mod qpack;
mod recovery;
mod server;
mod streams;
mod token;
mod wire;

fn unhex(text: &str) -> Vec<u8> {
    let text: String = text.split_whitespace().collect();
    (0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap()).collect()
}

fn protected(datagram: &[u8]) -> Protected {
    match header::read(datagram, 0) {
        Ok((Packet::Protected(it), _)) => it,
        other => panic!("{other:?}"),
    }
}

/// Numbers that look random and are the same in each run (xorshift64).
struct Numbers(u64);

impl Numbers {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit as u64) as usize
    }

    fn bytes(&mut self, len: usize) -> Vec<u8> {
        (0..len).map(|_| self.next() as u8).collect()
    }
}
