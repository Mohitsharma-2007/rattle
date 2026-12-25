//! Text encodings for e-mail: base64 (RFC 4648), quoted-printable
//! (RFC 2045 section 6.7), encoded-words (RFC 2047) and extended
//! parameter values (RFC 2231). Pure functions, no I/O.
//!
//! Owns: `base64`, `base64_wrapped`, `quoted_printable`, `encoded_word`,
//! `extended_value`, `escape_quoted`. Never absorbs: the message structure
//! around them (`message`), the SMTP conversation (`smtp`).
//!
//! The properties kept, tested in `tests.rs`:
//! - `base64` produces the RFC 4648 alphabet with `=` padding, and its
//!   output is the canonical form (zero in the unused bits);
//! - `base64_wrapped` wraps that output in lines of at most 76
//!   characters (RFC 2045 section 6.8);
//! - `quoted_printable` encodes bytes outside 33..=60 and 62..=126 as
//!   `=XX` (uppercase hex), keeps printable ASCII, encodes trailing
//!   spaces and tabs, wraps lines at 76 characters with a soft break
//!   (`=` before CRLF), and turns a line break in the input into a
//!   real CRLF line break: a CRLF stays as is, a lone LF becomes CRLF
//!   (so the encoded output never holds a bare line break, as RFC 5322
//!   section 2.1.1 requires), and a lone CR becomes `=0D`, so it can
//!   never double a break when decoded;
//! - `encoded_word` wraps non-ASCII text as `=?UTF-8?B?...?=` (base64)
//!   or `=?UTF-8?Q?...?=` (quoted-printable, with `_` for space),
//!   whichever is shorter; long text is split into several
//!   encoded-words of at most 67 characters each (RFC 2047 section 2
//!   allows 75, but the header name needs room on the first line),
//!   with the spaces of the text encoded inside a word so none is
//!   lost; pure ASCII is left alone;
//! - `extended_value` percent-encodes every byte that RFC 2231 does not
//!   allow as it is in an extended parameter value.

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `data` in base64, padded with `=` (RFC 4648 section 4).
pub fn base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = (chunk[0] as u32) << 16
            | (*chunk.get(1).unwrap_or(&0) as u32) << 8
            | *chunk.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// `data` in base64, wrapped in lines of at most 76 characters
/// (RFC 2045 section 6.8), joined with CRLF. The last line has no
/// trailing CRLF.
pub fn base64_wrapped(data: &[u8]) -> String {
    let encoded = base64(data);
    let mut out = String::with_capacity(encoded.len() + encoded.len() / 76 * 2);
    let mut line_len = 0;
    for c in encoded.chars() {
        if line_len == 76 {
            out.push_str("\r\n");
            line_len = 0;
        }
        out.push(c);
        line_len += 1;
    }
    out
}

/// Whether a byte may appear as-is in quoted-printable text (RFC 2045
/// section 6.7): printable ASCII except `=`, plus tab and space (which
/// must be encoded at the end of a line).
fn qp_safe(b: u8) -> bool {
    matches!(b, b'!'..=b'<' | b'>'..=b'~' | b'\t' | b' ')
}

/// `data` as quoted-printable (RFC 2045 section 6.7). A line break in
/// the input becomes a real CRLF line break: a CRLF stays as is and a
/// lone LF becomes CRLF, so the encoded output never contains a bare
/// CR or LF (RFC 5322 section 2.1.1 requires CRLF line endings). A
/// lone CR is encoded as `=0D`, so a decoder never turns it into an
/// extra carriage return. Other bytes outside the printable set are
/// encoded as `=XX` (uppercase hex). Lines are wrapped at 76
/// characters with a soft line break (`=` before CRLF), so no line
/// exceeds 76.
pub fn quoted_printable(data: &[u8]) -> String {
    let mut out = String::new();
    let mut line_len = 0;
    let mut i = 0;
    while i < data.len() {
        let b = data[i];
        if b == b'\r' && data.get(i + 1) == Some(&b'\n') {
            // A CRLF in the text is a line break: a real CRLF here, not
            // `=0D` followed by a break (which would decode to CR CR LF).
            out.push_str("\r\n");
            line_len = 0;
            i += 2;
            continue;
        }
        if b == b'\n' {
            out.push_str("\r\n");
            line_len = 0;
            i += 1;
            continue;
        }
        let last = i + 1 == data.len();
        // A space or tab at the end of the data or just before a line
        // break must be encoded.
        let before_break = data.get(i + 1) == Some(&b'\n')
            || (data.get(i + 1) == Some(&b'\r') && data.get(i + 2) == Some(&b'\n'));
        let trailing_ws = matches!(b, b' ' | b'\t') && (last || before_break);
        let encoded = if qp_safe(b) && !trailing_ws { (b as char).to_string() } else { format!("={b:02X}") };
        if line_len + encoded.len() > 75 {
            out.push_str("=\r\n");
            line_len = 0;
        }
        out.push_str(&encoded);
        line_len += encoded.len();
        i += 1;
    }
    out
}

/// The longest encoded-word this crate writes. RFC 2047 section 2 allows
/// 75, but also only 76 characters in a line that has one: with 67, the
/// first word still fits beside `Subject: `.
pub const MAX_ENCODED_WORD: usize = 67;

/// An encoded-word (RFC 2047 section 2) for `text`: `=?UTF-8?B?...?=`
/// (base64) or `=?UTF-8?Q?...?=` (quoted-printable, with `_` for space),
/// whichever is shorter. Text too long for one word of 67 characters is
/// split into several encoded-words joined by a single space; the
/// spaces of `text` are encoded inside a word, so none is lost between
/// words on display. Pure ASCII is returned unchanged.
pub fn encoded_word(text: &str) -> String {
    if text.is_ascii() {
        return text.to_string();
    }
    let mut words: Vec<String> = Vec::new();
    let mut chunk = String::new();
    for c in text.chars() {
        let mut candidate = chunk.clone();
        candidate.push(c);
        if encoded_len(&candidate) <= MAX_ENCODED_WORD {
            chunk = candidate;
        } else {
            if !chunk.is_empty() {
                words.push(encode_one(&chunk));
            }
            chunk = c.to_string();
        }
    }
    if !chunk.is_empty() {
        words.push(encode_one(&chunk));
    }
    words.join(" ")
}

/// What RFC 2047 section 5 (3) lets a `Q` encoded-word in a phrase hold
/// unencoded. A comma or a bracket there would split an address list.
fn q_plain(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"!*+-/".contains(&byte)
}

/// The length of the encoded-word `encode_one` would produce for
/// `text`: the shorter of the base64 and Q forms. Both grow as `text`
/// grows, so a chunk that fits can be extended character by character.
fn encoded_len(text: &str) -> usize {
    let b64 = 12 + text.len().div_ceil(3) * 4;
    let mut q = 12;
    for &b in text.as_bytes() {
        q += if b == b' ' || q_plain(b) { 1 } else { 3 };
    }
    b64.min(q)
}

/// One encoded-word for `text`, which must be non-empty and short enough
/// to fit in 67 characters: `=?UTF-8?B?...?=` or `=?UTF-8?Q?...?=`,
/// whichever is shorter. Unlike `encoded_word`, the text is always
/// encoded, even when it is pure ASCII.
fn encode_one(text: &str) -> String {
    let b64 = format!("=?UTF-8?B?{}?=", base64(text.as_bytes()));
    // Q encoding (RFC 2047 section 4.2), with the characters a phrase
    // allows as they are and space as `_`.
    let mut q_body = String::new();
    for &b in text.as_bytes() {
        match b {
            b' ' => q_body.push('_'),
            _ if q_plain(b) => q_body.push(b as char),
            _ => q_body.push_str(&format!("={b:02X}")),
        }
    }
    let q = format!("=?UTF-8?Q?{q_body}?=");
    if b64.len() <= q.len() { b64 } else { q }
}

/// `text` as the value of an extended MIME parameter (RFC 2231 section
/// 4), the one after `name*=`: the charset, an empty language, and the
/// UTF-8 bytes, percent-encoded unless they are an `attribute-char`
/// (section 7).
pub fn extended_value(text: &str) -> String {
    let mut out = String::from("utf-8''");
    for &b in text.as_bytes() {
        if b.is_ascii_alphanumeric() || b"!#$&+-.^_`{|}~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Escapes `"` and `\` for a quoted-string (RFC 5322 section 3.2.4), so
/// that a filename or a name cannot break out of its quotes.
pub(crate) fn escape_quoted(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        if c == '"' || c == '\\' {
            out.push('\\');
        }
        out.push(c);
    }
    out
}
