//! Where a link of a rich text leads.
//!
//! Owns: the one check of an address, typed or pasted. A [`Link`] exists
//! only for an address that passed it, so what shows a link checks nothing
//! again. It refuses and never repairs: an address that has to be cleaned
//! first is not the one its author sees.

use std::sync::Arc;

/// The longest address of a link, in bytes.
pub const MAX_ADDRESS: usize = 2_048;

/// A checked address: `http`, `https` or `mailto`, and nothing else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link(Arc<str>);

impl Link {
    /// The link to `address`, without the spaces around it. `None` for any
    /// other scheme, an address without one, one longer than
    /// [`MAX_ADDRESS`], one with a space, a backslash or a character that
    /// doesn't show, and a web address that names no host or a user
    /// (`https://bank.example@other.example` leads to the second).
    pub fn new(address: &str) -> Option<Link> {
        let address = address.trim_matches(|c: char| c <= ' ');
        if address.len() > MAX_ADDRESS || address.chars().any(misleads) {
            return None;
        }
        let (scheme, rest) = address.split_once(':')?;
        let leads = if scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https") {
            let host = rest.strip_prefix("//")?.split(['/', '?', '#']).next().unwrap_or("");
            !host.is_empty() && !host.starts_with(':') && !host.contains('@')
        } else {
            scheme.eq_ignore_ascii_case("mailto") && !rest.is_empty()
        };
        leads.then(|| Link(Arc::from(address)))
    }

    pub fn address(&self) -> &str {
        &self.0
    }
}

/// Whether `c` in an address could make it lead elsewhere than it seems to:
/// a browser drops line breaks and tabs and reads `\` as `/`, and a reader
/// doesn't see characters that are blank, or that only turn the direction.
/// Those that choose the look of an emoji are in real addresses and stay.
fn misleads(c: char) -> bool {
    c == '\\'
        || c.is_whitespace()
        || c.is_control()
        || matches!(c, '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}')
        || matches!(c, '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}')
        || matches!(c, '\u{34f}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{2800}')
        || matches!(c, '\u{115f}' | '\u{1160}' | '\u{3164}' | '\u{ffa0}' | '\u{e0000}'..='\u{e007f}')
}
