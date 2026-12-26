//! `csv`: CSV (RFC 4180) reading and writing, in plain Rust. Pure: no I/O.
//!
//! Owns: `Reader`, an incremental reader over bytes that may arrive in any
//! split, and `Writer`, which writes records. Never absorbs: reading a file
//! or a socket; the bytes are arguments.
//!
//! The properties it keeps, tested in `tests.rs`: the records are the same
//! however the input is split, down to a byte at a time; the examples of
//! RFC 4180 section 2 are read; a byte order mark at the start is skipped;
//! CRLF and LF both end a record; a quote
//! inside an unquoted field and bytes after a closing quote are each
//! refused with the line number; a configurable delimiter; an optional
//! header row with lookup by name, where a missing or repeated name is an
//! error; limits on the field size, the fields
//! per record and the records, so hostile input cannot exhaust memory;
//! `Writer::record` writes what `Reader` reads back as the same fields
//! with the formula guard off; the guard prefixes a field that starts
//! with `=`, `+`, `-`, `@`, tab or CR with a `'`, which the reader then
//! sees as part of the field, so a spreadsheet shows it as text and not
//! as a formula.
//!
//! Like `json`, these files are Rattle's Rust dialect (`.rs`), so rustc
//! builds them today; contracts come when a file is renamed to `.rt`.

mod reader;
mod writer;

pub use reader::{ColumnError, Error, ErrorKind, Limits, Reader, Record};
pub use writer::Writer;

/// The delimiter of the reader and the writer must be an ASCII byte and
/// not `"`, `\r` or `\n`: the reader checks the quote and the line breaks
/// before the delimiter, and the writer pushes the delimiter as a `char`,
/// which is more than one UTF-8 byte past ASCII. Both constructors panic
/// on anything else.
fn check_delimiter(delimiter: u8) {
    assert!(
        delimiter.is_ascii() && delimiter != b'"' && delimiter != b'\r' && delimiter != b'\n',
        "the delimiter must be an ASCII byte and not a quote, CR or LF"
    );
}

#[cfg(test)]
mod tests;
