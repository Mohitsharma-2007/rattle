//! AWS Signature Version 4 (SigV4): header signing and presigned URLs.
//!
//! Owns: the pure signing algorithm. `sign` adds the `Authorization` header
//! (and the `x-amz-date` and `x-amz-content-sha256` headers) to a request;
//! `presign` returns the extra query parameters for a presigned URL. The
//! date and time are given by the caller, never read from the clock.
//!
//! The algorithm follows the AWS documentation "Signature Version 4
//! Signing Process":
//!
//! 1. Canonical request: `METHOD\\nURI\\nQUERY\\nHEADERS\\nSIGNED\\nPAYLOAD_HASH`
//! 2. String to sign: `AWS4-HMAC-SHA256\\nDATE\\nSCOPE\\nHEX(SHA256(canonical))`
//! 3. Signing key: `HMAC(HMAC(HMAC(HMAC("AWS4"+secret, date), region), service), "aws4_request")`
//! 4. Signature: `HEX(HMAC(signing_key, string_to_sign))`
//!
//! Everything here is pure: no I/O, no clock, no randomness. The tests are
//! in `tests.rs` at the crate root, against the worked examples of
//! the AWS documentation where the values are ones we are sure of (marked in
//! comments), and against self-computed values otherwise.
//!
//! The secret key is never printed: the `Debug` of `Credentials` hides it.

use crate::encode::{encode_query, Param};
use crypto::{hmac_sha256, sha256};

/// The algorithm identifier used in SigV4.
pub const ALGORITHM: &str = "AWS4-HMAC-SHA256";

/// The literal at the end of every credential scope.
pub const TERMINATOR: &str = "aws4_request";

/// The payload hash used for presigned URLs, where the payload is not
/// included in the signature.
pub const UNSIGNED_PAYLOAD: &str = "UNSIGNED-PAYLOAD";

/// The length of a SHA-256 digest in bytes.
pub const DIGEST_LEN: usize = 32;

/// Access key ID and secret access key. The secret is kept out of `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct Credentials {
    pub access_key: String,
    secret_key: String,
}

impl Credentials {
    pub fn new(access_key: &str, secret_key: &str) -> Credentials {
        Credentials { access_key: access_key.to_string(), secret_key: secret_key.to_string() }
    }

    /// The secret key, for signing. Not exposed through `Debug`.
    pub(crate) fn secret(&self) -> &str {
        &self.secret_key
    }
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The secret key is never printed.
        f.debug_struct("Credentials")
            .field("access_key", &self.access_key)
            .field("secret_key", &"[redacted]")
            .finish()
    }
}

/// A date and time, as the caller gives it. Both formats SigV4 needs are
/// derived from these fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Date {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl Date {
    /// `YYYYMMDDTHHMMSSZ`, the `x-amz-date` format.
    pub fn amz_date(&self) -> String {
        format!("{:04}{:02}{:02}T{:02}{:02}{:02}Z", self.year, self.month, self.day, self.hour, self.minute, self.second)
    }

    /// Whether this is a date and a time that exist: a year of four digits at
    /// most, a day the month has, and no leap second.
    pub fn is_valid(&self) -> bool {
        let leap = self.year % 4 == 0 && (self.year % 100 != 0 || self.year % 400 == 0);
        let days = match self.month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            _ => return false,
        };
        (0..=9999).contains(&self.year)
            && (1..=days).contains(&self.day)
            && self.hour < 24
            && self.minute < 60
            && self.second < 60
    }

    /// `YYYYMMDD`, the date stamp of the credential scope.
    pub fn date_stamp(&self) -> String {
        format!("{:04}{:02}{:02}", self.year, self.month, self.day)
    }
}

/// The result of signing: the headers to add and the signature.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signed {
    /// `x-amz-date`
    pub amz_date: String,
    /// `x-amz-content-sha256` (the hex payload hash)
    pub content_sha256: String,
    /// `Authorization`
    pub authorization: String,
}

/// A hex-encoded SHA-256 digest.
fn hex_digest(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Derives the signing key from the secret, date, region and service.
fn signing_key(secret: &str, date_stamp: &str, region: &str, service: &str) -> [u8; DIGEST_LEN] {
    let k_date = hmac_sha256(format!("AWS4{secret}").as_bytes(), date_stamp.as_bytes());
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, service.as_bytes());
    hmac_sha256(&k_service, TERMINATOR.as_bytes())
}

/// A header to sign: the lowercase name and the value, trimmed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub name: String,
    pub value: String,
}

impl Header {
    pub fn new(name: &str, value: &str) -> Header {
        Header { name: name.to_ascii_lowercase(), value: value.trim().to_string() }
    }
}

/// Builds the canonical request and returns it with the signed headers list.
///
/// `method` is the HTTP method (uppercase).
/// `uri` is the already-encoded path (from `encode_path`).
/// `query` is the already-encoded and sorted query string (from `encode_query`).
/// `headers` are the headers to sign (names lowercased, values trimmed).
/// `payload_hash` is the hex SHA-256 of the body, or `UNSIGNED_PAYLOAD`.
fn canonical_request(
    method: &str,
    uri: &str,
    query: &str,
    headers: &[Header],
    payload_hash: &str,
) -> (String, String) {
    let mut sorted: Vec<&Header> = headers.iter().collect();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    let mut canonical_headers = String::new();
    let mut signed_headers = String::new();
    for (i, h) in sorted.iter().enumerate() {
        if i > 0 {
            signed_headers.push(';');
        }
        signed_headers.push_str(&h.name);
        canonical_headers.push_str(&h.name);
        canonical_headers.push(':');
        canonical_headers.push_str(&h.value);
        canonical_headers.push('\n');
    }
    let request = format!(
        "{method}\n{uri}\n{query}\n{canonical_headers}\n{signed_headers}\n{payload_hash}"
    );
    (request, signed_headers)
}

/// Builds the string to sign from the canonical request.
fn string_to_sign(date: &Date, scope: &str, canonical: &str) -> String {
    let hashed = hex_digest(&sha256(canonical.as_bytes()));
    format!("{ALGORITHM}\n{}\n{scope}\n{hashed}", date.amz_date())
}

#[cfg(test)]
pub fn canonical_request_for_test(
    method: &str,
    uri: &str,
    query: &str,
    headers: &[Header],
    payload_hash: &str,
) -> (String, String) {
    canonical_request(method, uri, query, headers, payload_hash)
}

#[cfg(test)]
pub fn string_to_sign_for_test(date: &Date, scope: &str, canonical: &str) -> String {
    string_to_sign(date, scope, canonical)
}

#[cfg(test)]
pub fn signing_key_for_test(secret: &str, date_stamp: &str, region: &str, service: &str) -> [u8; DIGEST_LEN] {
    signing_key(secret, date_stamp, region, service)
}

/// Signs a request with header signing.
///
/// `method` is the HTTP method (e.g. `"GET"`, `"PUT"`).
/// `uri` is the encoded path (from `encode_path`).
/// `query` is the encoded and sorted query string (from `encode_query`), or empty.
/// `headers` are the extra headers to sign (e.g. `content-type`). The
/// `host`, `x-amz-date` and `x-amz-content-sha256` headers are added
/// automatically.
/// `payload` is the request body; its SHA-256 is signed.
/// `date` is the signing date and time, given by the caller.
/// `region` and `service` name the AWS region and service (e.g. `"us-east-1"`, `"s3"`).
/// `host` is the value of the `Host` header.
pub fn sign(
    credentials: &Credentials,
    method: &str,
    uri: &str,
    query: &str,
    headers: &[Header],
    payload: &[u8],
    date: &Date,
    region: &str,
    service: &str,
    host: &str,
) -> Signed {
    let payload_hash = hex_digest(&sha256(payload));
    let amz_date = date.amz_date();

    let mut all_headers: Vec<Header> = headers.to_vec();
    all_headers.push(Header::new("host", host));
    all_headers.push(Header::new("x-amz-date", &amz_date));
    all_headers.push(Header::new("x-amz-content-sha256", &payload_hash));

    let (canonical, signed_headers) = canonical_request(method, uri, query, &all_headers, &payload_hash);
    let scope = format!("{}/{region}/{service}/{TERMINATOR}", date.date_stamp());
    let to_sign = string_to_sign(date, &scope, &canonical);
    let key = signing_key(credentials.secret(), &date.date_stamp(), region, service);
    let signature = hex_digest(&hmac_sha256(&key, to_sign.as_bytes()));

    let authorization = format!(
        "{ALGORITHM} Credential={}/{scope}, SignedHeaders={signed_headers}, Signature={signature}",
        credentials.access_key
    );

    Signed { amz_date, content_sha256: payload_hash, authorization }
}

/// Signs a request for a presigned URL.
///
/// Returns the query parameters to add to the URL. The caller appends them
/// to the existing query string. `expires` is the number of seconds the URL
/// is valid for (1 to 604800, the maximum of 7 days).
///
/// The payload hash is `UNSIGNED-PAYLOAD`: the body is not signed, so this
/// is for GET and HEAD requests where there is no body to protect.
#[allow(clippy::too_many_arguments)]
pub fn presign(
    credentials: &Credentials,
    method: &str,
    uri: &str,
    query: &[(String, String)],
    date: &Date,
    region: &str,
    service: &str,
    host: &str,
    expires: u32,
) -> Vec<Param> {
    let amz_date = date.amz_date();
    let date_stamp = date.date_stamp();
    let scope = format!("{date_stamp}/{region}/{service}/{TERMINATOR}");
    let credential = format!("{}/{scope}", credentials.access_key);

    // The headers that are signed: host only, since presigned URLs carry
    // everything else in the query string.
    let host_header = Header::new("host", host);

    let mut result = vec![
        Param { key: "X-Amz-Algorithm".into(), value: ALGORITHM.into() },
        Param { key: "X-Amz-Credential".into(), value: credential },
        Param { key: "X-Amz-Date".into(), value: amz_date },
        Param { key: "X-Amz-Expires".into(), value: expires.to_string() },
        Param { key: "X-Amz-SignedHeaders".into(), value: "host".into() },
    ];

    // The caller's own parameters are signed too, but not returned: they are in the URL already.
    let mut all_params: Vec<Param> = query
        .iter()
        .map(|(k, v)| Param { key: k.clone(), value: v.clone() })
        .collect();
    all_params.extend(result.iter().cloned());

    let query_string = encode_query(&all_params);
    let (canonical, _signed) = canonical_request(method, uri, &query_string, &[host_header], UNSIGNED_PAYLOAD);
    let to_sign = string_to_sign(date, &scope, &canonical);
    let key = signing_key(credentials.secret(), &date_stamp, region, service);
    let signature = hex_digest(&hmac_sha256(&key, to_sign.as_bytes()));

    result.push(Param { key: "X-Amz-Signature".into(), value: signature });
    result
}
