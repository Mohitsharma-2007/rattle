//! The DEFLATE encoder: repeats found with a hash chain, written with the
//! fixed Huffman codes (RFC 1951 section 3.2.6), the dynamic codes
//! (section 3.2.7) or as stored blocks, whichever comes out shortest.
//! Tokens are packed in a u32 each — a literal byte, or a match of 3..=258
//! bytes at a distance of 1..=32768 — so the token list uses at most 4
//! bytes per input byte. The block sizes are worked out in bits from the
//! symbol counts, and only the form that wins is written.

use crate::{DIST_BASE, DIST_EXTRA, LENGTH_BASE, LENGTH_EXTRA};

/// How far back a repeat may start.
pub(crate) const WINDOW: usize = 32 * 1024;
/// The longest repeat one code can say.
pub(crate) const MAX_MATCH: usize = 258;
const MIN_MATCH: usize = 3;
/// How many earlier places with the same hash are tried for each position:
/// the cost of a search is bounded whatever the input.
const MAX_CHAIN: usize = 64;
const HASH_BITS: u32 = 15;
/// The most bytes in one stored block (its length field is 16 bits).
pub(crate) const MAX_STORED: usize = 65_535;
const NONE: u32 = u32::MAX;

/// Bits written from the least significant end of each byte up.
pub(crate) struct Bits {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl Bits {
    pub(crate) fn new(capacity: usize) -> Bits {
        Bits { out: Vec::with_capacity(capacity), acc: 0, n: 0 }
    }

    pub(crate) fn put(&mut self, value: u32, count: u32) {
        self.acc |= (value as u64) << self.n;
        self.n += count;
        while self.n >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }

    /// A Huffman code, which is sent from its most significant bit.
    pub(crate) fn code(&mut self, code: u32, len: u32) {
        let reversed = code.reverse_bits() >> (32 - len);
        self.put(reversed, len);
    }

    pub(crate) fn finish(mut self) -> Vec<u8> {
        if self.n > 0 {
            self.out.push(self.acc as u8);
        }
        self.out
    }

    /// How many bits of the byte being filled are written: 0..=7.
    pub(crate) fn pending(&self) -> u32 {
        self.n
    }

    /// Zero bits up to the next whole byte.
    pub(crate) fn pad(&mut self) {
        if self.n > 0 {
            self.put(0, 8 - self.n);
        }
    }

    /// Whole bytes as they are, after `pad`.
    pub(crate) fn bytes(&mut self, bytes: &[u8]) {
        debug_assert_eq!(self.n, 0);
        self.out.extend_from_slice(bytes);
    }

    /// Moves the whole bytes written so far to the end of `out`. The bits
    /// of a byte that is not full yet stay.
    pub(crate) fn drain(&mut self, out: &mut Vec<u8>) {
        out.append(&mut self.out);
    }

    /// How many bytes there is room for before the next drain.
    #[cfg(test)]
    pub(crate) fn room(&self) -> usize {
        self.out.capacity()
    }
}

/// The fixed code of a literal or length symbol 0..=287.
fn fixed(symbol: u32) -> (u32, u32) {
    match symbol {
        0..=143 => (0x30 + symbol, 8),
        144..=255 => (0x190 + symbol - 144, 9),
        256..=279 => (symbol - 256, 7),
        _ => (0xC0 + symbol - 280, 8),
    }
}

/// The code of a length or distance: the last base not above it.
pub(crate) fn bucket(base: &[u16], value: usize) -> usize {
    base.iter().rposition(|&b| b as usize <= value).expect("lengths start at 3 and distances at 1")
}

fn hash(bytes: &[u8]) -> usize {
    let v = (bytes[0] as u32) << 16 | (bytes[1] as u32) << 8 | bytes[2] as u32;
    (v.wrapping_mul(0x9E37_79B1) >> (32 - HASH_BITS)) as usize
}

/// For each hash, the latest place it was seen, and for each place in the
/// window, the place before it with the same hash.
struct Chains {
    head: Vec<u32>,
    prev: Vec<u32>,
}

impl Chains {
    fn new() -> Chains {
        Chains { head: vec![NONE; 1 << HASH_BITS], prev: vec![NONE; WINDOW] }
    }

    fn insert(&mut self, data: &[u8], at: usize) {
        if at + MIN_MATCH <= data.len() {
            let h = hash(&data[at..]);
            self.prev[at % WINDOW] = self.head[h];
            self.head[h] = at as u32;
        }
    }

    /// The longest earlier repeat of the bytes at `at`: (length, distance).
    fn longest(&self, data: &[u8], at: usize) -> Option<(usize, usize)> {
        if at + MIN_MATCH > data.len() {
            return None;
        }
        let limit = (data.len() - at).min(MAX_MATCH);
        let mut best: Option<(usize, usize)> = None;
        let mut candidate = self.head[hash(&data[at..])];
        let mut tries = 0;
        while candidate != NONE && tries < MAX_CHAIN {
            let from = candidate as usize;
            let distance = at - from;
            if distance > WINDOW {
                break;
            }
            let len = data[from..from + limit].iter().zip(&data[at..at + limit]).take_while(|(a, b)| a == b).count();
            if len >= MIN_MATCH && best.is_none_or(|(l, _)| len > l) {
                best = Some((len, distance));
                if len == limit {
                    break;
                }
            }
            let next = self.prev[from % WINDOW];
            // Older places only: a slot reused for a newer place ends the chain.
            if next == NONE || next >= candidate {
                break;
            }
            candidate = next;
            tries += 1;
        }
        best
    }
}

/// The number of literal/length symbols (0..=285).
pub(crate) const NUM_LITLEN: usize = 286;
/// The number of distance symbols (0..=29).
pub(crate) const NUM_DIST: usize = 30;

/// The flag bit of a packed token: set for a match, clear for a literal.
const TOKEN_MATCH: u32 = 1 << 31;

/// Pack a literal byte into a token.
#[inline]
fn pack_literal(b: u8) -> u32 {
    b as u32
}

/// Pack a match of `len` bytes at `distance` back into a token. The length
/// 3..=258 fits in 8 bits after subtracting 3, and the distance 1..=32768
/// in 15 bits after subtracting 1; the flag bit tells them apart.
#[inline]
fn pack_match(len: usize, distance: usize) -> u32 {
    TOKEN_MATCH | ((len - MIN_MATCH) as u32) | (((distance - 1) as u32) << 8)
}

/// Whether a packed token is a match.
#[inline]
pub(crate) fn is_match(token: u32) -> bool {
    token & TOKEN_MATCH != 0
}

/// The literal byte of a packed token.
#[inline]
pub(crate) fn literal(token: u32) -> u8 {
    token as u8
}

/// The length of a match token.
#[inline]
pub(crate) fn match_len(token: u32) -> usize {
    (token & 0xFF) as usize + MIN_MATCH
}

/// The distance of a match token.
#[inline]
pub(crate) fn match_distance(token: u32) -> usize {
    ((token >> 8) & 0x7FFF) as usize + 1
}

/// All of `data` as packed tokens, in order. The hash chain runs as the
/// tokens are produced. The list uses at most 4 bytes per input byte: one
/// token per literal, and a match replaces at least 3 input bytes.
pub(crate) fn tokenize(data: &[u8]) -> Vec<u32> {
    let mut tokens = Vec::with_capacity(data.len());
    let mut chains = Chains::new();
    let mut at = 0;
    while at < data.len() {
        match chains.longest(data, at) {
            Some((len, distance)) => {
                tokens.push(pack_match(len, distance));
                for p in at..at + len {
                    chains.insert(data, p);
                }
                at += len;
            }
            None => {
                tokens.push(pack_literal(data[at]));
                chains.insert(data, at);
                at += 1;
            }
        }
    }
    tokens
}

/// How many times each literal/length and distance symbol appears in the
/// tokens: the input the dynamic code builder works from.
pub(crate) struct Frequencies {
    pub(crate) litlen: [u64; NUM_LITLEN],
    pub(crate) dist: [u64; NUM_DIST],
}

impl Frequencies {
    pub(crate) fn new() -> Frequencies {
        Frequencies { litlen: [0; NUM_LITLEN], dist: [0; NUM_DIST] }
    }

    pub(crate) fn count(&mut self, token: u32) {
        if is_match(token) {
            let len = match_len(token);
            let distance = match_distance(token);
            self.litlen[257 + bucket(&LENGTH_BASE, len)] += 1;
            self.dist[bucket(&DIST_BASE, distance)] += 1;
        } else {
            self.litlen[literal(token) as usize] += 1;
        }
    }
}

/// The number of bits the fixed-code block of these symbol counts needs:
/// the 3-bit header, each token's code and extra bits, and the
/// end-of-block symbol.
pub(crate) fn fixed_size_bits(freqs: &Frequencies) -> u64 {
    let mut bits = 3u64; // BFINAL and BTYPE
    for (s, &n) in freqs.litlen.iter().enumerate() {
        if n > 0 {
            let (_, len) = fixed(s as u32);
            bits += n * len as u64;
        }
    }
    // The length extra bits.
    for (l, &extra) in LENGTH_EXTRA.iter().enumerate() {
        bits += freqs.litlen[257 + l] * extra as u64;
    }
    // The distance codes are 5 bits each, plus their extra bits.
    for (d, &n) in freqs.dist.iter().enumerate() {
        if n > 0 {
            bits += n * (5 + DIST_EXTRA[d] as u64);
        }
    }
    // The end-of-block symbol.
    let (_, len) = fixed(256);
    bits += len as u64;
    bits
}

/// All of the tokens as one last block with the fixed codes.
fn fixed_block(tokens: &[u32]) -> Vec<u8> {
    let mut bits = Bits::new(tokens.len() / 2 + 8);
    fixed_into(&mut bits, tokens, true);
    bits.finish()
}

/// The tokens as one block with the fixed codes, after what `bits` holds.
pub(crate) fn fixed_into(bits: &mut Bits, tokens: &[u32], last: bool) {
    bits.put(u32::from(last), 1);
    bits.put(1, 2); // fixed codes
    for &token in tokens {
        if is_match(token) {
            let len = match_len(token);
            let distance = match_distance(token);
            let l = bucket(&LENGTH_BASE, len);
            let (code, bits_len) = fixed(257 + l as u32);
            bits.code(code, bits_len);
            bits.put((len - LENGTH_BASE[l] as usize) as u32, LENGTH_EXTRA[l] as u32);
            let d = bucket(&DIST_BASE, distance);
            bits.code(d as u32, 5);
            bits.put((distance - DIST_BASE[d] as usize) as u32, DIST_EXTRA[d] as u32);
        } else {
            let (code, bits_len) = fixed(literal(token) as u32);
            bits.code(code, bits_len);
        }
    }
    let (code, bits_len) = fixed(256);
    bits.code(code, bits_len);
}

/// `data` as stored blocks: each a 3-bit header, padding to a byte, the
/// length and its complement, then the bytes as they are.
fn stored_blocks(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 5 * (data.len() / MAX_STORED + 1));
    let mut pieces: Vec<&[u8]> = data.chunks(MAX_STORED).collect();
    if pieces.is_empty() {
        pieces.push(&[]);
    }
    let last = pieces.len() - 1;
    for (i, piece) in pieces.into_iter().enumerate() {
        out.push(u8::from(i == last)); // BFINAL, then BTYPE 00, then padding
        let len = piece.len() as u16;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(piece);
    }
    out
}

/// `data` as a raw DEFLATE stream (no zlib or gzip wrapper): the shortest
/// of stored blocks, one fixed-code block and one dynamic-code block. The
/// tokens are built once; the sizes of the fixed and dynamic forms are
/// worked out in bits from the symbol counts, and only the winning form is
/// written.
pub fn deflate(data: &[u8]) -> Vec<u8> {
    let tokens = tokenize(data);
    let mut freqs = Frequencies::new();
    for &token in &tokens {
        freqs.count(token);
    }
    let stored_len = data.len() + 5 * data.len().div_ceil(MAX_STORED).max(1);

    // The dynamic tables and the exact size of the dynamic block in bits.
    let tables = crate::dynamic::build_tables(&freqs);
    let dynamic_len = crate::dynamic::dynamic_size_bits(&tables, &freqs).div_ceil(8) as usize;
    let fixed_len = fixed_size_bits(&freqs).div_ceil(8) as usize;

    // When the dynamic block is shorter than both others, write only it.
    if dynamic_len < fixed_len && dynamic_len < stored_len {
        return crate::dynamic::dynamic_block(&tokens, &tables);
    }

    let fixed = fixed_block(&tokens);
    if fixed.len() <= stored_len { fixed } else { stored_blocks(data) }
}

/// The search of `tokenize` for input that comes a piece at a time: the
/// caller keeps the bytes and asks for one token after another. The places
/// before the one asked for go into the chains when their three bytes are
/// there, so a place near the end of one piece is found from the next.
pub(crate) struct Matcher {
    chains: Chains,
    /// The places before this one are in the chains.
    hashed: usize,
}

impl Matcher {
    pub(crate) fn new() -> Matcher {
        Matcher { chains: Chains { head: vec![NONE; 1 << HASH_BITS], prev: vec![NONE; WINDOW] }, hashed: 0 }
    }

    /// The token for the bytes of `data` at `at`, and how many bytes it
    /// covers. It is the token `tokenize(data)` has there when `data` ends
    /// where this one does or `MAX_MATCH` bytes or more after `at`, and the
    /// tokens before it were asked for in order.
    pub(crate) fn token(&mut self, data: &[u8], at: usize) -> (u32, usize) {
        while self.hashed < at && self.hashed + MIN_MATCH <= data.len() {
            self.chains.insert(data, self.hashed);
            self.hashed += 1;
        }
        match self.chains.longest(data, at) {
            Some((len, distance)) => (pack_match(len, distance), len),
            None => (pack_literal(data[at]), 1),
        }
    }

    /// Forgets the first `by` bytes of the data, a multiple of `WINDOW` and
    /// at least `WINDOW` before the next place asked for: every place is
    /// now `by` less, and those before the new start are gone.
    pub(crate) fn slide(&mut self, by: usize) {
        debug_assert_eq!(by % WINDOW, 0);
        self.hashed -= by;
        for place in self.chains.head.iter_mut().chain(self.chains.prev.iter_mut()) {
            if *place != NONE {
                *place = if (*place as usize) < by { NONE } else { *place - by as u32 };
            }
        }
    }
}
