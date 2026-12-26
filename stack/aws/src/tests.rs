// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The properties the module docs claim, over a socket on this machine. Each signature is computed again from what
//! arrived.

use crate::{base64, Api, Date, Error, Keys};
use client::Roots;
use json::Value;
use object_store::{sigv4, Credentials, Header};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::time::Duration;

const DATE: Date = Date { year: 2026, month: 12, day: 23, hour: 9, minute: 30, second: 0 };
const KIND: &str = "application/x-amz-json-1.0";
const ACTION: &str = "DynamoDB_20120810.GetItem";
// The example key of the AWS documentation.
const SECRET_KEY: &str = "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY";
const SESSION: &str = "SESSION/token+EXAMPLE==";

fn keys(session: Option<&str>) -> Keys {
    Keys::new("AKIDEXAMPLE", SECRET_KEY, session).unwrap()
}

/// What arrived at the service.
struct Got {
    first: String,
    fields: Vec<Header>,
    body: String,
}

impl Got {
    fn field(&self, name: &str) -> Option<&str> {
        self.fields.iter().find(|h| h.name == name).map(|h| h.value.as_str())
    }
}

/// Answers one request on `listener` and gives it back.
fn serve(listener: &TcpListener, status: u16, answer: &str) -> Got {
    let (mut stream, _) = listener.accept().unwrap();
    let (mut head, mut byte) = (Vec::new(), [0]);
    while !head.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte).unwrap();
        head.push(byte[0]);
    }
    let head = String::from_utf8(head).unwrap();
    let mut lines = head.trim_end().split("\r\n");
    let first = lines.next().unwrap().to_string();
    let fields = lines.map(|line| line.split_once(':').unwrap()).map(|(n, v)| Header::new(n, v)).collect();
    let mut got = Got { first, fields, body: String::new() };
    let mut body = vec![0; got.field("content-length").unwrap().parse().unwrap()];
    stream.read_exact(&mut body).unwrap();
    got.body = String::from_utf8(body).unwrap();
    // The client may have closed already, when the answer is over its limit.
    let _ = write!(stream, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\n\r\n{answer}", answer.len());
    got
}

/// Asks a service that gives this answer, and returns the request with the result. An answer may have 100 bytes.
fn ask(status: u16, answer: &str, session: Option<&str>) -> (Got, Result<Value, Error>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let api = Api::at(&address, "dynamodb", KIND, "eu-central-1", keys(session), Arc::new(Roots::new())).unwrap();
    let api = api.clock(|| DATE).limits(Duration::from_secs(10), 100);
    std::thread::scope(|scope| {
        let served = scope.spawn(move || serve(&listener, status, answer));
        let result = api.call(ACTION, &json::decode(r#"{"TableName":"t"}"#).unwrap());
        (served.join().unwrap(), result)
    })
}

#[test]
fn a_call_is_one_post_with_its_action() {
    let (got, answer) = ask(200, r#"{"a":"b"}"#, None);
    assert_eq!(answer.unwrap().get("a").and_then(|a| a.as_str()), Some("b"));
    assert_eq!((got.first.as_str(), got.body.as_str()), ("POST / HTTP/1.1", r#"{"TableName":"t"}"#));
    assert_eq!((got.field("content-type"), got.field("x-amz-target")), (Some(KIND), Some(ACTION)));
}

#[test]
fn an_answer_with_nothing_in_it_is_for_tell_only() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let api = Api::at(&address, "sqs", KIND, "eu-central-1", keys(None), Arc::new(Roots::new())).unwrap();
    std::thread::scope(|scope| {
        scope.spawn(move || [200, 200, 400].map(|status| serve(&listener, status, "")));
        let asked = Value::Object(Vec::new().into());
        assert_eq!(api.call(ACTION, &asked), Err(Error::Unreadable));
        assert_eq!(api.tell(ACTION, &asked), Ok(()));
        assert_eq!(api.tell(ACTION, &asked), Err(Error::Refused(400, String::new())));
    });
}

#[test]
fn the_signature_covers_the_body_and_every_field_of_ours() {
    for (session, covered) in [
        (None, "content-type;host;x-amz-content-sha256;x-amz-date;x-amz-target"),
        (Some(SESSION), "content-type;host;x-amz-content-sha256;x-amz-date;x-amz-security-token;x-amz-target"),
    ] {
        let (got, _) = ask(200, "{}", session);
        assert_eq!(got.field("x-amz-security-token"), session);
        let own: Vec<Header> = ["content-type", "x-amz-target", "x-amz-security-token"]
            .iter()
            .filter_map(|name| Some(Header::new(name, got.field(name)?)))
            .collect();
        let credentials = Credentials::new("AKIDEXAMPLE", SECRET_KEY);
        let host = got.field("host").unwrap();
        let signed = sigv4::sign(&credentials, "POST", "/", "", &own, got.body.as_bytes(), &DATE, "eu-central-1", "dynamodb", host);
        assert_eq!(got.field("authorization"), Some(signed.authorization.as_str()));
        assert_eq!(got.field("x-amz-date"), Some("20261223T093000Z"));
        assert_eq!(got.field("x-amz-content-sha256"), Some(signed.content_sha256.as_str()));
        assert!(signed.authorization.contains(&format!("SignedHeaders={covered},")), "{}", signed.authorization);
    }
}

#[test]
fn the_signature_is_the_one_another_program_computes() {
    // Computed with Python's `hmac` and `hashlib` from the steps in the AWS documentation.
    let own = [
        Header::new("Content-Type", "application/x-amz-json-1.1"),
        Header::new("X-Amz-Target", "secretsmanager.GetSecretValue"),
        Header::new("X-Amz-Security-Token", SESSION),
    ];
    let (credentials, host) = (Credentials::new("AKIDEXAMPLE", SECRET_KEY), "secretsmanager.eu-central-1.amazonaws.com");
    let body = br#"{"SecretId":"db"}"#;
    let signed = sigv4::sign(&credentials, "POST", "/", "", &own, body, &DATE, "eu-central-1", "secretsmanager", host);
    let expected = "Signature=a65b1691e0ebbfe981bb7657e1cd013c27b1115217b111c31ee413d11031ec88";
    assert!(signed.authorization.ends_with(expected), "{}", signed.authorization);
}

#[test]
fn a_key_or_the_text_of_an_answer_is_never_printed() {
    let api = Api::new("dynamodb", KIND, "eu-central-1", keys(Some(SESSION)), Arc::new(Roots::new())).unwrap();
    let printed = format!("{api:?}");
    for hidden in ["AKIDEXAMPLE", SECRET_KEY, SESSION] {
        assert!(!printed.contains(hidden), "{printed}");
    }
    let refused = r#"{"__type":"EXAMPLE-PASSWORD","message":"EXAMPLE-PASSWORD"}"#;
    assert_eq!(ask(400, refused, None).1, Err(Error::Refused(400, String::new())));
    assert_eq!(ask(200, r#"{"a":"EXAMPLE-PASSWORD""#, None).1, Err(Error::Unreadable));
}

#[test]
fn a_refusal_has_the_word_of_the_service() {
    let refused = |word: &str| match ask(400, &format!(r#"{{"__type":"{word}"}}"#), None).1 {
        Err(Error::Refused(400, word)) => word,
        other => panic!("{other:?}"),
    };
    assert_eq!(refused("ThrottlingException"), "ThrottlingException");
    assert_eq!(refused("com.amazonaws.dynamodb.v20120810#ThrottlingException"), "ThrottlingException");
    assert_eq!(refused(&"A".repeat(64)), "A".repeat(64));
    assert_eq!(refused(&"A".repeat(65)), "");
    assert_eq!(ask(503, "<html>", None).1, Err(Error::Refused(503, String::new())));
}

#[test]
fn an_answer_has_a_size_limit() {
    let answer = |length: usize| format!("{{}}{}", " ".repeat(length - 2));
    assert!(ask(200, &answer(100), None).1.is_ok());
    assert!(matches!(ask(200, &answer(101), None).1, Err(Error::Connection(client::Error::TooLarge(_)))));
}

#[test]
fn only_https_leaves_this_machine() {
    let at = |address: &str, region: &str| Api::at(address, "dynamodb", KIND, region, keys(None), Arc::new(Roots::new())).map(|_| ());
    for address in ["http://127.0.0.1:4566", "http://localhost:4566/", "http://[::1]:4566", "https://vpce-1.example"] {
        assert_eq!(at(address, "eu-central-1"), Ok(()), "{address}");
    }
    for address in ["http://dynamodb.eu-central-1.amazonaws.com", "http://localhost.example", "http://10.0.0.1"] {
        assert_eq!(at(address, "eu-central-1"), Err(Error::BadAddress("another machine is reached over https only")), "{address}");
    }
    assert_eq!(at("https://a.example/path", "eu-central-1"), Err(Error::BadAddress("the address has a path")));
    assert_eq!(at("a.example", "eu-central-1"), Err(Error::BadAddress("the address is not a URL")));
    // The region is a part of the address.
    let new = |region: &str| Api::new("dynamodb", KIND, region, keys(None), Arc::new(Roots::new()));
    for region in ["", "eu.example/", "EU", "a@b"] {
        assert!(new(region).is_err(), "{region}");
    }
    let api = new("eu-central-1").unwrap();
    assert!(format!("{api:?}").contains(r#""https://dynamodb.eu-central-1.amazonaws.com""#), "{api:?}");
}

#[test]
fn keys_come_from_the_environment() {
    let from = |list: &[(&str, &str)]| Keys::from(|name| list.iter().find(|(n, _)| *n == name).map(|(_, v)| v.to_string())).map(|_| ());
    let (access, secret) = (("AWS_ACCESS_KEY_ID", "AKIDEXAMPLE"), ("AWS_SECRET_ACCESS_KEY", SECRET_KEY));
    assert_eq!(from(&[access, secret]), Ok(()));
    assert_eq!(from(&[access, secret, ("AWS_SESSION_TOKEN", "")]), Ok(()));
    assert_eq!(from(&[secret]), Err(Error::BadKey("AWS_ACCESS_KEY_ID is not set")));
    assert_eq!(from(&[access]), Err(Error::BadKey("AWS_SECRET_ACCESS_KEY is not set")));
    assert_eq!(from(&[access, ("AWS_SECRET_ACCESS_KEY", "")]), Err(Error::BadKey("the secret key is empty")));
    // A line break would end the header.
    for bad in [[("AWS_ACCESS_KEY_ID", "A\nB"), secret, secret], [access, secret, ("AWS_SESSION_TOKEN", "a b")]] {
        assert!(matches!(from(&bad), Err(Error::BadKey(_))), "{bad:?}");
    }
}

#[test]
fn base64_is_written_and_read_strictly() {
    // RFC 4648 section 10.
    for (text, bytes) in [("", ""), ("Zg==", "f"), ("Zm8=", "fo"), ("Zm9v", "foo"), ("Zm9vYg==", "foob"), ("Zm9vYmFy", "foobar")] {
        assert_eq!(base64::decode(text).as_deref(), Some(bytes.as_bytes()), "{text}");
        assert_eq!(base64::encode(bytes.as_bytes()), text);
    }
    assert_eq!(base64::decode("+/09"), Some(vec![0xfb, 0xfd, 0x3d]));
    assert_eq!(base64::encode(&[0xfb, 0xfd, 0x3d]), "+/09");
    for text in ["Zg=", "Zg", "Z===", "====", "Zh==", "Zm9=", "Zg==Zg==", "Zm-v", "Zm_v", "Zm9 ", "Zm9v\n"] {
        assert_eq!(base64::decode(text), None, "{text:?}");
    }
}
