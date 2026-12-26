# http

HTTP/1.1 for the Rattle back end, with no I/O: read a request head from bytes, write a response to bytes, and route a method and path to a handler. The [`server`](../server/README.md) crate owns the socket and calls this one. Tracking: [#69](https://github.com/openrattleorg/rattle/issues/69).

| Module | What it does |
|---|---|
| `request` | `parse(bytes)` returns the request and how many bytes it used, or tells you to read more. A malformed, oversized or ambiguous head is refused |
| `response` | `Response::text(200, "hi").header(..)?.to_bytes()`. A header that could split the response is refused, and `Content-Length` is always the real one |
| `chunked` | `Decoder::new(Limits::new(max_body))`, then `feed(bytes)` until `is_done`: a chunked body (RFC 9112 section 7.1) decoded, however the bytes are split. `feed` returns how many bytes it took, so what follows the body is left alone. `take_body` gives what was decoded so far, for a body that is used as it arrives. Trailers are read and dropped |
| `router` | `Router::new().route("GET", "/users/:id", h)`. `find` returns the handler and its parameters, `NotAllowed` with the methods that path allows, or `NotFound`. `fallback(h)` takes what no route takes, so a layer around the whole router sees a 404 and a 405 (`middleware`) |
| `negotiate` | `parse(value)` reads `Accept`, `Accept-Encoding` and `Accept-Language` with q values (RFC 9110 sections 12.4 and 12.5). `choose_media`, `choose_encoding` and `choose_language` pick the best of the server's offers: a specific range beats a wildcard, q=0 refuses, `identity` is acceptable unless refused, and language ranges match by prefix (RFC 4647 basic filtering) |
| `sfv` | Structured Field Values (RFC 9651): `parse_item`, `parse_list` and `parse_dictionary` read a field value, and `serialize_item`, `serialize_list` and `serialize_dictionary` write one |

`sfv` works on text with no I/O and follows the algorithms of the RFC: what they refuse is `Error::Malformed`, and a value the syntax cannot hold, such as a string with a line break, is `Error::Unwritable` instead of being written. A field value is at most 64 KiB, with at most 1024 members in a list, dictionary or inner list and 256 parameters on one of them, the sizes the RFC asks a parser to take. A field sent on several lines is joined with `, ` by the caller.

## Example

```rust
let parsed = http::request::parse(b"GET / HTTP/1.1\r\nHost: example\r\n\r\n").unwrap();
let http::request::Parsed::Done(request, _) = parsed else {
    panic!("incomplete request");
};
assert_eq!(request.path, "/");
let bytes = http::response::Response::text(200, "hi").to_bytes();
assert!(bytes.starts_with(b"HTTP/1.1 200 OK\r\n"));
```

`Request::framing` says where a body ends: `Framing::Length(n)` or `Framing::Chunked`. `Transfer-Encoding` counts only as a single `chunked` in HTTP/1.1 with no `Content-Length`.

`Response::streaming(status, pieces)` is a body in pieces (an iterator of `io::Result<Vec<u8>>`), never held whole: its head has `Transfer-Encoding: chunked` and no length, or neither after `until_close` (HTTP/1.0). `chunk` and `LAST_CHUNK` write the chunks. A caller may not set `Content-Length` or `Transfer-Encoding` itself.

`Response::streaming_sized(status, length, pieces)` is the same for a body of known length, such as a file: the head has `Content-Length: length` (also for `HEAD` and HTTP/1.0), no chunks, and `server` cuts the connection if the pieces do not add up to `length`. A `205` response is the exception: no payload or pieces are sent, and its HTTP/1 head has `Content-Length: 0` instead of chunked framing or a promised length. `reason` knows 205, 206, 412 and 416.

`Response::with_headers(headers)` replaces every header, refusing what `header` refuses, and keeps the rest: status, body or pieces, framing (chunks, a promised length, `until_close`) and a `101`'s takeover. It is for a layer that must remove a header, such as CORS dropping a handler's `Access-Control-*`.

`Request::wants_close` says whether a request ends its connection (`Connection: close`, or HTTP/1.0). `Request::expects_continue` says whether an HTTP/1.1 client waits for `100 Continue` before it sends the body (`Expect: 100-continue`, in any case and list item; ignored in HTTP/1.0, RFC 9110 section 10.1.1). 1xx, 204, 205 and 304 answers and `to_head_bytes` (for `HEAD`) carry no body; 204 and 304 have no `Content-Length`, while 205 has `Content-Length: 0`. `Response::switching(then)` marks a `101` whose connection is taken over by `then` once the head is written (the server does it); any other status keeps no takeover, and `take_over` gives it once. `then` gets a `Box<dyn Wire>` and the bytes read past the request. `Wire` is `Read + Write + Send` with `set_read_timeout` and `set_write_timeout`: a `TcpStream` is one, and so is the TLS stream of `https`, so a protocol that takes a connection over (WebSocket) works the same on both.

`parse` also refuses what RFC 9112 section 3.2 says a server must answer with 400: an HTTP/1.1 request with no `Host` field, any request with two, and any request whose `Host` value is not a host with an optional port. The value may be empty. A name is letters, digits and `- . _ ~`; an IP-literal is hex digits, `:` and `.` in brackets. That is stricter than RFC 3986 (no percent escapes, no sub-delimiters, no IPvFuture) and the grammar keeps to the same rule. A target in absolute form (`GET http://a/b`) or `*` is still refused whole, so `Host` is never overridden by a target.

## Content negotiation

`negotiate` parses the three negotiation fields and chooses among what a server offers. A q value is `0` to `1` with at most three decimals; q=0 refuses an offer. A specific range beats a wildcard (`text/html` over `text/*` over `*/*`), and among equally specific ranges the highest q wins. A parameter value may be a quoted-string, so `text/html;foo="a,b"` is one element whose `foo` is `a,b`, and the wildcard appears only as `*/*` or `type/*`, so `*/json`, a bare `*` or `text/` is no media range and is ignored for `Accept`. For `Accept-Encoding`, `identity` is acceptable unless `identity;q=0` or `*;q=0` (without a more specific identity entry) refuses it; when neither `identity` nor `*` is listed it ranks below every listed coding, so `br, gzip;q=0.8` gets gzip from a server that offers only gzip and identity. For `Accept-Language`, ranges match by prefix (RFC 4647 basic filtering): `en` matches `en` and `en-US`, but not `english`. Malformed elements are ignored, never a panic, and at most 100 elements are read per field. An absent or fully malformed field means no preference was expressed, so the first offer is chosen.

```rust
let accept = http::negotiate::parse("text/html, application/json;q=0.9");
let best = http::negotiate::choose_media(&accept, &["text/html", "application/json"]);
assert_eq!(best, Some("text/html"));
```

Limits: a head up to 16 KiB and 100 headers. A chunked body: size lines up to 1 KiB each, and 16 KiB in all beyond 16 bytes a chunk and two for each byte of data; trailers up to 8 KiB and 32 fields. A `Content-Length` beside `Transfer-Encoding`, `Transfer-Encoding` in HTTP/1.0, `chunked` twice or not last, and two different `Content-Length`s are refused (400); another coding is refused (501), so a proxy in front of us can never disagree with us about where a body ends.

The request head is read by [`src/head.rt`](src/head.rt), a Rattle crate that Bazel proves against the grammar of a request in [`rattle/examples/http`](../../rattle/examples/http/README.md). `parse` calls it, and rustc builds [`src/read_head.rs`](src/read_head.rs), the same text without its contracts (the test `read_head::proved::text_is_that_of_head_rt` fails if the two differ by anything but the contracts, so change both together). The theorem is `read`'s contract: when `read(text, limit)` returns `Some(r)`, the grammar's `request` reads `text` as the head that `r` stands for (`head_of`: method, target, version, and each field's name and trimmed value) and leaves `drop r.used text`. So the parser takes nothing the grammar refuses, and what it takes the grammar reads the one way (`one_request` in the grammar's `Requests.antt`). It may refuse more: it reads only HTTP/1.0 and 1.1, wants a target that starts with `/`, and stops at `limit` fields. To prove it:

```sh
cd stack/http && bazel build //:head
```

What the theorem does not cover: finding the blank line that ends the head (`find_blank_line`), the 16 KiB and UTF-8 checks, `Incomplete`, the split of the target into path and query, the `Content-Length` and `Transfer-Encoding` rules (`framing`), and the kind of a refusal (`parse_by_lines`, the older line-by-line reader, still says why a head was refused; it never makes a request). Every function of `head.rt` carries `#[never_panics]`, so Bazel also proves that none of them panics or overflows, whatever bytes it is given. It does not prove that the stack holds: `field_lines`, `no_host` and `host_rule` call themselves once for each field, at most `limit` times.

The parser is also held to the grammar by one list, [`heads.txt`](src/heads.txt): for each head, whether the grammar reads it and whether the parser does. The tests check the parser's column, AnTT proves the grammar's (`Cases.antt`, written by `heads.py --write`), and a test compares `parse` with `parse_by_lines` on every head in it, one-byte changes of each, and 200,000 generated ones. After adding a head, run both sides:

```sh
stack/test.sh http
python3 stack/http/heads.py --write    # then: antt check examples/http/grammar/src, from rattle/
```
