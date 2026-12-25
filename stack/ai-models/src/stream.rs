//! An answer in pieces: server-sent events, each with a bit of the text.
//!
//! Owns: `Stream`, which reads them and knows whether the answer is
//! complete.
//! Never absorbs: the format of an event (`rpc::sse`) or of the JSON in it
//! (`chat.rs`).

use crate::chat::{self, Stop, Usage};
use crate::Error;
use json::Value;
use rpc::sse::Parser;
use std::collections::VecDeque;
use std::io::{ErrorKind, Read};
use std::time::Instant;

/// The text of an answer, in pieces as they arrive. It ends with `None` only
/// when the service said why the model stopped; a stream that ends before
/// that gives `Error::Cut`, after the pieces that did come. Dropping it hangs
/// up, which tells most services to stop writing.
pub struct Stream {
    body: client::Body,
    parser: Parser,
    /// Pieces that were read and not given yet.
    ready: VecDeque<String>,
    deadline: Instant,
    /// Bytes that may still come.
    left: usize,
    stop: Option<Stop>,
    usage: Option<Usage>,
    /// What to give after `ready`.
    failed: Option<Error>,
    ended: bool,
}

impl Stream {
    pub(crate) fn new(body: client::Body, deadline: Instant, most: usize) -> Stream {
        Stream {
            body,
            parser: Parser::new(),
            ready: VecDeque::new(),
            deadline,
            left: most,
            stop: None,
            usage: None,
            failed: None,
            ended: false,
        }
    }

    /// Why the model stopped; known once the stream has ended.
    pub fn stop(&self) -> Option<&Stop> {
        self.stop.as_ref()
    }

    /// What the service counted. Many send it only when `Chat::extra` asks
    /// with `stream_options`.
    pub fn usage(&self) -> Option<Usage> {
        self.usage
    }

    /// The time for the whole stream has not passed.
    fn check_deadline(&self) -> Result<(), Error> {
        if Instant::now() >= self.deadline {
            return Err(Error::Timeout);
        }
        Ok(())
    }

    /// Waits for more bytes and reads the events in them.
    fn fill(&mut self) -> Result<(), Error> {
        self.check_deadline()?;
        let mut buf = [0u8; 4096];
        let n = self.body.read(&mut buf).map_err(|e| match e.kind() {
            ErrorKind::TimedOut | ErrorKind::WouldBlock => Error::Timeout,
            ErrorKind::UnexpectedEof => Error::Cut,
            ErrorKind::InvalidData => Error::Malformed("the chunked coding"),
            kind => Error::Connection(client::Error::Io(kind)),
        })?;
        // A read may have waited right up to the limit, so look again.
        self.check_deadline()?;
        if n == 0 {
            return self.end();
        }
        self.left = self.left.checked_sub(n).ok_or(Error::TooLarge("the stream"))?;
        for event in self.parser.feed(&buf[..n]).map_err(|_| Error::TooLarge("an event"))? {
            if event.data == "[DONE]" {
                return self.end();
            }
            self.take(&chat::decode(event.data.as_bytes())?)?;
        }
        Ok(())
    }

    fn take(&mut self, piece: &Value) -> Result<(), Error> {
        if piece.get("error").is_some_and(|error| *error != Value::Null) {
            return Err(Error::Failed(chat::reason_in(piece)));
        }
        self.usage = Usage::read(piece).or(self.usage);
        // The piece with the usage has no choice.
        let Some(choice) = chat::choice(piece) else { return Ok(()) };
        if let Some(delta) = choice.get("delta") {
            let text = chat::text(delta)?;
            if !text.is_empty() {
                self.ready.push_back(text.to_string());
            }
        }
        self.stop = chat::stop(choice).or(self.stop.take());
        Ok(())
    }

    fn end(&mut self) -> Result<(), Error> {
        if self.stop.is_none() {
            return Err(Error::Cut);
        }
        self.ended = true;
        Ok(())
    }
}

impl Iterator for Stream {
    type Item = Result<String, Error>;

    fn next(&mut self) -> Option<Result<String, Error>> {
        loop {
            if let Some(text) = self.ready.pop_front() {
                return Some(Ok(text));
            }
            if let Some(error) = self.failed.take() {
                self.ended = true;
                return Some(Err(error));
            }
            if self.ended {
                return None;
            }
            self.failed = self.fill().err();
        }
    }
}
