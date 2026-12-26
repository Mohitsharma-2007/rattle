//! Messages selected by locale, with a fallback locale.
//!
//! `Catalog` owns messages keyed by locale and message key. Lookup tries the
//! requested locale, then its language, then the catalog's fallback locale and
//! that locale's language. Locale names are ASCII case-insensitive and `-` and
//! `_` are equivalent; message keys are case-sensitive.
//!
//! This is a small pure helper, not a complete internationalization system:
//! `plural` chooses the plural form that goes with a number, and `choose` the
//! locale for a user's list of languages. `translate`
//! reports a missing message; `text` uses the message key as the last resort
//! so a view can always display something; `format` looks up a message as
//! `text` does and fills `{name}` placeholders in a single pass, and
//! `format_plural` does that with the plural form. Write `{{` and `}}` for
//! literal `{` and `}`.

mod choose;
mod direction;
pub mod plural;

pub use direction::TextDirection;

use std::collections::BTreeMap;

type Messages = BTreeMap<String, BTreeMap<String, String>>;

/// A collection of translated messages and the locale to fall back to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Catalog {
    fallback: String,
    messages: Messages,
}

impl Catalog {
    /// Start a catalog whose fallback locale is `fallback_locale`.
    pub fn new(fallback_locale: &str) -> Catalog {
        Catalog {
            fallback: normalize_locale(fallback_locale),
            messages: BTreeMap::new(),
        }
    }

    /// Add a message and return the catalog, for chaining.
    pub fn with(mut self, locale: &str, key: &str, message: &str) -> Catalog {
        let _ = self.insert(locale, key, message);
        self
    }

    /// Add or replace a message. Returns the previous message for this locale
    /// and key, if there was one.
    pub fn insert(&mut self, locale: &str, key: &str, message: &str) -> Option<String> {
        self.messages
            .entry(normalize_locale(locale))
            .or_default()
            .insert(key.to_string(), message.to_string())
    }

    /// Find `key` for `locale`, following the locale fallback chain.
    ///
    /// The order is the requested locale, its language, the fallback locale,
    /// then the fallback locale's language. `None` means that no locale in
    /// that chain has the key; an empty translated message is still a message.
    pub fn translate(&self, locale: &str, key: &str) -> Option<&str> {
        let requested = normalize_locale(locale);
        let candidates = [
            Some(requested.as_str()),
            language(&requested),
            Some(self.fallback.as_str()),
            language(&self.fallback),
        ];
        for candidate in candidates {
            let Some(candidate) = candidate else { continue };
            if let Some(message) = lookup(&self.messages, candidate, key) {
                return Some(message);
            }
        }
        None
    }

    /// Find `key`, or return `key` itself when no locale has a translation.
    /// Use `translate` instead when a missing message must be reported.
    pub fn text<'a>(&'a self, locale: &str, key: &'a str) -> &'a str {
        self.translate(locale, key).unwrap_or(key)
    }

    /// Look up `key` as [`Self::text`] does and replace `{name}` placeholders
    /// from `values`.
    ///
    /// Placeholders without a match in `values` stay as written, inserted
    /// values are never scanned for further placeholders, and `{{` / `}}`
    /// produce literal `{` and `}`. The result is plain text; the renderer
    /// escapes it.
    pub fn format(&self, locale: &str, key: &str, values: &[(&str, &str)]) -> String {
        interpolate(self.text(locale, key), values)
    }
}

fn interpolate(template: &str, values: &[(&str, &str)]) -> String {
    let bytes = template.as_bytes();
    let mut out = String::with_capacity(template.len());
    let mut pos = 0;
    let mut text_start = 0;

    while pos < bytes.len() {
        match bytes[pos] {
            b'{' => {
                out.push_str(&template[text_start..pos]);
                if bytes.get(pos + 1) == Some(&b'{') {
                    out.push('{');
                    pos += 2;
                    text_start = pos;
                    continue;
                }
                if let Some((close, name)) = find_placeholder(template, pos + 1) {
                    if let Some(&(_, value)) = values.iter().find(|&&(k, _)| k == name) {
                        out.push_str(value);
                    } else {
                        out.push_str(&template[pos..=close]);
                    }
                    pos = close + 1;
                    text_start = pos;
                } else {
                    out.push('{');
                    pos += 1;
                    text_start = pos;
                }
            }
            b'}' if bytes.get(pos + 1) == Some(&b'}') => {
                out.push_str(&template[text_start..pos]);
                out.push('}');
                pos += 2;
                text_start = pos;
            }
            _ => pos += 1,
        }
    }
    out.push_str(&template[text_start..]);
    out
}

fn find_placeholder(template: &str, start: usize) -> Option<(usize, &str)> {
    let bytes = template.as_bytes();
    let mut i = start;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => return None,
            b'}' => {
                let name = &template[start..i];
                return (!name.is_empty()).then_some((i, name));
            }
            _ => i += 1,
        }
    }
    None
}

/// Normalize a locale for catalog keys and reactive locale signals.
///
/// Surrounding whitespace is trimmed, `_` becomes `-`, and ASCII letters are
/// lowercased. The result is suitable for comparing equivalent locale names.
pub fn normalize_locale(locale: &str) -> String {
    locale.trim().replace('_', "-").to_ascii_lowercase()
}

fn language(locale: &str) -> Option<&str> {
    locale.split_once('-').map(|(language, _)| language)
}

fn lookup<'a>(messages: &'a Messages, locale: &str, key: &str) -> Option<&'a str> {
    messages.get(locale)?.get(key).map(String::as_str)
}
