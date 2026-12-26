# redis

A blocking Redis client for the Rattle back end, on `std::net`. It connects over plain TCP, TLS 1.3 or a Unix socket, optionally signs in with `AUTH` and picks a database with `SELECT`, sends commands as arrays of bulk strings, and reads the replies with an incremental parser for RESP2 and RESP3 (after `HELLO 3`). Typed helpers cover `GET`, `SET` with expiry, `DEL`, `INCR` and `EXPIRE`; `pipe` sends several commands in one write and reads all the replies. A connection can become a `Subscriber`, which subscribes to channels and waits for their messages (Pub/Sub). Every decision lives in pure modules with no I/O (`resp`, `subscribe`), so it can be proved; what remains in `lib.rs` is a small amount of trusted I/O (the socket and the deadlines).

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
| `into_subscriber`, `Subscriber` | Subscribing to channels and waiting for their messages. See "Subscribing" below |
| `resp::Parser` | The incremental parser for every RESP2 and RESP3 reply type, with limits on depth, element count, bulk size, line length and reply size |
| `resp::command` | Writes a command as an array of bulk strings; no argument is ever concatenated into another |
| `Error` | `Connect`, `Timeout`, `Io`, `Tls`, `Protocol`, `TooLarge`, `Server` (the server's error text; for a refused start-up `AUTH` only its code), `BadRequest`, `Unusable` |
| `subscribe` | Pub/Sub with no I/O: what each item on a subscribed connection is (`classify`), which call a confirmation belongs to (`Subscriptions`), and the bounded queue (`Queue`) |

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

## Unix sockets

On Unix, use `Connection::connect_unix("/run/redis/redis.sock", &config, &options)`. The path supplies the address, so `Config::new("", 0)` is enough to start building the configuration. Password, RESP3 and database settings work as on TCP. A TLS setting is refused with `Error::BadRequest`. Windows has no `connect_unix` method.

The connect deadline covers waiting for a slot, opening the socket and the start-up commands. At most 16 Unix socket opens run at a time. A further open waits for a slot until its own deadline. The command deadlines, reply limits and error handling are the same as on TCP.

## Subscribing

```rust
use redis::{Config, Connection, Options, QueueLimits};
use std::time::Duration;

let mut news = Connection::connect(&config, &Options::default())?.into_subscriber(QueueLimits::default());
news.subscribe(&[b"orders", b"stock"])?;
loop {
    match news.next_message(Duration::from_secs(30))? {
        Some(message) => handle(&message.channel, &message.payload),
        None => news.ping()?,                           // nothing for 30 s: is the server still there?
    }
}
```

A connection that subscribes is a type of its own, `Subscriber`: a RESP2 server takes only `SUBSCRIBE`, `UNSUBSCRIBE` and `PING` from a connection with subscriptions, and those are all it has. `Connection::into_subscriber` makes one and sends nothing.

| Call | What it does |
|---|---|
| `subscribe(&[channel, ...])` | `SUBSCRIBE`, then waits until the server has confirmed each channel, under one deadline (`Options::timeout`) |
| `unsubscribe(&[channel, ...])` | `UNSUBSCRIBE`, then waits for each confirmation. A channel that was not subscribed is confirmed too |
| `unsubscribe_all()` | `UNSUBSCRIBE` with the name of every channel it has. With none, nothing is sent. The bare `UNSUBSCRIBE` is never sent |
| `next_message(timeout)` | The next message, oldest first: `Ok(Some(message))`, or `Ok(None)` when `timeout` has passed and none came |
| `ping()` | `PING`, and waits for the answer under `Options::timeout` |
| `channels()`, `pending_messages()`, `is_usable()` | The channels the server has confirmed, how many messages wait in the queue, and whether the connection can still be read |
| `into_connection()` | The ordinary `Connection` again, when nothing can be on its way (below). Sends one `PING` |

- **Channel names and payloads are bytes**, in and out (`Message { channel: Vec<u8>, payload: Vec<u8> }`). The `Debug` form of a message shows the channel and the length of the payload, not the payload.
- **RESP2 and RESP3 both work**, over plain TCP and over TLS. In RESP2 confirmations and messages are arrays and the server's `PING` answer becomes the array `pong`, `""`; in RESP3 they are pushes and `PING` answers `+PONG`. The client goes by the kind (`subscribe`, `unsubscribe`, `message`, `pong`) and takes either form, so it does not have to know which protocol the connection speaks. A RESP3 push of another feature is dropped, as on a `Connection`.
- **A confirmation is taken only for the call that waits for it.** One call runs at a time, and it returns when every channel it named is confirmed. A confirmation has to name one of those channels, and its count (the third element, the subscriptions the server has for this connection) has to be the number of channels this client has. A confirmation, an error or a pong that no call waits for, a message on a channel that is not subscribed, and a count that differs each make the subscriber unusable with `Error::Protocol`: the server's subscriptions are then not the ones the client knows of.
- **An error reply to `SUBSCRIBE` or `UNSUBSCRIBE`** (for example `NOPERM`: the ACL user may not use a channel) is `Error::Server`, nothing of the command is in effect, and the subscriber stays usable. Redis refuses such a command whole, but its documentation does not promise that, so the client does not rely on it: after the error it sends one `PING` and reads up to its reply. A confirmation that comes first belongs to the refused command and is `Error::Protocol`. An error after one of the command's confirmations is `Error::Protocol` too.
- **Messages that come while a call waits** for its confirmation (or its pong) are kept in a queue and `next_message` gives them first. The queue has two limits, `QueueLimits::max_messages` (1,000) and `max_message_bytes` (64 MiB of channel names and payloads). **A message that does not fit is never dropped silently:** the call fails with `Error::TooLarge("the message queue")` or `("the bytes of the message queue")` and the subscriber is unusable, because the confirmation is behind that message and cannot be read without it. What the queue holds can still be taken with `next_message`; then it says `Error::Unusable`. Whoever may publish on a subscribed channel can fill the queue just before a call, so set the limits for the busiest channel, and expect to connect again when they are passed.
- **`next_message` holds no queue of its own:** it returns each message as it has read it. A reader that is slower than the publishers therefore leaves the backlog with the server, which closes a subscriber whose unread output passes `client-output-buffer-limit pubsub` (32 MB, or 8 MB for 60 seconds, unless configured otherwise). What the server had sent before a close in good order is still delivered, in order; then `next_message` says `Error::Io(UnexpectedEof)`, and the caller knows that messages were lost. (After a reset the error is another `Error::Io`, and the system may have dropped what was not yet read.)
- **A wait that runs out of time is not an error.** `next_message` says `Ok(None)` and the subscriber stays usable. One deadline covers the whole call, so a server that sends a byte now and then cannot hold it. The bytes of a message that has partly arrived are kept (in the parser, and under it in the TLS stream), and the next call reads on. With a `timeout` of zero it gives only what has already been read, and one too long to be a time (`Duration::MAX`) is `BadRequest`.
- **A lost connection is an error, never an endless wait and never a silent reconnect.** Redis delivers a message at most once and keeps nothing for a subscriber that is away, so a client that connected again by itself would hide the gap. The end of the connection is `Error::Io(UnexpectedEof)`, in the middle of a message too; a cut message is never returned. A server that is gone without closing (a machine that lost its power) looks like a quiet channel to `next_message`: call `ping` now and then, which says `Error::Timeout` after `Options::timeout`. After any of these every call says `Error::Unusable`; connect and subscribe again, knowing that messages may be missing.
- **Back to a `Connection`:** `into_connection` gives the connection back only when nothing can be on its way. The server has to have confirmed the end of every channel (its count is then 0 and it has left the subscribed mode) and the queue has to be empty; else the subscriber comes back with `BadRequest` and can go on. Then the client sends one `PING`: what is still on the network cannot be seen, but the answer to the `PING` comes after everything the server sent before it. That answer has to be the next thing that comes (a RESP3 push of another feature is dropped, as always) and the last byte that came. If something else comes first, if bytes follow it, or if the server refuses the `PING`, the subscriber comes back with the error and is unusable: it can only be dropped, because a second try could take what is left of the first for its answer.
- **Do not subscribe through `Connection::command` or `pipe`.** They are as they were: the command is sent like any other. A RESP2 server's first confirmation comes back as the reply, and the connection does not know that it is subscribed, so later confirmations and messages would be read as replies to later commands. In RESP3 the confirmation is a push, which is dropped, and the command times out.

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
- On a `Subscriber`, a `next_message` that ran out of time (`Ok(None)`) and a refused `subscribe` or `unsubscribe` (`Error::Server`) leave it usable. A full queue, an answer that does not fit the call that waits, and every error above make it unusable; the messages already in its queue can still be taken.

## Limits and deadlines

`Options`: `connect_timeout` 10 s for connecting, the TLS handshake and the start-up commands together; `timeout` 30 s for one command or a whole `pipe` batch (writing and reading the replies under one deadline, so a server that sends a byte now and then cannot hold the caller); `limits` for the parser: `max_depth` 64, `max_elements` 1,000,000 (the most elements in one reply value: every element of every aggregate in it, a map or attribute entry counting as a key and a value), `max_bulk` 64 MiB, `max_line` 64 KiB (one line: a simple string, an error, a number or a header), `max_reply` 128 MiB (one whole reply value, headers and bodies together; keep it above `max_bulk` plus a header line, or a single bulk at the bulk limit is refused).

`QueueLimits` (for `into_subscriber`): `max_messages` 1,000 and `max_message_bytes` 64 MiB, for the messages that arrive while a call of the subscriber waits for its confirmation. A single message is bounded by the parser limits, as every reply is.

Looking up a host name has no deadline (`std` cannot bound it); an address needs none.

## Not here yet

A client certificate for TLS, the system's root store, addresses written as `redis://` or `rediss://` (the host, the port and TLS are set one by one), the other start-up options of `HELLO` (such as `SETNAME`), push message delivery to a callback on a `Connection` (a push message is read and dropped while the client waits for a reply; it is never taken for the reply), subscribing to patterns (`PSUBSCRIBE`) and to shard channels (`SSUBSCRIBE`), whose messages a `Subscriber` refuses as a protocol error, other commands on a RESP3 connection while it is subscribed, subscribing again by itself after a lost connection, `SCAN` and the typed collections, connection pooling (see `postgres` for a pool) and connecting again by itself.

```sh
stack/test.sh redis
```

The tests run a scripted fake server over loopback for the order of commands and for servers that misbehave. Every reply type is fed to the parser one byte at a time, the fake server sends its replies one byte at a time over the socket as well, and the limits and the malformed input are checked. For TLS (`src/tests/secure.rs`) the fake server speaks TLS with `tls::ServerConnection`, with certificates that the tests build and sign themselves: a good chain, a wrong name, an unknown root, no roots, a forged signature, an expired certificate, a server that does not do TLS, and a changed record. A cut in the middle of a reply and between two, a silent server, one that sends a byte now and then and one that reads nothing are run over plain TCP and over TLS, with the same result. For subscribing (`src/tests/subscribe.rs`) the fake server plays several channels with a message between two confirmations (as arrays and as RESP3 pushes), unsubscribing and the way back to a `Connection`, a refused `SUBSCRIBE` and a server that confirms after refusing, a full queue, a reader that the server gave up on, a wait that runs out of time, a message and a TLS record cut by the deadline, a server that is gone without a word, and a connection lost in the middle of a message; one test writes out every byte that an ordinary `Connection` sends in a session.
