// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! What the routes and the app's side say to each other: errors and versions as
//! JSON, the digest of a body, and the list of versions a device has seen.

use crate::{Error, Id, Info};
use crypto::sha256;
use http::sfv::{self, BareItem, Item, Member};
use json::Value;

/// The versions that the device had seen, separated by commas; empty when it had
/// seen none. A page of another site can't send it without asking first, so it
/// also keeps such a page from saving with the person's cookie.
pub const SEEN: &str = "Save-Seen";
/// The digest of the body (RFC 9530): a body that is not whole is refused.
pub const DIGEST: &str = "Content-Digest";

pub fn digest(bytes: &[u8]) -> Result<String, Error> {
    let item = Item { value: BareItem::Bytes(sha256(bytes).to_vec()), parameters: Vec::new() };
    sfv::serialize_dictionary(&[("sha-256".to_string(), Member::Item(item))]).map_err(|_| Error::Refused("a digest that can't be written".into()))
}

/// Whether `field` holds the SHA-256 of `bytes`. Another algorithm alone does not count.
pub fn digest_fits(field: &str, bytes: &[u8]) -> bool {
    let Ok(digests) = sfv::parse_dictionary(field) else { return false };
    match sfv::get(&digests, "sha-256") {
        Some(Member::Item(Item { value: BareItem::Bytes(digest), .. })) => digest.as_slice() == sha256(bytes),
        _ => false,
    }
}

pub fn write_seen(seen: &[Id]) -> String {
    seen.iter().map(Id::as_str).collect::<Vec<_>>().join(", ")
}

pub fn read_seen(field: &str) -> Option<Vec<Id>> {
    if field.trim().is_empty() {
        return Some(Vec::new());
    }
    field.split(',').map(|id| Id::parse(id.trim())).collect()
}

fn text(value: &str) -> Value {
    Value::String(value.to_string())
}

fn object(entries: Vec<(&str, Value)>) -> Value {
    Value::Object(entries.into_iter().map(|(key, value)| (key.to_string(), value)).collect())
}

/// A whole number that a JSON number holds exactly.
pub fn whole(value: Option<&Value>) -> Option<u64> {
    let number = value?.as_f64()?;
    ((0.0..=9_007_199_254_740_991.0).contains(&number) && number.fract() == 0.0).then_some(number as u64)
}

pub fn array(value: Option<&Value>) -> Option<&[Value]> {
    match value? {
        Value::Array(items) => Some(items),
        _ => None,
    }
}

pub fn info(info: &Info) -> Vec<(&'static str, Value)> {
    vec![("id", text(info.id.as_str())), ("size", Value::Number(info.size as f64)), ("saved", Value::Number(info.saved as f64))]
}

pub fn read_info(value: &Value) -> Option<Info> {
    Some(Info { id: Id::parse(value.get("id")?.as_str()?)?, size: whole(value.get("size"))?, saved: whole(value.get("saved"))? })
}

pub fn versions(versions: &[Info]) -> Value {
    Value::Array(versions.iter().map(|version| object(info(version))).collect())
}

pub fn read_versions(value: &Value) -> Option<Vec<Info>> {
    array(value.get("versions"))?.iter().map(read_info).collect()
}

/// The status and the body for `error`. What failed on the server's side is not
/// told to the client: it may name a path.
pub fn write_error(error: &Error) -> (u16, String) {
    let (status, code, max) = match error {
        Error::NotSignedIn => (401, "not-signed-in", None),
        Error::BadName => (400, "bad-name", None),
        Error::TooLarge { max } => (413, "too-large", Some(*max)),
        Error::TooManySlots { max } => (409, "too-many-slots", Some(*max)),
        Error::TooManyVersions => (409, "too-many-versions", None),
        Error::Damaged => (500, "damaged", None),
        Error::Unavailable(_) => (503, "unavailable", None),
        Error::Refused(why) => return (400, json::encode(&object(vec![("error", text("refused")), ("why", text(why))]))),
    };
    let mut entries = vec![("error", text(code))];
    if let Some(max) = max {
        entries.push(("max", Value::Number(max as f64)));
    }
    (status, json::encode(&object(entries)))
}

/// The error in an answer that is not a 200, from our routes or from something in front of them.
pub fn read_error(status: u16, body: &[u8]) -> Error {
    let value = std::str::from_utf8(body).ok().and_then(|body| json::decode(body).ok()).unwrap_or(Value::Null);
    let max = whole(value.get("max"));
    match (value.get("error").and_then(Value::as_str), max) {
        (Some("not-signed-in"), _) => Error::NotSignedIn,
        (Some("bad-name"), _) => Error::BadName,
        (Some("too-large"), Some(max)) => Error::TooLarge { max },
        (Some("too-many-slots"), Some(max)) => Error::TooManySlots { max },
        (Some("too-many-versions"), _) => Error::TooManyVersions,
        (Some("damaged"), _) => Error::Damaged,
        (Some("refused"), _) if status < 500 && status != 429 => Error::Refused(
            value.get("why").and_then(Value::as_str).map(str::to_string)
                .unwrap_or_else(|| format!("status {status}")),
        ),
        _ if status >= 500 || status == 429 => Error::Unavailable(format!("status {status}")),
        _ => Error::Refused(format!("status {status}")),
    }
}

pub fn body(entries: Vec<(&str, Value)>) -> String {
    json::encode(&object(entries))
}
