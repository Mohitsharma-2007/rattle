//! Reading CSV records from bytes in any split.
//!
//! Owns: `Reader`, `Record`, `Limits`, `Error`, `ErrorKind` and `ColumnError`.
//! Never absorbs: writing, which is `writer.rs`.
//!
//! The reader is a state machine fed bytes. It returns a record as soon as
//! its line break arrives, and says how many bytes it used, so the caller
//! can feed the rest. A record's fields are `String`s; the bytes of a field
//! must be valid UTF-8, checked when the field is complete.
//!
//! The properties it keeps, tested in `tests.rs`: the records are the same
//! however the input is split, down to a byte at a time; CRLF and LF both
//! end a record (a bare CR ends one too); a quote inside an unquoted field,
//! bytes after a closing quote and a quoted field left open at the end of
//! the input are each refused with the line number; a field, a record or
//! the whole input over its limit is refused, so hostile input cannot
//! exhaust memory.

/// One record: its fields in order.
pub type Record = Vec<String>;

/// The byte order mark spreadsheets put in front of a UTF-8 file.
const BOM: [u8; 3] = [0xef, 0xbb, 0xbf];

/// How much the reader may hold. Input over a limit is refused at the first
/// byte that passes it, so a hostile input cannot exhaust memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The most bytes in one field.
    pub max_field_bytes: usize,
    /// The most fields in one record.
    pub max_fields: usize,
    /// The most records in one input, the header row included.
    pub max_records: usize,
}

impl Limits {
    pub fn new(max_field_bytes: usize, max_fields: usize, max_records: usize) -> Limits {
        Limits { max_field_bytes, max_fields, max_records }
    }
}

/// Why a record could not be read, and the line where that was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    /// The 1-based physical line: every CR, LF or CRLF counts as one.
    pub line: usize,
    pub kind: ErrorKind,
}

/// What was wrong with the input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// A `"` inside an unquoted field.
    QuoteInUnquoted,
    /// Bytes after a closing quote: only the delimiter or a line break may follow.
    AfterQuote,
    /// The input ended inside a quoted field, before its closing quote.
    UnterminatedQuote,
    /// A field is longer than `Limits::max_field_bytes`.
    FieldTooLarge,
    /// A record has more than `Limits::max_fields` fields.
    TooManyFields,
    /// More than `Limits::max_records` records were read.
    TooManyRecords,
    /// A field is not valid UTF-8.
    NotUtf8,
}

/// Why a name gave no column. The input is fine as CSV, so the reader goes on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ColumnError {
    /// There are no names: the first record has not ended (an empty input
    /// has none), or the reader was built without `with_header`.
    NoHeader,
    /// No column has this name.
    Missing(String),
    /// More than one column has this name, so it does not say which is meant.
    Repeated(String),
}

/// Where the reader is in the current field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// At the start of a field: a `"` opens a quoted field, the delimiter
    /// ends an empty field, a line break ends the record, anything else
    /// starts an unquoted field.
    FieldStart,
    /// Reading an unquoted field.
    Unquoted,
    /// Reading a quoted field, no quote seen yet.
    Quoted,
    /// A `"` was seen inside a quoted field: the next byte says whether it
    /// was an escaped quote or the closing one.
    QuoteSeen,
    /// The closing quote was read: only the delimiter or a line break may follow.
    AfterQuote,
}

/// Reads CSV records. See the module doc.
#[derive(Debug)]
pub struct Reader {
    delimiter: u8,
    limits: Limits,
    state: State,
    /// The current physical line, 1-based.
    line: usize,
    /// The field being read, as raw bytes.
    field: Vec<u8>,
    /// The fields of the record being read.
    record: Vec<String>,
    /// Total records read so far, the header row included.
    records_read: usize,
    /// The header row, once it has been read.
    header: Option<Record>,
    /// Whether the next record read is the header row.
    want_header: bool,
    /// A CR was just read: the next LF, if any, is the other half of the
    /// same CRLF. Outside quotes it is consumed without ending a record;
    /// inside quotes it is field content but does not count as a new line.
    skip_lf: bool,
    /// How many bytes of a byte order mark have arrived, while the input may
    /// still start with one; `None` once that is settled.
    bom: Option<usize>,
    /// `finish` was called: no more bytes are accepted.
    finished: bool,
    /// The error that stopped the reader, if any: it is repeated on every
    /// later call and no more bytes are taken.
    failed: Option<Error>,
}

impl Reader {
    /// A reader with the given delimiter (usually `b','`) and limits.
    /// The delimiter must be an ASCII byte and not `"`, `\r` or `\n`;
    /// anything else panics.
    pub fn new(delimiter: u8, limits: Limits) -> Reader {
        crate::check_delimiter(delimiter);
        Reader {
            delimiter,
            limits,
            state: State::FieldStart,
            line: 1,
            field: Vec::new(),
            record: Vec::new(),
            records_read: 0,
            header: None,
            want_header: false,
            skip_lf: false,
            bom: Some(0),
            finished: false,
            failed: None,
        }
    }

    /// The next record read is the header row: it is kept for lookup by
    /// name (`column`) and is not returned by `feed` or `finish`.
    pub fn with_header(mut self) -> Reader {
        self.want_header = true;
        self
    }

    /// The header row, once it has been read.
    pub fn header(&self) -> Option<&[String]> {
        self.header.as_deref()
    }

    /// The place of the column the header row calls `name`, compared
    /// exactly. Ask once and use it for every record: `record.get(place)` is
    /// `None` for a record too short to have the field. A place holds only
    /// for the header it came from: ask again for another file, or after a
    /// second `with_header`.
    pub fn column(&self, name: &str) -> Result<usize, ColumnError> {
        let header = self.header.as_ref().ok_or(ColumnError::NoHeader)?;
        let mut places = header.iter().enumerate().filter(|(_, h)| *h == name).map(|(place, _)| place);
        let place = places.next().ok_or_else(|| ColumnError::Missing(name.to_string()))?;
        match places.next() {
            None => Ok(place),
            Some(_) => Err(ColumnError::Repeated(name.to_string())),
        }
    }

    /// The current physical line, 1-based.
    pub fn line(&self) -> usize {
        self.line
    }

    /// Takes bytes from the front of `input` and returns how many it used,
    /// and a record if one is complete. It stops after a record, so call it
    /// again with the rest; with no record it has used all of `input`.
    /// After an `Err` or after `finish`, it takes nothing and repeats the
    /// same error.
    pub fn feed(&mut self, input: &[u8]) -> Result<(usize, Option<Record>), Error> {
        if let Some(error) = &self.failed {
            return Err(error.clone());
        }
        match self.feed_inner(input) {
            Ok(done) => Ok(done),
            Err(error) => {
                self.failed = Some(error.clone());
                Err(error)
            }
        }
    }

    fn feed_inner(&mut self, input: &[u8]) -> Result<(usize, Option<Record>), Error> {
        if self.finished {
            return Ok((0, None));
        }
        let mut used = 0;
        while used < input.len() {
            let byte = input[used];
            if let Some(seen) = self.bom {
                if byte == BOM[seen] {
                    used += 1;
                    self.bom = (seen + 1 < BOM.len()).then_some(seen + 1);
                    continue;
                }
                self.not_a_bom()?;
            }
            // A CR was just read: an LF now is the other half of the same
            // CRLF, and is consumed without ending a record (outside
            // quotes) or counting as a new line (inside quotes).
            if self.skip_lf {
                self.skip_lf = false;
                if byte == b'\n' {
                    if matches!(self.state, State::Quoted | State::QuoteSeen) {
                        self.push(b'\n')?;
                    }
                    used += 1;
                    continue;
                }
            }
            used += 1;
            let stepped = self.step(byte);
            // A line break counts as a physical line, wherever it is. It is
            // counted after the byte is handled, so an error raised while
            // ending a record reports the line the record was on.
            if byte == b'\r' || byte == b'\n' {
                self.line += 1;
                if byte == b'\r' {
                    self.skip_lf = true;
                }
            }
            if let Some(record) = stepped? {
                return Ok((used, Some(record)));
            }
        }
        Ok((used, None))
    }

    /// Signals the end of the input. Returns the last record if the input
    /// ended in the middle of one (no trailing line break), or `None` if
    /// it ended at a record boundary. A quoted field left open is an error.
    /// After an `Err` the same error is repeated.
    pub fn finish(&mut self) -> Result<Option<Record>, Error> {
        if let Some(error) = &self.failed {
            return Err(error.clone());
        }
        match self.finish_inner() {
            Ok(done) => Ok(done),
            Err(error) => {
                self.failed = Some(error.clone());
                Err(error)
            }
        }
    }

    fn finish_inner(&mut self) -> Result<Option<Record>, Error> {
        if self.finished {
            return Ok(None);
        }
        self.finished = true;
        self.not_a_bom()?;
        // A trailing CR is a complete line break on its own.
        self.skip_lf = false;
        match self.state {
            State::FieldStart => {
                if self.record.is_empty() {
                    Ok(None)
                } else {
                    // The last field is empty: "a," at the end of the input.
                    self.end_field()?;
                    self.end_record()
                }
            }
            State::Unquoted | State::QuoteSeen | State::AfterQuote => {
                self.end_field()?;
                self.end_record()
            }
            State::Quoted => Err(self.error(ErrorKind::UnterminatedQuote)),
        }
    }

    /// Settles that the input does not start with a whole mark: the bytes of
    /// one that did arrive belong to the first field.
    fn not_a_bom(&mut self) -> Result<(), Error> {
        if let Some(seen) = self.bom.take() {
            for &byte in &BOM[..seen] {
                // Neither a quote, a delimiter nor a line break: no record
                // can end here.
                self.step(byte)?;
            }
        }
        Ok(())
    }

    fn error(&self, kind: ErrorKind) -> Error {
        Error { line: self.line, kind }
    }

    fn step(&mut self, byte: u8) -> Result<Option<Record>, Error> {
        match self.state {
            State::FieldStart => self.field_start(byte),
            State::Unquoted => self.unquoted(byte),
            State::Quoted => self.quoted(byte),
            State::QuoteSeen => self.quote_seen(byte),
            State::AfterQuote => self.after_quote(byte),
        }
    }

    fn field_start(&mut self, byte: u8) -> Result<Option<Record>, Error> {
        // This byte starts a field, and maybe a record: refuse either at
        // once, not when it ends.
        if self.record.is_empty() && self.records_read >= self.limits.max_records {
            return Err(self.error(ErrorKind::TooManyRecords));
        }
        if self.record.len() >= self.limits.max_fields {
            return Err(self.error(ErrorKind::TooManyFields));
        }
        if byte == b'"' {
            self.state = State::Quoted;
            Ok(None)
        } else if byte == self.delimiter {
            self.end_field()?;
            Ok(None)
        } else if byte == b'\r' || byte == b'\n' {
            self.end_field()?;
            self.end_record()
        } else {
            self.push(byte)?;
            self.state = State::Unquoted;
            Ok(None)
        }
    }

    fn unquoted(&mut self, byte: u8) -> Result<Option<Record>, Error> {
        if byte == b'"' {
            Err(self.error(ErrorKind::QuoteInUnquoted))
        } else if byte == self.delimiter {
            self.end_field()?;
            self.state = State::FieldStart;
            Ok(None)
        } else if byte == b'\r' || byte == b'\n' {
            self.end_field()?;
            self.end_record()
        } else {
            self.push(byte)?;
            Ok(None)
        }
    }

    fn quoted(&mut self, byte: u8) -> Result<Option<Record>, Error> {
        if byte == b'"' {
            self.state = State::QuoteSeen;
            Ok(None)
        } else {
            self.push(byte)?;
            Ok(None)
        }
    }

    fn quote_seen(&mut self, byte: u8) -> Result<Option<Record>, Error> {
        if byte == b'"' {
            // An escaped quote: one `"` of field content.
            self.push(b'"')?;
            self.state = State::Quoted;
            Ok(None)
        } else if byte == self.delimiter {
            // The quote was the closing one.
            self.end_field()?;
            self.state = State::FieldStart;
            Ok(None)
        } else if byte == b'\r' || byte == b'\n' {
            self.end_field()?;
            self.end_record()
        } else {
            // The quote was the closing one, and this byte follows it.
            self.state = State::AfterQuote;
            self.after_quote(byte)
        }
    }

    fn after_quote(&mut self, byte: u8) -> Result<Option<Record>, Error> {
        if byte == self.delimiter {
            self.end_field()?;
            self.state = State::FieldStart;
            Ok(None)
        } else if byte == b'\r' || byte == b'\n' {
            self.end_field()?;
            self.end_record()
        } else {
            Err(self.error(ErrorKind::AfterQuote))
        }
    }

    /// Appends one byte to the field being read, refusing the field past
    /// its limit before the byte is held past it.
    fn push(&mut self, byte: u8) -> Result<(), Error> {
        if self.field.len() >= self.limits.max_field_bytes {
            return Err(self.error(ErrorKind::FieldTooLarge));
        }
        self.field.push(byte);
        Ok(())
    }

    /// Ends the field being read: its bytes become one field of the record.
    fn end_field(&mut self) -> Result<(), Error> {
        if self.record.len() >= self.limits.max_fields {
            return Err(self.error(ErrorKind::TooManyFields));
        }
        let bytes = std::mem::take(&mut self.field);
        match String::from_utf8(bytes) {
            Ok(field) => {
                self.record.push(field);
                Ok(())
            }
            Err(_) => Err(self.error(ErrorKind::NotUtf8)),
        }
    }

    /// Ends the record being read. The header row, when wanted, is kept
    /// rather than returned.
    fn end_record(&mut self) -> Result<Option<Record>, Error> {
        if self.records_read >= self.limits.max_records {
            return Err(self.error(ErrorKind::TooManyRecords));
        }
        self.records_read += 1;
        let record = std::mem::take(&mut self.record);
        self.state = State::FieldStart;
        if self.want_header {
            self.want_header = false;
            self.header = Some(record);
            return Ok(None);
        }
        Ok(Some(record))
    }
}
