//! The client side of OAuth 2.0 authorization code with PKCE
//! (RFC 6749 section 4.1, RFC 7636, RFC 8707, RFC 9207). Pure: no network and no
//! I/O. The caller makes the HTTP requests and gives the random bytes.
//!
//! Owns: the authorization URL with its percent-encoding, the PKCE
//! verifier and its S256 challenge (the plain method is never offered),
//! the state value, the OpenID Connect nonce, the check of the redirect back, the token request
//! body for a code and for a refresh token, the request that gives a token back,
//! and the reading of the token and error responses.
//! Never absorbs: the check of an ID token, the network, the storage of the verifier and the state
//! between the two requests, and the HTTP client.
//!
//! Secrets (`Verifier`, `State`, `Nonce`, the authorization code and the
//! tokens of a `Token`) have no readable `Debug`: a log line cannot print them.

use crypto::{ct, sha256};
use json::Value;
use session::base64url;

/// The fewest random bytes for a verifier or a state: 256 bits.
pub const MIN_RANDOM: usize = 32;
/// The most random bytes taken for a state: 1024 bits.
pub const MAX_RANDOM: usize = 128;
/// The most random bytes a verifier takes: their base64url is at
/// most 128 characters, the most RFC 7636 section 4.1 allows
/// (`code-verifier = 43*128unreserved`); 96 bytes give exactly 128.
pub const MAX_VERIFIER_RANDOM: usize = 96;
/// The longest endpoint URL, in bytes.
pub const MAX_ENDPOINT: usize = 2048;
/// The longest parameter value a request may carry, in bytes.
pub const MAX_VALUE: usize = 4096;
/// The longest parameter value read from a redirect, in bytes.
pub const MAX_PARAM: usize = 4096;
/// The longest query string read from a redirect, in bytes.
pub const MAX_QUERY: usize = 8192;
/// The longest response body read, in bytes.
pub const MAX_BODY: usize = 65536;
/// The largest `expires_in` a token response may hold: 2^53 - 1, the
/// last whole number a JSON number keeps exactly.
pub const MAX_EXPIRES: u64 = (1 << 53) - 1;

/// Why a call was refused while building a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The random bytes are outside the range a verifier or a state
    /// allows.
    Random,
    /// The endpoint is not an absolute `https://` URL (or `http://` on
    /// localhost), or holds a `#` or a `?`.
    Endpoint,
    /// A value is longer than its limit.
    TooLong,
    /// An extra parameter that the request writes itself, or that is there twice.
    Parameter,
}

/// Why the redirect back was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RedirectRefused {
    /// The query string is too long, malformed, or has a repeated
    /// parameter.
    Query,
    /// The `state` is missing or does not match, compared in constant
    /// time.
    State,
    /// The `iss` parameter (RFC 9207) is missing or does not match the
    /// expected issuer.
    Issuer,
    /// Neither a `code` nor an `error` is present.
    Missing,
}

/// Why a response body was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadRefused {
    /// The body is longer than `MAX_BODY`.
    TooLong,
    /// The body is not a JSON object.
    Json,
    /// A required member is missing or has the wrong type, or an
    /// optional one is present with the wrong type.
    Member,
}

/// A PKCE code verifier (RFC 7636 section 4.1): 43 to 128 unreserved
/// characters, made here as the base64url of random bytes. It has no
/// readable `Debug`, so a log line cannot print it.
pub struct Verifier(String);

impl Verifier {
    /// From `MIN_RANDOM..=MAX_VERIFIER_RANDOM` random bytes (256 bits
    /// or more). The verifier is their base64url: 43 characters for
    /// 32 bytes and at most 128 for 96, inside the range RFC 7636
    /// section 4.1 allows. Give the verifier and the state separate
    /// buffers: both are the base64url of the bytes you give, so one
    /// buffer used for both makes them equal, and the state is written
    /// into the browser-visible URL.
    pub fn new(random: &[u8]) -> Result<Verifier, Refused> {
        if random.len() < MIN_RANDOM || random.len() > MAX_VERIFIER_RANDOM {
            return Err(Refused::Random);
        }
        Ok(Verifier(base64url::encode(random)))
    }

    /// The verifier as sent in the token request (RFC 7636 section 4.5).
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The S256 code challenge: base64url of SHA-256 of the verifier
    /// (RFC 7636 section 4.2). The plain method is never offered.
    pub fn challenge_s256(&self) -> String {
        base64url::encode(&sha256(self.0.as_bytes()))
    }
}

impl std::fmt::Debug for Verifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Verifier(hidden)")
    }
}

/// A state value for CSRF protection (RFC 6749 section 4.1.1). It has no
/// readable `Debug`, and the redirect check compares it in constant time.
pub struct State(String);

impl State {
    /// From `MIN_RANDOM..=MAX_RANDOM` random bytes, as base64url. Give
    /// the state and the verifier separate buffers: both are the
    /// base64url of the bytes you give, so one buffer used for both
    /// makes them equal.
    pub fn new(random: &[u8]) -> Result<State, Refused> {
        if random.len() < MIN_RANDOM || random.len() > MAX_RANDOM {
            return Err(Refused::Random);
        }
        Ok(State(base64url::encode(random)))
    }

    /// The state as sent in the authorization request.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "State(hidden)")
    }
}

/// The OpenID Connect nonce (Core 1.0 section 3.1.2.1): sent in the
/// authorization request and found again in the ID token, which ties the
/// token to this sign-in. Keep it with the state.
pub struct Nonce(String);

impl Nonce {
    /// From `MIN_RANDOM..=MAX_RANDOM` random bytes, as base64url. Its
    /// buffer is its own, apart from the state's and the verifier's.
    pub fn new(random: &[u8]) -> Result<Nonce, Refused> {
        if random.len() < MIN_RANDOM || random.len() > MAX_RANDOM {
            return Err(Refused::Random);
        }
        Ok(Nonce(base64url::encode(random)))
    }

    /// The nonce as sent, and as the ID token must carry it.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Nonce {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Nonce(hidden)")
    }
}

/// The parameters of the authorization request (RFC 6749 section 4.1.1,
/// RFC 7636 section 4.3, RFC 8707).
pub struct AuthorizationRequest<'a> {
    /// The client identifier issued by the server.
    pub client_id: &'a str,
    /// Where the server sends the person back.
    pub redirect_uri: &'a str,
    /// The requested scope, when there is one.
    pub scope: Option<&'a str>,
    /// The state value, checked when the person comes back.
    pub state: &'a State,
    /// The PKCE verifier; its S256 challenge goes in the request.
    pub verifier: &'a Verifier,
    /// The resource (audience) the token is for (RFC 8707).
    pub resource: Option<&'a str>,
    /// The nonce of an OpenID Connect sign-in, whose `scope` holds `openid`.
    /// `None` for plain OAuth.
    pub nonce: Option<&'a Nonce>,
    /// More parameters, for what one server wants: `&[("response_mode", "form_post")]`. One of the names above
    /// is refused, whether or not it is used.
    pub extra: &'a [(&'a str, &'a str)],
}

/// `text` with every byte but a letter, a digit, `-`, `.`, `_` and `~`
/// written as `%` and two capital hex digits (RFC 3986 sections 2.1 and
/// 2.3). A space becomes `%20`, never `+`.
fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for &b in text.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn hex_value(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// The percent-decoding of `text`: every `%` must be followed by two
/// hex digits, and the result must be valid UTF-8. RFC 6749 section
/// 4.1.2 sends the redirect parameters in the
/// `application/x-www-form-urlencoded` format (appendix B), where `+`
/// means a space, as the form decoder of `rpc` does; a literal plus
/// is `%2B`.
fn percent_decode(text: &str) -> Result<String, ()> {
    let mut bytes = text.bytes();
    let mut out = Vec::with_capacity(text.len());
    while let Some(byte) = bytes.next() {
        out.push(match byte {
            b'%' => {
                let high = bytes.next().and_then(hex_value).ok_or(())?;
                let low = bytes.next().and_then(hex_value).ok_or(())?;
                high << 4 | low
            }
            b'+' => b' ',
            _ => byte,
        });
    }
    String::from_utf8(out).map_err(|_| ())
}

/// The query string of a redirect as key-value pairs, percent-decoded.
/// A repeated key, an empty part, a bad `%` or an over-long value is
/// refused.
fn parse_query(query: &str) -> Result<Vec<(String, String)>, ()> {
    if query.is_empty() || query.len() > MAX_QUERY {
        return Err(());
    }
    let mut pairs: Vec<(String, String)> = Vec::new();
    for part in query.split('&') {
        if part.is_empty() {
            return Err(());
        }
        let (key, value) = match part.split_once('=') {
            Some((k, v)) => (k, v),
            None => (part, ""),
        };
        let key = percent_decode(key)?;
        let value = percent_decode(value)?;
        if key.is_empty() || key.len() > MAX_PARAM || value.len() > MAX_PARAM {
            return Err(());
        }
        if pairs.iter().any(|(k, _)| *k == key) {
            return Err(());
        }
        pairs.push((key, value));
    }
    Ok(pairs)
}

/// The endpoint must be an absolute `https://` URL, or `http://` on
/// `localhost` or `127.0.0.1` for development. Only visible ASCII is taken,
/// so the built URL can never split a header field. A `\` or an `@` in the
/// authority is refused: a browser reads `http://localhost:1@evil.example`
/// as `evil.example`. A `#` would carry a fragment the server never sees,
/// and a `?` would leave the built URL with two query strings.
fn check_endpoint(endpoint: &str) -> Result<(), Refused> {
    if endpoint.len() > MAX_ENDPOINT || !endpoint.bytes().all(|b| b.is_ascii_graphic() && !b"#?\\".contains(&b)) {
        return Err(Refused::Endpoint);
    }
    let (rest, plain) = match (endpoint.strip_prefix("https://"), endpoint.strip_prefix("http://")) {
        (Some(rest), _) => (rest, false),
        (None, Some(rest)) => (rest, true),
        (None, None) => return Err(Refused::Endpoint),
    };
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty() || authority.starts_with(':') || authority.contains('@') {
        return Err(Refused::Endpoint);
    }
    if plain {
        let (host, port) = authority.split_once(':').unwrap_or((authority, ""));
        if !matches!(host, "localhost" | "127.0.0.1") || !port.bytes().all(|b| b.is_ascii_digit()) {
            return Err(Refused::Endpoint);
        }
    }
    Ok(())
}

/// A parameter value must fit in `MAX_VALUE` bytes, so a request stays
/// within what a server reads.
fn check_value(value: &str) -> Result<(), Refused> {
    if value.len() > MAX_VALUE {
        return Err(Refused::TooLong);
    }
    Ok(())
}

/// The URL to send the person to, with the authorization request as its
/// query string (RFC 6749 section 4.1.1). Every value is percent-encoded,
/// so a scope, a redirect URI or a resource cannot inject another
/// parameter. The challenge method is always `S256`. The endpoint must
/// not carry a `#` or a `?`.
pub fn authorization_url(endpoint: &str, request: &AuthorizationRequest) -> Result<String, Refused> {
    check_endpoint(endpoint)?;
    check_value(request.client_id)?;
    check_value(request.redirect_uri)?;
    if let Some(scope) = request.scope {
        check_value(scope)?;
    }
    if let Some(resource) = request.resource {
        check_value(resource)?;
    }
    let mut params: Vec<(&str, String)> = vec![
        ("response_type", "code".to_string()),
        ("client_id", percent_encode(request.client_id)),
        ("redirect_uri", percent_encode(request.redirect_uri)),
    ];
    if let Some(scope) = request.scope {
        params.push(("scope", percent_encode(scope)));
    }
    params.push(("state", percent_encode(request.state.as_str())));
    params.push(("code_challenge", percent_encode(&request.verifier.challenge_s256())));
    params.push(("code_challenge_method", "S256".to_string()));
    if let Some(resource) = request.resource {
        params.push(("resource", percent_encode(resource)));
    }
    if let Some(nonce) = request.nonce {
        params.push(("nonce", percent_encode(nonce.as_str())));
    }
    for &(name, value) in request.extra {
        check_value(name)?;
        check_value(value)?;
        if ["scope", "resource", "nonce"].contains(&name) || params.iter().any(|(taken, _)| *taken == name) {
            return Err(Refused::Parameter);
        }
        params.push((name, percent_encode(value)));
    }
    let query = params.iter().map(|(k, v)| format!("{}={v}", percent_encode(k))).collect::<Vec<_>>().join("&");
    Ok(format!("{endpoint}?{query}"))
}

/// What the redirect back carried. `Debug` hides the code, which is a
/// credential (RFC 6749 section 4.1.2).
#[derive(Clone, PartialEq, Eq)]
pub enum RedirectResult {
    /// A code to exchange at the token endpoint.
    Code(String),
    /// The server refused: the `error` code and its description.
    Error { error: String, description: Option<String> },
}

impl std::fmt::Debug for RedirectResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RedirectResult::Code(_) => write!(f, "Code(hidden)"),
            RedirectResult::Error { error, description } => {
                write!(f, "Error {{ error: {error:?}, description: {description:?} }}")
            }
        }
    }
}

/// The check of the redirect back (RFC 6749 section 4.1.2). `query` is
/// the query string after the `?`. The `state` is compared in constant
/// time, whether or not there is an error, so an injected error cannot
/// skip the check. A repeated parameter or a state that does not match is
/// refused. With an `expected_issuer`, so is a response whose `iss` is
/// missing or differs (RFC 9207 section 2.4): a server leaving `iss` out
/// is what a mix-up attack looks like. Pass `None` only for a server whose
/// metadata does not say `authorization_response_iss_parameter_supported`.
pub fn check_redirect(
    query: &str,
    expected_state: &State,
    expected_issuer: Option<&str>,
) -> Result<RedirectResult, RedirectRefused> {
    let pairs = parse_query(query).map_err(|_| RedirectRefused::Query)?;
    let get = |name: &str| pairs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str());
    // The state is checked first, in constant time, on every response.
    let state = get("state").ok_or(RedirectRefused::State)?;
    if !ct::eq(state.as_bytes(), expected_state.as_str().as_bytes()) {
        return Err(RedirectRefused::State);
    }
    // RFC 9207 section 2.4: an expected issuer has to be there and match.
    if let Some(expected) = expected_issuer {
        if !get("iss").is_some_and(|iss| ct::eq(iss.as_bytes(), expected.as_bytes())) {
            return Err(RedirectRefused::Issuer);
        }
    }
    // An error ends the flow.
    if let Some(error) = get("error") {
        return Ok(RedirectResult::Error {
            error: error.to_string(),
            description: get("error_description").map(str::to_string),
        });
    }
    match get("code") {
        Some(code) => Ok(RedirectResult::Code(code.to_string())),
        None => Err(RedirectRefused::Missing),
    }
}

/// Another parameter of the redirect back, such as Apple's `user`. Ask only
/// after `check_redirect` took the same text. No signature covers it: whoever
/// holds the browser can write anything there.
pub fn redirect_parameter(query: &str, name: &str) -> Option<String> {
    parse_query(query).ok()?.into_iter().find(|(key, _)| key == name).map(|(_, value)| value)
}

/// The body of the token request for a code (RFC 6749 section 4.1.3,
/// RFC 7636 section 4.5), as `application/x-www-form-urlencoded`. The
/// client secret goes in the body when there is one; the caller may
/// prefer the `Authorization` header instead and pass `None`.
pub fn code_request_body(
    code: &str,
    client_id: &str,
    redirect_uri: &str,
    verifier: &Verifier,
    client_secret: Option<&str>,
) -> Result<String, Refused> {
    check_value(code)?;
    check_value(client_id)?;
    check_value(redirect_uri)?;
    if let Some(secret) = client_secret {
        check_value(secret)?;
    }
    let mut params: Vec<(&str, String)> = vec![
        ("grant_type", "authorization_code".to_string()),
        ("code", percent_encode(code)),
        ("redirect_uri", percent_encode(redirect_uri)),
        ("client_id", percent_encode(client_id)),
        ("code_verifier", percent_encode(verifier.as_str())),
    ];
    if let Some(secret) = client_secret {
        params.push(("client_secret", percent_encode(secret)));
    }
    Ok(encode_form(&params))
}

/// The body of the token request for a refresh token (RFC 6749
/// section 6), as `application/x-www-form-urlencoded`.
pub fn refresh_request_body(
    refresh_token: &str,
    client_id: &str,
    client_secret: Option<&str>,
) -> Result<String, Refused> {
    check_value(refresh_token)?;
    check_value(client_id)?;
    if let Some(secret) = client_secret {
        check_value(secret)?;
    }
    let mut params: Vec<(&str, String)> = vec![
        ("grant_type", "refresh_token".to_string()),
        ("refresh_token", percent_encode(refresh_token)),
        ("client_id", percent_encode(client_id)),
    ];
    if let Some(secret) = client_secret {
        params.push(("client_secret", percent_encode(secret)));
    }
    Ok(encode_form(&params))
}

/// The body of the request that gives a token back (RFC 7009 section 2.1), as
/// `application/x-www-form-urlencoded`. It takes a refresh token or an access
/// token and does not say which: that would be a hint, and the server has to
/// find the token without one.
pub fn revocation_request_body(token: &str, client_id: &str, client_secret: Option<&str>) -> Result<String, Refused> {
    check_value(token)?;
    check_value(client_id)?;
    let mut params: Vec<(&str, String)> = vec![("token", percent_encode(token)), ("client_id", percent_encode(client_id))];
    if let Some(secret) = client_secret {
        check_value(secret)?;
        params.push(("client_secret", percent_encode(secret)));
    }
    Ok(encode_form(&params))
}

/// The `Authorization` value of a client that names itself with HTTP Basic
/// (RFC 6749 section 2.3.1): both parts are percent-encoded first, so a `:`
/// in the id cannot move the border between the two. Pass `None` as the
/// secret of the request body then.
pub fn basic_authorization(client_id: &str, client_secret: &str) -> Result<String, Refused> {
    check_value(client_id)?;
    check_value(client_secret)?;
    let pair = format!("{}:{}", percent_encode(client_id), percent_encode(client_secret));
    // The same letters as base64url, but for two of them and the padding.
    let mut text = base64url::encode(pair.as_bytes()).replace('-', "+").replace('_', "/");
    while text.len() % 4 != 0 {
        text.push('=');
    }
    Ok(format!("Basic {text}"))
}

fn encode_form(params: &[(&str, String)]) -> String {
    params.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&")
}

/// A successful token response (RFC 6749 section 5.1, RFC 9207
/// section 3). The access and refresh tokens have no readable `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct Token {
    /// The access token, a secret.
    pub access_token: String,
    /// The type of the token, such as `Bearer`.
    pub token_type: String,
    /// The lifetime in seconds, when the server sends one.
    pub expires_in: Option<u64>,
    /// A refresh token, a secret, when there is one.
    pub refresh_token: Option<String>,
    /// The scope granted, when it differs from what was asked.
    pub scope: Option<String>,
    /// The OpenID Connect ID token, as it came: nothing in it has been
    /// checked. Before believing any of it, check its signature and claims,
    /// the nonce among them (OpenID Connect Core 1.0 section 3.1.3.7).
    pub id_token: Option<String>,
}

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Token {{ access_token: \"hidden\", token_type: {:?}, expires_in: {:?}, refresh_token: {}, scope: {:?}, id_token: {} }}",
            self.token_type,
            self.expires_in,
            if self.refresh_token.is_some() { "\"hidden\"" } else { "None" },
            self.scope,
            if self.id_token.is_some() { "\"hidden\"" } else { "None" },
        )
    }
}

/// The error response of the token endpoint (RFC 6749 section 5.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OAuthError {
    /// The error code, such as `invalid_request`.
    pub error: String,
    /// A human-readable description, when there is one.
    pub description: Option<String>,
    /// A URI with more information, when there is one.
    pub uri: Option<String>,
}

fn required_string(value: &Value, name: &str) -> Result<String, ReadRefused> {
    match value.get(name) {
        Some(Value::String(s)) => Ok(s.clone()),
        _ => Err(ReadRefused::Member),
    }
}

fn optional_string(value: &Value, name: &str) -> Result<Option<String>, ReadRefused> {
    match value.get(name) {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(ReadRefused::Member),
    }
}

fn optional_u64(value: &Value, name: &str) -> Result<Option<u64>, ReadRefused> {
    match value.get(name) {
        None => Ok(None),
        Some(Value::Number(n)) if *n >= 0.0 && n.fract() == 0.0 && *n <= MAX_EXPIRES as f64 => Ok(Some(*n as u64)),
        Some(_) => Err(ReadRefused::Member),
    }
}

/// The token response of the token endpoint. `access_token` and
/// `token_type` are required strings; `expires_in` must be a whole
/// non-negative number, and `refresh_token`, `scope` and `id_token` strings
/// when present. Anything missing or of the wrong type is refused.
pub fn parse_token_response(body: &str) -> Result<Token, ReadRefused> {
    if body.len() > MAX_BODY {
        return Err(ReadRefused::TooLong);
    }
    let value = json::decode(body).map_err(|_| ReadRefused::Json)?;
    if !matches!(value, Value::Object(_)) {
        return Err(ReadRefused::Json);
    }
    Ok(Token {
        access_token: required_string(&value, "access_token")?,
        token_type: required_string(&value, "token_type")?,
        expires_in: optional_u64(&value, "expires_in")?,
        refresh_token: optional_string(&value, "refresh_token")?,
        scope: optional_string(&value, "scope")?,
        id_token: optional_string(&value, "id_token")?,
    })
}

/// The error response of the token endpoint. `error` is a required
/// string; `error_description` and `error_uri` are strings when present.
pub fn parse_error_response(body: &str) -> Result<OAuthError, ReadRefused> {
    if body.len() > MAX_BODY {
        return Err(ReadRefused::TooLong);
    }
    let value = json::decode(body).map_err(|_| ReadRefused::Json)?;
    if !matches!(value, Value::Object(_)) {
        return Err(ReadRefused::Json);
    }
    Ok(OAuthError {
        error: required_string(&value, "error")?,
        description: optional_string(&value, "error_description")?,
        uri: optional_string(&value, "error_uri")?,
    })
}

#[cfg(test)]
mod tests;
