# http2

HTTP/2 for the Rattle back end, so far HPACK header compression (RFC 7541) the binary frames, stream states with flow control, and one server connection driven from bytes to events (RFC 9113). Tracking: [#272](https://github.com/openrattleorg/rattle/issues/272).

All code here is pure (no sockets, no clocks, no threads, no `unsafe`, standard library only) so it can be verified in AnTT when moved from `.rs` to `.rt`.

## Current scope: HPACK

| Module | What it does |
|---|---|
| `hpack::integer` | Prefix-coded integers for 1–8 bit prefixes (RFC 7541 section 5.1) |
| `hpack::huffman` | Canonical Huffman encoder and strict decoder for all 256 byte values + EOS rejection (RFC 7541 section 5.2 and Appendix B) |
| `hpack::table` | The 61-entry static table (Appendix A) and FIFO dynamic table with size accounting (`name.len() + value.len() + 32`), eviction, and max-size updates |
| `hpack::block` | Whole header blocks: an `Encoder` and a `Decoder`, each keeping its dynamic table in step with the peer's. Table size updates lead the next block (the lowest size first); never-indexed fields stay out of every table; the decoder refuses bad indexes, cut strings, misplaced or too-large size updates and lists over their size limit |

### Example

```rust
let header = http2::hpack::Header::new(b":method", b"GET");
let mut block = Vec::new();
http2::hpack::Encoder::new(true).encode(&[header.clone()], &mut block);
let mut decoder = http2::hpack::Decoder::new(4096, 4096);
assert_eq!(decoder.decode(&block).unwrap(), vec![header]);
```

## Current scope: frames

| Module | What it does |
|---|---|
| `frame` | Reads and writes all ten frame types (RFC 9113 section 6). `decode` waits for a whole frame, refuses one longer than the advertised SETTINGS_MAX_FRAME_SIZE before its payload arrives, strips padding and ignores the reserved bit. Each wrong stream, wrong size, bad padding, zero window increment and out-of-range setting comes back as a connection or stream error with its RFC 9113 error code. Unknown types are kept so the caller can ignore them |

## Current scope: streams

| Module | What it does |
|---|---|
| `stream` | The server side of one connection's streams (RFC 9113 sections 5.1 and 6.9). Client streams must be odd and rising; opening one closes the idle ones below it; streams past SETTINGS_MAX_CONCURRENT_STREAMS are refused. DATA and HEADERS on idle, half-closed or closed streams get the error section 5.1 names. Both receive windows (stream and connection) are enforced, `release` returns the WINDOW_UPDATE frames that give room back, and the send windows follow WINDOW_UPDATE and SETTINGS_INITIAL_WINDOW_SIZE, below zero if need be, never above 2^31-1 |

## Current scope: one connection

| Module | What it does |
|---|---|
| `conn` | One server connection, bytes in and bytes out. Checks the client preface and that SETTINGS comes first, answers SETTINGS and PING, joins HEADERS with their CONTINUATIONs (nothing may interleave, and a block that never ends is cut off), decodes them even for a refused stream so the HPACK tables stay in step, gives padding back at once, and turns each error into RST_STREAM or GOAWAY. Responses are split to the client's frame size and sent within its windows; END_STREAM waits for the last byte. After `go_away`, open streams go on and frames on a stream the client opens later are dropped: no event and no answer, but their header blocks are decoded and their DATA is counted and given back, so the tables and the connection's window stay in step (RFC 9113 section 6.8) |

### Tunnels and the setting of RFC 8441

This crate has the transport's half of a WebSocket over HTTP/2 ([RFC 8441](https://www.rfc-editor.org/rfc/rfc8441)) and knows nothing of WebSockets. The [`server`](../server/README.md#websockets-over-http2) crate uses it: it sets the switch, answers the CONNECT, and moves the tunnel's bytes to a handler.

| What | How |
|---|---|
| The setting | `Config::enable_connect_protocol`, off unless set, adds `SETTINGS_ENABLE_CONNECT_PROTOCOL` (0x8) with the value 1 to the SETTINGS frame. A connection sends one SETTINGS frame that is not an acknowledgment, so a 1 is never followed by a 0 (RFC 8441 section 3). With it off, not a byte differs. What a client sends for 0x8 is ignored: it "does not have any impact" on a server |
| Which stream is a tunnel | The caller says so: `Connection::tunnel(stream)` when it sends the 2xx that answers a CONNECT, since this crate reads no field of a request. It returns `true` for a stream that is open in both directions. For a stream that was never opened, a closed one, or one that either side has ended it returns `false` and changes nothing |
| HEADERS on a tunnel | A stream error, PROTOCOL_ERROR: a tunnel carries DATA and nothing else (RFC 9113 section 8.5). The block is decoded first, as every block is |
| Flow control | A tunnel's bytes are held against its own window alone. The connection's window gets them back when they arrive (also those that came before `tunnel` was called), and `release` gives back the stream's window only, as the bytes are used. A tunnel that nobody reads stops at `initial_window_size` and holds up no other stream |

**What one connection can make its caller hold.** Without tunnels, the connection's window bounds all unreleased bytes: `initial_window_size`. A tunnel is outside that window, so the bound is `initial_window_size` for each tunnel plus `initial_window_size` for all other streams together: less than `(max_concurrent_streams + 1) * initial_window_size` when every stream is a tunnel whose window is shut. A caller that marks tunnels has to be able to hold that. The bound holds when tunnels end, too: a tunnel that ends while the caller still holds bytes of it keeps its place among the `max_concurrent_streams` until `release` has been told of them all (no frame is sent for them). So a caller releases every byte of every `Data` event, as for any stream, also after the tunnel's `Reset` or end; one that only drops them leaves the place taken for good.

The `server` crate runs `conn` on its sockets, with prior knowledge on the port of HTTP/1.1 ([server](../server/README.md#http2)). HTTP/2 over TLS follows with the TLS transport.

## Tests

```sh
stack/test.sh http2
```

They check RFC 7541 Appendix C.1 integer vectors, the C.3, C.4 and C.5 header blocks byte for byte, a 50-block round trip with the tables kept equal, and overflow handling, all 256 byte values through Huffman encode/decode, invalid Huffman padding and explicit EOS rejection, and static/dynamic table indexing and eviction rules. For frames: every type round-trips byte for byte, a cut frame waits, and each refusal named above returns its error code. For streams: requests walk the states, identifier, concurrency and closed-stream rules, both receive windows, released bytes, send capacity and a shrinking initial window. For a connection: a GET from preface to response, bad prefaces, CONTINUATION rules, PING/SETTINGS/RST/GOAWAY handling, a refused stream that keeps the tables in step, broken header blocks, request-body windows and padding, and responses cut to the client's frame size and windows. For GOAWAY: what comes on new streams after it, with the tables and the window still in step, and the open streams going on. For RFC 8441: the setting only when asked for and the bytes of a connection without it, kept as they were before the setting existed; which streams `tunnel` takes; HEADERS on a tunnel; whose window each byte of a tunnel is in; and the most that a connection with tunnels holds.
