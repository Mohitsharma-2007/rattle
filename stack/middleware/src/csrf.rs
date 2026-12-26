//! Protection against cross-site request forgery (CSRF), with no secret and
//! no token.
//!
//! Owns: `Config`, which builds a `Csrf` layer, and the rules that decide
//! whether a request came from the app's own pages. Never absorbs: cookies,
//! sessions or form tokens (`session`), and CORS (`cors`), which tells a
//! browser what it may read, not what a server must do.
//!
//! A forged request is one that a page on another site makes a user's browser
//! send, with the user's cookies. Browsers say where a request comes from, in
//! headers that a page cannot set: `Sec-Fetch-Site` (W3C Fetch Metadata
//! Request Headers, section 2.3: `same-origin`, `same-site`, `cross-site` or
//! `none`, for a request the user made in the browser itself) and `Origin`
//! (RFC 6454 section 7; the Fetch standard sends it with every non-`GET`
//! request). The `Sec-` prefix makes them forbidden header names, so script
//! cannot change them (Fetch Metadata section 4.2). This layer reads them, so
//! nothing has to be stored or put in a form.
//!
//! The rules are those of Go 1.25's `net/http.CrossOriginProtection` (source:
//! `src/net/http/csrf.go`; release notes: go.dev/doc/go1.25) and of Filippo
//! Valsorda's article that it follows ("Cross-Site Request Forgery",
//! words.filippo.io/csrf). The differences from Go are listed at the end.
//!
//! The properties it keeps, tested in `csrf/tests.rs`:
//! - `GET`, `HEAD` and `OPTIONS` always pass, whatever the headers say. They
//!   must never change anything: the app has to keep that rule
//!   (`safe_methods_always_pass`);
//! - any other method passes when `Sec-Fetch-Site` is `same-origin` (the
//!   app's own page) or `none` (the user typed it or used a bookmark), also
//!   when `Origin` says otherwise (`same_origin_and_none_pass_other_methods`);
//! - any other value of `Sec-Fetch-Site` is refused with 403, so `cross-site`
//!   and `same-site` (a sibling subdomain is not the app), and also a value
//!   that is not known or is in another case. The handler does not run
//!   (`cross_site_same_site_and_unknown_values_are_refused`);
//! - with no `Sec-Fetch-Site` (an older browser), the request passes when the
//!   host of its `Origin` is its `Host` header, port included, compared
//!   without regard to case, and is refused otherwise. `Origin: null` (a
//!   sandboxed frame, a local file) is refused, and so is an `Origin` that is
//!   not `scheme://host[:port]`, or that only starts or ends like the `Host`
//!   (`without_sec_fetch_site_the_origin_must_have_the_host`);
//! - with neither header the request passes: it did not come from a browser
//!   page, or it is the page's own and the browser is too old to say. A
//!   forger needs a browser, and a browser sends one of them
//!   (`with_neither_header_the_request_passes`);
//! - an empty `Sec-Fetch-Site` or `Origin` counts as missing, as in Go
//!   (`an_empty_header_counts_as_missing`);
//! - two `Sec-Fetch-Site` or two `Origin` headers cannot come from a browser:
//!   the request is refused (`two_of_a_header_are_refused`);
//! - `trust_origin` lets one exact origin through, also when `Sec-Fetch-Site`
//!   says `cross-site` (a partner's page that posts to the app). The match
//!   is the whole text, byte for byte, never a prefix or a suffix
//!   (`a_trusted_origin_passes_exactly`);
//! - `exempt_path` lets one exact path through (a webhook that a server calls
//!   with no browser, or that signs its own requests), without the query, and
//!   no other path (`an_exempt_path_passes_exactly`);
//! - a trusted origin must be in the form a browser sends and a path must
//!   start with `/`, or `build` refuses it (`a_bad_origin_or_path_is_refused_when_built`);
//! - a refused answer is `403 Forbidden` in plain text and the handler does
//!   not run; the answer for a request that passes is the handler's own
//!   (`cross_site_same_site_and_unknown_values_are_refused`);
//! - on a whole router the layer also covers a path that no route has, and a
//!   refused request's body is read, so the connection stays in step
//!   (`a_whole_router_refuses_before_it_routes_and_stays_in_step`);
//! - over a real socket it decides the same
//!   (`the_stack_refuses_a_cross_site_post_over_a_real_socket`).
//!
//! Where it differs from Go, and why:
//! - `Origin` has to be `scheme://host[:port]`. Go parses any URL and takes
//!   its host, so `https://a.example/x` or `https://user@a.example` pass
//!   there. A browser never sends those, so this layer refuses them.
//! - A host that is empty never matches. In Go, `Origin: null` and a request
//!   with no `Host` (HTTP/1.0) are both "host empty" and are equal.
//! - Host names are compared without regard to case (RFC 3986 section 3.2.2).
//!   Go compares the text exactly. Browsers send both in lowercase, so this
//!   changes nothing for them.
//! - Go reads the first of several `Origin` or `Sec-Fetch-Site` headers. This
//!   layer refuses the request (see above), since a proxy that adds a second
//!   one must not decide which one counts.
//! - A trusted origin has to be in the form that a browser sends: lowercase,
//!   no default port, `http` or `https`. Go checks that it has a scheme and a
//!   host and has no path, user, query or fragment.
//! - Exempt paths are exact. Go takes `ServeMux` patterns (methods, hosts,
//!   wildcards, a subtree with a final `/`). A subtree would need the path
//!   to be cleaned first, as `ServeMux` does, and this router does not clean
//!   paths.
//! - No deny handler: the answer is always the same 403. Wrap the layer to
//!   change it. Go's two error texts are kept, with `Refusal::message`.
//!
//! What it does not do, as in Go: the scheme is not compared, because `Host`
//! has none. A request from `http://app.example` to `https://app.example`
//! from a browser with no `Sec-Fetch-Site` (before 2023) passes. Send
//! `Strict-Transport-Security` to close that. It also does not protect
//! requests that change things with a safe method, and it does not defend
//! against a page on the app itself (cross-site scripting), where every
//! request is same-origin.
//!
//! Use it with `Stack::router`, so that a path that no route has is checked
//! too, and inside `cors` (added after it): CORS lets a page read an answer,
//! but does not stop the request, so an origin that CORS allows still needs
//! `trust_origin` to post here. The checks read a few headers and nothing
//! else; there is no state and no lock.

use crate::cors::valid_origin;
use crate::Layer;
use http::request::Request;
use http::response::Response;
use server::{Call, Handler};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// A trusted origin that is not `scheme://host[:port]` in the form a browser sends.
    BadOrigin(String),
    /// An exempt path that does not start with `/`.
    BadPath(String),
}

/// Why a request was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// `Sec-Fetch-Site` says the request is not from the app's own origin.
    CrossSite,
    /// No `Sec-Fetch-Site`, and `Origin` is not the `Host`.
    OriginMismatch,
}

impl Refusal {
    /// The text of the 403 (the same words as Go's).
    pub fn message(self) -> &'static str {
        match self {
            Refusal::CrossSite => "cross-origin request detected from Sec-Fetch-Site header",
            Refusal::OriginMismatch => {
                "cross-origin request detected, and/or browser is out of date: Sec-Fetch-Site is missing, and Origin does not match Host"
            }
        }
    }
}

/// What is let through besides the app's own pages. The default lets nothing.
#[derive(Clone, Default)]
pub struct Config {
    trusted: Vec<String>,
    exempt: Vec<String>,
    error: Option<Error>,
}

impl Config {
    pub fn new() -> Config {
        Config::default()
    }

    /// Lets requests from this origin through, such as `https://partner.example`.
    /// It must be in the form a browser sends: `http` or `https`, a lowercase
    /// host, a port that is not the scheme's own, no path.
    pub fn trust_origin(mut self, origin: &str) -> Config {
        // `null` is valid for CORS, but it is every sandboxed frame: never trusted here.
        if origin == "null" || !valid_origin(origin) {
            self.error.get_or_insert(Error::BadOrigin(origin.to_string()));
        }
        self.trusted.push(origin.to_string());
        self
    }

    /// Never refuses requests for this path (exactly, without the query).
    pub fn exempt_path(mut self, path: &str) -> Config {
        if !path.starts_with('/') {
            self.error.get_or_insert(Error::BadPath(path.to_string()));
        }
        self.exempt.push(path.to_string());
        self
    }

    /// The layer, or the first mistake made while configuring it.
    pub fn build(self) -> Result<Csrf, Error> {
        match self.error {
            Some(error) => Err(error),
            None => Ok(Csrf(Arc::new(self))),
        }
    }
}

/// The layer. Use it with `Stack::router`.
#[derive(Clone)]
pub struct Csrf(Arc<Config>);

impl Csrf {
    /// Whether `request` may reach the handler.
    pub fn check(&self, request: &Request) -> Result<(), Refusal> {
        if matches!(request.method.as_str(), "GET" | "HEAD" | "OPTIONS") {
            return Ok(());
        }
        let sites = values(request, "sec-fetch-site");
        let origins = values(request, "origin");
        // Two `Origin` headers cannot come from a browser, and a proxy that adds one must not
        // decide which counts: refuse them even when `Sec-Fetch-Site` says the app's own.
        // An exempt path is never refused.
        match sites.as_slice() {
            [] | [""] => {}
            ["same-origin"] | ["none"] if origins.len() > 1 && !self.exempt(request, &origins) => {
                return Err(Refusal::OriginMismatch)
            }
            ["same-origin"] | ["none"] => return Ok(()),
            _ => return if self.exempt(request, &origins) { Ok(()) } else { Err(Refusal::CrossSite) },
        }
        match origins.as_slice() {
            [] | [""] => Ok(()),
            [origin] if from_host(origin, request) => Ok(()),
            _ if self.exempt(request, &origins) => Ok(()),
            _ => Err(Refusal::OriginMismatch),
        }
    }

    /// A path that is let through, or an origin that is trusted (and sent once).
    fn exempt(&self, request: &Request, origins: &[&str]) -> bool {
        self.0.exempt.iter().any(|path| *path == request.path)
            || matches!(origins, [origin] if self.0.trusted.iter().any(|t| t == origin))
    }
}

impl Layer for Csrf {
    fn wrap(&self, inner: Handler) -> Handler {
        let me = self.clone();
        Box::new(move |call: &Call| match me.check(call.request) {
            Ok(()) => inner(call),
            Err(refusal) => Response::text(403, refusal.message()),
        })
    }
}

/// Every value of header `name`, in order (not split at commas: neither of
/// these headers is a list).
fn values<'a>(request: &'a Request, name: &str) -> Vec<&'a str> {
    request.headers.iter().filter(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str()).collect()
}

/// Whether `origin` is `scheme://` and then exactly the request's `Host`.
fn from_host(origin: &str, request: &Request) -> bool {
    let Some((scheme, authority)) = origin.split_once("://") else { return false };
    let scheme_ok = !scheme.is_empty() && scheme.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'));
    // `Host` is a name and a port, nothing else (`http` refuses the rest), so an authority with
    // a path, query, fragment or user never equals it. An empty `Host` is allowed there, so the
    // empty authority of `https://` has to be refused here.
    scheme_ok && !authority.is_empty() && request.header("host").is_some_and(|host| host.eq_ignore_ascii_case(authority))
}

#[cfg(test)]
mod tests;
