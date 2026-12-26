//! Poly1305, the one-time authenticator of RFC 8439 (sections 2.5 and 2.5.1).
//!
//! The tag is `((m_1 r^q + ... + m_q r) mod (2^130 - 5)) + s` modulo 2^128,
//! where `m_i` are the 16-byte blocks of the message read as little-endian
//! numbers with a 1 bit added above them, and `(r, s)` is the 32-byte key.
//! **A key may be used for one message only**: two messages under one key reveal
//! `r` and let anyone forge. [`crate::aead`] makes a fresh key per message.
//!
//! # How the arithmetic is written
//!
//! A number mod `p = 2^130 - 5` is kept as five limbs in radix 2^26:
//! `h = h0 + h1*2^26 + h2*2^52 + h3*2^78 + h4*2^104`. The limbs are plain
//! `u64`s. Everything is a sum of products of limbs, a shift or a mask, in this
//! order, with no data-dependent branch or index:
//!
//! 1. `h + m`, limb by limb ([`Poly1305::block`]).
//! 2. The product with `r` ([`mul`]). Because `2^130 = 5 (mod p)`, the part of
//!    the product above `2^130` comes back multiplied by 5, so `mul` multiplies
//!    by `5 * r_j` where a product limb would pass limb 4.
//! 3. A carry pass ([`carry`]) that moves everything above 26 bits to the next
//!    limb and the part above 2^130 (times 5) to limb 0.
//! 4. After the last block, [`freeze`] makes the number unique in `0..p` without
//!    a branch, and `s` is added modulo 2^128.
//!
//! Each of the four is one small function over arrays of limbs, and each is
//! proved equal to arithmetic mod `p` on its own (see "Status" below).
//!
//! # Why nothing overflows
//!
//! Let `M = 2^26 - 1`. The key's `r` is clamped (RFC section 2.5: some bits are
//! cleared), so it has at most 124 bits and each limb `r_j < 2^26`; then
//! `5 * r_j < 5 * 2^26 < 2^29`.
//!
//! * After [`carry`], limbs 0, 2, 3 and 4 are at most `M`. Limb 1 is at most
//!   `M` plus the last carry, which is below 2^11 (see the last point). So every
//!   limb is below `2^26 + 2^11`.
//! * `h + m` adds a block limb, each below 2^26 (limb 4 below 2^25, since it has
//!   the 1 bit of the block in it): every limb is below `2^27 + 2^11 < 2^28`.
//! * In [`mul`] every product is below `2^28 * 2^29 = 2^57`, and each of the
//!   five output sums has five products: below `5 * 2^57 < 2^60 < 2^64`.
//! * In [`carry`] the carry out of limb 0 is below `2^60 / 2^26 = 2^34`. Each
//!   later limb then gets at most `2^60 + 2^34 + 2^8`, still below `2^64`, and
//!   gives a carry of at most `2^34 + 2^8`. The carry out of limb 4, times 5,
//!   is at most `5 * 2^34 + 5 * 2^8 < 2^37`, so limb 0 stays below
//!   `2^26 + 2^37`, and its own carry, which is added to limb 1, is at most
//!   1281, below `2^11`.
//!
//! These bounds use only the sizes of the limbs. With a clamped `r` the sums are
//! smaller still, and that last carry is at most 37.
//!
//! No sum or product here can reach 2^64. The tests run with overflow checks on
//! and would stop at any that did.
//!
//! # Timing
//!
//! The 64-bit multiplications take the same time for any value on current x86-64
//! and 64-bit Arm cores, but that is a property of the processor and not of this
//! code, and some old cores differ. The compiler could in principle turn a mask
//! below into a branch; no machine checks the compiled code for it. See the
//! README.
//!
//! # Status
//!
//! Plain Rust, tested on RFC 8439's example (2.5.2) and test vectors (A.3) and
//! against a reference with no limbs (the tests below). It is proved: the text
//! between the marks `BEGIN poly1305/src/poly1305.rt` and
//! `END poly1305/src/poly1305.rt` is that of `poly1305/src/poly1305.rt`
//! without its contracts, which Rattle proves equal to RFC 8439, section 2.5
//! (`poly1305/specs/Lib.antt`): `mac` gives the RFC's tag, and so do `new`,
//! any sequence of `update`s and `finish`, however the message is split. The
//! proof says what holds when a function returns; that the bounds above keep
//! every sum below 2^64, so that the code never stops, is argued here and
//! tested, not proved. The README says what the proof covers. It has had no
//! outside review, and nothing checks by machine that its running time is
//! independent of the secrets.

// BEGIN poly1305/src/poly1305.rt, without its clauses. The test `proved::text_is_that_of_poly1305_rt` checks it.
/// Bytes in a one-time key: `r` (16) then `s` (16).
pub const KEY_LEN: usize = 32;
/// Bytes in a tag.
pub const TAG_LEN: usize = 16;
/// Bytes in a block of the message.
const BLOCK: usize = 16;

const M: u64 = (1 << 26) - 1;
/// The 1 bit above a full 16-byte block, which is bit 128 = bit 24 of limb 4.
const BLOCK_BIT: u64 = 1 << 24;
/// The bits of `r` that RFC 8439 section 2.5 keeps (a clamp): the top four bits
/// of bytes 3, 7, 11 and 15 and the bottom two bits of bytes 4, 8 and 12 are 0.
const CLAMP: u128 = 0x0fff_fffc_0fff_fffc_0fff_fffc_0fff_ffff;

type Limbs = [u64; 5];

/// Splits a number below 2^130 into limbs of 26 bits.
fn limbs(t: u128) -> Limbs {
    [
        (t as u64) & M,
        ((t >> 26) as u64) & M,
        ((t >> 52) as u64) & M,
        ((t >> 78) as u64) & M,
        (t >> 104) as u64,
    ]
}

/// `a * r mod p`, not yet carried. `r` limbs must be below 2^26.
fn mul(a: &Limbs, r: &Limbs) -> Limbs {
    // 5 * r_j, for the terms that pass 2^130.
    let s = [0, 5 * r[1], 5 * r[2], 5 * r[3], 5 * r[4]];
    [
        a[0] * r[0] + a[1] * s[4] + a[2] * s[3] + a[3] * s[2] + a[4] * s[1],
        a[0] * r[1] + a[1] * r[0] + a[2] * s[4] + a[3] * s[3] + a[4] * s[2],
        a[0] * r[2] + a[1] * r[1] + a[2] * r[0] + a[3] * s[4] + a[4] * s[3],
        a[0] * r[3] + a[1] * r[2] + a[2] * r[1] + a[3] * r[0] + a[4] * s[4],
        a[0] * r[4] + a[1] * r[3] + a[2] * r[2] + a[3] * r[1] + a[4] * r[0],
    ]
}

/// Moves the bits above 26 of each limb to the next one, and the bits above 2^130
/// (times 5, since `2^130 = 5 mod p`) to limb 0. The value mod `p` is unchanged.
fn carry(h: &mut Limbs) {
    let mut c = 0;
    for limb in h.iter_mut() {
        *limb += c;
        c = *limb >> 26;
        *limb &= M;
    }
    h[0] += 5 * c;
    c = h[0] >> 26;
    h[0] &= M;
    h[1] += c;
}

/// The one number in `0..p` that is equal to `h` mod `p`, as limbs below 2^26,
/// without a branch on `h`. The input limbs must be below `2^26 + 2^11`.
fn freeze(mut h: Limbs) -> Limbs {
    // The first pass leaves all limbs at most M, except limb 1 which may be one
    // more. The second ends all limbs at most M: a wrap past 2^130 can only
    // happen if limbs 1 to 4 were all M, and then they are 0 after it.
    carry(&mut h);
    carry(&mut h);
    // g = h + 5. If h >= p = 2^130 - 5, then g >= 2^130 and its limb 4 reaches
    // bit 26: that bit is `ge`. Then h - p is g without that bit. Otherwise h
    // stays. `ge` is 0 or 1 and is turned into a mask, never into a branch.
    let mut g = [0u64; 5];
    let mut c = 5;
    for i in 0..5 {
        g[i] = h[i] + c;
        c = g[i] >> 26;
        g[i] &= M;
    }
    let mask = 0u64.wrapping_sub(c);
    let mut out = [0u64; 5];
    for i in 0..5 {
        out[i] = (h[i] & !mask) | (g[i] & mask);
    }
    out
}

/// An unfinished Poly1305 computation. Feed it the message with [`update`] in
/// any pieces, then call [`finish`].
///
/// [`update`]: Poly1305::update
/// [`finish`]: Poly1305::finish
pub struct Poly1305 {
    r: Limbs,
    s: u128,
    h: Limbs,
    buf: [u8; BLOCK],
    used: usize,
}

impl Poly1305 {
    /// Starts a computation with a one-time key (`r` then `s`). `r` is clamped here.
    pub fn new(key: &[u8; KEY_LEN]) -> Poly1305 {
        let mut r = [0u8; 16];
        let mut s = [0u8; 16];
        r.copy_from_slice(&key[..16]);
        s.copy_from_slice(&key[16..]);
        Poly1305 {
            r: limbs(u128::from_le_bytes(r) & CLAMP),
            s: u128::from_le_bytes(s),
            h: [0; 5],
            buf: [0; BLOCK],
            used: 0,
        }
    }

    /// `h = (h + m) * r` for one block `m`, where `top` is the bit above the block.
    fn block(&mut self, m: &[u8; BLOCK], top: u64) {
        let mut a = limbs(u128::from_le_bytes(*m));
        a[4] += top;
        for (x, y) in a.iter_mut().zip(self.h) {
            *x += y;
        }
        self.h = mul(&a, &self.r);
        carry(&mut self.h);
    }

    /// Adds `data` to the message.
    pub fn update(&mut self, mut data: &[u8]) {
        if self.used > 0 {
            let take = (BLOCK - self.used).min(data.len());
            self.buf[self.used..self.used + take].copy_from_slice(&data[..take]);
            self.used += take;
            data = &data[take..];
            if self.used < BLOCK {
                return;
            }
            let full = self.buf;
            self.block(&full, BLOCK_BIT);
            self.used = 0;
        }
        let mut blocks = data.chunks_exact(BLOCK);
        for chunk in blocks.by_ref() {
            let mut m = [0u8; BLOCK];
            m.copy_from_slice(chunk);
            self.block(&m, BLOCK_BIT);
        }
        let rest = blocks.remainder();
        self.buf[..rest.len()].copy_from_slice(rest);
        self.used = rest.len();
    }

    /// Ends the message with zeros up to the next multiple of 16 bytes, as the
    /// AEAD construction does (RFC 8439 section 2.8). The zeros are part of the
    /// message here: they make a full block. Does nothing at a block boundary.
    pub fn pad_to_block(&mut self) {
        if self.used > 0 {
            let zeros = [0u8; BLOCK];
            self.update(&zeros[..BLOCK - self.used]);
        }
    }

    /// The tag of everything given to [`update`](Poly1305::update).
    pub fn finish(mut self) -> [u8; TAG_LEN] {
        if self.used > 0 {
            // The last, short block: a 1 byte after the data, zeros after that,
            // and no bit above the block.
            let mut m = [0u8; BLOCK];
            m[..self.used].copy_from_slice(&self.buf[..self.used]);
            m[self.used] = 1;
            self.block(&m, 0);
        }
        let h = freeze(self.h);
        // h < 2^130; only its low 128 bits are added to s, modulo 2^128. Bits
        // above 127 fall off the left of the u128 shifts.
        let mut t = 0u128;
        for (i, limb) in h.iter().enumerate() {
            t = t.wrapping_add(u128::from(*limb) << (26 * i));
        }
        t.wrapping_add(self.s).to_le_bytes()
    }
}

/// The tag of `msg` under a one-time `key`.
pub fn mac(key: &[u8; KEY_LEN], msg: &[u8]) -> [u8; TAG_LEN] {
    let mut p = Poly1305::new(key);
    p.update(msg);
    p.finish()
}
// END poly1305/src/poly1305.rt

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rfc8439_vectors::{arr, unhex, MACS};
    use std::cmp::Ordering;

    // A plain reference: numbers are `Vec<u32>` (little-endian words) with
    // schoolbook arithmetic, and the reduction mod 2^130 - 5 is done the way the
    // RFC says. It shares no code and no representation with the limbs above.
    type Big = Vec<u32>;

    fn trim(mut a: Big) -> Big {
        while a.last() == Some(&0) {
            a.pop();
        }
        a
    }
    fn from_le(bytes: &[u8]) -> Big {
        trim(bytes.chunks(4).map(|c| {
            let mut w = [0u8; 4];
            w[..c.len()].copy_from_slice(c);
            u32::from_le_bytes(w)
        }).collect())
    }
    fn from_u64(x: u64) -> Big {
        trim(vec![x as u32, (x >> 32) as u32])
    }
    fn add(a: &Big, b: &Big) -> Big {
        let mut out = Vec::new();
        let mut carry = 0u64;
        for i in 0..a.len().max(b.len()) {
            let t = u64::from(*a.get(i).unwrap_or(&0)) + u64::from(*b.get(i).unwrap_or(&0)) + carry;
            out.push(t as u32);
            carry = t >> 32;
        }
        out.push(carry as u32);
        trim(out)
    }
    fn mul(a: &Big, b: &Big) -> Big {
        let mut out = vec![0u32; a.len() + b.len() + 1];
        for (i, x) in a.iter().enumerate() {
            let mut carry = 0u64;
            for (j, y) in b.iter().enumerate() {
                let t = u64::from(*x) * u64::from(*y) + u64::from(out[i + j]) + carry;
                out[i + j] = t as u32;
                carry = t >> 32;
            }
            out[i + b.len()] = carry as u32;
        }
        trim(out)
    }
    fn cmp(a: &Big, b: &Big) -> Ordering {
        a.len().cmp(&b.len()).then_with(|| a.iter().rev().cmp(b.iter().rev()))
    }
    fn sub(a: &Big, b: &Big) -> Big {
        assert!(cmp(a, b) != Ordering::Less);
        let mut out = Vec::new();
        let mut borrow = 0i64;
        for i in 0..a.len() {
            let mut t = i64::from(a[i]) - i64::from(*b.get(i).unwrap_or(&0)) - borrow;
            borrow = i64::from(t < 0);
            if t < 0 {
                t += 1 << 32;
            }
            out.push(t as u32);
        }
        trim(out)
    }
    fn shl(a: &Big, n: usize) -> Big {
        let mut out = vec![0u32; n / 32];
        let b = n % 32;
        let mut carry = 0u32;
        for &w in a {
            out.push(if b == 0 { w } else { (w << b) | carry });
            carry = if b == 0 { 0 } else { w >> (32 - b) };
        }
        out.push(carry);
        trim(out)
    }
    fn shr(a: &Big, n: usize) -> Big {
        let b = n % 32;
        let mut out = Vec::new();
        for i in n / 32..a.len() {
            let hi = if b > 0 && i + 1 < a.len() { a[i + 1] << (32 - b) } else { 0 };
            out.push((a[i] >> b) | hi);
        }
        trim(out)
    }
    fn low(a: &Big, bits: usize) -> Big {
        let mut out: Big = a.iter().take(bits.div_ceil(32)).copied().collect();
        if bits % 32 != 0 && out.len() == bits.div_ceil(32) {
            *out.last_mut().unwrap() &= (1u32 << (bits % 32)) - 1;
        }
        trim(out)
    }
    fn p() -> Big {
        sub(&shl(&vec![1], 130), &vec![5])
    }
    fn mod_p(mut a: Big) -> Big {
        loop {
            let hi = shr(&a, 130);
            if hi.is_empty() {
                break;
            }
            a = add(&low(&a, 130), &mul(&hi, &vec![5]));
        }
        while cmp(&a, &p()) != Ordering::Less {
            a = sub(&a, &p());
        }
        a
    }
    fn to_16_bytes(a: &Big) -> [u8; 16] {
        let mut out = [0u8; 16];
        for (i, w) in a.iter().take(4).enumerate() {
            out[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
        }
        out
    }

    /// The tag by the book, with the clamp written byte by byte as in the RFC.
    fn reference(key: &[u8; 32], msg: &[u8]) -> [u8; 16] {
        let mut r = [0u8; 16];
        r.copy_from_slice(&key[..16]);
        for i in [3, 7, 11, 15] {
            r[i] &= 15;
        }
        for i in [4, 8, 12] {
            r[i] &= 252;
        }
        let (r, s) = (from_le(&r), from_le(&key[16..]));
        let mut acc = Big::new();
        for chunk in msg.chunks(16) {
            let mut bytes = chunk.to_vec();
            bytes.push(1);
            acc = mod_p(mul(&add(&acc, &from_le(&bytes)), &r));
        }
        to_16_bytes(&low(&add(&acc, &s), 128))
    }

    fn value(h: &Limbs) -> Big {
        let mut v = Big::new();
        for (i, limb) in h.iter().enumerate() {
            v = add(&v, &shl(&from_u64(*limb), 26 * i));
        }
        v
    }

    /// A fixed pseudo-random sequence (xorshift64*), so a failure can be repeated.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
        }
        /// Bytes that are often all 0, all 255 or runs of them: the cases where carries happen.
        fn bytes(&mut self, n: usize) -> Vec<u8> {
            let mode = self.next() % 4;
            (0..n)
                .map(|_| match mode {
                    0 => 0xff,
                    1 => if self.next() % 8 == 0 { self.next() as u8 } else { 0xff },
                    _ => self.next() as u8,
                })
                .collect()
        }
    }

    #[test]
    fn rfc8439_2_5_2_and_the_ordinary_vectors_of_appendix_a3() {
        // The example of 2.5.2 and vectors 1 to 4 of A.3.
        for (i, v) in MACS[..5].iter().enumerate() {
            let key: [u8; 32] = arr(v.key);
            assert_eq!(mac(&key, &unhex(v.data)), arr::<16>(v.tag), "vector {i}");
        }
    }

    /// The RFC's edge cases for the final reduction, and then the same reduction
    /// against the plain implementation on many limb patterns. One test, because
    /// a fault in the reduction breaks both and nothing else.
    #[test]
    fn the_final_reduction_on_the_rfc_edge_cases_and_on_every_limb_pattern() {
        // Vectors 5 to 11 of A.3: results at and just below 2^130 - 5, a
        // sum with s that passes 2^128, and 131-bit intermediate results.
        for (i, v) in MACS[5..].iter().enumerate() {
            let key: [u8; 32] = arr(v.key);
            assert_eq!(mac(&key, &unhex(v.data)), arr::<16>(v.tag), "vector {}", i + 5);
        }
        freezing_gives_the_one_number_below_p_for_any_limbs();
    }

    #[test]
    fn r_is_clamped_before_use() {
        // Bits that the clamp clears must not change the tag.
        let mut key = [0x55u8; 32];
        let msg = [0xa7u8; 40];
        let tag = mac(&key, &msg);
        for byte in [3, 7, 11, 15] {
            key[byte] |= 0xf0;
        }
        for byte in [4, 8, 12] {
            key[byte] |= 0x03;
        }
        assert_eq!(mac(&key, &msg), tag);
        // And a bit that the clamp keeps does change it.
        key[0] ^= 1;
        assert_ne!(mac(&key, &msg), tag);
    }

    #[test]
    fn any_way_of_feeding_the_message_gives_the_same_tag() {
        let key = [0x42u8; 32];
        let msg: Vec<u8> = (0..70u32).map(|i| (i * 31 + 5) as u8).collect();
        for len in 0..=msg.len() {
            let whole = mac(&key, &msg[..len]);
            for cut in 0..=len {
                let mut p = Poly1305::new(&key);
                p.update(&msg[..cut]);
                p.update(&msg[cut..len]);
                assert_eq!(p.finish(), whole, "length {len}, cut {cut}");
            }
            let mut p = Poly1305::new(&key);
            for byte in &msg[..len] {
                p.update(std::slice::from_ref(byte));
            }
            assert_eq!(p.finish(), whole, "length {len}, byte by byte");
        }
    }

    #[test]
    fn padding_to_a_block_adds_zeros_and_nothing_at_a_boundary() {
        let key = [0x13u8; 32];
        for len in 0..=48usize {
            let msg = vec![0xc3u8; len];
            let mut padded = Poly1305::new(&key);
            padded.update(&msg);
            padded.pad_to_block();
            let mut by_hand = msg.clone();
            by_hand.resize(len.div_ceil(16) * 16, 0);
            assert_eq!(padded.finish(), mac(&key, &by_hand), "length {len}");
        }
    }

    #[test]
    fn it_agrees_with_a_plain_big_number_implementation() {
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        for case in 0..3000 {
            let key: [u8; 32] = rng.bytes(32).try_into().unwrap();
            let len = (rng.next() % 100) as usize;
            let msg = rng.bytes(len);
            assert_eq!(mac(&key, &msg), reference(&key, &msg), "case {case}");
        }
    }

    #[test]
    fn the_reference_itself_gives_the_rfc_tags() {
        // So that the test above compares against something that is right.
        for v in &MACS {
            let key: [u8; 32] = arr(v.key);
            assert_eq!(reference(&key, &unhex(v.data)), arr::<16>(v.tag));
        }
    }

    fn freezing_gives_the_one_number_below_p_for_any_limbs() {
        // `freeze` takes limbs up to 2^26 + 2^11 - 1 (what `carry` can leave).
        let top = (1u64 << 26) + (1 << 11) - 1;
        let edge = [0, 1, 4, 5, 6, M - 5, M - 4, M - 1, M, M + 1, top - 1, top];
        let mut rng = Rng(12345);
        let mut tried = 0;
        for case in 0..20000u32 {
            let mut h = [0u64; 5];
            for limb in h.iter_mut() {
                *limb = if case % 3 == 0 {
                    edge[(rng.next() % edge.len() as u64) as usize]
                } else if case % 3 == 1 {
                    if rng.next() % 2 == 0 { M } else { edge[(rng.next() % 4) as usize] }
                } else {
                    rng.next() % (top + 1)
                };
            }
            let out = freeze(h);
            assert!(out.iter().all(|&x| x <= M), "limbs {h:?} gave {out:?}");
            assert_eq!(value(&out), mod_p(value(&h)), "limbs {h:?}");
            tried += 1;
        }
        assert_eq!(tried, 20000);
        // The numbers at p itself, p + 1 and p + 2, which must come out as 0, 1 and 2.
        let p_limbs = [M - 4, M, M, M, M];
        for delta in 0..3u64 {
            let mut h = p_limbs;
            h[0] += delta;
            assert_eq!(value(&freeze(h)), mod_p(value(&h)));
        }
    }
}

#[cfg(test)]
mod proved {
    /// `poly1305/src/poly1305.rt` without what rustc can't read or reads elsewhere: its header
    /// (inner attributes, comments but not doc comments, `ghost` imports, `use` lines and blank
    /// lines), and each `requires` or `ensures` clause, to the line where its braces close. A
    /// signature whose clauses go takes back the `{` that followed them.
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
    fn text_is_that_of_poly1305_rt() {
        let here = include_str!("poly1305.rs");
        let begin = here
            .lines()
            .position(|l| l.starts_with("// BEGIN poly1305/src/poly1305.rt"))
            .expect("the mark BEGIN");
        let end = here.lines().position(|l| l == "// END poly1305/src/poly1305.rt").expect("the mark END");
        let between: Vec<String> = here.lines().skip(begin + 1).take(end - begin - 1).map(String::from).collect();
        let proved = without_clauses(include_str!("../poly1305/src/poly1305.rt"));
        for (i, (a, b)) in between.iter().zip(&proved).enumerate() {
            assert_eq!(a, b, "line {} after the mark BEGIN differs from poly1305/src/poly1305.rt", i + 1);
        }
        assert_eq!(between.len(), proved.len(), "poly1305.rs and poly1305/src/poly1305.rt have different lengths");
    }
}
