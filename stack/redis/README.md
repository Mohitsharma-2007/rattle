# redis

A blocking Redis client for the Rattle back end, on `std::net`. It connects over plain TCP or TLS 1.3, optionally signs in with `AUTH` and picks a database with `SELECT`, sends commands as arrays of bulk strings, and reads the replies with an incremental parser for RESP2 and RESP3 (after `HELLO 3`). Typed helpers cover `GET`, `SET` with expiry, `DEL`, `INCR` and `EXPIRE`; `pipe` sends several commands in one write and reads all the replies. Every decision lives in pure modules with no I/O (`resp`), so it can be proved; what remains in `lib.rs` is a small amount of trusted I/O (the socket and the deadlines).

**TLS is on only when you ask for it** (`Config::tls`, below). Without it everything, the password included, crosses the network readable, so use that on a private network, never across the internet.

```rust
use redis::{Config, Connection, Options};
use std::time::Duration;

let config = Config::new("10.0.0.7", 6379).password(&secret).database(2);
let mut db = Connection::connect(&config, &Options::default())?;

if let Some(value) = db.get("name")? {
    println!("{}", String::from_utf8_lossy(&value));
}
db.set("name", b"alice", Some(Duration::from_secs(300)))?;
db.del(&["old", "stale"])?;
let count = db.incr("visits")?;
db.expire("visits", 3600)?;
```

| Part | What it does |
|---|---|
| `Connection::connect` | TCP connect, the TLS handshake (when `config.tls` is set), then `AUTH` (when a password is set), `HELLO 3` (when `config.resp3`) and `SELECT` (when a database is set), in that order. One deadline, `connect_timeout`, covers connecting and all of them |
| `Config::tls`, `Tls` | TLS 1.3 with the certificate checked. See "TLS" below |
| `command` | Sends one command as an array of bulk strings and reads its one reply. A server error reply comes back as `Error::Server` and the connection stays usable |
| `pipe` | Sends several commands in one write and reads all their replies, in order. All the commands share one deadline. A server error reply stays in its place in the vector; the connection stays in step |
| `get` | `GET key`: the value as bytes, or `None` when the key does not exist |
| `set` | `SET key value`, with an optional expiry sent as `PX` milliseconds; an expiry under one millisecond is refused as `BadRequest` before anything is sent |
| `del` | `DEL key ...`: how many keys were removed |
| `incr` | `INCR key`: the value after the increment |
| `expire` | `EXPIRE key seconds`: whether the expiry was set (the key exists) |
| `resp::Parser` | The incremental parser for every RESP2 and RESP3 reply type, with limits on depth, element count, bulk size, line length and reply size |
| `resp::command` | Writes a command as an array of bulk strings; no argument is ever concatenated into another |
| `Error` | `Connect`, `Timeout`, `Io`, `Tls`, `Protocol`, `TooLarge`, `Server` (the server's error text; for a refused start-up `AUTH` only its code), `BadRequest`, `Unusable` |

## TLS

```rust
use redis::{Config, Roots};

let mut roots = Roots::new();
roots.add_der(&std::fs::read("root.der")?)?;            // the CA that signed the server's certificate
let config = Config::new("cache.example.com", 6380).password(&secret).tls(std::sync::Arc::new(roots));
```

Redis speaks TLS from the first byte on a port of its own (`tls-port`); there is no request to upgrade a plain connection. The server's certificate chain must lead to one of the roots you give and be valid now, and the certificate must be for the host name (or address) in `Config::host`, or for `Tls::server_name` when the name to check is not the one to connect to. A name that no certificate can be for, such as `2130706433` or `cache.123`, is refused as `BadRequest` before anything is connected.

- **The password goes out only after the handshake.** `AUTH`, and every other command, waits until the certificate has been checked. A refused certificate, or a server that answers with something that is not TLS, is `Error::Tls`, and the client never goes on in plain text. The plain port of a Redis does not answer at all (it waits for the end of a line), so there `connect` says `Error::Timeout` once `connect_timeout` has passed.
- **There is no default set of roots** (the system's store is not read) and no setting that skips a check. An empty `Roots` trusts nothing.
- **The server must not ask for a client certificate: set `tls-auth-clients no`.** Redis asks for one unless told otherwise (and with `optional` too). This client has none to give and refuses the request, so `connect` says `Error::Tls`.
- **A cut connection is an error, never a short reply.** Once connected, the end of the connection is `Error::Io(UnexpectedEof)` whether the server said `close_notify` or not, the same as over plain TCP: every reply says how long it is, so one that is cut is never returned. A changed record or an alert is `Error::Tls`.
- The deadlines of `Options` hold as they do over plain TCP, and `connect_timeout` counts the handshake too.
- The secure channel is `tls::stream::TlsStream`: TLS 1.3 only, with ChaCha20-Poly1305 or AES-128-GCM and X25519 or P-256 key exchange. A server that allows only TLS 1.2 or only AES-256-GCM cannot be reached.

## The protocol

The parser reads every reply type of RESP2 and RESP3:

| Type | Bytes | `Value` |
|---|---|---|
| Simple string | `+OK\r\n` | `SimpleString` |
| Simple error | `-ERR ...\r\n` | `Error` |
| Integer | `:12345\r\n` | `Integer` |
| Bulk string | `$5\r\nhello\r\n` or `$-1\r\n` | `BulkString` (`None` is null) |
| Array | `*2\r\n...` or `*-1\r\n` | `Array` (`None` is null) |
| Null | `_\r\n` | `Null` (RESP3) |
| Boolean | `#t\r\n` / `#f\r\n` | `Boolean` (RESP3) |
| Double | `,3.14\r\n`, `,inf\r\n`, `,-inf\r\n`, `,nan\r\n` | `Double` (RESP3) |
| Big number | `(3492890...\r\n` | `BigNumber` (RESP3) |
| Verbatim string | `=15\r\ntxt:Some string\r\n` | `VerbatimString` (RESP3) |
| Map | `%1\r\n<key><value>` | `Map` (RESP3) |
| Set | `~2\r\n...` | `Set` (RESP3) |
| Push | `>2\r\n...` | `Push` (RESP3) |
| Blob error | `!21\r\nSYNTAX ...\r\n` | `BlobError` (RESP3) |
| Attribute | `|1\r\n<key><value><reply>` | `Attribute` (RESP3); `Connection` drops the attributes of a reply and keeps the reply |

The parser takes bytes in any split: a reply split at every byte boundary gives the same value as one fed whole. Limits on the nesting depth of aggregates, on the element count of one reply (every element of every aggregate in it, a map or attribute entry counting as its key and its value), on the size of a bulk string, on the length of a line and on the total size of one reply value are each checked as soon as the bytes that would exceed them have arrived, before a value that breaks them is produced. What one reply can cost in memory is bounded by the limits — the buffer and the string data within a small multiple of `max_reply`, the values within `max_elements` of them — so a hostile server cannot exhaust memory or the stack. Every length is checked against the bytes that are left before anything is allocated for it, and the parser never panics, whatever a server sends. After a bad value it keeps returning that same error: the stream cannot be read on.

Commands are written as an array of bulk strings, each argument with its own length. There is deliberately no function that builds a command by concatenating strings: an argument can never change what the command is.

## After an error

- A server error reply (`Error::Server`, from a simple error or a blob error) is a whole reply, so the connection is in a known state and can carry on. The next command can be sent on this connection.
- A reply of a type a typed helper (`get`, `set`, `del`, `incr`, `expire`) does not expect is a protocol error and makes the connection unusable, like any other protocol error.
- A timeout, a protocol error, a reply over a limit, or an I/O error (including the server closing the connection) makes the connection **unusable**: every later call says `Error::Unusable` and sends nothing, and the socket is shut down. A late answer to a command that timed out can never be taken for the answer to the next.
- A call that our own checks refuse (`BadRequest`) sends nothing and changes nothing.

## Limits and deadlines

`Options`: `connect_timeout` 10 s for connecting, the TLS handshake and the start-up commands together; `timeout` 30 s for one command or a whole `pipe` batch (writing and reading the replies under one deadline, so a server that sends a byte now and then cannot hold the caller); `limits` for the parser: `max_depth` 64, `max_elements` 1,000,000 (the most elements in one reply value: every element of every aggregate in it, a map or attribute entry counting as a key and a value), `max_bulk` 64 MiB, `max_line` 64 KiB (one line: a simple string, an error, a number or a header), `max_reply` 128 MiB (one whole reply value, headers and bodies together; keep it above `max_bulk` plus a header line, or a single bulk at the bulk limit is refused).

Looking up a host name has no deadline (`std` cannot bound it); an address needs none.

## Not here yet

A client certificate for TLS, the system's root store, addresses written as `redis://` or `rediss://` (the host, the port and TLS are set one by one), Unix domain sockets, the other start-up options of `HELLO` (such as `SETNAME`), push message delivery to a callback (a push message is read and dropped while the client waits for a reply; it is never taken for the reply), so **subscribing is not supported** (in RESP3, `SUBSCRIBE` answers only with a push and times out), `SCAN` and the typed collections, connection pooling (see `postgres` for a pool) and connecting again by itself.

```sh
stack/test.sh redis
```

The tests run a scripted fake server over loopback for the order of commands and for servers that misbehave. Every reply type is fed to the parser one byte at a time, the fake server sends its replies one byte at a time over the socket as well, and the limits and the malformed input are checked. For TLS (`src/tests/secure.rs`) the fake server speaks TLS with `tls::ServerConnection`, with certificates that the tests build and sign themselves: a good chain, a wrong name, an unknown root, no roots, a forged signature, an expired certificate, a server that does not do TLS, and a changed record. A cut in the middle of a reply and between two, a silent server, one that sends a byte now and then and one that reads nothing are run over plain TCP and over TLS, with the same result.
