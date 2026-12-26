//! The reader of a request head: where its parts are, or `None`. It keeps to the grammar of
//! `rattle/examples/http` and refuses more than the grammar does, and `proofs/` shows it.
//!
//! Not named `head.rs`: Rattle refuses a module that has both a `.rs` and a `.rt` file.

// BEGIN src/head.rt, without its clauses. The test `proved::text_is_that_of_head_rt` checks it.
/// A field line: its name is `start..name_end`, its value (without the blanks around it) `value_start..value_end`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    pub start: usize,
    pub name_end: usize,
    pub value_start: usize,
    pub value_end: usize,
}

/// What `read` finds: the method is `0..method_end`, the target `target_start..target_end`, then the version and the
/// field lines. `used` is the length of the head, its blank line included.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Read {
    pub method_end: usize,
    pub target_start: usize,
    pub target_end: usize,
    pub major: u8,
    pub minor: u8,
    pub fields: Vec<Line>,
    pub used: usize,
}

const CR: u8 = b'\r';
const LF: u8 = b'\n';
const SPACE: u8 = b' ';
const COLON: u8 = b':';

/// RFC 5234 `DIGIT`.
fn is_digit(b: u8) -> bool {
    (b >= b'0') & (b <= b'9')
}

/// RFC 5234 `VCHAR`.
fn is_vchar(b: u8) -> bool {
    (b >= 0x21) & (b <= 0x7e)
}

/// SP and HTAB (RFC 9110 section 5.6.3).
fn is_blank(b: u8) -> bool {
    (b == b' ') | (b == b'\t')
}

/// RFC 9110 section 5.5: `field-vchar`, or a blank.
fn is_field_byte(b: u8) -> bool {
    is_vchar(b) | (b >= 0x80) | is_blank(b)
}

/// RFC 9110 section 5.6.2, a `tchar`.
fn is_tchar(b: u8) -> bool {
    let alpha = ((b >= b'A') & (b <= b'Z')) | ((b >= b'a') & (b <= b'z'));
    let mark = (b == b'!') | (b == b'#') | (b == b'$') | (b == b'%') | (b == b'&') | (b == b'\'') | (b == b'*')
        | (b == b'+') | (b == b'-') | (b == b'.') | (b == b'^') | (b == b'_') | (b == b'`') | (b == b'|')
        | (b == b'~');
    is_digit(b) | alpha | mark
}

/// A byte of a host name: letters, digits and `- . _ ~`.
fn is_name_byte(b: u8) -> bool {
    let alpha = ((b >= b'A') & (b <= b'Z')) | ((b >= b'a') & (b <= b'z'));
    is_digit(b) | alpha | (b == b'-') | (b == b'.') | (b == b'_') | (b == b'~')
}

/// A byte inside the brackets of an IP-literal: hex digits, `:` and `.`.
fn is_address_byte(b: u8) -> bool {
    is_digit(b) | ((b >= b'A') & (b <= b'F')) | ((b >= b'a') & (b <= b'f')) | (b == COLON) | (b == b'.')
}

/// Where the run of `tchar`s that starts at `start` ends.
fn tchar_end(text: &[u8], start: usize) -> usize {
    let mut i = start;
    while i < text.len() && is_tchar(text[i]) {
        i += 1;
    }
    i
}

/// Where the run of visible characters that starts at `start` ends.
fn vchar_end(text: &[u8], start: usize) -> usize {
    let mut i = start;
    while i < text.len() && is_vchar(text[i]) {
        i += 1;
    }
    i
}

/// Where the run of bytes of a field value (or blanks) that starts at `start` ends.
fn field_end(text: &[u8], start: usize) -> usize {
    let mut i = start;
    while i < text.len() && is_field_byte(text[i]) {
        i += 1;
    }
    i
}

/// Where the run of blanks that starts at `start` ends.
fn blank_end(text: &[u8], start: usize) -> usize {
    let mut i = start;
    while i < text.len() && is_blank(text[i]) {
        i += 1;
    }
    i
}

/// Where the run of bytes of a host name that starts at `start` ends.
fn name_end(text: &[u8], start: usize) -> usize {
    let mut i = start;
    while i < text.len() && is_name_byte(text[i]) {
        i += 1;
    }
    i
}

/// Where the run of bytes of an address that starts at `start` ends.
fn address_end(text: &[u8], start: usize) -> usize {
    let mut i = start;
    while i < text.len() && is_address_byte(text[i]) {
        i += 1;
    }
    i
}

/// Where the run of digits that starts at `start` ends.
fn digits_end(text: &[u8], start: usize) -> usize {
    let mut i = start;
    while i < text.len() && is_digit(text[i]) {
        i += 1;
    }
    i
}

/// Whether the byte at `at` is `want`.
fn byte_at(text: &[u8], at: usize, want: u8) -> bool {
    at < text.len() && text[at] == want
}

/// Whether CR LF is at `at`.
fn crlf_at(text: &[u8], at: usize) -> bool {
    byte_at(text, at, CR) && byte_at(text, at + 1, LF)
}

/// Whether `HTTP/` is at `at`.
fn http_at(text: &[u8], at: usize) -> bool {
    if !byte_at(text, at, b'H') {
        return false;
    }
    if !byte_at(text, at + 1, b'T') {
        return false;
    }
    if !byte_at(text, at + 2, b'T') {
        return false;
    }
    if !byte_at(text, at + 3, b'P') {
        return false;
    }
    byte_at(text, at + 4, b'/')
}

/// A digit at `at`, as its number.
fn digit_at(text: &[u8], at: usize) -> Option<u8> {
    if at < text.len() && is_digit(text[at]) { Some(text[at] - b'0') } else { None }
}

/// `HTTP/` and two digits with a dot between them, at `at`.
fn version_at(text: &[u8], at: usize) -> Option<(u8, u8)> {
    if !http_at(text, at) {
        return None;
    }
    let Some(major) = digit_at(text, at + 5) else { return None };
    if !byte_at(text, at + 6, b'.') {
        return None;
    }
    let Some(minor) = digit_at(text, at + 7) else { return None };
    Some((major, minor))
}

/// Where the blanks at the end of `text` begin.
fn blank_start(text: &[u8]) -> usize {
    let mut end = text.len();
    while end > 0 && is_blank(text[end - 1]) {
        end -= 1;
    }
    end
}

/// Where a field value, with no blanks around it, is in `line`.
fn trim(line: &[u8]) -> (usize, usize) {
    let start = blank_end(line, 0);
    let end = start + blank_start(&line[start..]);
    (start, end)
}

/// A field line at `at`, and where the next begins.
fn field_line(text: &[u8], at: usize) -> Option<(Line, usize)> {
    let name_end = tchar_end(text, at);
    if name_end == at || !byte_at(text, name_end, COLON) {
        return None;
    }
    let body = name_end + 1;
    let end = field_end(text, body);
    if !crlf_at(text, end) {
        return None;
    }
    let (first, last) = trim(&text[body..end]);
    Some((Line { start: at, name_end, value_start: body + first, value_end: body + last }, end + 2))
}

/// The field lines from `at`, and the blank line after them, if there are at most `most` of them and `limit` in all.
/// It pushes each to `fields` and gives the position after the blank line.
fn field_lines(text: &[u8], at: usize, most: usize, limit: usize, fields: &mut Vec<Line>) -> Option<usize> {
    if crlf_at(text, at) {
        return Some(at + 2);
    }
    if most == 0 || fields.len() >= limit {
        return None;
    }
    let Some((line, next)) = field_line(text, at) else { return None };
    fields.push(line);
    field_lines(text, next, most - 1, limit, fields)
}

/// `[ ":" port ]` at `at`: whether what follows is nothing, or a colon and digits alone.
fn is_port_part(value: &[u8], at: usize) -> bool {
    if at == value.len() {
        return true;
    }
    if !byte_at(value, at, COLON) {
        return false;
    }
    digits_end(value, at + 1) == value.len()
}

/// `Host = uri-host [ ":" port ]` (RFC 9110 section 7.2), with the host as `Host.antt` has it.
fn is_host_value(value: &[u8]) -> bool {
    if value.is_empty() {
        return true;
    }
    if value[0] == b'[' {
        let end = address_end(value, 1);
        return end > 1 && byte_at(value, end, b']') && is_port_part(value, end + 1);
    }
    is_port_part(value, name_end(value, 0))
}

/// A byte, in lower case if it is a letter of ASCII.
fn lower_byte(b: u8) -> u8 {
    if b >= b'A' && b <= b'Z' { b + 32 } else { b }
}

/// Whether a field is named `Host`, in any case.
fn is_host_name(text: &[u8], line: &Line) -> bool {
    if line.name_end - line.start != 4 {
        return false;
    }
    (lower_byte(text[line.start]) == b'h')
        & (lower_byte(text[line.start + 1]) == b'o')
        & (lower_byte(text[line.start + 2]) == b's')
        & (lower_byte(text[line.start + 3]) == b't')
}

/// Whether none of `fields` is named `Host`.
fn no_host(text: &[u8], fields: &[Line]) -> bool {
    if fields.is_empty() {
        return true;
    }
    if is_host_name(text, &fields[0]) {
        return false;
    }
    no_host(text, &fields[1..])
}

/// The rule for `Host` of RFC 9112 section 3.2: an HTTP/1.1 request has one, any request has at most one, and its value is
/// a host and perhaps a port.
fn host_rule(text: &[u8], major: u8, minor: u8, fields: &[Line]) -> bool {
    if fields.is_empty() {
        return !((major == 1) & (minor == 1));
    }
    let line = fields[0];
    if is_host_name(text, &line) {
        return is_host_value(&text[line.value_start..line.value_end]) && no_host(text, &fields[1..]);
    }
    host_rule(text, major, minor, &fields[1..])
}

/// Reads the request head at the start of `text`: it is the grammar's `request`, and stricter (HTTP/1.0 and 1.1 only, a
/// target that starts with `/`, at most `limit` field lines).
pub fn read(text: &[u8], limit: usize) -> Option<Read> {
    let method_end = tchar_end(text, 0);
    if method_end == 0 || !byte_at(text, method_end, SPACE) {
        return None;
    }
    let target_start = method_end + 1;
    let target_end = vchar_end(text, target_start);
    if target_end == target_start || !byte_at(text, target_end, SPACE) {
        return None;
    }
    let Some((major, minor)) = version_at(text, target_end + 1) else { return None };
    if !crlf_at(text, target_end + 9) {
        return None;
    }
    let mut fields = Vec::new();
    let start = target_end + 11;
    let Some(used) = field_lines(text, start, text.len() - start, limit, &mut fields) else { return None };
    if text[target_start] != b'/' || major != 1 || minor > 1 || !host_rule(text, major, minor, &fields) {
        return None;
    }
    Some(Read { method_end, target_start, target_end, major, minor, fields, used })
}
// END src/head.rt

/// The test that ties the rustc text above to the proved one: `src/head.rt` without its contracts. It is
/// not in `mod tests`, which `stack/controls.py` reads for the failures that a planted bug causes.
#[cfg(test)]
mod proved {
    /// `rt` without what rustc can't read: its header (comments that start `//!`, and blank lines), the
    /// dialect and target lines, `ghost` imports, `#[total]` and `#[never_panics]`, loop labels, and each
    /// `requires` or `ensures` clause, to the line where its braces close. A `{` that is alone on its line
    /// goes back to the line before.
    fn without_clauses(rt: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut depth = 0i64;
        let mut after_attribute = false;
        for line in rt.lines() {
            let text = line.trim_start();
            let braces = line.matches('{').count() as i64 - line.matches('}').count() as i64;
            if depth > 0 {
                depth += braces;
                continue;
            }
            if text.starts_with("requires ") || text.starts_with("ensures ") {
                depth = braces;
                continue;
            }
            if text.starts_with("#![dialect(") || text.starts_with("#![targets(") || text.starts_with("ghost {") {
                // The blank line that follows one of these goes with it.
                after_attribute = true;
                continue;
            }
            if text == "#[total]" || text == "#[never_panics]" {
                continue;
            }
            if after_attribute && line.is_empty() {
                after_attribute = false;
                continue;
            }
            after_attribute = false;
            if line == "{" && !out.is_empty() {
                out.last_mut().unwrap().push_str(" {");
                continue;
            }
            out.push(without_label(line));
        }
        let header = out.iter().take_while(|l| l.starts_with("//!") || l.is_empty()).count();
        out.drain(..header);
        while out.last().is_some_and(|l| l.is_empty()) {
            out.pop();
        }
        out
    }

    /// `line` without a loop label: `'name: for` is `for`.
    fn without_label(line: &str) -> String {
        let mut out = String::new();
        let mut rest = line;
        while let Some(at) = rest.find('\'') {
            let after = &rest[at + 1..];
            let name = after.chars().take_while(|c| c.is_ascii_lowercase() || *c == '_').count();
            let tail = &after[name..];
            let is_label = name > 0 && tail.starts_with(": ") && ["for", "while", "loop"].iter().any(|k| {
                tail[2..].starts_with(k) && !tail[2 + k.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_')
            });
            if is_label {
                out.push_str(&rest[..at]);
                rest = &tail[2..];
            } else {
                out.push_str(&rest[..at + 1]);
                rest = after;
            }
        }
        out.push_str(rest);
        out
    }

    #[test]
    fn text_is_that_of_head_rt() {
        let here = include_str!("read_head.rs");
        let begin = here.lines().position(|l| l.starts_with("// BEGIN src/head.rt")).expect("the mark BEGIN");
        let end = here.lines().position(|l| l == "// END src/head.rt").expect("the mark END");
        let between: Vec<String> = here.lines().skip(begin + 1).take(end - begin - 1).map(String::from).collect();
        let proved = without_clauses(include_str!("head.rt"));
        for (i, (a, b)) in between.iter().zip(&proved).enumerate() {
            assert_eq!(a, b, "line {} after the mark BEGIN differs from src/head.rt", i + 1);
        }
        assert_eq!(between.len(), proved.len(), "read_head.rs and src/head.rt have different lengths");
    }
}
