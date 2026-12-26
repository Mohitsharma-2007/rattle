//! The bytes of the TLS handshake at one encryption level, in CRYPTO frames (RFC
//! 9000 sections 7.5 and 19.6, RFC 9001 section 4.1.3): a stream each way with no
//! number, no end and no limit that the peer raises.
//!
//! Never absorbs what the bytes say, which is `tls`.

use super::error::ErrorCode;
use super::frame::Frame;
use super::receive::Reassembly;
use super::send::Sender;
use super::varint;

/// How many bytes may wait for the ones before them. The RFC asks for at least 4096
/// (section 7.5). A long chain of certificates that comes in the wrong order fits.
pub const MAX_WAITING: u64 = 1 << 16;

/// Both ways at one level.
#[derive(Clone, Debug)]
pub struct Handshake {
    received: Reassembly,
    /// The end of what came, holes or not.
    end: u64,
    /// TLS reads at a later level now.
    is_over: bool,
    sender: Sender,
}

impl Default for Handshake {
    fn default() -> Handshake {
        // What this side sends is as long as its own TLS makes it.
        let sender = Sender::new(varint::MAX, usize::MAX);
        Handshake { received: Reassembly::default(), end: 0, is_over: false, sender }
    }
}

impl Handshake {
    /// Takes the content of a CRYPTO frame and gives the bytes that are next in order.
    pub fn on_frame(&mut self, offset: u64, data: &[u8]) -> Result<Vec<u8>, ErrorCode> {
        let end = offset.saturating_add(data.len() as u64);
        if self.is_over {
            // What was sent twice may still come. Anything new is too late.
            return if end <= self.received.read_to() { Ok(Vec::new()) } else { Err(ErrorCode::PROTOCOL_VIOLATION) };
        }
        if end > self.received.read_to() + MAX_WAITING {
            return Err(ErrorCode::CRYPTO_BUFFER_EXCEEDED);
        }
        self.received.insert(offset, data).map_err(|_| ErrorCode::PROTOCOL_VIOLATION)?;
        self.end = self.end.max(end);
        Ok(self.received.read(usize::MAX))
    }

    /// TLS has moved on to the next level. Bytes that it never read are an error (RFC
    /// 9001 section 4.1.3): they would have been outside the handshake's protection.
    pub fn on_over(&mut self) -> Result<(), ErrorCode> {
        self.is_over = true;
        if self.end > self.received.read_to() { Err(ErrorCode::PROTOCOL_VIOLATION) } else { Ok(()) }
    }

    /// TLS has these bytes for the peer.
    pub fn write(&mut self, bytes: &[u8]) {
        // The sender has room for all, and is never finished or given up.
        let _ = self.sender.write(bytes);
    }

    /// The next CRYPTO frame of at most `room` bytes. What was lost comes first.
    pub fn next_frame(&mut self, room: usize) -> Option<Frame> {
        // A STREAM frame has a stream number, and so is never shorter.
        match self.sender.next_frame(0, room, u64::MAX)?.0 {
            Frame::Stream { offset, data, .. } => Some(Frame::Crypto { offset, data }),
            _ => None,
        }
    }

    pub fn on_acked(&mut self, offset: u64, len: u64) {
        self.sender.on_acked(offset, len, false);
    }

    pub fn on_lost(&mut self, offset: u64, len: u64) {
        self.sender.on_lost(offset, len, false);
    }
}
