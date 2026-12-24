# compress

DEFLATE (RFC 1951), gzip (RFC 1952) and zlib (RFC 1950) in plain Rust, for the gzip layer of [`middleware`](../middleware/README.md) and the PNG files of [`image`](../image/README.md). Tracking: [#276](https://github.com/openrattleorg/rattle/issues/276).

| Module | Function | Notes |
|---|---|---|
| `crc32` | `crc32(bytes)`, `update(crc, bytes)` | The CRC of gzip and PNG |
| `deflate` | `deflate(bytes) -> Vec<u8>` | Raw DEFLATE: the shortest of stored blocks, one fixed-code block and one dynamic-code block |
| `inflate` | `inflate(bytes, max) -> Result<Vec<u8>, Error>` | Stored, fixed and dynamic blocks; refuses more than `max` bytes of output |
| `gzip` | `gzip(bytes)`, `gunzip(bytes, max)` | Writes one member, no name and no time, so the output depends on the input alone; reads a series of members (RFC 1952 §2.2) |
| `zlib` | `zlib(bytes)`, `unzlib(bytes, max)`, `adler32(bytes)` | The wrapper PNG keeps its pixels in; no preset dictionary |
| `decoder` | `Decoder::new(format, max)`, `feed(input, output)`, `finish()`, `is_done()`, `between_blocks()` | Decompression a piece at a time, for `Format::Deflate`, `Zlib` or `Gzip`: [below](#a-piece-at-a-time). The three functions above that read are loops around it |

## Example

```rust
let input: &[u8] = b"hello hello hello";
let packed = compress::gzip(input);
let restored = compress::gunzip(&packed, input.len()).unwrap();
assert_eq!(restored.as_slice(), input);
```

The `max` bound stops decompression at that many output bytes, protecting memory from a small stream expanding without bound.

## A piece at a time

`Decoder` reads a stream that does not fit in memory, or that is still arriving ([#1772](https://github.com/openrattleorg/rattle/issues/1772)). It does no I/O: give it the bytes as you get them, and a buffer to write into.

**What `feed` writes is not checked until `finish` returns `Ok`.** `gunzip` and `unzlib` give no byte of a stream whose CRC-32, length or Adler-32 is wrong. A `Decoder` has given the bytes out by the time it reads the checksum at the end. Keep what you did with them undoable until `finish` is `Ok`, and undo it on any error. If you can't, use the whole-buffer functions.

```rust
use compress::{Decoder, Format};

let packed = compress::gzip(b"hello hello hello");
let mut decoder = Decoder::new(Format::Gzip, 1 << 20);
let mut restored = Vec::new();
let mut buffer = [0u8; 4096];
for piece in packed.chunks(5) {
    let mut rest = piece;
    loop {
        let (used, written) = decoder.feed(rest, &mut buffer)?;
        restored.extend_from_slice(&buffer[..written]); // unchecked so far
        rest = &rest[used..];
        // All of the piece is taken and no output waits.
        if rest.is_empty() && written < buffer.len() {
            break;
        }
    }
}
decoder.finish()?; // only now are the bytes the stream's
```

| What | How it behaves |
|---|---|
| Pieces | Of any size, one byte and none included. The bytes written and the answer are the same however the input is cut, and the same as the whole-buffer function's |
| Output | Goes to your buffer and nowhere else, so one call gives at most what the buffer holds. At most 32 KiB waits inside the decoder; while it waits, the decoder reads no further |
| Memory | A 32 KiB window, the code tables and a few numbers, whatever `max` is and whatever the stream says |
| `max` | The most output in all, over all gzip members and for as long as the decoder lives; one byte more is `TooLarge`. It does not bound the input: a header's file name, or blocks and members that hold nothing, can go on without a byte of output, so bound the input yourself, in bytes or in time |
| The end | `finish()` is `Ok` only when a whole stream was read and all its output taken. A stream that stops in the middle is `Truncated`. For raw DEFLATE and zlib, `feed` stops at the last byte of the stream and says how many bytes it used; feeding more is `Trailing`. gzip reads on into the next member, and bytes that do not start one are `Trailing`. When the input has ended, call `finish`: a loop that waits for `is_done` never ends on a stream that was cut short |
| Errors | Given only after all the output decoded before them, and never by a call that wrote bytes. After one, every call repeats it |
| `between_blocks()` | True when the input so far ends a block at the end of a byte with no output waiting, as after a sync flush (`00 00 ff ff`), where a message of `permessage-deflate` ends in a stream that stays open. It says that nothing is cut in the middle, not that a flush was seen |

## What it does not do

- **Compression a piece at a time.** `deflate`, `gzip` and `zlib` take the whole input and give the whole output, with no flush: the second half of [#1772](https://github.com/openrattleorg/rattle/issues/1772). The middleware compresses whole bodies only.
- **A reader or a writer around `Decoder`.** It takes and gives slices; the caller does the I/O.
- **Stopping after one gzip member.** `Format::Gzip` reads a series of members, as `gunzip` does, and does not say where one ends.
- **`Content-Encoding: deflate`**: the middleware never sends it, since browsers disagree on whether it means a zlib stream or raw DEFLATE; gzip is what they all accept. The zlib format itself is here, for PNG.

## Limits

The encoder tries at most 64 earlier places for each repeat, so its time is linear in the input. Tokens are packed in a u32 each, so the token list uses at most 4 bytes per input byte; the output buffers grow with the input. Code lengths are limited to 15 bits for the literal/length and distance codes and to 7 bits for the code length code, as RFC 1951 section 3.2.7 requires. A dynamic block always has at least two distance codes: the RFC allows a lone one, which some readers of cabinets refuse. The decoder stops at `max` bytes of output, so a small stream cannot fill the memory (a 1 KB stream can expand to more than 1 MB). With several gzip members, `max` covers all of their outputs together. A stored block that would pass `max` is read to its end (at most 65,535 bytes, kept nowhere) before it is refused, so that a stream cut short inside it is `Truncated` however it arrives. `Decoder` holds 32 KiB of window and never more than that of output that waits.

## Sizes

Before the dynamic codes, the encoder wrote the shorter of one fixed-code block and stored blocks. The dynamic codes make repetitive input smaller:

| Shape | Input | Before | After |
|---|---|---|---|
| Repetitive HTML text | 3,500 bytes | at most 70 bytes | at most 70 bytes |
| One byte repeated | 100,000 bytes | at most 650 bytes | at most 120 bytes |
| Random bytes | 10,000 bytes | 10,005 bytes | 10,005 bytes |

A test asserts these as upper bounds, so the documentation cannot drift from the code.

## Tests

`stack/test.sh compress`. They check the CRC check values, that every input of many shapes (empty, noise, runs, text, a repeat at the edge of the window) comes back through `inflate` and `gunzip`, streams written by zlib (fixed, dynamic and stored) against fixed bytes, the output limit over several members together, that truncated, trailing, reserved and wrong-checksum streams are refused, that the dynamic code tables read back from the written bytes are complete and within the length limits, that long runs of code lengths use the repeat symbols, and that the dynamic codes are picked when they are the shortest and never make the output larger than the fixed-only encoder did; Adler-32 against its check value and a long run of 0xFF, and zlib streams from Python's zlib.

`decoder_tests.rs` holds `Decoder` to the whole-buffer functions and both to the decoder as it was before (`reference.rs`, kept for the tests): streams of every kind (stored, fixed, dynamic, mixed blocks and a sync flush from zlib, zlib, gzip with every header field, several members, empty) are decoded whole, one byte at a time, cut in two at every place, cut at random with a fixed seed, and into output buffers of one byte, and so is each of them cut short at every length, with each byte changed, with bytes after its end, and with the limit at, over and under its size. Every way has to give the same bytes and the same error, and on an error the same bytes before it.
