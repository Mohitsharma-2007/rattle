//! Reading a chunked body (RFC 9112 sections 6.1 and 7.1), a few bytes or
//! many at a time.
//!
//! Owns: `Decoder`, `Limits` and `Error`.
//! Never absorbs: reading the socket, or deciding that a body is chunked
//! (`Request::framing`); that is the caller.
//! The properties it keeps, tested in `tests.rs`: the body is the chunks'
//! data joined, however the input is split; the decoder stops exactly at
//! the end of the trailer section and says how many bytes it took, so what
//! follows is the next message; a chunk size is hexadecimal digits only and
//! a size past `Limits::max_body` (or past what a `usize` holds) is refused
//! as soon as it is read, before its data; a size line or the trailer
//! section longer than its limit is refused, and so are small chunks whose
//! size lines add up to far more than their data; a line ends with CRLF only (a
//! bare LF or CR is refused, as is any control byte in an extension or a
//! trailer) and a trailer is a well formed field line; trailers are read
//! and dropped (RFC 9110 section 6.5.1 lets a recipient do so).
//!
//! The decoder is pure and keeps no clock or socket, so a client can use it
//! for a response body with limits of its own.

/// Longest chunk size line: digits, extension and CRLF.
pub const MAX_CHUNK_LINE: usize = 1024;
/// Longest trailer section, in bytes.
pub const MAX_TRAILER_BYTES: usize = 8 * 1024;
/// Most trailer fields.
pub const MAX_TRAILERS: usize = 32;
/// Most bytes that the size lines may have beyond what their chunks account
/// for: 16 for each chunk, and two for each byte of data.
pub const MAX_EXCESS: usize = 16 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The most data bytes, all chunks together.
    pub max_body: usize,
    /// The most bytes in one chunk size line.
    pub max_line: usize,
    /// The most bytes in the trailer section.
    pub max_trailer_bytes: usize,
    /// The most fields in the trailer section.
    pub max_trailers: usize,
}

impl Limits {
    /// This crate's limits for a line and the trailers, with a body limit of the caller's.
    pub fn new(max_body: usize) -> Limits {
        Limits { max_body, max_line: MAX_CHUNK_LINE, max_trailer_bytes: MAX_TRAILER_BYTES, max_trailers: MAX_TRAILERS }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Not a chunked body; answer 400.
    Malformed,
    /// The data would pass `max_body`; answer 413.
    BodyTooLarge,
    /// A size line or the trailers are past their limits; answer 431.
    LineTooLong,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Hexadecimal digits of a chunk size.
    Size,
    /// Blanks after the size, before `;` or CR.
    Blanks,
    /// A chunk extension, which is read and dropped.
    Extension,
    SizeLf,
    /// This many data bytes are still to come.
    Data(usize),
    DataCr,
    DataLf,
    /// The start of a trailer line: a field name, or CR when the section ends.
    TrailerStart,
    TrailerName,
    TrailerValue,
    TrailerLf,
    EndLf,
    Done,
}

pub struct Decoder {
    state: State,
    size: usize,
    digits: usize,
    /// Bytes of the size line being read.
    line: usize,
    /// See `MAX_EXCESS`.
    excess: usize,
    trailer_bytes: usize,
    trailers: usize,
    limits: Limits,
    body: Vec<u8>,
}

impl Decoder {
    pub fn new(limits: Limits) -> Decoder {
        Decoder { state: State::Size, size: 0, digits: 0, line: 0, excess: 0, trailer_bytes: 0, trailers: 0, limits, body: Vec::new() }
    }

    /// Whether the last chunk and the trailer section have been read.
    pub fn is_done(&self) -> bool {
        self.state == State::Done
    }

    /// The data read so far; all of it once `is_done`.
    pub fn body(&self) -> &[u8] {
        &self.body
    }

    /// Takes the data read so far, for a caller that uses a body as it
    /// arrives. What was taken no longer counts towards `Limits::max_body`.
    pub fn take_body(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.body)
    }

    pub fn into_body(self) -> Vec<u8> {
        self.body
    }

    /// Takes bytes from the start of `input` and returns how many it took:
    /// all of them, or up to the end of the body, after which `is_done`.
    pub fn feed(&mut self, input: &[u8]) -> Result<usize, Error> {
        let mut i = 0;
        while i < input.len() && !self.is_done() {
            if let State::Data(left) = self.state {
                let n = left.min(input.len() - i);
                self.body.extend_from_slice(&input[i..i + n]);
                i += n;
                self.state = if n == left { State::DataCr } else { State::Data(left - n) };
            } else {
                self.step(input[i])?;
                i += 1;
            }
        }
        Ok(i)
    }

    fn step(&mut self, b: u8) -> Result<(), Error> {
        let in_trailers = matches!(self.state, State::TrailerStart | State::TrailerName | State::TrailerValue | State::TrailerLf | State::EndLf);
        if in_trailers {
            self.trailer_bytes += 1;
            if self.trailer_bytes > self.limits.max_trailer_bytes {
                return Err(Error::LineTooLong);
            }
        } else {
            self.line += 1;
            if self.line > self.limits.max_line {
                return Err(Error::LineTooLong);
            }
        }
        let control = (b < b' ' && b != b'\t') || b == 0x7f;
        self.state = match (self.state, b) {
            (State::Size, _) if b.is_ascii_hexdigit() => {
                let digit = (b as char).to_digit(16).unwrap_or(0) as usize;
                // Past what a usize holds is past any limit.
                self.size = self.size.checked_mul(16).and_then(|s| s.checked_add(digit)).ok_or(Error::BodyTooLarge)?;
                if self.size > self.limits.max_body - self.body.len() {
                    return Err(Error::BodyTooLarge);
                }
                self.digits += 1;
                State::Size
            }
            (State::Size | State::Blanks, b' ' | b'\t') if self.digits > 0 => State::Blanks,
            (State::Size | State::Blanks, b';') if self.digits > 0 => State::Extension,
            (State::Size | State::Blanks | State::Extension, b'\r') if self.digits > 0 => State::SizeLf,
            (State::Extension, _) if !control => State::Extension,
            (State::SizeLf, b'\n') if self.size > 0 => {
                // Else a body of 1 MiB, a byte in each chunk and 1 KiB in each
                // size line, would have us read 1 GiB (in Go, CVE-2023-39326).
                let fair = self.size.saturating_mul(2).saturating_add(16);
                self.excess = (self.excess + self.line).saturating_sub(fair);
                if self.excess > MAX_EXCESS {
                    return Err(Error::LineTooLong);
                }
                self.line = 0;
                State::Data(self.size)
            }
            (State::SizeLf, b'\n') => State::TrailerStart,
            (State::DataCr, b'\r') => State::DataLf,
            (State::DataLf, b'\n') => {
                (self.size, self.digits, self.line) = (0, 0, 0);
                State::Size
            }
            (State::TrailerStart, b'\r') => State::EndLf,
            (State::TrailerStart, _) if is_token_byte(b) => {
                self.trailers += 1;
                if self.trailers > self.limits.max_trailers {
                    return Err(Error::LineTooLong);
                }
                State::TrailerName
            }
            (State::TrailerName, _) if is_token_byte(b) => State::TrailerName,
            (State::TrailerName, b':') => State::TrailerValue,
            (State::TrailerValue, b'\r') => State::TrailerLf,
            (State::TrailerValue, _) if !control => State::TrailerValue,
            (State::TrailerLf, b'\n') => State::TrailerStart,
            (State::EndLf, b'\n') => State::Done,
            _ => return Err(Error::Malformed),
        };
        Ok(())
    }
}

/// RFC 9110 `token` characters, which field names are made of.
fn is_token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}
