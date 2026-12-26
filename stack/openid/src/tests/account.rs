// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Sign-ins with the settings of GitHub and Discord, whose addresses are changed to the provider on loopback. The
//! answers are those that each provider's pages showed on 23 December 2026, with other people and tokens in them:
//! nobody signed in at the real ones.

use super::*;

/// <https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/authorizing-oauth-apps>
const GITHUB_TOKENS: &str = r#"{"access_token":"an access token","scope":"user:email","token_type":"bearer"}"#;
/// <https://docs.github.com/en/rest/users/users#get-the-authenticated-user>
const GITHUB_PERSON: &str = r#"{"login":"ada","id":583231,"node_id":"MDQ6VXNlcjE=","type":"User","site_admin":false,"name":"Ada L.","company":null,"blog":"","location":null,"email":"public@example.com","hireable":null,"bio":null,"public_repos":8,"followers":0,"created_at":"2011-01-25T18:44:36Z"}"#;
/// <https://docs.github.com/en/rest/users/emails>
const GITHUB_EMAILS: &str = r#"[{"email":"old@example.com","primary":false,"verified":true,"visibility":null},{"email":"ada@example.com","primary":true,"verified":true,"visibility":"private"}]"#;
/// <https://docs.discord.com/developers/topics/oauth2>
const DISCORD_TOKENS: &str = r#"{"access_token":"an access token","token_type":"Bearer","expires_in":604800,"refresh_token":"refresh & 0","scope":"identify email"}"#;
/// <https://docs.discord.com/developers/resources/user>
const DISCORD_PERSON: &str = r#"{"id":"80351110224678912","username":"nelly","global_name":"Nelly B.","discriminator":"0","avatar":null,"verified":true,"email":"nelly@example.com","flags":64,"premium_type":0,"public_flags":64}"#;

fn on_loopback(provider: &Provider, mut sign_in: AccountSignIn) -> AccountSignIn {
    let at = &provider.inside.issuer;
    sign_in.flow.document.authorization_endpoint = format!("{at}/authorize");
    sign_in.flow.document.token_endpoint = format!("{at}/token");
    sign_in.url = format!("{at}/userinfo");
    sign_in.emails = sign_in.emails.map(|_| format!("{at}/emails"));
    sign_in.flow.document.revocation_endpoint = sign_in.flow.document.revocation_endpoint.map(|_| format!("{at}/revoke"));
    sign_in
}

fn github() -> (Provider, AccountSignIn) {
    let provider = Provider::new();
    provider.set(|b| (b.scope, b.tokens, b.person, b.emails) = ("user:email", Some(GITHUB_TOKENS), (200, GITHUB_PERSON), (200, GITHUB_EMAILS)));
    let sign_in = on_loopback(&provider, AccountSignIn::github(CLIENT, SECRET, BACK, certificates::roots(1)));
    (provider, sign_in)
}

fn discord() -> (Provider, AccountSignIn) {
    let provider = Provider::new();
    provider.set(|b| (b.scope, b.tokens, b.person) = ("identify email", Some(DISCORD_TOKENS), (200, DISCORD_PERSON)));
    let sign_in = on_loopback(&provider, AccountSignIn::discord(CLIENT, SECRET, BACK, certificates::roots(1)));
    (provider, sign_in)
}

/// Starts a sign-in: the query that a person who agrees brings back, and the browser's cookie.
fn agreed(provider: &Provider, sign_in: &AccountSignIn) -> (String, String) {
    let answer = sign_in.start(&request(None, &[]), NOW).unwrap();
    let cookie = header(&answer, "Set-Cookie").split(';').next().unwrap().to_string();
    let named = if sign_in.provider == "Discord" { "&iss=https%3A%2F%2Fdiscord.com" } else { "" };
    (provider.agree(header(&answer, "Location")) + named, cookie)
}

fn signed_in(provider: &Provider, sign_in: &AccountSignIn) -> Result<Account, Error> {
    let (back, cookie) = agreed(provider, sign_in);
    sign_in.finish(&request(Some(&back), &[&cookie]), NOW + 60)
}

fn no(result: Result<Account, Error>) -> Error {
    result.expect_err("signed in")
}

#[test]
fn a_person_signs_in_with_github() {
    let (provider, sign_in) = github();
    let person = signed_in(&provider, &sign_in).unwrap();
    assert_eq!((person.provider, person.id.as_str()), ("GitHub", "583231"));
    // The address in the profile is there because it is public. The primary one is asked for.
    assert_eq!(sign_in.profile(&person), Ok(told(Some("Ada L."), Some("ada@example.com"), Some(true))));
    // GitHub's API refuses a request that does not say who asks.
    assert_eq!(*lock(&provider.inside.agents), vec![Some("rattle-openid".to_string()); 3]);
    // The secret went in the form.
    let requests = lock(&provider.inside.token_requests);
    assert_eq!((requests[0].0.as_deref(), field(&requests[0].1, "client_secret").as_deref()), (None, Some(SECRET)));
}

#[test]
fn a_person_signs_in_with_discord() {
    let (provider, sign_in) = discord();
    let person = signed_in(&provider, &sign_in).unwrap();
    assert_eq!((person.provider, person.id.as_str()), ("Discord", "80351110224678912"));
    assert_eq!(sign_in.profile(&person), Ok(told(Some("Nelly B."), Some("nelly@example.com"), Some(true))));
    // One request for the token and one for the person: the address came with the id.
    let agents = lock(&provider.inside.agents);
    assert_eq!(agents.len(), 2);
    assert!(agents.iter().flatten().filter(|agent| agent.starts_with("DiscordBot (https://")).count() == 2, "{agents:?}");
}

#[test]
fn the_settings_are_those_of_the_providers_pages() {
    let github = AccountSignIn::github(CLIENT, SECRET, BACK, certificates::roots(1));
    assert_eq!(
        (github.flow.document.authorization_endpoint.as_str(), github.flow.document.token_endpoint.as_str(), github.url.as_str(), github.emails.as_deref()),
        ("https://github.com/login/oauth/authorize", "https://github.com/login/oauth/access_token", "https://api.github.com/user", Some("https://api.github.com/user/emails?per_page=100"))
    );
    let discord = AccountSignIn::discord(CLIENT, SECRET, BACK, certificates::roots(1));
    assert_eq!(
        (discord.flow.document.authorization_endpoint.as_str(), discord.flow.document.token_endpoint.as_str(), discord.url.as_str(), discord.flow.document.revocation_endpoint.as_deref()),
        ("https://discord.com/oauth2/authorize", "https://discord.com/api/oauth2/token", "https://discord.com/api/v10/users/@me", Some("https://discord.com/api/oauth2/token/revoke"))
    );
}

#[test]
fn a_wrong_state_another_browser_and_a_second_use_are_refused() {
    let (provider, sign_in) = github();
    let (back, cookie) = agreed(&provider, &sign_in);
    let (_, other) = agreed(&provider, &sign_in);
    let finish = |query: &str, cookie: &str| sign_in.finish(&request(Some(query), &[cookie]), NOW);
    let wrong = back.replace("state=", "state=x");
    assert_eq!(no(finish(&wrong, &cookie)), Error::NotStarted);
    assert_eq!(no(finish(&back, &other)), Error::NotStarted);
    assert_eq!(provider.token_requests(), 0);
    finish(&back, &cookie).unwrap();
    assert_eq!(no(finish(&back, &cookie)), Error::NotStarted);
}

#[test]
fn discord_has_to_name_itself_in_the_address() {
    let (provider, sign_in) = discord();
    for iss in ["", "&iss=https%3A%2F%2Fdiscord.example"] {
        let (back, cookie) = agreed(&provider, &sign_in);
        let back = format!("{}{iss}", back.split("&iss=").next().unwrap());
        let refused = no(sign_in.finish(&request(Some(&back), &[&cookie]), NOW));
        assert_eq!(refused, Error::Redirect(oauth::RedirectRefused::Issuer), "{iss}");
    }
    assert_eq!(provider.token_requests(), 0);
}

#[test]
fn a_person_or_a_provider_that_says_no_is_told_apart() {
    let (provider, sign_in) = github();
    let (back, cookie) = agreed(&provider, &sign_in);
    let state = &back[back.find("state=").unwrap()..];
    let denied = sign_in.finish(&request(Some(&format!("error=access_denied&{state}")), &[&cookie]), NOW);
    assert_eq!(no(denied), Error::Denied("access_denied".into()));
    // <https://docs.github.com/en/apps/oauth-apps/maintaining-oauth-apps/troubleshooting-oauth-app-access-token-request-errors>
    // GitHub answers so with a 200. An access token beside it changes nothing.
    for text in [
        r#"{"error":"bad_verification_code","error_description":"The code passed is incorrect or expired.","error_uri":"/apps"}"#,
        r#"{"error":"bad_verification_code","access_token":"an access token","token_type":"bearer"}"#,
    ] {
        provider.set(|b| b.token = Some((200, text)));
        assert_eq!(no(signed_in(&provider, &sign_in)), Error::TokenDenied("bad_verification_code".into()));
    }
    provider.set(|b| b.token = Some((500, "")));
    assert_eq!(no(signed_in(&provider, &sign_in)), Error::Status(500));
}

#[test]
fn an_answer_that_names_nobody_signs_nobody_in() {
    let (provider, sign_in) = github();
    for text in [
        "", "[]", "583231", r#"{"login":"ada"}"#, r#"{"id":null}"#, r#"{"id":0}"#, r#"{"id":-1}"#, r#"{"id":1.5}"#, r#"{"id":""}"#,
        r#"{"id":true}"#, r#"{"id":9007199254740993}"#, r#"{"data":{"id":583231}}"#, r#"{"id":1,"id":2}"#,
    ] {
        provider.set(|b| b.person = (200, text));
        assert_eq!(no(signed_in(&provider, &sign_in)), Error::Profile, "{text}");
    }
    // The body of a refusal is not read, whatever it says.
    for status in [201, 302, 401, 403] {
        provider.set(|b| b.person = (status, GITHUB_PERSON));
        assert_eq!(no(signed_in(&provider, &sign_in)), Error::Status(status));
    }
}

#[test]
fn a_name_may_be_missing_and_the_user_name_stands_in() {
    let (provider, sign_in) = github();
    let name = |text| {
        provider.set(|b| b.person = (200, text));
        sign_in.profile(&signed_in(&provider, &sign_in).unwrap()).unwrap().name
    };
    assert_eq!(name(r#"{"id":1,"login":"ada","name":null}"#).as_deref(), Some("ada"));
    assert_eq!(name(r#"{"id":1,"login":"ada","name":""}"#).as_deref(), Some("ada"));
    assert_eq!(name(r#"{"id":1}"#), None);
    let (provider, sign_in) = discord();
    provider.set(|b| b.person = (200, r#"{"id":"1","username":"nelly","global_name":null,"email":null,"verified":true}"#));
    assert_eq!(sign_in.profile(&signed_in(&provider, &sign_in).unwrap()), Ok(told(Some("nelly"), None, None)));
    provider.set(|b| b.person = (200, r#"{"id":"1","username":"nelly","email":"new@example.com","verified":false}"#));
    assert_eq!(sign_in.profile(&signed_in(&provider, &sign_in).unwrap()), Ok(told(Some("nelly"), Some("new@example.com"), Some(false))));
}

#[test]
fn only_the_primary_address_counts_with_its_own_word() {
    let (provider, sign_in) = github();
    let person = signed_in(&provider, &sign_in).unwrap();
    let address = |text| {
        provider.set(|b| b.emails = (200, text));
        sign_in.profile(&person)
    };
    let ada = |email, verified| Ok(told(Some("Ada L."), email, verified));
    let unchecked = r#"[{"email":"old@example.com","primary":false,"verified":true},{"email":"ada@example.com","primary":true,"verified":false}]"#;
    assert_eq!(address(unchecked), ada(Some("ada@example.com"), Some(false)));
    assert_eq!(address(r#"[{"email":"old@example.com","primary":false,"verified":true}]"#), ada(None, None));
    assert_eq!(address("[]"), ada(None, None));
    assert_eq!(address(r#"{"message":"Not Found"}"#), Err(Error::Profile));
    // The person took the scope away: they are signed in, and the address stays unknown.
    provider.set(|b| b.emails = (404, r#"{"message":"Not Found"}"#));
    assert_eq!(sign_in.profile(&person), Err(Error::Status(404)));
}

#[test]
fn an_account_renews_and_gives_back_where_the_provider_offers_it() {
    let (provider, sign_in) = discord();
    let stored = provider.inside.new_refresh_token();
    let token = sign_in.renew(&stored, NOW).unwrap();
    assert_eq!((token.access_token.as_str(), token.refresh_token.as_deref()), ("a newer one", Some(stored.as_str())));
    sign_in.revoke(&stored, NOW).unwrap();
    assert_eq!(sign_in.renew(&stored, NOW).err(), Some(Error::TokenDenied("invalid_grant".into())));
    let (_provider, sign_in) = github();
    assert_eq!(sign_in.revoke("an access token", NOW), Err(Error::NotOffered));
}

#[test]
fn a_token_goes_to_the_provider_that_gave_it_only() {
    let (there, discord) = discord();
    let person = signed_in(&there, &discord).unwrap();
    let (here, github) = github();
    assert!(matches!(github.profile(&person), Err(Error::Settings(_))));
    assert!(lock(&here.inside.agents).is_empty());
}

#[test]
fn an_account_shows_no_secret() {
    let (provider, sign_in) = github();
    let shown = format!("{:?}", signed_in(&provider, &sign_in).unwrap());
    for secret in ["an access token", "Ada", "public@example.com"] {
        assert!(!shown.contains(secret), "{shown}");
    }
}
