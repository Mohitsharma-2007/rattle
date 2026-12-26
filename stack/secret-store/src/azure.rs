//! Azure Key Vault: the `Get Secret` call.
//!
//! Owns: `Config` (vault and access token), `Store`, the request and reading the
//! answer. Getting the token is the caller's part: a server on Azure asks the
//! identity service of its host for one for `https://vault.azure.net`.

use crate::exchange::{is_name, Place};
use crate::{Error, Secret, Version};
use client::request::Request;
use client::Roots;
use json::Value;
use std::fmt;
use std::net::SocketAddr;
use std::time::Duration;

/// The version of the API that is asked for.
pub const API_VERSION: &str = "2025-07-01";

/// Where the secrets are, and the token to read them with.
#[derive(Clone)]
pub struct Config {
    /// The vault's name, the first part of its address: `"my-vault"`.
    pub vault: String,
    /// An OAuth 2.0 access token.
    pub token: String,
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config").field("vault", &self.vault).field("token", &"[redacted]").finish()
    }
}

/// Reads the secrets of one vault.
#[derive(Clone, Debug)]
pub struct Store {
    config: Config,
    place: Place,
}

impl Store {
    /// The vault `config.vault`, over https. `roots` are the certificates to trust.
    pub fn new(config: Config, roots: Roots) -> Result<Store, Error> {
        // The vault becomes a part of the host, so nothing in it may end the host's name.
        if config.vault.len() < 3 || !is_name(&config.vault, 24, "-") {
            return Err(Error::BadRequest("a vault is 3 to 24 letters, digits and hyphens"));
        }
        let place = Place::https(&format!("{}.vault.azure.net", config.vault), roots);
        Ok(Store { config, place })
    }

    /// A stand-in for the vault on this machine, over plain http: for tests.
    /// An address of another machine is refused.
    pub fn on_this_machine(config: Config, address: SocketAddr) -> Result<Store, Error> {
        Ok(Store { config, place: Place::on_this_machine(address)? })
    }

    /// Sets how long one read may take, connecting included.
    pub fn timeout(mut self, timeout: Duration) -> Store {
        self.place.options.timeout = timeout;
        self
    }

    /// Reads one version of the secret with this name. Key Vault has no labels,
    /// so `Version::Label` is refused.
    pub fn get(&self, name: &str, version: Version) -> Result<Secret, Error> {
        let answer = self.place.send(&self.request(name, version)?, |answer| answer.get("error")?.get("code")?.as_str())?;
        read(&answer, name, version)
    }

    pub(crate) fn request(&self, name: &str, version: Version) -> Result<Request, Error> {
        if !is_name(name, 127, "-") {
            return Err(Error::BadRequest("a name is 1 to 127 letters, digits and hyphens"));
        }
        let version = match version {
            Version::Latest => String::new(),
            Version::Id(id) if is_name(id, 64, "") => format!("/{id}"),
            Version::Id(_) => return Err(Error::BadRequest("a version id is letters and digits")),
            Version::Label(_) => return Err(Error::BadRequest("Key Vault has no labels")),
        };
        self.place.get(&format!("/secrets/{name}{version}?api-version={API_VERSION}"), &self.config.token)
    }
}

/// Reads the answer. Its `id` is the secret's address: the vault, `secrets`, the
/// name and the version. Key Vault ignores the case of a name.
fn read(answer: &Value, name: &str, version: Version) -> Result<Secret, Error> {
    let mut parts = answer.get("id").and_then(Value::as_str).unwrap_or("").rsplit('/');
    let (Some(id), Some(secret), Some("secrets")) = (parts.next(), parts.next(), parts.next()) else {
        return Err(Error::BadAnswer("it has no version"));
    };
    if !secret.eq_ignore_ascii_case(name) {
        return Err(Error::BadAnswer("it is about another secret"));
    }
    if matches!(version, Version::Id(asked) if !asked.eq_ignore_ascii_case(id)) {
        return Err(Error::BadAnswer("it is about another version"));
    }
    let value = answer.get("value").and_then(Value::as_str).ok_or(Error::BadAnswer("it has no value"))?;
    Ok(Secret { value: value.as_bytes().to_vec(), version: id.to_string() })
}
