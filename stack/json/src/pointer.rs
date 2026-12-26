//! JSON Pointer (RFC 6901): a string that names one value inside a `Value`.
//!
//! Owns: parsing a pointer and walking to the value it names.
//! Never absorbs: changing the document, which is `patch.rs`.
//!
//! A pointer is `/`-separated reference tokens; `~0` is `~` and `~1` is `/`.
//! The empty pointer names the whole document. An array token is a decimal
//! index without leading zeros, or `-` for one past the end (only meaningful
//! to `add` in a patch).

use crate::Value;

/// Why a pointer does not name a value in the document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PointerError(pub &'static str);

/// The value at `pointer` in `document`, or why there is none.
pub fn resolve<'a>(document: &'a Value, pointer: &str) -> Result<&'a Value, PointerError> {
    let tokens = parse(pointer)?;
    let mut current = document;
    for token in &tokens {
        current = match current {
            Value::Object(object) => object.get(token),
            Value::Array(items) => {
                if token == "-" {
                    return Err(PointerError("'-' does not name an array element"));
                }
                let index = index(token)?;
                items.get(index)
            }
            _ => None,
        }
        .ok_or(PointerError("no value at this token"))?;
    }
    Ok(current)
}

/// The value at `pointer` in `document`, mutable, or why there is none.
///
/// The walk is a loop, not a recursion: a pointer can name a value hundreds
/// of thousands of levels deep, and each level must not cost a stack frame.
pub fn resolve_mut<'a>(document: &'a mut Value, pointer: &str) -> Result<&'a mut Value, PointerError> {
    let tokens = parse(pointer)?;
    let mut current = document;
    for token in &tokens {
        current = match current {
            Value::Object(object) => {
                let Some(value) = object.get_mut(token) else {
                    return Err(PointerError("no value at this token"));
                };
                value
            }
            Value::Array(items) => {
                if token == "-" {
                    return Err(PointerError("'-' does not name an array element"));
                }
                let index = index(token)?;
                match items.get_mut(index) {
                    Some(item) => item,
                    None => return Err(PointerError("no value at this token")),
                }
            }
            _ => return Err(PointerError("no value at this token")),
        };
    }
    Ok(current)
}

/// Split a pointer into its reference tokens, unescaped.
/// The empty pointer gives no tokens.
pub fn parse(pointer: &str) -> Result<Vec<String>, PointerError> {
    if pointer.is_empty() {
        return Ok(Vec::new());
    }
    if !pointer.starts_with('/') {
        return Err(PointerError("a pointer starts with /"));
    }
    pointer[1..].split('/').map(unescape).collect()
}

/// Unescape one reference token: `~0` is `~`, `~1` is `/`.
pub fn unescape(token: &str) -> Result<String, PointerError> {
    if !token.contains('~') {
        return Ok(token.to_string());
    }
    let mut out = String::with_capacity(token.len());
    let mut chars = token.chars();
    while let Some(c) = chars.next() {
        if c == '~' {
            match chars.next() {
                Some('0') => out.push('~'),
                Some('1') => out.push('/'),
                _ => return Err(PointerError("bad ~ escape in pointer")),
            }
        } else {
            out.push(c);
        }
    }
    Ok(out)
}

/// Parse an array index: decimal, no leading zeros (except "0" itself).
pub fn index(token: &str) -> Result<usize, PointerError> {
    if token.is_empty() {
        return Err(PointerError("empty array index"));
    }
    if token.len() > 1 && token.starts_with('0') {
        return Err(PointerError("leading zero in array index"));
    }
    if !token.bytes().all(|b| b.is_ascii_digit()) {
        return Err(PointerError("array index is not a number"));
    }
    token.parse().map_err(|_| PointerError("array index too large"))
}

#[cfg(test)]
mod tests;
