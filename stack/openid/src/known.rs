// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The settings of Google, GitLab, Microsoft Entra ID and Apple, on top of the general sign-in. See issues #1409 and
//! #1410.
//!
//! Owns: the issuer address of each, what to ask for, and which issuer its tokens name.
//! Never absorbs: a flow of its own. The endpoints and the keys come from the provider's document, as for any other.

use crate::{App, AppleKey, Error, Secret};
use auth::id_token::Issuer;
use auth::providers::{Provider, APPLE, GITLAB, GOOGLE, MICROSOFT};

/// The issuer that the provider's ID tokens name, when it is not simply `App::issuer`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenIssuer {
    /// The address in `App::issuer`, as the standard asks. Right for every provider but the two below.
    Same,
    /// That address or this other name of the same provider. `IdToken::issuer` gives the address for both, so a
    /// person has one account.
    Or(&'static str),
    /// Microsoft, for people of many tenants: `App::issuer` ends with `/common/v2.0` or `/organizations/v2.0`, and
    /// each token names the tenant of its person there. So `IdToken::issuer` differs from tenant to tenant.
    PerTenant,
}

/// Who may sign in with Microsoft Entra ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tenant<'a> {
    /// The people of one tenant, by its id: 32 lowercase hexadecimal digits with four hyphens. A domain name is
    /// refused by `SignIn::connect`, since the tokens name the id.
    One(&'a str),
    /// Anyone with an account of any organization.
    AnyOrganization,
    /// Those, and anyone with a personal Microsoft account.
    Anyone,
}

impl App {
    /// Sign in with Google.
    pub fn google(client_id: &str, client_secret: &str, redirect_uri: &str) -> App {
        // Google's page allows its tokens to name it without the `https://`.
        App { token_issuer: TokenIssuer::Or("accounts.google.com"), ..app("https://accounts.google.com", &GOOGLE, client_id, client_secret, redirect_uri) }
    }

    /// Sign in with GitLab at `address`: `https://gitlab.com`, or a GitLab on your own server.
    pub fn gitlab(address: &str, client_id: &str, client_secret: &str, redirect_uri: &str) -> App {
        app(address, &GITLAB, client_id, client_secret, redirect_uri)
    }

    /// Sign in with Microsoft Entra ID.
    ///
    /// With more than one tenant, anyone with such an account can sign in: whether the app lets them do anything is
    /// for the app to decide, by the person's issuer and subject. Never decide by the email address: a tenant's
    /// administrator can write any address there.
    pub fn entra(tenant: Tenant, client_id: &str, client_secret: &str, redirect_uri: &str) -> App {
        let (tenant, token_issuer) = match tenant {
            Tenant::One(id) => (id, TokenIssuer::Same),
            Tenant::AnyOrganization => ("organizations", TokenIssuer::PerTenant),
            Tenant::Anyone => ("common", TokenIssuer::PerTenant),
        };
        let issuer = format!("https://login.microsoftonline.com/{tenant}/v2.0");
        App { token_issuer, ..app(&issuer, &MICROSOFT, client_id, client_secret, redirect_uri) }
    }

    /// Sign in with Apple on a website. `services_id` is the identifier of the Services ID, not of an iPhone app.
    ///
    /// Apple sends the person back in a POST from its own page: the route at `redirect_uri` takes POST, and a guard
    /// against requests from other sites has to let that one path through. `finish` checks that this browser started.
    pub fn apple(services_id: &str, key: AppleKey, redirect_uri: &str) -> App {
        App {
            client_secret: Secret::Apple(key),
            // Apple's page lists the other two only; its discovery document offers `openid` too, which `connect` needs.
            scope: format!("openid {}", APPLE.scopes.join(" ")),
            ..app("https://appleid.apple.com", &APPLE, services_id, "", redirect_uri)
        }
    }
}

fn app(issuer: &str, provider: &Provider, client_id: &str, client_secret: &str, redirect_uri: &str) -> App {
    App {
        issuer: issuer.to_string(),
        token_issuer: TokenIssuer::Same,
        client_id: client_id.to_string(),
        client_secret: Secret::Text(client_secret.to_string()),
        redirect_uri: redirect_uri.to_string(),
        scope: provider.scopes.join(" "),
        extra: provider.authorization_extra,
    }
}

/// The issuers that are right for one app, made from its settings once.
pub(crate) enum Names {
    /// The first is the one to store.
    OneOf(Vec<String>),
    PerTenant { before: String, after: &'static str },
}

impl Names {
    pub(crate) fn of(app: &App) -> Result<Names, Error> {
        match app.token_issuer {
            TokenIssuer::Same => Ok(Names::OneOf(vec![app.issuer.clone()])),
            TokenIssuer::Or(other) => Ok(Names::OneOf(vec![app.issuer.clone(), other.to_string()])),
            TokenIssuer::PerTenant => ["common/v2.0", "organizations/v2.0"]
                .iter()
                .find_map(|end| app.issuer.strip_suffix(end))
                .filter(|before| before.ends_with('/'))
                .map(|before| Names::PerTenant { before: before.to_string(), after: "/v2.0" })
                .ok_or(Error::Settings("an issuer for many tenants ends with /common/v2.0 or /organizations/v2.0")),
        }
    }

    /// The issuer that the provider's document names: a pattern when there are many.
    pub(crate) fn in_document(&self, app: &App) -> String {
        match self {
            Names::OneOf(_) => app.issuer.clone(),
            Names::PerTenant { before, after } => format!("{before}{{tenantid}}{after}"),
        }
    }

    /// Calls `with` with the issuers to expect in a token.
    pub(crate) fn expect<T>(&self, with: impl FnOnce(Issuer<'_>) -> T) -> T {
        match self {
            Names::OneOf(names) => with(Issuer::OneOf(&names.iter().map(String::as_str).collect::<Vec<_>>())),
            Names::PerTenant { before, after } => with(Issuer::PerTenant { before, after }),
        }
    }
}
