//! The decoder as it was before it could be fed in pieces (#1772), kept for
//! the tests alone: `decoder_tests.rs` asks it what `inflate`, `gunzip` and
//! `unzlib` answered then, for every stream it tries, so that the functions
//! that now loop around `Decoder` are held to the same bytes and the same
//! errors. Nothing outside the tests uses it; the code below is unchanged.

use crate::crc32::crc32;
use crate::zlib::adler32;
use crate::{DIST_BASE, DIST_EXTRA, Error, LENGTH_BASE, LENGTH_EXTRA};

const MAGIC: [u8; 2] = [0x1F, 0x8B];
const DEFLATE: u8 = 8;
const FHCRC: u8 = 2;
const FEXTRA: u8 = 4;
const FNAME: u8 = 8;
const FCOMMENT: u8 = 16;
const RESERVED: u8 = 0xE0;
/// The flag bit that says a preset dictionary follows a zlib header.
const FDICT: u8 = 0x20;

const MAX_BITS: usize = 15;

struct Input<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u64,
    count: u32,
}

impl Input<'_> {
    fn bits(&mut self, need: u32) -> Result<u32, Error> {
        while self.count < need {
            let byte = *self.data.get(self.pos).ok_or(Error::Truncated)?;
            self.buf |= (byte as u64) << self.count;
            self.pos += 1;
            self.count += 8;
        }
        let value = (self.buf & ((1u64 << need) - 1)) as u32;
        self.buf >>= need;
        self.count -= need;
        Ok(value)
    }
}

/// A canonical Huffman code: how many codes of each length, and the
/// symbols in code order.
struct Huffman {
    count: [u16; MAX_BITS + 1],
    symbol: Vec<u16>,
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
        let mut symbol = vec![0u16; lengths.len()];
        for (s, &len) in lengths.iter().enumerate() {
            if len != 0 {
                symbol[offset[len as usize] as usize] = s as u16;
                offset[len as usize] += 1;
            }
        }
        Ok(Huffman { count, symbol })
    }

    fn decode(&self, input: &mut Input) -> Result<u16, Error> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..=MAX_BITS {
            code |= input.bits(1)? as i32;
            let count = self.count[len] as i32;
            if code - count < first {
                return Ok(self.symbol[(index + code - first) as usize]);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(Error::Invalid)
    }
}

fn fixed() -> (Huffman, Huffman) {
    let mut lengths = [0u8; 288];
    lengths[..144].fill(8);
    lengths[144..256].fill(9);
    lengths[256..280].fill(7);
    lengths[280..].fill(8);
    let lit = Huffman::new(&lengths).expect("the fixed code is complete");
    let dist = Huffman::new(&[5u8; 30]).expect("the fixed code fits");
    (lit, dist)
}

/// The order code length codes are sent in (RFC 1951 section 3.2.7).
const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

fn dynamic(input: &mut Input) -> Result<(Huffman, Huffman), Error> {
    let nlen = input.bits(5)? as usize + 257;
    let ndist = input.bits(5)? as usize + 1;
    let ncode = input.bits(4)? as usize + 4;
    if nlen > 286 || ndist > 30 {
        return Err(Error::Invalid);
    }
    let mut code_lengths = [0u8; 19];
    for &i in &ORDER[..ncode] {
        code_lengths[i] = input.bits(3)? as u8;
    }
    let lencode = Huffman::new(&code_lengths)?;
    let mut lengths = vec![0u8; nlen + ndist];
    let mut i = 0;
    while i < nlen + ndist {
        let symbol = lencode.decode(input)?;
        let (value, times) = match symbol {
            0..=15 => (symbol as u8, 1),
            16 => (*lengths[..i].last().ok_or(Error::Invalid)?, 3 + input.bits(2)? as usize),
            17 => (0, 3 + input.bits(3)? as usize),
            18 => (0, 11 + input.bits(7)? as usize),
            _ => return Err(Error::Invalid),
        };
        if i + times > nlen + ndist {
            return Err(Error::Invalid);
        }
        lengths[i..i + times].fill(value);
        i += times;
    }
    // A block must be able to end.
    if lengths[256] == 0 {
        return Err(Error::Invalid);
    }
    Ok((Huffman::new(&lengths[..nlen])?, Huffman::new(&lengths[nlen..])?))
}

fn codes(input: &mut Input, out: &mut Vec<u8>, max: usize, lit: &Huffman, dist: &Huffman) -> Result<(), Error> {
    loop {
        let symbol = lit.decode(input)? as usize;
        if symbol < 256 {
            if out.len() >= max {
                return Err(Error::TooLarge);
            }
            out.push(symbol as u8);
        } else if symbol == 256 {
            return Ok(());
        } else {
            let l = symbol - 257;
            if l >= LENGTH_BASE.len() {
                return Err(Error::Invalid);
            }
            let len = LENGTH_BASE[l] as usize + input.bits(LENGTH_EXTRA[l] as u32)? as usize;
            let d = dist.decode(input)? as usize;
            if d >= DIST_BASE.len() {
                return Err(Error::Invalid);
            }
            let distance = DIST_BASE[d] as usize + input.bits(DIST_EXTRA[d] as u32)? as usize;
            if distance > out.len() {
                return Err(Error::Distance);
            }
            if len > max - out.len() {
                return Err(Error::TooLarge);
            }
            let from = out.len() - distance;
            for k in 0..len {
                out.push(out[from + k]);
            }
        }
    }
}

/// Decodes the stream at the start of `data`: the output, and how many bytes
/// of `data` it took.
fn inflate_prefix(data: &[u8], max: usize) -> Result<(Vec<u8>, usize), Error> {
    let mut input = Input { data, pos: 0, buf: 0, count: 0 };
    let mut out = Vec::new();
    loop {
        let last = input.bits(1)? == 1;
        match input.bits(2)? {
            0 => {
                // The rest of the current byte is padding.
                input.buf = 0;
                input.count = 0;
                let head = data.get(input.pos..input.pos + 4).ok_or(Error::Truncated)?;
                let len = u16::from_le_bytes([head[0], head[1]]);
                let nlen = u16::from_le_bytes([head[2], head[3]]);
                if len != !nlen {
                    return Err(Error::Invalid);
                }
                input.pos += 4;
                let bytes = data.get(input.pos..input.pos + len as usize).ok_or(Error::Truncated)?;
                if bytes.len() > max - out.len() {
                    return Err(Error::TooLarge);
                }
                out.extend_from_slice(bytes);
                input.pos += len as usize;
            }
            1 => {
                let (lit, dist) = fixed();
                codes(&mut input, &mut out, max, &lit, &dist)?;
            }
            2 => {
                let (lit, dist) = dynamic(&mut input)?;
                codes(&mut input, &mut out, max, &lit, &dist)?;
            }
            _ => return Err(Error::Invalid),
        }
        if last {
            return Ok((out, input.pos));
        }
    }
}

/// Decodes a whole raw DEFLATE stream, refusing an output longer than `max`
/// bytes and bytes after the last block.
pub fn inflate(data: &[u8], max: usize) -> Result<Vec<u8>, Error> {
    let (out, used) = inflate_prefix(data, max)?;
    if used != data.len() {
        return Err(Error::Trailing);
    }
    Ok(out)
}

/// All the gzip members in `data`, their outputs concatenated, refusing a
/// total output longer than `max` bytes. Each member's CRC-32 and length are
/// checked; bytes that do not start another member are refused.
pub fn gunzip(data: &[u8], max: usize) -> Result<Vec<u8>, Error> {
    if data.is_empty() {
        return Err(Error::Truncated);
    }
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < data.len() {
        let (member, used) = gunzip_member(&data[pos..], max - out.len())?;
        out.extend_from_slice(&member);
        pos += used;
        // Bytes that do not start a gzip member are trailing garbage.
        if pos < data.len() && (data.len() - pos < 2 || data[pos] != MAGIC[0] || data[pos + 1] != MAGIC[1]) {
            return Err(Error::Trailing);
        }
    }
    Ok(out)
}

/// One gzip member at the start of `data`: its output and how many bytes of
/// `data` it took.
fn gunzip_member(data: &[u8], max: usize) -> Result<(Vec<u8>, usize), Error> {
    let head = data.get(..10).ok_or(Error::Truncated)?;
    if head[..2] != MAGIC || head[2] != DEFLATE || head[3] & RESERVED != 0 {
        return Err(Error::Header);
    }
    let flags = head[3];
    let mut pos = 10;
    if flags & FEXTRA != 0 {
        let len = data.get(pos..pos + 2).ok_or(Error::Truncated)?;
        pos += 2 + u16::from_le_bytes([len[0], len[1]]) as usize;
    }
    for flag in [FNAME, FCOMMENT] {
        if flags & flag != 0 {
            let end = data.get(pos..).ok_or(Error::Truncated)?.iter().position(|&b| b == 0).ok_or(Error::Truncated)?;
            pos += end + 1;
        }
    }
    if flags & FHCRC != 0 {
        let check = data.get(pos..pos + 2).ok_or(Error::Truncated)?;
        if u16::from_le_bytes([check[0], check[1]]) != crc32(&data[..pos]) as u16 {
            return Err(Error::Check);
        }
        pos += 2;
    }
    let (out, used) = inflate_prefix(data.get(pos..).ok_or(Error::Truncated)?, max)?;
    pos += used;
    let tail = data.get(pos..pos + 8).ok_or(Error::Truncated)?;
    let crc = u32::from_le_bytes([tail[0], tail[1], tail[2], tail[3]]);
    let size = u32::from_le_bytes([tail[4], tail[5], tail[6], tail[7]]);
    if crc != crc32(&out) || size != out.len() as u32 {
        return Err(Error::Check);
    }
    pos += 8;
    Ok((out, pos))
}

/// The bytes of a zlib stream, which must be all of `data`, refusing an
/// output longer than `max` bytes. A preset dictionary is a `Header` error:
/// nothing that reads these streams here has one to give.
pub fn unzlib(data: &[u8], max: usize) -> Result<Vec<u8>, Error> {
    let head = data.get(..2).ok_or(Error::Truncated)?;
    let (cmf, flg) = (head[0], head[1]);
    if cmf & 0x0F != DEFLATE || cmf >> 4 > 7 || (cmf as u16 * 256 + flg as u16) % 31 != 0 || flg & FDICT != 0 {
        return Err(Error::Header);
    }
    let (out, used) = inflate_prefix(&data[2..], max)?;
    let pos = 2 + used;
    let tail = data.get(pos..pos + 4).ok_or(Error::Truncated)?;
    if u32::from_be_bytes([tail[0], tail[1], tail[2], tail[3]]) != adler32(&out) {
        return Err(Error::Check);
    }
    if pos + 4 != data.len() {
        return Err(Error::Trailing);
    }
    Ok(out)
}
