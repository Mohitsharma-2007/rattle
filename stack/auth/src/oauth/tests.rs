//! The tests of the `oauth` module: the authorization URL with its
//! percent-encoding, the PKCE verifier and its S256 challenge (RFC 7636
//! appendix B among the vectors), the state and the redirect check, the
//! token request bodies, and the token and error responses.

use super::*;
use session::base64url;

/// RFC 7636 appendix B: the verifier and its S256 challenge.
const RFC_VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const RFC_CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";

fn random32() -> [u8; 32] {
    let mut bytes = [0u8; 32];
    for (i, b) in bytes.iter_mut().enumerate() {
        *b = (i * 37 + 11) as u8;
    }
    bytes
}

fn verifier() -> Verifier {
    Verifier::new(&random32()).unwrap()
}

fn state() -> State {
    State::new(&random32()).unwrap()
}

#[test]
fn the_rfc_7636_appendix_b_vector() {
    // The verifier of appendix B is 43 base64url characters: 32 bytes.
    // Decoding it and making a Verifier of those bytes gives it back.
    let random = base64url::decode(RFC_VERIFIER).unwrap();
    assert_eq!(random.len(), 32);
    let v = Verifier::new(&random).unwrap();
    assert_eq!(v.as_str(), RFC_VERIFIER);
    assert_eq!(v.challenge_s256(), RFC_CHALLENGE);
}

#[test]
fn a_verifier_is_the_base64url_of_the_random_bytes() {
    let random = random32();
    let v = Verifier::new(&random).unwrap();
    assert_eq!(v.as_str(), base64url::encode(&random));
    // 32 bytes give 43 characters, inside RFC 7636 section 4.1.
    assert_eq!(v.as_str().len(), 43);
    assert!(v.as_str().bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')));
}

#[test]
fn a_verifier_refuses_short_and_long_random() {
    for len in [0, 1, MIN_RANDOM - 1] {
        assert_eq!(Verifier::new(&vec![7u8; len]).unwrap_err(), Refused::Random, "{len} bytes");
    }
    assert_eq!(Verifier::new(&vec![7u8; MAX_VERIFIER_RANDOM + 1]).unwrap_err(), Refused::Random);
    assert_eq!(Verifier::new(&vec![7u8; MAX_RANDOM]).unwrap_err(), Refused::Random);
    assert_eq!(Verifier::new(&vec![7u8; 1024]).unwrap_err(), Refused::Random);
    assert!(Verifier::new(&[7u8; MIN_RANDOM]).is_ok());
    assert!(Verifier::new(&[7u8; MAX_VERIFIER_RANDOM]).is_ok());
}

#[test]
fn a_verifier_stays_inside_the_rfc_7636_length() {
    // RFC 7636 section 4.1: code-verifier = 43*128unreserved. The
    // base64url of 96 bytes is 128 characters, of 97 bytes 130, so
    // 96 is the most random bytes a verifier takes.
    assert_eq!(base64url::encoded_len(MAX_VERIFIER_RANDOM), 128);
    assert!(base64url::encoded_len(MAX_VERIFIER_RANDOM + 1) > 128);
    for len in MIN_RANDOM..=MAX_VERIFIER_RANDOM {
        let v = Verifier::new(&vec![7u8; len]).unwrap();
        assert!((43..=128).contains(&v.as_str().len()), "{len} bytes give {} characters", v.as_str().len());
        assert!(v.as_str().bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')));
    }
}

#[test]
fn the_plain_method_is_never_offered() {
    let v = verifier();
    let url = authorization_url(
        "https://server.example.com/authorize",
        &AuthorizationRequest {
            client_id: "client",
            redirect_uri: "https://client.example.com/cb",
            scope: None,
            state: &state(),
            verifier: &v,
            resource: None,
            nonce: None,
            extra: &[],
        },
    )
    .unwrap();
    assert!(url.contains("code_challenge_method=S256"), "{url}");
    assert!(!url.contains("code_challenge_method=plain"), "{url}");
}

#[test]
fn the_authorization_url_encodes_every_value() {
    let v = verifier();
    let s = state();
    let url = authorization_url(
        "https://server.example.com/authorize",
        &AuthorizationRequest {
            client_id: "a b&c=d",
            redirect_uri: "https://client.example.com/cb?x=1&y=2",
            scope: Some("read write#admin"),
            state: &s,
            verifier: &v,
            resource: Some("https://api.example.com/v1?key=a b"),
            nonce: None,
            extra: &[],
        },
    )
    .unwrap();
    // One "?" and the "&" that separate the parameters, nothing more.
    assert_eq!(url.matches('?').count(), 1, "{url}");
    // The values hold their own "&", "=", "?", "#" and space encoded.
    assert!(url.contains("client_id=a%20b%26c%3Dd"), "{url}");
    assert!(url.contains("redirect_uri=https%3A%2F%2Fclient.example.com%2Fcb%3Fx%3D1%26y%3D2"), "{url}");
    assert!(url.contains("scope=read%20write%23admin"), "{url}");
    assert!(url.contains("resource=https%3A%2F%2Fapi.example.com%2Fv1%3Fkey%3Da%20b"), "{url}");
    // The unreserved characters are not encoded.
    assert!(url.contains("code_challenge_method=S256"), "{url}");
    assert!(url.contains("response_type=code"), "{url}");
}

#[test]
fn the_authorization_url_refuses_a_bad_endpoint() {
    let v = verifier();
    let s = state();
    let request = |endpoint: &str| {
        authorization_url(
            endpoint,
            &AuthorizationRequest {
                client_id: "c",
                redirect_uri: "https://client.example.com/cb",
                scope: None,
                state: &s,
                verifier: &v,
                resource: None,
                nonce: None,
                extra: &[],
            },
        )
    };
    for bad in [
        "",
        "server.example.com/authorize",
        "http://server.example.com/authorize",
        "ftp://server.example.com/authorize",
        "https://server.example.com/authorize#frag",
        // A query would leave the built URL with two query strings.
        "https://server.example.com/auth?tenant=x",
        // The host must be exactly localhost, not a prefix of it.
        "http://localhost.evil.example/authorize",
        "http://127.0.0.1.evil.example/authorize",
        // A browser reads what follows the `@` as the host.
        "http://localhost:8080@evil.example/authorize",
        "https://server.example.com@evil.example/authorize",
        "http://localhost\\@evil.example/authorize",
        "http://localhost:80a/authorize",
        "https://",
        "https://:443/authorize",
        "https://exa mple.com/a",
        "https://server.example.com/\r\nX-Injected: 1",
    ] {
        assert_eq!(request(bad), Err(Refused::Endpoint), "{bad}");
    }
    // http on localhost is for development, the host exactly.
    assert!(request("http://localhost:8080/authorize").is_ok());
    assert!(request("http://127.0.0.1:8080/authorize").is_ok());
    assert!(request("http://localhost/authorize").is_ok());
    assert!(request("https://server.example.com/authorize").is_ok());
    let long = format!("https://server.example.com/{}", "a".repeat(MAX_ENDPOINT));
    assert_eq!(request(&long), Err(Refused::Endpoint));
}

#[test]
fn the_redirect_with_a_code_and_the_right_state_is_taken() {
    let s = state();
    let result = check_redirect(&format!("code=abc123&state={}", s.as_str()), &s, None).unwrap();
    assert_eq!(result, RedirectResult::Code("abc123".to_string()));
}

#[test]
fn debug_does_not_print_the_code() {
    let text = format!("{:?}", RedirectResult::Code("SECRET".to_string()));
    assert_eq!(text, "Code(hidden)");
}

#[test]
fn a_plus_is_a_space_and_a_percent_2b_a_literal_plus() {
    // RFC 6749 section 4.1.2 sends the redirect parameters in the
    // application/x-www-form-urlencoded format (appendix B), where
    // `+` means a space; a literal plus is `%2B`. The form decoder of
    // `rpc` does the same.
    let s = state();
    let result = check_redirect(&format!("code=a%2Bb+c&state={}", s.as_str()), &s, None).unwrap();
    assert_eq!(result, RedirectResult::Code("a+b c".to_string()));
}

#[test]
fn a_wrong_or_missing_state_is_refused() {
    let s = state();
    let other = State::new(&[9u8; 32]).unwrap();
    // A state that differs in its last character.
    let truncated = &s.as_str()[..s.as_str().len().saturating_sub(1)];
    let wrong = format!("code=abc&state={truncated}");
    assert_eq!(check_redirect(&wrong, &s, None), Err(RedirectRefused::State));
    // A state of another value.
    assert_eq!(
        check_redirect(&format!("code=abc&state={}", other.as_str()), &s, None),
        Err(RedirectRefused::State)
    );
    // No state at all.
    assert_eq!(check_redirect("code=abc", &s, None), Err(RedirectRefused::State));
    // The state is checked even when there is an error.
    assert_eq!(
        check_redirect(&format!("error=access_denied&state={}", other.as_str()), &s, None),
        Err(RedirectRefused::State)
    );
}

#[test]
fn an_error_parameter_ends_the_flow() {
    let s = state();
    let result = check_redirect(
        &format!("error=access_denied&error_description=The+person+said+no&state={}", s.as_str()),
        &s,
        None,
    )
    .unwrap();
    assert_eq!(
        result,
        RedirectResult::Error {
            error: "access_denied".to_string(),
            // `+` is a space in the form encoding of RFC 6749 appendix B.
            description: Some("The person said no".to_string()),
        }
    );
    // Without a description.
    let result = check_redirect(&format!("error=server_error&state={}", s.as_str()), &s, None).unwrap();
    assert_eq!(
        result,
        RedirectResult::Error { error: "server_error".to_string(), description: None }
    );
}

#[test]
fn a_repeated_parameter_is_refused() {
    let s = state();
    let state = s.as_str();
    for query in [
        format!("code=a&code=b&state={state}"),
        format!("code=a&state={state}&state={state}"),
        format!("error=x&error=y&state={state}"),
    ] {
        assert_eq!(check_redirect(&query, &s, None), Err(RedirectRefused::Query), "{query}");
    }
}

#[test]
fn a_malformed_query_is_refused() {
    let s = state();
    let state = s.as_str();
    for query in [
        String::new(),
        format!("code=a&state={state}&"),
        format!("&code=a&state={state}"),
        format!("code=a&&state={state}"),
        format!("code=%&state={state}"),   // a bad percent
        format!("code=%2&state={state}"),  // a short percent
        format!("code=%GG&state={state}"), // non-hex percent
        format!("code=%FF&state={state}"), // not valid UTF-8
        format!("=a&state={state}"),       // an empty key
    ] {
        assert_eq!(check_redirect(&query, &s, None), Err(RedirectRefused::Query), "{query}");
    }
    // %C3%A9 is valid UTF-8 (é): a fine code.
    let result = check_redirect(&format!("code=%C3%A9&state={state}"), &s, None);
    assert_eq!(result, Ok(RedirectResult::Code("é".to_string())));
    // An over-long query.
    let long = format!("code={}&state={state}", "a".repeat(MAX_QUERY));
    assert_eq!(check_redirect(&long, &s, None), Err(RedirectRefused::Query));
    // An over-long value.
    let long = format!("code={}&state={state}", "a".repeat(MAX_PARAM + 1));
    assert_eq!(check_redirect(&long, &s, None), Err(RedirectRefused::Query));
}

#[test]
fn a_wrong_issuer_is_refused() {
    let s = state();
    let state = s.as_str();
    let issuer = "https://server.example.com/";
    // The right issuer is taken.
    let result = check_redirect(
        &format!("code=abc&state={state}&iss={}", percent_encode(issuer)),
        &s,
        Some(issuer),
    )
    .unwrap();
    assert_eq!(result, RedirectResult::Code("abc".to_string()));
    // A wrong issuer is refused.
    let wrong = "https://attacker.example.com/";
    assert_eq!(
        check_redirect(
            &format!("code=abc&state={state}&iss={}", percent_encode(wrong)),
            &s,
            Some(issuer),
        ),
        Err(RedirectRefused::Issuer)
    );
    // No expected issuer: any iss is accepted, and none needed.
    assert!(check_redirect(&format!("code=abc&state={state}&iss={}", percent_encode(wrong)), &s, None).is_ok());
    // An expected issuer has to be sent, with a code as with an error.
    for answer in ["code=abc", "error=access_denied"] {
        assert_eq!(
            check_redirect(&format!("{answer}&state={state}"), &s, Some(issuer)).err(),
            Some(RedirectRefused::Issuer)
        );
    }
    assert!(check_redirect(&format!("code=abc&state={state}"), &s, None).is_ok());
}

#[test]
fn a_redirect_without_a_code_or_an_error_is_refused() {
    let s = state();
    assert_eq!(
        check_redirect(&format!("state={}", s.as_str()), &s, None),
        Err(RedirectRefused::Missing)
    );
}

#[test]
fn the_code_request_body_carries_the_verifier() {
    let v = verifier();
    let body = code_request_body(
        "SplxlOBeZQQYbYS6WxSbIA",
        "9001",
        "https://client.example.com/cb",
        &v,
        None,
    )
    .unwrap();
    // RFC 6749 section 4.1.3, with the PKCE verifier of section 4.5.
    assert_eq!(
        body,
        format!(
            "grant_type=authorization_code&code=SplxlOBeZQQYbYS6WxSbIA&redirect_uri=https%3A%2F%2Fclient.example.com%2Fcb&client_id=9001&code_verifier={}",
            v.as_str()
        )
    );
    // With a client secret in the body.
    let body = code_request_body("code", "id", "https://c.example.com/cb", &v, Some("s e&cret")).unwrap();
    assert!(body.contains("client_secret=s%20e%26cret"), "{body}");
}

#[test]
fn the_revocation_request_body() {
    assert_eq!(revocation_request_body("a&b", "9001", None).unwrap(), "token=a%26b&client_id=9001");
    assert_eq!(revocation_request_body("token", "id", Some("s=1")).unwrap(), "token=token&client_id=id&client_secret=s%3D1");
    let long = "a".repeat(MAX_VALUE + 1);
    for (token, id, secret) in [(long.as_str(), "id", None), ("token", long.as_str(), None), ("token", "id", Some(long.as_str()))] {
        assert_eq!(revocation_request_body(token, id, secret), Err(Refused::TooLong));
    }
}

#[test]
fn the_refresh_request_body() {
    let body = refresh_request_body("a-refresh-token", "9001", None).unwrap();
    assert_eq!(
        body,
        "grant_type=refresh_token&refresh_token=a-refresh-token&client_id=9001"
    );
    let body = refresh_request_body("token", "id", Some("secret")).unwrap();
    assert!(body.contains("client_secret=secret"), "{body}");
}

#[test]
fn a_token_response_is_read_with_its_optional_members() {
    let body = r#"{
        "access_token": "an-access-token",
        "token_type": "example",
        "expires_in": 3600,
        "refresh_token": "a-refresh-token",
        "scope": "read",
        "id_token": "header.claims.signature"
    }"#;
    let token = parse_token_response(body).unwrap();
    assert_eq!(token.access_token, "an-access-token");
    assert_eq!(token.token_type, "example");
    assert_eq!(token.expires_in, Some(3600));
    assert_eq!(token.refresh_token.as_deref(), Some("a-refresh-token"));
    assert_eq!(token.scope.as_deref(), Some("read"));
    assert_eq!(token.id_token.as_deref(), Some("header.claims.signature"));
}

#[test]
fn a_token_response_with_only_the_required_members() {
    let token = parse_token_response(r#"{"access_token":"a","token_type":"bearer"}"#).unwrap();
    assert_eq!(token.access_token, "a");
    assert_eq!(token.token_type, "bearer");
    assert_eq!(token.expires_in, None);
    assert_eq!(token.refresh_token, None);
    assert_eq!(token.scope, None);
    assert_eq!(token.id_token, None);
}

#[test]
fn a_token_response_refuses_missing_and_wrongly_typed_members() {
    for body in [
        // Missing required members.
        "{}",
        r#"{"access_token":"a"}"#,
        r#"{"token_type":"bearer"}"#,
        // Wrong types for required members.
        r#"{"access_token":123,"token_type":"bearer"}"#,
        r#"{"access_token":"a","token_type":123}"#,
        r#"{"access_token":null,"token_type":"bearer"}"#,
        // Wrong types for the optional members.
        r#"{"access_token":"a","token_type":"b","expires_in":"3600"}"#,
        r#"{"access_token":"a","token_type":"b","expires_in":-1}"#,
        r#"{"access_token":"a","token_type":"b","expires_in":1.5}"#,
        r#"{"access_token":"a","token_type":"b","expires_in":null}"#,
        r#"{"access_token":"a","token_type":"b","refresh_token":123}"#,
        r#"{"access_token":"a","token_type":"b","scope":true}"#,
        r#"{"access_token":"a","token_type":"b","id_token":{}}"#,
    ] {
        assert_eq!(parse_token_response(body), Err(ReadRefused::Member), "{body}");
    }
    // Not JSON, or not an object: Json, not Member.
    for body in ["not json", "[1,2]", "\"string\""] {
        assert_eq!(parse_token_response(body), Err(ReadRefused::Json), "{body}");
    }
    // An over-long body.
    let long = format!("{}{}", r#"{"access_token":"a","token_type":"b","pad":""#, "x".repeat(MAX_BODY));
    assert_eq!(parse_token_response(&long), Err(ReadRefused::TooLong));
}

#[test]
fn an_error_response_is_read() {
    let body = r#"{
        "error": "invalid_request",
        "error_description": "The request is missing a required parameter.",
        "error_uri": "https://example.com/errors/invalid_request"
    }"#;
    let error = parse_error_response(body).unwrap();
    assert_eq!(error.error, "invalid_request");
    assert_eq!(error.description.as_deref(), Some("The request is missing a required parameter."));
    assert_eq!(error.uri.as_deref(), Some("https://example.com/errors/invalid_request"));
    // Only the required member.
    let error = parse_error_response(r#"{"error":"access_denied"}"#).unwrap();
    assert_eq!(error.error, "access_denied");
    assert_eq!(error.description, None);
    assert_eq!(error.uri, None);
}

#[test]
fn an_error_response_refuses_missing_and_wrongly_typed_members() {
    for body in [
        "{}",
        r#"{"error":123}"#,
        r#"{"error":null}"#,
        r#"{"error":"x","error_description":123}"#,
        r#"{"error":"x","error_uri":true}"#,
    ] {
        assert_eq!(parse_error_response(body), Err(ReadRefused::Member), "{body}");
    }
    for body in ["not json", "[1]", "\"string\""] {
        assert_eq!(parse_error_response(body), Err(ReadRefused::Json), "{body}");
    }
    let long = format!("{}{}", r#"{"error":"x","pad":""#, "y".repeat(MAX_BODY));
    assert_eq!(parse_error_response(&long), Err(ReadRefused::TooLong));
}

#[test]
fn secrets_are_never_printed_by_debug() {
    let v = verifier();
    let printed = format!("{:?}", v);
    assert_eq!(printed, "Verifier(hidden)");
    assert!(!printed.contains(v.as_str()));

    let s = state();
    let printed = format!("{:?}", s);
    assert_eq!(printed, "State(hidden)");
    assert!(!printed.contains(s.as_str()));

    let token = parse_token_response(
        r#"{"access_token":"secret-access","token_type":"bearer","refresh_token":"secret-refresh"}"#,
    )
    .unwrap();
    let printed = format!("{:?}", token);
    assert!(!printed.contains("secret-access"), "{printed}");
    assert!(!printed.contains("secret-refresh"), "{printed}");
    assert!(printed.contains("hidden"), "{printed}");
    assert!(printed.contains("bearer"), "{printed}");
}

#[test]
fn the_verifier_and_state_are_distinct_for_distinct_random() {
    let a = Verifier::new(&[1u8; 32]).unwrap();
    let b = Verifier::new(&[2u8; 32]).unwrap();
    assert_ne!(a.as_str(), b.as_str());
    assert_ne!(a.challenge_s256(), b.challenge_s256());
    let sa = State::new(&[1u8; 32]).unwrap();
    let sb = State::new(&[2u8; 32]).unwrap();
    assert_ne!(sa.as_str(), sb.as_str());
}

#[test]
fn reusing_one_random_buffer_makes_the_state_the_verifier() {
    // Both constructors are the base64url of the random bytes they are
    // given, so one buffer passed to both makes the state equal to the
    // verifier. `authorization_url` writes the state into the URL the
    // browser sees, which would disclose the verifier (RFC 7636 keeps it
    // secret): the caller fills a separate buffer for each, as the
    // README example does.
    let random = random32();
    let v = Verifier::new(&random).unwrap();
    let s = State::new(&random).unwrap();
    assert_eq!(v.as_str(), s.as_str());
    // With a separate buffer for the state they differ, and the
    // verifier itself never appears in the authorization URL, only its
    // S256 challenge.
    let s = State::new(&[9u8; 32]).unwrap();
    assert_ne!(v.as_str(), s.as_str());
    let url = authorization_url(
        "https://server.example.com/authorize",
        &AuthorizationRequest {
            client_id: "client",
            redirect_uri: "https://client.example.com/cb",
            scope: None,
            state: &s,
            verifier: &v,
            resource: None,
            nonce: None,
            extra: &[],
        },
    )
    .unwrap();
    let state_param = format!("state={}", s.as_str());
    assert!(url.contains(state_param.as_str()), "{url}");
    assert!(!url.contains(v.as_str()), "{url}");
}

#[test]
fn a_state_refuses_short_and_long_random() {
    for len in [0, 1, MIN_RANDOM - 1] {
        assert_eq!(State::new(&vec![7u8; len]).unwrap_err(), Refused::Random, "{len} bytes");
    }
    assert_eq!(State::new(&vec![7u8; MAX_RANDOM + 1]).unwrap_err(), Refused::Random);
    assert_eq!(State::new(&vec![7u8; 1024]).unwrap_err(), Refused::Random);
    assert!(State::new(&[7u8; MIN_RANDOM]).is_ok());
    assert!(State::new(&[7u8; MAX_RANDOM]).is_ok());
}

#[test]
fn a_request_refuses_an_over_long_value() {
    let v = verifier();
    let s = state();
    let long = "x".repeat(MAX_VALUE + 1);
    // The authorization URL.
    let request = |client_id: &str| {
        authorization_url(
            "https://server.example.com/authorize",
            &AuthorizationRequest {
                client_id,
                redirect_uri: "https://client.example.com/cb",
                scope: None,
                state: &s,
                verifier: &v,
                resource: None,
                nonce: None,
                extra: &[],
            },
        )
    };
    assert_eq!(request(&long), Err(Refused::TooLong));
    assert!(request(&"x".repeat(MAX_VALUE)).is_ok());
    // The code request body.
    assert_eq!(
        code_request_body(&long, "id", "https://c.example.com/cb", &v, None),
        Err(Refused::TooLong)
    );
    assert_eq!(
        code_request_body("code", &long, "https://c.example.com/cb", &v, None),
        Err(Refused::TooLong)
    );
    // The refresh request body.
    assert_eq!(refresh_request_body(&long, "id", None), Err(Refused::TooLong));
    assert_eq!(refresh_request_body("token", &long, None), Err(Refused::TooLong));
}

#[test]
fn a_nonce_is_sent_only_when_given() {
    let (v, s) = (verifier(), state());
    let nonce = Nonce::new(&[9; 32]).unwrap();
    let url = |nonce| {
        let request = AuthorizationRequest {
            client_id: "client",
            redirect_uri: "https://client.example.com/cb",
            scope: Some("openid email"),
            state: &s,
            verifier: &v,
            resource: None,
            nonce,
            extra: &[],
        };
        authorization_url("https://server.example.com/authorize", &request).unwrap()
    };
    assert!(url(Some(&nonce)).ends_with(&format!("&nonce={}", nonce.as_str())));
    assert!(!url(None).contains("nonce"));
}

#[test]
fn a_nonce_refuses_short_and_long_random() {
    for length in [0, MIN_RANDOM - 1, MAX_RANDOM + 1] {
        assert!(matches!(Nonce::new(&vec![1; length]), Err(Refused::Random)), "{length}");
    }
    assert!(Nonce::new(&[1; MIN_RANDOM]).is_ok());
    assert!(Nonce::new(&[1; MAX_RANDOM]).is_ok());
}

#[test]
fn debug_prints_neither_the_nonce_nor_the_id_token() {
    let nonce = Nonce::new(&[9; 32]).unwrap();
    assert_eq!(format!("{nonce:?}"), "Nonce(hidden)");
    let token =
        parse_token_response(r#"{"access_token":"a","token_type":"b","id_token":"SEEN.id.token"}"#).unwrap();
    let shown = format!("{token:?}");
    assert!(!shown.contains("SEEN") && shown.contains("id_token: \"hidden\""), "{shown}");
}

#[test]
fn basic_authorization_encodes_both_parts_and_then_the_pair() {
    // RFC 6749 section 2.3.1.
    assert_eq!(basic_authorization("s6BhdRkqt3", "gX1fBat3bV").unwrap(), "Basic czZCaGRSa3F0MzpnWDFmQmF0M2JW");
    // "a%3Ab:c%20d", "a:%3E" and "a:%3F%3F": each length of padding.
    assert_eq!(basic_authorization("a:b", "c d").unwrap(), "Basic YSUzQWI6YyUyMGQ=");
    assert_eq!(basic_authorization("a", ">").unwrap(), "Basic YTolM0U=");
    assert_eq!(basic_authorization("a", "??").unwrap(), "Basic YTolM0YlM0Y=");
    assert_eq!(basic_authorization("", "").unwrap(), "Basic Og==");
    // The standard alphabet of base64, not the one for addresses.
    assert_eq!(basic_authorization("a", "~~~").unwrap(), "Basic YTp+fn4=");
    let long = "x".repeat(MAX_VALUE + 1);
    assert_eq!(basic_authorization(&long, "s"), Err(Refused::TooLong));
    assert_eq!(basic_authorization("a", &long), Err(Refused::TooLong));
}

#[test]
fn an_extra_parameter_is_encoded_and_takes_no_name_of_the_request() {
    let (v, s) = (verifier(), state());
    let url = |extra: &[(&str, &str)]| {
        let request = AuthorizationRequest {
            client_id: "client",
            redirect_uri: "https://client.example.com/cb",
            scope: None,
            state: &s,
            verifier: &v,
            resource: None,
            nonce: None,
            extra,
        };
        authorization_url("https://server.example.com/authorize", &request)
    };
    let two = url(&[("response_mode", "form_post"), ("a&b", "c=d&state=e")]).unwrap();
    assert!(two.ends_with("&response_mode=form_post&a%26b=c%3Dd%26state%3De"), "{two}");
    for name in ["response_type", "client_id", "redirect_uri", "scope", "state", "code_challenge", "code_challenge_method", "resource", "nonce"] {
        assert_eq!(url(&[(name, "x")]), Err(Refused::Parameter), "{name}");
    }
    assert_eq!(url(&[("prompt", "a"), ("prompt", "b")]), Err(Refused::Parameter));
    let long = "x".repeat(MAX_VALUE + 1);
    assert_eq!(url(&[("prompt", &long)]), Err(Refused::TooLong));
    assert_eq!(url(&[(&long, "x")]), Err(Refused::TooLong));
}

#[test]
fn another_parameter_of_the_redirect_is_read_like_the_rest() {
    let read = |query| redirect_parameter(query, "user");
    assert_eq!(read("code=a&user=%7B%22b%22%3A+1%7D").as_deref(), Some(r#"{"b": 1}"#));
    for none in ["code=a", "", "user=a&user=b", "user=%zz", "other=user"] {
        assert_eq!(read(none), None, "{none}");
    }
}
