//! RESP2 and RESP3 (the protocol of Redis, after `HELLO 3`): values, an
//! incremental parser with limits, and the writing of commands.
//!
//! Owns: the `Value` type of every reply, the `Parser` that reads values out
//! of bytes as they arrive, and `command`, which writes a command as an
//! array of bulk strings. Pure: no I/O.
//!
//! The parser keeps:
//! - Bytes may arrive in any split: `feed` takes whatever came and
//!   `next_value` gives a value only when all of it is there.
//! - Each value of an aggregate is parsed once, however many reads bring
//!   it: the aggregates still open are kept between calls, so the time to
//!   read a reply grows with its size and not with its square.
//! - Limits on the nesting depth of aggregates, on the element count of one
//!   reply (every element of every aggregate in it, a map or attribute entry
//!   counting as its key and its value) and on the size of a bulk string,
//!   each checked as soon as the bytes that would exceed it have arrived,
//!   before anything is allocated for the body.
//! - The length of a line (a simple string, an error, a number, a header)
//!   and the total size of one reply value are limited too, and checked as
//!   the bytes arrive: an unterminated line or a reply that never finishes
//!   cannot grow the parser without bound. What one reply can cost in
//!   memory is bounded by the limits — the buffer and the string data
//!   within a small multiple of `max_reply`, the values within
//!   `max_elements` of them — so a hostile server cannot exhaust memory or
//!   the stack.
//! - Every length is checked against the bytes that are left before anything
//!   is allocated for it.
//! - It never panics, whatever the bytes are. After a bad value it keeps
//!   returning that same error: the stream cannot be read on.
//!
//! Commands are written as an array of bulk strings, each argument with its
//! own length. There is deliberately no function that builds a command by
//! concatenating strings: an argument can never change what the command is.

use crate::error::Error;

/// The limits of one reply. A server that exceeds any of them is refused
/// as soon as the bytes that would exceed it have arrived, before a value
/// that breaks the limit is produced.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// The deepest nesting of aggregates (arrays, maps, sets, pushes,
    /// attributes).
    pub max_depth: usize,
    /// The most elements in one reply value: every element of every
    /// aggregate in the reply counts, and a map or attribute entry counts
    /// as its key and its value. A header that claims more than remains in
    /// the budget is refused as soon as its line is in.
    pub max_elements: usize,
    /// The most bytes in one bulk string, blob error or verbatim string.
    pub max_bulk: usize,
    /// The most bytes in one line: a simple string, an error, a number, or
    /// the header line of any type. Checked while the line arrives, so an
    /// unterminated line cannot grow the parser without bound.
    pub max_line: usize,
    /// The most bytes in one reply value, headers and bodies together.
    /// Checked while the value is incomplete and when it is complete, so a
    /// reply that never finishes cannot grow the parser buffer without
    /// bound. Must be at least `max_bulk` plus a header line, or a single
    /// bulk at the bulk limit is refused.
    pub max_reply: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            max_depth: 64,
            max_elements: 1_000_000,
            max_bulk: 64 * 1024 * 1024,
            max_line: 64 * 1024,
            max_reply: 128 * 1024 * 1024,
        }
    }
}

/// One reply value. RESP2 types are the first five; the rest are RESP3, sent
/// after `HELLO 3`.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// `+OK\r\n`: a simple string.
    SimpleString(String),
    /// `-ERR ...\r\n`: a simple error. The connection stays usable.
    Error(String),
    /// `:12345\r\n`: a 64-bit signed integer.
    Integer(i64),
    /// `$5\r\nhello\r\n`, or `$-1\r\n` (`None`) in RESP2: a bulk string.
    BulkString(Option<Vec<u8>>),
    /// `*2\r\n...`, or `*-1\r\n` (`None`) in RESP2: an array.
    Array(Option<Vec<Value>>),
    /// `_\r\n`: a null (RESP3).
    Null,
    /// `#t\r\n` or `#f\r\n`: a boolean (RESP3).
    Boolean(bool),
    /// `,3.14\r\n`, `,inf\r\n`, `,-inf\r\n`, `,nan\r\n`: a double (RESP3).
    Double(f64),
    /// `(3492890...\r\n`: a big number, as its digits (RESP3).
    BigNumber(String),
    /// `=15\r\ntxt:Some string\r\n`: a verbatim string, format and data
    /// together (RESP3).
    VerbatimString(Vec<u8>),
    /// `%2\r\n<key><value>...`: a map (RESP3).
    Map(Vec<(Value, Value)>),
    /// `~2\r\n...`: a set (RESP3).
    Set(Vec<Value>),
    /// `>2\r\n...`: a push message (RESP3).
    Push(Vec<Value>),
    /// `!21\r\nSYNTAX invalid syntax\r\n`: a blob error (RESP3). The
    /// connection stays usable.
    BlobError(Vec<u8>),
    /// `|1\r\n<key><value><reply>`: attributes and the reply they apply to
    /// (RESP3).
    Attribute { attributes: Vec<(Value, Value)>, reply: Box<Value> },
}

impl Value {
    /// The string of a simple string, bulk string or verbatim string, if it
    /// is one and is valid UTF-8.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::SimpleString(s) => Some(s),
            Value::BulkString(Some(bytes)) | Value::VerbatimString(bytes) => std::str::from_utf8(bytes).ok(),
            _ => None,
        }
    }

    /// The integer of an `Integer` value.
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Integer(n) => Some(*n),
            _ => None,
        }
    }

    /// Whether this value is a server error (a simple or a blob error).
    pub fn is_error(&self) -> bool {
        matches!(self, Value::Error(_) | Value::BlobError(_))
    }
}

/// What parsing from a slice gave: a whole value and the bytes it consumed,
/// the header of an aggregate whose `values` come next, or that more bytes
/// are needed.
enum Parsed {
    Done(Value, usize),
    Open { kind: Kind, values: usize, used: usize },
    NeedMore,
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    Array,
    Map,
    Set,
    Push,
    Attribute,
}

/// An aggregate whose values are still arriving.
#[derive(Debug)]
struct Open {
    kind: Kind,
    /// How many values are still to come.
    left: usize,
    values: Vec<Value>,
}

impl Kind {
    /// The value made of `values`, all that the header asked for: keys and
    /// values in turn for a map, and for an attribute the reply last.
    fn close(self, mut values: Vec<Value>) -> Value {
        match self {
            Kind::Array => Value::Array(Some(values)),
            Kind::Set => Value::Set(values),
            Kind::Push => Value::Push(values),
            Kind::Map => Value::Map(pairs(values)),
            Kind::Attribute => {
                let reply = Box::new(values.pop().unwrap_or(Value::Null));
                Value::Attribute { attributes: pairs(values), reply }
            }
        }
    }
}

fn pairs(values: Vec<Value>) -> Vec<(Value, Value)> {
    let mut values = values.into_iter();
    let mut entries = Vec::with_capacity(values.len() / 2);
    while let (Some(key), Some(value)) = (values.next(), values.next()) {
        entries.push((key, value));
    }
    entries
}

/// Reads a line ending in `\r\n`, at most `max_line` bytes long. Gives the
/// line without the terminator and the bytes consumed, or `None` when the
/// line is not complete yet. A `\r` that is not followed by a `\n`, or a
/// `\n` that is not preceded by a `\r`, is a protocol error. A line longer
/// than `max_line` is refused as soon as the bytes prove it, even before
/// the terminator arrives.
fn line(bytes: &[u8], max_line: usize) -> Result<Option<(&[u8], usize)>, Error> {
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\r' => {
                if i + 1 >= bytes.len() {
                    // The `\n` has not arrived; the line is `i` bytes so far.
                    if i > max_line {
                        return Err(Error::TooLarge("a line from the server"));
                    }
                    return Ok(None);
                }
                if bytes[i + 1] != b'\n' {
                    return Err(Error::Protocol("a line ends with a bare \\r"));
                }
                if i > max_line {
                    return Err(Error::TooLarge("a line from the server"));
                }
                return Ok(Some((&bytes[..i], i + 2)));
            }
            b'\n' => return Err(Error::Protocol("a line ends with a bare \\n")),
            _ => i += 1,
        }
    }
    // No terminator in what has arrived: the line is `bytes.len()` bytes so
    // far, and it is already too long.
    if bytes.len() > max_line {
        return Err(Error::TooLarge("a line from the server"));
    }
    Ok(None)
}

/// Parses the decimal integer of a header line. A negative number is
/// accumulated as a negative value, so that `i64::MIN`, whose magnitude does
/// not fit in a positive `i64`, parses too; one past either end of the
/// range is a protocol error.
fn parse_int(text: &[u8], what: &'static str) -> Result<i64, Error> {
    if text.is_empty() {
        return Err(Error::Protocol(what));
    }
    let (negative, digits) = match text[0] {
        b'-' => (true, &text[1..]),
        b'+' => (false, &text[1..]),
        _ => (false, text),
    };
    if digits.is_empty() || !digits.iter().all(|b| b.is_ascii_digit()) {
        return Err(Error::Protocol(what));
    }
    let mut n: i64 = 0;
    for &b in digits {
        let digit = (b - b'0') as i64;
        let next = if negative {
            n.checked_mul(10).and_then(|v| v.checked_sub(digit))
        } else {
            n.checked_mul(10).and_then(|v| v.checked_add(digit))
        };
        n = next.ok_or(Error::Protocol(what))?;
    }
    Ok(n)
}

/// Parses one value, or the header of one aggregate, at the start of
/// `bytes`. `budget` is how many more values the reply may hold, and `depth`
/// how many aggregates are already open.
fn parse_token(bytes: &[u8], limits: &Limits, budget: usize, depth: usize) -> Result<Parsed, Error> {
    let Some(&ty) = bytes.first() else { return Ok(Parsed::NeedMore) };
    match ty {
        b'+' => simple_string(bytes, limits),
        b'-' => simple_error(bytes, limits),
        b':' => integer(bytes, limits),
        b'$' => bulk_string(bytes, limits),
        b'*' => aggregate(bytes, limits, Kind::Array, budget, depth),
        b'_' => null(bytes, limits),
        b'#' => boolean(bytes, limits),
        b',' => double(bytes, limits),
        b'(' => big_number(bytes, limits),
        b'=' => verbatim_string(bytes, limits),
        b'%' => aggregate(bytes, limits, Kind::Map, budget, depth),
        b'~' => aggregate(bytes, limits, Kind::Set, budget, depth),
        b'>' => aggregate(bytes, limits, Kind::Push, budget, depth),
        b'!' => blob_error(bytes, limits),
        b'|' => aggregate(bytes, limits, Kind::Attribute, budget, depth),
        _ => Err(Error::Protocol("an unknown reply type")),
    }
}

fn simple_string(bytes: &[u8], limits: &Limits) -> Result<Parsed, Error> {
    let Some((text, used)) = line(&bytes[1..], limits.max_line)? else { return Ok(Parsed::NeedMore) };
    let text = std::str::from_utf8(text)
        .map_err(|_| Error::Protocol("a simple string is not UTF-8"))?
        .to_string();
    Ok(Parsed::Done(Value::SimpleString(text), 1 + used))
}

fn simple_error(bytes: &[u8], limits: &Limits) -> Result<Parsed, Error> {
    let Some((text, used)) = line(&bytes[1..], limits.max_line)? else { return Ok(Parsed::NeedMore) };
    let text = String::from_utf8_lossy(text).into_owned();
    Ok(Parsed::Done(Value::Error(text), 1 + used))
}

fn integer(bytes: &[u8], limits: &Limits) -> Result<Parsed, Error> {
    let Some((text, used)) = line(&bytes[1..], limits.max_line)? else { return Ok(Parsed::NeedMore) };
    let n = parse_int(text, "an integer is not a decimal number")?;
    Ok(Parsed::Done(Value::Integer(n), 1 + used))
}

fn bulk_string(bytes: &[u8], limits: &Limits) -> Result<Parsed, Error> {
    let Some((header, header_used)) = line(&bytes[1..], limits.max_line)? else { return Ok(Parsed::NeedMore) };
    let len = parse_int(header, "a bulk length is not a decimal number")?;
    if len == -1 {
        return Ok(Parsed::Done(Value::BulkString(None), 1 + header_used));
    }
    if len < 0 {
        return Err(Error::Protocol("a negative bulk length"));
    }
    let len = usize::try_from(len).map_err(|_| Error::Protocol("a bulk length does not fit"))?;
    if len > limits.max_bulk {
        return Err(Error::TooLarge("a bulk string from the server"));
    }
    let data_start = 1 + header_used;
    // A `max_bulk` near `usize::MAX` on a 32-bit target must not overflow.
    if len > usize::MAX - data_start - 2 {
        return Err(Error::TooLarge("a bulk string from the server"));
    }
    if bytes.len() < data_start + len + 2 {
        return Ok(Parsed::NeedMore);
    }
    if &bytes[data_start + len..data_start + len + 2] != b"\r\n" {
        return Err(Error::Protocol("a bulk string is not followed by \\r\\n"));
    }
    Ok(Parsed::Done(Value::BulkString(Some(bytes[data_start..data_start + len].to_vec())), data_start + len + 2))
}

/// Reads the count of an aggregate header and checks it against the element
/// budget left in the reply. Gives the count and the bytes consumed by the
/// header, or `None` when the header line is not complete yet. A count of
/// `-1` (a null array in RESP2) is returned as `-1`; anything below that is
/// a protocol error. Each count unit costs `per_count` elements of the
/// budget (a map or attribute entry is a key and a value), so a header that
/// claims more than remains is refused as soon as the line is in.
fn aggregate_count(bytes: &[u8], limits: &Limits, what: &'static str, budget: usize, per_count: usize) -> Result<Option<(i64, usize)>, Error> {
    let Some((header, header_used)) = line(&bytes[1..], limits.max_line)? else { return Ok(None) };
    let count = parse_int(header, what)?;
    if count < -1 {
        return Err(Error::Protocol(what));
    }
    if count >= 0 {
        let n = usize::try_from(count).map_err(|_| Error::Protocol(what))?;
        if n > budget / per_count {
            return Err(Error::TooLarge("too many elements in a reply"));
        }
    }
    Ok(Some((count, 1 + header_used)))
}

/// The header of an aggregate, or the whole value when it holds nothing.
fn aggregate(bytes: &[u8], limits: &Limits, kind: Kind, budget: usize, depth: usize) -> Result<Parsed, Error> {
    // The limit is how many aggregates may be open at once: a header at the
    // limit would open one level too many, even when it holds nothing.
    if depth >= limits.max_depth {
        return Err(Error::TooLarge("the nesting depth of a reply"));
    }
    let (what, negative, per_count) = match kind {
        Kind::Array => ("an array count is not a decimal number", "", 1),
        Kind::Map => ("a map count is not a decimal number", "a negative map count", 2),
        Kind::Set => ("a set count is not a decimal number", "a negative set count", 1),
        Kind::Push => ("a push count is not a decimal number", "a negative push count", 1),
        Kind::Attribute => ("an attribute count is not a decimal number", "a negative attribute count", 2),
    };
    let Some((count, used)) = aggregate_count(bytes, limits, what, budget, per_count)? else {
        return Ok(Parsed::NeedMore);
    };
    if count < 0 {
        // Only an array has a null form in RESP2.
        return match kind {
            Kind::Array => Ok(Parsed::Done(Value::Array(None), used)),
            _ => Err(Error::Protocol(negative)),
        };
    }
    // The count is within the budget, so this does not overflow.
    let values = count as usize * per_count + usize::from(matches!(kind, Kind::Attribute));
    if values == 0 {
        return Ok(Parsed::Done(kind.close(Vec::new()), used));
    }
    Ok(Parsed::Open { kind, values, used })
}

fn null(bytes: &[u8], limits: &Limits) -> Result<Parsed, Error> {
    let Some((text, used)) = line(&bytes[1..], limits.max_line)? else { return Ok(Parsed::NeedMore) };
    if !text.is_empty() {
        return Err(Error::Protocol("a null is not exactly _\\r\\n"));
    }
    Ok(Parsed::Done(Value::Null, 1 + used))
}

fn boolean(bytes: &[u8], limits: &Limits) -> Result<Parsed, Error> {
    let Some((text, used)) = line(&bytes[1..], limits.max_line)? else { return Ok(Parsed::NeedMore) };
    match text {
        b"t" => Ok(Parsed::Done(Value::Boolean(true), 1 + used)),
        b"f" => Ok(Parsed::Done(Value::Boolean(false), 1 + used)),
        _ => Err(Error::Protocol("a boolean is not #t or #f")),
    }
}

fn double(bytes: &[u8], limits: &Limits) -> Result<Parsed, Error> {
    let Some((text, used)) = line(&bytes[1..], limits.max_line)? else { return Ok(Parsed::NeedMore) };
    let text = std::str::from_utf8(text).map_err(|_| Error::Protocol("a double is not ASCII"))?;
    let n = match text {
        "inf" => f64::INFINITY,
        "-inf" => f64::NEG_INFINITY,
        "nan" => f64::NAN,
        _ => text.parse::<f64>().map_err(|_| Error::Protocol("a double is not a number"))?,
    };
    Ok(Parsed::Done(Value::Double(n), 1 + used))
}

fn big_number(bytes: &[u8], limits: &Limits) -> Result<Parsed, Error> {
    let Some((text, used)) = line(&bytes[1..], limits.max_line)? else { return Ok(Parsed::NeedMore) };
    if text.len() > limits.max_bulk {
        return Err(Error::TooLarge("a big number from the server"));
    }
    let digits = if text.first() == Some(&b'-') { &text[1..] } else { text };
    if digits.is_empty() || !digits.iter().all(|b| b.is_ascii_digit()) {
        return Err(Error::Protocol("a big number is not digits"));
    }
    let text = std::str::from_utf8(text)
        .map_err(|_| Error::Protocol("a big number is not ASCII"))?
        .to_string();
    Ok(Parsed::Done(Value::BigNumber(text), 1 + used))
}

fn verbatim_string(bytes: &[u8], limits: &Limits) -> Result<Parsed, Error> {
    let Some((header, header_used)) = line(&bytes[1..], limits.max_line)? else { return Ok(Parsed::NeedMore) };
    let len = parse_int(header, "a verbatim length is not a decimal number")?;
    if len < 0 {
        return Err(Error::Protocol("a negative verbatim length"));
    }
    let len = usize::try_from(len).map_err(|_| Error::Protocol("a verbatim length does not fit"))?;
    if len > limits.max_bulk {
        return Err(Error::TooLarge("a verbatim string from the server"));
    }
    // The format is 3 bytes and a ':'; the data follows.
    if len < 4 {
        return Err(Error::Protocol("a verbatim string is shorter than its format"));
    }
    let data_start = 1 + header_used;
    // A `max_bulk` near `usize::MAX` on a 32-bit target must not overflow.
    if len > usize::MAX - data_start - 2 {
        return Err(Error::TooLarge("a bulk string from the server"));
    }
    if bytes.len() < data_start + len + 2 {
        return Ok(Parsed::NeedMore);
    }
    if &bytes[data_start + len..data_start + len + 2] != b"\r\n" {
        return Err(Error::Protocol("a verbatim string is not followed by \\r\\n"));
    }
    let body = &bytes[data_start..data_start + len];
    if body[3] != b':' {
        return Err(Error::Protocol("a verbatim string has no ':' after its format"));
    }
    Ok(Parsed::Done(Value::VerbatimString(body.to_vec()), data_start + len + 2))
}

fn blob_error(bytes: &[u8], limits: &Limits) -> Result<Parsed, Error> {
    let Some((header, header_used)) = line(&bytes[1..], limits.max_line)? else { return Ok(Parsed::NeedMore) };
    let len = parse_int(header, "a blob error length is not a decimal number")?;
    if len < 0 {
        return Err(Error::Protocol("a negative blob error length"));
    }
    let len = usize::try_from(len).map_err(|_| Error::Protocol("a blob error length does not fit"))?;
    if len > limits.max_bulk {
        return Err(Error::TooLarge("a blob error from the server"));
    }
    let data_start = 1 + header_used;
    // A `max_bulk` near `usize::MAX` on a 32-bit target must not overflow.
    if len > usize::MAX - data_start - 2 {
        return Err(Error::TooLarge("a bulk string from the server"));
    }
    if bytes.len() < data_start + len + 2 {
        return Ok(Parsed::NeedMore);
    }
    if &bytes[data_start + len..data_start + len + 2] != b"\r\n" {
        return Err(Error::Protocol("a blob error is not followed by \\r\\n"));
    }
    Ok(Parsed::Done(Value::BlobError(bytes[data_start..data_start + len].to_vec()), data_start + len + 2))
}

/// Collects bytes and hands out whole values.
#[derive(Debug)]
pub struct Parser {
    buf: Vec<u8>,
    /// Where the reply being read starts in `buf`.
    start: usize,
    /// How many bytes of it are parsed.
    read: usize,
    /// Its aggregates still waiting for values, the outermost first.
    open: Vec<Open>,
    /// How many more values it may hold.
    budget: usize,
    limits: Limits,
    failed: Option<Error>,
}

impl Parser {
    pub fn new(limits: Limits) -> Parser {
        Parser { buf: Vec::new(), start: 0, read: 0, open: Vec::new(), budget: limits.max_elements, limits, failed: None }
    }

    /// Appends bytes. The limits are enforced in `next_value`, so call it
    /// after every feed: once `next_value` has run, an incomplete value
    /// holds at most `limits.max_reply` bytes.
    pub fn feed(&mut self, bytes: &[u8]) {
        if self.failed.is_none() {
            self.buf.extend_from_slice(bytes);
        }
    }

    /// The next whole value, or `None` if more bytes are needed.
    pub fn next_value(&mut self) -> Result<Option<Value>, Error> {
        if let Some(e) = &self.failed {
            return Err(e.clone());
        }
        let result = self.step();
        if let Err(e) = &result {
            self.failed = Some(e.clone());
            self.buf = Vec::new();
            self.open = Vec::new();
            self.start = 0;
            self.read = 0;
        }
        result
    }

    fn step(&mut self) -> Result<Option<Value>, Error> {
        loop {
            // Every value below the root costs one of the budget, so the
            // values of a reply are bounded however the aggregates nest.
            let depth = self.open.len();
            if depth > self.limits.max_depth {
                return Err(Error::TooLarge("the nesting depth of a reply"));
            }
            let mut budget = self.budget;
            if depth > 0 {
                budget = budget.checked_sub(1).ok_or(Error::TooLarge("too many elements in a reply"))?;
            }
            let mut value = match parse_token(&self.buf[self.start + self.read..], &self.limits, budget, depth)? {
                Parsed::NeedMore => {
                    // The bytes still buffered all belong to this one reply.
                    // If they already pass the limit, the finished one
                    // never will be within it.
                    if self.buf.len() - self.start > self.limits.max_reply {
                        return Err(Error::TooLarge("a reply from the server"));
                    }
                    return Ok(None);
                }
                Parsed::Open { kind, values, used } => {
                    self.budget = budget;
                    self.read += used;
                    self.open.push(Open { kind, left: values, values: Vec::with_capacity(values.min(1024)) });
                    continue;
                }
                Parsed::Done(value, used) => {
                    self.budget = budget;
                    self.read += used;
                    value
                }
            };
            // Put the value in its aggregate, which may complete it and the
            // ones around it.
            loop {
                let Some(mut top) = self.open.pop() else { return self.finish().map(|()| Some(value)) };
                top.values.push(value);
                top.left -= 1;
                if top.left > 0 {
                    self.open.push(top);
                    break;
                }
                value = top.kind.close(top.values);
            }
        }
    }

    /// Lets go of the bytes of a finished reply.
    fn finish(&mut self) -> Result<(), Error> {
        if self.read > self.limits.max_reply {
            return Err(Error::TooLarge("a reply from the server"));
        }
        self.start += self.read;
        self.read = 0;
        self.budget = self.limits.max_elements;
        if self.start == self.buf.len() {
            self.buf.clear();
            self.start = 0;
        } else if self.start >= 64 * 1024 {
            self.buf.drain(..self.start);
            self.start = 0;
        }
        Ok(())
    }

    /// Whether bytes are held that no value has used yet.
    pub fn has_pending(&self) -> bool {
        self.start < self.buf.len()
    }
}

/// Writes one command as an array of bulk strings: `*N\r\n` then each
/// argument as `$len\r\n<bytes>\r\n`. No argument is ever concatenated into
/// another: each keeps its own length.
pub fn command(args: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(b'*');
    out.extend_from_slice(args.len().to_string().as_bytes());
    out.extend_from_slice(b"\r\n");
    for arg in args {
        out.push(b'$');
        out.extend_from_slice(arg.len().to_string().as_bytes());
        out.extend_from_slice(b"\r\n");
        out.extend_from_slice(arg);
        out.extend_from_slice(b"\r\n");
    }
    out
}
