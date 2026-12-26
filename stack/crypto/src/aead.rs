//! AEAD_CHACHA20_POLY1305 (RFC 8439 section 2.8): encrypt and authenticate in one step.
//!
//! [`seal`] turns a message into `ciphertext || tag` (the tag is 16 bytes).
//! [`open`] checks the tag first and only then decrypts, so a caller never sees
//! the plaintext of a message that was changed. The `_in_place` variants do the
//! same inside one `Vec<u8>`; they are the ones TLS wants, one record at a time.
//!
//! * The **additional data** is authenticated but not encrypted. TLS 1.3 passes
//!   the 5-byte record header (RFC 9846 section 5.2).
//! * The **nonce** must be different for every message under one key. A repeat
//!   gives away the XOR of two plaintexts and lets an attacker forge. This code
//!   cannot check it. TLS 1.3 builds the nonce from a record counter (RFC 9846
//!   section 5.3), so no random nonce is needed or wanted.
//! * **Lengths.** RFC 8439 section 2.8 limits a message to 2^38 - 64 bytes
//!   (`MAX_PLAINTEXT`), the one-time key taking block 0 and the data blocks
//!   1 to 2^32 - 1, and the additional data to 2^64 - 1 bytes, which a `usize`
//!   cannot exceed. A longer message is [`Error::TooLong`]; nothing is changed.
//! * **A forged or damaged message** is [`Error::Forged`]. The tag is compared
//!   with [`crate::ct::eq`], so the time does not say how many bytes were right.
//!   A message shorter than a tag is [`Error::TooShort`] (its length is public).
//!   After any error, the buffer of `open_in_place` holds what it held before.
//!
//! Tested against the vectors of RFC 8439 and proved against a plain reading of RFC 8439
//! section 2.8 (`aead/specs/Lib.antt`), over the proved ChaCha20 and Poly1305: `seal` gives
//! `ciphertext || tag`, and `open` gives the plaintext exactly when the tag matches. Not proved: that
//! nothing panics, and that the time does not depend on the secrets. The keys
//! and the one-time key are not wiped from memory afterwards.

use crate::chacha20;
use crate::ct;
use crate::poly1305::{self, Poly1305};

pub use crate::chacha20::{KEY_LEN, NONCE_LEN};

// BEGIN aead/src/aead.rt, without its clauses. The test `proved::text_is_that_of_aead_rt` checks it.
/// Bytes in the tag that `seal` appends.
pub const TAG_LEN: usize = poly1305::TAG_LEN;
/// The longest message in bytes: 2^38 - 64 (RFC 8439 section 2.8).
pub const MAX_PLAINTEXT: u64 = 64 * ((1 << 32) - 1);

/// Why a message was not sealed or opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The message is longer than the RFC allows ([`MAX_PLAINTEXT`]).
    TooLong,
    /// The sealed message is shorter than a tag.
    TooShort,
    /// The tag does not match: the key, nonce, additional data or message differ.
    Forged,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Error::TooLong => "the message is longer than ChaCha20-Poly1305 allows",
            Error::TooShort => "the sealed message is shorter than its tag",
            Error::Forged => "the tag does not match: the message was changed or the key is wrong",
        })
    }
}

impl std::error::Error for Error {}

/// RFC 8439 section 2.8's limit on the message: `text` bytes. The limit on the
/// additional data is 2^64 - 1 bytes, which no slice can exceed, so it needs no check.
fn check_length(text: u64) -> Result<(), Error> {
    if text > MAX_PLAINTEXT {
        return Err(Error::TooLong);
    }
    Ok(())
}

/// The one-time Poly1305 key for this key and nonce: the first 32 bytes of
/// ChaCha20 block 0 (RFC 8439 section 2.6).
pub fn poly1305_key(key: &[u8; KEY_LEN], nonce: &[u8; NONCE_LEN]) -> [u8; poly1305::KEY_LEN] {
    let block = chacha20::block(key, 0, nonce);
    let mut one_time = [0u8; poly1305::KEY_LEN];
    for i in 0..poly1305::KEY_LEN {
        one_time[i] = block[i];
    }
    one_time
}

/// The tag over the additional data and the ciphertext (RFC 8439 section 2.8):
/// `aad`, zeros to 16 bytes, `ciphertext`, zeros to 16 bytes, then the two
/// lengths as 64-bit little-endian numbers, additional data first.
fn tag(
    key: &[u8; KEY_LEN],
    nonce: &[u8; NONCE_LEN],
    aad: &[u8],
    ciphertext: &[u8],
) -> [u8; TAG_LEN] {
    let mut mac = Poly1305::new(&poly1305_key(key, nonce));
    mac.update(aad);
    mac.pad_to_block();
    mac.update(ciphertext);
    mac.pad_to_block();
    let aad_len = (aad.len() as u64).to_le_bytes();
    let text_len = (ciphertext.len() as u64).to_le_bytes();
    mac.update(&aad_len);
    mac.update(&text_len);
    mac.finish()
}

/// Encrypts the message in `buf` and appends the tag: `buf` becomes
/// `ciphertext || tag`, 16 bytes longer. On an error `buf` is not changed.
pub fn seal_in_place(
    key: &[u8; KEY_LEN],
    nonce: &[u8; NONCE_LEN],
    aad: &[u8],
    buf: &mut Vec<u8>,
) -> Result<(), Error> {
    match check_length(buf.len() as u64) {
        Ok(()) => {}
        Err(e) => return Err(e),
    }
    // Data blocks start at 1: block 0 made the one-time key. The length check
    // keeps the last block number within u32, so this cannot fail.
    match chacha20::apply(key, 1, nonce, buf.as_mut_slice()) {
        Ok(()) => {}
        Err(_) => return Err(Error::TooLong),
    }
    let t = tag(key, nonce, aad, buf.as_slice());
    buf.extend_from_slice(&t);
    Ok(())
}

/// Encrypts `plaintext` and returns `ciphertext || tag`.
pub fn seal(
    key: &[u8; KEY_LEN],
    nonce: &[u8; NONCE_LEN],
    aad: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>, Error> {
    let mut buf = Vec::with_capacity(plaintext.len() + TAG_LEN);
    buf.extend_from_slice(plaintext);
    match seal_in_place(key, nonce, aad, &mut buf) {
        Ok(()) => Ok(buf),
        Err(e) => Err(e),
    }
}

/// Checks the tag of the `ciphertext || tag` in `buf`; only if it is right,
/// decrypts, removes the tag and leaves the plaintext in `buf`. On any error
/// `buf` is exactly as it was: the ciphertext is never decrypted.
pub fn open_in_place(
    key: &[u8; KEY_LEN],
    nonce: &[u8; NONCE_LEN],
    aad: &[u8],
    buf: &mut Vec<u8>,
) -> Result<(), Error> {
    let text_len = match buf.len().checked_sub(TAG_LEN) {
        Some(n) => n,
        None => return Err(Error::TooShort),
    };
    match check_length(text_len as u64) {
        Ok(()) => {}
        Err(e) => return Err(e),
    }
    let (ciphertext, given) = buf.as_slice().split_at(text_len);
    let expected = tag(key, nonce, aad, ciphertext);
    if !ct::eq(&expected, given) {
        return Err(Error::Forged);
    }
    buf.truncate(text_len);
    match chacha20::apply(key, 1, nonce, buf.as_mut_slice()) {
        Ok(()) => Ok(()),
        Err(_) => Err(Error::TooLong),
    }
}

/// Checks the tag of `sealed` (`ciphertext || tag`) and returns the plaintext.
pub fn open(
    key: &[u8; KEY_LEN],
    nonce: &[u8; NONCE_LEN],
    aad: &[u8],
    sealed: &[u8],
) -> Result<Vec<u8>, Error> {
    let mut buf = sealed.to_vec();
    match open_in_place(key, nonce, aad, &mut buf) {
        Ok(()) => Ok(buf),
        Err(e) => Err(e),
    }
}
// END aead/src/aead.rt

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rfc8439_vectors::{arr, unhex, AEADS, KEY_GENS};

    const KEY: [u8; KEY_LEN] = [0x80; KEY_LEN];
    const NONCE: [u8; NONCE_LEN] = [0x40; NONCE_LEN];

    /// 2.6.2, A.4, 2.8.2 and A.5. The cipher's own vectors are in `chacha20`.
    /// The round-trip tests below cannot see a wrong order of the lengths: they
    /// undo whatever `seal` does.
    #[test]
    fn rfc8439_key_generation_and_aead_vectors() {
        for (i, v) in KEY_GENS.iter().enumerate() {
            assert_eq!(poly1305_key(&arr(v.key), &arr(v.nonce)).to_vec(), unhex(v.out), "key vector {i}");
        }
        for (i, v) in AEADS.iter().enumerate() {
            let (key, nonce, aad) = (arr(v.key), arr(v.nonce), unhex(v.aad));
            let mut sealed = unhex(v.cipher);
            sealed.extend_from_slice(&unhex(v.tag));
            assert_eq!(seal(&key, &nonce, &aad, &unhex(v.plain)).unwrap(), sealed, "seal vector {i}");
            assert_eq!(open(&key, &nonce, &aad, &sealed).unwrap(), unhex(v.plain), "open vector {i}");
        }
    }

    /// A fixed pseudo-random byte sequence.
    fn bytes(seed: u64, n: usize) -> Vec<u8> {
        let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        (0..n)
            .map(|_| {
                x ^= x >> 12;
                x ^= x << 25;
                x ^= x >> 27;
                (x.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 56) as u8
            })
            .collect()
    }

    #[test]
    fn every_length_up_to_300_is_sealed_and_opened_again() {
        for len in 0..=300usize {
            let msg = bytes(len as u64, len);
            let aad = bytes(1000 + len as u64, len % 37);
            let sealed = seal(&KEY, &NONCE, &aad, &msg).unwrap();
            assert_eq!(sealed.len(), len + TAG_LEN, "length {len}");
            if len >= 8 {
                assert_ne!(&sealed[..len], &msg[..], "length {len} was not encrypted");
            }
            assert_eq!(open(&KEY, &NONCE, &aad, &sealed).unwrap(), msg, "length {len}");
            // In place: the same bytes, in one buffer.
            let mut buf = msg.clone();
            seal_in_place(&KEY, &NONCE, &aad, &mut buf).unwrap();
            assert_eq!(buf, sealed, "length {len} in place");
            open_in_place(&KEY, &NONCE, &aad, &mut buf).unwrap();
            assert_eq!(buf, msg, "length {len} in place, opened");
        }
    }

    #[test]
    fn a_single_changed_bit_anywhere_is_refused() {
        let aad = bytes(7, 12);
        let msg = bytes(8, 40);
        let sealed = seal(&KEY, &NONCE, &aad, &msg).unwrap();
        // Each bit of the sealed message: all of the ciphertext and all of the tag.
        for bit in 0..sealed.len() * 8 {
            let mut bad = sealed.clone();
            bad[bit / 8] ^= 1 << (bit % 8);
            assert_eq!(open(&KEY, &NONCE, &aad, &bad), Err(Error::Forged), "sealed bit {bit}");
        }
        for bit in 0..aad.len() * 8 {
            let mut bad = aad.clone();
            bad[bit / 8] ^= 1 << (bit % 8);
            assert_eq!(open(&KEY, &NONCE, &bad, &sealed), Err(Error::Forged), "aad bit {bit}");
        }
        for bit in 0..NONCE_LEN * 8 {
            let mut bad = NONCE;
            bad[bit / 8] ^= 1 << (bit % 8);
            assert_eq!(open(&KEY, &bad, &aad, &sealed), Err(Error::Forged), "nonce bit {bit}");
        }
        for bit in 0..KEY_LEN * 8 {
            let mut bad = KEY;
            bad[bit / 8] ^= 1 << (bit % 8);
            assert_eq!(open(&bad, &NONCE, &aad, &sealed), Err(Error::Forged), "key bit {bit}");
        }
        // Moving a byte between the additional data and the message is also refused.
        assert_eq!(open(&KEY, &NONCE, &aad[..11], &sealed), Err(Error::Forged));
        assert_eq!(open(&KEY, &NONCE, &[&aad[..], &[0]].concat(), &sealed), Err(Error::Forged));
        // And the unchanged message still opens.
        assert_eq!(open(&KEY, &NONCE, &aad, &sealed).unwrap(), msg);
    }

    #[test]
    fn a_refused_message_leaves_the_buffer_as_it_was() {
        let mut buf = seal(&KEY, &NONCE, b"head", &bytes(3, 100)).unwrap();
        let last = buf.len() - 1;
        buf[last] ^= 0x80;
        let before = buf.clone();
        assert_eq!(open_in_place(&KEY, &NONCE, b"head", &mut buf), Err(Error::Forged));
        assert_eq!(buf, before, "a refused message was decrypted or cut");
        // A message that is too short is not touched either.
        let mut short = vec![1u8, 2, 3];
        assert_eq!(open_in_place(&KEY, &NONCE, b"", &mut short), Err(Error::TooShort));
        assert_eq!(short, [1, 2, 3]);
    }

    #[test]
    fn a_sealed_message_needs_room_for_its_tag() {
        for len in 0..TAG_LEN {
            assert_eq!(open(&KEY, &NONCE, b"", &vec![0; len]), Err(Error::TooShort), "length {len}");
        }
        // Exactly a tag is the sealed empty message, and only the right tag opens.
        let empty = seal(&KEY, &NONCE, b"x", b"").unwrap();
        assert_eq!(empty.len(), TAG_LEN);
        assert_eq!(open(&KEY, &NONCE, b"x", &empty).unwrap(), Vec::<u8>::new());
        assert_eq!(open(&KEY, &NONCE, b"x", &[0; TAG_LEN]), Err(Error::Forged));
    }

    #[test]
    fn the_message_limit_is_what_the_rfc_says_and_what_the_counter_can_cover() {
        assert_eq!(MAX_PLAINTEXT, (1 << 38) - 64);
        assert_eq!(check_length(MAX_PLAINTEXT), Ok(()));
        assert_eq!(check_length(MAX_PLAINTEXT + 1), Err(Error::TooLong));
        assert_eq!(check_length(u64::MAX), Err(Error::TooLong));
        // Data blocks are 1 to 2^32 - 1, and the longest message needs exactly those.
        assert_eq!(MAX_PLAINTEXT.div_ceil(64), u64::from(u32::MAX));
        assert_eq!(check_length(0), Ok(()));
        // The cipher's own counter check agrees at both edges, so that
        // `seal_in_place` and `open_in_place` can never meet `CounterOverflow`.
        assert!(chacha20::fits(1, MAX_PLAINTEXT));
        assert!(!chacha20::fits(1, MAX_PLAINTEXT + 1));
    }

    /// Nothing to pad, nothing to encrypt: the tag is Poly1305 over the 16
    /// bytes of two zero lengths and nothing else (RFC 8439 section 2.8).
    #[test]
    fn an_empty_message_with_empty_additional_data() {
        let sealed = seal(&KEY, &NONCE, b"", b"").unwrap();
        assert_eq!(sealed, poly1305::mac(&poly1305_key(&KEY, &NONCE), &[0u8; 16]));
        assert_eq!(open(&KEY, &NONCE, b"", &sealed).unwrap(), Vec::<u8>::new());
        // Additional data alone gives another tag.
        assert_ne!(seal(&KEY, &NONCE, b"a", b"").unwrap(), sealed);
        // The empty message and a message of one zero byte are told apart.
        assert_eq!(seal(&KEY, &NONCE, b"", &[0]).unwrap().len(), 1 + TAG_LEN);
    }

    #[test]
    fn the_record_shape_of_tls_works() {
        // One record: a 12-byte nonce from a counter and 5 bytes of additional data.
        let aad = [0x17, 0x03, 0x03, 0x40, 0x11];
        let mut buf = bytes(99, 16 * 1024);
        let plain = buf.clone();
        let mut nonce = [0u8; NONCE_LEN];
        nonce[4..].copy_from_slice(&7u64.to_be_bytes());
        seal_in_place(&KEY, &nonce, &aad, &mut buf).unwrap();
        assert_eq!(buf.len(), 16 * 1024 + TAG_LEN);
        open_in_place(&KEY, &nonce, &aad, &mut buf).unwrap();
        assert_eq!(buf, plain);
    }

    /// Cases made by another implementation. Needs a file of lines
    /// `key nonce aad message sealed valid|invalid` in hex, `-` for nothing, named
    /// by `RATTLE_CRYPTO_CASES`: see `stack/crypto/outside.py`. Run with
    /// `--ignored` (`stack/crypto/README.md`).
    #[test]
    #[ignore = "needs RATTLE_CRYPTO_CASES, see outside.py"]
    fn cases_from_another_implementation() {
        let path = std::env::var("RATTLE_CRYPTO_CASES").expect("RATTLE_CRYPTO_CASES is not set");
        let text = std::fs::read_to_string(path).unwrap();
        let hex = |s: &str| if s == "-" { Vec::new() } else { unhex(s) };
        let (mut valid, mut invalid) = (0, 0);
        for (n, line) in text.lines().enumerate() {
            let f: Vec<&str> = line.split(' ').collect();
            assert_eq!(f.len(), 6, "line {}", n + 1);
            let (key, nonce) = (arr(f[0]), arr(f[1]));
            let (aad, msg, sealed) = (hex(f[2]), hex(f[3]), hex(f[4]));
            match f[5] {
                "valid" => {
                    assert_eq!(seal(&key, &nonce, &aad, &msg).unwrap(), sealed, "line {}", n + 1);
                    assert_eq!(open(&key, &nonce, &aad, &sealed).unwrap(), msg, "line {}", n + 1);
                    valid += 1;
                }
                "invalid" => {
                    assert!(open(&key, &nonce, &aad, &sealed).is_err(), "line {}", n + 1);
                    invalid += 1;
                }
                other => panic!("line {}: {other}", n + 1),
            }
        }
        println!("outside cases: {valid} valid, {invalid} invalid");
    }
}

/// The test that ties the rustc text above to the proved one. It is not in `mod tests`, which
/// `stack/controls.py` reads for the failures that a planted bug causes.
#[cfg(test)]
mod proved {
    // Rattle's `include_str!` reads no file outside `src/`, so only rustc runs this (stack/rattle.sh).
    #[cfg(panic = "unwind")]
    #[test]
    fn text_is_that_of_aead_rt() {
        crate::proved::same_text(include_str!("aead.rs"), include_str!("../aead/src/aead.rt"), "aead/src/aead.rt");
    }
}
