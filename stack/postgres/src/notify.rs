//! Notifications (`LISTEN`/`NOTIFY`), with no I/O: the SQL that asks for
//! them, and the bounded queue that holds the ones a connection received.
//!
//! The wire format is "NotificationResponse" in the PostgreSQL protocol
//! docs: an Int32 backend `pid`, a String channel and a String payload.
//! `message` decodes it; what is here is what the client does with it.
//!
//! A channel name goes into SQL as an identifier, so it is written in double
//! quotes with each `"` doubled. PostgreSQL refuses a zero-length delimited
//! identifier and truncates an identifier past 63 bytes (`NAMEDATALEN`), which
//! would have the client listen on a name it did not ask for, so both are
//! refused here instead. A payload goes into SQL as an escape string literal
//! (`E'...'`), with each `\` and each `'` doubled: an escape string processes
//! backslash escapes whether or not standard conforming strings are on, so
//! the payload is delivered exactly in both cases. A NUL byte cannot appear
//! in either: the protocol's strings are NUL-terminated.
//!
//! Only `Connection::listen` and `Connection::unlisten` may change what the
//! session listens on: `is_listen_statement` makes `query` refuse a raw
//! `LISTEN` or `UNLISTEN`, so the pool's record of a connection is never
//! wrong and a connection that listens is never handed to another caller.
//! Both are refused while a transaction is open, because PostgreSQL applies
//! them at commit and a rollback would make that record wrong.

use crate::error::Error;
use std::collections::VecDeque;

/// One notification (`NotificationResponse`): the `pid` of the backend that
/// sent it, the channel and the payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notification {
    pub pid: i32,
    pub channel: String,
    pub payload: String,
}

/// The most bytes a channel name may have. PostgreSQL's `NAMEDATALEN` is 64
/// including the terminating NUL, and a longer identifier is truncated, so a
/// name over the limit would not be the name the server listens on.
pub const MAX_CHANNEL_BYTES: usize = 63;

fn no_nul(text: &str, what: &'static str) -> Result<(), Error> {
    if text.as_bytes().contains(&0) { Err(Error::BadRequest(what)) } else { Ok(()) }
}

/// The channel name as a quoted SQL identifier, for `LISTEN "name"`.
/// Every `"` in the name is doubled, so the name cannot escape its quotes.
/// Refused: a NUL byte, an empty name (PostgreSQL refuses a zero-length
/// delimited identifier) and a name over `MAX_CHANNEL_BYTES` (the server
/// would truncate it).
pub fn quote_channel(name: &str) -> Result<String, Error> {
    no_nul(name, "the channel name has a NUL byte")?;
    if name.is_empty() {
        return Err(Error::BadRequest("the channel name is empty; PostgreSQL refuses a zero-length delimited identifier"));
    }
    if name.len() > MAX_CHANNEL_BYTES {
        return Err(Error::BadRequest("the channel name is longer than 63 bytes; PostgreSQL would truncate it"));
    }
    let mut out = String::with_capacity(name.len() + 2);
    out.push('"');
    for c in name.chars() {
        if c == '"' {
            out.push('"');
        }
        out.push(c);
    }
    out.push('"');
    Ok(out)
}

/// The text as a SQL escape string literal, for `NOTIFY "channel", E'payload'`.
/// An `E'...'` literal processes backslash escapes whether or not standard
/// conforming strings are on, so doubling each `\` and each `'` delivers the
/// text exactly in both cases. With a plain `'...'` literal a backslash would
/// escape the closing quote once standard conforming strings are off. A NUL
/// byte is refused.
pub fn quote_literal(text: &str) -> Result<String, Error> {
    no_nul(text, "the payload has a NUL byte")?;
    let mut out = String::with_capacity(text.len() + 3);
    out.push('E');
    out.push('\'');
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("''"),
            _ => out.push(c),
        }
    }
    out.push('\'');
    Ok(out)
}

/// The SQL that starts listening on `channel`.
pub fn listen(channel: &str) -> Result<String, Error> {
    Ok(format!("LISTEN {}", quote_channel(channel)?))
}

/// The SQL that stops listening on `channel`.
pub fn unlisten(channel: &str) -> Result<String, Error> {
    Ok(format!("UNLISTEN {}", quote_channel(channel)?))
}

/// The SQL that sends `payload` on `channel`.
pub fn notify(channel: &str, payload: &str) -> Result<String, Error> {
    Ok(format!("NOTIFY {}, {}", quote_channel(channel)?, quote_literal(payload)?))
}

/// The first keyword of one SQL statement: the ASCII word at the start, after
/// any whitespace and comments (`--` to the end of the line and `/* ... */`,
/// which PostgreSQL nests). An identifier character (`0-9`, `_`, `$`) ends the
/// word, so `LISTEN2` is not the keyword `LISTEN`.
fn first_keyword(sql: &str) -> &str {
    let bytes = sql.as_bytes();
    let mut i = 0;
    loop {
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
            i += 1;
        }
        if i + 1 < bytes.len() && bytes[i] == b'-' && bytes[i + 1] == b'-' {
            // PostgreSQL ends a line comment at a carriage return too.
            while i < bytes.len() && !matches!(bytes[i], b'\n' | b'\r') {
                i += 1;
            }
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            let mut depth = 1usize;
            i += 2;
            while i < bytes.len() && depth > 0 {
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        break;
    }
    let start = i;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'$') {
        i += 1;
    }
    &sql[start..i]
}

/// Whether one statement is a raw `LISTEN` or `UNLISTEN`. `query` refuses
/// these: only `Connection::listen` and `Connection::unlisten` may change what
/// the session listens on, so the pool's record of a connection is never
/// wrong. The first keyword is read after any whitespace and comments.
pub fn is_listen_statement(sql: &str) -> bool {
    let word = first_keyword(sql);
    word.eq_ignore_ascii_case("listen") || word.eq_ignore_ascii_case("unlisten")
}

/// The notifications one connection holds, oldest first, at most `max`
/// items and `max_bytes` bytes of channel and payload text, counted the way
/// `exchange` counts the bytes of a result. A push past either bound is
/// `Error::TooLarge`: the server sent more than the connection can hold, and
/// rather than dropping one silently the connection is failed, as for any
/// other limit it keeps.
pub struct Queue {
    items: VecDeque<Notification>,
    max: usize,
    max_bytes: usize,
    bytes: usize,
}

impl Queue {
    pub fn new(max: usize, max_bytes: usize) -> Queue {
        Queue { items: VecDeque::new(), max, max_bytes, bytes: 0 }
    }

    /// Holds one notification, or refuses when the queue is full.
    pub fn push(&mut self, notification: Notification) -> Result<(), Error> {
        if self.items.len() >= self.max {
            return Err(Error::TooLarge("the notification queue"));
        }
        let size = notification.channel.len() + notification.payload.len();
        let bytes = self.bytes.checked_add(size).ok_or(Error::TooLarge("the bytes of the notification queue"))?;
        if bytes > self.max_bytes {
            return Err(Error::TooLarge("the bytes of the notification queue"));
        }
        self.bytes = bytes;
        self.items.push_back(notification);
        Ok(())
    }

    /// The oldest notification, if any.
    pub fn pop(&mut self) -> Option<Notification> {
        let notification = self.items.pop_front()?;
        self.bytes -= notification.channel.len() + notification.payload.len();
        Some(notification)
    }

    /// Drops what is queued.
    pub fn clear(&mut self) {
        self.items.clear();
        self.bytes = 0;
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}
