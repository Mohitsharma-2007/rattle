//! The wire formats a server function may choose.
//!
//! Owns: `Format`, its content type, and the choice of encoder.
//! Never absorbs: the encodings themselves (`json`, `cbor.rs`,
//! `msgpack.rs`).
//! Every format carries the same `Value`s: a number that is not finite
//! is written as `null` in all three, as JSON must, so a call gives one
//! result whatever its format. The binary formats write a whole number
//! within `json::wire::EXACT` as an integer and any other number as a 64-bit float.

use json::wire::EXACT;
use json::Value;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// RFC 8259, the default: readable in the browser's network panel.
    Json,
    /// RFC 8949, compact and binary.
    Cbor,
    /// The MessagePack specification, compact and binary.
    MessagePack,
}

/// Why the bytes are not a value in a format, and the byte offset where
/// that was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Malformed {
    pub at: usize,
    pub why: &'static str,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Json, Format::Cbor, Format::MessagePack];

    pub fn content_type(self) -> &'static str {
        match self {
            Format::Json => "application/json",
            Format::Cbor => "application/cbor",
            Format::MessagePack => "application/msgpack",
        }
    }

    pub fn encode(self, value: &Value) -> Vec<u8> {
        match self {
            Format::Json => json::encode(value).into_bytes(),
            Format::Cbor => crate::cbor::encode(value),
            Format::MessagePack => crate::msgpack::encode(value),
        }
    }

    pub fn decode(self, bytes: &[u8]) -> Result<Value, Malformed> {
        match self {
            Format::Json => {
                let text = std::str::from_utf8(bytes)
                    .map_err(|e| Malformed { at: e.valid_up_to(), why: "not UTF-8" })?;
                json::decode(text).map_err(|r| Malformed { at: r.at, why: r.why })
            }
            Format::Cbor => crate::cbor::decode(bytes),
            Format::MessagePack => crate::msgpack::decode(bytes),
        }
    }
}

/// How a binary format writes a number: a whole one within `EXACT` as an
/// integer, any other finite one as a float, and a non-finite one as null.
pub(crate) enum Number {
    Positive(u64),
    /// `-1 - n`, as CBOR counts.
    Negative(u64),
    Float(f64),
    Null,
}

pub(crate) fn number(n: f64) -> Number {
    if !n.is_finite() {
        Number::Null
    } else if n.fract() == 0.0 && n.abs() <= EXACT as f64 && !(n == 0.0 && n.is_sign_negative()) {
        if n >= 0.0 { Number::Positive(n as u64) } else { Number::Negative((-n) as u64 - 1) }
    } else {
        Number::Float(n)
    }
}

/// The reading half both binary formats share: a cursor with limits.
pub(crate) struct Reader<'a> {
    pub bytes: &'a [u8],
    pub at: usize,
    /// Heads that the arrays and maps read so far said they hold.
    promised: u64,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Reader<'a> {
        Reader { bytes, at: 0, promised: 0 }
    }

    pub fn fail<T>(&self, why: &'static str) -> Result<T, Malformed> {
        Err(Malformed { at: self.at, why })
    }

    pub fn take(&mut self, n: usize) -> Result<&'a [u8], Malformed> {
        if self.bytes.len() - self.at < n {
            return self.fail("truncated");
        }
        let piece = &self.bytes[self.at..self.at + n];
        self.at += n;
        Ok(piece)
    }

    pub fn byte(&mut self) -> Result<u8, Malformed> {
        Ok(self.take(1)?[0])
    }

    /// A big-endian unsigned integer of `n` bytes.
    pub fn uint(&mut self, n: usize) -> Result<u64, Malformed> {
        Ok(self.take(n)?.iter().fold(0, |acc, b| (acc << 8) | u64::from(*b)))
    }

    /// A count of items that each take at least one byte: refused when the
    /// rest of the input could not hold them, before anything is allocated.
    pub fn count(&self, n: u64) -> Result<usize, Malformed> {
        if n > (self.bytes.len() - self.at) as u64 { self.fail("a length longer than the input") } else { Ok(n as usize) }
    }

    /// The `n` heads an array or a map says it holds: one for each item of an
    /// array, two for each pair of a map. Every item and key starts with a
    /// head byte of its own, so the heads that all the arrays and maps of one
    /// input promise, nested ones included, add up to fewer than its bytes.
    /// Refused when they would not, before anything is allocated: one array
    /// inside another could each claim the rest of the input, and then each
    /// level of nesting would reserve room for it again. So an input of
    /// `n` bytes never has room reserved for more than `n` `Value`s.
    pub fn heads(&mut self, n: u64) -> Result<usize, Malformed> {
        let n = self.count(n)?;
        match self.promised.checked_add(n as u64) {
            Some(promised) if promised < self.bytes.len() as u64 => {
                self.promised = promised;
                Ok(n)
            }
            _ => self.fail("more items than the input has bytes"),
        }
    }

    pub fn text(&mut self, n: u64) -> Result<String, Malformed> {
        let n = self.count(n)?;
        let start = self.at;
        let piece = self.take(n)?;
        match std::str::from_utf8(piece) {
            Ok(s) => Ok(s.to_string()),
            Err(_) => Err(Malformed { at: start, why: "a string that is not UTF-8" }),
        }
    }

    /// An integer read from the wire, as a `Value` number, refused when a
    /// typed reader would refuse the number.
    pub fn whole(&self, n: u64, negative: bool) -> Result<Value, Malformed> {
        // -1 - n must be at least -EXACT, and n at most EXACT.
        let limit = if negative { EXACT - 1 } else { EXACT };
        if n > limit {
            return self.fail("an integer beyond 2^53 - 1");
        }
        Ok(Value::Number(if negative { -1.0 - n as f64 } else { n as f64 }))
    }

    pub fn end(&self) -> Result<(), Malformed> {
        if self.at == self.bytes.len() { Ok(()) } else { self.fail("bytes after the value") }
    }
}

/// An object being read: keys in order, a repeated key refused, as `json`
/// does, in time linear in the number of keys.
pub(crate) struct Object {
    entries: Vec<(String, Value)>,
    seen: HashSet<String>,
}

impl Object {
    pub fn new() -> Object {
        Object { entries: Vec::new(), seen: HashSet::new() }
    }

    pub fn insert(&mut self, reader: &Reader, key: String, value: Value) -> Result<(), Malformed> {
        if !self.seen.insert(key.clone()) {
            return reader.fail("a key twice in one map");
        }
        self.entries.push((key, value));
        Ok(())
    }

    pub fn finish(self) -> Value {
        Value::Object(self.entries.into())
    }
}
