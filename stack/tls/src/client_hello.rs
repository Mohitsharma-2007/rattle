//! Reading a `ClientHello` (RFC 9846 section 4.2.2) from a stranger.
//!
//! ```text
//! struct {
//!     ProtocolVersion legacy_version = 0x0303;
//!     Random random;                            // 32 bytes
//!     opaque legacy_session_id<0..32>;
//!     CipherSuite cipher_suites<2..2^16-2>;
//!     opaque legacy_compression_methods<1..2^8-1>;   // exactly one byte, 0
//!     Extension extensions<7..2^16-1>;          // may be missing in TLS 1.2 and before
//! } ClientHello;
//! ```
//!
//! [`ClientHello::parse`] takes the body of the handshake message (the bytes
//! after the four-byte header) and returns a view that borrows from it. It
//! allocates nothing and its work is linear in the length of the input
//! (the duplicate checks use a bit set of fixed size, see `extension`). Every
//! length is checked against what is there, and bytes after the structure
//! are refused.
//!
//! # What is refused, and with which alert
//!
//! | Input | Alert |
//! |---|---|
//! | `legacy_version` other than 0x0303 | `protocol_version` (4.2.2) |
//! | a length that runs past the end, an odd or too short `cipher_suites`, a session id over 32 bytes, an empty compression list, trailing bytes | `decode_error` (6) |
//! | compression methods other than the single byte 0 | `illegal_parameter` (4.2.2) |
//! | an extension twice, a `pre_shared_key` that is not the last extension | `illegal_parameter` (4.3) |
//! | a malformed extension body | `decode_error` (4.3); see `extension` |
//! | a key share for a group that is not in `supported_groups`, for a group twice, or out of the order of `supported_groups` | `illegal_parameter` (4.3.8) |
//! | a hello that offers TLS 1.3 and has no `signature_algorithms` or no `supported_groups` without a `pre_shared_key`, or has only one of `supported_groups` and `key_share` | `missing_extension` (9.2) |
//! | a hello that offers TLS 1.3 and has a `pre_shared_key` and no `psk_key_exchange_modes` | `missing_extension` (4.3.9 says to abort and names no alert) |
//!
//! A hello with no `supported_versions` extension, or without 0x0304 in it,
//! is read and returned: it is not a TLS 1.3 hello, and what to answer
//! (`protocol_version`) is the caller's decision. [`ClientHello::offers_tls13`]
//! says which it is. The rules of section 9.2 apply only to a hello that
//! offers TLS 1.3, since a TLS 1.2 client need not send these extensions.
//!
//! Extensions of types that this crate does not read are skipped but are
//! counted in the list: they appear in `extensions`, and a doubled one is
//! refused like any other. The extensions that are read into fields are
//! `supported_versions`, `supported_groups`, `key_share`,
//! `signature_algorithms`, `server_name`, `application_layer_protocol_negotiation`,
//! `cookie`, `psk_key_exchange_modes` and `pre_shared_key`. What the PSKs are
//! worth is not judged here: [`ClientHello::before_binders`] gives the bytes
//! that a binder covers, and `ticket` and `connection` do the rest.
//! `early_data` is not read: this stack has no 0-RTT and ignores it.
//!
//! # Writing it back
//!
//! [`ClientHello::to_body`] writes the hello again from the values that were
//! read, each known extension through the writer of the `extension` module and
//! the others as they were. The test of this crate checks, for a few million
//! mutated hellos, that a hello that is accepted writes back to the very same
//! bytes. That is the property that a grammar and the theorem "what it reads is
//! the one reading" would state; it is not proved.

use crate::error::{AlertDescription, Error, Result};
use crate::extension::{self, types, Extensions, KeyShares, OfferedPsks, Protocols};
use crate::handshake::{self, types as handshake_types};
use crate::reader::{Reader, U16s, Writer};

/// The only value that `legacy_version` and a TLS 1.3 `ProtocolVersion` in
/// `supported_versions` can have for TLS 1.2 and TLS 1.3.
pub const TLS_1_2: u16 = 0x0303;
pub const TLS_1_3: u16 = 0x0304;

/// A `ClientHello` that has been read. The fields borrow from the input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientHello<'a> {
    /// 32 bytes.
    pub random: &'a [u8],
    /// 0 to 32 bytes.
    pub legacy_session_id: &'a [u8],
    /// At least one suite.
    pub cipher_suites: U16s<'a>,
    /// All extensions in the order sent; `None` if the hello has no extension
    /// block at all (only a hello of TLS 1.2 or before has none).
    pub extensions: Option<Extensions<'a>>,
    pub supported_versions: Option<U16s<'a>>,
    pub supported_groups: Option<U16s<'a>>,
    pub key_shares: Option<KeyShares<'a>>,
    pub signature_algorithms: Option<U16s<'a>>,
    pub server_name: Option<&'a str>,
    pub alpn: Option<Protocols<'a>>,
    pub cookie: Option<&'a [u8]>,
    /// The bytes of `psk_key_exchange_modes`: one mode each.
    pub psk_modes: Option<&'a [u8]>,
    /// The PSKs on offer (the extension is the last one).
    pub pre_shared_key: Option<OfferedPsks<'a>>,
}

impl<'a> ClientHello<'a> {
    /// Reads a whole handshake message: the header must say `client_hello` and
    /// the length that is there. `unexpected_message` for another type.
    pub fn parse_message(message: &'a [u8]) -> Result<ClientHello<'a>> {
        let (msg_type, body) = handshake::parse_header(message)?;
        if msg_type != handshake_types::CLIENT_HELLO {
            return Err(Error::new(AlertDescription::UnexpectedMessage, "not a ClientHello"));
        }
        ClientHello::parse(body)
    }

    /// Reads the body of a `ClientHello`.
    pub fn parse(body: &'a [u8]) -> Result<ClientHello<'a>> {
        let mut r = Reader::new(body);
        if r.u16()? != TLS_1_2 {
            return Err(Error::new(AlertDescription::ProtocolVersion, "legacy_version is not 0x0303"));
        }
        let random = r.take(32)?;
        let legacy_session_id = r.vec8()?;
        if legacy_session_id.len() > 32 {
            return Err(Error::decode("a legacy_session_id over 32 bytes"));
        }
        let suites = r.vec16()?;
        if suites.len() < 2 {
            return Err(Error::decode("no cipher suites"));
        }
        let cipher_suites = U16s::new(suites)?;
        let compression = r.vec8()?;
        if compression.is_empty() {
            return Err(Error::decode("no compression methods"));
        }
        if compression != [0] {
            return Err(Error::illegal("compression methods other than the single null method"));
        }
        let extensions = if r.is_empty() { None } else { Some(Extensions::read(&mut r)?) };
        r.finish()?;

        let mut hello = ClientHello {
            random,
            legacy_session_id,
            cipher_suites,
            extensions,
            supported_versions: None,
            supported_groups: None,
            key_shares: None,
            signature_algorithms: None,
            server_name: None,
            alpn: None,
            cookie: None,
            psk_modes: None,
            pre_shared_key: None,
        };
        if let Some(list) = extensions {
            hello.read_extensions(list)?;
        }
        if hello.offers_tls13() {
            hello.check_required_extensions()?;
        }
        hello.check_key_shares()?;
        Ok(hello)
    }

    /// Reads the extensions that this crate knows into their fields. The list
    /// has been checked, so a type is here at most once.
    fn read_extensions(&mut self, list: Extensions<'a>) -> Result<()> {
        let mut entries = list.iter().peekable();
        while let Some(e) = entries.next() {
            match e.kind {
                types::SUPPORTED_VERSIONS => {
                    self.supported_versions = Some(extension::parse_supported_versions(e.data)?)
                }
                types::SUPPORTED_GROUPS => self.supported_groups = Some(extension::parse_supported_groups(e.data)?),
                types::KEY_SHARE => self.key_shares = Some(KeyShares::parse(e.data)?),
                types::SIGNATURE_ALGORITHMS => {
                    self.signature_algorithms = Some(extension::parse_signature_algorithms(e.data)?)
                }
                types::SERVER_NAME => self.server_name = Some(extension::parse_server_name(e.data)?),
                types::ALPN => self.alpn = Some(Protocols::parse(e.data)?),
                types::COOKIE => self.cookie = Some(extension::parse_cookie(e.data)?),
                types::PSK_KEY_EXCHANGE_MODES => self.psk_modes = Some(extension::parse_psk_modes(e.data)?),
                types::PRE_SHARED_KEY => {
                    if entries.peek().is_some() {
                        return Err(Error::illegal("pre_shared_key is not the last extension"));
                    }
                    self.pre_shared_key = Some(OfferedPsks::parse(e.data)?);
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Section 4.3.8: each share is for a group of `supported_groups`, there
    /// is at most one for a group, and they come in the order of the groups.
    /// As `supported_groups` has no group twice, one pass over it, never
    /// looking back, checks all three at once.
    fn check_key_shares(&self) -> Result<()> {
        let shares = match self.key_shares {
            Some(shares) => shares,
            None => return Ok(()),
        };
        let mut groups = match self.supported_groups {
            Some(groups) => groups.iter(),
            None => U16s::new(&[])?.iter(),
        };
        for share in shares.iter() {
            if !groups.any(|g| g == share.group) {
                return Err(Error::illegal(
                    "a key share is for a group that is not offered, is doubled or is out of order",
                ));
            }
        }
        Ok(())
    }

    /// Section 9.2, for a hello that offers TLS 1.3.
    fn check_required_extensions(&self) -> Result<()> {
        let missing = |reason| Error::new(AlertDescription::MissingExtension, reason);
        if self.pre_shared_key.is_some() {
            if self.psk_modes.is_none() {
                return Err(missing("a pre_shared_key without psk_key_exchange_modes"));
            }
        } else {
            if self.signature_algorithms.is_none() {
                return Err(missing("no signature_algorithms"));
            }
            if self.supported_groups.is_none() {
                return Err(missing("no supported_groups"));
            }
        }
        if self.supported_groups.is_some() != self.key_shares.is_some() {
            return Err(missing("supported_groups and key_share come together"));
        }
        Ok(())
    }

    /// True if 0x0304 is in `supported_versions` (section 9.2: this is what
    /// makes a hello a TLS 1.3 hello; unknown versions in the list are ignored).
    pub fn offers_tls13(&self) -> bool {
        match self.supported_versions {
            Some(versions) => versions.contains(TLS_1_3),
            None => false,
        }
    }

    /// The part of `message` that the binders of its PSKs cover: all but the list of binders and its length field (RFC 9846
    /// section 4.3.11.2). `message` is the whole message that this hello was read from. `None` if it has no PSK.
    pub fn before_binders<'m>(&self, message: &'m [u8]) -> Option<&'m [u8]> {
        // (pre_shared_key is the last extension and nothing follows the extensions, so the binders are the last bytes)
        message.get(..message.len().checked_sub(self.pre_shared_key?.binders_len())?)
    }

    /// Writes the body again from what was read.
    pub fn to_body(&self) -> Result<Vec<u8>> {
        let mut w = Writer::new();
        w.u16(TLS_1_2);
        w.bytes(self.random);
        w.vec(1, 0, |w| {
            w.bytes(self.legacy_session_id);
            Ok(())
        })?;
        w.vec(2, 2, |w| {
            w.bytes(self.cipher_suites.as_bytes());
            Ok(())
        })?;
        w.vec(1, 1, |w| {
            w.u8(0);
            Ok(())
        })?;
        if let Some(list) = self.extensions {
            let mut owned = Vec::new();
            for e in list.iter() {
                owned.push((e.kind, self.encode_extension(e.kind, e.data)?));
            }
            let entries: Vec<extension::Extension<'_>> =
                owned.iter().map(|(kind, data)| extension::Extension { kind: *kind, data }).collect();
            extension::write_extensions(&mut w, &entries)?;
        }
        Ok(w.finish())
    }

    /// The bytes of one extension: written again from the value for the types
    /// that were read, and as they were for the others.
    fn encode_extension(&self, kind: u16, raw: &[u8]) -> Result<Vec<u8>> {
        let mismatch = || Error::internal("an extension was not read into its field");
        match kind {
            types::SUPPORTED_VERSIONS => {
                let v: Vec<u16> = self.supported_versions.ok_or_else(mismatch)?.iter().collect();
                extension::write_supported_versions(&v)
            }
            types::SUPPORTED_GROUPS => {
                let v: Vec<u16> = self.supported_groups.ok_or_else(mismatch)?.iter().collect();
                extension::write_u16_list(&v)
            }
            types::SIGNATURE_ALGORITHMS => {
                let v: Vec<u16> = self.signature_algorithms.ok_or_else(mismatch)?.iter().collect();
                extension::write_u16_list(&v)
            }
            types::KEY_SHARE => {
                let v: Vec<extension::KeyShareEntry<'_>> = self.key_shares.ok_or_else(mismatch)?.iter().collect();
                extension::write_key_share_client(&v)
            }
            types::SERVER_NAME => extension::write_server_name(self.server_name.ok_or_else(mismatch)?),
            types::ALPN => {
                let v: Vec<&[u8]> = self.alpn.ok_or_else(mismatch)?.iter().collect();
                extension::write_alpn(&v)
            }
            types::COOKIE => extension::write_cookie(self.cookie.ok_or_else(mismatch)?),
            types::PSK_KEY_EXCHANGE_MODES => extension::write_psk_modes(self.psk_modes.ok_or_else(mismatch)?),
            types::PRE_SHARED_KEY => {
                let v: Vec<extension::PskOffer<'_>> = self.pre_shared_key.ok_or_else(mismatch)?.iter().collect();
                extension::write_offered_psks(&v)
            }
            _ => Ok(raw.to_vec()),
        }
    }

    /// The whole handshake message, header included.
    pub fn to_message(&self) -> Result<Vec<u8>> {
        handshake::write_message(handshake_types::CLIENT_HELLO, &self.to_body()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builder::{Hello, SECP256R1, X25519};
    use crate::extension::KeyShareEntry;
    use crate::AlertDescription as A;

    fn alert_of(hello: &Hello) -> A {
        ClientHello::parse(&hello.body()).unwrap_err().alert()
    }

    fn shares(entries: &[(u16, usize)]) -> Vec<u8> {
        let keys: Vec<Vec<u8>> = entries.iter().map(|(_, n)| vec![9; *n]).collect();
        let list: Vec<KeyShareEntry<'_>> =
            entries.iter().zip(&keys).map(|((g, _), k)| KeyShareEntry { group: *g, key_exchange: k }).collect();
        extension::write_key_share_client(&list).unwrap()
    }

    #[test]
    fn a_tls13_hello_is_read_into_its_fields() {
        let h = Hello::tls13();
        let body = h.body();
        let c = ClientHello::parse(&body).unwrap();
        assert_eq!(c.random, &(0..32).collect::<Vec<u8>>()[..]);
        assert_eq!(c.legacy_session_id, [0xaa; 32]);
        assert_eq!(c.cipher_suites.iter().collect::<Vec<_>>(), [0x1303, 0x1301]);
        assert_eq!(c.supported_versions.unwrap().iter().collect::<Vec<_>>(), [0x0304, 0x0303]);
        assert_eq!(c.supported_groups.unwrap().iter().collect::<Vec<_>>(), [X25519, SECP256R1]);
        assert_eq!(c.signature_algorithms.unwrap().iter().collect::<Vec<_>>(), [0x0403, 0x0804]);
        assert_eq!(c.server_name, Some("example.com"));
        assert!(c.alpn.unwrap().contains(b"h2"));
        let key_shares = c.key_shares.unwrap();
        let shapes: Vec<(u16, usize)> = key_shares.iter().map(|e| (e.group, e.key_exchange.len())).collect();
        assert_eq!(shapes, [(X25519, 32), (SECP256R1, 65)]);
        assert_eq!(c.cookie, None);
        assert!(c.pre_shared_key.is_none() && c.psk_modes.is_none());
        assert!(c.offers_tls13());
        assert_eq!(c.to_body().unwrap(), body);
        assert_eq!(c.to_message().unwrap(), h.message());
        assert_eq!(ClientHello::parse_message(&h.message()).unwrap(), c);
    }

    #[test]
    fn the_message_header_must_say_client_hello_and_the_true_length() {
        let m = Hello::tls13().message();
        let mut wrong_type = m.clone();
        wrong_type[0] = 2;
        assert_eq!(ClientHello::parse_message(&wrong_type).unwrap_err().alert(), A::UnexpectedMessage);
        let mut longer = m.clone();
        longer.push(0);
        assert_eq!(ClientHello::parse_message(&longer).unwrap_err().alert(), A::DecodeError);
        assert!(ClientHello::parse_message(&m[..m.len() - 1]).is_err());
    }

    #[test]
    fn legacy_version_must_be_0x0303() {
        for v in [0x0300u16, 0x0301, 0x0302, 0x0304, 0x0000, 0xffff, 0x0203] {
            let mut h = Hello::tls13();
            h.legacy_version = v;
            assert_eq!(alert_of(&h), A::ProtocolVersion, "{v:#06x}");
        }
    }

    #[test]
    fn the_session_id_is_at_most_32_bytes() {
        for n in [0usize, 1, 31, 32] {
            let mut h = Hello::tls13();
            h.session_id = vec![7; n];
            let body = h.body();
            assert_eq!(ClientHello::parse(&body).unwrap().legacy_session_id.len(), n);
        }
        for n in [33usize, 64, 255] {
            let mut h = Hello::tls13();
            h.session_id = vec![7; n];
            assert_eq!(alert_of(&h), A::DecodeError, "{n}");
        }
    }

    #[test]
    fn cipher_suites_are_a_nonempty_even_list() {
        for n in [2usize, 4, 100] {
            let mut h = Hello::tls13();
            h.suites = vec![0x13; n];
            assert_eq!(ClientHello::parse(&h.body()).unwrap().cipher_suites.len(), n / 2);
        }
        for n in [0usize, 1, 3, 5] {
            let mut h = Hello::tls13();
            h.suites = vec![0x13; n];
            assert_eq!(alert_of(&h), A::DecodeError, "{n}");
        }
        // the largest list a two-byte length can hold: 65,534 bytes, 32,767 suites
        let mut h = Hello::tls13();
        h.suites = vec![0; 65534];
        assert_eq!(ClientHello::parse(&h.body()).unwrap().cipher_suites.len(), 32767);
    }

    #[test]
    fn compression_is_exactly_the_one_null_method() {
        let mut h = Hello::tls13();
        for bad in [vec![1u8], vec![0, 0], vec![0, 1], vec![1, 0], vec![255]] {
            h.compression = bad.clone();
            assert_eq!(alert_of(&h), A::IllegalParameter, "{bad:?}");
        }
        h.compression = vec![];
        assert_eq!(alert_of(&h), A::DecodeError);
    }

    #[test]
    fn bytes_after_the_hello_are_refused() {
        let mut h = Hello::tls13();
        h.trailing = vec![0];
        assert_eq!(alert_of(&h), A::DecodeError);
        // after a hello with no extension block too: they would be read as one
        let mut h = Hello::tls13();
        h.extension_block = false;
        h.trailing = vec![0];
        assert_eq!(alert_of(&h), A::DecodeError);
    }

    #[test]
    fn a_hello_without_extensions_is_read_but_is_not_tls13() {
        let mut h = Hello::tls13();
        h.extension_block = false;
        let body = h.body();
        let c = ClientHello::parse(&body).unwrap();
        assert!(c.extensions.is_none());
        assert!(!c.offers_tls13());
        assert_eq!(c.to_body().unwrap(), body);
        // an empty block is the same, and also reads back as itself
        let mut h = Hello::tls13();
        h.extensions.clear();
        let body = h.body();
        let c = ClientHello::parse(&body).unwrap();
        assert!(c.extensions.unwrap().is_empty());
        assert_eq!(c.to_body().unwrap(), body);
    }

    #[test]
    fn a_hello_that_does_not_offer_tls13_needs_none_of_the_tls13_extensions() {
        let mut h = Hello::tls13();
        h.extensions.clear();
        h.set(types::SERVER_NAME, extension::write_server_name("a.b").unwrap());
        assert!(!ClientHello::parse(&h.body()).unwrap().offers_tls13());
        // a list of versions without 0x0304, with unknown ones
        h.set(types::SUPPORTED_VERSIONS, extension::write_supported_versions(&[0x0303, 0x0302, 0x7f17]).unwrap());
        assert!(!ClientHello::parse(&h.body()).unwrap().offers_tls13());
        // unknown versions beside 0x0304 are ignored
        h.set(types::SUPPORTED_VERSIONS, extension::write_supported_versions(&[0x0a0a, 0x7f1c, 0x0304]).unwrap());
        assert_eq!(alert_of(&h), A::MissingExtension);
        // 0x0304 alone, anywhere in the list, makes it a TLS 1.3 hello
        for list in [[0x0304u16, 0x0303], [0x0303, 0x0304]] {
            let mut h = Hello::tls13();
            h.set(types::SUPPORTED_VERSIONS, extension::write_supported_versions(&list).unwrap());
            assert!(ClientHello::parse(&h.body()).unwrap().offers_tls13());
        }
    }

    #[test]
    fn a_tls13_hello_needs_the_extensions_of_section_9_2() {
        let mut h = Hello::tls13();
        h.remove(types::SIGNATURE_ALGORITHMS);
        assert_eq!(alert_of(&h), A::MissingExtension);
        let mut h = Hello::tls13();
        h.remove(types::SUPPORTED_GROUPS);
        assert_eq!(alert_of(&h), A::MissingExtension);
        let mut h = Hello::tls13();
        h.remove(types::KEY_SHARE);
        assert_eq!(alert_of(&h), A::MissingExtension);
        // an empty key_share list is fine: it asks for a HelloRetryRequest
        let mut h = Hello::tls13();
        h.set(types::KEY_SHARE, shares(&[]));
        assert!(ClientHello::parse(&h.body()).unwrap().key_shares.unwrap().is_empty());
        // with a pre_shared_key, signature_algorithms and supported_groups may be left out, but
        // supported_groups and key_share still come together
        let mut h = Hello::tls13();
        h.remove(types::SIGNATURE_ALGORITHMS);
        h.remove(types::SUPPORTED_GROUPS);
        h.remove(types::KEY_SHARE);
        let without = h.clone();
        h.offer_psk(b"a ticket");
        let body = h.body();
        let c = ClientHello::parse(&body).unwrap();
        assert!(c.pre_shared_key.is_some() && c.offers_tls13());
        let mut h = without.clone();
        h.set(types::KEY_SHARE, shares(&[(X25519, 32)]));
        h.offer_psk(b"a ticket");
        assert_eq!(alert_of(&h), A::MissingExtension, "a share with no supported_groups");
        let mut h = without;
        h.set(types::KEY_SHARE, shares(&[]));
        h.offer_psk(b"a ticket");
        assert_eq!(alert_of(&h), A::MissingExtension, "key_share without supported_groups");
    }

    #[test]
    fn pre_shared_key_must_be_the_last_extension() {
        let mut h = Hello::tls13();
        h.offer_psk(b"a ticket");
        let body = h.body();
        let c = ClientHello::parse(&body).unwrap();
        assert!(c.pre_shared_key.is_some());
        // anywhere else is refused, however many extensions follow
        for place in 0..h.extensions.len() - 1 {
            let mut moved = h.clone();
            let psk = moved.extensions.pop().unwrap();
            moved.extensions.insert(place, psk);
            assert_eq!(alert_of(&moved), A::IllegalParameter, "at {place}");
        }
    }

    #[test]
    fn a_pre_shared_key_is_read_with_its_modes_and_needs_them() {
        let mut h = Hello::tls13();
        h.offer_psk(b"a ticket");
        let (body, message) = (h.body(), h.message());
        let c = ClientHello::parse(&body).unwrap();
        assert_eq!(c.psk_modes, Some(&[1u8][..]));
        let offers: Vec<_> = c.pre_shared_key.unwrap().iter().collect();
        assert_eq!((offers.len(), offers[0].identity, offers[0].binder), (1, &b"a ticket"[..], &[0u8; 32][..]));
        assert_eq!(c.to_body().unwrap(), body);
        // a binder covers all but the last 35 bytes: the length of the list, that of the binder, and the binder
        assert_eq!(c.before_binders(&message).unwrap(), &message[..message.len() - 35]);
        h.remove(types::PSK_KEY_EXCHANGE_MODES);
        assert_eq!(alert_of(&h), A::MissingExtension);
        // a hello of TLS 1.2 is not held to that
        h.set(types::SUPPORTED_VERSIONS, extension::write_supported_versions(&[0x0303]).unwrap());
        assert!(!ClientHello::parse(&h.body()).unwrap().offers_tls13());
        // without a PSK the modes may stand alone, and there is nothing that a binder would cover
        let mut h = Hello::tls13();
        h.set(types::PSK_KEY_EXCHANGE_MODES, vec![2, 0, 1]);
        let (body, message) = (h.body(), h.message());
        let c = ClientHello::parse(&body).unwrap();
        assert_eq!(c.psk_modes, Some(&[0u8, 1][..]));
        assert_eq!(c.before_binders(&message), None);
        // syntax
        h.set(types::PSK_KEY_EXCHANGE_MODES, vec![0]);
        assert_eq!(alert_of(&h), A::DecodeError);
        let mut h = Hello::tls13();
        h.offer_psk(b"a ticket");
        h.set(types::PRE_SHARED_KEY, vec![0, 0, 0, 0]);
        assert_eq!(alert_of(&h), A::DecodeError);
    }

    #[test]
    fn an_extension_twice_is_refused_whichever_it_is() {
        let base = Hello::tls13();
        for i in 0..base.extensions.len() {
            let mut h = base.clone();
            let copy = h.extensions[i].clone();
            h.extensions.push(copy);
            assert_eq!(alert_of(&h), A::IllegalParameter, "extension {i}");
        }
        let mut h = base.clone();
        h.extensions.push((0x4a4a, vec![]));
        h.extensions.push((0x4a4a, vec![1]));
        assert_eq!(alert_of(&h), A::IllegalParameter, "an unknown type");
    }

    #[test]
    fn key_shares_follow_the_groups_in_order_with_none_twice() {
        let mut h = Hello::tls13();
        // not in supported_groups
        h.set(types::KEY_SHARE, shares(&[(0x0018, 97)]));
        assert_eq!(alert_of(&h), A::IllegalParameter);
        // twice
        h.set(types::KEY_SHARE, shares(&[(X25519, 32), (X25519, 32)]));
        assert_eq!(alert_of(&h), A::IllegalParameter);
        // out of order
        h.set(types::KEY_SHARE, shares(&[(SECP256R1, 65), (X25519, 32)]));
        assert_eq!(alert_of(&h), A::IllegalParameter);
        // a subset in order, with the first group left out, is allowed
        h.set(types::KEY_SHARE, shares(&[(SECP256R1, 65)]));
        assert_eq!(ClientHello::parse(&h.body()).unwrap().key_shares.unwrap().iter().count(), 1);
        h.set(types::KEY_SHARE, shares(&[(X25519, 32)]));
        assert!(ClientHello::parse(&h.body()).is_ok());
    }

    #[test]
    fn a_group_twice_in_supported_groups_is_refused() {
        let mut h = Hello::tls13();
        h.set(types::SUPPORTED_GROUPS, extension::write_u16_list(&[X25519, SECP256R1, X25519]).unwrap());
        assert_eq!(alert_of(&h), A::IllegalParameter);
    }

    #[test]
    fn the_cookie_and_the_unknown_extensions_are_carried() {
        let mut h = Hello::tls13();
        h.extensions.insert(0, (0xfafa, vec![]));
        h.extensions.insert(2, (0x1234, vec![1; 100]));
        h.set(types::COOKIE, extension::write_cookie(&[5; 20]).unwrap());
        let body = h.body();
        let c = ClientHello::parse(&body).unwrap();
        assert_eq!(c.cookie.unwrap(), [5; 20]);
        let kinds: Vec<u16> = c.extensions.unwrap().iter().map(|e| e.kind).collect();
        assert_eq!(&kinds[..3], [0xfafa, types::SERVER_NAME, 0x1234]);
        assert_eq!(c.extensions.unwrap().get(0x1234).unwrap().len(), 100);
        assert_eq!(c.to_body().unwrap(), body);
    }

    #[test]
    fn a_broken_extension_body_is_a_decode_error() {
        for (kind, bad) in [
            (types::SUPPORTED_VERSIONS, vec![3, 3, 4, 3]),
            (types::SUPPORTED_GROUPS, vec![0, 3, 0, 29, 0]),
            (types::SIGNATURE_ALGORITHMS, vec![0, 0]),
            (types::KEY_SHARE, vec![0, 4, 0, 29, 0, 0]),
            (types::SERVER_NAME, vec![0, 2, 0, 0]),
            (types::ALPN, vec![0, 2, 0, 0]),
            (types::COOKIE, vec![0, 0]),
        ] {
            let mut h = Hello::tls13();
            h.set(kind, bad);
            assert_eq!(alert_of(&h), A::DecodeError, "type {kind}");
        }
    }

    #[test]
    fn the_largest_hello_is_read_and_written_back() {
        // every variable-length field at its largest: a session id of 32, 32,767 suites, a block of
        // 65,535 bytes made of 20 extensions that fill it
        let mut h = Hello::tls13();
        h.suites = vec![0x13; 65534];
        h.extensions.clear();
        let groups: Vec<u16> = (0x1000..0x1000 + 100).collect();
        h.extensions.push((types::SUPPORTED_GROUPS, extension::write_u16_list(&groups).unwrap()));
        h.extensions.push((types::SIGNATURE_ALGORITHMS, extension::write_u16_list(&[0x0403]).unwrap()));
        h.extensions.push((types::SUPPORTED_VERSIONS, extension::write_supported_versions(&[0x0304]).unwrap()));
        h.extensions.push((types::KEY_SHARE, shares(&[(0x1000, 1)])));
        let used: usize = h.extensions.iter().map(|(_, d)| 4 + d.len()).sum();
        h.extensions.push((0x7a7a, vec![0xee; 65535 - used - 4]));
        let body = h.body();
        let block = u16::from_be_bytes([body[body.len() - 65535 - 2], body[body.len() - 65535 - 1]]);
        assert_eq!(block, 65535);
        let c = ClientHello::parse(&body).unwrap();
        assert_eq!(c.to_body().unwrap(), body);
        assert_eq!(body.len(), 2 + 32 + 1 + 32 + 2 + 65534 + 1 + 1 + 2 + 65535);
    }

    #[test]
    fn the_smallest_hello_is_read_and_written_back() {
        // one suite, an empty session id, and only the extensions that a TLS 1.3 hello needs when it has a
        // pre_shared_key: supported_versions (7 bytes), psk_key_exchange_modes with one mode (6 bytes) and a
        // pre_shared_key with one identity of one byte and one binder of 32 (48 bytes)
        let mut h = Hello::tls13();
        h.session_id = vec![];
        h.suites = vec![0x13, 0x01];
        h.extensions.clear();
        h.extensions.push((types::SUPPORTED_VERSIONS, extension::write_supported_versions(&[0x0304]).unwrap()));
        h.offer_psk(b"t");
        let body = h.body();
        assert_eq!(body.len(), 2 + 32 + 1 + 2 + 2 + 1 + 1 + 2 + 7 + 6 + 48);
        let c = ClientHello::parse(&body).unwrap();
        assert!(c.offers_tls13() && c.pre_shared_key.is_some());
        assert_eq!(c.to_body().unwrap(), body);
        // the same without the extension block is the smallest hello of all, which is not a TLS 1.3 hello
        h.extension_block = false;
        let body = h.body();
        assert_eq!(body.len(), 2 + 32 + 1 + 2 + 2 + 1 + 1);
        let c = ClientHello::parse(&body).unwrap();
        assert!(!c.offers_tls13());
        assert_eq!(c.to_body().unwrap(), body);
    }

    #[test]
    fn every_cut_of_a_body_is_refused_or_is_a_hello_without_extensions() {
        let h = Hello::tls13();
        let body = h.body();
        for n in 0..body.len() {
            match ClientHello::parse(&body[..n]) {
                Err(e) => assert!(
                    matches!(e.alert(), A::DecodeError | A::ProtocolVersion | A::IllegalParameter),
                    "cut at {n}: {e}"
                ),
                Ok(c) => {
                    assert!(c.extensions.is_none() && !c.offers_tls13(), "cut at {n}");
                    assert_eq!(c.to_body().unwrap(), &body[..n]);
                }
            }
        }
    }
}
