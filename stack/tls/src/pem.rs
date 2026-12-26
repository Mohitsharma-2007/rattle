//! Certificates and a P-256 or RSA private key from PEM text (RFC 7468), the form that `openssl`, Let's Encrypt and
//! `certbot` write. A format, so it is here with the other formats and does no input or output: text in, bytes out.
//!
//! ```text
//!   certificates(text) -> the DER of every CERTIFICATE block, in order (at least one)
//!   p256_key(text)     -> the SigningKey of a "EC PRIVATE KEY" (SEC1, RFC 5915) or "PRIVATE KEY" (PKCS#8, RFC 5958)
//!   rsa_key(text)      -> the RSA PrivateKey of a "PRIVATE KEY" (PKCS#8) or "RSA PRIVATE KEY" (PKCS#1, RFC 8017)
//!   certificate_p256_key(der) -> the public key in a certificate, to check that a key file is the right one
//! ```
//!
//! # What is read
//!
//! * Text outside the blocks is ignored (RFC 7468 section 5.2 allows it; `openssl x509 -text` and `certbot` write
//!   some). A block begins at a line `-----BEGIN LABEL-----` and ends at `-----END LABEL-----` with the same
//!   label. Lines end in LF or CRLF. Spaces and tabs after the dashes of a boundary line are allowed (section 3),
//!   and so is a byte order mark at the very start of the text. A line that starts with `-----BEGIN` or
//!   `-----END` (after any white space or mark) and is not a boundary line in that form is refused, so that a block
//!   is never left out without a word. A block that is not closed, one inside another, or with another label at
//!   its end is refused, even when it is not one that is wanted: a file that is cut off is not read as if it were
//!   whole.
//! * The body is standard base64 (RFC 4648 section 4) and strict: the alphabet `A-Z a-z 0-9 + /`, one to
//!   several lines of it (any line length) with nothing else on a line (no space, tab or empty line), padding
//!   only at the end and only as much as needed, and the unused bits of the last character zero (so that one
//!   text is one value; RFC 4648 section 3.5 allows refusing the rest). The decoded body of a block is at most
//!   2^24 bytes.
//! * A certificate is not read as X.509, as the RFC for HTTPS says: it is checked to be one DER `SEQUENCE` that
//!   fills its block. [`certificate_p256_key`] walks it as far as the public key, no further.
//! * [`p256_key`] reads a P-256 key only: `EC PRIVATE KEY` with a 32-byte key and, if it names the curve, `prime256v1`,
//!   and `PRIVATE KEY` with `id-ecPublicKey` and `prime256v1`. The DER is strict: one-byte tags, definite
//!   lengths in the shortest form, nothing left over. Other keys are refused with the name of what was found.
//! * [`rsa_key`] reads an RSA key of two primes, as strictly, to sign requests with. TLS here never uses one. Of the
//!   primes and what is computed from them only the form is checked: signing does not use them.
//!
//! # Errors
//!
//! Nothing in an error holds a byte of the key. `Unsupported` carries a label or the name of an algorithm from a
//! fixed list or a label (printable ASCII, at most 64 bytes), never a value from inside the key.
//!
//! The tests are in the module at the bottom, with data made by OpenSSL in `pem_fixtures`.

use std::fmt;

use crypto::p256::SigningKey;
use crypto::rsa_sign::PrivateKey;

/// The most bytes that a block may hold, decoded.
pub const MAX_BLOCK: usize = 1 << 24;
/// The most bytes in a label that this module keeps.
const MAX_LABEL: usize = 64;

/// Why a text could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PemError {
    /// There is no block of the wanted kind (`CERTIFICATE`, `PRIVATE KEY`).
    NoBlock(&'static str),
    /// A block is not framed as RFC 7468 says, or a text is where a body should be.
    BadBlock(&'static str),
    /// A body is not strict base64.
    BadBase64,
    /// A body is not the DER that it should be: the part that went wrong.
    BadDer(&'static str),
    /// A key or certificate of another kind: the label or the algorithm that was found.
    Unsupported(String),
    /// The key is encrypted. Decrypt it first (`openssl pkcs8 -in ... -out ...`).
    Encrypted,
    /// A block is larger than [`MAX_BLOCK`].
    TooBig,
    /// The key is not a number in `1..n`.
    KeyOutOfRange,
    /// An RSA key was wanted, and this private key is of another kind.
    NotRsa,
    /// The RSA key is not of 2048 to 4096 bits, or its numbers do not belong together.
    BadRsaKey,
}

impl fmt::Display for PemError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PemError::NoBlock(label) => write!(f, "no {label} block"),
            PemError::BadBlock(why) => write!(f, "bad PEM block: {why}"),
            PemError::BadBase64 => f.write_str("a PEM body is not strict base64"),
            PemError::BadDer(what) => write!(f, "bad DER: {what}"),
            PemError::Unsupported(what) => write!(f, "not supported: {what} (only P-256 is)"),
            PemError::Encrypted => f.write_str("the private key is encrypted"),
            PemError::TooBig => f.write_str("a PEM block is larger than 16 MiB"),
            PemError::KeyOutOfRange => f.write_str("the private key is not a valid P-256 key"),
            PemError::NotRsa => f.write_str("the private key is not an RSA key"),
            PemError::BadRsaKey => f.write_str("the RSA key is not one of 2048 to 4096 bits whose numbers belong together"),
        }
    }
}

impl std::error::Error for PemError {}

/// A block as it stands in the text, not decoded yet.
struct Block<'a> {
    label: String,
    /// The lines between BEGIN and END.
    lines: Vec<&'a str>,
}

/// Every block of `text`, in order.
fn blocks(text: &str) -> Result<Vec<Block<'_>>, PemError> {
    let mut found = Vec::new();
    let mut open: Option<Block<'_>> = None;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        // (the trailing blanks are for the boundary lines only: a body line keeps them, and base64 refuses them)
        let bound = line.trim_end_matches([' ', '\t']);
        let begin = bound.strip_prefix("-----BEGIN ").and_then(|rest| rest.strip_suffix("-----"));
        let end = bound.strip_prefix("-----END ").and_then(|rest| rest.strip_suffix("-----"));
        if begin.is_none() && end.is_none() {
            let start = line.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
            if start.starts_with("-----BEGIN") || start.starts_with("-----END") {
                return Err(PemError::BadBlock("a line that looks like the edge of a block is not one"));
            }
        }
        match (&mut open, begin, end) {
            (None, Some(label), _) => open = Some(Block { label: label_of(label)?, lines: Vec::new() }),
            (None, None, _) => {} // text outside a block
            (Some(_), Some(_), _) => return Err(PemError::BadBlock("a block begins inside a block")),
            (Some(block), None, Some(label)) => {
                if label != block.label {
                    return Err(PemError::BadBlock("a block ends with another label than it began with"));
                }
                found.extend(open.take());
            }
            (Some(block), None, None) => block.lines.push(line),
        }
    }
    match open {
        Some(_) => Err(PemError::BadBlock("a block is not closed")),
        None => Ok(found),
    }
}

/// The label if it is one that this module keeps: 1 to 64 bytes of printable ASCII with no `-----` and no space
/// at either end (RFC 7468 section 3 is a little stricter).
fn label_of(label: &str) -> Result<String, PemError> {
    let printable = label.bytes().all(|b| (0x20..0x7f).contains(&b));
    if label.is_empty() || label.len() > MAX_LABEL || !printable || label.starts_with(' ') || label.ends_with(' ') || label.contains("-----") {
        return Err(PemError::BadBlock("the label is not a label"));
    }
    Ok(label.to_string())
}

/// The bytes of a block, or why not.
fn decode(block: &Block<'_>) -> Result<Vec<u8>, PemError> {
    if block.lines.iter().any(|line| line.is_empty()) {
        return Err(PemError::BadBase64);
    }
    // (a line with a colon is an old-style header such as `Proc-Type: 4,ENCRYPTED`; of no key that we read)
    if let Some(first) = block.lines.first() {
        if first.contains(':') {
            return Err(if first.contains("ENCRYPTED") { PemError::Encrypted } else { PemError::BadBlock("a header line in a block") });
        }
    }
    let size: usize = block.lines.iter().map(|line| line.len()).sum();
    if size / 4 * 3 > MAX_BLOCK {
        return Err(PemError::TooBig);
    }
    let mut chars = Vec::with_capacity(size);
    for line in &block.lines {
        chars.extend_from_slice(line.as_bytes());
    }
    base64(&chars).ok_or(PemError::BadBase64)
}

/// Strict base64 of RFC 4648 section 4: whole groups of four, padding only at the end, unused bits zero.
fn base64(chars: &[u8]) -> Option<Vec<u8>> {
    if chars.is_empty() || chars.len() % 4 != 0 {
        return None;
    }
    let padding = chars.iter().rev().take_while(|&&c| c == b'=').count();
    if padding > 2 {
        return None;
    }
    let (data, _) = chars.split_at(chars.len() - padding);
    let mut out = Vec::with_capacity(chars.len() / 4 * 3);
    let (mut bits, mut have) = (0u32, 0u32);
    for &c in data {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32;
        bits = (bits << 6) | value;
        have += 6;
        if have >= 8 {
            have -= 8;
            out.push((bits >> have) as u8);
            bits &= (1 << have) - 1;
        }
    }
    // What is left are the unused bits of the last character: zero.
    if bits != 0 {
        return None;
    }
    Some(out)
}

/// The DER of every `CERTIFICATE` block of `text`, in the order of the text (the server's own first, as a
/// `fullchain.pem` has it). Blocks of other labels are skipped, so one file may hold the key as well.
pub fn certificates(text: &str) -> Result<Vec<Vec<u8>>, PemError> {
    let mut chain = Vec::new();
    for block in blocks(text)? {
        if block.label != "CERTIFICATE" {
            continue;
        }
        let der = decode(&block)?;
        // One SEQUENCE that fills the block.
        let mut outer = Der(&der);
        outer.expect(SEQUENCE, "a certificate is not a SEQUENCE")?;
        if !outer.0.is_empty() {
            return Err(PemError::BadDer("bytes after the certificate"));
        }
        chain.push(der);
    }
    if chain.is_empty() {
        return Err(PemError::NoBlock("CERTIFICATE"));
    }
    Ok(chain)
}

/// The P-256 key of `text`: its one `EC PRIVATE KEY` (SEC1) or `PRIVATE KEY` (PKCS#8) block. Another
/// `... PRIVATE KEY` block next to it is refused, and an `EC PARAMETERS` block is skipped (`openssl ecparam
/// -genkey` writes one in front of the key).
pub fn p256_key(text: &str) -> Result<SigningKey, PemError> {
    let block = private_key(text)?;
    let scalar = match block.label.as_str() {
        "EC PRIVATE KEY" => sec1(&decode(&block)?)?,
        "PRIVATE KEY" => sec1(pkcs8(&decode(&block)?, ec_algorithm)?)?,
        other => return Err(PemError::Unsupported(other.to_string())),
    };
    SigningKey::from_bytes(&scalar).map_err(|_| PemError::KeyOutOfRange)
}

/// The RSA key of `text`: its one `PRIVATE KEY` (PKCS#8) or `RSA PRIVATE KEY` (PKCS#1) block, of 2048 to
/// 4096 bits.
pub fn rsa_key(text: &str) -> Result<PrivateKey, PemError> {
    let block = private_key(text)?;
    match block.label.as_str() {
        "RSA PRIVATE KEY" => pkcs1(&decode(&block)?),
        "PRIVATE KEY" => pkcs1(pkcs8(&decode(&block)?, rsa_algorithm)?),
        _ => Err(PemError::NotRsa),
    }
}

/// The one block of `text` that holds a private key, which is not encrypted.
fn private_key(text: &str) -> Result<Block<'_>, PemError> {
    let mut keys = blocks(text)?.into_iter().filter(|block| block.label.ends_with("PRIVATE KEY"));
    let Some(block) = keys.next() else { return Err(PemError::NoBlock("PRIVATE KEY")) };
    if keys.next().is_some() {
        return Err(PemError::BadBlock("more than one private key"));
    }
    match block.label.as_str() {
        "ENCRYPTED PRIVATE KEY" => Err(PemError::Encrypted),
        _ => Ok(block),
    }
}

// DER tags that are used.
const INTEGER: u8 = 0x02;
const BIT_STRING: u8 = 0x03;
const OCTET_STRING: u8 = 0x04;
const NULL: u8 = 0x05;
const OID: u8 = 0x06;
const SEQUENCE: u8 = 0x30;
/// `[0]` and `[1]`, constructed, context-specific.
const CONTEXT_0: u8 = 0xa0;
const CONTEXT_1: u8 = 0xa1;

/// id-ecPublicKey, 1.2.840.10045.2.1 (RFC 5480 section 2.1.1).
const OID_EC_PUBLIC_KEY: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
/// rsaEncryption, 1.2.840.113549.1.1.1 (RFC 8017 appendix A.1).
const OID_RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01];
/// prime256v1 (secp256r1), 1.2.840.10045.3.1.7.
const OID_P256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];

/// A cursor over DER, strict as far as it goes: tags of one byte, definite lengths in the shortest form.
struct Der<'a>(&'a [u8]);

impl<'a> Der<'a> {
    fn peek(&self) -> Option<u8> {
        self.0.first().copied()
    }

    /// The next element: its tag and its content.
    fn next(&mut self) -> Result<(u8, &'a [u8]), PemError> {
        let bad = PemError::BadDer("a length or a tag");
        let [tag, rest @ ..] = self.0 else { return Err(PemError::BadDer("an element is missing")) };
        if tag & 0x1f == 0x1f {
            return Err(bad);
        }
        let [first, rest @ ..] = rest else { return Err(bad) };
        let (length, rest) = if *first < 0x80 {
            (*first as usize, rest)
        } else {
            // The long form: 1 to 3 bytes of length (a block is at most 2^24), no leading zero, and not one
            // that the short form would have held.
            let count = (*first & 0x7f) as usize;
            if count == 0 || count > 3 || rest.len() < count || rest[0] == 0 {
                return Err(bad);
            }
            let length = rest[..count].iter().fold(0usize, |n, b| n << 8 | *b as usize);
            if length < 0x80 {
                return Err(bad);
            }
            (length, &rest[count..])
        };
        if length > rest.len() {
            return Err(PemError::BadDer("a length runs past the end"));
        }
        let (content, rest) = rest.split_at(length);
        self.0 = rest;
        Ok((*tag, content))
    }

    /// The content of the next element, which must have `tag`.
    fn expect(&mut self, tag: u8, what: &'static str) -> Result<&'a [u8], PemError> {
        let (found, content) = self.next()?;
        if found == tag {
            Ok(content)
        } else {
            Err(PemError::BadDer(what))
        }
    }
}

/// What an `AlgorithmIdentifier` or a curve says, in words for an error.
fn algorithm_name(oid: &[u8]) -> &'static str {
    match oid {
        OID_RSA => "RSA key",
        [0x2b, 0x65, 0x70] => "Ed25519 key",
        [0x2b, 0x65, 0x6e] => "X25519 key",
        [0x2b, 0x81, 0x04, 0x00, 0x22] => "P-384 key",
        [0x2b, 0x81, 0x04, 0x00, 0x23] => "P-521 key",
        [0x2a, 0x86, 0x48, 0xce, 0x38, 0x04, 0x01] => "DSA key",
        _ => "a key of another algorithm",
    }
}

/// The curve OID that must be P-256: P-384 and P-521 are named, anything else is "another curve".
fn require_p256(oid: &[u8]) -> Result<(), PemError> {
    if oid == OID_P256 {
        return Ok(());
    }
    Err(PemError::Unsupported(match oid {
        [0x2b, 0x81, 0x04, 0x00, 0x22] => "P-384 key".into(),
        [0x2b, 0x81, 0x04, 0x00, 0x23] => "P-521 key".into(),
        _ => "an elliptic curve other than prime256v1".into(),
    }))
}

/// `AlgorithmIdentifier` of an EC key: `id-ecPublicKey` and the curve `prime256v1`.
fn ec_algorithm(content: &[u8]) -> Result<(), PemError> {
    let mut alg = Der(content);
    let oid = alg.expect(OID, "the algorithm is not an OID")?;
    if oid != OID_EC_PUBLIC_KEY {
        return Err(PemError::Unsupported(algorithm_name(oid).into()));
    }
    match alg.peek() {
        Some(OID) => require_p256(alg.expect(OID, "the curve is not an OID")?)?,
        // (a SEQUENCE is a curve written out in full; NULL or nothing, no curve at all)
        Some(SEQUENCE) => return Err(PemError::Unsupported("a curve written out in full".into())),
        _ => return Err(PemError::BadDer("the key has no curve")),
    }
    if !alg.0.is_empty() {
        return Err(PemError::BadDer("bytes after the curve"));
    }
    Ok(())
}

/// `ECPrivateKey` of RFC 5915 section 3: the 32 bytes of the key.
fn sec1(der: &[u8]) -> Result<[u8; 32], PemError> {
    let mut outer = Der(der);
    let mut key = Der(outer.expect(SEQUENCE, "an EC private key is not a SEQUENCE")?);
    if !outer.0.is_empty() {
        return Err(PemError::BadDer("bytes after the key"));
    }
    if key.expect(INTEGER, "the key has no version")? != [1] {
        return Err(PemError::BadDer("the version of the key is not 1"));
    }
    let scalar = key.expect(OCTET_STRING, "the key has no private key")?;
    if key.peek() == Some(CONTEXT_0) {
        let mut parameters = Der(key.expect(CONTEXT_0, "")?);
        match parameters.peek() {
            Some(OID) => require_p256(parameters.expect(OID, "")?)?,
            _ => return Err(PemError::Unsupported("a curve written out in full".into())),
        }
        if !parameters.0.is_empty() {
            return Err(PemError::BadDer("bytes after the curve"));
        }
    }
    // (after the curve, so that a P-384 key says so and is not "not 32 bytes")
    let scalar: [u8; 32] = scalar.try_into().map_err(|_| PemError::BadDer("the private key is not 32 bytes"))?;
    if key.peek() == Some(CONTEXT_1) {
        // (the public key: not needed, the certificate is what it is compared with)
        let mut public = Der(key.expect(CONTEXT_1, "")?);
        public.expect(BIT_STRING, "the public key is not a BIT STRING")?;
        if !public.0.is_empty() {
            return Err(PemError::BadDer("bytes after the public key"));
        }
    }
    if !key.0.is_empty() {
        return Err(PemError::BadDer("bytes after the key"));
    }
    Ok(scalar)
}

/// `AlgorithmIdentifier` of an RSA key: `rsaEncryption` and a NULL (RFC 8017 appendix A.1).
fn rsa_algorithm(content: &[u8]) -> Result<(), PemError> {
    let mut alg = Der(content);
    if alg.expect(OID, "the algorithm is not an OID")? != OID_RSA {
        return Err(PemError::NotRsa);
    }
    if !alg.expect(NULL, "the parameters of an RSA key are not NULL")?.is_empty() || !alg.0.is_empty() {
        return Err(PemError::BadDer("the parameters of an RSA key are not NULL"));
    }
    Ok(())
}

/// `RSAPrivateKey` of RFC 8017 appendix A.1.2 with two primes: version 0, the modulus, the two exponents, and
/// five numbers more, of which only the form is checked.
fn pkcs1(der: &[u8]) -> Result<PrivateKey, PemError> {
    let mut outer = Der(der);
    let mut key = Der(outer.expect(SEQUENCE, "an RSA private key is not a SEQUENCE")?);
    if !outer.0.is_empty() {
        return Err(PemError::BadDer("bytes after the key"));
    }
    if key.expect(INTEGER, "the key has no version")? != [0] {
        return Err(PemError::BadDer("the version of the key is not 0"));
    }
    let mut numbers = [&[][..]; 8];
    for number in &mut numbers {
        *number = match key.expect(INTEGER, "a number of the key is missing")? {
            // (a zero byte stands in front only where the number would be negative without it)
            [0, rest @ ..] if rest.first().is_some_and(|&b| b >= 0x80) => rest,
            whole if whole.first().is_some_and(|b| (0x01..0x80).contains(b)) => whole,
            _ => return Err(PemError::BadDer("a number of the key is not above 0 in its shortest form")),
        };
    }
    if !key.0.is_empty() {
        return Err(PemError::BadDer("bytes after the key"));
    }
    let [modulus, public, private, ..] = numbers;
    PrivateKey::from_components(modulus, public, private).map_err(|_| PemError::BadRsaKey)
}

/// `PrivateKeyInfo` of RFC 5958 section 2 (version 0, no attributes read): the key inside, whose algorithm
/// `algorithm` has taken.
fn pkcs8(der: &[u8], algorithm: fn(&[u8]) -> Result<(), PemError>) -> Result<&[u8], PemError> {
    let mut outer = Der(der);
    let mut info = Der(outer.expect(SEQUENCE, "a PKCS#8 key is not a SEQUENCE")?);
    if !outer.0.is_empty() {
        return Err(PemError::BadDer("bytes after the key"));
    }
    if info.expect(INTEGER, "the key has no version")? != [0] {
        return Err(PemError::BadDer("the version of the key is not 0"));
    }
    algorithm(info.expect(SEQUENCE, "the key has no algorithm")?)?;
    let inner = info.expect(OCTET_STRING, "the key has no private key")?;
    // After the key: optional attributes and, in version 1, a public key. Version 0 has the attributes at most.
    if !info.0.is_empty() {
        info.expect(CONTEXT_0, "bytes after the key")?;
        if !info.0.is_empty() {
            return Err(PemError::BadDer("bytes after the attributes"));
        }
    }
    Ok(inner)
}

/// The public key that a certificate holds, as `04 || x || y`, if it is a P-256 key. Walks the DER of RFC 5280
/// section 4.1 only as far as `subjectPublicKeyInfo`; it checks nothing about the certificate (names, dates,
/// signature): that is for whoever trusts it.
pub fn certificate_p256_key(der: &[u8]) -> Result<[u8; 65], PemError> {
    let mut outer = Der(der);
    let mut certificate = Der(outer.expect(SEQUENCE, "a certificate is not a SEQUENCE")?);
    if !outer.0.is_empty() {
        return Err(PemError::BadDer("bytes after the certificate"));
    }
    let mut tbs = Der(certificate.expect(SEQUENCE, "the certificate has no tbsCertificate")?);
    certificate.expect(SEQUENCE, "the certificate has no signature algorithm")?;
    certificate.expect(BIT_STRING, "the certificate has no signature")?;
    if !certificate.0.is_empty() {
        return Err(PemError::BadDer("bytes after the signature"));
    }
    if tbs.peek() == Some(CONTEXT_0) {
        tbs.next()?; // version
    }
    for (tag, what) in [
        (INTEGER, "the certificate has no serial number"),
        (SEQUENCE, "the certificate has no signature algorithm"),
        (SEQUENCE, "the certificate has no issuer"),
        (SEQUENCE, "the certificate has no validity"),
        (SEQUENCE, "the certificate has no subject"),
    ] {
        tbs.expect(tag, what)?;
    }
    let mut info = Der(tbs.expect(SEQUENCE, "the certificate has no public key")?);
    ec_algorithm(info.expect(SEQUENCE, "the public key has no algorithm")?)?;
    let bits = info.expect(BIT_STRING, "the public key is not a BIT STRING")?;
    if !info.0.is_empty() {
        return Err(PemError::BadDer("bytes after the public key"));
    }
    // No unused bits, then the uncompressed point.
    match bits {
        [0, 0x04, point @ ..] if point.len() == 64 => {
            let mut key = [0u8; 65];
            key[0] = 4;
            key[1..].copy_from_slice(point);
            Ok(key)
        }
        _ => Err(PemError::BadDer("the public key is not an uncompressed P-256 point")),
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::pem_fixtures::*;
    use crate::testing::{unhex, Rng};

    /// Standard base64 with padding, for building texts (the reader under test is not used for it).
    fn b64(bytes: &[u8]) -> String {
        const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for group in bytes.chunks(3) {
            let n = group.iter().enumerate().fold(0u32, |n, (i, b)| n | (*b as u32) << (16 - 8 * i));
            for i in 0..4 {
                if i <= group.len() {
                    out.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
                } else {
                    out.push('=');
                }
            }
        }
        out
    }

    /// A block of 64-character lines.
    fn pem(label: &str, bytes: &[u8]) -> String {
        let body = b64(bytes);
        let mut text = format!("-----BEGIN {label}-----\n");
        for line in body.as_bytes().chunks(64) {
            text.push_str(std::str::from_utf8(line).unwrap());
            text.push('\n');
        }
        text + &format!("-----END {label}-----\n")
    }

    /// The DER inside the first block of a fixture.
    fn der(text: &str) -> Vec<u8> {
        decode(&blocks(text).unwrap().remove(0)).unwrap()
    }

    fn public(key: &SigningKey) -> Vec<u8> {
        key.public_key().to_vec()
    }

    #[test]
    fn base64_is_the_standard_one_of_rfc_4648_and_strict() {
        // RFC 4648 section 10.
        for (text, bytes) in [("Zg==", "f"), ("Zm8=", "fo"), ("Zm9v", "foo"), ("Zm9vYg==", "foob"), ("Zm9vYmE=", "fooba"), ("Zm9vYmFy", "foobar")] {
            assert_eq!(base64(text.as_bytes()).as_deref(), Some(bytes.as_bytes()), "{text}");
        }
        assert_eq!(base64(b"+/+/").unwrap(), [0xfb, 0xff, 0xbf]);
        for bad in [
            "", "A", "AA", "AAA", "AA=", "AA=A", "A===", "====", "AA==AA==", "AB==", "AAB=", "Zm9v YmFy", "Zm9v\tYmFy", "Zm9v\nYmFy", "Zm9-", "Zm9_", "Zm9v=", "=Zm9", "Zm\u{e9}=",
        ] {
            assert_eq!(base64(bad.as_bytes()), None, "{bad:?}");
        }
    }

    /// One DER element, with its length in the shortest form.
    fn element(tag: u8, content: &[u8]) -> Vec<u8> {
        let length = content.len();
        let head = match length {
            0..0x80 => vec![tag, length as u8],
            0x80..0x100 => vec![tag, 0x81, length as u8],
            _ => vec![tag, 0x82, (length >> 8) as u8, length as u8],
        };
        [head, content.to_vec()].concat()
    }

    #[test]
    fn an_rsa_key_is_read_from_both_forms() {
        let whole = der(RSA_PKCS8);
        let inner = pkcs8(&whole, rsa_algorithm).unwrap();
        // The digest of the signature that OpenSSL makes with this key.
        let want = "03edbc608b0fe827341f68f54a35376d1b0d844a0ff565e6e4e4dc89f4046839";
        for text in [RSA_PKCS8.to_string(), pem("RSA PRIVATE KEY", inner), format!("{RSA_PKCS8}{RSA_CERT}OCI_API_KEY\n")] {
            let signature = rsa_key(&text).unwrap().sign_pkcs1_v15(crypto::rsa::Hash::Sha256, b"a message that the test signs");
            assert_eq!(crypto::sha256(&signature.unwrap()).to_vec(), unhex(want));
        }
    }

    #[test]
    fn what_is_no_rsa_key_is_refused_by_name() {
        for text in [EC_SEC1, EC_PKCS8, ED25519_PKCS8, P384_PKCS8] {
            assert_eq!(rsa_key(text).err(), Some(PemError::NotRsa), "{text}");
        }
        assert_eq!(rsa_key(EC_ENCRYPTED_PKCS8).err(), Some(PemError::Encrypted));
        assert_eq!(rsa_key(RSA_CERT).err(), Some(PemError::NoBlock("PRIVATE KEY")));
        assert_eq!(rsa_key(&format!("{RSA_PKCS8}{RSA_PKCS1}")).err(), Some(PemError::BadBlock("more than one private key")));
        // It has 1024 bits.
        assert_eq!(rsa_key(RSA_PKCS1).err(), Some(PemError::BadRsaKey));
    }

    #[test]
    fn the_der_of_an_rsa_key_is_read_strictly() {
        let whole = der(RSA_PKCS8);
        let mut key = Der(Der(pkcs8(&whole, rsa_algorithm).unwrap()).expect(SEQUENCE, "").unwrap());
        let mut good: Vec<Vec<u8>> = Vec::new();
        while !key.0.is_empty() {
            good.push(key.expect(INTEGER, "").unwrap().to_vec());
        }
        assert_eq!(good.len(), 9);
        let read = |numbers: &[Vec<u8>]| {
            let content: Vec<u8> = numbers.iter().flat_map(|number| element(INTEGER, number)).collect();
            rsa_key(&pem("RSA PRIVATE KEY", &element(SEQUENCE, &content))).err()
        };
        assert_eq!(read(&good), None);
        // Version 1 is a key of more than two primes.
        assert_eq!(read(&[vec![vec![1]], good[1..].to_vec()].concat()), Some(PemError::BadDer("the version of the key is not 0")));
        assert_eq!(read(&good[..8]), Some(PemError::BadDer("an element is missing")));
        assert_eq!(read(&[good.clone(), vec![vec![1]]].concat()), Some(PemError::BadDer("bytes after the key")));
        let form = Some(PemError::BadDer("a number of the key is not above 0 in its shortest form"));
        for at in 1..9 {
            for number in [vec![], vec![0], vec![0x80], vec![0, 1], [vec![0], good[at].clone()].concat()] {
                let mut bad = good.clone();
                bad[at] = number;
                assert_eq!(read(&bad), form, "number {at}");
            }
        }
        let mut other = good.clone();
        *other[3].last_mut().unwrap() ^= 2;
        assert_eq!(read(&other), Some(PemError::BadRsaKey));

        let inner = element(OCTET_STRING, pkcs8(&whole, rsa_algorithm).unwrap());
        let info = |algorithm: &[Vec<u8>], after: &[u8]| {
            let algorithm = element(SEQUENCE, &algorithm.concat());
            let content = [element(INTEGER, &[0]), algorithm, inner.clone()].concat();
            rsa_key(&pem("PRIVATE KEY", &[element(SEQUENCE, &content), after.to_vec()].concat())).err()
        };
        let (oid, null) = (element(OID, OID_RSA), element(NULL, &[]));
        assert_eq!(info(&[oid.clone(), null.clone()], &[]), None);
        assert_eq!(info(&[oid.clone(), null.clone()], &[0]), Some(PemError::BadDer("bytes after the key")));
        assert_eq!(info(&[oid.clone()], &[]), Some(PemError::BadDer("an element is missing")));
        let parameters = Some(PemError::BadDer("the parameters of an RSA key are not NULL"));
        for bad in [vec![oid.clone(), null.clone(), null], vec![oid.clone(), element(NULL, &[0])], vec![oid.clone(), oid]] {
            assert_eq!(info(&bad, &[]), parameters);
        }
    }

    #[test]
    fn what_the_encoder_writes_the_decoder_reads_for_every_length() {
        let mut rng = Rng(7);
        for n in 0..200 {
            let bytes = rng.bytes(n);
            let text = b64(&bytes);
            assert_eq!(base64(text.as_bytes()), if n == 0 { None } else { Some(bytes) }, "length {n}");
        }
    }

    #[test]
    fn the_key_of_openssl_is_read_in_every_form_and_matches_its_certificate() {
        let sec1 = p256_key(EC_SEC1).unwrap();
        assert_eq!(public(&sec1), unhex(EC_PUBLIC_HEX));
        // the same key as PKCS#8 is the same key
        assert_eq!(public(&p256_key(EC_PKCS8).unwrap()), unhex(EC_PUBLIC_HEX));
        // with a block of parameters in front, and with CRLF line ends
        let other = p256_key(EC_WITH_PARAMS).unwrap();
        assert_ne!(public(&other), unhex(EC_PUBLIC_HEX));
        assert_eq!(public(&p256_key(&EC_SEC1.replace('\n', "\r\n")).unwrap()), unhex(EC_PUBLIC_HEX));
        let chain = certificates(LEAF).unwrap();
        assert_eq!(certificate_p256_key(&chain[0]).unwrap().to_vec(), unhex(EC_PUBLIC_HEX));
        assert_ne!(certificate_p256_key(&chain[0]).unwrap().to_vec(), public(&other));
        // and the private number is the one that OpenSSL prints: the key signs for that public key
        let message = b"the same key";
        let signature = sec1.sign(message);
        crypto::p256::VerifyingKey::from_bytes(&unhex(EC_PUBLIC_HEX)).unwrap().verify(message, &signature).unwrap();
        assert_eq!(EC_PRIVATE_HEX.len(), 64);
    }

    #[test]
    fn a_chain_is_every_certificate_block_in_order_and_text_around_blocks_is_ignored() {
        let text = format!("Bag Attributes\n    friendlyName: x\nsubject=/CN=localhost\n{LEAF}some words\n\n{CA}trailing\n");
        let chain = certificates(&text).unwrap();
        assert_eq!(chain.len(), 2);
        assert_eq!(chain[0], der(LEAF));
        assert_eq!(chain[1], der(CA));
        assert_ne!(chain[0], chain[1]);
        // CRLF, and a last line with no line end
        let crlf = text.replace('\n', "\r\n");
        assert_eq!(certificates(&crlf).unwrap(), chain);
        assert_eq!(certificates(text.trim_end().trim_end_matches("trailing").trim_end()).unwrap(), chain);
    }

    #[test]
    fn one_file_may_hold_the_key_and_the_chain() {
        let both = format!("{EC_SEC1}{LEAF}{CA}");
        assert_eq!(certificates(&both).unwrap().len(), 2);
        assert_eq!(public(&p256_key(&both).unwrap()), unhex(EC_PUBLIC_HEX));
        // a block of a kind that nobody here reads is skipped
        assert!(certificates(&format!("-----BEGIN DH PARAMETERS-----\nAAAA\n-----END DH PARAMETERS-----\n{LEAF}")).is_ok());
    }

    #[test]
    fn no_block_of_the_wanted_kind_says_which() {
        assert_eq!(certificates(""), Err(PemError::NoBlock("CERTIFICATE")));
        assert_eq!(certificates("just text\n"), Err(PemError::NoBlock("CERTIFICATE")));
        assert_eq!(certificates(EC_SEC1), Err(PemError::NoBlock("CERTIFICATE")));
        assert_eq!(p256_key("").err(), Some(PemError::NoBlock("PRIVATE KEY")));
        assert_eq!(p256_key(LEAF).err(), Some(PemError::NoBlock("PRIVATE KEY")));
        assert_eq!(p256_key(&EC_WITH_PARAMS[..EC_WITH_PARAMS.find("-----BEGIN EC PRIVATE").unwrap()]).err(), Some(PemError::NoBlock("PRIVATE KEY")));
        // an `X509 CERTIFICATE` or a `TRUSTED CERTIFICATE` is not a `CERTIFICATE`
        assert_eq!(certificates(&LEAF.replace("CERTIFICATE", "TRUSTED CERTIFICATE")), Err(PemError::NoBlock("CERTIFICATE")));
    }

    #[test]
    fn a_block_that_is_not_framed_is_refused_and_so_is_a_file_that_is_cut_off() {
        let frame = |text: &str| certificates(text).unwrap_err();
        assert_eq!(frame("-----BEGIN CERTIFICATE-----\nAAAA\n"), PemError::BadBlock("a block is not closed"));
        assert_eq!(frame("-----BEGIN CERTIFICATE-----\nAAAA\n-----END PRIVATE KEY-----\n"), PemError::BadBlock("a block ends with another label than it began with"));
        assert_eq!(frame("-----BEGIN CERTIFICATE-----\n-----BEGIN CERTIFICATE-----\n"), PemError::BadBlock("a block begins inside a block"));
        for label in ["", " A", "A ", "A-----B"] {
            assert_eq!(frame(&format!("-----BEGIN {label}-----\n-----END {label}-----\n")), PemError::BadBlock("the label is not a label"), "{label:?}");
        }
        let long = "A".repeat(65);
        assert_eq!(frame(&format!("-----BEGIN {long}-----\n-----END {long}-----\n")), PemError::BadBlock("the label is not a label"));
        assert_eq!(frame("-----BEGIN CERTIFICATE-----\n-----END CERTIFICATE-----\n"), PemError::BadBase64);
        // every cut of a file before its last line is whole is refused (the last line needs no line end)
        let whole = LEAF.trim_end().len();
        for n in 0..LEAF.len() {
            if !LEAF.is_char_boundary(n) {
                continue;
            }
            assert_eq!(matches!(certificates(&LEAF[..n]), Ok(chain) if chain.len() == 1), n >= whole, "cut at {n}");
        }
    }

    #[test]
    fn blanks_after_a_boundary_line_and_a_mark_at_the_start_are_taken_and_a_line_that_nearly_is_a_boundary_is_refused() {
        let chain = format!("{LEAF}{CA}");
        let ders = certificates(&chain).unwrap();
        assert_eq!(ders.len(), 2);
        // spaces and tabs after the dashes of either line, on every block, with LF and with CRLF
        for blank in [" ", "\t", "  \t "] {
            for ending in ["\n", "\r\n"] {
                let text = chain.replace("-----\n", &format!("-----{blank}\n")).replace('\n', ending).replace("\r\r", "\r");
                assert_eq!(certificates(&text), Ok(ders.clone()), "{blank:?} {ending:?}");
            }
        }
        // only the first block's lines, so that the probe of the review is the case: the intermediate is not dropped
        let second = chain.replacen("-----BEGIN CERTIFICATE-----\n", "-----BEGIN CERTIFICATE----- \n", 2);
        assert_eq!(certificates(&second), Ok(ders.clone()));
        // a mark at the very start, and nowhere else
        assert_eq!(certificates(&format!("\u{feff}{chain}")), Ok(ders.clone()));
        assert_eq!(certificates(&format!("\u{feff}\u{feff}{chain}")).unwrap_err(), PemError::BadBlock("a line that looks like the edge of a block is not one"));
        let middle = chain.replacen(CA, &format!("\u{feff}{CA}"), 1);
        assert_eq!(certificates(&middle).unwrap_err(), PemError::BadBlock("a line that looks like the edge of a block is not one"));
        // lines that start like a boundary and are not one, in front of, between and after the blocks, and inside one
        let edge = PemError::BadBlock("a line that looks like the edge of a block is not one");
        for bad in [" -----BEGIN CERTIFICATE-----", "\t-----BEGIN CERTIFICATE-----", "-----BEGIN CERTIFICATE----", "-----BEGIN CERTIFICATE-----x", "-----BEGIN CERTIFICATE", "-----BEGIN", "-----END CERTIFICATE-----x", "-----END", "-----END CERTIFICATE----"] {
            for text in [format!("{bad}\n{LEAF}"), format!("{LEAF}{bad}\n{CA}"), format!("{chain}{bad}\n"), LEAF.replacen("\n", &format!("\n{bad}\n"), 1)] {
                assert_eq!(certificates(&text).unwrap_err(), edge, "{bad:?}");
                assert_eq!(p256_key(&text).unwrap_err(), edge, "{bad:?}");
            }
        }
        // a valid END line with no block open, and text that only mentions the words, are text outside
        assert_eq!(certificates(&format!("-----END CERTIFICATE-----\n# a -----BEGIN CERTIFICATE----- in a comment\n{LEAF}")).unwrap().len(), 1);
        // a body line with a trailing blank is still refused as a body
        assert_eq!(certificates(&LEAF.replacen("\n", " \n", 2)).unwrap_err(), PemError::BadBase64);
    }

    #[test]
    fn a_body_with_a_space_a_tab_an_empty_line_or_a_stray_character_is_refused() {
        let first = LEAF.lines().nth(1).unwrap();
        for changed in [format!("{first} "), format!(" {first}"), format!("{first}\t"), format!("{}-{}", &first[..10], &first[11..]), format!("{first}=")] {
            let text = LEAF.replacen(first, &changed, 1);
            assert_eq!(certificates(&text), Err(PemError::BadBase64), "{changed:?}");
        }
        let text = LEAF.replacen(first, &format!("{first}\n"), 1);
        assert_eq!(certificates(&text), Err(PemError::BadBase64));
        // the last line, padded wrongly
        let last = LEAF.lines().rev().nth(1).unwrap();
        for changed in [last.to_string() + "=", last.trim_end_matches('=').to_string()] {
            assert_eq!(certificates(&LEAF.replacen(last, &changed, 1)), Err(PemError::BadBase64), "{changed:?}");
        }
    }

    #[test]
    fn a_certificate_must_be_one_der_sequence_that_fills_its_block() {
        assert_eq!(certificates(&pem("CERTIFICATE", &[0, 0, 0])), Err(PemError::BadDer("a certificate is not a SEQUENCE")));
        let mut with_tail = der(LEAF);
        with_tail.push(0);
        assert_eq!(certificates(&pem("CERTIFICATE", &with_tail)), Err(PemError::BadDer("bytes after the certificate")));
        let mut cut = der(LEAF);
        cut.pop();
        assert_eq!(certificates(&pem("CERTIFICATE", &cut)), Err(PemError::BadDer("a length runs past the end")));
        assert!(certificates(&pem("CERTIFICATE", &der(LEAF))).is_ok());
    }

    #[test]
    fn a_header_line_in_a_block_is_encrypted_or_refused() {
        assert_eq!(p256_key(EC_ENCRYPTED_SEC1).err(), Some(PemError::Encrypted));
        let header = EC_SEC1.replacen("\n", "\nX-Note: hello\n", 1);
        assert_eq!(p256_key(&header).err(), Some(PemError::BadBlock("a header line in a block")));
    }

    #[test]
    fn a_key_of_another_kind_is_refused_with_its_name() {
        assert_eq!(p256_key(EC_ENCRYPTED_PKCS8).err(), Some(PemError::Encrypted));
        assert_eq!(p256_key(RSA_PKCS1).err(), Some(PemError::Unsupported("RSA PRIVATE KEY".into())));
        assert_eq!(p256_key(RSA_PKCS8).err(), Some(PemError::Unsupported("RSA key".into())));
        assert_eq!(p256_key(ED25519_PKCS8).err(), Some(PemError::Unsupported("Ed25519 key".into())));
        assert_eq!(p256_key(P384_SEC1).err(), Some(PemError::Unsupported("P-384 key".into())));
        assert_eq!(p256_key(P384_PKCS8).err(), Some(PemError::Unsupported("P-384 key".into())));
        assert_eq!(certificate_p256_key(&der(RSA_CERT)), Err(PemError::Unsupported("RSA key".into())));
        assert_eq!(p256_key(&format!("{EC_SEC1}{EC_PKCS8}")).err(), Some(PemError::BadBlock("more than one private key")));
        // another elliptic curve, in the key's own parameters (P-256 changed to 1.2.840.10045.3.1.6)
        let mut sec1 = der(EC_SEC1);
        let at = sec1.windows(OID_P256.len()).position(|w| w == OID_P256).unwrap();
        sec1[at + OID_P256.len() - 1] = 6;
        assert_eq!(p256_key(&pem("EC PRIVATE KEY", &sec1)).err(), Some(PemError::Unsupported("an elliptic curve other than prime256v1".into())));
    }

    #[test]
    fn the_other_algorithms_that_are_named_have_their_object_identifiers() {
        for (oid, name) in [
            ("2a864886f70d010101", "RSA key"),
            ("2b6570", "Ed25519 key"),
            ("2b656e", "X25519 key"),
            ("2b81040022", "P-384 key"),
            ("2b81040023", "P-521 key"),
            ("2a8648ce380401", "DSA key"),
            ("2a8648ce3d0201", "a key of another algorithm"),
        ] {
            assert_eq!(algorithm_name(&unhex(oid)), name);
        }
        assert_eq!(require_p256(&unhex("2b81040022")), Err(PemError::Unsupported("P-384 key".into())));
        assert_eq!(require_p256(&unhex("2b81040023")), Err(PemError::Unsupported("P-521 key".into())));
        assert_eq!(require_p256(OID_P256), Ok(()));
    }

    #[test]
    fn the_der_of_a_key_is_read_strictly() {
        let sec1 = der(EC_SEC1);
        // layout: 30 77 | 02 01 01 | 04 20 <32 bytes> | a0 0a 06 08 <oid> | a1 44 03 42 00 04 <64 bytes>
        assert_eq!(&sec1[..7], [0x30, 0x77, 2, 1, 1, 4, 0x20]);
        let read = |bytes: &[u8]| p256_key(&pem("EC PRIVATE KEY", bytes)).err();
        assert_eq!(read(&sec1), None);
        let edit = |f: &dyn Fn(&mut Vec<u8>)| {
            let mut bytes = sec1.clone();
            f(&mut bytes);
            bytes
        };
        assert_eq!(read(&edit(&|b| b[4] = 2)), Some(PemError::BadDer("the version of the key is not 1")));
        assert_eq!(read(&edit(&|b| b[6] = 0x1f)), Some(PemError::BadDer("the private key is not 32 bytes")));
        assert_eq!(read(&edit(&|b| b.push(0))), Some(PemError::BadDer("bytes after the key")));
        assert_eq!(read(&edit(&|b| b[0] = 0x31)), Some(PemError::BadDer("an EC private key is not a SEQUENCE")));
        // the length of the outer sequence in the long form, though it fits the short one
        assert_eq!(read(&edit(&|b| {
            b[1] = 0x81;
            b.insert(2, 0x77);
        })), Some(PemError::BadDer("a length or a tag")));
        // an indefinite length, a tag of several bytes, a leading zero in a length
        assert_eq!(read(&edit(&|b| b[1] = 0x80)), Some(PemError::BadDer("a length or a tag")));
        assert_eq!(read(&edit(&|b| b[0] = 0x3f)), Some(PemError::BadDer("a length or a tag")));
        assert_eq!(read(&edit(&|b| {
            b[1] = 0x82;
            b.splice(2..2, [0x00, 0x77]);
        })), Some(PemError::BadDer("a length or a tag")));
        // a length with a leading zero, and one of four bytes that runs past the end (on the PKCS#8 form, whose length needs the long form)
        let pkcs8 = der(EC_PKCS8);
        assert_eq!(&pkcs8[..3], [0x30, 0x81, 0x87]);
        let long = |length: &[u8]| {
            let mut bytes = pkcs8.clone();
            bytes.splice(1..3, length.iter().copied());
            p256_key(&pem("PRIVATE KEY", &bytes)).err()
        };
        assert_eq!(long(&[0x81, 0x87]), None);
        assert_eq!(long(&[0x82, 0x00, 0x87]), Some(PemError::BadDer("a length or a tag")));
        assert_eq!(long(&[0x84, 0x01, 0x00, 0x00, 0x00]), Some(PemError::BadDer("a length or a tag")));
        // the parameters written out in full
        assert_eq!(read(&edit(&|b| b[41] = 0x30)), Some(PemError::Unsupported("a curve written out in full".into())));
        // bytes after the parameters, in their place
        let mut padded = sec1.clone();
        padded[40] = 0x0b;
        padded.splice(51..51, [0]);
        padded[1] += 1;
        assert_eq!(read(&padded), Some(PemError::BadDer("bytes after the curve")));
    }

    #[test]
    fn a_number_that_is_not_in_one_to_n_minus_one_is_not_a_key() {
        let sec1 = der(EC_SEC1);
        let n = unhex("ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551");
        let with = |scalar: &[u8]| {
            let mut bytes = sec1.clone();
            bytes[7..39].copy_from_slice(scalar);
            p256_key(&pem("EC PRIVATE KEY", &bytes)).err()
        };
        assert_eq!(with(&[0; 32]), Some(PemError::KeyOutOfRange));
        assert_eq!(with(&n), Some(PemError::KeyOutOfRange));
        assert_eq!(with(&[0xff; 32]), Some(PemError::KeyOutOfRange));
        let mut below = n.clone();
        *below.last_mut().unwrap() -= 1;
        assert_eq!(with(&below), None);
        let mut one = [0u8; 32];
        one[31] = 1;
        assert_eq!(with(&one), None);
    }

    #[test]
    fn the_der_of_a_certificate_is_walked_as_far_as_its_key_and_no_further() {
        let leaf = der(LEAF);
        assert_eq!(certificate_p256_key(&leaf).unwrap().to_vec(), unhex(EC_PUBLIC_HEX));
        // the CA certificate holds another key
        let ca = certificate_p256_key(&der(CA)).unwrap();
        assert_ne!(ca.to_vec(), unhex(EC_PUBLIC_HEX));
        assert_eq!(ca[0], 4);
        // every cut, and every change of one byte, ends in an error or in a 65-byte key, never in a panic
        for n in 0..leaf.len() {
            assert!(certificate_p256_key(&leaf[..n]).is_err(), "cut at {n}");
        }
        let mut with_tail = leaf.clone();
        with_tail.push(0);
        assert_eq!(certificate_p256_key(&with_tail), Err(PemError::BadDer("bytes after the certificate")));
        let mut rng = Rng(11);
        for _ in 0..4000 {
            let mut bytes = leaf.clone();
            let at = rng.below(260);
            bytes[at] ^= 1 << rng.below(8);
            if let Ok(key) = certificate_p256_key(&bytes) {
                assert_eq!(key[0], 4);
            }
        }
        // a bit string that is a compressed point, or has unused bits
        let at = leaf.windows(3).position(|w| w == [0x03, 0x42, 0x00]).unwrap();
        let mut compressed = leaf.clone();
        compressed[at + 3] = 2;
        assert_eq!(certificate_p256_key(&compressed), Err(PemError::BadDer("the public key is not an uncompressed P-256 point")));
        let mut unused = leaf.clone();
        unused[at + 2] = 1;
        assert_eq!(certificate_p256_key(&unused), Err(PemError::BadDer("the public key is not an uncompressed P-256 point")));
    }

    #[test]
    fn no_changed_text_makes_it_panic() {
        let mut rng = Rng(13);
        let texts = [EC_SEC1, EC_PKCS8, EC_WITH_PARAMS, LEAF, CA, ED25519_PKCS8, RSA_PKCS1, P384_PKCS8, EC_ENCRYPTED_PKCS8];
        for text in texts {
            for _ in 0..1500 {
                let mut bytes = text.as_bytes().to_vec();
                for _ in 0..1 + rng.below(3) {
                    let at = rng.below(bytes.len());
                    match rng.below(3) {
                        0 => bytes[at] = rng.next() as u8,
                        1 => {
                            bytes.remove(at);
                        }
                        _ => bytes.insert(at, rng.next() as u8),
                    }
                }
                let text = String::from_utf8_lossy(&bytes);
                let _ = certificates(&text);
                let _ = p256_key(&text);
            }
        }
        // and the DER under the blocks, changed in one byte: a key or an error
        for text in [EC_SEC1, EC_PKCS8] {
            let bytes = der(text);
            let label = if text == EC_SEC1 { "EC PRIVATE KEY" } else { "PRIVATE KEY" };
            for at in 0..bytes.len() {
                for bit in [1u8, 0x80] {
                    let mut changed = bytes.clone();
                    changed[at] ^= bit;
                    let _ = p256_key(&pem(label, &changed));
                }
            }
        }
    }

    #[test]
    fn an_error_names_what_was_found_and_holds_no_byte_of_a_key() {
        let key_text = EC_SEC1.lines().nth(1).unwrap();
        let mut errors = Vec::new();
        errors.extend(p256_key(&EC_SEC1.replace("MHcC", "MHcD")).err());
        errors.extend(p256_key(RSA_PKCS8).err());
        errors.extend(p256_key(P384_SEC1).err());
        errors.extend(p256_key(EC_ENCRYPTED_PKCS8).err());
        let mut zero = der(EC_SEC1);
        zero[7..39].fill(0);
        errors.extend(p256_key(&pem("EC PRIVATE KEY", &zero)).err());
        assert_eq!(errors.len(), 5);
        for error in errors {
            for shown in [error.to_string(), format!("{error:?}")] {
                assert!(!shown.contains(&key_text[8..24]), "{shown}");
                assert!(!shown.contains(&EC_PRIVATE_HEX[..16]), "{shown}");
                assert!(!shown.is_empty());
            }
        }
        assert_eq!(PemError::Unsupported("RSA key".into()).to_string(), "not supported: RSA key (only P-256 is)");
        assert_eq!(PemError::Encrypted.to_string(), "the private key is encrypted");
    }

    #[test]
    fn a_block_over_sixteen_mebibytes_is_refused_before_it_is_decoded() {
        let chars = |n: usize| format!("-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n", "A".repeat(n));
        // 2^24 - 1 bytes are 22,369,620 characters: read (and then refused for what it is)
        assert_eq!(certificates(&chars(22_369_620)), Err(PemError::BadDer("a certificate is not a SEQUENCE")));
        assert_eq!(certificates(&chars(22_369_624)), Err(PemError::TooBig));
        assert_eq!(certificates(&chars(40_000_000)), Err(PemError::TooBig));
    }
}
