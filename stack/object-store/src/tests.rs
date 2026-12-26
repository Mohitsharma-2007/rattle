//! The properties the module docs claim.
//!
//! The signatures are checked against two examples of the Amazon S3
//! documentation of Signature Version 4: a signed `GET` with a `Range`
//! header, and a presigned `GET`. The access key ID here is `AKIDEXAMPLE`,
//! because the documented one has the shape of a real key. The signature of
//! the `GET` does not depend on it; the presigned one does, and its value
//! was computed by a second implementation that gives the documented value
//! with the documented ID.
//!
//! The object operations are tested over loopback sockets against a
//! scripted fake server, which also plays the servers that misbehave. The
//! store over https is tested in `tests/secure.rs`.

use crate::store::{Config, Store, MAX_BODY, MAX_KEY};
use crate::encode::{encode_path, encode_query, encode_segment, Param};
use crate::error::{Error, ServerError};
use crate::sigv4::{self, Credentials, Date, Header};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::thread::JoinHandle;

mod certificates;
mod secure;

// ---- helpers ----

fn example_credentials() -> Credentials {
    Credentials::new("AKIDEXAMPLE", "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY")
}

fn example_date() -> Date {
    Date { year: 2015, month: 8, day: 30, hour: 12, minute: 36, second: 0 }
}

fn test_config(endpoint: String) -> Config {
    Config {
        endpoint,
        region: "us-east-1".to_string(),
        bucket: "my-bucket".to_string(),
        credentials: example_credentials(),
        service: "s3".to_string(),
    }
}

fn bind() -> (TcpListener, SocketAddr) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    (listener, address)
}

/// Accepts one connection, reads the request (head and body), then sends
/// `script` and closes. Returns the address and a handle that gives back
/// the raw request bytes.
fn fake_server(script: Vec<u8>) -> (SocketAddr, JoinHandle<Vec<u8>>) {
    let (listener, address) = bind();
    let thread = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.set_nodelay(true).unwrap();
        let mut request = Vec::new();
        let mut byte = [0u8; 1];
        while !request.ends_with(b"\r\n\r\n") {
            if stream.read_exact(&mut byte).is_err() {
                break;
            }
            request.push(byte[0]);
        }
        let text = String::from_utf8_lossy(&request).to_lowercase();
        let length = text
            .split("content-length: ")
            .nth(1)
            .and_then(|t| t.split("\r\n").next())
            .and_then(|s| s.trim().parse::<usize>().ok())
            .unwrap_or(0);
        let mut body = vec![0u8; length];
        if length > 0 {
            stream.read_exact(&mut body).unwrap();
            request.extend_from_slice(&body);
        }
        stream.write_all(&script).unwrap();
        request
    });
    (address, thread)
}

// ---- SigV4: what we are sure of ----

#[test]
fn empty_sha256_digest_is_the_known_value() {
    // FIPS 180-4: SHA-256 of the empty string. We are sure of this value.
    let digest = crypto::sha256(b"");
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
}

#[test]
fn amz_date_and_date_stamp_formats() {
    let d = example_date();
    assert_eq!(d.amz_date(), "20150830T123600Z");
    assert_eq!(d.date_stamp(), "20150830");
}

#[test]
fn credentials_debug_never_prints_the_secret() {
    let cred = example_credentials();
    let debug = format!("{cred:?}");
    assert!(!debug.contains("wJalrXUtnFEMI"), "secret leaked in Debug: {debug}");
    assert!(debug.contains("[redacted]"));
    assert!(debug.contains("AKIDEXAMPLE"));
}

#[test]
fn config_debug_never_prints_the_secret() {
    let config = test_config("localhost:9000".to_string());
    let debug = format!("{config:?}");
    assert!(!debug.contains("wJalrXUtnFEMI"), "secret leaked in Debug: {debug}");
    assert!(debug.contains("[redacted]"));
}

#[test]
fn canonical_request_structure_matches_the_aws_docs() {
    // The AWS documentation defines the canonical request as:
    //   HTTPMethod + '\n' +
    //   CanonicalURI + '\n' +
    //   CanonicalQueryString + '\n' +
    //   CanonicalHeaders + '\n' +
    //   SignedHeaders + '\n' +
    //   HexEncode(Hash(RequestPayload))
    // We test the structure, not a specific signature value.
    let headers = [
        Header::new("content-type", "application/x-www-form-urlencoded; charset=utf-8"),
        Header::new("host", "iam.amazonaws.com"),
        Header::new("x-amz-date", "20150830T123600Z"),
    ];
    let (canonical, signed) = sigv4::canonical_request_for_test(
        "GET",
        "/",
        "Action=ListUsers&Version=2010-05-08",
        &headers,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    );
    let expected = "GET\n/\nAction=ListUsers&Version=2010-05-08\n\
                    content-type:application/x-www-form-urlencoded; charset=utf-8\n\
                    host:iam.amazonaws.com\n\
                    x-amz-date:20150830T123600Z\n\
                    \n\
                    content-type;host;x-amz-date\n\
                    e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    assert_eq!(canonical, expected);
    assert_eq!(signed, "content-type;host;x-amz-date");
}

#[test]
fn string_to_sign_structure_matches_the_aws_docs() {
    // The AWS documentation defines the string to sign as:
    //   Algorithm + '\n' +
    //   RequestDateTime + '\n' +
    //   CredentialScope + '\n' +
    //   HexEncode(Hash(CanonicalRequest))
    let d = example_date();
    let scope = "20150830/us-east-1/iam/aws4_request";
    let canonical = "GET\n/\n\nhost:iam.amazonaws.com\n\nhost\ne3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    let sts = sigv4::string_to_sign_for_test(&d, scope, canonical);
    // The structure: 4 lines separated by \n.
    let lines: Vec<&str> = sts.split('\n').collect();
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[0], "AWS4-HMAC-SHA256");
    assert_eq!(lines[1], "20150830T123600Z");
    assert_eq!(lines[2], scope);
    assert_eq!(lines[3].len(), 64); // hex SHA-256
    assert!(lines[3].chars().all(|c| c.is_ascii_hexdigit()));
}

#[test]
fn signing_key_derivation_matches_the_aws_docs_structure() {
    // The AWS documentation defines the signing key as:
    //   kSecret = "AWS4" + SecretKey
    //   kDate = HMAC(kSecret, Date)
    //   kRegion = HMAC(kDate, Region)
    //   kService = HMAC(kRegion, Service)
    //   kSigning = HMAC(kService, "aws4_request")
    // We test that the derivation is deterministic and that each step
    // changes the key.
    let cred = example_credentials();
    let d = example_date();
    let k1 = sigv4::signing_key_for_test(cred.secret(), &d.date_stamp(), "us-east-1", "iam");
    let k2 = sigv4::signing_key_for_test(cred.secret(), &d.date_stamp(), "us-east-1", "iam");
    assert_eq!(k1, k2, "signing key derivation must be deterministic");
    let k3 = sigv4::signing_key_for_test(cred.secret(), &d.date_stamp(), "us-west-2", "iam");
    assert_ne!(k1, k3, "different region must give a different key");
    let k4 = sigv4::signing_key_for_test(cred.secret(), "20150831", "us-east-1", "iam");
    assert_ne!(k1, k4, "different date must give a different key");
}

#[test]
fn sign_produces_a_well_formed_authorization_header() {
    let cred = example_credentials();
    let d = example_date();
    let signed = sigv4::sign(
        &cred,
        "GET",
        "/",
        "Action=ListUsers&Version=2010-05-08",
        &[Header::new("content-type", "application/x-www-form-urlencoded; charset=utf-8")],
        b"",
        &d,
        "us-east-1",
        "iam",
        "iam.amazonaws.com",
    );
    assert_eq!(signed.amz_date, "20150830T123600Z");
    assert_eq!(
        signed.content_sha256,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    // The Authorization header has the structure the AWS docs specify:
    //   AWS4-HMAC-SHA256 Credential=ACCESSKEY/SCOPE, SignedHeaders=..., Signature=...
    let auth = &signed.authorization;
    assert!(auth.starts_with("AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/20150830/us-east-1/iam/aws4_request"), "{auth}");
    assert!(auth.contains("SignedHeaders=content-type;host;x-amz-content-sha256;x-amz-date"), "{auth}");
    assert!(auth.contains(", Signature="), "{auth}");
    let sig = auth.rsplit("Signature=").next().unwrap();
    assert_eq!(sig.len(), 64);
    assert!(sig.chars().all(|c| c.is_ascii_hexdigit()));
}

#[test]
fn sign_is_deterministic_and_input_sensitive() {
    let cred = example_credentials();
    let d = example_date();
    let headers = [Header::new("content-type", "text/plain")];

    let a = sigv4::sign(&cred, "GET", "/", "", &headers, b"hello", &d, "us-east-1", "s3", "example.com");
    let b = sigv4::sign(&cred, "GET", "/", "", &headers, b"hello", &d, "us-east-1", "s3", "example.com");
    assert_eq!(a, b, "same input must give the same signature");

    let c = sigv4::sign(&cred, "GET", "/", "", &headers, b"world", &d, "us-east-1", "s3", "example.com");
    assert_ne!(a.authorization, c.authorization, "different payload must give a different signature");

    let d2 = Date { year: 2015, month: 8, day: 30, hour: 12, minute: 36, second: 1 };
    let e = sigv4::sign(&cred, "GET", "/", "", &headers, b"hello", &d2, "us-east-1", "s3", "example.com");
    assert_ne!(a.authorization, e.authorization, "different date must give a different signature");

    let f = sigv4::sign(&cred, "PUT", "/", "", &headers, b"hello", &d, "us-east-1", "s3", "example.com");
    assert_ne!(a.authorization, f.authorization, "different method must give a different signature");
}

#[test]
fn presign_produces_the_x_amz_query_parameters() {
    let cred = example_credentials();
    let d = example_date();
    let params = sigv4::presign(
        &cred,
        "GET",
        "/my-bucket/my-key",
        &[],
        &d,
        "us-east-1",
        "s3",
        "s3.amazonaws.com",
        3600,
    );
    let keys: Vec<&str> = params.iter().map(|p| p.key.as_str()).collect();
    for expected in [
        "X-Amz-Algorithm",
        "X-Amz-Credential",
        "X-Amz-Date",
        "X-Amz-Expires",
        "X-Amz-SignedHeaders",
        "X-Amz-Signature",
    ] {
        assert!(keys.contains(&expected), "missing {expected}; got {keys:?}");
    }
    let algo = params.iter().find(|p| p.key == "X-Amz-Algorithm").unwrap();
    assert_eq!(algo.value, "AWS4-HMAC-SHA256");
    let cred_param = params.iter().find(|p| p.key == "X-Amz-Credential").unwrap();
    assert!(cred_param.value.starts_with("AKIDEXAMPLE/20150830/us-east-1/s3/aws4_request"));
    let date_param = params.iter().find(|p| p.key == "X-Amz-Date").unwrap();
    assert_eq!(date_param.value, "20150830T123600Z");
    let expires = params.iter().find(|p| p.key == "X-Amz-Expires").unwrap();
    assert_eq!(expires.value, "3600");
    let signed_headers = params.iter().find(|p| p.key == "X-Amz-SignedHeaders").unwrap();
    assert_eq!(signed_headers.value, "host");
    let sig = params.iter().find(|p| p.key == "X-Amz-Signature").unwrap();
    assert_eq!(sig.value.len(), 64);
    assert!(sig.value.chars().all(|c| c.is_ascii_hexdigit()));
}

#[test]
fn presign_signs_the_callers_parameters_and_does_not_return_them() {
    let presign = |query: &[(String, String)]| {
        sigv4::presign(&example_credentials(), "GET", "/b/k", query, &example_date(), "us-east-1", "s3", "s3.amazonaws.com", 3600)
    };
    let query = [("X-Amz-Meta".to_string(), "one".to_string()), ("other".to_string(), "2".to_string())];
    let (with, mut without) = (presign(&query), presign(&[]));
    assert_ne!(with.last(), without.last(), "the signature has to cover the caller's parameters");
    // Nothing but the signature differs.
    assert_eq!(with.len(), 6);
    *without.last_mut().unwrap() = with.last().unwrap().clone();
    assert_eq!(with, without);
}

#[test]
fn presign_is_deterministic() {
    let cred = example_credentials();
    let d = example_date();
    let a = sigv4::presign(&cred, "GET", "/bucket/key", &[], &d, "us-east-1", "s3", "s3.amazonaws.com", 3600);
    let b = sigv4::presign(&cred, "GET", "/bucket/key", &[], &d, "us-east-1", "s3", "s3.amazonaws.com", 3600);
    assert_eq!(a, b);
}

// ---- Percent-encoding ----

#[test]
fn unreserved_characters_are_not_encoded() {
    assert_eq!(encode_segment("ABCxyz019-_.~"), "ABCxyz019-_.~");
}

#[test]
fn reserved_characters_are_percent_encoded_uppercase() {
    assert_eq!(encode_segment("a b"), "a%20b");
    assert_eq!(encode_segment("a+b"), "a%2Bb");
    assert_eq!(encode_segment("a/b"), "a%2Fb");
    assert_eq!(encode_segment("a?b"), "a%3Fb");
    assert_eq!(encode_segment("a=b"), "a%3Db");
    assert_eq!(encode_segment("a&b"), "a%26b");
    assert_eq!(encode_segment("a%b"), "a%25b");
    assert_eq!(encode_segment("é"), "%C3%A9");
    assert_eq!(encode_segment("\t"), "%09");
    assert_eq!(encode_segment("\n"), "%0A");
    assert_eq!(encode_segment("\r"), "%0D");
}

#[test]
fn path_segments_are_encoded_separately_slash_kept() {
    assert_eq!(encode_path(""), "/");
    assert_eq!(encode_path("a"), "/a");
    assert_eq!(encode_path("a/b"), "/a/b");
    assert_eq!(encode_path("a/b c"), "/a/b%20c");
    assert_eq!(encode_path("a b/c"), "/a%20b/c");
    assert_eq!(encode_path("a//b"), "/a//b");
}

#[test]
fn query_is_sorted_by_encoded_key_then_value() {
    let params = [
        Param { key: "b".into(), value: "2".into() },
        Param { key: "a".into(), value: "1".into() },
        Param { key: "a".into(), value: "0".into() },
    ];
    assert_eq!(encode_query(&params), "a=0&a=1&b=2");
}

// ---- Key validation ----

#[test]
fn keys_that_could_change_the_request_are_refused() {
    let store = Store::plain_http(test_config("localhost:9000".to_string()));
    let d = example_date();
    for key in ["", "a\rb", "a\nb", "a\0b", "a\tb", "a\u{7f}b", ".", "..", "../x", "a/./b", "a/.."] {
        let result = store.get(key, &d);
        assert!(matches!(result, Err(Error::BadKey(_))), "key {key:?} was not refused: {result:?}");
    }
}

#[test]
fn keys_with_non_ascii_are_percent_encoded_not_refused() {
    let store = Store::plain_http(test_config("localhost:9000".to_string()));
    let d = example_date();
    // Non-ASCII bytes are allowed: they are percent-encoded as UTF-8.
    // The request will fail to connect (no server), but not with BadKey.
    let result = store.get("café", &d);
    assert!(
        !matches!(result, Err(Error::BadKey(_))),
        "non-ASCII key was refused: {result:?}"
    );
}

#[test]
fn keys_over_the_size_limit_are_refused() {
    let store = Store::plain_http(test_config("localhost:9000".to_string()));
    let d = example_date();
    let long_key = "a".repeat(MAX_KEY + 1);
    let result = store.get(&long_key, &d);
    assert!(matches!(result, Err(Error::TooLarge(_))), "long key was not refused: {result:?}");
}

#[test]
fn bodies_over_the_size_limit_are_refused() {
    let store = Store::plain_http(test_config("localhost:9000".to_string()));
    let d = example_date();
    let big_body = vec![0u8; MAX_BODY + 1];
    let result = store.put("key", &big_body, &d);
    assert!(matches!(result, Err(Error::TooLarge(_))), "big body was not refused: {result:?}");
}

#[test]
fn valid_keys_are_accepted() {
    let store = Store::plain_http(test_config("localhost:9000".to_string()));
    let d = example_date();
    // These keys are valid; they will fail to connect (no server), but not
    // with BadKey.
    for key in ["a", "a/b", "a-b_c.d~e", "a/b/c", "café", "a b", "a/..b", "..."] {
        let result = store.get(key, &d);
        assert!(
            !matches!(result, Err(Error::BadKey(_))),
            "valid key {key:?} was refused: {result:?}"
        );
    }
}

// ---- Presigned URL ----

#[test]
fn presign_get_builds_a_url_with_query_parameters() {
    let store = Store::plain_http(test_config("s3.amazonaws.com".to_string()));
    let d = example_date();
    let url = store.presign_get("my-key", &d, 3600).unwrap();
    assert!(url.starts_with("http://s3.amazonaws.com/my-bucket/my-key?"), "{url}");
    assert!(url.contains("X-Amz-Algorithm=AWS4-HMAC-SHA256"), "{url}");
    assert!(url.contains("X-Amz-Signature="), "{url}");
    assert!(url.contains("X-Amz-Expires=3600"), "{url}");
}

#[test]
fn presign_get_refuses_invalid_expiry() {
    let store = Store::plain_http(test_config("s3.amazonaws.com".to_string()));
    let d = example_date();
    for expires in [0, 604801] {
        let result = store.presign_get("key", &d, expires);
        assert!(matches!(result, Err(Error::BadDate(_))), "expires {expires} was not refused");
    }
}

// ---- Object operations over a fake server ----

#[test]
fn get_reads_the_body_from_the_fake_server() {
    let script = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello".to_vec();
    let (address, thread) = fake_server(script);
    let store = Store::plain_http(test_config(format!("127.0.0.1:{}", address.port())));
    let d = example_date();
    let body = store.get("my-key", &d).unwrap();
    assert_eq!(body, b"hello");
    let request = thread.join().unwrap();
    let request_text = String::from_utf8_lossy(&request);
    // The request line: path-style addressing.
    assert!(request_text.starts_with("GET /my-bucket/my-key HTTP/1.1\r\n"), "{request_text}");
    // The signing headers are present.
    assert!(request_text.contains("x-amz-date: 20150830T123600Z\r\n"), "{request_text}");
    assert!(request_text.contains("Authorization: AWS4-HMAC-SHA256"), "{request_text}");
    assert!(request_text.contains("x-amz-content-sha256: e3b0c442"), "{request_text}");
}

#[test]
fn put_sends_the_body_and_gets_a_success() {
    let script = b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n".to_vec();
    let (address, thread) = fake_server(script);
    let store = Store::plain_http(test_config(format!("127.0.0.1:{}", address.port())));
    let d = example_date();
    store.put("my-key", b"some data", &d).unwrap();
    let request = thread.join().unwrap();
    let request_text = String::from_utf8_lossy(&request);
    assert!(request_text.starts_with("PUT /my-bucket/my-key HTTP/1.1\r\n"), "{request_text}");
    assert!(request_text.contains("Content-Length: 9\r\n"), "{request_text}");
    assert!(request_text.ends_with("some data"), "{request_text}");
}

#[test]
fn headers_of_an_object_are_sent_and_signed() {
    let (address, thread) = fake_server(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n".to_vec());
    let store = Store::plain_http(test_config(format!("127.0.0.1:{}", address.port())));
    let headers = [Header::new("Content-Type", "text/css"), Header { name: "X-Amz-Meta-Note".to_string(), value: " a b ".to_string() }];
    store.put_with("my-key", b"some data", &headers, &example_date()).unwrap();
    let request = String::from_utf8(thread.join().unwrap()).unwrap();
    assert!(request.contains("\r\ncontent-type: text/css\r\n"), "{request}");
    assert!(request.contains("\r\nx-amz-meta-note: a b\r\n"), "{request}");
    let names = "SignedHeaders=content-type;host;x-amz-content-sha256;x-amz-date;x-amz-meta-note,";
    assert!(request.contains(names), "{request}");
    let signed = sigv4::sign(
        &example_credentials(),
        "PUT",
        "/my-bucket/my-key",
        "",
        &[Header::new("content-type", "text/css"), Header::new("x-amz-meta-note", "a b")],
        b"some data",
        &example_date(),
        "us-east-1",
        "s3",
        &address.to_string(),
    );
    assert!(request.contains(&signed.authorization), "{request}");
}

#[test]
fn headers_that_could_change_the_request_are_refused() {
    // Nothing listens there: a header that is let through ends in another error.
    let store = Store::plain_http(test_config("127.0.0.1:1".to_string()));
    let refused = |headers: &[Header]| match store.put_with("my-key", b"", headers, &example_date()) {
        Err(Error::BadHeader(why)) => why,
        other => panic!("{headers:?}: {other:?}"),
    };
    for name in ["Authorization", "x-amz-date", "X-Amz-Content-SHA256", "Host", "content-length", "two words", ""] {
        assert_eq!(refused(&[Header { name: name.to_string(), value: "v".to_string() }]), "a name that is not one to set", "{name}");
    }
    assert_eq!(refused(&[Header::new("a", "1"), Header { name: "A".to_string(), value: "2".to_string() }]), "a name that is there twice");
    for value in ["a\r\nb: c", "a\tb", "caf\u{e9}", "a  b", "\u{7f}"] {
        assert_eq!(refused(&[Header::new("a", value)]), "a value that is not plain ASCII with single spaces", "{value:?}");
    }
}

#[test]
fn head_returns_the_headers() {
    let script = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nETag: \"abc123\"\r\n\r\n".to_vec();
    let (address, thread) = fake_server(script);
    let store = Store::plain_http(test_config(format!("127.0.0.1:{}", address.port())));
    let d = example_date();
    let headers = store.head("my-key", &d).unwrap();
    let _ = thread.join();
    let etag = headers.iter().find(|(n, _)| n.eq_ignore_ascii_case("etag"));
    assert!(etag.is_some(), "ETag header missing: {headers:?}");
    assert_eq!(etag.unwrap().1, "\"abc123\"");
}

#[test]
fn delete_sends_a_delete_request() {
    let script = b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n".to_vec();
    let (address, thread) = fake_server(script);
    let store = Store::plain_http(test_config(format!("127.0.0.1:{}", address.port())));
    let d = example_date();
    store.delete("my-key", &d).unwrap();
    let request = thread.join().unwrap();
    let request_text = String::from_utf8_lossy(&request);
    assert!(request_text.starts_with("DELETE /my-bucket/my-key HTTP/1.1\r\n"), "{request_text}");
}

#[test]
fn server_error_reads_the_xml_code_element() {
    let script = b"HTTP/1.1 404 Not Found\r\nContent-Length: 128\r\n\r\n<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Error><Code>NoSuchKey</Code><Message>The specified key does not exist.</Message></Error>".to_vec();
    let (address, _thread) = fake_server(script);
    let store = Store::plain_http(test_config(format!("127.0.0.1:{}", address.port())));
    let d = example_date();
    let result = store.get("no-such-key", &d);
    match result {
        Err(Error::Server(e)) => {
            assert_eq!(e.status, 404);
            assert_eq!(e.code, "NoSuchKey");
            assert_eq!(e.message, "The specified key does not exist.");
        }
        other => panic!("expected Server error, got {other:?}"),
    }
}

#[test]
fn server_error_without_xml_code_still_reports_the_status() {
    let script = b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\n\r\n".to_vec();
    let (address, _thread) = fake_server(script);
    let store = Store::plain_http(test_config(format!("127.0.0.1:{}", address.port())));
    let d = example_date();
    let result = store.get("key", &d);
    match result {
        Err(Error::Server(e)) => {
            assert_eq!(e.status, 500);
            assert_eq!(e.code, "");
        }
        other => panic!("expected Server error, got {other:?}"),
    }
}

#[test]
fn access_denied_reads_the_xml_code() {
    let script = b"HTTP/1.1 403 Forbidden\r\nContent-Length: 111\r\n\r\n<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Error><Code>AccessDenied</Code><Message>Access Denied</Message></Error>".to_vec();
    let (address, _thread) = fake_server(script);
    let store = Store::plain_http(test_config(format!("127.0.0.1:{}", address.port())));
    let d = example_date();
    let result = store.delete("secret-key", &d);
    match result {
        Err(Error::Server(e)) => {
            assert_eq!(e.status, 403);
            assert_eq!(e.code, "AccessDenied");
        }
        other => panic!("expected Server error, got {other:?}"),
    }
}

#[test]
fn connection_failure_is_a_client_error() {
    // Nobody listens at port 1, and the system hands it to no other test. (A URL cannot have port 0.)
    let store = Store::plain_http(test_config("127.0.0.1:1".to_string()));
    let d = example_date();
    let result = store.get("key", &d);
    assert!(matches!(result, Err(Error::Client("could not connect"))), "expected a refused connection, got {result:?}");
}

#[test]
fn error_display_never_contains_the_secret() {
    let err = Error::Server(ServerError {
        status: 403,
        code: "AccessDenied".to_string(),
        message: "Access Denied".to_string(),
    });
    let display = format!("{err}");
    assert!(!display.contains("wJalrXUtnFEMI"), "secret leaked in error: {display}");
    let debug = format!("{err:?}");
    assert!(!debug.contains("wJalrXUtnFEMI"), "secret leaked in Debug: {debug}");
}

#[test]
fn signed_debug_never_contains_the_secret() {
    let cred = example_credentials();
    let d = example_date();
    let signed = sigv4::sign(
        &cred,
        "GET",
        "/",
        "",
        &[],
        b"",
        &d,
        "us-east-1",
        "s3",
        "example.com",
    );
    let debug = format!("{signed:?}");
    assert!(!debug.contains("wJalrXUtnFEMI"), "secret leaked in Debug: {debug}");
}

// ---- The examples of the Amazon S3 documentation ----

fn documentation_date() -> Date {
    Date { year: 2013, month: 5, day: 24, hour: 0, minute: 0, second: 0 }
}

#[test]
fn a_signed_get_matches_the_documented_signature() {
    let signed = sigv4::sign(
        &example_credentials(),
        "GET",
        "/test.txt",
        "",
        &[Header::new("range", "bytes=0-9")],
        b"",
        &documentation_date(),
        "us-east-1",
        "s3",
        "examplebucket.s3.amazonaws.com",
    );
    assert_eq!(
        signed.authorization,
        format!(
            "AWS4-HMAC-SHA256 Credential={}/20130524/us-east-1/s3/aws4_request, \
             SignedHeaders=host;range;x-amz-content-sha256;x-amz-date, \
             Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41",
            example_credentials().access_key
        )
    );
}

#[test]
fn a_presigned_get_of_the_documented_request_is_signed_right() {
    let params = sigv4::presign(
        &example_credentials(),
        "GET",
        "/test.txt",
        &[],
        &documentation_date(),
        "us-east-1",
        "s3",
        "examplebucket.s3.amazonaws.com",
        86400,
    );
    let signature = params.iter().find(|p| p.key == "X-Amz-Signature").unwrap();
    assert_eq!(signature.value, "6e848bd1eb6999ce153840e19741f7bc2fec9621c2ddebde65c394d3f09db377");
}

#[test]
fn a_date_that_does_not_exist_is_refused_before_anything_is_sent() {
    // Nothing listens here: a request that was tried would fail otherwise.
    let store = Store::plain_http(test_config("127.0.0.1:1".to_string()));
    let good = example_date();
    for date in [
        Date { year: 10_000, ..good },
        Date { year: -1, ..good },
        Date { month: 0, ..good },
        Date { month: 13, ..good },
        Date { day: 0, ..good },
        Date { month: 4, day: 31, ..good },
        Date { month: 2, day: 29, ..good },
        Date { year: 1900, month: 2, day: 29, ..good },
        Date { hour: 24, ..good },
        Date { minute: 60, ..good },
        Date { second: 60, ..good },
    ] {
        assert!(matches!(store.get("key", &date), Err(Error::BadDate(_))), "{date:?}");
        assert!(matches!(store.presign_get("key", &date, 60), Err(Error::BadDate(_))), "{date:?}");
    }
    for date in [Date { year: 2016, month: 2, day: 29, ..good }, Date { year: 2000, month: 2, day: 29, ..good }] {
        assert!(date.is_valid(), "{date:?}");
    }
}

#[test]
fn the_signature_matches_the_request_as_it_is_sent() {
    for key in ["a key", "100%/a+b"] {
        let script = b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n".to_vec();
        let (address, thread) = fake_server(script);
        let store = Store::plain_http(test_config(format!("127.0.0.1:{}", address.port())));
        let date = example_date();
        store.put(key, b"some data", &date).unwrap();
        let sent = String::from_utf8(thread.join().unwrap()).unwrap();
        // Everything below is read from the bytes the server received.
        let (head, body) = sent.split_once("\r\n\r\n").unwrap();
        let mut lines = head.split("\r\n");
        let mut request_line = lines.next().unwrap().split(' ');
        let (method, path) = (request_line.next().unwrap(), request_line.next().unwrap());
        let fields: Vec<(String, &str)> = lines
            .map(|line| line.split_once(':').unwrap())
            .map(|(name, value)| (name.to_ascii_lowercase(), value.trim()))
            .collect();
        let field = |name: &str| fields.iter().find(|(n, _)| n == name).unwrap().1;
        let payload_hash: String = crypto::sha256(body.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(field("x-amz-content-sha256"), payload_hash);
        let headers: Vec<Header> = ["host", "x-amz-date", "x-amz-content-sha256"]
            .iter()
            .map(|name| Header::new(name, field(name)))
            .collect();
        let (canonical, _) = sigv4::canonical_request_for_test(method, path, "", &headers, &payload_hash);
        let scope = format!("{}/us-east-1/s3/aws4_request", date.date_stamp());
        let to_sign = sigv4::string_to_sign_for_test(&date, &scope, &canonical);
        let secret = example_credentials();
        let signing = sigv4::signing_key_for_test(secret.secret(), &date.date_stamp(), "us-east-1", "s3");
        let signature: String =
            crypto::hmac_sha256(&signing, to_sign.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
        assert!(field("authorization").ends_with(&format!("Signature={signature}")), "{key}: {sent}");
    }
}
