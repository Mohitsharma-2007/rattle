//! Decompression a piece at a time: `Decoder` reads raw DEFLATE, a zlib
//! stream or a series of gzip members from pieces of input of any size and
//! writes the output into the caller's buffer as it comes. See issue #1772.
//!
//! # The bytes are not checked until `finish` says so
//!
//! `gunzip` and `unzlib` give no byte of a stream whose CRC-32, length or
//! Adler-32 is wrong. A `Decoder` cannot promise that: the check is at the
//! end of the stream, and by then the bytes before it have been given out.
//! **Treat every byte that `feed` wrote as unchecked until `finish` has
//! returned `Ok`**, and undo what was done with them when `feed` or
//! `finish` returns an error. A caller that cannot undo (it has already
//! run, shown or forwarded the bytes) must use the whole-buffer functions.
//!
//! Owns: `Decoder` and `Format`: the gzip and zlib headers and trailers
//! around `inflate::Inflater`, the checksums, the limit on the output and
//! the error that is kept. `inflate`, `gunzip` and `unzlib` are `all`, a
//! loop around `feed`, so there is one decoder. Never absorbs: reading a
//! file or a socket, which is the caller.
//!
//! The properties kept, tested in `decoder_tests.rs`:
//! - however the input is cut, down to one byte, and whatever the size of
//!   the output buffer, the bytes written and the answer at the end are
//!   those of the whole-buffer function: the same bytes, or the same error;
//! - an error is given only after every byte decoded before it has been
//!   written out, and never by a call that wrote bytes, so the bytes given
//!   before an error do not depend on the cut either;
//! - after an error, `feed` and `finish` repeat it;
//! - the limit `max` is on all the output together, over all gzip members;
//! - the decoder holds a window of 32 KiB, the code tables and a few
//!   numbers, whatever `max` is; no more than 32 KiB of output waits inside
//!   it, and output only ever goes to the caller's buffer, so a small input
//!   that expands a million times is given in pieces of the caller's size;
//! - a stream that stops in the middle is `Truncated` from `finish`, and
//!   `is_done` is false before that;
//! - raw DEFLATE and zlib stop at the last byte of the stream, and `feed`
//!   says how many bytes of the piece it used; a non-empty piece after that
//!   is `Trailing`. gzip reads on into the next member (RFC 1952 section
//!   2.2), and bytes that do not start one are `Trailing`.

use crate::Error;
use crate::crc32;
use crate::inflate::{Inflater, WINDOW};
use crate::zlib;

const MAGIC: [u8; 2] = [0x1F, 0x8B];
/// The method both wrappers name: DEFLATE.
const DEFLATE: u8 = 8;
const FHCRC: u8 = 2;
const FEXTRA: u8 = 4;
const FNAME: u8 = 8;
const FCOMMENT: u8 = 16;
const RESERVED: u8 = 0xE0;
/// The flag bit of a zlib header that says a preset dictionary follows.
const FDICT: u8 = 0x20;

/// What is around the DEFLATE stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// Nothing: raw DEFLATE (RFC 1951), as `inflate` reads.
    Deflate,
    /// One zlib stream (RFC 1950), as `unzlib` reads.
    Zlib,
    /// A series of gzip members (RFC 1952), as `gunzip` reads.
    Gzip,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// The two bytes of a zlib header.
    ZlibHead,
    /// The ten bytes that start a gzip member.
    GzipHead,
    /// The two bytes that give the length of the extra field.
    ExtraLength,
    /// This many bytes of the extra field are still to be passed over.
    Extra(usize),
    /// The file name, up to its zero byte.
    Name,
    /// The comment, up to its zero byte.
    Comment,
    /// The two bytes of the header's CRC.
    HeadCheck,
    /// The DEFLATE stream.
    Body,
    /// The Adler-32 after a zlib stream.
    ZlibTrailer,
    /// The CRC-32 and the length after a gzip member.
    GzipTrailer,
    /// After a gzip member: the end, or the two bytes that start the next.
    Between,
    /// After raw DEFLATE or a zlib stream: nothing may follow.
    Done,
}

/// Reads one stream from pieces. See the module doc, and above all its
/// first section: what `feed` writes is unchecked until `finish` is `Ok`.
pub struct Decoder {
    format: Format,
    state: State,
    /// The error that every later call repeats.
    error: Option<Error>,
    inflater: Inflater,
    /// How many more bytes of output the limit allows.
    left: usize,
    /// A header or trailer field being gathered: `have` of its bytes.
    held: [u8; 10],
    have: usize,
    /// The flags of the gzip member being read.
    flags: u8,
    /// The CRC-32 of the gzip header so far.
    head_crc: u32,
    /// The CRC-32 or the Adler-32 of the output given so far, and its
    /// length mod 2^32: of this gzip member, or of the zlib stream.
    sum: u32,
    length: u32,
}

impl Decoder {
    /// A decoder for one stream of `format`, which refuses more than `max`
    /// bytes of output in all, for as long as the decoder lives: there is
    /// no limit for a part of the stream.
    pub fn new(format: Format, max: usize) -> Decoder {
        let (state, sum) = match format {
            Format::Deflate => (State::Body, 0),
            Format::Zlib => (State::ZlibHead, 1),
            Format::Gzip => (State::GzipHead, 0),
        };
        Decoder {
            format,
            state,
            error: None,
            inflater: Inflater::new(),
            left: max,
            held: [0; 10],
            have: 0,
            flags: 0,
            head_crc: 0,
            sum,
            length: 0,
        }
    }

    /// Takes bytes from the front of `input`, writes output to the front
    /// of `output`, and returns how many bytes it took and how many it
    /// wrote. **The bytes written are unchecked until `finish` returns
    /// `Ok`**: a wrong checksum is only found at the end of the stream.
    ///
    /// It stops when output waits that `output` has no room for, when
    /// `input` is used up, or at the end of a raw DEFLATE or zlib stream,
    /// which may be before the end of `input`. (It may read on a little
    /// after `output` is full: up to a window of output waits inside.) Call
    /// it again with the rest, and with an empty `input` to get output that
    /// still waits: all of it has been given when a call writes less than
    /// `output` holds. A call with bytes in `input` and room in `output`
    /// always takes or writes something, or fails; a call with no room
    /// while output waits does nothing, so give it room.
    ///
    /// When the input has ended, call `finish`: a loop that waits for
    /// `is_done` never ends on a stream that was cut short. And bound the
    /// input yourself, in bytes or in time: a header's file name, or blocks
    /// and gzip members that hold nothing, may go on for as long as the
    /// sender likes without a byte of output, which `max` does not count.
    ///
    /// After an `Err` the decoder repeats that error and takes nothing. An
    /// error is never returned by a call that wrote bytes: it comes from
    /// the next call. How many bytes the call before it took says nothing
    /// about where in the input the fault is.
    pub fn feed(&mut self, input: &[u8], output: &mut [u8]) -> Result<(usize, usize), Error> {
        let mut rest = input;
        let mut written = 0;
        loop {
            let n = self.inflater.take(&mut output[written..]);
            self.add(&output[written..written + n]);
            written += n;
            let used = input.len() - rest.len();
            if self.inflater.waiting() > 0 {
                return Ok((used, written));
            }
            // Everything decoded before the error has been given by now.
            if let Some(error) = self.error {
                return if written > 0 { Ok((used, written)) } else { Err(error) };
            }
            match self.step(&mut rest, used == 0 && written == 0) {
                Ok(true) => {}
                Ok(false) => return Ok((input.len() - rest.len(), written)),
                Err(error) => self.error = Some(error),
            }
        }
    }

    /// Whether a whole stream has been read and all its output taken, so
    /// that `finish` would return `Ok`. For gzip that is after any member.
    pub fn is_done(&self) -> bool {
        let ended = match self.state {
            State::Done => true,
            State::Between => self.have == 0,
            _ => false,
        };
        ended && self.error.is_none() && self.inflater.waiting() == 0
    }

    /// Says that the input has ended. `Ok` only if `is_done`: then, and
    /// only then, the bytes that `feed` wrote are the stream's, checked.
    /// A stream that stopped in the middle is `Truncated`, a first byte of
    /// a gzip magic number and no second is `Trailing`, and after an
    /// earlier error it is that error. Output that still waits counts as a
    /// stream that stopped, and that answer stays: take all of it with
    /// `feed` first. For raw DEFLATE and zlib, `Ok` says nothing about
    /// bytes of the last piece that `feed` did not take: they are not part
    /// of the stream, and it is the caller who knows whether any may follow.
    pub fn finish(&mut self) -> Result<(), Error> {
        if let Some(error) = self.error {
            return Err(error);
        }
        if self.is_done() {
            return Ok(());
        }
        let error = if self.state == State::Between { Error::Trailing } else { Error::Truncated };
        self.error = Some(error);
        Err(error)
    }

    /// Whether the input so far ends a block of the DEFLATE stream exactly
    /// at the end of a byte and no output waits. That is so after the
    /// empty stored block of a sync flush (`00 00 ff ff`), where a sender
    /// that keeps the stream open ends a message (RFC 7692 section 7.2.1),
    /// and also before the first block and after any other block that
    /// happens to end with a byte: it says that nothing is cut in the
    /// middle, not that a flush was seen.
    pub fn between_blocks(&self) -> bool {
        self.state == State::Body && self.error.is_none() && self.inflater.between_blocks() && self.inflater.waiting() == 0
    }

    /// The whole-buffer form: all of `data` through `feed`, then `finish`.
    pub(crate) fn all(mut self, data: &[u8]) -> Result<Vec<u8>, Error> {
        let mut out = Vec::new();
        let mut len = 0;
        let mut rest = data;
        loop {
            if len == out.len() {
                // Room for what may still come, which the limit bounds: a
                // few times the input at first, then as much again.
                let most = self.left + self.inflater.waiting();
                let more = if len == 0 { data.len().saturating_mul(4).clamp(64, WINDOW) } else { len };
                out.resize(len + more.min(most), 0);
            }
            let (used, written) = self.feed(rest, &mut out[len..])?;
            rest = &rest[used..];
            len += written;
            if rest.is_empty() && self.inflater.waiting() == 0 {
                break;
            }
        }
        self.finish()?;
        out.truncate(len);
        // A short answer does not keep the room of a long one: callers
        // hold these for as long as a message lives.
        if out.capacity() > 2 * len + 64 {
            out.shrink_to_fit();
        }
        Ok(out)
    }

    /// Counts output that was just given into the checksum and the length.
    fn add(&mut self, given: &[u8]) {
        match self.format {
            Format::Deflate => {}
            Format::Zlib => self.sum = zlib::update(self.sum, given),
            Format::Gzip => {
                self.sum = crc32::update(self.sum, given);
                self.length = self.length.wrapping_add(given.len() as u32);
            }
        }
    }

    /// Moves bytes from `input` into `held` until it has `want` of them.
    fn gather(&mut self, input: &mut &[u8], want: usize) -> bool {
        let n = (want - self.have).min(input.len());
        self.held[self.have..self.have + n].copy_from_slice(&input[..n]);
        *input = &input[n..];
        self.have += n;
        self.have == want
    }

    /// The part of a gzip header that comes after part `done` (0: the ten
    /// bytes, 1: the extra field, 2: the name, 3: the comment), by the
    /// member's flags.
    fn after(&self, done: u8) -> State {
        if done < 1 && self.flags & FEXTRA != 0 {
            State::ExtraLength
        } else if done < 2 && self.flags & FNAME != 0 {
            State::Name
        } else if done < 3 && self.flags & FCOMMENT != 0 {
            State::Comment
        } else if self.flags & FHCRC != 0 {
            State::HeadCheck
        } else {
            State::Body
        }
    }

    /// One state's worth of work on the front of `input`, when no output
    /// waits. `Ok(false)`: nothing more can be done in this call. `fresh`
    /// says that this call has neither taken nor written anything yet.
    fn step(&mut self, input: &mut &[u8], fresh: bool) -> Result<bool, Error> {
        match self.state {
            State::ZlibHead => {
                if !self.gather(input, 2) {
                    return Ok(false);
                }
                let (cmf, flg) = (self.held[0], self.held[1]);
                if cmf & 0x0F != DEFLATE || cmf >> 4 > 7 || (cmf as u16 * 256 + flg as u16) % 31 != 0 || flg & FDICT != 0 {
                    return Err(Error::Header);
                }
                self.state = State::Body;
            }
            State::GzipHead => {
                if !self.gather(input, 10) {
                    return Ok(false);
                }
                if self.held[..2] != MAGIC || self.held[2] != DEFLATE || self.held[3] & RESERVED != 0 {
                    return Err(Error::Header);
                }
                self.flags = self.held[3];
                self.head_crc = crc32::update(0, &self.held);
                self.have = 0;
                self.state = self.after(0);
            }
            State::ExtraLength => {
                if !self.gather(input, 2) {
                    return Ok(false);
                }
                self.head_crc = crc32::update(self.head_crc, &self.held[..2]);
                self.have = 0;
                self.state = State::Extra(u16::from_le_bytes([self.held[0], self.held[1]]) as usize);
            }
            State::Extra(len) => {
                let n = len.min(input.len());
                self.head_crc = crc32::update(self.head_crc, &input[..n]);
                *input = &input[n..];
                if n < len {
                    self.state = State::Extra(len - n);
                    return Ok(false);
                }
                self.state = self.after(1);
            }
            State::Name | State::Comment => {
                let end = input.iter().position(|&b| b == 0);
                let n = end.map_or(input.len(), |end| end + 1);
                self.head_crc = crc32::update(self.head_crc, &input[..n]);
                *input = &input[n..];
                if end.is_none() {
                    return Ok(false);
                }
                self.state = self.after(if self.state == State::Name { 2 } else { 3 });
            }
            State::HeadCheck => {
                if !self.gather(input, 2) {
                    return Ok(false);
                }
                if u16::from_le_bytes([self.held[0], self.held[1]]) != self.head_crc as u16 {
                    return Err(Error::Check);
                }
                self.have = 0;
                self.state = State::Body;
            }
            State::Body => {
                if !self.inflater.is_end() {
                    self.inflater.run(input, &mut self.left)?;
                    // With nothing waiting and no end, it wants more input.
                    return Ok(self.inflater.waiting() > 0 || self.inflater.is_end());
                }
                // Nothing waits here, so the checksum covers all the output.
                self.have = 0;
                self.state = match self.format {
                    Format::Deflate => State::Done,
                    Format::Zlib => State::ZlibTrailer,
                    Format::Gzip => State::GzipTrailer,
                };
            }
            State::ZlibTrailer => {
                if !self.gather(input, 4) {
                    return Ok(false);
                }
                if u32::from_be_bytes([self.held[0], self.held[1], self.held[2], self.held[3]]) != self.sum {
                    return Err(Error::Check);
                }
                self.state = State::Done;
            }
            State::GzipTrailer => {
                if !self.gather(input, 8) {
                    return Ok(false);
                }
                let crc = u32::from_le_bytes([self.held[0], self.held[1], self.held[2], self.held[3]]);
                let size = u32::from_le_bytes([self.held[4], self.held[5], self.held[6], self.held[7]]);
                if crc != self.sum || size != self.length {
                    return Err(Error::Check);
                }
                self.inflater.restart();
                self.sum = 0;
                self.length = 0;
                self.have = 0;
                self.state = State::Between;
            }
            State::Between => {
                if !self.gather(input, 2) {
                    return Ok(false);
                }
                // Bytes that do not start a gzip member are trailing garbage.
                if self.held[..2] != MAGIC {
                    return Err(Error::Trailing);
                }
                self.state = State::GzipHead;
            }
            State::Done => {
                // The call that reached the end stops there, so that the
                // caller learns where the stream ended; the next is refused.
                if input.is_empty() || !fresh {
                    return Ok(false);
                }
                return Err(Error::Trailing);
            }
        }
        Ok(true)
    }
}
