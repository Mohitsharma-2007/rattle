//! The opening handshake. The server's side (RFC 6455 section 4.2): read
//! the client's request, and write the answer that switches protocols. The
//! client's side (section 4.1, `Opening`): write the request, and check the
//! answer before a frame is read.
//!
//! Owns: `accept`, `Handshake`, `Refusal` and `Opening`.
//! Never absorbs: the socket, or the decision about `Origin`, which only the
//! caller can make. After the answer is written the connection carries
//! frames: that is `connection`.
//! The properties it keeps, tested in `tests.rs`, are the conditions of
//! section 4.2.1, each refused on its own: a `GET`, HTTP/1.1 or higher, with
//! no body; a `Host`; an `Upgrade` list that has `websocket` and a
//! `Connection` list that has `upgrade`, in any case and in any of the
//! header lines; one `Sec-WebSocket-Key` that is base64 of 16 bytes (in its
//! one canonical spelling, so that two keys are never equal bytes); one
//! `Sec-WebSocket-Version` of 13, and for any other well formed number an
//! answer of 426 that names 13 (section 4.4); at most one `Origin`; a
//! `Sec-WebSocket-Protocol` that is a list of tokens, of which the first the
//! client prefers and the caller supports is chosen, or none; a
//! `Sec-WebSocket-Extensions` that is a well formed list, which is ignored
//! unless `accept_deflate` is used, and then `permessage-deflate` is
//! negotiated when one of the offers of it is acceptable: no parameter
//! other than the four of RFC 7692, none twice, none with a bad value, and
//! `server_max_window_bits` only as 15. The offers of one extension are
//! alternatives, so the first acceptable one is taken and the others are
//! passed over (section 7.1.3). The answer carries both no-context-takeover
//! flags whether the offer did or not (sections 7.1.1.1 and 7.1.1.2), so
//! the plain offers of the browsers are accepted.
//! The accept value is the base64 of the SHA-1 of the key and a fixed
//! string, as in the RFC's example. On the client's side: the request
//! carries every field section 4.1 asks for and nothing the caller gives
//! can split it or replace one of them; an answer is taken only when it is
//! a 101 that names websocket and upgrade, answers our key, agrees to the
//! extension offered (or names no extension when none was offered) and has
//! at most one subprotocol of ours.
//!
//! Over HTTP/2 the handshake is another request (RFC 8441 section 4): a
//! `CONNECT` whose `:protocol` is `websocket`. A caller that speaks HTTP/2
//! hands it over as a `Request` whose method is `CONNECT` and that has one
//! field named `:protocol` (a name that no HTTP/1.1 request can carry, since
//! it is not a token). Such a request has no `Upgrade`, `Connection` or
//! `Sec-WebSocket-Key` (section 5): those three conditions are left out, and
//! every other one is the same code. Its answer is a `101` without
//! `Upgrade`, `Connection` and `Sec-WebSocket-Accept`, which the caller
//! sends as the `200` that HTTP/2 has in its place.

use crate::base64;
use crate::sha1::sha1;
use http::request::{Framing, Request};
use http::response::{BadHeader, Response};

/// The string that the key is joined with, to make the accept value (section 4.2.2).
const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// The one version of the protocol that this crate speaks.
pub const VERSION: &str = "13";

/// The name of the field that says a `CONNECT` of HTTP/2 is a handshake
/// (RFC 8441 section 4), when its value is `websocket`.
const PROTOCOL: &str = ":protocol";

/// Why a handshake was refused, and so the answer to send instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A method other than `GET`: answer 405 with `Allow: GET`.
    NotGet,
    /// The request is not a WebSocket handshake that section 4.2.1 describes:
    /// answer 400. The text says which condition failed.
    Malformed(&'static str),
    /// A version other than 13: answer 426 with `Sec-WebSocket-Version: 13`
    /// (section 4.4), and the `Upgrade` that a 426 carries.
    Version,
    /// The caller does not accept the `Origin`: answer 403.
    Forbidden,
}

impl Refusal {
    pub fn status(&self) -> u16 {
        match self {
            Refusal::NotGet => 405,
            Refusal::Malformed(_) => 400,
            Refusal::Version => 426,
            Refusal::Forbidden => 403,
        }
    }

    /// The answer to send: a short plain text, and the headers that the
    /// status asks for.
    pub fn response(&self) -> Response {
        let text = match self {
            Refusal::NotGet => "a WebSocket handshake is a GET",
            Refusal::Malformed(why) => *why,
            Refusal::Version => "this server speaks WebSocket version 13",
            Refusal::Forbidden => "this origin may not connect",
        };
        let response = Response::text(self.status(), text);
        let extra = match self {
            Refusal::NotGet => response.clone().header("Allow", "GET"),
            // A 426 has to say which protocol to upgrade to (RFC 9110 section 15.5.22),
            // and an `Upgrade` has to come with its `Connection` option (section 7.8).
            Refusal::Version => response
                .clone()
                .header("Sec-WebSocket-Version", VERSION)
                .and_then(|r| r.header("Upgrade", "websocket"))
                .and_then(|r| r.header("Connection", "Upgrade")),
            _ => Ok(response.clone()),
        };
        extra.unwrap_or(response)
    }
}

/// A handshake that section 4.2.1 accepts, not yet answered.
///
/// Before sending `response`, look at `origin`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Handshake {
    /// The `Sec-WebSocket-Accept` value. None for the `CONNECT` of HTTP/2,
    /// which has no key to answer.
    accept: Option<String>,
    origin: Option<String>,
    offered: Vec<String>,
    protocol: Option<String>,
    /// The `Sec-WebSocket-Extensions` value the server agrees to, if any.
    extensions: Option<String>,
}

impl Handshake {
    /// The `Origin` header of the request, exactly as sent, or `None` if
    /// there was none. **The caller has to check it** before it calls
    /// `response`, or this server takes a connection from any web page.
    ///
    /// A browser does not apply the same-origin policy to a WebSocket: a
    /// script on any page, say `https://evil.example`, may open a socket to
    /// `wss://your.server/`, and the browser sends your cookies along with the
    /// handshake. Without a check of `Origin`, that page talks to your server
    /// as the signed-in user and reads the answers: cross-site WebSocket
    /// hijacking. `Origin` is the one thing the server has to tell a page it
    /// trusts from one it does not, and the browser sets it, so a page cannot
    /// forge it (RFC 6455 sections 4.2.2 and 10.2).
    ///
    /// `None` means the client is not a browser (section 4.2.1): it cannot be
    /// a hijacked browser, but it can send any `Origin` it likes, so `Origin`
    /// protects against browsers only (section 10.1). The value `null` is
    /// sent by pages with no real origin, such as sandboxed frames and local
    /// files: allow it only on purpose.
    pub fn origin(&self) -> Option<&str> {
        self.origin.as_deref()
    }

    /// Whether the origin is one of `allowed`, such as
    /// `"https://app.example.com"` (scheme, host and port, with no path),
    /// compared without regard to case. No `Origin`, or `null`, is not
    /// allowed here; handle those on purpose with `origin`.
    pub fn origin_is_one_of(&self, allowed: &[&str]) -> bool {
        self.origin.as_deref().is_some_and(|origin| allowed.iter().any(|a| a.eq_ignore_ascii_case(origin)))
    }

    /// The subprotocols that the client offered, in its order of preference.
    pub fn offered_protocols(&self) -> &[String] {
        &self.offered
    }

    /// The subprotocol chosen from the ones the caller supports, if the
    /// client offered any of them.
    pub fn protocol(&self) -> Option<&str> {
        self.protocol.as_deref()
    }

    /// Whether `permessage-deflate` was negotiated for this connection.
    pub fn deflate(&self) -> bool {
        self.extensions.is_some()
    }

    /// The `101` answer that completes the handshake. Once it is written the
    /// connection carries frames. For the `CONNECT` of HTTP/2 it has no
    /// `Upgrade`, `Connection` or `Sec-WebSocket-Accept` (RFC 8441 section
    /// 5), and the server sends it with the status 200.
    pub fn response(&self) -> Response {
        let built = || -> Result<Response, BadHeader> {
            let mut response = Response::new(101);
            if let Some(accept) = &self.accept {
                response = response.header("Upgrade", "websocket")?.header("Connection", "Upgrade")?.header("Sec-WebSocket-Accept", accept)?;
            }
            if let Some(protocol) = &self.protocol {
                response = response.header("Sec-WebSocket-Protocol", protocol)?;
            }
            if let Some(extensions) = &self.extensions {
                response = response.header("Sec-WebSocket-Extensions", extensions)?;
            }
            Ok(response)
        };
        // Every value is a token, base64 or a constant, so this cannot fail.
        built().unwrap_or_else(|_| Response::text(500, "internal error"))
    }
}

/// Reads a client's handshake request: the `GET` of RFC 6455, or the
/// `CONNECT` with a `:protocol` field of `websocket` that HTTP/2 has in its
/// place (RFC 8441). `protocols` are the subprotocols the
/// caller supports: one of them is chosen if the client offered it. No
/// extension is negotiated: use `accept_deflate` to offer
/// `permessage-deflate`.
pub fn accept(request: &Request, protocols: &[&str]) -> Result<Handshake, Refusal> {
    accept_inner(request, protocols, false)
}

/// Like `accept`, but negotiates `permessage-deflate` (RFC 7692) when one of
/// the offers of it in the client's list is acceptable: it names no
/// parameter other than the four of the RFC, none twice or with a bad
/// value, and no `server_max_window_bits` below 15. Several offers of the
/// same extension are alternatives, and the first acceptable one is taken
/// (section 7.1.3). The answer is always both
/// `server_no_context_takeover` and `client_no_context_takeover`, which a
/// server may add to an offer that did not carry them, so a browser's
/// `permessage-deflate; client_max_window_bits` is accepted. The answer then carries a
/// `Sec-WebSocket-Extensions` field, and frames may use RSV1;
/// `Handshake::deflate` says whether it was negotiated.
pub fn accept_deflate(request: &Request, protocols: &[&str]) -> Result<Handshake, Refusal> {
    accept_inner(request, protocols, true)
}

fn accept_inner(request: &Request, protocols: &[&str], deflate: bool) -> Result<Handshake, Refusal> {
    let bad = Refusal::Malformed;
    // The handshake of HTTP/2 (RFC 8441 section 4): it has no `Upgrade`, no
    // `Connection` and no key (section 5). Everything else is read below as
    // for the `GET`.
    let connect = request.method == "CONNECT" && single(&request.headers, PROTOCOL)? == Some("websocket");
    if !connect && request.method != "GET" {
        return Err(Refusal::NotGet);
    }
    if request.version < (1, 1) {
        return Err(bad("a WebSocket handshake needs HTTP/1.1"));
    }
    // Bytes after the head would be read as frames, so a body is refused.
    if request.framing() != Ok(Framing::Length(0)) {
        return Err(bad("a WebSocket handshake has no body"));
    }
    match single(&request.headers, "host")? {
        Some(host) if !host.is_empty() => {}
        _ => return Err(bad("a WebSocket handshake needs one Host")),
    }
    if !connect && !items(&request.headers, "upgrade").any(|item| item.eq_ignore_ascii_case("websocket")) {
        return Err(bad("the Upgrade field does not name websocket"));
    }
    if !connect && !items(&request.headers, "connection").any(|item| item.eq_ignore_ascii_case("upgrade")) {
        return Err(bad("the Connection field does not name Upgrade"));
    }
    match single(&request.headers, "sec-websocket-version")? {
        None => return Err(bad("a WebSocket handshake needs a Sec-WebSocket-Version")),
        Some(version) if !is_version(version) => return Err(bad("the Sec-WebSocket-Version is not a version number")),
        Some(VERSION) => {}
        Some(_) => return Err(Refusal::Version),
    }
    let accept = if connect {
        None
    } else {
        match single(&request.headers, "sec-websocket-key")? {
            Some(key) if base64::decode_canonical(key).is_some_and(|bytes| bytes.len() == 16) => Some(accept_value(key)),
            _ => return Err(bad("the Sec-WebSocket-Key is not the base64 of 16 bytes")),
        }
    };
    let origin = single(&request.headers, "origin")?.map(str::to_string);

    let offered: Vec<String> = items(&request.headers, "sec-websocket-protocol").map(str::to_string).collect();
    if lines(&request.headers, "sec-websocket-protocol").next().is_some()
        && (offered.is_empty() || !offered.iter().all(|p| is_token(p)))
    {
        return Err(bad("the Sec-WebSocket-Protocol is not a list of tokens"));
    }
    let protocol = offered.iter().find(|offer| protocols.contains(&offer.as_str())).cloned();

    // Extensions: the grammar is checked (section 4.3), and
    // `permessage-deflate` is negotiated when the caller asked for it.
    let extension_lines: Vec<&str> = lines(&request.headers, "sec-websocket-extensions").collect();
    if !extension_lines.iter().all(|line| is_extension_list(line)) {
        return Err(bad("the Sec-WebSocket-Extensions is not a list of extensions"));
    }
    let extensions = if deflate {
        crate::deflate::accept_server(&extension_lines).map(str::to_string)
    } else {
        None
    };

    Ok(Handshake { accept, origin, offered, protocol, extensions })
}

/// The `Sec-WebSocket-Accept` that answers `key` (section 4.2.2).
fn accept_value(key: &str) -> String {
    let mut joined = key.to_string();
    joined.push_str(GUID);
    base64::encode(&sha1(joined.as_bytes()))
}

/// The client's side of the opening handshake (section 4.1): the request to
/// write, and the check of the answer. The 16 bytes of the key come from
/// the caller, from a source of entropy, since this crate has none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opening {
    key: String,
    offered: Vec<String>,
    /// Whether `permessage-deflate` is offered in the request.
    deflate: bool,
}

impl Opening {
    /// An opening that offers `protocols`, in the client's order of
    /// preference. Refused when one of them is not a token. No extension
    /// is offered: use `with_deflate` to offer `permessage-deflate`.
    pub fn new(nonce: [u8; 16], protocols: &[&str]) -> Result<Opening, &'static str> {
        if !protocols.iter().all(|p| is_token(p)) {
            return Err("a subprotocol that is not a token");
        }
        Ok(Opening { key: base64::encode(&nonce), offered: protocols.iter().map(|p| p.to_string()).collect(), deflate: false })
    }

    /// Like `new`, but offers `permessage-deflate` with no context takeover
    /// in both directions (`server_no_context_takeover` and
    /// `client_no_context_takeover`, RFC 7692 section 7.1). A server may
    /// decline it, and `check` still succeeds: `agreed_deflate` says whether
    /// the connection may use RSV1.
    pub fn with_deflate(nonce: [u8; 16], protocols: &[&str]) -> Result<Opening, &'static str> {
        let mut opening = Opening::new(nonce, protocols)?;
        opening.deflate = true;
        Ok(opening)
    }

    /// The `Sec-WebSocket-Key` the request carries.
    pub fn key(&self) -> &str {
        &self.key
    }

    /// The head of the request: a `GET` of `target` (a path, with any
    /// query) on `host` (with its port), with `extra` header lines such as
    /// `Origin` or a cookie. Refused when a value could end its line or
    /// `target` is not a path, so nothing the caller gives can add a header.
    pub fn request(&self, host: &str, target: &str, extra: &[(&str, &str)]) -> Result<Vec<u8>, &'static str> {
        let clean = |v: &str| !v.bytes().any(|b| (b < b' ' && b != b'\t') || b == 0x7f);
        if !target.starts_with('/') || target.contains(' ') || !clean(target) {
            return Err("the target is not a path");
        }
        if host.is_empty() || host.contains(' ') || !clean(host) {
            return Err("the host is not a host");
        }
        let mut head = format!(
            "GET {target} HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {}\r\nSec-WebSocket-Version: {VERSION}\r\n",
            self.key
        );
        if !self.offered.is_empty() {
            head.push_str(&format!("Sec-WebSocket-Protocol: {}\r\n", self.offered.join(", ")));
        }
        if self.deflate {
            head.push_str(&format!("Sec-WebSocket-Extensions: {}\r\n", crate::deflate::VALUE));
        }
        let ours = ["host", "upgrade", "connection", "content-length", "transfer-encoding"];
        for (name, value) in extra {
            if !is_token(name) || ours.iter().any(|o| name.eq_ignore_ascii_case(o)) || name.to_ascii_lowercase().starts_with("sec-websocket-") {
                return Err("a header name that is not a token, or one the handshake writes itself");
            }
            if !clean(value) {
                return Err("a header value with a control byte");
            }
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        head.push_str("\r\n");
        Ok(head.into_bytes())
    }

    /// Whether an answer that `check` accepted agreed to
    /// `permessage-deflate`: then the connection is `Connection::client_deflate`,
    /// and otherwise `Connection::client`.
    pub fn agreed_deflate(&self, headers: &[(String, String)]) -> bool {
        self.deflate && lines(headers, "sec-websocket-extensions").next().is_some()
    }

    /// Checks the server's answer (section 4.1, the client's checks): a
    /// 101, an `Upgrade` of `websocket` and a `Connection` of `upgrade`, one
    /// `Sec-WebSocket-Accept` that answers our key, the extension this
    /// opening offered (or no extension), and no subprotocol, or one we
    /// offered. Gives that subprotocol.
    pub fn check(&self, status: u16, headers: &[(String, String)]) -> Result<Option<String>, &'static str> {
        if status != 101 {
            return Err("the server did not switch protocols");
        }
        if !items(headers, "upgrade").any(|item| item.eq_ignore_ascii_case("websocket")) {
            return Err("the Upgrade field does not name websocket");
        }
        if !items(headers, "connection").any(|item| item.eq_ignore_ascii_case("upgrade")) {
            return Err("the Connection field does not name Upgrade");
        }
        let one = |name| single(headers, name).map_err(|_| "a handshake field appears more than once");
        if one("sec-websocket-accept")? != Some(accept_value(&self.key).as_str()) {
            return Err("the Sec-WebSocket-Accept does not answer our key");
        }
        let extension_lines: Vec<&str> = lines(headers, "sec-websocket-extensions").collect();
        if !extension_lines.is_empty() {
            if !self.deflate {
                return Err("the server chose an extension we did not offer");
            }
            crate::deflate::check_client(&[crate::deflate::VALUE], &extension_lines)?;
        }
        match one("sec-websocket-protocol")? {
            None => Ok(None),
            Some(chosen) if self.offered.iter().any(|p| p == chosen) => Ok(Some(chosen.to_string())),
            Some(_) => Err("the server chose a subprotocol we did not offer"),
        }
    }
}

/// The values of every header line named `name`.
fn lines<'a>(headers: &'a [(String, String)], name: &'a str) -> impl Iterator<Item = &'a str> {
    headers.iter().filter(move |(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
}

/// The items of a comma separated list in every header line named `name`:
/// several lines are one list (RFC 9110 section 5.3), and empty items are
/// skipped (section 5.6.1.2).
fn items<'a>(headers: &'a [(String, String)], name: &'a str) -> impl Iterator<Item = &'a str> {
    lines(headers, name).flat_map(|line| line.split(',')).map(trim).filter(|item| !item.is_empty())
}

/// The value of the header `name` if it appears at most once. A handshake
/// field that comes twice may be read one way here and another way by a
/// proxy, so it is refused (section 11.3).
fn single<'a>(headers: &'a [(String, String)], name: &'a str) -> Result<Option<&'a str>, Refusal> {
    let mut found = lines(headers, name);
    let first = found.next();
    if found.next().is_some() {
        return Err(Refusal::Malformed("a handshake field appears more than once"));
    }
    Ok(first)
}

fn trim(s: &str) -> &str {
    s.trim_matches(|c| c == ' ' || c == '\t')
}

/// RFC 9110 `token`.
fn is_token(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

/// `version = DIGIT | (NZDIGIT DIGIT) | ("1" DIGIT DIGIT) | ("2" DIGIT DIGIT)`
/// with no leading zero and at most 255 (section 4.3).
fn is_version(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_digit()) && !s.is_empty() && (s == "0" || !s.starts_with('0')) && s.parse::<u8>().is_ok()
}

/// `extension-list = 1#extension`, `extension = token *( ";" param )`,
/// `param = token [ "=" ( token | quoted-string ) ]` (section 4.3).
fn is_extension_list(line: &str) -> bool {
    let Some(extensions) = split_outside_quotes(line, b',') else { return false };
    let mut count = 0;
    for extension in extensions.into_iter().map(trim).filter(|e| !e.is_empty()) {
        count += 1;
        let Some(mut parts) = split_outside_quotes(extension, b';').map(|p| p.into_iter()) else { return false };
        if !parts.next().is_some_and(|name| is_token(trim(name))) {
            return false;
        }
        for param in parts {
            let ok = match param.split_once('=') {
                None => is_token(trim(param)),
                Some((name, value)) => is_token(trim(name)) && (is_token(trim(value)) || is_quoted_string(trim(value))),
            };
            if !ok {
                return false;
            }
        }
    }
    count > 0
}

/// `s` cut at each `delimiter` that is not inside a quoted string; `None` if
/// a quote is left open.
fn split_outside_quotes(s: &str, delimiter: u8) -> Option<Vec<&str>> {
    let (mut parts, mut start, mut quoted, mut escaped) = (Vec::new(), 0, false, false);
    for (i, b) in s.bytes().enumerate() {
        match (quoted, escaped, b) {
            (true, true, _) => escaped = false,
            (true, false, b'\\') => escaped = true,
            (true, false, b'"') => quoted = false,
            (false, _, b'"') => quoted = true,
            (false, _, b) if b == delimiter => {
                parts.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    if quoted {
        return None;
    }
    parts.push(&s[start..]);
    Some(parts)
}

/// A string in double quotes, with `\` before any character that is a quote or `\`.
fn is_quoted_string(s: &str) -> bool {
    let Some(inner) = s.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else { return false };
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.next().is_none() => return false,
            '"' => return false,
            _ => {}
        }
    }
    true
}
