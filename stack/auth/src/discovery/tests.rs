use super::*;

const ISSUER: &str = "https://id.example.com";
const DOCUMENT: &str = r#"{"issuer":"https://id.example.com","authorization_endpoint":"https://id.example.com/authorize","token_endpoint":"https://id.example.com/token","jwks_uri":"https://keys.example.com/jwks","response_types_supported":["code","id_token"],"id_token_signing_alg_values_supported":["none","RS256"],"code_challenge_methods_supported":["plain","S256"],"token_endpoint_auth_methods_supported":["client_secret_post","client_secret_basic"]}"#;

/// `DOCUMENT` with one part of it replaced.
fn with(old: &str, new: &str) -> Result<Document, Refused> {
    assert_eq!(DOCUMENT.matches(old).count(), 1, "{old}");
    read(&DOCUMENT.replace(old, new), ISSUER)
}

#[test]
fn the_document_is_at_the_well_known_address() {
    let at = |issuer| url(issuer);
    // The two examples of section 4.1 and 4.
    assert_eq!(at("https://example.com").as_deref(), Some("https://example.com/.well-known/openid-configuration"));
    assert_eq!(at("https://example.com/issuer1").as_deref(), Some("https://example.com/issuer1/.well-known/openid-configuration"));
    assert_eq!(at("https://example.com/").as_deref(), Some("https://example.com/.well-known/openid-configuration"));
    for bad in ["", "example.com", "http://example.com", "https://", "https:///a", "https://example.com?a", "https://example.com#a", "https://a@example.com", "https://example.com/a b", "https://example.com/\r\nX: y", "https://exämple.com", "https://example.com\\@b"] {
        assert_eq!(at(bad), None, "{bad:?}");
    }
}

#[test]
fn a_whole_document_is_read() {
    assert_eq!(
        read(DOCUMENT, ISSUER),
        Ok(Document {
            issuer: ISSUER.to_string(),
            authorization_endpoint: "https://id.example.com/authorize".to_string(),
            token_endpoint: "https://id.example.com/token".to_string(),
            jwks_uri: "https://keys.example.com/jwks".to_string(),
            client_auth: ClientAuth::Basic,
            pkce_s256: true,
            iss_parameter: false,
            userinfo_endpoint: None,
            revocation_endpoint: None,
        })
    );
}

#[test]
fn a_provider_that_names_itself_in_the_redirect_says_so_with_true() {
    let said = |value: &str| with(r#"{"issuer""#, &format!(r#"{{"authorization_response_iss_parameter_supported":{value},"issuer""#)).map(|d| d.iss_parameter);
    assert_eq!(said("true"), Ok(true));
    assert_eq!(said("false"), Ok(false));
    for bad in ["1", "null", r#""true""#] {
        assert_eq!(said(bad), Err(Refused::Malformed), "{bad}");
    }
}

#[test]
fn an_endpoint_that_not_every_provider_has_may_be_missing_but_not_wrong() {
    let said = |name: &str, value: &str| with(r#"{"issuer""#, &format!(r#"{{"{name}":{value},"issuer""#));
    let good = r#""https://id.example.com/more""#;
    assert_eq!(said("userinfo_endpoint", good).unwrap().userinfo_endpoint.as_deref(), Some("https://id.example.com/more"));
    assert_eq!(said("revocation_endpoint", good).unwrap().revocation_endpoint.as_deref(), Some("https://id.example.com/more"));
    for name in ["userinfo_endpoint", "revocation_endpoint"] {
        assert_eq!(said(name, r#""http://id.example.com/more""#), Err(Refused::Address), "{name}");
        assert_eq!(said(name, "null"), Err(Refused::Malformed), "{name}");
    }
}

#[test]
fn a_document_about_another_issuer_is_refused() {
    for asked in ["https://id.example.com/", "https://ID.example.com", "https://other.example.com", ""] {
        assert_eq!(read(DOCUMENT, asked), Err(Refused::Issuer), "{asked}");
    }
    // Microsoft's document for every tenant names a pattern.
    let template = "https://login.microsoftonline.com/{tenantid}/v2.0";
    assert_eq!(read(&DOCUMENT.replace(ISSUER, template), "https://login.microsoftonline.com/common/v2.0"), Err(Refused::Issuer));
}

#[test]
fn an_address_that_is_not_https_is_refused() {
    for (name, good) in [
        ("authorization_endpoint", "https://id.example.com/authorize"),
        ("token_endpoint", "https://id.example.com/token"),
        ("jwks_uri", "https://keys.example.com/jwks"),
    ] {
        let member = format!(r#""{name}":"{good}""#);
        for bad in ["http://id.example.com/a", "//id.example.com/a", "https://", "https://a@b.example.com/", "https://id.example.com/#a", "https://id.example.com/a b", ""] {
            assert_eq!(with(&member, &format!(r#""{name}":"{bad}""#)), Err(Refused::Address), "{name} {bad}");
        }
        assert_eq!(with(&member, r#""other":1"#), Err(Refused::Malformed), "{name}");
        assert_eq!(with(&member, &format!(r#""{name}":1"#)), Err(Refused::Malformed), "{name}");
    }
}

#[test]
fn a_provider_that_this_crate_cannot_check_is_refused() {
    let algorithms = r#"["none","RS256"]"#;
    assert!(with(algorithms, r#"["ES256"]"#).is_ok());
    assert_eq!(with(algorithms, r#"["none","HS256","PS256"]"#), Err(Refused::Unsupported));
    assert_eq!(with(algorithms, r#""RS256""#), Err(Refused::Malformed));
    assert_eq!(with(algorithms, r#"["RS256",1]"#), Err(Refused::Malformed));
    assert_eq!(with(r#"["code","id_token"]"#, r#"["id_token","code id_token"]"#), Err(Refused::Unsupported));
}

#[test]
fn the_client_names_itself_as_the_document_says() {
    let methods = r#""token_endpoint_auth_methods_supported":["client_secret_post","client_secret_basic"]"#;
    let auth = |new: &str| with(methods, new).map(|d| d.client_auth);
    // Left out means Basic (section 3).
    assert_eq!(auth(r#""other":1"#), Ok(ClientAuth::Basic));
    assert_eq!(auth(r#""token_endpoint_auth_methods_supported":["client_secret_post"]"#), Ok(ClientAuth::Parameters));
    assert_eq!(auth(r#""token_endpoint_auth_methods_supported":["private_key_jwt"]"#), Err(Refused::Unsupported));
}

#[test]
fn pkce_is_told_only_when_s256_is_listed() {
    let methods = r#""code_challenge_methods_supported":["plain","S256"]"#;
    assert_eq!(with(methods, r#""other":1"#).map(|d| d.pkce_s256), Ok(false));
    assert_eq!(with(methods, r#""code_challenge_methods_supported":["plain"]"#).map(|d| d.pkce_s256), Ok(false));
}

#[test]
fn a_text_that_is_not_a_document_is_refused() {
    for bad in ["", "[]", "null", "{}", r#"{"issuer":1}"#, "<html>"] {
        assert_eq!(read(bad, ISSUER), Err(Refused::Malformed), "{bad}");
    }
    let padded = |n: usize| read(&format!("{DOCUMENT}{}", " ".repeat(n - DOCUMENT.len())), ISSUER);
    assert!(padded(MAX_DOCUMENT).is_ok());
    assert_eq!(padded(MAX_DOCUMENT + 1), Err(Refused::Malformed));
}
