//! The part that touches the disk: find the file, open it, send it in pieces.
//!
//! Owns: `Files`, which turns a request into a `Response`, and `mount`,
//! which puts it on a router. Every decision it needs comes from the pure
//! modules; what stays here is the file system and the clock.
//! Never absorbs: the rules of paths, conditions and ranges (`path`,
//! `condition`, `range`, `plan`), or the socket (`server`).
//! The properties it keeps, tested in `tests.rs`: a file is never read
//! whole: it goes out in pieces of at most `PIECE` bytes (`Response::
//! streaming_sized`, with the length in `Content-Length`); the length and the
//! time come from the open handle, so they describe the file that is sent,
//! not another one put in its place after a `stat`; a file that grows
//! while it is sent is cut at the length that was promised, and one that
//! shrinks gives an error, which makes the server cut the body and close the
//! connection, so the client sees fewer bytes than `Content-Length` and
//! knows it has a part (the 200 and its head are already out; nothing else can
//! be said); a link that leads out of the folder is not followed (404), and
//! neither is one that leads to a hidden file inside it; a directory, a
//! device, a pipe and anything that cannot be resolved is 404, and a file
//! this process may not read is 403; `Files::new` refuses what is not a
//! folder, a prefix that the router could not match, and a prefix that
//! starts with `//` or `/\`, which the redirect below would send off the
//! site: a client reads a backslash as a slash.
//!
//! The decision on links: the real path of the file (every link resolved) must
//! lie under the real path of the folder, checked on each request. A link
//! inside the folder to another place inside it works. Between that check
//! and the open, someone who can write in the folder could swap a link; the
//! folder must not be writable by the people it is served to. No `O_NOFOLLOW`
//! walk is done: std has none, and a swap needs write access anyway.
//!
//! Only `GET` is routed here (`HEAD` is `GET` without the body, which `server`
//! does); so for any other method on a path, `server` answers 405 with `Allow:
//! GET`. `Files::respond` itself answers 405 with `Allow: GET, HEAD`, for
//! a caller that routes every method to it. A path that goes deeper than
//! `MAX_DEPTH` names is 404, as the router has no pattern for the rest of a path.
//!
//! With `redirect(true)`, a request for `/folder` (no trailing slash) that
//! names a folder holding an `index.html` answers a 301 to `/folder/`, the
//! query kept; the location is the same path with a slash added, with every
//! control character, space, `#`, backslash and non-ASCII byte sent as `%XX`,
//! so it can never point outside the site, be cut at a fragment, or carry a
//! byte `Response::header` refuses. Without the option the same request is
//! 404. A path whose decoded form already ends in a slash (a raw `%2f`)
//! already names the `index.html` file, so it is answered like the slash
//! form and is never redirected.

use crate::listing;
use crate::path::{self, Refusal};
use crate::plan::{self, Meta, Plan};
use http::request::Request;
use http::response::Response;
use http::router::Router;
use server::{Call, Handler};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

/// The most bytes of a file in one piece, so memory use does not grow with the file.
pub const PIECE: usize = 64 * 1024;
/// How many names deep below the prefix `mount` serves.
pub const MAX_DEPTH: usize = 16;

/// What `Files::immutable(true)` sends: kept for a year, and not asked for
/// again on reload (RFC 8246).
pub const IMMUTABLE: &str = "public, max-age=31536000, immutable";

/// A folder, served under a prefix.
#[derive(Clone, Debug)]
pub struct Files {
    /// The real path of the folder.
    root: PathBuf,
    prefix: String,
    dotfiles: bool,
    list_directories: bool,
    immutable: bool,
    /// Whether `/folder` redirects to `/folder/` when the folder has an
    /// `index.html`.
    redirect: bool,
}

impl Files {
    /// Serves `root` at `prefix`: `""` for the whole site, or `/static`.
    /// Fails if `root` is not a folder, or the prefix is not `""` or a path
    /// that starts with a single slash and has no `%`, `?`, `#` or trailing
    /// slash: a prefix that starts with `//` or `/\` would make the redirect
    /// below point off the site, because a client reads a backslash as a
    /// slash and so takes `/\host` for `//host`.
    pub fn new(root: impl AsRef<Path>, prefix: &str) -> io::Result<Files> {
        let root = fs::canonicalize(root)?;
        if !root.is_dir() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a folder"));
        }
        let plain = prefix.is_empty() || (prefix.starts_with('/') && !prefix.starts_with("//") && !prefix.starts_with("/\\") && !prefix.ends_with('/') && !prefix.contains(['%', '?', '#', ':']));
        if !plain {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "the prefix must be empty or like /static"));
        }
        Ok(Files { root, prefix: prefix.to_string(), dotfiles: false, list_directories: false, immutable: false, redirect: false })
    }

    /// Whether names that start with a dot are served (not by default).
    pub fn serve_dotfiles(mut self, yes: bool) -> Files {
        self.dotfiles = yes;
        self
    }

    /// Whether a folder without an index gets a listing at its slash form.
    /// Off by default.
    pub fn list_directories(mut self, yes: bool) -> Files {
        self.list_directories = yes;
        self
    }

    /// Whether every file here has its content in its name, as `assets`
    /// writes them, so a browser may keep it for good: each answer with the
    /// file (200, 206) or that it is unchanged (304, which carries what the
    /// 200 would, RFC 9110 section 15.4.5) says
    /// `Cache-Control: public, max-age=31536000, immutable` (RFC 8246). Not
    /// by default, since a file whose bytes change under the same name would
    /// then be kept stale for a year.
    pub fn immutable(mut self, yes: bool) -> Files {
        self.immutable = yes;
        self
    }

    /// Whether a request for `/folder` (no trailing slash) answers a redirect
    /// to `/folder/` when the folder holds an `index.html`. The query is
    /// kept, and the location is always the same path with a slash added,
    /// with every control character, space, `#`, backslash and non-ASCII byte
    /// sent as `%XX`, so it can never point outside the site, be cut at a
    /// fragment, or carry a byte `Response::header` refuses. Not by default: a
    /// server that answers 404 for the slash-less form is also correct, and
    /// some clients rely on that.
    pub fn redirect(mut self, yes: bool) -> Files {
        self.redirect = yes;
        self
    }

    /// Routes `GET` for the prefix and up to `MAX_DEPTH` names below it here.
    pub fn mount(self, mut router: Router<Handler>) -> Router<Handler> {
        let files = Arc::new(self);
        for depth in 0..=MAX_DEPTH {
            let mut pattern = files.prefix.clone();
            for i in 0..depth {
                pattern.push_str(&format!("/:name{i}"));
            }
            let files = Arc::clone(&files);
            let handler = move |call: &Call| files.respond(call.request);
            router = router.route("GET", if pattern.is_empty() { "/" } else { &pattern }, Box::new(handler) as Handler);
        }
        router
    }

    /// The answer to `request`, by the clock of this machine.
    pub fn respond(&self, request: &Request) -> Response {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        self.respond_at(request, now)
    }

    /// The answer to `request` at `now` (seconds since the epoch).
    pub fn respond_at(&self, request: &Request, now: i64) -> Response {
        let (plan, file) = match self.decide(request, now) {
            Ok((mut plan, file)) => {
                if self.immutable && matches!(plan.status, 200 | 206 | 304) {
                    plan.headers.push(("Cache-Control", IMMUTABLE.to_string()));
                }
                (plan, file)
            }
            Err(status) => {
                let status = if self.list_directories && status == 404 {
                    match self.directory_listing(&request.path, now) {
                        Ok(response) => return response,
                        Err(status) => status,
                    }
                } else {
                    status
                };
                (Plan { status, headers: Vec::new(), body: None }, None)
            }
        };
        finish(plan, file, now)
    }

    fn decide(&self, request: &Request, now: i64) -> Result<(Plan, Option<File>), u16> {
        if let Some(refused) = plan::check_method(&request.method) {
            return Ok((refused, None));
        }
        let names = path::resolve(&self.prefix, &request.path, self.dotfiles).map_err(|r| match r {
            Refusal::BadEncoding => 400u16,
            Refusal::Outside => 404,
        })?;
        let real = match self.find(&names) {
            Ok(real) => real,
            Err(404) if self.redirect && self.names_a_folder(&names, &request.path) => {
                // The path names no file. It may name a folder that holds an
                // `index.html`: then redirect to the slash form. `names_a_folder`
                // keeps a path whose decoded form already ends in a slash (a
                // raw `%2f`) from redirecting to a double slash.
                if self.directory_with_index(&names) {
                    let target = crate::location::location(&request.path, request.query.as_deref());
                    return Ok((Plan { status: 301, headers: vec![("Location", target)], body: None }, None));
                }
                return Err(404);
            }
            Err(e) => return Err(e),
        };
        let file = File::open(&real).map_err(open_status)?;
        let meta = file.metadata().map_err(open_status)?;
        if !meta.is_file() {
            return Err(404);
        }
        let modified = meta.modified().map_err(|_| 500u16)?;
        let (secs, nanos) = modified.duration_since(UNIX_EPOCH).map_or((0, 0), |d| (d.as_secs() as i64, d.subsec_nanos()));
        let name = names.last().map_or("", String::as_str);
        let plan = plan::plan(request, &Meta { name, len: meta.len(), secs, nanos }, now);
        Ok((plan, Some(file)))
    }

    fn directory_listing(&self, target: &str, now: i64) -> Result<Response, u16> {
        if target != self.prefix && !target.ends_with('/') && !target.ends_with("%2f") && !target.ends_with("%2F") {
            return Err(404);
        }
        let mut names = path::resolve(&self.prefix, target, false).map_err(|_| 404u16)?;
        names.pop();
        let real = self.real_inside(&names)?;
        if !real.is_dir() || !self.visible_path(&real) {
            return Err(404);
        }

        let base = listing::directory_url(&self.prefix, &names);
        let decoded_len: usize = names.iter().map(|name| 1 + name.len()).sum();
        let mut entries = Vec::new();
        // A folder that may not be read stays 404, as it is without listings.
        let on_disk = fs::read_dir(real).map_err(|e| if e.kind() == io::ErrorKind::PermissionDenied { 404 } else { open_status(e) })?;
        for (at, entry) in on_disk.enumerate() {
            // Stop even when most names would be filtered out. Returning a
            // partial list would make the selection depend on disk order.
            if at >= listing::MAX_ENTRIES {
                return listing_response(listing::page(&base, None), now);
            }
            let name = entry.map_err(open_status)?.file_name();
            let Some(name) = listing::entry_name(&name) else { continue };
            if names.len() >= MAX_DEPTH {
                continue;
            }
            names.push(name.to_string());
            let folder = self.listed_kind(&names);
            names.pop();
            if let Some(folder) = folder
                && decoded_len + 1 + name.len() + usize::from(folder) <= path::MAX_PATH
            {
                entries.push((name.to_string(), folder));
            }
        }
        entries.sort_unstable();
        listing_response(listing::page(&base, Some(&entries)), now)
    }

    /// Whether `names` is a folder, if a listing may show it: a file that
    /// opens, or a folder whose slash form gives its index or a listing.
    fn listed_kind(&self, names: &[String]) -> Option<bool> {
        let real = self.real_inside(names).ok()?;
        if !self.visible_path(&real) {
            return None;
        }
        let meta = fs::metadata(&real).ok()?;
        if meta.is_dir() {
            let mut index = names.to_vec();
            index.push("index.html".to_string());
            let answers = match self.find(&index) {
                Ok(index) => self.visible_path(&index) && File::open(index).is_ok(),
                Err(404) => fs::read_dir(real).is_ok(),
                Err(_) => false,
            };
            answers.then_some(true)
        } else {
            (meta.is_file() && File::open(real).is_ok()).then_some(false)
        }
    }

    /// Whether no name of `real` below the folder is a dotfile.
    fn visible_path(&self, real: &Path) -> bool {
        real.strip_prefix(&self.root).is_ok_and(|inside| inside.iter().all(|name| !name.as_encoded_bytes().starts_with(b".")))
    }

    /// The real path of the file `names` means, if it is a file under the folder.
    fn find(&self, names: &[String]) -> Result<PathBuf, u16> {
        let real = self.real_inside(names)?;
        // A pipe would block `open`, so look before opening.
        match fs::metadata(&real) {
            Ok(meta) if meta.is_file() => Ok(real),
            Ok(_) => Err(404),
            Err(e) => Err(open_status(e)),
        }
    }

    /// The real path of `names` under the served folder, if it resolves inside
    /// it and does not hide a name. Every link is resolved: the real path must
    /// lie under the real path of the folder, and a link inside the folder must
    /// not lead to a name that is hidden (unless dotfiles are served).
    fn real_inside(&self, names: &[String]) -> Result<PathBuf, u16> {
        let mut wanted = self.root.clone();
        wanted.extend(names);
        let real = fs::canonicalize(&wanted).map_err(|e| if e.kind() == io::ErrorKind::PermissionDenied { 403u16 } else { 404 })?;
        let Ok(inside) = real.strip_prefix(&self.root) else { return Err(404) };
        let hides = inside.components().enumerate().any(|(i, c)| match c {
            Component::Normal(name) => path::hidden(&name.to_string_lossy(), i == 0),
            _ => true,
        });
        if hides && !self.dotfiles {
            return Err(404);
        }
        Ok(real)
    }

    /// Whether `names` is a folder under the served folder whose `index.html`
    /// the slash form would serve: the folder and the index both pass the
    /// link and dotfile rules of `find`, so no redirect leads to a 404.
    fn directory_with_index(&self, names: &[String]) -> bool {
        if !self.real_inside(names).is_ok_and(|real| real.is_dir()) {
            return false;
        }
        let mut index = names.to_vec();
        index.push("index.html".to_string());
        self.find(&index).is_ok()
    }

    /// Whether the slash form of `target` names the `index.html` below `names`:
    /// the request names a folder, and adding the slash appends the index
    /// name. A path whose decoded form already ends in a slash (a raw `%2f`)
    /// already names the index file, and its slash form decodes to a double
    /// slash, which `path::resolve` refuses as an empty name; the prefix
    /// itself names the index file too, and its slash form names the same
    /// file. Neither is redirected: the location would be a 404.
    fn names_a_folder(&self, names: &[String], target: &str) -> bool {
        let mut slash = String::with_capacity(target.len() + 1);
        slash.push_str(target);
        slash.push('/');
        let Ok(form) = path::resolve(&self.prefix, &slash, self.dotfiles) else { return false };
        let mut want = names.to_vec();
        want.push("index.html".to_string());
        form == want
    }
}

fn listing_response(body: Vec<u8>, now: i64) -> Result<Response, u16> {
    let mut response = Response::new(200);
    response.body = body;
    response.header("Content-Type", "text/html; charset=utf-8")
        .and_then(|response| response.header("X-Content-Type-Options", "nosniff"))
        .and_then(|response| response.header("Date", &crate::date::format(now)))
        .map_err(|_| 500)
}

fn open_status(e: io::Error) -> u16 {
    match e.kind() {
        io::ErrorKind::NotFound => 404,
        io::ErrorKind::PermissionDenied => 403,
        _ => 500,
    }
}

/// A plan as a response: the body is the file, from its first byte.
fn finish(plan: Plan, file: Option<File>, now: i64) -> Response {
    let mut response = match (plan.body, file) {
        (Some((first, count)), Some(mut file)) => match file.seek(SeekFrom::Start(first)) {
            Ok(_) => Response::streaming_sized(plan.status, count, Pieces { file, left: count }),
            Err(_) => return finish(Plan { status: 500, headers: Vec::new(), body: None }, None, now),
        },
        _ if plan.status == 304 => Response::new(304),
        _ => Response::text(plan.status, message(plan.status)),
    };
    // `Date` on every answer (RFC 9110 section 6.6.1).
    let date = crate::date::format(now);
    for (name, value) in plan.headers.iter().map(|(n, v)| (*n, v.as_str())).chain([("Date", date.as_str())]) {
        response = match response.header(name, value) {
            Ok(with) => with,
            Err(_) => return Response::text(500, "internal server error"),
        };
    }
    response
}

fn message(status: u16) -> &'static str {
    match status {
        301 => "moved permanently",
        400 => "bad request",
        403 => "forbidden",
        404 => "not found",
        405 => "method not allowed",
        412 => "precondition failed",
        416 => "range not satisfiable",
        _ => "internal server error",
    }
}

/// The pieces of a file: at most `left` bytes in all, `PIECE` at a time.
struct Pieces {
    file: File,
    left: u64,
}

impl Iterator for Pieces {
    type Item = io::Result<Vec<u8>>;

    fn next(&mut self) -> Option<io::Result<Vec<u8>>> {
        if self.left == 0 {
            return None;
        }
        let mut piece = vec![0u8; self.left.min(PIECE as u64) as usize];
        loop {
            match self.file.read(&mut piece) {
                Ok(0) => {
                    self.left = 0;
                    return Some(Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the file got shorter while it was sent")));
                }
                Ok(n) => {
                    piece.truncate(n);
                    self.left -= n as u64;
                    return Some(Ok(piece));
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    self.left = 0;
                    return Some(Err(e));
                }
            }
        }
    }
}
