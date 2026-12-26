//! ECDSA on P-256 with SHA-256: signing, and verifying, for the `CertificateVerify`
//! message of TLS 1.3 (signature scheme `ecdsa_secp256r1_sha256`, 0x0403; RFC 9846
//! section 4.2.3). The curve is NIST P-256 (FIPS 186-5 appendix D.1.2.3, SEC 2
//! `secp256r1`), the signature is FIPS 186-5 section 6.4.1, the verification is
//! section 6.4.2, and the nonce is RFC 6979 section 3.2.
//!
//! # The interface
//!
//! * [`SigningKey::from_bytes`]`(&[u8; 32])` takes the private key `d` as 32
//!   big-endian bytes and **refuses 0 and every value from `n` up** (the order of
//!   the group), as [`Error::KeyOutOfRange`]. A key has to be in `1..n`.
//! * [`SigningKey::public_key`] is `d * G` as the 65 bytes of SEC 1 section
//!   2.3.3: `0x04`, then `x` and `y` as 32 bytes each.
//! * [`SigningKey::sign`]`(message)` hashes the message with SHA-256 and signs the
//!   hash. The [`Signature`] has two forms: [`Signature::to_bytes`], the 64 bytes
//!   `r || s` (IEEE P1363 and RFC 6979 style), and [`Signature::to_der`], the DER
//!   `ECDSA-Sig-Value` that TLS wants. The DER form is minimal: no integer has a
//!   leading zero byte unless the next byte has its top bit set. So it has 72
//!   bytes when both numbers are 32 bytes with the top bit set, and one byte less
//!   for each number whose first byte is below 0x80 or zero (8 bytes at least).
//! * **`s` is not normalized.** `s` is whatever FIPS 186-5 section 6.4.1 gives,
//!   in `1..n`, and may be above `n / 2`. Why: neither FIPS 186-5 nor RFC 9846
//!   section 4.2.3 (which only says "DER-encoded `ECDSA-Sig-Value`") asks for a
//!   "low s". That rule is Bitcoin's and Ethereum's, made against transaction
//!   malleability, and a TLS signature is not an identifier of anything: it
//!   covers a fresh transcript hash and is checked once. The verifier accepts
//!   `s` and `n - s` alike, as it has to, since other implementations do not
//!   normalize either, and the first vector of RFC 6979 A.2.5 has `s` above
//!   `n / 2`. Normalizing would be one more step that changes a vector from the
//!   RFC, and would gain nothing here.
//! * [`VerifyingKey::from_bytes`]`(&[u8])` reads the 65 bytes `04 || x || y` and
//!   **refuses** any other length or first byte (compressed forms and the point at
//!   infinity too), a coordinate that is `p` or more, and a point that is not on the
//!   curve `y^2 = x^3 - 3x + b`, as [`Error::InvalidPublicKey`]. The group has prime
//!   order and cofactor 1, so a point on the curve is in the group and no further
//!   check is needed (SEC 1 section 3.2.2.1, FIPS 186-5 appendix A.4).
//! * [`Signature::from_bytes`]`(&[u8; 64])` and [`Signature::from_der`]`(&[u8])` read a
//!   signature. They **refuse** an `r` or `s` that is 0 or at least `n`
//!   ([`Error::ScalarOutOfRange`]), and the DER reader refuses everything that is
//!   not the one shortest encoding ([`Error::InvalidEncoding`]): another tag, a
//!   length that is not the exact length (one byte only: the longest form is 72
//!   bytes), an integer that is empty, negative, has a needless leading zero byte or
//!   more than 32 digits, and any byte after the sequence.
//! * [`VerifyingKey::verify`]`(message, &signature)` hashes with SHA-256 and checks as
//!   FIPS 186-5 section 6.4.2 does, as `Ok(())` or [`Error::VerificationFailed`]. **It
//!   branches on everything**: the key, the message and the signature are public, so
//!   nothing in it needs to take the same time for every value. (The multiplications
//!   are the same code as in signing and happen to be constant-time anyway.) It must
//!   not be used with a secret, and it is not a way to test a secret for equality.
//! * Reading a private key from PEM or DER is not here (step 8 of
//!   `rfcs/0398-https.md`). Compressed points and P-384 are not here either.
//!
//! # The nonce: deterministic, RFC 6979
//!
//! An ECDSA signature needs a number `k` that is secret and never repeats. A
//! repeated `k`, or a `k` that is partly guessable, gives the private key away.
//! This code does not take `k` from a random source. It derives it by HMAC from
//! the private key and the hash of the message, as RFC 6979 section 3.2 says, so
//! a broken or missing random source cannot leak the key, and the whole signature
//! is a function of the key and the message, which can be tested with vectors.
//!
//! RFC 6979 section 3.6 allows a variant: add 32 fresh random bytes `k'` to the
//! input of the first two HMACs ("hedged"). That helps against an attacker who
//! can make the machine sign the **same** message again and again, with a
//! deliberate fault or by measuring power: deterministic signing gives them the same
//! computation each time. It still stays safe when the random source is dead (then it is
//! the deterministic version). A TLS server does not sign the same message twice:
//! the signed text holds the transcript hash, which covers the 32 random bytes of the
//! ClientHello and of the ServerHello and both key shares, and the server makes its
//! own random bytes and key share fresh for every connection. So the argument for hedging is weak here
//! and the argument for the deterministic nonce (no dependency on the random
//! source at signing time, the RFC's vectors apply, nothing to get wrong) is
//! strong. **The TLS server should use this deterministic version.** The hedged one
//! is the same code with one more `update` call per HMAC if the threat model ever
//! includes fault attacks; the code here is only the deterministic one.
//!
//! The retry loop of RFC 6979 section 3.2 step h is here: a candidate that is 0 or
//! at least `n` is dropped and the next one is made by `K = HMAC(K, V || 0x00)`,
//! `V = HMAC(K, V)`; so is a candidate that gives `r = 0` or `s = 0`. This is
//! also why the nonce is *not* reduced mod `n` (that would make small values more
//! likely). The branches of that loop are taken with a probability of about `2^-32`
//! (a candidate of `n` or more) and `2^-256`, and say only that a candidate was
//! rejected, which is public in the RFC's design.
//!
//! # The group: complete formulas
//!
//! A point is `(X : Y : Z)`, meaning `x = X/Z`, `y = Y/Z` (homogeneous
//! projective), and the point at infinity is `(0 : 1 : 0)`. Addition is
//! Algorithm 4 and doubling is Algorithm 6 of Renes, Costello and Batina,
//! "Complete addition formulas for prime order elliptic curves" (Eurocrypt 2016,
//! ePrint 2015/1060), the versions for `a = -3`. They are **complete**: correct for
//! every pair of points of the curve, including `P + P`, `P + (-P)` and the point at
//! infinity (this holds because the group has odd order, `n` is prime and the
//! cofactor is 1). So no case depends on the secret and there is no branch to
//! choose among them: one fixed list of field operations (the paper counts, for an
//! addition, 12 multiplications and 2 by `b`, and for a doubling 8 multiplications, 3
//! squarings and 2 by `b`; the code does not tell a square from a product, so the
//! test finds 14 and 13 multiplications). A point whose coordinates do not satisfy
//! the curve equation gives meaningless output, so the verifier in the tests
//! checks that.
//!
//! # Multiplying by a secret
//!
//! `k * P` takes `k` in 64 windows of 4 bits, from the top. Each window is 4
//! doublings, then an addition of the table entry `j * P` for the 4 bits `j`. The
//! table of `0P ... 15P` is made first. **All 64 windows run all 4 doublings and
//! the addition, also when the bits are 0** (then the entry is the point at
//! infinity, and the complete formula handles it). The entry is chosen by looking at
//! **all 16** and keeping one with a mask, so no memory address depends on the
//! secret. The test counts the field operations and requires that scalars of every
//! shape cost the same number.
//!
//! # The arithmetic
//!
//! Field arithmetic mod `p = 2^256 - 2^224 + 2^192 + 2^96 - 1` and scalar
//! arithmetic mod `n` are the Montgomery arithmetic of [`crate::mont`], which
//! has the reasons and the bound of every step. In short: one routine for both
//! moduli, four 64-bit limbs, always fully reduced, so a number has one
//! representation and equality is a compare of limbs.
//!
//! # What this is not
//!
//! Plain Rust, **tested and not proved**. No outside review. Constant time **by
//! construction, not checked by machine**: the compiler may turn a mask into a
//! branch (it is allowed to), a 64-bit multiplication takes the same time for any
//! value on current x86-64 and 64-bit Arm cores because of the processor, and the
//! tests only count operations. The private key, the nonce, and every
//! intermediate value are not wiped from memory. The tests are in `mod tests`
//! below and the longer comparisons with OpenSSL and Wycheproof are in
//! `stack/crypto/outside.py`.

use crate::hmac::HmacSha256;
use crate::mont::{from_be_bytes, is_zero_mask, lt, select, to_be_bytes, zero_mask, Limbs, Modulus};
use crate::sha2::sha256;

/// Bytes in a private key (and in `r`, `s` and each coordinate).
pub const KEY_LEN: usize = 32;
/// Bytes in a public key: `0x04`, `x`, `y`.
pub const PUBLIC_KEY_LEN: usize = 65;
/// Bytes in the fixed form of a signature: `r || s`.
pub const SIGNATURE_LEN: usize = 64;

/// The field of P-256: `p = 2^256 - 2^224 + 2^192 + 2^96 - 1`. `p0 = -1 mod 2^64`, so
/// `n0 = 1`.
pub(crate) const FIELD: Modulus = Modulus::new(
    [0xffff_ffff_ffff_ffff, 0x0000_0000_ffff_ffff, 0, 0xffff_ffff_0000_0001],
    1,
);
/// The order `n` of the group.
pub(crate) const ORDER: Modulus = Modulus::new(
    [
        0xf3b9_cac2_fc63_2551,
        0xbce6_faad_a717_9e84,
        0xffff_ffff_ffff_ffff,
        0xffff_ffff_0000_0000,
    ],
    0xccd1_c8aa_ee00_bc4f,
);

/// Why a key or a signature was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The private key is 0, or `n` or more. It has to be in `1..n`.
    KeyOutOfRange,
    /// The public key is not 65 bytes `04 || x || y` of a point of the curve.
    InvalidPublicKey,
    /// The signature is not the strict DER `ECDSA-Sig-Value` (see the module doc).
    InvalidEncoding,
    /// `r` or `s` is 0, or `n` or more.
    ScalarOutOfRange,
    /// The signature is well formed and does not match the key and the message.
    VerificationFailed,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Error::KeyOutOfRange => "the P-256 private key is 0 or not below the group order",
            Error::InvalidPublicKey => "the P-256 public key is not a point of the curve in the form 04 || x || y",
            Error::InvalidEncoding => "the ECDSA signature is not a strict DER ECDSA-Sig-Value",
            Error::ScalarOutOfRange => "r or s of the ECDSA signature is 0 or not below the group order",
            Error::VerificationFailed => "the ECDSA signature does not match",
        })
    }
}

impl std::error::Error for Error {}

// Counts the field operations of the current thread, so that a test can show that
// the sequence does not depend on the secret. Compiled only for tests.
#[cfg(test)]
thread_local! {
    pub(crate) static OPS: std::cell::Cell<[u64; 3]> = const { std::cell::Cell::new([0; 3]) };
}

/// Counts one operation of kind 0 (add), 1 (sub) or 2 (mul) in a test build.
#[cfg(test)]
fn count(kind: usize) {
    OPS.with(|ops| {
        let mut v = ops.get();
        v[kind] += 1;
        ops.set(v);
    });
}
#[cfg(not(test))]
fn count(_kind: usize) {}

/// A number mod `p`, in Montgomery form (see `mont`): always below `p`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fe(pub(crate) Limbs);

impl Fe {
    const ZERO: Fe = Fe([0; 4]);
    pub(crate) const ONE: Fe = Fe(FIELD.one);

    /// The number `x < 2^256` (any value is reduced).
    pub(crate) const fn new(x: Limbs) -> Fe {
        Fe(FIELD.to_mont(&x))
    }

    /// The number as limbs, below `p`.
    pub(crate) fn to_limbs(self) -> Limbs {
        FIELD.from_mont(&self.0)
    }

    fn is_zero(self) -> bool {
        is_zero_mask(&self.0) != 0
    }

    /// `1/self`, or 0 for 0.
    pub(crate) fn invert(self) -> Fe {
        count(2); // as one operation; the squarings inside are the same for every value
        Fe(FIELD.inv(&self.0))
    }
}

impl std::ops::Add for Fe {
    type Output = Fe;
    fn add(self, o: Fe) -> Fe {
        count(0);
        Fe(FIELD.add(&self.0, &o.0))
    }
}

impl std::ops::Sub for Fe {
    type Output = Fe;
    fn sub(self, o: Fe) -> Fe {
        count(1);
        Fe(FIELD.sub(&self.0, &o.0))
    }
}

impl std::ops::Mul for Fe {
    type Output = Fe;
    fn mul(self, o: Fe) -> Fe {
        count(2);
        Fe(FIELD.mul(&self.0, &o.0))
    }
}

/// The curve constant `b` of `y^2 = x^3 - 3x + b` (FIPS 186-5 D.1.2.3).
pub(crate) const B: Fe = Fe::new([
    0x3bce_3c3e_27d2_604b,
    0x651d_06b0_cc53_b0f6,
    0xb3eb_bd55_7698_86bc,
    0x5ac6_35d8_aa3a_93e7,
]);

/// A point of the curve, `(X : Y : Z)`; see the module doc.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Point {
    pub(crate) x: Fe,
    pub(crate) y: Fe,
    pub(crate) z: Fe,
}

impl Point {
    /// The point at infinity, `(0 : 1 : 0)`.
    pub(crate) const IDENTITY: Point = Point {
        x: Fe::ZERO,
        y: Fe::ONE,
        z: Fe::ZERO,
    };

    /// The base point `G` of FIPS 186-5 D.1.2.3.
    pub(crate) const GENERATOR: Point = Point {
        x: Fe::new([
            0xf4a1_3945_d898_c296,
            0x7703_7d81_2deb_33a0,
            0xf8bc_e6e5_63a4_40f2,
            0x6b17_d1f2_e12c_4247,
        ]),
        y: Fe::new([
            0xcbb6_4068_37bf_51f5,
            0x2bce_3357_6b31_5ece,
            0x8ee7_eb4a_7c0f_9e16,
            0x4fe3_42e2_fe1a_7f9b,
        ]),
        z: Fe::ONE,
    };

    /// `self + o`: Algorithm 4 of Renes, Costello and Batina for `a = -3`. The
    /// numbering of the steps is the paper's.
    pub(crate) fn add(&self, o: &Point) -> Point {
        let (x1, y1, z1) = (self.x, self.y, self.z);
        let (x2, y2, z2) = (o.x, o.y, o.z);
        let mut t0 = x1 * x2; // 1
        let mut t1 = y1 * y2; // 2
        let mut t2 = z1 * z2; // 3
        let mut t3 = x1 + y1; // 4
        let mut t4 = x2 + y2; // 5
        t3 = t3 * t4; // 6
        t4 = t0 + t1; // 7
        t3 = t3 - t4; // 8
        t4 = y1 + z1; // 9
        let mut x3 = y2 + z2; // 10
        t4 = t4 * x3; // 11
        x3 = t1 + t2; // 12
        t4 = t4 - x3; // 13
        x3 = x1 + z1; // 14
        let mut y3 = x2 + z2; // 15
        x3 = x3 * y3; // 16
        y3 = t0 + t2; // 17
        y3 = x3 - y3; // 18
        let mut z3 = B * t2; // 19
        x3 = y3 - z3; // 20
        z3 = x3 + x3; // 21
        x3 = x3 + z3; // 22
        z3 = t1 - x3; // 23
        x3 = t1 + x3; // 24
        y3 = B * y3; // 25
        t1 = t2 + t2; // 26
        t2 = t1 + t2; // 27
        y3 = y3 - t2; // 28
        y3 = y3 - t0; // 29
        t1 = y3 + y3; // 30
        y3 = t1 + y3; // 31
        t1 = t0 + t0; // 32
        t0 = t1 + t0; // 33
        t0 = t0 - t2; // 34
        t1 = t4 * y3; // 35
        t2 = t0 * y3; // 36
        y3 = x3 * z3; // 37
        y3 = y3 + t2; // 38
        x3 = t3 * x3; // 39
        x3 = x3 - t1; // 40
        z3 = t4 * z3; // 41
        t1 = t3 * t0; // 42
        z3 = z3 + t1; // 43
        Point { x: x3, y: y3, z: z3 }
    }

    /// `2 * self`: Algorithm 6 of Renes, Costello and Batina for `a = -3`.
    pub(crate) fn double(&self) -> Point {
        let (x, y, z) = (self.x, self.y, self.z);
        let mut t0 = x * x; // 1
        let t1 = y * y; // 2
        let mut t2 = z * z; // 3
        let mut t3 = x * y; // 4
        t3 = t3 + t3; // 5
        let mut z3 = x * z; // 6
        z3 = z3 + z3; // 7
        let mut y3 = B * t2; // 8
        y3 = y3 - z3; // 9
        let mut x3 = y3 + y3; // 10
        y3 = x3 + y3; // 11
        x3 = t1 - y3; // 12
        y3 = t1 + y3; // 13
        y3 = x3 * y3; // 14
        x3 = x3 * t3; // 15
        t3 = t2 + t2; // 16
        t2 = t2 + t3; // 17
        z3 = B * z3; // 18
        z3 = z3 - t2; // 19
        z3 = z3 - t0; // 20
        t3 = z3 + z3; // 21
        z3 = z3 + t3; // 22
        t3 = t0 + t0; // 23
        t0 = t3 + t0; // 24
        t0 = t0 - t2; // 25
        t0 = t0 * z3; // 26
        y3 = y3 + t0; // 27
        t0 = y * z; // 28
        t0 = t0 + t0; // 29
        z3 = t0 * z3; // 30
        x3 = x3 - z3; // 31
        z3 = t0 * t1; // 32
        z3 = z3 + z3; // 33
        z3 = z3 + z3; // 34
        Point { x: x3, y: y3, z: z3 }
    }

    /// `-self`.
    #[cfg(test)]
    fn neg(&self) -> Point {
        Point {
            x: self.x,
            y: Fe(FIELD.neg(&self.y.0)),
            z: self.z,
        }
    }

    /// `a` where `m` is all ones, `b` where it is all zeros.
    fn select(m: u64, a: &Point, b: &Point) -> Point {
        Point {
            x: Fe(select(m, &a.x.0, &b.x.0)),
            y: Fe(select(m, &a.y.0, &b.y.0)),
            z: Fe(select(m, &a.z.0, &b.z.0)),
        }
    }

    /// The entry `table[index]`, reading all 16 entries and keeping one by a mask.
    pub(crate) fn lookup(table: &[Point; 16], index: u64) -> Point {
        let mut out = Point::IDENTITY;
        for (i, entry) in table.iter().enumerate() {
            out = Point::select(zero_mask(i as u64 ^ index), entry, &out);
        }
        out
    }

    /// `k * self` for any `k < 2^256`: the windows of the module doc.
    fn mul(&self, k: &Limbs) -> Point {
        let mut table = [Point::IDENTITY; 16];
        table[1] = *self;
        for i in 2..16 {
            table[i] = table[i - 1].add(self);
        }
        let mut acc = Point::IDENTITY;
        for window in (0..64).rev() {
            for _ in 0..4 {
                acc = acc.double();
            }
            let bits = (k[window / 16] >> (4 * (window % 16))) & 15;
            acc = acc.add(&Point::lookup(&table, bits));
        }
        acc
    }

    /// True for the point at infinity (`Z = 0`).
    pub(crate) fn is_identity(&self) -> bool {
        self.z.is_zero()
    }

    /// `(x, y)` with `x = X/Z` and `y = Y/Z`. For the point at infinity this is
    /// `(0, 0)`, which is not a point of the curve: check `is_identity` first
    /// when that can happen.
    pub(crate) fn to_affine(&self) -> (Fe, Fe) {
        let zi = self.z.invert();
        (self.x * zi, self.y * zi)
    }
}

/// `x mod n` for the x-coordinate of a point, `x < p`. Since `n < p < 2n`, one
/// subtraction is enough, and it is done with a mask.
fn x_to_scalar(x: &Limbs) -> Limbs {
    ORDER.reduce_once(x)
}

/// The private key of an ECDSA signer on P-256: a number `d` in `1..n`.
#[derive(Clone)]
pub struct SigningKey {
    d: Limbs,
}

impl std::fmt::Debug for SigningKey {
    /// Never prints the key.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SigningKey(..)")
    }
}

impl SigningKey {
    /// The key `d` from 32 big-endian bytes, or [`Error::KeyOutOfRange`] if `d` is 0
    /// or at least `n`.
    pub fn from_bytes(bytes: &[u8; KEY_LEN]) -> Result<SigningKey, Error> {
        let d = from_be_bytes(bytes);
        if is_zero_mask(&d) != 0 || lt(&d, &ORDER.m) == 0 {
            return Err(Error::KeyOutOfRange);
        }
        Ok(SigningKey { d })
    }

    /// The public key `d * G`: `0x04 || x || y`.
    pub fn public_key(&self) -> [u8; PUBLIC_KEY_LEN] {
        self.verifying_key().to_bytes()
    }

    /// The public key `d * G`, ready to verify with. It is a point of the curve and not
    /// the point at infinity, since `d` is in `1..n`.
    pub fn verifying_key(&self) -> VerifyingKey {
        let (x, y) = Point::GENERATOR.mul(&self.d).to_affine();
        VerifyingKey { x, y }
    }

    /// Signs `message` (hashed with SHA-256), with the nonce of RFC 6979. The same
    /// key and message always give the same signature.
    pub fn sign(&self, message: &[u8]) -> Signature {
        self.sign_digest(&sha256(message))
    }

    /// Signs the hash `h1` as `sign` does.
    fn sign_digest(&self, h1: &[u8; 32]) -> Signature {
        // z = bits2int(h1) mod n. (bits2int is the identity: the hash has the
        // 256 bits of n.) RFC 6979 uses the reduced value, bits2octets(h1), in the
        // nonce too, so the nonce and the signature see the same number.
        let z = ORDER.reduce_once(&from_be_bytes(h1));
        let mut nonces = NonceGen::new(&to_be_bytes(&self.d), &to_be_bytes(&z));
        sign_with(&self.d, &z, || nonces.next())
    }
}

/// FIPS 186-5 section 6.4.1 for the private key `d`, the reduced hash `z` and
/// the candidates `next()` for `k`, tried in order until one gives a signature.
/// Takes the candidates as a function so that a test can supply bad ones.
fn sign_with(d: &Limbs, z: &Limbs, mut next: impl FnMut() -> [u8; 32]) -> Signature {
    let n = &ORDER;
    loop {
        let k = from_be_bytes(&next());
        // RFC 6979 3.2 h.3: compare with n, never reduce. A rejected candidate says
        // nothing about d (see the module doc).
        if is_zero_mask(&k) != 0 || lt(&k, &n.m) == 0 {
            continue;
        }
        let (x, _) = Point::GENERATOR.mul(&k).to_affine();
        let r = x_to_scalar(&x.to_limbs());
        if is_zero_mask(&r) != 0 {
            continue;
        }
        // s = k^-1 (z + r d) mod n, in Montgomery form.
        let (dm, zm, rm) = (n.to_mont(d), n.to_mont(z), n.to_mont(&r));
        let k_inverse = n.inv(&n.to_mont(&k));
        let s = n.from_mont(&n.mul(&k_inverse, &n.add(&zm, &n.mul(&rm, &dm))));
        if is_zero_mask(&s) != 0 {
            continue;
        }
        return Signature {
            r: to_be_bytes(&r),
            s: to_be_bytes(&s),
        };
    }
}

/// The nonce generator of RFC 6979 section 3.2 for SHA-256 and P-256 (`qlen = hlen
/// = 256`, so one HMAC output is one candidate).
struct NonceGen {
    k: [u8; 32],
    v: [u8; 32],
    /// False until the first candidate has been handed out.
    started: bool,
}

/// `HMAC-SHA-256` under `key` of the parts one after the other.
fn hmac(key: &[u8; 32], parts: &[&[u8]]) -> [u8; 32] {
    let mut mac = HmacSha256::new(key);
    for part in parts {
        mac.update(part);
    }
    mac.finish()
}

impl NonceGen {
    /// Steps b to g, for the private key `x` and `bits2octets(h1)` as 32 bytes each.
    fn new(x: &[u8; 32], h1: &[u8; 32]) -> NonceGen {
        let mut v = [0x01u8; 32]; // b
        let mut k = [0x00u8; 32]; // c
        k = hmac(&k, &[&v, &[0x00], x, h1]); // d
        v = hmac(&k, &[&v]); // e
        k = hmac(&k, &[&v, &[0x01], x, h1]); // f
        v = hmac(&k, &[&v]); // g
        NonceGen { k, v, started: false }
    }

    /// The next candidate for `k`. The first call is step h with `T = V`; each
    /// later call first does what the RFC does after a rejected candidate.
    fn next(&mut self) -> [u8; 32] {
        if self.started {
            self.k = hmac(&self.k, &[&self.v, &[0x00]]);
            self.v = hmac(&self.k, &[&self.v]);
        }
        self.started = true;
        self.v = hmac(&self.k, &[&self.v]);
        self.v
    }
}

/// The public key of an ECDSA signer on P-256: a point of the curve, not the point at
/// infinity. Everything about it is public.
#[derive(Clone, Copy, Debug)]
pub struct VerifyingKey {
    x: Fe,
    y: Fe,
}

impl PartialEq for VerifyingKey {
    fn eq(&self, other: &VerifyingKey) -> bool {
        self.x.0 == other.x.0 && self.y.0 == other.y.0
    }
}

impl Eq for VerifyingKey {}

impl VerifyingKey {
    /// Reads `04 || x || y`, or [`Error::InvalidPublicKey`]: see the module doc for what
    /// is refused.
    pub fn from_bytes(bytes: &[u8]) -> Result<VerifyingKey, Error> {
        if bytes.len() != PUBLIC_KEY_LEN || bytes[0] != 4 {
            return Err(Error::InvalidPublicKey);
        }
        let (mut xb, mut yb) = ([0u8; 32], [0u8; 32]);
        xb.copy_from_slice(&bytes[1..33]);
        yb.copy_from_slice(&bytes[33..]);
        let (x, y) = (from_be_bytes(&xb), from_be_bytes(&yb));
        // A coordinate is a canonical number below p: no other spelling of a point.
        if lt(&x, &FIELD.m) == 0 || lt(&y, &FIELD.m) == 0 {
            return Err(Error::InvalidPublicKey);
        }
        let (x, y) = (Fe::new(x), Fe::new(y));
        // y^2 = x^3 - 3x + b
        let rhs = x * x * x - (x + x + x) + B;
        if (y * y).0 != rhs.0 {
            return Err(Error::InvalidPublicKey);
        }
        Ok(VerifyingKey { x, y })
    }

    /// The 65 bytes `04 || x || y`.
    pub fn to_bytes(&self) -> [u8; PUBLIC_KEY_LEN] {
        let mut out = [0u8; PUBLIC_KEY_LEN];
        out[0] = 4;
        out[1..33].copy_from_slice(&to_be_bytes(&self.x.to_limbs()));
        out[33..].copy_from_slice(&to_be_bytes(&self.y.to_limbs()));
        out
    }

    /// Checks `signature` on `message` (hashed with SHA-256): `Ok(())`, or
    /// [`Error::VerificationFailed`]. It does not matter whether `s` is high or low.
    pub fn verify(&self, message: &[u8], signature: &Signature) -> Result<(), Error> {
        self.verify_digest(&sha256(message), signature)
    }

    /// FIPS 186-5 section 6.4.2 for the hash `h1` of the message. `r` and `s` are in
    /// `1..n` already (that is what a [`Signature`] is). With `w = 1/s`, `u1 = z w` and
    /// `u2 = r w` (mod `n`, `z` the hash as a number), the point `u1 G + u2 Q` has to be
    /// a finite point whose `x` mod `n` is `r`. `to_mont` reduces `z` mod `n` (a hash
    /// from `n` up is the same number as its remainder), so there is no step for that here.
    fn verify_digest(&self, h1: &[u8; 32], signature: &Signature) -> Result<(), Error> {
        let m = &ORDER;
        let (r, s) = (from_be_bytes(&signature.r), from_be_bytes(&signature.s));
        let z = from_be_bytes(h1);
        let w = m.inv(&m.to_mont(&s));
        let u1 = m.from_mont(&m.mul(&m.to_mont(&z), &w));
        let u2 = m.from_mont(&m.mul(&m.to_mont(&r), &w));
        let q = Point {
            x: self.x,
            y: self.y,
            z: Fe::ONE,
        };
        let point = Point::GENERATOR.mul(&u1).add(&q.mul(&u2));
        if point.is_identity() {
            return Err(Error::VerificationFailed);
        }
        let (x, _) = point.to_affine();
        if x_to_scalar(&x.to_limbs()) == r {
            Ok(())
        } else {
            Err(Error::VerificationFailed)
        }
    }
}

/// An ECDSA signature: `r` and `s`, 32 bytes each, both in `1..n`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Signature {
    r: [u8; 32],
    s: [u8; 32],
}

impl Signature {
    /// `r` as 32 big-endian bytes.
    pub fn r(&self) -> [u8; 32] {
        self.r
    }

    /// `s` as 32 big-endian bytes.
    pub fn s(&self) -> [u8; 32] {
        self.s
    }

    /// The fixed form: `r || s`, 64 bytes.
    pub fn to_bytes(&self) -> [u8; SIGNATURE_LEN] {
        let mut out = [0u8; SIGNATURE_LEN];
        out[..32].copy_from_slice(&self.r);
        out[32..].copy_from_slice(&self.s);
        out
    }

    /// The DER form, `ECDSA-Sig-Value ::= SEQUENCE { r INTEGER, s INTEGER }`
    /// (RFC 9846 section 4.2.3, RFC 3279 section 2.2.3), 8 to 72 bytes.
    pub fn to_der(&self) -> Vec<u8> {
        der_signature(&self.r, &self.s)
    }

    /// Reads the fixed form `r || s`. [`Error::ScalarOutOfRange`] if `r` or `s` is 0 or
    /// at least `n`.
    pub fn from_bytes(bytes: &[u8; SIGNATURE_LEN]) -> Result<Signature, Error> {
        let (mut r, mut s) = ([0u8; 32], [0u8; 32]);
        r.copy_from_slice(&bytes[..32]);
        s.copy_from_slice(&bytes[32..]);
        for scalar in [&r, &s] {
            let v = from_be_bytes(scalar);
            if is_zero_mask(&v) != 0 || lt(&v, &ORDER.m) == 0 {
                return Err(Error::ScalarOutOfRange);
            }
        }
        Ok(Signature { r, s })
    }

    /// Reads the DER form, and nothing but the one shortest encoding of it:
    /// [`Error::InvalidEncoding`] otherwise, [`Error::ScalarOutOfRange`] for an `r` or `s`
    /// that is 0 or at least `n`.
    pub fn from_der(der: &[u8]) -> Result<Signature, Error> {
        let (r, s) = parse_der(der)?;
        let mut both = [0u8; SIGNATURE_LEN];
        both[..32].copy_from_slice(&r);
        both[32..].copy_from_slice(&s);
        Signature::from_bytes(&both)
    }
}

/// One DER INTEGER of `der` at `*pos`, as 32 big-endian bytes: tag 2, a length of one
/// byte that is not 0 and fits in the input, a non-negative value in the shortest form
/// (no leading zero byte unless the next byte has its top bit set), and at most 32
/// digits (so a length of 34 or more is refused by the count of digits).
/// `*pos` moves behind it. The value 0 is the one byte `00` and is read as 0 (the
/// range check of the caller refuses it).
fn parse_der_integer(der: &[u8], pos: &mut usize) -> Result<[u8; 32], Error> {
    if der.get(*pos) != Some(&0x02) {
        return Err(Error::InvalidEncoding);
    }
    let len = match der.get(*pos + 1) {
        Some(&len) if len >= 1 => usize::from(len),
        _ => return Err(Error::InvalidEncoding),
    };
    let body = match der.get(*pos + 2..*pos + 2 + len) {
        Some(body) => body,
        None => return Err(Error::InvalidEncoding),
    };
    *pos += 2 + len;
    if body[0] >= 0x80 {
        return Err(Error::InvalidEncoding); // negative
    }
    if body[0] == 0 && len > 1 && body[1] < 0x80 {
        return Err(Error::InvalidEncoding); // a needless zero byte
    }
    let digits = if body[0] == 0 { &body[1..] } else { body };
    if digits.len() > 32 {
        return Err(Error::InvalidEncoding);
    }
    let mut out = [0u8; 32];
    out[32 - digits.len()..].copy_from_slice(digits);
    Ok(out)
}

/// `SEQUENCE { INTEGER r, INTEGER s }`, strict DER: tag 0x30, one length byte that is
/// exactly the rest of the input, the two integers of `parse_der_integer`, no byte
/// after them. (`r` and `s` are not range-checked here.) The long form of a length
/// (a first byte of 0x80 or more) needs no check of its own: two integers have at most
/// 70 bytes, so a length from 0x80 up can never be filled by them and ends in
/// the check for a byte after the integers.
fn parse_der(der: &[u8]) -> Result<([u8; 32], [u8; 32]), Error> {
    if der.len() < 2 || der[0] != 0x30 || usize::from(der[1]) != der.len() - 2 {
        return Err(Error::InvalidEncoding);
    }
    let mut pos = 2;
    let r = parse_der_integer(der, &mut pos)?;
    let s = parse_der_integer(der, &mut pos)?;
    if pos != der.len() {
        return Err(Error::InvalidEncoding);
    }
    Ok((r, s))
}

/// One DER INTEGER for the non-negative number `x`: the shortest form, so the
/// leading zero bytes are dropped (at least one byte stays), and a zero byte is put
/// in front if the top bit of the first byte is set, since the number would
/// otherwise read as negative.
fn der_integer(out: &mut Vec<u8>, x: &[u8; 32]) {
    let first = x.iter().position(|&b| b != 0).unwrap_or(31);
    let body = &x[first..];
    let pad = body[0] >= 0x80;
    out.push(0x02);
    out.push((body.len() + usize::from(pad)) as u8);
    if pad {
        out.push(0);
    }
    out.extend_from_slice(body);
}

/// `SEQUENCE { INTEGER r, INTEGER s }`. At most `2 * 35` bytes inside, so the
/// length is one byte.
fn der_signature(r: &[u8; 32], s: &[u8; 32]) -> Vec<u8> {
    let mut inner = Vec::with_capacity(70);
    der_integer(&mut inner, r);
    der_integer(&mut inner, s);
    let mut out = Vec::with_capacity(2 + inner.len());
    out.push(0x30);
    out.push(inner.len() as u8);
    out.extend_from_slice(&inner);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rfc8439_vectors::{arr, unhex};
    use crate::testbig::*;

    const P_HEX: &str = "ffffffff00000001000000000000000000000000ffffffffffffffffffffffff";
    const N_HEX: &str = "ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551";
    const B_HEX: &str = "5ac635d8aa3a93e7b3ebbd55769886bc651d06b0cc53b0f63bce3c3e27d2604b";
    const GX_HEX: &str = "6b17d1f2e12c4247f8bce6e563a440f277037d812deb33a0f4a13945d898c296";
    const GY_HEX: &str = "4fe342e2fe1a7f9b8ee7eb4a7c0f9e162bce33576b315ececbb6406837bf51f5";

    /// RFC 6979 appendix A.2.5: the key pair.
    const A25_X: &str = "c9afa9d845ba75166b5c215767b1d6934e50c3db36e89b127b8a622b120f6721";
    const A25_UX: &str = "60fed4ba255a9d31c961eb74c6356d68c049b8923b61fa6ce669622e60f29fb6";
    const A25_UY: &str = "7903fe1008b8bc99a41ae9e95628bc64f2f1b20c2d7e9f5177a3c294d4462299";

    /// A fixed pseudo-random sequence (xorshift64*), so a failure can be repeated.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
        }
        fn bytes(&mut self, n: usize) -> Vec<u8> {
            (0..n).map(|_| self.next() as u8).collect()
        }
        /// A scalar in `1..n`, as limbs.
        fn scalar(&mut self) -> Limbs {
            loop {
                let k = [self.next(), self.next(), self.next(), self.next()];
                // (compared with big numbers, so that a fault in `lt` cannot loop here)
                let value = from_be(&to_be_bytes(&k));
                if !value.is_empty() && cmp(&value, &n()) == std::cmp::Ordering::Less {
                    return k;
                }
            }
        }
        /// Any 256-bit number, often with runs of 0 and 255 bits, the cases where
        /// the windows are all 0 or all 15.
        fn any(&mut self) -> Limbs {
            let mut out = [0u64; 4];
            for limb in out.iter_mut() {
                *limb = match self.next() % 4 {
                    0 => 0,
                    1 => u64::MAX,
                    _ => self.next(),
                };
            }
            out
        }
    }

    fn limbs_big(x: &Big) -> Limbs {
        from_be_bytes(&to_be32(x))
    }
    fn p() -> Big {
        hex(P_HEX)
    }
    fn n() -> Big {
        hex(N_HEX)
    }
    fn fe_big(f: Fe) -> Big {
        from_be(&to_be_bytes(&f.to_limbs()))
    }
    /// The point as affine big numbers, by its own big-number inversion; `None` for infinity.
    fn affine_big(pt: &Point) -> Option<(Big, Big)> {
        let z = fe_big(pt.z);
        if z.is_empty() {
            return None;
        }
        let zi = pow_mod(&z, &sub_big(&p(), &vec![2]), &p());
        Some((mul_mod(&fe_big(pt.x), &zi, &p()), mul_mod(&fe_big(pt.y), &zi, &p())))
    }
    fn sub_mod(a: &Big, b: &Big) -> Big {
        rem(&sub_big(&add_big(a, &p()), b), &p())
    }
    fn add_mod(a: &Big, b: &Big) -> Big {
        rem(&add_big(a, b), &p())
    }
    fn inv_mod(a: &Big) -> Big {
        pow_mod(a, &sub_big(&p(), &vec![2]), &p())
    }
    /// The chord and tangent rule in affine coordinates with big numbers, the
    /// textbook one: nothing in common with the complete formulas.
    fn ref_add(a: &Option<(Big, Big)>, b: &Option<(Big, Big)>) -> Option<(Big, Big)> {
        let (Some((x1, y1)), Some((x2, y2))) = (a, b) else {
            return if a.is_some() { a.clone() } else { b.clone() };
        };
        let lambda = if x1 == x2 {
            if add_mod(y1, y2).is_empty() {
                return None;
            }
            // (3 x^2 - 3) / 2y, as a = -3
            let top = mul_mod(&vec![3], &sub_mod(&mul_mod(x1, x1, &p()), &vec![1]), &p());
            mul_mod(&top, &inv_mod(&mul_mod(&vec![2], y1, &p())), &p())
        } else {
            mul_mod(&sub_mod(y2, y1), &inv_mod(&sub_mod(x2, x1)), &p())
        };
        let x3 = sub_mod(&sub_mod(&mul_mod(&lambda, &lambda, &p()), x1), x2);
        let y3 = sub_mod(&mul_mod(&lambda, &sub_mod(x1, &x3), &p()), y1);
        Some((x3, y3))
    }
    fn on_curve_big(x: &Big, y: &Big) -> bool {
        let rhs = add_mod(
            &sub_mod(&mul_mod(x, &mul_mod(x, x, &p()), &p()), &mul_mod(&vec![3], x, &p())),
            &hex(B_HEX),
        );
        mul_mod(y, y, &p()) == rhs
    }
    /// The same point, whatever the representation: `X1 Z2 = X2 Z1` and `Y1 Z2 = Y2 Z1`.
    fn same_point(a: &Point, b: &Point) -> bool {
        assert!(
            !(a.x.is_zero() && a.y.is_zero() && a.z.is_zero()),
            "(0:0:0) is not a point"
        );
        assert!(
            !(b.x.is_zero() && b.y.is_zero() && b.z.is_zero()),
            "(0:0:0) is not a point"
        );
        (a.x * b.z).0 == (b.x * a.z).0 && (a.y * b.z).0 == (b.y * a.z).0
    }
    /// `k * pt` by the plain left-to-right double and add, over all 256 bits.
    fn mul_simple(pt: &Point, k: &Limbs) -> Point {
        let mut acc = Point::IDENTITY;
        for i in (0..256).rev() {
            acc = acc.double();
            if (k[i / 64] >> (i % 64)) & 1 == 1 {
                acc = acc.add(pt);
            }
        }
        acc
    }
    /// The same point with other coordinates: `(l X : l Y : l Z)`.
    fn rescaled(pt: &Point, l: Fe) -> Point {
        Point {
            x: pt.x * l,
            y: pt.y * l,
            z: pt.z * l,
        }
    }
    fn ops<R>(f: impl FnOnce() -> R) -> ([u64; 3], R) {
        OPS.with(|o| o.set([0; 3]));
        let r = f();
        (OPS.with(|o| o.get()), r)
    }

    // ---- the public verifier, as the tests call it ----

    /// True if the key, the DER signature and the message are all accepted.
    fn verify(public_key: &[u8], msg: &[u8], der: &[u8]) -> bool {
        match (VerifyingKey::from_bytes(public_key), Signature::from_der(der)) {
            (Ok(key), Ok(sig)) => key.verify(msg, &sig).is_ok(),
            _ => false,
        }
    }

    /// The same for `r` and `s` as 32 bytes each (no encoding to read).
    fn verify_rs(public_key: &[u8], msg: &[u8], r: &[u8; 32], s: &[u8; 32]) -> bool {
        let mut both = [0u8; 64];
        both[..32].copy_from_slice(r);
        both[32..].copy_from_slice(s);
        match (VerifyingKey::from_bytes(public_key), Signature::from_bytes(&both)) {
            (Ok(key), Ok(sig)) => key.verify(msg, &sig).is_ok(),
            _ => false,
        }
    }

    fn key(hex: &str) -> SigningKey {
        SigningKey::from_bytes(&arr(hex)).unwrap()
    }

    #[test]
    fn the_constants_are_the_curve_of_fips_186_5() {
        let one = vec![1u32];
        let formula = sub_big(
            &add_big(
                &add_big(&sub_big(&shl(&one, 256), &shl(&one, 224)), &shl(&one, 192)),
                &shl(&one, 96),
            ),
            &one,
        );
        assert_eq!(p(), formula, "p = 2^256 - 2^224 + 2^192 + 2^96 - 1");
        assert_eq!(FIELD.m, limbs_big(&p()));
        assert_eq!(ORDER.m, limbs_big(&n()));
        // x_to_scalar needs n < p < 2n.
        assert_eq!(cmp(&n(), &p()), std::cmp::Ordering::Less);
        assert_eq!(cmp(&p(), &shl(&n(), 1)), std::cmp::Ordering::Less);
        assert_eq!(fe_big(B), hex(B_HEX));
        assert_eq!(fe_big(Point::GENERATOR.x), hex(GX_HEX));
        assert_eq!(fe_big(Point::GENERATOR.y), hex(GY_HEX));
        assert_eq!(fe_big(Fe::ONE), one);
        assert!(on_curve_big(&hex(GX_HEX), &hex(GY_HEX)));
        assert!(!on_curve_big(&hex(GX_HEX), &add_big(&hex(GY_HEX), &one)));
        // The multiples 2G, 3G and 20G, made with Python's integers, and the order.
        let g = Point::GENERATOR;
        for (k, x, y) in [
            (
                2u64,
                "7cf27b188d034f7e8a52380304b51ac3c08969e277f21b35a60b48fc47669978",
                "07775510db8ed040293d9ac69f7430dbba7dade63ce982299e04b79d227873d1",
            ),
            (
                3,
                "5ecbe4d1a6330a44c8f7ef951d4bf165e6c6b721efada985fb41661bc6e7fd6c",
                "8734640c4998ff7e374b06ce1a64a2ecd82ab036384fb83d9a79b127a27d5032",
            ),
            (
                20,
                "83a01a9378395bab9bcd6a0ad03cc56d56e6b19250465a94a234dc4c6b28da9a",
                "76e49b6de2f73234ae6a5eb9d612b75c9f2202bb6923f54ff8240aaa86f640b8",
            ),
        ] {
            assert_eq!(affine_big(&g.mul(&[k, 0, 0, 0])), Some((hex(x), hex(y))), "{k} G");
        }
        assert!(g.mul(&ORDER.m).is_identity(), "n G is the point at infinity");
        let n_minus_1 = limbs_big(&sub_big(&n(), &one));
        assert!(same_point(&g.mul(&n_minus_1), &g.neg()), "(n-1) G = -G");
        let n_plus_1 = limbs_big(&add_big(&n(), &one));
        assert!(same_point(&g.mul(&n_plus_1), &g), "(n+1) G = G");
    }

    #[test]
    fn the_group_law_through_the_complete_formulas() {
        let mut rng = Rng(0x6006_1e);
        let g = Point::GENERATOR;
        // A mix of points: infinity, G, multiples, and the same points with other coordinates.
        let mut points = vec![Point::IDENTITY, g, g.double(), g.neg()];
        for _ in 0..4 {
            points.push(g.mul(&rng.scalar()));
        }
        points.push(g.mul(&limbs_big(&sub_big(&n(), &vec![1]))));
        for i in 0..4 {
            let l = Fe::new(rng.scalar());
            points.push(rescaled(&points[i + 1], l));
        }
        let reference: Vec<_> = points.iter().map(affine_big).collect();
        for (i, a) in points.iter().enumerate() {
            // doubling is adding to itself, in both formulas
            let want = ref_add(&reference[i], &reference[i]);
            assert_eq!(affine_big(&a.double()), want, "double, point {i}");
            assert_eq!(affine_big(&a.add(a)), want, "add to itself, point {i}");
            for (j, b) in points.iter().enumerate() {
                let want = ref_add(&reference[i], &reference[j]);
                assert_eq!(affine_big(&a.add(b)), want, "points {i} + {j}");
                assert!(same_point(&a.add(b), &b.add(a)), "commutative, {i} {j}");
            }
            // A point and its negative add to infinity, and infinity changes nothing.
            assert!(a.add(&a.neg()).is_identity(), "P + (-P), point {i}");
            assert!(same_point(&a.add(&Point::IDENTITY), a), "P + infinity, point {i}");
            assert!(same_point(&Point::IDENTITY.add(a), a), "infinity + P, point {i}");
            assert!(same_point(&a.neg().neg(), a));
        }
        assert!(Point::IDENTITY.double().is_identity());
        assert!(Point::IDENTITY.add(&Point::IDENTITY).is_identity());
        // associativity on the points, and (-G) + (-G) is -(2G)
        for _ in 0..30 {
            let (a, b, c) = (
                points[(rng.next() % 12) as usize],
                points[(rng.next() % 12) as usize],
                points[(rng.next() % 12) as usize],
            );
            assert!(same_point(&a.add(&b).add(&c), &a.add(&b.add(&c))), "associative");
        }
        assert!(same_point(&g.neg().add(&g.neg()), &g.double().neg()));
        // The points of the list are on the curve (so the check below can mean something).
        for i in 0..points.len() {
            if let Some((x, y)) = &reference[i] {
                assert!(on_curve_big(x, y), "point {i} is on the curve");
            }
        }
    }

    #[test]
    fn scalar_multiplication_by_windows_agrees_with_double_and_add() {
        let mut rng = Rng(0x5ca1_a2);
        let g = Point::GENERATOR;
        let q = rescaled(&g.mul(&rng.scalar()), Fe::new(rng.scalar()));
        let mut scalars: Vec<Limbs> = vec![
            [0; 4],
            [1, 0, 0, 0],
            [2, 0, 0, 0],
            [3, 0, 0, 0],
            [15, 0, 0, 0],
            [16, 0, 0, 0],
            [17, 0, 0, 0],
            [255, 0, 0, 0],
            [256, 0, 0, 0],
            [0, 0, 0, 1 << 63],
            [u64::MAX; 4],
            [0x1111_1111_1111_1111; 4],
            [0xffff_0000_ffff_0000; 4],
            ORDER.m,
            limbs_big(&sub_big(&n(), &vec![1])),
            limbs_big(&add_big(&n(), &vec![1])),
        ];
        for _ in 0..10 {
            scalars.push(rng.any());
        }
        for (i, k) in scalars.iter().enumerate() {
            assert!(same_point(&g.mul(k), &mul_simple(&g, k)), "G, scalar {i}: {k:?}");
            if i % 3 == 0 {
                assert!(same_point(&q.mul(k), &mul_simple(&q, k)), "Q, scalar {i}: {k:?}");
            }
        }
        // A scalar from n up is the same as the scalar mod n.
        for k in [[u64::MAX; 4], limbs_big(&add_big(&n(), &vec![7])), rng.any()] {
            let reduced = limbs_big(&rem(&from_be(&to_be_bytes(&k)), &n()));
            assert!(same_point(&g.mul(&k), &g.mul(&reduced)), "k and k mod n: {k:?}");
        }
        assert!(g.mul(&[0; 4]).is_identity());
        // The lookup reads every entry and returns the one asked for, and nothing for an index out of range.
        let mut table = [Point::IDENTITY; 16];
        for i in 1..16 {
            table[i] = g.mul(&[i as u64 + 100, 0, 0, 0]);
        }
        for i in 0..16u64 {
            let got = Point::lookup(&table, i);
            let want = &table[i as usize];
            assert_eq!((got.x.0, got.y.0, got.z.0), (want.x.0, want.y.0, want.z.0), "entry {i}");
        }
        for i in [16u64, 17, 255, u64::MAX] {
            let got = Point::lookup(&table, i);
            assert_eq!(
                (got.x.0, got.y.0, got.z.0),
                (Point::IDENTITY.x.0, Point::IDENTITY.y.0, Point::IDENTITY.z.0),
                "index {i}"
            );
        }
    }

    #[test]
    fn the_sequence_of_field_operations_does_not_depend_on_the_secret() {
        let mut rng = Rng(0x71_3e);
        let g = Point::GENERATOR;
        // Multiplying: scalars of every shape cost exactly the same.
        let scalars: Vec<Limbs> = vec![
            [0; 4],
            [1, 0, 0, 0],
            [u64::MAX; 4],
            ORDER.m,
            [0x0f0f_0f0f_0f0f_0f0f; 4],
            [0, 0, 0, 1 << 63],
            rng.scalar(),
            rng.scalar(),
            rng.any(),
        ];
        let (first, _) = ops(|| g.mul(&scalars[0]));
        assert!(
            first[2] > 4000,
            "a multiplication does thousands of field multiplications: {first:?}"
        );
        for k in &scalars {
            assert_eq!(ops(|| g.mul(k)).0, first, "scalar {k:?}");
        }
        // The complete formulas: the same operations for every pair, also the special ones.
        let (p1, p2) = (g.mul(&rng.scalar()), g.mul(&rng.scalar()));
        let (add_first, _) = ops(|| p1.add(&p2));
        assert_eq!(add_first[2], 14, "Algorithm 4: 12 multiplications and 2 by b");
        for (a, b) in [
            (p1, p1),
            (p1, p1.neg()),
            (Point::IDENTITY, p1),
            (p1, Point::IDENTITY),
            (Point::IDENTITY, Point::IDENTITY),
            (p2, p1),
        ] {
            assert_eq!(ops(|| a.add(&b)).0, add_first);
        }
        let (double_first, _) = ops(|| p1.double());
        assert_eq!(
            double_first[2], 13,
            "Algorithm 6: 8 multiplications, 3 squarings and 2 by b"
        );
        for a in [p2, Point::IDENTITY, g] {
            assert_eq!(ops(|| a.double()).0, double_first);
        }
        // Signing: any key and any message, the same field operations. (The scalar
        // arithmetic mod n has the same shape for all values by `mont` and is not counted.)
        let (sign_first, _) = ops(|| key(A25_X).sign(b"sample"));
        assert!(sign_first[2] > 4000);
        for (hex, msg) in [
            (A25_X, &b"another message"[..]),
            ("0000000000000000000000000000000000000000000000000000000000000001", b""),
            (N_HEX.replace("2551", "2550").as_str(), &[0u8; 1000][..]),
        ] {
            let k = key(hex);
            assert_eq!(ops(|| k.sign(msg)).0, sign_first, "key {hex}");
            assert_eq!(
                ops(|| k.public_key()).0,
                ops(|| key(A25_X).public_key()).0,
                "public key {hex}"
            );
        }
    }

    /// RFC 6979 appendix A.2.5 (P-256, SHA-256): the public key, the nonce `k`, `r` and `s`,
    /// for the messages "sample" and "test"; the signature in both forms.
    fn rfc6979_a25_public_key_nonces_and_signatures() {
        let signer = key(A25_X);
        let mut public = vec![4u8];
        public.extend(unhex(A25_UX));
        public.extend(unhex(A25_UY));
        assert_eq!(signer.public_key().to_vec(), public);
        for (msg, k, r, s) in [
            (
                "sample",
                "a6e3c57dd01abe90086538398355dd4c3b17aa873382b0f24d6129493d8aad60",
                "efd48b2aacb6a8fd1140dd9cd45e81d69d2c877b56aaf991c34d0ea84eaf3716",
                "f7cb1c942d657c41d436c7a1b6e29f65f3e900dbb9aff4064dc4ab2f843acda8",
            ),
            (
                "test",
                "d16b6ae827f17175e040871a1c7ec3500192c4c92677336ec2537acaee0008e0",
                "f1abb023518351cd71d881567b1ea663ed3efcf6c5132b354f28d3b0b7d38367",
                "019f4113742a2b14bd25926b49c649155f267e60d3814b4c0cc84250e46f0083",
            ),
        ] {
            let h1 = sha256(msg.as_bytes());
            assert_eq!(NonceGen::new(&arr(A25_X), &h1).next(), arr::<32>(k), "nonce for {msg}");
            let sig = signer.sign(msg.as_bytes());
            assert_eq!(sig.r(), arr::<32>(r), "r for {msg}");
            assert_eq!(sig.s(), arr::<32>(s), "s for {msg}");
            assert_eq!(
                sig,
                signer.sign(msg.as_bytes()),
                "the same message gives the same signature"
            );
            assert!(verify_rs(&public, msg.as_bytes(), &sig.r(), &sig.s()));
        }
    }

    /// The nonces after a rejection (RFC 6979 3.2 h.3), made by Python's `hmac` in a
    /// second implementation of the RFC; a hash above `n` is reduced for the nonce;
    /// candidates of 0, `n` or more are skipped; an `s` of 0 makes a new candidate.
    fn the_nonce_retries_and_skips_candidates_out_of_range() {
        let x: [u8; 32] = arr(A25_X);
        let mut sample = NonceGen::new(&x, &sha256(b"sample"));
        for want in [
            "a6e3c57dd01abe90086538398355dd4c3b17aa873382b0f24d6129493d8aad60",
            "8e83dc490bc5fc4d5992bd63cd87f254adffcb930f8a8011702a88870f638fdb",
            "7b8dc9ad8ce159abca1b9915fc1470e91d5ad2443b3032557e78f47e180ab702",
        ] {
            assert_eq!(sample.next(), arr::<32>(want));
        }
        // A hash from n up (here all ones) is reduced mod n for the nonce: bits2octets.
        let reduced: [u8; 32] = arr("00000000ffffffff00000000000000004319055258e8617b0c46353d039cdaae");
        let mut high = NonceGen::new(&x, &reduced);
        for want in [
            "a2d7ccca091233c3888120593a491e2281e641361334223e6e5c3c7a217b7c8d",
            "7b027d74b3153abb0b141f47bf9df4251b3db8e4097312e9e9790eb21ff4a62f",
            "eb3790446bcfe7106144ca9bb1a1edae8ea0daf07b6a41f898920168cea35e54",
        ] {
            assert_eq!(high.next(), arr::<32>(want));
        }
    }

    /// The signature of a hash from `n` up (all ones), by Python's own RFC 6979 and
    /// OpenSSL's deterministic ECDSA, which agree. Only the digest hook reaches this
    /// case: a message that hashes to `n` or more takes about `2^32` tries.
    fn a_digest_from_n_up_gives_the_signature_of_the_reference() {
        let sig = key(A25_X).sign_digest(&[0xff; 32]);
        assert_eq!(
            sig.r(),
            arr::<32>("1f2adbc54b88764c279f689fc9505959fc9e73e80dc20889a4e0be91865de75b")
        );
        assert_eq!(
            sig.s(),
            arr::<32>("9d109b65e2fbfc0ae42ba0b2e5f03670cd458cff4882df6783f3d93d607d1755")
        );
    }

    fn a_candidate_that_is_out_of_range_or_gives_s_of_zero_is_skipped() {
        let (x, k1) = (
            arr::<32>(A25_X),
            "a6e3c57dd01abe90086538398355dd4c3b17aa873382b0f24d6129493d8aad60",
        );
        let d = from_be_bytes(&x);
        let z = ORDER.reduce_once(&from_be_bytes(&sha256(b"sample")));
        let mut n_bytes = [0u8; 32];
        n_bytes.copy_from_slice(&to_be_bytes(&ORDER.m));
        let mut n_plus_1 = n_bytes;
        n_plus_1[31] += 1;
        let script = |list: Vec<[u8; 32]>| {
            let mut it = list.into_iter();
            sign_with(&d, &z, move || it.next().expect("the candidates ran out"))
        };
        // The signature of RFC 6979 after 0, n, n + 1 and 2^256 - 1 were skipped.
        let want = script(vec![arr(k1)]);
        assert_eq!(
            want.r(),
            arr::<32>("efd48b2aacb6a8fd1140dd9cd45e81d69d2c877b56aaf991c34d0ea84eaf3716")
        );
        for bad in [[0u8; 32], n_bytes, n_plus_1, [0xff; 32]] {
            assert_eq!(script(vec![bad, arr(k1)]), want, "after {bad:?}");
        }
        assert_eq!(script(vec![[0; 32], n_bytes, n_plus_1, [0xff; 32], arr(k1)]), want);
        // n - 1 is in range: a candidate of n - 1 is used.
        let mut n_minus_1 = n_bytes;
        n_minus_1[31] -= 1;
        assert_ne!(script(vec![n_minus_1, arr(k1)]), want);
        // A hash that makes s = 0 for the first candidate: z = -r d mod n. The second one is used.
        let r = from_be_bytes(&want.r());
        let m = &ORDER;
        let z0 = m.from_mont(&m.neg(&m.mul(&m.to_mont(&r), &m.to_mont(&d))));
        let k2: [u8; 32] = arr("8e83dc490bc5fc4d5992bd63cd87f254adffcb930f8a8011702a88870f638fdb");
        let mut it = vec![arr::<32>(k1), k2].into_iter();
        let sig = sign_with(&d, &z0, move || it.next().expect("the candidates ran out"));
        let mut it = vec![k2].into_iter();
        let only_second = sign_with(&d, &z0, move || it.next().expect("the candidates ran out"));
        assert_eq!(sig, only_second, "s = 0 for the first candidate: the second is used");
        assert_ne!(sig.s(), [0u8; 32]);
    }

    /// RFC 6979 section 3.2 in all its parts: appendix A.2.5, the nonces after a
    /// rejection, a hash from `n` up, and the rules for a candidate. One test, because the
    /// first setup steps of the generator change every one of these.
    #[test]
    fn rfc6979_nonces_signatures_and_the_retry_rules() {
        rfc6979_a25_public_key_nonces_and_signatures();
        the_nonce_retries_and_skips_candidates_out_of_range();
        a_digest_from_n_up_gives_the_signature_of_the_reference();
        a_candidate_that_is_out_of_range_or_gives_s_of_zero_is_skipped();
    }

    #[test]
    fn a_private_key_of_0_or_n_and_up_is_refused() {
        let mut n_bytes = [0u8; 32];
        n_bytes.copy_from_slice(&to_be_bytes(&ORDER.m));
        let with = |f: &dyn Fn(&mut [u8; 32])| {
            let mut b = n_bytes;
            f(&mut b);
            b
        };
        for (what, bytes) in [
            ("0", [0u8; 32]),
            ("n", n_bytes),
            ("n + 1", with(&|b| b[31] += 1)),
            ("n + 2^200", with(&|b| b[6] += 1)),
            ("p - 1", to_be32(&sub_big(&p(), &vec![1]))),
            ("2^256 - 1", [0xff; 32]),
            ("2^255", {
                let mut b = [0u8; 32];
                b[0] = 0x80;
                b
            }),
        ] {
            let ok = what == "2^255";
            assert_eq!(SigningKey::from_bytes(&bytes).is_ok(), ok, "{what}");
            if !ok {
                assert_eq!(
                    SigningKey::from_bytes(&bytes).unwrap_err(),
                    Error::KeyOutOfRange,
                    "{what}"
                );
            }
        }
        // 1 and n - 1 are keys: their public keys are G and -G.
        let mut one = [0u8; 32];
        one[31] = 1;
        let g = SigningKey::from_bytes(&one).unwrap().public_key();
        assert_eq!(g.to_vec(), unhex(&format!("04{GX_HEX}{GY_HEX}")));
        let minus_one = with(&|b| b[31] -= 1);
        let neg_gy = to_be32(&sub_big(&p(), &hex(GY_HEX)));
        let mut want = unhex(&format!("04{GX_HEX}"));
        want.extend(neg_gy);
        assert_eq!(SigningKey::from_bytes(&minus_one).unwrap().public_key().to_vec(), want);
        // The key is never printed, and the error has words.
        assert_eq!(format!("{:?}", key(A25_X)), "SigningKey(..)");
        assert!(Error::KeyOutOfRange.to_string().contains("private key"));
    }

    /// DER of `SEQUENCE { INTEGER r, INTEGER s }` made another way than `der_signature`:
    /// from the words of a big number, with the zero bytes dropped by a loop.
    fn encode_der(r: &[u8; 32], s: &[u8; 32]) -> Vec<u8> {
        fn integer(x: &[u8; 32]) -> Vec<u8> {
            let mut bytes: Vec<u8> = from_be(x).iter().rev().flat_map(|w| w.to_be_bytes()).collect();
            while bytes.first() == Some(&0) {
                bytes.remove(0);
            }
            if bytes.is_empty() {
                bytes.push(0);
            }
            if bytes[0] >= 0x80 {
                bytes.insert(0, 0);
            }
            let mut out = vec![0x02, bytes.len() as u8];
            out.extend(bytes);
            out
        }
        let inner = [integer(r), integer(s)].concat();
        [vec![0x30, inner.len() as u8], inner].concat()
    }

    fn right(tail: &[u8]) -> [u8; 32] {
        let mut out = [0u8; 32];
        out[32 - tail.len()..].copy_from_slice(tail);
        out
    }

    /// The DER form: the shortest integers, a zero byte in front when the top bit of the
    /// first byte is set, and the lengths, for the edge shapes and for random numbers
    /// with many leading zero bytes.
    #[test]
    fn der_is_minimal_with_leading_zero_bytes_and_high_bits() {
        let full_high = {
            let mut b = [0xabu8; 32];
            b[0] = 0x80;
            b
        };
        let full_low = {
            let mut b = [0xabu8; 32];
            b[0] = 0x7f;
            b
        };
        let zero_then_high = {
            let mut b = [0xffu8; 32];
            b[0] = 0;
            b
        };
        let one = right(&[1]);
        for (name, r, s, want) in [
            ("1 and 1", one, one, "3006020101020101".to_string()),
            (
                "0x80: a zero byte in front",
                right(&[0x80]),
                one,
                "300702020080020101".to_string(),
            ),
            ("0x7f: none", right(&[0x7f]), one, "300602017f020101".to_string()),
            (
                "0x0100: two bytes",
                right(&[1, 0]),
                one,
                "300702020100020101".to_string(),
            ),
            (
                "0xff: a zero byte in front",
                right(&[0xff]),
                one,
                "3007020200ff020101".to_string(),
            ),
            ("zero: one byte", [0; 32], one, "3006020100020101".to_string()),
            (
                "32 bytes, top bit set: 33",
                full_high,
                one,
                format!("3026022100{}020101", "80".to_string() + &"ab".repeat(31)),
            ),
            (
                "32 bytes, top bit clear: 32",
                full_low,
                one,
                format!("302502207f{}020101", "ab".repeat(31)),
            ),
            (
                "a leading zero byte, then a high bit: the zero stays",
                zero_then_high,
                one,
                format!("3025022000{}020101", "ff".repeat(31)),
            ),
            (
                "the longest: 72 bytes",
                full_high,
                full_high,
                format!("3046022100{0}022100{0}", "80".to_string() + &"ab".repeat(31)),
            ),
        ] {
            let der = der_signature(&r, &s);
            assert_eq!(der, unhex(&want), "{name}");
            assert_eq!(parse_der(&der), Ok((r, s)), "{name}: read back");
        }
        assert_eq!(der_signature(&full_high, &full_high).len(), 72);
        assert_eq!(der_signature(&one, &one).len(), 8);
        // Random numbers: each integer has the length of the shortest two's complement form.
        let mut rng = Rng(0xde12);
        for case in 0..400 {
            let mut parts = [[0u8; 32]; 2];
            for part in parts.iter_mut() {
                let zeros = (rng.next() % 33) as usize;
                let mut b = [0u8; 32];
                for byte in b.iter_mut().skip(zeros) {
                    *byte = rng.next() as u8;
                }
                if zeros < 32 && rng.next() % 2 == 0 {
                    b[zeros] |= 0x80;
                }
                *part = b;
            }
            let [r, s] = parts;
            let der = der_signature(&r, &s);
            let length = |x: &[u8; 32]| {
                let b = from_be(x);
                match b.last() {
                    None => 1,
                    Some(top) => (32 * b.len() - top.leading_zeros() as usize) / 8 + 1,
                }
            };
            assert_eq!(
                der.len(),
                2 + 2 + length(&r) + 2 + length(&s),
                "case {case}: {r:?} {s:?}"
            );
            assert_eq!(der[1] as usize, der.len() - 2);
            if r != [0; 32] && s != [0; 32] {
                assert_eq!(parse_der(&der), Ok((r, s)), "case {case}");
            }
            assert_eq!(der, encode_der(&r, &s), "case {case}: the second encoder");
        }
        // The signatures of RFC 6979 A.2.5, in both forms: "sample" has a high bit in both
        // numbers, "test" has one in r only and a 32-byte s that begins with 0x01.
        for (msg, r, s, der) in [
            (
                "sample",
                "efd48b2aacb6a8fd1140dd9cd45e81d69d2c877b56aaf991c34d0ea84eaf3716",
                "f7cb1c942d657c41d436c7a1b6e29f65f3e900dbb9aff4064dc4ab2f843acda8",
                concat!(
                    "3046022100efd48b2aacb6a8fd1140dd9cd45e81d69d2c877b56aaf991c34d0ea84eaf37",
                    "16022100f7cb1c942d657c41d436c7a1b6e29f65f3e900dbb9aff4064dc4ab2f843acda8"
                ),
            ),
            (
                "test",
                "f1abb023518351cd71d881567b1ea663ed3efcf6c5132b354f28d3b0b7d38367",
                "019f4113742a2b14bd25926b49c649155f267e60d3814b4c0cc84250e46f0083",
                concat!(
                    "3045022100f1abb023518351cd71d881567b1ea663ed3efcf6c5132b354f28d3b0b7d38",
                    "3670220019f4113742a2b14bd25926b49c649155f267e60d3814b4c0cc84250e46f0083"
                ),
            ),
        ] {
            // (made from the numbers, not signed here, so that the nonce is not involved)
            let sig = Signature { r: arr(r), s: arr(s) };
            assert_eq!(sig.to_der(), unhex(der), "DER for {msg}");
            assert_eq!(sig.to_der(), der_signature(&sig.r(), &sig.s()));
            assert_eq!(sig.to_bytes().to_vec(), unhex(&format!("{r}{s}")), "r || s for {msg}");
        }
    }

    #[test]
    fn signatures_verify_and_changed_ones_do_not() {
        let mut rng = Rng(0xa11ce);
        let mut keys: Vec<[u8; 32]> = vec![
            right(&[1]),
            to_be32(&sub_big(&n(), &vec![1])),
            to_be32(&shl(&vec![1], 255)),
            arr(A25_X),
        ];
        for _ in 0..16 {
            keys.push(to_be_bytes(&rng.scalar()));
        }
        let other = key(A25_X).public_key();
        for (i, d) in keys.iter().enumerate() {
            let signer = SigningKey::from_bytes(d).unwrap();
            let public = signer.public_key();
            let len = (rng.next() % 150) as usize;
            let msg = rng.bytes(len);
            let sig = signer.sign(&msg);
            let ok = |msg: &[u8], r: &[u8; 32], s: &[u8; 32]| verify_rs(&public, msg, r, s);
            assert!(ok(&msg, &sig.r(), &sig.s()), "key {i}");
            for part in [sig.r(), sig.s()] {
                let value = from_be_bytes(&part);
                assert!(
                    is_zero_mask(&value) == 0 && lt(&value, &ORDER.m) == 1,
                    "key {i}: r and s are in 1..n"
                );
            }
            // The same message and key, the same signature; another message, another one.
            assert_eq!(signer.sign(&msg), sig);
            let mut longer = msg.clone();
            longer.push(rng.next() as u8);
            let other_sig = signer.sign(&longer);
            assert_ne!(other_sig.r(), sig.r(), "a new message has a new nonce");
            assert!(ok(&longer, &other_sig.r(), &other_sig.s()));
            // Changes: the message, r, s, the key.
            assert!(!ok(&longer, &sig.r(), &sig.s()), "key {i}: another message");
            if !msg.is_empty() {
                let mut flipped = msg.clone();
                flipped[(rng.next() as usize) % msg.len()] ^= 1 << (rng.next() % 8);
                assert!(
                    !ok(&flipped, &sig.r(), &sig.s()),
                    "key {i}: a flipped bit of the message"
                );
            }
            for bit in [0usize, 7, 100, 255] {
                let (mut r, mut s) = (sig.r(), sig.s());
                r[31 - bit / 8] ^= 1 << (bit % 8);
                assert!(!ok(&msg, &r, &sig.s()), "key {i}: r with bit {bit} flipped");
                s[31 - bit / 8] ^= 1 << (bit % 8);
                assert!(!ok(&msg, &sig.r(), &s), "key {i}: s with bit {bit} flipped");
            }
            if *d != arr::<32>(A25_X) {
                assert!(!verify_rs(&other, &msg, &sig.r(), &sig.s()), "key {i}: another key");
            }
            // ECDSA also accepts (r, n - s): the code does not make s low (module doc).
            let high = to_be_bytes(&ORDER.neg(&from_be_bytes(&sig.s())));
            assert!(ok(&msg, &sig.r(), &high), "key {i}: n - s");
            // Out of range: 0, n, and a value above n that is the same mod n.
            let zero = [0u8; 32];
            let n_bytes = to_be_bytes(&ORDER.m);
            for (r, s) in [
                (zero, sig.s()),
                (sig.r(), zero),
                (n_bytes, sig.s()),
                (sig.r(), n_bytes),
                ([0xff; 32], sig.s()),
            ] {
                assert!(!ok(&msg, &r, &s), "key {i}: r or s of 0 or n and up");
            }
        }
    }

    /// Public keys that are not a point of the curve in the form `04 || x || y`. Each case
    /// is meant to be refused by one check of `VerifyingKey::from_bytes` only.
    #[test]
    fn public_keys_that_are_not_points_of_the_curve_are_refused() {
        let signer = key(A25_X);
        let public = signer.public_key();
        let sig = signer.sign(b"sample");
        let der = encode_der(&sig.r(), &sig.s());
        assert!(verify(&public, b"sample", &der));
        // What is accepted: G, -G, and the key of every test signer, and it reads back.
        let g_bytes = unhex(&format!("04{GX_HEX}{GY_HEX}"));
        assert!(VerifyingKey::from_bytes(&g_bytes).is_ok());
        let minus_g = SigningKey::from_bytes(&to_be_bytes(&limbs_big(&sub_big(&n(), &vec![1]))))
            .unwrap()
            .public_key();
        assert_eq!(&minus_g[1..33], &g_bytes[1..33], "-G has the x of G");
        assert_ne!(&minus_g[33..], &g_bytes[33..]);
        for bytes in [&minus_g[..], &public[..]] {
            assert_eq!(
                VerifyingKey::from_bytes(bytes).unwrap().to_bytes().to_vec(),
                bytes.to_vec()
            );
        }
        assert_eq!(signer.verifying_key(), VerifyingKey::from_bytes(&public).unwrap());
        assert_ne!(signer.verifying_key(), VerifyingKey::from_bytes(&g_bytes).unwrap());
        // G and -G have the same x and not the same y: they are two keys.
        assert_ne!(
            VerifyingKey::from_bytes(&g_bytes).unwrap(),
            VerifyingKey::from_bytes(&minus_g).unwrap()
        );
        // A point with a small x, and the same point with x + p, which is below 2^256 and is the same
        // number mod p: only the check that a coordinate is below p can refuse that one.
        let small_x = (1u32..)
            .find_map(|x| {
                let rhs = add_mod(
                    &sub_mod(
                        &mul_mod(&mul_mod(&vec![x], &vec![x], &p()), &vec![x], &p()),
                        &mul_mod(&vec![3], &vec![x], &p()),
                    ),
                    &hex(B_HEX),
                );
                let y = pow_mod(&rhs, &divrem(&add_big(&p(), &vec![1]), &vec![4]).0, &p());
                (mul_mod(&y, &y, &p()) == rhs).then(|| (vec![x], y))
            })
            .unwrap();
        let on_curve = [&[4u8][..], &to_be32(&small_x.0), &to_be32(&small_x.1)].concat();
        assert!(VerifyingKey::from_bytes(&on_curve).is_ok(), "a point with a small x");
        let x_plus_p = [&[4u8][..], &to_be32(&add_big(&small_x.0, &p())), &to_be32(&small_x.1)].concat();
        assert_eq!(
            VerifyingKey::from_bytes(&x_plus_p),
            Err(Error::InvalidPublicKey),
            "x + p"
        );
        let mut bad_keys: Vec<(&str, Vec<u8>)> = vec![
            ("empty", vec![]),
            ("one byte", vec![0]),
            ("64 bytes", public[..64].to_vec()),
            ("66 bytes", {
                let mut v = public.to_vec();
                v.push(0);
                v
            }),
            ("compressed 02", {
                let mut v = public[..33].to_vec();
                v[0] = 2;
                v
            }),
            ("compressed 03", {
                let mut v = public[..33].to_vec();
                v[0] = 3;
                v
            }),
        ];
        for prefix in [0u8, 2, 3, 5, 6, 7] {
            let mut v = public.to_vec();
            v[0] = prefix;
            bad_keys.push(("prefix", v));
        }
        let mut y_plus = public.to_vec();
        y_plus[64] ^= 1;
        bad_keys.push(("y changed", y_plus));
        let mut x_plus = public.to_vec();
        x_plus[32] ^= 1;
        bad_keys.push(("x changed", x_plus));
        let swapped: Vec<u8> = [&[4u8][..], &public[33..], &public[1..33]].concat();
        bad_keys.push(("x and y swapped", swapped));
        bad_keys.push(("0, 0", {
            let mut v = vec![0u8; 65];
            v[0] = 4;
            v
        }));
        bad_keys.push(("x = p", unhex(&format!("04{P_HEX}{GY_HEX}"))));
        bad_keys.push(("x = 2^256 - 1", {
            let mut v = unhex(&format!("04{P_HEX}{GY_HEX}"));
            v[1..33].copy_from_slice(&[0xff; 32]);
            v
        }));
        bad_keys.push(("y = p", unhex(&format!("04{GX_HEX}{P_HEX}"))));
        bad_keys.push(("x + p", x_plus_p));
        for (what, bytes) in &bad_keys {
            assert_eq!(VerifyingKey::from_bytes(bytes), Err(Error::InvalidPublicKey), "{what}");
            assert!(!verify(bytes, b"sample", &der), "{what}");
        }
        assert!(Error::InvalidPublicKey.to_string().contains("public key"));
    }

    /// The DER of a signature that is refused, one fault at a time.
    #[test]
    fn signatures_that_are_not_strict_der_are_refused() {
        let signer = key(A25_X);
        let public = signer.public_key();
        let sig = signer.sign(b"sample");
        let der = encode_der(&sig.r(), &sig.s());
        assert_eq!(Signature::from_der(&der), Ok(sig));
        let (r, s) = (sig.r(), sig.s());
        let one = right(&[1]);
        let mut bad_der: Vec<(&str, Vec<u8>)> = vec![
            ("empty", vec![]),
            ("one byte", vec![0x30]),
            ("trailing byte", [&der[..], &[0u8]].concat()),
            ("truncated", der[..der.len() - 1].to_vec()),
            ("length one too long", {
                let mut v = der.clone();
                v[1] += 1;
                v
            }),
            ("length one too short", {
                let mut v = der.clone();
                v[1] -= 1;
                v
            }),
            ("wrong tag of the sequence", {
                let mut v = der.clone();
                v[0] = 0x31;
                v
            }),
            ("wrong tag of r", {
                let mut v = der.clone();
                v[2] = 0x03;
                v
            }),
            ("wrong tag of s", {
                let mut v = der.clone();
                let at = 4 + der[3] as usize;
                v[at] = 0x03;
                v
            }),
            (
                "long form of the length",
                [&[0x30, 0x81, der[1]][..], &der[2..]].concat(),
            ),
            // A length of 0x81 that is exactly right for the 131 bytes: two integers cannot fill it.
            ("a long form that is the exact length", {
                let mut v = vec![0x30, 0x81];
                v.extend_from_slice(&der[2..]);
                v.resize(131, 0);
                v
            }),
            (
                "bytes inside the sequence after s",
                vec![0x30, 0x08, 0x02, 0x01, 0x01, 0x02, 0x01, 0x01, 0x00, 0x00],
            ),
            (
                "r has a needless zero byte",
                der_signature_raw(&[0x00, 0x01], &s_body(&s)),
            ),
            (
                "s has a needless zero byte",
                der_signature_raw(&s_body(&r), &[0x00, 0x01]),
            ),
            ("r is negative", der_signature_raw(&[0x80], &s_body(&s))),
            ("s is negative", der_signature_raw(&s_body(&r), &[0xff, 0x01])),
            ("r is empty", der_signature_raw(&[], &s_body(&s))),
            ("s is empty", der_signature_raw(&s_body(&r), &[])),
            (
                "r has 33 digits",
                der_signature_raw(&[&[0x01u8][..], &[0x55; 32][..]].concat(), &s_body(&one)),
            ),
            (
                "r has 34 bytes",
                der_signature_raw(&[&[0x00u8, 0x80][..], &[0x55; 32][..]].concat(), &s_body(&one)),
            ),
            (
                "s has 33 digits",
                der_signature_raw(&s_body(&one), &[&[0x01u8][..], &[0x55; 32][..]].concat()),
            ),
            (
                "r longer than the sequence",
                vec![0x30, 0x06, 0x02, 0x28, 0x01, 0x02, 0x01, 0x01],
            ),
            ("only one integer", vec![0x30, 0x03, 0x02, 0x01, 0x01]),
            (
                "an integer inside an integer",
                vec![0x30, 0x08, 0x02, 0x06, 0x02, 0x01, 0x01, 0x02, 0x01, 0x01],
            ),
        ];
        bad_der.push(("r of 32 digits and a needless zero", {
            let mut b = vec![0x00u8; 1];
            b.extend_from_slice(&[0x01; 32]);
            der_signature_raw(&b, &s_body(&s))
        }));
        for (what, bytes) in &bad_der {
            assert_eq!(parse_der(bytes), Err(Error::InvalidEncoding), "{what}");
            assert_eq!(Signature::from_der(bytes), Err(Error::InvalidEncoding), "{what}");
            assert!(!verify(&public, b"sample", bytes), "{what}");
        }
        assert!(Error::InvalidEncoding.to_string().contains("DER"));
    }

    /// `r` or `s` of 0, `n`, `n + 1` and 2^256 - 1 are refused as numbers, in both forms.
    #[test]
    fn r_and_s_of_0_or_n_and_up_are_refused() {
        let signer = key(A25_X);
        let sig = signer.sign(b"sample");
        let n_bytes = to_be_bytes(&ORDER.m);
        let n_minus_1 = to_be32(&sub_big(&n(), &vec![1]));
        let n_plus_1 = to_be32(&add_big(&n(), &vec![1]));
        let ok = |r: [u8; 32], s: [u8; 32]| {
            let mut both = [0u8; 64];
            both[..32].copy_from_slice(&r);
            both[32..].copy_from_slice(&s);
            let der = encode_der(&r, &s);
            assert_eq!(
                Signature::from_bytes(&both),
                Signature::from_der(&der),
                "the two forms agree"
            );
            Signature::from_bytes(&both)
        };
        // The largest numbers and the smallest are numbers.
        assert!(ok(n_minus_1, n_minus_1).is_ok());
        assert!(ok(right(&[1]), right(&[1])).is_ok());
        assert_eq!(ok(n_minus_1, n_minus_1).unwrap().r(), n_minus_1);
        for (what, r, s) in [
            ("r = 0", [0; 32], sig.s()),
            ("s = 0", sig.r(), [0; 32]),
            ("r = n", n_bytes, sig.s()),
            ("s = n", sig.r(), n_bytes),
            ("r = n + 1", n_plus_1, sig.s()),
            ("s = n + 1", sig.r(), n_plus_1),
            ("r = 2^256 - 1", [0xff; 32], sig.s()),
            ("s = 2^256 - 1", sig.r(), [0xff; 32]),
            ("both 0", [0; 32], [0; 32]),
        ] {
            assert_eq!(ok(r, s), Err(Error::ScalarOutOfRange), "{what}");
        }
        assert!(Error::ScalarOutOfRange.to_string().contains("order"));
    }

    /// A signature that is well formed and wrong is `VerificationFailed`, whatever the hash:
    /// 0, all ones, `n`, `n + 1`; with keys 1 and `n - 1` (so that `u1 G + u2 Q` adds a point
    /// to itself, or to its inverse).
    #[test]
    fn digests_of_every_shape_sign_and_verify_with_the_edge_keys() {
        let n_big = n();
        let digests: Vec<(&str, [u8; 32])> = vec![
            ("0", [0; 32]),
            ("1", right(&[1])),
            ("n - 1", to_be32(&sub_big(&n_big, &vec![1]))),
            ("n", to_be_bytes(&ORDER.m)),
            ("n + 1", to_be32(&add_big(&n_big, &vec![1]))),
            ("2^256 - 1", [0xff; 32]),
        ];
        for d in [right(&[1]), to_be32(&sub_big(&n_big, &vec![1])), arr::<32>(A25_X)] {
            let signer = SigningKey::from_bytes(&d).unwrap();
            let public = signer.verifying_key();
            for (name, h) in &digests {
                let sig = signer.sign_digest(h);
                assert_eq!(public.verify_digest(h, &sig), Ok(()), "digest {name}");
                // A digest that is the same number mod n is the same signature, and verifies alike.
                let reduced = to_be_bytes(&ORDER.reduce_once(&from_be_bytes(h)));
                assert_eq!(public.verify_digest(&reduced, &sig), Ok(()), "digest {name}");
                for (other_name, other) in &digests {
                    if ORDER.reduce_once(&from_be_bytes(other)) != ORDER.reduce_once(&from_be_bytes(h)) {
                        assert_eq!(
                            public.verify_digest(other, &sig),
                            Err(Error::VerificationFailed),
                            "{name} signed, {other_name} checked"
                        );
                    }
                }
            }
        }
        assert!(Error::VerificationFailed.to_string().contains("does not match"));
    }

    /// With the key `-G` and a hash equal to `r` the two parts cancel: `u1 G + u2 (-G)` is the
    /// point at infinity, which is no signature of anything. (The arithmetic alone refuses it too,
    /// since the `x` of the point at infinity reads as 0 here and `r` is not 0; the explicit
    /// check is the standard's wording, and does not depend on that.)
    #[test]
    fn a_sum_that_is_the_point_at_infinity_is_refused() {
        let minus_g = SigningKey::from_bytes(&to_be32(&sub_big(&n(), &vec![1])))
            .unwrap()
            .verifying_key();
        for r in [1u8, 5, 200] {
            let sig =
                Signature::from_bytes(&[&right(&[r])[..], &right(&[7])[..]].concat().try_into().unwrap()).unwrap();
            assert_eq!(
                minus_g.verify_digest(&right(&[r]), &sig),
                Err(Error::VerificationFailed),
                "r = {r}"
            );
        }
        // The same signature with another hash is only wrong, and the check finishes.
        let sig = Signature::from_bytes(&[&right(&[5])[..], &right(&[7])[..]].concat().try_into().unwrap()).unwrap();
        assert_eq!(
            minus_g.verify_digest(&right(&[6]), &sig),
            Err(Error::VerificationFailed)
        );
    }

    /// The bytes of the shortest integer body of `x` (without tag and length).
    fn s_body(x: &[u8; 32]) -> Vec<u8> {
        let one = right(&[1]);
        let der = encode_der(x, &one);
        der[4..4 + der[3] as usize].to_vec()
    }

    /// `SEQUENCE { INTEGER r_body, INTEGER s_body }` with the bodies as given, not checked.
    fn der_signature_raw(r_body: &[u8], s_body: &[u8]) -> Vec<u8> {
        let mut inner = vec![0x02, r_body.len() as u8];
        inner.extend_from_slice(r_body);
        inner.extend([0x02, s_body.len() as u8]);
        inner.extend_from_slice(s_body);
        let mut out = vec![0x30, inner.len() as u8];
        out.extend(inner);
        out
    }

    /// `x mod n` for the x-coordinate of `k G`. For the real `G` an `x` from `n` up
    /// has a chance of `2^-128`, so no signature can show the reduction: it is tested alone.
    #[test]
    fn the_x_coordinate_is_reduced_mod_n_once() {
        let two_256_minus_1 = [u64::MAX; 4];
        for x in [
            [0; 4],
            [1, 0, 0, 0],
            limbs_big(&sub_big(&n(), &vec![1])),
            ORDER.m,
            limbs_big(&add_big(&n(), &vec![1])),
            limbs_big(&add_big(&n(), &vec![5])),
            limbs_big(&sub_big(&p(), &vec![1])),
            two_256_minus_1,
        ] {
            let want = limbs_big(&rem(&from_be(&to_be_bytes(&x)), &n()));
            assert_eq!(x_to_scalar(&x), want, "{x:?}");
        }
    }

    /// Cases made by another implementation. Needs a file of lines
    /// `secret message public_key openssl_signature random_signature` in hex (`-` for an empty
    /// message) named by `RATTLE_P256_CASES`: see `stack/crypto/outside.py`. Each public key
    /// and each signature has to be the same as OpenSSL's deterministic ECDSA (RFC 6979),
    /// and our verifier has to accept it and OpenSSL's signature with a random nonce, whose
    /// bytes we did not make. If `RATTLE_P256_SIGNED` names a file, our signatures are
    /// written there as `public_key message der` for `outside.py p256-verify`.
    #[test]
    #[ignore = "needs RATTLE_P256_CASES, see outside.py"]
    fn cases_from_another_implementation() {
        use std::io::Write;
        let text =
            std::fs::read_to_string(std::env::var("RATTLE_P256_CASES").expect("RATTLE_P256_CASES is not set")).unwrap();
        let mut out = std::env::var("RATTLE_P256_SIGNED")
            .ok()
            .map(|p| std::fs::File::create(p).unwrap());
        let (mut keys, mut same, mut theirs) = (0, 0, 0);
        for (n, line) in text.lines().enumerate() {
            let f: Vec<&str> = line.split(' ').collect();
            assert_eq!(f.len(), 5, "line {}", n + 1);
            let unhex_or_empty = |s: &str| if s == "-" { Vec::new() } else { unhex(s) };
            let signer = SigningKey::from_bytes(&arr(f[0])).unwrap();
            let msg = unhex_or_empty(f[1]);
            assert_eq!(signer.public_key().to_vec(), unhex(f[2]), "public key, line {}", n + 1);
            let der = signer.sign(&msg).to_der();
            assert_eq!(der, unhex(f[3]), "signature, line {}", n + 1);
            same += 1;
            assert!(verify(&signer.public_key(), &msg, &der), "line {}", n + 1);
            // Their signature with a random nonce: we read their DER and accept it; one bit of
            // the message changed, and it does not.
            assert!(
                verify(&unhex(f[2]), &msg, &unhex(f[4])),
                "their random signature, line {}",
                n + 1
            );
            let mut changed = msg.clone();
            changed.push(0);
            assert!(!verify(&unhex(f[2]), &changed, &unhex(f[4])), "line {}", n + 1);
            theirs += 1;
            keys += 1;
            if let Some(file) = out.as_mut() {
                writeln!(
                    file,
                    "{} {} {}",
                    f[2],
                    f[1],
                    der.iter().map(|b| format!("{b:02x}")).collect::<String>()
                )
                .unwrap();
            }
        }
        assert!(keys > 0, "RATTLE_P256_CASES has no case");
        println!(
            "outside cases: {keys} keys, {same} signatures equal to OpenSSL's, {theirs} of its random ones verified"
        );
    }

    /// Wycheproof's `ecdsa_secp256r1_sha256_test.json` (DER) and
    /// `ecdsa_secp256r1_sha256_p1363_test.json` (`r || s`) as lines
    /// `public_key message signature valid|invalid der|p1363` (`-` for empty), named by
    /// `RATTLE_P256_WYCHEPROOF`: our verifier has to agree with every one.
    #[test]
    #[ignore = "needs RATTLE_P256_WYCHEPROOF, see outside.py"]
    fn wycheproof_verification_cases() {
        let text = std::fs::read_to_string(
            std::env::var("RATTLE_P256_WYCHEPROOF").expect("RATTLE_P256_WYCHEPROOF is not set"),
        )
        .unwrap();
        let (mut valid, mut invalid) = ([0, 0], [0, 0]);
        for (n, line) in text.lines().enumerate() {
            let f: Vec<&str> = line.split(' ').collect();
            assert_eq!(f.len(), 5, "line {}", n + 1);
            let unhex_or_empty = |s: &str| if s == "-" { Vec::new() } else { unhex(s) };
            let (public, msg, sig) = (unhex(f[0]), unhex_or_empty(f[1]), unhex_or_empty(f[2]));
            let form = usize::from(f[4] == "p1363");
            let accepted = match f[4] {
                "der" => verify(&public, &msg, &sig),
                "p1363" => match <[u8; 64]>::try_from(&sig[..]) {
                    Ok(both) => match (VerifyingKey::from_bytes(&public), Signature::from_bytes(&both)) {
                        (Ok(key), Ok(sig)) => key.verify(&msg, &sig).is_ok(),
                        _ => false,
                    },
                    Err(_) => false, // a length other than 64 is no signature
                },
                other => panic!("form {other}"),
            };
            assert_eq!(accepted, f[3] == "valid", "line {}: {line}", n + 1);
            if accepted {
                valid[form] += 1
            } else {
                invalid[form] += 1
            }
        }
        assert!(
            valid[0] + valid[1] > 0 && invalid[0] + invalid[1] > 0,
            "RATTLE_P256_WYCHEPROOF has no valid or no invalid case"
        );
        println!(
            "wycheproof: der {} valid {} invalid, p1363 {} valid {} invalid, all agree",
            valid[0], invalid[0], valid[1], invalid[1]
        );
    }
}
