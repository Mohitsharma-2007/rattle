# ws

The WebSocket protocol ([RFC 6455](https://www.rfc-editor.org/rfc/rfc6455), with its errata) for the Rattle back end, with no I/O: read the client's handshake and answer it, or write a client's and check the answer, read frames in any split, write frames, and keep the closing handshake straight. It owns no socket and no clock: `blocking::Socket` runs a connection over any stream that reads and writes. The [`server`](../server/README.md) crate hands its socket to a handler after a `101`, and the [`client`](../client/README.md) crate opens one with `websocket::connect`. Tracking: [#274](https://github.com/openrattleorg/rattle/issues/274), part of [#69](https://github.com/openrattleorg/rattle/issues/69).

| Module | What it does |
|---|---|
| `handshake` | `accept(&request, &["chat"])` checks every condition of RFC 6455 section 4.2.1 and returns a `Handshake`, or a `Refusal` whose `response()` is the answer to send (400, 405, 426 or 403). `Handshake::response()` is the `101`. A client's side: `Opening::new(nonce, &["chat"])`, `request(host, target, extra)` for the bytes to write, and `check(status, headers)` for the answer, which gives the chosen subprotocol |
| `decode` | `Decoder::new(Role::Server, Limits::new(1 << 20))`, then `feed(bytes)`: it returns how many bytes it used and the next `Event` (a whole `Message`, a `Ping`, a `Pong` or the `Close`). Fragments are put together, and the text is checked as UTF-8 as it arrives. `feed_piece` is the second way of reading: it gives a message in pieces as it comes ([below](#a-message-in-pieces)) |
| `encode` | `Encoder::new()` writes a server's frames (no mask); `Encoder::client(keys)` masks every frame of a client with the next key from `keys`, which the caller takes from a source of entropy (this crate has none). `text(s, last)` and `binary(b, last)` write a whole message or its fragments; `ping`, `pong` and `close` write control frames |
| `connection` | `Connection::server(limits)` or `Connection::client(limits, keys)` joins the two and keeps the closing handshake: `receive`, `answer` (the pong or the close that an event is owed), `fail` (the close frame for a fault of the peer); `receive_piece` and `answer_part` for a message in pieces |
| `deflate` | `permessage-deflate` (RFC 7692), off unless asked for: `accept_deflate` negotiates it on the server, `Opening::with_deflate` offers it on the client, `Decoder::new_deflate` and `Encoder::deflate` handle RSV1 and compress and decompress messages with `compress` |
| `close` | `CloseCode`, which can only hold a code that may be on the wire, and `Error`, which says what the peer did wrong and the close code for it |
| `hub` | `Hub::new(limits)` with named rooms: `join(room)` returns a `Subscriber` with a bounded queue, and `Subscriber::join(room)` adds it to more rooms, one queue serving them all. `publish(room, message)` delivers to every subscriber without blocking (a full queue drops that subscriber from that room and tells it so). `Subscriber::leave` takes it out of all rooms and keeps what is queued; `remove` drops the queue as well; dropping the last handle takes it out of all rooms. Empty rooms are freed. Thread-safe with `std` only; no I/O — the caller takes messages and writes them to the socket |

```rust
let handshake = ws::handshake::accept(&request, &["chat"])?;      // else send `Refusal::response()`
if !handshake.origin_is_one_of(&["https://app.example.com"]) {     // see "Origin" below
    return Ok(ws::handshake::Refusal::Forbidden.response());
}
let reply = handshake.response();                                  // write it, then switch to frames
let mut conn = ws::connection::Connection::server(ws::decode::Limits::new(1 << 20));
// For each read from the socket, until `conn.state()` is `Closed`:
while !input.is_empty() {
    match conn.receive(input) {
        Ok((used, event)) => {
            input = &input[used..];
            if let Some(event) = event {
                if let Some(frame) = conn.answer(&event) { write(frame) }   // pong, or our close
                // hand `Event::Message` to the application
            }
        }
        Err(error) => { if let Some(frame) = conn.fail(error) { write(frame) } break }
    }
}
```

## Origin

A browser does not apply the same-origin policy to a WebSocket, and it sends the user's cookies with the handshake. A script on any page can open a socket to your server as the signed-in user and read what comes back (cross-site WebSocket hijacking). The `Origin` header, which the browser sets and a page cannot forge, is the only way for the server to tell. So `accept` does not decide: it hands `Handshake::origin` to the caller, and the caller must check it (`origin_is_one_of` compares whole origins, never a prefix) before it writes `response()`. No `Origin` means the client is not a browser, and `null` is the origin of sandboxed pages: both are the caller's decision, and neither is "allowed" by `origin_is_one_of`.

## What it refuses

| Handshake (4.2.1) | Answer |
|---|---|
| Not `GET` (and not the `CONNECT` of HTTP/2, see below) | 405, `Allow: GET` |
| HTTP/1.0, a body, no or two `Host`, no `websocket` in `Upgrade`, no `upgrade` in `Connection`, no or two `Sec-WebSocket-Key`, a key that is not the canonical base64 of 16 bytes, two `Origin`, a bad `Sec-WebSocket-Protocol` or `Sec-WebSocket-Extensions` list, no or two or a malformed `Sec-WebSocket-Version` | 400 |
| `Sec-WebSocket-Version` other than 13 | 426 with `Sec-WebSocket-Version: 13` (section 4.4), and the `Upgrade` and `Connection` fields that a 426 needs (RFC 9110 sections 15.5.22 and 7.8) |
| An origin the caller does not accept | 403 (`Refusal::Forbidden`, the caller's choice) |

**Over HTTP/2** ([RFC 8441](https://www.rfc-editor.org/rfc/rfc8441)) the handshake is a `CONNECT` whose `:protocol` is `websocket`, and `accept` takes it too. The [`server`](../server/README.md#websockets-over-http2) crate hands it over as a request with the method `CONNECT` and one field named `:protocol`, a name that no HTTP/1.1 request can carry. It has no `Upgrade`, `Connection` or `Sec-WebSocket-Key` (section 5), so those three conditions are left out; the version, `Host` (from `:authority`), `Origin`, the subprotocols and the extensions are read by the same code and refused in the same way. `Handshake::response()` is then a `101` without `Upgrade`, `Connection` and `Sec-WebSocket-Accept`, which `server` sends as the `200` that HTTP/2 has in its place. A handler written for HTTP/1.1 needs no change. A `CONNECT` without the field, or with another protocol in it, is not a handshake (405).

Lists (`Connection`, `Upgrade`, `Sec-WebSocket-Protocol`) may be split over several lines and commas, in any case. The subprotocol is the first of the client's, in its order, that the caller supports; if none, no field and no failure. Extensions are checked for their grammar and, unless `accept_deflate` is used, never accepted: the answer has no `Sec-WebSocket-Extensions`.

| Frame | Close code |
|---|---|
| A reserved bit or opcode; a client frame not masked or a server frame masked; a length not in its shortest form or with its top bit set; a control frame over 125 bytes or without FIN; a continuation with nothing to continue; a new message inside an unfinished one; a close body of one byte or with a code that may not be on the wire (0 to 999, 1004 to 1006, 1015 and up to 2999, 5000 and up); any byte after a close | 1002 |
| Text, or a close reason, that is not UTF-8, found at the first byte that cannot be valid, across fragment borders | 1007 |
| A frame over `Limits::max_frame`; a message over `Limits::max_message` (for a message read in pieces, `PieceLimits::max_frame` and `PieceLimits::max_message`) — with `permessage-deflate`, a compressed payload over `max_frame` in total when a fragment's header is read, or a message whose decompressed bytes pass `max_message`, when they do | 1009 |

The decoder never holds more than `max_message` bytes of a message, one control payload (125) and a header (14), whatever the peer sends and however the bytes are split. Of a message that is read in pieces it holds `PieceLimits::max_piece` bytes at most. With `permessage-deflate` on, a compressed message is inflated as it arrives: the compressed bytes are held nowhere, the bytes counted are the decompressed ones, and each compressed message that is open has an inflater of its own, which is a window of 32 KiB and about 2 KiB of tables. Control frames may come between the fragments of a message. `CloseCode` holds 1000 to 1003, 1007 to 1014 (the IANA registry adds 1012 to 1014) and 3000 to 4999, so neither side of this crate can write a 1005, a 1006 or a 1015.

The errata of RFC 6455 that matter here are applied: 3150 (the key printed in section 4.1 has pad bits that are not zero; a key has to be canonical base64, so that one is refused), 3432 (the "masked Ping response" of section 5.7 is a Pong), 3433 and 11.3.2 (several `Sec-WebSocket-Extensions` lines are one list), 6997 (a quoted-string parameter value need not be a token) and 3227 (1011 may come from either side). Erratum 7262, still only reported, asks whether a close reason may be anything but UTF-8; it has to be UTF-8 here, as the Autobahn suite (7.5.1) expects.

## A message in pieces

**The pieces of a message are not a message until the piece with `last` has come.** A fault late in a message (text that is not UTF-8, a message over its limit, a broken frame, a compressed stream that breaks or is not whole, the peer's close, the end of the connection) is found after the caller has had the pieces before it, so whatever was done with them has to be undone then. A caller that cannot undo reads whole messages.

```rust
use ws::decode::{Limits, Part, Piece, PieceLimits};

let limits = Limits::new(1 << 20);                        // for whole messages, as before
let pieces = PieceLimits { max_piece: 16 << 10, max_frame: 1 << 32, max_message: 1 << 32 };
let mut conn = ws::connection::Connection::server(limits).with_pieces(pieces);
loop {
    match conn.receive_piece(input) {
        Ok((used, part)) => {
            input = &input[used..];
            let Some(part) = part else { break };             // all of `input` is used, and nothing waits
            if let Some(frame) = conn.answer_part(&part) { write(frame) }     // pong, or our close
            match part {
                Part::Piece(Piece::Binary { data, last }) => { file.write_all(&data)?; if last { keep(file) } }
                Part::Piece(Piece::Text { text, last }) => { /* always valid UTF-8 */ }
                Part::Cut(_) => discard(file),                // closed inside the message: it never ends
                Part::Ping(_) | Part::Pong(_) | Part::Close(_) => {}
            }
        }
        Err(error) => { discard(file); if let Some(frame) = conn.fail(error) { write(frame) } break }
    }
}
```

| | Whole (`feed`, `receive`, `recv`) | In pieces (`feed_piece`, `receive_piece`, `recv_piece`) |
|---|---|---|
| Gives | `Event::Message` at the last fragment | `Part::Piece` when the input ends, when `max_piece` bytes wait, before a control frame, and at the end of the message |
| Holds of a message | up to `Limits::max_message` | up to `PieceLimits::max_piece` (16 KiB unless set; under 4 counts as 4), whatever the frame: one frame of a gigabyte comes in pieces too |
| Limits | `Limits::max_frame`, `Limits::max_message` | `PieceLimits::max_frame`, `PieceLimits::max_message`, as `u64`; the same as `Limits` unless set |
| A fault | no byte of the message was given | the pieces before it were given; the bytes of the failing call that were not are dropped |
| The peer's close inside a message | `Event::Close`; the message is dropped | `Part::Cut` if a piece was given (over a socket an `UnexpectedEof` error), else `Part::Close` |

Both ways are one decoder, so the same bytes give the same error and the same close code, at the same byte, and however the bytes are cut the pieces of a message joined are the message that the other way gives. Pings, pongs and the close come as before, in their order on the wire, also between the pieces of a message, and are owed the same answers.

- **Text.** Each text piece is valid UTF-8. The bytes of a character that a frame border, a read or the piece size cuts are held back (3 at most) and come with the next piece. A byte that cannot be valid is refused when it is read, and a message that ends inside a character at its last frame.
- **Limits.** The limit on the whole message still holds, checked when a frame's header is read (for a compressed message as its bytes are inflated, see below): it no longer bounds memory, only how much a peer may send as one message. Unless `with_pieces` raises them, the limits are the connection's `Limits`, so a program that only changes the call refuses exactly what it refused before.
- **One way for a message.** A message belongs to the way that read its first byte. Whole messages and messages in pieces may follow one another on a connection; asking for a message the other way in its middle is `Error::Misuse` (over a socket `InvalidInput`), reads nothing and is not kept. Its close code is 1011, should the caller fail the connection for it.
- **Stopping early.** `skip_message` gives up the message that is open: the rest of it is read, checked and dropped, and the next message can be read either way. The reading still costs time, up to the limit on a message. Dropping the decoder, the connection or the socket owes nothing.
- **Ask again after a part, also with no input left.** A call that gave a part may have more to give without reading more: a compressed message expands, and one read of the socket can hold many pieces. Only a call that gives no part has used all its input and left nothing waiting. `Socket::recv_piece` does this by itself.
- **Compressed messages.** With `permessage-deflate`, a message that carries RSV1 is inflated as it arrives and comes in pieces of at most `max_piece` decompressed bytes, text checked as UTF-8 on those bytes with a cut character held back as above. `max_message` counts the decompressed bytes and refuses the message when they pass it, not at its end, so a payload that expands a million times is held a piece at a time and stopped at the limit. `max_frame` is on each frame's payload as it is on the wire, and also on the compressed bytes of all the message's frames together (blocks that hold nothing add nothing to what `max_message` counts, so that limit cannot bound them). A piece with `last` says that the compressed stream was whole: one that is cut short or lacks its end is a protocol error (1002) at the last frame, one with bytes after its last block when they come, and neither gets that piece. `skip_message` does not inflate the rest. The cost is one inflater for each compressed message while it is open (32 KiB of window, about 2 KiB of tables), in either way of reading.

## The closing handshake

| State | May send | May receive |
|---|---|---|
| `Open` | everything | everything |
| `CloseSent` | nothing | everything, until the peer's close |
| `CloseReceived` | data and our close, no ping or pong | nothing: any byte is an error |
| `Closed` | nothing | nothing: close the TCP connection |

A ping is answered with a pong of the same payload while the state is `Open`. A close is answered with a close that echoes its code, once, and never a second close frame is written, not even after a fault. A server closes the TCP connection as soon as the state is `Closed` (RFC 6455 section 5.5.1).

## Over a socket

```rust
use ws::{blocking::Socket, connection::Connection, decode::{Limits, Message}, handshake::accept};

// In a server handler: answer the handshake and take the socket.
match accept(call.request, &[]) {
    Ok(handshake) => handshake.response().switching(|stream, early| {
        let mut socket = Socket::new(stream, Connection::server(Limits::new(1 << 20)), early);
        while let Ok(Some(Message::Text(text))) = socket.recv() {
            let _ = socket.send_text(&text);
        }
    }),
    Err(_) => Response::text(400, "not a websocket"),
}
```

`recv` gives data messages in order and answers what is owed on the way: a pong for each ping, the close that ends the handshake. It gives `None` once the peer's close is answered. A fault of the peer sends its close frame once and is an `InvalidData` error; a stream that ends before a close is `UnexpectedEof`. `close` sends ours and reads until the peer's, dropping messages that come in between (section 7.1.2). Timeouts are the stream's own: set them on `get_ref()`.

`recv_piece` reads a message in pieces ([above](#a-message-in-pieces): they are not a message until the piece with `last`). It answers what `recv` answers. Once it has given a piece of a message it never gives `None` before the piece with `last`: the peer's close there (answered first) and the end of the stream are `UnexpectedEof` errors, a fault is `InvalidData`, and every call after such a close or fault is `UnexpectedEof` again until `skip_message` gives the message up. A close that comes before any piece of a message was given is the plain close, `None`. `recv` in the middle of a message in pieces is an `InvalidInput` error that reads nothing and closes nothing. `skip_message` drops the rest of the message, and `close` does so by itself. A read of the stream that fails, with a timeout too, loses nothing: make the same call again (the same one, since the call may have read the first bytes of the next message, which is then its to read).

```rust
let mut socket = Socket::new(stream, Connection::server(limits).with_pieces(pieces), early);
loop {
    match socket.recv_piece() {
        Ok(Some(piece)) => { out.write_all(piece.as_bytes())?; if piece.is_last() { commit(&mut out)? } }
        Ok(None) => break,                              // closed, and no message was cut
        Err(error) => { discard(&mut out); return Err(error) }   // the message never ended
    }
}
```

The stream that `switching` hands over is a `Box<dyn http::response::Wire>`, so the same code serves `ws://` and, with the `https` crate, `wss://`.

## `permessage-deflate`

RFC 7692 compression is available on purpose, off unless the caller asks for it. Context takeover is not negotiated (this crate compresses each message as a whole stream), so each message is a stream of its own: every negotiation asks for no context takeover in both directions, `server_no_context_takeover` and `client_no_context_takeover` (RFC 7692 section 7.1). A compressed payload is read as RFC 7692 section 7.2 gives it, a raw DEFLATE stream flushed with a sync flush whose trailing `00 00 ff ff` the receiver appends back, and also in the other form of section 7.2.3.4, a stream with its final block set and one zero octet after it. The encoder writes that second form, since `compress` writes only whole streams. On the server, `accept_deflate` negotiates it when one `permessage-deflate` offer in the client's list is acceptable: it uses only the four parameters of the RFC, none twice, none with a bad value, and `server_max_window_bits` only as 15, since the compressor always looks back the whole 32 KiB. The offers of one extension are alternatives, so the first acceptable one is taken and the others are passed over (RFC 7692 section 7.1.3). The offer need not carry the two flags, which a server may add (sections 7.1.1.1 and 7.1.1.2), so the offers of Chrome and Firefox, `permessage-deflate; client_max_window_bits` and plain `permessage-deflate`, are accepted; a `client_max_window_bits` hint is ignored. The answer carries `Sec-WebSocket-Extensions: permessage-deflate; server_no_context_takeover; client_no_context_takeover`, and `Handshake::deflate` says whether it was negotiated. On the client, `Opening::with_deflate` offers the same pair. A server may decline it: `check` still succeeds, and `agreed_deflate` says whether to use `Connection::client_deflate` or `Connection::client`. An answer that agrees to anything else than the pair is refused, except a `server_max_window_bits` from 8 to 15, which a server may add unasked (section 7.1.2.1) and which the decoder can read at any size up to 32 KiB; an unasked `client_max_window_bits` is still refused.

With the extension on, `Decoder::new_deflate` accepts RSV1 on the first frame of a data message and inflates the payload of such a message as it arrives, whole or [in pieces](#a-message-in-pieces); RSV1 on a control or continuation frame, or when the extension was not negotiated, is a protocol error (1002). `Encoder::deflate` compresses each data message and sets RSV1 on its frame. The `Limits::max_message` size limit counts decompressed bytes: a small compressed payload may expand to a message over the limit, and is refused with 1009 when its output passes the limit, before the message ends and with nothing over the limit held (the compressed payload of a fragmented message is bounded by `max_frame` in total, which bounds what a peer can make the inflater read for no output). Text is checked as UTF-8 on the decompressed bytes as they come. A payload that does not inflate is a protocol error (1002) where it is found. So is one that is not a whole stream: cut short or without its end, found at the last frame, or with bytes after its final block other than the one zero octet, found when they come. That check is on the stream itself, between two blocks after the four bytes `00 00 ff ff` are fed; a payload cut exactly four bytes before the end of a stored block, which those bytes would fill, is refused too.

## Broadcasting with the hub

`hub` broadcasts messages to many WebSocket connections through named rooms, with no I/O: the caller takes messages from a subscriber and writes them to its socket. It is the one module of this crate that uses threads, with `std` only (`Arc` and `Mutex`); every other module is pure.

```rust
use ws::hub::{Hub, Limits};
use ws::decode::Message;

let hub = Hub::new(Limits::new(16, 64, 32, 1 << 20));
// In each connection's handler:
let subscriber = hub.join("chat")?;                 // a bounded queue of 32 messages
subscriber.join("news")?;                           // the same subscriber, in another room
// In whichever thread publishes:
hub.publish("chat", Message::Text("hello".into()))?;
// In the connection's writer thread; `take` is the same without waiting:
while let Some(message) = subscriber.wait(Duration::from_secs(30)) {
    write_to_socket(&message);
}
// A subscriber whose queue is full is dropped from the room and told so:
if subscriber.is_dropped() {
    // close the socket, or rejoin
}
subscriber.leave();                                  // out of every room, queue kept
```

Publishing never blocks and never waits for a slow subscriber: when a subscriber's queue is full, it is dropped from that room, `is_dropped()` tells it so until it joins a room again, and the messages already queued are still taken. One subscriber has one queue for every room it joins, so a message published to any of its rooms lands in that queue. `Subscriber::leave` takes the subscriber out of all its rooms but keeps what is queued; `Hub::remove` drops the queue too, leaving the subscriber inert, and does nothing for a subscriber of another hub. A room whose last subscriber leaves or is dropped is freed. When the last clone of a `Subscriber` handle is dropped, it leaves its rooms as if by `leave`, so a connection that goes away without calling it does not keep a place (and count against `max_subscribers`) until its queue fills; dropping takes the hub's lock only, never a queue's lock, and a publish takes the hub's lock and then the queues', so a drop on another thread waits for a publish and cannot deadlock it. `Limits` bounds the rooms (`max_rooms`), the subscribers in one room (`max_subscribers`), the messages waiting in one queue (`max_queue`) and the bytes of one message (`max_message_bytes`). Each subscriber holds its own copy of a message, so the memory can reach the product of those three bounds.

## Not here

- No other extension: no fragmentation or multiplexing extensions. RSV2 and RSV3 are always an error; RSV1 is an error unless `permessage-deflate` was negotiated.
- No randomness: a client's handshake nonce and mask keys come from its caller. Keys a payload's author can predict let a hostile page poison a proxy's cache (section 10.3), so take them from a source of entropy.
- No clock: pings on a timer, a peer that never answers our close, and a handshake or read timeout are the caller's. The RFC asks for a TCP close after the closing handshake (section 7.1.1); the caller does it.
- No context takeover: with `permessage-deflate` each message is compressed by itself, and a compressed message is still written from a whole buffer. `compress` has an encoder that works in pieces (`compress::Encoder`); this crate does not use it yet.
- No sending from a reader: `Encoder::text(s, false)` and `binary(b, false)` write a message in fragments, and the caller reads its own source.
- No client side over HTTP/2, and no HTTP/3 (RFC 9220). A handshake whose request target is an absolute URI (section 4.2.1 allows it) is already refused as malformed by `http`, which takes only the origin form.
- No proof: these are `.rs` files for now, like the other crates.

## Tests

The tests in `src/tests/` check each claim in the modules' docs. The RFC's own examples (sections 1.3, 4.2.2 and 5.7, with errata 3150 and 3432 applied), the events of a conversation in every split position and a byte at a time, random streams in random splits against the limits, and every code from 0 to 65535 are among them. `pieces.rs` reads messages of every shape (text with characters of one to four bytes, binary, empty, one frame and many, empty frames and control frames between) in pieces, cut in two at every byte and a byte at a time, against the whole-message way; each fault late in a message in both ways; the limits at and one over; what is held while a frame of 1 GiB is read; and the socket with a stream that times out. For compressed messages it reads both forms of payload, fragmented down to a frame for each byte, at every cut against the whole-message way; 4 MiB that come from a payload a hundredth of that, a piece at a time, and the same payload against a limit in both ways before its last frame is sent; the limits at and one under; text that is bad or cut after inflation; and streams that are cut short, lack their end or have bytes after it. `autobahn.rs` is the groups of the [Autobahn test suite](https://github.com/crossbario/autobahn-testsuite) that a codec with no socket can answer (1 framing, 2 ping and pong, 3 and 4 reserved bits and opcodes, 5 fragmentation, 6 UTF-8, 7 closing, 9 and 10 limits), run against an echo server made of `Connection`. Groups 8, 12 and 13 are not covered: 8 is about a server that drops a connection with no close, and 12 and 13 are permessage-deflate, which the echo server of these tests does not negotiate.

```sh
stack/test.sh ws
```
