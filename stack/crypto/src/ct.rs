//! Constant-time compare. The one function a crypto library gets wrong
//! most often: `a[i] == b[i]` over a secret is a timing leak, because the
//! first differing byte ends the loop early.

// BEGIN aead/src/ct.rt, without its clauses. The test `proved::text_is_that_of_ct_rt` checks it.
/// Constant-time equality. Returns true iff `a` and `b` are equal, without
/// branching on the contents of either.
///
/// The accumulator is a `u8` that ORs the per-byte difference; a single
/// differing byte makes it non-zero, and the final comparison is against
/// zero — one branch, on data the attacker does not control.
pub fn eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        // Length is public (it is not the secret), so early-exit here is fine.
        return false;
    }
    let mut diff = 0u8;
    for i in 0..a.len() {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}
// END aead/src/ct.rt

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_slices() {
        assert!(eq(b"secret", b"secret"));
        assert!(eq(b"", b""));
    }

    #[test]
    fn differing_slices() {
        assert!(!eq(b"secret", b"secreT"));
        assert!(!eq(b"secret", b"secrets")); // length differs
        assert!(!eq(b"", b"x"));
    }

    #[test]
    fn first_byte_differs() {
        // The classic timing-leak case: only the first byte differs, so an
        // early-exit compare returns in one step. The OR-accumulator still
        // scans every byte.
        assert!(!eq(b"\x01aaaa", b"\x02aaaa"));
    }
}

/// The test that ties the rustc text above to the proved one. It is not in `mod tests`, which
/// `stack/controls.py` reads for the failures that a planted bug causes.
#[cfg(test)]
mod proved {
    // Rattle's `include_str!` reads no file outside `src/`, so only rustc runs this (stack/rattle.sh).
    #[cfg(panic = "unwind")]
    #[test]
    fn text_is_that_of_ct_rt() {
        crate::proved::same_text(include_str!("ct.rs"), include_str!("../aead/src/ct.rt"), "aead/src/ct.rt");
    }
}
