//! The loops of the other clouds. A test plays the platform: it sends what the platform's own documentation says that
//! it sends, and reads what the function answers. None of this ran on the services.

use super::{app, field, handler};
use crate::google::{on_event, Event};
use crate::{azure, google};
use http::response::Response;
use http::router::Router;
use json::Value;
use server::Handler;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

/// A request as the platform writes it.
fn post(path: &str, headers: &str, body: &str) -> String {
    format!("POST {path} HTTP/1.1\r\nHost: localhost:8080\r\n{headers}Content-Length: {}\r\n\r\n{body}", body.len())
}

/// Sends `request` on a kept connection and reads one answer: its status, its headers and its body.
fn exchange(stream: &mut (impl Read + Write), request: &str) -> (u16, Vec<(String, String)>, String) {
    stream.write_all(request.as_bytes()).unwrap();
    let mut bytes = Vec::new();
    let mut byte = [0u8];
    while !bytes.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte).unwrap();
        bytes.push(byte[0]);
    }
    let head = String::from_utf8(bytes).unwrap();
    let headers: Vec<(String, String)> =
        head.trim_end().lines().skip(1).map(|line| line.split_once(": ").unwrap()).map(|(name, value)| (name.to_owned(), value.to_owned())).collect();
    let length = headers.iter().find(|(name, _)| name == "Content-Length").map_or(0, |(_, value)| value.parse().unwrap());
    let mut body = vec![0; length];
    stream.read_exact(&mut body).unwrap();
    let headers = headers.into_iter().filter(|(name, _)| name != "Content-Length").collect();
    (head[9..12].parse().unwrap(), headers, String::from_utf8(body).unwrap())
}

fn on_a_port(serve: impl FnOnce(TcpListener) -> std::io::Result<()> + Send + 'static) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    thread::spawn(move || serve(listener));
    address
}

#[test]
fn google_sends_requests_and_cloud_events_and_a_bad_event_does_not_end_the_loop() {
    let calls = Arc::new(AtomicUsize::new(0));
    let events: Arc<Mutex<Vec<Event>>> = Arc::default();
    let kept = events.clone();
    let router = app(calls).route(
        "POST",
        "/",
        on_event(move |event| {
            kept.lock().unwrap().push(event.clone());
            if event.data == b"fail" { Err("no") } else { Ok(()) }
        }),
    );
    let mut platform = TcpStream::connect(on_a_port(move |listener| server::serve(listener, router))).unwrap();
    // An HTTP function: the client's request itself.
    let (status, _, body) = exchange(&mut platform, "GET /notes/7?sort=new HTTP/1.1\r\nHost: fn.example\r\n\r\n");
    assert_eq!((status, body.as_str()), (200, "note 7 sort=new "));
    // An event with its attributes in headers, as a bucket sends it.
    let bucket = "//storage.googleapis.com/projects/_/buckets/photos";
    let names = format!("ce-id: 1\r\nce-source: {bucket}\r\nce-specversion: 1.0\r\nce-type: google.cloud.storage.object.v1.finalized\r\n");
    let whole = format!("{names}ce-subject: objects/caf%C3%A9.png\r\nce-time: 2026-12-23T10:00:00Z\r\nContent-Type: application/json\r\n");
    assert_eq!(exchange(&mut platform, &post("/", &whole, r#"{"name":"a.png"}"#)).0, 204);
    // Bad ones are answered, and the app does not see them.
    let structured = "Content-Type: application/cloudevents+json; charset=utf-8\r\n";
    for (headers, body, why) in [
        (names.replace("ce-id: 1\r\n", ""), "{}", "Missing(\"ce-id\")"),
        (names.replace("1.0", "0.3"), "{}", "Unsupported(\"ce-specversion\")"),
        (format!("{names}ce-subject: %ff\r\n"), "{}", "Unsafe(\"ce-subject\")"),
        (String::new(), "{}", "Missing(\"ce-specversion\")"),
        ("Content-Type: application/cloudevents-batch+json\r\n".to_owned(), "[]", "Unsupported(\"Content-Type\")"),
        (structured.to_owned(), "{", "NotJson"),
        (structured.to_owned(), r#"{"specversion":"1.0","id":"2","source":"s"}"#, "Missing(\"type\")"),
        (structured.to_owned(), r#"{"specversion":"1.0","id":7,"source":"s","type":"t"}"#, "Missing(\"id\")"),
        (structured.to_owned(), r#"{"specversion":"1.0","id":"2","source":"s","type":"t","data_base64":"?"}"#, "BadBody"),
    ] {
        let (status, _, said) = exchange(&mut platform, &post("/", &headers, body));
        assert_eq!((status, said), (400, format!("bad event: {why}")), "{headers} {body}");
    }
    // The whole event as JSON.
    for data in [r#""data":{"n":1}"#, r#""data_base64":"AP8B""#, r#""data":"hi","datacontenttype":"text/plain""#, r#""data":"hi""#] {
        let event = format!(r#"{{"specversion":"1.0","id":"2","source":"s","type":"t",{data}}}"#);
        assert_eq!(exchange(&mut platform, &post("/", structured, &event)).0, 204, "{data}");
    }
    // An error of the app is not a success, so the platform may send the event again.
    assert_eq!(exchange(&mut platform, &post("/", &names, "fail")).0, 500);
    let events = events.lock().unwrap();
    let first = Event {
        id: "1".into(),
        source: bucket.into(),
        kind: "google.cloud.storage.object.v1.finalized".into(),
        subject: Some("objects/café.png".into()),
        time: Some("2026-12-23T10:00:00Z".into()),
        content_type: Some("application/json".into()),
        data: br#"{"name":"a.png"}"#.to_vec(),
    };
    assert_eq!(events[0], first);
    let data: Vec<&[u8]> = events[1..].iter().map(|event| event.data.as_slice()).collect();
    assert_eq!(data, [br#"{"n":1}"#.as_slice(), &[0, 255, 1], b"hi", br#""hi""#, b"fail"]);
}

/// What the Functions host sends for an HTTP trigger, in the shape of its documentation.
fn trigger(method: &str, url: &str, headers: &str, body: &str) -> String {
    let event = format!(
        r#"{{"Data":{{"req":{{"Url":"{url}","Method":"{method}","Query":"{{}}","Headers":{{{headers}}},"Params":{{}},"Body":{body}}}}},"Metadata":{{}}}}"#
    );
    post("/web", "Content-Type: application/json\r\n", &event)
}

fn azure_app(calls: Arc<AtomicUsize>) -> Router<Handler> {
    app(calls)
        .route("GET", "/binary", handler(|_| {
            let mut response = Response::new(200);
            response.body = vec![0, 255];
            response
        }))
        .route("GET", "/api/one", handler(|call| {
            let tags: Vec<&str> = call.request.headers.iter().filter(|(name, _)| name == "X-Tag").map(|(_, value)| value.as_str()).collect();
            Response::text(201, &tags.join("+")).header("Vary", "a").unwrap().header("Vary", "b").unwrap().header("Set-Cookie", "a=1").unwrap()
        }))
        .route("POST", "/QueueFunction", handler(|call| {
            let mut response = Response::new(200).header("Content-Type", "application/json").unwrap();
            response.body = [b"{\"ReturnValue\":", call.body, b"}"].concat();
            response
        }))
}

#[test]
fn azure_sends_each_call_as_json_and_a_bad_event_does_not_end_the_loop() {
    let calls = Arc::new(AtomicUsize::new(0));
    let router = azure_app(calls.clone());
    let mut host = TcpStream::connect(on_a_port(move |listener| azure::serve(listener, router))).unwrap();
    let mut call = |request: &str| {
        let (status, headers, body) = exchange(&mut host, request);
        assert_eq!((status, headers), (200, vec![("Content-Type".to_owned(), "application/json".to_owned())]), "{body}");
        let said = json::decode(&body).unwrap();
        (field(field(&said, "Outputs"), "res").clone(), field(&said, "Logs").clone())
    };
    let (response, logs) = call(&trigger("GET", "http://localhost:7071/api/one?x=1", r#""X-Tag":["a","b"],"Host":["fn.example"]"#, "null"));
    let want = r#"{"statusCode":201,"headers":{"content-type":"text/plain; charset=utf-8","vary":"a, b","set-cookie":"a=1"},"body":"a+b"}"#;
    assert_eq!((json::encode(&response).as_str(), logs), (want, Value::Array(Vec::new())));
    // The length is the body's own, and the client's is dropped.
    let (response, _) = call(&trigger("POST", "https://fn.example/echo", r#""Content-Length":["999"],"Expect":["100-continue"]"#, r#""gr\u00fcn""#));
    assert_eq!(field(&response, "body").as_str(), Some("grün"));
    let (response, _) = call(&trigger("GET", "https://fn.example/nothing", "", "\"\""));
    assert_eq!(field(&response, "statusCode"), &Value::Number(404.0));
    // What this shape can't carry is an error that the logs name, never a changed answer.
    for (path, why) in [("/binary", "not text"), ("/notes/7", "several cookies")] {
        let (response, logs) = call(&trigger("GET", &format!("https://fn.example{path}"), "", "null"));
        assert_eq!(field(&response, "statusCode"), &Value::Number(500.0), "{path}");
        assert!(json::encode(&logs).contains(why), "{path}: {logs:?}");
    }
    let before = calls.load(Ordering::SeqCst);
    for (event, why) in [
        (post("/web", "", "not json"), "NotJson"),
        (post("/web", "", r#"{"Metadata":{}}"#), "Missing(\"Data\")"),
        (post("/web", "", r#"{"Data":{"req":{"Url":"/"}}}"#), "Missing(\"Method\")"),
        (trigger("GET", "https://fn.example/notes/7 HTTP/1.1\\r\\nX-Admin: 1", "", "null"), "Unsafe(\"target\")"),
        (trigger("GET /admin", "/notes/7", "", "null"), "Unsafe(\"method\")"),
        (trigger("GET", "/notes/7", r#""X-A":["1\r\nX-Admin: 1"]"#, "null"), "Unsafe(\"header value\")"),
        (trigger("GET", "/notes/7", r#""X-A":"1""#, "null"), "Missing(\"Headers\")"),
        (trigger("POST", "/echo", "", "7"), "Missing(\"Body\")"),
    ] {
        let (status, _, said) = exchange(&mut host, &event);
        assert_eq!((status, said), (400, format!("bad event: {why}")), "{event}");
    }
    assert_eq!(calls.load(Ordering::SeqCst), before, "the app saw a refused event");
    // Another trigger: the app answers the host itself. Data that looks like a request is only data.
    let queue = r#"{"Data":{"item":{"Url":"/notes/7","Method":"GET"}},"Metadata":{"DequeueCount":1}}"#;
    let (status, _, said) = exchange(&mut host, &post("/QueueFunction", "Content-Type: application/json\r\n", queue));
    assert_eq!((status, said), (200, format!("{{\"ReturnValue\":{queue}}}")));
}

#[test]
fn a_port_is_read_from_its_variable() {
    assert_eq!(crate::port("SERVERLESS_TEST_NO_SUCH_PORT").unwrap(), None);
    // `PATH` is set everywhere, and is no port.
    assert!(crate::port("PATH").is_err());
}

#[cfg(unix)]
mod oracle {
    use super::*;
    use crate::oracle;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixStream;

    /// A call of a client that came through the gateway, in the shape of the container contract.
    fn gateway(method: &str, url: &str, headers: &str, body: &str) -> String {
        let platform = "Fn-Call-Id: 01ABC\r\nFn-Deadline: 2026-12-23T10:00:30Z\r\nFn-Intent: httprequest\r\n";
        post("/call", &format!("{platform}Fn-Http-Method: {method}\r\nFn-Http-Request-Url: {url}\r\n{headers}"), body)
    }

    #[test]
    fn oracle_sends_calls_on_a_unix_socket_and_a_bad_one_does_not_end_the_loop() {
        let folder = std::env::temp_dir().join(format!("fn-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("listen.sock");
        let calls = Arc::new(AtomicUsize::new(0));
        let router = app(calls.clone())
            .route("GET", "/who", handler(|call| {
                let fields: Vec<String> = call.request.headers.iter().map(|(name, value)| format!("{name}={value}")).collect();
                Response::text(200, &fields.join("|"))
            }))
            .route("POST", "/call", handler(|call| Response::text(200, &format!("direct {}", call.body.len()))));
        let function = {
            let path = path.clone();
            thread::spawn(move || oracle::serve(&path, router, Some(2)))
        };
        while !path.exists() {
            thread::yield_now();
        }
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o666, "the platform is another user");
        // This one stays open and silent. It holds up nobody.
        let silent = UnixStream::connect(&path).unwrap();
        let mut agent = UnixStream::connect(&path).unwrap();
        let (status, headers, body) = exchange(&mut agent, &gateway("GET", "https://fn.example/notes/7?sort=new", "Fn-Http-H-Cookie: session=x\r\n", ""));
        assert_eq!((status, body.as_str()), (200, "note 7 sort=new session=x"));
        let want = [
            ("Fn-Http-Status", "200"),
            ("Content-Type", "text/plain; charset=utf-8"),
            ("Fn-Http-H-Set-Cookie", "a=1; Expires=Wed, 21 Oct 2026 07:28:00 GMT"),
            ("Fn-Http-H-Set-Cookie", "b=2"),
            ("Fn-Http-H-Cache-Control", "no-store"),
        ];
        assert_eq!(headers, want.map(|(name, value)| (name.to_owned(), value.to_owned())));
        // The status of the app is in a header. The call itself went well.
        let (status, headers, _) = exchange(&mut agent, &gateway("GET", "/nothing", "", ""));
        assert_eq!((status, headers[0].1.as_str()), (200, "404"));
        // A client can't speak for the platform, nor say the body's length.
        let forged = "Fn-Http-H-Fn-Call-Id: forged\r\nFn-Http-H-Host: fn.example\r\nFn-Http-H-Content-Length: 9\r\nFn-Http-H-Content-Type: a/b\r\nContent-Type: c/d\r\n";
        let (_, _, body) = exchange(&mut agent, &gateway("GET", "/who", forged, ""));
        assert_eq!(body, "Fn-Call-Id=01ABC|Fn-Deadline=2026-12-23T10:00:30Z|Host=fn.example|Content-Type=c/d|Content-Length=0|Connection=close");
        let before = calls.load(Ordering::SeqCst);
        for (event, why) in [
            (gateway("GET", "/notes/7 HTTP/1.1", "", ""), "Unsafe(\"target\")"),
            (gateway("GET /admin", "/notes/7", "", ""), "Unsafe(\"method\")"),
            (post("/call", "Fn-Intent: httprequest\r\nFn-Http-Method: GET\r\n", ""), "Missing(\"Fn-Http-Request-Url\")"),
            (post("/call", "Fn-Intent: httprequest\r\nFn-Http-Request-Url: /\r\n", ""), "Missing(\"Fn-Http-Method\")"),
        ] {
            let (status, _, said) = exchange(&mut agent, &event);
            assert_eq!((status, said), (400, format!("bad event: {why}")), "{event}");
        }
        assert_eq!(calls.load(Ordering::SeqCst), before, "the app saw a refused call");
        // The contract's example gives the method another name.
        let example = post("/call", "Fn-Intent: httprequest\r\nFn-Http-Request-Method: POST\r\nFn-Http-Request-Url: /echo\r\n", "four");
        assert_eq!(exchange(&mut agent, &example).2, "four");
        // A direct call is the app's own.
        assert_eq!(exchange(&mut agent, &post("/call", "Fn-Call-Id: 01ABD\r\n", "12345")).2, "direct 5");
        assert_eq!(exchange(&mut agent, &post("/other", "", "")).0, 404);
        drop((silent, agent));
        assert_eq!(function.join().unwrap().unwrap(), 2);
        // Both files are gone, so the folder is empty.
        std::fs::remove_dir(&folder).unwrap();
    }

    #[test]
    fn a_listener_that_is_not_the_contracts_is_refused() {
        let read = |format, listener| oracle::socket_path(format, listener).ok();
        assert_eq!(read(Some("http-stream"), Some("unix:/tmp/iofs/lsnr.sock")), Some("/tmp/iofs/lsnr.sock".into()));
        assert_eq!(read(None, Some("unix:/a")), Some("/a".into()), "FN_FORMAT is deprecated");
        let long = format!("unix:/{}", "a".repeat(107));
        for (format, listener) in [(Some("json"), Some("unix:/a")), (None, None), (None, Some("/a")), (None, Some("unix:a")), (None, Some("tcp:/a")), (None, Some(long.as_str()))] {
            assert_eq!(read(format, listener), None, "{format:?} {listener:?}");
        }
    }
}

#[test]
fn a_cloud_event_is_read_by_hand_too() {
    // `event` alone, for an app that wants its own answer.
    let router: Router<Handler> = Router::new().route("POST", "/mine", handler(|call| match google::event(call) {
        Ok(event) => Response::text(200, &event.kind),
        Err(bad) => Response::text(422, &format!("{bad:?}")),
    }));
    let mut platform = TcpStream::connect(on_a_port(move |listener| server::serve(listener, router))).unwrap();
    let headers = "CE-ID: 1\r\nCE-Source: s\r\nCE-SpecVersion: 1.0\r\nCE-Type: t.v1\r\n";
    assert_eq!(exchange(&mut platform, &post("/mine", headers, "")).2, "t.v1");
    assert_eq!(exchange(&mut platform, &post("/mine", "", "")).0, 422);
}
