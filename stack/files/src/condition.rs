//! Validators and preconditions (RFC 9110 sections 8.8, 13).
//!
//! Owns: the `ETag` and `Last-Modified` of a file (`Validators`), the
//! entity-tag grammar (`tags`), and `evaluate` and `if_range_holds`, which say
//! whether a condition of the request holds.
//! Never absorbs: reading the file or the clock (`serve` gives the numbers),
//! or choosing the status line, which is `plan`.
//! The properties it keeps, tested in `tests.rs`:
//!
//! - The `ETag` is made from the length and the modification time in
//!   nanoseconds, never from the content: a content hash would mean reading
//!   the whole file before the first byte goes out. What can go wrong: a file
//!   that changes twice within one tick of the file system's clock (a
//!   millisecond on Linux, two seconds on FAT) with the same length keeps its
//!   tag. So a tag is marked weak (`W/`) while the file is younger than
//!   `SETTLE` seconds, which makes the comparisons that need a strong tag
//!   (`If-Match`, `If-Range`) fail then, the safe way: a resumed download
//!   restarts, and a write is not applied to the wrong version. `If-None-Match`
//!   compares weakly by the standard, so a cache can still hold stale bytes
//!   for a file edited twice in one tick, until its next change; that is the
//!   price of not reading the file.
//! - `Last-Modified` is never later than `now` (section 8.8.2.1), and a date
//!   used as a validator is strong only once the file has settled and its
//!   time has no nanosecond part: the date names a whole second (8.8.2.2).
//! - Entity tags are read by the grammar (a comma may be inside a tag),
//!   and `If-Match` compares strongly, `If-None-Match` weakly (8.8.3.2).
//! - The conditions are evaluated in the order of section 13.2.2:
//!   `If-Match`, else `If-Unmodified-Since` (412 when false); `If-None-Match`,
//!   else `If-Modified-Since` (304 when false for GET and HEAD, 412 for other
//!   methods; the date fields are ignored when they are not a single valid
//!   HTTP date, or for a method that is not GET or HEAD); then `If-Range`.
//!   An `If-Match` that is not `*` or a list of tags is false; an
//!   `If-None-Match` of that kind is true.
//! - `If-Range` holds only for a strong tag equal to ours, or a date equal to
//!   `Last-Modified` while that is strong (section 13.1.5).

use crate::date;

/// How many seconds a file must have rested for its validators to count as
/// strong. FAT stores times in two seconds, `Last-Modified` in one.
pub const SETTLE: i64 = 2;

/// What identifies the version of a file that is being sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Validators {
    /// The text between the quotes of the `ETag`.
    pub opaque: String,
    /// False while the file is so young that it may change within one tick.
    pub strong: bool,
    /// Whether `last_modified` is a strong validator too. A date has whole seconds, so it names
    /// every version in that second unless the file's time has no nanosecond part.
    pub date_strong: bool,
    /// Seconds since the epoch, between 1970 and `now`.
    pub last_modified: i64,
}

impl Validators {
    /// For a file of `len` bytes last changed at `secs` and `nanos`, seen at `now`.
    pub fn new(len: u64, secs: i64, nanos: u32, now: i64) -> Validators {
        let secs = secs.max(0);
        Validators {
            opaque: format!("{len:x}-{secs:x}-{nanos:x}"),
            strong: now - secs >= SETTLE,
            date_strong: now - secs >= SETTLE && nanos == 0,
            last_modified: secs.min(now.max(0)),
        }
    }

    /// The `ETag` field value.
    pub fn etag(&self) -> String {
        format!("{}\"{}\"", if self.strong { "" } else { "W/" }, self.opaque)
    }

    fn tag(&self) -> Tag<'_> {
        Tag { weak: !self.strong, opaque: &self.opaque }
    }
}

/// An entity tag read from a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tag<'a> {
    pub weak: bool,
    pub opaque: &'a str,
}

/// Strong comparison: neither is weak, and the tags are the same text.
pub fn strong_match(a: Tag, b: Tag) -> bool {
    !a.weak && !b.weak && a.opaque == b.opaque
}

/// Weak comparison: the tags are the same text, weak or not.
pub fn weak_match(a: Tag, b: Tag) -> bool {
    a.opaque == b.opaque
}

fn is_blank(c: char) -> bool {
    c == ' ' || c == '\t'
}

/// A list of entity tags, `1#entity-tag`: `W/"a", "b"`. None when something
/// in it is not one. Empty items are allowed, as in any list (section 5.6.1).
pub fn tags(value: &str) -> Option<Vec<Tag<'_>>> {
    let mut rest = value;
    let mut out = Vec::new();
    loop {
        rest = rest.trim_start_matches(|c| is_blank(c) || c == ',');
        if rest.is_empty() {
            return Some(out);
        }
        let (weak, after) = match rest.strip_prefix("W/") {
            Some(after) => (true, after),
            None => (false, rest),
        };
        let inside = after.strip_prefix('"')?;
        let end = inside.find('"')?;
        let opaque = inside.get(..end)?;
        // etagc: visible ASCII but the quote, or a byte of 0x80 and up.
        if !opaque.bytes().all(|b| b == 0x21 || (0x23..=0x7e).contains(&b) || b >= 0x80) {
            return None;
        }
        out.push(Tag { weak, opaque });
        rest = inside.get(end + 1..)?.trim_start_matches(is_blank);
        if !(rest.is_empty() || rest.starts_with(',')) {
            return None;
        }
    }
}

/// The conditional fields of a request. A field that came in several lines
/// is those lines joined with `, `, which a field that holds one value
/// then fails to read, as the standard wants (it is ignored).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Conditions {
    pub if_match: Option<String>,
    pub if_unmodified_since: Option<String>,
    pub if_none_match: Option<String>,
    pub if_modified_since: Option<String>,
    pub if_range: Option<String>,
}

/// What the preconditions leave of a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Go on: the response is 200, or 206 or 416 if `Range` and `If-Range` allow.
    Proceed,
    /// 304.
    NotModified,
    /// 412.
    PreconditionFailed,
}

/// Evaluates the preconditions in the order of RFC 9110 section 13.2.2, for a
/// request of `method` whose target has the validators `v`, at `now`.
pub fn evaluate(method: &str, c: &Conditions, v: &Validators, now: i64) -> Verdict {
    let get_or_head = method == "GET" || method == "HEAD";
    let modified_after = |field: &str| date::parse(field, now).map(|since| v.last_modified > since);
    // Step 1, or else step 2.
    if let Some(field) = &c.if_match {
        if !if_match_holds(field, v) {
            return Verdict::PreconditionFailed;
        }
    } else if let Some(field) = &c.if_unmodified_since {
        if modified_after(field) == Some(true) {
            return Verdict::PreconditionFailed;
        }
    }
    // Step 3, or else step 4.
    if let Some(field) = &c.if_none_match {
        if !if_none_match_holds(field, v) {
            return if get_or_head { Verdict::NotModified } else { Verdict::PreconditionFailed };
        }
    } else if get_or_head {
        if let Some(field) = &c.if_modified_since {
            if modified_after(field) == Some(false) {
                return Verdict::NotModified;
            }
        }
    }
    Verdict::Proceed
}

fn if_match_holds(field: &str, v: &Validators) -> bool {
    let field = field.trim_matches(is_blank);
    field == "*" || tags(field).is_some_and(|list| list.iter().any(|tag| strong_match(*tag, v.tag())))
}

fn if_none_match_holds(field: &str, v: &Validators) -> bool {
    let field = field.trim_matches(is_blank);
    field != "*" && tags(field).map_or(true, |list| !list.iter().any(|tag| weak_match(*tag, v.tag())))
}

/// Whether an `If-Range` field says that the file is still the one the client
/// has a part of (section 13.1.5).
pub fn if_range_holds(field: &str, v: &Validators, now: i64) -> bool {
    let field = field.trim_matches(is_blank);
    // An entity tag has a quote in its first three characters; a date does not.
    if field.chars().take(3).any(|c| c == '"') {
        return match tags(field).as_deref() {
            Some([tag]) => strong_match(*tag, v.tag()),
            _ => false,
        };
    }
    v.date_strong && date::parse(field, now) == Some(v.last_modified)
}
