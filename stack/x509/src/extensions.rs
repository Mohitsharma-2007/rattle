//! The extensions that a client needs, read strictly; the rest are skipped.
//!
//! # Which extensions
//!
//! | Extension | RFC 5280 | Read as |
//! |---|---|---|
//! | basicConstraints | 4.2.1.9 | [`BasicConstraints`] |
//! | keyUsage | 4.2.1.3 | [`KeyUsage`] |
//! | extKeyUsage | 4.2.1.12 | [`ExtendedKeyUsage`] |
//! | subjectAltName | 4.2.1.6 | a list of [`GeneralName`] |
//! | nameConstraints | 4.2.1.10 | [`NameConstraints`] |
//! | authorityKeyIdentifier, subjectKeyIdentifier | 4.2.1.1, 4.2.1.2 | the key identifier bytes |
//!
//! Every other extension is skipped without a look at its value, **unless it is
//! critical**: a critical extension that is not in the list above makes the
//! whole certificate fail with [`Error::UnknownCriticalExtension`] (RFC 5280
//! section 4.2: "a certificate-using system MUST reject the certificate if it
//! encounters a critical extension it does not recognize"). That is also what
//! keeps a precertificate (RFC 6962 section 3.1, whose "poison" extension is
//! critical) from being taken for a certificate. The extensions of policies,
//! policy mappings, policy constraints and inhibitAnyPolicy are recognized by no
//! one here, so a critical one is refused as well; on the public web they are
//! not critical.
//!
//! The two identifiers must not be critical (RFC 5280 4.2.1.1, 4.2.1.2 "MUST
//! mark this extension as non-critical"); a critical one is [`Error::BadExtension`].
//!
//! # Strict shapes
//!
//! Each value is a complete DER structure with nothing after it. A BOOLEAN with
//! its default value written out (`cA FALSE`, `critical FALSE`) is refused, as
//! DER says (X.690 11.5). A `pathLenConstraint` needs `cA` true (4.2.1.9). A
//! `keyUsage` has at least one bit, and, as a named bit list, no trailing zero
//! bits (X.690 11.2.2). A list (extended key usage, alternative names, name
//! constraints) is not empty (the RFC gives it `SIZE (1..MAX)`). A name
//! constraint has no `minimum` and no `maximum` (4.2.1.10: "MUST be zero" and
//! "MUST be absent"; this crate refuses the written-out zero, since DER omits
//! a default).

use crate::der::{self, context, context_primitive, tag, Reader, Tlv};
use crate::error::{Error, Result};
use crate::name::{GeneralName, Use};
use crate::oid;

/// Most extensions in one certificate. Real ones have around 10 to 15.
pub const MAX_EXTENSIONS: usize = 32;
/// Most names in one list (alternative names, or the subtrees of one kind).
pub const MAX_NAMES: usize = 1024;

/// `basicConstraints`: whether the key may sign certificates, and how far down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BasicConstraints {
    pub ca: bool,
    /// How many CA certificates may follow this one in a path (not counting the
    /// leaf). Present only if `ca`.
    pub path_len: Option<u32>,
}

/// `keyUsage`, as a set of bits. The bit numbers are those of RFC 5280 4.2.1.3.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyUsage(pub u16);

impl KeyUsage {
    fn bit(self, n: u16) -> bool {
        self.0 & (1 << n) != 0
    }
    pub fn digital_signature(self) -> bool {
        self.bit(0)
    }
    pub fn key_encipherment(self) -> bool {
        self.bit(2)
    }
    pub fn key_agreement(self) -> bool {
        self.bit(4)
    }
    pub fn key_cert_sign(self) -> bool {
        self.bit(5)
    }
    pub fn crl_sign(self) -> bool {
        self.bit(6)
    }
}

/// `extKeyUsage`: the purposes, as identifier bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtendedKeyUsage<'a> {
    pub purposes: Vec<&'a [u8]>,
}

impl ExtendedKeyUsage<'_> {
    /// `id-kp-serverAuth`, or `anyExtendedKeyUsage`.
    pub fn allows_server_auth(&self) -> bool {
        self.purposes.iter().any(|&p| p == oid::SERVER_AUTH || p == oid::ANY_EXTENDED_KEY_USAGE)
    }

    /// `id-kp-clientAuth`, or `anyExtendedKeyUsage`.
    pub fn allows_client_auth(&self) -> bool {
        self.purposes.iter().any(|&p| p == oid::CLIENT_AUTH || p == oid::ANY_EXTENDED_KEY_USAGE)
    }
}

/// `nameConstraints`: the names a CA may and may not issue for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameConstraints<'a> {
    pub permitted: Vec<GeneralName<'a>>,
    pub excluded: Vec<GeneralName<'a>>,
}

/// The extensions of one certificate.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Extensions<'a> {
    pub basic_constraints: Option<BasicConstraints>,
    pub key_usage: Option<KeyUsage>,
    pub ext_key_usage: Option<ExtendedKeyUsage<'a>>,
    pub subject_alt_name: Option<Vec<GeneralName<'a>>>,
    /// Whether the subject alternative name was marked critical.
    pub subject_alt_name_critical: bool,
    pub name_constraints: Option<NameConstraints<'a>>,
    /// Whether the name constraints were marked critical.
    pub name_constraints_critical: bool,
    /// The value of the `nameConstraints` extension as it is in the certificate (the DER of the
    /// `NameConstraints`), for a trust anchor to keep (`name_constraints_of_value` reads it again).
    pub name_constraints_value: Option<&'a [u8]>,
    pub authority_key_id: Option<&'a [u8]>,
    pub subject_key_id: Option<&'a [u8]>,
}

/// Reads the content of the `[3]` element: `SEQUENCE SIZE (1..MAX) OF Extension`.
pub fn parse<'a>(content: &'a [u8]) -> Result<Extensions<'a>> {
    let mut outer = Reader::new(content);
    let seq = outer.expect(tag::SEQUENCE)?;
    outer.finish()?;
    let mut list = Reader::new(seq.content);
    let mut seen: Vec<&[u8]> = Vec::new();
    let mut out = Extensions::default();
    while !list.is_empty() {
        if seen.len() == MAX_EXTENSIONS {
            return Err(Error::TooLarge);
        }
        let ext = list.expect(tag::SEQUENCE)?;
        let mut f = Reader::new(ext.content);
        let id = der::oid(f.expect(tag::OID)?.content)?;
        let critical = match f.optional(tag::BOOLEAN)? {
            // DER leaves out a BOOLEAN that has its default, FALSE.
            Some(b) => {
                if !der::boolean(b.content)? {
                    return Err(Error::BadBoolean);
                }
                true
            }
            None => false,
        };
        let value = f.expect(tag::OCTET_STRING)?.content;
        f.finish()?;
        if seen.contains(&id) {
            return Err(Error::DuplicateExtension);
        }
        seen.push(id);
        out.read_one(id, critical, value)?;
    }
    if seen.is_empty() {
        return Err(Error::BadExtension);
    }
    Ok(out)
}

impl<'a> Extensions<'a> {
    fn read_one(&mut self, id: &[u8], critical: bool, value: &'a [u8]) -> Result<()> {
        if id == oid::BASIC_CONSTRAINTS {
            self.basic_constraints = Some(basic_constraints(whole(value, tag::SEQUENCE)?.content)?);
        } else if id == oid::KEY_USAGE {
            self.key_usage = Some(key_usage(whole(value, tag::BIT_STRING)?.content)?);
        } else if id == oid::EXT_KEY_USAGE {
            self.ext_key_usage = Some(ext_key_usage(whole(value, tag::SEQUENCE)?.content)?);
        } else if id == oid::SUBJECT_ALT_NAME {
            self.subject_alt_name = Some(general_names(whole(value, tag::SEQUENCE)?.content, Use::Alternative)?);
            self.subject_alt_name_critical = critical;
        } else if id == oid::NAME_CONSTRAINTS {
            self.name_constraints = Some(name_constraints(whole(value, tag::SEQUENCE)?.content)?);
            self.name_constraints_critical = critical;
            self.name_constraints_value = Some(value);
        } else if id == oid::AUTHORITY_KEY_IDENTIFIER {
            if critical {
                return Err(Error::BadExtension);
            }
            self.authority_key_id = authority_key_id(whole(value, tag::SEQUENCE)?.content)?;
        } else if id == oid::SUBJECT_KEY_IDENTIFIER {
            if critical {
                return Err(Error::BadExtension);
            }
            let id = whole(value, tag::OCTET_STRING)?.content;
            if id.is_empty() {
                return Err(Error::BadExtension);
            }
            self.subject_key_id = Some(id);
        } else if critical {
            return Err(Error::UnknownCriticalExtension);
        }
        Ok(())
    }
}

/// The one element that a value is, with nothing after it.
fn whole(value: &[u8], tag: u8) -> Result<Tlv<'_>> {
    let mut r = Reader::new(value);
    let t = r.expect(tag)?;
    r.finish()?;
    Ok(t)
}

fn basic_constraints(content: &[u8]) -> Result<BasicConstraints> {
    let mut r = Reader::new(content);
    let ca = match r.optional(tag::BOOLEAN)? {
        Some(b) => {
            if !der::boolean(b.content)? {
                return Err(Error::BadBoolean);
            }
            true
        }
        None => false,
    };
    let path_len = match r.optional(tag::INTEGER)? {
        Some(i) => Some(der::small_integer(i.content)?),
        None => None,
    };
    r.finish()?;
    if path_len.is_some() && !ca {
        return Err(Error::BadExtension);
    }
    Ok(BasicConstraints { ca, path_len })
}

fn key_usage(content: &[u8]) -> Result<KeyUsage> {
    let (unused, bytes) = der::bit_string(content)?;
    // Nine named bits at most, and the last byte's lowest used bit is set: DER
    // drops trailing zero bits of a named bit list. That also means one bit is set.
    let last = *bytes.last().ok_or(Error::BadExtension)?;
    if bytes.len() > 2 || bytes.len() * 8 - usize::from(unused) > 9 || (last >> unused) & 1 == 0 {
        return Err(Error::BadExtension);
    }
    let mut bits = u16::from(bytes[0]) << 8;
    if bytes.len() == 2 {
        bits |= u16::from(bytes[1]);
    }
    // Bit 0 is the top bit of the first byte: flip to make bit n the n-th from the right.
    let mut usage = 0u16;
    for n in 0..9 {
        if bits & (0x8000 >> n) != 0 {
            usage |= 1 << n;
        }
    }
    Ok(KeyUsage(usage))
}

fn ext_key_usage(content: &[u8]) -> Result<ExtendedKeyUsage<'_>> {
    let mut r = Reader::new(content);
    let mut purposes = Vec::new();
    while !r.is_empty() {
        if purposes.len() == MAX_NAMES {
            return Err(Error::TooLarge);
        }
        purposes.push(der::oid(r.expect(tag::OID)?.content)?);
    }
    if purposes.is_empty() {
        return Err(Error::BadExtension);
    }
    Ok(ExtendedKeyUsage { purposes })
}

fn general_names(content: &[u8], use_: Use) -> Result<Vec<GeneralName<'_>>> {
    let mut r = Reader::new(content);
    let mut names = Vec::new();
    while !r.is_empty() {
        if names.len() == MAX_NAMES {
            return Err(Error::TooLarge);
        }
        names.push(GeneralName::parse(r.read()?, use_)?);
    }
    if names.is_empty() {
        return Err(Error::BadExtension);
    }
    Ok(names)
}

/// Reads the value of a `nameConstraints` extension again: what `Extensions::name_constraints_value` holds.
pub fn name_constraints_of_value(value: &[u8]) -> Result<NameConstraints<'_>> {
    name_constraints(whole(value, tag::SEQUENCE)?.content)
}

fn name_constraints(content: &[u8]) -> Result<NameConstraints<'_>> {
    let mut r = Reader::new(content);
    let permitted = subtrees(r.optional(context(0))?)?;
    let excluded = subtrees(r.optional(context(1))?)?;
    r.finish()?;
    if permitted.is_empty() && excluded.is_empty() {
        return Err(Error::BadExtension);
    }
    Ok(NameConstraints { permitted, excluded })
}

/// `GeneralSubtrees ::= SEQUENCE SIZE (1..MAX) OF GeneralSubtree`, inside its `[n]`.
fn subtrees(tlv: Option<Tlv<'_>>) -> Result<Vec<GeneralName<'_>>> {
    let Some(tlv) = tlv else { return Ok(Vec::new()) };
    let mut r = Reader::new(tlv.content);
    let mut out = Vec::new();
    while !r.is_empty() {
        if out.len() == MAX_NAMES {
            return Err(Error::TooLarge);
        }
        let subtree = r.expect(tag::SEQUENCE)?;
        let mut f = Reader::new(subtree.content);
        out.push(GeneralName::parse(f.read()?, Use::Constraint)?);
        f.finish()?;
    }
    if out.is_empty() {
        return Err(Error::BadExtension);
    }
    Ok(out)
}

/// The `keyIdentifier` of an authorityKeyIdentifier, if there is one. The other
/// two fields are checked for their tags and ignored.
fn authority_key_id(content: &[u8]) -> Result<Option<&[u8]>> {
    let mut r = Reader::new(content);
    let key_id = r.optional(context_primitive(0))?.map(|t| t.content);
    r.optional(context(1))?;
    r.optional(context_primitive(2))?;
    r.finish()?;
    if key_id.is_some_and(|k| k.is_empty()) {
        return Err(Error::BadExtension);
    }
    Ok(key_id)
}
