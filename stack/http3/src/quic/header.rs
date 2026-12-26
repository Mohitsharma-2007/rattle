//! What a datagram holds, as far as it reads without a key (RFC 9000 section
//! 17): Initial, 0-RTT, Handshake and 1-RTT packets up to their protected
//! number, Retry packets, Version Negotiation and packets of other versions.
//!
//! Anyone can send a datagram, so a bad one is only a reason to drop it
//! (`Discard`) and never closes a connection.

use super::error::Discard;
use super::varint::{self, Reader, TooLarge};
use super::{MAX_CONNECTION_ID, VERSION};
use std::ops::Range;

/// The bytes of a Retry packet's integrity tag, and of each packet's tag.
pub const TAG_LEN: usize = 16;

/// The bytes that header protection samples.
pub const SAMPLE_LEN: usize = 16;

/// The most bytes that a packet number takes. A sample starts this far after
/// the number's first byte, whatever its length is.
pub const MAX_NUMBER_LEN: usize = 4;

const LONG: u8 = 0x80;
const FIXED: u8 = 0x40;
const SPIN: u8 = 0x20;
const KEY_PHASE: u8 = 0x04;

/// The packets that carry frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Initial,
    ZeroRtt,
    Handshake,
    OneRtt,
}

/// One packet, before its protection is removed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Packet {
    Protected(Protected),
    /// It takes the rest of the datagram. `tag` still has to be checked with
    /// [`super::protect::retry_tag`].
    Retry { dcid: Vec<u8>, scid: Vec<u8>, token: Vec<u8>, tag: [u8; TAG_LEN] },
    /// The server speaks none of our versions, but these.
    VersionNegotiation { dcid: Vec<u8>, scid: Vec<u8>, versions: Vec<u32> },
    /// A server may answer with Version Negotiation. The two connection IDs can
    /// have up to 255 bytes.
    OtherVersion { version: u32, dcid: Vec<u8>, scid: Vec<u8> },
}

/// The readable part of a packet with frames.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Protected {
    pub kind: Kind,
    pub dcid: Vec<u8>,
    /// Empty in a 1-RTT packet, which has none.
    pub scid: Vec<u8>,
    /// Empty but in a client's Initial packet.
    pub token: Vec<u8>,
    /// The latency spin bit of a 1-RTT packet.
    pub spin: bool,
    /// Where the packet number starts, from the packet's first byte.
    pub number_at: usize,
}

/// Reads the first packet of `datagram`, and gives how many bytes it takes.
/// `dcid_len` is the length of the connection IDs that we gave out, since a
/// 1-RTT packet doesn't say it.
pub fn read(datagram: &[u8], dcid_len: usize) -> Result<(Packet, usize), Discard> {
    let mut reader = Reader::new(datagram);
    let first = reader.u8().ok_or(Discard::Cut)?;
    if first & LONG == 0 {
        if first & FIXED == 0 {
            return Err(Discard::FixedBit);
        }
        let dcid = reader.take(dcid_len).ok_or(Discard::Cut)?.to_vec();
        let number_at = reader.position();
        check_sample(number_at, datagram.len())?;
        let packet = Protected {
            kind: Kind::OneRtt,
            dcid,
            scid: Vec::new(),
            token: Vec::new(),
            spin: first & SPIN != 0,
            number_at,
        };
        return Ok((Packet::Protected(packet), datagram.len()));
    }

    let version = reader.u32().ok_or(Discard::Cut)?;
    let dcid = short_counted(&mut reader)?;
    let scid = short_counted(&mut reader)?;
    // Another version may use the first byte otherwise, and longer connection IDs.
    if version == 0 {
        let versions = versions(reader.rest())?;
        return Ok((Packet::VersionNegotiation { dcid, scid, versions }, datagram.len()));
    }
    if version != VERSION {
        return Ok((Packet::OtherVersion { version, dcid, scid }, datagram.len()));
    }
    if first & FIXED == 0 {
        return Err(Discard::FixedBit);
    }
    if dcid.len() > MAX_CONNECTION_ID || scid.len() > MAX_CONNECTION_ID {
        return Err(Discard::ConnectionId);
    }

    let kind = match first >> 4 & 3 {
        0 => Kind::Initial,
        1 => Kind::ZeroRtt,
        2 => Kind::Handshake,
        _ => {
            let token_len = reader.left().checked_sub(TAG_LEN).ok_or(Discard::Cut)?;
            let token = reader.take(token_len).ok_or(Discard::Cut)?.to_vec();
            let tag = reader.array().ok_or(Discard::Cut)?;
            if token.is_empty() {
                return Err(Discard::NoToken);
            }
            return Ok((Packet::Retry { dcid, scid, token, tag }, datagram.len()));
        }
    };
    let token = match kind {
        Kind::Initial => reader.counted().ok_or(Discard::Cut)?.to_vec(),
        _ => Vec::new(),
    };
    let length = reader.varint().ok_or(Discard::Cut)?;
    let number_at = reader.position();
    if length > reader.left() as u64 {
        return Err(Discard::Cut);
    }
    let end = number_at + length as usize;
    check_sample(number_at, end)?;
    let packet = Protected { kind, dcid, scid, token, spin: false, number_at };
    Ok((Packet::Protected(packet), end))
}

/// The packets of a datagram and where each is (RFC 9000 section 12.2). It ends
/// at the first that doesn't read, and leaves out each whose destination isn't
/// that of the first.
pub fn split(datagram: &[u8], dcid_len: usize) -> Vec<(Packet, Range<usize>)> {
    let mut packets: Vec<(Packet, Range<usize>)> = Vec::new();
    let mut at = 0;
    while at < datagram.len() {
        let Ok((packet, len)) = read(&datagram[at..], dcid_len) else {
            break;
        };
        let is_ours = packets.first().is_none_or(|(first, _)| first.dcid() == packet.dcid());
        if is_ours {
            packets.push((packet, at..at + len));
        }
        at += len;
    }
    packets
}

impl Packet {
    pub fn dcid(&self) -> &[u8] {
        match self {
            Packet::Protected(it) => &it.dcid,
            Packet::Retry { dcid, .. } => dcid,
            Packet::VersionNegotiation { dcid, .. } => dcid,
            Packet::OtherVersion { dcid, .. } => dcid,
        }
    }
}

fn check_sample(number_at: usize, end: usize) -> Result<(), Discard> {
    if end < number_at + MAX_NUMBER_LEN + SAMPLE_LEN {
        return Err(Discard::NoSample);
    }
    Ok(())
}

/// A connection ID after its length in one byte.
fn short_counted(reader: &mut Reader<'_>) -> Result<Vec<u8>, Discard> {
    let len = reader.u8().ok_or(Discard::Cut)?;
    Ok(reader.take(len as usize).ok_or(Discard::Cut)?.to_vec())
}

fn versions(bytes: &[u8]) -> Result<Vec<u32>, Discard> {
    if bytes.is_empty() || bytes.len() % 4 != 0 {
        return Err(Discard::Versions);
    }
    let mut versions = Vec::with_capacity(bytes.len() / 4);
    for chunk in bytes.chunks_exact(4) {
        versions.push(u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }
    Ok(versions)
}

/// The header of a packet to send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Header {
    /// `token` is empty in each that a server sends.
    Initial { dcid: Vec<u8>, scid: Vec<u8>, token: Vec<u8> },
    ZeroRtt { dcid: Vec<u8>, scid: Vec<u8> },
    Handshake { dcid: Vec<u8>, scid: Vec<u8> },
    OneRtt { dcid: Vec<u8>, spin: bool, key_phase: bool },
}

/// Why a header can't be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderError {
    /// A connection ID is over 20 bytes.
    ConnectionId,
    /// The packet number takes 1 to 4 bytes.
    NumberLength,
    /// A Retry packet needs a token.
    NoToken,
    /// The packet's length is over 2^62 - 1.
    TooLarge,
}

impl std::fmt::Display for HeaderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            HeaderError::ConnectionId => "a connection ID is over 20 bytes",
            HeaderError::NumberLength => "a packet number takes 1 to 4 bytes",
            HeaderError::NoToken => "a Retry packet needs a token",
            HeaderError::TooLarge => "the packet is too long",
        })
    }
}

impl std::error::Error for HeaderError {}

impl From<TooLarge> for HeaderError {
    fn from(_: TooLarge) -> HeaderError {
        HeaderError::TooLarge
    }
}

impl Header {
    pub fn kind(&self) -> Kind {
        match self {
            Header::Initial { .. } => Kind::Initial,
            Header::ZeroRtt { .. } => Kind::ZeroRtt,
            Header::Handshake { .. } => Kind::Handshake,
            Header::OneRtt { .. } => Kind::OneRtt,
        }
    }

    /// The header with the last `number_len` bytes of `number` at its end, not
    /// yet protected. `sealed_len` is the length of what follows, tag included.
    pub fn write(&self, number: u64, number_len: usize, sealed_len: usize) -> Result<Vec<u8>, HeaderError> {
        if !(1..=MAX_NUMBER_LEN).contains(&number_len) {
            return Err(HeaderError::NumberLength);
        }
        // Bits 0x0c of a long header and 0x18 of a short one are reserved: 0.
        let low = (number_len - 1) as u8;
        let mut out = match self {
            Header::Initial { dcid, scid, .. } => start_long(low, dcid, scid)?,
            Header::ZeroRtt { dcid, scid } => start_long(1 << 4 | low, dcid, scid)?,
            Header::Handshake { dcid, scid } => start_long(2 << 4 | low, dcid, scid)?,
            Header::OneRtt { dcid, spin, key_phase } => {
                if dcid.len() > MAX_CONNECTION_ID {
                    return Err(HeaderError::ConnectionId);
                }
                let spin = if *spin { SPIN } else { 0 };
                let phase = if *key_phase { KEY_PHASE } else { 0 };
                let mut out = vec![FIXED | spin | phase | low];
                out.extend_from_slice(dcid);
                out
            }
        };
        if let Header::Initial { token, .. } = self {
            varint::write(token.len() as u64, &mut out)?;
            out.extend_from_slice(token);
        }
        if self.kind() != Kind::OneRtt {
            let len = (number_len as u64).saturating_add(sealed_len as u64);
            if len <= 0x3f {
                // In two bytes, so that padding of one byte makes the packet one longer.
                out.extend_from_slice(&[0x40, len as u8]);
            } else {
                varint::write(len, &mut out)?;
            }
        }
        out.extend_from_slice(&number.to_be_bytes()[8 - number_len..]);
        Ok(out)
    }
}

fn start_long(low: u8, dcid: &[u8], scid: &[u8]) -> Result<Vec<u8>, HeaderError> {
    if dcid.len() > MAX_CONNECTION_ID || scid.len() > MAX_CONNECTION_ID {
        return Err(HeaderError::ConnectionId);
    }
    let mut out = vec![LONG | FIXED | low];
    out.extend_from_slice(&VERSION.to_be_bytes());
    push_ids(dcid, scid, &mut out);
    Ok(out)
}

/// Neither may be over 255 bytes.
fn push_ids(dcid: &[u8], scid: &[u8], out: &mut Vec<u8>) {
    out.push(dcid.len() as u8);
    out.extend_from_slice(dcid);
    out.push(scid.len() as u8);
    out.extend_from_slice(scid);
}

/// A Retry packet but its tag (RFC 9000 section 17.2.5).
pub fn write_retry(dcid: &[u8], scid: &[u8], token: &[u8]) -> Result<Vec<u8>, HeaderError> {
    if token.is_empty() {
        return Err(HeaderError::NoToken);
    }
    // The four lowest bits are unused, and the RFC's example sets them.
    let mut out = start_long(3 << 4 | 0x0f, dcid, scid)?;
    out.extend_from_slice(token);
    Ok(out)
}

/// The answer to a packet of a version that we don't speak (RFC 9000 section
/// 17.2.1): its two connection IDs, swapped, and our versions. The IDs may have
/// up to 255 bytes, since the rules of version 1 don't hold for them.
pub fn write_version_negotiation(
    their_dcid: &[u8],
    their_scid: &[u8],
    versions: &[u32],
) -> Result<Vec<u8>, HeaderError> {
    if their_dcid.len() > 255 || their_scid.len() > 255 {
        return Err(HeaderError::ConnectionId);
    }
    let mut out = vec![LONG | FIXED, 0, 0, 0, 0];
    push_ids(their_scid, their_dcid, &mut out);
    for version in versions {
        out.extend_from_slice(&version.to_be_bytes());
    }
    Ok(out)
}
