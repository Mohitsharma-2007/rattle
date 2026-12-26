//! HTTP/2 frames (RFC 9113 sections 4 and 6): reading one frame from bytes and
//! writing one, with every size and stream rule of section 6 checked on read.
//!
//! Owns: the 9-octet frame header, the ten frame types, padding, the SETTINGS
//! parameters and their limits, and which error (connection or stream, and its
//! code) a bad frame is. Never absorbs: stream states, flow-control windows or
//! the order of frames on a connection; those belong to the connection layer.
//! Frames of an unknown type come back as `Frame::Unknown` so the caller can
//! ignore them, as section 4.1 requires.

/// The connection preface a client sends first (RFC 9113 section 3.4).
pub const PREFACE: &[u8; 24] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";

/// Length of the frame header.
pub const HEADER_LEN: usize = 9;

/// SETTINGS_MAX_FRAME_SIZE's initial value, and the least it may be.
pub const DEFAULT_MAX_FRAME_SIZE: u32 = 16_384;

/// The most SETTINGS_MAX_FRAME_SIZE may be: 2^24 - 1.
pub const LARGEST_MAX_FRAME_SIZE: u32 = 16_777_215;

/// The largest flow-control window: 2^31 - 1.
pub const MAX_WINDOW: u32 = 0x7fff_ffff;

/// Error codes (RFC 9113 section 7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ErrorCode(pub u32);

impl ErrorCode {
    pub const NO_ERROR: ErrorCode = ErrorCode(0x0);
    pub const PROTOCOL_ERROR: ErrorCode = ErrorCode(0x1);
    pub const INTERNAL_ERROR: ErrorCode = ErrorCode(0x2);
    pub const FLOW_CONTROL_ERROR: ErrorCode = ErrorCode(0x3);
    pub const SETTINGS_TIMEOUT: ErrorCode = ErrorCode(0x4);
    pub const STREAM_CLOSED: ErrorCode = ErrorCode(0x5);
    pub const FRAME_SIZE_ERROR: ErrorCode = ErrorCode(0x6);
    pub const REFUSED_STREAM: ErrorCode = ErrorCode(0x7);
    pub const CANCEL: ErrorCode = ErrorCode(0x8);
    pub const COMPRESSION_ERROR: ErrorCode = ErrorCode(0x9);
    pub const CONNECT_ERROR: ErrorCode = ErrorCode(0xa);
    pub const ENHANCE_YOUR_CALM: ErrorCode = ErrorCode(0xb);
    pub const INADEQUATE_SECURITY: ErrorCode = ErrorCode(0xc);
    pub const HTTP_1_1_REQUIRED: ErrorCode = ErrorCode(0xd);
}

/// What a bad frame costs (RFC 9113 section 5.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameError {
    /// Send GOAWAY with this code and close the connection.
    Connection(ErrorCode),
    /// Send RST_STREAM with this code on this stream; the connection lives on.
    Stream(u32, ErrorCode),
}

/// SETTINGS parameter identifiers (RFC 9113 section 6.5.2).
pub mod setting {
    pub const HEADER_TABLE_SIZE: u16 = 0x1;
    pub const ENABLE_PUSH: u16 = 0x2;
    pub const MAX_CONCURRENT_STREAMS: u16 = 0x3;
    pub const INITIAL_WINDOW_SIZE: u16 = 0x4;
    pub const MAX_FRAME_SIZE: u16 = 0x5;
    pub const MAX_HEADER_LIST_SIZE: u16 = 0x6;
    /// RFC 8441 section 3: 1 says that a client may send a CONNECT with `:protocol`.
    pub const ENABLE_CONNECT_PROTOCOL: u16 = 0x8;
}

/// Frame types (RFC 9113 section 6).
mod kind {
    pub const DATA: u8 = 0x0;
    pub const HEADERS: u8 = 0x1;
    pub const PRIORITY: u8 = 0x2;
    pub const RST_STREAM: u8 = 0x3;
    pub const SETTINGS: u8 = 0x4;
    pub const PUSH_PROMISE: u8 = 0x5;
    pub const PING: u8 = 0x6;
    pub const GOAWAY: u8 = 0x7;
    pub const WINDOW_UPDATE: u8 = 0x8;
    pub const CONTINUATION: u8 = 0x9;
}

/// Flags (RFC 9113 section 6).
mod flag {
    pub const END_STREAM: u8 = 0x1;
    pub const ACK: u8 = 0x1;
    pub const END_HEADERS: u8 = 0x4;
    pub const PADDED: u8 = 0x8;
    pub const PRIORITY: u8 = 0x20;
}

/// The deprecated priority fields a HEADERS or PRIORITY frame may carry
/// (RFC 9113 section 5.3.2): read and kept, never acted on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Priority {
    pub exclusive: bool,
    pub depends_on: u32,
    pub weight: u8,
}

/// One frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Frame {
    Data { stream: u32, end_stream: bool, data: Vec<u8> },
    Headers { stream: u32, end_stream: bool, end_headers: bool, priority: Option<Priority>, block: Vec<u8> },
    Priority { stream: u32, priority: Priority },
    RstStream { stream: u32, code: ErrorCode },
    /// Parameters in the order sent; a known one with a bad value is refused
    /// on read, an unknown one is kept for the caller to ignore.
    Settings { ack: bool, params: Vec<(u16, u32)> },
    PushPromise { stream: u32, end_headers: bool, promised: u32, block: Vec<u8> },
    Ping { ack: bool, data: [u8; 8] },
    GoAway { last_stream: u32, code: ErrorCode, debug: Vec<u8> },
    WindowUpdate { stream: u32, increment: u32 },
    Continuation { stream: u32, end_headers: bool, block: Vec<u8> },
    /// A type this code does not know: to be ignored.
    Unknown { kind: u8, flags: u8, stream: u32, payload: Vec<u8> },
}

/// Reads one frame from the front of `input`. `Ok(None)` means more bytes are
/// needed; `Ok(Some((frame, used)))` gives the frame and the bytes it took.
/// `max_frame_size` is the SETTINGS_MAX_FRAME_SIZE we advertised.
pub fn decode(input: &[u8], max_frame_size: u32) -> Result<Option<(Frame, usize)>, FrameError> {
    if input.len() < HEADER_LEN {
        return Ok(None);
    }
    let length = u32::from_be_bytes([0, input[0], input[1], input[2]]);
    let kind = input[3];
    let flags = input[4];
    // The reserved bit is ignored on receipt (section 4.1).
    let stream = u32::from_be_bytes([input[5], input[6], input[7], input[8]]) & MAX_WINDOW;
    if length > max_frame_size {
        return Err(FrameError::Connection(ErrorCode::FRAME_SIZE_ERROR));
    }
    let end = HEADER_LEN + length as usize;
    if input.len() < end {
        return Ok(None);
    }
    let payload = &input[HEADER_LEN..end];
    let frame = parse(kind, flags, stream, payload)?;
    Ok(Some((frame, end)))
}

fn connection(code: ErrorCode) -> FrameError {
    FrameError::Connection(code)
}

fn protocol() -> FrameError {
    connection(ErrorCode::PROTOCOL_ERROR)
}

fn frame_size() -> FrameError {
    connection(ErrorCode::FRAME_SIZE_ERROR)
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// Strips the padding of a PADDED frame (section 6.1): the pad length octet,
/// then the padding, which may not take the whole payload.
fn unpad(flags: u8, payload: &[u8]) -> Result<&[u8], FrameError> {
    if flags & flag::PADDED == 0 {
        return Ok(payload);
    }
    let &pad = payload.first().ok_or_else(frame_size)?;
    let body = &payload[1..];
    if pad as usize > body.len() {
        return Err(protocol());
    }
    Ok(&body[..body.len() - pad as usize])
}

fn priority_at(bytes: &[u8]) -> Priority {
    let word = u32_at(bytes, 0);
    Priority { exclusive: word & 0x8000_0000 != 0, depends_on: word & MAX_WINDOW, weight: bytes[4] }
}

fn parse(kind: u8, flags: u8, stream: u32, payload: &[u8]) -> Result<Frame, FrameError> {
    match kind {
        kind::DATA => {
            if stream == 0 {
                return Err(protocol());
            }
            let data = unpad(flags, payload)?.to_vec();
            Ok(Frame::Data { stream, end_stream: flags & flag::END_STREAM != 0, data })
        }
        kind::HEADERS => {
            if stream == 0 {
                return Err(protocol());
            }
            let mut body = unpad(flags, payload)?;
            let priority = if flags & flag::PRIORITY != 0 {
                if body.len() < 5 {
                    return Err(frame_size());
                }
                let p = priority_at(body);
                if p.depends_on == stream {
                    return Err(FrameError::Stream(stream, ErrorCode::PROTOCOL_ERROR));
                }
                body = &body[5..];
                Some(p)
            } else {
                None
            };
            Ok(Frame::Headers {
                stream,
                end_stream: flags & flag::END_STREAM != 0,
                end_headers: flags & flag::END_HEADERS != 0,
                priority,
                block: body.to_vec(),
            })
        }
        kind::PRIORITY => {
            if stream == 0 {
                return Err(protocol());
            }
            if payload.len() != 5 {
                return Err(FrameError::Stream(stream, ErrorCode::FRAME_SIZE_ERROR));
            }
            let priority = priority_at(payload);
            if priority.depends_on == stream {
                return Err(FrameError::Stream(stream, ErrorCode::PROTOCOL_ERROR));
            }
            Ok(Frame::Priority { stream, priority })
        }
        kind::RST_STREAM => {
            if stream == 0 {
                return Err(protocol());
            }
            if payload.len() != 4 {
                return Err(frame_size());
            }
            Ok(Frame::RstStream { stream, code: ErrorCode(u32_at(payload, 0)) })
        }
        kind::SETTINGS => {
            if stream != 0 {
                return Err(protocol());
            }
            let ack = flags & flag::ACK != 0;
            if ack && !payload.is_empty() {
                return Err(frame_size());
            }
            if payload.len() % 6 != 0 {
                return Err(frame_size());
            }
            let mut params = Vec::with_capacity(payload.len() / 6);
            for chunk in payload.chunks_exact(6) {
                let id = u16::from_be_bytes([chunk[0], chunk[1]]);
                let value = u32_at(chunk, 2);
                check_setting(id, value)?;
                params.push((id, value));
            }
            Ok(Frame::Settings { ack, params })
        }
        kind::PUSH_PROMISE => {
            if stream == 0 {
                return Err(protocol());
            }
            let body = unpad(flags, payload)?;
            if body.len() < 4 {
                return Err(frame_size());
            }
            let promised = u32_at(body, 0) & MAX_WINDOW;
            if promised == 0 {
                return Err(protocol());
            }
            Ok(Frame::PushPromise {
                stream,
                end_headers: flags & flag::END_HEADERS != 0,
                promised,
                block: body[4..].to_vec(),
            })
        }
        kind::PING => {
            if stream != 0 {
                return Err(protocol());
            }
            if payload.len() != 8 {
                return Err(frame_size());
            }
            let mut data = [0u8; 8];
            data.copy_from_slice(payload);
            Ok(Frame::Ping { ack: flags & flag::ACK != 0, data })
        }
        kind::GOAWAY => {
            if stream != 0 {
                return Err(protocol());
            }
            if payload.len() < 8 {
                return Err(frame_size());
            }
            Ok(Frame::GoAway {
                last_stream: u32_at(payload, 0) & MAX_WINDOW,
                code: ErrorCode(u32_at(payload, 4)),
                debug: payload[8..].to_vec(),
            })
        }
        kind::WINDOW_UPDATE => {
            if payload.len() != 4 {
                return Err(frame_size());
            }
            let increment = u32_at(payload, 0) & MAX_WINDOW;
            if increment == 0 {
                return Err(if stream == 0 {
                    protocol()
                } else {
                    FrameError::Stream(stream, ErrorCode::PROTOCOL_ERROR)
                });
            }
            Ok(Frame::WindowUpdate { stream, increment })
        }
        kind::CONTINUATION => {
            if stream == 0 {
                return Err(protocol());
            }
            Ok(Frame::Continuation { stream, end_headers: flags & flag::END_HEADERS != 0, block: payload.to_vec() })
        }
        _ => Ok(Frame::Unknown { kind, flags, stream, payload: payload.to_vec() }),
    }
}

/// Checks one SETTINGS value against its limits (section 6.5.2).
pub fn check_setting(id: u16, value: u32) -> Result<(), FrameError> {
    match id {
        setting::ENABLE_PUSH if value > 1 => Err(protocol()),
        setting::INITIAL_WINDOW_SIZE if value > MAX_WINDOW => Err(connection(ErrorCode::FLOW_CONTROL_ERROR)),
        setting::MAX_FRAME_SIZE if !(DEFAULT_MAX_FRAME_SIZE..=LARGEST_MAX_FRAME_SIZE).contains(&value) => {
            Err(protocol())
        }
        _ => Ok(()),
    }
}

/// Appends `frame` to `out`, never padded. The caller keeps each payload
/// within the peer's SETTINGS_MAX_FRAME_SIZE and splits a header block into
/// HEADERS and CONTINUATION frames to do so.
pub fn encode(frame: &Frame, out: &mut Vec<u8>) {
    let start = out.len();
    out.extend_from_slice(&[0; HEADER_LEN]);
    let (kind, flags, stream) = match frame {
        Frame::Data { stream, end_stream, data } => {
            out.extend_from_slice(data);
            (kind::DATA, bit(*end_stream, flag::END_STREAM), *stream)
        }
        Frame::Headers { stream, end_stream, end_headers, priority, block } => {
            if let Some(p) = priority {
                push_priority(p, out);
            }
            out.extend_from_slice(block);
            let flags = bit(*end_stream, flag::END_STREAM)
                | bit(*end_headers, flag::END_HEADERS)
                | bit(priority.is_some(), flag::PRIORITY);
            (kind::HEADERS, flags, *stream)
        }
        Frame::Priority { stream, priority } => {
            push_priority(priority, out);
            (kind::PRIORITY, 0, *stream)
        }
        Frame::RstStream { stream, code } => {
            out.extend_from_slice(&code.0.to_be_bytes());
            (kind::RST_STREAM, 0, *stream)
        }
        Frame::Settings { ack, params } => {
            for (id, value) in params {
                out.extend_from_slice(&id.to_be_bytes());
                out.extend_from_slice(&value.to_be_bytes());
            }
            (kind::SETTINGS, bit(*ack, flag::ACK), 0)
        }
        Frame::PushPromise { stream, end_headers, promised, block } => {
            out.extend_from_slice(&(promised & MAX_WINDOW).to_be_bytes());
            out.extend_from_slice(block);
            (kind::PUSH_PROMISE, bit(*end_headers, flag::END_HEADERS), *stream)
        }
        Frame::Ping { ack, data } => {
            out.extend_from_slice(data);
            (kind::PING, bit(*ack, flag::ACK), 0)
        }
        Frame::GoAway { last_stream, code, debug } => {
            out.extend_from_slice(&(last_stream & MAX_WINDOW).to_be_bytes());
            out.extend_from_slice(&code.0.to_be_bytes());
            out.extend_from_slice(debug);
            (kind::GOAWAY, 0, 0)
        }
        Frame::WindowUpdate { stream, increment } => {
            out.extend_from_slice(&(increment & MAX_WINDOW).to_be_bytes());
            (kind::WINDOW_UPDATE, 0, *stream)
        }
        Frame::Continuation { stream, end_headers, block } => {
            out.extend_from_slice(block);
            (kind::CONTINUATION, bit(*end_headers, flag::END_HEADERS), *stream)
        }
        Frame::Unknown { kind, flags, stream, payload } => {
            out.extend_from_slice(payload);
            (*kind, *flags, *stream)
        }
    };
    let length = (out.len() - start - HEADER_LEN) as u32;
    let header = &mut out[start..start + HEADER_LEN];
    header[..3].copy_from_slice(&length.to_be_bytes()[1..]);
    header[3] = kind;
    header[4] = flags;
    // The reserved bit is always sent as 0 (section 4.1).
    header[5..].copy_from_slice(&(stream & MAX_WINDOW).to_be_bytes());
}

fn bit(on: bool, value: u8) -> u8 {
    if on {
        value
    } else {
        0
    }
}

fn push_priority(p: &Priority, out: &mut Vec<u8>) {
    let word = (p.depends_on & MAX_WINDOW) | if p.exclusive { 0x8000_0000 } else { 0 };
    out.extend_from_slice(&word.to_be_bytes());
    out.push(p.weight);
}
