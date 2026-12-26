//! The messages that a server writes: `ServerHello`, `HelloRetryRequest`,
//! `EncryptedExtensions`, `CertificateRequest`, `Certificate`, `CertificateVerify` and `Finished`
//! (RFC 9846 sections 4.2.3, 4.2.4, 4.4.1, 4.4.2, 4.5.1, 4.5.2 and 4.5.3).
//!
//! Each `write_*` returns the whole handshake message, header included, ready
//! to be put in records and to be hashed into the transcript. Each has a
//! `parse_*` that reads the same message back with the same strictness. The
//! parsers are what a client would use; here they let the tests check that
//! what is written is what the RFC's traces show and that it reads back.
//!
//! The writers refuse (with `internal_error`) any value that does not fit its
//! field: a session id of more than 32 bytes, an empty certificate, a list
//! over 2^24 - 1 bytes. A message is built in memory and returned only when it
//! is complete. Each output has the size of its inputs plus a fixed number of
//! header bytes (at most 4 bytes of header, 3 of length and 2 of each extension
//! list entry), so nothing grows faster than what the caller put in.
//!
//! # Extension order
//!
//! The order of the extensions that the writers use is `pre_shared_key`,
//! `key_share`, then `supported_versions` in a `ServerHello`, and `key_share`,
//! `cookie`, then `supported_versions` in a `HelloRetryRequest`, as in the
//! traces of RFC 8448. The RFC allows any order (OpenSSL, for one, sends
//! `supported_versions` first), and the readers take any. A fixed order
//! means that the same input always gives the same bytes.

use crate::client_hello::{TLS_1_2, TLS_1_3};
use crate::error::{AlertDescription, Error, Result};
use crate::extension::{self, types, Extension, Extensions, KeyShareEntry};
use crate::handshake::{self, types as handshake_types};
use crate::reader::{Reader, Writer};

/// The `random` of a HelloRetryRequest: SHA-256 of "HelloRetryRequest"
/// (section 4.2.3).
pub const HELLO_RETRY_REQUEST_RANDOM: [u8; 32] = [
    0xCF, 0x21, 0xAD, 0x74, 0xE5, 0x9A, 0x61, 0x11, 0xBE, 0x1D, 0x8C, 0x02, 0x1E, 0x65, 0xB8, 0x91, 0xC2, 0xA2, 0x11,
    0x16, 0x7A, 0xBB, 0x8C, 0x5E, 0x07, 0x9E, 0x09, 0xE2, 0xC8, 0xA8, 0x33, 0x9C,
];

// ---------------------------------------------------------------------------
// ServerHello and HelloRetryRequest

/// What a `ServerHello` says. `key_share` and `pre_shared_key` are the
/// extensions that follow from a successful negotiation (section 4.2.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServerHelloOut<'a> {
    /// 32 bytes made fresh for this connection.
    pub random: &'a [u8; 32],
    /// The client's `legacy_session_id`, copied (0 to 32 bytes).
    pub legacy_session_id_echo: &'a [u8],
    pub cipher_suite: u16,
    pub key_share: Option<KeyShareEntry<'a>>,
    /// The index of the PSK that was chosen.
    pub pre_shared_key: Option<u16>,
}

/// The body that `ServerHello` and `HelloRetryRequest` share (section 4.2.4).
fn hello_body(random: &[u8], echo: &[u8], cipher_suite: u16, extensions: &[Extension<'_>]) -> Result<Vec<u8>> {
    let mut w = Writer::new();
    w.u16(TLS_1_2);
    w.bytes(random);
    w.vec(1, 0, |w| {
        if echo.len() > 32 {
            return Err(Error::internal("a legacy_session_id_echo over 32 bytes"));
        }
        w.bytes(echo);
        Ok(())
    })?;
    w.u16(cipher_suite);
    w.u8(0);
    extension::write_extensions(&mut w, extensions)?;
    Ok(w.finish())
}

/// A `ServerHello` for TLS 1.3, with `supported_versions` = 0x0304.
pub fn write_server_hello(hello: &ServerHelloOut<'_>) -> Result<Vec<u8>> {
    if *hello.random == HELLO_RETRY_REQUEST_RANDOM {
        return Err(Error::internal("a ServerHello with the random of a HelloRetryRequest"));
    }
    let key_share = match hello.key_share {
        Some(entry) => Some(extension::write_key_share_server(&entry)?),
        None => None,
    };
    let psk = hello.pre_shared_key.map(|index| index.to_be_bytes());
    let version = TLS_1_3.to_be_bytes();
    let mut list = Vec::new();
    if let Some(data) = &psk {
        list.push(Extension { kind: types::PRE_SHARED_KEY, data });
    }
    if let Some(data) = &key_share {
        list.push(Extension { kind: types::KEY_SHARE, data });
    }
    list.push(Extension { kind: types::SUPPORTED_VERSIONS, data: &version });
    let body = hello_body(hello.random, hello.legacy_session_id_echo, hello.cipher_suite, &list)?;
    handshake::write_message(handshake_types::SERVER_HELLO, &body)
}

/// A `HelloRetryRequest` (section 4.2.4): the `random` is the fixed value.
/// `selected_group` asks for a key share of that group, `cookie` is sent back
/// by the client in its second hello.
pub fn write_hello_retry_request(
    legacy_session_id_echo: &[u8],
    cipher_suite: u16,
    selected_group: Option<u16>,
    cookie: Option<&[u8]>,
) -> Result<Vec<u8>> {
    let group = selected_group.map(extension::write_key_share_retry);
    let cookie = match cookie {
        Some(bytes) => Some(extension::write_cookie(bytes)?),
        None => None,
    };
    let version = TLS_1_3.to_be_bytes();
    let mut list = Vec::new();
    if let Some(data) = &group {
        list.push(Extension { kind: types::KEY_SHARE, data });
    }
    if let Some(data) = &cookie {
        list.push(Extension { kind: types::COOKIE, data });
    }
    list.push(Extension { kind: types::SUPPORTED_VERSIONS, data: &version });
    let body = hello_body(&HELLO_RETRY_REQUEST_RANDOM, legacy_session_id_echo, cipher_suite, &list)?;
    handshake::write_message(handshake_types::SERVER_HELLO, &body)
}

/// The key share that a server sends, by the kind of hello.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerKeyShare<'a> {
    /// In a `ServerHello`: a group and its public value.
    Entry(KeyShareEntry<'a>),
    /// In a `HelloRetryRequest`: the group that is asked for.
    Group(u16),
}

/// A `ServerHello` or `HelloRetryRequest` that has been read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServerHello<'a> {
    pub random: &'a [u8],
    pub legacy_session_id_echo: &'a [u8],
    pub cipher_suite: u16,
    pub extensions: Extensions<'a>,
    /// From `supported_versions`.
    pub selected_version: u16,
    pub key_share: Option<ServerKeyShare<'a>>,
    pub pre_shared_key: Option<u16>,
    pub cookie: Option<&'a [u8]>,
}

impl<'a> ServerHello<'a> {
    /// True if the `random` is the fixed value of a HelloRetryRequest.
    pub fn is_hello_retry_request(&self) -> bool {
        self.random == HELLO_RETRY_REQUEST_RANDOM
    }

    pub fn parse_message(message: &'a [u8]) -> Result<ServerHello<'a>> {
        let (msg_type, body) = handshake::parse_header(message)?;
        if msg_type != handshake_types::SERVER_HELLO {
            return Err(Error::new(AlertDescription::UnexpectedMessage, "not a ServerHello"));
        }
        ServerHello::parse(body)
    }

    /// Reads the body. Alerts as for a client that receives it: a
    /// `legacy_version` other than 0x0303 is `protocol_version`; a compression
    /// method other than 0 is `illegal_parameter`; a missing
    /// `supported_versions` is `missing_extension`; an extension that a
    /// ServerHello cannot have is `unsupported_extension` (sections 4.2.3,
    /// 4.2.4 and 4.3).
    pub fn parse(body: &'a [u8]) -> Result<ServerHello<'a>> {
        let mut r = Reader::new(body);
        if r.u16()? != TLS_1_2 {
            return Err(Error::new(AlertDescription::ProtocolVersion, "legacy_version is not 0x0303"));
        }
        let random = r.take(32)?;
        let legacy_session_id_echo = r.vec8()?;
        if legacy_session_id_echo.len() > 32 {
            return Err(Error::decode("a legacy_session_id_echo over 32 bytes"));
        }
        let cipher_suite = r.u16()?;
        if r.u8()? != 0 {
            return Err(Error::illegal("a compression method other than 0"));
        }
        let extensions = Extensions::read(&mut r)?;
        r.finish()?;
        let is_retry = random == HELLO_RETRY_REQUEST_RANDOM;

        let mut selected_version = None;
        let mut key_share = None;
        let mut pre_shared_key = None;
        let mut cookie = None;
        for e in extensions.iter() {
            match e.kind {
                types::SUPPORTED_VERSIONS => selected_version = Some(extension::parse_selected_version(e.data)?),
                types::KEY_SHARE if is_retry => {
                    key_share = Some(ServerKeyShare::Group(extension::parse_key_share_retry(e.data)?))
                }
                types::KEY_SHARE => key_share = Some(ServerKeyShare::Entry(extension::parse_key_share_server(e.data)?)),
                types::PRE_SHARED_KEY if !is_retry => {
                    pre_shared_key = Some(extension::parse_selected_version(e.data)?)
                }
                types::COOKIE if is_retry => cookie = Some(extension::parse_cookie(e.data)?),
                _ => {
                    return Err(Error::new(
                        AlertDescription::UnsupportedExtension,
                        "an extension a ServerHello cannot have",
                    ));
                }
            }
        }
        let selected_version = selected_version
            .ok_or_else(|| Error::new(AlertDescription::MissingExtension, "no supported_versions in a ServerHello"))?;
        Ok(ServerHello {
            random,
            legacy_session_id_echo,
            cipher_suite,
            extensions,
            selected_version,
            key_share,
            pre_shared_key,
            cookie,
        })
    }
}

// ---------------------------------------------------------------------------
// EncryptedExtensions

/// `EncryptedExtensions` with the given extensions, in the given order, none
/// twice (section 4.4.1).
pub fn write_encrypted_extensions(extensions: &[Extension<'_>]) -> Result<Vec<u8>> {
    let mut w = Writer::new();
    extension::write_extensions(&mut w, extensions)?;
    handshake::write_message(handshake_types::ENCRYPTED_EXTENSIONS, &w.finish())
}

pub fn parse_encrypted_extensions(body: &[u8]) -> Result<Extensions<'_>> {
    let mut r = Reader::new(body);
    let list = Extensions::read(&mut r)?;
    r.finish()?;
    Ok(list)
}

// ---------------------------------------------------------------------------
// CertificateRequest

/// `CertificateRequest` (section 4.4.2): `context` is empty in a handshake, and at most 255 bytes. The extensions
/// must have `signature_algorithms`.
pub fn write_certificate_request(context: &[u8], extensions: &[Extension<'_>]) -> Result<Vec<u8>> {
    if !extensions.iter().any(|e| e.kind == types::SIGNATURE_ALGORITHMS) {
        return Err(Error::internal("a CertificateRequest without signature_algorithms"));
    }
    let mut w = Writer::new();
    w.vec(1, 0, |w| {
        w.bytes(context);
        Ok(())
    })?;
    extension::write_extensions(&mut w, extensions)?;
    handshake::write_message(handshake_types::CERTIFICATE_REQUEST, &w.finish())
}

/// Reads the body of a `CertificateRequest`: the context and the extensions. `missing_extension` if they do not have
/// `signature_algorithms`.
pub fn parse_certificate_request(body: &[u8]) -> Result<(&[u8], Extensions<'_>)> {
    let mut r = Reader::new(body);
    let context = r.vec8()?;
    let extensions = Extensions::read(&mut r)?;
    r.finish()?;
    if extensions.get(types::SIGNATURE_ALGORITHMS).is_none() {
        let reason = "no signature_algorithms in a CertificateRequest";
        return Err(Error::new(AlertDescription::MissingExtension, reason));
    }
    Ok((context, extensions))
}

// ---------------------------------------------------------------------------
// Certificate

/// One entry of a certificate chain to write: the DER certificate and the
/// extensions of the entry (the OCSP status and the signed certificate
/// timestamp of section 4.5.1, usually none).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CertificateEntryOut<'a> {
    pub cert_data: &'a [u8],
    pub extensions: &'a [Extension<'a>],
}

/// `Certificate` of a server: an empty `certificate_request_context` unless
/// `context` says otherwise (section 4.5.1: it is the context of the request,
/// at most 255 bytes) and a chain of at least one certificate, each of 1 to
/// 2^24 - 10 bytes, so that the whole message is at most 2^24 - 1 bytes
/// (the list's length field says 2^24 - 1, the message's room is less by the
/// 4 bytes of context and list length). The server's own certificate comes
/// first.
pub fn write_certificate(context: &[u8], chain: &[CertificateEntryOut<'_>]) -> Result<Vec<u8>> {
    if chain.is_empty() {
        return Err(Error::internal("a server's certificate list is never empty"));
    }
    let mut w = Writer::new();
    w.vec(1, 0, |w| {
        w.bytes(context);
        Ok(())
    })?;
    w.vec(3, 0, |w| {
        for entry in chain {
            w.vec(3, 1, |w| {
                w.bytes(entry.cert_data);
                Ok(())
            })?;
            extension::write_extensions(w, entry.extensions)?;
        }
        Ok(())
    })?;
    handshake::write_message(handshake_types::CERTIFICATE, &w.finish())
}

/// A `Certificate` that has been read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Certificate<'a> {
    pub request_context: &'a [u8],
    list: &'a [u8],
}

/// One entry that has been read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CertificateEntry<'a> {
    pub cert_data: &'a [u8],
    pub extensions: Extensions<'a>,
}

impl<'a> Certificate<'a> {
    /// Reads the body. The list may be empty: a client with no certificate
    /// sends one (section 4.5.1); a server's must not be, which the caller
    /// checks with `is_empty`.
    pub fn parse(body: &'a [u8]) -> Result<Certificate<'a>> {
        let mut r = Reader::new(body);
        let request_context = r.vec8()?;
        let list = r.vec24()?;
        r.finish()?;
        let mut entries = Reader::new(list);
        while !entries.is_empty() {
            if entries.vec24()?.is_empty() {
                return Err(Error::decode("an empty certificate"));
            }
            Extensions::read(&mut entries)?;
        }
        Ok(Certificate { request_context, list })
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn entries(&self) -> impl Iterator<Item = CertificateEntry<'a>> + 'a {
        let mut r = Reader::new(self.list);
        std::iter::from_fn(move || {
            if r.is_empty() {
                return None;
            }
            let cert_data = r.vec24().ok()?;
            let extensions = Extensions::read(&mut r).ok()?;
            Some(CertificateEntry { cert_data, extensions })
        })
    }
}

// ---------------------------------------------------------------------------
// CertificateVerify

/// `CertificateVerify`: a signature scheme and a signature (section 4.5.2).
pub fn write_certificate_verify(algorithm: u16, signature: &[u8]) -> Result<Vec<u8>> {
    let mut w = Writer::new();
    w.u16(algorithm);
    w.vec(2, 0, |w| {
        w.bytes(signature);
        Ok(())
    })?;
    handshake::write_message(handshake_types::CERTIFICATE_VERIFY, &w.finish())
}

pub fn parse_certificate_verify(body: &[u8]) -> Result<(u16, &[u8])> {
    let mut r = Reader::new(body);
    let algorithm = r.u16()?;
    let signature = r.vec16()?;
    r.finish()?;
    Ok((algorithm, signature))
}

/// The bytes that a `CertificateVerify` signs (section 4.5.2): 64 spaces, the
/// context string, a zero byte and the transcript hash.
pub fn certificate_verify_input(server: bool, transcript_hash: &[u8]) -> Vec<u8> {
    let context: &[u8] =
        if server { b"TLS 1.3, server CertificateVerify" } else { b"TLS 1.3, client CertificateVerify" };
    let mut out = vec![0x20; 64];
    out.extend_from_slice(context);
    out.push(0);
    out.extend_from_slice(transcript_hash);
    out
}

// ---------------------------------------------------------------------------
// Finished

/// `Finished`: the `verify_data`, as long as the hash (section 4.5.3).
pub fn write_finished(verify_data: &[u8]) -> Result<Vec<u8>> {
    if verify_data.is_empty() {
        return Err(Error::internal("an empty verify_data"));
    }
    handshake::write_message(handshake_types::FINISHED, verify_data)
}

/// Reads the body of a `Finished`: exactly `hash_len` bytes, else
/// `decode_error`.
pub fn parse_finished(body: &[u8], hash_len: usize) -> Result<&[u8]> {
    if body.len() != hash_len {
        return Err(Error::decode("a Finished that is not as long as the hash"));
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AlertDescription as A;

    const RANDOM: [u8; 32] = [7; 32];

    fn server_hello(echo: &[u8], extensions: &[u8]) -> Vec<u8> {
        let mut b = vec![3, 3];
        b.extend_from_slice(&RANDOM);
        b.push(echo.len() as u8);
        b.extend_from_slice(echo);
        b.extend_from_slice(&[0x13, 0x03, 0]);
        b.extend_from_slice(&(extensions.len() as u16).to_be_bytes());
        b.extend_from_slice(extensions);
        b
    }

    const VERSIONS: [u8; 6] = [0, 43, 0, 2, 3, 4];

    #[test]
    fn a_server_hello_has_the_layout_of_section_4_2_3() {
        let key = [9u8; 32];
        let out = write_server_hello(&ServerHelloOut {
            random: &RANDOM,
            legacy_session_id_echo: &[1, 2, 3],
            cipher_suite: 0x1303,
            key_share: Some(KeyShareEntry { group: 0x1d, key_exchange: &key }),
            pre_shared_key: None,
        })
        .unwrap();
        let mut ext = vec![0, 51, 0, 36, 0, 0x1d, 0, 32];
        ext.extend_from_slice(&key);
        ext.extend_from_slice(&VERSIONS);
        let body = server_hello(&[1, 2, 3], &ext);
        let mut want = vec![2, 0, (body.len() >> 8) as u8, body.len() as u8];
        want.extend(body);
        assert_eq!(out, want);
        let hello = ServerHello::parse_message(&out).unwrap();
        assert_eq!(hello.cipher_suite, 0x1303);
        assert_eq!(hello.legacy_session_id_echo, [1, 2, 3]);
        assert_eq!(hello.selected_version, 0x0304);
        assert!(!hello.is_hello_retry_request());
        assert_eq!(hello.pre_shared_key, None);
    }

    #[test]
    fn a_server_hello_with_a_psk_names_the_identity_before_the_key_share() {
        let key = [9u8; 32];
        let out = write_server_hello(&ServerHelloOut {
            random: &RANDOM,
            legacy_session_id_echo: &[],
            cipher_suite: 0x1301,
            key_share: Some(KeyShareEntry { group: 0x1d, key_exchange: &key }),
            pre_shared_key: Some(3),
        })
        .unwrap();
        let hello = ServerHello::parse_message(&out).unwrap();
        assert_eq!(hello.pre_shared_key, Some(3));
        let kinds: Vec<u16> = hello.extensions.iter().map(|e| e.kind).collect();
        assert_eq!(kinds, [types::PRE_SHARED_KEY, types::KEY_SHARE, types::SUPPORTED_VERSIONS]);
    }

    #[test]
    fn a_session_id_echo_is_at_most_32_bytes_when_written_and_when_read() {
        for n in [0usize, 1, 32] {
            let echo = vec![5u8; n];
            let out = write_server_hello(&ServerHelloOut {
                random: &RANDOM,
                legacy_session_id_echo: &echo,
                cipher_suite: 0x1303,
                key_share: None,
                pre_shared_key: None,
            })
            .unwrap();
            assert_eq!(ServerHello::parse_message(&out).unwrap().legacy_session_id_echo.len(), n);
        }
        let echo = [5u8; 33];
        let e = write_server_hello(&ServerHelloOut {
            random: &RANDOM,
            legacy_session_id_echo: &echo,
            cipher_suite: 0x1303,
            key_share: None,
            pre_shared_key: None,
        })
        .unwrap_err();
        assert_eq!(e.alert(), A::InternalError);
        assert_eq!(ServerHello::parse(&server_hello(&echo, &VERSIONS)).unwrap_err().alert(), A::DecodeError);
    }

    #[test]
    fn a_server_hello_is_read_with_the_alerts_of_a_client() {
        assert!(ServerHello::parse(&server_hello(&[], &VERSIONS)).is_ok());
        let mut wrong_version = server_hello(&[], &VERSIONS);
        wrong_version[1] = 4;
        assert_eq!(ServerHello::parse(&wrong_version).unwrap_err().alert(), A::ProtocolVersion);
        let mut compression = server_hello(&[], &VERSIONS);
        let at = compression.len() - VERSIONS.len() - 3;
        compression[at] = 1;
        assert_eq!(ServerHello::parse(&compression).unwrap_err().alert(), A::IllegalParameter);
        // no supported_versions
        let other = [0u8, 41, 0, 2, 0, 0];
        assert_eq!(ServerHello::parse(&server_hello(&[], &other)).unwrap_err().alert(), A::MissingExtension);
        assert_eq!(ServerHello::parse(&server_hello(&[], &[])).unwrap_err().alert(), A::MissingExtension);
        // an extension that a ServerHello cannot carry
        let sni = [&[0u8, 0, 0, 0][..], &VERSIONS].concat();
        assert_eq!(ServerHello::parse(&server_hello(&[], &sni)).unwrap_err().alert(), A::UnsupportedExtension);
        // a cookie only in a HelloRetryRequest
        let cookie = [&[0u8, 44, 0, 3, 0, 1, 7][..], &VERSIONS].concat();
        assert_eq!(ServerHello::parse(&server_hello(&[], &cookie)).unwrap_err().alert(), A::UnsupportedExtension);
        // in a retry request a psk is not allowed
        let psk = [&[0u8, 41, 0, 2, 0, 0][..], &VERSIONS].concat();
        let mut body = server_hello(&[], &psk);
        body[2..34].copy_from_slice(&HELLO_RETRY_REQUEST_RANDOM);
        assert_eq!(ServerHello::parse(&body).unwrap_err().alert(), A::UnsupportedExtension);
        // a type twice
        let twice = [&VERSIONS[..], &VERSIONS].concat();
        assert_eq!(ServerHello::parse(&server_hello(&[], &twice)).unwrap_err().alert(), A::IllegalParameter);
        // bytes left over, and every cut
        let mut longer = server_hello(&[], &VERSIONS);
        longer.push(0);
        assert_eq!(ServerHello::parse(&longer).unwrap_err().alert(), A::DecodeError);
        let whole = server_hello(&[1], &VERSIONS);
        for n in 0..whole.len() {
            assert!(ServerHello::parse(&whole[..n]).is_err(), "cut at {n}");
        }
        // the selected version is two bytes
        let long_version = [0u8, 43, 0, 3, 3, 4, 0];
        assert!(ServerHello::parse(&server_hello(&[], &long_version)).is_err());
    }

    #[test]
    fn a_hello_retry_request_has_the_fixed_random_and_its_extensions_in_order() {
        let out = write_hello_retry_request(&[1], 0x1301, Some(0x17), Some(&[5, 6])).unwrap();
        let hello = ServerHello::parse_message(&out).unwrap();
        assert!(hello.is_hello_retry_request());
        assert_eq!(hello.random, HELLO_RETRY_REQUEST_RANDOM);
        assert_eq!(hello.key_share, Some(ServerKeyShare::Group(0x17)));
        assert_eq!(hello.cookie, Some(&[5u8, 6][..]));
        let kinds: Vec<u16> = hello.extensions.iter().map(|e| e.kind).collect();
        assert_eq!(kinds, [types::KEY_SHARE, types::COOKIE, types::SUPPORTED_VERSIONS]);
        let bare = write_hello_retry_request(&[], 0x1303, None, None).unwrap();
        let hello = ServerHello::parse_message(&bare).unwrap();
        assert!(hello.key_share.is_none() && hello.cookie.is_none());
        assert!(write_hello_retry_request(&[], 0x1303, None, Some(&[])).is_err());
    }

    #[test]
    fn the_messages_have_their_types() {
        assert_eq!(write_encrypted_extensions(&[]).unwrap(), [8, 0, 0, 2, 0, 0]);
        assert_eq!(write_certificate_verify(0x0403, &[1]).unwrap(), [15, 0, 0, 5, 4, 3, 0, 1, 1]);
        assert_eq!(write_finished(&[1, 2]).unwrap(), [20, 0, 0, 2, 1, 2]);
        let ext = [Extension { kind: 10, data: &[1] }, Extension { kind: 5, data: &[] }];
        let out = write_encrypted_extensions(&ext).unwrap();
        assert_eq!(out, [8, 0, 0, 11, 0, 9, 0, 10, 0, 1, 1, 0, 5, 0, 0]);
        let parsed = parse_encrypted_extensions(&out[4..]).unwrap();
        assert_eq!(parsed.iter().collect::<Vec<_>>(), ext);
        let twice = [Extension { kind: 10, data: &[1] }, Extension { kind: 10, data: &[] }];
        assert_eq!(write_encrypted_extensions(&twice).unwrap_err().alert(), A::IllegalParameter);
        assert!(parse_encrypted_extensions(&[0, 0, 0]).is_err());
        assert!(parse_encrypted_extensions(&[0, 1]).is_err());
    }

    #[test]
    fn a_certificate_request_without_signature_algorithms_is_refused() {
        let algorithms = Extension { kind: types::SIGNATURE_ALGORITHMS, data: &[0, 2, 4, 3] };
        let for_certificates = Extension { kind: types::SIGNATURE_ALGORITHMS_CERT, data: &[0, 2, 4, 3] };
        let message = write_certificate_request(&[], &[algorithms]).unwrap();
        assert_eq!(message, [13, 0, 0, 11, 0, 0, 8, 0, 13, 0, 4, 0, 2, 4, 3]);
        let (context, list) = parse_certificate_request(&message[4..]).unwrap();
        assert_eq!((context, list.iter().count()), (&[][..], 1));
        for cut in 4..message.len() {
            let refused = parse_certificate_request(&message[4..cut]).unwrap_err();
            assert_eq!(refused.alert(), A::DecodeError, "{cut}");
        }
        // The other list does not stand in for it, neither read nor written.
        assert_eq!(write_certificate_request(&[], &[for_certificates]).unwrap_err().alert(), A::InternalError);
        let body = [0, 0, 8, 0, 50, 0, 4, 0, 2, 4, 3];
        assert_eq!(parse_certificate_request(&body).unwrap_err().alert(), A::MissingExtension);
    }

    #[test]
    fn a_certificate_is_a_context_and_a_chain_of_entries() {
        let ocsp = [Extension { kind: 5, data: &[1, 2] }];
        let chain = [
            CertificateEntryOut { cert_data: &[0xaa; 3], extensions: &[] },
            CertificateEntryOut { cert_data: &[0xbb; 2], extensions: &ocsp },
        ];
        let out = write_certificate(&[9], &chain).unwrap();
        // type, length; the body: context (1 + 1), list length (3), entries 3 + 3 + 2 and 3 + 2 + 2 + (2 + 4)
        assert_eq!(&out[..4], [11, 0, 0, 26]);
        assert_eq!(&out[4..8], [1, 9, 0, 0]);
        let cert = Certificate::parse(&out[4..]).unwrap();
        assert_eq!(cert.request_context, [9]);
        let entries: Vec<_> = cert.entries().collect();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].cert_data, [0xaa; 3]);
        assert!(entries[0].extensions.is_empty());
        assert_eq!(entries[1].extensions.get(5).unwrap(), [1, 2]);
    }

    #[test]
    fn a_server_certificate_list_is_never_empty_but_a_client_one_may_be_read_empty() {
        assert_eq!(write_certificate(&[], &[]).unwrap_err().alert(), A::InternalError);
        let empty = Certificate::parse(&[0, 0, 0, 0]).unwrap();
        assert!(empty.is_empty());
        assert_eq!(empty.entries().count(), 0);
    }

    #[test]
    fn the_sizes_in_a_certificate_are_checked_at_their_edges() {
        let cert = [1u8; 4];
        let entry = [CertificateEntryOut { cert_data: &cert, extensions: &[] }];
        // the context: 255 bytes, then 256
        assert!(write_certificate(&[0; 255], &entry).is_ok());
        assert_eq!(write_certificate(&[0; 256], &entry).unwrap_err().alert(), A::InternalError);
        // no empty certificate
        let none = [CertificateEntryOut { cert_data: &[], extensions: &[] }];
        assert_eq!(write_certificate(&[], &none).unwrap_err().alert(), A::InternalError);
        // the largest message body is 2^24 - 1 bytes: 1 for the context, 3 for the list's length,
        // and an entry of 3 + certificate + 2 bytes
        let big = vec![0x30u8; (1 << 24) - 1 - 4 - 5];
        let one = [CertificateEntryOut { cert_data: &big, extensions: &[] }];
        let out = write_certificate(&[], &one).unwrap();
        assert_eq!(out.len(), 4 + ((1 << 24) - 1));
        assert_eq!(Certificate::parse(&out[4..]).unwrap().entries().next().unwrap().cert_data.len(), big.len());
        let over = vec![0x30u8; (1 << 24) - 1 - 4 - 4];
        let one = [CertificateEntryOut { cert_data: &over, extensions: &[] }];
        assert_eq!(write_certificate(&[], &one).unwrap_err().alert(), A::InternalError);
    }

    #[test]
    fn a_certificate_that_does_not_fit_is_refused_when_read() {
        let good = write_certificate(&[], &[CertificateEntryOut { cert_data: &[1, 2, 3], extensions: &[] }]).unwrap();
        let body = &good[4..];
        assert!(Certificate::parse(body).is_ok());
        for n in 0..body.len() {
            assert!(Certificate::parse(&body[..n]).is_err(), "cut at {n}");
        }
        let mut longer = body.to_vec();
        longer.push(0);
        assert_eq!(Certificate::parse(&longer).unwrap_err().alert(), A::DecodeError);
        // an entry with an empty certificate
        assert_eq!(Certificate::parse(&[0, 0, 0, 5, 0, 0, 0, 0, 0]).unwrap_err().alert(), A::DecodeError);
        // an entry whose extensions run past the entry
        assert!(Certificate::parse(&[0, 0, 0, 6, 0, 0, 1, 9, 0, 5]).is_err());
        // two extensions of one type inside an entry
        let twice = [0u8, 0, 0, 14, 0, 0, 1, 9, 0, 8, 0, 5, 0, 0, 0, 5, 0, 0];
        assert_eq!(Certificate::parse(&twice).unwrap_err().alert(), A::IllegalParameter);
    }

    #[test]
    fn a_certificate_verify_has_a_scheme_and_a_signature_of_up_to_65535_bytes() {
        let out = write_certificate_verify(0x0804, &[]).unwrap();
        assert_eq!(parse_certificate_verify(&out[4..]).unwrap(), (0x0804, &[][..]));
        let sig = vec![3u8; 65535];
        let out = write_certificate_verify(0x0403, &sig).unwrap();
        assert_eq!(parse_certificate_verify(&out[4..]).unwrap().1.len(), 65535);
        assert!(write_certificate_verify(0x0403, &vec![3u8; 65536]).is_err());
        for bad in [&[][..], &[4], &[4, 3], &[4, 3, 0], &[4, 3, 0, 1], &[4, 3, 0, 0, 0]] {
            assert!(parse_certificate_verify(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_finished_is_as_long_as_the_hash() {
        assert!(write_finished(&[]).is_err());
        let data = [1u8; 32];
        assert_eq!(parse_finished(&data, 32).unwrap(), data);
        for n in [0usize, 31, 33, 48] {
            assert_eq!(parse_finished(&vec![0; n], 32).unwrap_err().alert(), A::DecodeError, "{n}");
        }
        assert!(parse_finished(&[0; 48], 48).is_ok());
    }

    #[test]
    fn the_input_of_a_certificate_verify_is_64_spaces_a_context_a_zero_and_the_hash() {
        let input = certificate_verify_input(true, &[0xab; 48]);
        assert_eq!(input.len(), 64 + 33 + 1 + 48);
        assert!(input[..64].iter().all(|&b| b == 0x20));
        assert_eq!(&input[64..97], b"TLS 1.3, server CertificateVerify");
        assert_eq!(input[97], 0);
        assert_eq!(&input[98..], [0xab; 48]);
        assert_eq!(&certificate_verify_input(false, &[])[64..97], b"TLS 1.3, client CertificateVerify");
    }
}
