// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Access tokens: where they come from, and how long one is used.

use crate::{json, Error};
use client::request::Request;
use client::{Options, Roots};
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// A token with less time left than this is replaced. The metadata server gives out the same token until it has five
/// minutes left, so asking earlier would bring nothing new.
pub const RENEW: Duration = Duration::from_secs(4 * 60);

/// The longest token that is taken.
const MAX_TOKEN: usize = 16 * 1024;

const METADATA: &str = "http://metadata.google.internal";
const PATH: &str = "/computeMetadata/v1/instance/service-accounts/default/token";

/// An access token. Whoever has it can use the account until it ends, so `Debug` does not show it.
#[derive(Clone, PartialEq, Eq)]
pub struct Token(String);

impl Token {
    /// Refuses what could not stand in a header.
    pub fn new(text: &str) -> Result<Token, Error> {
        if (1..=MAX_TOKEN).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_graphic()) {
            Ok(Token(text.to_string()))
        } else {
            Err(Error::NoToken("it is empty, too long or has characters that no token has".into()))
        }
    }

    /// The token itself, for a client that takes it as text, such as `secret_store::google`.
    pub fn text(&self) -> &str {
        &self.0
    }

    /// The value of `Authorization`, for a request to a service of the cloud. It holds the token.
    pub fn header(&self) -> String {
        format!("Bearer {}", self.0)
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(hidden)")
    }
}

type Source = Box<dyn Fn() -> Result<(Token, Duration), Error> + Send + Sync>;

/// The account's current token.
pub struct Tokens {
    source: Source,
    /// The last one, and when it ends.
    current: Mutex<Option<(Token, Instant)>>,
}

impl Tokens {
    /// From a function that gets a new token and says how long it lasts.
    pub fn new(source: impl Fn() -> Result<(Token, Duration), Error> + Send + Sync + 'static) -> Tokens {
        Tokens { source: Box::new(source), current: Mutex::new(None) }
    }

    /// Of the service account that this machine, container or function of Google Cloud runs as. Its metadata server
    /// gives them out, over a plain connection that does not leave the host.
    pub fn of_this_machine() -> Tokens {
        Tokens::from_metadata(METADATA)
    }

    /// The same from another address, such as the emulator of a metadata server.
    pub fn from_metadata(address: &str) -> Tokens {
        let url = format!("{address}{PATH}");
        Tokens::new(move || ask(&url))
    }

    /// The token to use now.
    pub fn get(&self) -> Result<Token, Error> {
        // Held while a new one is fetched, so that many threads fetch one. A panic leaves the old one or none.
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((token, end)) = &*current {
            if end.saturating_duration_since(Instant::now()) >= RENEW {
                return Ok(token.clone());
            }
        }
        let asked = Instant::now();
        let (token, lasts) = (self.source)()?;
        // A time that the clock cannot hold is as good as none: the next call fetches again.
        *current = asked.checked_add(lasts).map(|end| (token.clone(), end));
        Ok(token)
    }

    /// Forgets `refused`, unless another thread has replaced it already. It can end early: the account's keys were
    /// changed, or the machine slept and its clock with it.
    pub fn forget(&self, refused: &Token) {
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        if current.as_ref().is_some_and(|(token, _)| token == refused) {
            *current = None;
        }
    }
}

impl fmt::Debug for Tokens {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Tokens(hidden)")
    }
}

fn ask(url: &str) -> Result<(Token, Duration), Error> {
    fetch("the metadata server", Request::new("GET", url).and_then(|r| r.header("Metadata-Flavor", "Google")), None)
}

/// Sends the request to `who`, which answers with a token.
pub(crate) fn fetch(who: &str, request: Result<Request, client::Error>, tls: Option<Arc<Roots>>) -> Result<(Token, Duration), Error> {
    let failed = |error: client::Error| Error::NoToken(format!("{who} did not answer: {error:?}"));
    let options = Options { timeout: Duration::from_secs(10), max_body: 64 * 1024, tls, ..Options::default() };
    let response = client::send(&request.map_err(failed)?, &options).map_err(failed)?;
    if response.status != 200 {
        return Err(Error::NoToken(format!("{who} answered {}{}", response.status, why(&response.body))));
    }
    read(&response.body).ok_or_else(|| Error::NoToken(format!("the answer of {who} cannot be read")))?
}

/// The word for a refusal (RFC 6749, 5.2), if there is one. The rest of the answer may repeat what was sent.
fn why(body: &[u8]) -> String {
    let answer = json(body);
    match answer.as_ref().and_then(|a| a.get("error")).and_then(|e| e.as_str()) {
        // By far the most common reasons, of which the word says nothing.
        Some("invalid_grant") => " invalid_grant: the key was deleted, or this machine's clock is wrong".into(),
        Some(word) if word.len() <= 64 && word.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') => format!(" {word}"),
        _ => String::new(),
    }
}

/// `{"access_token": .., "expires_in": SECONDS, "token_type": "Bearer"}`
fn read(body: &[u8]) -> Option<Result<(Token, Duration), Error>> {
    let answer = json(body)?;
    if !answer.get("token_type")?.as_str()?.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let lasts = Duration::try_from_secs_f64(answer.get("expires_in")?.as_f64()?).ok()?;
    Some(Token::new(answer.get("access_token")?.as_str()?).map(|token| (token, lasts)))
}
