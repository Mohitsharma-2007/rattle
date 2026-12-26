//! `notes`: an example app with accounts, built from the stack. `ui` renders
//! the page on the server, `json` reads and writes the API, `http` routes,
//! `server` owns the socket (only in `main.rs`), `db` keeps everything in one
//! file, `auth` hashes the passwords and `session` signs the cookie.
//!
//! Owns: sign up, sign in and sign out, the notes of each account, and the
//! routes for the page and for the JSON API. The properties it keeps, tested
//! in `tests.rs`:
//!
//! - a password is stored only as `auth`'s hash, and a name is taken once;
//! - a name has 3 to 32 characters of `a-z`, `0-9`, `_` and `-`, and a
//!   password at least 8 characters (`auth` itself sets no minimum), so
//!   anything else is refused with 400, a taken name with 409;
//! - a wrong password and an unknown name get the same answer, 401, and cost
//!   the same work;
//! - the cookie is signed by `session`, `HttpOnly` and `SameSite=Lax`, and
//!   `Secure` when the app is told it runs over TLS; it names a session that
//!   the database holds, so sign out ends the session for good, a forged or
//!   expired cookie counts as no cookie, and a new sign in makes a new
//!   session;
//! - at most `MAX_HASHING` passwords are hashed at once, by sign in and sign up
//!   together: another one gets 503 and `Retry-After` at once, before any
//!   hashing, whatever the client's address. A request that is turned down by
//!   its checks before any hashing (a bad name, a short password) takes no
//!   place, and a place is given back when the hash is done, whatever it says;
//! - `POST /login`, `/signup`, `/api/login` and `/api/signup` share one rate
//!   limit for each client (`middleware::limit`, `ATTEMPTS` in `ATTEMPTS_PER`):
//!   a client over it gets 429 and `Retry-After` before its body is read and
//!   without any hashing, and no other route is counted. The client is the
//!   peer's address; no header is believed unless `Config::client_header` names
//!   one that only the proxy in front sets. Without that, a request from a
//!   loopback address (a proxy on the same machine) is not counted at all, since
//!   it would put every client in one bucket; the other limits still apply. A request from another site is
//!   refused (403) before it is counted, so a page cannot use up someone's
//!   attempts;
//! - a name whose password was wrong more than `FREE_FAILURES` times in a row
//!   is slowed down: sign in for that name waits 1 s, 2 s, 4 s and so on up to
//!   `MAX_DELAY` after each further failure, and answers 429 and `Retry-After`
//!   without hashing until then. An unknown name is slowed down the same way, so
//!   the answers say nothing about which names exist. It ends by itself, never
//!   locks a name, and a right password starts the count again;
//! - the form routes show a 429 or 503 the way they show any refusal, as the
//!   page again with the reason, and keep `Retry-After`;
//! - every read and write of a note names its owner, so another account's
//!   note answers 404, the same as a note that is not there;
//! - without a session every route that changes anything, and every read of
//!   notes, answers 401;
//! - a request that changes something and carries an `Origin` other than its
//!   own `Host` is refused with 403;
//! - a note shows on the page exactly as typed, escaped, and has 1 to
//!   `MAX_NOTE` characters and no U+0000; an account keeps at most
//!   `MAX_NOTES` notes, and the app at most `MAX_USERS` accounts;
//! - the notes are in the database file when a request ends, so they are
//!   there after a restart;
//! - no request can panic the program: Rattle's programs abort on a panic,
//!   which would end the server for everyone. Request data is never
//!   unwrapped or indexed, and a database that fails gives 500.
//!
//! The program (`main.rs`) is `notes [ADDRESS] [--tls CHAIN KEY]`: `parse_args` reads the command line, and with
//! `--tls` the same routes are served over HTTPS (`https`), the certificate chain and the key read once at the start
//! from PEM files. A fault in them (a key that is not the certificate's, an encrypted key, a missing file) stops the
//! program before it listens, with the reason. Over TLS the app is told it is secure, so the cookie is `Secure` and
//! named `__Host-sid`, without `NOTES_SECURE`. The limits above hold the same over TLS: the peer's address is the
//! socket's, whatever the transport, and the routes are the same.

use crypto::random;
use guard::{Gate, Permit, Throttle};
use http::request::Request;
use http::response::Response;
use http::router::{percent_decode, Router};
use json::Value;
use middleware::limit::{self, Limit};
use middleware::Layer;
use server::{Call, Handler};
use session::cookie::{Cookies, SetCookie};
use session::signed::{self, Keys, Policy};
use session::base64url;
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub mod guard;
pub mod store;
mod view;

use store::{Added, Failure, Note, Store};

pub const MAX_NOTE: usize = 500;
/// The most notes one account keeps.
pub const MAX_NOTES: usize = 100;
/// The most accounts. Every commit writes the whole file, so the file must stay small.
pub const MAX_USERS: usize = 1000;
pub const MIN_NAME: usize = 3;
pub const MAX_NAME: usize = 32;
/// `auth` takes any password up to its own limit; the app asks for more than that.
pub const MIN_PASSWORD: usize = 8;
/// A session lasts a week from the sign in.
pub const SESSION_SECONDS: u64 = 7 * 24 * 60 * 60;
/// The most passwords hashed at once. A hash takes a third of a second of one
/// core, so this many keep this many cores busy and no more; the rest of the
/// machine stays free for everyone who is not signing in. A constant and not the
/// number of cores, so that the app answers the same everywhere; set
/// `Config::max_hashing` for a machine with one or two cores.
pub const MAX_HASHING: usize = 4;
/// How many sign in and sign up requests one client may make in `ATTEMPTS_PER`
/// (at once, and then one back every `ATTEMPTS_PER / ATTEMPTS`). A person who
/// mistypes a few times is never near it; a guesser gets 1 try a minute.
pub const ATTEMPTS: u32 = 10;
pub const ATTEMPTS_PER: Duration = Duration::from_secs(10 * 60);
/// What `Retry-After` says to a request that found the hashing places taken, in seconds:
/// a hash takes less than that.
const BUSY_RETRY: u64 = 1;
/// The longest a header that names the client may be; a longer one counts as none.
const MAX_CLIENT_NAME: usize = 64;
/// The most iterations of an account's stored hash that `sign_in` will run.
const MAX_ITERATIONS: u32 = 1_000_000;

/// What the command line asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    pub address: String,
    /// The certificate chain file and the key file, if the app is to speak HTTPS.
    pub tls: Option<(PathBuf, PathBuf)>,
}

pub const USAGE: &str = "usage: notes [ADDRESS] [--tls CHAIN KEY]";

/// Reads the arguments after the program's name. With no address, all interfaces and `port` (the `PORT` of the
/// environment) or 8080.
pub fn parse_args(args: &[String], port: Option<&str>) -> Result<Options, String> {
    let (mut address, mut tls) = (None, None);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if arg == "--tls" {
            let (Some(chain), Some(key)) = (args.next(), args.next()) else { return Err(format!("--tls needs the chain file and the key file\n{USAGE}")) };
            if tls.replace((PathBuf::from(chain), PathBuf::from(key))).is_some() {
                return Err(format!("--tls given twice\n{USAGE}"));
            }
        } else if arg.starts_with("--") {
            return Err(format!("unknown option {arg}\n{USAGE}"));
        } else if address.replace(arg.clone()).is_some() {
            return Err(format!("one address only\n{USAGE}"));
        }
    }
    let address = address.unwrap_or_else(|| format!("0.0.0.0:{}", port.unwrap_or("8080")));
    Ok(Options { address, tls })
}

/// What the app is told when it starts.
pub struct Config {
    /// The signing keys of the cookie, newest first, 32 bytes or more each.
    pub keys: Keys,
    /// Whether the browser reaches the app over TLS (the server says so, or a
    /// proxy that ends TLS). Then the cookie is `Secure` and named `__Host-sid`.
    /// `serve` sets it when it serves TLS itself, so only a proxy needs it said.
    pub secure: bool,
    /// The cost of a new password hash. Leave it at `auth`'s recommendation;
    /// tests lower it to the least `auth` takes.
    pub iterations: u32,
    /// Seconds since 1970. A field so that a test can move time.
    pub clock: fn() -> u64,
    /// How many passwords may be hashed at once (`MAX_HASHING`).
    pub max_hashing: usize,
    /// Sign in and sign up requests one client may make in `attempts_per` (`ATTEMPTS`, `ATTEMPTS_PER`).
    pub attempts: u32,
    pub attempts_per: Duration,
    /// The header that names the client, for an app behind a proxy: `None` (the default) counts by the
    /// peer's address, which behind a proxy is the proxy's. A proxy on the same machine (a loopback peer)
    /// is then not counted at all; one on another machine puts all clients in one bucket. Name a
    /// header here only if the proxy always sets it, replacing what the client sent (`X-Real-IP`), and
    /// the app can be reached only through the proxy. Never `X-Forwarded-For`: the client can write it.
    pub client_header: Option<String>,
}

impl Config {
    pub fn new(keys: Keys, secure: bool) -> Config {
        Config { keys, secure, iterations: auth::password::RECOMMENDED_ITERATIONS,
            clock: system_time,
            max_hashing: MAX_HASHING,
            attempts: ATTEMPTS,
            attempts_per: ATTEMPTS_PER,
            client_header: None,
        }
    }
}

/// The system clock; 0 if it is set before 1970.
pub fn system_time() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// What the routes share.
struct Ctx {
    config: Config,
    store: Store,
    /// The cookie's name: `__Host-sid` where it can be `Secure`, `sid` where not.
    cookie: &'static str,
    /// A hash that no password matches, checked when the name is unknown so
    /// that an unknown name takes as long as a wrong password.
    decoy: String,
    /// The places for hashing a password.
    gate: Gate,
    /// The wrong passwords of each name.
    throttle: Throttle,
}

/// Why a request was turned down: a status and a short reason for the person.
struct Refusal(u16, String, Option<u64>);

impl Refusal {
    fn new(status: u16, why: &str) -> Refusal {
        Refusal(status, why.to_string(), None)
    }

    /// A refusal that says when to come back, in seconds (at least 1).
    fn later(status: u16, why: &str, seconds: u64) -> Refusal {
        Refusal(status, why.to_string(), Some(seconds.max(1)))
    }

    fn response(&self) -> Response {
        self.with_retry(Response::text(self.0, &self.1))
    }

    fn with_retry(&self, response: Response) -> Response {
        match self.2 {
            Some(seconds) => set(response, "Retry-After", &seconds.to_string()),
            None => response,
        }
    }
}

impl From<Failure> for Refusal {
    fn from(_: Failure) -> Refusal {
        Refusal::new(500, "the database failed")
    }
}

/// The signed-in account.
struct Who {
    id: i64,
    name: String,
    sid: String,
}

/// Serves the app on `listener`: over HTTPS if there is a `tls`, else over plain HTTP. `config.secure` is what a
/// proxy in front says; TLS served here makes the app secure too.
pub fn serve(listener: TcpListener, tls: Option<https::Tls>, config: Config, store: Store) -> Result<(), Box<dyn std::error::Error>> {
    match tls {
        Some(tls) => serve_on(https::server(listener, tls)?, config, store),
        None => serve_on(server::Server::new(listener)?, config, store),
    }
}

fn serve_on<T: server::Transport>(server: server::Server<T>, mut config: Config, store: Store) -> Result<(), Box<dyn std::error::Error>> {
    config.secure = config.secure || server.is_secure();
    server.serve(app(config, store)?)?;
    Ok(())
}

/// The app's routes, over the database in `store`.
pub fn app(config: Config, store: Store) -> Result<Router<Handler>, String> {
    assemble(config, store).map(|(router, _)| router)
}

/// `app`, and what its routes share, for the tests to reach.
fn assemble(config: Config, store: Store) -> Result<(Router<Handler>, Arc<Ctx>), String> {
    if config.max_hashing == 0 {
        return Err("max_hashing is 0, so no one could sign in".to_string());
    }
    let limit = attempts_limit(&config)?;
    let (gate, throttle) = (Gate::new(config.max_hashing), Throttle::new());
    let salt = random::array::<16>().map_err(|e| e.to_string())?;
    // Hashing a random text no one is told makes a hash that no sign-in can match.
    let secret = random::array::<16>().map_err(|e| e.to_string())?;
    let decoy = auth::password::hash(&secret, &salt, config.iterations).map_err(|e| format!("{e:?}"))?;
    let cookie = if config.secure { "__Host-sid" } else { "sid" };
    let ctx = Arc::new(Ctx { config, store, cookie, decoy, gate, throttle });
    let router = Router::new()
        .route("GET", "/", on(&ctx, page))
        .route("POST", "/signup", on_attempt(&ctx, &limit, form_sign_up, true))
        .route("POST", "/login", on_attempt(&ctx, &limit, form_sign_in, true))
        .route("POST", "/logout", on(&ctx, form_sign_out))
        .route("POST", "/notes", on(&ctx, form_add))
        .route("POST", "/notes/:id/delete", on(&ctx, form_delete))
        .route("POST", "/api/signup", on_attempt(&ctx, &limit, api_sign_up, false))
        .route("POST", "/api/login", on_attempt(&ctx, &limit, api_sign_in, false))
        .route("POST", "/api/logout", on(&ctx, api_sign_out))
        .route("GET", "/api/notes", on(&ctx, api_list))
        .route("POST", "/api/notes", on(&ctx, api_add))
        .route("GET", "/api/notes/:id", on(&ctx, api_get))
        .route("PUT", "/api/notes/:id", on(&ctx, api_edit))
        .route("DELETE", "/api/notes/:id", on(&ctx, api_delete))
        .route("GET", "/health", Box::new(|_: &Call| Response::text(200, "ok")) as Handler);
    Ok((router, ctx))
}

/// A route: refuses a cross-site change, runs `handler`, and adds the headers
/// that every answer of the app carries.
fn on(ctx: &Arc<Ctx>, handler: fn(&Ctx, &Call) -> Response) -> Handler {
    let ctx = ctx.clone();
    Box::new(move |call: &Call| {
        let reads = matches!(call.request.method.as_str(), "GET" | "HEAD");
        let response = if !reads && !same_origin(call.request) {
            Refusal::new(403, "a request from another site is refused").response()
        } else {
            handler(&ctx, call)
        };
        harden(response)
    })
}

/// The rate limit of sign in and sign up, over the clock of the app.
fn attempts_limit(config: &Config) -> Result<Limit, String> {
    let clock = config.clock;
    let mut limit = limit::Config::new(config.attempts, config.attempts_per).clock(move || Duration::from_secs(clock()));
    if let Some(header) = config.client_header.clone() {
        // A long value would fill the table with long names; it counts as no client, like a missing one.
        limit = limit.key(move |call| {
            let value = call.request.header(&header)?.trim();
            (!value.is_empty() && value.len() <= MAX_CLIENT_NAME).then(|| value.to_string())
        });
    }
    limit.build().map_err(|e| format!("attempts: {e:?}"))
}

/// Whether the request comes from this machine and the app was not told which header names the
/// client. Then the peer is a proxy on the same machine, whose address says nothing about the
/// client, so the per-client limit does not count the request (the delay for a name and the
/// cap on hashing still apply). A request with no peer is not this case.
fn behind_local_proxy(ctx: &Ctx, call: &Call) -> bool {
    ctx.config.client_header.is_none() && call.peer.is_some_and(|peer| peer.ip().to_canonical().is_loopback())
}

/// A route that signs in or up: like `on`, and the client's rate limit comes after the
/// check of the site, so that another site's page cannot use up a person's attempts. A
/// refusal by the limit is shown like any other: the page again, for a form.
fn on_attempt(ctx: &Arc<Ctx>, limit: &Limit, handler: fn(&Ctx, &Call) -> Response, form: bool) -> Handler {
    let (ctx, limit) = (ctx.clone(), limit.clone());
    Box::new(move |call: &Call| {
        let response = if !same_origin(call.request) {
            Refusal::new(403, "a request from another site is refused").response()
        } else if behind_local_proxy(&ctx, call) {
            // Every client has the proxy's address: one bucket would let one client turn sign in off for all.
            handler(&ctx, call)
        } else {
            // Whether the handler ran says whether the limit let the request in.
            let ran = Arc::new(AtomicBool::new(false));
            let inner: Handler = {
                let (ctx, ran) = (ctx.clone(), ran.clone());
                Box::new(move |call: &Call| {
                    ran.store(true, Ordering::SeqCst);
                    handler(&ctx, call)
                })
            };
            let answer = limit.wrap(inner)(call);
            if ran.load(Ordering::SeqCst) {
                answer
            } else {
                let seconds = answer.headers().iter().find(|(name, _)| name.eq_ignore_ascii_case("Retry-After")).and_then(|(_, value)| value.parse().ok()).unwrap_or(1);
                let refusal = Refusal::later(429, &format!("too many tries from your address: try again in {seconds} seconds"), seconds);
                if form { again(&ctx, call, refusal) } else { refusal.response() }
            }
        };
        harden(response)
    })
}

/// Whether a request that changes something comes from this site. A browser
/// sends `Origin` on every such request; a program that sends none (curl) is not
/// a browser that someone else's page is steering. `SameSite=Lax` already keeps
/// the cookie off a cross-site POST, and this is the second layer.
fn same_origin(request: &Request) -> bool {
    let Some(origin) = request.header("Origin") else { return true };
    let Some(host) = request.header("Host") else { return false };
    let authority = origin.strip_prefix("https://").or_else(|| origin.strip_prefix("http://"));
    authority.is_some_and(|authority| authority.eq_ignore_ascii_case(host))
}

/// No caching of what depends on a session, no guessing of the type, no
/// script or outside content on the page, and no framing.
fn harden(response: Response) -> Response {
    let headers = [
        ("Cache-Control", "no-store"),
        ("X-Content-Type-Options", "nosniff"),
        ("Content-Security-Policy", "default-src 'none'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'"),
    ];
    headers.into_iter().fold(response, |response, (name, value)| set(response, name, value))
}

/// Adds a header; a header that can't be added turns the answer into a 500 rather than a panic.
fn set(response: Response, name: &str, value: &str) -> Response {
    response.header(name, value).unwrap_or_else(|_| Response::text(500, "internal error"))
}

fn body(status: u16, kind: &str, text: String) -> Response {
    let mut response = Response::new(status);
    response.body = text.into_bytes();
    set(response, "Content-Type", kind)
}

fn json_response(status: u16, entries: Vec<(&str, Value)>) -> Response {
    let entries = entries.into_iter().map(|(key, value)| (key.to_string(), value)).collect();
    body(status, "application/json", json::encode(&Value::Object(entries)))
}

fn redirect(to: &str) -> Response {
    set(Response::new(303), "Location", to)
}

fn note_json(note: &Note) -> Value {
    Value::Object(vec![("id".into(), Value::Number(note.id as f64)), ("text".into(), Value::String(note.text.clone()))].into())
}

// ---- input ----------------------------------------------------------------------------------------

/// The strings of a JSON object that has exactly the fields `keys`, in the order of `keys`.
fn json_fields(request_body: &[u8], keys: &[&str]) -> Result<Vec<String>, Refusal> {
    let wrong = || Refusal::new(400, &format!("send a JSON object with the text fields {}", keys.join(", ")));
    let text = std::str::from_utf8(request_body).map_err(|_| Refusal::new(400, "the body is not UTF-8"))?;
    let Value::Object(entries) = json::decode(text).map_err(|_| Refusal::new(400, "the body is not JSON"))? else {
        return Err(wrong());
    };
    let mut pairs = Vec::new();
    for (key, value) in entries {
        let Value::String(value) = value else { return Err(wrong()) };
        pairs.push((key, value));
    }
    pick(&pairs, keys).ok_or_else(wrong)
}

/// The fields of an `application/x-www-form-urlencoded` body that has exactly the names `keys`.
fn form_fields(request_body: &[u8], keys: &[&str]) -> Result<Vec<String>, Refusal> {
    let wrong = || Refusal::new(400, "the form is not the one this page sends");
    let text = std::str::from_utf8(request_body).map_err(|_| Refusal::new(400, "the body is not UTF-8"))?;
    let mut pairs = Vec::new();
    for part in text.split('&').filter(|part| !part.is_empty()) {
        let (name, value) = part.split_once('=').unwrap_or((part, ""));
        let decode = |s: &str| percent_decode(&s.replace('+', " "));
        pairs.push((decode(name).ok_or_else(wrong)?, decode(value).ok_or_else(wrong)?));
    }
    pick(&pairs, keys).ok_or_else(wrong)
}

/// The values of `keys` in `pairs`, each name once, and no other name.
fn pick(pairs: &[(String, String)], keys: &[&str]) -> Option<Vec<String>> {
    if pairs.len() != keys.len() {
        return None;
    }
    keys.iter()
        .map(|key| {
            let mut found = pairs.iter().filter(|(name, _)| name == key);
            match (found.next(), found.next()) {
                (Some((_, value)), None) => Some(value.clone()),
                _ => None,
            }
        })
        .collect()
}

/// The two values of a two-field body.
fn two(fields: Vec<String>) -> Result<(String, String), Refusal> {
    let mut fields = fields.into_iter();
    match (fields.next(), fields.next()) {
        (Some(first), Some(second)) => Ok((first, second)),
        _ => Err(Refusal::new(400, "the body has the wrong fields")),
    }
}

/// The one value of a one-field body.
fn one(fields: Vec<String>) -> Result<String, Refusal> {
    fields.into_iter().next().ok_or_else(|| Refusal::new(400, "the body has the wrong fields"))
}

fn check_name(name: &str) -> Result<(), Refusal> {
    let chars = name.chars().count();
    if !(MIN_NAME..=MAX_NAME).contains(&chars) || !name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-') {
        return Err(Refusal::new(400, "a name has 3 to 32 characters: a to z, 0 to 9, _ and -"));
    }
    Ok(())
}

fn check_password(password: &str) -> Result<(), Refusal> {
    if password.chars().count() < MIN_PASSWORD {
        return Err(Refusal::new(400, "a password has at least 8 characters"));
    }
    if password.len() > auth::password::MAX_PASSWORD {
        return Err(Refusal::new(400, "the password is too long"));
    }
    Ok(())
}

fn check_note(text: &str) -> Result<(), Refusal> {
    // No page can show U+0000: a parser drops it (see `ui::render`).
    if text.contains('\0') {
        return Err(Refusal::new(400, "the note has a NUL character"));
    }
    match text.chars().count() {
        0 => Err(Refusal::new(400, "the note is empty")),
        n if n > MAX_NOTE => Err(Refusal::new(400, "the note is longer than 500 characters")),
        _ => Ok(()),
    }
}

/// The id in `/notes/:id`, only in the spelling that `to_string` writes, so
/// that a note has one address. Anything else is not a note: 404.
fn note_id(call: &Call) -> Result<i64, Refusal> {
    let not_found = || Refusal::new(404, "no such note");
    let text = call.param("id").ok_or_else(not_found)?;
    let id: i64 = text.parse().map_err(|_| not_found())?;
    if id.to_string() == text { Ok(id) } else { Err(not_found()) }
}

// ---- accounts and sessions ------------------------------------------------------------------------

impl Ctx {
    fn now(&self) -> u64 {
        (self.config.clock)()
    }

    fn policy(&self) -> Policy {
        Policy::new(SESSION_SECONDS)
    }

    /// The account that the request's cookie names, if the cookie is ours, is
    /// not expired and its session is still in the database.
    fn who(&self, request: &Request) -> Result<Option<Who>, Failure> {
        let now = self.now();
        let cookies = Cookies::from_request(request);
        let Ok(verified) = signed::read(&self.config.keys, self.cookie, &cookies, now, &self.policy()) else { return Ok(None) };
        let Ok(sid) = String::from_utf8(verified.payload) else { return Ok(None) };
        let Some(id) = self.store.session_user(&sid, now)? else { return Ok(None) };
        let Some(name) = self.store.user_name(id)? else { return Ok(None) };
        Ok(Some(Who { id, name, sid }))
    }

    /// The signed-in account, or the refusal for a request that needs one.
    fn need(&self, request: &Request) -> Result<Who, Refusal> {
        self.who(request)?.ok_or_else(|| Refusal::new(401, "sign in first"))
    }

    /// A new session for `user`, and the cookie that carries it. Always a new
    /// random id, so a cookie from before the sign in is never reused.
    fn start(&self, user: i64) -> Result<SetCookie, Refusal> {
        let internal = |_| Refusal::new(500, "internal error");
        let now = self.now();
        self.store.purge_sessions(now)?;
        let sid = base64url::encode(&random::array::<16>().map_err(internal)?);
        self.store.add_session(&sid, user, now.saturating_add(SESSION_SECONDS))?;
        let cookie = signed::issue(&self.config.keys, self.cookie, sid.as_bytes(), now, &self.policy()).map_err(|_| Refusal::new(500, "internal error"))?;
        Ok(cookie.secure(self.config.secure))
    }

    /// A place for hashing a password, or the 503 for a request that finds them all taken.
    fn place(&self) -> Result<Permit<'_>, Refusal> {
        self.gate.enter().ok_or_else(|| Refusal::later(503, "busy hashing other passwords: try again in a moment", BUSY_RETRY))
    }

    fn sign_up(&self, name: &str, password: &str) -> Result<SetCookie, Refusal> {
        check_name(name)?;
        check_password(password)?;
        let salt = random::array::<16>().map_err(|_| Refusal::new(500, "internal error"))?;
        let hash = {
            let _place = self.place()?;
            auth::password::hash(password.as_bytes(), &salt, self.config.iterations).map_err(|_| Refusal::new(500, "internal error"))?
        };
        match self.store.add_user(name, &hash)? {
            Added::Id(id) => self.start(id),
            Added::Taken => Err(Refusal::new(409, "that name is taken")),
            Added::Full => Err(Refusal::new(503, "this app takes no more accounts")),
        }
    }

    fn sign_in(&self, name: &str, password: &str) -> Result<SetCookie, Refusal> {
        // A name that no account can have is never tracked: nothing to guess there.
        let tracked = check_name(name).is_ok();
        let now = self.now();
        let slowed = if tracked { self.throttle.wait(name, now) } else { None };
        if let Some(wait) = slowed {
            return Err(Refusal::later(429, &format!("too many wrong passwords for this name: try again in {wait} seconds"), wait));
        }
        let (found, matches) = {
            let _place = self.place()?;
            let found = if tracked { self.store.user_by_name(name)? } else { None };
            // An unknown name is checked against the decoy: the same work, the same answer.
            let stored = found.as_ref().map_or(self.decoy.as_str(), |(_, hash)| hash.as_str());
            let matches = auth::password::verify(password.as_bytes(), stored, MAX_ITERATIONS).unwrap_or(false);
            (found, matches)
        };
        match found {
            Some((id, _)) if matches => {
                self.throttle.succeeded(name);
                self.start(id)
            }
            _ => {
                if tracked {
                    self.throttle.failed(name, now);
                }
                Err(Refusal::new(401, "wrong name or password"))
            }
        }
    }

    /// Ends the request's session, if it has one. The cookie is cleared either way.
    fn sign_out(&self, request: &Request) -> Result<SetCookie, Refusal> {
        if let Some(who) = self.who(request)? {
            self.store.end_session(&who.sid)?;
        }
        Ok(SetCookie::delete(self.cookie).secure(self.config.secure))
    }
}

fn with_cookie(response: Response, cookie: &SetCookie) -> Response {
    cookie.add_to(response).unwrap_or_else(|_| Response::text(500, "internal error"))
}

// ---- the page and its forms -----------------------------------------------------------------------

/// The page for whoever asks, with `message` above it and `status` as the answer.
fn render(ctx: &Ctx, request: &Request, status: u16, message: Option<&str>) -> Response {
    let html = match ctx.who(request) {
        Err(_) => return Refusal::from(Failure).response(),
        Ok(None) => view::page(&view::Viewer::Nobody, message),
        Ok(Some(who)) => match ctx.store.notes(who.id) {
            Err(_) => return Refusal::from(Failure).response(),
            Ok(notes) => view::page(&view::Viewer::Account { name: &who.name, notes: &notes }, message),
        },
    };
    match html {
        Some(html) => body(status, "text/html; charset=utf-8", html),
        None => Response::text(500, "internal error"),
    }
}

fn page(ctx: &Ctx, call: &Call) -> Response {
    render(ctx, call.request, 200, None)
}

/// What a form route does with a refusal: the page again, with the reason.
fn again(ctx: &Ctx, call: &Call, refusal: Refusal) -> Response {
    refusal.with_retry(render(ctx, call.request, refusal.0, Some(&refusal.1)))
}

fn form_sign_up(ctx: &Ctx, call: &Call) -> Response {
    match form_fields(call.body, &["name", "password"]).and_then(two).and_then(|(name, password)| ctx.sign_up(&name, &password)) {
        Ok(cookie) => with_cookie(redirect("/"), &cookie),
        Err(refusal) => again(ctx, call, refusal),
    }
}

fn form_sign_in(ctx: &Ctx, call: &Call) -> Response {
    match form_fields(call.body, &["name", "password"]).and_then(two).and_then(|(name, password)| ctx.sign_in(&name, &password)) {
        Ok(cookie) => with_cookie(redirect("/"), &cookie),
        Err(refusal) => again(ctx, call, refusal),
    }
}

fn form_sign_out(ctx: &Ctx, call: &Call) -> Response {
    match ctx.sign_out(call.request) {
        Ok(cookie) => with_cookie(redirect("/"), &cookie),
        Err(refusal) => refusal.response(),
    }
}

fn form_add(ctx: &Ctx, call: &Call) -> Response {
    match add(ctx, call, form_fields(call.body, &["text"])) {
        Ok(_) => redirect("/"),
        Err(refusal) => again(ctx, call, refusal),
    }
}

fn form_delete(ctx: &Ctx, call: &Call) -> Response {
    match delete(ctx, call) {
        Ok(()) => redirect("/"),
        Err(refusal) => again(ctx, call, refusal),
    }
}

// ---- the JSON API ---------------------------------------------------------------------------------

fn api_sign_up(ctx: &Ctx, call: &Call) -> Response {
    let result = json_fields(call.body, &["name", "password"]).and_then(two).and_then(|(name, password)| Ok((ctx.sign_up(&name, &password)?, name)));
    match result {
        Ok((cookie, name)) => with_cookie(json_response(201, vec![("name", Value::String(name))]), &cookie),
        Err(refusal) => refusal.response(),
    }
}

fn api_sign_in(ctx: &Ctx, call: &Call) -> Response {
    let result = json_fields(call.body, &["name", "password"]).and_then(two).and_then(|(name, password)| Ok((ctx.sign_in(&name, &password)?, name)));
    match result {
        Ok((cookie, name)) => with_cookie(json_response(200, vec![("name", Value::String(name))]), &cookie),
        Err(refusal) => refusal.response(),
    }
}

fn api_sign_out(ctx: &Ctx, call: &Call) -> Response {
    match ctx.sign_out(call.request) {
        Ok(cookie) => with_cookie(Response::new(204), &cookie),
        Err(refusal) => refusal.response(),
    }
}

fn api_list(ctx: &Ctx, call: &Call) -> Response {
    let result = ctx.need(call.request).and_then(|who| Ok(ctx.store.notes(who.id)?));
    match result {
        Ok(notes) => json_response(200, vec![("notes", Value::Array(notes.iter().map(note_json).collect()))]),
        Err(refusal) => refusal.response(),
    }
}

fn api_add(ctx: &Ctx, call: &Call) -> Response {
    match add(ctx, call, json_fields(call.body, &["text"])) {
        Ok(note) => json_response(201, vec![("id", Value::Number(note.id as f64)), ("text", Value::String(note.text))]),
        Err(refusal) => refusal.response(),
    }
}

fn api_get(ctx: &Ctx, call: &Call) -> Response {
    let result = ctx.need(call.request).and_then(|who| {
        let id = note_id(call)?;
        ctx.store.note(who.id, id)?.ok_or_else(|| Refusal::new(404, "no such note"))
    });
    match result {
        Ok(note) => body(200, "application/json", json::encode(&note_json(&note))),
        Err(refusal) => refusal.response(),
    }
}

fn api_edit(ctx: &Ctx, call: &Call) -> Response {
    let result = ctx.need(call.request).and_then(|who| {
        let id = note_id(call)?;
        let text = one(json_fields(call.body, &["text"])?)?;
        check_note(&text)?;
        if ctx.store.edit_note(who.id, id, &text)? { Ok(Note { id, text }) } else { Err(Refusal::new(404, "no such note")) }
    });
    match result {
        Ok(note) => body(200, "application/json", json::encode(&note_json(&note))),
        Err(refusal) => refusal.response(),
    }
}

fn api_delete(ctx: &Ctx, call: &Call) -> Response {
    match delete(ctx, call) {
        Ok(()) => Response::new(204),
        Err(refusal) => refusal.response(),
    }
}

/// Adds the note in `fields` for the signed-in account (the session is checked first).
fn add(ctx: &Ctx, call: &Call, fields: Result<Vec<String>, Refusal>) -> Result<Note, Refusal> {
    let who = ctx.need(call.request)?;
    let text = one(fields?)?;
    check_note(&text)?;
    ctx.store.add_note(who.id, &text)?.ok_or_else(|| Refusal::new(409, "you have 100 notes: delete one first"))
}

fn delete(ctx: &Ctx, call: &Call) -> Result<(), Refusal> {
    let who = ctx.need(call.request)?;
    let id = note_id(call)?;
    if ctx.store.delete_note(who.id, id)? { Ok(()) } else { Err(Refusal::new(404, "no such note")) }
}

#[cfg(test)]
mod tests;
