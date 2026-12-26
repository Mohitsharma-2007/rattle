//! Lambda@Edge: a function at the CDN's edge that sees a request before the cache or the origin does, and an answer on
//! its way back.
//!
//! Owns: the four events that CloudFront sends, what a function may change in each, and the loop that `edge/index.mjs`
//! talks to. Lambda@Edge runs only Node.js and Python, so that small file is the function there: it starts the
//! program beside it and sends it each event as one line.
//! Never absorbs: checking a field before it becomes a line of a request to the router, which is `request`'s.
//!
//! The properties it keeps, tested in `tests/edge.rs`: what a function did not change goes back as it came; a change
//! that CloudFront would refuse (a header it keeps to itself, a status in the wrong event, a body that is too large) is
//! an error that names it, before CloudFront sees it; an event that cannot be read, a function that fails and an event
//! that has no function are errors too, never "go on", so a check of who may enter cannot be skipped by breaking it;
//! each answer carries the number of its event, so none can reach another person's request.

use crate::base64;
use crate::event::BadEvent;
use crate::request::{is_field_byte, is_framing, is_target, is_token, refusal};
use http::response::Response;
use http::router::Router;
use json::Value;
use server::Handler;
use std::io::{self, BufRead, Read, Write};

/// The longest line that is read: an event has at most a body of 1 MB, in base64, and its headers.
const MAX_LINE: u64 = 8 * 1024 * 1024;
/// The path and the query together are shorter than this.
const MAX_TARGET: usize = 8192;
/// What a function near the person may answer with, or put into a request as its body. CloudFront says "40 KB".
const MAX_VIEWER: usize = 40_000;
/// The same for one near the origin. CloudFront says "1 MB".
const MAX_ORIGIN: usize = 1_000_000;

/// Headers that CloudFront keeps to itself: adding one makes it answer 502. A name that ends in `-` is the start of many.
const CLOSED: [&str; 30] = [
    "connection", "expect", "keep-alive", "proxy-authenticate", "proxy-authorization", "proxy-connection", "trailer",
    "upgrade", "x-accel-buffering", "x-accel-charset", "x-accel-limit-rate", "x-accel-redirect", "x-amz-cf-",
    "x-amzn-auth", "x-amzn-cf-billing", "x-amzn-cf-id", "x-amzn-cf-xff", "x-amzn-errortype", "x-amzn-fle-profile",
    "x-amzn-header-count", "x-amzn-header-order", "x-amzn-lambda-integration-tag", "x-amzn-requestid", "x-cache",
    "x-edge-", "x-forwarded-proto", "x-real-ip", "cloudfront-viewer-cert-pem", "client-cert", "client-cert-chain",
];

/// When CloudFront calls the function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    /// A request came in, before the cache is asked.
    ViewerRequest,
    /// The cache has no answer, before the origin is asked.
    OriginRequest,
    /// The origin answered, before the cache keeps it.
    OriginResponse,
    /// Before the answer goes to the person.
    ViewerResponse,
}

impl When {
    fn named(name: &str) -> Option<When> {
        match name {
            "viewer-request" => Some(When::ViewerRequest),
            "origin-request" => Some(When::OriginRequest),
            "origin-response" => Some(When::OriginResponse),
            "viewer-response" => Some(When::ViewerResponse),
            _ => None,
        }
    }

    /// The headers that a function may read here but not change.
    fn read_only(self) -> &'static [&'static str] {
        match self {
            When::ViewerRequest => &["cdn-loop", "content-length", "host", "transfer-encoding", "via"],
            When::OriginRequest => &[
                "accept-encoding", "cdn-loop", "content-length", "if-modified-since", "if-none-match", "if-range",
                "if-unmodified-since", "transfer-encoding", "via",
            ],
            When::OriginResponse => &["transfer-encoding", "via"],
            When::ViewerResponse => &["warning", "via", "content-length", "content-encoding", "transfer-encoding"],
        }
    }

    fn most(self) -> usize {
        match self {
            When::ViewerRequest | When::ViewerResponse => MAX_VIEWER,
            When::OriginRequest | When::OriginResponse => MAX_ORIGIN,
        }
    }
}

/// Why an event got no result. CloudFront then answers 502, and the text is in the function's log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The event is not one of CloudFront's.
    Event(BadEvent),
    /// No function was given for this event.
    NoFunction(When),
    /// A header's name or value holds a byte that it may not, or CloudFront keeps the name to itself.
    Header(String),
    /// A header that can't be changed in this event.
    ReadOnly(String),
    /// A path or a query that is not visible ASCII (percent-encode the rest), that holds a mark which ends it, or that
    /// is too long.
    Target,
    /// A status outside 200 to 599.
    Status(u16),
    /// This event takes no change of this part: "status", "body" or "origin".
    Fixed(&'static str),
    /// The answer or the body has more bytes than CloudFront takes here.
    TooLarge(usize),
    /// The function's own reason.
    Failed(String),
}

impl From<BadEvent> for Error {
    fn from(bad: BadEvent) -> Error {
        Error::Event(bad)
    }
}

/// Headers in the order they came. A name's case does not matter.
#[derive(Clone, Debug)]
pub struct Headers {
    when: When,
    fields: Vec<(String, String)>,
    /// The names, in lower case, whose values are no longer those of the event.
    changed: Vec<String>,
}

impl Headers {
    fn read(when: When, of: &Value) -> Result<Headers, BadEvent> {
        let Some(Value::Object(names)) = of.get("headers") else { return Err(BadEvent::Missing("headers")) };
        let mut fields = Vec::new();
        for (name, values) in names {
            let Value::Array(values) = values else { return Err(BadEvent::Missing("headers")) };
            for value in values {
                let value = value.get("value").and_then(Value::as_str).ok_or(BadEvent::Missing("headers"))?;
                fields.push((name.clone(), value.to_owned()));
            }
        }
        Ok(Headers { when, fields, changed: Vec::new() })
    }

    /// The first value of `name`.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, value)| value)
    }

    /// Every value of `name`.
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        self.iter().filter(move |(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, value)| value)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.fields.iter().map(|(name, value)| (name.as_str(), value.as_str()))
    }

    /// Makes `value` the only value of `name`.
    pub fn set(&mut self, name: &str, value: &str) -> Result<(), Error> {
        check_field(name, value)?;
        self.remove(name)?;
        self.fields.push((name.to_owned(), value.to_owned()));
        Ok(())
    }

    /// Adds a value of `name` beside those it has.
    pub fn add(&mut self, name: &str, value: &str) -> Result<(), Error> {
        check_field(name, value)?;
        self.change(name)?;
        self.fields.push((name.to_owned(), value.to_owned()));
        Ok(())
    }

    /// Takes every value of `name` away.
    pub fn remove(&mut self, name: &str) -> Result<(), Error> {
        self.change(name)?;
        self.fields.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
        Ok(())
    }

    fn change(&mut self, name: &str) -> Result<(), Error> {
        let name = name.to_ascii_lowercase();
        if self.when.read_only().contains(&name.as_str()) {
            return Err(Error::ReadOnly(name));
        }
        if !self.changed.contains(&name) {
            self.changed.push(name);
        }
        Ok(())
    }

    /// Writes the changed names into `of`; the others stay as they are.
    fn write(&self, of: &mut Value) {
        let Some(Value::Object(names)) = entry(of, "headers") else { return };
        for name in &self.changed {
            names.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
            let values = grouped(self.iter().filter(|(n, _)| n.eq_ignore_ascii_case(name)));
            names.extend(values);
        }
    }
}

/// A request on its way in.
#[derive(Clone, Debug)]
pub struct Request {
    pub when: When,
    /// The path, starting at `/`.
    pub path: String,
    /// The query, without its `?`; empty when there is none.
    pub query: String,
    pub headers: Headers,
    method: String,
    client_ip: String,
    body: Vec<u8>,
    truncated: bool,
    new_body: bool,
    new_origin: Option<String>,
    came: Value,
}

impl Request {
    fn read(when: When, came: &Value) -> Result<Request, BadEvent> {
        let text = |name: &'static str| came.get(name).and_then(Value::as_str).map(str::to_owned).ok_or(BadEvent::Missing(name));
        let (body, truncated) = match came.get("body") {
            None | Some(Value::Null) => (Vec::new(), false),
            Some(body) => {
                let data = body.get("data").and_then(Value::as_str).ok_or(BadEvent::Missing("body.data"))?;
                let data = match body.get("encoding").and_then(Value::as_str) {
                    Some("base64") => base64::decode(data).ok_or(BadEvent::BadBody)?,
                    Some("text") => data.as_bytes().to_vec(),
                    _ => return Err(BadEvent::Missing("body.encoding")),
                };
                let Some(Value::Bool(truncated)) = body.get("inputTruncated") else {
                    return Err(BadEvent::Missing("body.inputTruncated"));
                };
                (data, *truncated)
            }
        };
        Ok(Request {
            when,
            path: text("uri")?,
            query: text("querystring")?,
            headers: Headers::read(when, came)?,
            method: text("method")?,
            client_ip: text("clientIp")?,
            body,
            truncated,
            new_body: false,
            new_origin: None,
            came: came.clone(),
        })
    }

    pub fn method(&self) -> &str {
        &self.method
    }

    /// The address of the person, or of the proxy that they came through.
    pub fn client_ip(&self) -> &str {
        &self.client_ip
    }

    /// The body, if the trigger was made with "Include body"; empty otherwise.
    pub fn body(&self) -> &[u8] {
        &self.body
    }

    /// Whether `body` is only the start of the body: CloudFront cuts it at 40 KB before the cache and 1 MB after it.
    pub fn is_truncated(&self) -> bool {
        self.truncated
    }

    /// Sends `body` to the origin instead of the one that came. The trigger must include the body.
    pub fn set_body(&mut self, body: Vec<u8>) -> Result<(), Error> {
        if body.len() > self.when.most() {
            return Err(Error::TooLarge(body.len()));
        }
        if !matches!(self.came.get("body"), Some(Value::Object(_))) {
            return Err(Error::Fixed("body"));
        }
        (self.body, self.truncated, self.new_body) = (body, false, true);
        Ok(())
    }

    /// Asks the server `domain` instead of the origin that the distribution names. Port, protocol and path stay. Only
    /// before the origin is asked, and only where the origin is a server, not a bucket.
    pub fn send_to(&mut self, domain: &str) -> Result<(), Error> {
        if self.when != When::OriginRequest || self.came.get("origin").and_then(|origin| origin.get("custom")).is_none() {
            return Err(Error::Fixed("origin"));
        }
        let label = |label: &str| !label.is_empty() && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        // The last label of a name is never a number, that of an address always is.
        let is_address = domain.rsplit('.').next().is_some_and(|last| last.bytes().all(|b| b.is_ascii_digit()));
        if domain.len() > 253 || !domain.split('.').all(label) || is_address {
            return Err(Error::Failed(format!("not a domain name: {domain:?}")));
        }
        self.headers.set("Host", domain)?;
        self.new_origin = Some(domain.to_owned());
        Ok(())
    }

    /// The answer of the app's own router to this request, to give back with `Next::Answer`. A body that CloudFront cut
    /// is a 413, and a request that could smuggle a line a 400: the router sees neither.
    pub fn ask(&self, router: &Router<Handler>) -> Response {
        if self.truncated {
            return Response::text(413, "the body is too large");
        }
        self.asked(router).unwrap_or_else(|bad| refusal(&bad))
    }

    fn asked(&self, router: &Router<Handler>) -> Result<Response, BadEvent> {
        let mark = if self.query.is_empty() { "" } else { "?" };
        let mut request = crate::request::Request::new(&self.method, &format!("{}{mark}{}", self.path, self.query))?;
        for (name, value) in self.headers.iter().filter(|(name, _)| !name.eq_ignore_ascii_case("cookie")) {
            request.header(name, value)?;
        }
        // HTTP/2 may send the cookies in several fields; an app looks at one.
        let cookies: Vec<&str> = self.headers.all("cookie").collect();
        if !cookies.is_empty() {
            request.header("Cookie", &cookies.join("; "))?;
        }
        request.respond(&self.body, router)
    }

    /// The request as CloudFront takes it back.
    fn written(self) -> Result<Value, Error> {
        let mut request = self.came;
        let was = |name: &str, now: &str| request.get(name).and_then(Value::as_str) == Some(now);
        if !(was("uri", &self.path) && was("querystring", &self.query)) {
            let safe = |text: &str, ends: &[u8]| text.bytes().all(|b| is_target(b) && !ends.contains(&b));
            let short = self.path.len() + 1 + self.query.len() < MAX_TARGET;
            if !(short && self.path.starts_with('/') && safe(&self.path, b"?#") && safe(&self.query, b"#")) {
                return Err(Error::Target);
            }
            put(&mut request, "uri", Value::String(self.path));
            put(&mut request, "querystring", Value::String(self.query));
        }
        self.headers.write(&mut request);
        if self.new_body && let Some(body) = entry(&mut request, "body") {
            put(body, "action", Value::String("replace".into()));
            put(body, "encoding", Value::String("base64".into()));
            put(body, "data", Value::String(base64::encode(&self.body)));
        }
        if let Some(domain) = self.new_origin
            && let Some(origin) = entry(&mut request, "origin").and_then(|origin| entry(origin, "custom"))
        {
            put(origin, "domainName", Value::String(domain));
        }
        Ok(request)
    }
}

/// An answer on its way back. CloudFront does not show its body.
#[derive(Clone, Debug)]
pub struct Answer {
    pub when: When,
    pub headers: Headers,
    status: u16,
    new_status: bool,
    new_body: Option<Vec<u8>>,
    came: Value,
}

impl Answer {
    fn read(when: When, came: &Value) -> Result<Answer, BadEvent> {
        let status = came.get("status").and_then(Value::as_str).and_then(|status| status.parse().ok());
        let status = status.ok_or(BadEvent::Missing("status"))?;
        Ok(Answer { when, headers: Headers::read(when, came)?, status, new_status: false, new_body: None, came: came.clone() })
    }

    pub fn status(&self) -> u16 {
        self.status
    }

    /// Changes the status, which only the event after the origin allows.
    pub fn set_status(&mut self, status: u16) -> Result<(), Error> {
        if self.when != When::OriginResponse {
            return Err(Error::Fixed("status"));
        }
        (self.status, self.new_status) = (checked(status)?, true);
        Ok(())
    }

    /// Puts `body` in the place of the origin's, which only the event after the origin allows. The origin's
    /// `Content-Encoding` goes, since it says how the old one was packed.
    pub fn set_body(&mut self, body: Vec<u8>) -> Result<(), Error> {
        if self.when != When::OriginResponse {
            return Err(Error::Fixed("body"));
        }
        self.headers.remove("content-encoding")?;
        self.new_body = Some(body);
        Ok(())
    }

    fn written(self) -> Result<Value, Error> {
        let mut answer = self.came;
        self.headers.write(&mut answer);
        if self.new_status {
            put(&mut answer, "status", Value::String(self.status.to_string()));
            drop_entry(&mut answer, "statusDescription");
        }
        match self.new_body {
            None => Ok(answer),
            Some(body) => {
                put_body(&mut answer, &body);
                small(answer, self.when)
            }
        }
    }
}

/// What to do with a request.
#[derive(Clone, Debug)]
pub enum Next {
    /// Let it go on, with the changes made to it.
    Forward,
    /// Answer it here. Neither the cache nor the origin is asked.
    Answer(Response),
}

type OnRequest = Box<dyn Fn(&mut Request) -> Result<Next, Error> + Send + Sync>;
type OnResponse = Box<dyn Fn(&Request, &mut Answer) -> Result<(), Error> + Send + Sync>;

/// The functions of one Lambda@Edge function: one for requests, one for answers, or both.
#[derive(Default)]
pub struct Edge {
    request: Option<OnRequest>,
    response: Option<OnResponse>,
}

impl Edge {
    pub fn new() -> Edge {
        Edge::default()
    }

    /// Calls `f` with each request, before the cache or before the origin (`Request::when`).
    pub fn on_request(mut self, f: impl Fn(&mut Request) -> Result<Next, Error> + Send + Sync + 'static) -> Edge {
        self.request = Some(Box::new(f));
        self
    }

    /// Calls `f` with each answer, and the request that it is for.
    pub fn on_response(mut self, f: impl Fn(&Request, &mut Answer) -> Result<(), Error> + Send + Sync + 'static) -> Edge {
        self.response = Some(Box::new(f));
        self
    }

    /// What CloudFront is to do with `event`: the request, or the answer, that goes on.
    pub fn invoke(&self, event: &Value) -> Result<Value, Error> {
        let Some(Value::Array(records)) = event.get("Records") else { return Err(BadEvent::Missing("Records").into()) };
        let [record] = records.as_slice() else { return Err(BadEvent::Unsupported("Records").into()) };
        let cf = record.get("cf").ok_or(BadEvent::Missing("cf"))?;
        let name = cf.get("config").and_then(|config| config.get("eventType")).and_then(Value::as_str);
        let when = When::named(name.ok_or(BadEvent::Missing("eventType"))?).ok_or(BadEvent::Unsupported("eventType"))?;
        let mut request = Request::read(when, cf.get("request").ok_or(BadEvent::Missing("request"))?)?;
        match when {
            When::ViewerRequest | When::OriginRequest => {
                match self.request.as_ref().ok_or(Error::NoFunction(when))?(&mut request)? {
                    Next::Forward => request.written(),
                    Next::Answer(response) => small(made(&response)?, when),
                }
            }
            When::OriginResponse | When::ViewerResponse => {
                let mut answer = Answer::read(when, cf.get("response").ok_or(BadEvent::Missing("response"))?)?;
                self.response.as_ref().ok_or(Error::NoFunction(when))?(&request, &mut answer)?;
                answer.written()
            }
        }
    }
}

/// Serves `edge` to `edge/index.mjs`, over this program's input and output, until the input ends. Nothing else may
/// write to the output; `eprintln!` goes to the function's log.
pub fn run(edge: &Edge) -> io::Result<()> {
    serve(edge, io::stdin().lock(), io::stdout().lock())
}

/// `run` over any input and output: a line `{"id":1,"event":{..}}` in, `{"id":1,"answer":{..}}` or
/// `{"id":1,"error":".."}` out.
pub fn serve(edge: &Edge, mut input: impl BufRead, mut output: impl Write) -> io::Result<()> {
    let bad = |what: &str| io::Error::new(io::ErrorKind::InvalidData, what.to_owned());
    loop {
        let mut line = Vec::new();
        (&mut input).take(MAX_LINE).read_until(b'\n', &mut line)?;
        if line.is_empty() {
            return Ok(());
        }
        if line.last() != Some(&b'\n') {
            return Err(bad("a line that does not end"));
        }
        let call = std::str::from_utf8(&line).ok().and_then(|line| json::decode(line).ok()).ok_or_else(|| bad("a line that is not JSON"))?;
        let id = call.get("id").and_then(Value::as_f64).ok_or_else(|| bad("an event with no id"))?;
        let event = call.get("event").ok_or_else(|| bad("a line with no event"))?;
        let (key, value) = match edge.invoke(event) {
            Ok(answer) => ("answer", answer),
            Err(error) => ("error", Value::String(format!("{error:?}"))),
        };
        let mut line = json::encode(&Value::Object(vec![("id".into(), Value::Number(id)), (key.into(), value)].into()));
        line.push('\n');
        output.write_all(line.as_bytes())?;
        output.flush()?;
    }
}

/// `response` as CloudFront takes an answer that a function made.
fn made(response: &Response) -> Result<Value, Error> {
    let status = checked(response.status)?;
    let mut body = response.body.clone();
    while let Some(piece) = response.next_piece() {
        body.extend(piece.map_err(|error| Error::Failed(error.to_string()))?);
        // An endless one must end here. Written, it is never shorter than this.
        if body.len() > MAX_ORIGIN {
            return Err(Error::TooLarge(body.len()));
        }
    }
    let fields: Vec<(&str, &str)> =
        response.headers().iter().filter(|(name, _)| !is_framing(name)).map(|(name, value)| (name.as_str(), value.as_str())).collect();
    for (name, value) in &fields {
        check_field(name, value)?;
    }
    let mut answer = Value::Object(vec![
        ("status".into(), Value::String(status.to_string())),
        ("headers".into(), Value::Object(grouped(fields.into_iter()).into())),
    ].into());
    // A 204 with a body, even an empty one, is a 502.
    if response.has_body() && !body.is_empty() {
        put_body(&mut answer, &body);
    }
    Ok(answer)
}

fn checked(status: u16) -> Result<u16, Error> {
    if (200..=599).contains(&status) { Ok(status) } else { Err(Error::Status(status)) }
}

fn check_field(name: &str, value: &str) -> Result<(), Error> {
    let lower = name.to_ascii_lowercase();
    let closed = CLOSED.iter().any(|closed| if closed.ends_with('-') { lower.starts_with(closed) } else { lower == *closed });
    if closed || name.is_empty() || !name.bytes().all(is_token) || !value.bytes().all(is_field_byte) {
        return Err(Error::Header(name.to_owned()));
    }
    Ok(())
}

/// `answer`, if CloudFront takes one of its size. It counts the headers too, so all of it is counted, as written.
fn small(answer: Value, when: When) -> Result<Value, Error> {
    let size = json::encode(&answer).len();
    if size > when.most() { Err(Error::TooLarge(size)) } else { Ok(answer) }
}

/// Each name once, in lower case, with all its values.
fn grouped<'a>(fields: impl Iterator<Item = (&'a str, &'a str)>) -> Vec<(String, Value)> {
    let mut names: Vec<(String, Value)> = Vec::new();
    for (name, value) in fields {
        let one = Value::Object(vec![("key".into(), Value::String(name.to_owned())), ("value".into(), Value::String(value.to_owned()))].into());
        let lower = name.to_ascii_lowercase();
        match names.iter_mut().find(|(n, _)| *n == lower) {
            Some((_, Value::Array(values))) => values.push(one),
            _ => names.push((lower, Value::Array(vec![one]))),
        }
    }
    names
}

fn put_body(answer: &mut Value, body: &[u8]) {
    let (text, encoding) = match std::str::from_utf8(body) {
        Ok(text) => (text.to_owned(), "text"),
        Err(_) => (base64::encode(body), "base64"),
    };
    put(answer, "body", Value::String(text));
    put(answer, "bodyEncoding", Value::String(encoding.into()));
}

fn entry<'a>(of: &'a mut Value, name: &str) -> Option<&'a mut Value> {
    match of {
        Value::Object(entries) => entries.get_mut(name),
        _ => None,
    }
}

fn drop_entry(of: &mut Value, name: &str) {
    if let Value::Object(entries) = of {
        entries.retain(|(n, _)| n != name);
    }
}

fn put(of: &mut Value, name: &str, value: Value) {
    match entry(of, name) {
        Some(old) => *old = value,
        None => {
            if let Value::Object(entries) = of {
                entries.push((name.to_owned(), value));
            }
        }
    }
}
