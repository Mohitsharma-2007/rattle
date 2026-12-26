//! W3C Trace Context: the `traceparent` header, read and written strictly.
//!
//! Owns: `parse`, `TraceParent` and `Span`.
//! Never absorbs: an exporter (see the `telemetry` crate). Sampling
//! decisions and `tracestate` are out of scope: this crate only keeps the
//! ids of one trace through a request, so that its log lines can be found
//! (and a collector, if there is one, can join them). `tracestate` is neither
//! read nor written, so a downstream service sees no vendor state.
//! The standard is https://www.w3.org/TR/trace-context/ (Level 1), section
//! 3.2. The properties it keeps, tested in `tests.rs`:
//! - A header is read only as `version "-" trace-id "-" parent-id "-" flags`,
//!   with lowercase hex only (3.2.1), and anything else is ignored, which
//!   starts a new trace (3.2.2.3, 3.2.2.4, 4.3): not 55 characters for
//!   version `00`, version `ff`, an all-zero trace id or parent id, a capital
//!   letter, any other character.
//! - A higher version is read by its first four fields when it is at least 55
//!   characters and the fields are followed by `-` or the end (3.2.4). It is
//!   always written as version `00`.
//! - Only the lowest flag bit (`sampled`) is read; the reserved bits are
//!   written as zero (3.2.2.5).
//! - A request with two `traceparent` headers starts a new trace. The standard
//!   does not say; two readers could pick different ones, so none is taken.
//!   A header longer than `MAX_HEADER` also starts one (3.2.4 says to refuse
//!   a prohibitively large one).
//! - A request that continues a trace keeps its trace id and flags, gets a
//!   span id of its own, and its parent is the id in the header. One that does
//!   not starts a trace: new ids from the caller's `IdSource`, not sampled
//!   (this crate decides nothing about sampling), no parent.
//! - An id that is all zeros is not valid (3.2.2.3), so a source that gives
//!   zeros (a broken one) still gets a valid id: the last byte is set to 1.
//! - What is sent on, `Span::traceparent`, has this span's id as the parent id
//!   (3.4, "update parent-id").

use crate::requests::{hex, IdSource};
use http::request::Request;

pub const HEADER: &str = "traceparent";
/// Longer headers are not parsed (the standard says to refuse "prohibitively
/// large" ones); a version 00 header has 55 characters.
pub const MAX_HEADER: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TraceParent {
    pub trace_id: [u8; 16],
    pub parent_id: [u8; 8],
    pub sampled: bool,
}

/// The header's value, or None where the standard says to ignore it.
pub fn parse(value: &str) -> Option<TraceParent> {
    let b = value.as_bytes();
    if b.len() < 55 || b.len() > MAX_HEADER || b[2] != b'-' || b[35] != b'-' || b[52] != b'-' {
        return None;
    }
    let (mut version, mut trace_id, mut parent_id, mut flags) = ([0u8; 1], [0u8; 16], [0u8; 8], [0u8; 1]);
    hex_into(&b[0..2], &mut version)?;
    hex_into(&b[3..35], &mut trace_id)?;
    hex_into(&b[36..52], &mut parent_id)?;
    hex_into(&b[53..55], &mut flags)?;
    let length_fits = match version[0] {
        0xff => false,
        0 => b.len() == 55,
        _ => b.len() == 55 || b[55] == b'-',
    };
    if !length_fits || trace_id == [0; 16] || parent_id == [0; 8] {
        return None;
    }
    Some(TraceParent { trace_id, parent_id, sampled: flags[0] & 1 == 1 })
}

impl TraceParent {
    /// Version `00`, lowercase, and the reserved flag bits at zero.
    pub fn header(&self) -> String {
        format!("00-{}-{}-{}", hex(&self.trace_id), hex(&self.parent_id), if self.sampled { "01" } else { "00" })
    }
}

/// Reads lowercase hex pairs into `out`; None for any other byte.
fn hex_into(text: &[u8], out: &mut [u8]) -> Option<()> {
    let digit = |byte: u8| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    };
    for (slot, pair) in out.iter_mut().zip(text.chunks(2)) {
        *slot = digit(pair[0])? << 4 | digit(pair[1])?;
    }
    Some(())
}

/// One request's place in a trace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub trace_id: [u8; 16],
    pub span_id: [u8; 8],
    /// The caller's span, when the request came with a valid header.
    pub parent_id: Option<[u8; 8]>,
    pub sampled: bool,
}

impl Span {
    /// The span of `request`: its trace if it has one valid `traceparent`,
    /// else a new trace.
    pub fn begin(request: &Request, ids: &dyn IdSource) -> Span {
        let mut found = request.headers.iter().filter(|(name, _)| name.eq_ignore_ascii_case(HEADER));
        let incoming = match (found.next(), found.next()) {
            (Some((_, value)), None) => parse(value),
            _ => None,
        };
        match incoming {
            Some(from) => Span { trace_id: from.trace_id, span_id: new_id(ids), parent_id: Some(from.parent_id), sampled: from.sampled },
            None => Span { trace_id: new_id(ids), span_id: new_id(ids), parent_id: None, sampled: false },
        }
    }

    /// The `traceparent` value for a request that this one makes.
    pub fn traceparent(&self) -> String {
        TraceParent { trace_id: self.trace_id, parent_id: self.span_id, sampled: self.sampled }.header()
    }
}

fn new_id<const N: usize>(ids: &dyn IdSource) -> [u8; N] {
    let mut id = [0u8; N];
    ids.fill(&mut id);
    if id == [0u8; N] {
        id[N - 1] = 1;
    }
    id
}
