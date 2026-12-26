// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The parts of Sign in with Apple that differ from other providers. See issue #1410.
//!
//! Owns: the client secret, which is a token that the app signs with its own key, and the name in the `user` field.
//! Never absorbs: a flow of its own. Reading the key file is `tls::pem`'s work and signing is `crypto::p256`'s.

use crate::Error;
use crypto::p256::SigningKey;
use json::Value;
use session::base64url;

/// How long one client secret is good, in seconds. Each request to Apple gets a new one; Apple allows six months.
const SECRET_LIFETIME: u64 = 300;

/// A key for Sign in with Apple, from the developer account. It has no readable `Debug`.
#[derive(Clone)]
pub struct AppleKey {
    team_id: String,
    key_id: String,
    key: SigningKey,
}

impl std::fmt::Debug for AppleKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AppleKey(hidden)")
    }
}

impl AppleKey {
    /// `team_id` and `key_id` are the two short ids that the developer account shows; `pem` is the text of the
    /// `.p8` file, which can be downloaded there once.
    pub fn new(team_id: &str, key_id: &str, pem: &str) -> Result<AppleKey, Error> {
        if ![team_id, key_id].iter().all(|id| id.len() == 10 && id.bytes().all(|b| b.is_ascii_alphanumeric())) {
            return Err(Error::Settings("Apple's team id and key id are ten letters and digits each"));
        }
        let key = tls::pem::p256_key(pem).map_err(|_| Error::Settings("Apple's key has to be the text of the .p8 file"))?;
        Ok(AppleKey { team_id: team_id.to_string(), key_id: key_id.to_string(), key })
    }

    /// The client secret of one request: a JWT signed with ES256 (RFC 7519; RFC 7518, section 3.4).
    pub(crate) fn secret(&self, client_id: &str, audience: &str, now: u64) -> String {
        let (mut subject, mut to) = (String::new(), String::new());
        json::quote(client_id, &mut subject);
        json::quote(audience, &mut to);
        let header = format!(r#"{{"alg":"ES256","kid":"{}"}}"#, self.key_id);
        let claims = format!(
            r#"{{"iss":"{}","iat":{now},"exp":{},"aud":{to},"sub":{subject}}}"#,
            self.team_id,
            now.saturating_add(SECRET_LIFETIME)
        );
        let input = format!("{}.{}", base64url::encode(header.as_bytes()), base64url::encode(claims.as_bytes()));
        let signature = base64url::encode(&self.key.sign(input.as_bytes()).to_bytes());
        format!("{input}.{signature}")
    }
}

/// The name in the `user` field, `{"name":{"firstName":"Ada","lastName":"L."},"email":"..."}`. The address there is
/// left alone: the browser could have written it, and the ID token has the one that Apple signed.
pub(crate) fn name(user: &str) -> Option<String> {
    let user = json::decode(user).ok()?;
    let name = user.get("name")?;
    let part = |which| name.get(which).and_then(Value::as_str).map(str::trim).filter(|part| !part.is_empty());
    let parts: Vec<&str> = [part("firstName"), part("lastName")].into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}
