//! HMAC-SHA-256, HMAC-SHA-384 and HMAC-SHA-512 (RFC 2104, with the test vectors of RFC 4231), and
//! HMAC-SHA-1 for one-time codes only (RFC 2202 vectors; see `sha1`: do not use it for anything new).
//!
//! The construction is `H((K xor opad) || H((K xor ipad) || m))`, where `H` is
//! SHA-256, `K` is the key made as long as one block (64 bytes) and `ipad` and
//! `opad` are the bytes `0x36` and `0x5c`, repeated. A key longer than a block
//! is hashed first. A shorter key is padded with zero bytes, so the empty key
//! and a key of any number of zero bytes give the same tag.
//!
//! There is one implementation: `HmacSha256`, which takes the message in
//! pieces. `hmac_sha256` is a short way to call it. `HmacSha256` can be cloned,
//! so one key schedule serves many messages (HKDF does this).
//!
//! Status: plain Rust, tested on the vectors of RFC 4231, on key and message
//! lengths at the borders of a block, and against Python's `hmac` (see the
//! README). HMAC-SHA-256 is proved: the text between the marks
//! `BEGIN hmac/src/hmac.rt` and `END hmac/src/hmac.rt` is that of
//! `hmac/src/hmac.rt` without its contracts, which Rattle proves equal to
//! FIPS 198-1 over the proved SHA-256 (`hmac/specs/Lib.antt`); the README says
//! what the proof covers. `verify`, HMAC-SHA-384, HMAC-SHA-512 and HMAC-SHA-1
//! are tested and not proved. It has had no outside review, and nothing checks
//! by machine that its running time is independent of the key or the message.
//! The key schedule is not wiped from memory when a value is dropped.
//!
//! The constant-time compare lives in `ct`.

use crate::ct;
use crate::sha1::{sha1, Sha1};
use crate::sha2::{sha256, sha384, sha512, Sha256, Sha384, Sha512};

// BEGIN hmac/src/hmac.rt, without its clauses. The test `proved::text_is_that_of_hmac_rt` checks it.
const BLOCK: usize = 64;

/// The length of an HMAC-SHA-256 tag in bytes.
pub const TAG_LEN: usize = 32;

/// HMAC-SHA-256 that takes the message in pieces: `new(key)`, `update` any
/// number of times, then `finish` or `verify`.
///
/// It holds the hasher after the inner pad and the outer pad block, so it holds
/// secret material. It has no `Debug`, so that a log line cannot print it.
#[derive(Clone)]
pub struct HmacSha256 {
    /// `H` after it has read `K xor ipad`.
    inner: Sha256,
    /// `K xor opad`, read by the outer hash in `finish`.
    outer_pad: [u8; BLOCK],
}

impl HmacSha256 {
    /// Starts an HMAC under `key`, which may have any length (RFC 2104, section 2).
    pub fn new(key: &[u8]) -> Self {
        let mut k = [0u8; BLOCK];
        if key.len() > BLOCK {
            let h = sha256(key);
            k[..32].copy_from_slice(&h);
        } else {
            k[..key.len()].copy_from_slice(key);
        }
        let mut ipad = [0u8; BLOCK];
        let mut outer_pad = [0u8; BLOCK];
        for i in 0..BLOCK {
            ipad[i] = k[i] ^ 0x36;
            outer_pad[i] = k[i] ^ 0x5c;
        }
        let mut inner = Sha256::new();
        inner.update(&ipad);
        HmacSha256 { inner, outer_pad }
    }

    /// Adds `data` to the message.
    pub fn update(&mut self, data: &[u8]) {
        self.inner.update(data);
    }

    /// The tag of everything given to `update`.
    pub fn finish(self) -> [u8; TAG_LEN] {
        let inner_hash = self.inner.finish();
        let mut outer = Sha256::new();
        outer.update(&self.outer_pad);
        outer.update(&inner_hash);
        outer.finish()
    }
}

/// HMAC-SHA-256 of `msg` under `key` (RFC 2104).
pub fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; TAG_LEN] {
    let mut mac = HmacSha256::new(key);
    mac.update(msg);
    mac.finish()
}
// END hmac/src/hmac.rt

impl HmacSha256 {
    /// True iff `tag` is the tag of everything given to `update`. The compare
    /// is `ct::eq`. `tag` has to be all 32 bytes: a shorter or longer one is
    /// refused, never cut to fit, because a tag cut to a few bytes is easy to
    /// guess.
    pub fn verify(self, tag: &[u8]) -> bool {
        ct::eq(&self.finish(), tag)
    }
}

/// The block of SHA-384 and SHA-512 is 128 bytes.
const BLOCK512: usize = 128;

/// HMAC with SHA-384 (`HmacSha384`) or SHA-512 (`HmacSha512`): the same construction as
/// [`HmacSha256`] with a block of 128 bytes. One macro writes both, so that there is one text.
macro_rules! hmac512 {
    ($(#[$doc:meta])* $name:ident, $hasher:ident, $hash:ident, $tag_len:expr, $one_shot:ident) => {
        $(#[$doc])*
        #[derive(Clone)]
        pub struct $name {
            inner: $hasher,
            outer_pad: [u8; BLOCK512],
        }

        impl $name {
            /// Starts an HMAC under `key`, which may have any length (RFC 2104, section 2).
            pub fn new(key: &[u8]) -> Self {
                let mut k = [0u8; BLOCK512];
                if key.len() > BLOCK512 {
                    let h = $hash(key);
                    k[..h.len()].copy_from_slice(&h);
                } else {
                    k[..key.len()].copy_from_slice(key);
                }
                let mut ipad = [0u8; BLOCK512];
                let mut outer_pad = [0u8; BLOCK512];
                for i in 0..BLOCK512 {
                    ipad[i] = k[i] ^ 0x36;
                    outer_pad[i] = k[i] ^ 0x5c;
                }
                let mut inner = $hasher::new();
                inner.update(&ipad);
                $name { inner, outer_pad }
            }

            /// Adds `data` to the message.
            pub fn update(&mut self, data: &[u8]) {
                self.inner.update(data);
            }

            /// The tag of everything given to `update`.
            pub fn finish(self) -> [u8; $tag_len] {
                let inner_hash = self.inner.finish();
                let mut outer = $hasher::new();
                outer.update(&self.outer_pad);
                outer.update(&inner_hash);
                outer.finish()
            }

            /// True iff `tag` is the whole tag of everything given to `update`
            /// (a shorter or longer one is refused). The compare is `ct::eq`.
            pub fn verify(self, tag: &[u8]) -> bool {
                ct::eq(&self.finish(), tag)
            }
        }

        /// The tag of `msg` under `key`.
        pub fn $one_shot(key: &[u8], msg: &[u8]) -> [u8; $tag_len] {
            let mut mac = $name::new(key);
            mac.update(msg);
            mac.finish()
        }
    };
}

hmac512!(
    /// HMAC-SHA-384 that takes the message in pieces. It holds the key schedule, so it has no `Debug`.
    HmacSha384, Sha384, sha384, 48, hmac_sha384
);
hmac512!(
    /// HMAC-SHA-512 that takes the message in pieces. It holds the key schedule, so it has no `Debug`.
    HmacSha512, Sha512, sha512, 64, hmac_sha512
);

/// The length of an HMAC-SHA-1 tag in bytes.
pub const TAG_LEN_SHA1: usize = 20;

/// HMAC-SHA-1 that takes the message in pieces, with the block of 64 bytes of
/// [`HmacSha256`]. **For HOTP and TOTP (RFC 4226, RFC 6238) only**: SHA-1 is not
/// a choice for anything new (see `sha1`). It holds the key schedule, so it has
/// no `Debug`.
#[derive(Clone)]
pub struct HmacSha1 {
    inner: Sha1,
    outer_pad: [u8; BLOCK],
}

impl HmacSha1 {
    /// Starts an HMAC under `key`, which may have any length (RFC 2104, section 2).
    pub fn new(key: &[u8]) -> Self {
        let mut k = [0u8; BLOCK];
        if key.len() > BLOCK {
            k[..TAG_LEN_SHA1].copy_from_slice(&sha1(key));
        } else {
            k[..key.len()].copy_from_slice(key);
        }
        let mut ipad = [0u8; BLOCK];
        let mut outer_pad = [0u8; BLOCK];
        for (i, byte) in k.iter().enumerate() {
            ipad[i] = byte ^ 0x36;
            outer_pad[i] = byte ^ 0x5c;
        }
        let mut inner = Sha1::new();
        inner.update(&ipad);
        HmacSha1 { inner, outer_pad }
    }

    /// Adds `data` to the message.
    pub fn update(&mut self, data: &[u8]) {
        self.inner.update(data);
    }

    /// The tag of everything given to `update`.
    pub fn finish(self) -> [u8; TAG_LEN_SHA1] {
        let inner_hash = self.inner.finish();
        let mut outer = Sha1::new();
        outer.update(&self.outer_pad);
        outer.update(&inner_hash);
        outer.finish()
    }

    /// True iff `tag` is the whole tag of everything given to `update` (a shorter or longer one
    /// is refused). The compare is `ct::eq`.
    pub fn verify(self, tag: &[u8]) -> bool {
        let own = self.finish();
        ct::eq(&own, tag)
    }
}

/// HMAC-SHA-1 of `msg` under `key`, for one-time codes only.
pub fn hmac_sha1(key: &[u8], msg: &[u8]) -> [u8; TAG_LEN_SHA1] {
    let mut mac = HmacSha1::new(key);
    mac.update(msg);
    mac.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{:02x}", x)).collect()
    }

    /// `n` bytes that depend on the position, like Python's `bytes((i*a+b) % 251 ...)`.
    fn pattern(n: usize, a: usize, b: usize) -> Vec<u8> {
        (0..n).map(|i| ((i * a + b) % 251) as u8).collect()
    }

    #[test]
    fn hmac_known_answers() {
        // RFC 4231 test cases 1 to 7 (with the full tag of case 5).
        {
            // RFC 4231, section 4, test cases 1 to 7, HMAC-SHA-256 lines. Cases 6
            // and 7 have a key of 131 bytes, longer than one block.
            let case7_data = b"This is a test using a larger than block-size key and a larger than \
                               block-size data. The key needs to be hashed before being used by the \
                               HMAC algorithm.";
            let cases: [(Vec<u8>, &[u8], &str); 7] = [
                (vec![0x0b; 20], b"Hi There",
                 "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"),
                (b"Jefe".to_vec(), b"what do ya want for nothing?",
                 "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"),
                (vec![0xaa; 20], &[0xdd; 50],
                 "773ea91e36800e46854db8ebd09181a72959098b3ef8c122d9635514ced565fe"),
                ((1..=25).collect(), &[0xcd; 50],
                 "82558a389a443c0ea4cc819899f2083a85f0faa3e578f8077a2e3ff46729665b"),
                (vec![0x0c; 20], b"Test With Truncation",
                 // Case 5 gives only the first 128 bits; the rest is the full tag, from Python.
                 "a3b6167473100ee06e0c796c2955552b"),
                (vec![0xaa; 131], b"Test Using Larger Than Block-Size Key - Hash Key First",
                 "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"),
                (vec![0xaa; 131], case7_data,
                 "9b09ffa71b942fcb27635fbcd5b0e944bfdc63644f0713938a7f51535c3a35e2"),
            ];
            for (n, (key, data, want)) in cases.iter().enumerate() {
                let tag = hex(&hmac_sha256(key, data));
                assert!(tag.starts_with(want), "RFC 4231 case {}: {tag}", n + 1);
            }
            // The full tag of case 5, from Python's hmac.
            assert_eq!(
                hex(&hmac_sha256(&[0x0c; 20], b"Test With Truncation")),
                "a3b6167473100ee06e0c796c2955552bfa6f7c0a6a8aef8b93f860aab0cd20c5"
            );
        }
        // Long keys.
        {
            // A key longer than the block size must be hashed down (RFC 2104).
            let key = [0xa5u8; 131];
            let out = hmac_sha256(&key, b"data");
            assert_eq!(hex(&out),
                "10fae7e1a051c6bae391c9107bfabaf6cfe09afb09155180eb0acfd6d4764863");
            // A key of exactly one block is used as it is, and one byte more is hashed.
            assert_ne!(hmac_sha256(&[0xa5; 64], b"data"), hmac_sha256(&sha256(&[0xa5; 64]), b"data"));
            assert_eq!(hmac_sha256(&[0xa5; 65], b"data"), hmac_sha256(&sha256(&[0xa5; 65]), b"data"));
        }
        // Key and message lengths at the borders.
        {
            // Keys of 0 to 129 bytes and messages around the block and padding borders.
            // The expected digest is from Python's hmac and hashlib.
            let mut all = Vec::new();
            for k in [0, 1, 31, 32, 33, 63, 64, 65, 127, 128, 129] {
                for m in [0, 1, 55, 56, 63, 64, 65, 119, 120] {
                    all.extend_from_slice(&hmac_sha256(&pattern(k, 13, 7), &pattern(m, 7, 3)));
                }
            }
            assert_eq!(
                hex(&sha256(&all)),
                "b0063b85777ff7d2327ee69477eb833e6ce814bcc4672b5833a2ee599f0c5467"
            );
            // The empty key and a key of zero bytes are the same key (it is padded with zeros).
            assert_eq!(hmac_sha256(b"", b"m"), hmac_sha256(&[0; 32], b"m"));
            assert_eq!(hmac_sha256(b"", b"m"), hmac_sha256(&[0; 64], b"m"));
        }
        // The formula, written out.
        {
            // H((K xor opad) || H((K xor ipad) || m)), written out with the one-shot hash.
            let key = pattern(40, 3, 1);
            let msg = pattern(100, 5, 2);
            let mut inner: Vec<u8> = key.iter().map(|b| b ^ 0x36).chain([0x36; 24]).collect();
            inner.extend_from_slice(&msg);
            let mut outer: Vec<u8> = key.iter().map(|b| b ^ 0x5c).chain([0x5c; 24]).collect();
            outer.extend_from_slice(&sha256(&inner));
            assert_eq!(hmac_sha256(&key, &msg), sha256(&outer));
        }
    }

    #[test]
    fn hmac_in_pieces_is_the_same_as_in_one() {
        let key = pattern(70, 9, 4);
        let msg = pattern(300, 7, 1);
        let whole = hmac_sha256(&key, &msg);
        for size in [1, 3, 63, 64, 65, 150] {
            let mut mac = HmacSha256::new(&key);
            mac.update(b"");
            msg.chunks(size).for_each(|piece| mac.update(piece));
            assert_eq!(mac.finish(), whole, "pieces of {size}");
        }
    }

    #[test]
    fn a_copy_of_a_mac_goes_on_alone() {
        // HKDF keeps one keyed MAC and clones it for each block.
        let mut base = HmacSha256::new(b"key");
        base.update(b"start");
        let mut a = base.clone();
        let mut b = base.clone();
        a.update(b"-a");
        b.update(b"-b");
        assert_eq!(a.finish(), hmac_sha256(b"key", b"start-a"));
        assert_eq!(b.finish(), hmac_sha256(b"key", b"start-b"));
        assert_eq!(base.finish(), hmac_sha256(b"key", b"start"));
    }

    #[test]
    fn verify_wants_the_whole_tag() {
        let tag = hmac_sha256(b"key", b"message");
        let mac = || {
            let mut mac = HmacSha256::new(b"key");
            mac.update(b"message");
            mac
        };
        assert!(mac().verify(&tag));
        // A wrong byte, in any place, is refused.
        for i in 0..TAG_LEN {
            let mut bad = tag;
            bad[i] ^= 1;
            assert!(!mac().verify(&bad), "byte {i}");
        }
        // A tag that is cut short or made longer is refused, even when what is left is right.
        for n in [0, 1, 16, 31] {
            assert!(!mac().verify(&tag[..n]), "the first {n} bytes");
        }
        let mut longer = tag.to_vec();
        longer.push(0);
        assert!(!mac().verify(&longer));
        // The tag of another message or another key is refused.
        assert!(!mac().verify(&hmac_sha256(b"key", b"messagf")));
        assert!(!mac().verify(&hmac_sha256(b"kex", b"message")));
    }

    #[test]
    fn hmac_sha384_and_sha512_known_answers() {
        // RFC 4231 test cases 1 to 7. Case 5 gives only the first 128 bits.
        let case7_data = b"This is a test using a larger than block-size key and a larger than \
                           block-size data. The key needs to be hashed before being used by the \
                           HMAC algorithm.";
        let cases: [(Vec<u8>, &[u8], &str, &str); 7] = [
            (vec![0x0b; 20], b"Hi There",
             "afd03944d84895626b0825f4ab46907f15f9dadbe4101ec682aa034c7cebc59cfaea9ea9076ede7f4af152e8b2fa9cb6",
             "87aa7cdea5ef619d4ff0b4241a1d6cb02379f4e2ce4ec2787ad0b30545e17cdedaa833b7d6b8a702038b274eaea3f4e4be9d914eeb61f1702e696c203a126854"),
            (b"Jefe".to_vec(), b"what do ya want for nothing?",
             "af45d2e376484031617f78d2b58a6b1b9c7ef464f5a01b47e42ec3736322445e8e2240ca5e69e2c78b3239ecfab21649",
             "164b7a7bfcf819e2e395fbe73b56e0a387bd64222e831fd610270cd7ea2505549758bf75c05a994a6d034f65f8f0e6fdcaeab1a34d4a6b4b636e070a38bce737"),
            (vec![0xaa; 20], &[0xdd; 50],
             "88062608d3e6ad8a0aa2ace014c8a86f0aa635d947ac9febe83ef4e55966144b2a5ab39dc13814b94e3ab6e101a34f27",
             "fa73b0089d56a284efb0f0756c890be9b1b5dbdd8ee81a3655f83e33b2279d39bf3e848279a722c806b485a47e67c807b946a337bee8942674278859e13292fb"),
            ((1..=25).collect(), &[0xcd; 50],
             "3e8a69b7783c25851933ab6290af6ca77a9981480850009cc5577c6e1f573b4e6801dd23c4a7d679ccf8a386c674cffb",
             "b0ba465637458c6990e5a8c5f61d4af7e576d97ff94b872de76f8050361ee3dba91ca5c11aa25eb4d679275cc5788063a5f19741120c4f2de2adebeb10a298dd"),
            (vec![0x0c; 20], b"Test With Truncation",
             "3abf34c3503b2a23a46efc619baef897",
             "415fad6271580a531d4179bc891d87a6"),
            (vec![0xaa; 131], b"Test Using Larger Than Block-Size Key - Hash Key First",
             "4ece084485813e9088d2c63a041bc5b44f9ef1012a2b588f3cd11f05033ac4c60c2ef6ab4030fe8296248df163f44952",
             "80b24263c7c1a3ebb71493c1dd7be8b49b46d1f41b4aeec1121b013783f8f3526b56d037e05f2598bd0fd2215d6a1e5295e64f73f63f0aec8b915a985d786598"),
            (vec![0xaa; 131], case7_data,
             "6617178e941f020d351e2f254e8fd32c602420feb0b8fb9adccebb82461e99c5a678cc31e799176d3860e6110c46523e",
             "e37b6a775dc87dbaa4dfa9f96e5e3ffddebd71f8867289865df5a32d20cdc944b6022cac3c4982b10d5eeb55c3e4de15134676fb6de0446065c97440fa8c6a58"),
        ];
        for (n, (key, data, want384, want512)) in cases.iter().enumerate() {
            let t384 = hex(&hmac_sha384(key, data));
            let t512 = hex(&hmac_sha512(key, data));
            assert!(t384.starts_with(want384), "RFC 4231 case {} (SHA-384): {t384}", n + 1);
            assert!(t512.starts_with(want512), "RFC 4231 case {} (SHA-512): {t512}", n + 1);
        }
    }

    #[test]
    fn hmac_sha384_and_sha512_at_the_borders_of_a_block() {
        // Keys of 0 to 193 bytes and messages around the 128-byte block and the padding
        // borders. The expected digests are from Python's hmac and hashlib.
        let (mut a384, mut a512) = (Vec::new(), Vec::new());
        for k in [0, 1, 47, 48, 49, 127, 128, 129, 191, 192, 193] {
            for m in [0, 1, 111, 112, 127, 128, 129, 239, 240] {
                a384.extend_from_slice(&hmac_sha384(&pattern(k, 13, 7), &pattern(m, 7, 3)));
                a512.extend_from_slice(&hmac_sha512(&pattern(k, 13, 7), &pattern(m, 7, 3)));
            }
        }
        assert_eq!(hex(&sha384(&a384)), "7d33d38b7e973d31f04d8aae9b575fac21283e9005264bd7a987057364fa624709b4889d4f1d43c0858bdfaa80d1eb88");
        assert_eq!(hex(&sha512(&a512)), "2d1a6f440a03e99e8559b5ae3283fd88d0136e088d6185148f9ab2c125515b4b000fde27b3f99a8f0ea75fc58871a8ee8f34ba8139a397600003a8549dec86bb");
        // A key of exactly one block is used as it is, and one byte more is hashed first.
        assert_ne!(hmac_sha512(&[0xa5; 128], b"d"), hmac_sha512(&sha512(&[0xa5; 128]), b"d"));
        assert_eq!(hmac_sha512(&[0xa5; 129], b"d"), hmac_sha512(&sha512(&[0xa5; 129]), b"d"));
        assert_ne!(hmac_sha384(&[0xa5; 128], b"d"), hmac_sha384(&sha384(&[0xa5; 128]), b"d"));
        assert_eq!(hmac_sha384(&[0xa5; 129], b"d"), hmac_sha384(&sha384(&[0xa5; 129]), b"d"));
    }

    #[test]
    fn hmac_sha384_and_sha512_in_pieces_and_verify_wants_the_whole_tag() {
        let (key, msg) = (pattern(70, 3, 1), pattern(300, 5, 2));
        for size in [1, 7, 127, 128, 129] {
            let mut m384 = HmacSha384::new(&key);
            let mut m512 = HmacSha512::new(&key);
            for piece in msg.chunks(size) {
                m384.update(piece);
                m512.update(piece);
            }
            let copy = m512.clone();
            assert_eq!(m384.finish(), hmac_sha384(&key, &msg), "pieces of {size}");
            assert_eq!(m512.finish(), hmac_sha512(&key, &msg), "pieces of {size}");
            assert!(copy.verify(&hmac_sha512(&key, &msg)));
        }
        let tag = hmac_sha384(&key, &msg);
        let mut m = HmacSha384::new(&key);
        m.update(&msg);
        assert!(m.clone().verify(&tag));
        assert!(!m.clone().verify(&tag[..47]));
        let mut longer = tag.to_vec();
        longer.push(0);
        assert!(!m.clone().verify(&longer));
        let mut flipped = tag;
        flipped[47] ^= 1;
        assert!(!m.verify(&flipped));
    }

    #[test]
    fn hmac_sha1_known_answers() {
        // RFC 2202, section 3, test cases 1 to 7. Case 5 gives the tag cut to 96 bits too.
        let case7 = b"Test Using Larger Than Block-Size Key and Larger Than One Block-Size Data";
        let cases: [(Vec<u8>, &[u8], &str); 7] = [
            (vec![0x0b; 20], b"Hi There", "b617318655057264e28bc0b6fb378c8ef146be00"),
            (b"Jefe".to_vec(), b"what do ya want for nothing?", "effcdf6ae5eb2fa2d27416d5f184df9c259a7c79"),
            (vec![0xaa; 20], &[0xdd; 50], "125d7342b9ac11cd91a39af48aa17b4f63f175d3"),
            ((1..=25).collect(), &[0xcd; 50], "4c9007f4026250c6bc8414f9bf50c86c2d7235da"),
            (vec![0x0c; 20], b"Test With Truncation", "4c1a03424b55e07fe7f27be1d58bb9324a9a5a04"),
            (vec![0xaa; 80], b"Test Using Larger Than Block-Size Key - Hash Key First", "aa4ae5e15272d00e95705637ce8a3b55ed402112"),
            (vec![0xaa; 80], case7, "e8e99d0f45237d786d6bbaa7965c7808bbff1a91"),
        ];
        for (n, (key, data, want)) in cases.iter().enumerate() {
            assert_eq!(hex(&hmac_sha1(key, data)), *want, "RFC 2202 case {}", n + 1);
        }
        // Keys and messages at the borders of the 64-byte block, from Python's hmac.
        let mut all = Vec::new();
        for k in [0, 1, 19, 20, 21, 63, 64, 65, 127, 128, 129] {
            for m in [0, 1, 55, 56, 63, 64, 65, 119, 120] {
                all.extend_from_slice(&hmac_sha1(&pattern(k, 13, 7), &pattern(m, 7, 3)));
            }
        }
        assert_eq!(hex(&sha1(&all)), "e9fd274bf3b69c7a3cbc2667d9eb5e6217d415fb");
        // A key of exactly one block is used as it is, and one byte more is hashed first.
        assert_ne!(hmac_sha1(&[0xa5; 64], b"d"), hmac_sha1(&sha1(&[0xa5; 64]), b"d"));
        assert_eq!(hmac_sha1(&[0xa5; 65], b"d"), hmac_sha1(&sha1(&[0xa5; 65]), b"d"));
    }

    #[test]
    fn hmac_sha1_in_pieces_and_verify_wants_the_whole_tag() {
        let (key, msg) = (pattern(70, 9, 4), pattern(300, 7, 1));
        for size in [1, 3, 63, 64, 65, 150] {
            let mut mac = HmacSha1::new(&key);
            msg.chunks(size).for_each(|piece| mac.update(piece));
            assert_eq!(mac.finish(), hmac_sha1(&key, &msg), "pieces of {size}");
        }
        let tag = hmac_sha1(b"key", b"message");
        let mac = || {
            let mut mac = HmacSha1::new(b"key");
            mac.update(b"message");
            mac
        };
        assert!(mac().verify(&tag));
        for i in 0..TAG_LEN_SHA1 {
            let mut bad = tag;
            bad[i] ^= 1;
            assert!(!mac().verify(&bad), "byte {i}");
        }
        for n in [0, 1, 10, 19] {
            assert!(!mac().verify(&tag[..n]), "the first {n} bytes");
        }
        let mut longer = tag.to_vec();
        longer.push(0);
        assert!(!mac().verify(&longer));
    }
}

/// The test that ties the rustc text of HMAC-SHA-256 to the proved one. It is not in `mod tests`, which
/// `stack/controls.py` reads for the failures that a planted bug causes.
#[cfg(test)]
mod proved {
    /// `hmac/src/hmac.rt` without what rustc can't read or reads elsewhere: its header (inner
    /// attributes, comments, `ghost` imports, `use` lines and blank lines), and each `requires` or
    /// `ensures` clause, to the line where its braces close. A signature whose clauses go takes back
    /// the `{` that followed them.
    fn without_clauses(rt: &str) -> Vec<String> {
        let header = |l: &str| {
            l.starts_with("#![")
                || l.starts_with("//")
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
    fn text_is_that_of_hmac_rt() {
        let here = include_str!("hmac.rs");
        let begin = here.lines().position(|l| l.starts_with("// BEGIN hmac/src/hmac.rt")).expect("the mark BEGIN");
        let end = here.lines().position(|l| l == "// END hmac/src/hmac.rt").expect("the mark END");
        let between: Vec<String> = here.lines().skip(begin + 1).take(end - begin - 1).map(String::from).collect();
        let proved = without_clauses(include_str!("../hmac/src/hmac.rt"));
        for (i, (a, b)) in between.iter().zip(&proved).enumerate() {
            assert_eq!(a, b, "line {} after the mark BEGIN differs from hmac/src/hmac.rt", i + 1);
        }
        assert_eq!(between.len(), proved.len(), "hmac.rs and hmac/src/hmac.rt have different lengths");
    }
}
