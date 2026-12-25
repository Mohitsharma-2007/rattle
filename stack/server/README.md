# server

The I/O half of the Rattle back end: a `std::net` server that reads requests from a connection, routes each one with [`http`](../http/README.md), calls your handler and writes the answer. Every decision lives in the pure `http` crate. What remains here is a small amount of trusted I/O. Tracking: [#69](https://github.com/openrattleorg/rattle/issues/69).

```rust
use http::{response::Response, router::Router};
use server::{serve, Call, Handler};

let router = Router::new().route("GET", "/hello/:name", Box::new(|call: &Call| match call.param("name") {
    Some(name) => Response::text(200, &format!("hello, {name}")),
    None => Response::text(500, "internal server error"),
}) as Handler);
serve(std::net::TcpListener::bind("127.0.0.1:8080")?, router)?;
```

A handler gets a `Call`: the parsed `request`, the route's decoded `params`, the whole `body`, and `peer`, the client's address (`None` through `handle` on a stream that is not a socket). Behind a proxy `peer` is the proxy; read the client from a header the proxy sets only when you trust it.

**A handler must return an error, not panic.** Where this page says what happens when a handler or a streamed piece panics, it holds for a program built with `rustc` only. Rattle does not unwind: [a panic aborts](../../rattle/docs/REFERENCE.md#a-panic-aborts), so one request whose handler panics ends the whole server. Answer with a status such as 500 instead, let a streamed piece return its error, and use no `unwrap`, `expect`, `assert!` or indexing on what a request sent. How a server should outlive a panic under Rattle is not decided: [#1162](https://github.com/openrattleorg/rattle/issues/1162).

| Case | Answer |
|---|---|
| Malformed head (this includes an HTTP/1.1 request with no `Host`, with two, or with an invalid one) / head over 16 KiB / a coding other than `chunked` / HTTP 2+ | 400 / 431 / 501 / 505, and the handler never runs |
| Malformed chunked body / chunk lines or trailers too long / `Content-Length` and `Transfer-Encoding` together | 400 / 431 / 400 |
| Body over 1 MiB | 413, sent before the body is read (a chunked body, as soon as its sizes pass the limit) |
| Unknown path / known path, other method | 404 / 405 with `Allow` |
| Handler panics | 500, and the server keeps serving (built with rustc; a program built with Rattle aborts on a panic) |
| Handler built with `fallible` returns `Err(Failure)` | 500, the connection stays open, and the server keeps serving, under rustc and under Rattle |
| More than 256 connections open that are not switched (see "Switching protocols") | 503 straight away |
| The system has no file descriptor, memory or thread for one more connection | `accept` is tried again after a short wait, and a connection that gets no thread is answered 503; the server keeps serving. Only `ACCEPT_FAILURES` (600) failed accepts in a row, about a minute, end `serve`, with the last error |
| Client that takes over 10 s to send one request (from its first byte), or to take one response (or one piece of a streamed one), however slowly it keeps going; or idle for 10 s between requests | Connection closed. A head that comes in small pieces is searched once, not again from its start for each piece |
| `Expect: 100-continue` (HTTP/1.1) with a body | `100 Continue` before the body is read, unless the request gets its final answer at once (413, 404, 405) or some of the body has come already (RFC 9110 section 10.1.1) |
| `HEAD` | Answered as `GET`, without the body |
| Handler returns a status under 200 with no takeover (see "Switching protocols") | 501, and the connection stays open: an interim answer can't be the last one (RFC 9110 section 15) |
| Handler returns `Response::streaming(..)` | Pieces written as they come: chunked for HTTP/1.1, until the connection closes for HTTP/1.0, nothing for `HEAD`, 204 and 304. If a piece fails, no end is written and the connection closes; over TLS it closes with no `close_notify`, which is how a client knows that a body with no length was cut (over plain HTTP nothing can tell it) |
| Handler returns `Response::streaming_sized(.., length, ..)` | Pieces written as they are, with `Content-Length`. Pieces that end short of `length`, or would pass it, cut the body and close the connection, so the client sees a short body, never a wrong one that looks whole |
| The client is still sending when it has its last answer (a refused body, bytes after `Connection: close`, more than 100 pipelined requests) | The answer arrives whole: the server ends its own side, then reads and drops what comes until the client closes, for at most 2 s and 8 MiB (RFC 9112 section 9.6). Closing at once would send a reset, which can cost the client the answer. The connection counts as open until then. The same for a 503 of a full server: up to 64 such connections (`MAX_DRAINS`) are read from without holding up the next ones, and past that only what has already come is read |

An HTTP/1.1 connection is kept for up to 100 requests, and pipelined requests are answered in order. It is closed, with `Connection: close` in the last answer, after `Connection: close` (in any case, in any field, among other items), after any HTTP/1.0 request, after a streamed answer whose body ends with the connection (`Response::until_close`, which rpc's downloads and event streams use), after a refused request, after a 404 or 405 for a request that has a body, after a panic, and after the 100th request. A body (chunked ones too, decoded, trailers dropped) is always read in full before the handler runs, so none of it can be taken for the next request. The next request is read only after a streamed answer is written.

## HTTP/2

The same port speaks HTTP/2 with prior knowledge ([RFC 9113 section 3.3](https://www.rfc-editor.org/rfc/rfc9113#section-3.3)): a client that starts with the 24-byte preface `PRI * HTTP/2.0 ...` gets HTTP/2, and any other first bytes get HTTP/1.1 as before. Nothing is set up for it: `curl --http2-prior-knowledge http://127.0.0.1:8080/` works against any server built with `serve`. A handler is the same for both: it gets a `Call` with the same `Request` (`:method`, `:path` and `:authority` become the method, the path and query, and `Host`; several `cookie` fields become one; the version reads `(1, 1)`), and its `Response` is sent as HTTP/2 frames.

| What | How |
|---|---|
| Which version | The first 24 bytes. A byte that is not the preface's ends the look, so a short HTTP/1.1 request never waits. Only the whole preface makes it HTTP/2 |
| Streams | Received side by side, at most `MAX_STREAMS` (16) open at once (the 17th is refused with `REFUSED_STREAM`), but **answered one at a time**, in the order they are complete, on the connection's one thread. A slow handler holds up the other streams of its connection and nobody else |
| Waiting for the client's window | The connection keeps reading: PING, WINDOW_UPDATE, a reset and new requests are seen at once. A client that leaves a response without room for `TIMEOUT` ends the connection |
| Malformed request (RFC 9113 sections 8.2, 8.3) | `RST_STREAM` `PROTOCOL_ERROR`, the handler never runs. Malformed is: an upper-case name, a connection-specific field, `te` other than `trailers`, a pseudo-field late, twice or unknown, a missing `:method`, `:scheme` or `:path`, a `:path` that is not an absolute path, a NUL, CR or LF in a value or a blank at its ends, a bad `:authority`, a `host` that differs from it, a wrong `content-length` |
| `CONNECT` / more than 100 fields / body over 1 MiB | 501 / 431 / 413 (a body over the limit also gets `RST_STREAM` `NO_ERROR` after the answer, section 8.1, so the client stops sending) |
| Streamed body that fails or is not as long as promised | `RST_STREAM` `INTERNAL_ERROR`, never `END_STREAM`: the client sees a cut body, never a wrong one that looks whole |
| `101` | 501: there is no upgrade in HTTP/2, and a WebSocket over it (RFC 8441) is not built |
| Handler panics | 500 on that stream; the connection goes on |
| Protocol error by the client | `GOAWAY` and the connection ends. Requests that had arrived but were not answered yet are dropped, so the stream named in `last_stream` may not have been answered |
| Stop | `GOAWAY` `NO_ERROR` once the request in hand is answered; the deadline cuts what is left |
| Idle for `TIMEOUT` with no request in progress (PING does not count) | `GOAWAY` `NO_ERROR`, then closed |
| Request not complete `TIMEOUT` after its first frame | `RST_STREAM` `CANCEL` |

Limits of this first slice: no `Upgrade: h2c` (RFC 9113 removed it), no server push (the connection tells the client `ENABLE_PUSH` 0), no WebSocket over HTTP/2, no priorities (ignored, as RFC 9113 deprecates them), no cap on the number of requests one connection carries (HTTP/1.1 has `MAX_REQUESTS`), `Response::until_close` is sent as any streamed body, trailers of a request are dropped and a response has none. A connection counts as one of `MAX_CONNECTIONS`, however many streams it has, and may hold up to `MAX_STREAMS` request bodies of 1 MiB at once.

## Many connections on a few threads

`serve` starts a thread for each connection. That is simple and gives each handler a thread of its own, but a thread costs memory and time to switch, so a server that holds thousands of mostly idle keep-alive connections is better served by waiting for all of them in one place. `Server::serve_async` does that with the [`runtime`](../runtime/README.md) crate: a few event-loop threads, each running an executor that waits for the sockets of its share of the connections with one `poll(2)` (`WSAPoll` on Windows), so an idle connection is a small task and a socket, not a thread.

```rust
use server::{AsyncConfig, Server};

let server = Server::new(std::net::TcpListener::bind("127.0.0.1:8080")?)?;
let stopper = server.stopper();          // `stop` works as for `serve`
server.serve_async(router, AsyncConfig { loops: 2, workers: 8, ..AsyncConfig::default() })?;
```

`serve_async(listener, router)` is the same with the defaults and no way to stop it. `serve` stays what it is and is still the default: handlers are ordinary blocking code, and with a thread each, one that waits for a database or for another request cannot hold up the rest. Use `serve_async` for a server with many connections and handlers that are quick.

| Case | What happens |
|---|---|
| Threads | `loops + workers`, from the start, whatever the number of connections (`Stopper::async_threads` says how many; the test counts the threads of the process). Defaults: 2 loops, 8 workers |
| Connections open | Up to `max_connections` (default `MAX_ASYNC_CONNECTIONS`, 10,000, not counting switched ones); one more gets 503 straight away. What bounds it first is the number of files the program may open |
| A handler | Runs on a worker, never on a loop, so a handler that waits does not keep another connection from being read, answered or timed out. At most `workers` handlers run at the same time; the other requests wait their turn. A handler that waits for another request's handler to finish needs more workers than it has waiting |
| A streamed answer | Each piece is made on a worker and written by the loop as the client takes it |
| Everything above in the first tables | The same, in the same order: a request gets the same bytes in both modes (the tests ask the thread mode and this one for each request and compare), and the limits, timeouts (`AsyncConfig::timeout`, `TIMEOUT` by default), `100 Continue`, keep-alive, `Connection: close` and the 100 requests of a connection are the ones of `serve` |
| A `101` | The head is written and the socket is given to `then` on a thread of its own, since it runs blocking code for as long as it likes. Such threads are counted in `async_threads` and bounded by `MAX_UPGRADED`, like the connections |
| A stop | As for `serve`, except that a connection that waits for a request is closed at once, not within `IDLE_TICK`: its task is woken, so nothing looks at a flag every 50 ms. The event loops are woken as well, so `stop` makes no connection of its own and `Report::woken` is always true |
| `accept` fails | As for `serve`: tried again after a short wait, and only `ACCEPT_FAILURES` in a row end it. There is no thread to start for a connection, so that case does not occur |
| HTTP/2 | Not served (`serve` speaks it, see "HTTP/2" above): the 24-byte preface of HTTP/2 with prior knowledge is not an HTTP/1.1 request, so it gets `400` and the connection is closed, and no handler runs. Use `serve` for HTTP/2 |
| A transport that is not `Plain` | Not served: it sets a connection up with blocking calls. Use `serve` until there is a TLS that can wait without a thread |

## Switching protocols

A handler that answers `101` with `Response::switching(then)` (a WebSocket handshake, say) gets the stream (a `Box<dyn http::response::Wire>`: `Read + Write + Send` and the two timeouts; the socket itself on plain HTTP, the TLS stream over HTTPS): the server writes the head, then calls `then(stream, early)` on the connection's thread, where `early` are the bytes the client sent after its request. The connection is closed when `then` returns, and a panic in it is caught. The read timeout is taken off (the new protocol keeps its own), the write timeout stays. A switch is refused, with `Connection: close`, when it cannot be served: `501` from `handle` (no socket to give), `503` when the connection is closing anyway (`Connection: close`, HTTP/1.0, the 100th request, a stop) or for `HEAD`. A switched connection does not count in the 256 of `MAX_CONNECTIONS`, which are for requests: it counts in `MAX_UPGRADED` (256), and past that a switch is refused with a `503`. A stop cuts switched connections at its deadline, like any other.

## Stopping cleanly

```rust
let server = server::Server::new(listener)?;
let stopper = server.stopper();          // Clone, Send, Sync: hand it to any thread
std::thread::spawn(move || {
    // when your program decides to stop:
    let report = stopper.stop(std::time::Duration::from_secs(10));
    eprintln!("{} connection(s) cut off", report.cut_off);
});
server.serve(router)?;                   // returns once the stop is done
```

`serve(listener, router)` is the same server that nobody can stop.

| At the stop | What happens |
|---|---|
| New connection | Refused: the listener is closed, the system turns it away |
| Connection waiting for a request | Closed within 50 ms (it checks the flag; waking a blocked read from another thread does not work on Windows) |
| Request being read or answered | Finished; the answer says `Connection: close`. Requests pipelined behind it are not started |
| Answered, and waiting for the client to close | Closed within 50 ms, or at once at the deadline |
| Still open at the deadline | Cut off, and counted in `Report::cut_off`. A handler may keep running; exit the program after `serve` returns |

`accept` of `serve` is woken by a connection to the listener's own address, so there is no busy waiting. For a listener on `0.0.0.0` or `::` that is loopback; if nothing can connect there, `Report::woken` is false and the loop ends at the next connection from anyone. A full connection limit does not block it. A request still in transit at the very moment of the stop may be dropped.

SIGTERM doesn't stop it yet: std can't catch a signal, and `stack/` allows neither `unsafe` nor crates. So your program decides when to call `stop`, and one that can catch signals calls it from there.

## Transports

`Server` is plain HTTP. `Server::with_transport(listener, transport)` serves another way of turning a socket into a stream, a type that implements `Transport` ([`https`](../https/README.md) has the one for TLS); the accept loop, the limits, the timeouts and `stop` are the same code for all of them.

```rust
pub trait Transport: Send + Sync + 'static {
    type Stream: Wire + 'static; // Read + Write + Send + the two timeouts of the socket under it
    const RAW: bool;
    fn accept(&self, socket: &Arc<TcpStream>, deadline: Instant) -> io::Result<Self::Stream>;
    fn is_secure(&self) -> bool;
    fn speaks_http2(&self, stream: &Self::Stream) -> bool { false } // a default
    fn abandon(&self, stream: Self::Stream);
}
```

`accept` runs on the connection's own thread before its first request. A transport that is `RAW` (`Plain`) has nothing to do there, and nothing below applies to it: it behaves as before. For any other:

| Case | What happens |
|---|---|
| `accept` takes longer than `HANDSHAKE_TIMEOUT` (10 s) in total | It is given the `deadline` and must fail with `TimedOut` by then; the connection is closed |
| `accept` returns an error or panics | The connection is closed with no answer from the server (the transport sends what its protocol says first), and counted in `Stopper::handshakes().failed` |
| `MAX_HANDSHAKES` (64) connections are in `accept` already | The new one is closed at once, with no bytes, and counted in `handshakes().refused`. Established connections keep their places, and a slow client can hold only these 64 of the 256 of `MAX_CONNECTIONS`; a client that reconnects without end holds them for as long as it does, so a public server also wants a proxy or a limit per address |
| An answer broke off, or the connection failed | The server gives the stream to `abandon`, not to `drop`: the client must be able to tell this end from the end of a whole answer, so a transport with a goodbye of its own leaves it out |
| A `stop` while connections are in `accept` | They are cut at once (they have no request to finish) |
| `MAX_CONNECTIONS` reached | The new connection is closed with no answer (a raw transport answers 503, as before) |
| A `101` | Works as on plain HTTP: `then` gets the transport's stream as a `Box<dyn Wire>`, and the server takes the read timeout off it (a TLS stream keeps what it has read and what it has not yet written, so the new protocol sees a stream of bytes) |

`Server::is_secure()` says what `Transport::is_secure` says; the server does nothing with it. A program that sets `Secure` on cookies or redirects to `https://` asks it. `Call` is unchanged.

### HTTP/2 over TLS

A transport that has agreed on HTTP/2 by other means than the first bytes says so in `Transport::speaks_http2`, which is asked once per connection, after `accept`, with the stream it made. For TLS that is ALPN `h2` ([`https`](../https/README.md) says it when `h2` was chosen). Then the server runs HTTP/2 on the stream at once: it does not look for the preface to decide (RFC 9113 section 3.3 says that HTTP/2 over TLS must use ALPN, and the look is for cleartext, so a transport that is not `RAW` never has it), and the preface must be the first bytes that the client sends (section 3.4). A client that sends something else, HTTP/1.1 text for example, gets no HTTP/1.1 answer and the connection ends. The handlers, the limits and the table above are the same as for prior knowledge, and the default answer is `false`: HTTP/1.1. The method is the one new public name; the `h2` module stays private.

## HTTPS

There is no TLS in this crate: it stays small, and a plain-HTTP program does not build or link the crypto. [`https`](../https/README.md) serves the same routes over TLS 1.3 (`https::serve(listener, router, tls)`), as a `Transport` (see above). It is tested and not proved and has had no outside review, so until it has ([the plan](../../rfcs/0398-https.md), [#271](https://github.com/openrattleorg/rattle/issues/271)) put a reverse proxy in front of a public server that ends TLS: Caddy, nginx, or the load balancer of your cloud provider.

- **Bind to an address that only the proxy can reach**: `127.0.0.1`, or a private network. Never a public address. Whoever reaches this server directly sends passwords and cookies in the clear.
- **Let the proxy redirect `http://` to `https://`, and turn on HSTS there** (`Strict-Transport-Security`), so that a browser doesn't try plain HTTP again.
- **The peer's address is the proxy's.** A client can send `X-Forwarded-For` too, so believe such a header only if your proxy overwrites it.
- **Don't write TLS, key exchange or signatures in an app.**

With [Caddy](https://github.com/caddyserver/caddy), which gets and renews the certificate by itself, the whole configuration is:

```
app.example.com {
	header Strict-Transport-Security "max-age=31536000"
	reverse_proxy 127.0.0.1:8080
}
```

## Tests

Each case in the tables above has a test (the async mode's in `src/tests/asynch.rs`) (the transport ones with a small greeting protocol that can be left half done, in `src/tests/transport.rs`), run over an in-memory pipe (a byte at a time and all at once) and over a real loopback socket.

```sh
stack/test.sh server
python3 -B stack/server/h2-curl.py PROGRAM  # against curl --http2-prior-knowledge, if curl has HTTP/2
```

The HTTP/2 cases (`src/tests/h2.rs`; the last four use a transport that says `speaks_http2`, with and without HTTP/2, an HTTP/1.1 request sent to the one that does, and a client that still sends when that one gives its connection up) send raw bytes (preface, SETTINGS, HEADERS, DATA) and read the frames that come back with a client's HPACK decoder: a GET, a body in two frames, two streams on one connection in both orders, each malformed request above, a body over the limit, the errors, streamed bodies, a stop, the timeouts, a response that waits for the client's window over a real socket, and an HTTP/1.1 client and an HTTP/2 client on one port. `h2-curl.py` starts a program built with `serve` (the `notes` example) and asks it for `/health` and a page over HTTP/2 with curl; it is not part of `test.sh`, and says so when curl has no HTTP/2.
