//! The gzip member format (RFC 1952): a header, a DEFLATE stream, then the
//! CRC-32 and the length (mod 2^32) of the original bytes. A gzip file is a
//! series of such members (RFC 1952 section 2.2). Reading one is `decoder`'s
//! work: `gunzip` gives it all the bytes at once.

use crate::crc32::crc32;
use crate::decoder::{Decoder, Format};
use crate::{Error, deflate};

const MAGIC: [u8; 2] = [0x1F, 0x8B];
const DEFLATE: u8 = 8;

/// `data` as one gzip member, with no name, no time and OS "unknown", so the
/// same bytes always give the same output.
pub fn gzip(data: &[u8]) -> Vec<u8> {
    let mut out = vec![MAGIC[0], MAGIC[1], DEFLATE, 0, 0, 0, 0, 0, 0, 255];
    out.extend_from_slice(&deflate(data));
    out.extend_from_slice(&crc32(data).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

/// All the gzip members in `data`, their outputs concatenated, refusing a
/// total output longer than `max` bytes. Each member's CRC-32 and length are
/// checked; bytes that do not start another member are refused.
pub fn gunzip(data: &[u8], max: usize) -> Result<Vec<u8>, Error> {
    Decoder::new(Format::Gzip, max).all(data)
}
