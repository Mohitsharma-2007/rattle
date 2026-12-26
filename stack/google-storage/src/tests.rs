// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Against a server in this file that answers from a script. Nothing here has spoken to the real service.

use crate::checksum::{crc32c, encoded};
use crate::service_account::Account;
use crate::{Bucket, Error, Info, Token, Tokens};
use client::Options;
use session::base64url::decode;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

const SECRET: &str = "ya29.a-secret_token/1";

/// A server that gives these answers, one to each connection, and then the requests that it got.
struct Fake {
    address: String,
    thread: JoinHandle<Vec<String>>,
}

impl Fake {
    fn new(answers: Vec<String>) -> Fake {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let thread = std::thread::spawn(move || {
            answers.into_iter().map(|answer| {
                let (mut stream, _) = listener.accept().unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
                let mut request = Vec::new();
                let mut byte = [0];
                while !request.ends_with(b"\r\n\r\n") {
                    stream.read_exact(&mut byte).unwrap();
                    request.push(byte[0]);
                }
                let head = String::from_utf8(request).unwrap();
                let length = field(&head, "content-length").map_or(0, |n| n.parse().unwrap());
                let mut body = vec![0; length];
                stream.read_exact(&mut body).unwrap();
                stream.write_all(answer.as_bytes()).unwrap();
                head + &String::from_utf8(body).unwrap()
            }).collect()
        });
        Fake { address, thread }
    }

    fn bucket(&self, tokens: Tokens) -> Bucket {
        Bucket::at(&self.address, "my-bucket", Arc::new(tokens), Options { max_body: 1000, ..Options::default() }).unwrap()
    }

    fn requests(self) -> Vec<String> {
        self.thread.join().unwrap()
    }
}

fn field(head: &str, name: &str) -> Option<String> {
    let mut lines = head.split("\r\n").skip(1).take_while(|l| !l.is_empty()).filter_map(|l| l.split_once(':'));
    lines.find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_string())
}

fn answer(status: u16, fields: &str, body: &str) -> String {
    format!("HTTP/1.1 {status} X\r\n{fields}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
}

fn refusal(status: u16, reason: &str) -> String {
    answer(status, "", &format!(r#"{{"error":{{"errors":[{{"domain":"global","reason":"{reason}","message":"No."}}],"code":{status},"message":"No."}}}}"#))
}

const HELLO: &str = r#"{"kind":"storage#object","name":"a","size":"5","generation":"1712345678901234567","contentType":"text/plain","crc32c":"mnG7TA=="}"#;

fn hello() -> Info {
    Info { size: 5, generation: 1_712_345_678_901_234_567, content_type: "text/plain".into() }
}

/// `SECRET`, for an hour.
fn tokens() -> Tokens {
    Tokens::new(|| Ok((Token::new(SECRET)?, Duration::from_secs(3600))))
}

/// A key that the tests of `tls` have too.
mod keys;

/// The key file of an account whose token endpoint is this one.
fn key_file(endpoint: &str) -> String {
    let key = keys::RSA_PKCS8.replace('\n', "\\n");
    format!(
        r#"{{"type":"service_account","project_id":"p","private_key_id":"key-1","private_key":"{key}",
        "client_email":"me@p.example","client_id":"1","token_uri":"{endpoint}","universe_domain":"example.org"}}"#
    )
}

/// `token-1`, `token-2` and so on, and how many were given out.
fn counted(lasts: u64) -> (Tokens, Arc<AtomicU64>) {
    let count = Arc::new(AtomicU64::new(0));
    let of_source = count.clone();
    let source = move || Ok((Token::new(&format!("token-{}", of_source.fetch_add(1, Ordering::SeqCst) + 1))?, Duration::from_secs(lasts)));
    (Tokens::new(source), count)
}

#[test]
fn an_object_is_put_read_looked_at_and_deleted() {
    let hash = format!("X-Goog-Hash: crc32c={},md5=XUFAKrxLKna5cZ2REBfFkg==\r\n", encoded(crc32c(b"hello")));
    let fake = Fake::new(vec![
        answer(200, "", HELLO),
        answer(200, &format!("Content-Type: text/plain\r\nX-Goog-Generation: 7\r\n{hash}"), "hello"),
        answer(200, "", HELLO),
        "HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n".to_string(),
    ]);
    let bucket = fake.bucket(tokens());
    assert_eq!(bucket.put("a", b"hello", "text/plain"), Ok(hello()));
    let object = bucket.get("a").unwrap();
    assert_eq!((object.data.as_slice(), &*object.content_type, &*object.content_encoding, object.generation), (&b"hello"[..], "text/plain", "", Some(7)));
    assert_eq!(bucket.head("a"), Ok(hello()));
    assert_eq!(bucket.delete("a"), Ok(()));

    let requests = fake.requests();
    let lines: Vec<&str> = requests.iter().map(|r| r.lines().next().unwrap()).collect();
    assert_eq!(lines, [
        "POST /upload/storage/v1/b/my-bucket/o?uploadType=media&name=a HTTP/1.1",
        "GET /storage/v1/b/my-bucket/o/a?alt=media HTTP/1.1",
        "GET /storage/v1/b/my-bucket/o/a HTTP/1.1",
        "DELETE /storage/v1/b/my-bucket/o/a HTTP/1.1",
    ]);
    for request in &requests {
        assert_eq!(field(request, "authorization").unwrap(), format!("Bearer {SECRET}"));
    }
    assert_eq!(field(&requests[0], "content-type").unwrap(), "text/plain");
    assert_eq!(field(&requests[0], "x-goog-hash").unwrap(), "crc32c=mnG7TA==");
    assert!(requests[0].ends_with("\r\n\r\nhello"));
    assert_eq!(field(&requests[1], "accept-encoding").unwrap(), "gzip");
}

#[test]
fn the_checksum_is_the_known_one() {
    // The check value of CRC-32C in the catalogue of CRCs, and two of RFC 3720, B.4.
    assert_eq!(crc32c(b"123456789"), 0xe306_9283);
    assert_eq!(crc32c(&[0; 32]), 0x8a91_36aa);
    assert_eq!(crc32c(&[0xff; 32]), 0x62a8_ab43);
    assert_eq!(encoded(0xe306_9283), "4waSgw==");
    assert_eq!(encoded(0), "AAAAAA==");
    assert_eq!(encoded(!0), "/////w==");
}

#[test]
fn an_object_that_arrives_changed_is_an_error() {
    let right = encoded(crc32c(b"hello"));
    let one = format!("x-goog-hash: crc32c={right}\r\n");
    let two = format!("x-goog-hash: md5=XUFAKrxLKna5cZ2REBfFkg==\r\nx-goog-hash: crc32c={right}\r\n");
    let fake = Fake::new(vec![answer(200, &one, "hellO"), answer(200, &two, "hell"), answer(200, &two, "hello"), answer(200, "", "hello")]);
    let bucket = fake.bucket(tokens());
    assert_eq!(bucket.get("a"), Err(Error::Damaged));
    assert_eq!(bucket.get("a"), Err(Error::Damaged));
    assert_eq!(bucket.get("a").unwrap().data, b"hello");
    // An answer without a checksum has nothing to compare.
    assert_eq!(bucket.get("a").unwrap().data, b"hello");
}

#[test]
fn an_object_that_is_stored_shorter_than_sent_is_an_error() {
    // With the checksum of what was sent, so that the size alone tells.
    let shorter = HELLO.replace("mnG7TA==", &encoded(crc32c(b"hello!")));
    let fake = Fake::new(vec![answer(200, "", &shorter)]);
    assert_eq!(fake.bucket(tokens()).put("a", b"hello!", ""), Err(Error::Damaged));
}

#[test]
fn an_object_that_is_stored_with_another_checksum_is_an_error() {
    let fake = Fake::new(vec![answer(200, "", HELLO), answer(200, "", HELLO)]);
    let bucket = fake.bucket(tokens());
    // As long as what is stored, and not the same.
    assert_eq!(bucket.put("a", b"jello", ""), Err(Error::Damaged));
    assert_eq!(bucket.put_if("a", b"jello", "", 0), Err(Error::Damaged));
}

#[test]
fn an_upload_whose_answer_has_no_checksum_is_an_error() {
    let without = HELLO.replace(r#","crc32c":"mnG7TA==""#, "");
    let number = HELLO.replace(r#""mnG7TA==""#, "5");
    let fake = Fake::new(vec![answer(200, "", &without), answer(200, "", &number), answer(200, "", &without)]);
    let bucket = fake.bucket(tokens());
    assert_eq!(bucket.put("a", b"hello", ""), Err(Error::Damaged));
    assert_eq!(bucket.put("a", b"hello", ""), Err(Error::Damaged));
    // Looking at an object sends no data, so there is nothing to compare.
    assert_eq!(bucket.head("a"), Ok(hello()));
}

#[test]
fn a_write_can_ask_for_a_generation() {
    let fake = Fake::new(vec![answer(200, "", HELLO), refusal(412, "conditionNotMet")]);
    let bucket = fake.bucket(tokens());
    assert_eq!(bucket.put_if("a", b"hello", "text/plain", 0), Ok(hello()));
    assert_eq!(bucket.put_if("a", b"hello", "text/plain", hello().generation), Err(Error::Changed));
    let requests = fake.requests();
    assert!(requests[0].starts_with("POST /upload/storage/v1/b/my-bucket/o?uploadType=media&name=a&ifGenerationMatch=0 "));
    assert!(requests[1].contains("&name=a&ifGenerationMatch=1712345678901234567 "));
}

#[test]
fn a_name_stays_one_name() {
    let names = ["a/../../b/other/o/x", "a?alt=json&x", "50% ü#", "..."];
    let fake = Fake::new(names.iter().flat_map(|_| [answer(200, "", HELLO), answer(200, "", HELLO)]).collect());
    let bucket = fake.bucket(tokens());
    for name in names {
        bucket.head(name).unwrap();
        bucket.put(name, b"hello", "").unwrap();
    }
    let requests = fake.requests();
    for (i, name) in ["a%2F..%2F..%2Fb%2Fother%2Fo%2Fx", "a%3Falt%3Djson%26x", "50%25%20%C3%BC%23", "..."].iter().enumerate() {
        assert!(requests[2 * i].starts_with(&format!("GET /storage/v1/b/my-bucket/o/{name} HTTP/1.1\r\n")), "{}", requests[2 * i]);
        assert!(requests[2 * i + 1].starts_with(&format!("POST /upload/storage/v1/b/my-bucket/o?uploadType=media&name={name} ")));
    }
    // These never reach the service. The fake one would not answer.
    for bad in ["", ".", "..", "a\rb", "a\nb", &"x".repeat(1025)] {
        assert!(matches!(bucket.head(bad), Err(Error::BadName(_))), "{bad:?}");
        assert!(matches!(bucket.put(bad, b"", ""), Err(Error::BadName(_))), "{bad:?}");
        assert!(matches!(bucket.delete(bad), Err(Error::BadName(_))), "{bad:?}");
    }
}

#[test]
fn a_token_goes_to_this_machine_or_over_tls() {
    let at = |address: &str, name: &str| Bucket::at(address, name, Arc::new(tokens()), Options::default()).map(|_| ());
    for good in ["https://storage.googleapis.com", "https://10.0.0.1/", "http://127.0.0.1:9000", "http://[::1]:9000", "http://localhost:9000/"] {
        assert_eq!(at(good, "my-bucket"), Ok(()), "{good}");
    }
    for bad in ["http://storage.googleapis.com", "http://10.0.0.1", "http://localhost.example", "https://example.org/x", "ftp://localhost", ""] {
        assert!(matches!(at(bad, "my-bucket"), Err(Error::BadName(_))), "{bad}");
    }
    for bad in ["", "ab", "a/b", "My-Bucket", "..", "bucket-", ".bucket", "a?b", &"x".repeat(223)] {
        assert!(matches!(at("https://storage.googleapis.com", bad), Err(Error::BadName(_))), "{bad}");
    }
    at("https://storage.googleapis.com", "a_bucket.example.org").unwrap();
}

#[test]
fn a_token_is_used_until_it_is_about_to_end() {
    let (tokens, count) = counted(3600);
    for _ in 0..3 {
        assert_eq!(tokens.get(), Token::new("token-1"));
    }
    assert_eq!(count.load(Ordering::SeqCst), 1);
    // Four minutes before its end it is replaced. The tests' own time is far below the ten seconds around that.
    let (tokens, _) = counted(250);
    assert_eq!((tokens.get(), tokens.get()), (Token::new("token-1"), Token::new("token-1")));
    let (tokens, _) = counted(239);
    assert_eq!((tokens.get(), tokens.get()), (Token::new("token-1"), Token::new("token-2")));
}

#[test]
fn many_threads_fetch_one_token() {
    let (tokens, count) = counted(3600);
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| tokens.get().unwrap());
        }
    });
    assert_eq!(count.load(Ordering::SeqCst), 1);
}

#[test]
fn a_refused_token_is_replaced_once() {
    let fake = Fake::new(vec![refusal(401, "authError"), answer(200, "", HELLO), answer(200, "", HELLO), refusal(401, "authError"), refusal(401, "authError")]);
    let (tokens, count) = counted(3600);
    let bucket = fake.bucket(tokens);
    // The whole request goes out again, with its data.
    assert_eq!(bucket.put("a", b"hello", "text/plain"), Ok(hello()));
    assert_eq!(bucket.head("a"), Ok(hello()));
    assert_eq!(bucket.head("a"), Err(Error::TokenRefused));
    assert_eq!(count.load(Ordering::SeqCst), 3);
    let requests = fake.requests();
    let used: Vec<String> = requests.iter().map(|r| field(r, "authorization").unwrap()).collect();
    assert_eq!(used, ["Bearer token-1", "Bearer token-2", "Bearer token-2", "Bearer token-2", "Bearer token-3"]);
    assert!(requests[1].ends_with("hello"));
}

#[test]
fn a_late_refusal_does_not_forget_the_new_token() {
    let (tokens, _) = counted(3600);
    let old = tokens.get().unwrap();
    tokens.forget(&old);
    let new = tokens.get().unwrap();
    tokens.forget(&old);
    assert_eq!(tokens.get(), Ok(new));
}

#[test]
fn a_refusal_says_what_it_was() {
    let long = "x".repeat(65);
    let cases = [
        (refusal(403, "forbidden"), Error::Forbidden),
        (refusal(404, "notFound"), Error::NotFound),
        (refusal(429, "rateLimitExceeded"), Error::Service(429, "rateLimitExceeded".into())),
        (answer(502, "", "<html>"), Error::Service(502, String::new())),
        (refusal(500, "a b"), Error::Service(500, String::new())),
        (refusal(500, &long), Error::Service(500, String::new())),
        (answer(302, "Location: http://example.org/\r\n", ""), Error::Service(302, String::new())),
        (answer(200, "", "{}"), Error::Unreadable),
        (answer(200, "", &HELLO.replace("\"5\"", "\"-5\"")), Error::Unreadable),
    ];
    let (answers, errors): (Vec<_>, Vec<_>) = cases.into_iter().unzip();
    let fake = Fake::new(answers);
    let bucket = fake.bucket(tokens());
    for error in errors {
        assert_eq!(bucket.head("a"), Err(error));
    }
}

#[test]
fn an_object_has_a_largest_size_both_ways() {
    let fake = Fake::new(vec![answer(200, "", &"x".repeat(1001))]);
    let bucket = fake.bucket(tokens());
    // The first never leaves.
    assert_eq!(bucket.put("a", &[b'x'; 1001], ""), Err(Error::TooLarge));
    assert!(matches!(bucket.get("a"), Err(Error::Connection(client::Error::TooLarge(_)))));
}

#[test]
fn the_metadata_server_gives_the_token() {
    let good = format!(r#"{{"access_token":"{SECRET}","expires_in":3599,"token_type":"Bearer"}}"#);
    let fake = Fake::new(vec![answer(200, "", &good)]);
    let tokens = Tokens::from_metadata(&fake.address);
    assert_eq!((tokens.get(), tokens.get()), (Token::new(SECRET), Token::new(SECRET)));
    let requests = fake.requests();
    assert!(requests[0].starts_with("GET /computeMetadata/v1/instance/service-accounts/default/token HTTP/1.1\r\n"));
    assert_eq!(field(&requests[0], "metadata-flavor").unwrap(), "Google");

    let bad = [
        answer(404, "", &good), answer(200, "", ""), answer(200, "", "{}"), answer(200, "", &good.replace("Bearer", "MAC")), answer(200, "", &good.replace("3599", "-1")),
        answer(200, "", &good.replace("3599", "\"3599\"")), answer(200, "", &good.replace("ya29", "ya 29")), answer(200, "", &good.replace(SECRET, "")),
    ];
    for bad in bad {
        let shown = bad.clone();
        let error = Tokens::from_metadata(&Fake::new(vec![bad]).address).get().unwrap_err();
        assert!(matches!(error, Error::NoToken(_)), "{shown}: {error:?}");
        assert!(!format!("{error:?} {error}").contains("secret"), "{error:?}");
    }
}

#[test]
fn a_key_signs_what_openssl_signs() {
    let account = Account::read(&key_file("https://oauth2.example/token")).unwrap();
    let statement = account.statement(1_800_000_010).unwrap();
    let parts: Vec<&str> = statement.split('.').collect();
    let text = |part: &str| String::from_utf8(decode(part).unwrap()).unwrap();
    assert_eq!(text(parts[0]), r#"{"alg":"RS256","typ":"JWT","kid":"key-1"}"#);
    assert_eq!(
        text(parts[1]),
        r#"{"iss":"me@p.example","aud":"https://oauth2.example/token","scope":"https://www.googleapis.com/auth/devstorage.read_write","iat":1800000000,"exp":1800003600}"#
    );
    // `openssl dgst -sha256 -sign` of the first two parts, with the same key (OpenSSL 3.5.10).
    assert_eq!(parts[2], "\
gyMj91HDwLzmGAVdxUkXNEho8OySNCXnaavwn-qWGtQEoejI-sjPibMx_dRuX2xyPUN8QpIkMBxtOI61sJ7FqoE9s0O0FtVuuoq25HrZb86e4tP7vs\
bzl8EQ_VCmlsLI2_ml2Lsr9c-Vqkk3M_jhYcb4rkantTvq1jw8ki8EHGSR50ljk9VUPkMASj8qHiARiqs7AsPYkgVu3hJj0NUwbYkFih4ZLhIIjuyC\
r-dmvbaJfvDSqzv87i524-QGUfwh9HbW8ANZKWe2skS904z7TJ91uiz8kEwAd15IRPMXE0WfDFEY-1NPFlu_fHeOrHfl0-IWCkmmnLrSr47IJOXSjg");
    assert_eq!(parts.len(), 3);
}

#[test]
fn a_name_in_the_key_file_cannot_add_a_claim() {
    let file = key_file("https://oauth2.example/token").replace("me@p.example", r#"me\",\"sub\":\"boss"#).replace("key-1", r#"k\",\"alg\":\"none"#);
    let statement = Account::read(&file).unwrap().statement(1_800_000_010).unwrap();
    let parts: Vec<_> = statement.split('.').map(|part| crate::json(&decode(part).unwrap())).collect();
    let field = |part: usize, name: &str| parts[part].as_ref().unwrap().get(name).and_then(|v| v.as_str());
    assert_eq!((field(0, "alg"), field(0, "kid")), (Some("RS256"), Some(r#"k","alg":"none"#)));
    assert_eq!((field(1, "iss"), field(1, "sub")), (Some(r#"me","sub":"boss"#), None));
}

#[test]
fn a_key_file_gives_the_token() {
    let good = format!(r#"{{"access_token":"{SECRET}","expires_in":3599,"token_type":"Bearer"}}"#);
    let fake = Fake::new(vec![answer(200, "", &good), answer(200, "", HELLO), answer(200, "", HELLO)]);
    let bucket = fake.bucket(Tokens::of_key_file(&key_file(&format!("{}/token", fake.address)), None).unwrap());
    let before = now();
    assert_eq!((bucket.head("a"), bucket.head("a")), (Ok(hello()), Ok(hello())));
    let requests = fake.requests();
    assert!(requests[0].starts_with("POST /token HTTP/1.1\r\n"));
    assert_eq!(field(&requests[0], "content-type").unwrap(), "application/x-www-form-urlencoded");
    assert_eq!(field(&requests[1], "authorization").unwrap(), format!("Bearer {SECRET}"));
    let body = requests[0].split("\r\n\r\n").nth(1).unwrap();
    let statement = body.strip_prefix("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer&assertion=").unwrap();
    let claims = crate::json(&decode(statement.split('.').nth(1).unwrap()).unwrap()).unwrap();
    let dated = claims.get("iat").unwrap().as_f64().unwrap() as u64 + 10;
    assert!((before..=now()).contains(&dated), "{dated}");
}

#[test]
fn a_key_file_can_ask_for_another_scope() {
    let good = format!(r#"{{"access_token":"{SECRET}","expires_in":3599,"token_type":"Bearer"}}"#);
    let fake = Fake::new(vec![answer(200, "", &good)]);
    let scope = r#"https://www.googleapis.com/auth/cloud-platform","sub":"boss"#;
    let tokens = Tokens::of_key_file_for(&key_file(&fake.address), scope, None).unwrap();
    assert_eq!(tokens.get(), Token::new(SECRET));
    let requests = fake.requests();
    let claims = crate::json(&decode(requests[0].split('.').rev().nth(1).unwrap()).unwrap()).unwrap();
    assert_eq!(claims.get("scope").and_then(|v| v.as_str()), Some(scope));
    assert!(claims.get("sub").is_none());
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}

#[test]
fn a_refused_key_says_why_and_never_what_was_sent() {
    let cases = [
        (r#"{"error":"invalid_grant","error_description":"Invalid JWT Signature."}"#, "the token endpoint answered 400 invalid_grant: the key was deleted, or this machine's clock is wrong"),
        (r#"{"error":"invalid_scope","error_description":"secret"}"#, "the token endpoint answered 400 invalid_scope"),
        (r#"{"error":"a.secret-Statement"}"#, "the token endpoint answered 400"),
        (&format!(r#"{{"error":"{}"}}"#, "x".repeat(65)), "the token endpoint answered 400"),
        (r#"{"error":{"code":400}}"#, "the token endpoint answered 400"),
        ("<html>", "the token endpoint answered 400"),
    ];
    for (body, why) in cases {
        let fake = Fake::new(vec![answer(400, "", body)]);
        let tokens = Tokens::of_key_file(&key_file(&fake.address), None).unwrap();
        assert_eq!(tokens.get(), Err(Error::NoToken(why.into())));
    }
    // Another host is never told by a redirect what was signed: the fake server would have a second request.
    let fake = Fake::new(vec![answer(307, "Location: http://127.0.0.1:1/\r\n", "")]);
    let tokens = Tokens::of_key_file(&key_file(&fake.address), None).unwrap();
    assert_eq!(tokens.get(), Err(Error::NoToken("the token endpoint answered 307".into())));
}

#[test]
fn a_key_file_that_cannot_be_used_is_refused_at_the_start() {
    let good = key_file("https://oauth2.example/token");
    Tokens::of_key_file(&good, None).unwrap();
    let cases = [
        ("", "", "it is not JSON"),
        ("service_account", "authorized_user", "it is not the key of a service account"),
        ("client_email", "other", "it has no client_email"),
        ("me@p.example", "", "it has no client_email"),
        ("private_key_id", "other", "it has no private_key_id"),
        ("\"private_key\"", "\"other\"", "it has no private_key"),
        ("token_uri", "other", "it has no token_uri"),
        ("https://oauth2", "http://oauth2", "its token_uri is not an https address"),
        ("https://oauth2", "file://oauth2", "its token_uri is not an https address"),
        ("BEGIN PRIVATE", "BEGIN PUBLIC", ""),
        ("MIIEvgIBADAN", "MIIEvgIBADAO", ""),
        ("BgkqhkiG", "BgkqhkiH", ""),
    ];
    for (old, new, why) in cases {
        let file = if old.is_empty() { good[1..].to_string() } else { good.replacen(old, new, 1) };
        let Err(Error::BadKeyFile(found)) = Tokens::of_key_file(&file, None) else { panic!("{old} -> {new}") };
        assert!(found == why || why.is_empty(), "{old} -> {new}: {found}");
        assert!(!found.contains("MII") && !found.contains("p52MEtuShp"), "{found}");
    }
    // In plain text only to this machine, as for the bucket.
    Tokens::of_key_file(&key_file("http://127.0.0.1:9000/token"), None).unwrap();
}

#[test]
fn without_certificates_to_trust_nothing_is_signed_away() {
    let tokens = Tokens::of_key_file(&key_file("https://127.0.0.1:1/token"), None).unwrap();
    let Err(Error::NoToken(why)) = tokens.get() else { panic!() };
    assert!(why.contains("BadUrl"), "{why}");
}

#[test]
fn without_a_token_nothing_is_sent() {
    let sent = Arc::new(Mutex::new(0));
    let asked = sent.clone();
    let tokens = Tokens::new(move || {
        *asked.lock().unwrap() += 1;
        Err(Error::NoToken("no".into()))
    });
    // Port 1 of this machine: a request would be another error.
    let bucket = Bucket::at("http://127.0.0.1:1", "my-bucket", Arc::new(tokens), Options::default()).unwrap();
    assert_eq!(bucket.head("a"), Err(Error::NoToken("no".into())));
    assert_eq!(*sent.lock().unwrap(), 1);
}

#[test]
fn a_token_is_never_printed() {
    let token = Token::new(SECRET).unwrap();
    let tokens = tokens();
    tokens.get().unwrap();
    assert!(!format!("{token:?} {tokens:?}").contains("secret"));
    // Nor when the service sends it back in its refusal.
    let fake = Fake::new(vec![refusal(400, SECRET), answer(200, "", SECRET)]);
    let bucket = fake.bucket(tokens);
    for _ in 0..2 {
        let error = bucket.head("a").unwrap_err();
        assert!(!format!("{error:?} {error}").contains("secret"), "{error:?}");
    }
    let error = Token::new("a secret\r\n").unwrap_err();
    assert!(!format!("{error:?} {error}").contains("secret"));
}

#[test]
fn no_part_of_the_code_can_panic_by_construction() {
    // A program built with Rattle aborts on a panic, so no answer of a server may have a way to one.
    for (file, source) in [
        ("checksum.rs", include_str!("checksum.rs")),
        ("lib.rs", include_str!("lib.rs")),
        ("service_account.rs", include_str!("service_account.rs")),
        ("storage.rs", include_str!("storage.rs")),
        ("token.rs", include_str!("token.rs")),
    ] {
        let found = no_panic::sites(source);
        assert!(found.is_empty(), "{file} can panic here: {found:?}");
    }
}
