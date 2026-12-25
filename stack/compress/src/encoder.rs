//! Compression a piece at a time: `Encoder` takes the input in pieces of
//! any size and adds raw DEFLATE, a zlib stream or one gzip member to the
//! caller's `Vec` as it goes. See issue #1772.
//!
//! ```text
//! let mut encoder = Encoder::new(Format::Gzip);
//! encoder.feed(first, &mut out);
//! encoder.feed(second, &mut out);
//! encoder.finish(&mut out);
//! ```
//!
//! Owns: `Encoder`: the bytes kept for the search, the cut into blocks, the
//! flush, and the gzip and zlib header and trailer. The search and the
//! three ways to write a block are those of `deflate` (`deflate::Matcher`,
//! `fixed_into`, `dynamic_into`). Never absorbs: writing to a file or a
//! socket, which is the caller, and the whole-buffer functions `deflate`,
//! `gzip` and `zlib`, which give the bytes they always gave.
//!
//! The properties kept, tested in `encoder_tests.rs`:
//! - the output does not depend on how the input is cut into calls of
//!   `feed`, down to one byte: only the bytes and the places of the flushes
//!   count. A token is chosen when the 258 bytes a repeat can cover are
//!   there, or at a flush or the end, and a block is cut by its place in
//!   the input, never by the call;
//! - `Decoder` and the whole-buffer functions read every stream back to the
//!   bytes that were fed, and so do zlib and gzip (checked outside the
//!   tests; the streams they read are pinned there);
//! - after `flush` everything fed so far is in the output, which ends at a
//!   whole byte with `00 00 ff ff`, the empty stored block of zlib's
//!   `Z_SYNC_FLUSH`: a reader that has those bytes has all the input so
//!   far. A flush with nothing new since the last one writes that empty
//!   block again, five bytes; it is still a valid stream;
//! - `finish` takes the encoder, so a second `finish` and a `feed` after it
//!   do not compile. A stream that was fed nothing is a valid empty one
//!   (`03 00` for raw DEFLATE);
//! - an input of at most 65 535 bytes with no flush is one block, and the
//!   bytes are those of `deflate`, `zlib` or `gzip`. A longer one is cut
//!   into blocks of at most 65 535 input bytes, each in the shortest of the
//!   three forms, so it is not the one block `deflate` writes;
//! - the encoder holds at most `HELD` bytes of input (the 32 KiB a repeat
//!   may reach back, the open block and what waits for its 258 bytes), one
//!   token of 4 bytes for each byte of the open block, the chains of the
//!   search (256 KiB, from the start) and the bytes of the one block being
//!   written: under 800 KiB whatever is fed, and under 400 KiB for a
//!   stream of short messages that are flushed one by one.
//!
//! A stream that is kept open over many messages, each ended by `flush`,
//! is what permessage-deflate (RFC 7692) wants: a later message may repeat
//! bytes of an earlier one.
//!
//! # The length of the output tells what repeats
//!
//! Bytes that repeat earlier ones of the same stream come out shorter. So
//! do not put a secret (a cookie, a token) and bytes that somebody else
//! chooses through one `Encoder` when that somebody can see how long the
//! output is, encrypted or not: they can guess the secret a piece at a time
//! (CRIME, BREACH). Give such data an encoder of its own, or do not
//! compress it.

use crate::crc32;
use crate::decoder::Format;
use crate::deflate::{Bits, Frequencies, MAX_MATCH, MAX_STORED, Matcher, WINDOW, fixed_into, fixed_size_bits};
use crate::dynamic::{build_tables, dynamic_into, dynamic_size_bits};
use crate::zlib;

/// The most input bytes the encoder holds at once.
pub const HELD: usize = 4 * WINDOW;

/// A compressor that is fed its input a piece at a time.
pub struct Encoder {
    format: Format,
    /// Whether the header of the format is written.
    started: bool,
    matcher: Matcher,
    /// The input the search may still look at: the bytes of the open block,
    /// those up to `WINDOW` before the next token, and those after it.
    data: Vec<u8>,
    /// Where the open block starts in `data`.
    start: usize,
    /// Where the next token starts in `data`.
    at: usize,
    /// The tokens of the open block: those of `data[start..at]`.
    tokens: Vec<u32>,
    bits: Bits,
    /// The Adler-32 or the CRC-32 of the input so far.
    sum: u32,
    /// The length of the input so far, mod 2^32, as gzip counts it.
    length: u32,
}

/// Room in `list` for `more` items, at most `most` in all: twice what it
/// had when that is enough, so a long input does not grow it byte by byte
/// and a short one does not pay for a long one.
fn room<T>(list: &mut Vec<T>, more: usize, most: usize) {
    let want = list.len() + more;
    if want > list.capacity() {
        let capacity = want.max(2 * list.capacity()).min(most);
        list.reserve_exact(capacity - list.len());
    }
}

impl Encoder {
    /// An encoder for one stream of `format`.
    pub fn new(format: Format) -> Encoder {
        Encoder {
            format,
            started: false,
            matcher: Matcher::new(),
            data: Vec::new(),
            start: 0,
            at: 0,
            tokens: Vec::new(),
            bits: Bits::new(0),
            sum: if format == Format::Zlib { 1 } else { 0 },
            length: 0,
        }
    }

    /// Takes all of `input` and adds to `out` the bytes that are ready:
    /// often none, since up to a block of input waits inside.
    pub fn feed(&mut self, input: &[u8], out: &mut Vec<u8>) {
        self.head(out);
        match self.format {
            Format::Deflate => {}
            Format::Zlib => self.sum = zlib::update(self.sum, input),
            Format::Gzip => self.sum = crc32::update(self.sum, input),
        }
        self.length = self.length.wrapping_add(input.len() as u32);
        let mut rest = input;
        while !rest.is_empty() {
            self.slide();
            let (now, later) = rest.split_at(rest.len().min(HELD - self.data.len()));
            room(&mut self.data, now.len(), HELD);
            self.data.extend_from_slice(now);
            rest = later;
            self.run(MAX_MATCH, out);
        }
    }

    /// Adds to `out` all that was fed so far, ended at a whole byte by an
    /// empty stored block (`00 00 ff ff`). The stream goes on after it.
    pub fn flush(&mut self, out: &mut Vec<u8>) {
        self.head(out);
        self.run(1, out);
        if !self.tokens.is_empty() {
            self.block(false, out);
        }
        self.bits.put(0, 3); // not the last block, stored
        self.bits.pad();
        self.bits.bytes(&[0x00, 0x00, 0xFF, 0xFF]);
        self.bits.drain(out);
    }

    /// Adds the rest of the stream to `out`: what waited, the last block
    /// and the trailer of the format.
    pub fn finish(mut self, out: &mut Vec<u8>) {
        self.head(out);
        self.run(1, out);
        self.block(true, out);
        self.bits.pad();
        self.bits.drain(out);
        match self.format {
            Format::Deflate => {}
            Format::Zlib => out.extend_from_slice(&self.sum.to_be_bytes()),
            Format::Gzip => {
                out.extend_from_slice(&self.sum.to_le_bytes());
                out.extend_from_slice(&self.length.to_le_bytes());
            }
        }
    }

    /// The header of the format, before anything else.
    fn head(&mut self, out: &mut Vec<u8>) {
        if !self.started {
            self.started = true;
            match self.format {
                Format::Deflate => {}
                // The headers `zlib` and `gzip` write.
                Format::Zlib => out.extend_from_slice(&[0x78, 0x9C]),
                Format::Gzip => out.extend_from_slice(&[0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 255]),
            }
        }
    }

    /// Drops the bytes at the front of `data` that neither the open block
    /// nor a repeat can need, in whole windows, so the places the chains
    /// remember stay where they are.
    fn slide(&mut self) {
        let free = self.start.min(self.at.saturating_sub(WINDOW));
        let by = free / WINDOW * WINDOW;
        if by > 0 {
            self.data.drain(..by);
            self.start -= by;
            self.at -= by;
            self.matcher.slide(by);
        }
    }

    /// Makes tokens while `ahead` bytes or more are left after the place of
    /// the next one, and writes a block when the next token would take it
    /// over what one stored block holds.
    fn run(&mut self, ahead: usize, out: &mut Vec<u8>) {
        while self.data.len() - self.at >= ahead {
            let (token, len) = self.matcher.token(&self.data, self.at);
            if self.at + len - self.start > MAX_STORED {
                self.block(false, out);
            }
            room(&mut self.tokens, 1, MAX_STORED);
            self.tokens.push(token);
            self.at += len;
        }
    }

    /// Writes the open block in the form that ends at the earliest byte,
    /// as `deflate` chooses: dynamic codes when they beat both others, else
    /// the fixed codes unless the bytes as they are take less.
    fn block(&mut self, last: bool, out: &mut Vec<u8>) {
        let bytes = &self.data[self.start..self.at];
        let mut freqs = Frequencies::new();
        for &token in &self.tokens {
            freqs.count(token);
        }
        let tables = build_tables(&freqs);
        let before = self.bits.pending() as u64;
        let dynamic_end = (before + dynamic_size_bits(&tables, &freqs)).div_ceil(8);
        let fixed_end = (before + fixed_size_bits(&freqs)).div_ceil(8);
        let stored_end = (before + 3).div_ceil(8) + 4 + bytes.len() as u64;
        if dynamic_end < fixed_end && dynamic_end < stored_end {
            dynamic_into(&mut self.bits, &self.tokens, &tables, last);
        } else if fixed_end <= stored_end {
            fixed_into(&mut self.bits, &self.tokens, last);
        } else {
            self.bits.put(u32::from(last), 3); // stored
            self.bits.pad();
            let len = bytes.len() as u16;
            self.bits.bytes(&len.to_le_bytes());
            self.bits.bytes(&(!len).to_le_bytes());
            self.bits.bytes(bytes);
        }
        self.bits.drain(out);
        self.tokens.clear();
        self.start = self.at;
    }

    /// How many bytes of input, tokens and written bytes the encoder has
    /// room for in its lists: all it holds apart from the chains.
    #[cfg(test)]
    pub(crate) fn held(&self) -> (usize, usize, usize) {
        (self.data.capacity(), self.tokens.capacity(), self.bits.room())
    }
}
