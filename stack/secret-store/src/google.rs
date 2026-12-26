//! Google Cloud Secret Manager: the `access` call of a secret's version.
//!
//! Owns: `Config` (project and access token), `Store`, the request and reading
//! the answer. Getting the token is the caller's part, with `google_storage`'s
//! `Tokens`: from the metadata service on Google Cloud, or with an account's key
//! file elsewhere. Each token lasts about an hour.

use crate::exchange::{is_name, Place};
use crate::{base64, Error, Secret, Version};
use client::request::Request;
use client::Roots;
use google_storage::checksum::crc32c;
use json::Value;
use std::fmt;
use std::net::SocketAddr;
use std::time::Duration;

/// Where the secrets are, and the token to read them with.
#[derive(Clone)]
pub struct Config {
    /// The project's id or number, such as `"my-project"`.
    pub project: String,
    /// An OAuth 2.0 access token.
    pub token: String,
}

/// What a token has to be good for, for `Tokens::of_key_file_for`. The service
/// takes no narrower one: give the account the role for its secrets alone.
pub const SCOPE: &str = "https://www.googleapis.com/auth/cloud-platform";

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config").field("project", &self.project).field("token", &"[redacted]").finish()
    }
}

/// Reads the secrets of one project.
#[derive(Clone, Debug)]
pub struct Store {
    config: Config,
    place: Place,
}

impl Store {
    /// The store of Google Cloud, over https. `roots` are the certificates to
    /// trust; Google's are at <https://pki.goog/repository/>.
    pub fn new(config: Config, roots: Roots) -> Store {
        Store { config, place: Place::https("secretmanager.googleapis.com", roots) }
    }

    /// A stand-in for the store on this machine, over plain http: for tests.
    /// An address of another machine is refused.
    pub fn on_this_machine(config: Config, address: SocketAddr) -> Result<Store, Error> {
        Ok(Store { config, place: Place::on_this_machine(address)? })
    }

    /// Sets how long one read may take, connecting included.
    pub fn timeout(mut self, timeout: Duration) -> Store {
        self.place.options.timeout = timeout;
        self
    }

    /// Reads one version of the secret with this name. An id is the version's
    /// number, and a label is one of the secret's version aliases. The answer
    /// gives the number alone, so a label can't be checked against it.
    pub fn get(&self, name: &str, version: Version) -> Result<Secret, Error> {
        let answer = self.place.send(&self.request(name, version)?, |answer| answer.get("error")?.get("status")?.as_str())?;
        read(&answer, name, version)
    }

    pub(crate) fn request(&self, name: &str, version: Version) -> Result<Request, Error> {
        let project = &self.config.project;
        // A project of an organization's domain is `example.com:my-project`.
        if !is_name(project, 100, "-.:") {
            return Err(Error::BadRequest("a project is letters, digits and hyphens"));
        }
        if !is_name(name, 255, "-_") {
            return Err(Error::BadRequest("a name is 1 to 255 letters, digits, hyphens and underscores"));
        }
        let version = match version {
            Version::Latest => "latest",
            Version::Id(id) if is_name(id, 20, "") && id.bytes().all(|b| b.is_ascii_digit()) => id,
            Version::Id(_) => return Err(Error::BadRequest("a version id is a number")),
            Version::Label(label) if is_name(label, 63, "-_") => label,
            Version::Label(_) => return Err(Error::BadRequest("a label is 1 to 63 letters, digits, hyphens and underscores")),
        };
        self.place.get(&format!("/v1/projects/{project}/secrets/{name}/versions/{version}:access"), &self.config.token)
    }
}

/// Reads the answer. Its name has the project's number where the request may
/// have had the id, so the project isn't compared.
fn read(answer: &Value, name: &str, version: Version) -> Result<Secret, Error> {
    let full = answer.get("name").and_then(Value::as_str).unwrap_or("");
    let ["projects", _, "secrets", secret, "versions", id] = full.split('/').collect::<Vec<_>>()[..] else {
        return Err(Error::BadAnswer("it has no version"));
    };
    if secret != name {
        return Err(Error::BadAnswer("it is about another secret"));
    }
    if matches!(version, Version::Id(asked) if asked != id) {
        return Err(Error::BadAnswer("it is about another version"));
    }
    let payload = answer.get("payload");
    let data = payload.and_then(|payload| payload.get("data")).and_then(Value::as_str);
    let value = base64::decode(data.ok_or(Error::BadAnswer("it has no value"))?).ok_or(Error::BadAnswer("its value is not base64"))?;
    // The reference has a checksum in the answer, but doesn't promise that it is always there.
    if let Some(sum) = payload.and_then(|payload| payload.get("dataCrc32c")) {
        if sum.as_str().and_then(|sum| sum.parse().ok()) != Some(crc32c(&value)) {
            return Err(Error::BadAnswer("its value does not fit its checksum"));
        }
    }
    Ok(Secret { value, version: id.to_string() })
}
