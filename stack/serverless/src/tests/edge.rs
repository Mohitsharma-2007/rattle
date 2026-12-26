//! Lambda@Edge. A test plays CloudFront: it sends events of the form that its public documentation gives, and reads what
//! goes back. None of this ran on the service.

use super::{app, handler};
use crate::edge::{serve, Edge, Error, Next, When};
use crate::BadEvent;
use http::response::Response;
use http::router::Router;
use json::Value;
use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const HOST: &str = r#""host":[{"key":"Host","value":"www.example.com"}]"#;

/// An event of the kind `when`; `request` and `response` are further fields of theirs.
fn event(when: &str, uri: &str, headers: &str, request: &str, response: &str) -> Value {
    let response = if when.ends_with("response") {
        format!(r#","response":{{"status":"200","statusDescription":"OK"{response}}}"#)
    } else {
        String::new()
    };
    let text = format!(
        r#"{{"Records":[{{"cf":{{"config":{{"distributionId":"EXAMPLE","eventType":"{when}","requestId":"a=="}},"request":{{"clientIp":"203.0.113.178","headers":{{{headers}}},"method":"GET","querystring":"a=1","uri":"{uri}"{request}}}{response}}}}}]}}"#
    );
    json::decode(&text).unwrap()
}

fn get(value: &Value, path: &[&str]) -> Option<String> {
    let mut at = value;
    for key in path {
        at = match (at, key.parse::<usize>()) {
            (Value::Array(items), Ok(place)) => items.get(place)?,
            _ => at.get(key)?,
        };
    }
    Some(at.as_str().map_or_else(|| json::encode(at), str::to_owned))
}

fn request_of(event: &Value) -> Value {
    let Some(Value::Array(records)) = event.get("Records") else { panic!() };
    records[0].get("cf").and_then(|cf| cf.get("request")).unwrap().clone()
}

#[test]
fn a_request_goes_on_as_it_came_but_for_what_was_changed() {
    let headers = r#""host":[{"key":"Host","value":"www.example.com"}],"x-two":[{"key":"X-Two","value":"1"},{"key":"X-Two","value":"2"}],"x-gone":[{"key":"X-Gone","value":"1"}]"#;
    let origin = r#","origin":{"custom":{"customHeaders":{},"domainName":"example.org","keepaliveTimeout":5,"path":"","port":443,"protocol":"https","readTimeout":30,"sslProtocols":["TLSv1.2"]}},"later":[null,true]"#;
    let came = event("origin-request", "/a%20b", headers, origin, "");
    let same = Edge::new().on_request(|_| Ok(Next::Forward));
    assert_eq!(same.invoke(&came), Ok(request_of(&came)));

    let edge = Edge::new().on_request(|request| {
        assert_eq!((request.when, request.method(), request.client_ip()), (When::OriginRequest, "GET", "203.0.113.178"));
        assert_eq!(request.headers.all("X-TWO").collect::<Vec<_>>(), ["1", "2"]);
        request.path = "/new".to_owned();
        request.query = "b=2".to_owned();
        request.headers.add("X-two", "3")?;
        request.headers.set("X-New", "yes")?;
        request.headers.remove("x-gone")?;
        request.send_to("eu.example.org")?;
        Ok(Next::Forward)
    });
    let went = edge.invoke(&came).unwrap();
    assert_eq!(get(&went, &["uri"]).as_deref(), Some("/new"));
    assert_eq!(get(&went, &["querystring"]).as_deref(), Some("b=2"));
    assert_eq!(get(&went, &["headers", "x-two", "2", "value"]).as_deref(), Some("3"));
    assert_eq!(get(&went, &["headers", "x-two", "0", "value"]).as_deref(), Some("1"));
    assert_eq!(get(&went, &["headers", "x-new"]).as_deref(), Some(r#"[{"key":"X-New","value":"yes"}]"#));
    assert_eq!(get(&went, &["headers", "x-gone"]), None);
    assert_eq!(get(&went, &["headers", "host", "0", "value"]).as_deref(), Some("eu.example.org"));
    assert_eq!(get(&went, &["origin", "custom", "domainName"]).as_deref(), Some("eu.example.org"));
    assert_eq!(get(&went, &["origin", "custom", "port"]).as_deref(), Some("443"));
    assert_eq!(get(&went, &["later"]).as_deref(), Some("[null,true]"));
    assert_eq!(get(&went, &["clientIp"]).as_deref(), Some("203.0.113.178"));
}

#[test]
fn a_change_that_cloudfront_would_refuse_is_an_error_that_names_it() {
    let try_it = |when: &str, change: fn(&mut crate::edge::Request) -> Result<(), Error>| {
        let edge = Edge::new().on_request(move |request| change(request).map(|()| Next::Forward));
        edge.invoke(&event(when, "/", HOST, "", "")).err()
    };
    let read_only = |name: &str| Some(Error::ReadOnly(name.to_owned()));
    let header = |name: &str| Some(Error::Header(name.to_owned()));
    assert_eq!(try_it("viewer-request", |r| r.headers.set("Host", "x")), read_only("host"));
    assert_eq!(try_it("origin-request", |r| r.headers.set("Host", "x")), None);
    assert_eq!(try_it("origin-request", |r| r.headers.remove("If-None-Match")), read_only("if-none-match"));
    assert_eq!(try_it("viewer-request", |r| r.headers.add("Via", "x")), read_only("via"));
    for name in ["Connection", "X-Edge-Location", "X-Amz-Cf-Id", "Client-Cert", "", "a b", "a\nb"] {
        let edge = Edge::new().on_request(move |request| request.headers.set(name, "1").map(|()| Next::Forward));
        assert_eq!(edge.invoke(&event("viewer-request", "/", HOST, "", "")).err(), header(name), "{name:?}");
    }
    assert_eq!(try_it("viewer-request", |r| r.headers.add("X-A", "1\r\nX-Admin: 1")), header("X-A"));
    for path in ["", "new", "/a b", "/a?b", "/a#b", "/é"] {
        let edge = Edge::new().on_request(move |request| {
            request.path = path.to_owned();
            Ok(Next::Forward)
        });
        assert_eq!(edge.invoke(&event("viewer-request", "/", HOST, "", "")), Err(Error::Target), "{path}");
    }
    let query = |r: &mut crate::edge::Request| {
        r.query = "a#b".to_owned();
        Ok(())
    };
    assert_eq!(try_it("viewer-request", query), Some(Error::Target));
    // "/?" and the query: 8,191 bytes are the most.
    for (length, wanted) in [(8189, None), (8190, Some(Error::Target))] {
        let edge = Edge::new().on_request(move |request| {
            request.query = "q".repeat(length);
            Ok(Next::Forward)
        });
        assert_eq!(edge.invoke(&event("viewer-request", "/", HOST, "", "")).err(), wanted, "{length}");
    }
    // This event names no origin, and a name must be one.
    assert_eq!(try_it("origin-request", |r| r.send_to("example.org")), Some(Error::Fixed("origin")));
    let custom = r#","origin":{"custom":{"domainName":"example.org"}}"#;
    for domain in ["", "a..b", "10.0.0.1", "example.org:80", "a/b"] {
        let edge = Edge::new().on_request(move |request| request.send_to(domain).map(|()| Next::Forward));
        assert!(matches!(edge.invoke(&event("origin-request", "/", HOST, custom, "")), Err(Error::Failed(_))), "{domain}");
        assert_eq!(edge.invoke(&event("viewer-request", "/", HOST, custom, "")), Err(Error::Fixed("origin")));
    }
}

#[test]
fn an_answer_made_at_the_edge_has_the_form_and_the_size_that_cloudfront_takes() {
    let answer = |when: &str, make: fn() -> Response| {
        let edge = Edge::new().on_request(move |_| Ok(Next::Answer(make())));
        edge.invoke(&event(when, "/", HOST, "", ""))
    };
    let made = answer("viewer-request", || {
        let response = Response::text(401, "sign in").header("Set-Cookie", "a=1").unwrap().header("Set-Cookie", "b=2").unwrap();
        response.header("Keep-Alive", "timeout=5").unwrap()
    });
    let wanted = r#"{"status":"401","headers":{"content-type":[{"key":"Content-Type","value":"text/plain; charset=utf-8"}],"set-cookie":[{"key":"Set-Cookie","value":"a=1"},{"key":"Set-Cookie","value":"b=2"}]},"body":"sign in","bodyEncoding":"text"}"#;
    assert_eq!(json::encode(&made.unwrap()), wanted);
    let bytes = |status: u16, body: Vec<u8>| {
        let mut response = Response::new(status);
        response.body = body;
        response
    };
    let binary = answer("viewer-request", || {
        let mut response = Response::new(200);
        response.body = vec![0xff, 0];
        response
    });
    assert_eq!(json::encode(&binary.unwrap()), r#"{"status":"200","headers":{},"body":"/wA=","bodyEncoding":"base64"}"#);
    // A 204 with any body is a 502.
    let none = answer("viewer-request", || {
        let mut response = Response::new(204);
        response.body = b"x".to_vec();
        response
    });
    assert_eq!(json::encode(&none.unwrap()), r#"{"status":"204","headers":{}}"#);
    let pieces = answer("origin-request", || Response::streaming(200, [Ok(b"a".to_vec()), Ok(b"b".to_vec())].into_iter()));
    assert_eq!(get(&pieces.unwrap(), &["body"]).as_deref(), Some("ab"));
    let endless = answer("origin-request", || Response::streaming(200, std::iter::repeat_with(|| Ok(vec![b'a'; 65536]))));
    assert!(matches!(endless, Err(Error::TooLarge(_))));
    assert_eq!(answer("viewer-request", || Response::new(101)), Err(Error::Status(101)));
    assert_eq!(answer("viewer-request", || Response::new(200).header("X-Cache", "hit").unwrap()), Err(Error::Header("X-Cache".into())));
    // What is around the body here takes 61 bytes.
    for (when, most) in [("viewer-request", 40_000), ("origin-request", 1_000_000)] {
        for (length, fits) in [(most - 61, true), (most - 60, false)] {
            let edge = Edge::new().on_request(move |_| Ok(Next::Answer(bytes(200, vec![b'a'; length]))));
            assert_eq!(edge.invoke(&event(when, "/", HOST, "", "")).is_ok(), fits, "{when} {length}");
        }
    }
}

#[test]
fn the_apps_router_can_answer_at_the_edge() {
    let calls = Arc::new(AtomicUsize::new(0));
    let router = app(calls.clone());
    let edge = Edge::new().on_request(move |request| Ok(Next::Answer(request.ask(&router))));
    let cookies = r#""host":[{"key":"Host","value":"h"}],"cookie":[{"key":"Cookie","value":"a=1"},{"key":"Cookie","value":"b=2"}]"#;
    let answer = edge.invoke(&event("viewer-request", "/notes/7", cookies, "", "")).unwrap();
    assert_eq!(get(&answer, &["body"]).as_deref(), Some("note 7 a=1 a=1; b=2"));
    assert_eq!(get(&answer, &["headers", "set-cookie", "1", "value"]).as_deref(), Some("b=2"));
    let post = |body: &str| {
        let text = json::encode(&event("viewer-request", "/echo", HOST, body, "")).replace(r#""GET""#, r#""POST""#);
        edge.invoke(&json::decode(&text).unwrap()).unwrap()
    };
    let whole = post(r#","body":{"action":"read-only","data":"aGk=","encoding":"base64","inputTruncated":false}"#);
    assert_eq!(get(&whole, &["body"]).as_deref(), Some("hi"));
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    let cut = post(r#","body":{"action":"read-only","data":"aGk=","encoding":"base64","inputTruncated":true}"#);
    assert_eq!(get(&cut, &["status"]).as_deref(), Some("413"));
    let smuggled = edge.invoke(&event("viewer-request", r"/echo HTTP/1.1\r\nX-Admin: 1\r\nY:", HOST, "", "")).unwrap();
    assert_eq!(get(&smuggled, &["status"]).as_deref(), Some("400"));
    assert_eq!(calls.load(Ordering::SeqCst), 2, "the app saw a refused request");
}

#[test]
fn a_new_body_goes_to_the_origin_in_base64() {
    let edge = |length: usize| {
        Edge::new().on_request(move |request| {
            assert_eq!((request.body(), request.is_truncated()), (&b"hi"[..], true));
            request.set_body(vec![0xff; length])?;
            assert_eq!((request.body().len(), request.is_truncated()), (length, false));
            Ok(Next::Forward)
        })
    };
    let body = r#","body":{"action":"read-only","data":"aGk=","encoding":"base64","inputTruncated":true}"#;
    let went = edge(2).invoke(&event("viewer-request", "/", HOST, body, "")).unwrap();
    assert_eq!(get(&went, &["body"]).as_deref(), Some(r#"{"action":"replace","data":"//8=","encoding":"base64","inputTruncated":true}"#));
    for (when, most) in [("viewer-request", 40_000), ("origin-request", 1_000_000)] {
        assert!(edge(most).invoke(&event(when, "/", HOST, body, "")).is_ok());
        assert_eq!(edge(most + 1).invoke(&event(when, "/", HOST, body, "")), Err(Error::TooLarge(most + 1)));
    }
    // Without "Include body" there is none to replace.
    let blind = Edge::new().on_request(|request| request.set_body(Vec::new()).map(|()| Next::Forward));
    assert_eq!(blind.invoke(&event("viewer-request", "/", HOST, "", "")), Err(Error::Fixed("body")));
}

#[test]
fn an_answer_on_its_way_back_changes_only_where_it_may() {
    let headers = r#","headers":{"content-encoding":[{"key":"Content-Encoding","value":"gzip"}],"etag":[{"key":"ETag","value":"x"}]}"#;
    let at_origin = event("origin-response", "/", HOST, "", headers);
    let at_viewer = event("viewer-response", "/", HOST, "", headers);
    let secure = Edge::new().on_response(|request, answer| {
        assert_eq!((request.path.as_str(), answer.status()), ("/", 200));
        answer.headers.set("X-Content-Type-Options", "nosniff")
    });
    let went = json::encode(&secure.invoke(&at_viewer).unwrap());
    assert_eq!(
        went,
        r#"{"status":"200","statusDescription":"OK","headers":{"content-encoding":[{"key":"Content-Encoding","value":"gzip"}],"etag":[{"key":"ETag","value":"x"}],"x-content-type-options":[{"key":"X-Content-Type-Options","value":"nosniff"}]}}"#
    );
    let replace = Edge::new().on_response(|_, answer| {
        answer.set_status(404)?;
        answer.set_body(b"gone".to_vec())
    });
    let went = json::encode(&replace.invoke(&at_origin).unwrap());
    assert_eq!(went, r#"{"status":"404","headers":{"etag":[{"key":"ETag","value":"x"}]},"body":"gone","bodyEncoding":"text"}"#);
    assert_eq!(replace.invoke(&at_viewer), Err(Error::Fixed("status")));
    let body = Edge::new().on_response(|_, answer| answer.set_body(Vec::new()));
    assert_eq!(body.invoke(&at_viewer), Err(Error::Fixed("body")));
    let large = Edge::new().on_response(|_, answer| answer.set_body(vec![b'a'; 1_000_000]));
    assert!(matches!(large.invoke(&at_origin), Err(Error::TooLarge(_))));
    let status = Edge::new().on_response(|_, answer| answer.set_status(600));
    assert_eq!(status.invoke(&at_origin), Err(Error::Status(600)));
}

#[test]
fn what_cannot_be_read_or_has_no_function_never_goes_on() {
    let edge = Edge::new().on_request(|_| Ok(Next::Forward));
    let refused = |event: Value| edge.invoke(&event).unwrap_err();
    assert_eq!(refused(event("viewer-response", "/", HOST, "", r#","headers":{}"#)), Error::NoFunction(When::ViewerResponse));
    let answers = Edge::new().on_response(|_, _| Ok(()));
    assert_eq!(answers.invoke(&event("viewer-request", "/", HOST, "", "")), Err(Error::NoFunction(When::ViewerRequest)));
    assert_eq!(refused(event("other-request", "/", HOST, "", "")), Error::Event(BadEvent::Unsupported("eventType")));
    assert_eq!(refused(Value::Null), Error::Event(BadEvent::Missing("Records")));
    let text = json::encode(&event("viewer-request", "/", HOST, "", ""));
    let two = text.replace(r#""Records":["#, r#""Records":[{},"#);
    assert_eq!(refused(json::decode(&two).unwrap()), Error::Event(BadEvent::Unsupported("Records")));
    for (from, to, missing) in [
        (r#""uri":"/""#, r#""uri":7"#, "uri"),
        (r#""method":"GET","#, "", "method"),
        (r#""value":"www.example.com""#, r#""value":7"#, "headers"),
    ] {
        assert_ne!(text.replace(from, to), text);
        assert_eq!(refused(json::decode(&text.replace(from, to)).unwrap()), Error::Event(BadEvent::Missing(missing)));
    }
    let bad_body = r#","body":{"data":"a","encoding":"base64","inputTruncated":false}"#;
    assert_eq!(refused(event("viewer-request", "/", HOST, bad_body, "")), Error::Event(BadEvent::BadBody));
}

/// Adds a header on the way in; fails on `/fail`, ends the program on `/end` and answers nonsense on `/noise`.
fn sample() -> Edge {
    Edge::new().on_request(|request| match request.path.as_str() {
        "/fail" => Err(Error::Failed("no entry".to_owned())),
        "/end" => std::process::exit(3),
        "/router" => Ok(Next::Answer(request.ask(&Router::new().route("GET", "/router", handler(|_| Response::text(200, "é\n")))))),
        _ => request.headers.set("X-Seen", request.path.clone().as_str()).map(|()| Next::Forward),
    })
}

#[test]
fn each_line_gets_a_line_with_its_number() {
    let line = |id: &str, uri: &str| format!("{{\"id\":{id},\"event\":{}}}\n", json::encode(&event("viewer-request", uri, HOST, "", "")));
    let mut out = Vec::new();
    let input = line("7", "/a") + &line("8", "/fail") + &line("9", "/router");
    serve(&sample(), Cursor::new(input), &mut out).unwrap();
    let lines: Vec<Value> = std::str::from_utf8(&out).unwrap().lines().map(|line| json::decode(line).unwrap()).collect();
    assert_eq!(lines.len(), 3);
    assert_eq!(get(&lines[0], &["id"]).as_deref(), Some("7"));
    assert_eq!(get(&lines[0], &["answer", "headers", "x-seen", "0", "value"]).as_deref(), Some("/a"));
    assert_eq!(json::encode(&lines[1]), r#"{"id":8,"error":"Failed(\"no entry\")"}"#);
    assert_eq!(get(&lines[2], &["answer", "body"]).as_deref(), Some("é\n"));
    for bad in ["{}\n", "[\n", "{\"id\":1}\n", "{\"id\":1,\"event\":{}}"] {
        assert!(serve(&sample(), Cursor::new(bad), Vec::new()).is_err(), "{bad}");
    }
    let endless = std::io::BufReader::new(std::io::repeat(b'a'));
    assert!(serve(&sample(), endless, Vec::new()).is_err());
}

/// The program that the next test runs: this test program again, asked for this one test.
#[cfg(unix)]
#[test]
fn as_a_program() {
    if std::env::var_os("SERVERLESS_EDGE_CHILD").is_none() {
        return;
    }
    serve(&sample(), std::io::stdin().lock(), std::io::stderr()).unwrap();
}

#[cfg(unix)]
#[test]
fn the_node_function_starts_the_program_and_never_lets_a_failed_event_go_on() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("serverless-edge-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // This file is serverless/src/tests/edge.rs; index.mjs sits in serverless/edge.
    let module = std::path::Path::new(file!()).ancestors().nth(3).unwrap().join("edge/index.mjs");
    std::fs::copy(module, dir.join("index.mjs")).unwrap();
    // The test harness writes to the output itself, so the answers go there as this program's errors.
    let me = std::env::current_exe().unwrap();
    let start = format!("#!/bin/sh\nSERVERLESS_EDGE_CHILD=1 exec '{}' --exact tests::edge::as_a_program --nocapture 2>&1 >/dev/null\n", me.display());
    std::fs::write(dir.join("edge"), start).unwrap();
    std::fs::set_permissions(dir.join("edge"), std::fs::Permissions::from_mode(0o755)).unwrap();
    // A program that answers another event than the one it was asked, and one that writes a line of its own.
    let script = r##"
        import { writeFileSync, renameSync } from 'node:fs';
        const event = JSON.parse(process.argv[1]);
        const dir = process.argv[2];
        const load = async (name) => (await import(new URL('index.mjs?' + name, 'file://' + dir + '/'))).handler;
        const at = (uri) => { const e = structuredClone(event); e.Records[0].cf.request.uri = uri; return e; };
        const say = (handler, uri) => handler(at(uri)).then(
            (r) => console.log(r.body?.trim() ?? r.headers['x-seen'][0].value), (e) => console.log('failed: ' + e.message));
        const handler = await load('good');
        await Promise.all(['/1', '/2', '/3'].map((uri) => say(handler, uri)));
        for (const uri of ['/fail', '/router', '/end', '/4']) await say(handler, uri);
        renameSync(dir + '/edge', dir + '/good');
        for (const line of ['{"id":2,"answer":{"uri":"/"}}', 'hello']) {
            writeFileSync(dir + '/edge', "#!/bin/sh\nread -r line\necho '" + line + "'\nexec sleep 60\n", { mode: 0o755 });
            await say(await load(line.length), '/');
            renameSync(dir + '/edge', dir + '/old' + line.length);
        }
        await say(await load('none'), '/');
        process.exit(0);
    "##;
    let event = json::encode(&event("viewer-request", "/", HOST, "", ""));
    let ran = std::process::Command::new("node").args(["--input-type=module", "-e", script, &event]).arg(&dir).output();
    let ran = ran.expect("node runs (the stack tests need Node.js)");
    std::fs::remove_dir_all(&dir).unwrap();
    let text = String::from_utf8(ran.stdout).unwrap();
    assert!(ran.status.success(), "{text}{}", String::from_utf8_lossy(&ran.stderr));
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[..5], ["/1", "/2", "/3", "failed: Failed(\"no entry\")", "é"]);
    assert_eq!(lines[5..7], ["failed: the program ended (3)", "/4"]);
    assert_eq!(lines[7], "failed: the program answered an event that nobody waits for");
    assert_eq!(lines[8], "failed: the program wrote a line that is not an answer");
    assert!(lines[9].starts_with("failed: the program did not start"), "{}", lines[9]);
}
