# https

HTTPS for [`server`](../server/README.md): a certificate chain and a P-256 key from PEM files, and one call that serves your routes over TLS 1.3. It joins [`tls`](../tls/README.md) (the protocol, as bytes in and bytes out), `server` (HTTP over a stream, with its limits, timeouts and clean stop) and the operating system's socket. Tracking: [#271](https://github.com/openrattleorg/rattle/issues/271), [the plan](../../rfcs/0398-https.md) step 8.

```rust
use std::{net::TcpListener, path::Path};

let tls = https::Tls::from_pem_files(Path::new("fullchain.pem"), Path::new("privkey.pem"))?;
let server = https::server(TcpListener::bind("0.0.0.0:8443")?, tls)?;
let stopper = server.stopper();      // as with `server::Server`
server.serve(router)?;               // or: https::serve(listener, router, tls)?
```

`notes` shows it: `notes 0.0.0.0:8443 --tls fullchain.pem privkey.pem`.

HTTP/3 is a second server for the same routes, on a UDP socket ([below](#http3)):

```rust
let running = https::h3::Server::new(UdpSocket::bind("0.0.0.0:8443")?, &tls)?;
let stopper = running.stopper();
running.serve(router)?;              // in a thread of its own, beside the one above
```

## Read this first

`tls` is plain Rust, **tested and not proved**, and has had **no outside review** ([its README](../tls/README.md#read-this-first)). This crate is the glue and the same is true of it. Until the interoperability runs of the plan are done, put a reverse proxy in front of a public server (see "HTTPS" in the [`server` README](../server/README.md#https)), and read "What this does not do" below.

## What it does

| | |
|---|---|
| `Tls::from_pem_files(chain, key)` | Reads both files once, at start (a file over 1 MiB, one that is not UTF-8 or one that is missing is `ConfigError::Read` with its path). A change of certificate needs a restart |
| `Tls::from_pem(chain_text, key_text)`, `Tls::new(chain_der, key)` | The same from text, or from the DER of the certificates and a `crypto::p256::SigningKey` |
| What `ConfigError` says | `Pem(..)` for a text that is not PEM, an encrypted key, a key of another kind (named: RSA, Ed25519, P-384) or no block; `KeyDoesNotMatch` for a key that is not the key of the first certificate, which would otherwise show only as a failed handshake in every browser; `ChainTooBig` over 65,535 bytes |
| `https::server(listener, tls)` | A `server::Server<Tls>`: `stopper()`, `serve(router)` and `is_secure()` are `server`'s own |
| `https::serve(listener, router, tls)` | As `server::serve` |
| `TlsStream` | `Read + Write` over a socket that the server shares, which sets its timeouts and cuts it off at a stop. You do not make one: `Tls` makes one for each connection (it is a `server::Transport`) |

How the stream behaves, each line tested:

- **The handshake** runs on the connection's own thread before its first request, with the deadline that `server` gives (`HANDSHAKE_TIMEOUT`, 10 s, as a total: a client that sends one byte every nine seconds does not get past it). A client that fails it is sent the alert that `tls` queued (written within one second), then the connection is closed and counted in `Stopper::handshakes()`.
- **Truncation.** A read returns `Ok(0)` only after the peer's `close_notify`. A connection that ends without one is `UnexpectedEof`, so a body that was cut off is never taken for a whole one (a request with half its body never reaches a handler, and `curl` treats a response that ends with the connection and has no `close_notify` as cut). An alert from the peer is `ConnectionAborted`; bytes that are not TLS are `InvalidData`.
- **Half-close.** A client may close its side as soon as it has sent, even in the flight of its `Finished` (TLS 1.3 allows it): what it sent before its `close_notify` is read, then `Ok(0)`. A client that closes before it has sent anything has not made a connection.
- **Timeouts** from the socket are passed on as they are, and nothing is lost: the half record that was read is kept, and so are the bytes that the socket did not take. So the server's ticks (it reads with a 50 ms timeout while a connection waits for a request) and its slow-client deadlines work on a TLS stream as on a socket.
- **Closing.** Dropping a stream that was set up writes what is unsent and then a `close_notify`, within one second. After an answer that broke off (a streamed piece failed, or the answer could not be written) there is no `close_notify`: the connection just ends, so a body that ends with the connection is never taken for a whole one.
- **ALPN** is `h2`, then `http/1.1`: the server picks, and it prefers `h2` (RFC 7301 section 3.2). A client that offers `h2` gets HTTP/2 from [`server`](../server/README.md#http2-over-tls) on the decrypted stream, with no look for the preface (RFC 9113 sections 3.2 and 3.4). A client that offers `http/1.1` and not `h2`, or no ALPN at all, gets HTTP/1.1. A client that offers ALPN with neither is refused with the alert of RFC 7301 (and counted). `Tls` says which one was chosen through `Transport::speaks_http2`, also for a client that closed its side in the flight of its `Finished`.
- **RFC 9113 section 9.2** (TLS features of HTTP/2), as far as the code can see. TLS 1.2 or later: `tls` takes TLS 1.3 only, and a client that offers 1.2 at most is refused with `protocol_version`, with `h2` or without. So the rules for TLS 1.2 have nothing to apply to: no renegotiation (9.2.1: TLS 1.3 has none) and the cipher suite blocklist (9.2.2: `TLS_CHACHA20_POLY1305_SHA256` and `TLS_AES_128_GCM_SHA256` are TLS 1.3 suites, which the blocklist does not cover). TLS compression, which section 10.6 forbids, does not exist in TLS 1.3, and `tls` takes only the null method in a hello. 9.2.3: the server never sends a post-handshake `CertificateRequest`, since it asks for no client certificate at all.
- **Limits** are `server`'s: 256 connections, 64 of them in a handshake at once (a 65th is closed at once, with no bytes), requests, bodies and timeouts as for plain HTTP. A handshake message may be 16 KiB.

## HTTP/3

`https::h3` puts [`http3`](../http3/README.md) (QUIC and HTTP/3 as bytes in and bytes out) on a UDP socket. A browser first comes over TCP and learns of it from a field that your program adds to its answers: `Alt-Svc: h3=":8443"` (RFC 7838). So serve both, on the same port number.

- **The same routes.** A request goes through the checks of HTTP/2 (`server::request_of`) and to the same handlers, and a streamed answer is sent piece by piece. A handler can't tell the versions apart. A scheme other than `https` is 421.
- **Threads.** One reads the socket and never waits: a connection that doesn't keep up loses datagrams, and QUIC sends them again. Each connection has one thread for its state and, from its first request on, one for its handlers. It answers one request at a time.
- **Limits.** As over TCP: 256 connections, 64 clients that haven't shown their address yet (the next one gets a Retry packet and has to first), 10 s for a handshake, 100 requests at a time, bodies of 1 MiB (413) and fields of `http::request::MAX_HEAD` (431). A request that isn't whole in time and an answer that nobody reads are given up. A connection keeps its place until its handler has returned.
- **A cut answer never looks whole.** A piece that fails, a body that isn't as long as promised and a panic after the first piece reset the stream.
- **A client may move.** A phone that leaves the Wi-Fi goes on with its connection from its new address (RFC 9000 section 9). `Call::peer` is the last address that the client has shown to be at.
- **Stopping.** `Stopper::stop(deadline)` sends GOAWAY, answers what was taken, waits until the clients have it, and closes. What is still open at the deadline is cut and counted.

Not there: 0-RTT, server push, WebSockets over HTTP/3 (RFC 9220), `100 Continue`, and finding out whether a path takes datagrams of over 1232 bytes. On a socket bound to all addresses the system picks the address that an answer comes from, so a machine with several needs a socket for each.

## What this does not do

- The client side of `wss://` (`client` has no TLS client yet). A `101` works: a WebSocket route is served over TLS as over plain HTTP, and the stream the route is given is the `TlsStream`. A client that chose `h2` opens it as one stream of its connection instead ([RFC 8441](https://www.rfc-editor.org/rfc/rfc8441), [`server`](../server/README.md#websockets-over-http2)): the same route, and the stream it is given is that HTTP/2 stream. `src/tests/wss.rs` has both, the second with an HTTP/2 client written out frame by frame.
- Certificate reload. Client certificates. Session resumption and 0-RTT. SNI-based choice of certificate (one chain is served; the name is in `tls`'s `Status::Connected`). OCSP stapling. RSA and Ed25519 keys, and other curves. Reading the certificate (names, expiry): the key is compared with the certificate's, and nothing else of the certificate is looked at.
- **Slow clients from one address.** 64 clients that stall their handshakes keep new clients out for as long as they keep reconnecting. A limit per address belongs to a proxy or a later step.
- Wiping keys from memory, timing checks, a proof. See the README of `tls`.
- `Call` does not say whether it came over TLS (five crates build a `Call` by hand): ask `Server::is_secure()` and give the answer to the middleware that sets `Secure` on cookies.

## Tests

`stack/test.sh https` runs them. They need `openssl` and `curl` (each test that needs one says so and passes when it is missing: a skip, not a check). Each test makes a CA and a certificate for `localhost` and 127.0.0.1 with `openssl`, so that the clients verify the chain and the name.

- `openssl s_client` with the CA: verifies the chain and the name, negotiates TLS 1.3 with `TLS_CHACHA20_POLY1305_SHA256` and ALPN `http/1.1`, and gets the answer, and one with `TLS_AES_128_GCM_SHA256` alone gets it too; with no ALPN it is served HTTP/1.1; with `h2`, `h2,http/1.1` or `http/1.1,h2` the ALPN is `h2` and an HTTP/1.1 request gets no HTTP/1.1 answer (the client preface is missing); with neither (`spdy/3,h2c`) it is refused and counted. A client that offers TLS 1.2 only, with `h2`, is refused and counted.
- `curl`: two requests of one command use one connection; 3,000,000 bytes down; 1 MiB up and back, byte for byte. The same over `--http2` (when `curl` has HTTP/2; `%{http_version}` says `2`, and `1.1` for `--http1.1`): two streams of one connection, a streamed body, 3,000,000 bytes down and 1 MiB up and back through the windows.
- The stream of a connection with ALPN `h2` says `speaks_http2`, one with `http/1.1` does not, also when the client ends its side in the flight of its `Finished`.
- A client that stops in the middle of a handshake (three of them) does not keep a real client out, and `stop` cuts them at once. 64 stalled handshakes: the next client is closed at once, and is served after they have gone. `accept` with a silent client gives up at the deadline it is given.
- A truncated connection: the client of `openssl s_client` is killed after it has sent, and the read is `UnexpectedEof`; a client that ends its input says `close_notify`, and the read is `Ok(0)`. A request with 10 of 100,000 body bytes and then no connection never reaches the handler. A response that ends with the connection is complete for `curl`.
- A client whose `Finished`, line and `close_notify` arrive in one read (a relay holds them until the client ends its side) is read to its end; one whose `close_notify` comes with its `Finished` and no data has not made a connection.
- A last answer while the client still sends: a relay passes a request with no `Host` and 1 MiB behind it in one write. The client reads the whole 400 and a `close_notify`, and the socket ends with no reset; the same bytes with ALPN `h2` end in the same way.
- A relay cuts each record of the request in two with 120 ms between the parts; the server's reads time out in the middle of a record (counted) and the 70 KB body arrives whole.
- The wrong key, an encrypted key, an Ed25519 key, no key, no certificate, the chain in the wrong order, a chain that is too long, a file that is missing, too large (exactly 1 MiB is read) or not text, each with its error.
- Plain HTTP sent to the TLS port is closed and counted; the failed handshake says why (`InvalidData`) and the client is sent `unexpected_message`; a plain alert from the client is `ConnectionAborted` and is not answered; a client that goes without a word is `UnexpectedEof`.

For HTTP/3, a `curl` that has it (its QUIC is ngtcp2) gets the same routes: shared connections, 40 requests at a time, 3,000,000 bytes down, 1 MiB up and back. **Without such a `curl` this test is skipped.** The others need only `openssl`, for the certificate: a client made of this repository's own `http3` loses one datagram in seven, stops reading, never ends its handshake, breaks the protocol, gives requests up and sends noise, and each stop is tried with answers on their way.

`stack/controls.py https` plants a bug for each guard and requires that exactly the named test fails.
