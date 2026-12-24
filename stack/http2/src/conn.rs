//! One server-side HTTP/2 connection (RFC 9113): bytes in, events and bytes
//! out. It checks the client preface, answers SETTINGS and PING, joins
//! HEADERS with their CONTINUATIONs and decodes them with HPACK, keeps the
//! stream states and windows in `stream::Streams`, and turns each error into
//! RST_STREAM or GOAWAY as section 5.4 asks.
//!
//! Pure: the caller reads the socket into `recv`, writes what `take_output`
//! returns, and answers requests with `send_headers` and `send_data`. The
//! server never pushes.
//!
//! After `go_away` the connection keeps what its GOAWAY said (section 6.8):
//! the streams that were open go on, and frames on a stream the client opens
//! above the last one named are dropped, with no event and no answer. Their
//! header blocks are still decoded and their DATA still counted, so the
//! HPACK tables and the connection's window stay in step with the client's.
//!
//! A tunnel (section 8.5) is a stream that the caller marks with `tunnel`
//! when it answers a CONNECT with a 2xx: this crate reads no field of a
//! request, so it cannot tell by itself. `tunnel` says what changes.

use crate::frame::{self, setting, ErrorCode, Frame, FrameError, DEFAULT_MAX_FRAME_SIZE, LARGEST_MAX_FRAME_SIZE};
use crate::hpack::{Decoder, Encoder, Header, DEFAULT_TABLE_SIZE};
use crate::stream::{State, Streams, DEFAULT_WINDOW};

/// What this server advertises in its first SETTINGS frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub max_concurrent_streams: u32,
    /// At least 65,535: the client may fill the default window before it has
    /// seen ours, so a smaller one could not be enforced.
    pub initial_window_size: u32,
    /// From 16,384 to 16,777,215.
    pub max_frame_size: u32,
    pub max_header_list_size: u32,
    /// Sends SETTINGS_ENABLE_CONNECT_PROTOCOL 1 (RFC 8441 section 3): the
    /// client may then send a CONNECT with `:protocol`. Only for a caller
    /// that answers such a request, since the setting cannot be taken back.
    /// Nothing else changes here: the request comes as any other does.
    pub enable_connect_protocol: bool,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            max_concurrent_streams: 100,
            initial_window_size: 1 << 20,
            max_frame_size: DEFAULT_MAX_FRAME_SIZE,
            max_header_list_size: 64 << 10,
            enable_connect_protocol: false,
        }
    }
}

/// What the client did, in the order it did it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// A new request's header list.
    Request { stream: u32, headers: Vec<Header>, end_stream: bool },
    /// Request body bytes. Give them back with `release` once consumed.
    Data { stream: u32, data: Vec<u8>, end_stream: bool },
    /// Trailers, which end the request.
    Trailers { stream: u32, headers: Vec<Header> },
    /// The client reset a stream, or the server did after a stream error.
    Reset { stream: u32, code: ErrorCode },
    /// The client is going away; streams above `last_stream` were not processed.
    GoAway { last_stream: u32, code: ErrorCode },
}

/// A header block still waiting for its CONTINUATION frames.
struct Pending {
    stream: u32,
    end_stream: bool,
    block: Vec<u8>,
}

pub struct Connection {
    config: Config,
    input: Vec<u8>,
    output: Vec<u8>,
    preface_seen: bool,
    settings_seen: bool,
    pending: Option<Pending>,
    decoder: Decoder,
    encoder: Encoder,
    streams: Streams,
    peer_max_frame_size: u32,
    /// Set once GOAWAY is sent for a connection error: nothing more is read.
    closed: bool,
    /// The last stream that the GOAWAY of `go_away` named, once it is sent.
    going_away: Option<u32>,
}

impl Connection {
    /// A connection with its SETTINGS frame already queued. `None` when the
    /// config is out of range.
    pub fn new(config: Config) -> Option<Connection> {
        if config.initial_window_size < DEFAULT_WINDOW
            || frame::check_setting(setting::INITIAL_WINDOW_SIZE, config.initial_window_size).is_err()
            || !(DEFAULT_MAX_FRAME_SIZE..=LARGEST_MAX_FRAME_SIZE).contains(&config.max_frame_size)
        {
            return None;
        }
        let mut c = Connection {
            config,
            input: Vec::new(),
            output: Vec::new(),
            preface_seen: false,
            settings_seen: false,
            pending: None,
            decoder: Decoder::new(DEFAULT_TABLE_SIZE, config.max_header_list_size as usize),
            encoder: Encoder::new(true),
            streams: Streams::new(config.max_concurrent_streams, config.initial_window_size),
            peer_max_frame_size: DEFAULT_MAX_FRAME_SIZE,
            closed: false,
            going_away: None,
        };
        let mut params = vec![
            (setting::ENABLE_PUSH, 0),
            (setting::MAX_CONCURRENT_STREAMS, config.max_concurrent_streams),
            (setting::INITIAL_WINDOW_SIZE, config.initial_window_size),
            (setting::MAX_FRAME_SIZE, config.max_frame_size),
            (setting::MAX_HEADER_LIST_SIZE, config.max_header_list_size),
        ];
        // This is the one SETTINGS frame the connection sends that is not an
        // acknowledgment, so a 1 is never followed by a 0 (RFC 8441 section 3).
        if config.enable_connect_protocol {
            params.push((setting::ENABLE_CONNECT_PROTOCOL, 1));
        }
        c.queue(&Frame::Settings { ack: false, params });
        // The connection window is not set by SETTINGS (6.9.2): open it up front.
        let extra = config.initial_window_size - DEFAULT_WINDOW;
        if extra > 0 {
            c.streams.widen_recv(extra);
            c.queue(&Frame::WindowUpdate { stream: 0, increment: extra });
        }
        Some(c)
    }

    /// True once the connection has failed and sent GOAWAY; the caller writes
    /// the remaining output and closes the socket.
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    pub fn state(&self, stream: u32) -> State {
        self.streams.state(stream)
    }

    /// Bytes to write to the socket.
    pub fn take_output(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.output)
    }

    fn queue(&mut self, f: &Frame) {
        frame::encode(f, &mut self.output);
    }

    /// Reads what arrived from the socket and returns what the client did.
    pub fn recv(&mut self, bytes: &[u8]) -> Vec<Event> {
        let mut events = Vec::new();
        if self.closed {
            return events;
        }
        self.input.extend_from_slice(bytes);
        if !self.preface_seen {
            let n = self.input.len().min(frame::PREFACE.len());
            if self.input[..n] != frame::PREFACE[..n] {
                self.fail_connection(ErrorCode::PROTOCOL_ERROR);
                return events;
            }
            if n < frame::PREFACE.len() {
                return events;
            }
            self.input.drain(..n);
            self.preface_seen = true;
        }
        let mut at = 0;
        while !self.closed {
            let (f, used) = match frame::decode(&self.input[at..], self.config.max_frame_size) {
                Ok(Some(found)) => found,
                Ok(None) => break,
                Err(mut e) => {
                    // A frame that cannot be parsed: a stream error still has its
                    // length, so skip just that frame. A HEADERS frame's block was
                    // not decoded, so the HPACK tables are out of step: end the
                    // connection instead (section 5.4.1 allows it).
                    let length = frame_length(&self.input[at..]);
                    if matches!(e, FrameError::Stream(..)) && self.input[at + 3] == 0x1 {
                        e = FrameError::Connection(ErrorCode::PROTOCOL_ERROR);
                    }
                    // (A frame of a stream that a GOAWAY left out is dropped,
                    // whatever is wrong with it: section 6.8.)
                    if !matches!(e, FrameError::Stream(stream, _) if self.drops(stream)) {
                        self.error(e, &mut events);
                    }
                    if self.closed || self.input.len() - at < frame::HEADER_LEN + length {
                        break;
                    }
                    at += frame::HEADER_LEN + length;
                    continue;
                }
            };
            let flow_len = (used - frame::HEADER_LEN) as u32;
            at += used;
            if let Err(e) = self.handle(f, flow_len, &mut events) {
                self.error(e, &mut events);
            }
        }
        self.input.drain(..at);
        events
    }

    fn error(&mut self, e: FrameError, events: &mut Vec<Event>) {
        match e {
            FrameError::Connection(code) => self.fail_connection(code),
            FrameError::Stream(stream, code) => {
                self.streams.send_reset(stream);
                self.queue(&Frame::RstStream { stream, code });
                events.push(Event::Reset { stream, code });
            }
        }
    }

    fn fail_connection(&mut self, code: ErrorCode) {
        let last_stream = self.streams.last_peer();
        self.queue(&Frame::GoAway { last_stream, code, debug: Vec::new() });
        self.closed = true;
    }

    /// Whether frames on `stream` are dropped: a stream of the client's above
    /// the last one that the GOAWAY of `go_away` named (section 6.8).
    fn drops(&self, stream: u32) -> bool {
        matches!(self.going_away, Some(last) if stream > last && stream % 2 == 1)
    }

    fn handle(&mut self, f: Frame, flow_len: u32, events: &mut Vec<Event>) -> Result<(), FrameError> {
        let protocol = FrameError::Connection(ErrorCode::PROTOCOL_ERROR);
        // The client's first frame is SETTINGS (section 3.4).
        if !self.settings_seen && !matches!(f, Frame::Settings { ack: false, .. }) {
            return Err(protocol);
        }
        // A header block's CONTINUATIONs come next, on its stream (6.10).
        if let Some(p) = &mut self.pending {
            let Frame::Continuation { stream, end_headers, block } = f else {
                return Err(protocol);
            };
            if stream != p.stream {
                return Err(protocol);
            }
            p.block.extend_from_slice(&block);
            if p.block.len() > self.config.max_header_list_size as usize + self.config.max_frame_size as usize {
                return Err(FrameError::Connection(ErrorCode::ENHANCE_YOUR_CALM));
            }
            if end_headers {
                let p = self.pending.take().expect("pending checked above");
                return self.headers(p.stream, p.end_stream, &p.block, events);
            }
            return Ok(());
        }
        match f {
            Frame::Headers { stream, end_stream, end_headers, block, .. } => {
                if end_headers {
                    self.headers(stream, end_stream, &block, events)
                } else {
                    self.pending = Some(Pending { stream, end_stream, block });
                    Ok(())
                }
            }
            Frame::Continuation { .. } => Err(protocol),
            // Dropped, but still counted against the connection's window, which
            // gets the room back at once (section 6.8).
            Frame::Data { stream, .. } if self.drops(stream) => {
                self.streams.recv_dropped_data(flow_len)?;
                if flow_len > 0 {
                    self.queue(&Frame::WindowUpdate { stream: 0, increment: flow_len });
                }
                Ok(())
            }
            Frame::RstStream { stream, .. } | Frame::WindowUpdate { stream, .. } if self.drops(stream) => Ok(()),
            Frame::Data { stream, end_stream, data } => {
                let tunnel = self.streams.is_tunnel(stream);
                if let Err(e) = self.streams.recv_data(stream, flow_len, end_stream) {
                    // A refused frame still used the connection window: give it back.
                    if let FrameError::Stream(..) = e {
                        for f in self.streams.release(0, flow_len)? {
                            self.queue(&f);
                        }
                    }
                    return Err(e);
                }
                // A tunnel's bytes are held against its own window alone, so
                // the connection has its share back now.
                if tunnel {
                    for f in self.streams.release(0, flow_len)? {
                        self.queue(&f);
                    }
                }
                // Padding is not handed on, so give its share back now. (For
                // a tunnel that this frame ended that is only the count that
                // `Streams` keeps of what the application still holds.)
                let padding = flow_len - data.len() as u32;
                if padding > 0 {
                    for f in self.streams.release(stream, padding)? {
                        self.queue(&f);
                    }
                }
                if !data.is_empty() || end_stream {
                    events.push(Event::Data { stream, data, end_stream });
                }
                Ok(())
            }
            Frame::Priority { .. } => Ok(()),
            Frame::RstStream { stream, code } => {
                let was_live = !matches!(self.streams.state(stream), State::Idle | State::Closed);
                self.streams.recv_reset(stream)?;
                if was_live {
                    events.push(Event::Reset { stream, code });
                }
                Ok(())
            }
            Frame::Settings { ack: true, .. } => Ok(()),
            Frame::Settings { ack: false, params } => {
                self.settings_seen = true;
                for (id, value) in params {
                    match id {
                        // The client allows a size and the server picks one up to it (RFC 7541 section 4.2):
                        // never more than the default, so the client does not choose what the server holds.
                        setting::HEADER_TABLE_SIZE => self.encoder.set_max_table_size((value as usize).min(DEFAULT_TABLE_SIZE)),
                        setting::INITIAL_WINDOW_SIZE => self.streams.recv_initial_window(value)?,
                        setting::MAX_FRAME_SIZE => self.peer_max_frame_size = value,
                        _ => {}
                    }
                }
                self.queue(&Frame::Settings { ack: true, params: Vec::new() });
                Ok(())
            }
            // Only a server may push (section 8.4).
            Frame::PushPromise { .. } => Err(protocol),
            Frame::Ping { ack: false, data } => {
                self.queue(&Frame::Ping { ack: true, data });
                Ok(())
            }
            Frame::Ping { ack: true, .. } => Ok(()),
            Frame::GoAway { last_stream, code, .. } => {
                events.push(Event::GoAway { last_stream, code });
                Ok(())
            }
            Frame::WindowUpdate { stream, increment } => self.streams.recv_window_update(stream, increment),
            Frame::Unknown { .. } => Ok(()),
        }
    }

    fn headers(&mut self, stream: u32, end_stream: bool, block: &[u8], events: &mut Vec<Event>) -> Result<(), FrameError> {
        // Decode first, even for a stream about to be refused: the dynamic
        // table must stay in step with the client's.
        let headers = self.decoder.decode(block).map_err(|_| FrameError::Connection(ErrorCode::COMPRESSION_ERROR))?;
        if self.drops(stream) {
            return Ok(());
        }
        let new = self.streams.state(stream) == State::Idle;
        self.streams.recv_headers(stream, end_stream)?;
        events.push(if new {
            Event::Request { stream, headers, end_stream }
        } else {
            Event::Trailers { stream, headers }
        });
        Ok(())
    }

    /// Request body bytes the application has consumed: queues the
    /// WINDOW_UPDATE frames that let the client send more. For a tunnel
    /// (`tunnel`) that is the stream's window alone.
    pub fn release(&mut self, stream: u32, n: u32) -> Result<(), FrameError> {
        for f in self.streams.release(stream, n)? {
            self.queue(&f);
        }
        Ok(())
    }

    /// Sends a response head or trailers, split into HEADERS and
    /// CONTINUATION frames that fit the client's SETTINGS_MAX_FRAME_SIZE.
    pub fn send_headers(&mut self, stream: u32, headers: &[Header], end_stream: bool) -> Result<(), FrameError> {
        self.streams.send_headers(stream, end_stream)?;
        let mut block = Vec::new();
        self.encoder.encode(headers, &mut block);
        let max = self.peer_max_frame_size as usize;
        let mut chunks = block.chunks(max);
        let first = chunks.next().unwrap_or(&[]).to_vec();
        let rest: Vec<&[u8]> = chunks.collect();
        self.queue(&Frame::Headers { stream, end_stream, end_headers: rest.is_empty(), priority: None, block: first });
        for (i, chunk) in rest.iter().enumerate() {
            let end_headers = i + 1 == rest.len();
            self.queue(&Frame::Continuation { stream, end_headers, block: chunk.to_vec() });
        }
        Ok(())
    }

    /// Sends as much of `data` as the flow-control windows allow, in frames
    /// that fit the client's SETTINGS_MAX_FRAME_SIZE, and returns how much
    /// went. `end_stream` is sent only with the last byte; send the rest once
    /// a WINDOW_UPDATE arrives.
    pub fn send_data(&mut self, stream: u32, data: &[u8], end_stream: bool) -> Result<usize, FrameError> {
        if !matches!(self.streams.state(stream), State::Open | State::HalfClosedRemote) {
            return Err(FrameError::Connection(ErrorCode::INTERNAL_ERROR));
        }
        let n = data.len().min(self.streams.send_capacity(stream) as usize);
        let all = n == data.len();
        let max = self.peer_max_frame_size as usize;
        let mut sent = 0;
        loop {
            let len = (n - sent).min(max);
            let last = sent + len == n;
            let end = all && end_stream && last;
            self.streams.send_data(stream, len as u32, end)?;
            if len > 0 || end {
                self.queue(&Frame::Data { stream, end_stream: end, data: data[sent..sent + len].to_vec() });
            }
            sent += len;
            if last {
                return Ok(n);
            }
        }
    }

    /// Says that `stream` is a tunnel from now on (section 8.5): call it when
    /// the 2xx answer to a CONNECT is sent. True when the stream is open in
    /// both directions, and it is a tunnel then. False for any other stream
    /// (one that was never opened, a closed one, one that either side has
    /// ended), and nothing changes. A second call for a tunnel changes nothing.
    ///
    /// Two things differ for a tunnel. HEADERS from the client are a stream
    /// error (PROTOCOL_ERROR): it carries DATA and nothing else. And its
    /// bytes are held against its own window alone: the connection's window
    /// gets them back when they arrive, also those that came before this
    /// call, and `release` gives back the stream's window only. So a tunnel
    /// that nobody reads stops at `initial_window_size` and holds up no other
    /// stream.
    ///
    /// What the connection's window bounds is then only what the other
    /// streams hold. A connection can make its caller hold at most
    /// `initial_window_size` unreleased bytes for each tunnel and at most
    /// that for all its other streams together: with every stream a tunnel
    /// whose window is shut, less than
    /// `(max_concurrent_streams + 1) * initial_window_size`, where without
    /// tunnels it is `initial_window_size`.
    ///
    /// The bound holds when tunnels end, too. A tunnel that ends while the
    /// caller still holds bytes of it keeps its place among the
    /// `max_concurrent_streams` until `release` has been told of them all
    /// (no frame is sent for them). So release every byte of every `Data`
    /// event, as for any stream, also after the tunnel's `Reset` or end: a
    /// caller that only drops them leaves the place taken for good.
    pub fn tunnel(&mut self, stream: u32) -> bool {
        let Some(frames) = self.streams.tunnel(stream) else { return false };
        for f in frames {
            self.queue(&f);
        }
        true
    }

    /// Resets one of the client's streams, for example when the handler fails.
    pub fn reset(&mut self, stream: u32, code: ErrorCode) {
        self.streams.send_reset(stream);
        self.queue(&Frame::RstStream { stream, code });
    }

    /// Starts a graceful shutdown: tells the client the last stream that will
    /// be answered. Streams that are open go on; frames on a stream the
    /// client opens after this are dropped (section 6.8).
    pub fn go_away(&mut self) {
        let last_stream = self.streams.last_peer();
        self.going_away = Some(last_stream);
        self.queue(&Frame::GoAway { last_stream, code: ErrorCode::NO_ERROR, debug: Vec::new() });
    }
}

fn frame_length(input: &[u8]) -> usize {
    u32::from_be_bytes([0, input[0], input[1], input[2]]) as usize
}
