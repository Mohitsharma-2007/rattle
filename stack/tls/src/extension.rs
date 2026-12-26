//! Extensions (RFC 9846 section 4.3): the list, and the bodies of the ones
//! that the server reads or writes.
//!
//! An extension list is a `uint16` length and then entries of a `uint16` type,
//! a `uint16` length and that many bytes. [`Extensions::parse`] checks a whole
//! list once: every length, no entry cut off, nothing left over, and no type
//! twice ("There MUST NOT be more than one extension of the same type in a
//! given extension block", section 4.3; the alert is `illegal_parameter`).
//! After that the list is walked with an iterator that cannot fail. An
//! extension of a type that this crate does not know is kept as bytes and
//! skipped by whoever does not need it (section 4.2.2: "Servers MUST ignore
//! unrecognized extensions").
//!
//! Memory: the duplicate check is a bit set of 65,536 bits (8 KiB) on the
//! stack, the same size for any input. Nothing is allocated when reading.
//!
//! # The bodies
//!
//! Each reader below checks its own structure and returns `decode_error` for
//! bytes that do not fit it, with nothing left over (section 4.3: "receivers
//! MUST abort the handshake with a decode_error alert if there is data left
//! over"). Where a value is well formed but not allowed, it is
//! `illegal_parameter`. The writers are the readers' inverse and refuse (with
//! `internal_error`) a value that does not fit its length field.
//!
//! | Extension | RFC | Where it is strict |
//! |---|---|---|
//! | `supported_versions` | 9846 4.3.1 | the client's list has 1 to 127 entries (`<2..254>` bytes) |
//! | `supported_groups` | 9846 4.3.7 | `<2..2^16-1>` bytes, even; a group twice is `illegal_parameter` (the RFC allows it to be refused) |
//! | `key_share` | 9846 4.3.8 | each key exchange is 1 byte or more; the order and the subset rules are checked in `client_hello` |
//! | `signature_algorithms` | 9846 4.3.3 | `<2..2^16-2>` bytes, even |
//! | `server_name` | RFC 6066 section 3 | exactly one entry, of type `host_name`; any other name type is `illegal_parameter`; the name is ASCII letters, digits, `-`, `.` and `_`, 1 to 253 bytes, labels of 1 to 63 bytes, no trailing dot, no IPv4 literal |
//! | `application_layer_protocol_negotiation` | RFC 7301 section 3.1 | names of 1 to 255 bytes, `<2..2^16-1>` bytes in all |
//! | `cookie` | 9846 4.3.2 | 1 byte or more |
//! | `psk_key_exchange_modes` | 9846 4.3.9 | 1 to 255 modes of one byte; a mode that is not known is skipped |
//! | `pre_shared_key` (the client's) | 9846 4.3.11 | identities of 1 byte or more and binders of 32 to 255 bytes, one of each at least; as many binders as identities, else `illegal_parameter` |

use crate::error::{Error, Result};
use crate::reader::{check_u16_list, Reader, Writer, U16s};

/// Extension types (section 4.3 and the IANA registry).
pub mod types {
    pub const SERVER_NAME: u16 = 0;
    pub const SUPPORTED_GROUPS: u16 = 10;
    pub const SIGNATURE_ALGORITHMS: u16 = 13;
    pub const ALPN: u16 = 16;
    pub const PRE_SHARED_KEY: u16 = 41;
    pub const EARLY_DATA: u16 = 42;
    pub const SUPPORTED_VERSIONS: u16 = 43;
    pub const COOKIE: u16 = 44;
    pub const PSK_KEY_EXCHANGE_MODES: u16 = 45;
    pub const SIGNATURE_ALGORITHMS_CERT: u16 = 50;
    pub const KEY_SHARE: u16 = 51;
    /// RFC 9001 section 8.2.
    pub const QUIC_TRANSPORT_PARAMETERS: u16 = 57;
}

/// The mode of `psk_key_exchange_modes` with a PSK and a fresh key exchange (section 4.3.9): the only one used here.
pub const PSK_DHE_KE: u8 = 1;
/// The shortest binder: the hash with the shortest output has 32 bytes.
const MIN_BINDER_LEN: usize = 32;

/// One extension: its type and the bytes of its `extension_data`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Extension<'a> {
    pub kind: u16,
    pub data: &'a [u8],
}

/// A set of `u16` values: 65,536 bits.
struct Seen {
    bits: [u64; 1024],
}

impl Seen {
    fn new() -> Seen {
        Seen { bits: [0; 1024] }
    }

    /// Puts `value` in; true if it was not there before.
    fn insert(&mut self, value: u16) -> bool {
        let word = (value >> 6) as usize;
        let bit = 1u64 << (value & 63);
        let new = self.bits[word] & bit == 0;
        self.bits[word] |= bit;
        new
    }
}

/// True if no value of the list is there twice.
fn all_different(list: &U16s<'_>) -> bool {
    let mut seen = Seen::new();
    list.iter().all(|v| seen.insert(v))
}

/// An extension list that has been checked as a whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Extensions<'a> {
    bytes: &'a [u8],
}

impl<'a> Extensions<'a> {
    /// Checks the entries of a list, given the bytes after its length field.
    pub fn parse(bytes: &'a [u8]) -> Result<Extensions<'a>> {
        let mut seen = Seen::new();
        let mut r = Reader::new(bytes);
        while !r.is_empty() {
            let kind = r.u16()?;
            r.vec16()?;
            if !seen.insert(kind) {
                return Err(Error::illegal("an extension appears twice"));
            }
        }
        Ok(Extensions { bytes })
    }

    /// Reads the list at the reader's position: `uint16` length, entries.
    pub fn read(r: &mut Reader<'a>) -> Result<Extensions<'a>> {
        Extensions::parse(r.vec16()?)
    }

    /// The entries as they were on the wire, without the length field.
    pub fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// The entries in the order that they were sent.
    pub fn iter(&self) -> ExtensionIter<'a> {
        ExtensionIter { r: Reader::new(self.bytes) }
    }

    /// The data of the extension of a type, if it is there.
    pub fn get(&self, kind: u16) -> Option<&'a [u8]> {
        self.iter().find(|e| e.kind == kind).map(|e| e.data)
    }
}

/// Walks a checked list. It ends if the bytes run out, which for a list made
/// by `Extensions::parse` is only at the end.
pub struct ExtensionIter<'a> {
    r: Reader<'a>,
}

impl<'a> Iterator for ExtensionIter<'a> {
    type Item = Extension<'a>;

    fn next(&mut self) -> Option<Extension<'a>> {
        if self.r.is_empty() {
            return None;
        }
        let kind = self.r.u16().ok()?;
        let data = self.r.vec16().ok()?;
        Some(Extension { kind, data })
    }
}

/// Writes a list with its length field. `illegal_parameter` if a type is there
/// twice, `internal_error` if the entries together take 2^16 bytes or more.
pub fn write_extensions(w: &mut Writer, list: &[Extension<'_>]) -> Result<()> {
    let mut seen = Seen::new();
    w.vec(2, 0, |w| {
        for e in list {
            if !seen.insert(e.kind) {
                return Err(Error::illegal("an extension is listed twice"));
            }
            w.u16(e.kind);
            w.vec(2, 0, |w| {
                w.bytes(e.data);
                Ok(())
            })?;
        }
        Ok(())
    })
}

// ---------------------------------------------------------------------------
// supported_versions (section 4.3.1)

/// The ClientHello form: `ProtocolVersion versions<2..254>`.
pub fn parse_supported_versions(data: &[u8]) -> Result<U16s<'_>> {
    let mut r = Reader::new(data);
    let list = r.vec8()?;
    r.finish()?;
    check_u16_list(list, 2, "supported_versions is not a list of 1 to 127 versions")?;
    U16s::new(list)
}

pub fn write_supported_versions(versions: &[u16]) -> Result<Vec<u8>> {
    let mut w = Writer::new();
    w.vec(1, 2, |w| {
        for v in versions {
            w.u16(*v);
        }
        Ok(())
    })?;
    Ok(w.finish())
}

/// The ServerHello and HelloRetryRequest form: one `ProtocolVersion`.
pub fn parse_selected_version(data: &[u8]) -> Result<u16> {
    let mut r = Reader::new(data);
    let v = r.u16()?;
    r.finish()?;
    Ok(v)
}

// ---------------------------------------------------------------------------
// supported_groups (section 4.3.7) and signature_algorithms (section 4.3.3)

/// `NamedGroup named_group_list<2..2^16-1>`. A group twice is
/// `illegal_parameter` (section 4.3.7 allows the recipient to refuse it).
pub fn parse_supported_groups(data: &[u8]) -> Result<U16s<'_>> {
    let mut r = Reader::new(data);
    let list = r.vec16()?;
    r.finish()?;
    check_u16_list(list, 2, "supported_groups is empty or has an odd length")?;
    let list = U16s::new(list)?;
    if !all_different(&list) {
        return Err(Error::illegal("a group is listed twice in supported_groups"));
    }
    Ok(list)
}

/// `SignatureScheme supported_signature_algorithms<2..2^16-2>`.
pub fn parse_signature_algorithms(data: &[u8]) -> Result<U16s<'_>> {
    let mut r = Reader::new(data);
    let list = r.vec16()?;
    r.finish()?;
    check_u16_list(list, 2, "signature_algorithms is empty or has an odd length")?;
    U16s::new(list)
}

/// Writes a `u16` list with a two-byte length and at least one entry: the form
/// of `supported_groups` and `signature_algorithms`.
pub fn write_u16_list(values: &[u16]) -> Result<Vec<u8>> {
    let mut w = Writer::new();
    w.vec(2, 2, |w| {
        for v in values {
            w.u16(*v);
        }
        Ok(())
    })?;
    Ok(w.finish())
}

// ---------------------------------------------------------------------------
// key_share (section 4.3.8)

/// One `KeyShareEntry`: a group and its public value (1 byte or more).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyShareEntry<'a> {
    pub group: u16,
    pub key_exchange: &'a [u8],
}

/// The entries of a `KeyShareClientHello`, checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyShares<'a> {
    bytes: &'a [u8],
}

impl<'a> KeyShares<'a> {
    /// `KeyShareEntry client_shares<0..2^16-1>`; the list may be empty.
    pub fn parse(data: &'a [u8]) -> Result<KeyShares<'a>> {
        let mut r = Reader::new(data);
        let list = r.vec16()?;
        r.finish()?;
        let mut entries = Reader::new(list);
        while !entries.is_empty() {
            entries.u16()?;
            if entries.vec16()?.is_empty() {
                return Err(Error::decode("a key share is empty"));
            }
        }
        Ok(KeyShares { bytes: list })
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = KeyShareEntry<'a>> + 'a {
        let mut r = Reader::new(self.bytes);
        std::iter::from_fn(move || {
            if r.is_empty() {
                return None;
            }
            let group = r.u16().ok()?;
            let key_exchange = r.vec16().ok()?;
            Some(KeyShareEntry { group, key_exchange })
        })
    }

    /// The first entry for a group.
    pub fn find(&self, group: u16) -> Option<KeyShareEntry<'a>> {
        self.iter().find(|e| e.group == group)
    }
}

/// The ClientHello form, with a two-byte length.
pub fn write_key_share_client(entries: &[KeyShareEntry<'_>]) -> Result<Vec<u8>> {
    let mut w = Writer::new();
    w.vec(2, 0, |w| {
        for e in entries {
            write_entry(w, e)?;
        }
        Ok(())
    })?;
    Ok(w.finish())
}

fn write_entry(w: &mut Writer, e: &KeyShareEntry<'_>) -> Result<()> {
    w.u16(e.group);
    w.vec(2, 1, |w| {
        w.bytes(e.key_exchange);
        Ok(())
    })
}

/// The ServerHello form: one entry, with no list around it.
pub fn write_key_share_server(entry: &KeyShareEntry<'_>) -> Result<Vec<u8>> {
    let mut w = Writer::new();
    write_entry(&mut w, entry)?;
    Ok(w.finish())
}

/// The ServerHello form, read.
pub fn parse_key_share_server(data: &[u8]) -> Result<KeyShareEntry<'_>> {
    let mut r = Reader::new(data);
    let group = r.u16()?;
    let key_exchange = r.vec16()?;
    r.finish()?;
    if key_exchange.is_empty() {
        return Err(Error::decode("a key share is empty"));
    }
    Ok(KeyShareEntry { group, key_exchange })
}

/// The HelloRetryRequest form: the selected group alone.
pub fn write_key_share_retry(group: u16) -> Vec<u8> {
    group.to_be_bytes().to_vec()
}

/// The HelloRetryRequest form, read.
pub fn parse_key_share_retry(data: &[u8]) -> Result<u16> {
    parse_selected_version(data)
}

// ---------------------------------------------------------------------------
// server_name (RFC 6066 section 3)

const HOST_NAME: u8 = 0;

/// True for a host name in the form that this crate accepts, see the table in
/// the module doc.
fn valid_host_name(name: &[u8]) -> bool {
    if name.is_empty() || name.len() > 253 {
        return false;
    }
    if !name.iter().all(|&b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.' || b == b'_') {
        return false;
    }
    // an IPv4 literal (or its short forms) is not a name (RFC 6066 section 3)
    if name.iter().all(|&b| b.is_ascii_digit() || b == b'.') && name.contains(&b'.') {
        return false;
    }
    name.split(|&b| b == b'.').all(|label| !label.is_empty() && label.len() <= 63)
}

/// `ServerNameList server_name_list<1..2^16-1>` with one `host_name`. The
/// name is returned as text (it is ASCII, which is checked).
pub fn parse_server_name(data: &[u8]) -> Result<&str> {
    let mut r = Reader::new(data);
    let list = r.vec16()?;
    r.finish()?;
    let mut entries = Reader::new(list);
    let name_type = entries.u8()?;
    if name_type != HOST_NAME {
        return Err(Error::illegal("a server name of a type other than host_name"));
    }
    let name = entries.vec16()?;
    entries.finish().map_err(|_| Error::illegal("more than one server name"))?;
    if name.is_empty() {
        return Err(Error::decode("an empty server name"));
    }
    if !valid_host_name(name) {
        return Err(Error::illegal("a server name that is not a host name"));
    }
    std::str::from_utf8(name).map_err(|_| Error::illegal("a server name that is not ASCII"))
}

/// The ClientHello form: one `host_name`. `illegal_parameter` if the name is
/// not one that `parse_server_name` accepts.
pub fn write_server_name(host: &str) -> Result<Vec<u8>> {
    if !valid_host_name(host.as_bytes()) {
        return Err(Error::illegal("a server name that is not a host name"));
    }
    let mut w = Writer::new();
    w.vec(2, 1, |w| {
        w.u8(HOST_NAME);
        w.vec(2, 1, |w| {
            w.bytes(host.as_bytes());
            Ok(())
        })
    })?;
    Ok(w.finish())
}

// ---------------------------------------------------------------------------
// application_layer_protocol_negotiation (RFC 7301 section 3.1)

/// The names of a `ProtocolNameList`, checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Protocols<'a> {
    bytes: &'a [u8],
}

impl<'a> Protocols<'a> {
    /// `ProtocolName protocol_name_list<2..2^16-1>`, each name `<1..2^8-1>`.
    pub fn parse(data: &'a [u8]) -> Result<Protocols<'a>> {
        let mut r = Reader::new(data);
        let list = r.vec16()?;
        r.finish()?;
        if list.len() < 2 {
            return Err(Error::decode("the protocol list is empty"));
        }
        let mut names = Reader::new(list);
        while !names.is_empty() {
            if names.vec8()?.is_empty() {
                return Err(Error::decode("an empty protocol name"));
            }
        }
        Ok(Protocols { bytes: list })
    }

    pub fn iter(&self) -> impl Iterator<Item = &'a [u8]> + 'a {
        let mut r = Reader::new(self.bytes);
        std::iter::from_fn(move || {
            if r.is_empty() {
                return None;
            }
            r.vec8().ok()
        })
    }

    pub fn contains(&self, name: &[u8]) -> bool {
        self.iter().any(|n| n == name)
    }
}

/// The ClientHello form: a list of names, none empty.
pub fn write_alpn(names: &[&[u8]]) -> Result<Vec<u8>> {
    let mut w = Writer::new();
    w.vec(2, 2, |w| {
        for name in names {
            w.vec(1, 1, |w| {
                w.bytes(name);
                Ok(())
            })?;
        }
        Ok(())
    })?;
    Ok(w.finish())
}

/// The server's answer, in EncryptedExtensions: a list of exactly one name
/// (RFC 7301 section 3.1).
pub fn write_alpn_selected(name: &[u8]) -> Result<Vec<u8>> {
    write_alpn(&[name])
}

/// The server's answer, read: exactly one name.
pub fn parse_alpn_selected(data: &[u8]) -> Result<&[u8]> {
    let protocols = Protocols::parse(data)?;
    let mut names = protocols.iter();
    match (names.next(), names.next()) {
        (Some(name), None) => Ok(name),
        _ => Err(Error::illegal("the server's protocol list has not exactly one name")),
    }
}

// ---------------------------------------------------------------------------
// cookie (section 4.3.2)

/// `opaque cookie<1..2^16-1>`.
pub fn parse_cookie(data: &[u8]) -> Result<&[u8]> {
    let mut r = Reader::new(data);
    let cookie = r.vec16()?;
    r.finish()?;
    if cookie.is_empty() {
        return Err(Error::decode("an empty cookie"));
    }
    Ok(cookie)
}

pub fn write_cookie(cookie: &[u8]) -> Result<Vec<u8>> {
    let mut w = Writer::new();
    w.vec(2, 1, |w| {
        w.bytes(cookie);
        Ok(())
    })?;
    Ok(w.finish())
}

// ---------------------------------------------------------------------------
// psk_key_exchange_modes (section 4.3.9) and pre_shared_key (section 4.3.11)

/// `PskKeyExchangeMode ke_modes<1..255>`: the modes, one byte each.
pub fn parse_psk_modes(data: &[u8]) -> Result<&[u8]> {
    let mut r = Reader::new(data);
    let modes = r.vec8()?;
    r.finish()?;
    if modes.is_empty() {
        return Err(Error::decode("psk_key_exchange_modes is empty"));
    }
    Ok(modes)
}

pub fn write_psk_modes(modes: &[u8]) -> Result<Vec<u8>> {
    let mut w = Writer::new();
    w.vec(1, 1, |w| {
        w.bytes(modes);
        Ok(())
    })?;
    Ok(w.finish())
}

/// One `PskIdentity` with its binder: what a client says of one PSK that it offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PskOffer<'a> {
    /// The ticket, for a PSK that came with one.
    pub identity: &'a [u8],
    pub obfuscated_ticket_age: u32,
    pub binder: &'a [u8],
}

/// The ClientHello form of `pre_shared_key`, `OfferedPsks`, checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OfferedPsks<'a> {
    identities: &'a [u8],
    binders: &'a [u8],
}

impl<'a> OfferedPsks<'a> {
    /// `PskIdentity identities<7..2^16-1>; PskBinderEntry binders<33..2^16-1>`. That there is a binder for each identity is
    /// a rule about values (`illegal_parameter`), the rest is syntax.
    pub fn parse(data: &'a [u8]) -> Result<OfferedPsks<'a>> {
        let mut r = Reader::new(data);
        let identities = r.vec16()?;
        let binders = r.vec16()?;
        r.finish()?;
        if identities.is_empty() || binders.is_empty() {
            return Err(Error::decode("pre_shared_key with no identity or no binder"));
        }
        let (mut each, mut offered) = (Reader::new(identities), 0usize);
        while !each.is_empty() {
            if each.vec16()?.is_empty() {
                return Err(Error::decode("an empty PSK identity"));
            }
            each.u32()?;
            offered += 1;
        }
        let (mut each, mut bound) = (Reader::new(binders), 0usize);
        while !each.is_empty() {
            if each.vec8()?.len() < MIN_BINDER_LEN {
                return Err(Error::decode("a PSK binder of less than 32 bytes"));
            }
            bound += 1;
        }
        if offered != bound {
            return Err(Error::illegal("not one PSK binder for each identity"));
        }
        Ok(OfferedPsks { identities, binders })
    }

    /// The PSKs in the order that the client prefers them.
    pub fn iter(&self) -> impl Iterator<Item = PskOffer<'a>> + 'a {
        let (mut identities, mut binders) = (Reader::new(self.identities), Reader::new(self.binders));
        std::iter::from_fn(move || {
            if identities.is_empty() {
                return None;
            }
            let identity = identities.vec16().ok()?;
            let obfuscated_ticket_age = identities.u32().ok()?;
            Some(PskOffer { identity, obfuscated_ticket_age, binder: binders.vec8().ok()? })
        })
    }

    /// How many bytes the list of binders takes with its length field. They are the last bytes of the hello, and what is
    /// before them is what a binder covers (section 4.3.11.2).
    pub fn binders_len(&self) -> usize {
        2 + self.binders.len()
    }
}

/// The ClientHello form of `pre_shared_key`.
pub fn write_offered_psks(offers: &[PskOffer<'_>]) -> Result<Vec<u8>> {
    let mut w = Writer::new();
    w.vec(2, 7, |w| {
        for offer in offers {
            w.vec(2, 1, |w| {
                w.bytes(offer.identity);
                Ok(())
            })?;
            w.u32(offer.obfuscated_ticket_age);
        }
        Ok(())
    })?;
    w.vec(2, 1 + MIN_BINDER_LEN, |w| {
        for offer in offers {
            w.vec(1, MIN_BINDER_LEN, |w| {
                w.bytes(offer.binder);
                Ok(())
            })?;
        }
        Ok(())
    })?;
    Ok(w.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AlertDescription as A;

    #[test]
    fn the_extension_types_are_those_of_the_iana_registry() {
        let all = [
            (types::SERVER_NAME, 0), (types::SUPPORTED_GROUPS, 10), (types::SIGNATURE_ALGORITHMS, 13),
            (types::ALPN, 16), (types::PRE_SHARED_KEY, 41), (types::EARLY_DATA, 42),
            (types::SUPPORTED_VERSIONS, 43), (types::COOKIE, 44), (types::PSK_KEY_EXCHANGE_MODES, 45),
            (types::SIGNATURE_ALGORITHMS_CERT, 50), (types::KEY_SHARE, 51),
        ];
        for (got, want) in all {
            assert_eq!(got, want);
        }
    }

    fn ext(kind: u16, data: &[u8]) -> Vec<u8> {
        let mut v = kind.to_be_bytes().to_vec();
        v.extend_from_slice(&(data.len() as u16).to_be_bytes());
        v.extend_from_slice(data);
        v
    }

    #[test]
    fn a_list_is_walked_in_order_and_unknown_types_are_kept() {
        let mut bytes = ext(0xfafa, &[1, 2]);
        bytes.extend(ext(43, &[]));
        bytes.extend(ext(1, &[9; 300]));
        let list = Extensions::parse(&bytes).unwrap();
        let kinds: Vec<u16> = list.iter().map(|e| e.kind).collect();
        assert_eq!(kinds, [0xfafa, 43, 1]);
        assert_eq!(list.get(0xfafa).unwrap(), [1, 2]);
        assert_eq!(list.get(43).unwrap(), []);
        assert_eq!(list.get(1).unwrap().len(), 300);
        assert_eq!(list.get(2), None);
        assert!(Extensions::parse(&[]).unwrap().is_empty());
    }

    #[test]
    fn an_extension_cut_off_or_left_over_is_refused() {
        let good = ext(10, &[0, 2, 0, 29]);
        for cut in 1..good.len() {
            let e = Extensions::parse(&good[..cut]).unwrap_err();
            assert_eq!(e.alert(), A::DecodeError, "cut at {cut}");
        }
        // a length that says more than is there
        assert!(Extensions::parse(&[0, 10, 0, 5, 0]).is_err());
        // the largest length with nothing behind it
        assert!(Extensions::parse(&[0, 10, 0xff, 0xff]).is_err());
    }

    #[test]
    fn an_extension_type_twice_is_refused_even_far_apart() {
        let mut bytes = ext(10, &[]);
        bytes.extend(ext(11, &[]));
        bytes.extend(ext(10, &[1]));
        assert_eq!(Extensions::parse(&bytes).unwrap_err().alert(), A::IllegalParameter);
        // the same type with different data is still twice
        assert!(Extensions::parse(&[ext(0, &[1]), ext(0, &[2])].concat()).is_err());
        // the first and the last type of the range
        let mut seen = Vec::new();
        for kind in [0u16, 63, 64, 65535, 32768] {
            seen.extend(ext(kind, &[]));
        }
        assert_eq!(Extensions::parse(&seen).unwrap().iter().count(), 5);
        seen.extend(ext(65535, &[]));
        assert!(Extensions::parse(&seen).is_err());
    }

    #[test]
    fn a_list_is_written_with_its_length_and_never_with_a_type_twice() {
        let mut w = Writer::new();
        write_extensions(&mut w, &[Extension { kind: 43, data: &[3, 4] }, Extension { kind: 1, data: &[] }]).unwrap();
        assert_eq!(w.finish(), [0, 10, 0, 43, 0, 2, 3, 4, 0, 1, 0, 0]);
        let mut w = Writer::new();
        let twice = write_extensions(&mut w, &[Extension { kind: 5, data: &[] }, Extension { kind: 5, data: &[1] }]);
        assert_eq!(twice.unwrap_err().alert(), A::IllegalParameter);
        // an entry's data is at most 2^16 - 1 bytes, and the whole list too
        let big = vec![0u8; 65535];
        let mut w = Writer::new();
        assert!(write_extensions(&mut w, &[Extension { kind: 5, data: &big }]).is_err());
        let mut w = Writer::new();
        assert!(write_extensions(&mut w, &[Extension { kind: 5, data: &big[..65531] }]).is_ok());
        let mut w = Writer::new();
        assert!(write_extensions(&mut w, &[Extension { kind: 5, data: &big[..65532] }]).is_err());
    }

    #[test]
    fn supported_versions_is_one_to_127_versions() {
        let data = write_supported_versions(&[0x0304]).unwrap();
        assert_eq!(data, [2, 3, 4]);
        assert_eq!(parse_supported_versions(&data).unwrap().iter().collect::<Vec<_>>(), [0x0304]);
        let all: Vec<u16> = (0..127).collect();
        let data = write_supported_versions(&all).unwrap();
        assert_eq!(data[0], 254);
        assert_eq!(parse_supported_versions(&data).unwrap().len(), 127);
        assert!(write_supported_versions(&(0..128).collect::<Vec<u16>>()).is_err());
        assert!(write_supported_versions(&[]).is_err());
        for bad in [&[][..], &[0], &[1, 3], &[3, 3, 4, 3], &[2, 3, 4, 0], &[4, 3, 4]] {
            assert_eq!(parse_supported_versions(bad).unwrap_err().alert(), A::DecodeError, "{bad:?}");
        }
    }

    #[test]
    fn the_selected_version_is_two_bytes_and_nothing_else() {
        assert_eq!(parse_selected_version(&[3, 4]).unwrap(), 0x0304);
        for bad in [&[][..], &[3], &[3, 4, 0]] {
            assert!(parse_selected_version(bad).is_err());
        }
    }

    #[test]
    fn supported_groups_is_a_list_with_no_group_twice() {
        let data = write_u16_list(&[0x001d, 0x0017]).unwrap();
        assert_eq!(data, [0, 4, 0, 0x1d, 0, 0x17]);
        assert_eq!(parse_supported_groups(&data).unwrap().iter().collect::<Vec<_>>(), [0x1d, 0x17]);
        for bad in [&[][..], &[0, 0], &[0, 1, 0], &[0, 3, 0, 1, 2], &[0, 2, 0, 1, 0]] {
            assert_eq!(parse_supported_groups(bad).unwrap_err().alert(), A::DecodeError, "{bad:?}");
        }
        let twice = parse_supported_groups(&[0, 6, 0, 29, 0, 23, 0, 29]).unwrap_err();
        assert_eq!(twice.alert(), A::IllegalParameter);
        // the largest list has 32,767 groups, all different, and is read fast
        let many: Vec<u16> = (0..32767).collect();
        let data = write_u16_list(&many).unwrap();
        assert_eq!(parse_supported_groups(&data).unwrap().len(), 32767);
        let mut dup = many.clone();
        dup[32766] = 0;
        assert!(parse_supported_groups(&write_u16_list(&dup).unwrap()).is_err());
        assert!(write_u16_list(&[]).is_err());
        assert!(write_u16_list(&vec![1; 32768]).is_err());
    }

    #[test]
    fn signature_algorithms_may_repeat_but_not_be_empty_or_odd() {
        assert_eq!(parse_signature_algorithms(&[0, 4, 4, 3, 4, 3]).unwrap().len(), 2);
        for bad in [&[][..], &[0, 0], &[0, 1, 4], &[0, 2, 4], &[0, 2, 4, 3, 0]] {
            assert!(parse_signature_algorithms(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn key_shares_are_entries_of_a_group_and_a_nonempty_value() {
        let a = [7u8; 32];
        let b = [8u8; 65];
        let entries = [KeyShareEntry { group: 29, key_exchange: &a }, KeyShareEntry { group: 23, key_exchange: &b }];
        let data = write_key_share_client(&entries).unwrap();
        assert_eq!(data.len(), 2 + 4 + 32 + 4 + 65);
        let parsed = KeyShares::parse(&data).unwrap();
        assert_eq!(parsed.iter().collect::<Vec<_>>(), entries);
        assert_eq!(parsed.find(23).unwrap().key_exchange, &b[..]);
        assert!(parsed.find(24).is_none());
        // an empty list is allowed (section 4.3.8: it asks for a HelloRetryRequest)
        let empty = write_key_share_client(&[]).unwrap();
        assert_eq!(empty, [0, 0]);
        assert!(KeyShares::parse(&empty).unwrap().is_empty());
        // an entry with an empty value is not
        assert_eq!(KeyShares::parse(&[0, 4, 0, 29, 0, 0]).unwrap_err().alert(), A::DecodeError);
        assert!(write_key_share_client(&[KeyShareEntry { group: 1, key_exchange: &[] }]).is_err());
        // an entry cut off, a list too long for its bytes, trailing bytes
        for cut in 1..data.len() {
            assert!(KeyShares::parse(&data[..cut]).is_err(), "cut at {cut}");
        }
        let mut longer = data.clone();
        longer.push(0);
        assert!(KeyShares::parse(&longer).is_err());
        // an entry inside a list that is shorter than the entry
        assert!(KeyShares::parse(&[0, 3, 0, 29, 0, 1, 1]).is_err());
    }

    #[test]
    fn the_server_and_retry_key_shares_are_read_and_written() {
        let key = [3u8; 32];
        let data = write_key_share_server(&KeyShareEntry { group: 29, key_exchange: &key }).unwrap();
        assert_eq!(&data[..4], [0, 29, 0, 32]);
        assert_eq!(parse_key_share_server(&data).unwrap().key_exchange, &key[..]);
        assert!(parse_key_share_server(&[0, 29, 0, 0]).is_err());
        assert!(parse_key_share_server(&[0, 29, 0, 1]).is_err());
        let mut longer = data.clone();
        longer.push(0);
        assert!(parse_key_share_server(&longer).is_err());
        assert_eq!(write_key_share_retry(23), [0, 23]);
        assert_eq!(parse_key_share_retry(&[0, 23]).unwrap(), 23);
        assert!(parse_key_share_retry(&[0, 23, 0]).is_err());
    }

    fn name_list(entries: &[(u8, &[u8])]) -> Vec<u8> {
        let mut list = Vec::new();
        for (ty, name) in entries {
            list.push(*ty);
            list.extend_from_slice(&(name.len() as u16).to_be_bytes());
            list.extend_from_slice(name);
        }
        let mut out = (list.len() as u16).to_be_bytes().to_vec();
        out.extend(list);
        out
    }

    #[test]
    fn a_server_name_is_one_host_name() {
        let data = write_server_name("example.com").unwrap();
        assert_eq!(data, name_list(&[(0, b"example.com")]));
        assert_eq!(parse_server_name(&data).unwrap(), "example.com");
        for good in ["a", "localhost", "a-b.c_d.example", "XN--BCHER-KVA.example", "1.example", "123"] {
            assert_eq!(parse_server_name(&write_server_name(good).unwrap()).unwrap(), good);
        }
    }

    #[test]
    fn a_server_name_that_is_not_a_host_name_is_refused() {
        let long_label = "a".repeat(64);
        let max_name = format!("{0}.{0}.{0}.{1}", "a".repeat(63), "a".repeat(61));
        assert_eq!(max_name.len(), 253);
        assert!(write_server_name(&max_name).is_ok());
        assert!(write_server_name(&format!("{max_name}a")).is_err());
        for bad in [
            "", ".", "a.", ".a", "a..b", "127.0.0.1", "1.2", "[::1]", "::1", "a b", "a/b", "a\0b", "bücher.example",
            &long_label,
        ] {
            assert!(write_server_name(bad).is_err(), "{bad:?}");
            let e = parse_server_name(&name_list(&[(0, bad.as_bytes())])).unwrap_err();
            assert!(matches!(e.alert(), A::IllegalParameter | A::DecodeError), "{bad:?}");
        }
        // an empty name is a syntax fault, not a value fault
        assert_eq!(parse_server_name(&name_list(&[(0, b"")])).unwrap_err().alert(), A::DecodeError);
    }

    #[test]
    fn a_server_name_list_has_one_entry_of_type_host_name() {
        for list in [
            name_list(&[(0, b"a.com"), (0, b"b.com")]),
            name_list(&[(0, b"a.com"), (1, b"x")]),
            name_list(&[(1, b"x")]),
            name_list(&[(255, b"a.com")]),
        ] {
            assert_eq!(parse_server_name(&list).unwrap_err().alert(), A::IllegalParameter, "{list:?}");
        }
        // an empty list, an entry cut off, a name longer than its list, bytes after the list
        for bad in [vec![0, 0], vec![0, 1, 0], vec![0, 3, 0, 0, 5, 1], vec![0, 5, 0, 0, 2, 97], vec![]] {
            assert_eq!(parse_server_name(&bad).unwrap_err().alert(), A::DecodeError, "{bad:?}");
        }
        let mut longer = name_list(&[(0, b"a.com")]);
        longer.push(0);
        assert!(parse_server_name(&longer).is_err());
    }

    #[test]
    fn alpn_is_a_list_of_names_of_one_to_255_bytes() {
        let data = write_alpn(&[b"h2", b"http/1.1"]).unwrap();
        assert_eq!(data, [0, 12, 2, b'h', b'2', 8, b'h', b't', b't', b'p', b'/', b'1', b'.', b'1']);
        let p = Protocols::parse(&data).unwrap();
        assert_eq!(p.iter().collect::<Vec<_>>(), [&b"h2"[..], &b"http/1.1"[..]]);
        assert!(p.contains(b"h2") && !p.contains(b"h3"));
        // the shortest list: one name of one byte
        let one = write_alpn(&[b"x"]).unwrap();
        assert_eq!(one, [0, 2, 1, b'x']);
        assert_eq!(Protocols::parse(&one).unwrap().iter().collect::<Vec<_>>(), [&b"x"[..]]);
        let longest = vec![b'x'; 255];
        let data = write_alpn(&[&longest]).unwrap();
        assert_eq!(Protocols::parse(&data).unwrap().iter().next().unwrap().len(), 255);
        assert!(write_alpn(&[&vec![b'x'; 256]]).is_err());
        assert!(write_alpn(&[b""]).is_err());
        assert!(write_alpn(&[]).is_err());
        let bads: [&[u8]; 7] =
            [&[], &[0, 0], &[0, 1, 0], &[0, 2, 0, 0], &[0, 3, 3, 104, 50], &[0, 2, 5, 1], &[0, 3, 1, 104, 9]];
        for bad in bads {
            assert!(Protocols::parse(bad).is_err(), "{bad:?}");
        }
        let mut longer = data.clone();
        longer.push(0);
        assert!(Protocols::parse(&longer).is_err());
    }

    #[test]
    fn the_servers_alpn_answer_is_exactly_one_name() {
        let data = write_alpn_selected(b"h2").unwrap();
        assert_eq!(data, [0, 3, 2, b'h', b'2']);
        assert_eq!(parse_alpn_selected(&data).unwrap(), b"h2");
        let two = write_alpn(&[b"h2", b"x"]).unwrap();
        assert_eq!(parse_alpn_selected(&two).unwrap_err().alert(), A::IllegalParameter);
    }

    #[test]
    fn a_cookie_is_one_byte_or_more() {
        assert_eq!(write_cookie(&[1, 2, 3]).unwrap(), [0, 3, 1, 2, 3]);
        assert_eq!(parse_cookie(&[0, 3, 1, 2, 3]).unwrap(), [1, 2, 3]);
        assert!(write_cookie(&[]).is_err());
        assert!(write_cookie(&vec![0; 65535]).is_ok());
        assert!(write_cookie(&vec![0; 65536]).is_err());
        for bad in [&[][..], &[0, 0], &[0, 1], &[0, 1, 5, 6], &[0, 2, 5]] {
            assert!(parse_cookie(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_psk_modes_are_one_byte_or_more() {
        assert_eq!(write_psk_modes(&[PSK_DHE_KE]).unwrap(), [1, 1]);
        assert_eq!(parse_psk_modes(&[2, 0, 1]).unwrap(), [0, 1]);
        for bad in [&[][..], &[0], &[2, 1], &[1, 1, 0]] {
            assert_eq!(parse_psk_modes(bad).unwrap_err().alert(), A::DecodeError, "{bad:?}");
        }
        assert!(write_psk_modes(&[]).is_err());
        assert!(write_psk_modes(&[1; 256]).is_err());
    }

    #[test]
    fn offered_psks_are_pairs_of_an_identity_and_a_binder() {
        let (long, short) = ([8u8; 48], [9u8; 32]);
        let offers = [
            PskOffer { identity: b"first", obfuscated_ticket_age: 0x01020304, binder: &long },
            PskOffer { identity: b"x", obfuscated_ticket_age: u32::MAX, binder: &short },
        ];
        let data = write_offered_psks(&offers).unwrap();
        assert_eq!(data[..13], [0, 18, 0, 5, b'f', b'i', b'r', b's', b't', 1, 2, 3, 4]);
        assert_eq!(data[13..20], [0, 1, b'x', 255, 255, 255, 255]);
        assert_eq!(data[20..23], [0, 49 + 33, 48]);
        let parsed = OfferedPsks::parse(&data).unwrap();
        assert_eq!(parsed.iter().collect::<Vec<_>>(), offers);
        assert_eq!(parsed.binders_len(), 2 + 49 + 33);
        assert_eq!(data.len() - parsed.binders_len(), 20);
        for cut in 0..data.len() {
            assert_eq!(OfferedPsks::parse(&data[..cut]).unwrap_err().alert(), A::DecodeError, "cut at {cut}");
        }
        let mut longer = data.clone();
        longer.push(0);
        assert_eq!(OfferedPsks::parse(&longer).unwrap_err().alert(), A::DecodeError);
    }

    #[test]
    fn a_bad_list_of_psks_is_refused() {
        let build = |identities: &[u8], binders: &[u8]| {
            let mut out = (identities.len() as u16).to_be_bytes().to_vec();
            out.extend(identities);
            out.extend((binders.len() as u16).to_be_bytes());
            out.extend(binders);
            out
        };
        let one = [0, 1, 7, 0, 0, 0, 0];
        let binder = [&[32u8][..], &[5; 32]].concat();
        assert!(OfferedPsks::parse(&build(&one, &binder)).is_ok());
        let alert = |identities: &[u8], binders: &[u8]| OfferedPsks::parse(&build(identities, binders)).unwrap_err().alert();
        assert_eq!(alert(&[], &binder), A::DecodeError, "no identity");
        assert_eq!(alert(&one, &[]), A::DecodeError, "no binder");
        assert_eq!(alert(&[0, 0, 0, 0, 0, 0], &binder), A::DecodeError, "an empty identity");
        assert_eq!(alert(&one[..6], &binder), A::DecodeError, "an age that is cut off");
        assert_eq!(alert(&one, &[&[31u8][..], &[5; 31]].concat()), A::DecodeError, "a short binder");
        let twice = |bytes: &[u8]| [bytes, bytes].concat();
        assert_eq!(alert(&twice(&one), &binder), A::IllegalParameter, "a binder is missing");
        assert_eq!(alert(&one, &twice(&binder)), A::IllegalParameter, "a binder too many");
        let offer = |identity, binder| write_offered_psks(&[PskOffer { identity, obfuscated_ticket_age: 0, binder }]);
        assert!(write_offered_psks(&[]).is_err());
        assert!(offer(b"", &[5; 32]).is_err());
        assert!(offer(b"x", &[5; 31]).is_err());
        assert!(offer(b"x", &[5; 256]).is_err());
    }
}
