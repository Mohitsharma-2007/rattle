//! The logger: a level, a sink and the fields every line carries.
//!
//! Owns: `Logger` and the text of a line.
//! Never absorbs: where the line goes, which is `sink`, and the JSON text of
//! it, which is the `json` crate's encoder.
//! A line is one JSON object: `time`, `level`, `msg`, the fields of the
//! logger (`with`) and then those of the call. `Logger` is cheap to clone and
//! has no global state: the caller makes one and hands it on.
//! `log` looks at the level first and calls the closure that makes the
//! fields only if the line will be written.
//!
//! Log injection (CWE-117): the encoder escapes what is below U+0020 and the
//! quote and backslash, so nothing can end the line or the string. A line is
//! also read by terminals and by tools that split text, so `harden` escapes
//! the rest of what such a reader treats as a command or a line end: DEL,
//! the C1 controls (U+0080 to U+009F, which hold NEL and the one-byte
//! CSI), U+2028, U+2029 and the marks that reverse the direction of text.
//! They stay in the data as `\uXXXX`, which JSON reads back as the same text.

use crate::field::{Field, Val};
use crate::sink::Sink;
use crate::time::rfc3339;
use crate::Level;
use json::Value;
use std::sync::Arc;
use std::time::SystemTime;

/// Field names whose value is never written (any case, the whole name). A
/// name like `x-session-token` is not on it: add such names with `hiding`.
pub const DEFAULT_HIDDEN: [&str; 9] =
    ["authorization", "cookie", "set-cookie", "password", "passwd", "secret", "token", "api_key", "apikey"];

#[derive(Clone)]
pub struct Logger {
    shared: Arc<Shared>,
    context: Vec<Field>,
}

#[derive(Clone)]
struct Shared {
    min: Level,
    sink: Sink,
    clock: fn() -> SystemTime,
    hidden: Vec<String>,
}

impl Logger {
    /// Writes lines of `min` and above to `sink`, hiding `DEFAULT_HIDDEN`.
    pub fn new(sink: Sink, min: Level) -> Logger {
        let hidden = DEFAULT_HIDDEN.iter().map(|name| name.to_string()).collect();
        Logger { shared: Arc::new(Shared { min, sink, clock: SystemTime::now, hidden }), context: Vec::new() }
    }

    /// Also hides these field names.
    pub fn hiding(mut self, names: &[&str]) -> Logger {
        Arc::make_mut(&mut self.shared).hidden.extend(names.iter().map(|name| name.to_string()));
        self
    }

    /// Reads the time from `clock` instead of the system's, for tests.
    pub fn with_clock(mut self, clock: fn() -> SystemTime) -> Logger {
        Arc::make_mut(&mut self.shared).clock = clock;
        self
    }

    /// A logger whose lines also carry `fields`, after those of this one.
    pub fn with(&self, fields: Vec<Field>) -> Logger {
        let mut next = self.clone();
        next.context.extend(fields);
        next
    }

    pub fn enabled(&self, level: Level) -> bool {
        level >= self.shared.min
    }

    /// Writes one line, if `level` is enabled. `fields` runs only then.
    pub fn log(&self, level: Level, message: &str, fields: impl FnOnce() -> Vec<Field>) {
        if !self.enabled(level) {
            return;
        }
        let extra = fields();
        let mut entries = Vec::new();
        put(&mut entries, "time", Value::String(rfc3339((self.shared.clock)())));
        put(&mut entries, "level", Value::String(level.as_str().to_string()));
        put(&mut entries, "msg", Value::String(message.to_string()));
        for field in self.context.iter().chain(extra.iter()) {
            let hidden = self.shared.hidden.iter().any(|name| name.eq_ignore_ascii_case(&field.key));
            let value = if hidden { Val::Hidden.to_json() } else { field.val.to_json() };
            put(&mut entries, &field.key, value);
        }
        self.shared.sink.write_line(&harden(&json::encode(&Value::Object(entries.into()))));
    }
}

/// Adds the entry. A key that is taken (a fixed one, or an earlier field)
/// gets `_` added until it is free, so a line never has a key twice and a
/// field cannot stand in for `level` or `msg`.
fn put(entries: &mut Vec<(String, Value)>, key: &str, value: Value) {
    let mut key = key.to_string();
    while entries.iter().any(|(taken, _)| *taken == key) {
        key.push('_');
    }
    entries.push((key, value));
}

/// Escapes, in encoded JSON, each character that a terminal or a line
/// splitter would act on. In JSON text such a character can only be inside a
/// string, where `\uXXXX` means the same.
fn harden(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        let bidi = matches!(c as u32, 0x061c | 0x200e | 0x200f | 0x202a..=0x202e | 0x2066..=0x2069);
        if c.is_control() || bidi || matches!(c, '\u{2028}' | '\u{2029}') {
            out.push_str(&format!("\\u{:04x}", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}
