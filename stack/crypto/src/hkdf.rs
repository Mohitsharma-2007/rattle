//! HKDF with HMAC-SHA-256 (RFC 5869), and `HKDF-Expand-Label` of TLS 1.3
//! (RFC 9846, section 7.1, which replaces RFC 8446).
//!
//! HKDF turns a secret into more keys in two steps:
//!
//! - `extract(salt, ikm)` mixes the input keying material `ikm` with a `salt`
//!   into one pseudorandom key (`prk`) of 32 bytes. An empty salt is the same
//!   as a salt of 32 zero bytes (RFC 5869, section 2.2).
//! - `expand(prk, info, out)` stretches `prk` into `out.len()` bytes, bound to
//!   the context string `info`. The output is `T(1) || T(2) || ...` with
//!   `T(i) = HMAC(prk, T(i-1) || info || i)`, where `i` is one byte, so at most
//!   255 blocks of 32 bytes (8160 bytes) can be made. A longer request is an
//!   error, never a panic and never a repeated counter.
//!
//! `expand_label(secret, label, context, out)` is what TLS 1.3 uses: `expand`
//! with `info` set to the `HkdfLabel` structure
//!
//! ```text
//! struct { uint16 length; opaque label<7..255> = "tls13 " + Label; opaque context<0..255>; }
//! ```
//!
//! The label field holds the six bytes `tls13 ` and then the label, and it has
//! to be 7 to 255 bytes long, so the label itself has to be 1 to 249 bytes. The
//! context is 0 to 255 bytes. Others are refused with an `Error`, and `out` is
//! not touched when an error is returned. The length field is two bytes and
//! `out.len()` is at most 8160, so it always fits.
//!
//! `prk` and `secret` must be at least 32 bytes (RFC 5869, section 2.3: "a
//! pseudorandom key of at least HashLen octets"). A shorter one is refused.
//!
//! Status: plain Rust, tested on RFC 5869 (appendix A, the SHA-256 cases) and
//! on the key schedule of RFC 8448, and against Python's `hmac` and Wycheproof
//! (see the README). It is proved: the text between the marks
//! `BEGIN hkdf/src/hkdf.rt` and `END hkdf/src/hkdf.rt` is that of
//! `hkdf/src/hkdf.rt` without its contracts, which Rattle proves equal to
//! RFC 5869 and to `HKDF-Expand-Label` over the proved HMAC-SHA-256
//! (`hkdf/specs/Lib.antt`), errors included; the README says what the proof
//! covers. `Display` is tested and not proved. It has had no outside review,
//! and nothing checks by machine that its running time is independent of the
//! secrets. It does not wipe secrets from memory.

use crate::hmac::{HmacSha256, TAG_LEN};
use std::fmt;

// BEGIN hkdf/src/hkdf.rt, without its clauses. The test `proved::text_is_that_of_hkdf_rt` checks it.
/// The length of the hash, and so of `extract`'s output and of a block of `expand`.
pub const HASH_LEN: usize = TAG_LEN;

/// The most bytes `expand` can make: 255 blocks (RFC 5869, section 2.3).
pub const MAX_OUTPUT: usize = 255 * HASH_LEN;

/// The longest label of `expand_label`, without the six bytes `tls13 `.
pub const MAX_LABEL: usize = 255 - LABEL_PREFIX.len();

/// The longest context of `expand_label`.
pub const MAX_CONTEXT: usize = 255;

const LABEL_PREFIX: &[u8] = b"tls13 ";

/// Why HKDF refused to make anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// More than `MAX_OUTPUT` bytes were asked for.
    OutputTooLong,
    /// The key is shorter than `HASH_LEN` bytes.
    KeyTooShort,
    /// The label is empty or longer than `MAX_LABEL`.
    LabelLength,
    /// The context is longer than `MAX_CONTEXT`.
    ContextTooLong,
}

/// HKDF-Extract (RFC 5869, section 2.2): `HMAC(salt, ikm)`.
///
/// An empty `salt` is the same as 32 zero bytes, because HMAC pads a short key
/// with zeros.
pub fn extract(salt: &[u8], ikm: &[u8]) -> [u8; HASH_LEN] {
    let mut mac = HmacSha256::new(salt);
    mac.update(ikm);
    mac.finish()
}

/// HKDF-Expand (RFC 5869, section 2.3): fills `out` from `prk` and `info`.
///
/// `out` may be empty. `Err` leaves `out` as it was.
pub fn expand(prk: &[u8], info: &[u8], out: &mut [u8]) -> Result<(), Error> {
    if prk.len() < HASH_LEN {
        return Err(Error::KeyTooShort);
    }
    if out.len() > MAX_OUTPUT {
        return Err(Error::OutputTooLong);
    }
    // The key schedule of the HMAC is made once and copied for each block.
    let base = HmacSha256::new(prk);
    let mut previous = [0u8; HASH_LEN];
    let mut previous_len = 0;
    for (i, chunk) in out.chunks_mut(HASH_LEN).enumerate() {
        let mut mac = base.clone();
        mac.update(&previous[..previous_len]);
        mac.update(info);
        // At most 255 blocks (checked above), so the counter fits in a byte.
        mac.update(&[(i + 1) as u8]);
        previous = mac.finish();
        previous_len = HASH_LEN;
        chunk.copy_from_slice(&previous[..chunk.len()]);
    }
    Ok(())
}

/// The `HkdfLabel` structure of RFC 9846, section 7.1.
fn hkdf_label(label: &[u8], context: &[u8], length: usize) -> Result<Vec<u8>, Error> {
    if label.is_empty() || label.len() > MAX_LABEL {
        return Err(Error::LabelLength);
    }
    if context.len() > MAX_CONTEXT {
        return Err(Error::ContextTooLong);
    }
    if length > MAX_OUTPUT {
        return Err(Error::OutputTooLong);
    }
    let mut info = Vec::with_capacity(2 + 1 + LABEL_PREFIX.len() + label.len() + 1 + context.len());
    info.extend_from_slice(&(length as u16).to_be_bytes());
    info.push((LABEL_PREFIX.len() + label.len()) as u8);
    info.extend_from_slice(LABEL_PREFIX);
    info.extend_from_slice(label);
    info.push(context.len() as u8);
    info.extend_from_slice(context);
    Ok(info)
}

/// HKDF-Expand-Label of TLS 1.3 (RFC 9846, section 7.1): fills `out` from
/// `secret`, `label` (without the `tls13 ` prefix, 1 to 249 bytes) and
/// `context` (0 to 255 bytes, in TLS a transcript hash or empty).
///
/// The checks run in this order, and the first that fails gives the error:
/// the label (`LabelLength`), the context (`ContextTooLong`), the length of
/// `out` (`OutputTooLong`), and last the key (`KeyTooShort`).
///
/// `Derive-Secret(Secret, Label, Messages)` of the RFC is this function with
/// the transcript hash of `Messages` as `context` and a 32-byte `out`.
pub fn expand_label(secret: &[u8], label: &[u8], context: &[u8], out: &mut [u8]) -> Result<(), Error> {
    let info = hkdf_label(label, context, out.len())?;
    expand(secret, &info, out)
}
// END hkdf/src/hkdf.rt

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Error::OutputTooLong => "HKDF output longer than 255 blocks",
            Error::KeyTooShort => "HKDF key shorter than the hash",
            Error::LabelLength => "HKDF label is empty or longer than 249 bytes",
            Error::ContextTooLong => "HKDF context longer than 255 bytes",
        })
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hmac::hmac_sha256;
    use crate::sha2::sha256;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{:02x}", x)).collect()
    }

    fn unhex(s: &str) -> Vec<u8> {
        let s: String = s.split_whitespace().collect();
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    fn expanded(prk: &[u8], info: &[u8], len: usize) -> Vec<u8> {
        let mut out = vec![0; len];
        expand(prk, info, &mut out).unwrap();
        out
    }

    fn label_out(secret: &[u8], label: &[u8], context: &[u8], len: usize) -> Vec<u8> {
        let mut out = vec![0; len];
        expand_label(secret, label, context, &mut out).unwrap();
        out
    }

    #[test]
    fn hkdf_known_answers() {
        // RFC 5869, appendix A.
        {
            // RFC 5869, appendix A, test cases 1 to 3 (the ones with SHA-256).
            let cases = [
                ("0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b",
                 "000102030405060708090a0b0c",
                 "f0f1f2f3f4f5f6f7f8f9",
                 42,
                 "077709362c2e32df0ddc3f0dc47bba6390b6c73bb50f9c3122ec844ad7c2b3e5",
                 "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865"),
                ("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f\
                  202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f\
                  404142434445464748494a4b4c4d4e4f",
                 "606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f\
                  808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f\
                  a0a1a2a3a4a5a6a7a8a9aaabacadaeaf",
                 "b0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecf\
                  d0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8e9eaebecedeeef\
                  f0f1f2f3f4f5f6f7f8f9fafbfcfdfeff",
                 82,
                 "06a6b88c5853361a06104c9ceb35b45cef760014904671014a193f40c15fc244",
                 "b11e398dc80327a1c8e7f78c596a49344f012eda2d4efad8a050cc4c19afa97c\
                  59045a99cac7827271cb41c65e590e09da3275600c2f09b8367793a9aca3db71\
                  cc30c58179ec3e87c14c01d5c1f3434f1d87"),
                ("0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b",
                 "",
                 "",
                 42,
                 "19ef24a32c717b167f33a91d6f648bdf96596776afdb6377ac434c1c293ccb04",
                 "8da4e775a563c18f715f802a063c5a31b8a11f5c5ee1879ec3454e5f3c738d2d9d201395faa4b61a96c8"),
            ];
            for (n, (ikm, salt, info, len, prk, okm)) in cases.iter().enumerate() {
                let got = extract(&unhex(salt), &unhex(ikm));
                assert_eq!(hex(&got), *prk, "PRK of test case {}", n + 1);
                assert_eq!(hex(&expanded(&got, &unhex(info), *len)), *okm, "OKM of test case {}", n + 1);
            }
        }
        // An empty salt.
        {
            // RFC 5869, section 2.2. RFC 8448 builds its early secret this way.
            let ikm = [0x0c; 22];
            assert_eq!(extract(b"", &ikm), extract(&[0; HASH_LEN], &ikm));
            assert_eq!(
                hex(&extract(b"", &[0; HASH_LEN])),
                "33ad0a1c607ec03b09e6cd9893680ce210adf300aa1f2660e1b22e10f170f92a"
            );
        }
        // The blocks of the RFC, written out.
        {
            // Every length at a block border, against the formula written out with the one-shot HMAC.
            let prk = hmac_sha256(b"salt", b"input");
            let info = b"some info";
            let mut want = Vec::new();
            let mut t: Vec<u8> = Vec::new();
            for i in 1..=4u8 {
                let mut msg = t.clone();
                msg.extend_from_slice(info);
                msg.push(i);
                t = hmac_sha256(&prk, &msg).to_vec();
                want.extend_from_slice(&t);
            }
            for len in [0, 1, 31, 32, 33, 63, 64, 65, 96, 97, 128] {
                assert_eq!(expanded(&prk, info, len), want[..len], "length {len}");
            }
        }
        // The longest output.
        {
            let prk: Vec<u8> = (0..32).collect();
            // The longest output is allowed. Python: sha256 of the 8160 bytes.
            let longest = expanded(&prk, b"info", MAX_OUTPUT);
            assert_eq!(
                hex(&sha256(&longest)),
                "5598bbe8e818449210951f59de810d74e542087c1798ed4d6fec003f14cb7398"
            );
            // Its last block has the counter 255 and follows block 254.
            let mut msg = longest[MAX_OUTPUT - 64..MAX_OUTPUT - 32].to_vec();
            msg.extend_from_slice(b"info");
            msg.push(255);
            assert_eq!(longest[MAX_OUTPUT - 32..], hmac_sha256(&prk, &msg));
        }
        // The layout of HkdfLabel.
        {
            // The `info` lines of RFC 8448, section 3: derived, key and finished.
            let empty_hash = sha256(b"");
            let want = [&[0x00, 0x20, 0x0d][..], b"tls13 derived", &[32], &empty_hash].concat();
            assert_eq!(hkdf_label(b"derived", &empty_hash, 32).unwrap(), want);
            let key = [&[0x00, 0x10, 0x09][..], b"tls13 key", &[0]].concat();
            assert_eq!(hkdf_label(b"key", b"", 16).unwrap(), key);
            let iv = [&[0x00, 0x0c, 0x08][..], b"tls13 iv", &[0]].concat();
            assert_eq!(hkdf_label(b"iv", b"", 12).unwrap(), iv);
            let finished = [&[0x00, 0x20, 0x0e][..], b"tls13 finished", &[0]].concat();
            assert_eq!(hkdf_label(b"finished", b"", 32).unwrap(), finished);
            // The length is two bytes, the high one first.
            assert_eq!(hkdf_label(b"x", b"", 300).unwrap()[..2], [0x01, 0x2c]);
            assert_eq!(hkdf_label(b"x", b"", MAX_OUTPUT).unwrap()[..2], [0x1f, 0xe0]);
        }
        // RFC 8448 key schedule.
        {
            // RFC 8448, section 3 (the simple 1-RTT handshake), values of the server.
            let empty_hash = sha256(b"");
            let early = extract(b"", &[0; 32]);
            assert_eq!(hex(&early), "33ad0a1c607ec03b09e6cd9893680ce210adf300aa1f2660e1b22e10f170f92a");
            let derived = label_out(&early, b"derived", &empty_hash, 32);
            assert_eq!(hex(&derived), "6f2615a108c702c5678f54fc9dbab69716c076189c48250cebeac3576c3611ba");
            let ecdhe = unhex("8bd4054fb55b9d63fdfbacf9f04b9f0d35e6d63f537563efd46272900f89492d");
            let handshake = extract(&derived, &ecdhe);
            assert_eq!(hex(&handshake), "1dc826e93606aa6fdc0aadc12f741b01046aa6b99f691ed221a9f0ca043fbeac");
            let transcript = unhex("860c06edc07858ee8e78f0e7428c58edd6b43f2ca3e6e95f02ed063cf0e1cad8");
            let c_hs = label_out(&handshake, b"c hs traffic", &transcript, 32);
            assert_eq!(hex(&c_hs), "b3eddb126e067f35a780b3abf45e2d8f3b1a950738f52e9600746a0e27a55a21");
            let s_hs = label_out(&handshake, b"s hs traffic", &transcript, 32);
            assert_eq!(hex(&s_hs), "b67b7d690cc16c4e75e54213cb2d37b4e9c912bcded9105d42befd59d391ad38");
            // The traffic keys and the Finished key: other lengths, and an empty context.
            assert_eq!(hex(&label_out(&s_hs, b"key", b"", 16)), "3fce516009c21727d0f2e4e86ee403bc");
            assert_eq!(hex(&label_out(&s_hs, b"iv", b"", 12)), "5d313eb2671276ee13000b30");
            assert_eq!(
                hex(&label_out(&s_hs, b"finished", b"", 32)),
                "008d3b66f816ea559f96b537e885c31fc068bf492c652f01f288a1d8cdc19fc8"
            );
            // The master secret.
            let derived2 = label_out(&handshake, b"derived", &empty_hash, 32);
            assert_eq!(hex(&derived2), "43de77e0c77713859a944db9db2590b53190a65b3ee2e4f12dd7a0bb7ce254b4");
            assert_eq!(
                hex(&extract(&derived2, &[0; 32])),
                "18df06843d13a08bf2a449844c5f8a478001bc4d4c627984d5a41da8d0402919"
            );
        }
    }

    #[test]
    fn hkdf_refuses_what_it_cannot_make() {
        // More than 255 blocks.
        {
            let prk: Vec<u8> = (0..32).collect();
            // One byte more, up to a whole block more, and far more, are errors; nothing is written.
            for len in [MAX_OUTPUT + 1, MAX_OUTPUT + 32, MAX_OUTPUT + 33, 256 * 32, 70_000] {
                let mut out = vec![0xee; len];
                assert_eq!(expand(&prk, b"info", &mut out), Err(Error::OutputTooLong), "length {len}");
                assert!(out.iter().all(|&b| b == 0xee), "length {len} was written");
            }
        }
        // Short keys.
        {
            let mut out = [0u8; 8];
            for len in [0, 1, 20, 31] {
                assert_eq!(expand(&vec![7; len], b"", &mut out), Err(Error::KeyTooShort), "key of {len}");
            }
            assert_eq!(out, [0; 8]);
            assert_eq!(expand(&[7; 32], b"", &mut out), Ok(()));
            assert_eq!(expand(&[7; 33], b"", &mut out), Ok(()));
            assert_eq!(expand_label(&[7; 31], b"key", b"", &mut out), Err(Error::KeyTooShort));
        }
        // Label and context.
        {
            // The label field is 7 to 255 bytes with "tls13 " in front: 1 to 249 bytes of label.
            let mut out = [0u8; 4];
            assert_eq!(expand_label(&[1; 32], b"", b"", &mut out), Err(Error::LabelLength));
            assert_eq!(expand_label(&[1; 32], &[b'a'; 250], b"", &mut out), Err(Error::LabelLength));
            assert_eq!(expand_label(&[1; 32], &[b'a'; 1000], b"", &mut out), Err(Error::LabelLength));
            assert_eq!(expand_label(&[1; 32], &[b'a'; 249], b"", &mut out), Ok(()));
            assert_eq!(expand_label(&[1; 32], b"a", b"", &mut out), Ok(()));
            // The widest label gives the widest field: the length byte of the label is 255.
            let info = hkdf_label(&[b'a'; 249], &[0; 255], 4).unwrap();
            assert_eq!(info.len(), 2 + 1 + 255 + 1 + 255);
            assert_eq!(info[2], 255);
            assert_eq!(info[2 + 1 + 255], 255);
            // The context is 0 to 255 bytes.
            assert_eq!(expand_label(&[1; 32], b"key", &[0; 255], &mut out), Ok(()));
            assert_eq!(expand_label(&[1; 32], b"key", &[0; 256], &mut out), Err(Error::ContextTooLong));
            // Nothing is written on an error.
            let mut out = [0xee; 4];
            assert!(expand_label(&[1; 32], b"", b"", &mut out).is_err());
            assert!(expand_label(&[1; 32], b"key", &[0; 256], &mut out).is_err());
            assert_eq!(out, [0xee; 4]);
            // The output limit applies here too, and a context or label is not mixed up with it.
            let mut long = vec![0; MAX_OUTPUT + 1];
            assert_eq!(expand_label(&[1; 32], b"key", b"", &mut long), Err(Error::OutputTooLong));
        }
    }
}

/// The test that ties the rustc text of HKDF to the proved one. It is not in `mod tests`, which
/// `stack/controls.py` reads for the failures that a planted bug causes.
#[cfg(test)]
mod proved {
    /// `hkdf/src/hkdf.rt` without what rustc can't read or reads elsewhere: its header (inner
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
    fn text_is_that_of_hkdf_rt() {
        let here = include_str!("hkdf.rs");
        let begin = here.lines().position(|l| l.starts_with("// BEGIN hkdf/src/hkdf.rt")).expect("the mark BEGIN");
        let end = here.lines().position(|l| l == "// END hkdf/src/hkdf.rt").expect("the mark END");
        let between: Vec<String> = here.lines().skip(begin + 1).take(end - begin - 1).map(String::from).collect();
        let proved = without_clauses(include_str!("../hkdf/src/hkdf.rt"));
        for (i, (a, b)) in between.iter().zip(&proved).enumerate() {
            assert_eq!(a, b, "line {} after the mark BEGIN differs from hkdf/src/hkdf.rt", i + 1);
        }
        assert_eq!(between.len(), proved.len(), "hkdf.rs and hkdf/src/hkdf.rt have different lengths");
    }
}
