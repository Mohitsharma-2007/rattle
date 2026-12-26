//! The DEFLATE decoder (RFC 1951): stored, fixed and dynamic blocks, read
//! from pieces of any size. Canonical codes are decoded a bit at a time
//! from their counts per length, as in Mark Adler's `puff`.
//!
//! Owns: `Inflater`, the state of one raw DEFLATE stream between two pieces
//! of input, and `inflate`, the whole-buffer function, which is a loop
//! around `Decoder`. Never absorbs: the gzip and zlib wrappers, the
//! checksums and the kept error, which are `decoder`.
//!
//! What it holds: a ring of 32 KiB that is both the window that distances
//! reach back into and the place where output waits until the caller takes
//! it, the code tables of the block being read, and a few numbers. Nothing
//! grows with the input or with the limit.
//!
//! The properties kept, tested in `decoder_tests.rs`:
//! - bits are taken from the input a byte at a time and only when a field
//!   needs them, so the machine never takes a byte past the end of the
//!   stream, and a field that is not all there yet takes nothing back out
//!   of the buffer;
//! - every check is made when its bits have been read, in the order of the
//!   stream, so the error is the same however the input is cut. One check
//!   waits for bytes it does not need: a stored block that would pass the
//!   limit is read to its end and dropped, and is `TooLarge` only then,
//!   because a stream that stops inside that block is `Truncated`;
//! - no more than `WINDOW` bytes of output wait in the ring: the machine
//!   stops decoding until some are taken;
//! - the codes of a block are read in two ways that answer alike: `run`
//!   a field at a time, which can stop anywhere, and `fast` with locals,
//!   which is used while at least eight bytes of the piece and room for
//!   the longest repeat are left, and gives back the bytes it took and did
//!   not use. A stream fed a byte at a time goes through the first only,
//!   and the tests compare the two.

use crate::decoder::{Decoder, Format};
use crate::{DIST_BASE, DIST_EXTRA, Error, LENGTH_BASE, LENGTH_EXTRA};

const MAX_BITS: usize = 15;
/// How far back a distance may reach, and the most output that waits.
pub(crate) const WINDOW: usize = 32 * 1024;
const MASK: usize = WINDOW - 1;
/// The most literal/length codes (fixed blocks name 288) and distance codes.
const MAX_LIT: usize = 288;
const MAX_DIST: usize = 30;
/// The longest repeat one code can say.
const MAX_MATCH: usize = 258;
/// How many bytes of a piece `fast` wants ahead of it: enough for the 48
/// bits that the longest length and distance take, with their extra bits.
const AHEAD: usize = 8;

/// The bits taken from the input and not used yet, lowest first.
struct Bits {
    buf: u32,
    count: u32,
}

impl Bits {
    /// The next `need` bits (at most 16), or `None` when the input ends
    /// before them: then the bytes taken stay here and nothing is used up.
    fn take(&mut self, input: &mut &[u8], need: u32) -> Option<u32> {
        while self.count < need {
            let (&byte, rest) = input.split_first()?;
            *input = rest;
            self.buf |= (byte as u32) << self.count;
            self.count += 8;
        }
        let value = self.buf & ((1u32 << need) - 1);
        self.buf >>= need;
        self.count -= need;
        Some(value)
    }
}

/// How far the walk down a code has come: kept when the input ends inside
/// a code, so that the next piece goes on from the same bit.
#[derive(Clone, Copy)]
struct Walk {
    code: i32,
    first: i32,
    index: i32,
    len: usize,
}

const START: Walk = Walk { code: 0, first: 0, index: 0, len: 1 };

/// A canonical Huffman code: how many codes of each length, and the
/// symbols in code order.
struct Huffman {
    count: [u16; MAX_BITS + 1],
    symbol: [u16; MAX_LIT],
}

impl Huffman {
    /// The code with these lengths (0: the symbol is not used). Refuses a
    /// table with more codes of some length than there is room for.
    fn new(lengths: &[u8]) -> Result<Huffman, Error> {
        let mut count = [0u16; MAX_BITS + 1];
        for &len in lengths {
            count[len as usize] += 1;
        }
        let mut left: i32 = 1;
        for &c in &count[1..] {
            left = (left << 1) - c as i32;
            if left < 0 {
                return Err(Error::Invalid);
            }
        }
        let mut offset = [0u16; MAX_BITS + 2];
        for len in 1..=MAX_BITS {
            offset[len + 1] = offset[len] + count[len];
        }
        let mut symbol = [0u16; MAX_LIT];
        for (s, &len) in lengths.iter().enumerate() {
            if len != 0 {
                symbol[offset[len as usize] as usize] = s as u16;
                offset[len as usize] += 1;
            }
        }
        Ok(Huffman { count, symbol })
    }

    /// The next symbol, or `None` when the input ends inside its code; the
    /// walk so far is kept in `walk`. A code of 15 bits that is not in the
    /// table is `Invalid`.
    fn decode(&self, bits: &mut Bits, walk: &mut Walk, input: &mut &[u8]) -> Result<Option<u16>, Error> {
        // At the start of a code, with two more bytes to look at, 15 bits
        // are in sight: find the code in them, then take only its bits.
        if walk.len == 1 && input.len() >= 2 {
            let ahead = bits.buf as u64 | (input[0] as u64) << bits.count | (input[1] as u64) << (bits.count + 8);
            let (symbol, used) = self.find(ahead).ok_or(Error::Invalid)?;
            bits.take(input, used);
            return Ok(Some(symbol as u16));
        }
        let Walk { mut code, mut first, mut index, mut len } = *walk;
        while len <= MAX_BITS {
            let Some(bit) = bits.take(input, 1) else {
                *walk = Walk { code, first, index, len };
                return Ok(None);
            };
            code |= bit as i32;
            let count = self.count[len] as i32;
            if code - count < first {
                *walk = START;
                return Ok(Some(self.symbol[(index + code - first) as usize]));
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
            len += 1;
        }
        Err(Error::Invalid)
    }

    /// The symbol whose code starts `bits`, lowest bit first, and the
    /// length of that code: `decode` for a caller that has 15 bits ready.
    fn find(&self, mut bits: u64) -> Option<(usize, u32)> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..=MAX_BITS {
            code |= (bits & 1) as i32;
            bits >>= 1;
            let count = self.count[len] as i32;
            if code - count < first {
                return Some((self.symbol[(index + code - first) as usize] as usize, len as u32));
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        None
    }
}

const NO_CODES: Huffman = Huffman { count: [0; MAX_BITS + 1], symbol: [0; MAX_LIT] };

fn fixed() -> (Huffman, Huffman) {
    let mut lengths = [0u8; MAX_LIT];
    lengths[..144].fill(8);
    lengths[144..256].fill(9);
    lengths[256..280].fill(7);
    lengths[280..].fill(8);
    let lit = Huffman::new(&lengths).expect("the fixed code is complete");
    let dist = Huffman::new(&[5u8; MAX_DIST]).expect("the fixed code fits");
    (lit, dist)
}

/// The order code length codes are sent in (RFC 1951 section 3.2.7).
const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

/// Where in the stream the machine is. Each state is left only when all
/// the bits it needs have come.
#[derive(Clone, Copy)]
enum State {
    /// The three bits that start a block.
    Block,
    /// The length of a stored block and its complement: `have` of 4 bytes.
    StoredHead { have: usize, head: [u8; 4] },
    /// This many bytes of a stored block are still to be copied.
    Stored(usize),
    /// This many bytes of a stored block that passes the limit are still
    /// to be read and dropped, before `TooLarge`.
    Dropped(usize),
    /// The three counts that start a dynamic block.
    Counts,
    /// The lengths of the code length code: `at` of `ncode` are read.
    CodeLengths { at: usize },
    /// The code lengths of both codes: `self.have` of them are read.
    Lengths,
    /// The extra bits of the repeat symbol 16, 17 or 18.
    Repeat(u16),
    /// A literal, a length or the end of the block.
    Symbol,
    /// The extra bits of length code `257 + l`.
    LengthExtra(usize),
    /// The distance code of a repeat of `len` bytes.
    Distance { len: usize },
    /// The extra bits of distance code `d`.
    DistanceExtra { len: usize, d: usize },
    /// `len` bytes from `distance` back are still to be copied.
    Copy { len: usize, distance: usize },
    /// The last block has ended.
    End,
}

/// One raw DEFLATE stream being read. See the module doc.
pub(crate) struct Inflater {
    state: State,
    bits: Bits,
    walk: Walk,
    /// Whether the block being read is the last.
    last: bool,
    lit: Huffman,
    dist: Huffman,
    /// The code length code of a dynamic block, while its lengths are read.
    lencode: Huffman,
    nlen: usize,
    ndist: usize,
    ncode: usize,
    /// The code lengths of a dynamic block: the first 19 hold the code
    /// length code's own lengths while those are read.
    lengths: [u8; MAX_LIT + MAX_DIST],
    have: usize,
    ring: Vec<u8>,
    /// Where the next byte goes in the ring.
    at: usize,
    /// How many bytes before `at` have not been taken yet.
    waiting: usize,
    /// How many bytes this stream has given, up to `WINDOW`: how far back
    /// a distance may reach.
    history: usize,
}

impl Inflater {
    pub(crate) fn new() -> Inflater {
        Inflater {
            state: State::Block,
            bits: Bits { buf: 0, count: 0 },
            walk: START,
            last: false,
            lit: NO_CODES,
            dist: NO_CODES,
            lencode: NO_CODES,
            nlen: 0,
            ndist: 0,
            ncode: 0,
            lengths: [0; MAX_LIT + MAX_DIST],
            have: 0,
            ring: vec![0; WINDOW],
            at: 0,
            waiting: 0,
            history: 0,
        }
    }

    /// Makes the machine ready for another stream, as the next gzip member
    /// is: nothing of the stream before it can be reached by a distance.
    /// Call it only when nothing waits.
    pub(crate) fn restart(&mut self) {
        self.state = State::Block;
        self.bits = Bits { buf: 0, count: 0 };
        self.walk = START;
        self.last = false;
        self.history = 0;
    }

    /// Whether the last block has ended.
    pub(crate) fn is_end(&self) -> bool {
        matches!(self.state, State::End)
    }

    /// Whether the input so far ends a block exactly at the end of a byte,
    /// as it does after the empty stored block of a sync flush.
    pub(crate) fn between_blocks(&self) -> bool {
        matches!(self.state, State::Block) && self.bits.count == 0
    }

    /// How many bytes of output wait to be taken.
    pub(crate) fn waiting(&self) -> usize {
        self.waiting
    }

    /// Moves waiting output to the front of `output`, oldest first, and
    /// returns how many bytes that was.
    pub(crate) fn take(&mut self, output: &mut [u8]) -> usize {
        let n = self.waiting.min(output.len());
        let from = self.at.wrapping_sub(self.waiting) & MASK;
        let first = n.min(WINDOW - from);
        output[..first].copy_from_slice(&self.ring[from..from + first]);
        output[first..n].copy_from_slice(&self.ring[..n - first]);
        self.waiting -= n;
        n
    }

    fn put(&mut self, byte: u8) {
        self.ring[self.at] = byte;
        self.at = (self.at + 1) & MASK;
        self.waiting += 1;
        self.history = (self.history + 1).min(WINDOW);
    }

    /// Reads from the front of `input`, which it moves forward, and decodes
    /// into the ring. `left` is how many more bytes of output the limit
    /// allows, and is counted down. It returns when the input is used up,
    /// when `WINDOW` bytes wait, or at the end of the stream, which
    /// `is_end` tells.
    pub(crate) fn run(&mut self, input: &mut &[u8], left: &mut usize) -> Result<(), Error> {
        loop {
            match self.state {
                State::Block => {
                    let Some(head) = self.bits.take(input, 3) else { return Ok(()) };
                    self.last = head & 1 == 1;
                    self.state = match head >> 1 {
                        0 => {
                            // The rest of the current byte is padding.
                            self.bits = Bits { buf: 0, count: 0 };
                            State::StoredHead { have: 0, head: [0; 4] }
                        }
                        1 => {
                            let (lit, dist) = fixed();
                            self.lit = lit;
                            self.dist = dist;
                            State::Symbol
                        }
                        2 => State::Counts,
                        _ => return Err(Error::Invalid),
                    };
                }
                State::StoredHead { mut have, mut head } => {
                    let n = (4 - have).min(input.len());
                    head[have..have + n].copy_from_slice(&input[..n]);
                    *input = &input[n..];
                    have += n;
                    if have < 4 {
                        self.state = State::StoredHead { have, head };
                        return Ok(());
                    }
                    let len = u16::from_le_bytes([head[0], head[1]]);
                    let nlen = u16::from_le_bytes([head[2], head[3]]);
                    if len != !nlen {
                        return Err(Error::Invalid);
                    }
                    // Over the limit: the old whole-buffer reader said
                    // `Truncated` when the block's bytes were not all there,
                    // so the block is read to its end before the answer.
                    self.state = if len as usize > *left { State::Dropped(len as usize) } else { State::Stored(len as usize) };
                }
                State::Stored(len) => {
                    if len == 0 {
                        self.state = self.after_block();
                        continue;
                    }
                    let n = len.min(input.len()).min(WINDOW - self.waiting);
                    if n == 0 {
                        return Ok(());
                    }
                    let first = n.min(WINDOW - self.at);
                    self.ring[self.at..self.at + first].copy_from_slice(&input[..first]);
                    self.ring[..n - first].copy_from_slice(&input[first..n]);
                    *input = &input[n..];
                    self.at = (self.at + n) & MASK;
                    self.waiting += n;
                    self.history = (self.history + n).min(WINDOW);
                    *left -= n;
                    self.state = State::Stored(len - n);
                }
                State::Dropped(len) => {
                    let n = len.min(input.len());
                    *input = &input[n..];
                    if n < len {
                        self.state = State::Dropped(len - n);
                        return Ok(());
                    }
                    return Err(Error::TooLarge);
                }
                State::Counts => {
                    let Some(counts) = self.bits.take(input, 14) else { return Ok(()) };
                    self.nlen = (counts & 31) as usize + 257;
                    self.ndist = (counts >> 5 & 31) as usize + 1;
                    self.ncode = (counts >> 10) as usize + 4;
                    if self.nlen > 286 || self.ndist > MAX_DIST {
                        return Err(Error::Invalid);
                    }
                    self.lengths[..19].fill(0);
                    self.state = State::CodeLengths { at: 0 };
                }
                State::CodeLengths { at } => {
                    if at < self.ncode {
                        let Some(len) = self.bits.take(input, 3) else { return Ok(()) };
                        self.lengths[ORDER[at]] = len as u8;
                        self.state = State::CodeLengths { at: at + 1 };
                    } else {
                        self.lencode = Huffman::new(&self.lengths[..19])?;
                        self.have = 0;
                        self.state = State::Lengths;
                    }
                }
                State::Lengths => {
                    if self.have < self.nlen + self.ndist {
                        let Some(symbol) = self.lencode.decode(&mut self.bits, &mut self.walk, input)? else {
                            return Ok(());
                        };
                        match symbol {
                            0..=15 => {
                                self.lengths[self.have] = symbol as u8;
                                self.have += 1;
                            }
                            // A repeat of the length before, which there must be.
                            16 if self.have == 0 => return Err(Error::Invalid),
                            16..=18 => self.state = State::Repeat(symbol),
                            _ => return Err(Error::Invalid),
                        }
                    } else {
                        // A block must be able to end.
                        if self.lengths[256] == 0 {
                            return Err(Error::Invalid);
                        }
                        self.lit = Huffman::new(&self.lengths[..self.nlen])?;
                        self.dist = Huffman::new(&self.lengths[self.nlen..self.nlen + self.ndist])?;
                        self.state = State::Symbol;
                    }
                }
                State::Repeat(symbol) => {
                    let (extra, base) = match symbol {
                        16 => (2, 3),
                        17 => (3, 3),
                        _ => (7, 11),
                    };
                    let Some(more) = self.bits.take(input, extra) else { return Ok(()) };
                    let times = base + more as usize;
                    let value = if symbol == 16 { self.lengths[self.have - 1] } else { 0 };
                    if self.have + times > self.nlen + self.ndist {
                        return Err(Error::Invalid);
                    }
                    self.lengths[self.have..self.have + times].fill(value);
                    self.have += times;
                    self.state = State::Lengths;
                }
                State::Symbol => {
                    // Not inside a code, and input and room to spare.
                    if self.walk.len == 1 && input.len() >= AHEAD && WINDOW - self.waiting >= MAX_MATCH {
                        if self.fast(input, left)? {
                            self.state = self.after_block();
                            continue;
                        }
                    }
                    if self.waiting == WINDOW {
                        return Ok(());
                    }
                    let Some(symbol) = self.lit.decode(&mut self.bits, &mut self.walk, input)? else { return Ok(()) };
                    let symbol = symbol as usize;
                    if symbol < 256 {
                        if *left == 0 {
                            return Err(Error::TooLarge);
                        }
                        *left -= 1;
                        self.put(symbol as u8);
                    } else if symbol == 256 {
                        self.state = self.after_block();
                    } else {
                        let l = symbol - 257;
                        if l >= LENGTH_BASE.len() {
                            return Err(Error::Invalid);
                        }
                        self.state = State::LengthExtra(l);
                    }
                }
                State::LengthExtra(l) => {
                    let Some(extra) = self.bits.take(input, LENGTH_EXTRA[l] as u32) else { return Ok(()) };
                    self.state = State::Distance { len: LENGTH_BASE[l] as usize + extra as usize };
                }
                State::Distance { len } => {
                    let Some(d) = self.dist.decode(&mut self.bits, &mut self.walk, input)? else { return Ok(()) };
                    let d = d as usize;
                    if d >= DIST_BASE.len() {
                        return Err(Error::Invalid);
                    }
                    self.state = State::DistanceExtra { len, d };
                }
                State::DistanceExtra { len, d } => {
                    let Some(extra) = self.bits.take(input, DIST_EXTRA[d] as u32) else { return Ok(()) };
                    let distance = DIST_BASE[d] as usize + extra as usize;
                    if distance > self.history {
                        return Err(Error::Distance);
                    }
                    if len > *left {
                        return Err(Error::TooLarge);
                    }
                    *left -= len;
                    self.state = State::Copy { len, distance };
                }
                State::Copy { len, distance } => {
                    let n = len.min(WINDOW - self.waiting);
                    for _ in 0..n {
                        let byte = self.ring[self.at.wrapping_sub(distance) & MASK];
                        self.ring[self.at] = byte;
                        self.at = (self.at + 1) & MASK;
                    }
                    self.waiting += n;
                    self.history = (self.history + n).min(WINDOW);
                    if n < len {
                        self.state = State::Copy { len: len - n, distance };
                        return Ok(());
                    }
                    self.state = State::Symbol;
                }
                State::End => return Ok(()),
            }
        }
    }

    /// The codes of a block, as the states from `Symbol` to `Copy` read
    /// them, for as long as `AHEAD` bytes of `input` and room for the
    /// longest repeat are left. `true`: the block has ended. Whole bytes
    /// it took and did not use go back to `input`, so that it has taken
    /// just the bytes that `run` would have. Call it between two codes.
    fn fast(&mut self, input: &mut &[u8], left: &mut usize) -> Result<bool, Error> {
        let data = *input;
        let mut pos = 0;
        // Fewer than eight bits are here, so every byte given back below
        // is one that this call took from `data`.
        let (mut buf, mut count) = (self.bits.buf as u64, self.bits.count);
        let (mut at, mut made, mut history) = (self.at, 0, self.history);
        let answer = loop {
            if data.len() - pos < AHEAD || WINDOW - self.waiting - made < MAX_MATCH {
                break Ok(false);
            }
            while count <= 56 {
                buf |= (data[pos] as u64) << count;
                pos += 1;
                count += 8;
            }
            let Some((symbol, used)) = self.lit.find(buf) else { break Err(Error::Invalid) };
            buf >>= used;
            count -= used;
            if symbol < 256 {
                if *left == 0 {
                    break Err(Error::TooLarge);
                }
                *left -= 1;
                self.ring[at] = symbol as u8;
                at = (at + 1) & MASK;
                made += 1;
                history += 1;
                continue;
            }
            if symbol == 256 {
                break Ok(true);
            }
            let l = symbol - 257;
            if l >= LENGTH_BASE.len() {
                break Err(Error::Invalid);
            }
            let extra = LENGTH_EXTRA[l] as u32;
            let len = LENGTH_BASE[l] as usize + (buf & ((1 << extra) - 1)) as usize;
            buf >>= extra;
            count -= extra;
            let Some((d, used)) = self.dist.find(buf) else { break Err(Error::Invalid) };
            buf >>= used;
            count -= used;
            if d >= DIST_BASE.len() {
                break Err(Error::Invalid);
            }
            let extra = DIST_EXTRA[d] as u32;
            let distance = DIST_BASE[d] as usize + (buf & ((1 << extra) - 1)) as usize;
            buf >>= extra;
            count -= extra;
            if distance > history.min(WINDOW) {
                break Err(Error::Distance);
            }
            if len > *left {
                break Err(Error::TooLarge);
            }
            *left -= len;
            for _ in 0..len {
                self.ring[at] = self.ring[at.wrapping_sub(distance) & MASK];
                at = (at + 1) & MASK;
            }
            made += len;
            history += len;
        };
        // What was decoded before an error is given out before it, too.
        let back = (count / 8) as usize;
        count -= 8 * back as u32;
        self.bits = Bits { buf: (buf & ((1 << count) - 1)) as u32, count };
        *input = &data[pos - back..];
        self.at = at;
        self.waiting += made;
        self.history = history.min(WINDOW);
        answer
    }

    fn after_block(&self) -> State {
        if self.last { State::End } else { State::Block }
    }
}

/// Decodes a whole raw DEFLATE stream, refusing an output longer than `max`
/// bytes and bytes after the last block.
pub fn inflate(data: &[u8], max: usize) -> Result<Vec<u8>, Error> {
    Decoder::new(Format::Deflate, max).all(data)
}
