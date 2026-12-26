//! The Lambda runtime loop: ask the runtime API for the next event, answer
//! it, post the answer, again.
//!
//! Owns: the runtime API's paths and what to do when it refuses.
//! Never absorbs: reading an event, which is `event`'s.

use crate::event::{invoke, BadEvent};
use client::request::Request;
use client::Options;
use http::router::Router;
use json::Value;
use server::Handler;
use std::time::Duration;

/// The runtime API's version, as its paths name it.
const VERSION: &str = "2018-06-01";
/// How long to wait for the next event: the runtime API answers only when
/// one comes, and the function is frozen in between.
const WAIT: Duration = Duration::from_secs(24 * 60 * 60);
/// The longest request id; they are UUIDs, so this is generous.
const MAX_ID: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// `AWS_LAMBDA_RUNTIME_API` is missing or not a host and port.
    BadApi,
    /// The runtime API could not be reached or gave an unreadable answer.
    Runtime(client::Error),
    /// The runtime API refused; the function should end and be restarted.
    Status(u16),
}

impl From<client::Error> for Error {
    fn from(e: client::Error) -> Error {
        Error::Runtime(e)
    }
}

/// Serves `router` as a Lambda function, at the runtime API that
/// `AWS_LAMBDA_RUNTIME_API` names, until the runtime API fails.
pub fn run(router: &Router<Handler>) -> Result<(), Error> {
    let api = std::env::var("AWS_LAMBDA_RUNTIME_API").map_err(|_| Error::BadApi)?;
    serve(&api, router, None).map(drop)
}

/// Serves `router` at the runtime API at `api` (`host:port`), for at most
/// `limit` events, and says how many it took.
pub fn serve(api: &str, router: &Router<Handler>, limit: Option<usize>) -> Result<usize, Error> {
    if api.is_empty() || !api.bytes().all(|b| b.is_ascii_alphanumeric() || b".-:[]".contains(&b)) {
        return Err(Error::BadApi);
    }
    let base = format!("http://{api}/{VERSION}/runtime/invocation");
    let waiting = Options { timeout: WAIT, ..Options::default() };
    let mut taken = 0;
    while limit.is_none_or(|limit| taken < limit) {
        let next = client::send(&Request::new("GET", &format!("{base}/next"))?, &waiting)?;
        if next.status != 200 {
            return Err(Error::Status(next.status));
        }
        taken += 1;
        // The id goes into the path we post to: one that could change the
        // path gets nothing posted, and the runtime times the event out.
        let Some(id) = next.header("Lambda-Runtime-Aws-Request-Id").filter(|id| is_id(id)) else { continue };
        let answer = std::str::from_utf8(&next.body).map_err(|_| BadEvent::NotJson).and_then(|event| invoke(event, router));
        let (path, body) = match answer {
            Ok(answer) => ("response", answer),
            Err(bad) => ("error", failure(&bad)),
        };
        let post = Request::new("POST", &format!("{base}/{id}/{path}"))?.header("Content-Type", "application/json")?.body(body.as_bytes());
        let posted = client::send(&post, &Options::default())?;
        // 500 from the runtime API means the function must end (its docs:
        // "the runtime should exit promptly"); a 4xx is about this one event.
        if posted.status >= 500 {
            return Err(Error::Status(posted.status));
        }
    }
    Ok(taken)
}

fn is_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_ID && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// What the runtime API's `error` path takes.
fn failure(bad: &BadEvent) -> String {
    json::encode(&Value::Object(vec![
        ("errorMessage".into(), Value::String(format!("{bad:?}"))),
        ("errorType".into(), Value::String("BadEvent".into())),
    ].into()))
}
