//! What the stores share: where requests go, and how an answer is taken.
//!
//! Owns: `Place`, one store's address with the limits of an exchange (https with
//! the caller's roots, or plain http on this machine), and `is_name`, the
//! rule for a part of a path or host. Never absorbs: what a cloud asks or answers.

use crate::Error;
use client::request::Request;
use client::{Options, Roots};
use json::Value;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

/// The largest answer that is read. A secret has at most 65,536 bytes, and
/// JSON may write each as six.
pub const MAX_ANSWER: usize = 512 * 1024;

/// How long one read may take, unless `timeout` says otherwise.
pub const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Debug)]
pub(crate) struct Place {
    /// The scheme and authority, with no path.
    origin: String,
    pub options: Options,
}

impl Place {
    /// `host` over https. The caller has checked every part of it.
    pub fn https(host: &str, roots: Roots) -> Place {
        Place { origin: format!("https://{host}"), options: options(Some(Arc::new(roots))) }
    }

    /// A server on this machine, over plain http.
    pub fn on_this_machine(address: SocketAddr) -> Result<Place, Error> {
        if !address.ip().is_loopback() {
            return Err(Error::BadRequest("plain http is only for this machine"));
        }
        Ok(Place { origin: format!("http://{address}"), options: options(None) })
    }

    pub fn request(&self, method: &str, target: &str) -> Result<Request, Error> {
        Request::new(method, &format!("{}{target}", self.origin)).map_err(Error::Client)
    }

    /// A `GET` with an access token, as Google Cloud and Azure take it.
    pub fn get(&self, target: &str, token: &str) -> Result<Request, Error> {
        let request = self.request("GET", target)?;
        request.header("authorization", &format!("Bearer {token}")).map_err(|_| Error::BadRequest("a token with a control byte"))
    }

    /// Sends `request` and gives the JSON of a 200 answer. `code` finds the
    /// store's word for a refusal.
    pub fn send(&self, request: &Request, code: fn(&Value) -> Option<&str>) -> Result<Value, Error> {
        let response = client::send(request, &self.options).map_err(Error::Client)?;
        let answer = std::str::from_utf8(&response.body).ok().and_then(|text| json::decode(text).ok());
        if response.status != 200 {
            let code = answer.as_ref().and_then(code).unwrap_or("");
            // An error goes into logs, so what isn't one word is dropped.
            let word = code.len() <= 64 && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
            return Err(Error::Refused { status: response.status, code: if word { code.to_string() } else { String::new() } });
        }
        answer.ok_or(Error::BadAnswer("it is not JSON"))
    }
}

fn options(tls: Option<Arc<Roots>>) -> Options {
    Options { timeout: TIMEOUT, max_body: MAX_ANSWER, tls, ..Options::default() }
}

/// Whether `text` is 1 to `most` letters, digits and characters of `also`, the
/// first of them a letter or digit. Such a text is one part of a path or host,
/// with nothing to escape.
pub(crate) fn is_name(text: &str, most: usize, also: &str) -> bool {
    text.len() <= most
        && text.starts_with(|c: char| c.is_ascii_alphanumeric())
        && text.chars().all(|c| c.is_ascii_alphanumeric() || also.contains(c))
}
