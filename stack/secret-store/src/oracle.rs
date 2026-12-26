//! Oracle Cloud's vaults: the `GetSecretBundleByName` call.
//!
//! Owns: `Config` (region, vault and signing key), `Store`, the request with its
//! signature (Oracle's version 1 of HTTP signatures, RSA with SHA-256), and
//! reading the answer. Finding the key is the caller's part.

use crate::exchange::{is_name, Place};
use crate::{base64, Error, Secret, Version};
use client::request::Request;
use client::Roots;
use crypto::rsa::Hash;
use crypto::rsa_sign::PrivateKey;
use json::Value;
use std::fmt;
use std::net::SocketAddr;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The labels of a version. Oracle gives them out itself.
const STAGES: [&str; 5] = ["CURRENT", "PENDING", "LATEST", "PREVIOUS", "DEPRECATED"];

/// Where the secrets are, and the key to read them with.
#[derive(Clone)]
pub struct Config {
    /// Such as `"us-ashburn-1"`, in Oracle's commercial cloud.
    pub region: String,
    /// The OCID of the vault: `ocid1.vault.` and more.
    pub vault: String,
    /// Whose key it is: `TENANCY_OCID/USER_OCID/FINGERPRINT` for the API key of a user, or
    /// `ST$` and the session token that a server in the cloud gets.
    pub key_id: String,
    /// The private key in PEM, not encrypted: RSA of 2048 to 4096 bits.
    pub private_key: String,
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The key's id may be a token.
        f.debug_struct("Config")
            .field("region", &self.region)
            .field("vault", &self.vault)
            .field("key_id", &"[redacted]")
            .field("private_key", &"[redacted]")
            .finish()
    }
}

/// Reads the secrets of one vault.
#[derive(Clone)]
pub struct Store {
    config: Config,
    key: PrivateKey,
    place: Place,
}

impl fmt::Debug for Store {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Store").field("config", &self.config).field("place", &self.place).finish()
    }
}

impl Store {
    /// The vault `config.vault`, over https. `roots` are the certificates to trust.
    pub fn new(config: Config, roots: Roots) -> Result<Store, Error> {
        // The region becomes a part of the host, so nothing in it may end the host's name.
        if !is_name(&config.region, 32, "-") {
            return Err(Error::BadRequest("a region is letters, digits and hyphens"));
        }
        let place = Place::https(&format!("secrets.vaults.{}.oci.oraclecloud.com", config.region), roots);
        Store::at(config, place)
    }

    /// A stand-in for the store on this machine, over plain http: for tests.
    /// An address of another machine is refused.
    pub fn on_this_machine(config: Config, address: SocketAddr) -> Result<Store, Error> {
        Store::at(config, Place::on_this_machine(address)?)
    }

    fn at(config: Config, place: Place) -> Result<Store, Error> {
        if !is_name(&config.vault, 255, "-_.") {
            return Err(Error::BadRequest("a vault is an OCID: letters, digits, hyphens, underscores and periods"));
        }
        // It stands between quotation marks in a header.
        if config.key_id.is_empty() || !config.key_id.bytes().all(|b| b.is_ascii_graphic() && b != b'"' && b != b'\\') {
            return Err(Error::BadRequest("a key id is visible ASCII characters without quotation marks"));
        }
        let key = tls::pem::rsa_key(&config.private_key)
            .map_err(|_| Error::BadRequest("the private key is not an RSA key of 2048 to 4096 bits in PEM, without a password"))?;
        Ok(Store { config, key, place })
    }

    /// Sets how long one read may take, connecting included.
    pub fn timeout(mut self, timeout: Duration) -> Store {
        self.place.options.timeout = timeout;
        self
    }

    /// Reads one version of the secret with this name: `Version::Id` is its number, and
    /// `Version::Label` one of `CURRENT`, `PENDING`, `LATEST`, `PREVIOUS` and
    /// `DEPRECATED`. The request is signed with the time of the system's clock, and Oracle
    /// refuses one that is more than five minutes off.
    ///
    /// The answer doesn't say which name it is for, so that is not checked.
    pub fn get(&self, name: &str, version: Version) -> Result<Secret, Error> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| Error::BadRequest("the clock is before 1970"))?;
        let request = self.request(name, version, now.as_secs() as i64)?;
        read(&self.place.send(&request, |answer| answer.get("code")?.as_str())?, version)
    }

    /// The signed request for one version of a secret, at `now` seconds since 1970.
    pub(crate) fn request(&self, name: &str, version: Version, now: i64) -> Result<Request, Error> {
        if !is_name(name, 255, "-_.") {
            return Err(Error::BadRequest("a name is 1 to 255 letters, digits, hyphens, underscores and periods"));
        }
        let version = match version {
            Version::Latest => "stage=CURRENT".to_string(),
            Version::Id(id) if is_number(id) => format!("versionNumber={id}"),
            Version::Id(_) => return Err(Error::BadRequest("a version id is a number")),
            Version::Label(label) if STAGES.contains(&label) => format!("stage={label}"),
            Version::Label(_) => return Err(Error::BadRequest("a label is CURRENT, PENDING, LATEST, PREVIOUS or DEPRECATED")),
        };
        // Every part is of characters that need no escape in a query.
        let target = format!("/20190301/secretbundles/actions/getByName?secretName={name}&vaultId={}&{version}", self.config.vault);
        let request = self.place.request("POST", &target)?;
        let date = datetime::http::format(now);
        let digest = base64::encode(&crypto::sha256(b""));
        // The names and the lines in the same order; the client writes `host` and `content-length`.
        let headers = "date (request-target) host content-length content-type x-content-sha256";
        let signed = format!(
            "date: {date}\n(request-target): post {target}\nhost: {}\ncontent-length: 0\ncontent-type: application/json\nx-content-sha256: {digest}",
            request.url().authority()
        );
        let signature = self
            .key
            .sign_pkcs1_v15(Hash::Sha256, signed.as_bytes())
            .map_err(|_| Error::BadRequest("the signature came out wrong"))?;
        let authorization = format!(
            r#"Signature version="1",keyId="{}",algorithm="rsa-sha256",headers="{headers}",signature="{}""#,
            self.config.key_id,
            base64::encode(&signature)
        );
        let fields =
            [("date", date.as_str()), ("content-type", "application/json"), ("x-content-sha256", &digest), ("authorization", &authorization)];
        fields.iter().try_fold(request, |request, (field, value)| request.header(field, value).map_err(Error::Client))
    }
}

/// Whether `text` is a number above 0 as Oracle writes it, and one that JSON's numbers hold exactly.
fn is_number(text: &str) -> bool {
    (1..=15).contains(&text.len()) && !text.starts_with('0') && text.bytes().all(|b| b.is_ascii_digit())
}

/// Reads the answer, a `SecretBundle`.
fn read(answer: &Value, version: Version) -> Result<Secret, Error> {
    let id = answer.get("versionNumber").and_then(Value::as_f64).map(|number| number.to_string());
    let id = id.filter(|id| is_number(id)).ok_or(Error::BadAnswer("it has no version"))?;
    let has = |stage: &str| match answer.get("stages") {
        Some(Value::Array(stages)) => stages.iter().any(|found| found.as_str() == Some(stage)),
        _ => false,
    };
    let same = match version {
        Version::Latest => has("CURRENT"),
        Version::Id(asked) => id == asked,
        Version::Label(asked) => has(asked),
    };
    if !same {
        return Err(Error::BadAnswer("it is about another version"));
    }
    let content = answer.get("secretBundleContent").ok_or(Error::BadAnswer("it has no value"))?;
    let field = |key: &str| content.get(key).and_then(Value::as_str);
    if field("contentType") != Some("BASE64") {
        return Err(Error::BadAnswer("its value is not in base64"));
    }
    let value = field("content").and_then(base64::decode).ok_or(Error::BadAnswer("its value is not base64"))?;
    Ok(Secret { value, version: id })
}
