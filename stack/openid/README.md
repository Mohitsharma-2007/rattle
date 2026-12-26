# openid

Sign in with any OpenID Connect provider, from the button to a checked ID token (OpenID Connect Core 1.0, the authorization code flow with PKCE), and with GitHub and Discord. Tracking: [#1408](https://github.com/openrattleorg/rattle/issues/1408). The checks are [`auth`](../auth/README.md)'s; this crate makes the requests over https with [`client`](../client/README.md), keeps what a sign-in needs until the person comes back, and ties it to their browser.

```rust
let sign_in = openid::SignIn::connect(app, roots, now)?;  // once, at start: reads the provider's document and keys

// GET /sign-in
let answer = sign_in.start(call.request, now)?;           // a 302 to the provider, with a cookie

// GET /sign-in/back, the redirect address registered at the provider
let person = sign_in.finish(call.request, call.body, now)?;
let account = (person.id.issuer(), person.id.subject());  // now start the app's own session

let profile = sign_in.profile(&person)?;                  // name, email, email_verified: each may be None
let token = sign_in.renew(&stored_refresh_token, now)?;   // later, without the person; store token.refresh_token
sign_in.revoke(&stored_refresh_token, now)?;              // at sign-out: the provider forgets the token
```

`app` is an `App`: the issuer's address, which issuer its tokens name (`TokenIssuer::Same` for nearly all), the client id, the secret (`Secret::Text`, or `Secret::None`), the redirect address, the scope and any extra parameters. `roots` are the certificates to trust, `now` is the time in seconds since 1970.

## Google, GitLab and Microsoft

```rust
let app = App::google(client_id, client_secret, back);
let app = App::gitlab("https://gitlab.com", client_id, client_secret, back);  // or a GitLab on your own server
let app = App::entra(Tenant::One(tenant_id), client_id, client_secret, back); // or AnyOrganization, or Anyone
```

They fill in an `App`; everything after that is the same sign-in. Register the app first, with `back`, the full address of the route that calls `finish`:

| Provider | Where to register | What to register |
|---|---|---|
| Google | Google Cloud console, Google Auth Platform, Clients | A client of the type "Web application", with `back` as an authorized redirect URI |
| GitLab | Your user, group or instance settings, Applications | An application with `back` as its redirect URI, "Confidential" on, and the scopes `openid`, `profile` and `email` |
| Microsoft | Microsoft Entra admin center, App registrations | An app with `back` as a redirect URI of the platform "Web", a client secret, and the account types that match the `Tenant` |

- **Google** may name itself with or without `https://` in a token; the person has one account either way.
- **Microsoft with more than one tenant**: each person's issuer is that of their own tenant, checked against the `tid` claim and the key that signed. Anyone with such an account can sign in, so what they may do is for the app to decide, by issuer and subject. **Never decide by the email address: a tenant's administrator can write any address there.**
- To renew without the person, ask for a refresh token: add `offline_access` to `scope` for Microsoft; GitLab gives one by itself. Google wants a parameter in the address instead: `App { extra: &[("access_type", "offline")], ..App::google(...) }`. It gives the token only when the person agrees, so the first time; `("prompt", "consent")` asks again.

## Apple

```rust
let key = AppleKey::new(team_id, key_id, &text_of_the_p8_file)?;
let app = App::apple(services_id, key, back);
```

In Apple's developer account, under Certificates, Identifiers & Profiles, register an App ID with Sign in with Apple, a Services ID for the website with its domain and `back`, and a key for Sign in with Apple. `back` has to be `https` with a domain name; Apple takes no `localhost` and no IP address.

- **The client secret makes itself.** Apple wants a token signed with the app's key. Each request gets a new one, good for five minutes, so nothing has to be renewed by hand.
- **The person comes back in a POST** from Apple's page. Give `finish` a `POST` route, and let its path through a guard against requests from other sites: `middleware::csrf::Config::exempt_path`. `finish` itself checks that this browser started the sign-in. Its cookie, `__Host-openid-form`, is `SameSite=None`, or the browser would not send it.
- **The name comes once**, at the person's first sign-in: call `profile` then, and store it. It comes through the browser and nobody signed it, so take it as what the person calls themselves. The email address is only ever the one that Apple signed, and may be a relay address of Apple's.

## GitHub and Discord

These two give no ID token. The server asks them who holds the access token that it just got for its own code:

```rust
let sign_in = AccountSignIn::github(client_id, client_secret, back, roots);   // or ::discord; reads nothing yet

let answer = sign_in.start(call.request, now)?;            // GET /sign-in
let person = sign_in.finish(call.request, now)?;           // GET /sign-in/back
let account = (person.provider, person.id.as_str());       // now start the app's own session
let profile = sign_in.profile(&person)?;                   // name, email, email_verified: each may be None
```

| Provider | Where to register | What to register |
|---|---|---|
| GitHub | Settings, Developer settings, OAuth Apps | An app with `back` as its authorization callback URL |
| Discord | Developer Portal, your application, OAuth2 | `back` as a redirect |

- **The account is the id**, never the user name or the address: both can change hands.
- **The name** is the one the person set, or else their user name. **The address** at GitHub is the primary one, asked for in a request of its own; the one on a public profile is not used. Discord sends it along with the id. Look at `email_verified` before you write to it.
- **An access token from elsewhere is never taken.** One that a browser or a phone hands in may have been given to another app, whose owner could then sign in as that person. So there is no call for it.
- Discord gives a refresh token and takes tokens back. GitHub's OAuth apps get tokens that do not expire; `revoke` answers `Error::NotOffered`, because GitHub has a way of its own for that, which is not here.

## What it keeps

- **Only https, only to who it should be.** The provider's certificate has to lead to `roots`. An answer that redirects is an error, never followed.
- **Each sign-in is used once.** The verifier, the state and the nonce come from the OS random source, stay on the server, and are forgotten the moment that browser comes back with the state, whether or not the sign-in works.
- **Only the browser that started can finish.** A link that carries somebody else's code and state does nothing. The cookie, `__Host-openid`, holds a random name for the browser and no secret of the sign-in.
- **It cannot be filled up.** A sign-in waits ten minutes at most, and 10,000 wait at most; past that the oldest is dropped.
- **A new key of the provider just works.** When a token names an unknown key, the keys are fetched again once, and not more often than once a minute. Keys older than a day are fetched again before they are used.
- **A profile is the person's own.** An answer about another subject is refused. `email_verified` is the word of whoever named that address.
- **The refresh token to use next is always there.** A renewal gives the new one, or the old one when none came.
- **No secret is shown.** The client secret, the code and the tokens are in no error and in no `Debug`, and neither is a profile.

## What it is not

- **Not the app's session.** After `finish`, start your own with [`session`](../session/README.md), under a new id.
- **Not a store for tokens.** Keep the refresh token yourself, and renew once at a time for each person: a provider that sees an old one again may end them all.
- **One server's memory.** The sign-ins that wait are kept in memory: with several servers, send a browser back to the one it started at. A restart ends the sign-ins that were under way; the person tries again.
- **Not a way to reach an account by e-mail address.** Find it by issuer and subject together. An address can change hands.
- **Tested, not proved, and with no outside review.** `stack/test.sh openid` runs whole sign-ins against a provider on loopback that speaks TLS and checks what it is sent. The documents of Google, GitLab.com, Microsoft and Apple were read from the real addresses on 23 December 2026, and GitHub's and Discord's answers in the tests follow the examples on their pages, but nobody has signed in with a real account yet. `stack/controls.py openid` plants a bug in each guard and requires that its test fails.
