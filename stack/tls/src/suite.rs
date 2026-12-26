//! The cipher suites of this crate (RFC 9846 appendix B.4), the order they are preferred in, and how much one key of
//! each may protect.
//!
//! | Suite | Number | Records under one key |
//! |---|---|---|
//! | `TLS_CHACHA20_POLY1305_SHA256` | 0x1303 | no limit before the sequence number ends (section 5.5) |
//! | `TLS_AES_128_GCM_SHA256` | 0x1301 | 2^24 here; section 5.5 allows 2^24.5 records of full size |
//!
//! **ChaCha20-Poly1305 comes first**, in the client's list and in the server's choice, whatever the client prefers:
//! it is made of additions, rotations and XORs, which take the same time everywhere. AES-128-GCM is for a peer that
//! has nothing else in common with us. `crypto` computes it with no table and no branch on a secret (AES on bit planes,
//! GHASH with masked 64-bit multiplications), so its time depends on no secret where a 64-bit multiplication takes
//! the same time for every operand. That holds for today's x86-64 and arm64 processors. A 32-bit processor or a
//! WebAssembly engine may break it. No machine has checked the compiled code of either cipher.
//!
//! **Over QUIC only ChaCha20-Poly1305** is offered and chosen: `quic` hands out secrets and does not say which suite
//! they are for, so its caller takes the one.
//!
//! `TLS_AES_256_GCM_SHA384` is not here. Its hash is SHA-384, and the key schedule, the transcript, the `Finished`
//! messages and the secrets that `quic` hands out are all 32 bytes of SHA-256.
//!
//! Status: plain Rust, tested. Not proved.

/// A cipher suite of TLS 1.3 that this crate can use. The hash of each is SHA-256.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Suite {
    ChaCha20Poly1305,
    Aes128Gcm,
}

/// The hash of a cipher suite: that of its key schedule. A session is resumed only with a suite of the hash that it began
/// with (section 4.3.11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HashAlgorithm {
    Sha256,
}

/// The suites over TCP, the preferred one first.
const OVER_RECORDS: [Suite; 2] = [Suite::ChaCha20Poly1305, Suite::Aes128Gcm];
/// The suites over QUIC.
const OVER_QUIC: [Suite; 1] = [Suite::ChaCha20Poly1305];

impl Suite {
    /// The suites that a connection offers or takes, the preferred one first.
    pub fn preferred(is_quic: bool) -> &'static [Suite] {
        if is_quic { &OVER_QUIC } else { &OVER_RECORDS }
    }

    /// The number of the suite on the wire.
    pub fn id(self) -> u16 {
        match self {
            Suite::ChaCha20Poly1305 => 0x1303,
            Suite::Aes128Gcm => 0x1301,
        }
    }

    /// The suite with this number, if it is one of ours.
    pub fn from_id(id: u16) -> Option<Suite> {
        OVER_RECORDS.into_iter().find(|suite| suite.id() == id)
    }

    /// The hash of the suite. No arm for "the rest": a suite that is added has to be placed.
    pub fn hash(self) -> HashAlgorithm {
        match self {
            Suite::ChaCha20Poly1305 | Suite::Aes128Gcm => HashAlgorithm::Sha256,
        }
    }

    /// How many records one key may protect. Our own `KeyUpdate` comes before a write that would pass it.
    pub fn record_limit(self) -> u64 {
        match self {
            // "the record sequence number would wrap before the safety limit is reached" (section 5.5).
            Suite::ChaCha20Poly1305 => u64::MAX,
            // Section 5.5: 2^24.5 records of full size. The half power is left as room for the `KeyUpdate` itself
            // and for alerts, which are not counted.
            Suite::Aes128Gcm => 1 << 24,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chacha20_is_preferred_and_quic_has_nothing_else() {
        assert_eq!(Suite::preferred(false), [Suite::ChaCha20Poly1305, Suite::Aes128Gcm]);
        assert_eq!(Suite::preferred(true), [Suite::ChaCha20Poly1305]);
    }

    #[test]
    fn the_numbers_are_those_of_the_rfc_and_no_other_is_a_suite() {
        let known: Vec<(u16, Suite)> =
            (0..=u16::MAX).filter_map(|id| Suite::from_id(id).map(|suite| (id, suite))).collect();
        assert_eq!(known, [(0x1301, Suite::Aes128Gcm), (0x1303, Suite::ChaCha20Poly1305)]);
        assert!(known.iter().all(|(id, suite)| suite.id() == *id));
        assert!(known.iter().all(|(_, suite)| suite.hash() == HashAlgorithm::Sha256));
    }

    #[test]
    fn one_key_of_aes_gcm_protects_fewer_records_than_the_rfc_allows() {
        // 2^24.5 is 23,726,566.4.
        assert_eq!(Suite::Aes128Gcm.record_limit(), 16_777_216);
        assert!(Suite::Aes128Gcm.record_limit() < 23_726_566);
        assert_eq!(Suite::ChaCha20Poly1305.record_limit(), u64::MAX);
    }
}
