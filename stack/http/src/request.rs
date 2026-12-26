//! Reading a request head: the request line and the headers, up to the
//! blank line.
//!
//! Owns: `parse`, `Request` and the limits on a head.
//! Never absorbs: reading the socket or the body, which is `server`.
//! The properties it keeps, tested in `tests.rs`: a head is accepted only
//! when it is complete and well formed; a head longer than `MAX_HEAD` or
//! with more than `MAX_HEADERS` headers is refused, never cut; a request
//! whose body length is ambiguous (two different `Content-Length`s, a
//! `Content-Length` beside a `Transfer-Encoding`, `Transfer-Encoding` in
//! HTTP/1.0, `chunked` twice or not last) is refused, and a coding other
//! than `chunked` is not supported, so a proxy in front of us and we can
//! never disagree about where the body ends (RFC 9112 section 6.3); an
//! HTTP/1.1 request with no `Host` field, any request with two, and any
//! request whose `Host` value is not a host with an optional port, are
//! refused (RFC 9112 section 3.2). A target in absolute form
//! (`GET http://a/b`) is refused as well, as is `*`: only a path is read, so
//! no `Host` is ever overridden by a target.

use crate::read_head;

/// The longest head we read, blank line included.
pub const MAX_HEAD: usize = 16 * 1024;
/// The most headers one request may carry.
pub const MAX_HEADERS: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    /// The path, without the query: always starts with `/`.
    pub path: String,
    /// What came after `?`, if anything.
    pub query: Option<String>,
    /// `(1, 0)` or `(1, 1)`.
    pub version: (u8, u8),
    /// Names as sent; look them up with `header`, which ignores case.
    pub headers: Vec<(String, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Not a request this crate can read; answer 400.
    Malformed,
    /// The head is longer than `MAX_HEAD` or has too many headers; answer 431.
    TooLarge,
    /// An HTTP version other than 1.0 or 1.1; answer 505.
    Version,
    /// A transfer coding other than `chunked`; answer 501 (RFC 9112 section 6.1).
    Unsupported,
}

/// Where a request's body ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Framing {
    /// This many bytes follow the head (0 with no `Content-Length`).
    Length(usize),
    /// The body is chunked: read it with `chunked::Decoder`.
    Chunked,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Parsed {
    /// The head, and how many bytes of the input it took.
    Done(Request, usize),
    /// No blank line yet: read more and call again.
    Incomplete,
}

/// Reads the head at the start of `input`.
///
/// The head is read by `read_head::read`, which is proved against the grammar of `rattle/examples/http`: what it takes, the
/// grammar reads the same way. `parse_by_lines` is the older reader of the same head, line by line. It tells why a head is
/// refused (so every refusal is the one it always was) and is the oracle of the tests; it never makes a request.
pub fn parse(input: &[u8]) -> Result<Parsed, Refused> {
    let end = match find_blank_line(input) {
        Some(end) => end,
        None if input.len() >= MAX_HEAD => return Err(Refused::TooLarge),
        None => return Ok(Parsed::Incomplete),
    };
    if end > MAX_HEAD {
        return Err(Refused::TooLarge);
    }
    let head = std::str::from_utf8(&input[..end - 4]).map_err(|_| Refused::Malformed)?;
    let Some(read) = read_head::read(&input[..end], MAX_HEADERS) else {
        return match parse_by_lines(input) {
            Err(refused) => Err(refused),
            Ok(_) => Err(Refused::Malformed),
        };
    };
    let target = &head[read.target_start..read.target_end];
    let (path, query) = match target.split_once('?') {
        Some((path, query)) => (path.to_string(), Some(query.to_string())),
        None => (target.to_string(), None),
    };
    let headers = read
        .fields
        .iter()
        .map(|line| (head[line.start..line.name_end].to_string(), head[line.value_start..line.value_end].to_string()))
        .collect();
    let version = (read.major, read.minor);
    let request = Request { method: head[..read.method_end].to_string(), path, query, version, headers };
    request.framing()?;
    Ok(Parsed::Done(request, read.used))
}

/// The head read line by line: what `parse` was before `read_head::read`. See `parse`.
pub(crate) fn parse_by_lines(input: &[u8]) -> Result<Parsed, Refused> {
    let end = match find_blank_line(input) {
        Some(end) => end,
        None if input.len() >= MAX_HEAD => return Err(Refused::TooLarge),
        None => return Ok(Parsed::Incomplete),
    };
    if end > MAX_HEAD {
        return Err(Refused::TooLarge);
    }
    let head = std::str::from_utf8(&input[..end - 4]).map_err(|_| Refused::Malformed)?;
    let mut lines = head.split("\r\n");
    let (method, target, version) = request_line(lines.next().unwrap_or(""))?;
    let mut headers = Vec::new();
    for line in lines {
        if headers.len() == MAX_HEADERS {
            return Err(Refused::TooLarge);
        }
        headers.push(header_line(line)?);
    }
    let (path, query) = match target.split_once('?') {
        Some((path, query)) => (path.to_string(), Some(query.to_string())),
        None => (target.to_string(), None),
    };
    let request = Request { method: method.to_string(), path, query, version, headers };
    request.framing()?;
    request.check_host()?;
    Ok(Parsed::Done(request, end))
}

impl Request {
    /// The first header named `name`, ignoring case.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    /// Whether the connection ends after this request: it is HTTP/1.0 (we
    /// never keep those) or some `Connection` field lists `close`, in any
    /// case, among others (RFC 9110 section 7.6.1).
    pub fn wants_close(&self) -> bool {
        self.version == (1, 0)
            || self.headers.iter().any(|(name, value)| {
                name.eq_ignore_ascii_case("connection")
                    && value.split(',').any(|item| item.trim_matches(|c| c == ' ' || c == '\t').eq_ignore_ascii_case("close"))
            })
    }

    /// Whether the client waits for `100 Continue` before it sends the body:
    /// an HTTP/1.1 request whose `Expect` fields list `100-continue`, in any
    /// case (RFC 9110 section 10.1.1). HTTP/1.0 has no interim answers, so
    /// there the field is ignored, as that section requires.
    pub fn expects_continue(&self) -> bool {
        self.version == (1, 1)
            && self.headers.iter().any(|(name, value)| {
                name.eq_ignore_ascii_case("expect")
                    && value.split(',').any(|item| item.trim_matches(|c| c == ' ' || c == '\t').eq_ignore_ascii_case("100-continue"))
            })
    }

    /// RFC 9112 section 3.2: a server must answer 400 to an HTTP/1.1 request
    /// with no `Host` field, to any request with more than one, and to any
    /// request whose `Host` value is invalid. HTTP/1.0 may leave it out.
    ///
    /// The value is `uri-host [ ":" port ]` (RFC 9110 section 7.2), and may
    /// be empty. Stricter than RFC 3986 section 3.2.2 on purpose, as the
    /// grammar in `rattle/examples/http` is (`Host.antt`): a name is letters,
    /// digits and `- . _ ~`, with no percent escapes and no sub-delimiters,
    /// which fits every DNS name and IPv4 address and leaves out the bytes
    /// (`@ , ; \ %`, blanks) that host confusion attacks rely on. An
    /// IP-literal is `[`, hex digits, `:` and `.`, then `]`; its groups are
    /// not checked, and IPvFuture is refused.
    fn check_host(&self) -> Result<(), Refused> {
        let mut hosts = self.headers.iter().filter(|(n, _)| n.eq_ignore_ascii_case("host"));
        match (hosts.next(), hosts.next()) {
            (None, _) if self.version == (1, 1) => Err(Refused::Malformed),
            (None, _) => Ok(()),
            (Some((_, value)), None) if is_host_value(value.as_bytes()) => Ok(()),
            _ => Err(Refused::Malformed),
        }
    }

    /// How the body ends (RFC 9112 section 6.3). `Transfer-Encoding` is
    /// taken only as one `chunked` in one field line, in HTTP/1.1, with no
    /// `Content-Length`; each way to smuggle a second reading is refused.
    pub fn framing(&self) -> Result<Framing, Refused> {
        let mut codings = Vec::new();
        for (name, value) in &self.headers {
            if name.eq_ignore_ascii_case("transfer-encoding") {
                codings.extend(value.split(',').map(|c| c.trim_matches(|c| c == ' ' || c == '\t')));
            }
        }
        if codings.is_empty() {
            return self.content_length().map(Framing::Length);
        }
        // Not allowed in HTTP/1.0, and a length beside it is a request that a
        // proxy may read the other way (section 6.1).
        if self.version == (1, 0) || self.header("content-length").is_some() {
            return Err(Refused::Malformed);
        }
        let chunked = |c: &str| c.eq_ignore_ascii_case("chunked");
        // An empty item, or `chunked` not last (so also `chunked` twice; section 6.3).
        if codings.iter().any(|c| c.is_empty())
            || codings.iter().position(|c| chunked(c)).is_some_and(|i| i + 1 != codings.len())
        {
            return Err(Refused::Malformed);
        }
        match codings.as_slice() {
            [only] if chunked(only) => Ok(Framing::Chunked),
            _ => Err(Refused::Unsupported),
        }
    }

    /// How many body bytes `Content-Length` promises: 0 with none.
    fn content_length(&self) -> Result<usize, Refused> {
        let mut length = None;
        for (name, value) in &self.headers {
            if !name.eq_ignore_ascii_case("content-length") {
                continue;
            }
            if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                return Err(Refused::Malformed);
            }
            let n: usize = value.parse().map_err(|_| Refused::Malformed)?;
            if length.is_some_and(|l| l != n) {
                return Err(Refused::Malformed);
            }
            length = Some(n);
        }
        Ok(length.unwrap_or(0))
    }
}

fn find_blank_line(input: &[u8]) -> Option<usize> {
    input.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4)
}

/// RFC 9110 `token` characters, used by methods and header names.
pub(crate) fn is_token(s: &str) -> bool {
    !s.is_empty()
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

/// `Host = uri-host [ ":" port ]`, as `check_host` reads it. Public for `server`, which holds HTTP/2 to the same rule.
pub fn is_host_value(value: &[u8]) -> bool {
    let is_name = |b: &u8| b.is_ascii_alphanumeric() || b"-._~".contains(b);
    let is_address = |b: &u8| b.is_ascii_hexdigit() || *b == b':' || *b == b'.';
    // `[:digits]` or nothing; the port may be empty (`port = *DIGIT`).
    let is_port_part = |rest: &[u8]| rest.is_empty() || (rest[0] == b':' && rest[1..].iter().all(u8::is_ascii_digit));
    match value.first() {
        None => true,
        Some(b'[') => {
            let inner = value[1..].iter().take_while(|b| is_address(b)).count();
            inner > 0 && value.get(inner + 1) == Some(&b']') && is_port_part(&value[inner + 2..])
        }
        Some(_) => is_port_part(&value[value.iter().take_while(|b| is_name(b)).count()..]),
    }
}

fn request_line(line: &str) -> Result<(&str, &str, (u8, u8)), Refused> {
    let mut parts = line.split(' ');
    let (Some(method), Some(target), Some(version), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(Refused::Malformed);
    };
    // The target is visible ASCII (RFC 3986), as the grammar has it: no byte from 0x7f up.
    if !is_token(method) || !target.starts_with('/') || target.bytes().any(|b| b <= b' ' || b >= 0x7f) {
        return Err(Refused::Malformed);
    }
    let version = match version {
        "HTTP/1.1" => (1, 1),
        "HTTP/1.0" => (1, 0),
        v if v.starts_with("HTTP/") => return Err(Refused::Version),
        _ => return Err(Refused::Malformed),
    };
    Ok((method, target, version))
}

fn header_line(line: &str) -> Result<(String, String), Refused> {
    // A name with no colon, or a line folded onto the last one (it starts
    // with a space), is refused: RFC 9112 section 5.2.
    let (name, value) = line.split_once(':').ok_or(Refused::Malformed)?;
    if !is_token(name) {
        return Err(Refused::Malformed);
    }
    let value = value.trim_matches(|c| c == ' ' || c == '\t');
    if value.bytes().any(|b| (b < b' ' && b != b'\t') || b == 0x7f) {
        return Err(Refused::Malformed);
    }
    Ok((name.to_string(), value.to_string()))
}
