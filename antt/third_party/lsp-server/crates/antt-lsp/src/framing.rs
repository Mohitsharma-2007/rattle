// Modified by Anthropic, 2026-12-15

//! The base protocol's framing: `Content-Length: N\r\n\r\n` then N bytes of UTF-8 JSON.

use std::io::{self, BufRead, Read, Write};

/// Larger than any document an editor sends whole (sync is full-text); a header claiming more
/// is an error, not an allocation.
const MAX_MESSAGE: usize = 256 << 20;

/// The longest header line accepted, newline included. Header lines are read one at a time
/// into a reused buffer, so this is also the most a header line can make the server allocate
/// before `Content-Length` is even seen; legitimate headers (`Content-Length`,
/// `Content-Type`) are tens of bytes.
const MAX_HEADER_LINE: usize = 8 << 10;

/// The next message's body, or `None` at end of input. Header fields other than
/// `Content-Length` are skipped (`Content-Type` is the only other one the specification defines).
pub fn read_message(input: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let mut length: Option<usize> = None;
    let mut line = String::new();
    loop {
        if read_header_line(input, &mut line)? == 0 {
            return Ok(None);
        }
        let l = line.trim_end_matches(['\r', '\n']);
        if l.is_empty() {
            break; // end of headers
        }
        let (name, value) = l
            .split_once(':')
            .ok_or_else(|| invalid(format!("malformed header line {l:?}")))?;
        if name.trim().eq_ignore_ascii_case("content-length") {
            if length.is_some() {
                return Err(invalid("duplicate Content-Length".into()));
            }
            length = Some(
                value
                    .trim()
                    .parse()
                    .map_err(|_| invalid(format!("bad Content-Length {value:?}")))?,
            );
        }
    }
    let n = length.ok_or_else(|| invalid("message without Content-Length".into()))?;
    if n > MAX_MESSAGE {
        return Err(invalid(format!("Content-Length {n} exceeds {MAX_MESSAGE}")));
    }
    let mut body = vec![0u8; n];
    input.read_exact(&mut body)?;
    Ok(Some(body))
}

/// One header line, bounded: reading through `Take` stops one byte past the limit, so an
/// over-long line is an error rather than an ever-growing allocation. The caller treats the
/// error as fatal, so the unread remainder of the line does not matter.
fn read_header_line(input: &mut impl BufRead, line: &mut String) -> io::Result<usize> {
    line.clear();
    let n = input
        .by_ref()
        .take(MAX_HEADER_LINE as u64 + 1)
        .read_line(line)?;
    if n > MAX_HEADER_LINE {
        return Err(invalid(format!(
            "header line exceeds {MAX_HEADER_LINE} bytes"
        )));
    }
    Ok(n)
}

pub fn write_message(output: &mut impl Write, body: &serde_json::Value) -> io::Result<()> {
    let bytes = serde_json::to_vec(body).map_err(io::Error::other)?;
    write!(output, "Content-Length: {}\r\n\r\n", bytes.len())?;
    output.write_all(&bytes)?;
    output.flush()
}

fn invalid(msg: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}
