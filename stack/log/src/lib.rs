//! `log`: structured logs and request lines, for the Rattle back end.
//! See issue #283.
//!
//! Owns: `Logger`, which writes one JSON object per line (`logger`), its
//! `Field`s and the `Secret` wrapper (`field`), `Sink`, the place the lines
//! go (`sink`), `rfc3339`, the time stamp (`time`), and `Requests`, which
//! writes one line for each request a `server` handler answers (`requests`),
//! and
//! `Span`, the place of a request in a W3C trace (`trace`).
//! Never absorbs: the JSON encoder (the `json` crate writes every line), the
//! source of random ids (the caller gives one, `IdSource`), shipping lines
//! anywhere else (stderr, a file or a pipe is the caller's choice), and an
//! exporter (the `telemetry` crate sends the lines on).
//!
//! The properties it keeps, tested in `tests.rs`: `time` is RFC 3339 in UTC
//! with milliseconds, right on every day from year 0000 to 9999 (leap years
//! included), rounded down before 1970 and held at the first and last
//! instant the format can write; a line is `time`, `level`, `msg` and then
//! the fields, and `json::decode` reads it back to the same text; no text
//! from a request or a caller can end a line, start another or reach a
//! terminal as a command: the encoder escapes the controls below U+0020, and
//! `logger` also escapes DEL, the C1 controls (U+0080 to U+009F, among them
//! the one-byte CSI), U+2028 and U+2029 and the bidirectional marks, in
//! messages, keys and values alike; a key that is already in the line (a fixed
//! one or an earlier field) gets `_` added, so a field cannot forge or repeat
//! `level` or `msg`; a field whose name is listed as secret (any case) and a
//! `Secret` value are written as `[hidden]`, and nothing else is hidden
//! (see `field`); a level below the minimum writes nothing and never
//! computes its fields; a number that a JSON reader would round (more than
//! 2^53 - 1) is written as a string; a `Sink` takes whole lines from many
//! threads and never mixes them; a write that fails (disk full, closed pipe,
//! a writer that panics) never reaches the caller, counts the line in
//! `Sink::lost`, and the next line starts on a fresh line, so a cut line is
//! never joined to a good one; a handler wrapped by `Requests` gets a
//! `Ctx` whose logger adds the request id, the trace id and the span id to
//! every line, and the wrapper
//! writes `request` with method, route pattern (never the path), status and
//! duration, as `error` for 5xx, and a panic is logged as 500 and goes on;
//! `traceparent` is read and written as the W3C standard says (the list is in
//! `trace`), and a request that continues a trace has its trace id in every
//! line it writes.
//!
//! Like `ui`, these files are Rattle's Rust dialect (`.rs`), so rustc builds
//! them today; contracts come when a file is renamed to `.rt`.

pub mod field;
pub mod logger;
pub mod requests;
pub mod sink;
pub mod time;
pub mod trace;

pub use field::{field, Field, Secret, Val};
pub use logger::{Logger, DEFAULT_HIDDEN};
pub use requests::{Ctx, IdSource, Requests, Routed};
pub use sink::Sink;
pub use time::rfc3339;
pub use trace::{parse as parse_traceparent, Span, TraceParent};

/// How much a line matters. Ordered: `Debug` is the least.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Debug,
    Info,
    Warn,
    Error,
}

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Debug => "debug",
            Level::Info => "info",
            Level::Warn => "warn",
            Level::Error => "error",
        }
    }

    /// `debug`, `info`, `warn` or `error`, in any case: for a setting such as
    /// `LOG_LEVEL`.
    pub fn parse(text: &str) -> Option<Level> {
        [Level::Debug, Level::Info, Level::Warn, Level::Error].into_iter().find(|l| l.as_str().eq_ignore_ascii_case(text))
    }
}

#[cfg(test)]
mod tests;
