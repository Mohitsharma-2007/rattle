// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The objects of one bucket.

use crate::checksum::{crc32c, encoded};
use crate::{json, Error, Tokens};
use ::json::Value;
use client::request::Request;
use client::url::Url;
use client::{Options, Response};
use std::sync::Arc;

const SERVICE: &str = "https://storage.googleapis.com";

/// What the service says of an object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Info {
    /// In bytes.
    pub size: u64,
    /// Another number after each write. Give it to `put_if`.
    pub generation: u64,
    pub content_type: String,
}

/// An object's data, as it is stored: if `content_encoding` says `gzip`, it is still compressed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Object {
    pub data: Vec<u8>,
    pub content_type: String,
    pub content_encoding: String,
    /// `None` if the answer did not say.
    pub generation: Option<u64>,
}

/// One bucket, for an account.
pub struct Bucket {
    address: String,
    name: String,
    tokens: Arc<Tokens>,
    options: Options,
}

impl Bucket {
    /// `options.tls` has to name the certificates to trust, and `options.max_body` is the largest object, to read or to
    /// write.
    pub fn new(name: &str, tokens: Arc<Tokens>, options: Options) -> Result<Bucket, Error> {
        Bucket::at(SERVICE, name, tokens, options)
    }

    /// The same at another address: an emulator on this machine, or a private endpoint over `https`. A plain `http`
    /// address of another machine is refused, since the token would cross the network for all to read.
    pub fn at(address: &str, name: &str, tokens: Arc<Tokens>, options: Options) -> Result<Bucket, Error> {
        let url = Url::parse(address).map_err(|_| Error::BadName("the address is not a URL"))?;
        if !safe(&url) {
            return Err(Error::BadName("a token goes out over https only"));
        }
        if url.target != "/" {
            return Err(Error::BadName("the address has a path"));
        }
        let known = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_.".contains(&b);
        let ends = |b: Option<&u8>| b.is_some_and(u8::is_ascii_alphanumeric);
        let bytes = name.as_bytes();
        if !(3..=222).contains(&bytes.len()) || !bytes.iter().all(|b| known(*b)) || !ends(bytes.first()) || !ends(bytes.last()) {
            return Err(Error::BadName("not the name of a bucket"));
        }
        Ok(Bucket { address: address.trim_end_matches('/').to_string(), name: name.to_string(), tokens, options })
    }

    /// The object's data.
    pub fn get(&self, object: &str) -> Result<Object, Error> {
        let path = format!("{}?alt=media", self.path(object)?);
        // Without this field the service would unpack what is stored as gzip, and its checksum would not be of what
        // it sends.
        let response = self.send(&|| Request::new("GET", &path)?.header("Accept-Encoding", "gzip"))?;
        if crc_of(&response).is_some_and(|crc| crc != encoded(crc32c(&response.body))) {
            return Err(Error::Damaged);
        }
        let field = |name: &str| response.header(name).unwrap_or("").to_string();
        Ok(Object {
            content_type: field("Content-Type"),
            content_encoding: field("Content-Encoding"),
            generation: response.header("x-goog-generation").and_then(|g| g.parse().ok()),
            data: response.body,
        })
    }

    /// Writes the object, over the one that is there.
    ///
    /// The checksum of `data` goes along, for the service to refuse data that arrives changed. Whether it did is not
    /// taken on trust: `Damaged` if the size or the checksum in its answer is not that of `data`, or if the answer has
    /// no checksum. The bucket then holds what the service wrote; write the object again.
    pub fn put(&self, object: &str, data: &[u8], content_type: &str) -> Result<Info, Error> {
        self.write(object, data, content_type, String::new())
    }

    /// Writes the object only if it still has this generation, or with 0 only if there is none. Otherwise `Changed`.
    pub fn put_if(&self, object: &str, data: &[u8], content_type: &str, generation: u64) -> Result<Info, Error> {
        self.write(object, data, content_type, format!("&ifGenerationMatch={generation}"))
    }

    /// What the service says of the object, without its data.
    pub fn head(&self, object: &str) -> Result<Info, Error> {
        let path = self.path(object)?;
        info(&self.send(&|| Request::new("GET", &path))?)
    }

    /// Deletes the object. `NotFound` if there is none.
    pub fn delete(&self, object: &str) -> Result<(), Error> {
        let path = self.path(object)?;
        self.send(&|| Request::new("DELETE", &path)).map(|_| ())
    }

    fn write(&self, object: &str, data: &[u8], content_type: &str, only_if: String) -> Result<Info, Error> {
        if data.len() > self.options.max_body {
            return Err(Error::TooLarge);
        }
        let name = encoded_name(object)?;
        let url = format!("{}/upload/storage/v1/b/{}/o?uploadType=media&name={name}{only_if}", self.address, self.name);
        let sum = encoded(crc32c(data));
        let hash = format!("crc32c={sum}");
        let response = self.send(&|| {
            let request = Request::new("POST", &url)?.header("Content-Type", content_type)?;
            Ok(request.header("x-goog-hash", &hash)?.body(data))
        })?;
        let written = info(&response)?;
        let same = json(&response.body).and_then(|answer| Some(answer.get("crc32c")?.as_str()? == sum));
        if same == Some(true) && written.size == data.len() as u64 { Ok(written) } else { Err(Error::Damaged) }
    }

    fn path(&self, object: &str) -> Result<String, Error> {
        Ok(format!("{}/storage/v1/b/{}/o/{}", self.address, self.name, encoded_name(object)?))
    }

    /// Sends the request, and once more with a new token if the service refuses the first.
    fn send(&self, request: &dyn Fn() -> Result<Request, client::Error>) -> Result<Response, Error> {
        for _ in 0..2 {
            let token = self.tokens.get()?;
            let request = request().and_then(|r| r.header("Authorization", &token.header())).map_err(Error::Connection)?;
            let response = client::send(&request, &self.options).map_err(Error::Connection)?;
            match response.status {
                200..=299 => return Ok(response),
                401 => self.tokens.forget(&token),
                403 => return Err(Error::Forbidden),
                404 => return Err(Error::NotFound),
                412 => return Err(Error::Changed),
                status => return Err(Error::Service(status, reason(&response.body))),
            }
        }
        Err(Error::TokenRefused)
    }
}

/// Whether a secret can go there: over TLS, or without leaving this machine.
pub(crate) fn safe(url: &Url) -> bool {
    url.secure || url.host == "localhost" || url.host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// The name as one part of a path or a query, so that a `/`, a `..` or a `&` in it stays a part of the name.
fn encoded_name(object: &str) -> Result<String, Error> {
    if !(1..=1024).contains(&object.len()) || object == "." || object == ".." || object.contains(['\r', '\n']) {
        return Err(Error::BadName("an object's name has 1 to 1024 bytes and no line break, and is not . or .."));
    }
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"-_.~".contains(&b);
    Ok(object.bytes().map(|b| if plain(b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect())
}

/// The checksum of what is stored: `x-goog-hash: crc32c=..,md5=..`, in one field or two.
fn crc_of(response: &Response) -> Option<&str> {
    let fields = response.headers.iter().filter(|(name, _)| name.eq_ignore_ascii_case("x-goog-hash"));
    fields.flat_map(|(_, value)| value.split(',')).find_map(|part| part.trim().strip_prefix("crc32c="))
}

/// The service writes these numbers as text, since JSON's own do not carry 64 bits.
fn info(response: &Response) -> Result<Info, Error> {
    let read = || {
        let answer = json(&response.body)?;
        let number = |name: &str| answer.get(name)?.as_str()?.parse().ok();
        let content_type = answer.get("contentType").and_then(Value::as_str).unwrap_or("").to_string();
        Some(Info { size: number("size")?, generation: number("generation")?, content_type })
    };
    read().ok_or(Error::Unreadable)
}

/// The word that the service gives as its reason, such as `rateLimitExceeded`, if it is one.
fn reason(body: &[u8]) -> String {
    let read = || {
        let answer = json(body)?;
        let Value::Array(errors) = answer.get("error")?.get("errors")? else { return None };
        let word = errors.first()?.get("reason")?.as_str()?;
        (word.len() <= 64 && word.bytes().all(|b| b.is_ascii_alphanumeric())).then(|| word.to_string())
    };
    read().unwrap_or_default()
}
