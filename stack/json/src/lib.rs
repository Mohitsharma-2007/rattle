//! `json`: JSON values, read and written, for the Rattle back end.
//! See issue #69 (B3).
//!
//! Owns: `Value`, `decode`, `encode`, `wire` (a program's own types as
//! JSON: `Wire`, `record!`, `to_string`, `from_str`), `pointer` (JSON Pointer,
//! RFC 6901), `patch` (JSON Patch, RFC 6902) and `schema` (a subset of JSON
//! Schema draft 2020-12). Pure: no I/O.
//! The properties it keeps, tested in `tests.rs`: `decode(encode(v)) == v`
//! for every value with finite numbers; `decode` accepts exactly RFC 8259
//! JSON (no trailing commas, no leading zeros, no lone surrogates, nothing
//! after the value) and refuses nesting deeper than `MAX_DEPTH`, so a hostile
//! body cannot exhaust the stack; object keys keep their order, and a
//! repeated key is refused rather than silently picking one; reading and
//! looking up a key take one pass over the text and one lookup, not the
//! square of the key count.
//!
//! `pointer` and `patch` are tested in their own `tests.rs` files.
//! `patch::operations` reads a patch document into operations, and
//! `patch::apply` bounds the document it builds (`MAX_SIZE` nodes,
//! `MAX_BYTES` bytes of strings and keys, `MAX_DEPTH` deep, before and
//! after every operation, and before a value is copied) and names the
//! operation that failed.
//!
//! Like `ui`, these files are Rattle's Rust dialect (`.rs`), so rustc builds
//! them today; contracts come when a file is renamed to `.rt`.

mod decode;
mod encode;
pub mod patch;
pub mod pointer;
pub mod schema;
pub mod wire;

pub use decode::{decode, Refused, MAX_DEPTH};
pub use encode::{encode, quote};
pub use wire::{from_str, to_string, Mismatch, Unreadable, Wire};

use std::collections::hash_map::RandomState;
use std::collections::HashMap;
use std::fmt;
use std::ops::Deref;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Value>),
    /// Keys in the order they were written; no key twice.
    Object(Object),
}

/// The members of an object: in the order they were written, and an index
/// from a key to its place, so a lookup does not walk the members.
///
/// It is read as a slice of its members (`iter`, `len`, `object[key]`), and
/// changes go through `push`, `remove` and `pop`, which keep the index.
/// Equality and `Debug` are those of the members alone, so adding an index
/// changed nothing a caller sees.
pub struct Object {
    entries: Vec<(String, Value)>,
    index: HashMap<String, usize, RandomState>,
}

/// Objects with fewer members than this are searched in order: a map costs
/// more than it saves for the few keys of a header or a record.
const INDEX_FROM: usize = 16;

impl Object {
    /// An empty object.
    pub fn new() -> Object {
        Object::default()
    }

    /// The members, in order.
    pub fn as_slice(&self) -> &[(String, Value)] {
        &self.entries
    }

    /// The value under `key`, in time that does not grow with the size of
    /// a large object.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.position(key).map(|at| &self.entries[at].1)
    }

    /// The value under `key`, to change it.
    pub fn get_mut(&mut self, key: &str) -> Option<&mut Value> {
        let at = self.position(key)?;
        Some(&mut self.entries[at].1)
    }

    /// Where `key` is, if it is here.
    pub fn position(&self, key: &str) -> Option<usize> {
        if self.index.is_empty() {
            return self.entries.iter().position(|(k, _)| k == key);
        }
        self.index.get(key).copied()
    }

    pub fn contains_key(&self, key: &str) -> bool {
        self.position(key).is_some()
    }

    /// Adds a member at the end. A key that is already here keeps its first
    /// place, which is what a search from the front finds.
    pub fn push(&mut self, (key, value): (String, Value)) {
        if !self.index.is_empty() {
            self.index.entry(key.clone()).or_insert(self.entries.len());
        }
        self.entries.push((key, value));
        if self.index.is_empty() && self.entries.len() >= INDEX_FROM {
            self.reindex();
        }
    }

    /// Takes out the member at `at`.
    pub fn remove(&mut self, at: usize) -> (String, Value) {
        let removed = self.entries.remove(at);
        if !self.index.is_empty() {
            self.reindex();
        }
        removed
    }

    /// Takes out the last member.
    pub fn pop(&mut self) -> Option<(String, Value)> {
        let at = self.entries.len().checked_sub(1)?;
        Some(self.remove(at))
    }

    /// The value at `at`, to change it.
    pub fn value_mut(&mut self, at: usize) -> Option<&mut Value> {
        self.entries.get_mut(at).map(|(_, value)| value)
    }

    /// Keeps only the members that `keep` says yes to.
    pub fn retain(&mut self, mut keep: impl FnMut(&(String, Value)) -> bool) {
        self.entries.retain(|entry| keep(entry));
        if !self.index.is_empty() {
            self.reindex();
        }
    }

    /// Makes the index from the members as they are now.
    fn reindex(&mut self) {
        self.index.clear();
        if self.entries.len() < INDEX_FROM {
            return;
        }
        for (at, (key, _)) in self.entries.iter().enumerate() {
            self.index.entry(key.clone()).or_insert(at);
        }
    }

    /// An object from members and the index made while they were read. The
    /// decoder refuses a repeated key, so every key is there once.
    pub(crate) fn from_parts(entries: Vec<(String, Value)>, index: HashMap<String, usize, RandomState>) -> Object {
        if entries.len() < INDEX_FROM {
            return Object { entries, index: HashMap::with_hasher(RandomState::new()) };
        }
        Object { entries, index }
    }
}

impl Default for Object {
    fn default() -> Object {
        Object { entries: Vec::new(), index: HashMap::with_hasher(RandomState::new()) }
    }
}

impl Deref for Object {
    type Target = [(String, Value)];

    fn deref(&self) -> &Self::Target {
        &self.entries
    }
}

impl From<Vec<(String, Value)>> for Object {
    fn from(entries: Vec<(String, Value)>) -> Object {
        let mut object = Object { entries, index: HashMap::with_hasher(RandomState::new()) };
        object.reindex();
        object
    }
}

impl FromIterator<(String, Value)> for Object {
    fn from_iter<T: IntoIterator<Item = (String, Value)>>(items: T) -> Object {
        Object::from(items.into_iter().collect::<Vec<_>>())
    }
}

impl IntoIterator for Object {
    type Item = (String, Value);
    type IntoIter = std::vec::IntoIter<(String, Value)>;

    fn into_iter(self) -> Self::IntoIter {
        self.entries.into_iter()
    }
}

impl Extend<(String, Value)> for Object {
    fn extend<T: IntoIterator<Item = (String, Value)>>(&mut self, items: T) {
        for item in items {
            self.push(item);
        }
    }
}

impl<'a> IntoIterator for &'a Object {
    type Item = &'a (String, Value);
    type IntoIter = std::slice::Iter<'a, (String, Value)>;

    fn into_iter(self) -> Self::IntoIter {
        self.entries.iter()
    }
}

impl Clone for Object {
    fn clone(&self) -> Object {
        Object { entries: self.entries.clone(), index: self.index.clone() }
    }
}

impl PartialEq for Object {
    fn eq(&self, other: &Object) -> bool {
        self.entries == other.entries
    }
}

impl fmt::Debug for Object {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.entries.fmt(f)
    }
}

impl Value {
    /// The value under `key`, if this is an object that has it.
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Object(object) => object.get(key),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Number(n) => Some(*n),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
