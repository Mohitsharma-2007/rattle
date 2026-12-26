//! AWS Secrets Manager: the `GetSecretValue` call.
//!
//! Owns: `Config` (region and keys), `Store`, the request it signs with
//! `object_store::sigv4`, and reading the answer. Finding the keys is the
//! caller's part: a server on AWS gets its own from the environment or the
//! metadata service, and they change every few hours.

use crate::exchange::Place;
use crate::{base64, Error, Secret, Version};
use client::request::Request;
use client::Roots;
use datetime::zone::Offset;
use datetime::DateTime;
use json::Value;
use object_store::sigv4::{self, Credentials, Date, Header};
use std::fmt;
use std::net::SocketAddr;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Where the secrets are, and the keys to read them with.
#[derive(Clone)]
pub struct Config {
    /// Such as `"us-east-1"`.
    pub region: String,
    pub credentials: Credentials,
    /// The third part of temporary keys, which a role gives. Keys of a user have none.
    pub session_token: Option<String>,
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let token = self.session_token.as_ref().map(|_| "[redacted]");
        f.debug_struct("Config")
            .field("region", &self.region)
            .field("credentials", &self.credentials)
            .field("session_token", &token)
            .finish()
    }
}

/// Reads the secrets of one region.
#[derive(Clone, Debug)]
pub struct Store {
    config: Config,
    place: Place,
}

impl Store {
    /// The store of `config.region`, over https. `roots` are the certificates to
    /// trust; Amazon's are at <https://www.amazontrust.com/repository/>.
    pub fn new(config: Config, roots: Roots) -> Result<Store, Error> {
        // The region becomes a part of the host, so nothing in it may end the host's name.
        let region = &config.region;
        if region.is_empty() || region.len() > 32 || !region.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') {
            return Err(Error::BadRequest("a region is lowercase letters, digits and hyphens"));
        }
        let domain = if region.starts_with("cn-") { "amazonaws.com.cn" } else { "amazonaws.com" };
        let place = Place::https(&format!("secretsmanager.{region}.{domain}"), roots);
        Ok(Store { config, place })
    }

    /// A stand-in for the store on this machine, over plain http: for tests.
    /// An address of another machine is refused, since the secret would cross
    /// the network in the clear.
    pub fn on_this_machine(config: Config, address: SocketAddr) -> Result<Store, Error> {
        Ok(Store { config, place: Place::on_this_machine(address)? })
    }

    /// Sets how long one read may take, connecting included.
    pub fn timeout(mut self, timeout: Duration) -> Store {
        self.place.options.timeout = timeout;
        self
    }

    /// Reads one version of the secret with this name or ARN. The request is
    /// signed with the time of the system's clock, and AWS refuses one that is
    /// more than a few minutes off.
    pub fn get(&self, name: &str, version: Version) -> Result<Secret, Error> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| Error::BadRequest("the clock is before 1970"))?;
        let now = DateTime::from_unix(now.as_secs() as i64, 0, Offset::UTC).ok_or(Error::BadRequest("the clock is out of range"))?;
        let (hour, minute, second) = now.time();
        let date = Date { year: now.date().year(), month: now.date().month(), day: now.date().day(), hour, minute, second };
        let request = self.request(name, version, &date)?;
        read(&self.place.send(&request, code)?, name, version)
    }

    /// The signed request for one version of a secret.
    pub(crate) fn request(&self, name: &str, version: Version, date: &Date) -> Result<Request, Error> {
        let body = question(name, version)?;
        let mut headers = vec![
            Header::new("content-type", "application/x-amz-json-1.1"),
            Header::new("x-amz-target", "secretsmanager.GetSecretValue"),
        ];
        if let Some(token) = &self.config.session_token {
            headers.push(Header::new("x-amz-security-token", token));
        }
        let mut request = self.place.request("POST", "/")?;
        let signed = sigv4::sign(
            &self.config.credentials,
            "POST",
            "/",
            "",
            &headers,
            body.as_bytes(),
            date,
            &self.config.region,
            "secretsmanager",
            &request.url().authority(),
        );
        headers.push(Header::new("x-amz-date", &signed.amz_date));
        headers.push(Header::new("x-amz-content-sha256", &signed.content_sha256));
        headers.push(Header::new("authorization", &signed.authorization));
        for header in &headers {
            request = request.header(&header.name, &header.value).map_err(|_| Error::BadRequest("a key or token with a control byte"))?;
        }
        Ok(request.body(body.as_bytes()))
    }
}

/// The JSON body that asks for one version, with the limits of the AWS API reference.
fn question(name: &str, version: Version) -> Result<String, Error> {
    let plain = |text: &str, most: usize| (1..=most).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_graphic());
    if !plain(name, 2048) {
        return Err(Error::BadRequest("a name is 1 to 2048 visible ASCII characters"));
    }
    let mut fields = vec![("SecretId".to_string(), Value::String(name.to_string()))];
    match version {
        Version::Latest => {}
        Version::Id(id) if plain(id, 64) && id.len() >= 32 => fields.push(("VersionId".to_string(), Value::String(id.to_string()))),
        Version::Id(_) => return Err(Error::BadRequest("a version id is 32 to 64 visible ASCII characters")),
        Version::Label(label) if plain(label, 256) => fields.push(("VersionStage".to_string(), Value::String(label.to_string()))),
        Version::Label(_) => return Err(Error::BadRequest("a label is 1 to 256 visible ASCII characters")),
    }
    Ok(json::encode(&Value::Object(fields.into())))
}

/// Reads the answer to `question`.
fn read(answer: &Value, name: &str, version: Version) -> Result<Secret, Error> {
    let field = |key: &str| answer.get(key).and_then(Value::as_str);
    let same = if name.starts_with("arn:") { field("ARN").is_some_and(|arn| is_arn(arn, name)) } else { field("Name") == Some(name) };
    if !same {
        return Err(Error::BadAnswer("it is about another secret"));
    }
    let id = field("VersionId").ok_or(Error::BadAnswer("it has no version"))?;
    let same = match version {
        Version::Latest => true,
        Version::Id(asked) => id == asked,
        Version::Label(asked) => match answer.get("VersionStages") {
            Some(Value::Array(labels)) => labels.iter().any(|label| label.as_str() == Some(asked)),
            _ => false,
        },
    };
    if !same {
        return Err(Error::BadAnswer("it is about another version"));
    }
    let value = match (field("SecretString"), field("SecretBinary")) {
        (Some(text), None) => text.as_bytes().to_vec(),
        (None, Some(text)) => base64::decode(text).ok_or(Error::BadAnswer("its binary value is not base64"))?,
        _ => return Err(Error::BadAnswer("it has no value, or two")),
    };
    Ok(Secret { value, version: id.to_string() })
}

/// Whether `arn` is `asked`, which may leave out the hyphen and six characters
/// that AWS adds to a secret's name.
fn is_arn(arn: &str, asked: &str) -> bool {
    match arn.strip_prefix(asked) {
        Some("") => true,
        Some(rest) => rest.len() == 7 && rest.starts_with('-'),
        None => false,
    }
}

/// The code of an error answer, without the namespace that some have before a `#`.
fn code(answer: &Value) -> Option<&str> {
    answer.get("__type")?.as_str()?.rsplit('#').next()
}
