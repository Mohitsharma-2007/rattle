//! Checking the certificate chain of a server (RFC 5280 section 6, RFC 6125 / 9525 for
//! names), for a TLS client, and that of a client, for a TLS server. Bytes in, a verdict out: no input or output, no clock (the
//! caller passes the time), no files (the caller passes the trust anchors).
//!
//! `chain[0]` is the server's certificate. The others may come in any order, and more than one may
//! be a possible issuer of a certificate (a CA that is cross-signed, a key that was renewed). The
//! search builds paths from the server's certificate up: at each step it tries the trust anchors
//! whose name is the issuer name, and then the other certificates of that name, in the order sent,
//! and it goes back and tries the next when a path fails (depth first). A certificate among
//! the others that cannot be read is left out. If no path is good, the error is the one of the path that
//! got furthest.
//!
//! What a chain has to be, and the test of each claim:
//!
//! - Every signature checks out, and the last one with the key of a trust anchor whose
//!   name is the issuer name of the last certificate (`a_changed_signature_byte_is_refused`,
//!   `a_chain_that_ends_in_no_anchor_is_refused`, `an_anchor_with_another_key_is_refused`,
//!   `the_recorded_chains_verify_at_the_time_they_were_recorded`).
//! - The name is a `dNSName` or `iPAddress` of the `subjectAltName` of the first certificate,
//!   and nothing else: no common name, no other name type
//!   (`a_name_is_matched_in_the_alternative_names_only`, `a_dns_name_is_matched_label_by_label`,
//!   `an_ip_address_is_matched_to_ip_entries_only`).
//! - Every certificate is valid at the time, both ends included (`a_certificate_is_valid_from_its_first_to_its_last_second`).
//!   A trust anchor's own validity is not looked at.
//! - Every certificate after the first is a CA: `basicConstraints` with `cA`, and `keyCertSign`
//!   if it has a key usage, and its path length limit counts the intermediates below it that are
//!   not self-issued (`a_certificate_that_is_not_a_ca_is_refused_as_an_issuer`,
//!   `a_path_length_limit_is_kept`).
//! - The first certificate is not a CA (`basicConstraints` without `cA`, `a_server_certificate_that_says_it_is_a_ca_is_refused`),
//!   has `serverAuth` (or any purpose) if it has an extended key
//!   usage, and `digitalSignature` if it has a key usage; a CA has `serverAuth` or any purpose if
//!   it has an extended key usage. A certificate with none of these extensions is taken as
//!   allowed (`the_usages_are_checked_when_they_are_there`).
//! - The name constraints of a CA are applied to the names below it (see `constraints`:
//!   `a_ca_name_constraint_limits_the_names_below_it`); so are those of a trust anchor, to the whole path
//!   (`the_name_constraints_of_a_trust_anchor_are_applied`), always as if critical. The rest of what a trust anchor says
//!   (its path length limit included, its policies, its key usage) is not read. The server's own certificate
//!   may not have name constraints (`a_server_certificate_with_name_constraints_is_refused`).
//! - A key whose SHA-256 hash of its `SubjectPublicKeyInfo` is on the list that the caller gives is refused
//!   wherever it is in the path, the anchor's and the server's included (`a_key_on_the_list_of_denied_keys_is_refused_wherever_it_is_in_the_path`).
//!   The list is an argument and is empty if the caller says so: nothing is denied that was not named.
//! - RSA keys of 2048 to 4096 bits with PKCS#1 v1.5 and SHA-256, 384 or 512, ECDSA with P-256
//!   and SHA-256, and ECDSA with P-384 and SHA-256 or SHA-384. Anything else, RSA-PSS and SHA-1
//!   included, is [`VerifyError::UnsupportedAlgorithm`] (`other_signature_algorithms_are_refused`,
//!   `an_rsa_key_below_2048_bits_is_refused`).
//! - At most 6 intermediates, 100 signature checks, 64 certificates of the pool tried as an issuer,
//!   250,000 comparisons of a name with a name constraint, and 256 certificates besides the server's,
//!   for one call, and `TooMuchWork` when one of them runs out
//!   (`too_many_intermediates_are_refused`, `the_signature_checks_of_one_call_are_limited`,
//!   `the_candidates_that_are_tried_have_a_budget`, `the_name_comparisons_of_a_chain_have_a_budget`,
//!   `a_server_may_send_so_many_certificates_and_no_more`).
//! - No input makes it panic (`no_changed_byte_makes_it_panic`).
//!
//! # The chain of a client
//!
//! [`Verifier::verify_client`] is the same check with the same code, and four differences, each with its test in
//! `tests/client.rs`:
//!
//! - There is no name to match: the verdict is "one of these authorities vouches for this certificate", and who that
//!   is, is what the certificate says.
//! - The purpose is `clientAuth` (or any purpose) where `serverAuth` stands above, for the client's own certificate
//!   and for the CAs above it (`the_purpose_of_a_client_certificate_is_client_auth`).
//! - The name constraints of a CA count as critical, whatever the certificate says. A server is known by a host name or
//!   an address, which are the kinds that are applied; a client may be known by an e-mail name, a URI or its subject, so
//!   a constraint of such a kind is not left out here (`a_name_constraint_that_is_not_applied_fails_the_chain_of_a_client`).
//!   A constraint on host names or addresses limits those alone (RFC 5280 section 4.2.1.10): a CA that may only issue
//!   for `corp.example` can still put any e-mail address, URI, directory name or common name into a certificate, and
//!   the chain is good. So under a CA that is limited that way, take only a `dNSName` or an `iPAddress` for who the
//!   client is.
//! - 32 signature checks and 16 certificates tried as an issuer, not 100 and 64: a client chooses its server, and
//!   anybody can be a client (`a_client_may_cause_less_work_than_a_server`). A P-384 check takes milliseconds.
//!
//! Everything here handles public data (certificates, names, public keys), so the code is
//! plain and makes no claim to take constant time.

use std::net::IpAddr;

use crate::algorithm::{Curve, PublicKey, SignatureAlgorithm, SubjectPublicKeyInfo};
use crate::der::Reader;
use crate::error::Error;
use crate::constraints;
use crate::extensions::{self, ExtendedKeyUsage, NameConstraints};
use crate::hostname;
use crate::name::valid_dns_name;
use crate::Certificate;

/// The most intermediates (certificates between the first and the anchor) that a path may have.
pub const MAX_INTERMEDIATES: usize = 6;
/// The most signature checks that one call makes, the failed ones included.
pub const MAX_SIGNATURE_CHECKS: usize = 100;
/// The most certificates of the pool that one call tries as an issuer, all paths together.
pub const MAX_CANDIDATES: usize = 64;
/// The same two for the chain of a client. Here a stranger chooses the work that a server does.
pub const MAX_CLIENT_SIGNATURE_CHECKS: usize = 32;
pub const MAX_CLIENT_CANDIDATES: usize = 16;
/// The most comparisons of a name with a name constraint that one call makes.
pub const MAX_NAME_COMPARISONS: usize = 250_000;
/// The most certificates a server may send besides its own (more is `TooMuchWork`).
pub const MAX_POOL: usize = 256;

/// Seconds since 1970-01-01 00:00:00 UTC, no leap seconds. The caller reads the clock once
/// for each handshake and passes it. (This is not `time::UnixTime`, a plain number for
/// the parser's results.)
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct UnixTime(pub i64);

/// Why a chain was refused. Each text is fixed and says what to fix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerifyError {
    /// The peer sent no certificate.
    EmptyChain,
    /// The text is not a host name that a certificate can name.
    InvalidName,
    /// A certificate that had to be read is not valid DER or not a certificate this crate takes.
    Malformed(Error),
    /// The chain does not end in a trust anchor, or a certificate is not followed by its issuer.
    UnknownIssuer,
    /// The certificate has no name that matches.
    NotValidForName,
    /// The certificate ended `by_seconds` before the given time.
    Expired { by_seconds: i64 },
    /// The certificate starts `in_seconds` after the given time.
    NotYetValid { in_seconds: i64 },
    /// A signature does not match the key of the issuer.
    BadSignature,
    /// A signature algorithm or a key that this crate does not accept.
    UnsupportedAlgorithm,
    /// An issuer is not a CA, or may not sign certificates.
    NotACa,
    /// More intermediates below a CA than its path length allows.
    PathTooLong,
    /// A name of the chain is outside the name constraints of a CA above it.
    ConstraintViolated,
    /// A CA has a critical name constraint of a kind that is not applied here (not a host name or an address),
    /// or the server's own certificate has name constraints.
    UnsupportedConstraint,
    /// A key of the chain is one that the caller named as not to be trusted.
    Distrusted,
    /// The key usage or the extended key usage does not allow the side of TLS that sent the certificate, or its own
    /// certificate is that of a CA.
    WrongUsage,
    /// More intermediates or signature checks than the limits allow.
    TooMuchWork,
}

impl VerifyError {
    pub fn text(self) -> &'static str {
        match self {
            VerifyError::EmptyChain => "the peer sent no certificate",
            VerifyError::InvalidName => "the server name is not a host name that a certificate can name",
            VerifyError::Malformed(e) => e.text(),
            VerifyError::UnknownIssuer => "the certificate chain does not end in a trusted certificate authority",
            VerifyError::NotValidForName => "the certificate is not valid for the server name",
            VerifyError::Expired { .. } => "a certificate has expired",
            VerifyError::NotYetValid { .. } => "a certificate is not valid yet",
            VerifyError::BadSignature => "a certificate signature does not match its issuer's key",
            VerifyError::UnsupportedAlgorithm => "a certificate uses a signature algorithm or a key that is not supported",
            VerifyError::NotACa => "an issuer in the chain is not a certificate authority",
            VerifyError::PathTooLong => "the chain is longer than a certificate authority allows",
            VerifyError::ConstraintViolated => "a name of the certificate chain is outside the name constraints of a certificate authority",
            VerifyError::UnsupportedConstraint => "a certificate has name constraints of a kind that is not supported",
            VerifyError::Distrusted => "a key in the certificate chain is on the list of keys that are not trusted",
            VerifyError::WrongUsage => "a certificate in the chain is not allowed to be used for this side of TLS",
            VerifyError::TooMuchWork => "the chain is longer, or needs more signature checks, than the limits allow",
        }
    }
}

impl std::fmt::Display for VerifyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.text())?;
        match self {
            VerifyError::Expired { by_seconds } => write!(f, " (by {by_seconds} seconds)"),
            VerifyError::NotYetValid { in_seconds } => write!(f, " (in {in_seconds} seconds)"),
            _ => Ok(()),
        }
    }
}

impl std::error::Error for VerifyError {}

/// The name that the client wants the server to prove. There is no way to say "any name".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServerName<'a> {
    kind: Kind<'a>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind<'a> {
    Dns(&'a str),
    Ip(IpAddr),
}

impl<'a> ServerName<'a> {
    /// A host name, as letters, digits, hyphens and underscores in labels of at most 63
    /// bytes, with the A-label (`xn--`) form for a non-ASCII name. It must not look like an
    /// address: a last label that is all digits (`127.1`) or starts with `0x` is
    /// refused, and so is a trailing dot. Use [`ServerName::ip`] for an address.
    pub fn dns(name: &'a str) -> Result<ServerName<'a>, VerifyError> {
        let last = name.rsplit('.').next().unwrap_or("");
        let looks_like_address = last.bytes().all(|b| b.is_ascii_digit()) || last.starts_with("0x") || last.starts_with("0X");
        if !valid_dns_name(name.as_bytes(), false) || looks_like_address {
            return Err(VerifyError::InvalidName);
        }
        Ok(ServerName { kind: Kind::Dns(name) })
    }

    pub fn ip(address: IpAddr) -> ServerName<'static> {
        ServerName { kind: Kind::Ip(address) }
    }

    pub(crate) fn kind(&self) -> Kind<'a> {
        self.kind
    }
}

/// A trusted certificate authority, as the name, the key and the name constraints of a root
/// certificate. Its validity, its path length limit, its other extensions and its own signature are not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrustAnchor<'a> {
    /// The DER of the subject `Name`, header included.
    pub subject: &'a [u8],
    /// The DER of the `SubjectPublicKeyInfo`, header included.
    pub spki: &'a [u8],
    /// The value of the root's `nameConstraints` extension (the DER of the `NameConstraints`), if it has
    /// one: `None` limits nothing. It is applied to the names of the whole path, as a CA's is, and it is
    /// always taken as critical, so a constraint of a kind that is not applied fails the chain.
    pub name_constraints: Option<&'a [u8]>,
}

impl<'a> TrustAnchor<'a> {
    /// The name and the key of a certificate. The certificate has to parse, and that is all.
    pub fn from_certificate(der: &'a [u8]) -> Result<TrustAnchor<'a>, Error> {
        let cert = Certificate::parse(der)?;
        Ok(TrustAnchor { subject: cert.subject.der(), spki: cert.public_key.der, name_constraints: cert.extensions.name_constraints_value })
    }

    fn key(&self) -> Result<SubjectPublicKeyInfo<'a>, VerifyError> {
        let mut r = Reader::new(self.spki);
        let tlv = r.read().map_err(VerifyError::Malformed)?;
        r.finish().map_err(VerifyError::Malformed)?;
        SubjectPublicKeyInfo::parse(tlv).map_err(VerifyError::Malformed)
    }
}

/// The verdict "this chain is good for this name at this time", or for a client at this time. Only
/// [`Verifier::verify_server`] and [`Verifier::verify_client`] make one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verified {
    leaf_spki: Vec<u8>,
}

impl Verified {
    /// The `SubjectPublicKeyInfo` of the first certificate, which signs the handshake.
    pub fn leaf_spki(&self) -> &[u8] {
        &self.leaf_spki
    }

    /// The same key, read.
    pub fn leaf_key(&self) -> Result<PublicKey<'_>, Error> {
        let mut r = Reader::new(&self.leaf_spki);
        let tlv = r.read()?;
        Ok(SubjectPublicKeyInfo::parse(tlv)?.key)
    }
}

/// Checks chains against a list of trust anchors.
#[derive(Clone, Copy, Debug)]
pub struct Verifier<'a> {
    anchors: &'a [TrustAnchor<'a>],
    denied: &'a [[u8; 32]],
}

/// What a chain is checked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Purpose<'a> {
    /// To be the server of this name.
    Server(&'a ServerName<'a>),
    /// To be a client.
    Client,
}

impl Purpose<'_> {
    fn is_allowed_by(self, eku: &ExtendedKeyUsage<'_>) -> bool {
        match self {
            Purpose::Server(_) => eku.allows_server_auth(),
            Purpose::Client => eku.allows_client_auth(),
        }
    }
}

/// What one call has used of its budgets.
struct Work {
    signatures: usize,
    names: usize,
    candidates: usize,
    most_signatures: usize,
    most_candidates: usize,
}

impl Work {
    fn new(purpose: Purpose<'_>) -> Work {
        let (most_signatures, most_candidates) = match purpose {
            Purpose::Server(_) => (MAX_SIGNATURE_CHECKS, MAX_CANDIDATES),
            Purpose::Client => (MAX_CLIENT_SIGNATURE_CHECKS, MAX_CLIENT_CANDIDATES),
        };
        Work { signatures: 0, names: 0, candidates: 0, most_signatures, most_candidates }
    }

    fn signature(&mut self) -> Result<(), VerifyError> {
        self.signatures += 1;
        if self.signatures > self.most_signatures {
            return Err(VerifyError::TooMuchWork);
        }
        Ok(())
    }

    fn candidate(&mut self) -> Result<(), VerifyError> {
        self.candidates += 1;
        if self.candidates > self.most_candidates {
            return Err(VerifyError::TooMuchWork);
        }
        Ok(())
    }
}

/// What a search needs to know, and does not change.
struct Search<'v, 'a> {
    anchors: &'v [TrustAnchor<'a>],
    denied: &'v [[u8; 32]],
    leaf: Certificate<'a>,
    pool: Vec<Certificate<'a>>,
    purpose: Purpose<'v>,
    now: UnixTime,
}

/// What a search finds out on the way: the budgets, and the error of the path that got furthest.
struct Found {
    work: Work,
    best: Option<(usize, VerifyError)>,
}

impl Found {
    /// A path ended with `error` after `depth` certificates were linked.
    fn failed(&mut self, depth: usize, error: VerifyError) {
        if self.best.is_none_or(|(d, _)| depth > d) {
            self.best = Some((depth, error));
        }
    }
}

impl<'a> Verifier<'a> {
    /// `denied` is the SHA-256 of the `SubjectPublicKeyInfo` of every key that is not to be
    /// trusted, whatever certificate it is in. It may be empty. Nothing is denied that the
    /// caller did not name.
    pub fn new(anchors: &'a [TrustAnchor<'a>], denied: &'a [[u8; 32]]) -> Verifier<'a> {
        Verifier { anchors, denied }
    }

    /// `chain` is the certificates as the server sent them, the server's own first, the others
    /// in any order. A certificate among the others that cannot be read is left out.
    pub fn verify_server(&self, chain: &[&[u8]], name: &ServerName<'_>, now: UnixTime) -> Result<Verified, VerifyError> {
        self.verify(chain, Purpose::Server(name), now)
    }

    /// The same for the certificates that a client sent (see "The chain of a client" in the module doc).
    pub fn verify_client(&self, chain: &[&[u8]], now: UnixTime) -> Result<Verified, VerifyError> {
        self.verify(chain, Purpose::Client, now)
    }

    fn verify(&self, chain: &[&[u8]], purpose: Purpose<'_>, now: UnixTime) -> Result<Verified, VerifyError> {
        let first = *chain.first().ok_or(VerifyError::EmptyChain)?;
        let leaf = Certificate::parse(first).map_err(VerifyError::Malformed)?;
        if let Purpose::Server(name) = purpose {
            if !hostname::matches(&leaf, name) {
                return Err(VerifyError::NotValidForName);
            }
        }
        check_validity(&leaf, now)?;
        check_leaf_usage(&leaf, purpose)?;
        if is_denied(self.denied, leaf.public_key.der) {
            return Err(VerifyError::Distrusted);
        }
        if chain.len() > MAX_POOL + 1 {
            return Err(VerifyError::TooMuchWork);
        }
        let mut pool: Vec<Certificate<'_>> = Vec::new();
        for der in &chain[1..] {
            if let Ok(cert) = Certificate::parse(der) {
                if cert.der != leaf.der && !pool.iter().any(|c| c.der == cert.der) {
                    pool.push(cert);
                }
            }
        }
        let leaf_spki = leaf.public_key.der;
        let search = Search { anchors: self.anchors, denied: self.denied, leaf, pool, purpose, now };
        let mut found = Found { work: Work::new(purpose), best: None };
        if extend(&search, &mut found, &mut Vec::new(), 0)? {
            return Ok(Verified { leaf_spki: leaf_spki.to_vec() });
        }
        Err(found.best.map_or(VerifyError::UnknownIssuer, |(_, e)| e))
    }
}

fn is_denied(denied: &[[u8; 32]], spki: &[u8]) -> bool {
    let hash = crypto::sha256(spki);
    denied.iter().any(|d| *d == hash)
}

/// Looks for an issuer of the last certificate of the path (the server's own, if the path is
/// empty): the trust anchors first, then the others, in the order sent, and each in turn
/// goes on from there. `path` holds the places in the pool of the intermediates found so
/// far, the one next to the server's first. `below` is how many of them are not self-issued.
/// `Ok(true)` is a good path; `Ok(false)` is none; an error is a budget that is used up.
fn extend(search: &Search<'_, '_>, found: &mut Found, path: &mut Vec<usize>, below: u32) -> Result<bool, VerifyError> {
    let current = path.last().map_or(&search.leaf, |&i| &search.pool[i]);
    let depth = path.len();
    let issuer = current.issuer.der();
    for anchor in search.anchors.iter().filter(|a| a.subject == issuer) {
        found.work.signature()?;
        let outcome = if is_denied(search.denied, anchor.spki) {
            Err(VerifyError::Distrusted)
        } else {
            anchor.key().and_then(|k| check_signature(current, &k.key)).and_then(|()| apply_anchor_constraints(search, found, path, anchor))
        };
        match outcome {
            Ok(()) => return Ok(true),
            Err(VerifyError::TooMuchWork) => return Err(VerifyError::TooMuchWork),
            Err(e) => found.failed(depth, e),
        }
    }
    for (i, candidate) in search.pool.iter().enumerate() {
        if candidate.subject.der() != issuer || path.contains(&i) {
            continue;
        }
        found.work.candidate()?;
        if depth + 1 > MAX_INTERMEDIATES {
            found.failed(depth, VerifyError::TooMuchWork);
            continue;
        }
        if let Err(e) = admit(search, found, path, below, current, candidate)? {
            found.failed(depth, e);
            continue;
        }
        path.push(i);
        let next_below = below + u32::from(candidate.subject.der() != candidate.issuer.der());
        if extend(search, found, path, next_below)? {
            return Ok(true);
        }
        path.pop();
    }
    Ok(false)
}

/// Whether `candidate` may issue `current`, as the last intermediate of the path so far:
/// valid, a CA, within its limits, not denied, signed right, and its name constraints met by
/// the names below it. The outer error is a budget used up; the inner one is a reason to refuse.
fn admit(
    search: &Search<'_, '_>,
    found: &mut Found,
    path: &[usize],
    below: u32,
    current: &Certificate<'_>,
    candidate: &Certificate<'_>,
) -> Result<Result<(), VerifyError>, VerifyError> {
    let checked = check_validity(candidate, search.now)
        .and_then(|()| check_ca(candidate, below, search.purpose))
        .and_then(|()| if is_denied(search.denied, candidate.public_key.der) { Err(VerifyError::Distrusted) } else { Ok(()) });
    if let Err(e) = checked {
        return Ok(Err(e));
    }
    found.work.signature()?;
    if let Err(e) = check_signature(current, &candidate.public_key.key) {
        return Ok(Err(e));
    }
    if let Some(nc) = &candidate.extensions.name_constraints {
        let critical = candidate.extensions.name_constraints_critical || search.purpose == Purpose::Client;
        if let Err(e) = apply_below(search, found, path, nc, critical) {
            return if e == VerifyError::TooMuchWork { Err(e) } else { Ok(Err(e)) };
        }
    }
    Ok(Ok(()))
}

/// Applies `nc` to the names below it: those of the first certificate, and those of the intermediates of `path`
/// that are not self-issued.
fn apply_below(search: &Search<'_, '_>, found: &mut Found, path: &[usize], nc: &NameConstraints<'_>, critical: bool) -> Result<(), VerifyError> {
    let below_certs = std::iter::once(&search.leaf).chain(path.iter().map(|&i| &search.pool[i]).filter(|c| c.subject.der() != c.issuer.der()));
    for cert in below_certs {
        constraints::apply(nc, critical, cert, &mut found.work.names)?;
    }
    Ok(())
}

/// The name constraints of the trust anchor, applied to the whole path. A budget that is used up
/// is not a reason to try the next anchor, so it is remembered in `found` and ends the call.
fn apply_anchor_constraints(search: &Search<'_, '_>, found: &mut Found, path: &[usize], anchor: &TrustAnchor<'_>) -> Result<(), VerifyError> {
    let Some(value) = anchor.name_constraints else {
        return Ok(());
    };
    let nc = extensions::name_constraints_of_value(value).map_err(VerifyError::Malformed)?;
    apply_below(search, found, path, &nc, true)
}

/// The certificate is valid from `not_before` to `not_after`, both included.
fn check_validity(cert: &Certificate<'_>, now: UnixTime) -> Result<(), VerifyError> {
    if now.0 < cert.not_before {
        return Err(VerifyError::NotYetValid { in_seconds: cert.not_before.saturating_sub(now.0) });
    }
    if now.0 > cert.not_after {
        return Err(VerifyError::Expired { by_seconds: now.0.saturating_sub(cert.not_after) });
    }
    Ok(())
}

/// What the server's or the client's own certificate has to allow, if it says anything about it.
fn check_leaf_usage(cert: &Certificate<'_>, purpose: Purpose<'_>) -> Result<(), VerifyError> {
    let ext = &cert.extensions;
    if ext.key_usage.is_some_and(|ku| !ku.digital_signature()) {
        return Err(VerifyError::WrongUsage);
    }
    if ext.ext_key_usage.as_ref().is_some_and(|eku| !purpose.is_allowed_by(eku)) {
        return Err(VerifyError::WrongUsage);
    }
    // A certificate that says it is a CA is not a server's or a client's (as in rustls-webpki).
    if ext.basic_constraints.is_some_and(|bc| bc.ca) {
        return Err(VerifyError::WrongUsage);
    }
    // RFC 5280 4.2.1.10: only a CA has them. Not applying them to this certificate, so not trusting it.
    if ext.name_constraints.is_some() {
        return Err(VerifyError::UnsupportedConstraint);
    }
    Ok(())
}

/// What an issuer in the chain has to be. `below` is the number of intermediates under it
/// that are not self-issued.
fn check_ca(cert: &Certificate<'_>, below: u32, purpose: Purpose<'_>) -> Result<(), VerifyError> {
    let ext = &cert.extensions;
    let Some(bc) = ext.basic_constraints.filter(|bc| bc.ca) else {
        return Err(VerifyError::NotACa);
    };
    if ext.key_usage.is_some_and(|ku| !ku.key_cert_sign()) {
        return Err(VerifyError::NotACa);
    }
    if bc.path_len.is_some_and(|limit| below > limit) {
        return Err(VerifyError::PathTooLong);
    }
    if ext.ext_key_usage.as_ref().is_some_and(|eku| !purpose.is_allowed_by(eku)) {
        return Err(VerifyError::WrongUsage);
    }
    Ok(())
}

/// Checks the signature of `cert` with the key of its issuer.
fn check_signature(cert: &Certificate<'_>, key: &PublicKey<'_>) -> Result<(), VerifyError> {
    use crypto::rsa::Hash;
    let (tbs, sig) = (cert.tbs, cert.signature);
    let outcome = match (cert.signature_algorithm.algorithm, key) {
        (SignatureAlgorithm::EcdsaSha256, PublicKey::Ec { curve: Curve::P256, point }) => {
            let key = crypto::p256::VerifyingKey::from_bytes(point).map_err(|_| VerifyError::Malformed(Error::BadPublicKey))?;
            let sig = crypto::p256::Signature::from_der(sig).map_err(|_| VerifyError::BadSignature)?;
            key.verify(tbs, &sig).is_ok()
        }
        (alg @ (SignatureAlgorithm::EcdsaSha256 | SignatureAlgorithm::EcdsaSha384), PublicKey::Ec { curve: Curve::P384, point }) => {
            let hash = if alg == SignatureAlgorithm::EcdsaSha256 { Hash::Sha256 } else { Hash::Sha384 };
            let key = crypto::p384::VerifyingKey::from_bytes(point).map_err(|_| VerifyError::Malformed(Error::BadPublicKey))?;
            key.verify(hash, tbs, sig).is_ok()
        }
        (alg @ (SignatureAlgorithm::RsaPkcs1Sha256 | SignatureAlgorithm::RsaPkcs1Sha384 | SignatureAlgorithm::RsaPkcs1Sha512), PublicKey::Rsa { modulus, exponent }) => {
            let hash = match alg {
                SignatureAlgorithm::RsaPkcs1Sha256 => Hash::Sha256,
                SignatureAlgorithm::RsaPkcs1Sha384 => Hash::Sha384,
                _ => Hash::Sha512,
            };
            let key = crypto::rsa::PublicKey::from_components(modulus, exponent).map_err(|_| VerifyError::UnsupportedAlgorithm)?;
            crypto::rsa::verify_pkcs1_v15(&key, hash, tbs, sig).is_ok()
        }
        // A signature of one family and a key of the other: the pair cannot match.
        (SignatureAlgorithm::EcdsaSha256 | SignatureAlgorithm::EcdsaSha384, PublicKey::Rsa { .. })
        | (SignatureAlgorithm::RsaPkcs1Sha256 | SignatureAlgorithm::RsaPkcs1Sha384 | SignatureAlgorithm::RsaPkcs1Sha512, PublicKey::Ec { curve: Curve::P256 | Curve::P384, .. }) => false,
        _ => return Err(VerifyError::UnsupportedAlgorithm),
    };
    if outcome {
        Ok(())
    } else {
        Err(VerifyError::BadSignature)
    }
}
