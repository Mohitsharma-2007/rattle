//! Signed tokens: JSON Web Tokens (RFC 7519) in the compact form of JWS
//! (RFC 7515), with HS256, HMAC-SHA-256, as the only algorithm.
//!
//! `base64url(header) "." base64url(claims) "." base64url(mac)`, where the
//! mac is over the first two parts as sent. A server reads its own tokens
//! here; the ID token of a sign-in provider (RS256, ES256) is `id_token`'s.

use crypto::{ct, hmac_sha256};
use json::Value;
use session::base64url;

/// The fewest bytes a key may have: as many as the hash gives (RFC 7518,
/// section 3.2: "a key of the same size as the hash output ... or larger").
pub const MIN_KEY_LEN: usize = 32;
/// The most keys held at once: the one that signs and a few old ones.
pub const MAX_KEYS: usize = 8;
/// The longest token `verify` reads, and `issue` writes, in bytes.
pub const MAX_TOKEN: usize = 8192;
/// The largest time a claim may hold: 2^53 - 1, the last whole number a
/// JSON number keeps exactly.
pub const MAX_TIME: u64 = (1 << 53) - 1;

/// The signing keys, newest first. `issue` signs with the first; `verify`
/// takes any. It has no readable `Debug`, so a log line cannot print it.
pub struct Keys(Vec<Vec<u8>>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyError {
    /// None, or more than `MAX_KEYS`.
    Count,
    /// Key number `.0` is shorter than `MIN_KEY_LEN`.
    TooShort(usize),
}

impl Keys {
    pub fn new(keys: &[&[u8]]) -> Result<Keys, KeyError> {
        if keys.is_empty() || keys.len() > MAX_KEYS {
            return Err(KeyError::Count);
        }
        if let Some(i) = keys.iter().position(|k| k.len() < MIN_KEY_LEN) {
            return Err(KeyError::TooShort(i));
        }
        Ok(Keys(keys.iter().map(|k| k.to_vec()).collect()))
    }
}

impl std::fmt::Debug for Keys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Keys({} keys, hidden)", self.0.len())
    }
}

/// How far a clock may be off, and which audience to require.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy<'a> {
    /// Seconds a token is still taken after its `exp`, or before its
    /// `nbf` (RFC 7519, sections 4.1.4 and 4.1.5: "some small leeway").
    pub leeway: u64,
    /// When set, the token's `aud` must be this or an array holding it.
    pub audience: Option<&'a str>,
}

impl Policy<'_> {
    /// Thirty seconds of leeway and no audience.
    pub fn new() -> Policy<'static> {
        Policy { leeway: 30, audience: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IssueError {
    /// A claim named `iat` or `exp`, which `issue` writes, or a name twice.
    Claim,
    /// `now + lifetime` is past `MAX_TIME`.
    Time,
    /// The token would be longer than `MAX_TOKEN`, so `verify` (and
    /// `bearer::token`) would never take it: the claims are too large.
    TooLong,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The signature is good but `exp` has passed: "log in again".
    Expired,
    /// Anything else: malformed, signed by no key here, another algorithm,
    /// not yet valid, for another audience. Answer `invalid_token`.
    Invalid,
}

const HEADER: &str = r#"{"alg":"HS256","typ":"JWT"}"#;

/// A token for `claims`, with `iat` set to `now` and `exp` to
/// `now + lifetime`, signed with the first key. Never longer than
/// `MAX_TOKEN`, so `verify` can always read what it gives.
pub fn issue(keys: &Keys, claims: &[(&str, Value)], now: u64, lifetime: u64) -> Result<String, IssueError> {
    let exp = now.checked_add(lifetime).filter(|&exp| exp <= MAX_TIME).ok_or(IssueError::Time)?;
    let mut entries: Vec<(String, Value)> = Vec::new();
    for (name, value) in claims {
        if *name == "iat" || *name == "exp" || entries.iter().any(|(n, _)| n == name) {
            return Err(IssueError::Claim);
        }
        entries.push((name.to_string(), value.clone()));
    }
    entries.push(("iat".to_string(), Value::Number(now as f64)));
    entries.push(("exp".to_string(), Value::Number(exp as f64)));
    let signed = format!(
        "{}.{}",
        base64url::encode(HEADER.as_bytes()),
        base64url::encode(json::encode(&Value::Object(entries.into())).as_bytes())
    );
    // The mac is 32 bytes: the token is `signed`, a dot and its base64url.
    if signed.len() + 1 + base64url::encoded_len(32) > MAX_TOKEN {
        return Err(IssueError::TooLong);
    }
    let mac = hmac_sha256(&keys.0[0], signed.as_bytes()); // no-panic-ok: Keys::new refuses an empty list and the field is private
    Ok(format!("{signed}.{}", base64url::encode(&mac)))
}

/// The claims of `token`, an object, when a key here signed it with HS256
/// and it is good at `now` under `policy`.
pub fn verify(keys: &Keys, token: &str, now: u64, policy: &Policy) -> Result<Value, Failure> {
    if token.len() > MAX_TOKEN {
        return Err(Failure::Invalid);
    }
    let mut parts = token.split('.');
    let (Some(header), Some(claims), Some(mac), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
        return Err(Failure::Invalid);
    };
    let mac = base64url::decode(mac).map_err(|_| Failure::Invalid)?;
    let signed = token.get(..header.len() + 1 + claims.len()).ok_or(Failure::Invalid)?;
    if !keys.0.iter().any(|key| ct::eq(&hmac_sha256(key, signed.as_bytes()), &mac)) {
        return Err(Failure::Invalid);
    }
    // Only now is anything in the token read.
    let header = object(header)?;
    if !header_is_hs256(&header) {
        return Err(Failure::Invalid);
    }
    let claims = object(claims)?;
    let leeway = policy.leeway;
    if let Some(nbf) = time(&claims, "nbf")? {
        if now.saturating_add(leeway) < nbf {
            return Err(Failure::Invalid);
        }
    }
    if let Some(audience) = policy.audience {
        let ok = match claims.get("aud") {
            Some(Value::String(aud)) => aud == audience,
            Some(Value::Array(auds)) => auds.iter().any(|aud| aud.as_str() == Some(audience)),
            _ => false,
        };
        if !ok {
            return Err(Failure::Invalid);
        }
    }
    if let Some(exp) = time(&claims, "exp")? {
        if now >= exp.saturating_add(leeway) {
            return Err(Failure::Expired);
        }
    }
    Ok(claims)
}

/// A base64url part that holds a JSON object.
fn object(part: &str) -> Result<Value, Failure> {
    let bytes = base64url::decode(part).map_err(|_| Failure::Invalid)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| Failure::Invalid)?;
    match json::decode(text) {
        Ok(value @ Value::Object(_)) => Ok(value),
        _ => Err(Failure::Invalid),
    }
}

/// `alg` is `HS256`, `typ` is absent or `JWT` in any case (RFC 7519,
/// section 5.1), and there is no `crit`: this verifier knows no
/// extension, so it must refuse one (RFC 7515, section 4.1.11).
fn header_is_hs256(header: &Value) -> bool {
    header.get("alg").and_then(Value::as_str) == Some("HS256")
        && match header.get("typ") {
            None => true,
            Some(typ) => typ.as_str().is_some_and(|t| t.eq_ignore_ascii_case("JWT")),
        }
        && header.get("crit").is_none()
}

/// A NumericDate claim: a whole number of seconds from 0 to `MAX_TIME`.
/// Absent is `None`; anything else under that name is `Invalid`.
fn time(claims: &Value, name: &str) -> Result<Option<u64>, Failure> {
    match claims.get(name) {
        None => Ok(None),
        Some(Value::Number(n)) if *n >= 0.0 && *n <= MAX_TIME as f64 && n.fract() == 0.0 => Ok(Some(*n as u64)),
        Some(_) => Err(Failure::Invalid),
    }
}
