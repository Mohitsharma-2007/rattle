//! Packet protection (RFC 9001 section 5): the keys of one side at one level,
//! sealing a packet and opening one, and the tag of a Retry packet.
//!
//! Owns: the two steps of opening, since the key phase of a 1-RTT packet is
//! read between them. Never absorbs which keys to use, when to update them or
//! how many packets one key may seal; that takes a connection.
//!
//! AES-128-GCM and ChaCha20-Poly1305 are here. AES-256-GCM isn't yet, since
//! its keys come from HKDF with SHA-384, which `crypto` doesn't have.

use super::error::{Discard, ErrorCode, TransportError};
use super::header::{Header, HeaderError, MAX_NUMBER_LEN, SAMPLE_LEN, TAG_LEN};
use super::number;
use super::varint;
use crypto::aes::Aes;
use crypto::gcm::Aes128Gcm;
use crypto::{aead, chacha20, hkdf};

/// The salt of version 1's Initial secrets (RFC 9001 section 5.2).
const INITIAL_SALT: [u8; 20] = [
    0x38, 0x76, 0x2c, 0xf7, 0xf5, 0x59, 0x34, 0xb3, 0x4d, 0x17, 0x9a, 0xe6, 0xa4, 0xc8, 0x0c, 0xad, 0xcc, 0xbb, 0x7f,
    0x0a,
];

/// The key and the nonce of a Retry packet's tag (RFC 9001 section 5.8).
const RETRY_KEY: [u8; 16] =
    [0xbe, 0x0c, 0x69, 0x0b, 0x9f, 0x66, 0x57, 0x5a, 0x1d, 0x76, 0x6b, 0x54, 0xe3, 0x68, 0xc8, 0x4e];
const RETRY_NONCE: [u8; 12] = [0x46, 0x15, 0x99, 0xd3, 0x5d, 0x63, 0x2b, 0xf2, 0x23, 0x98, 0x25, 0xbb];

/// The cipher that TLS chose. Initial packets always use the first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Suite {
    Aes128Gcm,
    ChaCha20Poly1305,
}

#[derive(Clone)]
enum Cipher {
    Aes(Aes128Gcm),
    ChaCha([u8; 32]),
}

#[derive(Clone)]
enum Mask {
    Aes(Aes),
    ChaCha([u8; 32]),
}

/// The keys of the packets that one side sends at one level.
#[derive(Clone)]
pub struct Keys {
    secret: [u8; 32],
    cipher: Cipher,
    nonce: [u8; 12],
    mask: Mask,
}

/// It shows no key.
impl std::fmt::Debug for Keys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Keys({:?})", self.suite())
    }
}

/// Why a packet can't be sealed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SealError {
    Header(HeaderError),
    /// The number is over 2^62 - 1, the last of its space.
    NumberTooLarge,
    /// The payload has no frame.
    NoFrame,
    /// The payload and the packet number take under 4 bytes together, so there
    /// would be nothing to sample. PADDING frames make it longer.
    TooShort,
    /// The payload is longer than the cipher takes.
    TooLong,
}

impl std::fmt::Display for SealError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SealError::Header(error) => error.fmt(f),
            SealError::NumberTooLarge => f.write_str("the packet number is over 2^62 - 1"),
            SealError::NoFrame => f.write_str("the packet has no frame"),
            SealError::TooShort => f.write_str("the packet is too short to protect its header"),
            SealError::TooLong => f.write_str("the packet is too long for its cipher"),
        }
    }
}

impl std::error::Error for SealError {}

/// Why a packet wasn't opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenError {
    /// Drop it. The connection goes on.
    Discard(Discard),
    /// The peer sealed it, and broke a rule: close the connection.
    Close(TransportError),
}

/// A packet whose header protection is removed. Nothing proves it genuine yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unmasked {
    /// The whole header, up to the end of the packet number.
    header: Vec<u8>,
    number_len: usize,
    cut_number: u32,
}

/// A packet that the peer's keys sealed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opened {
    pub number: u64,
    pub payload: Vec<u8>,
}

/// The secrets that a client's first connection ID gives, so that anyone who
/// sees it can open these packets. They only show that the peer sees it too.
/// The first is for the client's packets, the second for the server's.
pub fn initial_keys(client_dcid: &[u8]) -> (Keys, Keys) {
    let secret = hkdf::extract(&INITIAL_SALT, client_dcid);
    let keys = |label| Keys::new(Suite::Aes128Gcm, &expand(&secret, label));
    (keys(b"client in"), keys(b"server in"))
}

fn expand<const N: usize>(secret: &[u8; 32], label: &[u8]) -> [u8; N] {
    let mut out = [0; N];
    // It fails only for a label, a key or an output of a wrong length, and none here is.
    hkdf::expand_label(secret, label, b"", &mut out).expect("the lengths are fixed");
    out
}

impl Keys {
    /// From the traffic secret of TLS for this side and level.
    pub fn new(suite: Suite, secret: &[u8; 32]) -> Keys {
        let mask = match suite {
            Suite::Aes128Gcm => Mask::Aes(Aes::new_128(&expand(secret, b"quic hp"))),
            Suite::ChaCha20Poly1305 => Mask::ChaCha(expand(secret, b"quic hp")),
        };
        Keys::with_mask(suite, *secret, mask)
    }

    fn with_mask(suite: Suite, secret: [u8; 32], mask: Mask) -> Keys {
        let cipher = match suite {
            Suite::Aes128Gcm => Cipher::Aes(Aes128Gcm::new(&expand(&secret, b"quic key"))),
            Suite::ChaCha20Poly1305 => Cipher::ChaCha(expand(&secret, b"quic key")),
        };
        Keys { secret, cipher, nonce: expand(&secret, b"quic iv"), mask }
    }

    pub fn suite(&self) -> Suite {
        match self.cipher {
            Cipher::Aes(_) => Suite::Aes128Gcm,
            Cipher::ChaCha(_) => Suite::ChaCha20Poly1305,
        }
    }

    /// The keys after a key update (RFC 9001 section 6). Header protection
    /// keeps its key.
    pub fn next(&self) -> Keys {
        Keys::with_mask(self.suite(), expand(&self.secret, b"quic ku"), self.mask.clone())
    }

    /// The nonce of one packet: the number, in the last bytes of the IV.
    fn nonce(&self, number: u64) -> [u8; 12] {
        let mut nonce = self.nonce;
        for (byte, of_number) in nonce[4..].iter_mut().zip(number.to_be_bytes()) {
            *byte ^= of_number;
        }
        nonce
    }

    /// What header protection changes the first byte and the number with.
    fn mask(&self, sample: &[u8; SAMPLE_LEN]) -> [u8; 5] {
        let mut mask = [0; 5];
        match &self.mask {
            Mask::Aes(aes) => mask.copy_from_slice(&aes.encrypt_block(sample)[..5]),
            Mask::ChaCha(key) => {
                let counter = u32::from_le_bytes([sample[0], sample[1], sample[2], sample[3]]);
                let mut nonce = [0; 12];
                nonce.copy_from_slice(&sample[4..]);
                mask.copy_from_slice(&chacha20::block(key, counter, &nonce)[..5]);
            }
        }
        mask
    }

    /// The whole packet: `payload` sealed, with `number` told in `number_len`
    /// bytes (see [`number::len`]). No two packets of these keys may have the
    /// same number.
    pub fn seal(&self, header: &Header, number: u64, number_len: usize, payload: &[u8]) -> Result<Vec<u8>, SealError> {
        if number > varint::MAX {
            return Err(SealError::NumberTooLarge);
        }
        if payload.is_empty() {
            return Err(SealError::NoFrame);
        }
        let plain = header.write(number, number_len, payload.len() + TAG_LEN).map_err(SealError::Header)?;
        if number_len + payload.len() < MAX_NUMBER_LEN {
            return Err(SealError::TooShort);
        }
        self.seal_after(plain, number, number_len, payload)
    }

    /// `seal`, for a header that is written and a payload that is long enough.
    pub(crate) fn seal_after(
        &self,
        mut packet: Vec<u8>,
        number: u64,
        number_len: usize,
        payload: &[u8],
    ) -> Result<Vec<u8>, SealError> {
        let nonce = self.nonce(number);
        let sealed = match &self.cipher {
            Cipher::Aes(aes) => aes.seal(&nonce, &packet, payload),
            Cipher::ChaCha(key) => aead::seal(key, &nonce, &packet, payload),
        };
        let number_at = packet.len() - number_len;
        packet.extend_from_slice(&sealed.map_err(|_| SealError::TooLong)?);

        let mut sample = [0; SAMPLE_LEN];
        sample.copy_from_slice(&packet[number_at + MAX_NUMBER_LEN..][..SAMPLE_LEN]);
        let mask = self.mask(&sample);
        packet[0] ^= mask[0] & protected_bits(packet[0]);
        for (byte, mask) in packet[number_at..number_at + number_len].iter_mut().zip(&mask[1..]) {
            *byte ^= mask;
        }
        Ok(packet)
    }

    /// Removes the header protection of `packet`, whose number starts at
    /// `number_at` (from [`super::header::read`]) and which ends where it does.
    pub fn unmask(&self, packet: &[u8], number_at: usize) -> Result<Unmasked, Discard> {
        let sample_at = number_at.checked_add(MAX_NUMBER_LEN).ok_or(Discard::NoSample)?;
        let mut sample = [0; SAMPLE_LEN];
        let end = sample_at.checked_add(SAMPLE_LEN).ok_or(Discard::NoSample)?;
        sample.copy_from_slice(packet.get(sample_at..end).ok_or(Discard::NoSample)?);

        let mask = self.mask(&sample);
        let first = packet[0] ^ mask[0] & protected_bits(packet[0]);
        let number_len = (first & 3) as usize + 1;
        let mut header = packet[..number_at + number_len].to_vec();
        header[0] = first;
        let mut cut_number = 0;
        for (byte, mask) in header[number_at..].iter_mut().zip(&mask[1..]) {
            *byte ^= mask;
            cut_number = cut_number << 8 | *byte as u32;
        }
        Ok(Unmasked { header, number_len, cut_number })
    }

    /// Opens the same `packet` after [`Keys::unmask`]. `largest` is the largest
    /// number opened in its space. The keys may be other than those that
    /// unmasked it: those before or after a key update.
    pub fn open(&self, packet: &[u8], unmasked: &Unmasked, largest: Option<u64>) -> Result<Opened, OpenError> {
        let forged = OpenError::Discard(Discard::Forged);
        let number = number::restore(unmasked.cut_number, unmasked.number_len, largest);
        let sealed = packet.get(unmasked.header.len()..).ok_or(forged)?;
        let nonce = self.nonce(number);
        let opened = match &self.cipher {
            Cipher::Aes(aes) => aes.open(&nonce, &unmasked.header, sealed),
            Cipher::ChaCha(key) => aead::open(key, &nonce, &unmasked.header, sealed),
        };
        let payload = opened.map_err(|_| forged)?;
        // Before the tag is checked this would tell an attacker about the mask.
        if unmasked.header[0] & reserved_bits(unmasked.header[0]) != 0 {
            let error = TransportError { code: ErrorCode::PROTOCOL_VIOLATION, frame_type: 0 };
            return Err(OpenError::Close(error));
        }
        Ok(Opened { number, payload })
    }
}

impl Unmasked {
    /// The key phase of a 1-RTT packet, which says whether the peer updated its
    /// keys. `None` for the other packets.
    pub fn key_phase(&self) -> Option<bool> {
        (self.header[0] & 0x80 == 0).then_some(self.header[0] & 0x04 != 0)
    }

    /// The whole packet number, as `Keys::open` takes it. Nothing has proved it yet.
    pub fn number(&self, largest: Option<u64>) -> u64 {
        number::restore(self.cut_number, self.number_len, largest)
    }
}

/// The bits of a first byte that header protection covers.
fn protected_bits(first: u8) -> u8 {
    if first & 0x80 != 0 { 0x0f } else { 0x1f }
}

/// The bits of a first byte that have to be 0.
fn reserved_bits(first: u8) -> u8 {
    if first & 0x80 != 0 { 0x0c } else { 0x18 }
}

/// The tag of a Retry packet (RFC 9001 section 5.8). `packet` is all of it but
/// the tag, and `original_dcid` the destination of the Initial packet that it
/// answers. Compare it with [`crypto::eq`].
pub fn retry_tag(original_dcid: &[u8], packet: &[u8]) -> Option<[u8; TAG_LEN]> {
    let mut pseudo = vec![u8::try_from(original_dcid.len()).ok()?];
    pseudo.extend_from_slice(original_dcid);
    pseudo.extend_from_slice(packet);
    Aes128Gcm::new(&RETRY_KEY).seal(&RETRY_NONCE, &pseudo, b"").ok()?.try_into().ok()
}
