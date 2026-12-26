//! JSON Patch (RFC 6902): a list of operations that change a `Value`.
//!
//! Owns: reading a patch document into operations, and applying a patch
//! atomically — if one operation fails, nothing changes.
//! Never absorbs: naming a value, which is `pointer.rs`.
//!
//! Six operations: `add`, `remove`, `replace`, `move`, `copy`, `test`.
//! The patch is applied to a copy, so a failure leaves the original alone.
//! `apply` also bounds what it builds: a document over `MAX_SIZE` nodes or
//! `MAX_BYTES` bytes of strings and keys, or deeper than `MAX_DEPTH`, is
//! refused, the input first and then whatever an operation puts into it, so
//! a hostile patch cannot fill memory or drive a recursive walk, encode or
//! drop past the stack. The check comes before the value is copied: a value
//! that would not fit is measured where it lies and never cloned. The size
//! is kept as it changes, so an operation costs what it moves and not the
//! whole document.

use crate::decode::MAX_DEPTH;
use crate::pointer;
use crate::Value;
use std::borrow::Cow;

/// The most nodes `apply` will build in one document.
///
/// Without a bound, `copy` can clone the whole document into its own child
/// on every operation until memory runs out. A node is a value of any kind;
/// the bytes of strings and keys are bounded apart, by `MAX_BYTES`, since
/// one node can hold a megabyte.
pub const MAX_SIZE: usize = 1_000_000;

/// The most bytes of strings and object keys `apply` will build in one
/// document, counted in UTF-8 bytes.
///
/// `MAX_SIZE` counts values and not what they hold, so a 1 MB string
/// copied 10,000 times is 10,000 nodes and still about 10 GB. The same
/// bound applies to a `value` member of a patch and to the input document.
pub const MAX_BYTES: usize = 16 * 1024 * 1024;

/// One operation of a JSON Patch.
#[derive(Clone, Debug, PartialEq)]
pub enum Operation {
    /// Add a value at `path`. For an array, inserts at the index (`-` appends).
    /// For an object, adds a new key or replaces an existing one.
    Add { path: String, value: Value },
    /// Remove the value at `path`. The path must exist.
    Remove { path: String },
    /// Replace the value at `path`. The path must exist.
    Replace { path: String, value: Value },
    /// Remove the value at `from` and add it at `path`.
    Move { from: String, path: String },
    /// Copy the value at `from` to `path`.
    Copy { from: String, path: String },
    /// Fail unless the value at `path` equals `value`.
    Test { path: String, value: Value },
}

/// Why a patch does not apply, and which operation failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PatchError {
    /// Index of the operation in the patch, counting from zero.
    pub at: usize,
    pub why: &'static str,
}

/// Turn a decoded JSON Patch document into operations.
///
/// `value` is the decoded patch: an array of operation objects. An unknown
/// `op`, a missing or duplicated `op`/`path`/`from`/`value`, a member of the
/// wrong type and a pointer that does not parse are refused; members an
/// operation does not use are ignored (RFC 6902 sections 3 and 4, A.11).
/// A `value` member too large or too deep is refused as well: the patch may
/// be built directly rather than read, and cloning the member would recurse
/// once per nesting level.
pub fn operations(value: &Value) -> Result<Vec<Operation>, PatchError> {
    let Value::Array(items) = value else {
        return Err(PatchError { at: 0, why: "patch document is not an array" });
    };
    let mut out = Vec::with_capacity(items.len());
    for (at, item) in items.iter().enumerate() {
        let op = operation(item).map_err(|why| PatchError { at, why })?;
        out.push(op);
    }
    Ok(out)
}

/// One operation object of a patch document.
fn operation(value: &Value) -> Result<Operation, &'static str> {
    let Value::Object(entries) = value else {
        return Err("operation is not an object");
    };
    let mut op = None;
    let mut path = None;
    let mut from = None;
    let mut val = None;
    for (key, member) in entries {
        match key.as_str() {
            "op" => member_once(&mut op, member, "duplicate op")?,
            "path" => member_once(&mut path, member, "duplicate path")?,
            "from" => member_once(&mut from, member, "duplicate from")?,
            "value" => member_once(&mut val, member, "duplicate value")?,
            // A member the operation does not use is ignored (A.11).
            _ => {}
        }
    }
    let op = op.ok_or("missing op")?;
    let op = op.as_str().ok_or("op is not a string")?;
    if !matches!(op, "add" | "remove" | "replace" | "move" | "copy" | "test") {
        return Err("unknown op");
    }
    let path = path.ok_or("missing path")?;
    let path = path.as_str().ok_or("path is not a string")?;
    pointer::parse(path).map_err(|e| e.0)?;
    match op {
        "add" => Ok(Operation::Add { path: path.into(), value: valued(val)? }),
        "remove" => Ok(Operation::Remove { path: path.into() }),
        "replace" => Ok(Operation::Replace { path: path.into(), value: valued(val)? }),
        "move" | "copy" => {
            let from = from.ok_or("missing from")?;
            let from = from.as_str().ok_or("from is not a string")?;
            pointer::parse(from).map_err(|e| e.0)?;
            if op == "move" {
                Ok(Operation::Move { from: from.into(), path: path.into() })
            } else {
                Ok(Operation::Copy { from: from.into(), path: path.into() })
            }
        }
        "test" => Ok(Operation::Test { path: path.into(), value: valued(val)? }),
        _ => unreachable!("unknown op checked above"),
    }
}

/// Put `member` in `slot`, refusing a second member of the same name.
fn member_once<'a>(
    slot: &mut Option<&'a Value>,
    member: &'a Value,
    why: &'static str,
) -> Result<(), &'static str> {
    if slot.is_some() {
        return Err(why);
    }
    *slot = Some(member);
    Ok(())
}

/// The member, or why it is missing.
fn required<'a>(member: Option<&'a Value>, why: &'static str) -> Result<&'a Value, &'static str> {
    member.ok_or(why)
}

/// The `value` member of an operation that uses one: present, within the
/// bounds `apply` keeps, and cloned.
///
/// The bound is needed here and not only in `apply_one`: `operations` takes
/// directly-built values (A.13 and the duplicate-member tests), and
/// `Value::clone` recurses once per nesting level, so an unbounded member
/// would run the clone past the stack instead of returning an error.
fn valued(val: Option<&Value>) -> Result<Value, &'static str> {
    let value = required(val, "missing value")?;
    bounded_value(value)?;
    Ok(value.clone())
}

/// Apply `patch` to `document`, returning the new document.
///
/// If any operation fails, the document is unchanged, and the error names
/// the operation that failed. A document over `MAX_SIZE` nodes or deeper
/// than `MAX_DEPTH` is refused, both the input and the result after every
/// operation: a recursive walk, encode or drop of a deeper value could
/// overflow the stack.
pub fn apply(document: &Value, patch: &[Operation]) -> Result<Value, PatchError> {
    let (size, bytes, depth) = measure(document);
    if size > MAX_SIZE || bytes > MAX_BYTES {
        return Err(PatchError { at: 0, why: "document is too large" });
    }
    if depth > MAX_DEPTH {
        return Err(PatchError { at: 0, why: "document is too deep" });
    }
    let mut doc = Document { root: document.clone(), size, bytes };
    for (at, op) in patch.iter().enumerate() {
        apply_one(&mut doc, op).map_err(|why| PatchError { at, why })?;
    }
    Ok(doc.root)
}

/// The document being patched, with its number of nodes and the bytes of
/// its strings and keys.
struct Document {
    root: Value,
    size: usize,
    bytes: usize,
}

/// The total nodes, the bytes of strings and keys, and the deepest
/// container nesting of `value`.
///
/// Walked with an explicit stack, so a value of any depth is measured
/// without using the call stack. The depth counts the arrays and objects
/// on the deepest path, the root container included, so it matches
/// `decode` exactly: `MAX_DEPTH` nested arrays or objects is the most
/// `decode` reads, an empty innermost included.
fn measure(value: &Value) -> (usize, usize, usize) {
    let mut size = 0;
    let mut bytes = 0usize;
    let mut depth = 0;
    // `d` is how many containers enclose `current`; the root is enclosed
    // by none. A container at `d` is the (d + 1)-th nested one and raises
    // the depth to d + 1; its children are enclosed by one more
    // container. A scalar encloses nothing, and the containers enclosing
    // it already count one level more, so scalars never raise the depth.
    let mut stack = vec![(value, 0usize)];
    while let Some((current, d)) = stack.pop() {
        size += 1;
        match current {
            Value::String(text) => bytes = bytes.saturating_add(text.len()),
            Value::Array(items) => {
                depth = depth.max(d + 1);
                for item in items {
                    stack.push((item, d + 1));
                }
            }
            Value::Object(entries) => {
                depth = depth.max(d + 1);
                for (key, item) in entries {
                    bytes = bytes.saturating_add(key.len());
                    stack.push((item, d + 1));
                }
            }
            _ => {}
        }
    }
    (size, bytes, depth)
}

/// Refuse a patch value too large or too deep to clone or compare: the
/// result could never come back within the bounds `apply` keeps.
fn bounded_value(value: &Value) -> Result<(), &'static str> {
    let (size, bytes, depth) = measure(value);
    if size > MAX_SIZE || bytes > MAX_BYTES {
        return Err("value is too large");
    }
    if depth > MAX_DEPTH {
        return Err("value is too deep");
    }
    Ok(())
}

fn apply_one(doc: &mut Document, op: &Operation) -> Result<(), &'static str> {
    match op {
        Operation::Add { path, value } => {
            bounded_value(value)?;
            add(doc, path, Cow::Borrowed(value))
        }
        Operation::Remove { path } => remove(doc, path).map(drop),
        Operation::Replace { path, value } => {
            bounded_value(value)?;
            replace(doc, path, Cow::Borrowed(value))
        }
        Operation::Move { from, path } => {
            if is_child(from, path) {
                return Err("cannot move into a child of the from location");
            }
            let value = remove(doc, from)?;
            add(doc, path, Cow::Owned(value))
        }
        Operation::Copy { from, path } => {
            // Measure the source where it lies and refuse before cloning it:
            // a copy that does not fit must not first build the copy.
            let source = pointer::resolve(&doc.root, from).map_err(|e| e.0)?;
            let (old, key_bytes) = slot(&doc.root, path);
            let (nodes, bytes, depth) = measure(source);
            grown((doc.size, doc.bytes), path, (nodes, bytes + key_bytes, depth), old)?;
            let value = source.clone();
            add(doc, path, Cow::Owned(value))
        }
        Operation::Test { path, value } => {
            bounded_value(value)?;
            let actual = pointer::resolve(&doc.root, path).map_err(|e| e.0)?;
            if !json_eq(actual, value) {
                return Err("test operation failed");
            }
            Ok(())
        }
    }
}

/// True when `child` is `parent` plus at least one more token.
fn is_child(parent: &str, child: &str) -> bool {
    child.len() > parent.len()
        && child.starts_with(parent)
        && child.as_bytes()[parent.len()] == b'/'
}

/// Split `path` into the pointer to its parent and its last token (unescaped).
fn split_path(path: &str) -> Result<(String, String), &'static str> {
    if path.is_empty() {
        return Err("path must not be empty");
    }
    let Some(slash) = path.rfind('/') else {
        return Err("path must start with /");
    };
    let parent = &path[..slash];
    let last = pointer::unescape(&path[slash + 1..]).map_err(|e| e.0)?;
    Ok((parent.to_string(), last))
}

/// What adding at `path` would replace, and the bytes of the key it would
/// add: the root (no key), the member of an object with that key (the key
/// stays), or nothing: a new key of an object adds its own bytes, and an
/// array insert or a path that does not resolve adds none (the add itself
/// reports a bad path).
fn slot<'a>(root: &'a Value, path: &str) -> (Option<&'a Value>, usize) {
    if path.is_empty() {
        return (Some(root), 0);
    }
    let Ok((parent_path, last)) = split_path(path) else {
        return (None, 0);
    };
    match pointer::resolve(root, &parent_path) {
        Ok(Value::Object(entries)) => match entries.get(&last) {
            Some(old) => (Some(old), 0),
            None => (None, last.len()),
        },
        _ => (None, 0),
    }
}

/// The size and bytes of the document once a value of weight `added` (as
/// `measure` gives it) takes the place of `old`, if they and the depth stay
/// within bounds. `path` is where the value goes: each of its tokens is one
/// array or object around it. Takes the measure and not the value, so the
/// caller can ask before it copies anything.
fn grown(
    have: (usize, usize),
    path: &str,
    added: (usize, usize, usize),
    old: Option<&Value>,
) -> Result<(usize, usize), &'static str> {
    let (nodes, bytes, depth) = added;
    let (removed_nodes, removed_bytes, _) = old.map_or((0, 0, 0), measure);
    let size = have.0 - removed_nodes + nodes;
    let total = have.1 - removed_bytes + bytes;
    if size > MAX_SIZE || total > MAX_BYTES {
        return Err("document is too large");
    }
    if path.matches('/').count() + depth > MAX_DEPTH {
        return Err("document is too deep");
    }
    Ok((size, total))
}

fn add(doc: &mut Document, path: &str, value: Cow<'_, Value>) -> Result<(), &'static str> {
    // The check comes first, on the value where it lies: `into_owned` copies
    // a borrowed value, and only after the document has room for it.
    let have = (doc.size, doc.bytes);
    let weight = measure(&value);
    if path.is_empty() {
        (doc.size, doc.bytes) = grown(have, path, weight, Some(&doc.root))?;
        doc.root = value.into_owned();
        return Ok(());
    }
    let (parent_path, last) = split_path(path)?;
    let parent = pointer::resolve_mut(&mut doc.root, &parent_path).map_err(|e| e.0)?;
    match parent {
        Value::Object(entries) => {
            if let Some(old) = entries.get_mut(&last) {
                (doc.size, doc.bytes) = grown(have, path, weight, Some(old))?;
                *old = value.into_owned();
            } else {
                let key_added = (weight.0, weight.1 + last.len(), weight.2);
                (doc.size, doc.bytes) = grown(have, path, key_added, None)?;
                entries.push((last, value.into_owned()));
            }
            Ok(())
        }
        Value::Array(items) => {
            let index = if last == "-" { items.len() } else { pointer::index(&last).map_err(|e| e.0)? };
            if index > items.len() {
                return Err("array index out of bounds");
            }
            (doc.size, doc.bytes) = grown(have, path, weight, None)?;
            items.insert(index, value.into_owned());
            Ok(())
        }
        _ => Err("cannot add a child to a scalar"),
    }
}

/// Takes the value at `path` out of the document and returns it.
fn remove(doc: &mut Document, path: &str) -> Result<Value, &'static str> {
    if path.is_empty() {
        return Err("cannot remove the whole document");
    }
    let (parent_path, last) = split_path(path)?;
    let parent = pointer::resolve_mut(&mut doc.root, &parent_path).map_err(|e| e.0)?;
    let mut key_bytes = 0;
    let value = match parent {
        Value::Object(entries) => {
            let Some(at) = entries.position(&last) else {
                return Err("no such key to remove");
            };
            let (key, value) = entries.remove(at);
            key_bytes = key.len();
            value
        }
        Value::Array(items) => {
            if last == "-" {
                return Err("'-' does not name an array element");
            }
            let index = pointer::index(&last).map_err(|e| e.0)?;
            if index >= items.len() {
                return Err("array index out of bounds");
            }
            items.remove(index)
        }
        _ => return Err("cannot remove a child of a scalar"),
    };
    let (nodes, bytes, _) = measure(&value);
    doc.size -= nodes;
    doc.bytes -= bytes + key_bytes;
    Ok(value)
}

fn replace(doc: &mut Document, path: &str, value: Cow<'_, Value>) -> Result<(), &'static str> {
    let have = (doc.size, doc.bytes);
    let weight = measure(&value);
    if path.is_empty() {
        (doc.size, doc.bytes) = grown(have, path, weight, Some(&doc.root))?;
        doc.root = value.into_owned();
        return Ok(());
    }
    // The target must exist, so `-` and a missing key fail here.
    pointer::resolve(&doc.root, path).map_err(|e| e.0)?;
    let target = pointer::resolve_mut(&mut doc.root, path).map_err(|e| e.0)?;
    (doc.size, doc.bytes) = grown(have, path, weight, Some(target))?;
    *target = value.into_owned();
    Ok(())
}

/// RFC 6902 equality: objects compare without regard to key order.
fn json_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Number(x), Value::Number(y)) => x == y,
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(a, b)| json_eq(a, b))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|v2| json_eq(v, v2)))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests;
