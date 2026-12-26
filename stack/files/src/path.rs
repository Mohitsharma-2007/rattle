//! Which file a request path means, decided without touching the disk.
//!
//! Owns: `resolve`, which turns the path of a request into the names of the
//! folders and the file below the served folder, or refuses it; and
//! `hidden`, the dotfile rule.
//! Never absorbs: following links or opening anything, which is `serve`.
//! The properties it keeps, tested in `tests.rs`: percent decoding happens
//! once, and only valid UTF-8 survives (`%252e` stays the name `%2e`); a
//! name that is `.` or `..`, empty (`//`), longer than 255 bytes, holds a
//! control character, NUL, a backslash or any of ``: * ? " < > |``, or ends in
//! a dot or a blank is refused, so no spelling of "go up", no absolute path
//! (`//etc/x`, `/C:/x`), no drive letter and no alternate data stream
//! (`a.txt::$DATA`) gets through; the Windows device names (`CON`, `PRN`,
//! `AUX`, `NUL`, `COM1` to `COM9`, `LPT1` to `LPT9`, with any extension) are
//! refused too. All of this holds on every system, not only on Windows, so a
//! site that works on Linux cannot be moved to Windows and opened up. A name
//! that starts with a dot is hidden (404, as if it did not exist) unless the
//! caller serves dotfiles; `.well-known` as the first name is the exception
//! (RFC 8615). A path ending in `/` means the `index.html` below it.
//!
//! The decision on dotfiles: they hold secrets more often than not (`.git`,
//! `.env`, `.htpasswd`), so they are off by default, and the answer is 404,
//! not 403, so that the response does not tell whether the file exists.

/// The longest name, in bytes, that nearly every file system takes.
pub const MAX_NAME: usize = 255;
/// The longest decoded path.
pub const MAX_PATH: usize = 4096;

/// Why a path was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Broken percent encoding or not UTF-8: answer 400.
    BadEncoding,
    /// A path that is not under the folder, or names something never
    /// served: answer 404.
    Outside,
}

/// The names below the served folder that `target` (the path of a request,
/// without its query) means, after `prefix` (`""`, or `/static`, with no
/// trailing slash). `dotfiles`: whether names that start with a dot are served.
pub fn resolve(prefix: &str, target: &str, dotfiles: bool) -> Result<Vec<String>, Refusal> {
    let rest = target.strip_prefix(prefix).ok_or(Refusal::Outside)?;
    if !(rest.is_empty() || rest.starts_with('/')) {
        return Err(Refusal::Outside);
    }
    let decoded = decode(rest)?;
    if decoded.len() > MAX_PATH {
        return Err(Refusal::Outside);
    }
    // `rest` is empty or starts with the slash that follows the prefix.
    let mut names: Vec<&str> = if decoded.is_empty() { Vec::new() } else { decoded.strip_prefix('/').ok_or(Refusal::Outside)?.split('/').collect() };
    match names.last_mut() {
        None => names.push("index.html"),
        Some(last) if last.is_empty() => *last = "index.html",
        Some(_) => {}
    }
    for (i, name) in names.iter().enumerate() {
        if !allowed(name) || (hidden(name, i == 0) && !dotfiles) {
            return Err(Refusal::Outside);
        }
    }
    Ok(names.into_iter().map(str::to_string).collect())
}

/// Whether a name starts with a dot and so counts as hidden. `first`: it is
/// the first name below the folder, where `.well-known` is served.
pub fn hidden(name: &str, first: bool) -> bool {
    name.starts_with('.') && !(first && name == ".well-known")
}

/// `%41` becomes `A`, once. Refuses a `%` without two hex digits and bytes
/// that are not UTF-8.
fn decode(s: &str) -> Result<String, Refusal> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&byte) = bytes.get(i) {
        if byte == b'%' {
            let Some(&[high, low]) = bytes.get(i + 1..i + 3).map(<&[u8; 2]>::try_from).and_then(Result::ok) else {
                return Err(Refusal::BadEncoding);
            };
            let digit = |b: u8| char::from(b).to_digit(16);
            let (Some(high), Some(low)) = (digit(high), digit(low)) else { return Err(Refusal::BadEncoding) };
            out.push((high * 16 + low) as u8);
            i += 3;
        } else {
            out.push(byte);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| Refusal::BadEncoding)
}

/// Whether one name may be served on any system.
pub(crate) fn allowed(name: &str) -> bool {
    if name.is_empty() || name == "." || name == ".." || name.len() > MAX_NAME {
        return false;
    }
    // NUL and other controls; a backslash is a separator on Windows; the colon
    // makes a drive letter or a stream; the rest cannot be in a Windows name.
    if name.chars().any(|c| c.is_control() || "\\:*?\"<>|".contains(c)) {
        return false;
    }
    // Windows drops trailing dots and blanks, so `a.txt.` would be `a.txt`.
    if name.ends_with('.') || name.ends_with(' ') {
        return false;
    }
    !is_device(name)
}

/// A Windows device name, which opens the device whatever follows its dot:
/// `nul`, `NUL.txt`, `com1.log`, `con .x`.
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end_matches(' ').to_ascii_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$") {
        return true;
    }
    for base in ["COM", "LPT"] {
        if let Some(n) = stem.strip_prefix(base) {
            let mut chars = n.chars();
            if let (Some(c), None) = (chars.next(), chars.next()) {
                return c.is_ascii_digit() || matches!(c, '\u{b9}' | '\u{b2}' | '\u{b3}');
            }
        }
    }
    false
}
