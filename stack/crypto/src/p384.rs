//! ECDSA signature verification on P-384 (FIPS 186-5, SEC 1), with SHA-256, SHA-384 or
//! SHA-512. Verification only: there is no signing, no key generation and no key exchange.
//!
//! # Public data only, so clarity before constant time
//!
//! A verifier reads a public key, a message and a signature, all public. Nothing here is
//! written to run in constant time and nothing claims to: the scalar multiplication
//! branches on the bits of public numbers and the point addition has a branch for each
//! special case. **Do not use this code with a secret key**; it has no way to hold one.
//! (`p256` is the module with the care for secrets.) Where speed and clarity disagree,
//! clarity wins; a check takes a few milliseconds.
//!
//! # What is accepted
//!
//! - **Public key:** 97 bytes `04 || x || y` of a point on the curve, with `x` and `y`
//!   below `p`. Compressed forms, the point at infinity and any other length are refused
//!   ([`Error::InvalidPublicKey`]). The curve has cofactor 1, so every point on it is in the group.
//! - **Signature:** the strict DER `ECDSA-Sig-Value`: a `SEQUENCE` of two `INTEGER`s, the
//!   shortest length forms, no padding, no sign bit set, no trailing bytes, `r` and `s` in
//!   `1..n`. Anything else is [`Error::InvalidEncoding`] or [`Error::ScalarOutOfRange`],
//!   including BER lengths and padded integers that other verifiers accept.
//! - **Hash:** SHA-256, SHA-384 or SHA-512 ([`crate::rsa::Hash`]), cut to the leftmost 384
//!   bits when longer (FIPS 186-5, 6.4.2). TLS 1.3 uses SHA-384 with this curve.
//! - **Malleability:** a signature `(r, s)` and `(r, n - s)` both verify. ECDSA allows it and
//!   a certificate check does not care; a protocol that does must refuse one of them itself.
//!
//! No function here panics on any input: bad input is an [`Error`]. A panic would end a
//! whole server.
//!
//! Status: plain Rust, tested on the Wycheproof vectors (see the README), not proved, no
//! outside review.

use crate::rsa::Hash;

/// Why a key or a signature was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The public key is not 97 bytes `04 || x || y` of a point of the curve.
    InvalidPublicKey,
    /// The signature is not the strict DER `ECDSA-Sig-Value`.
    InvalidEncoding,
    /// `r` or `s` is 0, or `n` or more.
    ScalarOutOfRange,
    /// The signature is well formed and does not match the key and the message.
    VerificationFailed,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Error::InvalidPublicKey => "the P-384 public key is not a point of the curve in the form 04 || x || y",
            Error::InvalidEncoding => "the ECDSA signature is not a strict DER ECDSA-Sig-Value",
            Error::ScalarOutOfRange => "r or s of the ECDSA signature is 0 or not below the group order",
            Error::VerificationFailed => "the ECDSA signature does not match",
        })
    }
}

impl std::error::Error for Error {}

/// The length of a public key `04 || x || y` in bytes.
pub const PUBLIC_KEY_LEN: usize = 97;

type Limbs = [u64; 6];

// The numbers of the curve (FIPS 186-5, D.1.2.4), big-endian hex.
const P: &str = "fffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffeffffffff0000000000000000ffffffff";
const N: &str = "ffffffffffffffffffffffffffffffffffffffffffffffffc7634d81f4372ddf581a0db248b0a77aecec196accc52973";
const B: &str = "b3312fa7e23ee7e4988e056be3f82d19181d9c6efe8141120314088f5013875ac656398d8a2ed19d2a85c8edd3ec2aef";
const GX: &str = "aa87ca22be8b05378eb1c71ef320ad746e1d3b628ba79b9859f741e082542a385502f25dbf55296c3a545e3872760ab7";
const GY: &str = "3617de4a96262c6f5d9e98bf9292dc29f8f41dbd289a147ce9da3113b5f0b8c00a60b1ce1d7e819d7a431d7c90ea0e5f";

fn from_hex(s: &str) -> Limbs {
    let mut out = [0u64; 6];
    for (i, chunk) in s.as_bytes().rchunks(16).enumerate() {
        out[i] = u64::from_str_radix(std::str::from_utf8(chunk).unwrap_or("0"), 16).unwrap_or(0);
    }
    out
}

fn from_be(bytes: &[u8; 48]) -> Limbs {
    let mut out = [0u64; 6];
    for (i, chunk) in bytes.rchunks(8).enumerate() {
        out[i] = u64::from_be_bytes(chunk.try_into().unwrap_or([0; 8]));
    }
    out
}

fn less(a: &Limbs, b: &Limbs) -> bool {
    for i in (0..6).rev() {
        if a[i] != b[i] {
            return a[i] < b[i];
        }
    }
    false
}

fn is_zero(a: &Limbs) -> bool {
    a.iter().all(|&x| x == 0)
}

/// `a - b` and whether it borrowed.
fn sub_borrow(a: &Limbs, b: &Limbs) -> (Limbs, bool) {
    let mut out = [0u64; 6];
    let mut borrow = false;
    for i in 0..6 {
        let (d1, b1) = a[i].overflowing_sub(b[i]);
        let (d2, b2) = d1.overflowing_sub(u64::from(borrow));
        out[i] = d2;
        borrow = b1 | b2;
    }
    (out, borrow)
}

/// Arithmetic mod an odd 384-bit number, in Montgomery form `x * 2^384 mod m`.
struct Field {
    m: Limbs,
    /// `-m^-1 mod 2^64`.
    n0: u64,
    /// `2^768 mod m`.
    r2: Limbs,
}

impl Field {
    fn new(m: Limbs) -> Field {
        let mut inv = m[0]; // correct to 3 bits, since m * m = 1 mod 8
        for _ in 0..5 {
            inv = inv.wrapping_mul(2u64.wrapping_sub(m[0].wrapping_mul(inv)));
        }
        let mut f = Field { m, n0: inv.wrapping_neg(), r2: [0; 6] };
        // 2^768 mod m: start from 1 and double 768 times.
        let mut a = [0u64; 6];
        a[0] = 1;
        for _ in 0..768 {
            a = f.add(&a, &a);
        }
        f.r2 = a;
        f
    }

    /// `a + b mod m` for `a, b < m`.
    fn add(&self, a: &Limbs, b: &Limbs) -> Limbs {
        let mut out = [0u64; 6];
        let mut carry = false;
        for i in 0..6 {
            let (s1, c1) = a[i].overflowing_add(b[i]);
            let (s2, c2) = s1.overflowing_add(u64::from(carry));
            out[i] = s2;
            carry = c1 | c2;
        }
        if carry || !less(&out, &self.m) {
            out = sub_borrow(&out, &self.m).0;
        }
        out
    }

    /// `a - b mod m` for `a, b < m`.
    fn sub(&self, a: &Limbs, b: &Limbs) -> Limbs {
        let (d, borrow) = sub_borrow(a, b);
        if borrow {
            // Add m back; the carry out cancels the borrow.
            let mut out = [0u64; 6];
            let mut carry = false;
            for i in 0..6 {
                let (s1, c1) = d[i].overflowing_add(self.m[i]);
                let (s2, c2) = s1.overflowing_add(u64::from(carry));
                out[i] = s2;
                carry = c1 | c2;
            }
            out
        } else {
            d
        }
    }

    /// The Montgomery product `a * b / 2^384 mod m` for `a, b < m` (CIOS, Koc, Acar and Kaliski 1996).
    fn mul(&self, a: &Limbs, b: &Limbs) -> Limbs {
        let mut t = [0u64; 8];
        for i in 0..6 {
            let mut carry = 0u128;
            for j in 0..6 {
                let cur = u128::from(t[j]) + u128::from(a[j]) * u128::from(b[i]) + carry;
                t[j] = cur as u64;
                carry = cur >> 64;
            }
            let cur = u128::from(t[6]) + carry;
            t[6] = cur as u64;
            t[7] = (cur >> 64) as u64;

            let m = t[0].wrapping_mul(self.n0);
            let mut carry = (u128::from(t[0]) + u128::from(m) * u128::from(self.m[0])) >> 64;
            for j in 1..6 {
                let cur = u128::from(t[j]) + u128::from(m) * u128::from(self.m[j]) + carry;
                t[j - 1] = cur as u64;
                carry = cur >> 64;
            }
            let cur = u128::from(t[6]) + carry;
            t[5] = cur as u64;
            let cur = u128::from(t[7]) + (cur >> 64);
            t[6] = cur as u64;
            t[7] = 0;
        }
        let mut out: Limbs = [t[0], t[1], t[2], t[3], t[4], t[5]];
        if t[6] != 0 || !less(&out, &self.m) {
            out = sub_borrow(&out, &self.m).0;
        }
        out
    }

    fn to_mont(&self, x: &Limbs) -> Limbs {
        self.mul(x, &self.r2)
    }

    fn from_mont(&self, x: &Limbs) -> Limbs {
        self.mul(x, &[1, 0, 0, 0, 0, 0])
    }

    fn one(&self) -> Limbs {
        self.to_mont(&[1, 0, 0, 0, 0, 0])
    }

    /// `a ^ (m - 2)`, the inverse of a nonzero `a` (Fermat; `m` is prime).
    fn inv(&self, a: &Limbs) -> Limbs {
        let mut e = self.m;
        e[0] -= 2; // m is odd and above 2, so no borrow
        let mut acc = self.one();
        for bit in (0..384).rev() {
            acc = self.mul(&acc, &acc);
            if (e[bit / 64] >> (bit % 64)) & 1 == 1 {
                acc = self.mul(&acc, a);
            }
        }
        acc
    }
}

/// A point in Jacobian coordinates `(X : Y : Z)`, meaning `(X / Z^2, Y / Z^3)`, all in Montgomery
/// form mod `p`. `Z = 0` is the point at infinity.
#[derive(Clone, Copy)]
struct Point {
    x: Limbs,
    y: Limbs,
    z: Limbs,
}

struct Curve {
    p: Field,
    n: Field,
    b: Limbs,
    g: Point,
}

impl Curve {
    fn new() -> Curve {
        let p = Field::new(from_hex(P));
        let n = Field::new(from_hex(N));
        let b = p.to_mont(&from_hex(B));
        let g = Point { x: p.to_mont(&from_hex(GX)), y: p.to_mont(&from_hex(GY)), z: p.one() };
        Curve { p, n, b, g }
    }

    fn infinity(&self) -> Point {
        Point { x: self.p.one(), y: self.p.one(), z: [0; 6] }
    }

    /// Whether the affine point (Montgomery form) satisfies `y^2 = x^3 - 3x + b`.
    fn on_curve(&self, x: &Limbs, y: &Limbs) -> bool {
        let f = &self.p;
        let x2 = f.mul(x, x);
        let x3 = f.mul(&x2, x);
        let three_x = f.add(&f.add(x, x), x);
        let rhs = f.add(&f.sub(&x3, &three_x), &self.b);
        f.mul(y, y) == rhs
    }

    /// `2P` (the formulas `dbl-2001-b` for `a = -3`).
    fn double(&self, q: &Point) -> Point {
        let f = &self.p;
        if is_zero(&q.z) || is_zero(&q.y) {
            return self.infinity();
        }
        let delta = f.mul(&q.z, &q.z);
        let gamma = f.mul(&q.y, &q.y);
        let beta = f.mul(&q.x, &gamma);
        let alpha = {
            let t = f.mul(&f.sub(&q.x, &delta), &f.add(&q.x, &delta));
            f.add(&f.add(&t, &t), &t)
        };
        let beta4 = {
            let b2 = f.add(&beta, &beta);
            f.add(&b2, &b2)
        };
        let x3 = f.sub(&f.mul(&alpha, &alpha), &f.add(&beta4, &beta4));
        let z3 = f.sub(&f.sub(&f.mul(&f.add(&q.y, &q.z), &f.add(&q.y, &q.z)), &gamma), &delta);
        let g2 = f.mul(&gamma, &gamma);
        let g8 = {
            let a = f.add(&g2, &g2);
            let b = f.add(&a, &a);
            f.add(&b, &b)
        };
        let y3 = f.sub(&f.mul(&alpha, &f.sub(&beta4, &x3)), &g8);
        Point { x: x3, y: y3, z: z3 }
    }

    /// `P + Q`, with a branch for each special case (a verifier holds no secret).
    fn add(&self, a: &Point, b: &Point) -> Point {
        let f = &self.p;
        if is_zero(&a.z) {
            return *b;
        }
        if is_zero(&b.z) {
            return *a;
        }
        let z1z1 = f.mul(&a.z, &a.z);
        let z2z2 = f.mul(&b.z, &b.z);
        let u1 = f.mul(&a.x, &z2z2);
        let u2 = f.mul(&b.x, &z1z1);
        let s1 = f.mul(&f.mul(&a.y, &b.z), &z2z2);
        let s2 = f.mul(&f.mul(&b.y, &a.z), &z1z1);
        if u1 == u2 {
            // The same x: the same point, or opposite points.
            return if s1 == s2 { self.double(a) } else { self.infinity() };
        }
        let h = f.sub(&u2, &u1);
        let i = {
            let h2 = f.add(&h, &h);
            f.mul(&h2, &h2)
        };
        let j = f.mul(&h, &i);
        let r = {
            let d = f.sub(&s2, &s1);
            f.add(&d, &d)
        };
        let v = f.mul(&u1, &i);
        let x3 = f.sub(&f.sub(&f.mul(&r, &r), &j), &f.add(&v, &v));
        let s1j = f.mul(&s1, &j);
        let y3 = f.sub(&f.mul(&r, &f.sub(&v, &x3)), &f.add(&s1j, &s1j));
        let z3 = {
            let zz = f.add(&a.z, &b.z);
            f.mul(&f.sub(&f.sub(&f.mul(&zz, &zz), &z1z1), &z2z2), &h)
        };
        Point { x: x3, y: y3, z: z3 }
    }

    /// `u1 * G + u2 * Q` by Shamir's trick: one pass over the bits of both scalars.
    fn double_scalar_mul(&self, u1: &Limbs, u2: &Limbs, q: &Point) -> Point {
        let both = self.add(&self.g, q);
        let mut acc = self.infinity();
        for bit in (0..384).rev() {
            acc = self.double(&acc);
            let (b1, b2) = ((u1[bit / 64] >> (bit % 64)) & 1, (u2[bit / 64] >> (bit % 64)) & 1);
            acc = match (b1, b2) {
                (1, 1) => self.add(&acc, &both),
                (1, 0) => self.add(&acc, &self.g),
                (0, 1) => self.add(&acc, q),
                _ => acc,
            };
        }
        acc
    }
}

/// A P-384 public key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifyingKey {
    x: Limbs,
    y: Limbs,
}

impl VerifyingKey {
    /// A key from `04 || x || y`. The point must be on the curve; nothing else is accepted.
    pub fn from_bytes(bytes: &[u8]) -> Result<VerifyingKey, Error> {
        let (&tag, rest) = bytes.split_first().ok_or(Error::InvalidPublicKey)?;
        if tag != 0x04 || rest.len() != 96 {
            return Err(Error::InvalidPublicKey);
        }
        let x = from_be(rest[..48].try_into().map_err(|_| Error::InvalidPublicKey)?);
        let y = from_be(rest[48..].try_into().map_err(|_| Error::InvalidPublicKey)?);
        let curve = Curve::new();
        let p = from_hex(P);
        if !less(&x, &p) || !less(&y, &p) {
            return Err(Error::InvalidPublicKey);
        }
        if !curve.on_curve(&curve.p.to_mont(&x), &curve.p.to_mont(&y)) {
            return Err(Error::InvalidPublicKey);
        }
        Ok(VerifyingKey { x, y })
    }

    /// Checks `signature`, a strict DER `ECDSA-Sig-Value`, over `message` hashed with `hash`.
    pub fn verify(&self, hash: Hash, message: &[u8], signature: &[u8]) -> Result<(), Error> {
        let (r, s) = parse_signature(signature)?;
        let curve = Curve::new();
        let n = from_hex(N);
        if is_zero(&r) || is_zero(&s) || !less(&r, &n) || !less(&s, &n) {
            return Err(Error::ScalarOutOfRange);
        }
        let e = digest_to_scalar(hash, message, &n);
        let nf = &curve.n;
        // w = s^-1, u1 = e w, u2 = r w, all mod n (FIPS 186-5, 6.4.2).
        let w = nf.inv(&nf.to_mont(&s));
        let u1 = nf.from_mont(&nf.mul(&nf.to_mont(&e), &w));
        let u2 = nf.from_mont(&nf.mul(&nf.to_mont(&r), &w));
        let q = Point { x: curve.p.to_mont(&self.x), y: curve.p.to_mont(&self.y), z: curve.p.one() };
        let point = curve.double_scalar_mul(&u1, &u2, &q);
        if is_zero(&point.z) {
            return Err(Error::VerificationFailed);
        }
        // x of the result, mod n, must be r.
        let zinv = curve.p.inv(&point.z);
        let x = curve.p.from_mont(&curve.p.mul(&point.x, &curve.p.mul(&zinv, &zinv)));
        let x_mod_n = if less(&x, &n) { x } else { sub_borrow(&x, &n).0 };
        if x_mod_n == r { Ok(()) } else { Err(Error::VerificationFailed) }
    }
}

/// The hash as an integer mod `n`: the leftmost 384 bits of the digest, reduced once.
fn digest_to_scalar(hash: Hash, message: &[u8], n: &Limbs) -> Limbs {
    let digest = match hash {
        Hash::Sha256 => crate::sha2::sha256(message).to_vec(),
        Hash::Sha384 => crate::sha2::sha384(message).to_vec(),
        Hash::Sha512 => crate::sha2::sha512(message).to_vec(),
    };
    let cut = &digest[..digest.len().min(48)];
    let mut padded = [0u8; 48];
    padded[48 - cut.len()..].copy_from_slice(cut);
    let e = from_be(&padded);
    if less(&e, n) { e } else { sub_borrow(&e, n).0 }
}

/// Reads `SEQUENCE { INTEGER r, INTEGER s }` in strict DER. The numbers are not yet checked against `n`.
fn parse_signature(der: &[u8]) -> Result<(Limbs, Limbs), Error> {
    let bad = Error::InvalidEncoding;
    let (&tag, rest) = der.split_first().ok_or(bad)?;
    if tag != 0x30 {
        return Err(bad);
    }
    let (len, rest) = read_length(rest)?;
    if rest.len() != len {
        return Err(bad);
    }
    let (r, rest) = read_integer(rest)?;
    let (s, rest) = read_integer(rest)?;
    if !rest.is_empty() {
        return Err(bad);
    }
    Ok((r, s))
}

/// A DER length, in the shortest form: one byte below 128, else `81 xx` (128 to 255) or `82 xx xx` (256 to 65535).
fn read_length(bytes: &[u8]) -> Result<(usize, &[u8]), Error> {
    let bad = Error::InvalidEncoding;
    match bytes {
        [n @ 0..=0x7F, rest @ ..] => Ok((usize::from(*n), rest)),
        [0x81, n @ 0x80..=0xFF, rest @ ..] => Ok((usize::from(*n), rest)),
        [0x82, hi @ 0x01..=0xFF, lo, rest @ ..] => Ok(((usize::from(*hi) << 8) | usize::from(*lo), rest)),
        _ => Err(bad),
    }
}

/// A DER `INTEGER` that is a non-negative number in the shortest form. A value that is zero, or
/// too long for 384 bits, is read as it is: zero as 0 and a long one as all-ones, so that the
/// range check in `verify` refuses it with the right error.
fn read_integer(bytes: &[u8]) -> Result<(Limbs, &[u8]), Error> {
    let bad = Error::InvalidEncoding;
    let (&tag, rest) = bytes.split_first().ok_or(bad)?;
    if tag != 0x02 {
        return Err(bad);
    }
    let (len, rest) = read_length(rest)?;
    if len == 0 || rest.len() < len {
        return Err(bad);
    }
    let (content, rest) = rest.split_at(len);
    if content[0] & 0x80 != 0 {
        return Err(bad); // negative
    }
    if content.len() > 1 && content[0] == 0 && content[1] & 0x80 == 0 {
        return Err(bad); // a needless leading zero
    }
    let digits = if content[0] == 0 { &content[1..] } else { content };
    if digits.len() > 48 {
        return Ok(([u64::MAX; 6], rest));
    }
    let mut padded = [0u8; 48];
    padded[48 - digits.len()..].copy_from_slice(digits);
    Ok((from_be(&padded), rest))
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

    fn hash_of(name: &str) -> Hash {
        match name.to_ascii_lowercase().replace('-', "").as_str() {
            "sha256" => Hash::Sha256,
            "sha384" => Hash::Sha384,
            "sha512" => Hash::Sha512,
            other => panic!("{other}"),
        }
    }

    /// Runs the lines of a Wycheproof file (see `wycheproof.py`): every `valid` case has to pass and
    /// every `invalid` one has to fail. A group whose key is refused has only `invalid` cases.
    fn run_wycheproof(text: &str) -> usize {
        let mut key: Result<VerifyingKey, Error> = Err(Error::InvalidPublicKey);
        let mut hash = Hash::Sha384;
        let mut count = 0;
        for line in text.lines().filter(|l| !l.starts_with('#')) {
            let f: Vec<&str> = line.split(' ').collect();
            if f[0] == "group" {
                hash = hash_of(f[2]);
                key = VerifyingKey::from_bytes(&unhex(f[3]));
            } else {
                let (id, result, flags) = (f[1], f[2], f[3]);
                let got = match &key {
                    Ok(k) => k.verify(hash, &unhex(f[4]), &unhex(f[5])),
                    Err(e) => Err(*e),
                };
                match result {
                    "valid" => assert_eq!(got, Ok(()), "case {id} {flags}"),
                    "invalid" => assert!(got.is_err(), "case {id} {flags} was accepted"),
                    other => panic!("case {id}: {other}"),
                }
                count += 1;
            }
        }
        count
    }

    #[test]
    fn wycheproof_p384_vectors() {
        // `ecdsa_secp384r1_{sha256,sha384,sha512}`: every case, valid and invalid, that the small file
        // keeps (the first three of each result and set of flags).
        let n = run_wycheproof(include_str!("testdata/wycheproof/ecdsa_p384.txt"));
        assert!(n >= 400, "{n} cases");
    }

    #[test]
    #[ignore]
    fn the_whole_wycheproof_p384_files_pass() {
        let dir = std::env::var("WYCHEPROOF_DIR").expect("set WYCHEPROOF_DIR to the folder that `wycheproof.py --all` wrote");
        let text = std::fs::read_to_string(format!("{dir}/ecdsa_p384.txt")).unwrap();
        println!("{} P-384 cases", run_wycheproof(&text));
    }

    const MESSAGE: &[u8] = b"a message that the test signs";

    /// (key, hash name, signature, malleable signature) from `make_p384_vectors.py`.
    fn made() -> Vec<(VerifyingKey, String, Vec<u8>, Vec<u8>)> {
        let mut out = Vec::new();
        let mut key = None;
        let mut last: Option<(String, Vec<u8>)> = None;
        for line in include_str!("testdata/p384_made.txt").lines().filter(|l| !l.starts_with('#')) {
            let f: Vec<&str> = line.split(' ').collect();
            match f[0] {
                "key" => key = Some(VerifyingKey::from_bytes(&unhex(&format!("04{}{}", f[1], f[2]))).unwrap()),
                "sig" => last = Some((f[1].to_string(), unhex(f[3]))),
                "sig_malleable" => {
                    let (name, sig) = last.take().unwrap();
                    out.push((key.clone().unwrap(), name, sig, unhex(f[3])));
                }
                _ => panic!("{line}"),
            }
        }
        out
    }

    #[test]
    fn made_signatures_under_each_hash_pass_and_a_changed_message_does_not() {
        let all = made();
        assert_eq!(all.len(), 12);
        for (key, name, sig, malleable) in &all {
            let hash = hash_of(name);
            assert_eq!(key.verify(hash, MESSAGE, sig), Ok(()), "{name}");
            // The signature with s replaced by n - s is valid too (ECDSA is malleable, see the module doc).
            assert_eq!(key.verify(hash, MESSAGE, malleable), Ok(()), "{name}, n - s");
            assert_eq!(key.verify(hash, b"another message", sig), Err(Error::VerificationFailed));
            // Another hash of the same message gives another number.
            let other = if hash == Hash::Sha384 { Hash::Sha512 } else { Hash::Sha384 };
            assert_eq!(key.verify(other, MESSAGE, sig), Err(Error::VerificationFailed));
        }
        // A signature of one key does not pass for another.
        let (k1, name, sig, _) = &all[0];
        let (k2, ..) = &all[3];
        assert_ne!(k1, k2);
        assert_eq!(k2.verify(hash_of(name), MESSAGE, sig), Err(Error::VerificationFailed));
    }

    #[test]
    fn a_public_key_is_97_bytes_of_a_point_of_the_curve() {
        let (key, ..) = &made()[0];
        let mut good = vec![4u8];
        for limbs in [&key.x, &key.y] {
            for limb in limbs.iter().rev() {
                good.extend_from_slice(&limb.to_be_bytes());
            }
        }
        assert_eq!(VerifyingKey::from_bytes(&good).as_ref(), Ok(key));
        let bad = Err(Error::InvalidPublicKey);
        assert_eq!(VerifyingKey::from_bytes(&[]), bad);
        assert_eq!(VerifyingKey::from_bytes(&good[..96]), bad);
        let mut longer = good.clone();
        longer.push(0);
        assert_eq!(VerifyingKey::from_bytes(&longer), bad);
        // The wrong tag: compressed, hybrid, infinity.
        for tag in [0u8, 2, 3, 6, 7] {
            let mut t = good.clone();
            t[0] = tag;
            assert_eq!(VerifyingKey::from_bytes(&t), bad, "tag {tag}");
        }
        // A point that is not on the curve.
        let mut off = good.clone();
        off[96] ^= 1;
        assert_eq!(VerifyingKey::from_bytes(&off), bad);
        // x or y as large as p (the same point written two ways) and all zeros and all ones.
        let p = unhex(P);
        let mut big_x = good.clone();
        big_x[1..49].copy_from_slice(&p);
        assert_eq!(VerifyingKey::from_bytes(&big_x), bad);
        let mut big_y = good.clone();
        big_y[49..].copy_from_slice(&p);
        assert_eq!(VerifyingKey::from_bytes(&big_y), bad);
        assert_eq!(VerifyingKey::from_bytes(&[&[4u8][..], &[0; 96]].concat()), bad);
        assert_eq!(VerifyingKey::from_bytes(&[&[4u8][..], &[0xFF; 96]].concat()), bad);
        // The generator is a point of the curve.
        let g = [&[4u8][..], &unhex(GX), &unhex(GY)].concat();
        assert!(VerifyingKey::from_bytes(&g).is_ok());
    }

    #[test]
    fn a_signature_is_strict_der_with_r_and_s_below_the_order() {
        let (key, name, sig, _) = &made()[1];
        let hash = hash_of(name);
        assert_eq!(key.verify(hash, MESSAGE, sig), Ok(()));
        let check = |bytes: &[u8]| key.verify(hash, MESSAGE, bytes);
        // Cut, extended, wrong tags.
        assert_eq!(check(&[]), Err(Error::InvalidEncoding));
        assert_eq!(check(&sig[..sig.len() - 1]), Err(Error::InvalidEncoding));
        let mut longer = sig.clone();
        longer.push(0);
        assert_eq!(check(&longer), Err(Error::InvalidEncoding));
        let mut wrong = sig.clone();
        wrong[0] = 0x31;
        assert_eq!(check(&wrong), Err(Error::InvalidEncoding));
        // Integers: zero, one, n, n + 1, a negative one, a padded one, an empty one.
        let seq = |r: &[u8], s: &[u8]| {
            let int = |v: &[u8]| [&[2u8, v.len() as u8][..], v].concat();
            let body = [int(r), int(s)].concat();
            [&[0x30u8, body.len() as u8][..], &body].concat()
        };
        let n = unhex(N);
        let n_signed = [&[0u8][..], &n].concat();
        let mut n_plus_one = n_signed.clone();
        *n_plus_one.last_mut().unwrap() += 1;
        let mut n_minus_one = n_signed.clone();
        *n_minus_one.last_mut().unwrap() -= 1;
        assert_eq!(check(&seq(&[0], &[1])), Err(Error::ScalarOutOfRange));
        assert_eq!(check(&seq(&[1], &[0])), Err(Error::ScalarOutOfRange));
        assert_eq!(check(&seq(&n_signed, &[1])), Err(Error::ScalarOutOfRange));
        assert_eq!(check(&seq(&[1], &n_signed)), Err(Error::ScalarOutOfRange));
        assert_eq!(check(&seq(&n_plus_one, &[1])), Err(Error::ScalarOutOfRange));
        assert_eq!(check(&seq(&[1], &[0xFF; 49].iter().enumerate().map(|(i, &b)| if i == 0 { 0 } else { b }).collect::<Vec<u8>>())), Err(Error::ScalarOutOfRange));
        // Just below n gets as far as the check of the signature.
        assert_eq!(check(&seq(&n_minus_one, &[1])), Err(Error::VerificationFailed));
        assert_eq!(check(&seq(&[0x80], &[1])), Err(Error::InvalidEncoding));
        assert_eq!(check(&seq(&[0xFF], &[1])), Err(Error::InvalidEncoding));
        assert_eq!(check(&seq(&[0, 1], &[1])), Err(Error::InvalidEncoding));
        assert_eq!(check(&seq(&[], &[1])), Err(Error::InvalidEncoding));
        let body = &sig[2..];
        assert!(body.len() < 128);
        // Bytes after the second integer, inside the sequence.
        let extra = [body, &[2, 1, 1][..]].concat();
        assert_eq!(check(&[&[0x30, extra.len() as u8][..], &extra].concat()), Err(Error::InvalidEncoding));
        // A body of exactly 127 bytes, the longest that the short form holds.
        let mut b127 = vec![2u8, 1, 1, 2, 122];
        b127.extend(vec![1u8; 122]);
        assert_eq!(b127.len(), 127);
        assert_eq!(check(&[&[0x30, 0x7F][..], &b127].concat()), Err(Error::ScalarOutOfRange));
        assert_eq!(check(&[&[0x30, 0x81, 0x7F][..], &b127].concat()), Err(Error::InvalidEncoding));
        // Lengths: BER long forms where the short one fits, and a length that is too small.
        assert_eq!(check(&[&[0x30, 0x81, body.len() as u8][..], body].concat()), Err(Error::InvalidEncoding));
        assert_eq!(check(&[&[0x30, 0x82, 0, body.len() as u8][..], body].concat()), Err(Error::InvalidEncoding));
        assert_eq!(check(&[0x30, 0x81, 0x06, 2, 1, 1, 2, 1, 1]), Err(Error::InvalidEncoding));
        assert_eq!(check(&[0x30, 0x80, 2, 1, 1, 2, 1, 1, 0, 0]), Err(Error::InvalidEncoding));
        assert_eq!(check(&[0x30, 0x06, 2, 0x81, 0x01, 1, 2, 1, 1]), Err(Error::InvalidEncoding));
        assert_eq!(check(&[0x30, 0x05, 2, 1, 1, 2, 1, 1]), Err(Error::InvalidEncoding));
        assert_eq!(check(&[0x30, 0x07, 2, 1, 1, 2, 1, 1]), Err(Error::InvalidEncoding));
    }

    #[test]
    fn no_input_makes_a_verifier_panic() {
        let (key, ..) = &made()[0];
        let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
        for len in 0..120usize {
            let sig: Vec<u8> = (0..len)
                .map(|i| {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    if i == 0 { 0x30 } else { (x >> 24) as u8 }
                })
                .collect();
            let _ = key.verify(Hash::Sha384, b"", &sig);
            let _ = VerifyingKey::from_bytes(&sig);
        }
        for _ in 0..200 {
            let bytes: Vec<u8> = (0..97)
                .map(|i| {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    if i == 0 { 4 } else { (x >> 24) as u8 }
                })
                .collect();
            assert!(VerifyingKey::from_bytes(&bytes).is_err());
        }
    }

    #[test]
    fn the_point_arithmetic_agrees_with_the_group_law() {
        // 2G = G + G, 3G computed two ways, n * G is the point at infinity, and (n - 1) G = -G.
        let c = Curve::new();
        let affine = |q: &Point| -> (Limbs, Limbs) {
            let zinv = c.p.inv(&q.z);
            let z2 = c.p.mul(&zinv, &zinv);
            (c.p.from_mont(&c.p.mul(&q.x, &z2)), c.p.from_mont(&c.p.mul(&q.y, &c.p.mul(&z2, &zinv))))
        };
        let two = c.double(&c.g);
        assert_eq!(affine(&c.add(&c.g, &c.g)), affine(&two));
        assert_eq!(affine(&c.add(&two, &c.g)), affine(&c.add(&c.g, &two)));
        let (x2, y2) = affine(&two);
        assert!(c.on_curve(&c.p.to_mont(&x2), &c.p.to_mont(&y2)));
        // 2G, from the standard (known value of x(2G)).
        assert_eq!(
            x2,
            from_hex("08d999057ba3d2d969260045c55b97f089025959a6f434d651d207d19fb96e9e4fe0e86ebe0e64f85b96a9c75295df61")
        );
        let n = from_hex(N);
        assert!(is_zero(&c.double_scalar_mul(&n, &[0; 6], &c.g).z));
        let mut n_minus_one = n;
        n_minus_one[0] -= 1;
        let minus_g = c.double_scalar_mul(&n_minus_one, &[0; 6], &c.g);
        let (gx, gy) = affine(&c.g);
        let (mx, my) = affine(&minus_g);
        assert_eq!(mx, gx);
        assert_eq!(c.p.add(&c.p.to_mont(&my), &c.p.to_mont(&gy)), [0; 6]);
        // u1 * G + u2 * G = (u1 + u2) G, with both bits set at the same places (the "both" table entry).
        let sum = c.double_scalar_mul(&[5, 0, 0, 0, 0, 0], &[3, 0, 0, 0, 0, 0], &c.g);
        assert_eq!(affine(&sum), affine(&c.double_scalar_mul(&[8, 0, 0, 0, 0, 0], &[0; 6], &c.g)));
    }
}
