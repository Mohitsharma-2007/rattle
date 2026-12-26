use crate::base64;
use crate::handshake::{accept, Refusal};
use crate::sha1::sha1;
use http::request::{parse, Parsed, Request};

const GOOD: [&str; 6] = [
    "Host: server.example.com",
    "Upgrade: websocket",
    "Connection: Upgrade",
    "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==",
    "Sec-WebSocket-Version: 13",
    "Origin: http://example.com",
];

fn head(request_line: &str, headers: &[&str]) -> Request {
    let mut text = format!("{request_line}\r\n");
    for header in headers {
        text.push_str(header);
        text.push_str("\r\n");
    }
    text.push_str("\r\n");
    match parse(text.as_bytes()) {
        Ok(Parsed::Done(request, used)) => {
            assert_eq!(used, text.len());
            request
        }
        other => panic!("{text:?} gave {other:?}"),
    }
}

/// The good request, and these headers as well.
fn with(extra: &[&str]) -> Request {
    head("GET /chat HTTP/1.1", &[&GOOD[..], extra].concat())
}

/// The good request without the headers named `name`, and these instead.
fn without(name: &str, instead: &[&str]) -> Request {
    let kept: Vec<&str> = GOOD.iter().copied().filter(|h| !h.to_ascii_lowercase().starts_with(&format!("{name}:"))).collect();
    assert_eq!(kept.len() + 1, GOOD.len(), "{name} is one of the good headers");
    head("GET /chat HTTP/1.1", &[&kept[..], instead].concat())
}

fn malformed(request: &Request) -> bool {
    matches!(accept(request, &[]), Err(Refusal::Malformed(_)))
}

fn header<'a>(response: &'a http::response::Response, name: &str) -> Option<&'a str> {
    response.headers().iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
}

#[test]
fn the_rfc_example_is_accepted_and_answered() {
    // RFC 6455 section 1.3 and the accept value of section 4.2.2.
    let request = head(
        "GET /chat HTTP/1.1",
        &[
            "Host: server.example.com",
            "Upgrade: websocket",
            "Connection: Upgrade",
            "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==",
            "Origin: http://example.com",
            "Sec-WebSocket-Protocol: chat, superchat",
            "Sec-WebSocket-Version: 13",
        ],
    );
    let handshake = accept(&request, &["chat"]).unwrap();
    assert_eq!(handshake.origin(), Some("http://example.com"));
    assert_eq!(handshake.offered_protocols(), ["chat", "superchat"]);
    assert_eq!(handshake.protocol(), Some("chat"));
    let answer = String::from_utf8(handshake.response().to_bytes()).unwrap();
    assert_eq!(
        answer,
        "HTTP/1.1 101 \r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\nSec-WebSocket-Protocol: chat\r\n\r\n"
    );
    // With no subprotocol in common, there is no field and no failure.
    let plain = accept(&request, &[]).unwrap().response();
    assert_eq!(plain.status, 101);
    assert!(header(&plain, "sec-websocket-protocol").is_none());
}

#[test]
fn sha1_is_right_at_every_edge_of_a_block() {
    // Digests of `n` times "a" from Python's hashlib: the padding differs at each of these lengths.
    let known = [
        (0, "da39a3ee5e6b4b0d3255bfef95601890afd80709"),
        (1, "86f7e437faa5a7fce15d1ddcb9eaeaea377667b8"),
        (3, "7e240de74fb1ed08fa08d38063f6a6a91462a815"),
        (55, "c1c8bbdc22796e28c0e15163d20899b65621d65a"),
        (56, "c2db330f6083854c99d4b5bfb6e8f29f201be699"),
        (57, "f08f24908d682555111be7ff6f004e78283d989a"),
        (63, "03f09f5b158a7a8cdad920bddc29b81c18a551f5"),
        (64, "0098ba824b5c16427bd7a1122a5a442a25ec644d"),
        (65, "11655326c708d70319be2610e8a57d9a5b959d3b"),
        (119, "ee971065aaa017e0632a8ca6c77bb3bf8b1dfc56"),
        (120, "f34c1488385346a55709ba056ddd08280dd4c6d6"),
        (121, "fa6b5a6f8ac27182f838fe7841ec6d2aef3ade29"),
        (127, "89d95fa32ed44a7c610b7ee38517ddf57e0bb975"),
        (128, "ad5b3fdbcb526778c2839d2f151ea753995e26a0"),
        (200, "e61cfffe0d9195a525fc6cf06ca2d77119c24a40"),
    ];
    for (n, digest) in known {
        let hex: String = sha1(&vec![b'a'; n]).iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, digest, "{n} bytes");
    }
    // The test vector of FIPS 180 and RFC 3174: "abc".
    let abc: String = sha1(b"abc").iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(abc, "a9993e364706816aba3e25717850c26c9cd0d89d");
}

#[test]
fn base64_writes_the_rfc_4648_vectors_and_reads_only_the_canonical_form() {
    let vectors = [("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("fooba", "Zm9vYmE="), ("foobar", "Zm9vYmFy")];
    assert_eq!(base64::encode(b""), "");
    for (plain, coded) in vectors {
        assert_eq!(base64::encode(plain.as_bytes()), coded);
        assert_eq!(base64::decode_canonical(coded), Some(plain.as_bytes().to_vec()));
    }
    for not_canonical in [
        "", "Zh==", "Zm9=", "Zg=", "Zg", "Zg===", "=Zg=", "Z g=", "Zm9v\n", "Zm9v====", "Zm-v", "Zm_v", "Zg==Zg==", "Zm9vYmF", "====",
        "AAAAAAAAAAAAAAAAAAAAAB==",
    ] {
        assert_eq!(base64::decode_canonical(not_canonical), None, "{not_canonical:?}");
    }
    // Every byte string comes back from its own encoding, and no other spelling decodes to it.
    let mut rng = super::Rng(7);
    for _ in 0..500 {
        let bytes: Vec<u8> = (0..rng.below(40) + 1).map(|_| rng.below(256) as u8).collect();
        let coded = base64::encode(&bytes);
        assert_eq!(base64::decode_canonical(&coded), Some(bytes));
    }
    // Erratum 3150: the key printed in section 4.1 of the RFC has pad bits that are not zero.
    let printed = base64::decode_canonical("AQIDBAUGBwgJCgsMDQ4PEC==");
    let corrected = base64::decode_canonical("AQIDBAUGBwgJCgsMDQ4PEA==");
    assert_eq!((printed, corrected), (None, Some((1..=16).collect())));
}

#[test]
fn a_request_that_is_not_a_get_over_http_1_1_with_no_body_is_refused() {
    let headers = &GOOD[..];
    assert!(accept(&head("GET /chat HTTP/1.1", headers), &[]).is_ok());
    assert_eq!(accept(&head("POST /chat HTTP/1.1", headers), &[]).err(), Some(Refusal::NotGet));
    assert_eq!(accept(&head("get /chat HTTP/1.1", headers), &[]).err(), Some(Refusal::NotGet));
    assert!(malformed(&head("GET /chat HTTP/1.0", headers)), "HTTP/1.0 cannot upgrade");
    let with_body = |extra: &str| head("GET /chat HTTP/1.1", &[headers, &[extra]].concat());
    assert!(accept(&with_body("Content-Length: 0"), &[]).is_ok());
    assert!(malformed(&with_body("Content-Length: 5")));
    assert!(malformed(&with_body("Transfer-Encoding: chunked")));
}

#[test]
fn host_upgrade_and_connection_must_be_there() {
    // No Host, or two, is refused by `http` itself (RFC 9112 section 3.2), so no
    // such request reaches `accept`; an empty one parses, and `accept` refuses it.
    for host in [&[][..], &["Host: a", "Host: b"]] {
        let kept: Vec<&str> = GOOD.iter().copied().filter(|h| !h.to_ascii_lowercase().starts_with("host:")).collect();
        let text = format!("GET /chat HTTP/1.1\r\n{}\r\n\r\n", [&kept[..], host].concat().join("\r\n"));
        assert!(matches!(parse(text.as_bytes()), Err(_)), "{host:?}");
    }
    assert!(malformed(&without("host", &["Host:"])));
    for upgrade in [&[][..], &["Upgrade: h2c"], &["Upgrade: websockets"], &["Upgrade: web socket"], &["Upgrade:"]] {
        assert!(malformed(&without("upgrade", upgrade)), "{upgrade:?}");
    }
    for connection in [&[][..], &["Connection: keep-alive"], &["Connection: close"], &["Connection: Upgraded"], &["Connection:"]] {
        assert!(malformed(&without("connection", connection)), "{connection:?}");
    }
}

#[test]
fn header_lists_may_be_split_over_lines_commas_and_cases() {
    for connection in [
        &["Connection: keep-alive, Upgrade"][..],
        &["Connection: keep-alive", "Connection: upgrade"],
        &["CONNECTION: UPGRADE"],
        &["Connection:  ,, Upgrade ,"],
        &["connection: close,\tUpgrade"],
    ] {
        assert!(accept(&without("connection", connection), &[]).is_ok(), "{connection:?}");
    }
    for upgrade in [&["Upgrade: foo, WebSocket"][..], &["Upgrade: h2c", "Upgrade: websocket"], &["UPGRADE: WEBSOCKET"]] {
        assert!(accept(&without("upgrade", upgrade), &[]).is_ok(), "{upgrade:?}");
    }
}

#[test]
fn the_key_must_be_one_canonical_base64_of_16_bytes() {
    let key = |value: &str| without("sec-websocket-key", &[&format!("Sec-WebSocket-Key: {value}")]);
    assert!(accept(&key("dGhlIHNhbXBsZSBub25jZQ=="), &[]).is_ok());
    assert!(accept(&key("AQIDBAUGBwgJCgsMDQ4PEA=="), &[]).is_ok());
    for bad in [
        "",
        "dGhlIHNhbXBsZSBub25jZQ",         // no padding
        "AQIDBAUGBwgJCgsMDQ4P",           // 15 bytes
        "AQIDBAUGBwgJCgsMDQ4PEBE=",       // 17 bytes
        "AQIDBAUGBwgJCgsMDQ4PEC==",       // the RFC's own example, with pad bits (erratum 3150)
        "dGhlIHNhbXBsZSBub25jZQ=x",
        "not base 64 at all, not even",
        "AQIDBAUGBwgJCgsM DQ4PEA==",
    ] {
        assert!(malformed(&key(bad)), "{bad:?}");
    }
    assert!(malformed(&without("sec-websocket-key", &[])), "no key");
    // A key twice is refused, even twice the same (section 11.3.1).
    let twice = ["Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==", "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ=="];
    assert!(malformed(&without("sec-websocket-key", &twice)));
}

#[test]
fn the_version_must_be_13_and_other_numbers_get_426() {
    let version = |value: &str| without("sec-websocket-version", &[&format!("Sec-WebSocket-Version: {value}")]);
    assert!(accept(&version("13"), &[]).is_ok());
    for other in ["0", "7", "8", "12", "14", "25", "99", "100", "255"] {
        assert_eq!(accept(&version(other), &[]).err(), Some(Refusal::Version), "{other}");
    }
    for bad in ["", "256", "999", "013", "00", "1 3", "-1", "+13", "abc", "13.0", "13, 13", "0x0d"] {
        assert!(malformed(&version(bad)), "{bad:?}");
    }
    assert!(malformed(&without("sec-websocket-version", &[])), "no version");
    // Twice is refused (section 11.3.5), even if both say 13.
    assert!(malformed(&without("sec-websocket-version", &["Sec-WebSocket-Version: 13", "Sec-WebSocket-Version: 13"])));
    assert!(malformed(&without("sec-websocket-version", &["Sec-WebSocket-Version: 8", "Sec-WebSocket-Version: 13"])));
    // The answer says which version this server speaks (section 4.4).
    let answer = Refusal::Version.response();
    assert_eq!(answer.status, 426);
    assert_eq!(header(&answer, "sec-websocket-version"), Some("13"));
}

#[test]
fn subprotocols_are_chosen_in_the_clients_order_or_not_at_all() {
    let offer = |lines: &[&str]| with(lines);
    let chosen = |request: &Request, supported: &[&str]| accept(request, supported).unwrap().protocol().map(str::to_string);
    let two = offer(&["Sec-WebSocket-Protocol: a, b"]);
    assert_eq!(chosen(&two, &["b", "a"]), Some("a".into()), "the client's first wish that we support");
    assert_eq!(chosen(&two, &["b"]), Some("b".into()));
    assert_eq!(chosen(&two, &["c"]), None);
    assert_eq!(chosen(&two, &[]), None);
    assert_eq!(chosen(&with(&[]), &["a"]), None);
    let split = offer(&["Sec-WebSocket-Protocol: a", "Sec-WebSocket-Protocol: b , c"]);
    assert_eq!(accept(&split, &[]).unwrap().offered_protocols(), ["a", "b", "c"]);
    assert_eq!(chosen(&split, &["c"]), Some("c".into()));
    assert_eq!(chosen(&offer(&["Sec-WebSocket-Protocol: Chat"]), &["chat"]), None, "names are compared as written");
    // What is chosen is what the answer says, and only that.
    let answer = accept(&two, &["b"]).unwrap().response();
    assert_eq!(header(&answer, "sec-websocket-protocol"), Some("b"));
    for bad in ["", ",", " , ", "a b", "a;b", "a/b", "\"a\"", "a, b c", "a,\u{e9}"] {
        assert!(malformed(&offer(&[&format!("Sec-WebSocket-Protocol: {bad}")])), "{bad:?}");
    }
    // Every character that a token may have makes a good name.
    for c in "!#$%&'*+-.^_`|~0aZ".chars() {
        let name = format!("x{c}");
        let request = offer(&[&format!("Sec-WebSocket-Protocol: {name}")]);
        let answer = accept(&request, &[&name]).unwrap().response();
        assert_eq!((answer.status, header(&answer, "sec-websocket-protocol")), (101, Some(name.as_str())));
    }
}

#[test]
fn extensions_are_checked_for_their_grammar_and_never_accepted() {
    for good in [
        "permessage-deflate",
        "permessage-deflate; client_max_window_bits",
        "permessage-deflate; client_max_window_bits=15, x-webkit-deflate-frame",
        "foo; bar=\"a, b;c\"",
        "foo; bar=\"a\\\"b\"",
        "foo;bar=1;baz",
        "a, , b",
    ] {
        let request = with(&[&format!("Sec-WebSocket-Extensions: {good}")]);
        let answer = accept(&request, &[]).unwrap_or_else(|e| panic!("{good:?}: {e:?}")).response();
        assert!(header(&answer, "sec-websocket-extensions").is_none(), "{good:?} was taken up");
    }
    let split = with(&["Sec-WebSocket-Extensions: a", "Sec-WebSocket-Extensions: b; c=d"]);
    assert!(accept(&split, &[]).is_ok());
    for bad in ["", ",", ";x", "foo;", "foo;;bar", "foo; =x", "foo; bar=\"open", "foo; bar=\"a\"b\"", "foo bar", "foo; b ar", "foo; bar=\"a\\\""] {
        assert!(malformed(&with(&[&format!("Sec-WebSocket-Extensions: {bad}")])), "{bad:?}");
    }
    assert!(malformed(&with(&["Sec-WebSocket-Extensions: a", "Sec-WebSocket-Extensions: ;"])));
}

#[test]
fn the_origin_is_handed_to_the_caller() {
    let handshake = accept(&with(&[]), &[]).unwrap();
    assert_eq!(handshake.origin(), Some("http://example.com"));
    assert!(handshake.origin_is_one_of(&["https://a.example", "http://example.com"]));
    assert!(handshake.origin_is_one_of(&["HTTP://EXAMPLE.COM"]), "case does not matter");
    // Not by prefix, suffix or part: `http://example.co` and `example.com` are other origins.
    let others = ["http://example.com:8080", "https://example.com", "http://example.com/", "http://evil.example", "http://example.co", "example.com", "http://", ""];
    assert!(!handshake.origin_is_one_of(&others));
    assert!(!handshake.origin_is_one_of(&[]));
    // No Origin: not a browser. It is the caller's decision, so it is not "one of" anything.
    let none = accept(&without("origin", &[]), &[]).unwrap();
    assert_eq!(none.origin(), None);
    assert!(!none.origin_is_one_of(&["http://example.com", "null"]));
    // `null` is an origin that some pages have; it is only allowed when named.
    let null = accept(&without("origin", &["Origin: null"]), &[]).unwrap();
    assert_eq!(null.origin(), Some("null"));
    assert!(null.origin_is_one_of(&["null"]));
    assert!(!null.origin_is_one_of(&["http://example.com"]));
    // Two Origins are two readings.
    assert!(malformed(&with(&["Origin: http://evil.example"])));
    // Accepting the handshake does not judge the origin: that is for the caller.
    let evil = accept(&without("origin", &["Origin: https://evil.example"]), &[]).unwrap();
    assert!(!evil.origin_is_one_of(&["http://example.com"]));
}

#[test]
fn refusals_are_answered_with_their_status_and_headers() {
    let not_get = Refusal::NotGet.response();
    assert_eq!((not_get.status, header(&not_get, "allow")), (405, Some("GET")));
    let bad = Refusal::Malformed("the key is bad").response();
    assert_eq!(bad.status, 400);
    assert_eq!(bad.body, b"the key is bad");
    let version = Refusal::Version.response();
    assert_eq!((version.status, header(&version, "sec-websocket-version")), (426, Some("13")));
    assert_eq!((header(&version, "upgrade"), header(&version, "connection")), (Some("websocket"), Some("Upgrade")));
    assert_eq!(Refusal::Forbidden.response().status, 403);
    for refusal in [Refusal::NotGet, Refusal::Malformed("x"), Refusal::Version, Refusal::Forbidden] {
        assert_eq!(refusal.response().status, refusal.status());
        // A refusal ends the exchange, it does not switch protocols: only a 426 names `Upgrade`,
        // as RFC 9110 section 15.5.22 asks of it.
        assert_eq!(header(&refusal.response(), "upgrade").is_some(), refusal == Refusal::Version);
    }
}

fn answer_of(handshake: &crate::handshake::Handshake) -> (u16, Vec<(String, String)>) {
    let response = handshake.response();
    let text = String::from_utf8(response.to_bytes()).unwrap();
    let headers = text
        .lines()
        .skip(1)
        .filter_map(|line| line.split_once(": "))
        .map(|(n, v)| (n.to_string(), v.to_string()))
        .collect();
    (response.status, headers)
}

#[test]
fn a_client_opening_is_accepted_by_the_server_and_its_answer_by_the_client() {
    use crate::handshake::Opening;
    // The nonce of the RFC's example (section 4.1, as corrected by erratum 3150).
    let nonce: [u8; 16] = core::array::from_fn(|i| i as u8 + 1);
    let opening = Opening::new(nonce, &["chat", "superchat"]).unwrap();
    assert_eq!(opening.key(), "AQIDBAUGBwgJCgsMDQ4PEA==");
    let bytes = opening.request("server.example.com:8080", "/chat?room=1", &[("Origin", "http://example.com")]).unwrap();
    let text = String::from_utf8(bytes.clone()).unwrap();
    assert!(text.starts_with("GET /chat?room=1 HTTP/1.1\r\nHost: server.example.com:8080\r\n"), "{text}");
    assert!(text.ends_with("Sec-WebSocket-Protocol: chat, superchat\r\nOrigin: http://example.com\r\n\r\n"), "{text}");
    let request = match parse(&bytes) {
        Ok(Parsed::Done(request, used)) if used == bytes.len() => request,
        other => panic!("{other:?}"),
    };
    let handshake = accept(&request, &["superchat"]).unwrap();
    assert_eq!(handshake.origin(), Some("http://example.com"));
    let (status, headers) = answer_of(&handshake);
    assert_eq!(opening.check(status, &headers), Ok(Some("superchat".to_string())));
    // With no subprotocol in common there is none, and that is no failure.
    let (status, headers) = answer_of(&accept(&request, &[]).unwrap());
    assert_eq!(opening.check(status, &headers), Ok(None));
}

#[test]
fn a_client_takes_only_an_answer_that_switches_to_its_own_key() {
    use crate::handshake::Opening;
    let opening = Opening::new([9; 16], &["chat"]).unwrap();
    let accept_value = accept(
        &head("GET / HTTP/1.1", &["Host: h", "Upgrade: websocket", "Connection: Upgrade", &format!("Sec-WebSocket-Key: {}", opening.key()), "Sec-WebSocket-Version: 13"]),
        &[],
    )
    .map(|h| answer_of(&h).1)
    .unwrap();
    let good: Vec<(String, String)> = accept_value;
    assert_eq!(opening.check(101, &good), Ok(None));
    let with = |extra: &[(&str, &str)]| {
        let mut headers = good.clone();
        headers.extend(extra.iter().map(|(n, v)| (n.to_string(), v.to_string())));
        headers
    };
    let without = |name: &str| good.iter().filter(|(n, _)| !n.eq_ignore_ascii_case(name)).cloned().collect::<Vec<_>>();
    assert_eq!(opening.check(200, &good), Err("the server did not switch protocols"));
    assert_eq!(opening.check(101, &without("upgrade")), Err("the Upgrade field does not name websocket"));
    assert_eq!(opening.check(101, &without("connection")), Err("the Connection field does not name Upgrade"));
    assert_eq!(opening.check(101, &without("sec-websocket-accept")), Err("the Sec-WebSocket-Accept does not answer our key"));
    // The accept value of another key: the RFC's own example.
    let mut other = without("sec-websocket-accept");
    other.push(("Sec-WebSocket-Accept".into(), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=".into()));
    assert_eq!(opening.check(101, &other), Err("the Sec-WebSocket-Accept does not answer our key"));
    let twice = with(&[("sec-websocket-accept", &good.iter().find(|(n, _)| n == "Sec-WebSocket-Accept").unwrap().1)]);
    assert_eq!(opening.check(101, &twice), Err("a handshake field appears more than once"));
    assert_eq!(opening.check(101, &with(&[("Sec-WebSocket-Extensions", "permessage-deflate")])), Err("the server chose an extension we did not offer"));
    assert_eq!(opening.check(101, &with(&[("Sec-WebSocket-Protocol", "superchat")])), Err("the server chose a subprotocol we did not offer"));
    assert_eq!(opening.check(101, &with(&[("Sec-WebSocket-Protocol", "chat")])), Ok(Some("chat".into())));
    // Upgrade and Connection may be lists, in any case.
    let mut listed = without("upgrade");
    listed.retain(|(n, _)| !n.eq_ignore_ascii_case("connection"));
    listed.extend([("upgrade".to_string(), "h2c, WebSocket".to_string()), ("CONNECTION".to_string(), "keep-alive, upgrade".to_string())]);
    assert_eq!(opening.check(101, &listed), Ok(None));
}

#[test]
fn nothing_a_client_caller_gives_can_split_the_request_or_replace_a_field() {
    use crate::handshake::Opening;
    assert_eq!(Opening::new([0; 16], &["a b"]), Err("a subprotocol that is not a token"));
    let opening = Opening::new([0; 16], &[]).unwrap();
    assert_eq!(opening.request("h", "x", &[]), Err("the target is not a path"));
    assert_eq!(opening.request("h", "/a b", &[]), Err("the target is not a path"));
    assert_eq!(opening.request("h", "/a\r\nX: 1", &[]), Err("the target is not a path"));
    assert_eq!(opening.request("h\r\nX: 1", "/", &[]), Err("the host is not a host"));
    assert_eq!(opening.request("", "/", &[]), Err("the host is not a host"));
    assert_eq!(opening.request("h", "/", &[("Cookie", "a=1\r\nX: 1")]), Err("a header value with a control byte"));
    for ours in ["Host", "upgrade", "Connection", "Sec-WebSocket-Key", "sec-websocket-version", "Content-Length", "Bad Name"] {
        assert_eq!(opening.request("h", "/", &[(ours, "x")]), Err("a header name that is not a token, or one the handshake writes itself"), "{ours}");
    }
    let text = String::from_utf8(opening.request("h", "/", &[("Cookie", "a=1")]).unwrap()).unwrap();
    assert!(!text.contains("Sec-WebSocket-Protocol"), "no protocol line when none is offered");
    assert_eq!(text.matches("\r\n").count(), 8, "{text}");
}

/// The request that a server makes of the `CONNECT` of HTTP/2 (RFC 8441 section 5.1): the method, `:authority` as
/// `Host`, the `:protocol` field, and the fields of the example.
fn connect(protocol: Option<&str>, fields: &[(&str, &str)]) -> Request {
    let mut headers = vec![("host".to_string(), "server.example.com".to_string())];
    headers.extend(protocol.map(|p| (":protocol".to_string(), p.to_string())));
    headers.extend(fields.iter().map(|(n, v)| (n.to_string(), v.to_string())));
    Request { method: "CONNECT".to_string(), path: "/chat".to_string(), query: None, version: (1, 1), headers }
}

const OVER_HTTP2: [(&str, &str); 4] = [
    ("sec-websocket-protocol", "chat, superchat"),
    ("sec-websocket-extensions", "permessage-deflate"),
    ("sec-websocket-version", "13"),
    ("origin", "http://www.example.com"),
];

#[test]
fn the_connect_of_http2_is_accepted_and_answered_without_key_upgrade_or_connection() {
    let request = connect(Some("websocket"), &OVER_HTTP2);
    let handshake = accept(&request, &["superchat"]).unwrap();
    assert_eq!(handshake.origin(), Some("http://www.example.com"));
    assert_eq!(handshake.offered_protocols(), ["chat", "superchat"]);
    assert_eq!(handshake.protocol(), Some("superchat"));
    assert!(!handshake.deflate());
    // The answer is the `101` that a server sends as 200, with nothing of the upgrade of HTTP/1.1.
    let (status, headers) = answer_of(&handshake);
    assert_eq!(status, 101);
    assert_eq!(headers, [("Sec-WebSocket-Protocol".to_string(), "superchat".to_string())]);
    // The extension goes the same way as for a `GET`.
    let handshake = crate::handshake::accept_deflate(&request, &[]).unwrap();
    assert!(handshake.deflate());
    let (_, headers) = answer_of(&handshake);
    assert_eq!(headers.len(), 1);
    assert_eq!(headers[0].0, "Sec-WebSocket-Extensions");
    assert!(headers[0].1.starts_with("permessage-deflate"));
    // A key says nothing here, whatever it is and however often it comes.
    let keys = [&OVER_HTTP2[..], &[("sec-websocket-key", "no key"), ("sec-websocket-key", "at all")]].concat();
    assert!(accept(&connect(Some("websocket"), &keys), &[]).is_ok());
}

#[test]
fn every_other_condition_holds_for_the_connect_of_http2() {
    let but = |name: &str, instead: &[(&str, &str)]| {
        let kept: Vec<(&str, &str)> = OVER_HTTP2.iter().copied().filter(|(n, _)| *n != name).collect();
        assert_eq!(kept.len() + 1, OVER_HTTP2.len());
        connect(Some("websocket"), &[&kept[..], instead].concat())
    };
    assert!(malformed(&but("sec-websocket-version", &[])));
    assert!(malformed(&but("sec-websocket-version", &[("sec-websocket-version", "13"), ("sec-websocket-version", "13")])));
    assert_eq!(accept(&but("sec-websocket-version", &[("sec-websocket-version", "12")]), &[]), Err(Refusal::Version));
    assert!(malformed(&but("origin", &[("origin", "http://a.example"), ("origin", "http://b.example")])));
    assert!(malformed(&but("sec-websocket-protocol", &[("sec-websocket-protocol", "a b")])));
    assert!(malformed(&but("sec-websocket-extensions", &[("sec-websocket-extensions", "\"open")])));
    // Bytes after the head would be read as frames: a length is refused as for a `GET`.
    assert!(malformed(&connect(Some("websocket"), &[&OVER_HTTP2[..], &[("content-length", "5")]].concat())));
    // No host.
    let mut request = connect(Some("websocket"), &OVER_HTTP2);
    request.headers.remove(0);
    assert!(malformed(&request));
    // And with none of that it is taken.
    assert!(accept(&but("origin", &[]), &[]).is_ok());
}

#[test]
fn a_connect_is_a_handshake_only_with_the_protocol_field_of_websocket() {
    assert_eq!(accept(&connect(None, &OVER_HTTP2), &[]), Err(Refusal::NotGet));
    assert_eq!(accept(&connect(Some("webtransport"), &OVER_HTTP2), &[]), Err(Refusal::NotGet));
    assert_eq!(accept(&connect(Some("WebSocket"), &OVER_HTTP2), &[]), Err(Refusal::NotGet));
    // The field does not make a `GET` the other handshake: it still needs its `Upgrade`, `Connection` and key.
    let mut get = connect(Some("websocket"), &OVER_HTTP2);
    get.method = "GET".to_string();
    assert!(malformed(&get));
    // Nor any other method.
    get.method = "POST".to_string();
    assert_eq!(accept(&get, &[]), Err(Refusal::NotGet));
    // No request of HTTP/1.1 can carry the field: its name is not a token.
    for line in [":protocol: websocket", ":protocol:websocket"] {
        let text = format!("CONNECT /chat HTTP/1.1\r\nHost: server.example.com\r\n{line}\r\nSec-WebSocket-Version: 13\r\n\r\n");
        assert!(parse(text.as_bytes()).is_err(), "{line}");
    }
}
