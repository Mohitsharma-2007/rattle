//! PBKDF2 with HMAC-SHA-256 (RFC 8018, section 5.2).
//!
//! `pbkdf2_sha256(password, salt, iterations, out)` fills `out` with
//! `T(1) || T(2) || ...`, cut to `out.len()` bytes, where
//!
//! ```text
//! T(i) = U(1) xor U(2) xor ... xor U(c)
//! U(1) = HMAC(password, salt || INT(i))      INT(i): i as 4 bytes, big-endian
//! U(j) = HMAC(password, U(j-1))
//! ```
//!
//! and `c` is `iterations`. The HMAC is keyed once and copied for each
//! step, so a step costs three compression calls, not four. `iterations`
//! of 0 and an empty `out` are refused with an `Error`, and `out` is not
//! touched then. Section 5.2, step 1, also refuses an `out` longer than
//! `(2^32 - 1) * 32` bytes (128 GiB); this code does not check that length,
//! and the block counter would not fit in its four bytes.
//!
//! It is what SCRAM-SHA-256 calls `Hi` (RFC 5802, section 2.2: one block)
//! and what the `auth` crate stores passwords with.
//!
//! Status: plain Rust, tested on the vectors of RFC 7914 and against Python's
//! `hashlib`. It is proved: the text between the marks
//! `BEGIN pbkdf2/src/pbkdf2.rt` and `END pbkdf2/src/pbkdf2.rt` is that of
//! `pbkdf2/src/pbkdf2.rt` without its contract, which Rattle proves equal to
//! RFC 8018 over the proved HMAC-SHA-256 (`pbkdf2/specs/Lib.antt`) for an
//! `out` of at most `(2^32 - 1) * 32` bytes, errors included; the README says
//! what the proof covers. It has had no outside review, and nothing checks by
//! machine that its running time is independent of the password.

use crate::hmac::{HmacSha256, TAG_LEN};

// BEGIN pbkdf2/src/pbkdf2.rt, without its clauses. The test `proved::text_is_that_of_pbkdf2_rt` checks it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// `iterations` was 0.
    NoIterations,
    /// `out` was empty.
    NoOutput,
}

/// Fills `out` with PBKDF2-HMAC-SHA-256 of `password` and `salt`.
pub fn pbkdf2_sha256(password: &[u8], salt: &[u8], iterations: u32, out: &mut [u8]) -> Result<(), Error> {
    if iterations == 0 {
        return Err(Error::NoIterations);
    }
    if out.is_empty() {
        return Err(Error::NoOutput);
    }
    let keyed = HmacSha256::new(password);
    for (index, chunk) in out.chunks_mut(TAG_LEN).enumerate() {
        // At most (2^32 - 1) blocks: a slice of more than 2^37 bytes does not exist here.
        let block = (index as u32) + 1;
        let mut mac = keyed.clone();
        mac.update(salt);
        mac.update(&block.to_be_bytes());
        let mut u = mac.finish();
        let mut t = u;
        for _ in 1..iterations {
            let mut mac = keyed.clone();
            mac.update(&u);
            u = mac.finish();
            for (t, u) in t.iter_mut().zip(u.iter()) {
                *t ^= u;
            }
        }
        chunk.copy_from_slice(&t[..chunk.len()]);
    }
    Ok(())
}
// END pbkdf2/src/pbkdf2.rt

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hmac::hmac_sha256;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{:02x}", x)).collect()
    }

    fn derive(password: &[u8], salt: &[u8], iterations: u32, len: usize) -> String {
        let mut out = vec![0u8; len];
        pbkdf2_sha256(password, salt, iterations, &mut out).unwrap();
        hex(&out)
    }

    /// RFC 7914 section 11 gives two 64-byte PBKDF2-HMAC-SHA-256 outputs,
    /// so two blocks each; the 40-byte one is from Python's `hashlib`
    /// (`pbkdf2_hmac`), with a last block cut to 8 bytes.
    #[test]
    fn matches_the_published_vectors() {
        assert_eq!(
            derive(b"passwd", b"salt", 1, 64),
            "55ac046e56e3089fec1691c22544b605f94185216dde0465e68b9d57c20dacbc\
             49ca9cccf179b645991664b39d77ef317c71b845b1e30bd509112041d3a19783"
        );
        assert_eq!(
            derive(b"Password", b"NaCl", 80000, 64),
            "4ddcd8f60b98be21830cee5ef22701f9641a4418d04c0414aeff08876b34ab56\
             a1d425a1225833549adb841b51c9b3176a272bdebba1d078478f62b397f33c8d"
        );
        assert_eq!(
            derive(b"password", b"salt", 4096, 40),
            "c5e478d59288c841aa530db6845c4c8d962893a001ce4e11a4963873aa98134af7ad98c1b458ce3f"
        );
    }

    /// Each block is the definition written out with `hmac_sha256`, for
    /// every length from 1 to 100 bytes: the cut and the block counter.
    #[test]
    fn every_length_is_a_prefix_of_the_blocks_of_the_definition() {
        let (password, salt, c) = (b"pw".as_slice(), b"NaCl".as_slice(), 3);
        let mut blocks = Vec::new();
        for i in 1u32..=4 {
            let mut first = salt.to_vec();
            first.extend_from_slice(&i.to_be_bytes());
            let mut u = hmac_sha256(password, &first);
            let mut t = u;
            for _ in 1..c {
                u = hmac_sha256(password, &u);
                for k in 0..32 {
                    t[k] ^= u[k];
                }
            }
            blocks.extend_from_slice(&t);
        }
        for len in 1..=100 {
            assert_eq!(derive(password, salt, c, len), hex(&blocks[..len]), "{len}");
        }
    }

    #[test]
    fn no_iterations_or_no_output_is_an_error_and_out_is_untouched() {
        let mut out = [7u8; 32];
        assert_eq!(pbkdf2_sha256(b"p", b"s", 0, &mut out), Err(Error::NoIterations));
        assert_eq!(out, [7u8; 32]);
        assert_eq!(pbkdf2_sha256(b"p", b"s", 1, &mut []), Err(Error::NoOutput));
    }
}

/// The test that ties the rustc text of PBKDF2 to the proved one. It is not in `mod tests`, which
/// `stack/controls.py` reads for the failures that a planted bug causes.
#[cfg(test)]
mod proved {
    /// `pbkdf2/src/pbkdf2.rt` without what rustc can't read or reads elsewhere: its header (inner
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
    fn text_is_that_of_pbkdf2_rt() {
        let here = include_str!("pbkdf2.rs");
        let begin =
            here.lines().position(|l| l.starts_with("// BEGIN pbkdf2/src/pbkdf2.rt")).expect("the mark BEGIN");
        let end = here.lines().position(|l| l == "// END pbkdf2/src/pbkdf2.rt").expect("the mark END");
        let between: Vec<String> = here.lines().skip(begin + 1).take(end - begin - 1).map(String::from).collect();
        let proved = without_clauses(include_str!("../pbkdf2/src/pbkdf2.rt"));
        for (i, (a, b)) in between.iter().zip(&proved).enumerate() {
            assert_eq!(a, b, "line {} after the mark BEGIN differs from pbkdf2/src/pbkdf2.rt", i + 1);
        }
        assert_eq!(between.len(), proved.len(), "pbkdf2.rs and pbkdf2/src/pbkdf2.rt have different lengths");
    }
}
