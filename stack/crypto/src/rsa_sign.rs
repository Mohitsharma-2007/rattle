//! RSA signatures with a private key: PKCS#1 v1.5 (RFC 8017, section 8.2.1). Some services
//! still ask for them, such as the API of Oracle Cloud. For a key of your own choice take
//! [`crate::p256`]: its keys and signatures are smaller, and it is faster.
//!
//! Owns: [`PrivateKey`] and its one operation. There is no key generation, no PSS, no
//! decryption. The numbers and the encoding are those of [`crate::rsa`].
//!
//! # The private exponent
//!
//! `m^d mod n` is computed so that neither a branch nor a memory address depends on `d`:
//!
//! - the exponent is read in windows of 4 bits, always `16 k` of them for a modulus of `k`
//!   limbs, so its length does not show either;
//! - every window multiplies, also by the power 0, and reads **all 16** powers of the table to
//!   keep one by a mask;
//! - the last subtraction of each product is always done, and a mask keeps the right one.
//!
//! This is **by construction, not checked by machine**: the compiler may turn a mask into a
//! branch, and it needs a processor whose 64-bit multiplication takes the same time for all
//! numbers. A 32-bit processor or a WebAssembly engine may not. The base is not blinded, and
//! the key is not wiped from memory when it is dropped.
//!
//! The primes are not used (the Chinese remainder theorem would make this about three times
//! faster), and each signature is checked with the public key before it is given out, since a
//! wrong one can give the key away.
//!
//! Status: plain Rust, tested against OpenSSL's signatures (see the README), not proved, no
//! outside review.

use crate::mont::zero_mask;
use crate::rsa::{self, Error, Hash, PublicKey};
use std::fmt;

/// An RSA private key that fits its public key.
#[derive(Clone)]
pub struct PrivateKey {
    public: PublicKey,
    /// The private exponent, in as many limbs as the modulus.
    d: Vec<u64>,
}

impl fmt::Debug for PrivateKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PrivateKey").field("public", &self.public).field("d", &"[redacted]").finish()
    }
}

impl PrivateKey {
    /// A key from the big-endian modulus, public exponent and private exponent of an
    /// `RSAPrivateKey`, without sign bytes. The modulus and the public exponent are those that
    /// [`PublicKey::from_components`] takes. It signs once to see that the private exponent
    /// belongs to them, and is [`Error::InvalidKey`] when it does not.
    pub fn from_components(modulus: &[u8], exponent: &[u8], private: &[u8]) -> Result<PrivateKey, Error> {
        let public = PublicKey::from_components(modulus, exponent)?;
        if private.len() > modulus.len() {
            return Err(Error::InvalidKey);
        }
        let mut d = vec![0u64; public.n.len()];
        for (i, &byte) in private.iter().rev().enumerate() {
            d[i / 8] |= u64::from(byte) << (8 * (i % 8));
        }
        let key = PrivateKey { public, d };
        key.sign_pkcs1_v15(Hash::Sha256, b"").map_err(|_| Error::InvalidKey)?;
        Ok(key)
    }

    /// The public half.
    pub fn public_key(&self) -> &PublicKey {
        &self.public
    }

    /// The PKCS#1 v1.5 signature of `message`, as many bytes as the modulus has. An error
    /// means that the computation went wrong, and nothing of it is given out.
    pub fn sign_pkcs1_v15(&self, hash: Hash, message: &[u8]) -> Result<Vec<u8>, Error> {
        // The encoded message begins with 00 01, and the modulus with a byte above 0: it is below.
        let encoded = rsa::limbs_from_be(&rsa::encode_pkcs1_v15(&self.public, hash, message));
        let signature = rsa::limbs_to_be(&power(&self.public, &encoded, &self.d), self.public.byte_len);
        rsa::verify_pkcs1_v15(&self.public, hash, message, &signature)?;
        Ok(signature)
    }
}

/// `base ^ d mod n` for `base < n`, with `d` secret (see the module doc). `base` is public.
fn power(key: &PublicKey, base: &[u64], d: &[u64]) -> Vec<u64> {
    let k = key.n.len();
    let r2 = key.r_squared();
    let mut one = vec![0u64; k];
    one[0] = 1;
    let x = product(key, &rsa::pad(base, k), &r2);
    let mut table = vec![product(key, &one, &r2)];
    for i in 1..16 {
        table.push(product(key, &table[i - 1], &x));
    }
    let mut acc = table[0].clone();
    for window in (0..16 * k).rev() {
        for _ in 0..4 {
            acc = product(key, &acc, &acc);
        }
        let digit = (d[window / 16] >> (4 * (window % 16))) & 15;
        acc = product(key, &acc, &pick(&table, digit));
    }
    product(key, &acc, &one)
}

/// `table[index]`, reading every entry and keeping one by a mask.
fn pick(table: &[Vec<u64>], index: u64) -> Vec<u64> {
    let mut out = vec![0u64; table[0].len()];
    for (i, entry) in table.iter().enumerate() {
        let mask = zero_mask(i as u64 ^ index);
        for (limb, &from) in out.iter_mut().zip(entry) {
            *limb |= from & mask;
        }
    }
    out
}

/// The Montgomery product `a * b / R mod n`, below `n`, with the last subtraction by a mask.
fn product(key: &PublicKey, a: &[u64], b: &[u64]) -> Vec<u64> {
    let sum = key.mont_sum(a, b);
    let k = key.n.len();
    let mut less = Vec::with_capacity(k);
    let mut borrow = 0u64;
    for (&s, &n) in sum.iter().zip(&key.n) {
        let difference = u128::from(s).wrapping_sub(u128::from(n)).wrapping_sub(u128::from(borrow));
        less.push(difference as u64);
        borrow = (difference >> 64) as u64 & 1;
    }
    // The sum was below n already if the subtraction borrowed and the limb above it is 0 (it is 0 or 1).
    let below = 0u64.wrapping_sub(borrow & (sum[k] ^ 1));
    less.iter().zip(&sum).map(|(&l, &s)| (s & below) | (l & !below)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MESSAGE: &[u8] = b"a message that the test signs";

    fn hex(text: &str) -> Vec<u8> {
        (0..text.len() / 2).map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap()).collect()
    }

    /// The lines of `rsa_sign.txt` in their words, without its comments.
    fn made() -> Vec<Vec<&'static str>> {
        let text = include_str!("testdata/rsa_sign.txt");
        text.lines().filter(|line| !line.starts_with('#')).map(|line| line.split(' ').collect()).collect()
    }

    /// The modulus, the exponent and the private exponent of the first key.
    fn parts() -> [Vec<u8>; 3] {
        let first = &made()[0];
        [hex(first[2]), hex(first[3]), hex(first[4])]
    }

    #[test]
    fn signatures_are_those_of_openssl() {
        let mut key = None;
        let mut checked = 0;
        for words in made() {
            if let ["key", bits, n, e, d] = words[..] {
                let made = PrivateKey::from_components(&hex(n), &hex(e), &hex(d)).unwrap();
                assert_eq!(made.public_key().bits(), bits.parse::<usize>().unwrap());
                key = Some(made);
                continue;
            }
            let hash = match words[1] {
                "sha256" => Hash::Sha256,
                "sha384" => Hash::Sha384,
                _ => Hash::Sha512,
            };
            assert_eq!(key.as_ref().unwrap().sign_pkcs1_v15(hash, MESSAGE), Ok(hex(words[2])), "{}", words[1]);
            checked += 1;
        }
        assert_eq!(checked, 12);
    }

    #[test]
    fn a_key_whose_parts_do_not_fit_is_refused() {
        let [n, e, d] = parts();
        let refused = |n: &[u8], e: &[u8], d: &[u8]| {
            assert_eq!(PrivateKey::from_components(n, e, d).err(), Some(Error::InvalidKey));
        };
        let mut other = d.clone();
        *other.last_mut().unwrap() ^= 2;
        refused(&n, &e, &other);
        refused(&n, &[3], &d);
        refused(&n, &e, &[]);
        refused(&n, &e, &[1]);
        refused(&n, &e, &[vec![0; n.len() + 1 - d.len()], d.clone()].concat());
        refused(&n[1..], &e, &d);
        // Zero bytes in front, up to the length of the modulus, are the same number.
        assert!(PrivateKey::from_components(&n, &e, &[vec![0; n.len() - d.len()], d].concat()).is_ok());
    }

    #[test]
    fn a_wrong_signature_is_never_given_out() {
        let [n, e, d] = parts();
        let mut key = PrivateKey::from_components(&n, &e, &d).unwrap();
        key.d[3] ^= 1 << 17; // as a fault in memory would
        assert_eq!(key.sign_pkcs1_v15(Hash::Sha256, MESSAGE), Err(Error::VerificationFailed));
    }

    #[test]
    fn the_product_is_that_of_the_verifier_also_for_moduli_close_to_a_power_of_two() {
        // Just below 2^2048 the sum before the last subtraction often needs the limb above, and
        // just above 2^2047 it is often below n already.
        let mut low = vec![0u8; 256];
        (low[0], low[255]) = (0x80, 0x01);
        let mut x: u64 = 0x2545_F491_4F6C_DD1D;
        for modulus in [vec![0xFFu8; 256], low, parts()[0].clone()] {
            let key = PublicKey::from_components(&modulus, &[1, 0, 1]).unwrap();
            for _ in 0..8 {
                let mut base: Vec<u64> = (0..key.n.len())
                    .map(|_| {
                        x ^= x << 13;
                        x ^= x >> 7;
                        x ^= x << 17;
                        x
                    })
                    .collect();
                *base.last_mut().unwrap() >>= 1; // below every one of the three
                let mut d = vec![0u64; key.n.len()];
                d[0] = 65537;
                assert_eq!(power(&key, &base, &d), key.pow_e(&base));
            }
        }
    }

    #[test]
    fn the_private_exponent_is_never_printed() {
        let [n, e, d] = parts();
        let key = PrivateKey::from_components(&n, &e, &d).unwrap();
        let printed = format!("{key:?} {key:#?}");
        assert!(printed.contains("[redacted]"));
        for limb in &key.d {
            assert!(!printed.contains(&limb.to_string()), "{printed}");
        }
    }
}
