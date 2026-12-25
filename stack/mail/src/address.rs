//! Mail addresses: `user@host`, `Name <user@host>` and lists of them with
//! commas (RFC 5322 section 3.4), checked and taken apart. Pure code, no
//! I/O.
//!
//! Owns: `Mailbox`, `Error`, `ErrorKind` and the limits. Never absorbs:
//! the header around an address (`message`), the command around it
//! (`smtp`).
//!
//! An address goes into a header and into an SMTP command, so what is not
//! understood is refused, with its place and the reason. What is taken:
//! - **The local part** is atoms with single dots between them, or one
//!   quoted string (`"john smith"@example.com`), at most 64 bytes with
//!   the quotes and backslashes that it needs (RFC 5321 section
//!   4.5.3.1.1);
//! - **The domain** is labels with single dots between them, each of 1 to
//!   63 bytes (RFC 1035 section 2.3.4): letters, digits and hyphens, with
//!   no hyphen at either end. RFC 5322 would take more here and leaves it
//!   to the other RFCs; RFC 5321 section 4.1.2 has no other characters.
//!   One label is enough (`root@localhost`). A last label of digits alone
//!   is refused, since no host name has one (RFC 1123 section 2.1);
//! - **An IP address** as the domain stands in brackets, `[192.0.2.1]` or
//!   `[IPv6:2001:db8::1]` (RFC 5321 section 4.1.3), and is read by Rust's
//!   standard library: no zeros in front of a number of IPv4, and `::` may
//!   stand for a single group, which is written as `0`. No other kind of
//!   literal is taken;
//! - **The two together** are at most 254 bytes: SMTP's limit for a path
//!   is 256 with its angle brackets (RFC 5321 section 4.5.3.1.3). A domain
//!   can therefore never reach its own limit of 255;
//! - **A name** is words with white space between them, each an atom or a
//!   quoted string. In quotes it may hold anything but control
//!   characters and `=?`, also `,` and `<`, with `\` before a `"` or a
//!   `\`. Its value has no quotes, and one space where words were apart.
//!   An empty name (`"" <user@host>`) is none. A name has at most 1000
//!   bytes, a limit of this crate;
//! - **White space** is spaces and tabs, around an address and between
//!   the words of a name. A tab may also stand in a quoted name;
//! - **Text that is not ASCII** may stand in a name, which `message`
//!   writes as encoded-words. In an address it is refused: that needs the
//!   extension SMTPUTF8 (RFC 6531), which `smtp` does not speak;
//! - **A list** is one to 10,000 of these with commas between them, a
//!   limit of this crate.
//!
//! What RFC 5322 has and is refused here:
//! - Comments in parentheses, which should not be used in an address
//!   (section 3.4) and which SMTP does not have;
//! - Groups (`friends: a@example.com, b@example.com;`), which SMTP does
//!   not have either;
//! - White space beside the `@`, which should not be there (section
//!   3.4.1), and just inside `<` and `>`;
//! - Two words of a name with no white space between them when one is in
//!   quotes, as in `"John "The Boss" Smith"`: the inner quotes were meant
//!   to be part of the name and need a `\`;
//! - The obsolete forms of sections 4.1 and 4.4: a route
//!   (`<@relay.example:user@host>`), a dot in a name without quotes,
//!   white space around the dots of an address, a local part that is
//!   partly in quotes, empty places in a list, and control characters.
//!
//! Refused too:
//! - Control characters, wherever they stand: CR, LF and NUL, and all
//!   others but the tab, which a local part cannot have in its quotes
//!   (RFC 5321 section 4.1.2);
//! - The empty address `<>`, which SMTP has for bounces: this crate sends
//!   none;
//! - An encoded-word (RFC 2047), which is taken to be any text with `=?`
//!   in it: no name and no local part has `=?`, in quotes or not. Outside
//!   quotes a name may be one, but nothing here decodes it, so the name
//!   would be its code. In quotes and in an address it must not be (RFC
//!   2047 section 5), and a program that decodes it there would read
//!   another name or address than this one. Give the name itself;
//! - `postmaster` with no domain, which RFC 5321 would let a recipient be.
//!
//! The properties kept, tested in `tests/address.rs`:
//! - What `Display` writes is read back as the same mailbox;
//! - `Mailbox::address` has a quoted string only where the local part
//!   needs one, and is an address of RFC 5321 as well;
//! - The place in an error is a byte offset at the start of a character,
//!   or the end of the text;
//! - No text panics, and a text is read in one pass. The test reads texts
//!   of 200,000 bytes, which would take minutes if reading began again
//!   for each byte; nothing measures the time.

use crate::encoding::escape_quoted;
use std::fmt;
use std::net::{Ipv4Addr, Ipv6Addr};

/// The most bytes of a local part, as `Mailbox::address` writes it: with
/// quotes and backslashes where it needs them (RFC 5321 section
/// 4.5.3.1.1).
pub const MAX_LOCAL_PART: usize = 64;

/// The most bytes of an address, `user@host`: a path has at most 256 with
/// its `<` and `>` (RFC 5321 section 4.5.3.1.3).
pub const MAX_ADDRESS: usize = 254;

/// The most bytes of a name, without its quotes and the backslashes in
/// them: a limit of this crate.
pub const MAX_NAME: usize = 1000;

/// The most addresses of a list: a limit of this crate.
pub const MAX_LIST: usize = 10_000;

/// The most bytes of one label of a domain (RFC 1035 section 2.3.4).
const MAX_LABEL: usize = 63;

/// An address, with or without a name. It was checked when it was read.
///
/// `Display` writes it for a header, `"Name" <user@host>` or `user@host`,
/// with the name in quotes and not encoded: `message` does that.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mailbox {
    name: Option<String>,
    local: String,
    domain: String,
}

/// Why a text is not an address, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    /// The byte offset in the text that was given, counted from 0. It is
    /// the text's length when more had to follow there.
    pub at: usize,
    pub kind: ErrorKind,
}

/// What is wrong with an address. `Display` says it in a sentence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// No address where one has to be: an empty text, `<>`, or an empty
    /// place in a list.
    Empty,
    /// An address without an `@`. The place is where the address stops:
    /// the end of the text, the comma after an entry of a list, or the
    /// `>`.
    NoAt,
    /// Nothing is before the `@`.
    NoLocalPart,
    /// Nothing that can be a domain is right after the `@`.
    NoDomain,
    /// A second `@`.
    SecondAt,
    /// A dot at the start or the end of a local part or a domain, or two
    /// dots with nothing between them.
    Dot,
    /// White space before the `@`, or somewhere between `<` and `>`.
    Space,
    /// A character in a domain that no host name has, or a label that is
    /// too long or has a hyphen at an end.
    Label,
    /// A domain whose last label is a number, as in an IPv4 address without
    /// brackets, or brackets that hold no IP address.
    Literal,
    /// A character that is not ASCII, in an address.
    NotAscii,
    /// The local part is longer than `MAX_LOCAL_PART`. The place is its
    /// start.
    LocalPartTooLong,
    /// The address is longer than `MAX_ADDRESS`. The place is its start.
    AddressTooLong,
    /// The name is longer than `MAX_NAME`. The place is its start.
    NameTooLong,
    /// The list has more than `MAX_LIST` addresses. The place is the
    /// start of the first one too many.
    ListTooLong,
    /// An address after a name without a `<` before it.
    NoOpeningBracket,
    /// A name that is an address itself, without quotes. The place is its
    /// `@`.
    AtInName,
    /// A `<` whose `>` is missing. The place is where that should be.
    NoClosingBracket,
    /// A quote that is never closed. The place is the quote.
    UnclosedQuote,
    /// A word of a name that touches a quoted one.
    QuoteInWord,
    /// Something after an address, where only a comma or the end can be.
    AfterAddress,
    /// A comma after an address where only one can be.
    SecondAddress,
    /// A comment.
    Comment,
    /// The colon of a group.
    Group,
    /// An encoded-word (RFC 2047) in a name or a local part, or what looks
    /// like the start of one: `=?`. The place is the `=`, or the start of
    /// the quoted string or of the local part that has it.
    EncodedWord,
    /// A control character other than a tab, or a tab in a local part.
    Control,
    /// A character that can only be there in quotes, such as `;` or `\`.
    Character,
    /// Obsolete: a dot in a name without quotes. White space after a dot of
    /// an address looks the same, up to the `@`.
    DotInName,
    /// Obsolete: a route before an address.
    Route,
    /// A local part that is partly in quotes, which is obsolete at best.
    PartlyQuoted,
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ErrorKind::Empty => "an address is missing here",
            ErrorKind::NoAt => "the address before this place has no `@` (a name with a comma in it needs quotes)",
            ErrorKind::NoLocalPart => "nothing is before the `@`",
            ErrorKind::NoDomain => "a domain has to come right after the `@`",
            ErrorKind::SecondAt => "an address has only one `@`",
            ErrorKind::Dot => "a dot of an address has to have something on both sides that is no dot",
            ErrorKind::Space => "an address has no white space in it, and none between it and its `<` and `>`",
            ErrorKind::Label => {
                "a domain has letters, digits and hyphens between its dots, at most 63, and no hyphen beside a dot or an end"
            }
            ErrorKind::Literal => {
                "an IP address as a domain is written [192.0.2.1] or [IPv6:2001:db8::1], and no other domain ends in a number"
            }
            ErrorKind::NotAscii => "only a name can have this character, an address is ASCII",
            ErrorKind::LocalPartTooLong => "what is before the `@` is longer than 64 bytes",
            ErrorKind::AddressTooLong => "the address is longer than 254 bytes",
            ErrorKind::NameTooLong => "the name is longer than 1000 bytes",
            ErrorKind::ListTooLong => "the list has more than 10000 addresses",
            ErrorKind::NoOpeningBracket => "an address after a name goes between `<` and `>`",
            ErrorKind::AtInName => "a name with an `@` in it needs quotes",
            ErrorKind::NoClosingBracket => "the address has to end here with a `>`",
            ErrorKind::UnclosedQuote => "this quote is never closed",
            ErrorKind::QuoteInWord => {
                "white space is missing between this and the word before it (a quote inside quotes is written `\\\"`)"
            }
            ErrorKind::AfterAddress => "the address ended before this (a comma goes between two addresses)",
            ErrorKind::SecondAddress => "only one address can be here (a name with a comma in it needs quotes)",
            ErrorKind::Comment => "comments in parentheses are not taken (a name goes before the address, in quotes when it has a parenthesis)",
            ErrorKind::Group => "nothing with a colon goes before an address, and groups of addresses are not taken",
            ErrorKind::EncodedWord => "`=?` starts an encoded-word, which is not taken, not even in quotes: give the name itself",
            ErrorKind::Control => "a control character",
            ErrorKind::Character => "this character can only be here in quotes",
            ErrorKind::DotInName => {
                "a name with a dot in it needs quotes, and an address has no white space around its dots (both are obsolete)"
            }
            ErrorKind::Route => "a route before the address is an obsolete form",
            ErrorKind::PartlyQuoted => "what is before the `@` is in quotes as a whole or not at all (quotes around a part of it are obsolete)",
        })
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "byte {}: {}", self.at, self.kind)
    }
}

impl std::error::Error for Error {}

impl Mailbox {
    /// Reads one address, `user@host`, `<user@host>` or
    /// `Name <user@host>`, with white space around it or none.
    pub fn parse(text: &str) -> Result<Mailbox, Error> {
        let mut parser = Parser::new(text)?;
        let mailbox = parser.mailbox()?;
        match parser.peek() {
            None => Ok(mailbox),
            Some(b',') => Err(parser.error(ErrorKind::SecondAddress)),
            Some(_) => Err(parser.unexpected(ErrorKind::AfterAddress)),
        }
    }

    /// Reads addresses with commas between them, at least one. A comma in
    /// a quoted name is part of the name.
    pub fn parse_list(text: &str) -> Result<Vec<Mailbox>, Error> {
        let mut parser = Parser::new(text)?;
        let mut list = Vec::new();
        loop {
            parser.skip_space();
            if list.len() == MAX_LIST {
                return Err(parser.error(ErrorKind::ListTooLong));
            }
            list.push(parser.mailbox()?);
            match parser.peek() {
                None => return Ok(list),
                Some(b',') => parser.at += 1,
                Some(_) => return Err(parser.unexpected(ErrorKind::AfterAddress)),
            }
        }
    }

    /// The name, without quotes and the backslashes in them.
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// What is before the `@`, without quotes and the backslashes in them.
    pub fn local_part(&self) -> &str {
        &self.local
    }

    /// What is after the `@`: a host name, in the letter case it was given
    /// in, or an IP address in brackets.
    pub fn domain(&self) -> &str {
        &self.domain
    }

    /// The address alone, `user@host`, as `Client::send` takes it. The
    /// local part is in quotes only when it needs them. One that has a
    /// space, `<` or `>` in its quotes is an address, and `Client::send`
    /// refuses it all the same.
    pub fn address(&self) -> String {
        format!("{}@{}", written_local_part(&self.local), self.domain)
    }
}

impl fmt::Display for Mailbox {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.name {
            Some(name) => write!(f, "\"{}\" <{}>", escape_quoted(name), self.address()),
            None => f.write_str(&self.address()),
        }
    }
}

/// `local` as it stands before an `@`: as it is when it is atoms with
/// single dots between them, else in quotes. RFC 5321 section 4.1.2 asks
/// for as little quoting as possible.
fn written_local_part(local: &str) -> String {
    if local.split('.').all(|atom| !atom.is_empty() && atom.bytes().all(is_atext)) {
        local.to_string()
    } else {
        format!("\"{}\"", escape_quoted(local))
    }
}

/// The characters of an atom (RFC 5322 section 3.2.3).
fn is_atext(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"!#$%&'*+-/=?^_`{|}~".contains(&byte)
}

/// What stands outside quotes in a word or a domain: atoms, the dots
/// between them, and text that is not ASCII. Where a dot or such text may
/// not be is for the caller to say.
fn in_run(byte: u8) -> bool {
    is_atext(byte) || byte == b'.' || !byte.is_ascii()
}

/// The place of the first dot in `run` that is at its start, at its end or
/// right after another one.
fn misplaced_dot(run: &str) -> Option<usize> {
    let bytes = run.as_bytes();
    (0..bytes.len()).find(|&i| bytes[i] == b'.' && (i == 0 || i + 1 == bytes.len() || bytes[i - 1] == b'.'))
}

/// The place of the first byte that `label`, a part of a domain, cannot
/// have there: letters, digits and inner hyphens are allowed (RFC 5321
/// section 4.1.2), up to 63.
fn misplaced_in_label(label: &str) -> Option<usize> {
    label.bytes().enumerate().position(|(i, byte)| {
        let inner_hyphen = byte == b'-' && i != 0 && i + 1 != label.len();
        i >= MAX_LABEL || !(byte.is_ascii_alphanumeric() || inner_hyphen)
    })
}

/// A word of a name, or a local part: everything up to white space or to a
/// character that is in neither.
struct Word {
    /// Its text, without quotes and the backslashes in them.
    text: String,
    /// The first thing in it that a name cannot have. A local part may, so
    /// it is an error only once this is known to be a name.
    not_in_name: Option<Error>,
}

/// Reads a text from its start to its end. Only the first word of an
/// address is read twice, when an `@` follows it. `at` is always the start
/// of a character or the end of the text.
struct Parser<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Parser<'a> {
    /// Refuses control characters before anything else is read, so that no
    /// part of an address can hold one. The tab is left for the rules
    /// below, since it is white space.
    fn new(text: &'a str) -> Result<Parser<'a>, Error> {
        match text.find(|c: char| c.is_control() && c != '\t') {
            Some(at) => Err(Error { at, kind: ErrorKind::Control }),
            None => Ok(Parser { text, at: 0 }),
        }
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    /// An error at the place that was reached.
    fn error(&self, kind: ErrorKind) -> Error {
        Error { at: self.at, kind }
    }

    /// The error for the next byte, which no rule takes here: `kind`,
    /// unless the byte itself says what was meant.
    fn unexpected(&self, kind: ErrorKind) -> Error {
        self.error(match self.peek() {
            Some(b'(') => ErrorKind::Comment,
            Some(b'@') => ErrorKind::SecondAt,
            _ => kind,
        })
    }

    fn skip_space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t')) {
            self.at += 1;
        }
    }

    /// One address with the white space around it (`mailbox` in RFC 5322
    /// section 3.4), up to whatever comes after it.
    fn mailbox(&mut self) -> Result<Mailbox, Error> {
        self.skip_space();
        let start = self.at;
        let mut name = String::new();
        loop {
            let word_start = self.at;
            let Some(word) = self.word()? else { break };
            let word_end = self.at;
            if self.peek() == Some(b'@') {
                if word_start != start {
                    return Err(Error { at: word_start, kind: ErrorKind::NoOpeningBracket });
                }
                // It was no name, but a local part.
                self.at = start;
                let (local, domain) = self.addr_spec()?;
                self.skip_space();
                if self.peek() == Some(b'<') {
                    return Err(Error { at: word_end, kind: ErrorKind::AtInName });
                }
                return Ok(Mailbox { name: None, local, domain });
            }
            self.skip_space();
            match (self.peek(), word.not_in_name) {
                (Some(b'@'), _) => return Err(Error { at: word_end, kind: ErrorKind::Space }),
                (Some(next), Some(error)) if matches!(next, b'<' | b'"') || in_run(next) => return Err(error),
                _ => {}
            }
            if word_start != start {
                name.push(' ');
            }
            name.push_str(&word.text);
        }
        let named = self.at != start;
        match self.peek() {
            Some(b'<') if name.len() > MAX_NAME => Err(Error { at: start, kind: ErrorKind::NameTooLong }),
            Some(b'<') => {
                let (local, domain) = self.angle_addr()?;
                self.skip_space();
                Ok(Mailbox { name: Some(name).filter(|name| !name.is_empty()), local, domain })
            }
            None | Some(b',') => Err(self.error(if named { ErrorKind::NoAt } else { ErrorKind::Empty })),
            Some(b':') if named => Err(self.error(ErrorKind::Group)),
            Some(b'@') => Err(self.error(ErrorKind::NoLocalPart)),
            Some(_) => Err(self.unexpected(ErrorKind::Character)),
        }
    }

    /// The next word, or `None` when the next byte cannot be in one.
    fn word(&mut self) -> Result<Option<Word>, Error> {
        let start = self.at;
        let mut word = Word { text: String::new(), not_in_name: None };
        while let Some(byte) = self.peek() {
            let part = self.at;
            let mut wrong = None;
            if byte == b'"' {
                let quoted = self.quoted()?;
                if quoted.contains("=?") {
                    wrong = Some(Error { at: part, kind: ErrorKind::EncodedWord });
                }
                word.text.push_str(&quoted);
            } else if in_run(byte) {
                let run = self.run();
                wrong = run.char_indices().find_map(|(i, c)| match c {
                    '.' => Some(Error { at: part + i, kind: ErrorKind::DotInName }),
                    '=' if run[i..].starts_with("=?") => Some(Error { at: part + i, kind: ErrorKind::EncodedWord }),
                    _ => None,
                });
                word.text.push_str(run);
            } else {
                break;
            }
            // Two parts touch, and at least one of them is in quotes.
            if part != start {
                wrong = Some(Error { at: part, kind: ErrorKind::QuoteInWord });
            }
            word.not_in_name = word.not_in_name.or(wrong);
        }
        Ok(if self.at == start { None } else { Some(word) })
    }

    /// Everything up to a byte that is not `in_run`, perhaps nothing.
    fn run(&mut self) -> &'a str {
        let start = self.at;
        while self.peek().is_some_and(in_run) {
            self.at += 1;
        }
        &self.text[start..self.at]
    }

    /// A quoted string, from its first quote to its last: its text, where a
    /// backslash quotes the character after it (RFC 5322 section 3.2.4).
    fn quoted(&mut self) -> Result<String, Error> {
        let start = self.at + 1;
        let mut text = String::new();
        let mut escaped = false;
        for (i, c) in self.text[start..].char_indices() {
            match c {
                _ if escaped => {
                    text.push(c);
                    escaped = false;
                }
                '\\' => escaped = true,
                '"' => {
                    self.at = start + i + 1;
                    return Ok(text);
                }
                _ => text.push(c),
            }
        }
        Err(self.error(ErrorKind::UnclosedQuote))
    }

    /// `<user@host>`, from the `<` to the `>`.
    fn angle_addr(&mut self) -> Result<(String, String), Error> {
        self.at += 1;
        let inside = self.text[self.at..].split('>').next().unwrap_or("");
        if inside.starts_with('@') && inside.split_once(':').is_some_and(|(_, address)| address.contains('@')) {
            return Err(self.error(ErrorKind::Route));
        }
        let address = self.addr_spec()?;
        match self.peek() {
            Some(b'>') => {
                self.at += 1;
                Ok(address)
            }
            Some(b' ' | b'\t') => Err(self.error(ErrorKind::Space)),
            _ => Err(self.unexpected(ErrorKind::NoClosingBracket)),
        }
    }

    /// `user@host` (`addr-spec`, RFC 5322 section 3.4.1): the local part,
    /// without its quotes, and the domain.
    fn addr_spec(&mut self) -> Result<(String, String), Error> {
        let start = self.at;
        let local = self.local_part()?;
        match self.peek() {
            Some(b'@') => self.at += 1,
            None | Some(b',' | b'>') => return Err(self.error(ErrorKind::NoAt)),
            Some(b' ' | b'\t') => return Err(self.error(ErrorKind::Space)),
            Some(_) => return Err(self.unexpected(ErrorKind::Character)),
        }
        let domain = self.domain()?;
        if written_local_part(&local).len() + 1 + domain.len() > MAX_ADDRESS {
            return Err(Error { at: start, kind: ErrorKind::AddressTooLong });
        }
        Ok((local, domain))
    }

    fn local_part(&mut self) -> Result<String, Error> {
        let start = self.at;
        let quoted = self.peek() == Some(b'"');
        let local = if quoted { self.quoted()? } else { self.run().to_string() };
        if self.at == start {
            return Err(match self.peek() {
                None | Some(b',' | b'>') => self.error(ErrorKind::Empty),
                Some(b'@') => self.error(ErrorKind::NoLocalPart),
                Some(b' ' | b'\t') => self.error(ErrorKind::Space),
                Some(_) => self.unexpected(ErrorKind::Character),
            });
        }
        if self.peek().is_some_and(|byte| byte == b'"' || in_run(byte)) {
            return Err(self.error(ErrorKind::PartlyQuoted));
        }
        let given = &self.text[start..self.at];
        let wrong = if let Some(at) = given.find(|c: char| !c.is_ascii()) {
            Some((at, ErrorKind::NotAscii))
        } else if let Some(at) = given.find('\t') {
            // SMTP has no control character in an address, and a tab is one.
            Some((at, ErrorKind::Control))
        } else if let Some(at) = misplaced_dot(given).filter(|_| !quoted) {
            Some((at, ErrorKind::Dot))
        } else if local.contains("=?") {
            Some((0, ErrorKind::EncodedWord))
        } else if written_local_part(&local).len() > MAX_LOCAL_PART {
            Some((0, ErrorKind::LocalPartTooLong))
        } else {
            None
        };
        match wrong {
            Some((at, kind)) => Err(Error { at: start + at, kind }),
            None => Ok(local),
        }
    }

    fn domain(&mut self) -> Result<String, Error> {
        if self.peek() == Some(b'[') {
            return self.literal();
        }
        let start = self.at;
        let domain = self.run();
        if domain.is_empty() {
            return Err(self.unexpected(ErrorKind::NoDomain));
        }
        if let Some(at) = domain.find(|c: char| !c.is_ascii()) {
            return Err(Error { at: start + at, kind: ErrorKind::NotAscii });
        }
        if let Some(at) = misplaced_dot(domain) {
            return Err(Error { at: start + at, kind: ErrorKind::Dot });
        }
        let mut label_start = start;
        let mut number = false;
        for label in domain.split('.') {
            if let Some(at) = misplaced_in_label(label) {
                return Err(Error { at: label_start + at, kind: ErrorKind::Label });
            }
            label_start += label.len() + 1;
            number = label.bytes().all(|byte| byte.is_ascii_digit());
        }
        // The last label is a number, which is that of no host name.
        if number {
            return Err(Error { at: start, kind: ErrorKind::Literal });
        }
        Ok(domain.to_string())
    }

    /// An IP address in brackets (RFC 5321 section 4.1.3), written again
    /// from what was read. That RFC has `::` for two or more groups only,
    /// and so writes `Ipv6Addr` it.
    fn literal(&mut self) -> Result<String, Error> {
        let error = self.error(ErrorKind::Literal);
        let Some((inside, _)) = self.text[self.at + 1..].split_once(']') else { return Err(error) };
        self.at += inside.len() + 2;
        let ip = match inside.split_at_checked(5) {
            Some((tag, ip)) if tag.eq_ignore_ascii_case("IPv6:") => ip.parse::<Ipv6Addr>().ok().map(|ip| format!("[IPv6:{ip}]")),
            _ => inside.parse::<Ipv4Addr>().ok().map(|ip| format!("[{ip}]")),
        };
        ip.ok_or(error)
    }
}
