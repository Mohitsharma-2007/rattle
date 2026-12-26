//! `rpc`: server functions, called from the client like local ones.
//! See issues #258 (server functions), #339 (request access), #340
//! (middleware and sign-in), #341 (wire formats), #335 (streams of
//! events), #338 (forms) and #337 (uploads).
//!
//! Owns: the call protocol. A function declared with [`server_fn!`] is
//! one module: `NAME`, `FORMAT` and `call` on every build, and `route`
//! plus the body only when the crate is built with `--cfg rpc_server` (or
//! as its own tests), so a client build never holds the body, its imports
//! or its secrets.
//! `call` sends the arguments as one array to `POST /rpc/NAME` in the
//! function's format; the server answers 200 with `{"ok": value}` or
//! `{"err": value}`, so the function's own error type comes back typed.
//! A body that takes `cx: &mut Context` first reads the request through it
//! and may set the status, headers and cookies of the answer; the client
//! reads the answer by its content type, at any status.
//! `Route::layer` wraps one function in middleware (any `Fn(Handler) ->
//! Handler`, as `middleware` writes them), and `Route::require` puts a
//! sign-in check before the body: the check's refusal is the answer, and
//! the body never runs; its user reaches the body as `cx.user::<U>()`.
//! A function declared with [`stream_fn!`] answers with a stream of
//! events instead (`stream.rs`), read on the client as a `Subscription`
//! that reconnects where it left off. One declared with [`form_fn!`]
//! takes a posted form, with files (`form.rs`), from a page with or
//! without a script. One declared with [`socket_fn!`] is a WebSocket
//! (`socket.rs`) that both sides send typed messages over. One declared
//! with [`upload_fn!`] reads a body of any size as it arrives, a part at
//! a time (`upload.rs`); one declared with [`download_fn!`] answers with
//! bytes of any size, sent as they are made (`download.rs`).
//! Anything else (an unknown name, arguments of the wrong shape, a
//! panic, a dead connection) is a transport problem, never one of the
//! function's errors.
//!
//! Never absorbs: sockets (`server` and `client`) and the meaning of a
//! value (`json::Value` is the one model every format carries).
//!
//! The properties it keeps, tested in `tests.rs`: a call returns what the
//! body returned, the same in every format; a body's `Err` comes back as
//! `Error::Failed` with its typed value; a body of the wrong content type
//! gets 415, a body that does not decode or arguments of the wrong count
//! or type get 400, and the body never runs for either; every format's
//! decoder refuses truncated, trailing, too-deep and oversized input
//! without allocating for it; a cookie a body sets is sent back on the
//! next call; a body cannot set the fields or statuses that would break
//! the answer; a call refused by a sign-in check never decodes its
//! arguments or runs the body; a client build of a crate holds none of a
//! server function's body.

// So that `rpc::` paths, as programs write them, work in this crate's tests too.
extern crate self as rpc;

mod cbor;
mod context;
pub mod download;
mod format;
mod msgpack;
pub mod form;
pub mod socket;
pub mod sse;
mod state;
mod stream;
mod transport;
pub mod upload;

pub use context::{BadStatus, Context};
pub use download::Download;
pub use form::{BadForm, File, Form};
pub use format::{Format, Malformed};
pub use json::Value;
pub use socket::{Socket, SocketError};
pub use state::State;
pub use stream::{subscribe, Events, Subscription, DEFAULT_RETRY, EVENT_STREAM, MAX_FAILURES, MAX_RETRY};
pub use transport::{HttpTransport, Opened, Reply, Transport};
pub use upload::Upload;
pub use json::{wire_enum, wire_struct, Mismatch, Wire};

use http::response::Response;
use http::router::Router;
use server::{Call, Handler};
use std::any::Any;

/// Where every server function is mounted: `POST /rpc/NAME`.
pub const PREFIX: &str = "/rpc/";

/// The path of the function called `name`.
pub fn path(name: &str) -> String {
    format!("{PREFIX}{name}")
}

/// Why a call did not return the function's value.
#[derive(Clone, Debug, PartialEq)]
pub enum Error<E> {
    /// The function ran and returned this error.
    Failed(E),
    /// The server could not be reached, or the connection failed.
    Transport(String),
    /// The server answered something other than the function's answer: 400
    /// for arguments it could not read, 404 for an unknown function, 415
    /// for another format, 500 for a body that panicked. The text is the
    /// start of its body.
    Status(u16, String),
    /// The answer was 200 but not one this client can read.
    Malformed(&'static str),
}

/// How much of a refused answer's body `Error::Status` keeps.
pub(crate) const STATUS_TEXT: usize = 200;

/// Calls the server function `name`: what a declaration's `call` does.
pub fn call<T: Wire, E: Wire>(transport: &dyn Transport, name: &str, format: Format, args: Vec<Value>) -> Result<T, Error<E>> {
    let body = format.encode(&Value::Array(args));
    let reply = transport.post(&path(name), format.content_type(), body).map_err(Error::Transport)?;
    // Only `Route` answers in the function's format, so that is the
    // function's answer whatever its status (a body may set one); any
    // other answer at another status is the server's own.
    if reply.content_type.as_deref() != Some(format.content_type()) {
        return Err(refused(&reply, "the answer is not in the function's format"));
    }
    read_answer(format, &reply.body)
}

/// Posts `form` to the form function `name` as a script would, asking for
/// the function's answer instead of a page: what a declaration's `submit`
/// does, and what `form.js` does in the browser.
pub fn submit<T: Wire, E: Wire>(transport: &dyn Transport, name: &str, form: &Form) -> Result<T, Error<E>> {
    let (content_type, body) = form.to_multipart();
    let reply = transport.post_with(&path(name), &content_type, body, &[("accept", "application/json")]).map_err(Error::Transport)?;
    if reply.content_type.as_deref() != Some(Format::Json.content_type()) {
        return Err(refused(&reply, "the answer is not JSON"));
    }
    read_answer(Format::Json, &reply.body)
}

/// An answer that is not the function's: `Malformed` at a 2xx status,
/// else the server's own status and the start of its text.
fn refused<E>(reply: &Reply, malformed: &'static str) -> Error<E> {
    if (200..300).contains(&reply.status) {
        return Error::Malformed(malformed);
    }
    let end = reply.body.len().min(STATUS_TEXT);
    Error::Status(reply.status, String::from_utf8_lossy(&reply.body[..end]).into_owned())
}

/// Reads the `{"ok": …}` or `{"err": …}` envelope.
fn read_answer<T: Wire, E: Wire>(format: Format, body: &[u8]) -> Result<T, Error<E>> {
    let value = format.decode(body).map_err(|m| Error::Malformed(m.why))?;
    match value {
        Value::Object(mut entries) if entries.len() == 1 => {
            let (key, value) = entries.pop().expect("one entry");
            match key.as_str() {
                "ok" => T::from_value(&value).map_err(|m| Error::Malformed(m.0)),
                "err" => Err(Error::Failed(E::from_value(&value).map_err(|m| Error::Malformed(m.0))?)),
                _ => Err(Error::Malformed("the answer is neither ok nor err")),
            }
        }
        _ => Err(Error::Malformed("the answer is neither ok nor err")),
    }
}

/// What a body returned, as values.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Ok(Value),
    Err(Value),
}

impl Outcome {
    pub fn of<T: Wire, E: Wire>(result: Result<T, E>) -> Outcome {
        match result {
            Ok(v) => Outcome::Ok(v.to_value()),
            Err(e) => Outcome::Err(e.to_value()),
        }
    }
}

pub(crate) type Check = Box<dyn Fn(&mut Context<'_>) -> Result<(), Response> + Send + Sync>;
type Wrap = Box<dyn Fn(Handler) -> Handler + Send + Sync>;
type Run = Box<dyn Fn(&mut Context<'_>, &[Value]) -> Result<Answer, Mismatch> + Send + Sync>;

/// What running a body gave: one value, or a stream of them.
enum Answer {
    Done(Outcome),
    Stream(Events<Value>),
    Download(Download),
}

/// What a route reads: values in its format, or a form.
enum Kind {
    Values(Run),
    Form(form::FormRun),
    Socket(socket::SocketRun),
    Upload(upload::Uploads),
}

/// One server function, as the server mounts it.
pub struct Route {
    pub name: &'static str,
    pub format: Format,
    kind: Kind,
    checks: Vec<Check>,
    layers: Vec<Wrap>,
    state: std::sync::Arc<State>,
}

impl Route {
    /// `run` reads the arguments (a `Mismatch` is a 400) and runs the body.
    pub fn new(
        name: &'static str,
        format: Format,
        run: impl Fn(&mut Context<'_>, &[Value]) -> Result<Outcome, Mismatch> + Send + Sync + 'static,
    ) -> Route {
        Route { name, format, kind: Kind::Values(Box::new(move |cx, args| run(cx, args).map(Answer::Done))), checks: Vec::new(), layers: Vec::new(), state: Default::default() }
    }

    /// A stream function: `run` reads the JSON arguments and gives the
    /// events, or the function's error as a value.
    pub fn stream(
        name: &'static str,
        run: impl Fn(&mut Context<'_>, &[Value]) -> Result<Result<Events<Value>, Value>, Mismatch> + Send + Sync + 'static,
    ) -> Route {
        let run = move |cx: &mut Context<'_>, args: &[Value]| {
            Ok(match run(cx, args)? {
                Ok(events) => Answer::Stream(events),
                Err(e) => Answer::Done(Outcome::Err(e)),
            })
        };
        Route { name, format: Format::Json, kind: Kind::Values(Box::new(run)), checks: Vec::new(), layers: Vec::new(), state: Default::default() }
    }

    /// A download function: `run` reads the JSON arguments and gives the
    /// bytes, or the function's error as a value.
    pub fn download(
        name: &'static str,
        run: impl Fn(&mut Context<'_>, &[Value]) -> Result<Result<Download, Value>, Mismatch> + Send + Sync + 'static,
    ) -> Route {
        let run = move |cx: &mut Context<'_>, args: &[Value]| {
            Ok(match run(cx, args)? {
                Ok(bytes) => Answer::Download(bytes),
                Err(e) => Answer::Done(Outcome::Err(e)),
            })
        };
        Route { name, format: Format::Json, kind: Kind::Values(Box::new(run)), checks: Vec::new(), layers: Vec::new(), state: Default::default() }
    }

    /// A form function: `run` gets the fields and files of a form posted
    /// as URL-encoded or multipart data (see `form.rs` for its answers).
    pub fn form(name: &'static str, run: impl Fn(&mut Context<'_>, Form) -> Outcome + Send + Sync + 'static) -> Route {
        Route { name, format: Format::Json, kind: Kind::Form(Box::new(run)), checks: Vec::new(), layers: Vec::new(), state: Default::default() }
    }

    /// A socket function: `run` gets the WebSocket once the handshake is
    /// done, on the connection's thread, and the connection ends when it
    /// returns. It is mounted at `GET /rpc/NAME`.
    pub fn socket(name: &'static str, run: impl Fn(ws::blocking::Socket<Box<dyn http::response::Wire>>) + Send + Sync + 'static) -> Route {
        Route { name, format: Format::Json, kind: Kind::Socket(std::sync::Arc::new(run)), checks: Vec::new(), layers: Vec::new(), state: Default::default() }
    }

    /// An upload function: `run` reads the JSON arguments and gives the
    /// body, which reads the bytes as they arrive (see `upload.rs`).
    pub fn upload(
        name: &'static str,
        run: impl Fn(&[Value]) -> Result<upload::Started, Mismatch> + Send + Sync + 'static,
    ) -> Route {
        let kind = Kind::Upload(upload::Uploads::new(Box::new(run)));
        Route { name, format: Format::Json, kind, checks: Vec::new(), layers: Vec::new(), state: Default::default() }
    }

    /// Lets the body run only for a signed-in caller. `sign_in` reads the
    /// request and gives the user, or the answer for a caller who is not
    /// signed in (a 401, or a 403 for one who may not call this). It runs
    /// before the arguments are read; its user is `cx.user::<U>()` in the
    /// body. Checks run in the order they were added.
    pub fn require<U: Send + Any>(
        mut self,
        sign_in: impl Fn(&Context<'_>) -> Result<U, Response> + Send + Sync + 'static,
    ) -> Route {
        self.checks.push(Box::new(move |cx| {
            let user = sign_in(cx)?;
            cx.set_user(user);
            Ok(())
        }));
        self
    }

    /// Wraps this function's handler in `layer` (logging, a rate limit,
    /// compression): inside the layers added before, as `middleware::Stack`
    /// orders them. For every function at once, wrap the whole router.
    pub fn layer(mut self, layer: impl Fn(Handler) -> Handler + Send + Sync + 'static) -> Route {
        self.layers.push(Box::new(layer));
        self
    }

    /// Answers one call.
    pub fn answer(&self, call: &Call) -> Response {
        let run = match &self.kind {
            Kind::Values(run) => run,
            Kind::Form(run) => return form::answer(call, &self.checks, &self.state, run),
            Kind::Socket(run) => return socket::answer(call, &self.checks, &self.state, run),
            Kind::Upload(uploads) => return upload::answer(call, &self.checks, &self.state, uploads),
        };
        let (content_type, body) = (call.request.header("content-type"), call.body);
        if !content_type.map(media_type).is_some_and(|m| m.eq_ignore_ascii_case(self.format.content_type())) {
            return Response::text(415, &format!("send {}", self.format.content_type()));
        }
        let mut cx = Context::new(call, self.state.clone());
        for check in &self.checks {
            if let Err(refusal) = check(&mut cx) {
                return refusal;
            }
        }
        let args = match self.format.decode(body) {
            Ok(Value::Array(args)) => args,
            Ok(_) => return Response::text(400, "the arguments are not an array"),
            Err(m) => return Response::text(400, &format!("the body does not decode at byte {}: {}", m.at, m.why)),
        };
        let (key, value) = match run(&mut cx, &args) {
            Ok(Answer::Done(Outcome::Ok(v))) => ("ok", v),
            Ok(Answer::Done(Outcome::Err(e))) => ("err", e),
            Ok(Answer::Stream(events)) => return cx.apply(events.into_response()),
            Ok(Answer::Download(bytes)) => return cx.apply(bytes.into_response()),
            Err(m) => return Response::text(400, &format!("bad arguments: {}", m.0)),
        };
        let mut response = Response::new(200)
            .header("content-type", self.format.content_type())
            .expect("a format's content type is a valid field");
        response.body = self.format.encode(&Value::Object(vec![(key.to_string(), value)].into()));
        cx.apply(response)
    }

    /// A handler for `server`.
    pub fn handler(mut self) -> Handler {
        let layers = std::mem::take(&mut self.layers);
        let core: Handler = Box::new(move |call| self.answer(call));
        layers.iter().rev().fold(core, |inner, layer| layer(inner))
    }
}

/// The media type of a `Content-Type` field, without parameters.
fn media_type(field: &str) -> &str {
    field.split(';').next().unwrap_or("").trim()
}

/// Adds every route to `router` at its path. Two functions with one name
/// are a mistake in the program, so that panics at start, not at a call.
pub fn mount(router: Router<Handler>, routes: Vec<Route>) -> Router<Handler> {
    mount_with(router, routes, State::new())
}

/// `mount`, with `state` shared by every one of `routes`: a body reads it
/// with `cx.state::<T>()`. `router` may hold other routes (pages, files,
/// a health check) beside the functions, as long as none is at `/rpc/`.
pub fn mount_with(mut router: Router<Handler>, routes: Vec<Route>, state: State) -> Router<Handler> {
    let state = std::sync::Arc::new(state);
    let mut names: Vec<&str> = Vec::new();
    for mut route in routes {
        route.state = state.clone();
        assert!(!names.contains(&route.name), "two server functions are named {}", route.name);
        names.push(route.name);
        let method = if matches!(route.kind, Kind::Socket(_)) { "GET" } else { "POST" };
        router = router.route(method, &path(route.name), route.handler());
    }
    router
}

/// Declares a server function.
///
/// ```ignore
/// rpc::server_fn! {
///     /// Adds two numbers on the server.
///     pub fn add(a: f64, b: f64) -> Result<f64, Overflow> as Cbor {
///         if (a + b).is_finite() { Ok(a + b) } else { Err(Overflow) }
///     }
/// }
/// rpc::server_fn! {
///     /// Reads and sets a cookie: `cx` is not an argument of the call.
///     pub fn visits(cx: &mut Context) -> Result<u32, ()> {
///         let n = cx.cookie("visits").and_then(|v| v.parse().ok()).unwrap_or(0) + 1;
///         cx.set_cookie(&SetCookie::new("visits", &n.to_string())).map_err(|_| ())?;
///         Ok(n)
///     }
/// }
/// // client and server: add::call(&transport, 1.0, 2.0), visits::call(&transport)
/// // server only (--cfg rpc_server): rpc::mount(router, vec![add::route(), visits::route()])
/// ```
///
/// The format is `Json` when `as FORMAT` is left out. Every argument, the
/// value and the error implement [`Wire`]. A first argument written
/// exactly `NAME: &mut Context` is the [`Context`], given by the server and
/// left out of `call`. Imports that only the body needs go inside the
/// body, or behind `#[cfg(any(rpc_server, test))]`.
#[macro_export]
macro_rules! server_fn {
    (
        $(#[$meta:meta])*
        $vis:vis fn $name:ident ($cx:ident : &mut Context $(, $arg:ident : $ty:ty)* $(,)?) -> Result<$ok:ty, $err:ty> as $format:ident $body:block
    ) => {
        $crate::server_fn! { @expand [$(#[$meta])*] [$vis] $name [$cx] [$($arg: $ty),*] [$ok] [$err] $format $body }
    };
    (
        $(#[$meta:meta])*
        $vis:vis fn $name:ident ($cx:ident : &mut Context $(, $arg:ident : $ty:ty)* $(,)?) -> Result<$ok:ty, $err:ty> $body:block
    ) => {
        $crate::server_fn! { @expand [$(#[$meta])*] [$vis] $name [$cx] [$($arg: $ty),*] [$ok] [$err] Json $body }
    };
    (
        $(#[$meta:meta])*
        $vis:vis fn $name:ident ($($arg:ident : $ty:ty),* $(,)?) -> Result<$ok:ty, $err:ty> as $format:ident $body:block
    ) => {
        $crate::server_fn! { @expand [$(#[$meta])*] [$vis] $name [] [$($arg: $ty),*] [$ok] [$err] $format $body }
    };
    (
        $(#[$meta:meta])*
        $vis:vis fn $name:ident ($($arg:ident : $ty:ty),* $(,)?) -> Result<$ok:ty, $err:ty> $body:block
    ) => {
        $crate::server_fn! { @expand [$(#[$meta])*] [$vis] $name [] [$($arg: $ty),*] [$ok] [$err] Json $body }
    };
    (
        @expand [$(#[$meta:meta])*] [$vis:vis] $name:ident [$($cx:ident)?] [$($arg:ident : $ty:ty),*] [$ok:ty] [$err:ty] $format:ident $body:block
    ) => {
        $(#[$meta])*
        #[allow(non_snake_case)]
        $vis mod $name {
            #[allow(unused_imports)]
            use super::*;

            pub const NAME: &str = stringify!($name);
            pub const FORMAT: $crate::Format = $crate::Format::$format;

            /// Calls the function on the server.
            pub fn call(transport: &dyn $crate::Transport, $($arg: $ty),*) -> Result<$ok, $crate::Error<$err>> {
                $crate::call(transport, NAME, FORMAT, vec![$($crate::Wire::to_value(&$arg)),*])
            }

            /// The function as the server mounts it.
            #[cfg(any(rpc_server, test))]
            pub fn route() -> $crate::Route {
                $crate::Route::new(NAME, FORMAT, |context: &mut $crate::Context<'_>, args: &[$crate::Value]| {
                    let _ = &context;
                    let [$($arg),*] = args else {
                        return Err($crate::Mismatch("wrong number of arguments"));
                    };
                    $(let $arg: $ty = $crate::Wire::from_value($arg)?;)*
                    Ok($crate::Outcome::of(body($({ let $cx = &mut *context; $cx },)? $($arg),*)))
                })
            }

            #[cfg(any(rpc_server, test))]
            fn body($($cx: &mut $crate::Context<'_>,)? $($arg: $ty),*) -> Result<$ok, $err> $body
        }
    };
}

/// Declares a stream function: its body returns [`Events`], read on the
/// client as a [`Subscription`] that reconnects where it left off.
///
/// ```ignore
/// rpc::stream_fn! {
///     /// The numbers from `from`, one a second, resumed after the last one seen.
///     pub fn count(cx: &mut Context, from: u64) -> Result<Events<u64>, String> {
///         let start = cx.last_event_id().and_then(|id| id.parse::<u64>().ok()).map_or(from, |n| n + 1);
///         Ok(Events::new((start..).map(|n| { std::thread::sleep(ONE_SECOND); Ok((n.to_string(), n)) })))
///     }
/// }
/// // client and server: for n in count::subscribe(&transport, 1) { ... }
/// // server only (--cfg rpc_server): rpc::mount(router, vec![count::route()])
/// ```
///
/// The arguments and the events are JSON. A first argument written exactly
/// `NAME: &mut Context` is the [`Context`], as in [`server_fn!`].
#[macro_export]
macro_rules! stream_fn {
    (
        $(#[$meta:meta])*
        $vis:vis fn $name:ident ($cx:ident : &mut Context $(, $arg:ident : $ty:ty)* $(,)?) -> Result<Events<$item:ty>, $err:ty> $body:block
    ) => {
        $crate::stream_fn! { @expand [$(#[$meta])*] [$vis] $name [$cx] [$($arg: $ty),*] [$item] [$err] $body }
    };
    (
        $(#[$meta:meta])*
        $vis:vis fn $name:ident ($($arg:ident : $ty:ty),* $(,)?) -> Result<Events<$item:ty>, $err:ty> $body:block
    ) => {
        $crate::stream_fn! { @expand [$(#[$meta])*] [$vis] $name [] [$($arg: $ty),*] [$item] [$err] $body }
    };
    (
        @expand [$(#[$meta:meta])*] [$vis:vis] $name:ident [$($cx:ident)?] [$($arg:ident : $ty:ty),*] [$item:ty] [$err:ty] $body:block
    ) => {
        $(#[$meta])*
        #[allow(non_snake_case)]
        $vis mod $name {
            #[allow(unused_imports)]
            use super::*;

            pub const NAME: &str = stringify!($name);

            /// Subscribes to the stream; nothing is sent until the first value is asked for.
            pub fn subscribe(transport: &dyn $crate::Transport, $($arg: $ty),*) -> $crate::Subscription<'_, $item, $err> {
                $crate::subscribe(transport, NAME, vec![$($crate::Wire::to_value(&$arg)),*])
            }

            /// The function as the server mounts it.
            #[cfg(any(rpc_server, test))]
            pub fn route() -> $crate::Route {
                $crate::Route::stream(NAME, |context: &mut $crate::Context<'_>, args: &[$crate::Value]| {
                    let _ = &context;
                    let [$($arg),*] = args else {
                        return Err($crate::Mismatch("wrong number of arguments"));
                    };
                    $(let $arg: $ty = $crate::Wire::from_value($arg)?;)*
                    Ok(match body($({ let $cx = &mut *context; $cx },)? $($arg),*) {
                        Ok(events) => Ok(events.into_values()),
                        Err(e) => Err($crate::Wire::to_value(&e)),
                    })
                })
            }

            #[cfg(any(rpc_server, test))]
            fn body($($cx: &mut $crate::Context<'_>,)? $($arg: $ty),*) -> Result<$crate::Events<$item>, $err> $body
        }
    };
}

/// Declares an upload function: its body reads an [`Upload`], the bytes
/// the client sends, as they arrive, a part at a time, so a file of any
/// size is never whole in memory on either side.
///
/// ```ignore
/// rpc::upload_fn! {
///     /// Stores a file under `name`, giving its length.
///     pub fn store(upload: Upload, name: String) -> Result<u64, String> {
///         let mut file = std::fs::File::create(dir().join(&name)).map_err(|e| e.to_string())?;
///         std::io::copy(&mut upload, &mut file).map_err(|e| e.to_string())
///     }
/// }
/// // client: store::send(&transport, &mut file, &mut |sent| bar.set(sent), "a.bin".to_string())
/// // server only (--cfg rpc_server): rpc::mount(router, vec![store::route()])
/// ```
///
/// The body runs on a thread of its own, so it gets no [`Context`]; it
/// reads shared state with `upload.state::<T>()`, and `Route::require`
/// checks run on every part.
#[macro_export]
macro_rules! upload_fn {
    (
        $(#[$meta:meta])*
        $vis:vis fn $name:ident ($upload:ident : Upload $(, $arg:ident : $ty:ty)* $(,)?) -> Result<$ok:ty, $err:ty> $body:block
    ) => {
        $(#[$meta])*
        #[allow(non_snake_case)]
        $vis mod $name {
            #[allow(unused_imports)]
            use super::*;

            pub const NAME: &str = stringify!($name);

            /// Sends what `from` reads, calling `progress` with the bytes
            /// the server has after each part.
            #[allow(dead_code)]
            pub fn send(transport: &dyn $crate::Transport, from: &mut dyn ::std::io::Read, progress: &mut dyn FnMut(u64), $($arg: $ty),*) -> Result<$ok, $crate::Error<$err>> {
                $crate::upload::send(transport, NAME, vec![$($crate::Wire::to_value(&$arg)),*], from, progress)
            }

            /// The function as the server mounts it.
            #[cfg(any(rpc_server, test))]
            pub fn route() -> $crate::Route {
                $crate::Route::upload(NAME, |args: &[$crate::Value]| {
                    let [$($arg),*] = args else {
                        return Err($crate::Mismatch("wrong number of arguments"));
                    };
                    $(let $arg: $ty = $crate::Wire::from_value($arg)?;)*
                    Ok(Box::new(move |upload: $crate::Upload| $crate::Outcome::of(body(upload, $($arg),*))))
                })
            }

            #[cfg(any(rpc_server, test))]
            #[allow(unused_mut)]
            fn body(mut $upload: $crate::Upload, $($arg: $ty),*) -> Result<$ok, $err> $body
        }
    };
}

/// Declares a download function: its body gives a [`Download`], bytes of
/// any size that the server sends as they are read, so a file is never
/// whole in memory on either side.
///
/// ```ignore
/// rpc::download_fn! {
///     /// The file stored under `name`.
///     pub fn fetch(name: String) -> Result<Download, String> {
///         let file = std::fs::File::open(dir().join(&name)).map_err(|e| e.to_string())?;
///         Ok(Download::new(file))
///     }
/// }
/// // client: std::io::copy(&mut fetch::open(&transport, "a.bin".to_string())?, &mut out)
/// // server only (--cfg rpc_server): rpc::mount(router, vec![fetch::route()])
/// ```
///
/// The arguments are JSON. A read on the client fails if the download was
/// cut or its source failed, so a short file is never taken for a whole
/// one. A first argument written exactly `NAME: &mut Context` is the
/// [`Context`], as in [`server_fn!`].
#[macro_export]
macro_rules! download_fn {
    (
        $(#[$meta:meta])*
        $vis:vis fn $name:ident ($cx:ident : &mut Context $(, $arg:ident : $ty:ty)* $(,)?) -> Result<Download, $err:ty> $body:block
    ) => {
        $crate::download_fn! { @expand [$(#[$meta])*] [$vis] $name [$cx] [$($arg: $ty),*] [$err] $body }
    };
    (
        $(#[$meta:meta])*
        $vis:vis fn $name:ident ($($arg:ident : $ty:ty),* $(,)?) -> Result<Download, $err:ty> $body:block
    ) => {
        $crate::download_fn! { @expand [$(#[$meta])*] [$vis] $name [] [$($arg: $ty),*] [$err] $body }
    };
    (
        @expand [$(#[$meta:meta])*] [$vis:vis] $name:ident [$($cx:ident)?] [$($arg:ident : $ty:ty),*] [$err:ty] $body:block
    ) => {
        $(#[$meta])*
        #[allow(non_snake_case)]
        $vis mod $name {
            #[allow(unused_imports)]
            use super::*;

            pub const NAME: &str = stringify!($name);

            /// Calls the function; its bytes are read from the answer as they arrive.
            #[allow(dead_code)]
            pub fn open(transport: &dyn $crate::Transport, $($arg: $ty),*) -> Result<$crate::download::Reader, $crate::Error<$err>> {
                $crate::download::open(transport, NAME, vec![$($crate::Wire::to_value(&$arg)),*])
            }

            /// The function as the server mounts it.
            #[cfg(any(rpc_server, test))]
            pub fn route() -> $crate::Route {
                $crate::Route::download(NAME, |context: &mut $crate::Context<'_>, args: &[$crate::Value]| {
                    let _ = &context;
                    let [$($arg),*] = args else {
                        return Err($crate::Mismatch("wrong number of arguments"));
                    };
                    $(let $arg: $ty = $crate::Wire::from_value($arg)?;)*
                    Ok(body($({ let $cx = &mut *context; $cx },)? $($arg),*).map_err(|e| $crate::Wire::to_value(&e)))
                })
            }

            #[cfg(any(rpc_server, test))]
            fn body($($cx: &mut $crate::Context<'_>,)? $($arg: $ty),*) -> Result<$crate::Download, $err> $body
        }
    };
}

/// Declares a form function: its body gets the [`Form`] a page posted.
///
/// ```ignore
/// rpc::form_fn! {
///     /// Saves a profile: a name and a picture.
///     pub fn save_profile(form: Form) -> Result<String, String> {
///         let name = form.get("name").ok_or("no name")?;
///         Ok(format!("{name}: {} bytes", form.file("picture").map_or(0, |f| f.bytes.len())))
///     }
/// }
/// // the page: <form method="post" enctype="multipart/form-data" data-rpc action="/rpc/save_profile">
/// // client and server: save_profile::submit(&transport, &form)
/// // server only (--cfg rpc_server): rpc::mount(router, vec![save_profile::route()])
/// ```
///
/// The form works with no script: the browser posts it and is sent back
/// to the page it came from. With `form.js`, the page posts it itself and
/// gets the body's `ok` or `err`. A first argument written exactly
/// `NAME: &mut Context` is the [`Context`], as in [`server_fn!`].
#[macro_export]
macro_rules! form_fn {
    (
        $(#[$meta:meta])*
        $vis:vis fn $name:ident ($cx:ident : &mut Context, $form:ident : Form $(,)?) -> Result<$ok:ty, $err:ty> $body:block
    ) => {
        $crate::form_fn! { @expand [$(#[$meta])*] [$vis] $name [$cx] $form [$ok] [$err] $body }
    };
    (
        $(#[$meta:meta])*
        $vis:vis fn $name:ident ($form:ident : Form $(,)?) -> Result<$ok:ty, $err:ty> $body:block
    ) => {
        $crate::form_fn! { @expand [$(#[$meta])*] [$vis] $name [] $form [$ok] [$err] $body }
    };
    (
        @expand [$(#[$meta:meta])*] [$vis:vis] $name:ident [$($cx:ident)?] $form:ident [$ok:ty] [$err:ty] $body:block
    ) => {
        $(#[$meta])*
        #[allow(non_snake_case)]
        $vis mod $name {
            #[allow(unused_imports)]
            use super::*;

            pub const NAME: &str = stringify!($name);

            /// The path a page's `<form action>` posts to.
            pub fn action() -> String {
                $crate::path(NAME)
            }

            /// Posts the form as a script would and gives the body's answer.
            pub fn submit(transport: &dyn $crate::Transport, form: &$crate::Form) -> Result<$ok, $crate::Error<$err>> {
                $crate::submit(transport, NAME, form)
            }

            /// The function as the server mounts it.
            #[cfg(any(rpc_server, test))]
            pub fn route() -> $crate::Route {
                $crate::Route::form(NAME, |context: &mut $crate::Context<'_>, form: $crate::Form| {
                    let _ = &context;
                    $crate::Outcome::of(body($({ let $cx = &mut *context; $cx },)? form))
                })
            }

            #[cfg(any(rpc_server, test))]
            fn body($($cx: &mut $crate::Context<'_>,)? $form: $crate::Form) -> Result<$ok, $err> $body
        }
    };
}

/// Declares a socket function: a WebSocket at `GET /rpc/NAME` over which
/// the client and the body send each other typed messages.
///
/// ```ignore
/// rpc::socket_fn! {
///     /// Says back what it is told, until the client closes.
///     pub fn echo(socket: Socket<String, String>) {
///         while let Ok(Some(text)) = socket.recv() {
///             if socket.send(&text).is_err() { break; }
///         }
///     }
/// }
/// // client and server: let mut socket = echo::connect(&transport)?; socket.send(&"hi".into())?;
/// // server only (--cfg rpc_server): rpc::mount(router, vec![echo::route()])
/// ```
///
/// The body's `Socket<In, Out>` receives `In` and sends `Out`; the client's
/// is `Socket<Out, In>`. Messages are JSON text. The body runs on the
/// connection's thread; the socket closes when it returns.
#[macro_export]
macro_rules! socket_fn {
    (
        $(#[$meta:meta])*
        $vis:vis fn $name:ident ($socket:ident : Socket<$in:ty, $out:ty> $(,)?) $body:block
    ) => {
        $(#[$meta])*
        #[allow(non_snake_case)]
        $vis mod $name {
            #[allow(unused_imports)]
            use super::*;

            pub const NAME: &str = stringify!($name);

            /// Opens the socket: the client sends what the body receives.
            pub fn connect(transport: &$crate::HttpTransport) -> Result<$crate::Socket<$out, $in>, String> {
                $crate::socket::connect(transport, NAME)
            }

            /// The function as the server mounts it.
            #[cfg(any(rpc_server, test))]
            pub fn route() -> $crate::Route {
                $crate::Route::socket(NAME, |raw| body($crate::socket::Socket::from_raw(raw)))
            }

            #[cfg(any(rpc_server, test))]
            #[allow(unused_mut)]
            fn body(mut $socket: $crate::Socket<$in, $out>) $body
        }
    };
}

#[cfg(test)]
mod tests;
