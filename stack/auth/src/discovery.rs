//! The settings of any OpenID Connect provider, from the document that it
//! publishes about itself (OpenID Connect Discovery 1.0, sections 3 and 4).
//!
//! No I/O: the caller fetches `url(issuer)` over HTTPS, with redirects off, and
//! gives the text to `read`. The issuer is a setting of the app. Never take it
//! from a visitor: whoever names the issuer decides who may sign in, and which
//! addresses the server calls.
//!
//! <https://openid.net/specs/openid-connect-discovery-1_0.html>

use crate::providers::ClientAuth;
use json::Value;

/// The longest document read, in bytes.
pub const MAX_DOCUMENT: usize = 256 * 1024;

/// Why a document is not usable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Too long, not a JSON object, or a member that is missing or of the
    /// wrong type.
    Malformed,
    /// The document is about another issuer.
    Issuer,
    /// An address that is not a plain `https` one.
    Address,
    /// No code flow, no RS256 or ES256, or no way for this app to name itself.
    Unsupported,
}

/// What a sign-in needs to know about the provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Document {
    /// Goes into `id_token::Expected`.
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub jwks_uri: String,
    pub client_auth: ClientAuth,
    /// The provider lists `S256`. When it lists nothing it may still take PKCE:
    /// the list is not part of this specification but of RFC 8414.
    pub pkce_s256: bool,
    /// The provider names itself in the redirect back (RFC 9207, section 3):
    /// then give `issuer` to `oauth::check_redirect`.
    pub iss_parameter: bool,
    /// Where the claims about the person are read (OpenID Connect Core 1.0,
    /// section 5.3), when the provider has such a place.
    pub userinfo_endpoint: Option<String>,
    /// Where a token is given back (RFC 7009), when the provider takes one.
    pub revocation_endpoint: Option<String>,
}

/// Where the document of `issuer` is (section 4.1), or `None` when it is not an
/// issuer: `https`, with no query and no fragment (section 3).
pub fn url(issuer: &str) -> Option<String> {
    if !is_https(issuer) || issuer.contains('?') {
        return None;
    }
    Some(format!("{}/.well-known/openid-configuration", issuer.strip_suffix('/').unwrap_or(issuer)))
}

/// Reads the document that `url(issuer)` gave.
///
/// The `issuer` in it has to be the one asked for, byte for byte (section
/// 4.3), so one provider cannot speak for another. Microsoft's `common`
/// document names a pattern, `https://login.microsoftonline.com/{tenantid}/v2.0`:
/// ask for that text and check the tokens with `id_token::Issuer::PerTenant`.
pub fn read(text: &str, issuer: &str) -> Result<Document, Refused> {
    if text.len() > MAX_DOCUMENT {
        return Err(Refused::Malformed);
    }
    let document = json::decode(text).map_err(|_| Refused::Malformed)?;
    if member(&document, "issuer")? != issuer {
        return Err(Refused::Issuer);
    }
    let address = |name| match member(&document, name)? {
        address if is_https(address) => Ok(address.to_string()),
        _ => Err(Refused::Address),
    };
    let optional_address = |name| document.get(name).map(|_| address(name)).transpose();
    let lists = |name, wanted: &str| Ok(list(&document, name)?.is_some_and(|l| l.contains(&wanted)));
    let signs = lists("id_token_signing_alg_values_supported", "RS256")? || lists("id_token_signing_alg_values_supported", "ES256")?;
    if !signs || !lists("response_types_supported", "code")? {
        return Err(Refused::Unsupported);
    }
    let client_auth = match list(&document, "token_endpoint_auth_methods_supported")? {
        // Section 3: "If omitted, the default is client_secret_basic".
        None => ClientAuth::Basic,
        Some(methods) if methods.contains(&"client_secret_basic") => ClientAuth::Basic,
        Some(methods) if methods.contains(&"client_secret_post") => ClientAuth::Parameters,
        Some(_) => return Err(Refused::Unsupported),
    };
    Ok(Document {
        issuer: issuer.to_string(),
        authorization_endpoint: address("authorization_endpoint")?,
        token_endpoint: address("token_endpoint")?,
        jwks_uri: address("jwks_uri")?,
        client_auth,
        pkce_s256: lists("code_challenge_methods_supported", "S256")?,
        iss_parameter: match document.get("authorization_response_iss_parameter_supported") {
            None => false,
            Some(Value::Bool(sent)) => *sent,
            Some(_) => return Err(Refused::Malformed),
        },
        userinfo_endpoint: optional_address("userinfo_endpoint")?,
        revocation_endpoint: optional_address("revocation_endpoint")?,
    })
}

/// A required member that has to be text.
fn member<'v>(document: &'v Value, name: &str) -> Result<&'v str, Refused> {
    document.get(name).and_then(Value::as_str).ok_or(Refused::Malformed)
}

/// An optional member that has to be an array of texts.
fn list<'v>(document: &'v Value, name: &str) -> Result<Option<Vec<&'v str>>, Refused> {
    match document.get(name) {
        None => Ok(None),
        Some(Value::Array(items)) => items.iter().map(Value::as_str).collect::<Option<Vec<_>>>().map(Some).ok_or(Refused::Malformed),
        Some(_) => Err(Refused::Malformed),
    }
}

/// `https://`, a host, no user name before it, no fragment, and only visible
/// ASCII, so the address cannot split a request or show one host and mean
/// another.
fn is_https(address: &str) -> bool {
    let Some(rest) = address.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?']).next().unwrap_or("");
    !host.is_empty() && !host.contains('@') && rest.bytes().all(|b| b.is_ascii_graphic() && b != b'#' && b != b'\\')
}

#[cfg(test)]
mod tests;
