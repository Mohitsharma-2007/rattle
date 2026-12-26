use crate::{invoke, serve, BadEvent, Error};
use http::response::Response;
use http::router::Router;
use json::Value;
use server::{Call, Handler};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;

mod clouds;
mod edge;

fn handler(f: impl Fn(&Call) -> Response + Send + Sync + 'static) -> Handler {
    Box::new(f)
}

fn app(calls: Arc<AtomicUsize>) -> Router<Handler> {
    let counted = calls.clone();
    Router::new()
        .route(
            "GET",
            "/notes/:id",
            handler(move |call| {
                counted.fetch_add(1, Ordering::SeqCst);
                let text = format!(
                    "note {} {} {}",
                    call.param("id").unwrap_or(""),
                    call.request.query.as_deref().unwrap_or(""),
                    call.request.header("cookie").unwrap_or("")
                );
                Response::text(200, &text)
                    .header("Set-Cookie", "a=1; Expires=Wed, 21 Oct 2026 07:28:00 GMT")
                    .unwrap()
                    .header("Set-Cookie", "b=2")
                    .unwrap()
                    .header("Cache-Control", "no-store")
                    .unwrap()
            }),
        )
        .route(
            "POST",
            "/echo",
            handler(move |call| {
                calls.fetch_add(1, Ordering::SeqCst);
                let mut response = Response::new(200);
                response.body = call.body.to_vec();
                response
            }),
        )
}

fn event(method: &str, path: &str, extra: &str) -> String {
    format!(
        r#"{{"version":"2.0","rawPath":"{path}","requestContext":{{"http":{{"method":"{method}"}}}},"headers":{{"host":"fn.example"}}{extra}}}"#
    )
}

fn field<'a>(answer: &'a Value, key: &str) -> &'a Value {
    answer.get(key).unwrap_or_else(|| panic!("no {key} in the answer"))
}

#[test]
fn an_event_reaches_the_route_and_comes_back_as_lambda_json() {
    let calls = Arc::new(AtomicUsize::new(0));
    let router = app(calls.clone());
    let extra = r#","rawQueryString":"sort=new","cookies":["session=x","theme=dark"]"#;
    let answer = json::decode(&invoke(&event("GET", "/notes/7", extra), &router).unwrap()).unwrap();
    assert_eq!(field(&answer, "statusCode"), &Value::Number(200.0));
    assert_eq!(field(&answer, "body").as_str(), Some("note 7 sort=new session=x; theme=dark"));
    assert_eq!(field(&answer, "isBase64Encoded"), &Value::Bool(false));
    let cookies = Value::Array(vec![
        Value::String("a=1; Expires=Wed, 21 Oct 2026 07:28:00 GMT".into()),
        Value::String("b=2".into()),
    ]);
    assert_eq!(field(&answer, "cookies"), &cookies);
    let headers = field(&answer, "headers");
    assert_eq!(headers.get("cache-control").and_then(Value::as_str), Some("no-store"));
    for framing in ["content-length", "connection", "set-cookie"] {
        assert_eq!(headers.get(framing), None, "{framing} is not Lambda's to get");
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    // The same router's 404 and 405, unchanged.
    let missing = json::decode(&invoke(&event("GET", "/nothing", ""), &router).unwrap()).unwrap();
    assert_eq!(field(&missing, "statusCode"), &Value::Number(404.0));
    let wrong = json::decode(&invoke(&event("DELETE", "/echo", ""), &router).unwrap()).unwrap();
    assert_eq!(field(&wrong, "statusCode"), &Value::Number(405.0));
}

#[test]
fn a_binary_body_goes_both_ways_in_base64_with_its_real_length() {
    let calls = Arc::new(AtomicUsize::new(0));
    let router = app(calls);
    let binary = r#","body":"AP8B","isBase64Encoded":true"#;
    let answer = json::decode(&invoke(&event("POST", "/echo", binary), &router).unwrap()).unwrap();
    assert_eq!(field(&answer, "body").as_str(), Some("AP8B"));
    assert_eq!(field(&answer, "isBase64Encoded"), &Value::Bool(true));
    // A Content-Length from the client is dropped: the body's own counts.
    let lying = r#","rawQueryString":"","headers":{"host":"fn.example","content-length":"999"},"body":"hi""#;
    let text = event("POST", "/echo", "").replace(r#","headers":{"host":"fn.example"}"#, lying);
    let answer = json::decode(&invoke(&text, &router).unwrap()).unwrap();
    assert_eq!(field(&answer, "body").as_str(), Some("hi"));
    assert_eq!(field(&answer, "isBase64Encoded"), &Value::Bool(false));
    let broken = r#","body":"AP8","isBase64Encoded":true"#;
    assert_eq!(invoke(&event("POST", "/echo", broken), &router), Err(BadEvent::BadBody));
}

#[test]
fn fields_that_could_smuggle_a_line_are_refused_before_the_app() {
    let calls = Arc::new(AtomicUsize::new(0));
    let router = app(calls.clone());
    let cases = [
        (event("GET", "/notes/7", r#","cookies":["a=b\r\nX-Admin: 1"]"#), "cookie"),
        (event("GET", "/notes/7", r#","cookies":["a=b; admin=1"]"#), "cookie"),
        (event("GET", "/notes/7 HTTP/1.1\\r\\nX-Admin: 1\\r\\nY:", ""), "rawPath"),
        (event("GET", "notes/7", ""), "rawPath"),
        (event("GET", "/notes/7", r#","rawQueryString":"a=1 HTTP/1.1""#), "rawQueryString"),
        (event("GET /admin", "/notes/7", ""), "method"),
        (event("GET", "/notes/7", "").replace(r#""host":"fn.example""#, r#""host":"fn.example\r\nX-Admin: 1""#), "header value"),
        (event("GET", "/notes/7", "").replace(r#""host":"fn.example""#, r#""x admin":"1""#), "header name"),
    ];
    for (text, field) in cases {
        assert_eq!(invoke(&text, &router), Err(BadEvent::Unsafe(field)), "{text}");
    }
    assert_eq!(calls.load(Ordering::SeqCst), 0, "the app saw a refused event");
    assert_eq!(invoke("{", &router), Err(BadEvent::NotJson));
    assert_eq!(invoke(r#"{"rawPath":"/"}"#, &router), Err(BadEvent::Missing("requestContext.http.method")));
}

/// A stand-in for the Lambda runtime API: hands out `events` in order (each
/// a request id and a body), then records each post as (path, body).
fn runtime_api(events: Vec<(&'static str, String)>, connections: usize) -> (String, thread::JoinHandle<Vec<(String, String)>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let handle = thread::spawn(move || {
        let mut events = events.into_iter();
        let mut posts = Vec::new();
        for _ in 0..connections {
            let (mut stream, _) = listener.accept().unwrap();
            let mut bytes = Vec::new();
            let mut buf = [0u8; 4096];
            let (head_end, length) = loop {
                let n = stream.read(&mut buf).unwrap();
                bytes.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&bytes).into_owned();
                if let Some(end) = text.find("\r\n\r\n") {
                    let length = text[..end]
                        .lines()
                        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length: ").map(|v| v.parse::<usize>().unwrap()))
                        .unwrap_or(0);
                    break (end + 4, length);
                }
            };
            while bytes.len() < head_end + length {
                let n = stream.read(&mut buf).unwrap();
                bytes.extend_from_slice(&buf[..n]);
            }
            let text = String::from_utf8(bytes).unwrap();
            let path = text.split(' ').nth(1).unwrap().to_owned();
            let reply = if path.ends_with("/next") {
                let (id, body) = events.next().unwrap();
                format!("HTTP/1.1 200 OK\r\nLambda-Runtime-Aws-Request-Id: {id}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
            } else {
                posts.push((path, text[head_end..].to_owned()));
                "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned()
            };
            stream.write_all(reply.as_bytes()).unwrap();
        }
        posts
    });
    (address, handle)
}

#[test]
fn the_loop_answers_each_invocation_and_reports_a_bad_one() {
    let calls = Arc::new(AtomicUsize::new(0));
    let router = app(calls.clone());
    let events = vec![
        ("id-1", event("GET", "/notes/3", "")),
        ("id-2", "not json".to_owned()),
        ("../../2015-03-31/functions", event("GET", "/notes/4", "")),
        ("id-4", event("POST", "/echo", r#","body":"done""#)),
    ];
    // Four events, and three posts: none for the id that would change the path.
    let (api, fake) = runtime_api(events, 7);
    assert_eq!(serve(&api, &router, Some(4)), Ok(4));
    let posts = fake.join().unwrap();
    let paths: Vec<&str> = posts.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(
        paths,
        [
            "/2018-06-01/runtime/invocation/id-1/response",
            "/2018-06-01/runtime/invocation/id-2/error",
            "/2018-06-01/runtime/invocation/id-4/response",
        ]
    );
    let first = json::decode(&posts[0].1).unwrap();
    assert_eq!(field(&first, "body").as_str(), Some("note 3  "));
    let error = json::decode(&posts[1].1).unwrap();
    assert_eq!(field(&error, "errorType").as_str(), Some("BadEvent"));
    let last = json::decode(&posts[2].1).unwrap();
    assert_eq!(field(&last, "body").as_str(), Some("done"));
    assert_eq!(calls.load(Ordering::SeqCst), 2, "the event with the bad id never ran");
}

#[test]
fn a_runtime_address_that_could_change_the_url_is_refused() {
    let router = app(Arc::new(AtomicUsize::new(0)));
    for api in ["", "evil.example/x?", "user@host:9001", "host:9001/../"] {
        assert_eq!(serve(api, &router, Some(1)), Err(Error::BadApi), "{api}");
    }
}
