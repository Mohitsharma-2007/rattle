//! Oracle Cloud: a function in a container, by the container contract of Fn,
//! the open project that the service runs.
//!
//! The platform connects to a Unix socket that the function makes at
//! `FN_LISTENER`, and sends one `POST /call` per call. Behind an API gateway
//! the client's request is in the headers of that call (`Fn-Intent:
//! httprequest`), and the answer goes back the same way.
//!
//! Owns: the socket, and those headers.
//! Never absorbs: a direct call (no gateway): the app gets `POST /call`.

use crate::event::BadEvent;
use crate::request::{is_framing, refusal, target_of, unchanged, Request};
use http::response::Response;
use http::router::Router;
use server::{Call, Handler};
use std::fs;
use std::io::{self, ErrorKind};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;

/// The longest path of a socket that the contract allows.
const MAX_PATH: usize = 107;
/// What a client's header is called in a call.
const CLIENTS: &str = "Fn-Http-H-";

/// Serves `router` at the socket that `FN_LISTENER` names, until it fails.
pub fn run(router: Router<Handler>) -> io::Result<()> {
    let variable = |name: &str| std::env::var(name).ok();
    serve(&socket_path(variable("FN_FORMAT").as_deref(), variable("FN_LISTENER").as_deref())?, router, None).map(drop)
}

/// The path in `listener`, the value of `FN_LISTENER`.
pub(crate) fn socket_path(format: Option<&str>, listener: Option<&str>) -> io::Result<PathBuf> {
    let bad = |what| Err(io::Error::new(ErrorKind::InvalidInput, what));
    if format.is_some_and(|format| format != "http-stream") {
        return bad("FN_FORMAT is not http-stream");
    }
    match listener.and_then(|listener| listener.strip_prefix("unix:")) {
        Some(path) if path.starts_with('/') && path.len() <= MAX_PATH => Ok(PathBuf::from(path)),
        _ => bad("FN_LISTENER is not unix: and an absolute path"),
    }
}

/// Serves `router` at a socket at `path`, for at most `limit` connections,
/// and says how many it took. The platform opens one at a time and sends its
/// calls there, one after the other.
pub fn serve(path: &Path, router: Router<Handler>, limit: Option<usize>) -> io::Result<usize> {
    let socket = Socket::new(path)?;
    let router: Arc<Router<Handler>> =
        Arc::new(Router::new().fallback(Box::new(move |call| invoke(call, &router).unwrap_or_else(|bad| refusal(&bad)))));
    let mut open = Vec::new();
    let mut taken = 0;
    while limit.is_none_or(|limit| taken < limit) {
        let mut stream = match socket.listener.accept() {
            Ok((stream, _)) => stream,
            Err(e) if matches!(e.kind(), ErrorKind::Interrupted | ErrorKind::ConnectionAborted) => continue,
            Err(e) => return Err(e),
        };
        taken += 1;
        let router = router.clone();
        open.retain(|thread: &thread::JoinHandle<()>| !thread.is_finished());
        // On a thread of its own, so that a connection the platform forgot
        // does not hold up its next one. An error is that connection's.
        open.push(thread::Builder::new().spawn(move || drop(server::handle(&mut stream, &router)))?);
    }
    for thread in open {
        let _ = thread.join();
    }
    Ok(taken)
}

/// The listening socket, whose files are removed at the end.
struct Socket {
    listener: UnixListener,
    made: PathBuf,
    link: PathBuf,
}

impl Socket {
    /// The platform connects as soon as the file is there, and as another
    /// user. So the socket is made beside it, gets its permissions, and only
    /// then its name.
    fn new(path: &Path) -> io::Result<Socket> {
        let made = path.with_file_name(".fn");
        let listener = UnixListener::bind(&made)?;
        let socket = Socket { listener, made, link: path.to_owned() };
        fs::set_permissions(&socket.made, fs::Permissions::from_mode(0o666))?;
        symlink(".fn", path)?;
        Ok(socket)
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        // Only a link of ours: what was there before stays.
        if fs::read_link(&self.link).is_ok_and(|to| to == Path::new(".fn")) {
            let _ = fs::remove_file(&self.link);
        }
        let _ = fs::remove_file(&self.made);
    }
}

fn invoke(call: &Call, router: &Router<Handler>) -> Result<Response, BadEvent> {
    if call.request.path != "/call" {
        return Ok(Response::text(404, "not found"));
    }
    if !call.request.header("Fn-Intent").is_some_and(|intent| intent.eq_ignore_ascii_case("httprequest")) {
        return unchanged(call, router);
    }
    // The contract calls it by the first name, and its example by the second.
    let method = call.request.header("Fn-Http-Method").or_else(|| call.request.header("Fn-Http-Request-Method"));
    let method = method.ok_or(BadEvent::Missing("Fn-Http-Method"))?;
    let url = call.request.header("Fn-Http-Request-Url").ok_or(BadEvent::Missing("Fn-Http-Request-Url"))?;
    let mut request = Request::new(method, &target_of(url))?;
    for (name, value) in &call.request.headers {
        match name.get(..CLIENTS.len()).filter(|start| start.eq_ignore_ascii_case(CLIENTS)) {
            // `Fn-` names are the platform's: a client does not get to say
            // its own call id. The type comes under its own name.
            Some(_) => {
                let name = &name[CLIENTS.len()..];
                if !starts_with_fn(name) && !name.eq_ignore_ascii_case("content-type") {
                    request.header(name, value)?;
                }
            }
            None if ["content-type", "fn-call-id", "fn-deadline"].contains(&name.to_ascii_lowercase().as_str()) => request.header(name, value)?,
            None => {}
        }
    }
    let answer = request.answer(call.body, router)?;
    let mut response = Response::new(200).header("Fn-Http-Status", &answer.status.to_string()).map_err(|_| BadEvent::NoAnswer)?;
    for (name, value) in answer.headers.iter().filter(|(name, _)| !is_framing(name)) {
        let name = if name.eq_ignore_ascii_case("content-type") { name.clone() } else { format!("{CLIENTS}{name}") };
        response = response.header(&name, value).map_err(|_| BadEvent::NoAnswer)?;
    }
    response.body = answer.body;
    Ok(response)
}

fn starts_with_fn(name: &str) -> bool {
    name.get(..3).is_some_and(|start| start.eq_ignore_ascii_case("fn-"))
}
