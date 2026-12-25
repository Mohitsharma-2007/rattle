//! `uuid`: Universally Unique Identifiers (RFC 9562) in plain Rust.
//!
//! Owns: the `Uuid` type (128 bits, ordered as its bytes), parsing and
//! formatting the canonical 8-4-4-4-12 text form in either case on input
//! and lower case on output, reading the braced and `urn:uuid:` forms
//! through `parse_any` and writing them through `to_braced` and `to_urn`,
//! the nil and max UUIDs, the version and
//! variant, version 4 from the operating system's random source, and
//! version 7 from a Unix time in milliseconds plus random bytes, with a
//! generator that stays strictly increasing within one millisecond and
//! when the clock goes back. Never absorbs: the clock (a Unix time is an
//! argument) and the random source (through `crypto::random`). No
//! `unsafe`.
//!
//! The properties it keeps, tested in `tests.rs`:
//!
//! - `parse` reads the canonical form and `Display` writes it; parsing
//!   what `Display` writes gives the same UUID back, in either case on
//!   input. `parse_any` also reads the braced and `urn:uuid:` forms, and
//!   `to_braced` and `to_urn` write them in lower case.
//! - `version` and `variant` read the fields RFC 9562 defines.
//! - `new_v4` sets the version and variant bits and uses only the OS
//!   random source: when there is none, it returns an `Error`, never a
//!   predictable value.
//! - `new_v7` writes the 48-bit Unix time and the random fields in the
//!   layout RFC 9562 defines. `GeneratorV7` returns strictly
//!   increasing UUIDs within one millisecond and when the clock goes
//!   back.
//! - Ordering is byte order: `u1 < u2` exactly when `u1.as_bytes() <
//!   u2.as_bytes()`.

use std::fmt;

/// A 128-bit universally unique identifier, as RFC 9562 defines it.
///
/// The bytes are ordered as a big-endian 128-bit integer, so the derived
/// `Ord` is byte order: `u1 < u2` exactly when `u1.as_bytes() <
/// u2.as_bytes()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Uuid([u8; 16]);

/// The variant of a UUID, from the high-order bits of octet 8
/// (RFC 9562).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Variant {
    /// `0xx`: reserved, NCS compatibility.
    Ncs,
    /// `10x`: the variant RFC 9562 specifies.
    Rfc9562,
    /// `110`: reserved, Microsoft Corporation compatibility.
    Microsoft,
    /// `111`: reserved for future definition.
    Future,
}

/// Why a UUID could not be made. Every case leaves no partial value
/// behind: the caller gets an `Err` and has to stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// No random bytes could be had from the operating system: there is no
    /// source here, or reading it failed (for example with no file
    /// descriptor left). No fallback was used: a predictable UUID is worse
    /// than none.
    NoRandom,
    /// `GeneratorV7` produced 2^74 UUIDs in one millisecond, so it cannot
    /// stay strictly increasing any longer. Wait for a later millisecond.
    Exhausted,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NoRandom => write!(f, "could not get random bytes from the operating system"),
            Error::Exhausted => write!(f, "the generator ran out of random values in one millisecond"),
        }
    }
}

impl std::error::Error for Error {}

impl Uuid {
    /// The nil UUID: all zero bits (RFC 9562).
    pub const NIL: Uuid = Uuid([0; 16]);

    /// The max UUID: all one bits.
    pub const MAX: Uuid = Uuid([0xFF; 16]);

    /// The UUID from its 16 bytes, in big-endian order.
    pub fn from_bytes(bytes: [u8; 16]) -> Uuid {
        Uuid(bytes)
    }

    /// The 16 bytes of the UUID, in big-endian order.
    pub fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }

    /// The 16 bytes of the UUID, consuming it.
    pub fn into_bytes(self) -> [u8; 16] {
        self.0
    }

    /// Read the canonical 8-4-4-4-12 text form (RFC 9562), in
    /// either case. Anything else is `None`: no braces, no `urn:uuid:`,
    /// no missing or misplaced dashes, no non-hexadecimal character.
    pub fn parse(text: &str) -> Option<Uuid> {
        let b = text.as_bytes();
        if b.len() != 36 || b[8] != b'-' || b[13] != b'-' || b[18] != b'-' || b[23] != b'-' {
            return None;
        }
        let mut bytes = [0u8; 16];
        // Each hex group: (start, end, first byte). The groups are 8, 4,
        // 4, 4 and 12 hexadecimal digits, holding 4, 2, 2, 2 and 6 bytes.
        let groups = [
            (0usize, 8usize, 0usize),
            (9, 13, 4),
            (14, 18, 6),
            (19, 23, 8),
            (24, 36, 10),
        ];
        for &(start, end, offset) in &groups {
            let (mut i, mut j) = (start, offset);
            while i < end {
                let hi = hex_val(b[i])?;
                let lo = hex_val(b[i + 1])?;
                bytes[j] = (hi << 4) | lo;
                i += 2;
                j += 1;
            }
        }
        Some(Uuid(bytes))
    }

    /// Read a UUID from any text form this crate reads: the canonical
    /// 8-4-4-4-12 form, `{...}` around it, or `urn:uuid:` before it.
    /// Hexadecimal digits and the `urn:uuid:` prefix are read in either
    /// case. A missing or extra brace, whitespace, or any other deviation
    /// is `None`. Use [`Uuid::parse`] when only the canonical form is
    /// acceptable.
    pub fn parse_any(text: &str) -> Option<Uuid> {
        let b = text.as_bytes();
        if b.len() == 45 && b[..9].eq_ignore_ascii_case(b"urn:uuid:") {
            return Uuid::parse(&text[9..]);
        }
        if b.len() == 38 && b[0] == b'{' && b[37] == b'}' {
            return Uuid::parse(&text[1..37]);
        }
        Uuid::parse(text)
    }

    /// The braced 8-4-4-4-12 text form, in lower case: `{...}`.
    pub fn to_braced(&self) -> String {
        format!("{{{}}}", self)
    }

    /// The URN text form, in lower case: `urn:uuid:...`.
    pub fn to_urn(&self) -> String {
        format!("urn:uuid:{}", self)
    }

    /// The version number: the high 4 bits of octet 6, 0 to 15 (RFC 9562).
    /// The nil UUID has version 0.
    pub fn version(&self) -> u8 {
        self.0[6] >> 4
    }

    /// The variant, from the high-order bits of octet 8 (RFC 9562).
    pub fn variant(&self) -> Variant {
        let b = self.0[8];
        if b & 0x80 == 0 {
            Variant::Ncs
        } else if b & 0x40 == 0 {
            Variant::Rfc9562
        } else if b & 0x20 == 0 {
            Variant::Microsoft
        } else {
            Variant::Future
        }
    }

    /// Version 4 (random) from the operating system's random source
    /// (`crypto::random`). When there is no source, returns
    /// [`Error::NoRandom`]: it never falls back to a predictable value.
    pub fn new_v4() -> Result<Uuid, Error> {
        Uuid::new_v4_from_source(crypto::random::array::<16>())
    }

    /// Version 4 from a random source result, so a test can pass an `Err`
    /// and see `Error::NoRandom` on any platform.
    fn new_v4_from_source(random: Result<[u8; 16], crypto::random::Error>) -> Result<Uuid, Error> {
        let random = random.map_err(|_| Error::NoRandom)?;
        Ok(Uuid::new_v4_from_random(random))
    }

    /// Version 4 from 16 random bytes: the version and variant bits are
    /// set, the other 122 bits are the caller's. Pure, so a test can name
    /// the bytes.
    pub fn new_v4_from_random(random: [u8; 16]) -> Uuid {
        let mut bytes = random;
        bytes[6] = (bytes[6] & 0x0F) | 0x40;
        bytes[8] = (bytes[8] & 0x3F) | 0x80;
        Uuid(bytes)
    }

    /// Version 7 (Unix time plus random) from a Unix time in milliseconds
    /// and 10 random bytes (RFC 9562). The time is truncated
    /// to its low 48 bits. Of the 80 random bits, 74 are used: `rand_a`
    /// takes the low 4 bits of `random[0]` and all of `random[1]` (12
    /// bits), and `rand_b` takes the low 6 bits of `random[2]` and all of
    /// `random[3..10]` (62 bits). Pure, so a test can name the inputs.
    pub fn new_v7(unix_ts_ms: u64, random: [u8; 10]) -> Uuid {
        let ts = unix_ts_ms & 0x0000_FFFF_FFFF_FFFF;
        Uuid::from_parts(ts, random_to_parts(random))
    }

    /// A UUIDv7 from its parts: the 48-bit Unix time in milliseconds and
    /// the 74 random bits (`rand_a` in the high 12, `rand_b` in the low
    /// 62). The version and variant bits are set here.
    fn from_parts(ts_ms: u64, rand: u128) -> Uuid {
        let rand_a = ((rand >> 62) & 0xFFF) as u16;
        let rand_b = (rand & 0x3FFF_FFFF_FFFF_FFFF) as u64;
        let mut bytes = [0u8; 16];
        bytes[0] = (ts_ms >> 40) as u8;
        bytes[1] = (ts_ms >> 32) as u8;
        bytes[2] = (ts_ms >> 24) as u8;
        bytes[3] = (ts_ms >> 16) as u8;
        bytes[4] = (ts_ms >> 8) as u8;
        bytes[5] = ts_ms as u8;
        bytes[6] = 0x70 | ((rand_a >> 8) as u8 & 0x0F);
        bytes[7] = rand_a as u8;
        bytes[8] = 0x80 | ((rand_b >> 56) as u8 & 0x3F);
        bytes[9] = (rand_b >> 48) as u8;
        bytes[10] = (rand_b >> 40) as u8;
        bytes[11] = (rand_b >> 32) as u8;
        bytes[12] = (rand_b >> 24) as u8;
        bytes[13] = (rand_b >> 16) as u8;
        bytes[14] = (rand_b >> 8) as u8;
        bytes[15] = rand_b as u8;
        Uuid(bytes)
    }
}

impl fmt::Display for Uuid {
    /// The canonical 8-4-4-4-12 text form, in lower case.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let b = &self.0;
        write!(
            f,
            "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
        )
    }
}

/// The 74 random bits of a UUIDv7 from 10 random bytes: `rand_a` (12
/// bits) in the high part, `rand_b` (62 bits) in the low part. The high
/// 4 bits of `random[0]` and the high 2 bits of `random[2]` are not used.
fn random_to_parts(random: [u8; 10]) -> u128 {
    let rand_a = ((random[0] as u16 & 0x0F) << 8) | random[1] as u16;
    let rand_b = ((random[2] as u64 & 0x3F) << 56)
        | (random[3] as u64) << 48
        | (random[4] as u64) << 40
        | (random[5] as u64) << 32
        | (random[6] as u64) << 24
        | (random[7] as u64) << 16
        | (random[8] as u64) << 8
        | random[9] as u64;
    ((rand_a as u128) << 62) | (rand_b as u128)
}

/// One hexadecimal digit, in either case.
fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// A generator of version 7 UUIDs that stays strictly increasing.
///
/// Each call takes the current Unix time in milliseconds (the caller
/// reads the clock; this crate does not) and returns a UUID greater than
/// every one before it:
///
/// * a later time than the last one uses it with fresh random bytes;
/// * the same time, or an earlier one (the clock went back), keeps the
///   last time and increments the 74 random bits, so the UUID still
///   grows in byte order.
///
/// The random bytes come from the operating system through
/// `crypto::random`; when there is no source, the call returns
/// [`Error::NoRandom`] and the generator's state is left unchanged.
pub struct GeneratorV7 {
    last_ts_ms: u64,
    /// The 74 random bits of the last UUID: `rand_a` in the high 12,
    /// `rand_b` in the low 62.
    last_rand: u128,
    has_last: bool,
}

impl GeneratorV7 {
    /// A generator with no UUID yet: the first call always uses the time
    /// it is given and fresh random bytes.
    pub fn new() -> GeneratorV7 {
        GeneratorV7 { last_ts_ms: 0, last_rand: 0, has_last: false }
    }

    /// The next UUIDv7 at or after `unix_ts_ms`, strictly greater than
    /// every one this generator returned before. See the struct doc for
    /// the monotonicity rule.
    pub fn next(&mut self, unix_ts_ms: u64) -> Result<Uuid, Error> {
        self.next_with(unix_ts_ms, || crypto::random::array::<10>())
    }

    /// The step of [`GeneratorV7::next`], so a test can pass a source
    /// that fails or must not be called, on any platform.
    fn next_with<F>(&mut self, unix_ts_ms: u64, source: F) -> Result<Uuid, Error>
    where
        F: FnOnce() -> Result<[u8; 10], crypto::random::Error>,
    {
        let ts = unix_ts_ms & 0x0000_FFFF_FFFF_FFFF;
        if !self.has_last || ts > self.last_ts_ms {
            let random = source().map_err(|_| Error::NoRandom)?;
            self.last_ts_ms = ts;
            self.last_rand = random_to_parts(random);
            self.has_last = true;
            Ok(Uuid::from_parts(self.last_ts_ms, self.last_rand))
        } else {
            let next_rand = self.last_rand + 1;
            if next_rand >= (1u128 << 74) {
                return Err(Error::Exhausted);
            }
            self.last_rand = next_rand;
            Ok(Uuid::from_parts(self.last_ts_ms, self.last_rand))
        }
    }
}

impl Default for GeneratorV7 {
    fn default() -> GeneratorV7 {
        GeneratorV7::new()
    }
}

#[cfg(test)]
mod tests;
