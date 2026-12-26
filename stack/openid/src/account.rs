// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Sign-in at a provider that gives no ID token: GitHub and Discord. The provider is asked who holds the access token.
//!
//! Owns: what these providers want in a request and where their answers keep the id, the name and the address.
//! Never absorbs: the steps up to the access token, which are `Flow`'s and the same for every provider.
//!
//! Nothing here takes an access token from outside. One that a browser or a phone hands in may have been given to
//! another app, whose owner could then sign in here as that person.

use crate::{App, Back, Error, Flow, Profile, Secret, TokenIssuer, MAX_WAITING, TIMEOUT};
use crate::waiting::Waiting;
use auth::discovery::Document;
use auth::oauth::Token;
use auth::providers::{self, Identity, Provider, DISCORD, GITHUB};
use client::{Options, Roots};
use json::Value;
use std::sync::Arc;

const GITHUB_PERSON: providers::Profile = person(&GITHUB);
const DISCORD_PERSON: providers::Profile = person(&DISCORD);

/// Where this provider tells who holds a token. For constants only: a wrong provider does not build.
const fn person(provider: &Provider) -> providers::Profile {
    match provider.identity {
        Identity::Profile(person) => person,
        Identity::IdToken { .. } => panic!("this provider gives an ID token: use SignIn"),
    }
}

/// Somebody who signed in at a provider without ID tokens.
#[derive(Clone, Debug)]
pub struct Account {
    /// The provider's name, such as "GitHub".
    pub provider: &'static str,
    /// The provider's id for the person. Find the account by `provider` and `id` together, never by the email address
    /// or the name: both can change hands.
    pub id: String,
    /// The tokens for the provider's own services. They are secrets.
    pub token: Token,
    /// What came along with the id.
    told: Profile,
}

/// Sign-in at GitHub or Discord. Make one at start and share it between the threads.
pub struct AccountSignIn {
    pub(crate) flow: Flow,
    pub(crate) provider: &'static str,
    /// Where the id is asked for, and its place in the answer.
    pub(crate) url: String,
    person: providers::Profile,
    /// The members that may hold the name, the best first.
    names: [&'static str; 2],
    /// Where the addresses are, when they do not come along with the id.
    pub(crate) emails: Option<String>,
}

impl AccountSignIn {
    /// Sign in with GitHub, for an OAuth app. `roots` are the certificates to trust for `https`.
    pub fn github(client_id: &str, client_secret: &str, redirect_uri: &str, roots: Arc<Roots>) -> AccountSignIn {
        AccountSignIn {
            names: ["name", "login"],
            // The profile shows an address only when it is public, and does not say whether it was checked.
            emails: Some("https://api.github.com/user/emails?per_page=100".to_string()),
            ..account(&GITHUB, GITHUB_PERSON, "rattle-openid", client_id, client_secret, redirect_uri, roots)
        }
    }

    /// Sign in with Discord. `roots` are the certificates to trust for `https`.
    pub fn discord(client_id: &str, client_secret: &str, redirect_uri: &str, roots: Arc<Roots>) -> AccountSignIn {
        // The form that Discord's reference asks for.
        let agent = "DiscordBot (https://github.com/openrattleorg/rattle, 1)";
        let mut sign_in = account(&DISCORD, DISCORD_PERSON, agent, client_id, client_secret, redirect_uri, roots);
        sign_in.names = ["global_name", "username"];
        // Its page on OAuth2: it names itself in the redirect (RFC 9207), and takes tokens back at this address.
        sign_in.flow.document.issuer = "https://discord.com".to_string();
        sign_in.flow.document.iss_parameter = true;
        sign_in.flow.document.revocation_endpoint = Some("https://discord.com/api/oauth2/token/revoke".to_string());
        sign_in
    }

    /// Starts a sign-in: the answer that sends this browser to the provider.
    pub fn start(&self, request: &http::request::Request, now: u64) -> Result<http::response::Response, Error> {
        self.flow.start(request, now)
    }

    /// Finishes a sign-in: `request` is the browser's, at the redirect address. Two requests go to the provider: for
    /// the access token, and for the person who holds it.
    ///
    /// Start the app's own session for the account of `provider` and `id`, with a new session id, and send the
    /// browser on.
    pub fn finish(&self, request: &http::request::Request, now: u64) -> Result<Account, Error> {
        let Back { token, .. } = self.flow.finish(request, b"", now)?;
        let text = self.told(&self.url, &token)?;
        let id = self.person.subject(&text).ok_or(Error::Profile)?;
        let answer = json::decode(&text).map_err(|_| Error::Profile)?;
        let name = self.names.iter().find_map(|name| answer.get(name).filter(|name| name.as_str().is_some_and(|n| !n.is_empty())));
        let told = Profile::read(|claim| match claim {
            "name" => name,
            _ if self.emails.is_some() => None,
            "email_verified" => answer.get("verified"),
            _ => answer.get(claim),
        });
        Ok(Account { provider: self.provider, id, token, told })
    }

    /// The person's name, or their user name when they set none, and their email address. For GitHub this asks for the
    /// addresses and takes the primary one; for Discord everything came with the id.
    ///
    /// Call it right after `finish`. If it fails, the person is still signed in.
    pub fn profile(&self, person: &Account) -> Result<Profile, Error> {
        if person.provider != self.provider {
            return Err(Error::Settings("this account is another provider's"));
        }
        let Some(url) = &self.emails else {
            return Ok(person.told.clone());
        };
        let Ok(Value::Array(addresses)) = json::decode(&self.told(url, &person.token)?) else {
            return Err(Error::Profile);
        };
        let primary = addresses.iter().find(|address| matches!(address.get("primary"), Some(Value::Bool(true))));
        let address = Profile::read(|claim| match claim {
            "email" => primary?.get("email"),
            "email_verified" => primary?.get("verified"),
            _ => None,
        });
        Ok(person.told.clone().or(address))
    }

    /// Gets a new access token with a refresh token, as `SignIn::renew` does. GitHub gives a refresh token only to an
    /// app whose tokens expire.
    pub fn renew(&self, refresh_token: &str, now: u64) -> Result<Token, Error> {
        self.flow.renew(refresh_token, now)
    }

    /// Gives a token back, as `SignIn::revoke` does. GitHub does that in a way of its own, which is not here:
    /// `Error::NotOffered`.
    pub fn revoke(&self, token: &str, now: u64) -> Result<(), Error> {
        self.flow.revoke(token, now)
    }

    /// The text at `url`, for the holder of `token`.
    fn told(&self, url: &str, token: &Token) -> Result<String, Error> {
        match self.flow.ask(url, token)? {
            (200, text) => Ok(text),
            (status, _) => Err(Error::Status(status)),
        }
    }
}

fn account(
    provider: &Provider, person: providers::Profile, agent: &'static str,
    client_id: &str, client_secret: &str, redirect_uri: &str, roots: Arc<Roots>,
) -> AccountSignIn {
    let app = App {
        issuer: String::new(),
        token_issuer: TokenIssuer::Same,
        client_id: client_id.to_string(),
        client_secret: Secret::Text(client_secret.to_string()),
        redirect_uri: redirect_uri.to_string(),
        scope: provider.scopes.join(" "),
        extra: provider.authorization_extra,
    };
    // There is no document to read: these are the provider's pages, and no issuer and no keys.
    let document = Document {
        issuer: String::new(),
        authorization_endpoint: provider.authorization_endpoint.to_string(),
        token_endpoint: provider.token_endpoint.to_string(),
        jwks_uri: String::new(),
        client_auth: provider.client_auth,
        pkce_s256: true,
        iss_parameter: false,
        userinfo_endpoint: None,
        revocation_endpoint: None,
    };
    let options = Options { timeout: TIMEOUT, max_body: providers::MAX_PROFILE, tls: Some(roots), ..Options::default() };
    let flow = Flow { app, document, options, agent: Some(agent), waiting: Waiting::new(MAX_WAITING) };
    AccountSignIn { flow, provider: provider.name, url: person.url.to_string(), person, names: ["name", "name"], emails: None }
}
