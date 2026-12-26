// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Sign-ins with Apple's settings: its document as published on 23 December 2026, with the addresses changed to the
//! provider on loopback, which checks the client secret with the app's public key as Apple does. The tokens and the
//! forms are made here, in the form that Apple's pages describe: nobody signed in at the real one.

use super::known::{connect, provider, ISS};
use super::*;
use json::Value;

/// <https://appleid.apple.com/.well-known/openid-configuration>
const APPLE: &str = r#"{"issuer":"{at}","authorization_endpoint":"{at}/authorize","token_endpoint":"{at}/token","revocation_endpoint":"{at}/revoke","jwks_uri":"{at}/jwks","response_types_supported":["code"],"response_modes_supported":["query","fragment","form_post"],"subject_types_supported":["pairwise"],"id_token_signing_alg_values_supported":["RS256"],"scopes_supported":["openid","email","name"],"token_endpoint_auth_methods_supported":["client_secret_post"],"claims_supported":["aud","email","email_verified","exp","iat","is_private_email","iss","nonce","nonce_supported","real_user_status","sub","transfer_sub"]}"#;
const HOST: &str = "https://appleid.apple.com";
const TEAM: &str = "TEAM456789";
const KEY: &str = "KEY3456789";
const LATER: u64 = NOW + 86_400;
/// What Apple puts in the form at a person's first sign-in, before encoding.
const USER: &str = r#"{"name":{"firstName":"Ada","lastName":"L."},"email":"eve@example.com"}"#;

fn part(text: &str) -> Value {
    json::decode(std::str::from_utf8(&base64url::decode(text).unwrap()).unwrap()).unwrap()
}

/// Reads a client secret and checks its signature: the header and the claims.
fn opened(secret: &str) -> Option<(Value, Value)> {
    let (input, signature) = secret.rsplit_once('.')?;
    let (header, claims) = input.split_once('.')?;
    let signature = crypto::p256::Signature::from_bytes(&base64url::decode(signature).ok()?.try_into().ok()?).ok()?;
    certificates::key(5).verifying_key().verify(input.as_bytes(), &signature).ok()?;
    Some((part(header), part(claims)))
}

/// What Apple checks of a secret, at either time that these tests use.
fn is_good(at: &str, secret: &str) -> bool {
    let Some((header, claims)) = opened(secret) else { return false };
    let text = |value: &Value, name: &str| value.get(name).and_then(Value::as_str).map(str::to_string);
    let time = |name: &str| claims.get(name).and_then(Value::as_f64).unwrap() as u64;
    let (from, to) = (time("iat"), time("exp"));
    [text(&header, "alg"), text(&header, "kid")] == [Some("ES256".into()), Some(KEY.into())]
        && [text(&claims, "iss"), text(&claims, "sub"), text(&claims, "aud")] == [Some(TEAM.into()), Some(CLIENT.into()), Some(at.into())]
        && [NOW, LATER].contains(&from)
        && to > from
        && to - from <= 15_777_000
}

fn apple() -> (Provider, SignIn) {
    let provider = provider(APPLE, "openid name email");
    provider.set(|b| b.secret = is_good);
    let key = AppleKey::new(TEAM, KEY, &certificates::p8(5)).unwrap();
    let sign_in = connect(&provider, App::apple(CLIENT, key, BACK), HOST).unwrap();
    (provider, sign_in)
}

/// The browser's POST from Apple's page.
fn post(cookies: &[&str]) -> Request {
    Request { method: "POST".to_string(), ..request(None, cookies) }
}

fn encoded(text: &str) -> String {
    text.bytes().map(|b| format!("%{b:02X}")).collect()
}

/// A whole sign-in whose form has `more` at its end.
fn back(provider: &Provider, sign_in: &SignIn, more: &str) -> Result<SignedIn, Error> {
    let (address, cookie) = started(sign_in, &[], NOW);
    sign_in.finish(&post(&[&cookie]), (provider.agree(&address) + more).as_bytes(), NOW)
}

#[test]
fn a_person_signs_in_and_comes_back_in_a_form() {
    let (provider, sign_in) = apple();
    let answer = sign_in.start(&request(None, &[]), NOW).unwrap();
    let set = header(&answer, "Set-Cookie");
    assert!(set.starts_with("__Host-openid-form=") && set.contains("; Secure") && set.contains("; HttpOnly") && set.contains("; SameSite=None"), "{set}");
    let address = header(&answer, "Location");
    assert_eq!(field(address, "response_mode").as_deref(), Some("form_post"));
    let cookie = set.split(';').next().unwrap();
    let form = provider.agree(address);
    // The same in the address is not read, and uses nothing up.
    assert_eq!(refused(sign_in.finish(&request(Some(&form), &[cookie]), b"", NOW)), Error::NotStarted);
    let person = sign_in.finish(&post(&[cookie]), form.as_bytes(), NOW).unwrap();
    assert_eq!((person.id.issuer(), person.id.subject()), (provider.inside.issuer.as_str(), "24400320"));
    assert_eq!(refused(sign_in.finish(&post(&[cookie]), form.as_bytes(), NOW)), Error::NotStarted);
}

#[test]
fn a_form_from_another_browser_or_with_a_wrong_state_is_refused() {
    let (provider, sign_in) = apple();
    let (address, cookie) = started(&sign_in, &[], NOW);
    let (_, other) = started(&sign_in, &[], NOW);
    let form = provider.agree(&address);
    let lax = cookie.replace("__Host-openid-form=", "__Host-openid=");
    for (cookies, body) in [
        (vec![], form.clone()),
        (vec![other.as_str()], form.clone()),
        (vec![lax.as_str()], form.clone()),
        (vec![cookie.as_str()], form.replace("state=", "state=A")),
        (vec![cookie.as_str()], String::new()),
    ] {
        assert_eq!(refused(sign_in.finish(&post(&cookies), body.as_bytes(), NOW)), Error::NotStarted, "{cookies:?} {body}");
    }
    assert_eq!(refused(sign_in.finish(&post(&[&cookie]), b"\xff", NOW)), Error::NotStarted);
    assert_eq!(provider.token_requests(), 0);
    sign_in.finish(&post(&[&cookie]), form.as_bytes(), NOW).unwrap();
    // The person pressed Cancel.
    let (address, cookie) = started(&sign_in, &[], NOW);
    let state = field(&address, "state").unwrap();
    let cancelled = sign_in.finish(&post(&[&cookie]), format!("error=user_cancelled_authorize&state={state}").as_bytes(), NOW);
    assert_eq!(refused(cancelled), Error::Denied("user_cancelled_authorize".into()));
}

#[test]
fn a_changed_answer_of_apple_is_refused() {
    let (provider, sign_in) = apple();
    for (old, new, why) in [
        (r#""aud":"the app""#, r#""aud":"another app""#, Failure::Audience),
        (ISS, r#""iss":"https://appleid.apple.com.example""#, Failure::Issuer),
        (r#""nonce":""#, r#""nonce":"x"#, Failure::Nonce),
    ] {
        provider.set(|b| b.claims = (old, new));
        assert_eq!(refused(back(&provider, &sign_in, "")), Error::IdToken(why), "{new}");
    }
}

#[test]
fn the_name_comes_once_from_the_form_and_the_address_never_does() {
    let (provider, sign_in) = apple();
    let user = format!("&user={}", encoded(USER));
    let person = back(&provider, &sign_in, &user).unwrap();
    assert_eq!(sign_in.profile(&person), Ok(told(Some("Ada L."), None, None)));
    assert!(!format!("{person:?}").contains("Ada"));
    provider.set(|b| b.claims = ("\"sub\":", r#""email":"ada@example.com","email_verified":"true","sub":"#));
    let person = back(&provider, &sign_in, &user).unwrap();
    assert_eq!(sign_in.profile(&person), Ok(told(Some("Ada L."), Some("ada@example.com"), Some(true))));
    // From the second time on there is no such field.
    let person = back(&provider, &sign_in, "").unwrap();
    assert_eq!(sign_in.profile(&person), Ok(told(None, Some("ada@example.com"), Some(true))));
    // What the provider signed goes first.
    provider.set(|b| b.claims = ("\"sub\":", r#""name":"Signed","sub":"#));
    let person = back(&provider, &sign_in, &user).unwrap();
    assert_eq!(sign_in.profile(&person), Ok(told(Some("Signed"), None, None)));
}

#[test]
fn the_name_that_a_profile_address_tells_goes_before_the_one_in_the_form() {
    let provider = Provider::new();
    provider.set(|b| b.document = OFFERS);
    let app = App { extra: &[("response_mode", "form_post")], ..provider.app() };
    let sign_in = SignIn::connect(app, certificates::roots(1), NOW).unwrap();
    let person = back(&provider, &sign_in, &format!("&user={}", encoded(USER))).unwrap();
    assert_eq!(sign_in.profile(&person), Ok(told(Some("Ada L."), None, None)));
    provider.set(|b| b.person = (200, r#"{"sub":"24400320","name":"Told"}"#));
    assert_eq!(sign_in.profile(&person), Ok(told(Some("Told"), None, None)));
}

#[test]
fn a_name_in_the_address_is_not_read_for_other_providers() {
    let provider = Provider::new();
    let sign_in = provider.connect().unwrap();
    let (address, cookie) = started(&sign_in, &[], NOW);
    let query = format!("{}&user={}", provider.agree(&address), encoded(USER));
    let person = sign_in.finish(&request(Some(&query), &[&cookie]), b"", NOW).unwrap();
    assert_eq!(sign_in.profile(&person), Ok(told(None, None, None)));
}

#[test]
fn a_name_may_have_one_part_or_be_missing() {
    for (user, name) in [
        (USER, Some("Ada L.")),
        (r#"{"name":{"firstName":"Ada"}}"#, Some("Ada")),
        (r#"{"name":{"firstName":" ","lastName":" L. "}}"#, Some("L.")),
        (r#"{"name":{"firstName":1,"lastName":""}}"#, None),
        (r#"{"name":"Ada"}"#, None),
        (r#"{"email":"ada@example.com"}"#, None),
        ("[]", None),
        ("{", None),
    ] {
        assert_eq!(crate::apple::name(user).as_deref(), name, "{user}");
    }
}

#[test]
fn a_renewal_and_a_return_make_a_new_secret_each_time() {
    let (provider, sign_in) = apple();
    let refresh = back(&provider, &sign_in, "").unwrap().token.refresh_token.unwrap();
    sign_in.renew(&refresh, LATER).unwrap();
    sign_in.revoke(&refresh, LATER).unwrap();
    assert_eq!(sign_in.renew(&refresh, LATER), Err(Error::TokenDenied("invalid_grant".into())));
    let times: Vec<f64> = lock(&provider.inside.token_requests).iter().map(|(_, body)| {
        let (_, claims) = opened(&field(body, "client_secret").unwrap()).unwrap();
        claims.get("iat").and_then(Value::as_f64).unwrap()
    }).collect();
    assert_eq!(times, [NOW, LATER, LATER].map(|time| time as f64));
}

#[test]
fn the_secret_is_short_lived_and_cannot_be_talked_into_other_claims() {
    let key = AppleKey::new(TEAM, KEY, &certificates::p8(5)).unwrap();
    let odd = r#"x","iss":"other"#;
    let (header, claims) = opened(&key.secret(odd, HOST, NOW)).unwrap();
    assert_eq!(header, json::decode(r#"{"alg":"ES256","kid":"KEY3456789"}"#).unwrap());
    assert_eq!(claims.get("sub").and_then(Value::as_str), Some(odd));
    assert_eq!(claims.get("iss").and_then(Value::as_str), Some(TEAM));
    assert_eq!(claims.get("aud").and_then(Value::as_str), Some(HOST));
    assert_eq!(claims.get("exp").and_then(Value::as_f64), Some((NOW + 300) as f64));
}

#[test]
fn a_key_that_cannot_be_apples_is_refused_and_a_good_one_is_not_shown() {
    let pem = certificates::p8(5);
    for (team, id, pem) in [("", KEY, pem.as_str()), (TEAM, "KEY345678", pem.as_str()), (TEAM, "KEY\"456789", pem.as_str()), (TEAM, KEY, "a key")] {
        assert!(matches!(AppleKey::new(team, id, pem), Err(Error::Settings(_))), "{team} {id}");
    }
    let app = App::apple(CLIENT, AppleKey::new(TEAM, KEY, &pem).unwrap(), BACK);
    assert_eq!((app.issuer.as_str(), app.scope.as_str(), app.client_id.as_str(), app.redirect_uri.as_str()), (HOST, "openid name email", CLIENT, BACK));
    let shown = format!("{app:?} {:?} {:?}", app.client_secret, AppleKey::new(TEAM, KEY, &pem));
    assert!(!shown.contains(KEY) && !shown.contains(TEAM), "{shown}");
}
