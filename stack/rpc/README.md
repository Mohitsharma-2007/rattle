# rpc

Server functions: write a function once, call it from the client like a local one, and it runs on the server over HTTP. Each function picks its wire format: JSON, CBOR (RFC 8949) or MessagePack. Tracking: [#258](https://github.com/openrattleorg/rattle/issues/258), [#339](https://github.com/openrattleorg/rattle/issues/339), [#340](https://github.com/openrattleorg/rattle/issues/340), [#341](https://github.com/openrattleorg/rattle/issues/341), [#336](https://github.com/openrattleorg/rattle/issues/336).

```rust
rpc::server_fn! {
    pub fn total(items: Vec<Item>, limit: f64) -> Result<f64, Refused> as Cbor {
        // runs on the server only
    }
}

// client
let sum = total::call(&HttpTransport::new("http://127.0.0.1:8080"), items, 50.0)?;
// server (built with --cfg rpc_server)
rpc::mount(&mut router, vec![total::route()]);
```

| Module | What it holds | Notes |
|---|---|---|
| `lib` | `server_fn!`, `call`, `Route`, `mount`, `Error` | `POST /rpc/NAME`; the body is the arguments as one array, the answer is `{"ok": v}` or `{"err": e}` |
| `wire` | `Wire`, `wire_struct!`, `wire_enum!` (from `json`) | Turns Rust values into the shared value tree and back, refusing other shapes |
| `context` | `Context`, `BadStatus` | What a body reads of the request and sets on its answer |
| `format` | `Format`, `encode`, `decode`, `Malformed` | The three formats over `json::Value` |
| `cbor` | CBOR | Shortest heads, definite lengths; reads half, single and double floats |
| `msgpack` | MessagePack | The smallest int, str, array and map forms |
| `transport` | `Transport`, `HttpTransport`, `Reply` | Through `client`; a test can give its own transport |

## The request and the answer

A body whose first argument is `cx: &mut Context` gets the call's context; `call` leaves it out. Through it a body reads `header`, `query`, `query_param` (decoded, `+` as a space), `cookie`, `peer` (the client's address) and the whole `request`, and sets `set_status`, `set_header` and `set_cookie` (a `session` `SetCookie`).

```rust
rpc::server_fn! {
    pub fn visits(cx: &mut Context) -> Result<u32, String> {
        let n = cx.cookie("visits").and_then(|v| v.parse().ok()).unwrap_or(0) + 1;
        cx.set_cookie(&SetCookie::new("visits", &n.to_string())).map_err(|e| format!("{e:?}"))?;
        Ok(n)
    }
}
```

The answer always carries `{"ok"|"err": …}` in the function's format, so a client reads the function's value at any status: a body that sets 401 and returns `Err` gives `Error::Failed`. A body cannot set the content type, length, framing or `Connection`, nor a status that has no body (1xx, 204, 205, 304). A second cookie of one name replaces the first.

`HttpTransport` keeps the cookies its server sets, for one origin, and sends them on each call: `Max-Age` of 0 or less deletes one; `Secure` cookies are never kept, since it speaks plain `http://`; `Domain`, `Path` and expiry times are not read. A browser transport leaves cookies to the browser.

## Middleware and sign-in

`Route::layer` wraps one function's handler in any `Fn(Handler) -> Handler`, which is what the `middleware` and `log` crates write (`|h| stack.wrap(h)` for a whole `middleware::Stack`); layers added first are outermost. For every function at once, wrap the router `mount` gives back. `Route::require` puts a sign-in check before the body:

```rust
let route = balance::route().require(|cx: &Context| {
    let v = session::signed::read(&keys, "session", cx.cookies(), now, &policy)
        .map_err(|_| Response::text(401, "sign in first"))?;
    Ok(User { name: String::from_utf8(v.payload).map_err(|_| Response::text(401, "sign in first"))? })
});
// in the body: let user = cx.user::<User>();
```

The check runs before the arguments are read, so a caller who is not signed in never gets a body decoded or run; its refusal is the whole answer, and the client sees `Error::Status(401, …)`. The check writes that answer itself, so it adds the `WWW-Authenticate` field its scheme needs (`auth::bearer::unauthorized` for bearer tokens). The body gets the user as the type the check gave, through `cx.user::<U>()`.

## Streams of events

`stream_fn!` declares a function whose body returns `Events<T>`: values with ids, sent as server-sent events (`text/event-stream`, WHATWG HTML section 9.2) as the body's iterator gives them.

```rust
rpc::stream_fn! {
    pub fn count(cx: &mut Context, from: u64) -> Result<Events<u64>, String> {
        let start = cx.last_event_id().and_then(|id| id.parse::<u64>().ok()).map_or(from, |n| n + 1);
        Ok(Events::new((start..).map(|n| Ok((n.to_string(), n)))))
    }
}
for n in count::subscribe(&transport, 1) { /* Result<u64, Error<String>> */ }
```

Arguments and events are JSON. The stream is written until the connection closes and ends with an `end` event, so a cut stream is never read as a whole one; an item that is an `Err` cuts it. A body's `Err` is the usual `{"err": …}` answer and ends the subscription with `Error::Failed`. A `Subscription` gives each value once: when a stream ends without `end` it waits the server's `retry` time (1 s until the server sets one, at most 60 s) and calls again with `Last-Event-ID`, which the body reads as `cx.last_event_id()` to go on after it. It gives up after 5 calls in a row with no event, and never calls again after an answer that is not a stream (4xx, 5xx, the function's error). `Transport::open` gives the answer as it arrives; `HttpTransport` uses `client::open`, and a transport that cannot stream keeps the default, which refuses. The parser (`rpc::sse`) keeps the specification's rules (CRLF, LF or CR line ends, a leading byte order mark, comments, one space after the colon, joined `data` lines, an `id` with NUL ignored, digits-only `retry`, no event without data) and limits a line to 64 KiB and one event's data to 1 MiB.

## Forms

`form_fn!` declares a function that takes the fields and files of a posted form (`Form`, with `get`, `all` and `file`), as `application/x-www-form-urlencoded` or `multipart/form-data` (RFC 7578).

```rust
rpc::form_fn! {
    pub fn save_profile(form: Form) -> Result<String, String> {
        let name = form.get("name").ok_or("no name")?;
        Ok(format!("{name}: {} bytes", form.file("picture").map_or(0, |f| f.bytes.len())))
    }
}
```

The page posts to `save_profile::action()` (`/rpc/save_profile`) with an ordinary `<form method="post" enctype="multipart/form-data" data-rpc>`, so it works with no script: the browser posts the form and the server answers `303 See Other` back to the page it came from (the `Referer` path when that page is on this host, else `/`; a body that sets `Location` chooses), or `422` with the body's error as JSON text. With a script, [`form.js`](form.js) `enhance(root)` posts every `data-rpc` form with `fetch` and `Accept: application/json` instead, and the form gets an `rpc-answer` event holding `{ok: …}` or `{err: …}` (or `rpc-error`); `send(action, formData)` does the post alone. From Rust, `save_profile::submit(&transport, &form)` posts the same way and gives the typed result. A browser posts forms across sites without asking first, so a form function refuses with 403, before the body runs, a request whose `Origin` names another host or whose `Sec-Fetch-Site` is not `same-origin`. A form holds at most 1000 fields and files; the server's body limit bounds its size.

## Sockets

`socket_fn!` declares a WebSocket at `GET /rpc/NAME` that both sides send typed messages over, each one a JSON text message of a `Wire` type.

```rust
rpc::socket_fn! {
    /// Says back each line, until the client closes.
    pub fn echo(socket: Socket<String, String>) {
        while let Ok(Some(line)) = socket.recv() {
            if socket.send(&line).is_err() { break; }
        }
    }
}
// client: let mut socket = echo::connect(&transport)?; socket.send(&"hi".into())?; socket.recv()?
```

The body gets `Socket<In, Out>` (it receives `In`, sends `Out`) on the connection's thread, and the client's `echo::connect(&transport)` gives `Socket<Out, In>`, with the transport's cookies in the handshake. `recv` gives `None` once the other side has closed; `close` closes from either side, and dropping a `Socket` (its component removed, its thread done) closes it too, waiting a second at most for the answer. A message that is not JSON of the type closes the socket with 1007, a binary one with 1003, and each is an error, never a message. `Route::require` checks run before the handshake, and their refusal is the answer; a page of another site is refused with 403, as for forms, since a browser sends cookies with a WebSocket from any page. Messages are at most 1 MiB (`socket::MAX_MESSAGE`). A page can use `new WebSocket("/rpc/echo")` and `JSON.stringify` directly; the signed-in user of a check does not reach the body yet.

## Uploads

`upload_fn!` declares a function whose body reads what the client sends as it arrives, so a file of any size is never whole in memory on either side.

```rust
rpc::upload_fn! {
    /// Stores a file under `name`, giving its length.
    pub fn store(upload: Upload, name: String) -> Result<u64, String> {
        let mut file = std::fs::File::create(dir().join(&name)).map_err(|e| e.to_string())?;
        std::io::copy(&mut upload, &mut file).map_err(|e| e.to_string())
    }
}
// client: store::send(&transport, &mut file, &mut |sent| bar.set(sent), "a.bin".to_string())
```

The client sends the bytes in parts of at most 256 KiB (`upload::PART`), each one request to `POST /rpc/NAME`, after a first request with the arguments; `progress` is called with the bytes the server has after each part. The body reads `Upload` as a `Read`, on a thread of its own, so it gets no `Context`: it reads shared state with `upload.state::<T>()`, and `Route::require` checks run on every part. A part waits while the body is still reading the one before, so a few parts at most are held at once. A part at the wrong offset is refused with 409 and changes nothing. A body may return before the end (a file over its limit): the client stops sending and gets its answer. A client that goes quiet for 60 s (`upload::IDLE`) makes the body's read fail with `TimedOut`, so it ends; at most 64 uploads per function are open at once (`upload::MAX_UPLOADS`). The protocol is described at the top of [`src/upload.rs`](src/upload.rs), so a page can speak it with `fetch`.

## Downloads

`download_fn!` declares a function that answers with bytes of any size, sent as the server reads them, so a file is never whole in memory on either side.

```rust
rpc::download_fn! {
    /// The file stored under `name`.
    pub fn fetch(name: String) -> Result<Download, String> {
        let file = std::fs::File::open(dir().join(&name)).map_err(|e| e.to_string())?;
        Ok(Download::new(file))
    }
}
// client: std::io::copy(&mut fetch::open(&transport, "a.bin".to_string())?, &mut out)
```

The body gives a `Download` over any `Read`; the server reads it 64 KiB at a time (`download::PIECE`) and writes each piece as a frame, then an end frame. On the client `open` gives a `Reader`, a `Read` that hands out the bytes as they arrive. A download cut before its end frame makes a read fail with `UnexpectedEof`, so a short file is never taken for a whole one; a source that fails partway sends its error's text, and the read fails with it after the bytes before. The function's own `Err` comes back from `open` as `Error::Failed`. The framing is described at the top of [`src/download.rs`](src/download.rs), so a page can read it with `fetch`.

## Shared state

What every function shares, set up once when the server starts (a database pool, a cache, a configuration), goes in a `State`, one value of each type, given to `mount_with`. A body reads it with `cx.state::<T>()`.

```rust
let state = rpc::State::new().with(Pool::open(&url)).with(Limits { per_page: 50 });
let router = Router::new().route("GET", "/health", health);   // your own routes
let router = rpc::mount_with(router, vec![list::route(), save::route()], state);
// in a body: let pool = cx.state::<Pool>().ok_or("no pool")?;
```

`cx.state::<T>()` is `None` when no value of that type was given, or when the functions were mounted with plain `mount`. Two values of one type panic at start. The state is shared, never copied per call, so a value that changes holds its own lock or atomic inside. The router given to `mount` or `mount_with` may hold any other routes (pages, files, a health check) as long as none is under `/rpc/`.

## Client and server builds

`server_fn!` always writes `name::call`. The route and the function body are written only under `--cfg rpc_server` (or in tests), so a client build does not hold the body, its constants or its secrets. A test compiles [`src/tests/shop.rs`](src/tests/shop.rs) both ways and looks for a secret string in each object file.

## What it does not do

- **postcard.** It needs the same Rust types on both ends and has no self-describing form; the three formats here all decode without the types.
- **Typed extractors.** A body reads the request through `Context`; there are no argument types that pull a header or cookie in by themselves.
- **A browser transport.** `HttpTransport` uses the socket client; a wasm `fetch` transport goes through `Transport` and is not written yet.
- **Byte strings, tags and extension types.** The value tree is JSON's, so CBOR byte strings and tags and MessagePack bin and ext are refused.

## Limits

Integers must be within ±(2^53 - 1), since they travel as JSON numbers. The side that reads refuses a larger one; the side that writes rounds it, so send such a number as a `String`. Nesting deeper than the JSON depth limit is refused, a length longer than the input, or arrays and maps that together promise more items than the input has bytes, is refused before any allocation, and a map with one key twice is refused. A function name is used once per router; `mount` panics on a second. The text of a non-200 answer is cut to 200 bytes in `Error::Status`.

## Tests

`stack/test.sh rpc`. One function is served over a real socket in every format with equal results; the encoders are checked against bytes from the specifications; malformed, trailing, deep and duplicate-key input is refused; a refused request never runs the body; a cookie set in one call is read in the next over a real socket; a body reads headers, query and cookies and sets status, headers and cookies, within the limits above; a protected function answers 401 and never runs until the caller signs in with a signed session cookie, and a layer sees every call to its function; a stream of five events whose first connection drops after two reaches the client once each, in order, with the second call resuming after id 2; the event parser reads the same whatever the split and line ends; a form with a file reaches its function with the same values posted with no script (multipart and URL-encoded, answered by a 303 back to the page), from `form.js` in Node.js (its own `FormData` and `fetch`), and from Rust; a form from another site never runs the body; the multipart reader keeps browsers' rules for names and refuses broken parts; `enhance` itself needs a page and is not yet run by a test; and a client build is checked to hold no server body.
