//! The public suffix list: the ends of host names under which anybody can
//! register a name, such as `com`, `co.uk` or `github.io`. Two hosts that
//! have only such an end in common belong to different sites, so
//! `cookie::Jar` refuses a cookie for all of it.
//!
//! Owns: `PublicSuffixList`, which reads the list that
//! <https://publicsuffix.org/list/> publishes and finds the public suffix
//! of a host by the algorithm that is published beside it.
//! Never absorbs: the list itself (it is under the MPL 2.0 and changes every
//! few days, so the caller fetches it and gives its bytes), or what follows
//! from the answer, which is `cookie`'s.
//!
//! How a list is read. A rule is a line up to its first white space; white
//! space in front of it is skipped. A line that starts with `//` is a
//! comment. `*.ck` is a rule for each name one label longer than `ck`, not
//! for `ck` itself, and `!www.ck` takes `www.ck` out of it. Both sections of
//! the list count, the registries' and the private one (`github.io`), as
//! browsers have it for cookies; RFC 6265bis makes no difference between
//! them either. Names are compared in lower case and in their ASCII form:
//! the list writes `公司.cn`, a request goes to `xn--55qx5d.cn`. Beyond the
//! letter case nothing is mapped, so a rule has to be in the normal form
//! (NFC) that the published list uses.
//!
//! The properties it keeps, tested in `tests/public_suffix.rs`: each case of
//! the list's own published tests holds; a list with a line that cannot be
//! read is refused with the number of that line, since a rule that is passed
//! over in silence leaves a suffix open; so is one without the marks around
//! both sections (a download that was cut, or an error page saved in its
//! place), and one over `MAX_SIZE`; no bytes make it panic. A lookup asks
//! once for each label of the host and never walks the list.

use crate::punycode;
use std::collections::HashMap;
use std::fmt;

/// The largest list that is read, in bytes. The published one had 356 KB in
/// December 2026.
pub const MAX_SIZE: usize = 2 << 20;

/// The longest name, as it is written, and the longest label, in bytes: RFC
/// 1035 section 2.3.4 allows 255 for a name on the wire, which has a length
/// in front of each label and an empty one at the end.
const MAX_NAME: usize = 253;
const MAX_LABEL: usize = 63;

/// The comments around the two sections, in the order of the list. They tell
/// the whole list from one that was cut and from any other text: `error code:
/// 522` would otherwise be a list with the rule `error`.
const MARKS: [&str; 4] =
    ["===BEGIN ICANN DOMAINS===", "===END ICANN DOMAINS===", "===BEGIN PRIVATE DOMAINS===", "===END PRIVATE DOMAINS==="];

/// Why the bytes are not a public suffix list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListError {
    /// More than `MAX_SIZE` bytes.
    TooLarge,
    /// This line, counted from 1, is not a rule, and why.
    Line(usize, &'static str),
    /// The marks around its two sections (`===BEGIN ICANN DOMAINS===` to
    /// `===END PRIVATE DOMAINS===`) are not all there, in their order: it was
    /// cut, or is something else.
    NotWhole,
}

impl fmt::Display for ListError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ListError::TooLarge => write!(f, "a public suffix list of more than {MAX_SIZE} bytes"),
            ListError::Line(line, why) => write!(f, "line {line} of the public suffix list: {why}"),
            ListError::NotWhole => write!(f, "not a whole public suffix list: a mark around one of its two sections is missing"),
        }
    }
}

impl std::error::Error for ListError {}

/// A public suffix list, read. Give it to a jar with
/// `cookie::Jar::set_public_suffixes`; any number of jars can share one.
#[derive(Clone)]
pub struct PublicSuffixList {
    /// By name, in the form of `canonical`: `*.ck` is kept at `ck`, and
    /// `!www.ck` at `www.ck`.
    rules: HashMap<String, Rules>,
}

/// Not the rules: there are ten thousand, and a `Jar` is printed with its list.
impl fmt::Debug for PublicSuffixList {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PublicSuffixList({} names)", self.rules.len())
    }
}

/// The rules of the list for one name.
#[derive(Clone, Copy, Default)]
struct Rules {
    /// `co.uk`
    plain: bool,
    /// `*.ck`, at `ck`
    wildcard: bool,
    /// `!www.ck`, at `www.ck`
    exception: bool,
}

impl PublicSuffixList {
    /// Reads the bytes of the list, as <https://publicsuffix.org/list/>
    /// publishes it: with the four marks around its sections, which a list
    /// of your own needs too. No line is passed over: one whose rule cannot
    /// be read is an error. A rule ends at the first white space of its
    /// line, as the format has it, and what follows is not read.
    pub fn parse(list: &[u8]) -> Result<PublicSuffixList, ListError> {
        if list.len() > MAX_SIZE {
            return Err(ListError::TooLarge);
        }
        let mut rules: HashMap<String, Rules> = HashMap::new();
        let mut exceptions: Vec<(usize, String)> = Vec::new();
        let mut marks = 0;
        for (index, line) in list.split(|b| *b == b'\n').enumerate() {
            let wrong = |why| ListError::Line(index + 1, why);
            let line = std::str::from_utf8(line).map_err(|_| wrong("not UTF-8"))?.trim_start();
            if let Some(comment) = line.strip_prefix("//") {
                if MARKS.get(marks) == Some(&comment.trim()) {
                    marks += 1;
                }
                continue;
            }
            let rule = line.split(char::is_whitespace).next().unwrap_or("");
            if rule.is_empty() {
                continue;
            }
            if let Some(name) = rule.strip_prefix('!') {
                let name = canonical(name).map_err(wrong)?;
                exceptions.push((index + 1, name.clone()));
                rules.entry(name).or_default().exception = true;
            } else if let Some(name) = rule.strip_prefix("*.") {
                rules.entry(canonical(name).map_err(wrong)?).or_default().wildcard = true;
            } else {
                rules.entry(canonical(rule).map_err(wrong)?).or_default().plain = true;
            }
        }
        if marks < MARKS.len() {
            return Err(ListError::NotWhole);
        }
        // An exception opens a name, so one that has nothing to be an
        // exception to is a mistake, and not one to guess about.
        for (line, name) in exceptions {
            let parent = name.split_once('.').and_then(|(_, parent)| rules.get(parent));
            if !parent.is_some_and(|rules| rules.wildcard) {
                return Err(ListError::Line(line, "an exception (!) without its wildcard rule (*.)"));
            }
        }
        Ok(PublicSuffixList { rules })
    }

    /// The public suffix of `host`, which is an end of `host` or all of it.
    /// `None` when `host` is not a name whose suffix can be told: an empty
    /// label (so also a dot at either end), a name or a label longer than
    /// DNS allows, or a character that no name has. The caller knows an IP
    /// address when it has one: here it would be read as a name.
    ///
    /// The algorithm is the list's: an exception wins and gives its name
    /// without the first label; otherwise the rule with the most labels
    /// wins; where none matches it is the last label.
    pub(crate) fn public_suffix<'h>(&self, host: &'h str) -> Option<&'h str> {
        let name = canonical(host).ok()?;
        let mut longest = 1;
        let mut exception = None;
        // The ends of the name from the last label to all of it.
        let starts = name.rmatch_indices('.').map(|(dot, _)| dot + 1).chain([0]);
        for (shorter, start) in starts.enumerate() {
            let labels = shorter + 1;
            let Some(rules) = self.rules.get(&name[start..]) else { continue };
            if rules.plain {
                longest = labels;
            }
            if rules.wildcard && start > 0 {
                longest = labels + 1;
            }
            if rules.exception {
                exception = Some(labels - 1);
            }
        }
        let labels = exception.unwrap_or(longest);
        // `canonical` keeps the number of labels, so they can be counted in
        // `host` itself.
        Some(host.rmatch_indices('.').nth(labels - 1).map_or(host, |(dot, _)| &host[dot + 1..]))
    }
}

/// `name` as the algorithm compares names: in lower case, and each label
/// that is not ASCII as `xn--` and its Punycode. The error says why it is
/// not a name.
fn canonical(name: &str) -> Result<String, &'static str> {
    let mut out = String::new();
    for label in name.split('.') {
        if label.is_empty() {
            return Err("an empty label");
        }
        // Before anything that takes longer than one pass over the label:
        // its ASCII form is never shorter than this.
        if label.chars().count() > MAX_LABEL {
            return Err("a label longer than 63 bytes");
        }
        let label: String = label.chars().flat_map(char::to_lowercase).collect();
        // Beyond ASCII: letters and numbers of any script, and every
        // character from U+0300 to U+1FFF, where the marks are that go with
        // them (`std` has no test for marks; the ones in the list are all
        // below U+2000). A rule with anything else would match no host, and
        // nobody would see that it protects nothing: U+FFFD where a program
        // could not read a letter, the space of no width U+200B, or a
        // look-alike of `*`, `.` or `!`, which the format forbids (one of
        // them is a letter, U+01C3). This is damage that happens to a file,
        // not the table of IDNA, which is not here: a character that is not
        // shown and counts as a letter or lies below U+2000 (U+034F, U+3164)
        // and a full-width letter still pass, and such a rule matches no
        // host.
        let in_a_name = |c: char| match c {
            '-' | '_' => true,
            '\u{1c3}' => false,
            _ if c.is_ascii() => c.is_ascii_alphanumeric(),
            _ => c.is_alphanumeric() || ('\u{300}'..'\u{2000}').contains(&c),
        };
        if !label.chars().all(in_a_name) {
            return Err("a character that no name has, or a * that is not the whole first label");
        }
        let label = if label.is_ascii() { label } else { format!("xn--{}", punycode::encode(&label)) };
        if label.len() > MAX_LABEL {
            return Err("a label longer than 63 bytes");
        }
        if !out.is_empty() {
            out.push('.');
        }
        out.push_str(&label);
        if out.len() > MAX_NAME {
            return Err("a name longer than 253 bytes");
        }
    }
    Ok(out)
}
