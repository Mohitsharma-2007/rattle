//! `ai-models`: a client for AI models that a service hosts, called from a
//! server. See issue #1431.
//!
//! Owns: `Client`, which sends a conversation to the "chat completions" API
//! that many services and model servers share, and reads the answer whole
//! (`Client::chat`) or as it is written (`Client::stream`); and `Error`.
//! `chat` holds what is said and what comes back, `stream` an answer in
//! pieces. HTTP is `client`'s, JSON is `json`'s, and events are read by
//! `rpc::sse`.
//!
//! The properties it keeps, tested in `tests.rs` against answers recorded
//! from vLLM: an answer that was cut off is an error, whole or streamed,
//! never a short answer, and one that reached its token limit says so
//! (`Stop::Length`); a service that asks to slow down is `Error::Busy`, apart
//! from every other refusal, with the wait it asked for; a time limit and a
//! size limit hold for both ways to read; a key is never sent in clear text
//! to another machine unless the caller allows it, and never appears in
//! `Debug` output.
//!
//! Nothing is sent again by itself: when to retry is for the caller to say.
//!
//! Like `ui`, these files are Rattle's Rust dialect (`.rs`), so rustc builds
//! them today; contracts come when a file is renamed to `.rt`.

pub mod chat;
pub mod stream;

pub use chat::{Answer, Chat, Message, Role, Stop, Usage};
pub use stream::Stream;

use client::request::Request;
use client::url::Url;
use client::Options;
use std::io::Read;
use std::net::IpAddr;
use std::time::{Duration, Instant};

/// How long an exchange may take unless the caller says otherwise. A model
/// that writes a long answer needs more than a usual request.
pub const TIMEOUT: Duration = Duration::from_secs(120);
/// How long a whole stream may take unless the caller says otherwise.
pub const LONGEST_STREAM: Duration = Duration::from_secs(600);
/// The most bytes that are read of the answer that refuses a stream.
pub const MAX_ERROR_BODY: usize = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// Nothing was sent: what the caller gave cannot make a request.
    BadRequest(&'static str),
    /// The service asks to slow down (429) or cannot serve now (503).
    Busy {
        status: u16,
        /// The wait it asked for, when it gave one in seconds.
        retry_after: Option<Duration>,
        message: String,
    },
    /// Any other status that is not a success, with the service's reason.
    Refused { status: u16, message: String },
    /// The service reported an error in the middle of a stream.
    Failed(String),
    /// The answer ended before the service said it was finished.
    Cut,
    /// A time limit passed.
    Timeout,
    /// The answer is over its size limit.
    TooLarge(&'static str),
    /// Not an answer this client can read.
    Malformed(&'static str),
    /// The connection failed, or could not be made.
    Connection(client::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::BadRequest(why) => write!(f, "bad request: {why}"),
            Error::Busy { status, retry_after: Some(wait), message } => {
                write!(f, "the service is busy ({status}), try again in {} s: {message}", wait.as_secs())
            }
            Error::Busy { status, retry_after: None, message } => write!(f, "the service is busy ({status}): {message}"),
            Error::Refused { status, message } => write!(f, "the service refused ({status}): {message}"),
            Error::Failed(message) => write!(f, "the service failed in the middle of its answer: {message}"),
            Error::Cut => f.write_str("the answer was cut off"),
            Error::Timeout => f.write_str("timed out"),
            Error::TooLarge(what) => write!(f, "too large: {what}"),
            Error::Malformed(what) => write!(f, "cannot read the answer: {what}"),
            Error::Connection(error) => write!(f, "the connection failed: {error:?}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<client::Error> for Error {
    fn from(error: client::Error) -> Error {
        if error.is_cut_off() {
            return Error::Cut;
        }
        match error {
            client::Error::BadUrl(why) | client::Error::BadRequest(why) => Error::BadRequest(why),
            client::Error::Timeout => Error::Timeout,
            client::Error::TooLarge(what) => Error::TooLarge(what),
            client::Error::Malformed(what) => Error::Malformed(what),
            other => Error::Connection(other),
        }
    }
}

/// One service, and how to reach it.
#[derive(Clone)]
pub struct Client {
    url: String,
    key: Option<String>,
    allow_cleartext_key: bool,
    options: Options,
    longest_stream: Duration,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("url", &self.url)
            .field("key", &self.key.as_ref().map(|_| "[redacted]"))
            .field("allow_cleartext_key", &self.allow_cleartext_key)
            .field("options", &self.options)
            .field("longest_stream", &self.longest_stream)
            .finish()
    }
}

impl Client {
    /// A client for the service at `base`, the URL that its documents give
    /// up to and with the version: `https://api.example.com/v1`.
    pub fn new(base: &str) -> Result<Client, Error> {
        if base.contains(['?', '#']) {
            return Err(Error::BadRequest("the base URL has a query or a fragment"));
        }
        let url = format!("{}/chat/completions", base.trim_end_matches('/'));
        Url::parse(&url)?;
        let options = Options { timeout: TIMEOUT, ..Options::default() };
        Ok(Client { url, key: None, allow_cleartext_key: false, options, longest_stream: LONGEST_STREAM })
    }

    /// Sends `key` with each request, as `Authorization: Bearer`.
    pub fn with_key(mut self, key: &str) -> Client {
        self.key = Some(key.to_string());
        self
    }

    /// Lets the key go over `http://` to another machine, where anyone on
    /// the way can read it. Without this, such a request is refused.
    pub fn allow_cleartext_key(mut self) -> Client {
        self.allow_cleartext_key = true;
        self
    }

    /// The limits of each exchange, and the roots to trust, which an
    /// `https://` URL needs. `timeout` is for a whole answer; in a stream it
    /// is for the time until it starts, and then for each wait. `max_body`
    /// is for all the bytes of an answer, streamed or not.
    pub fn with_options(mut self, options: Options) -> Client {
        self.options = options;
        self
    }

    /// The most time that a stream may take from its start to its end.
    pub fn with_longest_stream(mut self, time: Duration) -> Client {
        self.longest_stream = time;
        self
    }

    /// Sends the conversation and reads the answer whole.
    pub fn chat(&self, chat: &Chat) -> Result<Answer, Error> {
        let response = client::send(&self.request(chat, false)?, &self.options)?;
        if !(200..300).contains(&response.status) {
            return Err(refusal(response.status, response.header("retry-after"), &response.body));
        }
        Answer::read(&response.body)
    }

    /// Sends the conversation and gives the text of the answer in pieces, as
    /// the service writes them.
    pub fn stream(&self, chat: &Chat) -> Result<Stream, Error> {
        let start = Instant::now();
        // Each read of the body waits at most the shorter of the wait for one
        // piece and the time for all of the stream; `Stream` checks the clock
        // before and after each read.
        let options = Options { timeout: self.options.timeout.min(self.longest_stream), ..self.options.clone() };
        let mut opened = client::open(&self.request(chat, true)?, &options)?;
        let head = &opened.head;
        if !(200..300).contains(&head.status) {
            let body = read_refusal(&mut opened.body, start, options.timeout);
            return Err(refusal(head.status, head.header("retry-after"), &body));
        }
        let kind = head.header("content-type").unwrap_or("").split(';').next().unwrap_or("");
        if !kind.trim().eq_ignore_ascii_case(rpc::EVENT_STREAM) {
            return Err(Error::Malformed("not a stream of events"));
        }
        let deadline = start.checked_add(self.longest_stream).ok_or(Error::BadRequest("the time for a stream is too long"))?;
        Ok(Stream::new(opened.body, deadline, self.options.max_body))
    }

    fn request(&self, chat: &Chat, stream: bool) -> Result<Request, Error> {
        let mut request = Request::new("POST", &self.url)?
            .header("Content-Type", "application/json")?
            .header("Accept", if stream { rpc::EVENT_STREAM } else { "application/json" })?;
        if let Some(key) = &self.key {
            if key.is_empty() {
                return Err(Error::BadRequest("the key is empty"));
            }
            if !(request.url().secure || self.allow_cleartext_key || is_this_machine(&request.url().host)) {
                return Err(Error::BadRequest("the key would go in clear text: use https://, or allow_cleartext_key on a private network"));
            }
            request = request.header("Authorization", &format!("Bearer {key}"))?;
        }
        Ok(request.body(chat.to_json(stream)?.as_bytes()))
    }
}

fn is_this_machine(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// The body of an answer that refuses a stream, as far as it came in time
/// and up to `MAX_ERROR_BODY`: the status is worth telling without it.
fn read_refusal(body: &mut client::Body, start: Instant, time: Duration) -> Vec<u8> {
    let mut held = Vec::new();
    let mut buf = [0u8; 4096];
    while held.len() < MAX_ERROR_BODY && start.elapsed() < time {
        match body.read(&mut buf) {
            Ok(n) if n > 0 => held.extend_from_slice(&buf[..n]),
            _ => break,
        }
    }
    held
}

fn refusal(status: u16, retry_after: Option<&str>, body: &[u8]) -> Error {
    let message = chat::reason(body);
    if status == 429 || status == 503 {
        // The field may also hold a date, which is not read.
        let retry_after = retry_after.and_then(|text| text.trim().parse().ok()).map(Duration::from_secs);
        return Error::Busy { status, retry_after, message };
    }
    Error::Refused { status, message }
}

#[cfg(test)]
mod tests;
