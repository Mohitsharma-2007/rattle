//! Tests of `Encoder` (#1772): every stream is written from pieces cut in
//! many ways, which must all give the same bytes, and those are read back
//! by `Decoder` and by the whole-buffer functions.

use crate::decoder::{Decoder, Format};
use crate::decoder_tests::{LETTERS, TEXT, cut, hex, judge, next, noise};
use crate::deflate::{MAX_STORED, WINDOW};
use crate::encoder::{Encoder, HELD};
use crate::{Error, deflate, gunzip, gzip, inflate, unzlib, zlib};

const FORMATS: [Format; 3] = [Format::Deflate, Format::Zlib, Format::Gzip];

/// One stream: each message fed in pieces of the lengths that `lengths`
/// gives in turn, a flush after each message when `flush`, then the end.
fn pack(format: Format, messages: &[&[u8]], flush: bool, mut lengths: impl FnMut() -> usize) -> Vec<u8> {
    let mut encoder = Encoder::new(format);
    let mut out = Vec::new();
    for message in messages {
        for piece in cut(message, &mut lengths) {
            encoder.feed(piece, &mut out);
        }
        if flush {
            encoder.flush(&mut out);
        }
    }
    encoder.finish(&mut out);
    out
}

fn unpack(format: Format, data: &[u8], max: usize) -> Result<Vec<u8>, Error> {
    match format {
        Format::Deflate => inflate(data, max),
        Format::Zlib => unzlib(data, max),
        Format::Gzip => gunzip(data, max),
    }
}

/// Holds one stream to the contract: every cut of its messages gives the
/// bytes of the uncut one, and they read back to the messages. Returns the
/// stream.
fn hold(format: Format, messages: &[&[u8]], flush: bool) -> Vec<u8> {
    let input = messages.concat();
    let what = format!("{format:?}, {} bytes in {} messages, flush {flush}", input.len(), messages.len());
    let want = pack(format, messages, flush, || usize::MAX);
    let mut seed = input.len() as u32 + 1772;
    assert_eq!(pack(format, messages, flush, || 1), want, "{what}: a byte at a time");
    assert_eq!(pack(format, messages, flush, || next(&mut seed) % 4), want, "{what}: short pieces and empty ones");
    assert_eq!(pack(format, messages, flush, || next(&mut seed) % 300), want, "{what}: pieces under 300");
    assert_eq!(pack(format, messages, flush, || 257 + next(&mut seed) % 3), want, "{what}: pieces of a repeat's length");
    assert_eq!(pack(format, messages, flush, || next(&mut seed) % 70_000), want, "{what}: long pieces");
    if input.len() <= 500 {
        // In two pieces, cut at every place of the input.
        for at in 0..=input.len() {
            let mut encoder = Encoder::new(format);
            let mut out = Vec::new();
            let mut before = 0;
            for message in messages {
                let cut = at.clamp(before, before + message.len()) - before;
                encoder.feed(&message[..cut], &mut out);
                encoder.feed(&message[cut..], &mut out);
                if flush {
                    encoder.flush(&mut out);
                }
                before += message.len();
            }
            encoder.finish(&mut out);
            assert_eq!(out, want, "{what}: cut at {at}");
        }
        assert_eq!(judge(format, &want, input.len(), false), Ok(input.clone()), "{what}: read in pieces");
    }
    assert_eq!(unpack(format, &want, input.len()), Ok(input), "{what}: read whole");
    want
}

fn lines(len: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0u32;
    while out.len() < len {
        out.extend_from_slice(format!("{i} GET /items/{} 200 {}ms\n", i * i % 977, i % 13).as_bytes());
        i += 1;
    }
    out.truncate(len);
    out
}

/// Inputs of every shape, short and longer than a few blocks.
fn inputs() -> Vec<Vec<u8>> {
    let block = noise(30_000, 4);
    vec![
        Vec::new(),
        b"a".to_vec(),
        b"ab".to_vec(),
        b"abc".to_vec(),
        b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_vec(),
        TEXT.to_vec(),
        LETTERS.to_vec(),
        noise(300, 9),
        noise(1_500, 10),
        vec![0u8; 1_000],
        lines(1_900),
        lines(65_535),
        lines(65_536),
        noise(70_000, 3),
        vec![0u8; 140_000],
        // The same 30 000 bytes again and again: repeats from far back.
        [block.as_slice(), &block, &block, &block, &block, &block, &block].concat(),
        [lines(60_000), noise(50_000, 5), vec![7u8; 40_000], lines(50_000)].concat(),
    ]
}

#[test]
fn every_cut_of_the_input_gives_the_same_stream_and_it_reads_back() {
    for input in inputs() {
        for format in FORMATS {
            hold(format, &[&input], false);
        }
    }
}

#[test]
fn every_cut_gives_the_same_stream_with_flushes_too() {
    let long = lines(150_000);
    let random = noise(40_000, 6);
    let streams: Vec<Vec<&[u8]>> = vec![
        vec![b"hello hello hello, ", b"hello again, hello"],
        vec![b"", b"a", b"", b"a"],
        vec![TEXT, LETTERS, TEXT, &LETTERS[..100]],
        vec![&long[..70_000], &long[70_000..70_001], &long[70_001..]],
        vec![&random, &random[..20_000], &long[..66_000], &random],
    ];
    for messages in streams {
        for format in FORMATS {
            hold(format, &messages, true);
        }
    }
}

#[test]
fn a_stream_of_one_block_is_what_the_whole_buffer_functions_write() {
    // Long enough to be past what `deflate` may do its own way for a short
    // input, and no longer than one block.
    let letters: Vec<u8> = noise(20_000, 8).iter().map(|b| b'a' + (b & 15)).collect();
    for input in [noise(1_000, 1), lines(3_500), letters, vec![0u8; 65_535], noise(65_535, 2), lines(65_535)] {
        assert_eq!(pack(Format::Deflate, &[&input], false, || 999), deflate(&input), "{} bytes", input.len());
        assert_eq!(pack(Format::Zlib, &[&input], false, || 999), zlib(&input), "{} bytes", input.len());
        assert_eq!(pack(Format::Gzip, &[&input], false, || 999), gzip(&input), "{} bytes", input.len());
    }
}

#[test]
fn a_stream_that_was_fed_nothing_is_a_valid_empty_one() {
    assert_eq!(pack(Format::Deflate, &[], false, || 1), [0x03, 0x00]);
    assert_eq!(pack(Format::Deflate, &[b""], false, || 1), [0x03, 0x00]);
    assert_eq!(pack(Format::Zlib, &[], false, || 1), [0x78, 0x9C, 0x03, 0x00, 0, 0, 0, 1]);
    assert_eq!(pack(Format::Gzip, &[], false, || 1), hex("1f8b08000000000000ff03000000000000000000"));
    for format in FORMATS {
        assert_eq!(unpack(format, &pack(format, &[], false, || 1), 0), Ok(Vec::new()));
    }
}

/// What a decoder gives for `input`, all of which it must take.
fn read(decoder: &mut Decoder, input: &[u8]) -> Vec<u8> {
    let mut given = Vec::new();
    let mut buffer = [0u8; 1000];
    let mut rest = input;
    loop {
        let (used, written) = decoder.feed(rest, &mut buffer).unwrap();
        given.extend_from_slice(&buffer[..written]);
        rest = &rest[used..];
        if rest.is_empty() && written < buffer.len() {
            return given;
        }
    }
}

#[test]
fn after_a_flush_the_reader_has_every_byte_so_far() {
    let long = lines(100_000);
    let random = noise(5_000, 7);
    let messages: [&[u8]; 7] = [b"hello", b"", &long[..70_000], b"x", &random, &long[..300], &long[70_000..]];
    for format in FORMATS {
        let mut encoder = Encoder::new(format);
        let mut decoder = Decoder::new(format, usize::MAX);
        for message in messages {
            let mut out = Vec::new();
            for piece in message.chunks(777) {
                encoder.feed(piece, &mut out);
            }
            encoder.flush(&mut out);
            assert!(out.ends_with(&[0x00, 0x00, 0xFF, 0xFF]), "{format:?}, {} bytes", message.len());
            assert_eq!(read(&mut decoder, &out), message, "{format:?}: all of the message, and no more");
        }
        let mut out = Vec::new();
        encoder.finish(&mut out);
        assert_eq!(read(&mut decoder, &out), b"");
        assert_eq!(decoder.finish(), Ok(()));
    }
}

#[test]
fn a_flush_with_nothing_new_writes_the_empty_block_again() {
    let empty_block = [0x00, 0x00, 0x00, 0xFF, 0xFF];
    let mut encoder = Encoder::new(Format::Deflate);
    let mut out = Vec::new();
    encoder.flush(&mut out);
    assert_eq!(out, empty_block, "a flush before any input");
    encoder.feed(b"abc", &mut out);
    assert_eq!(out.len(), 5, "three bytes wait for more");
    encoder.flush(&mut out);
    let so_far = out.len();
    assert!(so_far > 10 && out.ends_with(&empty_block[1..]));
    encoder.flush(&mut out);
    encoder.feed(b"", &mut out);
    encoder.flush(&mut out);
    assert_eq!(out[so_far..], [empty_block, empty_block].concat());
    encoder.finish(&mut out);
    assert_eq!(out[so_far + 10..], [0x03, 0x00], "the end after a flush is an empty last block");
    assert_eq!(inflate(&out, 3), Ok(b"abc".to_vec()));

    // The header of the format comes before the first flush.
    let mut encoder = Encoder::new(Format::Gzip);
    let mut out = Vec::new();
    encoder.flush(&mut out);
    assert_eq!(out, hex("1f8b08000000000000ff000000ffff"));
    encoder.finish(&mut out);
    assert_eq!(gunzip(&out, 0), Ok(Vec::new()));
}

/// The lengths of the stored blocks that `stream` is made of.
fn stored_lengths(stream: &[u8]) -> Vec<usize> {
    let mut lengths = Vec::new();
    let mut at = 0;
    loop {
        assert!(stream[at] <= 1, "no stored block at {at}, after {lengths:?}");
        let len = u16::from_le_bytes([stream[at + 1], stream[at + 2]]);
        assert_eq!(u16::from_le_bytes([stream[at + 3], stream[at + 4]]), !len);
        lengths.push(len as usize);
        let last = stream[at] == 1;
        at += 5 + len as usize;
        if last {
            assert_eq!(at, stream.len());
            return lengths;
        }
    }
}

#[test]
fn a_block_is_cut_by_its_place_in_the_input() {
    // Noise is stored. A repeat of 258 bytes starts at 65 400 and would end
    // after what one stored block holds: the block is cut before it, and
    // the repeat is a block of a few bytes.
    let mut input = noise(65_400, 11);
    input.extend_from_within(65_000..65_258);
    let stream = hold(Format::Deflate, &[&input], false);
    assert_eq!(stream[..5], [0x00, 0x78, 0xFF, 0x87, 0x00], "a stored block of 65 400 bytes");
    assert_eq!(stream[5..65_405], input[..65_400]);
    assert!(stream.len() < 65_405 + 8, "{} bytes", stream.len());

    // No block has more than 65 535 bytes of input, whatever is fed.
    let stream = hold(Format::Deflate, &[&noise(200_000, 13)], false);
    let lengths = stored_lengths(&stream);
    assert_eq!(lengths.iter().sum::<usize>(), 200_000);
    assert!(lengths[..3].iter().all(|&len| len > MAX_STORED - 258 && len <= MAX_STORED), "{lengths:?}");
}

#[test]
fn repeats_are_found_from_far_back_and_over_a_flush() {
    // Seven times the same 30 000 bytes of noise: all but the first are
    // repeats from 30 000 back, found however far the stream has gone.
    let block = noise(30_000, 4);
    let input = [block.as_slice(), &block, &block, &block, &block, &block, &block].concat();
    let stream = pack(Format::Deflate, &[&input], false, || 4_000);
    assert!(stream.len() < 30_005 + 6 * 500, "{} bytes", stream.len());
    assert_eq!(inflate(&stream, input.len()), Ok(input));

    // A repeat exactly a window back is found; one byte further is not.
    for (period, found) in [(32_768, true), (32_769, false)] {
        let block = noise(period, 5);
        let input = [block.as_slice(), &block, &block].concat();
        let stream = pack(Format::Deflate, &[&input], false, || 4_000);
        assert_eq!(stream.len() < period + 5_000, found, "period {period}: {} bytes", stream.len());
        assert_eq!(inflate(&stream, input.len()), Ok(input));
    }

    // A later message repeats an earlier one: it takes a few bytes, and the
    // same message at the start of a stream takes them all.
    let message = noise(200, 6);
    let mut encoder = Encoder::new(Format::Deflate);
    let (mut first, mut second) = (Vec::new(), Vec::new());
    encoder.feed(&message, &mut first);
    encoder.flush(&mut first);
    encoder.feed(&message, &mut second);
    encoder.flush(&mut second);
    assert_eq!(first.len(), 5 + 200 + 5);
    assert!(second.len() < 12, "{} bytes", second.len());

    // The last two bytes of a message are a place a repeat can start, once
    // the byte after them has come.
    let (a, b) = (noise(100, 7), noise(50, 8));
    let third = [&a[98..], &b[..40]].concat();
    let far = pack(Format::Deflate, &[&a, &b, &third], true, || 1_000);
    let near = pack(Format::Deflate, &[&a, &b, &b[..40]], true, || 1_000);
    assert_eq!(far.len(), near.len(), "42 bytes from one place cost what 40 do");
}

#[test]
fn the_encoder_holds_a_bounded_part_of_the_input() {
    let input = [lines(300_000), noise(200_000, 14), vec![0u8; 200_000], lines(300_000)].concat();
    for size in [1, 1_000, 100_000, usize::MAX] {
        let mut encoder = Encoder::new(Format::Deflate);
        let mut out = Vec::new();
        let mut most = (0, 0, 0);
        for piece in input.chunks(size.min(input.len())) {
            encoder.feed(piece, &mut out);
            let (data, tokens, written) = encoder.held();
            most = (most.0.max(data), most.1.max(tokens), most.2.max(written));
        }
        assert!(most.0 <= HELD && most.1 <= MAX_STORED && most.2 <= 4 * WINDOW, "pieces of {size}: {most:?}");
        // 256 KiB of chains and these: under 800 KiB.
        assert!((256 << 10) + most.0 + 4 * most.1 + most.2 < 800 << 10, "pieces of {size}: {most:?}");
        encoder.finish(&mut out);
        assert_eq!(inflate(&out, input.len()).as_ref(), Ok(&input));
    }

    // A stream of short messages holds what they need, not what a long
    // input would.
    let mut encoder = Encoder::new(Format::Deflate);
    let mut out = Vec::new();
    for message in input[..20_000].chunks(100) {
        encoder.feed(message, &mut out);
        encoder.flush(&mut out);
    }
    let (data, tokens, written) = encoder.held();
    assert!(data <= 40_000 && tokens <= 200 && written <= 1_000, "{data}, {tokens} and {written}");
}

#[test]
fn feed_gives_the_blocks_out_as_they_fill() {
    let input = noise(200_000, 15);
    let mut encoder = Encoder::new(Format::Deflate);
    let mut out = Vec::new();
    for piece in input.chunks(10_000) {
        encoder.feed(piece, &mut out);
    }
    // Three blocks are full; the fourth waits for the end.
    assert_eq!(stored_lengths(&[&out[..], &[1, 0, 0, 0xFF, 0xFF]].concat()).len(), 4, "{} bytes", out.len());
    assert!(out.len() > 3 * (MAX_STORED - 258), "{} bytes", out.len());
    encoder.finish(&mut out);
    assert_eq!(inflate(&out, input.len()), Ok(input));
}

#[test]
fn a_block_that_starts_inside_a_byte_takes_the_form_that_ends_first() {
    // A first block of exactly 65 535 bytes ends somewhere inside a byte.
    // After it come 16 to 47 bytes with 9-bit fixed codes and no repeats:
    // near 30 of them the fixed codes (10 + 9n bits) and the bytes as they
    // are (3 bits, the rest of the byte, 4 bytes, n bytes) cost the same,
    // and which is shorter depends on where the first block ended. The
    // dynamic codes cost more than either. Whatever that place is, it is
    // one place for all the tails, and every stream is as short as the
    // better of the two forms makes it for some such place.
    const TAILS: [usize; 12] = [16, 20, 23, 25, 26, 27, 28, 29, 30, 32, 36, 47];
    let mut late = false;
    for shift in 0..40 {
        let mut first = vec![b'a'; 3 + 5 * shift];
        first.resize(1_000 + 18 * shift, b'b');
        first.resize(65_535, 0);
        let tail: Vec<u8> = noise(47, 16 + shift as u32).iter().map(|b| b | 0x90).collect();
        let alone = pack(Format::Deflate, &[&first], false, || 50_000).len();
        let lengths = TAILS.map(|n| pack(Format::Deflate, &[&first, &tail[..n]], false, || 50_000).len());
        // `used` bits of the last byte of the first block are taken.
        let fits: Vec<usize> = (1..=8)
            .filter(|used| {
                let start = 8 * (alone - 1) + used;
                TAILS.iter().zip(&lengths).all(|(&n, &len)| {
                    let fixed = (start + 10 + 9 * n).div_ceil(8);
                    let stored = (start + 3).div_ceil(8) + 4 + n;
                    len == fixed.min(stored)
                })
            })
            .collect();
        assert!(!fits.is_empty(), "shift {shift}: {alone} alone, then {lengths:?}");
        late |= fits.iter().all(|&used| used == 6 || used == 7);
        let whole = [&first[..], &tail[..]].concat();
        assert_eq!(inflate(&pack(Format::Deflate, &[&whole], false, || 50_000), whole.len()), Ok(whole));
    }
    // Some first block ended with six or seven bits of its last byte taken:
    // there the header of a stored block does not fit, and its padding is
    // most of a byte more.
    assert!(late);
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Streams that zlib 1.3 and gzip 1.12 read back to their input (checked
/// with Python's `zlib` and `gzip` modules and with `gzip -d` when they were
/// recorded; the first also piece by piece, up to its first flush): a change
/// of any byte of them shows here.
#[test]
fn the_streams_that_zlib_and_gzip_read_stay_the_same() {
    let zeros = vec![0u8; 100_000];
    let got = [
        ("two messages, each flushed", pack(Format::Deflate, &[b"hello hello hello, ", b"hello again, hello"], true, || 5)),
        ("zlib with two flushes", pack(Format::Zlib, &[LETTERS, TEXT], true, || 7)),
        ("gzip", pack(Format::Gzip, &[TEXT], false, || 3)),
        ("gzip of two blocks", pack(Format::Gzip, &[&zeros], false, || 1_234)),
        ("two blocks and two flushes", pack(Format::Deflate, &[&zeros[..70_000], &zeros[..1]], true, || 999)),
    ];
    let want = [
        "ca48cdc9c9574022751400000000ffff827012d31333f3a01c00000000ffff0300",
        "789c1490b71103410c036be5d17bf61fe935830011cc6aeb6b4f49cc4c77e0a23dc6ba500815e9f9bc3f5cfe94cfb38072f010d9638aa56aef91b1903743f197900f688c53a7e21df6ac88dfee20df44bfc4d07536533ccebd04efd466cae06b88138daf12db6053c34453b8702a8d97cdad98ab749223f6b97e4ab00cec120bf746d516d805b3f511bbf2845124121035146a57090dc26d419a09a1a72e70d0409577ce3b2f5fc112b45fd92ae4d9b39d0fcca48b02c77787cc9965df4bb9958c816663eb3966fcb60c7ccf558da849acfb4cd216b402d28e9eb45aff71acaf45fd000000ffff0ac94855282ccd4cce56482aca2fcf5348cbaf50c82acd2d2856c82f4b2d5228014ae72456552aa4e4a7eb29d04e31000000ffff03002838d3eb",
        "1f8b08000000000000ff0bc94855282ccd4cce56482aca2fcf5348cbaf50c82acd2d2856c82f4b2d5228014ae72456552aa4e4a7eb29d04e310058001e0087000000",
        "1f8b08000000000000ffecc1810000000080a0fda917a902000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000080db8343020000000041ff5f7bc300000000000000000000000000000000000000000000000000000000000000000000b0157d9511d4a0860100",
        "ecc1810000000080a0fda917a902000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000080d98343020000000041ff5f7bc20800000000b00b0000ffff6200000000ffff0300",
    ];
    for ((name, stream), want) in got.iter().zip(want) {
        assert_eq!(to_hex(stream), want, "{name}");
    }
}
