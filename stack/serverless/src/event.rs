//! One HTTP event (payload version 2.0, as a Lambda function URL and an API
//! Gateway HTTP API send it) in, the app's answer out, both as JSON.
//!
//! Owns: the shape of the event and of the answer Lambda expects.
//! Never absorbs: checking a field before it becomes a line of the request,
//! which is `request`'s; routing and answering, which are `server::handle`'s.

use crate::base64;
use crate::request::{is_field_byte, is_target, Request};
use http::router::Router;
use json::Value;
use server::Handler;

/// Why an event got no answer from the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BadEvent {
    /// Not JSON at all.
    NotJson,
    /// A field the event must have is missing or of the wrong kind.
    Missing(&'static str),
    /// A field holds bytes that could end its line in the request.
    Unsafe(&'static str),
    /// `body` is marked base64 but is not.
    BadBody,
    /// A form of event that this crate does not read.
    Unsupported(&'static str),
    /// The app's answer could not be read back (too large, say).
    NoAnswer,
}

/// Answers the event `event` with `router`, giving the JSON Lambda expects.
pub fn invoke(event: &str, router: &Router<Handler>) -> Result<String, BadEvent> {
    let event = json::decode(event).map_err(|_| BadEvent::NotJson)?;
    let (request, body) = read(&event)?;
    Ok(json::encode(&answer_value(&request.answer(&body, router)?)))
}

/// The request the event stands for, and its body.
fn read(event: &Value) -> Result<(Request, Vec<u8>), BadEvent> {
    let method = event
        .get("requestContext")
        .and_then(|c| c.get("http"))
        .and_then(|h| h.get("method"))
        .and_then(Value::as_str)
        .ok_or(BadEvent::Missing("requestContext.http.method"))?;
    let path = event.get("rawPath").and_then(Value::as_str).ok_or(BadEvent::Missing("rawPath"))?;
    if !path.starts_with('/') || !path.bytes().all(is_target) {
        return Err(BadEvent::Unsafe("rawPath"));
    }
    let query = match event.get("rawQueryString") {
        None => "",
        Some(q) => q.as_str().ok_or(BadEvent::Missing("rawQueryString"))?,
    };
    if !query.bytes().all(is_target) {
        return Err(BadEvent::Unsafe("rawQueryString"));
    }
    let mut request = Request::new(method, &format!("{path}{}{query}", if query.is_empty() { "" } else { "?" }))?;
    match event.get("headers") {
        None => {}
        Some(Value::Object(headers)) => {
            for (name, value) in headers {
                request.header(name, value.as_str().ok_or(BadEvent::Missing("headers"))?)?;
            }
        }
        Some(_) => return Err(BadEvent::Missing("headers")),
    }
    match event.get("cookies") {
        None => {}
        Some(Value::Array(cookies)) => {
            let mut pairs = Vec::new();
            for cookie in cookies {
                let cookie = cookie.as_str().ok_or(BadEvent::Missing("cookies"))?;
                if cookie.is_empty() || !cookie.bytes().all(|b| is_field_byte(b) && b != b';') {
                    return Err(BadEvent::Unsafe("cookie"));
                }
                pairs.push(cookie);
            }
            if !pairs.is_empty() {
                request.header("Cookie", &pairs.join("; "))?;
            }
        }
        Some(_) => return Err(BadEvent::Missing("cookies")),
    }
    let body = match (event.get("body"), event.get("isBase64Encoded")) {
        (None | Some(Value::Null), _) => Vec::new(),
        (Some(Value::String(text)), Some(Value::Bool(true))) => base64::decode(text).ok_or(BadEvent::BadBody)?,
        (Some(Value::String(text)), _) => text.as_bytes().to_vec(),
        (Some(_), _) => return Err(BadEvent::Missing("body")),
    };
    Ok((request, body))
}

/// The app's answer as Lambda expects it.
fn answer_value(answer: &client::Response) -> Value {
    let mut headers: Vec<(String, Value)> = Vec::new();
    let mut cookies = Vec::new();
    for (name, value) in &answer.headers {
        let name = name.to_ascii_lowercase();
        match name.as_str() {
            // Each cookie on its own: joined with commas they would be read
            // as one (a date in `Expires` has a comma of its own).
            "set-cookie" => cookies.push(Value::String(value.clone())),
            "connection" | "keep-alive" | "transfer-encoding" | "content-length" => {}
            _ => match headers.iter_mut().find(|(n, _)| *n == name) {
                Some((_, Value::String(joined))) => {
                    joined.push_str(", ");
                    joined.push_str(value);
                }
                _ => headers.push((name, Value::String(value.clone()))),
            },
        }
    }
    let (body, encoded) = match std::str::from_utf8(&answer.body) {
        Ok(text) => (text.to_owned(), false),
        Err(_) => (base64::encode(&answer.body), true),
    };
    Value::Object(vec![
        ("statusCode".into(), Value::Number(f64::from(answer.status))),
        ("headers".into(), Value::Object(headers.into())),
        ("cookies".into(), Value::Array(cookies)),
        ("body".into(), Value::String(body)),
        ("isBase64Encoded".into(), Value::Bool(encoded)),
    ].into())
}
