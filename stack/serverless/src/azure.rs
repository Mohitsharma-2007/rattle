//! Azure Functions: a custom handler.
//!
//! The Functions host starts the program and sends it one POST per call, to
//! `/FunctionName` at the port that `FUNCTIONS_CUSTOMHANDLER_PORT` names. The
//! body is JSON, `{"Data", "Metadata"}`. For an HTTP trigger `Data` holds the
//! client's request, and the answer goes back inside JSON too.
//!
//! Owns: the port, and those two shapes.
//! Never absorbs: the data of other triggers (a queue, a timer): the app gets
//! the host's own POST and answers it.

use crate::event::BadEvent;
use crate::request::{is_framing, refusal, target_of, unchanged, Request};
use http::response::Response;
use http::router::Router;
use json::Value;
use server::{Call, Handler};
use std::io;
use std::net::{Ipv4Addr, TcpListener};

/// The names that `function.json` must give the HTTP trigger and its output.
/// The trigger is known by its name, never by how its data looks: the data
/// of a queue is a stranger's, and could look like a request.
const TRIGGER: &str = "req";
const OUTPUT: &str = "res";

/// Serves `router` to the Functions host on this machine, until the listener
/// fails. For `enableForwardingHttpRequest` use `run_forwarded`.
pub fn run(router: Router<Handler>) -> io::Result<()> {
    serve(listener()?, router)
}

/// Like `run`, where `host.json` has the host send the client's own request
/// (`enableForwardingHttpRequest` or `enableProxyingHttpRequest`).
pub fn run_forwarded(router: Router<Handler>) -> io::Result<()> {
    server::serve(listener()?, router)
}

fn listener() -> io::Result<TcpListener> {
    TcpListener::bind((Ipv4Addr::LOCALHOST, crate::port("FUNCTIONS_CUSTOMHANDLER_PORT")?.unwrap_or(8080)))
}

/// Serves `router` to the Functions host at `listener`.
pub fn serve(listener: TcpListener, router: Router<Handler>) -> io::Result<()> {
    server::serve(listener, Router::new().fallback(Box::new(move |call| invoke(call, &router).unwrap_or_else(|bad| refusal(&bad)))))
}

fn invoke(call: &Call, router: &Router<Handler>) -> Result<Response, BadEvent> {
    let event = std::str::from_utf8(call.body).ok().and_then(|text| json::decode(text).ok()).ok_or(BadEvent::NotJson)?;
    let Some(data @ Value::Object(_)) = event.get("Data") else { return Err(BadEvent::Missing("Data")) };
    let Some(trigger) = data.get(TRIGGER) else { return unchanged(call, router) };
    let text = |name: &'static str| trigger.get(name).and_then(Value::as_str).ok_or(BadEvent::Missing(name));
    let mut request = Request::new(text("Method")?, &target_of(text("Url")?))?;
    match trigger.get("Headers") {
        None | Some(Value::Null) => {}
        Some(Value::Object(headers)) => {
            for (name, values) in headers {
                let Value::Array(values) = values else { return Err(BadEvent::Missing("Headers")) };
                for value in values {
                    request.header(name, value.as_str().ok_or(BadEvent::Missing("Headers"))?)?;
                }
            }
        }
        Some(_) => return Err(BadEvent::Missing("Headers")),
    }
    let body = match trigger.get("Body") {
        None | Some(Value::Null) => "",
        Some(body) => body.as_str().ok_or(BadEvent::Missing("Body"))?,
    };
    let (output, logs) = match output(&request.answer(body.as_bytes(), router)?) {
        Ok(output) => (output, Vec::new()),
        Err(reason) => (response(500, Vec::new(), "internal server error"), vec![Value::String(reason.to_owned())]),
    };
    let said = Value::Object(vec![
        ("Outputs".into(), Value::Object(vec![(OUTPUT.into(), output)].into())),
        ("Logs".into(), Value::Array(logs)),
        ("ReturnValue".into(), Value::Null),
    ].into());
    let mut answer = Response::new(200).header("Content-Type", "application/json").map_err(|_| BadEvent::NoAnswer)?;
    answer.body = json::encode(&said).into_bytes();
    Ok(answer)
}

/// The app's answer as the HTTP output takes it, or why it can't.
fn output(answer: &client::Response) -> Result<Value, &'static str> {
    let body = std::str::from_utf8(&answer.body).map_err(|_| "the answer is not text: it needs enableForwardingHttpRequest")?;
    let mut headers: Vec<(String, Value)> = Vec::new();
    for (name, value) in answer.headers.iter().filter(|(name, _)| !is_framing(name)) {
        let name = name.to_ascii_lowercase();
        match headers.iter_mut().find(|(n, _)| *n == name) {
            // Joined with commas, two cookies would be read as one.
            Some(_) if name == "set-cookie" => return Err("the answer sets several cookies: it needs enableForwardingHttpRequest"),
            Some((_, Value::String(joined))) => {
                joined.push_str(", ");
                joined.push_str(value);
            }
            _ => headers.push((name, Value::String(value.clone()))),
        }
    }
    Ok(response(answer.status, headers, body))
}

fn response(status: u16, headers: Vec<(String, Value)>, body: &str) -> Value {
    Value::Object(vec![
        ("statusCode".into(), Value::Number(f64::from(status))),
        ("headers".into(), Value::Object(headers.into())),
        ("body".into(), Value::String(body.to_owned())),
    ].into())
}
