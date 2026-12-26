//! The frames in a packet's payload (RFC 9000 sections 12.4 and 19): reading
//! them and writing them, with each rule on one frame checked both ways.
//!
//! Never absorbs what takes the state of a connection: whether a stream exists,
//! its limits, or whether a packet number was ever sent.

use super::error::{ErrorCode, TransportError};
use super::header::Kind;
use super::varint::{self, Reader};
use super::{MAX_CONNECTION_ID, Side};

/// The most streams of one kind: 2^60 (RFC 9000 section 4.6).
pub const MAX_STREAMS: u64 = 1 << 60;

mod kind {
    pub const PADDING: u64 = 0x00;
    pub const PING: u64 = 0x01;
    pub const ACK: u64 = 0x02;
    pub const ACK_ECN: u64 = 0x03;
    pub const RESET_STREAM: u64 = 0x04;
    pub const STOP_SENDING: u64 = 0x05;
    pub const CRYPTO: u64 = 0x06;
    pub const NEW_TOKEN: u64 = 0x07;
    pub const STREAM: u64 = 0x08;
    pub const STREAM_LAST: u64 = 0x0f;
    pub const MAX_DATA: u64 = 0x10;
    pub const MAX_STREAM_DATA: u64 = 0x11;
    pub const MAX_STREAMS_BIDI: u64 = 0x12;
    pub const MAX_STREAMS_UNI: u64 = 0x13;
    pub const DATA_BLOCKED: u64 = 0x14;
    pub const STREAM_DATA_BLOCKED: u64 = 0x15;
    pub const STREAMS_BLOCKED_BIDI: u64 = 0x16;
    pub const STREAMS_BLOCKED_UNI: u64 = 0x17;
    pub const NEW_CONNECTION_ID: u64 = 0x18;
    pub const RETIRE_CONNECTION_ID: u64 = 0x19;
    pub const PATH_CHALLENGE: u64 = 0x1a;
    pub const PATH_RESPONSE: u64 = 0x1b;
    pub const CLOSE: u64 = 0x1c;
    pub const CLOSE_APPLICATION: u64 = 0x1d;
    pub const HANDSHAKE_DONE: u64 = 0x1e;
}

/// The bits of a STREAM frame's type.
mod flag {
    pub const FIN: u64 = 0x1;
    pub const LENGTH: u64 = 0x2;
    pub const OFFSET: u64 = 0x4;
}

/// Which streams a limit is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Bidirectional,
    Unidirectional,
}

/// How many packets came with each ECN mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EcnCounts {
    pub ect0: u64,
    pub ect1: u64,
    pub ce: u64,
}

/// One frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Frame {
    /// This many in a row, at least one. Each is a zero byte.
    Padding(usize),
    Ping,
    /// The packets that were received: the first and the last number of each
    /// range, from the highest range to the lowest, with a gap between any two.
    Ack { ranges: Vec<(u64, u64)>, delay: u64, ecn: Option<EcnCounts> },
    ResetStream { stream: u64, code: u64, final_size: u64 },
    StopSending { stream: u64, code: u64 },
    Crypto { offset: u64, data: Vec<u8> },
    NewToken { token: Vec<u8> },
    Stream { stream: u64, offset: u64, fin: bool, data: Vec<u8> },
    MaxData { limit: u64 },
    MaxStreamData { stream: u64, limit: u64 },
    MaxStreams { direction: Direction, limit: u64 },
    DataBlocked { limit: u64 },
    StreamDataBlocked { stream: u64, limit: u64 },
    StreamsBlocked { direction: Direction, limit: u64 },
    NewConnectionId { sequence: u64, retire_prior_to: u64, id: Vec<u8>, reset_token: [u8; 16] },
    RetireConnectionId { sequence: u64 },
    PathChallenge([u8; 8]),
    PathResponse([u8; 8]),
    /// The transport closes. `frame_type` is that of the frame at fault, or 0.
    Close { code: ErrorCode, frame_type: u64, reason: Vec<u8> },
    /// The application closes.
    CloseApplication { code: u64, reason: Vec<u8> },
    HandshakeDone,
}

/// A frame that a peer would have to refuse, or with a value over 2^62 - 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unsendable;

impl std::fmt::Display for Unsendable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the frame breaks a rule of RFC 9000")
    }
}

impl std::error::Error for Unsendable {}

impl From<varint::TooLarge> for Unsendable {
    fn from(_: varint::TooLarge) -> Unsendable {
        Unsendable
    }
}

fn error(code: ErrorCode, frame_type: u64) -> TransportError {
    TransportError { code, frame_type }
}

/// Every frame of an opened packet. `from` is who sent it.
pub fn decode_all(payload: &[u8], packet: Kind, from: Side) -> Result<Vec<Frame>, TransportError> {
    if payload.is_empty() {
        return Err(error(ErrorCode::PROTOCOL_VIOLATION, 0));
    }
    let (mut frames, mut at) = (Vec::new(), 0);
    while at < payload.len() {
        let (frame, len) = decode(&payload[at..])?;
        if !frame.may_be_in(packet) || !frame.may_be_from(from) {
            return Err(error(ErrorCode::PROTOCOL_VIOLATION, frame.kind()));
        }
        frames.push(frame);
        at += len;
    }
    Ok(frames)
}

/// The first frame of `payload`, and how many bytes it takes. A STREAM frame
/// that gives no length takes them all.
pub fn decode(payload: &[u8]) -> Result<(Frame, usize), TransportError> {
    let mut reader = Reader::new(payload);
    let kind = reader.varint().ok_or(error(ErrorCode::FRAME_ENCODING_ERROR, 0))?;
    if varint::len(kind) != Ok(reader.position()) {
        // Only a type has to be in its shortest form.
        return Err(error(ErrorCode::PROTOCOL_VIOLATION, kind));
    }
    let bad = error(ErrorCode::FRAME_ENCODING_ERROR, kind);
    let frame = fields(kind, &mut reader).ok_or(bad)?;
    if !frame.is_valid() {
        return Err(bad);
    }
    Ok((frame, reader.position()))
}

/// `None` if the payload ends too early, if no frame has this type or if an ACK
/// frame's ranges go below 0.
fn fields(kind: u64, reader: &mut Reader<'_>) -> Option<Frame> {
    Some(match kind {
        kind::PADDING => {
            let mut count = 1;
            while reader.clone().u8() == Some(0) {
                reader.u8();
                count += 1;
            }
            Frame::Padding(count)
        }
        kind::PING => Frame::Ping,
        kind::ACK | kind::ACK_ECN => ack(kind == kind::ACK_ECN, reader)?,
        kind::RESET_STREAM => Frame::ResetStream {
            stream: reader.varint()?,
            code: reader.varint()?,
            final_size: reader.varint()?,
        },
        kind::STOP_SENDING => Frame::StopSending { stream: reader.varint()?, code: reader.varint()? },
        kind::CRYPTO => Frame::Crypto { offset: reader.varint()?, data: reader.counted()?.to_vec() },
        kind::NEW_TOKEN => Frame::NewToken { token: reader.counted()?.to_vec() },
        kind::STREAM..=kind::STREAM_LAST => Frame::Stream {
            stream: reader.varint()?,
            offset: if kind & flag::OFFSET != 0 { reader.varint()? } else { 0 },
            fin: kind & flag::FIN != 0,
            data: if kind & flag::LENGTH != 0 { reader.counted()? } else { reader.rest() }.to_vec(),
        },
        kind::MAX_DATA => Frame::MaxData { limit: reader.varint()? },
        kind::MAX_STREAM_DATA => Frame::MaxStreamData { stream: reader.varint()?, limit: reader.varint()? },
        kind::MAX_STREAMS_BIDI => Frame::MaxStreams { direction: Direction::Bidirectional, limit: reader.varint()? },
        kind::MAX_STREAMS_UNI => Frame::MaxStreams { direction: Direction::Unidirectional, limit: reader.varint()? },
        kind::DATA_BLOCKED => Frame::DataBlocked { limit: reader.varint()? },
        kind::STREAM_DATA_BLOCKED => Frame::StreamDataBlocked { stream: reader.varint()?, limit: reader.varint()? },
        kind::STREAMS_BLOCKED_BIDI => {
            Frame::StreamsBlocked { direction: Direction::Bidirectional, limit: reader.varint()? }
        }
        kind::STREAMS_BLOCKED_UNI => {
            Frame::StreamsBlocked { direction: Direction::Unidirectional, limit: reader.varint()? }
        }
        kind::NEW_CONNECTION_ID => {
            let (sequence, retire_prior_to) = (reader.varint()?, reader.varint()?);
            let len = reader.u8()? as usize;
            Frame::NewConnectionId {
                sequence,
                retire_prior_to,
                id: reader.take(len)?.to_vec(),
                reset_token: reader.array()?,
            }
        }
        kind::RETIRE_CONNECTION_ID => Frame::RetireConnectionId { sequence: reader.varint()? },
        kind::PATH_CHALLENGE => Frame::PathChallenge(reader.array()?),
        kind::PATH_RESPONSE => Frame::PathResponse(reader.array()?),
        kind::CLOSE => Frame::Close {
            code: ErrorCode(reader.varint()?),
            frame_type: reader.varint()?,
            reason: reader.counted()?.to_vec(),
        },
        kind::CLOSE_APPLICATION => {
            Frame::CloseApplication { code: reader.varint()?, reason: reader.counted()?.to_vec() }
        }
        kind::HANDSHAKE_DONE => Frame::HandshakeDone,
        _ => return None,
    })
}

/// RFC 9000 section 19.3: the ranges are told as lengths and gaps, from the
/// largest number down.
fn ack(has_ecn: bool, reader: &mut Reader<'_>) -> Option<Frame> {
    let largest = reader.varint()?;
    let delay = reader.varint()?;
    // The peer can claim any count, so nothing is reserved for it.
    let more = reader.varint()?;
    let mut low = largest.checked_sub(reader.varint()?)?;
    let mut ranges = vec![(low, largest)];
    for _ in 0..more {
        let high = low.checked_sub(reader.varint()?)?.checked_sub(2)?;
        low = high.checked_sub(reader.varint()?)?;
        ranges.push((low, high));
    }
    let ecn = if has_ecn {
        Some(EcnCounts { ect0: reader.varint()?, ect1: reader.varint()?, ce: reader.varint()? })
    } else {
        None
    };
    Some(Frame::Ack { ranges, delay, ecn })
}

impl Frame {
    /// The type that `encode` writes.
    pub fn kind(&self) -> u64 {
        match self {
            Frame::Padding(_) => kind::PADDING,
            Frame::Ping => kind::PING,
            Frame::Ack { ecn: None, .. } => kind::ACK,
            Frame::Ack { .. } => kind::ACK_ECN,
            Frame::ResetStream { .. } => kind::RESET_STREAM,
            Frame::StopSending { .. } => kind::STOP_SENDING,
            Frame::Crypto { .. } => kind::CRYPTO,
            Frame::NewToken { .. } => kind::NEW_TOKEN,
            Frame::Stream { offset, fin, .. } => {
                let offset = if *offset > 0 { flag::OFFSET } else { 0 };
                let fin = if *fin { flag::FIN } else { 0 };
                kind::STREAM | flag::LENGTH | offset | fin
            }
            Frame::MaxData { .. } => kind::MAX_DATA,
            Frame::MaxStreamData { .. } => kind::MAX_STREAM_DATA,
            Frame::MaxStreams { direction: Direction::Bidirectional, .. } => kind::MAX_STREAMS_BIDI,
            Frame::MaxStreams { .. } => kind::MAX_STREAMS_UNI,
            Frame::DataBlocked { .. } => kind::DATA_BLOCKED,
            Frame::StreamDataBlocked { .. } => kind::STREAM_DATA_BLOCKED,
            Frame::StreamsBlocked { direction: Direction::Bidirectional, .. } => kind::STREAMS_BLOCKED_BIDI,
            Frame::StreamsBlocked { .. } => kind::STREAMS_BLOCKED_UNI,
            Frame::NewConnectionId { .. } => kind::NEW_CONNECTION_ID,
            Frame::RetireConnectionId { .. } => kind::RETIRE_CONNECTION_ID,
            Frame::PathChallenge(_) => kind::PATH_CHALLENGE,
            Frame::PathResponse(_) => kind::PATH_RESPONSE,
            Frame::Close { .. } => kind::CLOSE,
            Frame::CloseApplication { .. } => kind::CLOSE_APPLICATION,
            Frame::HandshakeDone => kind::HANDSHAKE_DONE,
        }
    }

    /// The column "Pkts" of RFC 9000's Table 3, without what section 12.5 says
    /// that a 0-RTT packet can't have.
    pub fn may_be_in(&self, packet: Kind) -> bool {
        match self {
            Frame::Padding(_) | Frame::Ping | Frame::Close { .. } => true,
            Frame::Ack { .. } | Frame::Crypto { .. } => packet != Kind::ZeroRtt,
            Frame::NewToken { .. }
            | Frame::RetireConnectionId { .. }
            | Frame::PathResponse(_)
            | Frame::HandshakeDone => packet == Kind::OneRtt,
            _ => matches!(packet, Kind::ZeroRtt | Kind::OneRtt),
        }
    }

    /// Only a server sends NEW_TOKEN and HANDSHAKE_DONE.
    pub fn may_be_from(&self, side: Side) -> bool {
        side == Side::Server || !matches!(self, Frame::NewToken { .. } | Frame::HandshakeDone)
    }

    /// Whether the peer may try another address with this frame, without moving there
    /// (section 9.1).
    pub fn is_probing(&self) -> bool {
        matches!(
            self,
            Frame::PathChallenge(_) | Frame::PathResponse(_) | Frame::NewConnectionId { .. } | Frame::Padding(_)
        )
    }

    /// Whether the peer has to acknowledge a packet with this frame (RFC 9000
    /// section 13.2).
    pub fn is_ack_eliciting(&self) -> bool {
        !matches!(
            self,
            Frame::Padding(_) | Frame::Ack { .. } | Frame::Close { .. } | Frame::CloseApplication { .. }
        )
    }

    /// The rules on the values of one frame. Breaking one is a
    /// FRAME_ENCODING_ERROR.
    fn is_valid(&self) -> bool {
        match self {
            Frame::Padding(count) => *count > 0,
            Frame::Ack { ranges, .. } => is_descending(ranges),
            Frame::Crypto { offset, data } | Frame::Stream { offset, data, .. } => {
                offset.checked_add(data.len() as u64).is_some_and(|end| end <= varint::MAX)
            }
            Frame::NewToken { token } => !token.is_empty(),
            Frame::MaxStreams { limit, .. } | Frame::StreamsBlocked { limit, .. } => *limit <= MAX_STREAMS,
            Frame::NewConnectionId { sequence, retire_prior_to, id, .. } => {
                retire_prior_to <= sequence && (1..=MAX_CONNECTION_ID).contains(&id.len())
            }
            _ => true,
        }
    }

    /// Appends the frame. A STREAM frame gets its length, so another may follow
    /// it. On an error `out` is not changed.
    pub fn encode(&self, out: &mut Vec<u8>) -> Result<(), Unsendable> {
        let start = out.len();
        let written = if self.is_valid() { self.write(out) } else { Err(Unsendable) };
        if written.is_err() {
            out.truncate(start);
        }
        written
    }

    fn write(&self, out: &mut Vec<u8>) -> Result<(), Unsendable> {
        if let Frame::Padding(count) = self {
            out.resize(out.len() + count, 0);
            return Ok(());
        }
        varint::write(self.kind(), out)?;
        match self {
            Frame::Padding(_) | Frame::Ping | Frame::HandshakeDone => {}
            Frame::Ack { ranges, delay, ecn } => write_ack(ranges, *delay, *ecn, out)?,
            Frame::ResetStream { stream, code, final_size } => write_all(&[*stream, *code, *final_size], out)?,
            Frame::StopSending { stream, code } => write_all(&[*stream, *code], out)?,
            Frame::Crypto { offset, data } => {
                varint::write(*offset, out)?;
                write_counted(data, out)?;
            }
            Frame::NewToken { token } => write_counted(token, out)?,
            Frame::Stream { stream, offset, data, .. } => {
                varint::write(*stream, out)?;
                if *offset > 0 {
                    varint::write(*offset, out)?;
                }
                write_counted(data, out)?;
            }
            Frame::MaxData { limit }
            | Frame::DataBlocked { limit }
            | Frame::MaxStreams { limit, .. }
            | Frame::StreamsBlocked { limit, .. } => varint::write(*limit, out)?,
            Frame::MaxStreamData { stream, limit } | Frame::StreamDataBlocked { stream, limit } => {
                write_all(&[*stream, *limit], out)?
            }
            Frame::NewConnectionId { sequence, retire_prior_to, id, reset_token } => {
                write_all(&[*sequence, *retire_prior_to], out)?;
                out.push(id.len() as u8);
                out.extend_from_slice(id);
                out.extend_from_slice(reset_token);
            }
            Frame::RetireConnectionId { sequence } => varint::write(*sequence, out)?,
            Frame::PathChallenge(data) | Frame::PathResponse(data) => out.extend_from_slice(data),
            Frame::Close { code, frame_type, reason } => {
                write_all(&[code.0, *frame_type], out)?;
                write_counted(reason, out)?;
            }
            Frame::CloseApplication { code, reason } => {
                varint::write(*code, out)?;
                write_counted(reason, out)?;
            }
        }
        Ok(())
    }
}

/// Whether each range has a number, and one is missing between any two.
fn is_descending(ranges: &[(u64, u64)]) -> bool {
    let mut below = u64::MAX;
    for (low, high) in ranges {
        if low > high || *high >= below {
            return false;
        }
        // The next range ends at least 2 below this one's start.
        below = low.saturating_sub(1);
    }
    !ranges.is_empty()
}

fn write_ack(ranges: &[(u64, u64)], delay: u64, ecn: Option<EcnCounts>, out: &mut Vec<u8>) -> Result<(), Unsendable> {
    let (low, high) = *ranges.first().ok_or(Unsendable)?;
    write_all(&[high, delay, ranges.len() as u64 - 1, high - low], out)?;
    let mut previous = low;
    for (low, high) in &ranges[1..] {
        write_all(&[previous - high - 2, high - low], out)?;
        previous = *low;
    }
    if let Some(counts) = ecn {
        write_all(&[counts.ect0, counts.ect1, counts.ce], out)?;
    }
    Ok(())
}

fn write_all(values: &[u64], out: &mut Vec<u8>) -> Result<(), Unsendable> {
    for value in values {
        varint::write(*value, out)?;
    }
    Ok(())
}

fn write_counted(bytes: &[u8], out: &mut Vec<u8>) -> Result<(), Unsendable> {
    varint::write(bytes.len() as u64, out)?;
    out.extend_from_slice(bytes);
    Ok(())
}
