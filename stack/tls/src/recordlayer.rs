//! The record layer of one connection, as a state machine's input and output: bytes in, events out, and
//! messages in, bytes out. No I/O, no clock, no randomness.
//!
//! [`RecordLayer`] sits between the transport and the handshake. It finds records in the bytes that [`push`]
//! takes, decides **what each record is before anything is opened**, opens the protected ones, joins handshake
//! fragments into whole messages and hands out [`Event`]s. On the way out it cuts messages and data into records
//! and protects them. It holds the rules of RFC 9846 section 5 that `record.rs` cannot hold, because they need
//! the state of the connection:
//!
//! * **Sorting by outer type before `open`.** A failed [`Opener::open`](crate::record::Opener::open) ends that
//!   `Opener`, and a record of outer type 20 is one. Section 5: a receiver "may receive an unencrypted record of
//!   type change_cipher_spec consisting of the single byte value 0x01 at any time after the first ClientHello
//!   message has been sent or received and before the peer's Finished message has been received" and must drop
//!   it, "so it is necessary to detect this condition prior to attempting to deprotect the record". Only records
//!   of outer type 23 reach `open` (the tests count the calls).
//! * **Handshake messages do not span key changes.** Section 5.1: "Implementations MUST verify that all messages
//!   immediately preceding a key change align with a record boundary; if not, then they MUST terminate the
//!   connection with an unexpected_message alert." [`RecordLayer::set_read_keys`] is the only way to change the
//!   read keys and it refuses unless no part of a message is waiting.
//! * **Handshake messages are not interleaved** with other record types (section 5.1). The one exception is a
//!   plain alert, which is the peer's alert wherever it comes (it ends the connection either way, and the caller
//!   learns what the peer said instead of `unexpected_message`).
//!
//! # What each record is
//!
//! The read side has three states: `Plain` (no keys yet), `Unconfirmed` (the peer's handshake keys are set and
//! no record has opened under them yet) and `Confirmed` (one has). `ccs window` is a flag that the caller
//! sets: open from the first ClientHello until the peer's Finished.
//!
//! | Outer type | `Plain` | `Unconfirmed` | `Confirmed` |
//! |---|---|---|---|
//! | 23 | `unexpected_message` (over 2^14 bytes: `record_overflow`) | opened | opened |
//! | 20, 21 or 22, over 2^14 bytes | `record_overflow` | `record_overflow` | `record_overflow` |
//! | 22 | handshake fragment (empty: `decode_error`) | `unexpected_message` | `unexpected_message` |
//! | 21 | `UnprotectedAlert` (not 2 bytes: `decode_error`) | `UnprotectedAlert` (same) | `unexpected_message` |
//! | 20 | dropped if the window is open and the body is the byte 1, else `unexpected_message` | same | same |
//! | any other | `unexpected_message` | `unexpected_message` | `unexpected_message` |
//!
//! A protected record's length over 2^14 + 256 is `record_overflow`, judged from the header alone. An opened
//! record's inner type is handshake, alert or application data (anything else was refused by `open`), and an
//! alert must be exactly two bytes (`decode_error`).
//!
//! **A plain alert is never a closure.** A client that could not process our ServerHello has no keys and sends
//! its alert in the clear, and RFC 9846 Appendix A.1 says that clients "may send alerts that derive from
//! post-ServerHello messages in the clear" (no sentence says where a server must take one, so taking it in
//! `Plain` and `Unconfirmed` is a choice). It comes out as [`Event::UnprotectedAlert`], never as
//! [`Event::Alert`], so that a plain `close_notify` cannot look like a clean end: nothing authenticates it.
//!
//! # Bounds
//!
//! * The input holds **one record**: at most 5 + 2^14 + 256 = 16,645 bytes. `push` takes the 5 header bytes
//!   first, judges the header (type and length by the table above) and only then takes the body, so a header
//!   that claims 65,535 bytes is refused after 5 bytes and no body is stored. It never takes bytes of a second
//!   record; the caller offers the rest again after `next`.
//! * The handshake joiner holds at most 4 + `max_message` + 2^14 bytes (`MessageReader`'s own bound), and a
//!   message that claims more than `max_message` is refused as soon as its 4 header bytes are there.
//! * The output holds what has been written and not taken: the caller bounds it (`output_len`). Each record of
//!   output is at most 5 + 2^14 + 1 + 16 bytes; a message of `n` bytes becomes `ceil(n / 2^14)` records, so the
//!   output grows by at most `n + 22 * (n / 2^14 + 1)` bytes, with `n` at most 2^24 + 3, which cannot overflow.
//! * Every sum above is of constants below 2^26 in `usize`.
//!
//! # Failure
//!
//! Every refusal is an [`Error`] with its alert; the first one is kept and every later call returns it
//! (`push` takes nothing). The caller sends the alert (`write_alert`) and closes.
//!
//! No branch or index here depends on a secret: the branches are on record types and lengths, which are in the
//! clear. The keys are inside `Sealer` and `Opener`.
//!
//! Status: plain Rust, tested against records made by OpenSSL and against every outer type in every state.
//! Not proved.
//!
//! [`push`]: RecordLayer::push

use crate::error::{Alert, AlertDescription, Error, Result};
use crate::handshake::{Message, MessageReader};
use crate::plaintext::{
    self, ContentType, Protection, RecordHeader, HEADER_LEN, LEGACY_VERSION, MAX_PLAINTEXT_LEN,
};
use crate::record::{OpenError, Opener, SealError, Sealer};
use crate::schedule::TrafficSecret;
use crate::suite::Suite;

/// What the read side found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// A whole handshake message, header included.
    Message(Message),
    /// An alert that came in a protected record: authenticated, so a `close_notify` here is a real closure.
    Alert(Alert),
    /// An alert that came in the clear: nothing authenticates it, so it is never a closure.
    UnprotectedAlert(Alert),
    /// Application data that opened (it may be empty).
    Data(Vec<u8>),
    /// A record that was dropped (a compatibility `change_cipher_spec`).
    Ignored,
}

/// The record layer of one connection (see the module doc).
pub struct RecordLayer {
    /// The cipher suite of the keys that are set from now on.
    suite: Suite,
    /// The record being received: its header and as much of its body as has come.
    input: Vec<u8>,
    /// True once the header in `input` has been judged.
    judged: bool,
    messages: MessageReader,
    /// `None` until the peer's handshake keys are set.
    read: Option<Opener>,
    /// True once a record has opened under the current keys of `read`.
    confirmed: bool,
    write: Option<Sealer>,
    /// Whether a plain `change_cipher_spec` may be dropped now.
    window: bool,
    out: Vec<u8>,
    failed: Option<Error>,
    /// How many times `open` was called, for the tests.
    #[cfg(test)]
    opens: usize,
}

fn open_error(error: OpenError) -> Error {
    let reason = match error {
        OpenError::Malformed => "a protected record is cut or its length is wrong",
        OpenError::NotProtected => "a protected record does not have outer type 23",
        OpenError::RecordOverflow => "a protected record is over the limit",
        OpenError::BadRecordMac => "a protected record does not check out",
        OpenError::NoContentType => "a protected record has no content type inside",
        OpenError::UnknownContentType(_) => "a protected record has a content type that may not be protected",
        OpenError::EmptyContent(_) => "an empty handshake or alert record",
        OpenError::SequenceExhausted => "the sequence number of the peer is used up",
        OpenError::Closed => "an earlier protected record failed",
    };
    Error::new(error.alert(), reason)
}

/// Every refusal of a `Sealer` is a fault on our side: the peer did nothing.
fn seal_error(_: SealError) -> Error {
    Error::internal("a record could not be protected")
}

fn unexpected(reason: &'static str) -> Error {
    Error::new(AlertDescription::UnexpectedMessage, reason)
}

impl RecordLayer {
    /// A record layer with no keys in either direction. A handshake message whose body is over `max_message`
    /// bytes is refused (`decode_error`) as soon as its header is read.
    pub fn new(max_message: usize) -> RecordLayer {
        RecordLayer {
            suite: Suite::ChaCha20Poly1305,
            input: Vec::new(),
            judged: false,
            messages: MessageReader::new(max_message),
            read: None,
            confirmed: false,
            write: None,
            window: false,
            out: Vec::new(),
            failed: None,
            #[cfg(test)]
            opens: 0,
        }
    }

    /// The first refusal, if there was one.
    pub fn failure(&self) -> Option<Error> {
        self.failed
    }

    fn fail<T>(&mut self, error: Error) -> Result<T> {
        if self.failed.is_none() {
            self.failed = Some(error);
        }
        Err(error)
    }

    /// Whether a plain `change_cipher_spec` of one byte may be dropped now. The caller opens it when the first
    /// ClientHello has been taken, and closes it when the peer's Finished has been taken.
    pub fn set_ccs_window(&mut self, open: bool) {
        self.window = open;
    }

    /// The cipher suite of the keys that are set from now on, in both directions: ChaCha20-Poly1305 until this is
    /// called. The caller calls it once, when the handshake has chosen and before the first keys are set.
    pub fn set_suite(&mut self, suite: Suite) {
        self.suite = suite;
    }

    pub fn suite(&self) -> Suite {
        self.suite
    }

    // ----- reading -----

    fn protection(&self) -> Protection {
        match self.read {
            None => Protection::None,
            Some(_) => Protection::Protected,
        }
    }

    /// Judges the header in `input` (its first 5 bytes are there) by the table of the module doc, so that
    /// a record that is refused is refused before its body is stored.
    fn judge(&mut self) -> Result<()> {
        let header = match RecordHeader::parse(&self.input, self.protection()) {
            Ok(Some(header)) => header,
            Ok(None) => return Ok(()),
            Err(error) => return self.fail(error),
        };
        let length = usize::from(header.length);
        let protected = self.read.is_some();
        let confirmed = self.confirmed;
        let ty = header.content_type;
        let checked = match (ty, protected) {
            (ContentType::ApplicationData, false) => Err(unexpected("application data before the keys are set")),
            (ContentType::ApplicationData, true) => Ok(()),
            _ if length > MAX_PLAINTEXT_LEN => {
                Err(Error::new(AlertDescription::RecordOverflow, "a plain record is over 2^14 bytes"))
            }
            (ContentType::Handshake, false) => Ok(()),
            (ContentType::Handshake, true) => Err(unexpected("a plain handshake record after the keys are set")),
            (ContentType::Alert, true) if confirmed => Err(unexpected("a plain alert after a record has opened")),
            (ContentType::Alert, _) if length != 2 => Err(Error::decode("an alert record is exactly two bytes")),
            (ContentType::Alert, _) => Ok(()),
            (ContentType::ChangeCipherSpec, _) if !self.window => {
                Err(unexpected("change_cipher_spec outside the handshake"))
            }
            (ContentType::ChangeCipherSpec, _) if length != 1 => {
                Err(unexpected("change_cipher_spec is not the single byte 1"))
            }
            (ContentType::ChangeCipherSpec, _) => Ok(()),
        };
        match checked {
            Ok(()) => {
                self.judged = true;
                Ok(())
            }
            Err(error) => self.fail(error),
        }
    }

    /// The length of the record being received, header included. Only after its header has come.
    fn record_len(&self) -> usize {
        HEADER_LEN + (usize::from(self.input[3]) << 8 | usize::from(self.input[4]))
    }

    /// Takes bytes of the record being received and says how many. At most one record is held: the header
    /// first (5 bytes), judged, then the rest of the body. The bytes that are not taken are offered again by
    /// the caller after [`next`](RecordLayer::next). Takes nothing after a failure.
    pub fn push(&mut self, bytes: &[u8]) -> usize {
        if self.failed.is_some() {
            return 0;
        }
        let mut taken = 0;
        if self.input.len() < HEADER_LEN {
            taken = bytes.len().min(HEADER_LEN - self.input.len());
            self.input.extend_from_slice(&bytes[..taken]);
        }
        if self.input.len() == HEADER_LEN && !self.judged {
            if self.judge().is_err() {
                return taken;
            }
        }
        if self.judged {
            let more = (bytes.len() - taken).min(self.record_len() - self.input.len());
            self.input.extend_from_slice(&bytes[taken..taken + more]);
            taken += more;
        }
        taken
    }

    /// The next event, or `Ok(None)` if more bytes are needed. A record that holds several messages gives them
    /// one call at a time. After an `Err` every call gives the same `Err`.
    pub fn next(&mut self) -> Result<Option<Event>> {
        loop {
            if let Some(error) = self.failed {
                return Err(error);
            }
            match self.messages.next_message() {
                Err(error) => return self.fail(error),
                Ok(Some(message)) => return Ok(Some(Event::Message(message))),
                Ok(None) => {}
            }
            if !self.judged || self.input.len() < self.record_len() {
                return Ok(None);
            }
            let record = std::mem::take(&mut self.input);
            self.judged = false;
            if let Some(event) = self.take_record(&record)? {
                return Ok(Some(event));
            }
        }
    }

    /// One whole record, already judged. `Ok(None)` for a handshake fragment that has not made a message.
    fn take_record(&mut self, record: &[u8]) -> Result<Option<Event>> {
        let fragment = &record[HEADER_LEN..];
        match record[0] {
            23 => {
                let Some(opener) = &mut self.read else {
                    return self.fail(unexpected("application data before the keys are set"));
                };
                #[cfg(test)]
                {
                    self.opens += 1;
                }
                let opened = match opener.open(record) {
                    Ok(opened) => opened,
                    Err(error) => return self.fail(open_error(error)),
                };
                self.confirmed = true;
                self.inner(opened.content_type, opened.content)
            }
            22 => self.fragment(fragment),
            21 => match Alert::parse(fragment) {
                Ok(alert) => Ok(Some(Event::UnprotectedAlert(alert))),
                Err(error) => self.fail(error),
            },
            _ => {
                // change_cipher_spec (the header judged the window and the length; here the byte itself).
                if self.messages.at_boundary() && plaintext::check_change_cipher_spec(fragment).is_ok() {
                    Ok(Some(Event::Ignored))
                } else {
                    self.fail(unexpected("change_cipher_spec inside a handshake message or not the byte 1"))
                }
            }
        }
    }

    fn fragment(&mut self, fragment: &[u8]) -> Result<Option<Event>> {
        match self.messages.feed(fragment) {
            Ok(()) => Ok(None),
            Err(error) => self.fail(error),
        }
    }

    /// The content of an opened record by its inner type.
    fn inner(&mut self, content_type: ContentType, content: Vec<u8>) -> Result<Option<Event>> {
        match content_type {
            ContentType::Handshake => self.fragment(&content),
            _ if !self.messages.at_boundary() => self.fail(unexpected(
                "a record of another type inside a handshake message",
            )),
            ContentType::Alert => match Alert::parse(&content) {
                Ok(alert) => Ok(Some(Event::Alert(alert))),
                Err(error) => self.fail(error),
            },
            _ => Ok(Some(Event::Data(content))),
        }
    }

    /// Sets the keys of the read side. A handshake message must end exactly at the end of its record before a
    /// key change (section 5.1): if any part of one is waiting, the connection fails with `unexpected_message`.
    /// The caller sets the keys as soon as it has taken the message that changes them, before it offers more
    /// bytes, so the record that follows is judged under the new keys.
    /// A record whose header is already in is judged again under the new keys.
    pub fn set_read_keys(&mut self, secret: &TrafficSecret) -> Result<()> {
        if let Some(error) = self.failed {
            return Err(error);
        }
        if !self.messages.at_boundary() {
            return self.fail(unexpected("a handshake message spans a key change"));
        }
        // From plain to the first keys: nothing has opened yet. A later change (keys of the application
        // data, a KeyUpdate) follows a record that opened, so the connection stays confirmed.
        self.confirmed = self.read.is_some();
        self.read = Some(Opener::for_suite(self.suite, secret));
        if self.input.len() >= HEADER_LEN {
            self.judged = false;
            self.judge()?;
        }
        Ok(())
    }

    // ----- writing -----

    /// Sets the keys of the write side: every record after this call is protected.
    pub fn set_write_keys(&mut self, secret: &TrafficSecret) {
        self.write = Some(Sealer::for_suite(self.suite, secret));
    }

    fn put(&mut self, content_type: ContentType, content: &[u8]) -> Result<()> {
        let record = match &mut self.write {
            None => plaintext::write_record(content_type, LEGACY_VERSION, content)?,
            Some(sealer) => sealer.seal(content_type, content, 0).map_err(seal_error)?,
        };
        self.out.extend_from_slice(&record);
        Ok(())
    }

    /// One or more whole handshake messages, cut into records of at most 2^14 bytes. The last record ends at
    /// the end of the last message, so a key change can follow (section 5.1).
    pub fn write_handshake(&mut self, messages: &[u8]) -> Result<()> {
        if messages.is_empty() {
            return Err(Error::internal("an empty handshake write"));
        }
        let before = self.out.len();
        for chunk in messages.chunks(MAX_PLAINTEXT_LEN) {
            if let Err(error) = self.put(ContentType::Handshake, chunk) {
                self.out.truncate(before);
                return Err(error);
            }
        }
        Ok(())
    }

    /// An alert record, plain before the write keys and protected after.
    pub fn write_alert(&mut self, alert: Alert) -> Result<()> {
        self.put(ContentType::Alert, &alert.to_bytes())
    }

    /// Application data in records of at most 2^14 bytes (none for no data). `internal_error` before the write
    /// keys are set.
    pub fn write_data(&mut self, data: &[u8]) -> Result<()> {
        if self.write.is_none() {
            return Err(Error::internal("application data before the write keys are set"));
        }
        let before = self.out.len();
        for chunk in data.chunks(MAX_PLAINTEXT_LEN) {
            if let Err(error) = self.put(ContentType::ApplicationData, chunk) {
                self.out.truncate(before);
                return Err(error);
            }
        }
        Ok(())
    }

    /// The dummy `change_cipher_spec` record of the middlebox compatibility mode (RFC 9846 appendix E.4):
    /// `14 03 03 00 01 01`, in the clear: after the write keys are set it is refused (`internal_error`),
    /// because a `Sealer` does not protect type 20.
    pub fn write_compatibility_ccs(&mut self) -> Result<()> {
        self.put(ContentType::ChangeCipherSpec, &[1])
    }

    /// How many bytes of output wait to be taken.
    pub fn output_len(&self) -> usize {
        self.out.len()
    }

    /// All the output so far. The caller owns the bytes after this call.
    pub fn take_output(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.out)
    }
}

impl std::fmt::Debug for RecordLayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "RecordLayer {{ buffered: {}, output: {}, .. }}", self.input.len(), self.out.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::openssl_sessions::records;
    use crate::plaintext::MAX_PROTECTED_LEN;
    use crate::record::Sealer;
    use crate::AlertDescription as A;

    fn secret(n: u8) -> TrafficSecret {
        TrafficSecret::from_bytes([n; 32])
    }

    fn rec(ty: u8, body: &[u8]) -> Vec<u8> {
        let mut out = vec![ty, 3, 3, (body.len() >> 8) as u8, body.len() as u8];
        out.extend_from_slice(body);
        out
    }

    /// A handshake message with a body of `n` bytes of type `ty`.
    fn message(ty: u8, n: usize) -> Vec<u8> {
        let mut out = vec![ty, (n >> 16) as u8, (n >> 8) as u8, n as u8];
        out.extend((0..n).map(|i| i as u8));
        out
    }

    /// Offers `bytes` in pieces of `chunk` and collects the events until the end or the first failure.
    fn drive(layer: &mut RecordLayer, bytes: &[u8], chunk: usize) -> (Vec<Event>, Option<Error>) {
        let mut events = Vec::new();
        let mut at = 0;
        while at < bytes.len() {
            let n = layer.push(&bytes[at..bytes.len().min(at.saturating_add(chunk))]);
            at += n;
            loop {
                match layer.next() {
                    Ok(Some(event)) => events.push(event),
                    Ok(None) => break,
                    Err(error) => return (events, Some(error)),
                }
            }
            assert!(n > 0 || at == bytes.len(), "the layer takes nothing and has nothing to say");
        }
        (events, None)
    }

    // ----- the decision table -----

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum State {
        Plain,
        Unconfirmed,
        Confirmed,
    }

    /// A layer in a state, with the sealer that makes the records the peer would send under its keys.
    fn layer_in(state: State, window: bool) -> (RecordLayer, Sealer) {
        let mut layer = RecordLayer::new(1 << 16);
        let mut sealer = Sealer::new(&secret(7));
        if state != State::Plain {
            layer.set_read_keys(&secret(7)).unwrap();
        }
        if state == State::Confirmed {
            let first = sealer.seal(ContentType::ApplicationData, b"first", 0).unwrap();
            assert_eq!(drive(&mut layer, &first, 1 << 20).0, [Event::Data(b"first".to_vec())]);
        }
        layer.set_ccs_window(window);
        (layer, sealer)
    }

    #[derive(Debug, PartialEq)]
    enum Want {
        Message,
        Unprotected,
        Ignored,
        Data,
        Alert(A),
    }

    fn got(events: Vec<Event>, error: Option<Error>) -> Want {
        match (events.as_slice(), error) {
            ([Event::Message(_)], None) => Want::Message,
            ([Event::UnprotectedAlert(_)], None) => Want::Unprotected,
            ([Event::Ignored], None) => Want::Ignored,
            ([Event::Data(_)], None) => Want::Data,
            ([], Some(error)) => Want::Alert(error.alert()),
            other => panic!("{other:?}"),
        }
    }

    /// The table of the module doc, written out for one record: `what` is the kind of body the test sent.
    fn expected(state: State, window: bool, ty: u8, what: &str) -> Want {
        use State::*;
        let protected = state != Plain;
        match (ty, what) {
            (23, _) if !protected => Want::Alert(A::UnexpectedMessage),
            (23, "sealed") => Want::Data,
            (23, _) => Want::Alert(A::BadRecordMac),
            (22, _) if protected => Want::Alert(A::UnexpectedMessage),
            (22, "empty") => Want::Alert(A::DecodeError),
            (22, _) => Want::Message,
            (21, _) if state == Confirmed => Want::Alert(A::UnexpectedMessage),
            (21, "two") => Want::Unprotected,
            (21, _) => Want::Alert(A::DecodeError),
            (20, "one") if window => Want::Ignored,
            _ => Want::Alert(A::UnexpectedMessage),
        }
    }

    #[test]
    fn every_outer_type_in_every_state_is_sorted_as_the_table_says_and_only_type_23_is_opened() {
        let mut cases = 0;
        for state in [State::Plain, State::Unconfirmed, State::Confirmed] {
            for window in [false, true] {
                for ty in 0..=255u8 {
                    let bodies: Vec<(&str, Vec<u8>)> = match ty {
                        20 => vec![("one", vec![1]), ("two", vec![2]), ("empty", vec![]), ("more", vec![1, 1])],
                        21 => vec![("two", vec![1, 0]), ("one", vec![1]), ("three", vec![1, 0, 0])],
                        22 => vec![("message", message(20, 0)), ("empty", vec![])],
                        23 => vec![("garbage", vec![9; 40]), ("sealed", vec![])],
                        _ => vec![("one", vec![1])],
                    };
                    for (what, mut body) in bodies {
                        let (mut layer, mut sealer) = layer_in(state, window);
                        let opens_before = layer.opens;
                        // Nothing is sealed in `Plain`: there the record is as good as garbage.
                        let sealed = what == "sealed" && state != State::Plain;
                        let what = if what == "sealed" && !sealed { "garbage" } else { what };
                        if sealed {
                            body = sealer.seal(ContentType::ApplicationData, b"x", 0).unwrap();
                            body.drain(..HEADER_LEN);
                        }
                        let record = rec(ty, &body);
                        let (events, error) = drive(&mut layer, &record, 1 << 20);
                        let want = expected(state, window, ty, what);
                        assert_eq!(got(events, error), want, "{state:?} window {window} type {ty} body {what}");
                        let opened = layer.opens - opens_before;
                        assert_eq!(opened, usize::from(ty == 23 && state != State::Plain), "{state:?} type {ty}");
                        cases += 1;
                    }
                }
            }
        }
        // Per state and window: 4 + 3 + 2 + 2 bodies for the types 20 to 23 and one for each of the other 252.
        assert_eq!(cases, 6 * (4 + 3 + 2 + 2 + 252));
    }

    // ----- sizes and the header -----

    #[test]
    fn a_header_is_judged_before_its_body_and_the_input_never_holds_more_than_one_record() {
        // A plain record that claims 65,535 bytes is refused after its header: 5 bytes are taken.
        let mut layer = RecordLayer::new(1 << 16);
        assert_eq!(layer.push(&[22, 3, 3, 0xff, 0xff, 1, 2, 3]), 5);
        assert_eq!(layer.next().unwrap_err().alert(), A::RecordOverflow);
        assert_eq!(layer.input.len(), 5);
        assert_eq!(layer.push(&[1; 100]), 0, "nothing is taken after a failure");
        assert_eq!(layer.next().unwrap_err().alert(), A::RecordOverflow, "and the failure stays");
        // A protected record may be 2^14 + 256 bytes, one more is refused after the header.
        let (mut layer, _) = layer_in(State::Unconfirmed, true);
        let mut big = rec(23, &vec![0; MAX_PROTECTED_LEN + 1]);
        big.extend_from_slice(&[0; 100]);
        assert_eq!(layer.push(&big), 5);
        assert_eq!(layer.next().unwrap_err().alert(), A::RecordOverflow);
        // The largest record that is allowed is held whole, and what follows it is not taken.
        let (mut layer, _) = layer_in(State::Unconfirmed, true);
        let mut full = rec(23, &vec![0; MAX_PROTECTED_LEN]);
        let whole = full.len();
        assert_eq!(whole, 16_645);
        full.extend_from_slice(&[0; 1000]);
        assert_eq!(layer.push(&full), whole);
        assert_eq!(layer.input.len(), whole);
        assert_eq!(layer.next().unwrap_err().alert(), A::BadRecordMac);
        // Over 2^14 bytes of a plain type is refused in every state, before the body.
        for state in [State::Plain, State::Unconfirmed, State::Confirmed] {
            for ty in [20u8, 21, 22] {
                let (mut layer, _) = layer_in(state, true);
                assert_eq!(layer.push(&rec(ty, &vec![0; MAX_PLAINTEXT_LEN + 1])), 5, "{state:?} {ty}");
                assert_eq!(layer.next().unwrap_err().alert(), A::RecordOverflow, "{state:?} {ty}");
            }
        }
        // A header that no record can have is refused with its 5 bytes: a change_cipher_spec that is not one
        // byte, an alert that is not two, application data before there are keys.
        for record in [rec(20, &[1, 1]), rec(20, &[]), rec(21, &[1]), rec(21, &[1, 0, 0])] {
            let (mut layer, _) = layer_in(State::Unconfirmed, true);
            assert_eq!(layer.push(&record), 5, "{record:?}");
            assert!(layer.next().is_err());
        }
        let mut layer = RecordLayer::new(1 << 16);
        assert_eq!(layer.push(&rec(22, &[])), 5, "an empty handshake record");
        assert!(layer.next().is_err());
        let mut layer = RecordLayer::new(1 << 16);
        assert_eq!(layer.push(&rec(23, &[0; 40])), 5);
        assert_eq!(layer.next().unwrap_err().alert(), A::UnexpectedMessage);
        // 2^14 bytes of a plain handshake record is the largest that is allowed.
        let mut layer = RecordLayer::new(1 << 16);
        let fragment = message(11, MAX_PLAINTEXT_LEN - 4);
        assert_eq!(drive(&mut layer, &rec(22, &fragment), 1 << 20), (vec![Event::Message(msg(&fragment))], None));
    }

    fn msg(bytes: &[u8]) -> Message {
        let mut reader = MessageReader::new(1 << 24);
        for part in bytes.chunks(MAX_PLAINTEXT_LEN) {
            reader.feed(part).unwrap();
        }
        reader.next_message().unwrap().unwrap()
    }

    #[test]
    fn a_message_over_the_limit_is_refused_when_its_header_is_in() {
        let mut layer = RecordLayer::new(100);
        let big = message(11, 101);
        let (events, error) = drive(&mut layer, &rec(22, &big[..HEADER_LEN]), 1);
        assert!(events.is_empty());
        assert_eq!(error.unwrap().alert(), A::DecodeError);
        let mut layer = RecordLayer::new(100);
        let (events, error) = drive(&mut layer, &rec(22, &message(11, 100)), 1 << 20);
        assert_eq!((events.len(), error), (1, None));
    }

    // ----- joining messages -----

    #[test]
    fn a_certificate_over_three_records_is_one_message_and_a_record_can_hold_several() {
        let certificate = message(11, 2 * MAX_PLAINTEXT_LEN + 100);
        let mut bytes = Vec::new();
        assert_eq!(certificate.chunks(MAX_PLAINTEXT_LEN).count(), 3);
        for part in certificate.chunks(MAX_PLAINTEXT_LEN) {
            bytes.extend(rec(22, part));
        }
        for chunk in [1, 7, 1000, 1 << 20] {
            let mut layer = RecordLayer::new(1 << 17);
            let (events, error) = drive(&mut layer, &bytes, chunk);
            assert!(error.is_none() && events == [Event::Message(msg(&certificate))], "chunk {chunk}: {error:?}");
        }
        // Three messages in one record come out one at a time, in order.
        let three = [message(1, 3), message(2, 0), message(20, 32)].concat();
        let mut layer = RecordLayer::new(1 << 16);
        let (events, error) = drive(&mut layer, &rec(22, &three), 1 << 20);
        let types: Vec<u8> = events
            .iter()
            .map(|e| match e {
                Event::Message(m) => m.msg_type(),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!((types, error), (vec![1, 2, 20], None));
    }

    #[test]
    fn a_record_of_another_type_cannot_come_between_the_parts_of_a_message() {
        // Protected: a message cut in two with data in between.
        let mut sealer = Sealer::new(&secret(7));
        let whole = message(11, 50);
        let first = sealer.seal(ContentType::Handshake, &whole[..20], 0).unwrap();
        let data = sealer.seal(ContentType::ApplicationData, b"x", 0).unwrap();
        let (mut layer, _) = layer_in(State::Unconfirmed, true);
        let (events, error) = drive(&mut layer, &[first.clone(), data].concat(), 1 << 20);
        assert!(events.is_empty());
        assert_eq!(error.unwrap().alert(), A::UnexpectedMessage);
        // The same with an alert in between.
        let mut sealer = Sealer::new(&secret(7));
        let first = sealer.seal(ContentType::Handshake, &whole[..20], 0).unwrap();
        let alert = sealer.seal(ContentType::Alert, &[1, 0], 0).unwrap();
        let (mut layer, _) = layer_in(State::Unconfirmed, true);
        let (_, error) = drive(&mut layer, &[first, alert].concat(), 1 << 20);
        assert_eq!(error.unwrap().alert(), A::UnexpectedMessage);
        // A change_cipher_spec in the middle of a message is no exception.
        let mut layer = RecordLayer::new(1 << 16);
        layer.set_ccs_window(true);
        let (_, error) = drive(&mut layer, &[rec(22, &whole[..20]), rec(20, &[1])].concat(), 1 << 20);
        assert_eq!(error.unwrap().alert(), A::UnexpectedMessage);
        // A plain alert is the exception: it ends the connection either way, and it is the peer's alert, so the
        // caller is told what it was (also in the middle of a message).
        let mut layer = RecordLayer::new(1 << 16);
        let alert = Alert::fatal(A::HandshakeFailure);
        let wire = [rec(22, &whole[..20]), rec(21, &alert.to_bytes())].concat();
        // (that it is the unauthenticated kind of event is the business of the table test)
        let (events, error) = drive(&mut layer, &wire, 1 << 20);
        assert!(error.is_none() && matches!(events.as_slice(), [Event::UnprotectedAlert(_) | Event::Alert(_)]));
    }

    // ----- changing the read keys -----

    #[test]
    fn keys_may_change_only_where_a_message_ends_with_its_record() {
        let take_first = |layer: &mut RecordLayer, bytes: &[u8]| {
            assert_eq!(layer.push(bytes), bytes.len());
            match layer.next() {
                Ok(Some(Event::Message(_))) => {}
                other => panic!("{other:?}"),
            }
        };
        let m = message(1, 30);
        // The message alone: the keys change, and the next record is judged as protected.
        let mut layer = RecordLayer::new(1 << 16);
        take_first(&mut layer, &rec(22, &m));
        assert!(layer.set_read_keys(&secret(7)).is_ok());
        let sealed = Sealer::new(&secret(7)).seal(ContentType::ApplicationData, b"hi", 0).unwrap();
        assert_eq!(drive(&mut layer, &sealed, 1 << 20).0, [Event::Data(b"hi".to_vec())]);
        // One byte of a next message after it: refused.
        let mut layer = RecordLayer::new(1 << 16);
        take_first(&mut layer, &rec(22, &[m.clone(), vec![8]].concat()));
        assert_eq!(layer.set_read_keys(&secret(7)).unwrap_err().alert(), A::UnexpectedMessage);
        assert_eq!(layer.failure().unwrap().alert(), A::UnexpectedMessage);
        // A whole second message that has not been taken yet: refused as well.
        let mut layer = RecordLayer::new(1 << 16);
        take_first(&mut layer, &rec(22, &[m.clone(), message(2, 4)].concat()));
        assert_eq!(layer.set_read_keys(&secret(7)).unwrap_err().alert(), A::UnexpectedMessage);
        // Once both have been taken, it is fine.
        let mut layer = RecordLayer::new(1 << 16);
        take_first(&mut layer, &rec(22, &[m.clone(), message(2, 4)].concat()));
        assert!(matches!(layer.next(), Ok(Some(Event::Message(_)))));
        assert!(layer.set_read_keys(&secret(7)).is_ok());
        // A message that is one byte short.
        let mut layer = RecordLayer::new(1 << 16);
        assert_eq!(drive(&mut layer, &rec(22, &m[..m.len() - 1]), 1 << 20), (vec![], None));
        assert_eq!(layer.set_read_keys(&secret(7)).unwrap_err().alert(), A::UnexpectedMessage);
        // After a failure nothing is taken, the keys do not change, and the failure stays.
        assert_eq!(layer.push(&[22, 3, 3, 0, 4]), 0);
        assert_eq!(layer.set_read_keys(&secret(7)).unwrap_err().alert(), A::UnexpectedMessage);
    }

    // ----- the plain alert -----

    #[test]
    fn a_protected_alert_is_an_alert_and_a_key_change_keeps_the_connection_confirmed() {
        // (what a plain alert is in each state is in the table test above: the peer's alert in `Plain` and
        // `Unconfirmed`, and as a different event than the authenticated one, never a closure; and
        // `unexpected_message` once a record has opened)
        // A protected close_notify is an `Alert`, and a closure.
        let (mut layer, mut sealer) = layer_in(State::Unconfirmed, true);
        let sealed = sealer.seal(ContentType::Alert, &Alert::close_notify().to_bytes(), 0).unwrap();
        let (events, error) = drive(&mut layer, &sealed, 1 << 20);
        assert_eq!((events.clone(), error), (vec![Event::Alert(Alert::close_notify())], None));
        assert!(matches!(&events[0], Event::Alert(a) if a.is_closure()));
        // The events of a plain and a protected close_notify are not equal.
        assert_ne!(Event::UnprotectedAlert(Alert::close_notify()), Event::Alert(Alert::close_notify()));
        // A key change after a record has opened (the keys of the application data, a KeyUpdate) does not make
        // a plain alert the peer's again: the connection stays `confirmed`.
        let mut layer = RecordLayer::new(1 << 16);
        layer.read = Some(Opener::new(&secret(7)));
        layer.confirmed = true;
        layer.set_read_keys(&secret(8)).unwrap();
        assert!(layer.confirmed);
    }

    #[test]
    fn a_protected_alert_of_the_wrong_size_and_an_opened_record_of_the_wrong_kind_are_refused() {
        let (mut layer, mut sealer) = layer_in(State::Unconfirmed, true);
        let sealed = sealer.seal(ContentType::Alert, &[1, 0, 0], 0).unwrap();
        assert_eq!(drive(&mut layer, &sealed, 1 << 20).1.unwrap().alert(), A::DecodeError);
        // An inner type of 20 is refused by the opener, with unexpected_message.
        let (mut layer, mut sealer) = layer_in(State::Unconfirmed, true);
        let inner = sealer.seal(ContentType::ChangeCipherSpec, &[1], 0);
        assert!(inner.is_err(), "a Sealer does not seal type 20");
        let (mut layer2, _) = layer_in(State::Unconfirmed, true);
        let mut bad = Sealer::new(&secret(7)).seal(ContentType::ApplicationData, b"ab", 0).unwrap();
        bad[7] ^= 1;
        assert_eq!(drive(&mut layer2, &bad, 1 << 20).1.unwrap().alert(), A::BadRecordMac);
        // Empty application data is data.
        let sealed = sealer.seal(ContentType::ApplicationData, b"", 0).unwrap();
        assert_eq!(drive(&mut layer, &sealed, 1 << 20), (vec![Event::Data(vec![])], None));
    }

    // ----- writing -----

    /// The records of a byte string: type, and the content of each (after opening, if keys are given).
    fn written(bytes: &[u8], key: Option<u8>) -> Vec<(u8, Vec<u8>)> {
        let mut opener = key.map(|k| Opener::new(&secret(k)));
        records(bytes)
            .iter()
            .map(|r| match &mut opener {
                None => (r[0], r[HEADER_LEN..].to_vec()),
                Some(opener) => {
                    assert_eq!(r[0], 23, "the outer type of a protected record");
                    let opened = opener.open(r).unwrap();
                    (opened.content_type.to_u8(), opened.content)
                }
            })
            .collect()
    }

    #[test]
    fn messages_and_data_are_cut_into_records_of_at_most_2_to_the_14_bytes() {
        let mut layer = RecordLayer::new(1 << 16);
        let flight = [message(2, 90), message(8, 5000), message(11, 40_000)].concat();
        layer.write_handshake(&flight).unwrap();
        let plain = written(&layer.take_output(), None);
        assert_eq!(plain.iter().map(|(_, c)| c.len()).collect::<Vec<_>>(), [16384, 16384, flight.len() - 2 * 16384]);
        assert!(plain.iter().all(|(t, _)| *t == 22));
        assert_eq!(plain.into_iter().flat_map(|(_, c)| c).collect::<Vec<u8>>(), flight);
        assert_eq!(layer.output_len(), 0);
        // Exactly 2^14 is one record, one more is two.
        let sizes = [(1, 1), (MAX_PLAINTEXT_LEN, 1), (MAX_PLAINTEXT_LEN + 1, 2), (2 * MAX_PLAINTEXT_LEN, 2)];
        for (n, records_made) in sizes {
            layer.write_handshake(&vec![7; n]).unwrap();
            assert_eq!(written(&layer.take_output(), None).len(), records_made, "{n}");
        }
        // Under keys: opened by the peer's opener, the same content, in order, with one sequence.
        layer.set_write_keys(&secret(3));
        let data: Vec<u8> = (0..40_000u32).map(|i| (i % 251) as u8).collect();
        layer.write_data(&data).unwrap();
        layer.write_handshake(&message(24, 1)).unwrap();
        layer.write_alert(Alert::close_notify()).unwrap();
        let sent = written(&layer.take_output(), Some(3));
        let types: Vec<u8> = sent.iter().map(|(t, _)| *t).collect();
        assert_eq!(types, [23, 23, 23, 22, 21]);
        let joined: Vec<u8> = sent[..3].iter().flat_map(|(_, c)| c.clone()).collect();
        assert_eq!(joined, data);
        assert_eq!(sent[3].1, message(24, 1));
        assert_eq!(sent[4].1, [1, 0]);
        // No data is no record.
        layer.write_data(&[]).unwrap();
        assert_eq!(layer.output_len(), 0);
    }

    #[test]
    fn writing_has_its_own_rules() {
        let mut layer = RecordLayer::new(1 << 16);
        // Data before keys, and an empty handshake write, are the caller's fault.
        assert_eq!(layer.write_data(b"x").unwrap_err().alert(), A::InternalError);
        assert_eq!(layer.write_handshake(&[]).unwrap_err().alert(), A::InternalError);
        // The compatibility record is the six bytes of Appendix E.4, and only in the clear.
        layer.write_compatibility_ccs().unwrap();
        assert_eq!(layer.take_output(), [20, 3, 3, 0, 1, 1]);
        // A plain alert before the keys.
        layer.write_alert(Alert::fatal(A::HandshakeFailure)).unwrap();
        assert_eq!(layer.take_output(), [21, 3, 3, 0, 2, 2, 40]);
        layer.set_write_keys(&secret(3));
        assert_eq!(layer.write_compatibility_ccs().unwrap_err().alert(), A::InternalError);
        // A sequence number that runs out in the middle of a write leaves no part of it in the output.
        layer.write = Some(Sealer::starting_at(&secret(3), u64::MAX));
        let before = layer.output_len();
        assert_eq!(layer.write_data(&vec![0; MAX_PLAINTEXT_LEN + 1]).unwrap_err().alert(), A::InternalError);
        assert_eq!(layer.output_len(), before);
        layer.write = Some(Sealer::starting_at(&secret(3), u64::MAX));
        assert_eq!(layer.write_handshake(&vec![0; MAX_PLAINTEXT_LEN + 1]).unwrap_err().alert(), A::InternalError);
        assert_eq!(layer.output_len(), before);
        // After a failure of the read side, the alert can still be written.
        let mut layer = RecordLayer::new(1 << 16);
        assert_eq!(drive(&mut layer, &rec(23, &[0; 5]), 1 << 20).1.unwrap().alert(), A::UnexpectedMessage);
        layer.write_alert(Alert::fatal(A::UnexpectedMessage)).unwrap();
        assert_eq!(layer.take_output(), [21, 3, 3, 0, 2, 2, 10]);
        // The keys of the two directions are separate.
        let (mut layer, mut sealer) = layer_in(State::Unconfirmed, true);
        layer.set_write_keys(&secret(9));
        let sealed = sealer.seal(ContentType::ApplicationData, b"in", 0).unwrap();
        assert_eq!(drive(&mut layer, &sealed, 1 << 20).0, [Event::Data(b"in".to_vec())]);
        layer.write_data(b"out").unwrap();
        assert_eq!(written(&layer.take_output(), Some(9)), [(23, b"out".to_vec())]);
    }

    #[test]
    fn nothing_secret_is_printed() {
        let mut layer = RecordLayer::new(1 << 16);
        layer.set_read_keys(&secret(7)).unwrap();
        layer.set_write_keys(&secret(7));
        let text = format!("{layer:?}");
        assert_eq!(text, "RecordLayer { buffered: 0, output: 0, .. }");
    }
}
