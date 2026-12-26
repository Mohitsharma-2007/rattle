//! RSA signature verification: PKCS#1 v1.5 and PSS (RFC 8017), with SHA-256, SHA-384
//! and SHA-512. Verification only: signing is [`crate::rsa_sign`], and there is no key
//! generation and no encryption.
//!
//! # Public data only, so clarity before constant time
//!
//! Everything this module reads is public: the key of a certificate, the message and
//! the signature. A verifier holds no secret, so nothing here is written to run in
//! constant time, and nothing claims to. The code is the plain reading of RFC 8017
//! (section 8.2.2 for the primitive, 9.2 and 9.1.2 for the two encodings): one
//! modular exponentiation, then a comparison of bytes. Where speed and clarity
//! disagree, clarity wins. A 2048-bit check takes about a millisecond.
//!
//! **Do not use it for anything that holds a secret.** The exponentiation branches on
//! the bits of the exponent, which is public here and would not be for a private key.
//!
//! # What is accepted
//!
//! - **Keys:** a modulus of 2048 to 4096 bits, odd, written with no leading zero byte;
//!   a public exponent that is odd, at least 3 and below 2^32 (the usual 65537 and any
//!   other that fits 32 bits). Anything else is [`Error::InvalidKey`].
//! - **Signatures:** exactly as many bytes as the modulus, and below it as a number
//!   (RFC 8017, 5.2.2). Anything else is refused, never shortened or padded.
//! - **PKCS#1 v1.5** ([`verify_pkcs1_v15`]): the signature is turned back into the
//!   encoded message `00 01 FF..FF 00 DigestInfo`, and this is compared **byte for
//!   byte with the one that the message would give**. The padding is never parsed, so
//!   a `DigestInfo` with other parameters, a missing NULL, a BER length, a short run of
//!   `FF` or trailing bytes can not pass (the Bleichenbacher forgeries of 2006 and
//!   their descendants rest on a verifier that parses).
//! - **PSS** ([`verify_pss`]): MGF1 with the same hash as the message, the trailer byte
//!   `BC`, and the salt length that the caller names; TLS 1.3 names the length of the
//!   hash (RFC 9846, 4.2.3).
//! - **Hashes:** SHA-256, SHA-384, SHA-512. SHA-1 and MD5 are not in [`Hash`], so they
//!   can not be asked for.
//!
//! No function here panics on any input: a bad length, a bad key or a bad signature is
//! an [`Error`]. A panic would end a whole server.
//!
//! Status: plain Rust, tested on the Wycheproof vectors (see the README), not proved,
//! no outside review.

use crate::sha2::{sha256, sha384, sha512};

/// The smallest modulus accepted, in bits.
pub const MIN_MODULUS_BITS: usize = 2048;
/// The largest modulus accepted, in bits.
pub const MAX_MODULUS_BITS: usize = 4096;

/// Why a key or a signature was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The modulus is not odd, not 2048 to 4096 bits, or has a leading zero byte; or the
    /// exponent is even, below 3, 2^32 or more, or has a leading zero byte.
    InvalidKey,
    /// The signature does not have as many bytes as the modulus.
    WrongLength,
    /// The signature, read as a number, is not below the modulus.
    OutOfRange,
    /// The signature is well formed and does not match the key and the message.
    VerificationFailed,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Error::InvalidKey => "the RSA public key is not an odd 2048 to 4096 bit modulus with an odd exponent of 3 to 2^32 - 1",
            Error::WrongLength => "the RSA signature does not have as many bytes as the modulus",
            Error::OutOfRange => "the RSA signature is not below the modulus",
            Error::VerificationFailed => "the RSA signature does not match",
        })
    }
}

impl std::error::Error for Error {}

/// The hash of a signature. There is no SHA-1 on purpose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hash {
    Sha256,
    Sha384,
    Sha512,
}

impl Hash {
    /// The length of a digest in bytes.
    pub fn len(self) -> usize {
        match self {
            Hash::Sha256 => 32,
            Hash::Sha384 => 48,
            Hash::Sha512 => 64,
        }
    }

    /// Always false; a digest is never empty (this keeps clippy quiet about `len`).
    pub fn is_empty(self) -> bool {
        false
    }

    fn digest(self, data: &[u8]) -> Vec<u8> {
        match self {
            Hash::Sha256 => sha256(data).to_vec(),
            Hash::Sha384 => sha384(data).to_vec(),
            Hash::Sha512 => sha512(data).to_vec(),
        }
    }

    /// The DER `DigestInfo` up to the digest (RFC 8017, section 9.2, note 1).
    fn digest_info_prefix(self) -> &'static [u8] {
        match self {
            Hash::Sha256 => &[
                0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01, 0x05, 0x00, 0x04, 0x20,
            ],
            Hash::Sha384 => &[
                0x30, 0x41, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x02, 0x05, 0x00, 0x04, 0x30,
            ],
            Hash::Sha512 => &[
                0x30, 0x51, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x03, 0x05, 0x00, 0x04, 0x40,
            ],
        }
    }
}

/// An RSA public key, ready for verification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicKey {
    /// The modulus, 64-bit limbs, least significant first, with no zero limb at the top.
    pub(crate) n: Vec<u64>,
    /// The number of bytes of the modulus.
    pub(crate) byte_len: usize,
    /// The number of bits of the modulus.
    bits: usize,
    e: u32,
    /// `-n^-1 mod 2^64`, for the Montgomery product.
    n0: u64,
}

impl PublicKey {
    /// A key from the big-endian modulus and exponent, as an X.509 key holds them
    /// (the `INTEGER`s of `RSAPublicKey`, without the sign byte). See the module doc for
    /// what is accepted.
    pub fn from_components(modulus: &[u8], exponent: &[u8]) -> Result<PublicKey, Error> {
        let (&top, _) = modulus.split_first().ok_or(Error::InvalidKey)?;
        if top == 0 || exponent.first().is_none_or(|&b| b == 0) || exponent.len() > 4 {
            return Err(Error::InvalidKey);
        }
        let bits = modulus.len() * 8 - top.leading_zeros() as usize;
        if !(MIN_MODULUS_BITS..=MAX_MODULUS_BITS).contains(&bits) || modulus[modulus.len() - 1] & 1 == 0 {
            return Err(Error::InvalidKey);
        }
        let e = exponent.iter().fold(0u32, |acc, &b| (acc << 8) | u32::from(b));
        if e < 3 || e & 1 == 0 {
            return Err(Error::InvalidKey);
        }
        let n = limbs_from_be(modulus);
        let n0 = minus_inverse_of(n[0]);
        Ok(PublicKey { n, byte_len: modulus.len(), bits, e, n0 })
    }

    /// The size of the modulus in bits.
    pub fn bits(&self) -> usize {
        self.bits
    }

    /// `signature ^ e mod n` as `byte_len` big-endian bytes (RFC 8017, 5.2.2 and 4.1).
    fn recover(&self, signature: &[u8]) -> Result<Vec<u8>, Error> {
        if signature.len() != self.byte_len {
            return Err(Error::WrongLength);
        }
        let s = limbs_from_be(signature);
        if !less(&s, &self.n) {
            return Err(Error::OutOfRange);
        }
        let m = self.pow_e(&s);
        Ok(limbs_to_be(&m, self.byte_len))
    }

    /// `base ^ e mod n` for `base < n`, by Montgomery products and square-and-multiply
    /// from the top bit of `e`. `e` is public, so the loop branches on its bits.
    pub(crate) fn pow_e(&self, base: &[u64]) -> Vec<u64> {
        let k = self.n.len();
        let r2 = self.r_squared();
        let x = self.mont_mul(&pad(base, k), &r2);
        let mut acc = x.clone();
        let top = 31 - self.e.leading_zeros();
        for bit in (0..top).rev() {
            acc = self.mont_mul(&acc, &acc);
            if (self.e >> bit) & 1 == 1 {
                acc = self.mont_mul(&acc, &x);
            }
        }
        let mut one = vec![0u64; k];
        one[0] = 1;
        self.mont_mul(&acc, &one)
    }

    /// `R^2 mod n` for `R = 2^(64 k)`, by doubling 1 mod n `2 * 64 * k` times.
    pub(crate) fn r_squared(&self) -> Vec<u64> {
        let k = self.n.len();
        let mut a = vec![0u64; k];
        a[0] = 1;
        for _ in 0..(2 * 64 * k) {
            // a = 2a mod n, for a < n.
            let mut carry = 0u64;
            for limb in a.iter_mut() {
                let next = *limb >> 63;
                *limb = (*limb << 1) | carry;
                carry = next;
            }
            if carry == 1 || !less(&a, &self.n) {
                sub_in_place(&mut a, &self.n);
            }
        }
        a
    }

    /// The Montgomery product `a * b / R mod n` for `a, b < n`: the result is below `n`.
    fn mont_mul(&self, a: &[u64], b: &[u64]) -> Vec<u64> {
        let k = self.n.len();
        let t = self.mont_sum(a, b);
        let mut out = t[..k].to_vec();
        if t[k] != 0 || !less(&out, &self.n) {
            sub_in_place(&mut out, &self.n);
        }
        out
    }

    /// `a * b / R mod n` for `a, b < n`, or that plus `n`, in `k + 1` limbs (the CIOS method
    /// of Koc, Acar and Kaliski, 1996). No branch and no address depends on `a` or `b`.
    pub(crate) fn mont_sum(&self, a: &[u64], b: &[u64]) -> Vec<u64> {
        let k = self.n.len();
        // t has k + 2 limbs: the running sum stays below 2n * 2^64 at every step.
        let mut t = vec![0u64; k + 2];
        for i in 0..k {
            let mut carry = 0u128;
            for j in 0..k {
                let cur = u128::from(t[j]) + u128::from(a[j]) * u128::from(b[i]) + carry;
                t[j] = cur as u64;
                carry = cur >> 64;
            }
            let cur = u128::from(t[k]) + carry;
            t[k] = cur as u64;
            t[k + 1] = (cur >> 64) as u64;

            let m = t[0].wrapping_mul(self.n0);
            let mut carry = (u128::from(t[0]) + u128::from(m) * u128::from(self.n[0])) >> 64;
            for j in 1..k {
                let cur = u128::from(t[j]) + u128::from(m) * u128::from(self.n[j]) + carry;
                t[j - 1] = cur as u64;
                carry = cur >> 64;
            }
            let cur = u128::from(t[k]) + carry;
            t[k - 1] = cur as u64;
            let cur = u128::from(t[k + 1]) + (cur >> 64);
            t[k] = cur as u64;
            t[k + 1] = 0;
        }
        t.truncate(k + 1);
        t
    }
}

/// Checks a PKCS#1 v1.5 signature (RSASSA-PKCS1-v1_5-VERIFY, RFC 8017, 8.2.2) of `message`.
pub fn verify_pkcs1_v15(key: &PublicKey, hash: Hash, message: &[u8], signature: &[u8]) -> Result<(), Error> {
    let em = key.recover(signature)?;
    let expected = encode_pkcs1_v15(key, hash, message);
    if em == expected { Ok(()) } else { Err(Error::VerificationFailed) }
}

/// The encoded message `00 01 FF..FF 00 DigestInfo` of `message` (EMSA-PKCS1-v1_5, RFC 8017, 9.2).
/// It always fits: a key has at least 256 bytes, and the longest `DigestInfo` has 83.
pub(crate) fn encode_pkcs1_v15(key: &PublicKey, hash: Hash, message: &[u8]) -> Vec<u8> {
    let prefix = hash.digest_info_prefix();
    let digest = hash.digest(message);
    let t_len = prefix.len() + digest.len();
    let mut expected = Vec::with_capacity(key.byte_len);
    expected.extend_from_slice(&[0x00, 0x01]);
    expected.resize(key.byte_len - t_len - 1, 0xFF);
    expected.push(0x00);
    expected.extend_from_slice(prefix);
    expected.extend_from_slice(&digest);
    expected
}

/// Checks a PSS signature (RSASSA-PSS-VERIFY, RFC 8017, 8.1.2 and 9.1.2) of `message`
/// with MGF1 over `hash` and a salt of `salt_len` bytes. TLS 1.3 uses `salt_len = hash.len()`.
pub fn verify_pss(key: &PublicKey, hash: Hash, salt_len: usize, message: &[u8], signature: &[u8]) -> Result<(), Error> {
    let full = key.recover(signature)?;
    let h_len = hash.len();
    // The encoded message has emBits = modBits - 1 bits, so emLen = ceil(emBits / 8) bytes.
    let em_bits = key.bits - 1;
    let em_len = em_bits.div_ceil(8);
    // `full` has byteLen bytes; when emLen is one less, the first byte must be zero.
    let skip = key.byte_len - em_len;
    let (lead, em) = full.split_at(skip);
    if lead.iter().any(|&b| b != 0) {
        return Err(Error::VerificationFailed);
    }
    let fail = Error::VerificationFailed;
    // emLen >= hLen + sLen + 2, written so that nothing can overflow.
    if salt_len > em_len || em_len < h_len + salt_len + 2 {
        return Err(fail);
    }
    if em[em_len - 1] != 0xBC {
        return Err(fail);
    }
    let (masked_db, rest) = em.split_at(em_len - h_len - 1);
    let h = &rest[..h_len];
    // The leftmost 8 emLen - emBits bits of the masked data block must be zero.
    let zero_bits = 8 * em_len - em_bits;
    let top_mask = 0xFFu8.checked_shl(8 - zero_bits as u32).unwrap_or(0);
    if masked_db[0] & top_mask != 0 {
        return Err(fail);
    }
    let mask = mgf1(hash, h, masked_db.len());
    let mut db: Vec<u8> = masked_db.iter().zip(&mask).map(|(a, b)| a ^ b).collect();
    db[0] &= !top_mask;
    // DB = zeros || 01 || salt.
    let pad_len = db.len() - salt_len - 1;
    if db[..pad_len].iter().any(|&b| b != 0) || db[pad_len] != 0x01 {
        return Err(fail);
    }
    let salt = &db[pad_len + 1..];
    let mut m_prime = vec![0u8; 8];
    m_prime.extend_from_slice(&hash.digest(message));
    m_prime.extend_from_slice(salt);
    if hash.digest(&m_prime) == h { Ok(()) } else { Err(fail) }
}

/// MGF1 (RFC 8017, appendix B.2.1): `len` bytes from `seed`.
fn mgf1(hash: Hash, seed: &[u8], len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len + hash.len());
    let mut counter = 0u32;
    while out.len() < len {
        let mut block = seed.to_vec();
        block.extend_from_slice(&counter.to_be_bytes());
        out.extend_from_slice(&hash.digest(&block));
        counter += 1;
    }
    out.truncate(len);
    out
}

// ---- Numbers: little-endian 64-bit limbs, written for reading, not for speed.

pub(crate) fn limbs_from_be(bytes: &[u8]) -> Vec<u64> {
    let mut limbs = vec![0u64; bytes.len().div_ceil(8)];
    for (i, &b) in bytes.iter().rev().enumerate() {
        limbs[i / 8] |= u64::from(b) << (8 * (i % 8));
    }
    // No zero limb at the top (a signature may have leading zero bytes).
    while limbs.len() > 1 && limbs[limbs.len() - 1] == 0 {
        limbs.pop();
    }
    limbs
}

pub(crate) fn limbs_to_be(limbs: &[u64], len: usize) -> Vec<u8> {
    (0..len).rev().map(|i| limbs.get(i / 8).map_or(0, |l| (l >> (8 * (i % 8))) as u8)).collect()
}

/// `a` with zero limbs added at the top, up to `k` limbs (`a` has at most `k`).
pub(crate) fn pad(a: &[u64], k: usize) -> Vec<u64> {
    let mut out = a.to_vec();
    out.resize(k, 0);
    out
}

/// `a < b` for numbers with no zero limb at the top, or the same length.
fn less(a: &[u64], b: &[u64]) -> bool {
    let (la, lb) = (a.len(), b.len());
    let n = la.max(lb);
    for i in (0..n).rev() {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x < y;
        }
    }
    false
}

/// `a -= b`, dropping a final borrow (the caller knows `a >= b`, or has a carry above `a`).
fn sub_in_place(a: &mut [u64], b: &[u64]) {
    let mut borrow = 0u64;
    for (i, limb) in a.iter_mut().enumerate() {
        let (d1, b1) = limb.overflowing_sub(b.get(i).copied().unwrap_or(0));
        let (d2, b2) = d1.overflowing_sub(borrow);
        *limb = d2;
        borrow = u64::from(b1 | b2);
    }
}

/// `-x^-1 mod 2^64` for odd `x`, by Newton's iteration (each step doubles the correct bits).
fn minus_inverse_of(x: u64) -> u64 {
    let mut inv = x; // correct to 3 bits, since x * x = 1 mod 8
    for _ in 0..5 {
        inv = inv.wrapping_mul(2u64.wrapping_sub(x.wrapping_mul(inv)));
    }
    inv.wrapping_neg()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unhex(s: &str) -> Vec<u8> {
        if s == "-" {
            return Vec::new();
        }
        (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
    }

    fn even_length(s: &str) -> String {
        if s.len() % 2 == 1 { format!("0{s}") } else { s.to_string() }
    }

    fn hash_of(name: &str) -> Hash {
        match name.to_ascii_lowercase().replace('-', "").as_str() {
            "sha256" => Hash::Sha256,
            "sha384" => Hash::Sha384,
            "sha512" => Hash::Sha512,
            other => panic!("{other}"),
        }
    }

    /// Runs the lines of a Wycheproof file (see `wycheproof.py`) through `verify`, and returns
    /// how many cases were checked. A `valid` case must pass and an `invalid` one must not. An
    /// `acceptable` one is a choice of the standard's, and this module refuses it (the flags
    /// are named in `refused_on_purpose`).
    fn run_wycheproof(text: &str, pss: bool, refused_on_purpose: &[&str]) -> usize {
        let mut key: Option<PublicKey> = None;
        let (mut hash, mut salt) = (Hash::Sha256, 0usize);
        let mut count = 0;
        for line in text.lines().filter(|l| !l.starts_with('#')) {
            let f: Vec<&str> = line.split(' ').collect();
            if f[0] == "group" {
                hash = hash_of(f[2]);
                let at = if pss {
                    salt = f[3].parse().unwrap();
                    4
                } else {
                    3
                };
                key = Some(PublicKey::from_components(&unhex(f[at]), &unhex(&even_length(f[at + 1]))).unwrap());
            } else {
                let (id, result, flags) = (f[1], f[2], f[3]);
                let (msg, sig) = (unhex(f[4]), unhex(f[5]));
                let key = key.as_ref().unwrap();
                let got = if pss { verify_pss(key, hash, salt, &msg, &sig) } else { verify_pkcs1_v15(key, hash, &msg, &sig) };
                match result {
                    "valid" => assert_eq!(got, Ok(()), "case {id} {flags}"),
                    "invalid" => assert!(got.is_err(), "case {id} {flags} was accepted"),
                    _ => {
                        assert!(got.is_err(), "case {id} {flags} was accepted");
                        assert!(refused_on_purpose.iter().any(|r| flags.contains(r)), "case {id} {flags}");
                    }
                }
                count += 1;
            }
        }
        count
    }

    #[test]
    fn wycheproof_pkcs1_v15_vectors() {
        // Wycheproof's `rsa_signature_{2048_sha256,3072_sha384,4096_sha512}` (the small file;
        // `the_whole_wycheproof_files_pass` runs all of them). One case has the NULL missing from
        // the DigestInfo, which the standard allows a verifier to accept: this one never does.
        let n = run_wycheproof(include_str!("testdata/wycheproof/rsa_pkcs1_v15.txt"), false, &["MissingNull"]);
        assert!(n >= 90, "{n} cases");
    }

    #[test]
    fn wycheproof_pss_vectors() {
        // `rsa_pss_{2048_sha256_mgf1_32,2048_sha384_mgf1_48,4096_sha512_mgf1_64}`.
        let n = run_wycheproof(include_str!("testdata/wycheproof/rsa_pss.txt"), true, &[]);
        assert!(n >= 35, "{n} cases");
    }

    #[test]
    #[ignore]
    fn the_whole_wycheproof_files_pass() {
        // Every case of the RSA files that `wycheproof.py --all OUT` writes; set WYCHEPROOF_DIR to OUT.
        let dir = std::env::var("WYCHEPROOF_DIR").expect("set WYCHEPROOF_DIR to the folder that `wycheproof.py --all` wrote");
        let pkcs1 = std::fs::read_to_string(format!("{dir}/rsa_pkcs1_v15.txt")).unwrap();
        let pss = std::fs::read_to_string(format!("{dir}/rsa_pss.txt")).unwrap();
        println!("{} PKCS#1 cases, {} PSS cases", run_wycheproof(&pkcs1, false, &["MissingNull"]), run_wycheproof(&pss, true, &[]));
    }

    /// Keys and signatures that `make_rsa_vectors.py` made: odd bit lengths, and the exponents 3, 17, 2^32 - 1.
    #[test]
    fn made_keys_of_odd_sizes_and_small_exponents() {
        let mut key: Option<(PublicKey, usize)> = None;
        let (mut keys, mut checked, mut forged, mut damaged) = (0, 0, 0, 0);
        for line in include_str!("testdata/rsa_made.txt").lines().filter(|l| !l.starts_with('#')) {
            let f: Vec<&str> = line.split(' ').collect();
            match f[0] {
                "key" => {
                    let bits: usize = f[1].parse().unwrap();
                    let k = PublicKey::from_components(&unhex(&even_length(f[2])), &unhex(&even_length(f[3]))).unwrap();
                    assert_eq!(k.bits(), bits);
                    key = Some((k, bits));
                    keys += 1;
                }
                "pkcs1" => {
                    let (k, bits) = key.as_ref().unwrap();
                    let (hash, msg, sig) = (hash_of(f[1]), unhex(f[2]), unhex(f[3]));
                    assert_eq!(verify_pkcs1_v15(k, hash, &msg, &sig), Ok(()), "PKCS#1, {bits} bits");
                    assert_eq!(verify_pkcs1_v15(k, hash, b"another message", &sig), Err(Error::VerificationFailed));
                    checked += 1;
                }
                "pss" => {
                    let (k, bits) = key.as_ref().unwrap();
                    let (hash, salt, msg, sig) = (hash_of(f[1]), f[2].parse::<usize>().unwrap(), unhex(f[3]), unhex(f[4]));
                    assert_eq!(verify_pss(k, hash, salt, &msg, &sig), Ok(()), "PSS, {bits} bits, salt {salt}");
                    assert_eq!(verify_pss(k, hash, salt, b"another message", &sig), Err(Error::VerificationFailed));
                    // The salt length is part of the check.
                    assert_eq!(verify_pss(k, hash, salt + 1, &msg, &sig), Err(Error::VerificationFailed), "{bits} bits");
                    checked += 1;
                }
                "pss_high_bit" | "pss_trailer" | "pss_separator" => {
                    // A signature of an encoded message with one thing wrong (a bit at or above emBits, the
                    // trailer BD, the separator 02) and the rest as the signer made it, so that only one check refuses it.
                    let (k, bits) = key.as_ref().unwrap();
                    let (hash, salt, msg, sig) = (hash_of(f[1]), f[2].parse::<usize>().unwrap(), unhex(f[3]), unhex(f[4]));
                    assert_eq!(verify_pss(k, hash, salt, &msg, &sig), Err(Error::VerificationFailed), "{bits} bits");
                    damaged += 1;
                }
                "forged" => {
                    // Bleichenbacher's 2006 forgery for the exponent 3: a number whose cube is `00 01 FF 00
                    // DigestInfo digest` and then garbage, so that it needs no private key. A verifier that
                    // parses the padding and ignores what follows takes it; this one builds the whole block.
                    let (k, bits) = key.as_ref().unwrap();
                    assert_eq!((k.e, *bits), (3, 2048));
                    let (hash, msg, sig) = (hash_of(f[1]), unhex(f[2]), unhex(f[3]));
                    let cube = limbs_to_be(&k.pow_e(&limbs_from_be(&sig)), k.byte_len);
                    let start = [&[0u8, 1, 0xFF, 0][..], hash.digest_info_prefix(), &hash.digest(&msg)].concat();
                    assert!(cube.starts_with(&start), "the forgery is not a forgery");
                    assert_eq!(verify_pkcs1_v15(k, hash, &msg, &sig), Err(Error::VerificationFailed));
                    forged += 1;
                }
                _ => panic!("{line}"),
            }
        }
        assert_eq!((keys, checked, forged), (6, 6 * 12, 1));
        assert!(damaged >= 30, "{damaged} damaged encodings");
    }

    #[test]
    fn a_signature_of_one_hash_does_not_pass_as_another() {
        let (k, sig_sha256, sig_pss) = first_made("sha256");
        assert_eq!(verify_pkcs1_v15(&k, Hash::Sha256, MESSAGE, &sig_sha256), Ok(()));
        assert!(verify_pkcs1_v15(&k, Hash::Sha384, MESSAGE, &sig_sha256).is_err());
        assert!(verify_pkcs1_v15(&k, Hash::Sha512, MESSAGE, &sig_sha256).is_err());
        // A PSS signature is not a PKCS#1 signature and the other way round.
        assert!(verify_pkcs1_v15(&k, Hash::Sha256, MESSAGE, &sig_pss).is_err());
        assert!(verify_pss(&k, Hash::Sha256, 32, MESSAGE, &sig_sha256).is_err());
    }

    const MESSAGE: &[u8] = b"a message that the test signs";

    /// The first made key, with its PKCS#1 signature and its PSS signature with a salt as long as the hash.
    fn first_made(hash: &str) -> (PublicKey, Vec<u8>, Vec<u8>) {
        let text = include_str!("testdata/rsa_made.txt");
        let mut lines = text.lines().filter(|l| !l.starts_with('#'));
        let f: Vec<&str> = lines.next().unwrap().split(' ').collect();
        let key = PublicKey::from_components(&unhex(&even_length(f[2])), &unhex(&even_length(f[3]))).unwrap();
        let (mut p1, mut pss) = (None, None);
        for line in lines.take_while(|l| !l.starts_with("key")) {
            let f: Vec<&str> = line.split(' ').collect();
            if f[1] != hash {
                continue;
            }
            if f[0] == "pkcs1" {
                p1 = Some(unhex(f[3]));
            } else if f[0] == "pss" && f[2].parse() == Ok(hash_of(hash).len()) {
                pss = Some(unhex(f[4]));
            }
        }
        (key, p1.unwrap(), pss.unwrap())
    }

    fn some_key() -> PublicKey {
        first_made("sha256").0
    }

    /// `a + b mod n` and `a * b mod n` the slow way, by doubling, for `a, b < n`: the reference for `pow_e`.
    fn add_mod(a: &[u64], b: &[u64], n: &[u64]) -> Vec<u64> {
        let k = n.len();
        let mut sum = vec![0u64; k];
        let mut carry = 0u128;
        for i in 0..k {
            let cur = u128::from(a[i]) + u128::from(b[i]) + carry;
            sum[i] = cur as u64;
            carry = cur >> 64;
        }
        if carry == 1 || !less(&sum, n) {
            sub_in_place(&mut sum, n);
        }
        sum
    }

    fn mul_mod(a: &[u64], b: &[u64], n: &[u64]) -> Vec<u64> {
        let k = n.len();
        let mut r = vec![0u64; k];
        for i in (0..k * 64).rev() {
            r = add_mod(&r, &r, n);
            if (b[i / 64] >> (i % 64)) & 1 == 1 {
                r = add_mod(&r, a, n);
            }
        }
        r
    }

    #[test]
    fn the_power_is_the_same_as_a_slow_reference_also_for_moduli_close_to_a_power_of_two() {
        // Moduli just below 2^2048 and 2^2049 (the result of a Montgomery product can reach n and
        // more, which is where the last subtraction matters) and a mixed one.
        let mut near_2048 = vec![0xFFu8; 256];
        near_2048[255] = 0xFD;
        let mut near_2049 = vec![0xFFu8; 257];
        near_2049[0] = 0x01;
        let mixed: Vec<u8> = (0..256u32).map(|i| if i == 0 { 0xC1 } else { (i * 37 + 11) as u8 | u8::from(i == 255) }).collect();
        let mut x: u64 = 0x2545_F491_4F6C_DD1D;
        for modulus in [vec![0xFFu8; 256], near_2048, near_2049, mixed] {
            for e in [3u32, 17, 65537] {
                let key = PublicKey::from_components(&modulus, &e.to_be_bytes().iter().copied().skip_while(|&b| b == 0).collect::<Vec<_>>()).unwrap();
                let k = key.n.len();
                let mut bases: Vec<Vec<u64>> = Vec::new();
                for _ in 0..4 {
                    let mut a: Vec<u64> = (0..k)
                        .map(|_| {
                            x ^= x << 13;
                            x ^= x >> 7;
                            x ^= x << 17;
                            x
                        })
                        .collect();
                    // Cut to the length of n first, so that few subtractions bring it below n.
                    a[k - 1] &= u64::MAX >> key.n[k - 1].leading_zeros();
                    while !less(&a, &key.n) {
                        sub_in_place(&mut a, &key.n);
                    }
                    bases.push(a);
                }
                let mut below = key.n.clone();
                below[0] -= 1; // n - 1
                bases.push(below);
                let mut two = vec![0u64; k];
                two[0] = 2;
                bases.push(two);
                for a in bases {
                    let mut want = a.clone();
                    for _ in 1..e.min(3) {
                        want = mul_mod(&want, &a, &key.n);
                    }
                    if e > 3 {
                        // a^e by the square-and-multiply of the textbook, with the slow product.
                        want = vec![0u64; k];
                        want[0] = 1;
                        for bit in (0..32).rev() {
                            want = mul_mod(&want, &want, &key.n);
                            if (e >> bit) & 1 == 1 {
                                want = mul_mod(&want, &a, &key.n);
                            }
                        }
                    }
                    assert_eq!(pad(&key.pow_e(&a), k), pad(&want, k), "e = {e}, {} bits", key.bits());
                }
            }
        }
    }

    #[test]
    fn a_key_is_an_odd_modulus_of_2048_to_4096_bits_and_an_odd_exponent() {
        let modulus = |bits: usize| -> Vec<u8> {
            // The top bit and the bottom bit are set: `bits` long and odd.
            let mut m = vec![0xAAu8; bits.div_ceil(8)];
            let spare = m.len() * 8 - bits;
            m[0] = (0xAA & (0xFF >> spare)) | (0x80 >> spare);
            *m.last_mut().unwrap() |= 1;
            m
        };
        let ok = |bits: usize| PublicKey::from_components(&modulus(bits), &[1, 0, 1]).map(|k| k.bits());
        assert_eq!(ok(2048), Ok(2048));
        assert_eq!(ok(2049), Ok(2049));
        assert_eq!(ok(4095), Ok(4095));
        assert_eq!(ok(4096), Ok(4096));
        assert_eq!(ok(2047), Err(Error::InvalidKey));
        assert_eq!(ok(1024), Err(Error::InvalidKey));
        assert_eq!(ok(4097), Err(Error::InvalidKey));
        assert_eq!(ok(8192), Err(Error::InvalidKey));
        // An even modulus, a leading zero byte, an empty one.
        let mut even = modulus(2048);
        *even.last_mut().unwrap() &= 0xFE;
        assert_eq!(PublicKey::from_components(&even, &[1, 0, 1]), Err(Error::InvalidKey));
        let mut padded = vec![0u8];
        padded.extend(modulus(2048));
        assert_eq!(PublicKey::from_components(&padded, &[1, 0, 1]), Err(Error::InvalidKey));
        assert_eq!(PublicKey::from_components(&[], &[1, 0, 1]), Err(Error::InvalidKey));
        // Exponents: odd, 3 to 2^32 - 1, no leading zero byte.
        let m = modulus(2048);
        let e = |bytes: &[u8]| PublicKey::from_components(&m, bytes).is_ok();
        assert!(e(&[3]) && e(&[17]) && e(&[1, 0, 1]) && e(&[0xFF, 0xFF, 0xFF, 0xFF]) && e(&[0x80, 0, 0, 1]));
        assert!(!e(&[]) && !e(&[0]) && !e(&[1]) && !e(&[2]) && !e(&[4]) && !e(&[1, 0, 0]));
        assert!(!e(&[0, 3]) && !e(&[1, 0, 0, 0, 1]) && !e(&[0xFF, 0xFF, 0xFF, 0xFE]));
        // Five bytes would wrap around in 32 bits, to the odd exponent 3.
        assert!(!e(&[1, 0, 0, 0, 3]));
    }

    #[test]
    fn a_signature_must_be_as_long_as_the_modulus_and_below_it() {
        let (k, sig, _) = first_made("sha256");
        let len = sig.len();
        assert_eq!(verify_pkcs1_v15(&k, Hash::Sha256, MESSAGE, &sig), Ok(()));
        assert_eq!(verify_pkcs1_v15(&k, Hash::Sha256, MESSAGE, &sig[1..]), Err(Error::WrongLength));
        assert_eq!(verify_pkcs1_v15(&k, Hash::Sha256, MESSAGE, &sig[..len - 1]), Err(Error::WrongLength));
        assert_eq!(verify_pkcs1_v15(&k, Hash::Sha256, MESSAGE, &[]), Err(Error::WrongLength));
        let mut longer = vec![0u8];
        longer.extend_from_slice(&sig);
        assert_eq!(verify_pkcs1_v15(&k, Hash::Sha256, MESSAGE, &longer), Err(Error::WrongLength));
        assert_eq!(verify_pss(&k, Hash::Sha256, 32, MESSAGE, &longer), Err(Error::WrongLength));
        // A signature that is the modulus itself, or 2^k - 1, is out of range (and not reduced).
        let n = limbs_to_be(&k.n, k.byte_len);
        assert_eq!(verify_pkcs1_v15(&k, Hash::Sha256, MESSAGE, &n), Err(Error::OutOfRange));
        assert_eq!(verify_pkcs1_v15(&k, Hash::Sha256, MESSAGE, &vec![0xFF; len]), Err(Error::OutOfRange));
        // Below the modulus, an unrelated number is just a wrong signature. So is zero and one.
        let mut below = n.clone();
        *below.last_mut().unwrap() -= 1;
        assert_eq!(verify_pkcs1_v15(&k, Hash::Sha256, MESSAGE, &below), Err(Error::VerificationFailed));
        assert_eq!(verify_pkcs1_v15(&k, Hash::Sha256, MESSAGE, &vec![0; len]), Err(Error::VerificationFailed));
        let mut one = vec![0; len];
        one[len - 1] = 1;
        assert_eq!(verify_pss(&k, Hash::Sha256, 32, MESSAGE, &one), Err(Error::VerificationFailed));
    }

    #[test]
    fn no_input_makes_a_verifier_panic() {
        // Signatures of the right length from a small generator, a salt that is too long for the
        // key, an empty message, and the extreme values; every answer is an error.
        let k = some_key();
        let len = k.byte_len;
        let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
        for round in 0..300 {
            let sig: Vec<u8> = (0..len)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    if round % 3 == 0 { 0 } else { (x >> 24) as u8 }
                })
                .collect();
            let hash = [Hash::Sha256, Hash::Sha384, Hash::Sha512][round % 3];
            assert!(verify_pkcs1_v15(&k, hash, b"", &sig).is_err());
            assert!(verify_pss(&k, hash, round, b"", &sig).is_err());
        }
        for salt in [len - 1, len, len + 1, usize::MAX, usize::MAX - 1] {
            assert!(verify_pss(&k, Hash::Sha512, salt, MESSAGE, &vec![1; len]).is_err());
        }
        // The salts at the border of what fits: emLen - hLen - 2 is the longest, and the next two are refused.
        let em_len = k.bits().div_ceil(8) - usize::from((k.bits() - 1) % 8 == 0);
        // A signature that is good for its own salt gets as far as the length of the salt, so it
        // is the one to try them with.
        for (name, hash) in [("sha256", Hash::Sha256), ("sha384", Hash::Sha384), ("sha512", Hash::Sha512)] {
            let (k, _, good) = first_made(name);
            assert_eq!(verify_pss(&k, hash, hash.len(), MESSAGE, &good), Ok(()));
            for salt in [em_len - hash.len() - 2, em_len - hash.len() - 1, em_len - hash.len()] {
                assert!(verify_pss(&k, hash, salt, MESSAGE, &good).is_err(), "{name}, salt {salt}");
            }
        }
    }
}
