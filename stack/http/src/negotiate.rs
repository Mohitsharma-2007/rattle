//! Content negotiation: `Accept`, `Accept-Encoding` and `Accept-Language`
//! (RFC 9110 sections 12.4 and 12.5).
//!
//! Owns: parsing these fields and choosing the best of what a server offers.
//! Never absorbs: sending the chosen representation, which is the caller.
//!
//! The properties it keeps, tested in `negotiate_tests.rs`: a q value is 0 to
//! 1 with at most three decimals; q=0 refuses; a specific range beats a
//! wildcard; a parameter value may be a quoted-string holding `,` or `;`, and
//! the wildcard appears only as `*/*` or `type/*`, so a range that is no
//! media range (`*`, `text/`, `text`) is ignored for `Accept`; language
//! ranges match by prefix (RFC 4647 basic filtering); for `Accept-Encoding`,
//! `identity` is acceptable unless refused, but ranks last when the field
//! does not name it; malformed elements are
//! ignored, never a panic; the number of elements is limited.

use crate::request::is_token;

/// The most elements in one field.
pub const MAX_ELEMENTS: usize = 100;

/// A quality value: 0 to 1000, where 1000 is 1.000.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Weight(pub u16);

impl Weight {
    /// 0: the range refuses the offer.
    pub const ZERO: Weight = Weight(0);
    /// 1: the range accepts the offer fully.
    pub const ONE: Weight = Weight(1000);

    /// The raw value, 0 to 1000.
    pub fn raw(self) -> u16 {
        self.0
    }
}

/// One element of a negotiation list: a range with its weight and the
/// parameters that came before the `q` value (`Accept` only).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Element {
    /// The range as sent: `text/html`, `gzip`, `en-US`, `*`, ...
    pub range: String,
    /// The quality; `Weight::ONE` when there is no `q` parameter.
    pub weight: Weight,
    /// Parameters before the `q` value (`Accept` only); a quoted-string
    /// value is unquoted.
    pub params: Vec<(String, String)>,
}

/// Parses a comma-separated negotiation list; a comma inside a
/// quoted-string does not split elements. Malformed elements are
/// skipped, and at most `MAX_ELEMENTS` are read.
pub fn parse(value: &str) -> Vec<Element> {
    let mut elements = Vec::new();
    for item in split_quoted(value, b',') {
        if elements.len() >= MAX_ELEMENTS {
            break;
        }
        if let Some(element) = parse_element(item.trim()) {
            elements.push(element);
        }
    }
    elements
}

fn parse_element(item: &str) -> Option<Element> {
    if item.is_empty() {
        return None;
    }
    let mut parts = split_quoted(item, b';').into_iter();
    let range = parts.next()?.trim();
    if range.is_empty() {
        return None;
    }
    // RFC 9110 section 12.5.1 allows the wildcard only as `*/*` or
    // `type/*`: a media range is `type/subtype` with both sides
    // non-empty. No other negotiation field puts a `/` in a range, so
    // an element whose range holds a `/` but is no well-formed media
    // range is ignored for all three fields.
    if range.contains('/') && !is_media_range(range) {
        return None;
    }
    // Both sides are tokens (RFC 9110 section 5.6.2): `gzip x` names
    // nothing, and keeping it would refuse every offer.
    let is_name = match range.split_once('/') {
        Some((a, b)) => is_token(a) && is_token(b),
        None => is_token(range),
    };
    if !is_name {
        return None;
    }
    let mut params = Vec::new();
    let mut weight = Weight::ONE;
    let mut seen_q = false;
    for part in parts {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let (name, value) = match part.split_once('=') {
            Some((n, v)) => (n.trim(), v.trim()),
            None => (part, ""),
        };
        if name.eq_ignore_ascii_case("q") && !seen_q {
            seen_q = true;
            weight = parse_qvalue(value)?;
        } else if !seen_q {
            params.push((name.to_string(), unquote(value)?));
        }
        // After `q`, extension parameters are read and dropped.
    }
    Some(Element { range: range.to_string(), weight, params })
}

/// Whether `range` is a media range (RFC 9110 section 12.5.1): `*/*`,
/// `type/*` or `type/subtype`, with both sides non-empty and no second
/// `/`. A bare `*`, a bare `type`, an empty side or a second `/` is no
/// media range.
fn is_media_range(range: &str) -> bool {
    let Some((range_type, range_subtype)) = range.split_once('/') else {
        return false;
    };
    if range_type.is_empty() || range_subtype.is_empty() || range_subtype.contains('/') {
        return false;
    }
    range_type != "*" || range_subtype == "*"
}

/// Splits `value` on `separator`, ignoring separators inside a
/// quoted-string (RFC 9110 section 5.6.2): `"` opens and closes a
/// quoted-string and a `\` inside it escapes the next character. An
/// unterminated quote keeps the rest of the value in one piece.
fn split_quoted(value: &str, separator: u8) -> Vec<&str> {
    let bytes = value.as_bytes();
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    let mut quoted = false;
    while i < bytes.len() {
        let b = bytes[i];
        if quoted {
            if b == b'\\' {
                i += 1; // skip the escaped character, if there is one
            } else if b == b'"' {
                quoted = false;
            }
        } else if b == b'"' {
            quoted = true;
        } else if b == separator {
            parts.push(&value[start..i]);
            start = i + 1;
        }
        i += 1;
    }
    parts.push(&value[start..]);
    parts
}

/// Unquotes a parameter value: `"a,b"` becomes `a,b`, with backslash
/// escapes resolved (RFC 9110 section 5.6.2). A token value is kept
/// as-is. None when the value opens a quote it never closes, which
/// makes the element malformed.
fn unquote(value: &str) -> Option<String> {
    match value.strip_prefix('"') {
        None => Some(value.to_string()),
        Some(inner) => {
            let inner = inner.strip_suffix('"')?;
            let mut out = String::with_capacity(inner.len());
            let mut chars = inner.chars();
            while let Some(c) = chars.next() {
                if c == '\\' {
                    out.push(chars.next()?);
                } else {
                    out.push(c);
                }
            }
            Some(out)
        }
    }
}

/// Parses a q value: `0` to `1`, at most three decimals (RFC 9110
/// section 12.4.2). None when malformed.
fn parse_qvalue(value: &str) -> Option<Weight> {
    let bytes = value.as_bytes();
    if bytes.is_empty() || bytes.len() > 5 {
        return None;
    }
    let (base, frac) = match bytes[0] {
        b'0' => (0u16, &bytes[1..]),
        b'1' => (1000u16, &bytes[1..]),
        _ => return None,
    };
    if frac.is_empty() {
        return Some(Weight(base));
    }
    if frac[0] != b'.' || frac.len() > 4 {
        return None;
    }
    let digits = &frac[1..];
    if digits.len() > 3 || !digits.iter().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if base == 1000 && digits.iter().any(|b| *b != b'0') {
        return None;
    }
    let mut milli = base;
    for (i, b) in digits.iter().enumerate() {
        milli += (b - b'0') as u16 * [100, 10, 1][i];
    }
    Some(Weight(milli))
}

/// The effective weight of a media type `offer` (`type/subtype`, with
/// optional `;name=value` parameters) given parsed `Accept` elements.
/// The most specific matching range wins; q=0 refuses. An element whose
/// range is no media range (RFC 9110 section 12.5.1), such as a bare `*`
/// or `text`, is malformed for `Accept` and ignored. A list with no
/// media range left means the header was absent or fully malformed, so
/// every offer is acceptable.
pub fn media_weight(accept: &[Element], offer: &str) -> Weight {
    if accept.is_empty() {
        return Weight::ONE;
    }
    let (offer_type, offer_subtype, offer_params) = parse_media_type(offer);
    let mut best: Option<((u8, usize), Weight)> = None;
    let mut any = false;
    for element in accept {
        if !is_media_range(&element.range) {
            continue;
        }
        any = true;
        if let Some(specificity) = media_match(element, &offer_type, &offer_subtype, &offer_params) {
            let better = best.map_or(true, |(s, w)| {
                specificity > s || (specificity == s && element.weight > w)
            });
            if better {
                best = Some((specificity, element.weight));
            }
        }
    }
    if !any {
        return Weight::ONE;
    }
    best.map_or(Weight::ZERO, |(_, w)| w)
}

/// Parses an offer `type/subtype;name=value;...` into its parts; a
/// quoted-string parameter value is unquoted.
fn parse_media_type(offer: &str) -> (String, String, Vec<(String, String)>) {
    let mut parts = split_quoted(offer, b';').into_iter();
    let media = parts.next().unwrap_or("").trim();
    let (type_, subtype) = media.split_once('/').unwrap_or((media, ""));
    let params: Vec<(String, String)> = parts
        .filter_map(|p| {
            let p = p.trim();
            if p.is_empty() {
                return None;
            }
            let (n, v) = p.split_once('=').unwrap_or((p, ""));
            let v = v.trim();
            Some((n.trim().to_string(), unquote(v).unwrap_or_else(|| v.to_string())))
        })
        .collect();
    (type_.to_string(), subtype.to_string(), params)
}

/// Whether `element`'s range matches the offer, and how specific the
/// match is: exact type/subtype beats `type/*`, which beats `*/*`;
/// among those, more parameters beat fewer. None when it does not match.
fn media_match(
    element: &Element,
    offer_type: &str,
    offer_subtype: &str,
    offer_params: &[(String, String)],
) -> Option<(u8, usize)> {
    let (range_type, range_subtype) = element.range.split_once('/').unwrap_or((element.range.as_str(), ""));
    let type_match = range_type == "*" || range_type.eq_ignore_ascii_case(offer_type);
    let subtype_match = range_subtype == "*" || range_subtype.eq_ignore_ascii_case(offer_subtype);
    if !type_match || !subtype_match {
        return None;
    }
    // Every parameter of the range must be present in the offer. The names of
    // charsets have no case (RFC 9110 section 8.3.2); other values may have.
    for (name, value) in &element.params {
        let same = |v: &str| v == value || (name.eq_ignore_ascii_case("charset") && v.eq_ignore_ascii_case(value));
        if !offer_params.iter().any(|(n, v)| n.eq_ignore_ascii_case(name) && same(v)) {
            return None;
        }
    }
    let type_score = if range_type == "*" { 0 } else if range_subtype == "*" { 1 } else { 2 };
    Some((type_score, element.params.len()))
}

/// The effective weight of a content coding `offer` given parsed
/// `Accept-Encoding` elements (RFC 9110 section 12.5.3). `identity` is
/// acceptable unless refused: when neither it nor `*` is listed it gets the
/// smallest weight, 0.001, so that any coding the client names wins; an empty list means the
/// header was absent or malformed, so every coding is acceptable. A field
/// sent empty asks for no coding (section 12.5.3) and parses to the same
/// empty list: a caller that compresses has to check for it.
pub fn encoding_weight(accept: &[Element], offer: &str) -> Weight {
    if accept.is_empty() {
        return Weight::ONE;
    }
    // An exact match beats a wildcard, which covers identity too.
    if let Some(element) = accept
        .iter()
        .find(|e| e.range.eq_ignore_ascii_case(offer))
        .or_else(|| accept.iter().find(|e| e.range == "*"))
    {
        return element.weight;
    }
    // Unlisted, only identity is still acceptable, and least preferred.
    if offer.eq_ignore_ascii_case("identity") {
        Weight(1)
    } else {
        Weight::ZERO
    }
}

/// The effective weight of a language tag `offer` given parsed
/// `Accept-Language` elements. Language ranges match by prefix
/// (RFC 4647 basic filtering): `en` matches `en` and `en-US`, but not
/// `english`. An empty list means the header was absent or malformed,
/// so every tag is acceptable.
pub fn language_weight(accept: &[Element], offer: &str) -> Weight {
    if accept.is_empty() {
        return Weight::ONE;
    }
    let offer_lower = offer.to_ascii_lowercase();
    let mut best: Option<(usize, Weight)> = None;
    for element in accept {
        let range_lower = element.range.to_ascii_lowercase();
        let matches = range_lower == "*"
            || range_lower == offer_lower
            || (offer_lower.starts_with(&range_lower)
                && offer_lower.len() > range_lower.len()
                && offer_lower.as_bytes()[range_lower.len()] == b'-');
        if matches {
            // A longer range is more specific; `*` is the least specific.
            let specificity = if range_lower == "*" { 0 } else { range_lower.len() };
            let better = best.map_or(true, |(s, w)| {
                specificity > s || (specificity == s && element.weight > w)
            });
            if better {
                best = Some((specificity, element.weight));
            }
        }
    }
    best.map_or(Weight::ZERO, |(_, w)| w)
}

/// Chooses the best media type from `offers` (each `type/subtype`, with
/// optional parameters) given parsed `Accept` elements. Returns the offer
/// with the highest weight; ties go to the first offer. None when every
/// offer is refused. An empty `accept`, or one with no media range in
/// it, means no preference was expressed, so the first offer is returned.
pub fn choose_media<'a>(accept: &[Element], offers: &'a [&str]) -> Option<&'a str> {
    if accept.is_empty() {
        return offers.first().copied();
    }
    let mut best: Option<(&str, Weight)> = None;
    for offer in offers {
        let weight = media_weight(accept, offer);
        if weight > Weight::ZERO && best.map_or(true, |(_, w)| weight > w) {
            best = Some((offer, weight));
        }
    }
    best.map(|(o, _)| o)
}

/// Chooses the best content coding from `offers` given parsed
/// `Accept-Encoding` elements. `identity` is acceptable unless refused, and
/// is chosen over a coding the client names only if the client says so. An
/// unlisted `identity` loses to a coding even at the smallest weight; among
/// listed codings ties go to the first offer. An empty `accept` means no
/// preference was expressed, so the first offer is returned.
pub fn choose_encoding<'a>(accept: &[Element], offers: &'a [&str]) -> Option<&'a str> {
    if accept.is_empty() {
        return offers.first().copied();
    }
    let mut best: Option<(&str, (Weight, bool))> = None;
    for offer in offers {
        let weight = encoding_weight(accept, offer);
        let unlisted_identity = offer.eq_ignore_ascii_case("identity")
            && !accept.iter().any(|e| e.range.eq_ignore_ascii_case("identity") || e.range == "*");
        let rank = (weight, !unlisted_identity);
        if weight > Weight::ZERO && best.map_or(true, |(_, best)| rank > best) {
            best = Some((offer, rank));
        }
    }
    best.map(|(o, _)| o)
}

/// Chooses the best language tag from `offers` given parsed
/// `Accept-Language` elements. An empty `accept` means no preference was
/// expressed, so the first offer is returned.
pub fn choose_language<'a>(accept: &[Element], offers: &'a [&str]) -> Option<&'a str> {
    if accept.is_empty() {
        return offers.first().copied();
    }
    let mut best: Option<(&str, Weight)> = None;
    for offer in offers {
        let weight = language_weight(accept, offer);
        if weight > Weight::ZERO && best.map_or(true, |(_, w)| weight > w) {
            best = Some((offer, weight));
        }
    }
    best.map(|(o, _)| o)
}
