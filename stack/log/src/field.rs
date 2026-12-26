//! What a line carries besides the message: typed fields.
//!
//! Owns: `Field`, `Val` and `Secret`.
//! Never absorbs: writing them, which is `logger`.
//! A value is text, a number, a boolean or `[hidden]`: no list and no object,
//! so no secret can hide inside one. `Secret` is the simplest honest way to
//! keep a value out of the logs: it holds the value but gives nobody a way to
//! read it through `Debug`, `Display` or a field, which write `[hidden]`.
//! What it does not do: find secrets (a password copied into a plain string
//! before it was wrapped is written), or reach into text (a message or a
//! plain field that contains one). The other half is the logger's list of
//! secret field names (`DEFAULT_HIDDEN`), which hides whatever value is put
//! under such a name.

use json::wire::EXACT;
use json::Value;
use std::fmt;

/// What is written where a value is hidden.
pub const HIDDEN: &str = "[hidden]";

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Str(String),
    Int(i64),
    Uint(u64),
    /// Not finite is written as `null`, as `json` does.
    Float(f64),
    Bool(bool),
    Hidden,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub key: String,
    pub val: Val,
}

pub fn field(key: &str, val: impl Into<Val>) -> Field {
    Field { key: key.to_string(), val: val.into() }
}

impl Val {
    pub(crate) fn to_json(&self) -> Value {
        // Beyond EXACT a number is written as text, so no reader rounds it.
        match self {
            Val::Str(s) => Value::String(s.clone()),
            Val::Int(n) if n.unsigned_abs() <= EXACT => Value::Number(*n as f64),
            Val::Int(n) => Value::String(n.to_string()),
            Val::Uint(n) if *n <= EXACT => Value::Number(*n as f64),
            Val::Uint(n) => Value::String(n.to_string()),
            Val::Float(n) => Value::Number(*n),
            Val::Bool(b) => Value::Bool(*b),
            Val::Hidden => Value::String(HIDDEN.to_string()),
        }
    }
}

impl From<&str> for Val {
    fn from(s: &str) -> Val {
        Val::Str(s.to_string())
    }
}

impl From<String> for Val {
    fn from(s: String) -> Val {
        Val::Str(s)
    }
}

impl From<bool> for Val {
    fn from(b: bool) -> Val {
        Val::Bool(b)
    }
}

impl From<f64> for Val {
    fn from(n: f64) -> Val {
        Val::Float(n)
    }
}

impl From<i32> for Val {
    fn from(n: i32) -> Val {
        Val::Int(n.into())
    }
}

impl From<i64> for Val {
    fn from(n: i64) -> Val {
        Val::Int(n)
    }
}

impl From<u32> for Val {
    fn from(n: u32) -> Val {
        Val::Uint(n.into())
    }
}

impl From<u64> for Val {
    fn from(n: u64) -> Val {
        Val::Uint(n)
    }
}

impl From<usize> for Val {
    fn from(n: usize) -> Val {
        Val::Uint(n as u64)
    }
}

/// A value that is never written. `field("k", Secret(x))` writes `[hidden]`.
#[derive(Clone, Copy)]
pub struct Secret<T>(pub T);

impl<T> From<Secret<T>> for Val {
    fn from(_: Secret<T>) -> Val {
        Val::Hidden
    }
}

impl<T> fmt::Debug for Secret<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Secret({HIDDEN})")
    }
}

impl<T> fmt::Display for Secret<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(HIDDEN)
    }
}
