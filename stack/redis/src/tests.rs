//! The properties the module docs claim: the pure parts on bytes (the parser
//! of every reply type, the limits, the command writer), then the whole
//! client over loopback and Unix sockets against a scripted fake server, which also
//! plays the servers that misbehave.
//!
//! Each guard is tested in one place only, so that a planted bug in it
//! (`stack/controls.py`) fails exactly one test.

mod secure;
mod subscribe;
#[cfg(unix)]
mod unix;

use crate::error::Error;
use crate::resp::{command, Limits, Parser, Value};
use crate::{Config, Connection, Options};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::thread::JoinHandle;
use std::time::Duration;

// ---- helpers for bytes ----

fn simple(text: &str) -> Vec<u8> {
    format!("+{text}\r\n").into_bytes()
}

fn err(text: &str) -> Vec<u8> {
    format!("-{text}\r\n").into_bytes()
}

fn integer(n: i64) -> Vec<u8> {
    format!(":{n}\r\n").into_bytes()
}

fn bulk(data: &[u8]) -> Vec<u8> {
    let mut out = format!("${}\r\n", data.len()).into_bytes();
    out.extend_from_slice(data);
    out.extend_from_slice(b"\r\n");
    out
}

fn null_bulk() -> Vec<u8> {
    b"$-1\r\n".to_vec()
}

fn array(elements: &[Vec<u8>]) -> Vec<u8> {
    let mut out = format!("*{}\r\n", elements.len()).into_bytes();
    for e in elements {
        out.extend_from_slice(e);
    }
    out
}

fn null_array() -> Vec<u8> {
    b"*-1\r\n".to_vec()
}

/// Feeds `bytes` to a fresh parser one byte at a time and gives the values,
/// so that a reply split at every byte boundary is tested.
fn parse_byte_by_byte(bytes: &[u8], limits: Limits) -> Result<Vec<Value>, Error> {
    let mut parser = Parser::new(limits);
    let mut values = Vec::new();
    for &b in bytes {
        parser.feed(&[b]);
        while let Some(v) = parser.next_value()? {
            values.push(v);
        }
    }
    while let Some(v) = parser.next_value()? {
        values.push(v);
    }
    Ok(values)
}

/// Feeds `bytes` to a fresh parser all at once and gives the values.
fn parse_all(bytes: &[u8], limits: Limits) -> Result<Vec<Value>, Error> {
    let mut parser = Parser::new(limits);
    parser.feed(bytes);
    let mut values = Vec::new();
    while let Some(v) = parser.next_value()? {
        values.push(v);
    }
    Ok(values)
}

// ---- the parser: every reply type ----

#[test]
fn resp2_simple_types_parse() {
    let bytes = [
        simple("OK"),
        err("ERR unknown command"),
        integer(12345),
        integer(-1),
        bulk(b"hello"),
        bulk(b""),
        null_bulk(),
        array(&[bulk(b"a"), integer(1), simple("x")]),
        null_array(),
    ]
    .concat();
    let values = parse_all(&bytes, Limits::default()).unwrap();
    assert_eq!(values, vec![
        Value::SimpleString("OK".to_string()),
        Value::Error("ERR unknown command".to_string()),
        Value::Integer(12345),
        Value::Integer(-1),
        Value::BulkString(Some(b"hello".to_vec())),
        Value::BulkString(Some(Vec::new())),
        Value::BulkString(None),
        Value::Array(Some(vec![
            Value::BulkString(Some(b"a".to_vec())),
            Value::Integer(1),
            Value::SimpleString("x".to_string()),
        ])),
        Value::Array(None),
    ]);
}

#[test]
fn resp3_types_parse() {
    let bytes = [
        b"_\r\n".to_vec(),                          // null
        b"#t\r\n".to_vec(),                         // boolean true
        b"#f\r\n".to_vec(),                         // boolean false
        b",3.14\r\n".to_vec(),                      // double
        b",inf\r\n".to_vec(),                       // double infinity
        b",-inf\r\n".to_vec(),                      // double -infinity
        b",nan\r\n".to_vec(),                       // double NaN
        b"(3492890652409043852930850943825024385\r\n".to_vec(), // big number
        b"=15\r\ntxt:Some string\r\n".to_vec(),     // verbatim string
        b"!21\r\nSYNTAX invalid syntax\r\n".to_vec(), // blob error
        b"%1\r\n$3\r\nfoo\r\n$3\r\nbar\r\n".to_vec(), // map
        b"~2\r\n$3\r\none\r\n$3\r\ntwo\r\n".to_vec(), // set
        b">2\r\n$7\r\nmessage\r\n$5\r\nhello\r\n".to_vec(), // push
        b"|1\r\n$5\r\nttl-1\r\n:3600\r\n$5\r\nvalue\r\n".to_vec(), // attribute
    ]
    .concat();
    let values = parse_all(&bytes, Limits::default()).unwrap();
    assert_eq!(values.len(), 14);
    assert_eq!(values[0], Value::Null);
    assert_eq!(values[1], Value::Boolean(true));
    assert_eq!(values[2], Value::Boolean(false));
    assert_eq!(values[3], Value::Double(3.14));
    assert_eq!(values[4], Value::Double(f64::INFINITY));
    assert_eq!(values[5], Value::Double(f64::NEG_INFINITY));
    assert!(matches!(values[6], Value::Double(n) if n.is_nan()));
    assert_eq!(values[7], Value::BigNumber("3492890652409043852930850943825024385".to_string()));
    assert_eq!(values[8], Value::VerbatimString(b"txt:Some string".to_vec()));
    assert_eq!(values[9], Value::BlobError(b"SYNTAX invalid syntax".to_vec()));
    assert_eq!(values[10], Value::Map(vec![(
        Value::BulkString(Some(b"foo".to_vec())),
        Value::BulkString(Some(b"bar".to_vec())),
    )]));
    assert_eq!(values[11], Value::Set(vec![
        Value::BulkString(Some(b"one".to_vec())),
        Value::BulkString(Some(b"two".to_vec())),
    ]));
    assert_eq!(values[12], Value::Push(vec![
        Value::BulkString(Some(b"message".to_vec())),
        Value::BulkString(Some(b"hello".to_vec())),
    ]));
    // The attribute is the 14th value (index 13).
    match &values[13] {
        Value::Attribute { attributes, reply } => {
            assert_eq!(attributes, &vec![(
                Value::BulkString(Some(b"ttl-1".to_vec())),
                Value::Integer(3600),
            )]);
            assert_eq!(**reply, Value::BulkString(Some(b"value".to_vec())));
        }
        other => panic!("expected an attribute, got {other:?}"),
    }
}

#[test]
fn nested_aggregates_parse() {
    // An array containing an array containing a map.
    let inner_map = b"%1\r\n$3\r\nkey\r\n$5\r\nvalue\r\n".to_vec();
    let inner_array = array(&[inner_map]);
    let outer = array(&[inner_array]);
    let values = parse_all(&outer, Limits::default()).unwrap();
    assert_eq!(values, vec![Value::Array(Some(vec![Value::Array(Some(vec![
        Value::Map(vec![(
            Value::BulkString(Some(b"key".to_vec())),
            Value::BulkString(Some(b"value".to_vec())),
        )]),
    ]))]))]);
}

#[test]
fn every_split_gives_the_same_values() {
    // Every reply type, fed whole and one byte at a time: the values are
    // the same, so a reply split at any byte boundary parses identically.
    let bytes = [
        simple("OK"),                                     // simple string
        err("ERR bad"),                                   // simple error
        integer(42),                                      // integer
        integer(i64::MIN),                                // the lowest integer
        bulk(b"some value with \r\n inside"),             // bulk string
        array(&[bulk(b"a"), array(&[integer(1), integer(2)]), null_bulk()]), // array
        b"%1\r\n+key\r\n:7\r\n".to_vec(),                 // map
        b">1\r\n+push\r\n".to_vec(),                      // push
        b"_\r\n".to_vec(),                                // null
        b"#t\r\n".to_vec(),                               // boolean
        b",3.25\r\n".to_vec(),                            // double
        b"(3492890652409043852930850943825024385\r\n".to_vec(), // big number
        b"=15\r\ntxt:Some string\r\n".to_vec(),           // verbatim string
        b"~2\r\n$3\r\none\r\n$3\r\ntwo\r\n".to_vec(),     // set
        b"!21\r\nSYNTAX invalid syntax\r\n".to_vec(),     // blob error
        b"|1\r\n$5\r\nttl-1\r\n:3600\r\n$5\r\nvalue\r\n".to_vec(), // attribute
    ]
    .concat();
    let whole = parse_all(&bytes, Limits::default()).unwrap();
    let split = parse_byte_by_byte(&bytes, Limits::default()).unwrap();
    assert_eq!(whole, split);
    assert_eq!(whole.len(), 16);
}

#[test]
fn the_extremes_of_an_integer_parse() {
    // i64::MIN and i64::MAX are valid RESP integers. The magnitude of
    // i64::MIN does not fit in a positive i64, so it is accumulated as a
    // negative number; one past either end of the range is a protocol
    // error.
    let values = parse_all(b":-9223372036854775808\r\n:9223372036854775807\r\n", Limits::default()).unwrap();
    assert_eq!(values, vec![Value::Integer(i64::MIN), Value::Integer(i64::MAX)]);
    // The lowest integer, one byte at a time too.
    let split = parse_byte_by_byte(b":-9223372036854775808\r\n", Limits::default()).unwrap();
    assert_eq!(split, vec![Value::Integer(i64::MIN)]);
    let result = parse_all(b":9223372036854775808\r\n", Limits::default());
    assert!(matches!(result, Err(Error::Protocol(_))), "{result:?}");
    let result = parse_all(b":-9223372036854775809\r\n", Limits::default());
    assert!(matches!(result, Err(Error::Protocol(_))), "{result:?}");
}

// ---- the parser: limits ----

#[test]
fn the_depth_limit_is_enforced() {
    let limits = Limits { max_depth: 2, ..Limits::default() };
    // Three levels of arrays: depth 0 (outer), 1 (middle), 2 (inner), and the
    // integer inside is at depth 3, which is over the limit of 2.
    let inner = array(&[integer(1)]);
    let middle = array(&[inner]);
    let outer = array(&[middle]);
    let result = parse_all(&outer, limits);
    assert!(matches!(result, Err(Error::TooLarge(_))), "{result:?}");
    // With a limit of 3 the same bytes are fine.
    let limits = Limits { max_depth: 3, ..Limits::default() };
    let result = parse_all(&outer, limits);
    assert!(result.is_ok(), "{result:?}");
}

#[test]
fn the_depth_limit_counts_an_aggregate_before_it_opens() {
    // The limit is how many aggregates may be open at once: at the limit a
    // scalar still parses, but no aggregate header does, not even one that
    // holds nothing.
    let no_aggregate = Limits { max_depth: 0, ..Limits::default() };
    let result = parse_all(b":1\r\n", no_aggregate);
    assert!(result.is_ok(), "{result:?}");
    for bytes in [b"*0\r\n".to_vec(), b"%0\r\n".to_vec(), b"~0\r\n".to_vec(), b">0\r\n".to_vec(), b"|0\r\n:1\r\n".to_vec()] {
        let result = parse_all(&bytes, no_aggregate);
        assert!(matches!(result, Err(Error::TooLarge(_))), "{bytes:?}: {result:?}");
    }

    // One aggregate may be open: an empty array is fine, an aggregate
    // inside it is refused whatever it holds.
    let one = Limits { max_depth: 1, ..Limits::default() };
    let result = parse_all(b"*0\r\n", one);
    assert!(result.is_ok(), "{result:?}");
    let result = parse_all(b"*1\r\n:1\r\n", one);
    assert!(result.is_ok(), "{result:?}");
    let result = parse_all(b"*1\r\n*0\r\n", one);
    assert!(matches!(result, Err(Error::TooLarge(_))), "{result:?}");
    let result = parse_all(b"*1\r\n%0\r\n", one);
    assert!(matches!(result, Err(Error::TooLarge(_))), "{result:?}");
}

#[test]
fn the_element_count_limit_is_enforced() {
    let limits = Limits { max_elements: 2, ..Limits::default() };
    let too_many = array(&[integer(1), integer(2), integer(3)]);
    let result = parse_all(&too_many, limits);
    assert!(matches!(result, Err(Error::TooLarge(_))), "{result:?}");
    let just_right = array(&[integer(1), integer(2)]);
    let result = parse_all(&just_right, limits);
    assert!(result.is_ok(), "{result:?}");
    // A map with too many entries is also refused.
    let map = b"%3\r\n+ a\r\n:1\r\n+ b\r\n:2\r\n+ c\r\n:3\r\n".to_vec();
    let result = parse_all(&map, limits);
    assert!(matches!(result, Err(Error::TooLarge(_))), "{result:?}");
}

#[test]
fn the_element_budget_counts_every_element_of_the_reply() {
    // The budget is for the whole reply, not per aggregate: two arrays of
    // two elements each are within a per-aggregate limit of four, but the
    // reply holds six elements in total and is refused.
    let limits = Limits { max_elements: 4, ..Limits::default() };
    let inner = array(&[integer(1), integer(2)]);
    let result = parse_all(&array(&[inner.clone(), inner]), limits);
    assert!(matches!(result, Err(Error::TooLarge(_))), "{result:?}");

    // Four elements in one array are exactly the budget.
    let just_right = array(&[integer(1), integer(2), integer(3), integer(4)]);
    let result = parse_all(&just_right, limits);
    assert!(result.is_ok(), "{result:?}");

    // A map entry is a key and a value: with a budget of four, two entries
    // (four values) fit exactly and three do not.
    let two = b"%2\r\n+a\r\n:1\r\n+b\r\n:2\r\n".to_vec();
    let result = parse_all(&two, limits);
    assert!(result.is_ok(), "{result:?}");
    let three = b"%3\r\n+a\r\n:1\r\n+b\r\n:2\r\n+c\r\n:3\r\n".to_vec();
    let result = parse_all(&three, limits);
    assert!(matches!(result, Err(Error::TooLarge(_))), "{result:?}");
}

#[test]
fn the_bulk_size_limit_is_enforced() {
    let limits = Limits { max_bulk: 4, ..Limits::default() };
    let too_big = bulk(b"hello");
    let result = parse_all(&too_big, limits);
    assert!(matches!(result, Err(Error::TooLarge(_))), "{result:?}");
    let just_right = bulk(b"hell");
    let result = parse_all(&just_right, limits);
    assert!(result.is_ok(), "{result:?}");
    // A blob error over the limit is refused too.
    let blob = b"!10\r\n0123456789\r\n".to_vec();
    let result = parse_all(&blob, limits);
    assert!(matches!(result, Err(Error::TooLarge(_))), "{result:?}");
}

#[test]
fn a_limit_is_checked_before_anything_is_allocated() {
    // A bulk string that claims to be huge but whose bytes never arrive:
    // the limit is checked at the header, before we wait for the body.
    let limits = Limits { max_bulk: 10, ..Limits::default() };
    let mut parser = Parser::new(limits);
    parser.feed(b"$999999999\r\n");
    let result = parser.next_value();
    assert!(matches!(result, Err(Error::TooLarge(_))), "{result:?}");
}

#[test]
fn a_line_over_the_line_limit_is_refused() {
    let limits = Limits { max_line: 8, ..Limits::default() };
    // A line of exactly the limit is fine.
    let mut parser = Parser::new(limits);
    parser.feed(b"+12345678\r\n");
    assert_eq!(parser.next_value().unwrap(), Some(Value::SimpleString("12345678".to_string())));
    // One byte more, terminator already in: refused.
    let mut parser = Parser::new(limits);
    parser.feed(b"+123456789\r\n");
    assert!(matches!(parser.next_value(), Err(Error::TooLarge(_))));
    // The same for an error line and for a big number line.
    let mut parser = Parser::new(limits);
    parser.feed(b"-123456789\r\n");
    assert!(matches!(parser.next_value(), Err(Error::TooLarge(_))));
    let mut parser = Parser::new(limits);
    parser.feed(b"(123456789\r\n");
    assert!(matches!(parser.next_value(), Err(Error::TooLarge(_))));
    // And for the header line of an aggregate.
    let mut parser = Parser::new(limits);
    parser.feed(b"*123456789\r\n");
    assert!(matches!(parser.next_value(), Err(Error::TooLarge(_))));
}

#[test]
fn an_unterminated_line_is_refused_as_soon_as_it_is_too_long() {
    // A hostile server sends `+` and then bytes without ever ending the
    // line. The parser refuses it as soon as the line provably passes the
    // limit, without waiting for a terminator that may never come.
    let limits = Limits { max_line: 4, ..Limits::default() };
    let mut parser = Parser::new(limits);
    parser.feed(b"+1234");
    assert!(matches!(parser.next_value().unwrap(), None));
    parser.feed(b"5");
    assert!(matches!(parser.next_value(), Err(Error::TooLarge(_))));
}

#[test]
fn a_reply_over_the_reply_limit_is_refused() {
    let limits = Limits { max_reply: 32, ..Limits::default() };
    // An array of ten elements, eight of them in: the buffered reply is over
    // the limit while the value is still incomplete.
    let mut parser = Parser::new(limits);
    parser.feed(b"*10\r\n:1\r\n:2\r\n:3\r\n:4\r\n:5\r\n:6\r\n:7\r\n:8\r\n");
    assert!(matches!(parser.next_value(), Err(Error::TooLarge(_))));
    // A whole value over the limit is refused too, when it is complete.
    let mut parser = Parser::new(limits);
    let mut bytes = b"$30\r\n".to_vec();
    bytes.extend_from_slice(&[b'x'; 30]);
    bytes.extend_from_slice(b"\r\n");
    parser.feed(&bytes);
    assert!(matches!(parser.next_value(), Err(Error::TooLarge(_))));
    // A value within the limit still parses.
    let mut parser = Parser::new(limits);
    parser.feed(b"$10\r\n0123456789\r\n");
    assert_eq!(parser.next_value().unwrap(), Some(Value::BulkString(Some(b"0123456789".to_vec()))));
}

// ---- the parser: malformed input ----

#[test]
fn malformed_input_is_refused_without_panicking() {
    // Each of these is malformed on its own: the parser can see the error
    // without waiting for more bytes.
    let cases: Vec<Vec<u8>> = vec![
        b"?\r\n".to_vec(),                                    // unknown type
        b"+bare \n".to_vec(),                                  // bare \n
        b"+bare \rX".to_vec(),                                 // bare \r
        b":not a number\r\n".to_vec(),                         // bad integer
        b":99999999999999999999\r\n".to_vec(),                 // integer overflow
        b"$-2\r\n".to_vec(),                                   // negative bulk length
        b"*-2\r\n".to_vec(),                                   // negative array count
        b"#x\r\n".to_vec(),                                    // bad boolean
        b",not a double\r\n".to_vec(),                         // bad double
        b"(12a34\r\n".to_vec(),                                // big number not digits
        b"=3\r\nab\r\n".to_vec(),                              // verbatim too short
        b"=5\r\ntxtXdata\r\n".to_vec(),                        // verbatim no ':'
        b"%-1\r\n".to_vec(),                                   // negative map count
    ];
    for bytes in cases {
        let result = parse_all(&bytes, Limits::default());
        assert!(result.is_err(), "expected an error for {bytes:?}, got {result:?}");
    }
}

#[test]
fn incomplete_input_produces_no_value() {
    // These are not malformed: the parser waits for more bytes and produces
    // no value, which is correct for an incremental parser.
    let cases: Vec<Vec<u8>> = vec![
        b"+no terminator".to_vec(),                            // no \r\n yet
        b"$5\r\nhell\r\n".to_vec(),                            // bulk claims 5, has 4 before \r\n
        b"$5\r\nhelloX".to_vec(),                              // bulk not yet followed by \r\n
        b"*2\r\n:1\r\n".to_vec(),                              // array short of elements
        b"!5\r\nhelloX".to_vec(),                              // blob error not yet followed by \r\n
    ];
    for bytes in cases {
        let result = parse_all(&bytes, Limits::default());
        assert!(result.is_ok(), "expected no error for incomplete {bytes:?}, got {result:?}");
        assert!(result.unwrap().is_empty(), "expected no value for incomplete {bytes:?}");
    }
}

#[test]
fn after_a_protocol_error_the_parser_keeps_returning_it() {
    let mut parser = Parser::new(Limits::default());
    parser.feed(b"?\r\n");
    let first = parser.next_value();
    assert!(matches!(first, Err(Error::Protocol(_))));
    // The parser is now failed: it keeps returning the same error.
    let second = parser.next_value();
    assert!(matches!(second, Err(Error::Protocol(_))));
    // Feeding more bytes does not help.
    parser.feed(b"+OK\r\n");
    let third = parser.next_value();
    assert!(matches!(third, Err(Error::Protocol(_))));
}

// ---- the command writer ----

#[test]
fn a_command_is_an_array_of_bulk_strings() {
    let bytes = command(&[b"SET", b"key", b"value"]);
    assert_eq!(bytes, b"*3\r\n$3\r\nSET\r\n$3\r\nkey\r\n$5\r\nvalue\r\n".to_vec());
}

#[test]
fn an_argument_with_special_bytes_keeps_its_own_length() {
    // An argument that contains \r\n or $ or * must not change the framing.
    let bytes = command(&[b"GET", b"a\r\n$9\r\ninjected"]);
    assert_eq!(bytes, b"*2\r\n$3\r\nGET\r\n$15\r\na\r\n$9\r\ninjected\r\n".to_vec());
    // And the parser reads it back as exactly two arguments.
    let values = parse_all(&bytes, Limits::default()).unwrap();
    assert_eq!(values, vec![Value::Array(Some(vec![
        Value::BulkString(Some(b"GET".to_vec())),
        Value::BulkString(Some(b"a\r\n$9\r\ninjected".to_vec())),
    ]))]);
}

#[test]
fn an_empty_command_is_an_empty_array() {
    let bytes = command(&[]);
    assert_eq!(bytes, b"*0\r\n".to_vec());
}

// ---- the fake server ----

/// What a `Peer` talks through: a socket, or TLS over one (`secure`).
trait Channel: Read + Write {
    fn set_timeout(&mut self, timeout: Duration);
    /// Ends the server's side as one that is gone does: nothing is said first.
    fn cut(&mut self);
}

impl Channel for TcpStream {
    fn set_timeout(&mut self, timeout: Duration) {
        self.set_read_timeout(Some(timeout)).unwrap();
    }
    fn cut(&mut self) {
        self.shutdown(Shutdown::Write).unwrap();
    }
}

/// The server side of one connection, run by a script on its own thread.
/// The parser stays alive between commands: several commands can arrive in
/// one write (pipelining), and the bytes past the first command must survive
/// until the next `read_command`.
struct Peer {
    stream: Box<dyn Channel>,
    parser: Parser,
}

impl Peer {
    fn new(stream: impl Channel + 'static) -> Peer {
        Peer { stream: Box::new(stream), parser: Parser::new(Limits::default()) }
    }

    /// Reads one command (an array of bulk strings) and gives its arguments.
    fn read_command(&mut self) -> Vec<Vec<u8>> {
        let mut chunk = [0u8; 4096];
        loop {
            if let Some(value) = self.parser.next_value().expect("the client sent a bad command") {
                let Value::Array(Some(items)) = value else { panic!("a command is not an array") };
                return items.into_iter().map(|item| match item {
                    Value::BulkString(Some(bytes)) => bytes,
                    other => panic!("a command argument is not a bulk string: {other:?}"),
                }).collect();
            }
            let n = self.stream.read(&mut chunk).expect("the client closed the connection");
            assert!(n > 0, "the client closed the connection");
            self.parser.feed(&chunk[..n]);
        }
    }

    fn send(&mut self, bytes: &[u8]) {
        self.stream.write_all(bytes).unwrap();
    }

    /// Whether the client closed the connection without sending more. Only
    /// a clean end of the stream counts: a read error (a timeout, a reset)
    /// is not a close.
    fn closed(&mut self) -> bool {
        if self.parser.has_pending() {
            return false;
        }
        self.stream.set_timeout(Duration::from_secs(5));
        let mut one = [0u8; 1];
        matches!(self.stream.read(&mut one), Ok(0))
    }
}

enum FakeAddress {
    Tcp(u16),
    #[cfg(unix)]
    Unix(unix::SocketDir),
}

#[derive(Clone, Copy)]
enum SocketKind {
    Tcp,
    #[cfg(unix)]
    Unix,
}

fn over_sockets(check: impl Fn(SocketKind)) {
    check(SocketKind::Tcp);
    #[cfg(unix)]
    check(SocketKind::Unix);
}

impl SocketKind {
    fn start(self, script: impl FnOnce(&mut Peer) + Send + 'static) -> Fake {
        match self {
            SocketKind::Tcp => Fake::start(script),
            #[cfg(unix)]
            SocketKind::Unix => {
                let dir = unix::SocketDir::new();
                let thread = dir.start(script);
                Fake { address: FakeAddress::Unix(dir), thread }
            }
        }
    }
}

struct Fake {
    address: FakeAddress,
    thread: JoinHandle<()>,
}

impl Fake {
    fn start(script: impl FnOnce(&mut Peer) + Send + 'static) -> Fake {
        Fake::raw(|stream| script(&mut Peer::new(stream)))
    }

    /// A server whose script gets the socket itself.
    fn raw(script: impl FnOnce(TcpStream) + Send + 'static) -> Fake {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let thread = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            let _ = stream.set_nodelay(true);
            script(stream);
        });
        Fake { address: FakeAddress::Tcp(port), thread }
    }

    fn config(&self) -> Config {
        match &self.address {
            FakeAddress::Tcp(port) => Config::new("127.0.0.1", *port),
            #[cfg(unix)]
            FakeAddress::Unix(_) => Config::new("", 0),
        }
    }

    fn connect(&self, config: &Config, options: &Options) -> Result<Connection, Error> {
        match &self.address {
            FakeAddress::Tcp(_) => Connection::connect(config, options),
            #[cfg(unix)]
            FakeAddress::Unix(dir) => Connection::connect_unix(dir.path(), config, options),
        }
    }

    /// Waits for the script, so that its assertions count.
    fn finish(self) {
        self.thread.join().expect("the script of the fake server failed");
    }
}

fn options() -> Options {
    Options {
        connect_timeout: Duration::from_secs(5),
        timeout: Duration::from_secs(5),
        ..Options::default()
    }
}

fn connect(fake: &Fake) -> Connection {
    fake.connect(&fake.config(), &options()).unwrap()
}

// ---- the whole client against it ----

#[test]
fn a_session_auth_selects_and_runs_commands_in_order() {
    over_sockets(|socket| {
        let fake = socket.start(|p| {
            // AUTH
            let args = p.read_command();
            assert_eq!(args, vec![b"AUTH".to_vec(), b"pencil".to_vec()]);
            p.send(&simple("OK"));
            // SELECT
            let args = p.read_command();
            assert_eq!(args, vec![b"SELECT".to_vec(), b"2".to_vec()]);
            p.send(&simple("OK"));
            // GET
            let args = p.read_command();
            assert_eq!(args, vec![b"GET".to_vec(), b"name".to_vec()]);
            p.send(&bulk(b"alice"));
            // SET without expiry
            let args = p.read_command();
            assert_eq!(args, vec![b"SET".to_vec(), b"name".to_vec(), b"bob".to_vec()]);
            p.send(&simple("OK"));
            // SET with expiry
            let args = p.read_command();
            assert_eq!(args, vec![
                b"SET".to_vec(), b"name".to_vec(), b"bob".to_vec(),
                b"PX".to_vec(), b"5000".to_vec(),
            ]);
            p.send(&simple("OK"));
            // DEL
            let args = p.read_command();
            assert_eq!(args, vec![b"DEL".to_vec(), b"a".to_vec(), b"b".to_vec()]);
            p.send(&integer(2));
            // INCR
            let args = p.read_command();
            assert_eq!(args, vec![b"INCR".to_vec(), b"counter".to_vec()]);
            p.send(&integer(43));
            // EXPIRE
            let args = p.read_command();
            assert_eq!(args, vec![b"EXPIRE".to_vec(), b"name".to_vec(), b"60".to_vec()]);
            p.send(&integer(1));
            assert!(p.closed());
        });
        let config = fake.config().password("pencil").database(2);
        let mut conn = fake.connect(&config, &options()).unwrap();
        assert_eq!(conn.get("name").unwrap(), Some(b"alice".to_vec()));
        conn.set("name", b"bob", None).unwrap();
        conn.set("name", b"bob", Some(Duration::from_millis(5000))).unwrap();
        assert_eq!(conn.del(&["a", "b"]).unwrap(), 2);
        assert_eq!(conn.incr("counter").unwrap(), 43);
        assert!(conn.expire("name", 60).unwrap());
        drop(conn);
        fake.finish();
    });
}

#[test]
fn a_sub_millisecond_expiry_is_refused_before_anything_is_sent() {
    over_sockets(|socket| {
        // An expiry under one millisecond would be sent as `PX 0`, which the
        // server rejects; the client refuses it locally as `BadRequest` and
        // sends nothing.
        let fake = socket.start(|p| {
            // No command arrives: the client closes without sending.
            assert!(p.closed());
        });
        let mut conn = connect(&fake);
        let result = conn.set("key", b"value", Some(Duration::from_micros(500)));
        assert!(matches!(result, Err(Error::BadRequest(_))), "{result:?}");
        let result = conn.set("key", b"value", Some(Duration::ZERO));
        assert!(matches!(result, Err(Error::BadRequest(_))), "{result:?}");
        assert!(conn.is_usable());
        drop(conn);
        fake.finish();
    });
}

#[test]
fn get_of_a_missing_key_gives_none() {
    over_sockets(|socket| {
        let fake = socket.start(|p| {
            let args = p.read_command();
            assert_eq!(args, vec![b"GET".to_vec(), b"missing".to_vec()]);
            p.send(&null_bulk());
            assert!(p.closed());
        });
        let mut conn = connect(&fake);
        assert_eq!(conn.get("missing").unwrap(), None);
        drop(conn);
        fake.finish();
    });
}

#[test]
fn a_server_error_leaves_the_connection_usable() {
    over_sockets(|socket| {
        let fake = socket.start(|p| {
            let args = p.read_command();
            assert_eq!(args, vec![b"GET".to_vec(), b"bad".to_vec()]);
            p.send(&err("ERR not an integer or out of range"));
            // The connection is still usable: the next command is answered.
            let args = p.read_command();
            assert_eq!(args, vec![b"GET".to_vec(), b"good".to_vec()]);
            p.send(&bulk(b"fine"));
            assert!(p.closed());
        });
        let mut conn = connect(&fake);
        let result = conn.get("bad");
        assert!(matches!(result, Err(Error::Server(m)) if m.contains("not an integer")));
        assert!(conn.is_usable());
        assert_eq!(conn.get("good").unwrap(), Some(b"fine".to_vec()));
        drop(conn);
        fake.finish();
    });
}

#[test]
fn a_blob_error_leaves_the_connection_usable() {
    over_sockets(|socket| {
        let fake = socket.start(|p| {
            let _ = p.read_command();
            p.send(b"!21\r\nSYNTAX invalid syntax\r\n");
            let args = p.read_command();
            assert_eq!(args, vec![b"GET".to_vec(), b"good".to_vec()]);
            p.send(&bulk(b"fine"));
            assert!(p.closed());
        });
        let mut conn = connect(&fake);
        let result = conn.get("bad");
        assert!(matches!(result, Err(Error::Server(m)) if m.contains("SYNTAX")));
        assert!(conn.is_usable());
        assert_eq!(conn.get("good").unwrap(), Some(b"fine".to_vec()));
        drop(conn);
        fake.finish();
    });
}

#[test]
fn an_integer_at_the_extreme_of_i64_is_a_reply_not_an_error() {
    over_sockets(|socket| {
        // `:-9223372036854775808` is a valid RESP integer. Its magnitude does
        // not fit in a positive i64, so it used to be refused as a protocol
        // error, which would have destroyed an otherwise healthy connection.
        let fake = socket.start(|p| {
            let args = p.read_command();
            assert_eq!(args, vec![b"INCR".to_vec(), b"counter".to_vec()]);
            p.send(&integer(i64::MIN));
            // The connection is still usable: the next command is answered.
            let args = p.read_command();
            assert_eq!(args, vec![b"GET".to_vec(), b"good".to_vec()]);
            p.send(&bulk(b"fine"));
            assert!(p.closed());
        });
        let mut conn = connect(&fake);
        assert_eq!(conn.incr("counter").unwrap(), i64::MIN);
        assert!(conn.is_usable());
        assert_eq!(conn.get("good").unwrap(), Some(b"fine".to_vec()));
        drop(conn);
        fake.finish();
    });
}

#[test]
fn a_reply_split_at_every_byte_boundary_over_the_socket() {
    // The fake server sends each reply one byte at a time, so the client's
    // reads see every reply split at every byte boundary, not as a whole.
    let fake = Fake::start(|p| {
        let _ = p.read_command();
        let _ = p.read_command();
        let _ = p.read_command();
        let replies: Vec<Vec<u8>> = vec![bulk(b"split"), integer(i64::MIN), b"_\r\n".to_vec()];
        for reply in &replies {
            for &b in reply {
                p.send(&[b]);
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        assert!(p.closed());
    });
    let mut conn = connect(&fake);
    let replies = conn.pipe(&[
        &[b"GET", b"a"],
        &[b"INCR", b"counter"],
        &[b"GET", b"b"],
    ]).unwrap();
    assert_eq!(replies, vec![
        Value::BulkString(Some(b"split".to_vec())),
        Value::Integer(i64::MIN),
        Value::Null,
    ]);
    assert!(conn.is_usable());
    drop(conn);
    fake.finish();
}

#[test]
fn a_timeout_makes_the_connection_unusable() {
    let fake = Fake::start(|p| {
        let _ = p.read_command();
        // Never reply: the client's deadline passes.
        std::thread::sleep(Duration::from_secs(10));
    });
    let config = fake.config();
    let options = Options {
        connect_timeout: Duration::from_secs(5),
        timeout: Duration::from_millis(200),
        ..Options::default()
    };
    let mut conn = Connection::connect(&config, &options).unwrap();
    let result = conn.get("key");
    assert!(matches!(result, Err(Error::Timeout)), "{result:?}");
    assert!(!conn.is_usable());
    // Every later call says Unusable and sends nothing.
    let result = conn.get("key");
    assert!(matches!(result, Err(Error::Unusable)), "{result:?}");
    drop(conn);
    // The fake server thread is still sleeping; do not join it.
    std::mem::forget(fake);
}

#[test]
fn a_server_that_dribbles_bytes_cannot_hold_the_caller() {
    // One deadline covers the whole reply: the fake server waits 50 ms
    // before each byte, so the five bytes of `+OK\r\n` arrive over 250 ms
    // and the last one lands past the client's 200 ms timeout. An
    // implementation that reset the read timeout on every received byte
    // would let the reply through, since every gap between two bytes is
    // under the timeout.
    let fake = Fake::start(|p| {
        let _ = p.read_command();
        for &b in b"+OK\r\n" {
            std::thread::sleep(Duration::from_millis(50));
            if p.stream.write_all(&[b]).is_err() {
                return; // the client gave up and closed
            }
        }
    });
    let config = fake.config();
    let options = Options {
        connect_timeout: Duration::from_secs(5),
        timeout: Duration::from_millis(200),
        ..Options::default()
    };
    let mut conn = Connection::connect(&config, &options).unwrap();
    let result = conn.get("key");
    assert!(matches!(result, Err(Error::Timeout)), "{result:?}");
    assert!(!conn.is_usable());
    drop(conn);
    // The server may still be dripping; do not join it.
    std::mem::forget(fake);
}

#[test]
fn a_protocol_error_makes_the_connection_unusable() {
    over_sockets(|socket| {
        let fake = socket.start(|p| {
            let _ = p.read_command();
            p.send(b"?not resp at all\r\n");
            assert!(p.closed());
        });
        let mut conn = connect(&fake);
        let result = conn.get("key");
        assert!(matches!(result, Err(Error::Protocol(_))), "{result:?}");
        assert!(!conn.is_usable());
        let result = conn.get("key");
        assert!(matches!(result, Err(Error::Unusable)), "{result:?}");
        drop(conn);
        fake.finish();
    });
}

#[test]
fn a_reply_over_a_limit_makes_the_connection_unusable() {
    over_sockets(|socket| {
        let fake = socket.start(|p| {
            let _ = p.read_command();
            // The length alone, which fits the default limit but not the one below: the client does not wait for the bytes.
            p.send(b"$5\r\n");
            assert!(p.closed());
        });
        let config = fake.config();
        let options = Options {
            connect_timeout: Duration::from_secs(5),
            timeout: Duration::from_secs(5),
            limits: Limits { max_bulk: 4, ..Limits::default() },
        };
        let mut conn = fake.connect(&config, &options).unwrap();
        let result = conn.get("key");
        assert!(matches!(result, Err(Error::TooLarge(_))), "{result:?}");
        assert!(!conn.is_usable());
        assert_eq!(conn.get("key"), Err(Error::Unusable));
        drop(conn);
        fake.finish();
    });
}

#[test]
fn a_push_message_is_not_taken_for_a_reply() {
    over_sockets(|socket| {
        // RESP3 allows a push message at any time. It is not the reply to the
        // command: the client reads past it, and the stream stays in step, so
        // the next command gets its own reply and not the previous one.
        let fake = socket.start(|p| {
            let args = p.read_command();
            assert_eq!(args, vec![b"GET".to_vec(), b"k1".to_vec()]);
            p.send(b">1\r\n+ping\r\n"); // an interleaved push message
            p.send(&bulk(b"alice"));     // the actual reply
            let args = p.read_command();
            assert_eq!(args, vec![b"GET".to_vec(), b"k2".to_vec()]);
            p.send(&bulk(b"bob"));
            assert!(p.closed());
        });
        let mut conn = connect(&fake);
        assert_eq!(conn.get("k1").unwrap(), Some(b"alice".to_vec()));
        assert_eq!(conn.get("k2").unwrap(), Some(b"bob".to_vec()));
        assert!(conn.is_usable());
        drop(conn);
        fake.finish();
    });
}

#[test]
fn an_attribute_in_front_of_a_reply_is_not_taken_for_it() {
    over_sockets(|socket| {
        // RESP3 "Attributes": metadata, then the command's real reply.
        let fake = socket.start(|p| {
            p.read_command();
            p.send(b"|1\r\n+ttl\r\n:3600\r\n");
            p.send(&bulk(b"alice"));
            assert!(p.closed());
        });
        let mut conn = connect(&fake);
        assert_eq!(conn.get("k1").unwrap(), Some(b"alice".to_vec()));
        assert!(conn.is_usable());
        drop(conn);
        fake.finish();
    });
}

#[test]
fn pipelining_skips_a_push_message_between_replies() {
    over_sockets(|socket| {
        let fake = socket.start(|p| {
            let _ = p.read_command();
            let _ = p.read_command();
            p.send(&bulk(b"first"));
            p.send(b">1\r\n+ping\r\n"); // an interleaved push message
            p.send(&bulk(b"second"));
            assert!(p.closed());
        });
        let mut conn = connect(&fake);
        let replies = conn.pipe(&[
            &[b"GET", b"a"],
            &[b"GET", b"b"],
        ]).unwrap();
        assert_eq!(replies, vec![
            Value::BulkString(Some(b"first".to_vec())),
            Value::BulkString(Some(b"second".to_vec())),
        ]);
        assert!(conn.is_usable());
        drop(conn);
        fake.finish();
    });
}

#[test]
fn a_reply_of_an_unexpected_type_makes_the_connection_unusable() {
    over_sockets(|socket| {
        // GET answered with a simple string: the helper reports a protocol
        // error, and a connection that had one is never reused.
        let fake = socket.start(|p| {
            let _ = p.read_command();
            p.send(&simple("OK"));
            assert!(p.closed());
        });
        let mut conn = connect(&fake);
        let result = conn.get("key");
        assert!(matches!(result, Err(Error::Protocol(_))), "{result:?}");
        assert!(!conn.is_usable());
        // Every later call says Unusable and sends nothing.
        let result = conn.get("key");
        assert!(matches!(result, Err(Error::Unusable)), "{result:?}");
        drop(conn);
        fake.finish();
    });
}

#[test]
fn pipelining_sends_all_commands_and_reads_all_replies() {
    over_sockets(|socket| {
        let fake = socket.start(|p| {
            // Three commands arrive in one write; read them one by one.
            let args = p.read_command();
            assert_eq!(args, vec![b"GET".to_vec(), b"a".to_vec()]);
            let args = p.read_command();
            assert_eq!(args, vec![b"GET".to_vec(), b"b".to_vec()]);
            let args = p.read_command();
            assert_eq!(args, vec![b"INCR".to_vec(), b"counter".to_vec()]);
            // Reply to all three.
            p.send(&bulk(b"first"));
            p.send(&null_bulk());
            p.send(&integer(7));
            assert!(p.closed());
        });
        let mut conn = connect(&fake);
        let replies = conn.pipe(&[
            &[b"GET", b"a"],
            &[b"GET", b"b"],
            &[b"INCR", b"counter"],
        ]).unwrap();
        assert_eq!(replies, vec![
            Value::BulkString(Some(b"first".to_vec())),
            Value::BulkString(None),
            Value::Integer(7),
        ]);
        drop(conn);
        fake.finish();
    });
}

#[test]
fn pipelining_keeps_a_server_error_in_its_place() {
    over_sockets(|socket| {
        let fake = socket.start(|p| {
            let _ = p.read_command();
            let _ = p.read_command();
            p.send(&err("ERR first failed"));
            p.send(&bulk(b"second ok"));
            assert!(p.closed());
        });
        let mut conn = connect(&fake);
        let replies = conn.pipe(&[
            &[b"GET", b"a"],
            &[b"GET", b"b"],
        ]).unwrap();
        assert_eq!(replies.len(), 2);
        assert!(replies[0].is_error());
        assert_eq!(replies[1], Value::BulkString(Some(b"second ok".to_vec())));
        assert!(conn.is_usable());
        drop(conn);
        fake.finish();
    });
}

#[test]
fn a_pipeline_shares_one_deadline_for_all_its_commands() {
    // One deadline covers the whole batch: the fake server takes 150 ms
    // for the first reply and another 150 ms for the second, so the second
    // reply arrives past the client's 200 ms timeout for the batch, though
    // each reply alone is in time.
    let fake = Fake::start(|p| {
        let _ = p.read_command();
        let _ = p.read_command();
        for reply in [bulk(b"first"), bulk(b"second")] {
            std::thread::sleep(Duration::from_millis(150));
            if p.stream.write_all(&reply).is_err() {
                return; // the client gave up and closed
            }
        }
    });
    let config = fake.config();
    let options = Options {
        connect_timeout: Duration::from_secs(5),
        timeout: Duration::from_millis(200),
        ..Options::default()
    };
    let mut conn = Connection::connect(&config, &options).unwrap();
    let result = conn.pipe(&[
        &[b"GET", b"a"],
        &[b"GET", b"b"],
    ]);
    assert!(matches!(result, Err(Error::Timeout)), "{result:?}");
    assert!(!conn.is_usable());
    drop(conn);
    fake.finish();
}

#[test]
fn hello3_switches_to_resp3() {
    over_sockets(|socket| {
        let fake = socket.start(|p| {
            let args = p.read_command();
            assert_eq!(args, vec![b"HELLO".to_vec(), b"3".to_vec()]);
            // A RESP3 map reply to HELLO.
            p.send(b"%7\r\n$6\r\nserver\r\n$5\r\nredis\r\n$7\r\nversion\r\n$5\r\n7.0.0\r\n$5\r\nproto\r\n:3\r\n$2\r\nid\r\n:1\r\n$4\r\nmode\r\n$10\r\nstandalone\r\n$4\r\nrole\r\n$6\r\nmaster\r\n$7\r\nmodules\r\n*0\r\n");
            let args = p.read_command();
            assert_eq!(args, vec![b"GET".to_vec(), b"key".to_vec()]);
            // A RESP3 null reply.
            p.send(b"_\r\n");
            assert!(p.closed());
        });
        let config = fake.config().resp3();
        let mut conn = fake.connect(&config, &options()).unwrap();
        // RESP3 null is None, like a RESP2 null bulk string.
        assert_eq!(conn.get("key").unwrap(), None);
        drop(conn);
        fake.finish();
    });
}

#[test]
fn a_server_that_closes_the_connection_gives_an_io_error() {
    over_sockets(|socket| {
        let fake = socket.start(|p| {
            let _ = p.read_command();
            // Close without replying.
            p.stream.cut();
        });
        let mut conn = connect(&fake);
        let result = conn.get("key");
        assert!(matches!(result, Err(Error::Io(_))), "{result:?}");
        assert!(!conn.is_usable());
        drop(conn);
        fake.finish();
    });
}

#[test]
fn a_password_is_sent_before_hello() {
    over_sockets(|socket| {
        let fake = socket.start(|p| {
            // A server with a password refuses anything but `AUTH` first.
            let args = p.read_command();
            if args[0] != b"AUTH".to_vec() {
                p.send(&err("NOAUTH HELLO must be called with the client already authenticated"));
                return;
            }
            p.send(&simple("OK"));
            let args = p.read_command();
            assert_eq!(args, vec![b"HELLO".to_vec(), b"3".to_vec()]);
            p.send(b"%1\r\n$5\r\nproto\r\n:3\r\n");
            assert_eq!(p.read_command(), [b"SELECT".to_vec(), b"2".to_vec()]);
            p.send(&simple("OK"));
            assert_eq!(p.read_command(), [b"GET".to_vec(), b"name".to_vec()]);
            p.send(&bulk(b"alice"));
            assert!(p.closed());
        });
        let config = fake.config().password("pencil").resp3().database(2);
        let mut conn = fake.connect(&config, &options()).unwrap();
        assert_eq!(conn.get("name").unwrap(), Some(b"alice".to_vec()));
        drop(conn);
        fake.finish();
    });
}

#[test]
fn a_refused_sign_in_keeps_the_code_and_not_the_servers_words() {
    over_sockets(|socket| {
        for (reply, kept) in [
            ("ERR unknown command 'AUTH', with args beginning with: 'pencil' ", "ERR the server refused AUTH"),
            ("WRONGPASS invalid username-password pair", "WRONGPASS the server refused AUTH"),
            ("pencil is not a password", "ERR the server refused AUTH"),
        ] {
            let fake = socket.start(move |p| {
                assert_eq!(p.read_command(), vec![b"AUTH".to_vec(), b"pencil".to_vec()]);
                p.send(&err(reply));
            });
            let error = fake.connect(&fake.config().password("pencil"), &options()).err().expect("the server refused");
            assert_eq!(error, Error::Server(kept.to_string()));
            assert!(!format!("{error} {error:?}").contains("pencil"), "{error:?}");
            fake.finish();
        }
    });
}

#[test]
fn a_large_reply_in_many_pieces_is_read_once() {
    // Parsing from the first byte again for each piece would take some
    // hundred million steps here.
    let elements: Vec<Vec<u8>> = (0..200_000).map(integer).collect();
    let bytes = array(&elements);
    let mut parser = Parser::new(Limits::default());
    let started = std::time::Instant::now();
    let mut read = None;
    for piece in bytes.chunks(1024) {
        parser.feed(piece);
        read = parser.next_value().unwrap();
    }
    assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
    let Some(Value::Array(Some(values))) = read else { panic!("{read:?}") };
    assert_eq!(values.len(), 200_000);
    assert_eq!(values[199_999], Value::Integer(199_999));
    assert!(!parser.has_pending());
}
