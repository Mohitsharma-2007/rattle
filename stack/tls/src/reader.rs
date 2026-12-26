//! The two small tools that every message of this crate is read and written
//! with: a [`Reader`] over a byte slice and a [`Writer`] into a `Vec`.
//!
//! They follow the presentation language of RFC 9846 section 3: numbers are
//! big-endian (3.3), and a variable-length vector is a length of 1, 2 or 3
//! bytes followed by that many bytes (3.4). The length counts bytes, not
//! elements, and the vector's declared range `<floor..ceiling>` is checked
//! by the caller of `vec8`, `vec16` and `vec24` (reading) or named in `vec`
//! (writing).
//!
//! # Reading
//!
//! Every read is checked against what is left: a length that runs past the
//! end is `decode_error`, and nothing is indexed before it has been compared
//! with the length of the slice. A `Reader` never copies. A vector read
//! returns a slice of the input, so memory use does not depend on what the
//! lengths say. The sum `pos + n` cannot overflow: `n` has been compared with
//! `data.len() - pos` first.
//!
//! The shape is meant for a grammar later: each message is read by a function
//! that takes a `Reader`, reads fields in the order of the RFC's struct, and
//! calls `finish` where the struct ends. A grammar in AnTT can say the same
//! thing field by field, and "what it reads is the one reading" is then a
//! statement about these few functions. Nothing of that is proved yet.
//!
//! # Writing
//!
//! A [`Writer`] fills a `Vec`. `vec` reserves the length field, runs the body,
//! and writes the length back, after checking that the body fits the range of
//! the field. A body that is too long (or too short) is an `internal_error`: it
//! is a fault of the caller, and nothing is half written to the wire because
//! the caller gets the `Vec` only on `Ok`. The output is as large as what was
//! written into it plus one to three bytes for each vector.

use crate::error::{Error, Result};

/// A cursor over the bytes of one message.
#[derive(Clone, Copy, Debug)]
pub struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Reader<'a> {
        Reader { data, pos: 0 }
    }

    /// Bytes not read yet.
    pub fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }

    pub fn is_empty(&self) -> bool {
        self.remaining() == 0
    }

    /// The next `n` bytes. `decode_error` if fewer are left.
    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if n > self.remaining() {
            return Err(Error::decode("a length runs past the end of the message"));
        }
        let start = self.pos;
        self.pos += n;
        Ok(&self.data[start..self.pos])
    }

    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    pub fn u16(&mut self) -> Result<u16> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    /// A `uint24`, as a `usize` below 2^24.
    pub fn u24(&mut self) -> Result<usize> {
        let b = self.take(3)?;
        Ok(((b[0] as usize) << 16) | ((b[1] as usize) << 8) | b[2] as usize)
    }

    pub fn u32(&mut self) -> Result<u32> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// A vector with a one-byte length.
    pub fn vec8(&mut self) -> Result<&'a [u8]> {
        let n = self.u8()? as usize;
        self.take(n)
    }

    /// A vector with a two-byte length.
    pub fn vec16(&mut self) -> Result<&'a [u8]> {
        let n = self.u16()? as usize;
        self.take(n)
    }

    /// A vector with a three-byte length.
    pub fn vec24(&mut self) -> Result<&'a [u8]> {
        let n = self.u24()?;
        self.take(n)
    }

    /// Everything that is left.
    pub fn rest(&mut self) -> &'a [u8] {
        let start = self.pos;
        self.pos = self.data.len();
        &self.data[start..]
    }

    /// Where the structure ends: `decode_error` if bytes are left over. Data
    /// after a structure is forbidden unless the RFC says otherwise (section
    /// 4.3).
    pub fn finish(&self) -> Result<()> {
        if self.is_empty() {
            Ok(())
        } else {
            Err(Error::decode("data left over after the structure"))
        }
    }
}

/// Reads a vector's contents as a list of `uint16` and checks that its length
/// is a multiple of two and at least `min` bytes (the floor of the vector's
/// range, section 3.4).
pub fn check_u16_list(bytes: &[u8], min: usize, reason: &'static str) -> Result<()> {
    if bytes.len() % 2 != 0 || bytes.len() < min {
        return Err(Error::decode(reason));
    }
    Ok(())
}

/// A list of big-endian `uint16` values inside a message. It exists only
/// after the length has been checked to be even, so walking it cannot fail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct U16s<'a> {
    bytes: &'a [u8],
}

impl<'a> U16s<'a> {
    /// `bytes` must have an even length; `decode_error` if not.
    pub fn new(bytes: &'a [u8]) -> Result<U16s<'a>> {
        if bytes.len() % 2 != 0 {
            return Err(Error::decode("a list of 16-bit values has an odd length"));
        }
        Ok(U16s { bytes })
    }

    pub fn len(&self) -> usize {
        self.bytes.len() / 2
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// The raw bytes, as they were on the wire.
    pub fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }

    pub fn iter(&self) -> impl Iterator<Item = u16> + 'a {
        self.bytes.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]]))
    }

    pub fn contains(&self, value: u16) -> bool {
        self.iter().any(|v| v == value)
    }
}

/// A buffer that messages are written into.
#[derive(Debug, Default)]
pub struct Writer {
    buf: Vec<u8>,
}

impl Writer {
    pub fn new() -> Writer {
        Writer { buf: Vec::new() }
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub fn u8(&mut self, value: u8) {
        self.buf.push(value);
    }

    pub fn u16(&mut self, value: u16) {
        self.buf.extend_from_slice(&value.to_be_bytes());
    }

    /// A `uint24`. `internal_error` if the value needs more than 24 bits.
    pub fn u24(&mut self, value: usize) -> Result<()> {
        if value >= 1 << 24 {
            return Err(Error::internal("a value does not fit in 24 bits"));
        }
        self.buf.extend_from_slice(&[(value >> 16) as u8, (value >> 8) as u8, value as u8]);
        Ok(())
    }

    pub fn u32(&mut self, value: u32) {
        self.buf.extend_from_slice(&value.to_be_bytes());
    }

    pub fn bytes(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// A vector with a length field of `width` bytes (1, 2 or 3) whose body
    /// must have at least `min` bytes: the body is written by `body`, then
    /// its length is written in front of it. `internal_error` if the body is
    /// shorter than `min` or does not fit in the field.
    pub fn vec(&mut self, width: usize, min: usize, body: impl FnOnce(&mut Writer) -> Result<()>) -> Result<()> {
        debug_assert!((1..=3).contains(&width));
        let at = self.buf.len();
        self.buf.extend_from_slice(&[0, 0, 0][..width]);
        body(self)?;
        let n = self.buf.len() - at - width;
        if n < min {
            return Err(Error::internal("a vector is shorter than its range allows"));
        }
        if n >= 1usize << (8 * width) {
            return Err(Error::internal("a vector is longer than its length field can say"));
        }
        for i in 0..width {
            self.buf[at + i] = (n >> (8 * (width - 1 - i))) as u8;
        }
        Ok(())
    }

    pub fn finish(self) -> Vec<u8> {
        self.buf
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_big_endian() {
        let mut r = Reader::new(&[1, 2, 3, 4, 5, 6]);
        assert_eq!(r.u8().unwrap(), 1);
        assert_eq!(r.u16().unwrap(), 0x0203);
        assert_eq!(r.u24().unwrap(), 0x040506);
        assert!(r.is_empty());
        r.finish().unwrap();
        let mut w = Writer::new();
        w.u8(1);
        w.u16(0x0203);
        w.u24(0x040506).unwrap();
        assert_eq!(w.finish(), [1, 2, 3, 4, 5, 6]);
        assert_eq!(Reader::new(&[1, 2, 3, 4, 5]).u32().unwrap(), 0x01020304);
        assert!(Reader::new(&[1, 2, 3]).u32().is_err());
        let mut w = Writer::new();
        w.u32(0x01020304);
        assert_eq!(w.finish(), [1, 2, 3, 4]);
    }

    #[test]
    fn a_read_never_goes_past_the_end() {
        for n in 0..4 {
            let data = vec![0u8; n];
            assert_eq!(Reader::new(&data).u16().is_ok(), n >= 2);
            assert_eq!(Reader::new(&data).u24().is_ok(), n >= 3);
            assert_eq!(Reader::new(&data).u8().is_ok(), n >= 1);
        }
        let mut r = Reader::new(&[0, 5, 1, 2, 3, 4]);
        assert!(r.vec16().is_err(), "length 5 with 4 bytes left");
        // a failed read leaves nothing half taken that a later read could misuse
        assert_eq!(Reader::new(&[0xff, 0xff, 0xff]).vec24().unwrap_err().alert(), crate::AlertDescription::DecodeError);
        assert!(Reader::new(&[0xff]).vec8().is_err());
        assert!(Reader::new(&[0xff, 0xff]).vec16().is_err());
        assert!(Reader::new(&[0xff, 0xff, 0xff, 0xff]).vec24().is_err());
        assert!(Reader::new(&[]).take(usize::MAX).is_err());
    }

    #[test]
    fn vectors_are_read_by_their_length_and_the_rest_is_left() {
        let mut r = Reader::new(&[2, 9, 8, 7]);
        assert_eq!(r.vec8().unwrap(), [9, 8]);
        assert_eq!(r.remaining(), 1);
        assert!(r.finish().is_err());
        assert_eq!(r.rest(), [7]);
        r.finish().unwrap();
        assert_eq!(Reader::new(&[0]).vec8().unwrap(), []);
        assert_eq!(Reader::new(&[0, 0, 1, 5]).vec16().unwrap(), []);
    }

    #[test]
    fn a_list_of_u16_has_an_even_length() {
        assert!(U16s::new(&[1]).is_err());
        assert!(U16s::new(&[1, 2, 3]).is_err());
        let l = U16s::new(&[0, 1, 2, 3]).unwrap();
        assert_eq!(l.iter().collect::<Vec<_>>(), [1, 0x0203]);
        assert_eq!(l.len(), 2);
        assert!(l.contains(0x0203) && !l.contains(2));
        assert!(U16s::new(&[]).unwrap().is_empty());
        assert!(check_u16_list(&[1, 2], 2, "x").is_ok());
        assert!(check_u16_list(&[], 2, "x").is_err());
        assert!(check_u16_list(&[1, 2, 3], 2, "x").is_err());
    }

    #[test]
    fn a_written_vector_has_its_true_length() {
        for width in 1..=3 {
            let mut w = Writer::new();
            w.vec(width, 0, |w| {
                w.bytes(&[7, 7, 7]);
                Ok(())
            })
            .unwrap();
            let out = w.finish();
            assert_eq!(out.len(), width + 3);
            assert_eq!(out[width - 1], 3);
            assert!(out[..width - 1].iter().all(|&b| b == 0));
        }
    }

    #[test]
    fn a_vector_outside_its_range_is_not_written() {
        // the largest body of each width, and one more
        for (width, max) in [(1usize, 255usize), (2, 65535), (3, 1 << 24)] {
            let at_max = if width == 3 { max - 1 } else { max };
            let mut w = Writer::new();
            w.vec(width, 0, |w| {
                w.bytes(&vec![1; at_max]);
                Ok(())
            })
            .unwrap();
            let out = w.finish();
            assert_eq!(out.len(), at_max + width);
            let mut w = Writer::new();
            let over = w.vec(width, 0, |w| {
                w.bytes(&vec![1; at_max + 1]);
                Ok(())
            });
            assert_eq!(over.unwrap_err().alert(), crate::AlertDescription::InternalError, "width {width}");
        }
        let mut w = Writer::new();
        assert!(w.vec(2, 2, |w| {
            w.u8(1);
            Ok(())
        })
        .is_err());
        assert!(Writer::new().u24(1 << 24).is_err());
        let mut w = Writer::new();
        w.u24((1 << 24) - 1).unwrap();
        assert_eq!(w.finish(), [255, 255, 255]);
    }

    #[test]
    fn a_failed_body_is_passed_on() {
        let mut w = Writer::new();
        let e = w.vec(1, 0, |_| Err(Error::illegal("no"))).unwrap_err();
        assert_eq!(e.alert(), crate::AlertDescription::IllegalParameter);
    }
}
