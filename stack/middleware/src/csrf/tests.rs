//! The properties `csrf` claims, with the layer called directly, on whole
//! routers over an in-memory stream, and over a real socket.

use crate::csrf::{Config, Csrf, Error, Refusal};
use crate::{Layer, Stack};
use http::request::{parse, Parsed};
use http::response::Response;
use http::router::Router;
use server::{handle, serve, Call, Handler};
use std::io::{Cursor, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const SITE: &str = "https://app.example";

/// A handler that counts how often it ran.
fn counting(ran: &Arc<AtomicUsize>) -> Handler {
    let ran = Arc::clone(ran);
    Box::new(move |_: &Call| {
        ran.fetch_add(1, Ordering::SeqCst);
        Response::text(200, "ok")
    })
}

fn layer(config: Config) -> Csrf {
    config.build().unwrap()
}

/// What `extra` header lines do to a request that `method` makes to `app.example`.
fn send(handler: &Handler, method: &str, path: &str, extra: &str) -> Response {
    let raw = format!("{method} {path} HTTP/1.1\r\nHost: app.example\r\n{extra}\r\n");
    let Ok(Parsed::Done(request, _)) = parse(raw.as_bytes()) else { panic!("not a request: {raw:?}") };
    handler(&Call { request: &request, params: Vec::new(), body: b"", peer: None })
}

fn passes(handler: &Handler, method: &str, extra: &str) -> bool {
    send(handler, method, "/x", extra).status == 200
}

fn refused(handler: &Handler, method: &str, extra: &str) -> bool {
    send(handler, method, "/x", extra).status == 403
}

/// Every unsafe method that a form or a script can use.
const OTHER: [&str; 4] = ["POST", "PUT", "PATCH", "DELETE"];

#[test]
fn safe_methods_always_pass() {
    let ran = Arc::new(AtomicUsize::new(0));
    let handler = layer(Config::new()).wrap(counting(&ran));
    let hostile = "Sec-Fetch-Site: cross-site\r\nOrigin: https://evil.example\r\n";
    for method in ["GET", "HEAD", "OPTIONS"] {
        assert!(passes(&handler, method, hostile), "{method}");
        assert!(passes(&handler, method, "Sec-Fetch-Site: bogus\r\nSec-Fetch-Site: more\r\nOrigin: null\r\n"), "{method}");
    }
    assert_eq!(ran.load(Ordering::SeqCst), 6);
    // The rule is for those three names, spelled so: nothing else is safe.
    for method in ["POST", "TRACE", "CONNECT", "get"] {
        assert!(refused(&handler, method, hostile), "{method}");
    }
}

#[test]
fn same_origin_and_none_pass_other_methods() {
    let handler = layer(Config::new()).wrap(counting(&Arc::default()));
    for method in OTHER {
        assert!(passes(&handler, method, "Sec-Fetch-Site: same-origin\r\n"), "{method}");
        assert!(passes(&handler, method, "Sec-Fetch-Site: none\r\n"), "{method}");
        // `Sec-Fetch-Site` decides; `Origin` is not read when it says same-origin.
        assert!(passes(&handler, method, "Sec-Fetch-Site: same-origin\r\nOrigin: https://evil.example\r\n"), "{method}");
        assert!(passes(&handler, method, "Origin: https://evil.example\r\nSec-Fetch-Site: none\r\n"), "{method}");
    }
}

#[test]
fn cross_site_same_site_and_unknown_values_are_refused() {
    let ran = Arc::new(AtomicUsize::new(0));
    let handler = layer(Config::new()).wrap(counting(&ran));
    // `same-site` is a sibling subdomain, which may be at another trust level.
    for value in ["cross-site", "same-site", "Same-Origin", "SAME-ORIGIN", "NONE", "same-origin, none", "bogus", "same-origin;x"] {
        for method in OTHER {
            let extra = format!("Sec-Fetch-Site: {value}\r\n");
            let answer = send(&handler, method, "/x", &extra);
            assert_eq!(answer.status, 403, "{method} {value}");
            assert_eq!(answer.body, b"cross-origin request detected from Sec-Fetch-Site header");
            assert!(String::from_utf8(answer.to_bytes()).unwrap().starts_with("HTTP/1.1 403 Forbidden\r\n"));
        }
    }
    // Also with an `Origin` that matches the host: `Sec-Fetch-Site` decides.
    assert!(refused(&handler, "POST", &format!("Sec-Fetch-Site: cross-site\r\nOrigin: {SITE}\r\n")));
    // The refused requests never reached the handler.
    assert_eq!(ran.load(Ordering::SeqCst), 0);
}

#[test]
fn without_sec_fetch_site_the_origin_must_have_the_host() {
    let ran = Arc::new(AtomicUsize::new(0));
    let handler = layer(Config::new()).wrap(counting(&ran));
    let with = |origin: &str| format!("Origin: {origin}\r\n");
    for method in OTHER {
        assert!(passes(&handler, method, &with(SITE)), "{method}");
        assert!(passes(&handler, method, &with("http://app.example")), "the scheme is not compared, as in Go");
        assert!(passes(&handler, method, &with("https://APP.EXAMPLE")), "host names have no case");
    }
    let answer = send(&handler, "POST", "/x", &with("https://evil.example"));
    assert_eq!(answer.status, 403);
    assert_eq!(
        String::from_utf8(answer.body.clone()).unwrap(),
        "cross-origin request detected, and/or browser is out of date: Sec-Fetch-Site is missing, and Origin does not match Host"
    );
    for origin in [
        "https://evil.example",
        "https://app.example:8443",           // another port is another origin
        "https://app.example.evil.example",   // starts like the host
        "https://evil.app.example",           // ends like the host
        "https://xapp.example",
        "https://app.example.",               // a name that is not the same text
        "null",                               // sandboxed frames and local files
        "app.example",                        // no scheme
        "://app.example",
        "https:app.example",
        "https://",
        "https://app.example/",               // a path, query, fragment or user is no origin
        "https://app.example/path",
        "https://app.example?x",
        "https://app.example#x",
        "https://user@app.example",
        "https://evil.example@app.example",
        "https://app.example\\@evil.example",
        "https://app.example evil",
        "*",
    ] {
        assert!(refused(&handler, "POST", &with(origin)), "{origin}");
    }
    // The port counts when the host has one.
    let raw = "POST /x HTTP/1.1\r\nHost: app.example:8443\r\nOrigin: https://app.example:8443\r\n\r\n";
    let Ok(Parsed::Done(request, _)) = parse(raw.as_bytes()) else { panic!("not a request") };
    let call = |handler: &Handler| handler(&Call { request: &request, params: Vec::new(), body: b"", peer: None }).status;
    assert_eq!(call(&handler), 200);
    let other = "POST /x HTTP/1.1\r\nHost: app.example:8443\r\nOrigin: https://app.example\r\n\r\n";
    let Ok(Parsed::Done(request, _)) = parse(other.as_bytes()) else { panic!("not a request") };
    assert_eq!(handler(&Call { request: &request, params: Vec::new(), body: b"", peer: None }).status, 403);
    // An empty `Host` is a valid one, and `https://` has an empty host: they are not a match.
    for origin in ["https://", "http://", "null"] {
        let raw = format!("POST /x HTTP/1.1\r\nHost:\r\nOrigin: {origin}\r\n\r\n");
        let Ok(Parsed::Done(request, _)) = parse(raw.as_bytes()) else { panic!("not a request") };
        assert_eq!(handler(&Call { request: &request, params: Vec::new(), body: b"", peer: None }).status, 403, "{origin}");
    }
    // A request with no `Host` (HTTP/1.0) has nothing for `Origin` to match, not even `null`.
    for origin in ["null", "https://app.example"] {
        let raw = format!("POST /x HTTP/1.0\r\nOrigin: {origin}\r\n\r\n");
        let Ok(Parsed::Done(request, _)) = parse(raw.as_bytes()) else { panic!("not a request") };
        assert_eq!(handler(&Call { request: &request, params: Vec::new(), body: b"", peer: None }).status, 403, "{origin}");
    }
}

#[test]
fn with_neither_header_the_request_passes() {
    let handler = layer(Config::new()).wrap(counting(&Arc::default()));
    for method in OTHER {
        assert!(passes(&handler, method, ""), "{method}");
        assert!(passes(&handler, method, "Cookie: a=b\r\nContent-Type: application/json\r\n"), "{method}");
    }
}

#[test]
fn an_empty_header_counts_as_missing() {
    let handler = layer(Config::new()).wrap(counting(&Arc::default()));
    assert!(passes(&handler, "POST", "Sec-Fetch-Site:\r\n"));
    assert!(passes(&handler, "POST", "Origin:\r\n"));
    assert!(passes(&handler, "POST", "Sec-Fetch-Site:\r\nOrigin:\r\n"));
    // An empty `Sec-Fetch-Site` is no answer, so `Origin` decides.
    assert!(refused(&handler, "POST", "Sec-Fetch-Site:\r\nOrigin: https://evil.example\r\n"));
    assert!(passes(&handler, "POST", &format!("Sec-Fetch-Site:\r\nOrigin: {SITE}\r\n")));
}

#[test]
fn two_of_a_header_are_refused() {
    let handler = layer(Config::new().trust_origin("https://partner.example")).wrap(counting(&Arc::default()));
    // The first says it is fine, the second does not: no browser sends two.
    assert!(refused(&handler, "POST", "Sec-Fetch-Site: same-origin\r\nSec-Fetch-Site: cross-site\r\n"));
    assert!(refused(&handler, "POST", "Sec-Fetch-Site: cross-site\r\nSec-Fetch-Site: same-origin\r\n"));
    assert!(refused(&handler, "POST", "Sec-Fetch-Site: same-origin\r\nsec-fetch-site: same-origin\r\n"));
    assert!(refused(&handler, "POST", &format!("Origin: {SITE}\r\nOrigin: https://evil.example\r\n")));
    assert!(refused(&handler, "POST", &format!("Origin: https://evil.example\r\nOrigin: {SITE}\r\n")));
    assert!(refused(&handler, "POST", &format!("Origin: {SITE}\r\norigin: {SITE}\r\n")));
    // A trusted origin does not help when it comes twice or with another.
    assert!(refused(&handler, "POST", "Origin: https://partner.example\r\nOrigin: https://evil.example\r\n"));
    assert!(refused(&handler, "POST", "Sec-Fetch-Site: cross-site\r\nOrigin: https://partner.example\r\nOrigin: https://partner.example\r\n"));
    // Names are not case-sensitive.
    assert!(passes(&handler, "POST", "SEC-FETCH-SITE: same-origin\r\n"));
    assert!(refused(&handler, "POST", "sec-fetch-site: cross-site\r\n"));
    // Even when `Sec-Fetch-Site` says the request is the app's own: two `Origin`s are still no browser's.
    assert!(refused(&handler, "POST", "Sec-Fetch-Site: same-origin\r\nOrigin: https://a.example\r\nOrigin: https://evil.example\r\n"));
    assert!(refused(&handler, "POST", "Sec-Fetch-Site: none\r\nOrigin: https://a.example\r\nOrigin: https://a.example\r\n"));
}

#[test]
fn a_trusted_origin_passes_exactly() {
    let config = Config::new().trust_origin("https://partner.example").trust_origin("http://localhost:3000");
    let ran = Arc::new(AtomicUsize::new(0));
    let handler = layer(config).wrap(counting(&ran));
    for method in OTHER {
        // From another site, with the header that says so, or with none (an older browser).
        assert!(passes(&handler, method, "Sec-Fetch-Site: cross-site\r\nOrigin: https://partner.example\r\n"), "{method}");
        assert!(passes(&handler, method, "Sec-Fetch-Site: same-site\r\nOrigin: http://localhost:3000\r\n"), "{method}");
        assert!(passes(&handler, method, "Origin: https://partner.example\r\n"), "{method}");
    }
    for origin in [
        "https://partner.example.evil.example",
        "https://evil.partner.example",
        "https://partner.example:8443",
        "http://partner.example",
        "https://PARTNER.EXAMPLE",
        "https://partner.example/",
        "https://partner.exampl",
        "http://localhost",
        "http://localhost:30000",
        "null",
    ] {
        for site in ["Sec-Fetch-Site: cross-site\r\n", ""] {
            assert!(refused(&handler, "POST", &format!("{site}Origin: {origin}\r\n")), "{site}{origin}");
        }
    }
    // Trust is for that origin only: another cross-site request is still refused.
    assert!(refused(&handler, "POST", "Sec-Fetch-Site: cross-site\r\n"));
    assert!(refused(&handler, "POST", "Sec-Fetch-Site: cross-site\r\nOrigin: https://evil.example\r\n"));
    assert_eq!(ran.load(Ordering::SeqCst), 12);
}

#[test]
fn an_exempt_path_passes_exactly() {
    let ran = Arc::new(AtomicUsize::new(0));
    let handler = layer(Config::new().exempt_path("/hooks/pay").exempt_path("/")).wrap(counting(&ran));
    let cross = "Sec-Fetch-Site: cross-site\r\nOrigin: https://evil.example\r\n";
    let old = "Origin: https://evil.example\r\n";
    for extra in [cross, old] {
        assert_eq!(send(&handler, "POST", "/hooks/pay", extra).status, 200, "{extra}");
        assert_eq!(send(&handler, "POST", "/hooks/pay?x=1", extra).status, 200, "the query is not part of the path");
        assert_eq!(send(&handler, "POST", "/", extra).status, 200);
        for path in ["/hooks/pay/", "/hooks/pay/x", "/hooks/payx", "/hooks", "/Hooks/pay", "/hooks//pay", "/x/hooks/pay", "/hooks/pay%2f"] {
            assert_eq!(send(&handler, "POST", path, extra).status, 403, "{path}");
        }
    }
    assert_eq!(ran.load(Ordering::SeqCst), 6);
}

#[test]
fn a_bad_origin_or_path_is_refused_when_built() {
    let origin = |o: &str| Config::new().trust_origin(o).build().err();
    for bad in ["null", "", "partner.example", "https://", "https://partner.example/", "https://partner.example/x", "https://PARTNER.example", "https://partner.example:443", "ftp://partner.example", "https://user@partner.example", "*", "https://partner.example ", "https://*.example"] {
        assert_eq!(origin(bad), Some(Error::BadOrigin(bad.to_string())), "{bad:?}");
    }
    for good in ["https://partner.example", "http://localhost:3000", "http://[::1]:8080", "https://a.b.example:8443"] {
        assert_eq!(origin(good), None, "{good}");
    }
    for bad in ["", "hooks", "*", "hooks/pay"] {
        assert_eq!(Config::new().exempt_path(bad).build().err(), Some(Error::BadPath(bad.to_string())), "{bad:?}");
    }
    assert!(Config::new().exempt_path("/hooks").build().is_ok());
    assert!(Config::new().build().is_ok());
    // The first mistake is the one reported, and a later good one does not hide it.
    let both = Config::new().trust_origin("null").exempt_path("x").trust_origin("https://a.example").build();
    assert_eq!(both.err(), Some(Error::BadOrigin("null".to_string())));
}

// ---- a whole router -----------------------------------------------------------------------------------

fn routes(ran: &Arc<AtomicUsize>) -> Router<Handler> {
    Router::new().route("GET", "/hi", counting(ran)).route("POST", "/hi", counting(ran))
}

/// A connection in memory: reads `input`, collects what is written.
struct Pipe {
    input: Cursor<Vec<u8>>,
    output: Vec<u8>,
}

impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.input.read(buf)
    }
}

impl Write for Pipe {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.output.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_whole_router_refuses_before_it_routes_and_stays_in_step() {
    let ran = Arc::new(AtomicUsize::new(0));
    let router = Stack::new().layer(layer(Config::new())).router(routes(&ran));
    let post = |path: &str, extra: &str| format!("POST {path} HTTP/1.1\r\nHost: app.example\r\nContent-Length: 4\r\n{extra}\r\nbody");
    let cross = "Sec-Fetch-Site: cross-site\r\n";
    let same = "Sec-Fetch-Site: same-origin\r\n";
    let input = [
        post("/hi", cross),     // refused, with a body that must be read past
        post("/nope", cross),   // refused before the router can say 404
        post("/nope", same),    // the router's own 404
        post("/hi", same),      // routed
        "GET /hi HTTP/1.1\r\nHost: app.example\r\nSec-Fetch-Site: cross-site\r\n\r\n".to_string(),
        "OPTIONS /hi HTTP/1.1\r\nHost: app.example\r\nSec-Fetch-Site: cross-site\r\nConnection: close\r\n\r\n".to_string(),
    ]
    .concat();
    let mut pipe = Pipe { input: Cursor::new(input.into_bytes()), output: Vec::new() };
    handle(&mut pipe, &router).unwrap();
    let out = String::from_utf8_lossy(&pipe.output).into_owned();
    let codes: Vec<&str> = out.split("HTTP/1.1 ").skip(1).map(|a| &a[..3]).collect();
    // `OPTIONS /hi` is a safe method: it passes and the router says 405 (no route has it).
    assert_eq!(codes, ["403", "403", "404", "200", "200", "405"], "{out}");
    assert_eq!(ran.load(Ordering::SeqCst), 2, "the two requests that were routed and passed");
}

// ---- a real socket ------------------------------------------------------------------------------------

fn tcp(address: SocketAddr, request: &str) -> String {
    let mut stream = TcpStream::connect(address).unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut out = String::new();
    stream.read_to_string(&mut out).unwrap();
    out
}

#[test]
fn the_stack_refuses_a_cross_site_post_over_a_real_socket() {
    let ran = Arc::new(AtomicUsize::new(0));
    let config = Config::new().trust_origin("https://partner.example").exempt_path("/hooks");
    let router = Stack::new().layer(layer(config)).router(
        routes(&ran).route("POST", "/hooks", counting(&ran)),
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || serve(listener, router));
    let post = |path: &str, extra: &str| {
        tcp(address, &format!("POST {path} HTTP/1.1\r\nHost: {address}\r\nContent-Length: 2\r\nConnection: close\r\n{extra}\r\nhi"))
    };
    let status = |out: &str| out.lines().next().unwrap().to_string();
    // The page's own origin is this server's address, as the browser writes it.
    assert_eq!(status(&post("/hi", &format!("Origin: http://{address}\r\n"))), "HTTP/1.1 200 OK");
    assert_eq!(status(&post("/hi", "Sec-Fetch-Site: same-origin\r\n")), "HTTP/1.1 200 OK");
    assert_eq!(status(&post("/hi", "")), "HTTP/1.1 200 OK", "not a browser");
    let out = post("/hi", "Origin: http://evil.example\r\n");
    assert_eq!(status(&out), "HTTP/1.1 403 Forbidden");
    assert!(out.ends_with(&format!("\r\n\r\n{}", Refusal::OriginMismatch.message())), "{out}");
    let out = post("/hi", "Sec-Fetch-Site: cross-site\r\n");
    assert_eq!(status(&out), "HTTP/1.1 403 Forbidden");
    assert!(out.ends_with(&format!("\r\n\r\n{}", Refusal::CrossSite.message())), "{out}");
    assert_eq!(status(&post("/hi", "Sec-Fetch-Site: cross-site\r\nOrigin: https://partner.example\r\n")), "HTTP/1.1 200 OK");
    assert_eq!(status(&post("/hooks", "Sec-Fetch-Site: cross-site\r\n")), "HTTP/1.1 200 OK");
    let get = tcp(address, &format!("GET /hi HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\nSec-Fetch-Site: cross-site\r\n\r\n"));
    assert_eq!(status(&get), "HTTP/1.1 200 OK");
    assert_eq!(ran.load(Ordering::SeqCst), 6);
}
