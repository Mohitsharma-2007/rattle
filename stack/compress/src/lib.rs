//! `compress`: DEFLATE (RFC 1951), gzip (RFC 1952) and zlib (RFC 1950), in
//! plain Rust. See issue #276.
//!
//! Owns: CRC-32, Adler-32, a DEFLATE encoder, a DEFLATE decoder and the gzip
//! member and zlib formats around them. Never absorbs: HTTP
//! (`Accept-Encoding`, headers), which is `middleware::compress`, and PNG,
//! which is `image::png`.
//!
//! The encoder finds repeats with a hash chain over a 32 KiB window and
//! writes one block with whichever of the stored, fixed and dynamic codes
//! (RFC 1951 sections 3.2.6 and 3.2.7) comes out shortest. Tokens are
//! packed in a u32 each, so the token list uses at most 4 bytes per input
//! byte. The decoder reads all three block types, and stops at a limit on
//! the output, so a small input cannot fill the memory. It is one state
//! machine (`decoder::Decoder`, over `inflate`) that takes its input a piece
//! at a time and holds a 32 KiB window whatever the stream says; `inflate`,
//! `gunzip` and `unzlib` give it all the bytes at once.
//!
//! The properties kept, tested in `tests.rs`:
//! - `inflate(deflate(x)) == x` for every input tried, of every length up to
//!   a few blocks, repetitive or not;
//! - the decoder reads streams that other encoders wrote (zlib's, with
//!   dynamic codes, and stored blocks), checked against fixed bytes;
//! - `gunzip` reads a series of members (RFC 1952 section 2.2), checking
//!   each one's CRC-32 and length, and refuses a wrong CRC-32 or length, a
//!   reserved flag, a truncated stream, trailing garbage and an output over
//!   the limit;
//! - `unzlib` refuses a header whose check bits are wrong, another method,
//!   a preset dictionary, a wrong Adler-32 and bytes after the stream.
//!
//! And in `decoder_tests.rs`: every cut of the input, down to one byte, gives
//! the bytes and the error of the whole, which are those of the decoder as
//! it was before (`reference.rs`); see `decoder` for the rest.
//!
//! `encoder::Encoder` compresses an input that comes a piece at a time, with
//! the same search and the same three forms of block, cut every 65 535
//! bytes of input at most, and a flush; see `encoder`. `deflate`, `gzip` and
//! `zlib` write the bytes they wrote before it (`pin_tests.rs`).

pub mod crc32;
pub mod decoder;
pub mod deflate;
mod dynamic;
pub mod encoder;
pub mod gzip;
pub mod inflate;
pub mod zlib;

pub use crc32::crc32;
pub use decoder::{Decoder, Format};
pub use deflate::deflate;
pub use encoder::Encoder;
pub use gzip::{gunzip, gzip};
pub use inflate::inflate;
pub use zlib::{adler32, unzlib, zlib};

/// Why a stream could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The stream ends before it should.
    Truncated,
    /// Not a valid DEFLATE stream: a reserved block type, a bad code table,
    /// a code that is not in its table, or a stored length whose complement
    /// is wrong.
    Invalid,
    /// A distance that reaches before the start of the output.
    Distance,
    /// The output would be longer than the limit given.
    TooLarge,
    /// Not a gzip member (wrong magic, method or reserved flags), or not a
    /// zlib stream (wrong method, window or check bits, or a preset
    /// dictionary).
    Header,
    /// The CRC-32 or the length at the end of a gzip member, or the
    /// Adler-32 at the end of a zlib stream, is wrong.
    Check,
    /// Bytes after the end of the stream.
    Trailing,
}

/// The base length of each length code 257..=285, and its extra bits.
pub(crate) const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258,
];
pub(crate) const LENGTH_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
/// The base distance of each distance code 0..=29, and its extra bits.
pub(crate) const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145,
    8193, 12289, 16385, 24577,
];
pub(crate) const DIST_EXTRA: [u8; 30] =
    [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

#[cfg(test)]
mod tests;

#[cfg(test)]
mod dynamic_tests;

#[cfg(test)]
mod reference;

#[cfg(test)]
mod decoder_tests;

#[cfg(test)]
mod encoder_tests;

#[cfg(test)]
mod pin_tests;
