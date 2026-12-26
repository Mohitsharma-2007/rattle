//! SHA-2: 256, 384 and 512.
//!
//! FIPS 180-4. SHA-384 is SHA-512 with other starting values, cut to 48 bytes.
//!
//! SHA-256 is proved: the text between the marks `BEGIN src/sha256.rt` and
//! `END src/sha256.rt` is that of `src/sha256.rt` without its contracts, which
//! Rattle proves equal to FIPS 180-4 (`specs/Lib.antt`). The README says what
//! the proof covers.
//!
//! SHA-512 and SHA-384 are proved the same way: the text between the marks
//! `BEGIN sha512/src/sha512.rt` and `END sha512/src/sha512.rt` is that of
//! `sha512/src/sha512.rt` without its contracts, which Rattle proves equal to
//! FIPS 180-4 (`sha512/specs/Lib.antt`).

// BEGIN src/sha256.rt, without its clauses. The test `proved::text_is_that_of_sha256_rt` checks it.
const H256: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
    0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];
const K256: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1,
    0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3,
    0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786,
    0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147,
    0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
    0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
    0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a,
    0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208,
    0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

fn pad(msg: &[u8], block_len: usize, bitlen: u128, len_bytes: usize) -> Vec<u8> {
    let mut out = msg.to_vec();
    out.push(0x80);
    // Pad with zeros until the length is a multiple of block_len, then
    // append the bit length as big-endian, on len_bytes bytes: 8 for
    // SHA-256. SHA-512 no longer comes here: `State512` pads on its own.
    while out.len() % block_len != block_len - len_bytes {
        out.push(0);
    }
    out.extend_from_slice(&bitlen.to_be_bytes()[16 - len_bytes..]);
    out
}

fn compress256(h: &mut [u32; 8], block: &[u8]) {
    let mut w = [0u32; 64];
    for i in 0..16 {
        w[i] = u32::from_be_bytes([
            block[4 * i], block[4 * i + 1], block[4 * i + 2], block[4 * i + 3],
        ]);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }
    let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
        (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
    for i in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ ((!e) & g);
        let t1 = hh
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(K256[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let t2 = s0.wrapping_add(maj);
        hh = g; g = f; f = e; e = d.wrapping_add(t1);
        d = c; c = b; b = a; a = t1.wrapping_add(t2);
    }
    h[0] = h[0].wrapping_add(a); h[1] = h[1].wrapping_add(b);
    h[2] = h[2].wrapping_add(c); h[3] = h[3].wrapping_add(d);
    h[4] = h[4].wrapping_add(e); h[5] = h[5].wrapping_add(f);
    h[6] = h[6].wrapping_add(g); h[7] = h[7].wrapping_add(hh);
}

/// The digest of a message once its whole blocks have left the hash value `h`:
/// `rest` is the bytes after them, and `bitlen` the length of the whole
/// message in bits. `sha256` and `Sha256::finish` both end here.
fn finish256(mut h: [u32; 8], rest: &[u8], bitlen: u128) -> [u8; 32] {
    let padded = pad(rest, 64, bitlen, 8);
    for block in padded.chunks(64) {
        compress256(&mut h, block);
    }
    let mut out = [0u8; 32];
    for i in 0..8 {
        out[4 * i..4 * i + 4].copy_from_slice(&h[i].to_be_bytes());
    }
    out
}

/// SHA-256 of `msg` (FIPS 180-4).
pub fn sha256(msg: &[u8]) -> [u8; 32] {
    finish256(H256, msg, (msg.len() as u128) * 8)
}

/// Streaming SHA-256: feed the message in pieces, finish once.
///
/// For TLS records and large uploads, where the whole message is not in memory
/// at once. `new`, `update`, `finish` mirror the shape every hasher has; the
/// compression round is the same `compress256` the one-shot `sha256` uses, and
/// both end in `finish256`, so there is one implementation to prove, not two.
///
/// `Clone` copies the state so far. `h.clone().finish()` reads the digest of
/// what `h` has seen, and `h` goes on: this is how TLS 1.3 reads its transcript
/// hash in the middle of the handshake (RFC 9846, section 4.1). The copy holds
/// at most 63 buffered bytes, so it is cheap.
#[derive(Clone)]
pub struct Sha256 {
    state: [u32; 8],
    buf: Vec<u8>,
    len: u128,
}

impl Sha256 {
    pub fn new() -> Self {
        Sha256 { state: H256, buf: Vec::new(), len: 0 }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.len += data.len() as u128;
        // First the block that an earlier call left unfinished.
        if !self.buf.is_empty() {
            let take = data.len().min(64 - self.buf.len());
            self.buf.extend_from_slice(&data[..take]);
            data = &data[take..];
            if self.buf.len() < 64 {
                return;
            }
            compress256(&mut self.state, &self.buf);
            self.buf.clear();
        }
        // Whole blocks are read where they lie. Only the rest is kept, at
        // most 63 bytes, so the time grows with the length of the data.
        let blocks = data.chunks_exact(64);
        self.buf.extend_from_slice(blocks.remainder());
        for block in blocks {
            compress256(&mut self.state, block);
        }
    }

    pub fn finish(self) -> [u8; 32] {
        finish256(self.state, &self.buf, self.len * 8)
    }
}

impl Default for Sha256 {
    fn default() -> Self { Self::new() }
}
// END src/sha256.rt

// BEGIN sha512/src/sha512.rt, without its clauses. The test `proved::text_is_that_of_sha512_rt` checks it.
const H512: [u64; 8] = [
    0x6a09e667f3bcc908, 0xbb67ae8584caa73b, 0x3c6ef372fe94f82b,
    0xa54ff53a5f1d36f1, 0x510e527fade682d1, 0x9b05688c2b3e6c1f,
    0x1f83d9abfb41bd6b, 0x5be0cd19137e2179,
];

const H384: [u64; 8] = [
    0xcbbb9d5dc1059ed8, 0x629a292a367cd507, 0x9159015a3070dd17,
    0x152fecd8f70e5939, 0x67332667ffc00b31, 0x8eb44a8768581511,
    0xdb0c2e0d64f98fa7, 0x47b5481dbefa4fa4,
];

const K512: [u64; 80] = [
    0x428a2f98d728ae22, 0x7137449123ef65cd, 0xb5c0fbcfec4d3b2f, 0xe9b5dba58189dbbc,
    0x3956c25bf348b538, 0x59f111f1b605d019, 0x923f82a4af194f9b, 0xab1c5ed5da6d8118,
    0xd807aa98a3030242, 0x12835b0145706fbe, 0x243185be4ee4b28c, 0x550c7dc3d5ffb4e2,
    0x72be5d74f27b896f, 0x80deb1fe3b1696b1, 0x9bdc06a725c71235, 0xc19bf174cf692694,
    0xe49b69c19ef14ad2, 0xefbe4786384f25e3, 0x0fc19dc68b8cd5b5, 0x240ca1cc77ac9c65,
    0x2de92c6f592b0275, 0x4a7484aa6ea6e483, 0x5cb0a9dcbd41fbd4, 0x76f988da831153b5,
    0x983e5152ee66dfab, 0xa831c66d2db43210, 0xb00327c898fb213f, 0xbf597fc7beef0ee4,
    0xc6e00bf33da88fc2, 0xd5a79147930aa725, 0x06ca6351e003826f, 0x142929670a0e6e70,
    0x27b70a8546d22ffc, 0x2e1b21385c26c926, 0x4d2c6dfc5ac42aed, 0x53380d139d95b3df,
    0x650a73548baf63de, 0x766a0abb3c77b2a8, 0x81c2c92e47edaee6, 0x92722c851482353b,
    0xa2bfe8a14cf10364, 0xa81a664bbc423001, 0xc24b8b70d0f89791, 0xc76c51a30654be30,
    0xd192e819d6ef5218, 0xd69906245565a910, 0xf40e35855771202a, 0x106aa07032bbd1b8,
    0x19a4c116b8d2d0c8, 0x1e376c085141ab53, 0x2748774cdf8eeb99, 0x34b0bcb5e19b48a8,
    0x391c0cb3c5c95a63, 0x4ed8aa4ae3418acb, 0x5b9cca4f7763e373, 0x682e6ff3d6b2b8a3,
    0x748f82ee5defb2fc, 0x78a5636f43172f60, 0x84c87814a1f0ab72, 0x8cc702081a6439ec,
    0x90befffa23631e28, 0xa4506cebde82bde9, 0xbef9a3f7b2c67915, 0xc67178f2e372532b,
    0xca273eceea26619c, 0xd186b8c721c0c207, 0xeada7dd6cde0eb1e, 0xf57d4f7fee6ed178,
    0x06f067aa72176fba, 0x0a637dc5a2c898a6, 0x113f9804bef90dae, 0x1b710b35131c471b,
    0x28db77f523047d84, 0x32caab7b40c72493, 0x3c9ebe0a15c9bebc, 0x431d67c49c100d4c,
    0x4cc5d4becb3e42b6, 0x597f299cfc657e2a, 0x5fcb6fab3ad6faec, 0x6c44198c4a475817,
];

fn compress512(h: &mut [u64; 8], block: &[u8]) {
    let mut w = [0u64; 80];
    for i in 0..16 {
        let mut b = [0u8; 8];
        b.copy_from_slice(&block[8 * i..8 * i + 8]);
        w[i] = u64::from_be_bytes(b);
    }
    for i in 16..80 {
        let s0 = w[i - 15].rotate_right(1) ^ w[i - 15].rotate_right(8) ^ (w[i - 15] >> 7);
        let s1 = w[i - 2].rotate_right(19) ^ w[i - 2].rotate_right(61) ^ (w[i - 2] >> 6);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }
    let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
        (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
    for i in 0..80 {
        let s1 = e.rotate_right(14) ^ e.rotate_right(18) ^ e.rotate_right(41);
        let ch = (e & f) ^ ((!e) & g);
        let t1 = hh
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(K512[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(28) ^ a.rotate_right(34) ^ a.rotate_right(39);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let t2 = s0.wrapping_add(maj);
        hh = g; g = f; f = e; e = d.wrapping_add(t1);
        d = c; c = b; b = a; a = t1.wrapping_add(t2);
    }
    h[0] = h[0].wrapping_add(a); h[1] = h[1].wrapping_add(b);
    h[2] = h[2].wrapping_add(c); h[3] = h[3].wrapping_add(d);
    h[4] = h[4].wrapping_add(e); h[5] = h[5].wrapping_add(f);
    h[6] = h[6].wrapping_add(g); h[7] = h[7].wrapping_add(hh);
}

/// SHA-512 of `msg` (FIPS 180-4).
pub fn sha512(msg: &[u8]) -> [u8; 64] {
    hash512(H512, msg)
}

/// SHA-384 of `msg` (FIPS 180-4): SHA-512 from other starting values, the first 48 bytes.
pub fn sha384(msg: &[u8]) -> [u8; 48] {
    let full = hash512(H384, msg);
    let mut out = [0u8; 48];
    out.copy_from_slice(&full[..48]);
    out
}

fn hash512(start: [u64; 8], msg: &[u8]) -> [u8; 64] {
    let mut state = State512::new(start);
    state.update(msg);
    state.finish()
}

/// The state of SHA-512 and SHA-384 while a message arrives in pieces. The one
/// block compression `compress512` is shared with the one-shot functions, which
/// go through `new`, one `update` and `finish`.
#[derive(Clone)]
struct State512 {
    state: [u64; 8],
    buf: [u8; 128],
    used: usize,
    len: u128,
}

impl State512 {
    fn new(start: [u64; 8]) -> Self {
        State512 { state: start, buf: [0; 128], used: 0, len: 0 }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.len += data.len() as u128;
        if self.used > 0 {
            let take = data.len().min(128 - self.used);
            self.buf[self.used..self.used + take].copy_from_slice(&data[..take]);
            self.used += take;
            data = &data[take..];
            if self.used < 128 {
                return;
            }
            compress512(&mut self.state, &self.buf);
            self.used = 0;
        }
        let blocks = data.chunks_exact(128);
        let rest = blocks.remainder();
        for block in blocks {
            compress512(&mut self.state, block);
        }
        self.buf[..rest.len()].copy_from_slice(rest);
        self.used = rest.len();
    }

    fn finish(mut self) -> [u8; 64] {
        let bitlen = self.len * 8;
        self.buf[self.used] = 0x80;
        self.used += 1;
        if self.used > 112 {
            self.buf[self.used..].fill(0);
            compress512(&mut self.state, &self.buf);
            self.used = 0;
        }
        self.buf[self.used..112].fill(0);
        self.buf[112..].copy_from_slice(&bitlen.to_be_bytes());
        compress512(&mut self.state, &self.buf);
        let mut out = [0u8; 64];
        for i in 0..8 {
            out[8 * i..8 * i + 8].copy_from_slice(&self.state[i].to_be_bytes());
        }
        out
    }
}

/// Streaming SHA-512, like [`Sha256`]: `new`, `update` in pieces, `finish`;
/// `Clone` copies the state so far.
#[derive(Clone)]
pub struct Sha512(State512);

impl Sha512 {
    pub fn new() -> Self {
        Sha512(State512::new(H512))
    }

    pub fn update(&mut self, data: &[u8]) {
        self.0.update(data);
    }

    pub fn finish(self) -> [u8; 64] {
        self.0.finish()
    }
}

impl Default for Sha512 {
    fn default() -> Self { Self::new() }
}

/// Streaming SHA-384, like [`Sha512`]. TLS 1.3 uses it for the transcript hash
/// of the suite `TLS_AES_256_GCM_SHA384`.
#[derive(Clone)]
pub struct Sha384(State512);

impl Sha384 {
    pub fn new() -> Self {
        Sha384(State512::new(H384))
    }

    pub fn update(&mut self, data: &[u8]) {
        self.0.update(data);
    }

    pub fn finish(self) -> [u8; 48] {
        let full = self.0.finish();
        let mut out = [0u8; 48];
        out.copy_from_slice(&full[..48]);
        out
    }
}

impl Default for Sha384 {
    fn default() -> Self { Self::new() }
}
// END sha512/src/sha512.rt

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{:02x}", x)).collect()
    }

    /// The digests of the messages of 0 to 200 bytes, hashed once more.
    fn digest_of_digests(hash: impl Fn(&[u8]) -> [u8; 32]) -> String {
        let long: Vec<u8> = (0..200u32).map(|i| ((i * 7 + 3) % 251) as u8).collect();
        let all: Vec<u8> = (0..=200).flat_map(|n| hash(&long[..n])).collect();
        hex(&sha256(&all))
    }

    #[test]
    fn sha256_of_every_length_in_pieces_of_any_size() {
        // From Python's hashlib. The lengths pass every place where the
        // padding needs one block more.
        let expected = "2a7ffeb10f613a3a3b7d9fbfcda95c389294231f60a82a5c3d04c192839a758f";
        assert_eq!(digest_of_digests(sha256), expected);
        for size in [1, 3, 7, 63, 64, 65, 130, 200] {
            let in_pieces = |msg: &[u8]| {
                let mut h = Sha256::new();
                h.update(b"");
                msg.chunks(size).for_each(|piece| h.update(piece));
                h.finish()
            };
            assert_eq!(digest_of_digests(in_pieces), expected, "pieces of {size}");
        }
        // A copy taken in the middle gives the digest so far, and the original goes on.
        {
            // The cut is placed on both sides of every block border, and in the middle of a block.
            let msg: Vec<u8> = (0..300u32).map(|i| ((i * 11 + 5) % 253) as u8).collect();
            for cut in [0, 1, 55, 56, 63, 64, 65, 100, 128, 129, 299, 300] {
                let mut h = Sha256::new();
                h.update(&msg[..cut]);
                let copy = h.clone();
                h.update(&msg[cut..]);
                assert_eq!(copy.finish(), sha256(&msg[..cut]), "the copy at {cut}");
                assert_eq!(h.finish(), sha256(&msg), "the original after a copy at {cut}");
            }
            // Reading twice in a row, and reading the copy of a copy, change nothing.
            let mut h = Sha256::new();
            h.update(b"ab");
            let first = h.clone().finish();
            assert_eq!(h.clone().finish(), first);
            h.update(b"c");
            assert_eq!(h.finish(), sha256(b"abc"));
            assert_eq!(first, sha256(b"ab"));
        }
    }

    #[test]
    fn a_large_update_is_read_where_it_lies() {
        // NIST's long example: a million times "a", here in one call.
        let mut h = Sha256::new();
        h.update(&[b'a'; 1_000_000]);
        assert!(h.buf.capacity() < 128, "{} bytes were copied", h.buf.capacity());
        assert_eq!(
            hex(&h.finish()),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    #[test]
    fn sha256_fips_vectors() {
        // FIPS 180-4 example vectors.
        assert_eq!(
            hex(&sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex(&sha256(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    /// The digests of the messages of 0 to 200 bytes, hashed once more (the
    /// message is the same as in `digest_of_digests`; the expected values are from
    /// Python's `hashlib`).
    fn long_digests<const N: usize>(hash: impl Fn(&[u8]) -> [u8; N], outer: impl Fn(&[u8]) -> [u8; N]) -> String {
        let long: Vec<u8> = (0..200u32).map(|i| ((i * 7 + 3) % 251) as u8).collect();
        let all: Vec<u8> = (0..=200).flat_map(|n| hash(&long[..n])).collect();
        hex(&outer(&all))
    }

    const SHA384_OF_DIGESTS: &str = "07cbffce0f632059595b0e80e49dbb033aa64e8c2795be60aaa2f7c8aebe7ae4925ab9bb89cfb434f6eea5f9593de95f";
    const SHA512_OF_DIGESTS: &str = "675386ad951dd875d34ce6088731d6e22bff279262737e115835953953a63e0d9e0c38d27a2d8d13cc04832bb125dcd69c95028ff1e7f99146f50a4bb9de751a";

    #[test]
    fn sha384_fips_vectors() {
        // FIPS 180-4 examples (and the NIST byte-oriented examples of one block and of two).
        let two_blocks = b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu";
        for (msg, want) in [
            (&b"abc"[..], "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7"),
            (&b""[..], "38b060a751ac96384cd9327eb1b1e36a21fdb71114be07434c0cc7bf63f6e1da274edebfe76f65fbd51ad2f14898b95b"),
            (&b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"[..], "3391fdddfc8dc7393707a65b1b4709397cf8b1d162af05abfe8f450de5f36bc6b0455a8520bc4e6f5fe95b1fe3c8452b"),
            (&two_blocks[..], "09330c33f71147e83d192fc782cd1b4753111b173b3b05d22fa08086e3b0f712fcc7c71a557e2db966c3e9fa91746039"),
        ] {
            assert_eq!(hex(&sha384(msg)), want);
        }
        assert_eq!(
            hex(&sha384(&[b'a'; 1_000_000])),
            "9d0e1809716474cb086e834e310a4a1ced149e9c00f248527972cec5704c2a5b07b8b3dc38ecc4ebae97ddd87f3d8985"
        );
    }

    #[test]
    fn sha512_fips_vectors_beyond_abc_and_the_empty_message() {
        let two_blocks = b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu";
        assert_eq!(
            hex(&sha512(&two_blocks[..])),
            "8e959b75dae313da8cf4f72814fc143f8f7779c6eb9f7fa17299aeadb6889018501d289e4900f7e4331b99dec4b5433ac7d329eeb6dd26545e96e55b874be909"
        );
        assert_eq!(
            hex(&sha512(&[b'a'; 1_000_000])),
            "e718483d0ce769644e2e42c7bc15b4638e1f98b13b2044285632a803afa973ebde0ff244877ea60a4cb0432ce577c31beb009c5c2c49aa2e4eadb217ad8cc09b"
        );
    }

    #[test]
    fn sha384_and_sha512_of_every_length_in_pieces_of_any_size() {
        // Lengths 0 to 200 pass every place where the padding needs one block more
        // (111, 112 and 127, 128 are the borders of a 128-byte block).
        assert_eq!(long_digests(sha384, sha384), SHA384_OF_DIGESTS);
        assert_eq!(long_digests(sha512, sha512), SHA512_OF_DIGESTS);
        for size in [1, 3, 7, 111, 112, 127, 128, 129, 200] {
            let pieces384 = |msg: &[u8]| {
                let mut h = Sha384::new();
                msg.chunks(size).for_each(|p| h.update(p));
                h.finish()
            };
            let pieces512 = |msg: &[u8]| {
                let mut h = Sha512::new();
                msg.chunks(size).for_each(|p| h.update(p));
                h.finish()
            };
            assert_eq!(long_digests(pieces384, sha384), SHA384_OF_DIGESTS, "SHA-384 in pieces of {size}");
            assert_eq!(long_digests(pieces512, sha512), SHA512_OF_DIGESTS, "SHA-512 in pieces of {size}");
        }
    }

    #[test]
    fn a_copy_of_a_running_sha384_or_sha512_goes_on_alone() {
        let msg: Vec<u8> = (0..400u32).map(|i| ((i * 11 + 5) % 253) as u8).collect();
        for cut in [0, 1, 111, 112, 127, 128, 129, 255, 256, 399, 400] {
            let mut h = Sha384::new();
            let mut g = Sha512::new();
            h.update(&msg[..cut]);
            g.update(&msg[..cut]);
            let (hc, gc) = (h.clone(), g.clone());
            h.update(&msg[cut..]);
            g.update(&msg[cut..]);
            assert_eq!(hc.finish(), sha384(&msg[..cut]), "the copy at {cut}");
            assert_eq!(gc.finish(), sha512(&msg[..cut]), "the copy at {cut}");
            assert_eq!(h.finish(), sha384(&msg), "the original at {cut}");
            assert_eq!(g.finish(), sha512(&msg), "the original at {cut}");
        }
    }

    #[test]
    fn a_large_update_to_sha512_is_one_call() {
        let mut h = Sha512::new();
        h.update(&[b'a'; 1_000_000]);
        assert_eq!(
            hex(&h.finish()),
            "e718483d0ce769644e2e42c7bc15b4638e1f98b13b2044285632a803afa973ebde0ff244877ea60a4cb0432ce577c31beb009c5c2c49aa2e4eadb217ad8cc09b"
        );
    }

    #[test]
    fn sha512_fips_vectors() {
        assert_eq!(
            hex(&sha512(b"abc")),
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a\
             2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
        );
        assert_eq!(
            hex(&sha512(b"")),
            "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce\
             47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e"
        );
    }

}

/// The proof is of `src/sha256.rt`, and rustc builds this file: the code
/// between the marks must be that file's. This test is not in `tests`, whose
/// failures `stack/controls.py` counts: a control that plants a bug between
/// the marks wants only the test of the behavior to fail.
#[cfg(test)]
mod proved {
    /// `src/sha256.rt` without what rustc can't read: its header (inner
    /// attributes, comments, `ghost` imports and blank lines), and each
    /// `requires` or `ensures` clause, to the line where its braces close. A
    /// signature whose clauses go takes back the `{` that followed them.
    fn without_clauses(rt: &str) -> Vec<String> {
        let header = |l: &str| {
            l.starts_with("#![") || l.starts_with("//") || l.starts_with("ghost {") || l.trim().is_empty()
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

    #[test]
    fn text_is_that_of_sha256_rt() {
        let here = include_str!("sha2.rs");
        let begin = here.lines().position(|l| l.starts_with("// BEGIN src/sha256.rt")).expect("the mark BEGIN");
        let end = here.lines().position(|l| l == "// END src/sha256.rt").expect("the mark END");
        let between: Vec<String> = here.lines().skip(begin + 1).take(end - begin - 1).map(String::from).collect();
        let proved = without_clauses(include_str!("sha256.rt"));
        for (i, (a, b)) in between.iter().zip(&proved).enumerate() {
            assert_eq!(a, b, "line {} after the mark BEGIN differs from src/sha256.rt", i + 1);
        }
        assert_eq!(between.len(), proved.len(), "sha2.rs and src/sha256.rt have different lengths");
    }

    /// The same for SHA-512 and SHA-384, whose proof is of `sha512/src/sha512.rt`.
    // Rattle's `include_str!` reads no file outside `src/`, so only rustc runs this (stack/rattle.sh).
    #[cfg(panic = "unwind")]
    #[test]
    fn text_is_that_of_sha512_rt() {
        let here = include_str!("sha2.rs");
        let begin = here.lines().position(|l| l.starts_with("// BEGIN sha512/src/sha512.rt")).expect("the mark BEGIN");
        let end = here.lines().position(|l| l == "// END sha512/src/sha512.rt").expect("the mark END");
        let between: Vec<String> = here.lines().skip(begin + 1).take(end - begin - 1).map(String::from).collect();
        let proved = without_clauses(include_str!("../sha512/src/sha512.rt"));
        for (i, (a, b)) in between.iter().zip(&proved).enumerate() {
            assert_eq!(a, b, "line {} after the mark BEGIN differs from sha512/src/sha512.rt", i + 1);
        }
        assert_eq!(between.len(), proved.len(), "sha2.rs and sha512/src/sha512.rt have different lengths");
    }
}
