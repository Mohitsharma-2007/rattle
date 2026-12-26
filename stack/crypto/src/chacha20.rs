//! ChaCha20, the stream cipher of RFC 8439 (sections 2.1 to 2.4).
//!
//! The state is sixteen 32-bit words. The only operations are `+` modulo 2^32,
//! `^` and a rotation by a constant, so no step branches on, or indexes memory
//! by, the key or the data. Only the lengths of the buffers (public) decide how
//! often the loops run. Nothing here is checked for timing by a machine: see the
//! README for what that means.
//!
//! **The block counter.** The counter is 32 bits wide, so one key and nonce can
//! cover at most 2^32 blocks (256 GiB). RFC 8439 section 2.4 says nothing about
//! what happens past that. Here it is decided: [`apply`] returns
//! [`CounterOverflow`] if the data would need a block number above `u32::MAX`,
//! checks this before it changes a single byte, and never wraps the counter
//! around to reuse a keystream block. The last block, number `u32::MAX`, may be
//! used.
//!
//! Status: plain Rust, tested on the vectors of RFC 8439 (2.1.1 to 2.4.2, A.1
//! and A.2). It is proved: the text between the marks
//! `BEGIN chacha20/src/chacha20.rt` and `END chacha20/src/chacha20.rt` is that
//! of `chacha20/src/chacha20.rt` without its contracts, which Rattle proves
//! equal to RFC 8439, sections 2.1 to 2.4 (`chacha20/specs/Lib.antt`): the
//! quarter round, the block function, and `apply` both when the data fits the
//! counter and when it returns `CounterOverflow`; the README says what the
//! proof covers. `CounterOverflow`'s `Display` and `Error` are tested and not
//! proved. It has had no outside review, and nothing checks by machine that its
//! running time is independent of the key and the data. It does not wipe the
//! key from memory.

// BEGIN chacha20/src/chacha20.rt, without its clauses. The test `proved::text_is_that_of_chacha20_rt` checks it.
/// Bytes in a key.
pub const KEY_LEN: usize = 32;
/// Bytes in a nonce.
pub const NONCE_LEN: usize = 12;
/// Bytes in one block of keystream.
pub const BLOCK_LEN: usize = 64;

/// "expand 32-byte k" as four little-endian words (RFC 8439 section 2.3).
const CONSTANTS: [u32; 4] = [0x6170_7865, 0x3320_646e, 0x7962_2d32, 0x6b20_6574];

/// The data would need a block number above `u32::MAX`. Nothing was changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CounterOverflow;

/// One quarter round (RFC 8439 section 2.1) on the words at `a`, `b`, `c`, `d`.
#[inline(always)]
fn quarter_round(s: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    s[a] = s[a].wrapping_add(s[b]);
    s[d] = (s[d] ^ s[a]).rotate_left(16);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] = (s[b] ^ s[c]).rotate_left(12);
    s[a] = s[a].wrapping_add(s[b]);
    s[d] = (s[d] ^ s[a]).rotate_left(8);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] = (s[b] ^ s[c]).rotate_left(7);
}

/// Ten column rounds and ten diagonal rounds (twenty rounds in all).
fn twenty_rounds(s: &mut [u32; 16]) {
    for _ in 0..10 {
        quarter_round(s, 0, 4, 8, 12);
        quarter_round(s, 1, 5, 9, 13);
        quarter_round(s, 2, 6, 10, 14);
        quarter_round(s, 3, 7, 11, 15);
        quarter_round(s, 0, 5, 10, 15);
        quarter_round(s, 1, 6, 11, 12);
        quarter_round(s, 2, 7, 8, 13);
        quarter_round(s, 3, 4, 9, 14);
    }
}

fn word(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

/// The ChaCha20 block function (RFC 8439 section 2.3): 64 bytes of keystream
/// for this key, block `counter` and nonce.
pub fn block(key: &[u8; KEY_LEN], counter: u32, nonce: &[u8; NONCE_LEN]) -> [u8; BLOCK_LEN] {
    let mut start = [0u32; 16];
    start[..4].copy_from_slice(&CONSTANTS);
    for i in 0..8 {
        start[4 + i] = word(&key[4 * i..]);
    }
    start[12] = counter;
    for i in 0..3 {
        start[13 + i] = word(&nonce[4 * i..]);
    }
    let mut s = start;
    twenty_rounds(&mut s);
    let mut out = [0u8; BLOCK_LEN];
    for i in 0..16 {
        out[4 * i..4 * i + 4].copy_from_slice(&s[i].wrapping_add(start[i]).to_le_bytes());
    }
    out
}

/// Whether `len` bytes starting at block `counter` stay within block `u32::MAX`.
/// Takes the length as a `u64` so that a test can ask about 256 GiB without
/// having that much memory. No data at all always fits.
pub(crate) fn fits(counter: u32, len: u64) -> bool {
    let blocks = len.div_ceil(BLOCK_LEN as u64);
    blocks == 0 || u64::from(counter) + blocks - 1 <= u64::from(u32::MAX)
}

/// XORs `data` with the keystream that starts at block `counter`. Encrypting
/// and decrypting are the same call.
///
/// Data of `n` bytes uses blocks `counter` to `counter + ceil(n / 64) - 1`. If
/// that last number is above `u32::MAX` this returns [`CounterOverflow`] and
/// leaves `data` as it was. The counter never wraps.
pub fn apply(
    key: &[u8; KEY_LEN],
    counter: u32,
    nonce: &[u8; NONCE_LEN],
    data: &mut [u8],
) -> Result<(), CounterOverflow> {
    if !fits(counter, data.len() as u64) {
        return Err(CounterOverflow);
    }
    for (i, chunk) in data.chunks_mut(BLOCK_LEN).enumerate() {
        // Cannot wrap: the check above covers the last block.
        let stream = block(key, counter.wrapping_add(i as u32), nonce);
        for (byte, k) in chunk.iter_mut().zip(stream.iter()) {
            *byte ^= k;
        }
    }
    Ok(())
}
// END chacha20/src/chacha20.rt

impl std::fmt::Display for CounterOverflow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the ChaCha20 block counter would pass 2^32 - 1")
    }
}

impl std::error::Error for CounterOverflow {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rfc8439_vectors::{arr, unhex, BLOCKS, STREAMS};

    const KEY: [u8; KEY_LEN] = [7; KEY_LEN];
    const NONCE: [u8; NONCE_LEN] = [9; NONCE_LEN];

    /// 2.1.1 and 2.2.1 (a quarter round), 2.3.2 and A.1 (the block function), 2.4.2
    /// and A.2 (the stream). One test: a wrong rotation breaks all of them.
    #[test]
    fn rfc8439_quarter_round_block_and_stream_vectors() {
        let mut s = [0u32; 16];
        s[..4].copy_from_slice(&[0x1111_1111, 0x0102_0304, 0x9b8d_6f43, 0x0123_4567]);
        quarter_round(&mut s, 0, 1, 2, 3);
        assert_eq!(s[..4], [0xea2a_92f4, 0xcb1c_f8ce, 0x4581_472e, 0x5881_c4bb]);
        for (i, v) in BLOCKS.iter().enumerate() {
            let got = block(&arr(v.key), v.counter, &arr(v.nonce));
            assert_eq!(got.to_vec(), unhex(v.keystream), "block vector {i}");
        }
        for (i, v) in STREAMS.iter().enumerate() {
            let mut data = unhex(v.plain);
            apply(&arr(v.key), v.counter, &arr(v.nonce), &mut data).unwrap();
            assert_eq!(data, unhex(v.cipher), "stream vector {i}");
        }
        rfc8439_2_2_1_and_2_3_2_states();
    }

    #[test]
    fn the_stream_is_the_blocks_one_after_another_and_the_last_is_cut() {
        for len in 0..=200usize {
            for counter in [0u32, 1, 41] {
                let mut data = vec![0u8; len];
                apply(&KEY, counter, &NONCE, &mut data).unwrap();
                let mut want = Vec::new();
                for i in 0..len.div_ceil(BLOCK_LEN) {
                    want.extend_from_slice(&block(&KEY, counter + i as u32, &NONCE));
                }
                want.truncate(len);
                assert_eq!(data, want, "length {len}, counter {counter}");
            }
        }
    }

    #[test]
    fn applying_twice_gives_the_data_back() {
        let original: Vec<u8> = (0..300u32).map(|i| (i * 7) as u8).collect();
        let mut data = original.clone();
        apply(&KEY, 5, &NONCE, &mut data).unwrap();
        assert_ne!(data, original);
        apply(&KEY, 5, &NONCE, &mut data).unwrap();
        assert_eq!(data, original);
    }

    #[test]
    fn the_counter_changes_the_keystream_and_so_does_each_input() {
        let a = block(&KEY, 1, &NONCE);
        assert_ne!(a, block(&KEY, 2, &NONCE));
        assert_ne!(a, block(&[8; KEY_LEN], 1, &NONCE));
        assert_ne!(a, block(&KEY, 1, &[10; NONCE_LEN]));
    }

    #[test]
    fn counter_overflow_is_an_error_and_leaves_data_alone() {
        // One block from the last number is fine (next test); two are not.
        let mut data = vec![0x5a; BLOCK_LEN + 1];
        assert_eq!(apply(&KEY, u32::MAX, &NONCE, &mut data), Err(CounterOverflow));
        assert!(data.iter().all(|&b| b == 0x5a), "data was changed");
        // Starting lower: n blocks from u32::MAX - n + 2 would end at u32::MAX + 1.
        let mut data = vec![0x5a; 3 * BLOCK_LEN];
        assert_eq!(apply(&KEY, u32::MAX - 1, &NONCE, &mut data), Err(CounterOverflow));
        assert!(data.iter().all(|&b| b == 0x5a), "data was changed");
        // Exactly three blocks end at u32::MAX.
        assert_eq!(apply(&KEY, u32::MAX - 2, &NONCE, &mut data), Ok(()));
        the_counter_limit_is_exact_for_lengths_of_gigabytes();
    }

    /// The limit itself, on lengths that no machine could hold: block `u32::MAX`
    /// is the last one, so from block 1 the longest data is 2^32 - 1 blocks.
    fn the_counter_limit_is_exact_for_lengths_of_gigabytes() {
        let last = u64::from(u32::MAX);
        assert!(fits(1, 64 * last));
        assert!(!fits(1, 64 * last + 1));
        assert!(fits(0, 64 * (last + 1)));
        assert!(!fits(0, 64 * (last + 1) + 1));
        assert!(fits(u32::MAX, 64));
        assert!(!fits(u32::MAX, 65));
        assert!(fits(u32::MAX, 0) && fits(0, 0) && fits(7, 0));
        assert!(!fits(0, u64::MAX) && !fits(u32::MAX, u64::MAX));
        // The limit is what `apply` enforces, one byte either side of it.
        let mut data = vec![0u8; BLOCK_LEN * 2 + 1];
        assert_eq!(apply(&KEY, u32::MAX - 1, &NONCE, &mut data), Err(CounterOverflow));
        data.pop();
        assert_eq!(apply(&KEY, u32::MAX - 1, &NONCE, &mut data), Ok(()));
    }

    /// RFC 8439 2.2.1: a quarter round inside a whole state, on words 2, 7, 8
    /// and 13, which checks that each of the eight calls of a double round
    /// picks the words that the RFC says. And 2.3.2: the state that the block
    /// function starts from, and the state after twenty rounds, before the
    /// start state is added back.
    fn rfc8439_2_2_1_and_2_3_2_states() {
        let mut s: [u32; 16] = [
            0x879531e0, 0xc5ecf37d, 0x516461b1, 0xc9a62f8a, 0x44c20ef3, 0x3390af7f, 0xd9fc690b, 0x2a5f714c,
            0x53372767, 0xb00a5631, 0x974c541a, 0x359e9963, 0x5c971061, 0x3d631689, 0x2098d9d6, 0x91dbd320,
        ];
        quarter_round(&mut s, 2, 7, 8, 13);
        assert_eq!(
            s,
            [
                0x879531e0, 0xc5ecf37d, 0xbdb886dc, 0xc9a62f8a, 0x44c20ef3, 0x3390af7f, 0xd9fc690b, 0xcfacafd2,
                0xe46bea80, 0xb00a5631, 0x974c541a, 0x359e9963, 0x5c971061, 0xccc07c79, 0x2098d9d6, 0x91dbd320,
            ]
        );
        let key = arr::<KEY_LEN>("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f");
        let nonce = arr::<NONCE_LEN>("000000090000004a00000000");
        let mut start = [0u32; 16];
        start[..4].copy_from_slice(&CONSTANTS);
        for i in 0..8 {
            start[4 + i] = word(&key[4 * i..]);
        }
        start[12] = 1;
        for i in 0..3 {
            start[13 + i] = word(&nonce[4 * i..]);
        }
        assert_eq!(
            start,
            [
                0x61707865, 0x3320646e, 0x79622d32, 0x6b206574, 0x03020100, 0x07060504, 0x0b0a0908, 0x0f0e0d0c,
                0x13121110, 0x17161514, 0x1b1a1918, 0x1f1e1d1c, 0x00000001, 0x09000000, 0x4a000000, 0x00000000,
            ]
        );
        let mut s = start;
        twenty_rounds(&mut s);
        assert_eq!(
            s,
            [
                0x837778ab, 0xe238d763, 0xa67ae21e, 0x5950bb2f, 0xc4f2d0c7, 0xfc62bb2f, 0x8fa018fc, 0x3f5ec7b7,
                0x335271c2, 0xf29489f3, 0xeabda8fc, 0x82e46ebd, 0xd19c12b4, 0xb04e16de, 0x9e83d0cb, 0x4e3c50a2,
            ]
        );
    }

    #[test]
    fn the_last_counter_value_is_usable() {
        let mut data = vec![0u8; BLOCK_LEN];
        apply(&KEY, u32::MAX, &NONCE, &mut data).unwrap();
        assert_eq!(data, block(&KEY, u32::MAX, &NONCE));
        // A short piece of the last block, and no data at any counter.
        let mut short = vec![0u8; 5];
        apply(&KEY, u32::MAX, &NONCE, &mut short).unwrap();
        assert_eq!(short, &data[..5]);
        apply(&KEY, u32::MAX, &NONCE, &mut []).unwrap();
    }
}

#[cfg(test)]
mod proved {
    /// `chacha20/src/chacha20.rt` without what rustc can't read or reads elsewhere: its header (inner
    /// attributes, comments but not doc comments, `ghost` imports, `use` lines and blank lines), and
    /// each `requires` or `ensures` clause, to the line where its braces close. A signature whose
    /// clauses go takes back the `{` that followed them.
    fn without_clauses(rt: &str) -> Vec<String> {
        let header = |l: &str| {
            l.starts_with("#![")
                || (l.starts_with("//") && !l.starts_with("///"))
                || l.starts_with("ghost {")
                || l.starts_with("use ")
                || l.trim().is_empty()
        };
        let mut out: Vec<String> = Vec::new();
        let mut depth = 0i64;
        let mut after_clause = false;
        for line in rt.lines().skip_while(|l| header(l)) {
            let text = line.trim_start();
            let braces = line.matches('{').count() as i64 - line.matches('}').count() as i64;
            if depth > 0 {
                depth += braces;
                after_clause = depth == 0;
            } else if text.starts_with("requires ") || text.starts_with("ensures ") {
                depth = braces;
                after_clause = depth == 0;
            } else if after_clause && text == "{" {
                out.last_mut().expect("a signature before its clauses").push_str(" {");
                after_clause = false;
            } else {
                out.push(line.to_string());
                after_clause = false;
            }
        }
        while out.last().is_some_and(|l| l.is_empty()) {
            out.pop();
        }
        out
    }

    // Rattle's `include_str!` reads no file outside `src/`, so only rustc runs this (stack/rattle.sh).
    #[cfg(panic = "unwind")]
    #[test]
    fn text_is_that_of_chacha20_rt() {
        let here = include_str!("chacha20.rs");
        let begin =
            here.lines().position(|l| l.starts_with("// BEGIN chacha20/src/chacha20.rt")).expect("the mark BEGIN");
        let end = here.lines().position(|l| l == "// END chacha20/src/chacha20.rt").expect("the mark END");
        let between: Vec<String> = here.lines().skip(begin + 1).take(end - begin - 1).map(String::from).collect();
        let proved = without_clauses(include_str!("../chacha20/src/chacha20.rt"));
        for (i, (a, b)) in between.iter().zip(&proved).enumerate() {
            assert_eq!(a, b, "line {} after the mark BEGIN differs from chacha20/src/chacha20.rt", i + 1);
        }
        assert_eq!(between.len(), proved.len(), "chacha20.rs and chacha20/src/chacha20.rt have different lengths");
    }
}
