use crate::{call, mount, BadStatus, Context, Error, Format, HttpTransport, Mismatch, Outcome, Reply, Route, Transport, Value, Wire};
use http::request::Request;
use http::response::Response;
use http::router::Router;
use server::Call;
use session::cookie::SetCookie;
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

mod shop;
use shop::{Item, Refused};

/// What the three `sum_*` functions do: one body, three formats.
fn sum_body(xs: Vec<f64>, label: String) -> Result<(f64, String, Option<i64>), String> {
    if xs.is_empty() {
        return Err(format!("nothing to add for {label}"));
    }
    let whole = xs.iter().all(|x| x.fract() == 0.0).then(|| xs.iter().sum::<f64>() as i64);
    Ok((xs.iter().sum(), label.to_uppercase(), whole))
}

crate::server_fn! {
    fn sum_json(xs: Vec<f64>, label: String) -> Result<(f64, String, Option<i64>), String> as Json { sum_body(xs, label) }
}
crate::server_fn! {
    fn sum_cbor(xs: Vec<f64>, label: String) -> Result<(f64, String, Option<i64>), String> as Cbor { sum_body(xs, label) }
}
crate::server_fn! {
    fn sum_msgpack(xs: Vec<f64>, label: String) -> Result<(f64, String, Option<i64>), String> as MessagePack { sum_body(xs, label) }
}

/// Serves `routes` on a free port while `run` calls it.
fn with_server(routes: Vec<Route>, run: impl FnOnce(&HttpTransport)) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = server::Server::new(listener).unwrap();
    let stopper = server.stopper();
    let router = mount(Router::new(), routes);
    let serving = std::thread::spawn(move || server.serve(router));
    run(&HttpTransport::new(&format!("http://{address}")));
    stopper.stop(Duration::from_secs(5));
    serving.join().unwrap().unwrap();
}

fn item(name: &str, cents: u64, note: Option<&str>) -> Item {
    Item { name: name.to_string(), cents, tags: vec!["a".to_string(), "ü".to_string()], note: note.map(str::to_string) }
}

#[test]
fn one_function_gives_equal_results_in_every_format() {
    with_server(vec![sum_json::route(), sum_cbor::route(), sum_msgpack::route()], |t| {
        let calls: [fn(&dyn Transport, Vec<f64>, String) -> Result<(f64, String, Option<i64>), Error<String>>; 3] =
            [sum_json::call, sum_cbor::call, sum_msgpack::call];
        let cases = [vec![1.0, 2.0, 3.0], vec![0.5, -1.25], vec![4_503_599_627_370_000.0, -300.0, 70_000.0], vec![1e300, -2.5e-300]];
        for xs in cases {
            let results: Vec<_> = calls.iter().map(|call| call(t, xs.clone(), "snow ☃ \"x\"".to_string())).collect();
            let expected = Ok(sum_body(xs.clone(), "snow ☃ \"x\"".to_string()).unwrap());
            assert_eq!(results, [expected.clone(), expected.clone(), expected], "{xs:?}");
        }
        for call in calls {
            assert_eq!(call(t, vec![], "none".to_string()), Err(Error::Failed("nothing to add for none".to_string())));
        }
    });
    assert_eq!([sum_json::FORMAT, sum_cbor::FORMAT, sum_msgpack::FORMAT], Format::ALL);
}

#[test]
fn the_shop_calls_its_server_functions_over_http() {
    with_server(vec![shop::total::route(), shop::names::route()], |t| {
        let basket = vec![item("pear", 250, None), item("fig", 1_000, Some("gift"))];
        assert_eq!(shop::total::call(t, basket, 10_000), Ok(1_250));
        let discounted = vec![item("pear", 250, None), item("fig", 1_000, Some("server-only-discount-7f3a91"))];
        assert_eq!(shop::total::call(t, discounted, 10_000), Ok(625));
        assert_eq!(shop::total::call(t, vec![], 10_000), Err(Error::Failed(Refused::Empty)));
        assert_eq!(shop::total::call(t, vec![item("car", 9_000_000, None)], 10_000), Err(Error::Failed(Refused::TooExpensive)));
        let names = shop::names::call(t, vec![item("pear", 1, None), item("apple", 2, None), item("fig", 3, None)]);
        assert_eq!(names, Ok(vec!["apple".to_string(), "fig".to_string(), "pear".to_string()]));
        // A function the server does not have is a transport problem, not the function's error.
        let missing: Result<u64, Error<Refused>> = call(t, "nowhere", Format::Json, vec![]);
        assert!(matches!(missing, Err(Error::Status(404, _))), "{missing:?}");
    });
}

/// Answers one `POST` to `route` with these headers and body, and no socket.
fn post(route: &Route, query: Option<&str>, headers: &[(&str, &str)], body: &[u8]) -> Response {
    let request = Request {
        method: "POST".to_string(),
        path: crate::path(route.name),
        query: query.map(str::to_string),
        version: (1, 1),
        headers: headers.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect(),
    };
    route.answer(&Call { request: &request, params: Vec::new(), body, peer: None })
}

/// The same, with only a content type.
fn answer(route: &Route, content_type: Option<&str>, body: &[u8]) -> Response {
    match content_type {
        Some(content_type) => post(route, None, &[("content-type", content_type)], body),
        None => post(route, None, &[], body),
    }
}

/// A route that counts how often its body ran.
fn counted(format: Format) -> (Route, Arc<AtomicUsize>) {
    let runs = Arc::new(AtomicUsize::new(0));
    let seen = runs.clone();
    let route = Route::new("double", format, move |_: &mut Context, args: &[Value]| {
        let [x] = args else { return Err(Mismatch("wrong number of arguments")) };
        let x = u32::from_value(x)?;
        seen.fetch_add(1, Ordering::SeqCst);
        Ok(Outcome::of::<u64, ()>(Ok(u64::from(x) * 2)))
    });
    (route, runs)
}

#[test]
fn refused_requests_never_run_the_body() {
    for format in Format::ALL {
        let (route, runs) = counted(format);
        let encode = |v: Value| format.encode(&v);
        let other = if format == Format::Json { Format::Cbor } else { Format::Json };
        let refusals = [
            (other.content_type(), encode(Value::Array(vec![Value::Number(1.0)])), 415),
            (format.content_type(), b"\xc1\xff\xff".to_vec(), 400),
            (format.content_type(), encode(Value::Number(1.0)), 400),
            (format.content_type(), encode(Value::Array(vec![])), 400),
            (format.content_type(), encode(Value::Array(vec![Value::Number(1.0), Value::Null])), 400),
            (format.content_type(), encode(Value::Array(vec![Value::Number(-1.0)])), 400),
            (format.content_type(), encode(Value::Array(vec![Value::String("1".into())])), 400),
        ];
        for (content_type, body, status) in refusals {
            assert_eq!(answer(&route, Some(content_type), &body).status, status, "{format:?} {content_type} {body:?}");
        }
        assert_eq!(answer(&route, None, &encode(Value::Array(vec![Value::Number(1.0)]))).status, 415);
        assert_eq!(runs.load(Ordering::SeqCst), 0, "{format:?}: a refused request ran the body");

        let typed = format!("{}; charset=utf-8", format.content_type().to_uppercase());
        let answer = answer(&route, Some(&typed), &encode(Value::Array(vec![Value::Number(21.0)])));
        assert_eq!(answer.status, 200);
        let ok = Value::Object(vec![("ok".to_string(), Value::Number(42.0))].into());
        assert_eq!(format.decode(&answer.body), Ok(ok));
        assert_eq!(runs.load(Ordering::SeqCst), 1);
    }
}

/// A transport that answers what it is told, to test how `call` reads answers.
struct Canned(Reply);

impl Transport for Canned {
    fn post(&self, _: &str, _: &str, _: Vec<u8>) -> Result<Reply, String> {
        Ok(self.0.clone())
    }
}

#[test]
fn call_reads_only_answers_in_its_own_shape() {
    let reply = |status, content_type: &str, body: Vec<u8>| Canned(Reply { status, content_type: Some(content_type.to_string()), body });
    let json = |v: &Value| Format::Json.encode(v);
    let ok = |v: Value| Value::Object(vec![("ok".to_string(), v)].into());
    let run = |canned: Canned| call::<u8, Refused>(&canned, "f", Format::Json, vec![]);
    assert_eq!(run(reply(200, "application/json", json(&ok(Value::Number(7.0))))), Ok(7));
    let err = Value::Object(vec![("err".to_string(), Value::String("TooExpensive".into()))].into());
    assert_eq!(run(reply(200, "application/json", json(&err))), Err(Error::Failed(Refused::TooExpensive)));
    assert!(matches!(run(reply(200, "application/cbor", Format::Cbor.encode(&ok(Value::Number(7.0))))), Err(Error::Malformed(_))));
    assert!(matches!(run(reply(200, "application/json", json(&ok(Value::Number(300.0))))), Err(Error::Malformed(_))));
    let both = Value::Object(vec![("ok".to_string(), Value::Null), ("err".to_string(), Value::Null)].into());
    assert!(matches!(run(reply(200, "application/json", json(&both))), Err(Error::Malformed(_))));
    let other = Value::Object(vec![("value".to_string(), Value::Number(7.0))].into());
    assert!(matches!(run(reply(200, "application/json", json(&other))), Err(Error::Malformed(_))));
    assert_eq!(run(reply(500, "text/plain", b"panicked".to_vec())), Err(Error::Status(500, "panicked".to_string())));
    let long = run(reply(400, "text/plain", vec![b'x'; 5_000]));
    assert!(matches!(&long, Err(Error::Status(400, text)) if text.len() == 200), "{long:?}");
    // A body may set the status: its answer is still the function's (a
    // 401 from a body is read in `a_cookie_set_in_one_call_is_read_in_the_next`).
    assert_eq!(run(reply(201, "application/json", json(&ok(Value::Number(7.0))))), Ok(7));
}

crate::server_fn! {
    /// Counts this client's calls in a cookie.
    fn visits(cx: &mut Context) -> Result<u32, String> {
        let seen = match cx.cookie("visits") {
            Some(v) => v.parse::<u32>().map_err(|e| e.to_string())?,
            None => 0,
        };
        let cookie = SetCookie::new("visits", &(seen + 1).to_string()).secure(false);
        cx.set_cookie(&cookie).map_err(|e| format!("{e:?}"))?;
        Ok(seen + 1)
    }
}

crate::server_fn! {
    /// Deletes the count, and sets a `Secure` cookie a plain client must not keep.
    fn forget(cx: &mut Context) -> Result<(), String> {
        cx.set_cookie(&SetCookie::delete("visits").secure(false)).map_err(|e| format!("{e:?}"))?;
        cx.set_cookie(&SetCookie::new("token", "t")).map_err(|e| format!("{e:?}"))
    }
}

crate::server_fn! {
    /// Who is calling: refused with 401 until a `visits` cookie is sent.
    fn whoami(cx: &mut Context, greeting: String) -> Result<(String, String, Option<String>, Option<String>), String> as Cbor {
        if cx.cookie("visits").is_none() {
            cx.set_status(401).map_err(|e| format!("{e:?}"))?;
            return Err("no session".to_string());
        }
        cx.set_header("x-greeting", &greeting).map_err(|e| e.0)?;
        let peer = cx.peer().map(|p| p.ip().to_string()).unwrap_or_default();
        Ok((greeting, peer, cx.query_param("lang"), cx.header("x-trace").map(str::to_string)))
    }
}

#[test]
fn a_cookie_set_in_one_call_is_read_in_the_next() {
    with_server(vec![visits::route(), forget::route(), whoami::route()], |t| {
        assert_eq!(whoami::call(t, "hi".to_string()), Err(Error::Failed("no session".to_string())));
        assert_eq!(visits::call(t), Ok(1));
        assert_eq!(visits::call(t), Ok(2));
        assert_eq!(visits::call(t), Ok(3));
        assert_eq!(t.cookies(), [("visits".to_string(), "3".to_string())]);
        let (greeting, peer, lang, trace) = whoami::call(t, "hi".to_string()).unwrap();
        assert_eq!((greeting.as_str(), peer.as_str(), lang, trace), ("hi", "127.0.0.1", None, None));
        assert_eq!(forget::call(t), Ok(()));
        assert_eq!(t.cookies(), [], "a deleted or Secure cookie was kept");
        assert_eq!(visits::call(t), Ok(1));
    });
}

#[test]
fn a_body_reads_the_request_and_shapes_the_answer() {
    let route = whoami::route();
    let body = Format::Cbor.encode(&Value::Array(vec![Value::String("hey".into())]));
    let headers = [("content-type", "application/cbor"), ("Cookie", "a=1; visits=4"), ("X-Trace", "abc")];
    let response = post(&route, Some("x=1&lang=en%20GB&lang=fr"), &headers, &body);
    assert_eq!(response.status, 200);
    assert!(response.headers().iter().any(|(n, v)| n == "x-greeting" && v == "hey"), "{:?}", response.headers());
    let ok = Format::Cbor.decode(&response.body).unwrap();
    let expected = ("hey".to_string(), String::new(), Some("en GB".to_string()), Some("abc".to_string())).to_value();
    assert_eq!(ok, Value::Object(vec![("ok".to_string(), expected)].into()));
    let refused = post(&route, None, &[("content-type", "application/cbor")], &body);
    assert_eq!(refused.status, 401);
    assert_eq!(refused.headers().iter().filter(|(n, _)| n == "content-type").count(), 1);

    // What a body may not set.
    let request = Request { method: "POST".into(), path: "/".into(), query: Some("a+b=c+d&e".into()), version: (1, 1), headers: vec![] };
    let call = Call { request: &request, params: Vec::new(), body: b"", peer: None };
    let mut cx = Context::new(&call, Arc::default());
    assert_eq!(cx.query_param("a b"), Some("c d".to_string()));
    assert_eq!(cx.query_param("e"), Some(String::new()));
    for status in [100, 199, 204, 205, 304, 600] {
        assert_eq!(cx.set_status(status), Err(BadStatus(status)));
    }
    for name in ["Content-Type", "content-length", "Transfer-Encoding", "connection", "Set-Cookie", "bad name"] {
        assert!(cx.set_header(name, "x").is_err(), "{name}");
    }
    assert!(cx.set_header("x-ok", "a\r\nb").is_err());
    cx.set_cookie(&SetCookie::new("s", "1")).unwrap();
    cx.set_cookie(&SetCookie::new("s", "2")).unwrap();
    assert!(cx.set_cookie(&SetCookie::new("s", "a b")).is_err());
    let response = cx.apply(Response::new(200));
    let cookies: Vec<_> = response.headers().iter().filter(|(n, _)| n == "Set-Cookie").map(|(_, v)| v.as_str()).collect();
    assert_eq!(cookies.len(), 1, "{cookies:?}");
    assert!(cookies[0].starts_with("s=2;"), "{cookies:?}");
}

fn sample_values() -> Vec<Value> {
    let numbers = [
        0.0, 1.0, 23.0, 24.0, 255.0, 256.0, 65_535.0, 65_536.0, 4_294_967_295.0, 4_294_967_296.0, 9_007_199_254_740_991.0,
        -1.0, -24.0, -25.0, -32.0, -33.0, -128.0, -129.0, -32_768.0, -32_769.0, -2_147_483_648.0, -2_147_483_649.0,
        -9_007_199_254_740_991.0, 9_007_199_254_740_992.0, -9_007_199_254_740_992.0, 0.5, -1.5, 1e300, 5e-324, 9_007_199_254_740_994.0, f64::MAX,
    ];
    let mut values: Vec<Value> = numbers.iter().map(|n| Value::Number(*n)).collect();
    values.extend([Value::Null, Value::Bool(true), Value::Bool(false)]);
    for n in [0, 1, 23, 24, 31, 32, 255, 256, 65_535, 65_536] {
        values.push(Value::String("é".repeat(n / 2) + &"a".repeat(n % 2)));
        values.push(Value::Array((0..n).map(|i| Value::Number(i as f64)).collect()));
        values.push(Value::Object((0..n.min(300)).map(|i| (format!("k{i}"), Value::Bool(i % 2 == 0))).collect()));
    }
    let mut nested = Value::Null;
    for _ in 0..json::MAX_DEPTH {
        nested = Value::Array(vec![nested]);
    }
    values.push(nested);
    values
}

#[test]
fn every_format_gives_back_the_value_it_wrote() {
    for format in Format::ALL {
        for value in sample_values() {
            assert_eq!(format.decode(&format.encode(&value)), Ok(value.clone()), "{format:?}");
        }
        for n in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(format.decode(&format.encode(&Value::Number(n))), Ok(Value::Null), "{format:?} {n}");
        }
    }
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

#[test]
fn binary_formats_write_the_bytes_of_their_specifications() {
    let n = Value::Number;
    let s = |t: &str| Value::String(t.to_string());
    // RFC 8949 appendix A, and the MessagePack specification's forms.
    let cases = [
        (n(0.0), "00", "00"),
        (n(23.0), "17", "17"),
        (n(24.0), "1818", "18"),
        (n(100.0), "1864", "64"),
        (n(128.0), "1880", "cc80"),
        (n(1_000.0), "1903e8", "cd03e8"),
        (n(1_000_000.0), "1a000f4240", "ce000f4240"),
        (n(1_000_000_000_000.0), "1b000000e8d4a51000", "cf000000e8d4a51000"),
        (n(-1.0), "20", "ff"),
        (n(-32.0), "381f", "e0"),
        (n(-33.0), "3820", "d0df"),
        (n(-100.0), "3863", "d09c"),
        (n(-1_000.0), "3903e7", "d1fc18"),
        (n(-100_000.0), "3a0001869f", "d2fffe7960"),
        (n(-1e10), "3b00000002540be3ff", "d3fffffffdabf41c00"),
        (n(1.5), "fb3ff8000000000000", "cb3ff8000000000000"),
        (Value::Null, "f6", "c0"),
        (Value::Bool(false), "f4", "c2"),
        (Value::Bool(true), "f5", "c3"),
        (s(""), "60", "a0"),
        (s("a"), "6161", "a161"),
        (s("\u{00fc}"), "62c3bc", "a2c3bc"),
        (Value::Array(vec![n(1.0), n(2.0), n(3.0)]), "83010203", "93010203"),
        (Value::Object(vec![("a".into(), n(1.0)), ("b".into(), Value::Array(vec![n(2.0), n(3.0)]))].into()), "a26161016162820203", "82a16101a162920203"),
    ];
    for (value, cbor, msgpack) in cases {
        assert_eq!(Format::Cbor.encode(&value), hex(cbor), "cbor {value:?}");
        assert_eq!(Format::MessagePack.encode(&value), hex(msgpack), "msgpack {value:?}");
    }
    assert_eq!(Format::MessagePack.encode(&s(&"x".repeat(40)))[..2], [0xd9, 40]);
    assert_eq!(Format::MessagePack.encode(&Value::Array(vec![Value::Null; 20]))[..3], [0xdc, 0, 20]);
    // Forms this crate reads but never writes.
    let read = [
        (Format::Cbor, "f93c00", 1.0),
        (Format::Cbor, "f97bff", 65_504.0),
        (Format::Cbor, "f90001", 5.960464477539063e-8),
        (Format::Cbor, "f9c400", -4.0),
        (Format::Cbor, "fa47c35000", 100_000.0),
        (Format::Cbor, "1b001fffffffffffff", 9_007_199_254_740_991.0),
        (Format::Cbor, "3b001ffffffffffffe", -9_007_199_254_740_991.0),
        (Format::MessagePack, "ca3fc00000", 1.5),
        (Format::MessagePack, "d3ffe0000000000001", -9_007_199_254_740_991.0),
        (Format::MessagePack, "cd0001", 1.0),
    ];
    for (format, bytes, number) in read {
        assert_eq!(format.decode(&hex(bytes)), Ok(n(number)), "{format:?} {bytes}");
    }
}

#[test]
fn nested_lengths_promise_no_more_items_than_the_input_has_bytes() {
    // Each array or map fits in the rest of the input on its own, but the
    // items all of them promise do not fit in the input together.
    let refused = [
        (Format::Cbor, "8483f6f6f6f6"),
        (Format::Cbor, "8382f6f6f6"),
        (Format::Cbor, "a2616b83f6f6f6"),
        (Format::MessagePack, "9493c0c0c0c0"),
        (Format::MessagePack, "9392c0c0c0"),
        (Format::MessagePack, "82a16b93c0c0c0"),
    ];
    for (format, bytes) in refused {
        assert_eq!(format.decode(&hex(bytes)).map_err(|m| m.why), Err("more items than the input has bytes"), "{format:?} {bytes}");
    }
    // An array in every level of nesting, each claiming the rest of the
    // input: without the shared count each level reserves room for it.
    for (format, head) in [(Format::Cbor, 0x9a), (Format::MessagePack, 0xdd)] {
        let len = 4096;
        let mut body = Vec::new();
        while body.len() + 5 <= 5 * (json::MAX_DEPTH - 1) {
            let rest = (len - body.len() - 5) as u32;
            body.push(head);
            body.extend_from_slice(&rest.to_be_bytes());
        }
        body.resize(len, format.encode(&Value::Null)[0]);
        assert_eq!(format.decode(&body).map_err(|m| (m.at, m.why)), Err((10, "more items than the input has bytes")), "{format:?}");
    }
    // What does fit still reads: as many items as there are bytes after the
    // first head, flat or nested.
    for format in Format::ALL {
        let flat = Value::Array(vec![Value::Null; 300]);
        let mut deep = Value::Null;
        for _ in 0..json::MAX_DEPTH {
            deep = Value::Array(vec![deep]);
        }
        for value in [flat, deep] {
            assert_eq!(format.decode(&format.encode(&value)), Ok(value.clone()), "{format:?}");
        }
    }
}

#[test]
fn decoders_refuse_what_is_not_one_value() {
    let refused = [
        (Format::Cbor, "", "truncated"),
        (Format::Cbor, "0000", "bytes after the value"),
        (Format::Cbor, "9bffffffffffffffff", "a length longer than the input"),
        (Format::Cbor, "bbffffffffffffffff", "a length longer than the input"),
        (Format::Cbor, "7bffffffffffffffff", "a length longer than the input"),
        (Format::Cbor, "4161", "a byte string"),
        (Format::Cbor, "c074", "a tag"),
        (Format::Cbor, "f7", "a simple value with no Value"),
        (Format::Cbor, "9f00ff", "an indefinite length"),
        (Format::Cbor, "1c", "a reserved head"),
        (Format::Cbor, "a10101", "a map key that is not text"),
        (Format::Cbor, "a2616101616102", "a key twice in one map"),
        (Format::Cbor, "1b0020000000000000", "an integer beyond 2^53 - 1"),
        (Format::Cbor, "3b001fffffffffffff", "an integer beyond 2^53 - 1"),
        (Format::Cbor, "62c328", "a string that is not UTF-8"),
        (Format::MessagePack, "", "truncated"),
        (Format::MessagePack, "c0c0", "bytes after the value"),
        (Format::MessagePack, "ddffffffff", "a length longer than the input"),
        (Format::MessagePack, "dfffffffff", "a length longer than the input"),
        (Format::MessagePack, "dbffffffff", "a length longer than the input"),
        (Format::MessagePack, "c40161", "bin, which has no Value"),
        (Format::MessagePack, "d40100", "ext or a byte MessagePack does not use"),
        (Format::MessagePack, "c1", "ext or a byte MessagePack does not use"),
        (Format::MessagePack, "810101", "a map key that is not a string"),
        (Format::MessagePack, "82a16101a16102", "a key twice in one map"),
        (Format::MessagePack, "cf0020000000000000", "an integer beyond 2^53 - 1"),
        (Format::MessagePack, "d3ffe0000000000000", "an integer beyond 2^53 - 1"),
        (Format::MessagePack, "a2c328", "a string that is not UTF-8"),
    ];
    for (format, bytes, why) in refused {
        assert_eq!(format.decode(&hex(bytes)).map_err(|m| m.why), Err(why), "{format:?} {bytes}");
    }
    for format in Format::ALL {
        let mut deep = Value::Null;
        for _ in 0..json::MAX_DEPTH + 1 {
            deep = Value::Array(vec![deep]);
        }
        assert!(format.decode(&format.encode(&deep)).is_err(), "{format:?} read past MAX_DEPTH");
        // Every proper prefix of a value is refused.
        let whole = format.encode(&Value::Object(vec![("k".into(), Value::Array(vec![Value::Number(1e9), Value::String("v".into())]))].into()));
        for end in 0..whole.len() {
            assert!(format.decode(&whole[..end]).is_err(), "{format:?} took {end} bytes");
        }
    }
}

#[test]
fn wire_types_refuse_values_of_another_shape() {
    let n = Value::Number;
    assert_eq!(u8::from_value(&n(255.0)), Ok(255));
    assert!(u8::from_value(&n(256.0)).is_err());
    assert!(u32::from_value(&n(-1.0)).is_err());
    assert!(i32::from_value(&n(1.5)).is_err());
    assert_eq!(i64::from_value(&n(-9_007_199_254_740_992.0)), Err(Mismatch("a whole number beyond 2^53 - 1, which a JSON number may round")));
    assert!(u64::from_value(&n(9_007_199_254_740_994.0)).is_err());
    assert!(String::from_value(&n(1.0)).is_err());
    assert_eq!(Option::<u8>::from_value(&Value::Null), Ok(None));
    assert!(<(u8, bool)>::from_value(&Value::Array(vec![n(1.0)])).is_err());
    let object = |entries: Vec<(&str, Value)>| Value::Object(entries.into_iter().map(|(k, v)| (k.to_string(), v)).collect());
    let fields = vec![("name", Value::String("pear".into())), ("cents", n(5.0)), ("tags", Value::Array(vec![]))];
    let pear = Item::from_value(&object(fields.clone())).unwrap();
    assert_eq!((pear.name.as_str(), pear.cents, pear.tags.len(), pear.note), ("pear", 5, 0, None));
    let mut extra = fields.clone();
    extra.push(("price", n(1.0)));
    assert!(Item::from_value(&object(extra)).is_err(), "an unknown key was dropped");
    assert!(Item::from_value(&object(fields[1..].to_vec())).is_err(), "a missing name was read");
    assert_eq!(Refused::from_value(&Value::String("Empty".into())), Ok(Refused::Empty));
    assert!(Refused::from_value(&Value::String("empty".into())).is_err());
}

#[test]
#[should_panic(expected = "two server functions are named sum_json")]
fn two_functions_with_one_name_are_refused_at_start() {
    mount(Router::new(), vec![sum_json::route(), sum_json::route()]);
}

// A build with Rattle leaves out the test below and its two helpers: its std has no `std::process::Command`, and there is no rustc to run.
// `panic` is "abort" there and "unwind" under rustc, so the attribute keeps it under rustc only (stack/rattle.sh).
/// Builds `src/tests/shop.rs` as an object file, with `extra` flags, beside
/// this test program's libraries, and gives back its bytes.
#[cfg(panic = "unwind")]
fn build_shop(name: &str, extra: &[&str]) -> Vec<u8> {
    let libraries = std::env::current_exe().unwrap().parent().unwrap().to_path_buf();
    let source = std::path::Path::new(file!()).parent().unwrap().join("tests/shop.rs");
    let output = std::env::temp_dir().join(format!("rpc-shop-{}-{name}.o", std::process::id()));
    let status = std::process::Command::new("rustc")
        .args(["--edition", "2024", "--crate-type", "lib", "--crate-name", "shop", "--emit", "obj", "-L"])
        .arg(&libraries)
        .arg("--extern")
        .arg(format!("rpc={}", libraries.join("librpc.rlib").display()))
        .args(extra)
        .arg(&source)
        .arg("-o")
        .arg(&output)
        .status()
        .expect("rustc runs");
    assert!(status.success(), "{name} build of the shop failed");
    let bytes = std::fs::read(&output).unwrap();
    std::fs::remove_file(&output).unwrap();
    bytes
}

#[cfg(panic = "unwind")]
fn holds(bytes: &[u8], needle: &str) -> bool {
    bytes.windows(needle.len()).any(|w| w == needle.as_bytes())
}

#[test]
#[cfg(panic = "unwind")]
fn a_client_build_holds_no_server_body() {
    let marker = "server-only-discount-7f3a91";
    let client = build_shop("client", &[]);
    let server = build_shop("server", &["--cfg", "rpc_server"]);
    assert!(holds(&server, marker), "the server build lost the body, so this test proves nothing");
    assert!(holds(&client, "/rpc/") || holds(&client, "total"), "the client build has no caller");
    assert!(!holds(&client, marker), "the client build holds a server function's body");
}

/// A signed-in user, as the sign-in check gives it to a body.
#[derive(Debug, PartialEq)]
struct User {
    name: String,
}

const SESSION: &str = "session";

fn session_keys() -> session::signed::Keys {
    session::signed::Keys::new(&[b"rpc tests: a key of thirty-two b"]).unwrap()
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}

/// How often `balance`'s body ran.
static BALANCE_RUNS: AtomicUsize = AtomicUsize::new(0);

crate::server_fn! {
    /// Signs `name` in with a signed session cookie.
    fn sign_in(cx: &mut Context, name: String) -> Result<(), String> {
        let policy = session::signed::Policy::new(3_600);
        let cookie = session::signed::issue(&session_keys(), SESSION, name.as_bytes(), now(), &policy).map_err(|e| format!("{e:?}"))?;
        cx.set_cookie(&cookie.secure(false)).map_err(|e| format!("{e:?}"))
    }
}

crate::server_fn! {
    /// Only for a signed-in user: see `protected`.
    fn balance(cx: &mut Context, account: u32) -> Result<String, String> {
        BALANCE_RUNS.fetch_add(1, Ordering::SeqCst);
        let user = cx.user::<User>().ok_or("no user")?;
        Ok(format!("{} has {} in {account}", user.name, 5))
    }
}

/// `balance`, behind the sign-in check and a layer that counts the calls
/// it sees and marks its answers.
fn protected(seen: Arc<AtomicUsize>) -> Route {
    balance::route()
        .require(|cx: &Context| {
            let policy = session::signed::Policy::new(3_600);
            let verified = session::signed::read(&session_keys(), SESSION, cx.cookies(), now(), &policy)
                .map_err(|_| Response::text(401, "sign in first"))?;
            let name = String::from_utf8(verified.payload).map_err(|_| Response::text(401, "sign in first"))?;
            Ok(User { name })
        })
        .layer(move |inner: server::Handler| {
            let seen = seen.clone();
            Box::new(move |call: &Call| {
                seen.fetch_add(1, Ordering::SeqCst);
                inner(call).header("x-layer", "balance").unwrap()
            })
        })
}

#[test]
fn a_protected_function_answers_401_until_the_caller_signs_in() {
    let seen = Arc::new(AtomicUsize::new(0));
    with_server(vec![sign_in::route(), protected(seen.clone())], |t| {
        assert_eq!(balance::call(t, 7), Err(Error::Status(401, "sign in first".to_string())));
        assert_eq!(BALANCE_RUNS.load(Ordering::SeqCst), 0, "the body ran for a caller who is not signed in");
        assert_eq!(sign_in::call(t, "ann".to_string()), Ok(()));
        assert_eq!(balance::call(t, 7), Ok("ann has 5 in 7".to_string()));
        assert_eq!(BALANCE_RUNS.load(Ordering::SeqCst), 1);
    });
    // The layer saw both calls to `balance`, the refused one too, and none to `sign_in`.
    assert_eq!(seen.load(Ordering::SeqCst), 2);

    // A forged session and a garbled body are refused before the arguments are read.
    let handler = protected(Arc::new(AtomicUsize::new(0))).handler();
    let forged = format!("{SESSION}=YW5u.AAAA");
    for (cookie, body) in [(forged.as_str(), b"[7]".to_vec()), ("", b"not json".to_vec())] {
        let request = Request {
            method: "POST".into(),
            path: crate::path("balance"),
            query: None,
            version: (1, 1),
            headers: vec![("content-type".into(), "application/json".into()), ("cookie".into(), cookie.into())],
        };
        let response = handler(&Call { request: &request, params: Vec::new(), body: &body, peer: None });
        assert_eq!(response.status, 401, "{cookie} {body:?}");
        assert!(response.headers().iter().any(|(n, v)| n == "x-layer" && v == "balance"));
    }
    assert_eq!(BALANCE_RUNS.load(Ordering::SeqCst), 1);
}
