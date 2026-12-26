//! One request of an event, answered by the app in memory.
//!
//! Owns: checking every field before it becomes a request line or a header,
//! and reading the app's answer back.
//! Never absorbs: the shape of any one cloud's event.

use crate::event::BadEvent;
use client::Options;
use http::response::Response;
use http::router::Router;
use server::{Call, Handler};
use std::io::{self, Cursor, Read, Write};

/// The largest answer that is read back: the least that the clouds take from
/// a function (Lambda's 6 MB).
const MAX_ANSWER: usize = 6 * 1024 * 1024;

/// A request head whose fields are all safe to write.
pub struct Request {
    method: String,
    head: String,
    has_host: bool,
}

impl Request {
    pub fn new(method: &str, target: &str) -> Result<Request, BadEvent> {
        if method.is_empty() || !method.bytes().all(is_token) {
            return Err(BadEvent::Unsafe("method"));
        }
        if !target.starts_with('/') || !target.bytes().all(is_target) {
            return Err(BadEvent::Unsafe("target"));
        }
        Ok(Request { method: method.to_owned(), head: format!("{method} {target} HTTP/1.1\r\n"), has_host: false })
    }

    pub fn header(&mut self, name: &str, value: &str) -> Result<(), BadEvent> {
        if name.is_empty() || !name.bytes().all(is_token) {
            return Err(BadEvent::Unsafe("header name"));
        }
        if !value.bytes().all(is_field_byte) {
            return Err(BadEvent::Unsafe("header value"));
        }
        // The body's own length and this one exchange's framing are ours to
        // say, never the client's. The body is here, so `Expect` is met.
        match name.to_ascii_lowercase().as_str() {
            "content-length" | "transfer-encoding" | "connection" | "keep-alive" | "te" | "upgrade" | "expect" => return Ok(()),
            "host" => self.has_host = true,
            _ => {}
        }
        self.head.push_str(&format!("{name}: {value}\r\n"));
        Ok(())
    }

    /// The app's answer to this head with `body`.
    pub fn answer(mut self, body: &[u8], router: &Router<Handler>) -> Result<client::Response, BadEvent> {
        if !self.has_host {
            self.head.push_str("Host: function\r\n");
        }
        self.head.push_str(&format!("Content-Length: {}\r\nConnection: close\r\n\r\n", body.len()));
        let mut bytes = self.head.into_bytes();
        bytes.extend_from_slice(body);
        let mut pipe = Pipe { input: Cursor::new(bytes), output: Vec::new() };
        server::handle(&mut pipe, router).map_err(|_| BadEvent::NoAnswer)?;
        let options = Options { max_body: MAX_ANSWER, ..Options::default() };
        client::receive(&mut Cursor::new(pipe.output), &self.method, &options).map_err(|_| BadEvent::NoAnswer)
    }

    /// The same as a response to send on, without the headers of this one exchange.
    pub fn respond(self, body: &[u8], router: &Router<Handler>) -> Result<Response, BadEvent> {
        let answer = self.answer(body, router)?;
        let mut response = Response::new(answer.status);
        for (name, value) in answer.headers.iter().filter(|(name, _)| !is_framing(name)) {
            response = response.header(name, value).map_err(|_| BadEvent::NoAnswer)?;
        }
        response.body = answer.body;
        Ok(response)
    }
}

/// The path and query of `url`, which may be a whole URL or start at its path.
pub fn target_of(url: &str) -> String {
    let rest = match url.split_once("://") {
        Some((scheme, rest)) if !scheme.contains(['/', '?']) => &rest[rest.find(['/', '?']).unwrap_or(rest.len())..],
        _ => url,
    };
    if rest.is_empty() || rest.starts_with('?') { format!("/{rest}") } else { rest.to_owned() }
}

/// The app's answer to the platform's own request, unchanged.
pub fn unchanged(call: &Call, router: &Router<Handler>) -> Result<Response, BadEvent> {
    let query = call.request.query.as_ref().map_or(String::new(), |query| format!("?{query}"));
    let mut request = Request::new(&call.request.method, &format!("{}{query}", call.request.path))?;
    for (name, value) in &call.request.headers {
        request.header(name, value)?;
    }
    request.respond(call.body, router)
}

/// What the platform is told of an event that never reached the app.
pub fn refusal(bad: &BadEvent) -> Response {
    let status = if *bad == BadEvent::NoAnswer { 500 } else { 400 };
    Response::text(status, &format!("bad event: {bad:?}"))
}

/// Whether `name` is about one connection, not about the answer.
pub fn is_framing(name: &str) -> bool {
    ["connection", "keep-alive", "transfer-encoding", "content-length"].iter().any(|framing| name.eq_ignore_ascii_case(framing))
}

/// A token (RFC 9110 section 5.6.2): a method or a field name.
pub fn is_token(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

/// A byte of a request target: visible ASCII, so no blank and no line end.
pub fn is_target(b: u8) -> bool {
    b.is_ascii_graphic()
}

/// A byte of a field value: anything but a control character other than tab.
pub fn is_field_byte(b: u8) -> bool {
    b == b'\t' || (b' '..=b'~').contains(&b) || b >= 0x80
}

/// The request in, the answer out, for `server::handle`.
struct Pipe {
    input: Cursor<Vec<u8>>,
    output: Vec<u8>,
}

impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.input.read(buf)
    }
}

impl Write for Pipe {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.output.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
