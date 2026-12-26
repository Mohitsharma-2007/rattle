//! GET, PUT, HEAD and DELETE of an object over `stack/client`, with SigV4
//! signing.
//!
//! Owns: `Store`, which holds the endpoint, region, credentials and bucket,
//! and the four object operations. Each operation validates the key, builds
//! the path-style URL, signs the request, sends it through `client::send`,
//! and reads errors from the status and the XML `Code` element.
//!
//! Path-style addressing is used: the URL is
//! `https://endpoint/bucket/encoded-key`, not `bucket.endpoint/key`.
//!
//! The properties it keeps, tested in `tests.rs`: `Store::new` speaks https
//! only, to a server whose certificate chains to the roots it was given, and
//! sends nothing to another one; plain http is spoken only by a store made
//! with `Store::plain_http`; an empty key, a control
//! character or a `.` or `..` segment is refused before anything is sent;
//! keys are percent-encoded as SigV4 requires; errors carry the status and the XML
//! `Code`; bodies and keys have size limits; secrets never appear in
//! `Debug` output or in any error.

use crate::encode::{encode_path, encode_query, encode_segment};
use crate::error::{Error, ServerError};
use crate::sigv4::{self, Credentials, Date, Header};
use client::request::Request;
use client::url::Url;
use client::{Options, Response, Roots};
use std::sync::Arc;

/// The largest object key we accept, in bytes. S3 keys are up to 1024
/// bytes; we refuse longer ones before building a URL.
pub const MAX_KEY: usize = 1024;

/// The largest request body we will send, in bytes (default 10 MiB, the
/// same as `client::Options::default().max_body`).
pub const MAX_BODY: usize = 10 * 1024 * 1024;

/// The largest error body we will read and parse for the XML `Code`, in
/// bytes.
pub const MAX_ERROR_BODY: usize = 64 * 1024;

/// Where and how to reach the object store.
#[derive(Clone)]
pub struct Config {
    /// The endpoint: a host and an optional port, e.g.
    /// `"s3.us-east-1.amazonaws.com"` or `"localhost:9000"`. No scheme and
    /// no path: `Store::new` and `Store::plain_http` say which scheme is used.
    pub endpoint: String,
    /// The region that the service signs for, e.g. `"us-east-1"`.
    pub region: String,
    /// The bucket name.
    pub bucket: String,
    /// Access key ID and secret access key.
    pub credentials: Credentials,
    /// The service name for signing, `"s3"` for S3-compatible stores.
    pub service: String,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The credentials (and thus the secret) are never printed.
        f.debug_struct("Config")
            .field("endpoint", &self.endpoint)
            .field("region", &self.region)
            .field("bucket", &self.bucket)
            .field("credentials", &"[redacted]")
            .field("service", &self.service)
            .finish()
    }
}

/// A client for one bucket on one endpoint.
pub struct Store {
    config: Config,
    /// `tls` holds the roots of a store that speaks https, and is `None` for plain http.
    options: Options,
}

impl Store {
    /// A store that speaks https: the certificate of the server has to be for
    /// the endpoint's host and chain to one of `roots`, or nothing is sent.
    /// The options are the default ones (30 s timeout, 16 KiB head, 100
    /// headers, 10 MiB body); `with_options` changes them.
    pub fn new(config: Config, roots: Arc<Roots>) -> Store {
        Store { config, options: Options { tls: Some(roots), ..Options::default() } }
    }

    /// A store that speaks plain http: anyone on the way can read and change
    /// the objects. For a server on this machine or a private network only.
    pub fn plain_http(config: Config) -> Store {
        Store { config, options: Options::default() }
    }

    /// The same store with these limits. `options.tls` is ignored: the scheme
    /// and the roots stay as the store was made.
    pub fn with_options(self, options: Options) -> Store {
        Store { config: self.config, options: Options { tls: self.options.tls, ..options } }
    }

    /// The full path for an object: `/bucket/encoded-key`.
    ///
    /// An empty key is refused: `/bucket/` names the bucket, so a delete
    /// would delete the bucket. So are a `.` or `..` segment, which a server
    /// or proxy may resolve into another object or bucket, and control
    /// characters. Everything else, a space included, is percent-encoded.
    fn object_path(&self, key: &str) -> Result<String, Error> {
        let bucket = &self.config.bucket;
        if bucket.is_empty() || bucket.contains('/') || bucket == "." || bucket == ".." {
            return Err(Error::BadKey("the bucket name is empty, a dot segment or holds a slash"));
        }
        if key.is_empty() {
            return Err(Error::BadKey("is empty"));
        }
        if key.len() > MAX_KEY {
            return Err(Error::TooLarge("the object key"));
        }
        if key.bytes().any(|b| b.is_ascii_control()) || bucket.bytes().any(|b| b.is_ascii_control()) {
            return Err(Error::BadKey("contains a control character"));
        }
        if key.split('/').any(|segment| segment == "." || segment == "..") {
            return Err(Error::BadKey("has a `.` or `..` segment"));
        }
        Ok(format!("/{}{}", encode_segment(bucket), encode_path(key)))
    }

    /// Parses the URL and returns it with the authority (the `Host` header
    /// value) for signing.
    fn parse_url(&self, path: &str) -> Result<(String, String), Error> {
        let endpoint = &self.config.endpoint;
        if endpoint.contains(['/', '?', '#']) {
            return Err(Error::BadEndpoint("holds a scheme, a path or a query; give the host and an optional port"));
        }
        let scheme = if self.options.tls.is_some() { "https" } else { "http" };
        let url_text = format!("{scheme}://{endpoint}{path}");
        let url = Url::parse(&url_text).map_err(|_| Error::BadEndpoint("is not a host and an optional port"))?;
        Ok((url_text, url.authority()))
    }

    /// Signs and sends a request, returning the response or a server error.
    fn send_signed(
        &self,
        method: &str,
        path: &str,
        headers: &[Header],
        body: &[u8],
        date: &Date,
    ) -> Result<Response, Error> {
        check_date(date)?;
        let (url_text, authority) = self.parse_url(path)?;
        let signed = sigv4::sign(
            &self.config.credentials,
            method,
            path,
            "",
            headers,
            body,
            date,
            &self.config.region,
            &self.config.service,
            &authority,
        );
        let mut request = Request::new(method, &url_text)
            .map_err(|_| Error::BadHeader("the URL could not be built"))?
            .header("x-amz-date", &signed.amz_date)
            .map_err(|_| Error::BadHeader("x-amz-date"))?
            .header("x-amz-content-sha256", &signed.content_sha256)
            .map_err(|_| Error::BadHeader("x-amz-content-sha256"))?
            .header("Authorization", &signed.authorization)
            .map_err(|_| Error::BadHeader("Authorization"))?
            .body(body);
        for header in headers {
            request = request.header(&header.name, &header.value).map_err(|_| Error::BadHeader("a name that is not one to set"))?;
        }
        let response = client::send(&request, &self.options).map_err(|e| match e {
            client::Error::BadUrl(_) => Error::Client("the URL is not valid"),
            client::Error::BadRequest(_) => Error::Client("the request is not valid"),
            client::Error::Connect(_) => Error::Client("could not connect"),
            client::Error::Timeout => Error::Client("timed out"),
            client::Error::Io(_) => Error::Client("the connection failed"),
            client::Error::Malformed(_) => Error::Client("the answer is malformed"),
            client::Error::TooLarge(_) => Error::Client("the answer is too large"),
            client::Error::Tls(why) => Error::Tls(why),
        })?;
        if (200..300).contains(&response.status) {
            Ok(response)
        } else {
            Err(parse_server_error(&response))
        }
    }

    /// GET an object. Returns the body.
    pub fn get(&self, key: &str, date: &Date) -> Result<Vec<u8>, Error> {
        let path = self.object_path(key)?;
        let response = self.send_signed("GET", &path, &[], b"", date)?;
        Ok(response.body)
    }

    /// PUT an object. `body` is the object content.
    pub fn put(&self, key: &str, body: &[u8], date: &Date) -> Result<(), Error> {
        self.put_with(key, body, &[], date)
    }

    /// PUT an object with `headers` that the store keeps and sends with the
    /// object, such as `Content-Type`, `Cache-Control` or `x-amz-meta-note`.
    /// Each is signed. One that this client writes itself, one named twice,
    /// and a value that a server could read as another one (a control byte, a
    /// byte outside ASCII, two spaces in a row) are refused before anything is
    /// sent.
    pub fn put_with(&self, key: &str, body: &[u8], headers: &[Header], date: &Date) -> Result<(), Error> {
        let headers = checked_headers(headers)?;
        if body.len() > MAX_BODY {
            return Err(Error::TooLarge("the object body"));
        }
        let path = self.object_path(key)?;
        self.send_signed("PUT", &path, &headers, body, date)?;
        Ok(())
    }

    /// HEAD an object. Returns the response headers (e.g. `Content-Length`,
    /// `ETag`).
    pub fn head(&self, key: &str, date: &Date) -> Result<Vec<(String, String)>, Error> {
        let path = self.object_path(key)?;
        let response = self.send_signed("HEAD", &path, &[], b"", date)?;
        Ok(response.headers)
    }

    /// DELETE an object.
    pub fn delete(&self, key: &str, date: &Date) -> Result<(), Error> {
        let path = self.object_path(key)?;
        self.send_signed("DELETE", &path, &[], b"", date)?;
        Ok(())
    }

    /// Builds a presigned URL for GET. Returns the full URL with the
    /// `X-Amz-*` query parameters appended.
    pub fn presign_get(&self, key: &str, date: &Date, expires: u32) -> Result<String, Error> {
        if !(1..=604800).contains(&expires) {
            return Err(Error::BadDate("expires must be 1 to 604800 seconds (7 days)"));
        }
        check_date(date)?;
        let path = self.object_path(key)?;
        let (url, authority) = self.parse_url(&path)?;
        let params = sigv4::presign(
            &self.config.credentials,
            "GET",
            &path,
            &[],
            date,
            &self.config.region,
            &self.config.service,
            &authority,
            expires,
        );
        let query = encode_query(&params);
        Ok(format!("{url}?{query}"))
    }
}

/// The headers as they are signed and sent: names in lower case, values trimmed.
fn checked_headers(headers: &[Header]) -> Result<Vec<Header>, Error> {
    let mut checked: Vec<Header> = Vec::with_capacity(headers.len());
    for header in headers {
        let header = Header::new(&header.name, &header.value);
        if ["authorization", "x-amz-date", "x-amz-content-sha256"].contains(&header.name.as_str()) {
            return Err(Error::BadHeader("a name that is not one to set"));
        }
        if checked.iter().any(|other| other.name == header.name) {
            return Err(Error::BadHeader("a name that is there twice"));
        }
        // SigV4 signs a run of spaces as one space, so two could be signed as another value than the one sent.
        if !header.value.bytes().all(|b| (b' '..=b'~').contains(&b)) || header.value.contains("  ") {
            return Err(Error::BadHeader("a value that is not plain ASCII with single spaces"));
        }
        checked.push(header);
    }
    Ok(checked)
}

/// Refuses a date that does not exist, before it is signed and sent.
fn check_date(date: &Date) -> Result<(), Error> {
    if date.is_valid() {
        Ok(())
    } else {
        Err(Error::BadDate("not a date and time that exist"))
    }
}

/// Parses the XML `Code` and `Message` elements from an error body.
/// Returns a `ServerError` with the status and the code.
fn parse_server_error(response: &Response) -> Error {
    let body = &response.body[..response.body.len().min(MAX_ERROR_BODY)];
    let text = String::from_utf8_lossy(body);
    let code = xml_element(&text, "Code").unwrap_or_default();
    let message = xml_element(&text, "Message").unwrap_or_default();
    Error::Server(ServerError { status: response.status, code, message })
}

/// Extracts the text of the first `<tag>...</tag>` element, if present.
fn xml_element(text: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = text.find(&open)? + open.len();
    let end = text[start..].find(&close)? + start;
    Some(text[start..end].to_string())
}
