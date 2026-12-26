# http3

HTTP/3 for the Rattle back end, as bytes in and bytes out: the packets of QUIC version 1 ([RFC 9000](https://www.rfc-editor.org/rfc/rfc9000), [RFC 9001](https://www.rfc-editor.org/rfc/rfc9001)), what HTTP/3 puts on QUIC's streams ([RFC 9114](https://www.rfc-editor.org/rfc/rfc9114), [RFC 9204](https://www.rfc-editor.org/rfc/rfc9204)), the recovery of lost packets ([RFC 9002](https://www.rfc-editor.org/rfc/rfc9002)), the streams with their limits (RFC 9000 sections 2 to 4), when to acknowledge a packet (section 13.2), a connection's IDs, whether the peer is at its address, a client that moves to another, and its end (sections 5.1 and 8 to 10), the connection that joins all of these with the TLS handshake, and a server's side of HTTP/3 on its streams. The UDP socket, the clock and the threads are in [`https`](../https/README.md#http3), which serves with it. Tracking: [#273](https://github.com/openrattleorg/rattle/issues/273).

All code here is pure (no sockets, no clocks, no threads, no `unsafe`, only the standard library, [`crypto`](../crypto/README.md), the handshake of [`tls`](../tls/README.md) and the Huffman code of [`http2`](../http2/README.md)) so it can be verified in AnTT when moved from `.rs` to `.rt`. Today it is tested, not proved.

## Current scope: packets

| Module | What it does |
|---|---|
| `quic::varint` | Integers of 1, 2, 4 or 8 bytes (RFC 9000 section 16) and a reader that never goes past its bytes |
| `quic::number` | Packet numbers cut to 1 to 4 bytes and found again (section 17.1, Appendix A) |
| `quic::header` | What a datagram holds before any key is used (section 17): Initial, 0-RTT, Handshake, 1-RTT, Retry and Version Negotiation packets, those of other versions, and several packets in one datagram. A bad one is dropped with a reason and never closes a connection, since anyone can send it |
| `quic::frame` | All frame types, 0x00 to 0x1e, both ways (section 19). A frame that breaks a rule is refused with its error code when read and isn't written. `decode_all` also checks which packets a frame may be in and which side may send it |
| `quic::params` | Transport parameters, with their limits and defaults (section 18). Unknown ones are ignored; one sent twice, or a server's own from a client, is refused |
| `quic::protect` | Keys from a secret, sealing and opening packets, header protection, key updates and the tag of a Retry packet (RFC 9001 section 5), with AES-128-GCM and ChaCha20-Poly1305 |

## Current scope: lost packets

| Module | What it does |
|---|---|
| `quic::recovery` | The round-trip time, which packets are lost (three later ones arrived, or 9/8 of a round trip passed), and when to send a probe, for the three packet number spaces and with one timer (RFC 9002 sections 5 and 6). An acknowledgment of a packet that was never sent is refused |
| `quic::congestion` | How much may be in flight: NewReno with slow start, one cut for each round trip with losses or ECN marks, a new start after persistent congestion, and no growth while the program has nothing to send (section 7) |

The caller gives each call the time, sets one timer to `timer()`, and asks `congestion.may_send` before it sends. In one place this does more than the RFC's pseudocode: a client whose only waiting packets are 0-RTT still gets a timer, as section 6.2.2.1 asks, so that it can't wait forever for a server that waits for it.

Left to `quic::connection`: what to send again, sending the probes and pacing (`pace` tells the time between two packets). Whether ECN counts are believable is checked nowhere, so the connection marks no packet and doesn't use them. The packet and time thresholds don't adapt to a path that reorders much.

## Current scope: acknowledgments

| Module | What it does |
|---|---|
| `quic::acks` | Which packets arrived, so that none is taken twice, and when to say so (RFC 9000 section 13.2): at once for a handshake packet, a second packet, a gap or a sign of congestion, and otherwise within `max_ack_delay`. It builds the ACK frame for the room that a packet has left, with its delay and the ECN counts |

The caller asks `is_new` before it looks at an opened packet, calls `on_packet` after its frames were taken, and puts `next_frame` in each packet that it sends, or in one of its own when `is_due`. An acknowledgment is never acknowledged by itself, so two idle sides fall silent.

It remembers 32 ranges of packets in each space. When a peer leaves more gaps than that, the oldest range is forgotten, and packets that old are refused from then on: their content has to come again in a new packet. A side that only receives has its ACK frames acknowledged now and then too: `quic::connection` adds a PING (section 13.2.4).

## Current scope: streams and flow control

| Module | What it does |
|---|---|
| `quic::streams` | All streams of a connection: opening and accepting them, reading, writing, finishing, giving up, asking the peer to stop, and every limit on both sides: bytes on a stream, bytes on all of them, and how many streams of each kind. It refuses a frame for a stream or a part that doesn't exist, tells the peer higher limits as the program reads, and says when the peer's limits are in the way |
| `quic::receive` | One stream coming in: bytes in any order, twice or with gaps, put back in order. Its final size never changes (section 4.5), and bytes that differ from those that came before close the connection |
| `quic::send` | One stream going out: kept until the peer has it, and what was lost sent again before anything new. Only what is still true is repeated (section 13.3) |
| `quic::marks` | One bit for each byte of a stream, behind the other two |

The caller gives `on_frame` the frames of each opened packet, fills packets with `next_frame`, and tells `on_acked` or `on_lost` what became of each frame it sent, as `quic::recovery` finds out. Streams take turns; there are no priorities.

A hostile peer can't make it use more memory than this side allows: unread bytes are limited by `initial_max_data`, streams by the limits on their number, and bytes on their way by a send buffer for each stream. A stream cut into single bytes with gaps between them costs one bit for each byte, not an entry for each piece.

The limits don't adapt to a fast path: a window stays as large as the transport parameters say. Bytes that the program has already read are gone, so a peer that sends others in their place isn't noticed. RFC 9000 allows that (section 2.2).

## Current scope: parts of the connection

| Module | What it does |
|---|---|
| `quic::ids` | The connection IDs of both sides (RFC 9000 section 5.1): giving the peer new ones, taking and retiring its own, a fresh one for each path, and the check that the transport parameters name the IDs of the handshake (section 7.3). Also stateless resets (section 10.3): knowing one that comes, in time that tells nothing about the token, and writing one that is shorter than what it answers |
| `quic::path` | Whether the peer is at an address (section 8). Until then a server sends at most three times what came from there. It sends challenges ever further apart, takes only the right answer, checks again for full datagrams, and gives up after three probe periods |
| `quic::places` | A client that comes from another address (section 9), because it changed its network or its NAT forgot it. Only its newest packet that isn't a probe moves the connection. The new address has to answer a challenge, first a small one and then one in a full datagram, and gets at most three times what came from it until then. The last address is asked too, and packets go back there if the new one doesn't answer. Another address gets another connection ID, unless the client kept its own |
| `quic::lifetime` | The end of a connection (section 10): the idle timeout, the closing side that answers ever fewer packets, the draining side that is silent, and the application's error hidden in packets that the handshake doesn't protect yet |

They read no clock and make no random numbers: the caller gives the time, new IDs, their tokens and the bytes of each challenge.

A hostile peer can't make them grow: this side keeps at most as many of the peer's IDs as its `active_connection_id_limit` says, at most four times as many that it has given up, hands out at most 4 of its own, and answers only the last 4 challenges of a flood.

`places` keeps at most three addresses: the one in use, the last that was shown, and the last that only asked.

## Current scope: the connection

| Module | What it does |
|---|---|
| `quic::connection` | One connection of a client or a server: datagrams in, datagrams out, and one timer. It drives the handshake of `tls`, keeps the three packet number spaces apart, throws each key away when its time is over (RFC 9001 section 4.9), puts packets of several levels in one datagram, sends again what was lost, spreads what it sends over time, and closes with the right code when the peer breaks a rule |
| `quic::handshake` | The handshake's bytes at each level, in CRYPTO frames: put back in order, at most 64 KiB ahead, and never after the level is over (RFC 9001 section 4.1.3) |
| `quic::endpoint` | Which connection of a server a datagram is for (RFC 9000 sections 5.2, 6, 8.1.2 and 10.3), by the connection IDs that were handed out, wherever it comes from. It starts one for a client's first full datagram that opens, asks for a Retry token when many clients haven't shown their address yet, refuses new ones when full, and answers other versions and packets of a connection that is lost |
| `quic::token` | A server's tokens (RFC 9000 sections 8.1.2 to 8.1.4) and the two packets that it sends without a connection: Retry, and the refusal of a bad Retry token. A token is sealed, opens only for the client's address (and for Retry its port and new ID), ends after 15 seconds or a day, and validates once |
| `quic::phases` | The keys of 1-RTT packets and their updates (section 6): the answer to the peer's update, the old keys for three more probe periods, and an error for a peer that updates too early or uses old keys on newer packets |

The caller gives the time, a source of random bytes, and the ID of its own side. After each call it asks `send` for datagrams until there are none, and sets one timer to `timer()`.

A key isn't used too often (section 6.6): 1-RTT keys are updated after as many packets as `Config` says, and the connection closes after 2^36 packets that didn't open, or just under 2^23 Initial packets sent.

A hostile peer can't make it grow. A packet that no key opens yet is dropped, not kept, and comes again. A peer that acknowledges nothing gets no more than 1024 packets with only an ACK frame. A server sends at most three times what came until the client has shown that it is at its address.

A hostile sender can't make `quic::endpoint` grow either: `Limits` says how many connections there may be, and how many of them from clients that haven't shown their address. It answers a datagram with at most one of its own.

A client follows one Retry packet: it sends the same hello again with the server's token and starts loss recovery over. A server can give the client a token for its next connection (`offer_token`, `take_token`).

A server follows a client that moves, once the handshake is confirmed (section 9). On another network it measures the round-trip time and the window anew; after a change of the port alone it goes on with what it knows (section 9.4). `peer_address` tells the last address that the client has shown to be at.

What it doesn't do: it neither offers nor takes 0-RTT, a client never moves of its own wish and takes no preferred address, and a server offers none. It never looks for a larger datagram size than `Config` says, sets no ECN marks, and speaks only ChaCha20-Poly1305 after the Initial packets, as `tls` does.

## Current scope: HTTP/3 on streams

| Module | What it does |
|---|---|
| `qpack` | Header fields compressed (RFC 9204), with the static and the dynamic table. A `Decoder` tells a section that has to wait for entries, one over the size limit, and an error. An `Encoder` never drops an entry that the peer may need, never lets more streams wait than the peer allows, keeps sensitive fields out of the table, and copies a field in steady use before it is dropped |
| `frame` | A reader for each stream: bytes cut anywhere in, DATA handed on as it comes, other frames whole and under a limit. It refuses a frame on the wrong stream or from the wrong side by its head alone, and checks SETTINGS first, GOAWAY and MAX_PUSH_ID. Also the kinds of unidirectional streams |
| `settings` | The SETTINGS frame. Unknown ones are ignored; one sent twice, or of HTTP/2 alone, is refused |
| `message` | Requests, responses and trailers: which fields they must and may have, the order of their frames, `content-length` against the content, interim responses, HEAD and CONNECT. It is strict, against request smuggling. Extended CONNECT (RFC 9220) isn't here |
| `server` | A server's side of a connection, over `quic::streams`: the control stream with SETTINGS, the client's control and QPACK streams, a request from each stream as events, and responses in pieces. A malformed request ends its own stream, a broken rule of the connection closes it, and after GOAWAY new requests are rejected |

The caller asks `server` for `next_event` after each datagram until it gives nothing, answers with `respond`, `send` and `finish`, and gives up a request that takes too long with `cancel`.

A hostile client can't make `server` grow: it reads at most 16 KiB of a stream at a time and only when no event waits, holds one piece of each response, and lets a request's fields be only as large as it said in SETTINGS. A request with more gets `TooLarge`, for an answer with status 431. It uses only QPACK's static table, so its field sections are a bit larger than they could be, and no request waits for another.

### Example

```rust
let header = http3::qpack::Header::new(b":method", b"GET");
let mut section = Vec::new();
http3::qpack::Encoder::new(true).encode(0, &[header.clone()], &mut section);
let mut decoder = http3::qpack::Decoder::new(0, 0, 10_000);
assert_eq!(decoder.decode(0, &section).unwrap(), http3::qpack::Section::Fields(vec![header]));
```

## Not here yet

| Part | What it needs |
|---|---|
| A client that moves of its own wish, or to a server's preferred address | The connection |
| A client's side of HTTP/3 | The connection |
| AES-256-GCM packets | HKDF with SHA-384 in `crypto` |

## Tests

```sh
stack/test.sh http3
```

They check the examples of both RFCs byte for byte: the integers and packet numbers of RFC 9000 Appendix A, and from RFC 9001 Appendix A the client's and the server's Initial packets, the Retry packet, the ChaCha20-Poly1305 packet and the secret after a key update. Every frame type is compared with its bytes, read back, and refused when cut anywhere. Each limit is tested on both sides of its border, each frame in each kind of packet, and a packet with any one bit changed must not open. Random and damaged input must not make a reader panic.

For recovery, each time and window is worked out by hand from RFC 9002, with the example of its section 7.6.3, and 200 simulated transfers over paths that drop up to 70% of the packets must end with each packet acknowledged or lost exactly once.

For acknowledgments, the ranges are compared with a plain set of numbers, an ACK frame is built for every size of room, and two sides over a path that drops, repeats and reorders packets must acknowledge everything in time and then stop.

For streams, each limit is tried on both sides of its border and each frame on each kind of stream. Bytes come reordered, overlapping and changed, two sides send each other 24 streams over paths that drop, repeat and reorder packets, and 50,000 random frames must be taken only within the limits that were told.

For the parts of the connection, each limit and each time is tried on both sides of its border, and two sides change their connection IDs all the time over a path that drops, repeats and reorders packets: neither may break a rule, and each must end with an ID that the other knows.

For the connection, 60 pairs of a client and a server make a handshake, send data both ways, update their keys and close, over paths that drop, repeat and reorder datagrams. A peer that breaks the rules with rightly sealed packets must be refused with the right code, thousands of random frames must not make it panic, and the Initial packets of RFC 9001 Appendix A reach TLS on both sides.

For a client that moves, a client and a server talk through the test, which gives the client other addresses. Each rule of section 9 has its test, a packet that somebody else sends on from their own address must not take the connection away, and clients that change their address and ID at random, some of them over a path that drops every eighth datagram, must lose no byte.

For the datagrams of many connections, clients behind one address, with the same made-up ID, from another address, with bad, late and repeated tokens and from before a restart must each get their own connection, the right answer or none, and thousands of random datagrams must not make it panic.

For QPACK, the whole conversation of RFC 9204 Appendix B comes out the same byte for byte on both sides, and two peers whose streams arrive late and in any order must agree on every section. For HTTP/3, each frame is tried on each stream from each side, streams are cut at every byte, and lists of malformed requests, responses and fields are refused. One request goes through every layer, into a sealed packet and back.

For the server's side, a client on the other end of the streams breaks each rule in turn and must get the right code on the right stream, answers longer than every window must arrive whole, and thousands of random pieces on random streams must not make it panic.

`stack/controls.py http3` plants a bug for each main rule and checks that these tests catch it.
