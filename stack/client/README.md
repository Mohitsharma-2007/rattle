# client

An HTTP/1.1 client for the Rattle back end, on `std::net`: it connects, writes one request and reads the answer. Every decision lives in pure modules with no I/O (`url`, `request`, `response`, `cookie`, `public_suffix`), so they can be proved; what remains in `lib.rs` is a small amount of trusted I/O. Tracking: [#280](https://github.com/openrattleorg/rattle/issues/280).

`http://` is plain: use it for services on a private network, never across the internet. **`https://` and `wss://` are TLS 1.3 ([#271](https://github.com/openrattleorg/rattle/issues/271)) and need `Options.tls`, the roots to trust** (DER certificates, `client::Roots`). Without them the URL is refused with `BadUrl` before any connection is made: there is no way to ask for no check, and nothing is downgraded to plain. The server's certificate must chain to one of the roots, be for the host of the URL (the name that is checked, as written there), and be valid now (the system clock, read once for each handshake); a chain has to come in the order that the server signed it (the server's certificate, then its issuer, and so on), because path building comes with the second part of `x509::verify`. **This code has had no outside review** (see `tls` and `x509`). The client offers ChaCha20-Poly1305 and, after it, AES-128-GCM, with X25519 or P-256 key exchange; a server that needs AES-256-GCM cannot be reached yet.

```rust
use client::{request::Request, send, Options, Roots};

let mut roots = Roots::new();
roots.add_der(&std::fs::read("ca.der")?)?;
let options = Options { tls: Some(std::sync::Arc::new(roots)), ..Options::default() };
let answer = send(&Request::new("GET", "https://example.com/")?, &options)?;
```

A failed handshake is `Error::Tls(..)`, whose text says what to fix: the certificate is not valid for the name that was asked for, a certificate in the chain has expired or is not valid yet, the certificate has no path to a trusted root, an alert of the server's. A connection that ends **without `close_notify`** is `Error::Tls(Truncated)` (from `open`, a body that is read later gives an `io::Error` of kind `UnexpectedEof` that says so), also when it ends after the last byte of a body that has no length: the answer might have been cut, and a cut cannot be told from an end otherwise.

```rust
use client::{request::Request, send, Options};

let request = Request::new("POST", "http://10.0.0.5:8080/notes")?
    .header("Content-Type", "application/json")?
    .body(br#"{"text":"hi"}"#);
let answer = send(&request, &Options::default())?;
println!("{} {}", answer.status, String::from_utf8_lossy(&answer.body));
```

| Part | What it does |
|---|---|
| `Url::parse` | `http://` and `https://` (`secure`). A host name, an IPv4 address or `[IPv6]`, and a port (default 80, 443 for `https`). A host that ends in a number but is not a dotted-decimal IPv4 address (`1.2.3`, `0x7f.1`, `0x7f000001`) is refused, since the system resolver would dial an address the caller never saw. `user@host` is refused, the fragment is dropped, an empty path becomes `/`. `is_private()` says whether a cookie or token may go there: over TLS, or to this machine |
| `Request` | `new(method, url)` takes `GET`, `HEAD`, `POST` or any other token. `header` and `body` add your own fields and body. `expect_continue()` opts into `Expect: 100-continue`. `Host`, `Content-Length`, `Transfer-Encoding` and `Connection` are written by the client and refused if you set them; a method, name or value that could split the request is refused when you give it |
| `send` | One request for each connection, always `Connection: close`. Skips up to 8 `1xx` answers and returns the final one. A 4xx or 5xx is an answer, not an error, also when it comes before the server has read the whole body A request with `expect_continue()` sends `Expect: 100-continue` (RFC 9110 section 10.1.1): the head goes first, the client waits for `100 Continue` with a short deadline (never past `timeout`), then sends the body. A final status instead of `100` (a `401` or `417` say) is returned without the body being sent; other `1xx` answers are skipped; if no answer arrives in time the body is sent anyway |
| `open` | Like `send`, but gives the head once it is read and a `Body` to read as it arrives (a stream of events). Connecting, writing and the head share the timeout; then each read waits at most the timeout, so a stream lasts while data keeps coming. A body with a length ends there, and a close before it is an `UnexpectedEof` error; so does a chunked one at its last chunk, with the coding removed (a broken one is `InvalidData`). A stream is not held, so `max_body` bounds only a body whose length is told: count what you read |
| `pool::Pool` | A pool of idle connections. `send` takes `&self`, so any number of threads can share one pool; it takes an idle connection to the host when it has one and puts it back when the answer was read whole, is HTTP/1.1 (an HTTP/1.0 answer is never kept), neither side said `close`, no byte came after the end of the answer, and the body did not end at the connection close (RFC 9112 section 9.3); a write that failed, or a request that carried a body with an error answer, is not pooled, because the server may not have read the whole request. An idle connection is peeked before reuse without blocking: any byte waiting or an end of file means it is dropped and a fresh one is taken. Limits: `per_host` idle connections to one host (compared case-insensitively, an IPv6 address in any text form; a host at its limit gives up its longest-idle connection and keeps the new one), `total` in all (when full, the connection that has been idle longest is dropped and the new one is kept), and an `idle` time after which an idle connection is dropped, counted from when it was returned and measured against a clock that is passed in. A request that fails because a reused connection died before any byte of the answer is retried once on a fresh connection, only for an idempotent method (RFC 9110 section 9.2.2). Only a connection of the same scheme, host, port and, for `https://`, the same roots (`Options.tls`, compared by content) is given to a request: a plain connection is never handed to an `https://` request, nor one checked against other roots. A connection whose secure channel failed, was cut without `close_notify` or has bytes waiting is dropped, never put back. A request with `expect_continue()` waits for `100 Continue` on a pooled connection as `send` does, and the connection goes back only when the body was sent: after a final status that came instead of `100` the server may still wait for the body, so it is dropped |
| `websocket::connect`, `connect_secure` | `connect` opens a WebSocket to a `ws://` (or `http://`) URL and refuses `wss://` (the socket is over a `Box<dyn http::response::Wire>`, as a server route's is); `connect_secure` does the same over TLS for a `wss://` (or `https://`) URL, with `Options.tls`, and refuses `ws://`: neither one can turn into the other. The TLS handshake shares the timeout; after it the stream touches no timeout, so set one on `socket.get_ref().get_ref()` to wait less. The handshake shares the timeout; an answer that is not the server's `101` for our own key is `Malformed`. Gives a `ws::blocking::Socket` and the subprotocol chosen. The key and each frame's mask come from a `RandomState` keyed by the system, new for each connection. Messages are limited to `max_body` |
| `cookie::Jar` | Off unless the caller creates one. `store(host, target, secure, now, fields)` stores the `Set-Cookie` fields of an answer; `cookie_header(host, target, secure, now)` gives the `Cookie` field for a later request to a matching host and path. The storage model follows RFC 6265bis: a cookie without `Domain` goes only to the exact host that set it; `Domain` must domain-match the request host (5.1.3), an IP host cannot have one, and a single label such as `com` or a name that ends in a dot is refused. **Give it the public suffix list** (`set_public_suffixes`, below): without one, `Domain=co.uk` or `Domain=github.io` is accepted and the cookie then goes to every host under it, so use a jar without the list only with hosts you trust; the path matches as 5.1.4 says, with the default path taken from the request path; `Secure` is stored only from an `https` answer and sent only over `https`, and an `http` answer cannot replace or delete it; the `__Secure-` and `__Host-` name prefixes are enforced; `Max-Age` wins over `Expires` against the caller's clock, and a non-positive `Max-Age` deletes the cookie; the per-host and total limits evict the oldest cookies; cookies are sent longest path first, then earliest creation |
| `public_suffix::PublicSuffixList` | `parse(bytes)` reads the [public suffix list](https://publicsuffix.org/list/), the ends of names under which anybody can register: `co.uk`, `github.io`, `*.ck` but not `www.ck`. `Jar::set_public_suffixes` gives it to a jar, which then refuses a cookie for such an end. See below |
| `Error` | `BadUrl`, `BadRequest`, `Connect` (no host or no connection), `Timeout`, `Io` (the connection failed later), `Malformed` (not an answer, or cut short), `TooLarge` and `Tls` (the handshake or the secure channel failed, or ended without `close_notify`) |

The body ends where RFC 9112 section 6.3 says: none for HEAD, 204 and 304; chunked (decoded by `http::chunked`, the decoder the server uses: sizes checked for overflow, extensions ignored, trailers read and dropped, a bare LF refused); `Content-Length`; otherwise when the server closes. A `Content-Length` beside `Transfer-Encoding`, two different ones and any transfer coding but plain `chunked` are refused. A body that ends before its length is an error, never a short answer.

`Options` (every field can be changed; it is `Clone` and no longer `Copy`, since `tls` holds the roots): `timeout` 30 s for the whole exchange, the TLS handshake included, so a server that sends a byte now and then cannot hold the caller; `max_head` 16 KiB (also the limit of a chunk size line and of the trailer section); `max_headers` 100 (also the most trailer fields); `max_body` 10 MiB; `tls` none (no `https://` and no `wss://`). One limit is not an option: size lines may add up to at most 16 KiB beyond 16 bytes a chunk and two for each byte of data, so a body of one byte chunks in long lines is refused as too large (`http::chunked::MAX_EXCESS`). A refused body may have cost up to one read buffer (8 KiB) more than `max_body` from the socket.

Redirects are not followed: the 3xx answer is returned, because a client that follows blindly can be sent to a place (another host, an internal address) the caller never named.

```rust
use client::pool::{Limits, Pool};
use client::{request::Request, Options};

let pool = Pool::new(Limits::default());
let request = Request::new("GET", "http://10.0.0.5:8080/notes")?;
let answer = pool.send(&request, &Options::default())?;
```

Not here yet: certificate paths that are built (a chain in another order is refused), the system's roots, AES-256-GCM for servers that have nothing else, a request body that streams, proxies. Looking up a host name has no deadline (`std` cannot bound it); an address needs none.

```sh
stack/test.sh client
```

## Cookies and the public suffix list

A site under `co.uk` must not set a cookie for all of `co.uk`, and no rule about dots can tell `co.uk` from `example.com`. The public suffix list can. It is not in this crate: it changes every few days and is under the MPL 2.0. Fetch `https://publicsuffix.org/list/public_suffix_list.dat` when you build or deploy (at most once a day, that site asks), and give its bytes to the jar:

```rust
use client::cookie::{Jar, Limits};
use client::public_suffix::PublicSuffixList;

let list = std::sync::Arc::new(PublicSuffixList::parse(&std::fs::read("public_suffix_list.dat")?)?);
let mut jar = Jar::new(Limits::default());
jar.set_public_suffixes(list.clone()); // any number of jars can share one list
```

- **What is refused:** a `Domain` that is the public suffix of the host that sends it, or above it. That is RFC 6265bis (5.7, step 9) and one thing more, which Chromium, Firefox and libpsl (the library that curl uses) refuse too: `Domain=amazonaws.com` from a host under the suffix `s3.amazonaws.com`, which would reach every customer. What is refused without a list (a single label, an address, a dot at the end) stays refused.
- **A host that is a public suffix itself** and names itself (`Domain=github.io` from `github.io`) gets a cookie for that host only. A single label stays refused, also from the host of that name (`Domain=com` from `com`).
- **Sending** follows the RFC alone: a cookie that `www.amazonaws.com` sets for `amazonaws.com` goes to every host under it.
- **Cookies that are in the jar already** are judged by the same rule when it gets a list, and those that the list refuses are dropped. So a program that runs for long can give its jars a newer list at any time.
- **Both sections count,** the registries' suffixes and the private ones (`github.io`), as in browsers. A name that no rule matches has its last label as public suffix.
- **Names that are not ASCII** are in the list as they are written (`公司.cn`) and in a URL as `xn--55qx5d.cn`: the rules are turned into that form (Punycode, RFC 3492), in lower case. Nothing else is mapped, so a rule of your own has to be in the normal form NFC, as the published ones are. The check of a rule's characters is for damage to a file and is not IDNA's table: a rule with a full-width letter, or with a character that is not shown, can pass, and it then matches no host.
- **A list that can't be read is an error,** never read in part, since a rule that is passed over leaves a suffix open: `ListError::Line` has the number of a line that is no rule and says why (not UTF-8, a `*` that is not the whole first label, a character that no name has, an exception `!` without its wildcard rule, a name longer than DNS allows). Text without the four marks around the list's two sections (`// ===BEGIN ICANN DOMAINS===` to `// ===END PRIVATE DOMAINS===`) is `ListError::NotWhole`: a download that was cut, or an error page saved in its place (an HTML page is refused earlier, at its first line). A list of your own needs these lines too. More than 2 MiB is refused (`MAX_SIZE`; the list had 356 KB in December 2026). Only lines that are missing inside a section can't be seen. A lookup takes one hash lookup for each label of the host.
