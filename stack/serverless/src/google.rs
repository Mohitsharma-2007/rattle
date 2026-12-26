//! Google Cloud: functions on Cloud Run.
//!
//! The platform talks plain HTTP to the port that `PORT` names, one request
//! per call, so a function that answers requests is the app on a socket. A
//! function that takes events gets each as a CloudEvent in a POST, and
//! `on_event` makes a handler of it.
//!
//! Owns: the port, and reading a CloudEvent (version 1.0, HTTP binding).
//! Never absorbs: the meaning of an event's data, which is the app's.

use crate::base64;
use crate::event::BadEvent;
use crate::request::refusal;
use http::response::Response;
use http::router::{percent_decode, Router};
use json::Value;
use server::{Call, Handler};
use std::io;
use std::net::{Ipv4Addr, TcpListener};

/// Serves `router` on every address, at the port in `PORT` (8080 without it),
/// until the listener fails.
pub fn run(router: Router<Handler>) -> io::Result<()> {
    let port = crate::port("PORT")?.unwrap_or(8080);
    server::serve(TcpListener::bind((Ipv4Addr::UNSPECIFIED, port))?, router)
}

/// A CloudEvent. `id` and `source` together name it: the platform may send
/// the same one again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub id: String,
    pub source: String,
    /// `type`, such as `google.cloud.storage.object.v1.finalized`.
    pub kind: String,
    pub subject: Option<String>,
    pub time: Option<String>,
    /// The media type of `data`, where the event says one.
    pub content_type: Option<String>,
    pub data: Vec<u8>,
}

/// Makes a handler for events, for a `POST /` route. 204 tells the platform
/// that the event is done. An error is a 500 and a bad event a 400; the
/// platform sends both again when the trigger is set to retry.
pub fn on_event<E>(f: impl Fn(&Event) -> Result<(), E> + Send + Sync + 'static) -> Handler {
    Box::new(move |call| match event(call) {
        Ok(event) => match f(&event) {
            Ok(()) => Response::new(204),
            Err(_) => Response::text(500, "the event failed"),
        },
        Err(bad) => refusal(&bad),
    })
}

/// Reads the CloudEvent in `call`: its attributes in `ce-` headers and its
/// data in the body, or all of it in the body as JSON.
pub fn event(call: &Call) -> Result<Event, BadEvent> {
    let content_type = call.request.header("Content-Type");
    let media = media_type(content_type.unwrap_or_default());
    if media == "application/cloudevents+json" {
        return in_json(call.body);
    }
    if media.starts_with("application/cloudevents") {
        return Err(BadEvent::Unsupported("Content-Type"));
    }
    let attribute = |header: &'static str| match call.request.header(header) {
        None => Ok(None),
        Some(value) => percent_decode(value).map(Some).ok_or(BadEvent::Unsafe(header)),
    };
    let needed = |header| attribute(header)?.filter(|value| !value.is_empty()).ok_or(BadEvent::Missing(header));
    if needed("ce-specversion")? != "1.0" {
        return Err(BadEvent::Unsupported("ce-specversion"));
    }
    Ok(Event {
        id: needed("ce-id")?,
        source: needed("ce-source")?,
        kind: needed("ce-type")?,
        subject: attribute("ce-subject")?,
        time: attribute("ce-time")?,
        content_type: content_type.map(str::to_owned),
        data: call.body.to_vec(),
    })
}

fn in_json(body: &[u8]) -> Result<Event, BadEvent> {
    let event = std::str::from_utf8(body).ok().and_then(|text| json::decode(text).ok()).ok_or(BadEvent::NotJson)?;
    let attribute = |name: &'static str| match event.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(BadEvent::Missing(name)),
    };
    let needed = |name| attribute(name)?.filter(|value| !value.is_empty()).ok_or(BadEvent::Missing(name));
    if needed("specversion")? != "1.0" {
        return Err(BadEvent::Unsupported("specversion"));
    }
    let content_type = attribute("datacontenttype")?;
    let media = media_type(content_type.as_deref().unwrap_or("application/json"));
    let is_json = media.ends_with("/json") || media.ends_with("+json");
    let data = match (event.get("data"), event.get("data_base64")) {
        (None, None) => Vec::new(),
        (None, Some(text)) => text.as_str().and_then(base64::decode).ok_or(BadEvent::BadBody)?,
        // Text of another type is the data itself, not JSON of it.
        (Some(Value::String(text)), None) if !is_json => text.as_bytes().to_vec(),
        (Some(value), None) => json::encode(value).into_bytes(),
        (Some(_), Some(_)) => return Err(BadEvent::BadBody),
    };
    Ok(Event {
        id: needed("id")?,
        source: needed("source")?,
        kind: needed("type")?,
        subject: attribute("subject")?,
        time: attribute("time")?,
        content_type,
        data,
    })
}

/// A media type without its parameters, in small letters.
fn media_type(value: &str) -> String {
    value.split(';').next().unwrap_or_default().trim().to_ascii_lowercase()
}
