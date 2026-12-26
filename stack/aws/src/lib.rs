// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! `aws`: one signed JSON call to a service of AWS, for the crates that speak to one (`cloud-db`, `cloud-jobs`).
//!
//! Owns: the keys of an account (`Keys`), a service in a region (`Api`), its signed request (`Api::call`), and
//! `base64`, in which these services send bytes. Never absorbs: what a service can do (its own crate), or the
//! signature itself (`object_store::sigv4`).
//!
//! The properties it keeps, tested in `tests.rs`: a key or a session token is never in `Debug` output or in an
//! error, nor is the text of an answer; requests go out over TLS or to this machine only; each is signed, with its
//! body and the session token; an answer has a size limit; a call is sent once.

use client::request::Request;
use client::url::Url;
use client::{Options, Response, Roots};
use json::Value;
use object_store::sigv4;
use object_store::{Credentials, Header};
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub use object_store::Date;

pub mod base64;
#[cfg(test)]
mod tests;

/// Why a call did not give an answer to use. No text in it is or holds a key or anything out of the answer but the
/// service's word for its refusal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The address or the region is not one that is used here. Says why.
    BadAddress(&'static str),
    /// The account's key is missing or cannot be used. Says why.
    BadKey(&'static str),
    /// The service refused: the status, and its word for it, such as `ThrottlingException`, or `""`.
    Refused(u16, String),
    /// No answer. The service may have done what was asked.
    Connection(client::Error),
    /// The answer is not what the service sends.
    Unreadable,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::BadAddress(why) | Error::BadKey(why) => f.write_str(why),
            Error::Refused(status, word) => write!(f, "the service answered {status} {word}"),
            Error::Connection(error) => write!(f, "no answer: {error:?}"),
            Error::Unreadable => f.write_str("the answer cannot be read"),
        }
    }
}

impl std::error::Error for Error {}

/// The keys of an AWS account or role.
#[derive(Clone)]
pub struct Keys {
    credentials: Credentials,
    session: Option<String>,
}

impl Keys {
    /// `session` is the session token that comes with temporary keys.
    pub fn new(access_key: &str, secret_key: &str, session: Option<&str>) -> Result<Keys, Error> {
        // Both of these stand in a header.
        let fits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_graphic());
        if !fits(access_key) || !session.is_none_or(fits) {
            return Err(Error::BadKey("the access key or the session token is empty or has characters that none has"));
        }
        if secret_key.is_empty() {
            return Err(Error::BadKey("the secret key is empty"));
        }
        Ok(Keys { credentials: Credentials::new(access_key, secret_key), session: session.map(str::to_string) })
    }

    /// From `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` and, for temporary keys, `AWS_SESSION_TOKEN`, which a
    /// function on AWS Lambda has.
    pub fn from_env() -> Result<Keys, Error> {
        Keys::from(|name| std::env::var(name).ok())
    }

    pub(crate) fn from(variable: impl Fn(&str) -> Option<String>) -> Result<Keys, Error> {
        let access = variable("AWS_ACCESS_KEY_ID").ok_or(Error::BadKey("AWS_ACCESS_KEY_ID is not set"))?;
        let secret = variable("AWS_SECRET_ACCESS_KEY").ok_or(Error::BadKey("AWS_SECRET_ACCESS_KEY is not set"))?;
        // Set but empty is how some tools say that there is none.
        let session = variable("AWS_SESSION_TOKEN").filter(|token| !token.is_empty());
        Keys::new(&access, &secret, session.as_deref())
    }
}

impl fmt::Debug for Keys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Keys(hidden)")
    }
}

/// One service of AWS in one region.
#[derive(Clone, Debug)]
pub struct Api {
    /// With no `/` at the end.
    address: String,
    /// The value of `Host`, which is signed.
    host: String,
    region: String,
    service: &'static str,
    kind: &'static str,
    keys: Keys,
    options: Options,
    now: fn() -> Date,
}

impl Api {
    /// The `service` in `region`, such as `dynamodb` in `eu-central-1`. Its certificate has to chain to one of
    /// `roots`. `kind` is the content type of its calls, such as `application/x-amz-json-1.0`.
    pub fn new(service: &'static str, kind: &'static str, region: &str, keys: Keys, roots: Arc<Roots>) -> Result<Api, Error> {
        Api::at(&format!("https://{service}.{region}.amazonaws.com"), service, kind, region, keys, roots)
    }

    /// The same at another address: a private endpoint, or an emulator on this machine. A plain `http` address of
    /// another machine is refused, since all would cross the network for anyone to read.
    pub fn at(address: &str, service: &'static str, kind: &'static str, region: &str, keys: Keys, roots: Arc<Roots>) -> Result<Api, Error> {
        if region.is_empty() || !region.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') {
            return Err(Error::BadAddress("not the name of a region"));
        }
        let url = Url::parse(address).map_err(|_| Error::BadAddress("the address is not a URL"))?;
        let here = url.host == "localhost" || url.host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback());
        if !url.secure && !here {
            return Err(Error::BadAddress("another machine is reached over https only"));
        }
        if url.target != "/" {
            return Err(Error::BadAddress("the address has a path"));
        }
        let options = Options { timeout: Duration::from_secs(10), max_body: 1 << 20, tls: Some(roots), ..Options::default() };
        let address = address.trim_end_matches('/').to_string();
        Ok(Api { address, host: url.authority(), region: region.to_string(), service, kind, keys, options, now })
    }

    /// How long a call may take, and the most bytes of an answer. Without this, 10 seconds and 1 MiB.
    pub fn limits(mut self, timeout: Duration, max_answer: usize) -> Api {
        (self.options.timeout, self.options.max_body) = (timeout, max_answer);
        self
    }

    /// Another clock than that of this machine, for tests.
    pub fn clock(mut self, now: fn() -> Date) -> Api {
        self.now = now;
        self
    }

    /// Asks for `action`, such as `DynamoDB_20120810.GetItem`, and gives the answer. It is sent once: whether a second
    /// time does harm is for the caller to know.
    pub fn call(&self, action: &str, asked: &Value) -> Result<Value, Error> {
        read(&self.done(action, asked)?).ok_or(Error::Unreadable)
    }

    /// The same for an action whose answer has nothing to read, such as `AmazonSQS.DeleteMessage`.
    pub fn tell(&self, action: &str, asked: &Value) -> Result<(), Error> {
        self.done(action, asked).map(|_| ())
    }

    fn done(&self, action: &str, asked: &Value) -> Result<Response, Error> {
        let response = self.send(action, json::encode(asked).as_bytes())?;
        if response.status != 200 {
            return Err(Error::Refused(response.status, word(&response)));
        }
        Ok(response)
    }

    fn send(&self, action: &str, body: &[u8]) -> Result<Response, Error> {
        let mut headers = vec![Header::new("Content-Type", self.kind), Header::new("X-Amz-Target", action)];
        headers.extend(self.keys.session.iter().map(|token| Header::new("X-Amz-Security-Token", token)));
        let keys = &self.keys.credentials;
        let signed = sigv4::sign(keys, "POST", "/", "", &headers, body, &(self.now)(), &self.region, self.service, &self.host);
        headers.push(Header::new("X-Amz-Date", &signed.amz_date));
        headers.push(Header::new("X-Amz-Content-Sha256", &signed.content_sha256));
        headers.push(Header::new("Authorization", &signed.authorization));
        let mut request = Request::new("POST", &format!("{}/", self.address)).map_err(Error::Connection)?.body(body);
        for header in &headers {
            request = request.header(&header.name, &header.value).map_err(Error::Connection)?;
        }
        client::send(&request, &self.options).map_err(Error::Connection)
    }
}

/// The time of this machine, in UTC. A service refuses one that is more than 15 minutes off.
fn now() -> Date {
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (day, rest) = (datetime::calendar::Date::from_days((seconds / 86400) as i64), (seconds % 86400) as u32);
    Date { year: day.year(), month: day.month(), day: day.day(), hour: rest / 3600, minute: rest / 60 % 60, second: rest % 60 }
}

fn read(response: &Response) -> Option<Value> {
    json::decode(std::str::from_utf8(&response.body).ok()?).ok()
}

/// The word is in `__type`, after a `#` if there is one. The message next to it is left out: it may repeat what was sent.
fn word(response: &Response) -> String {
    let answer = read(response);
    let word = answer.as_ref().and_then(|a| a.get("__type")).and_then(|t| t.as_str()).unwrap_or("");
    let word = word.rsplit('#').next().unwrap_or("");
    if word.len() <= 64 && word.bytes().all(|b| b.is_ascii_alphanumeric()) { word.to_string() } else { String::new() }
}
