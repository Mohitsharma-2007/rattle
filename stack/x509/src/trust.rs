//! The certificate check of a TLS client: `RootVerifier`, the [`CertVerifier`] that puts `verify` (the chain, the
//! name, the time) and the signature of `CertificateVerify` together, for the roots that the caller trusts. And that of
//! a TLS server that asks who its clients are: [`ClientRootVerifier`], the [`ClientCertVerifier`] that does the same for
//! the chain of a client, which has no name to match.
//!
//! Where `verify` is "is this chain good for this name at this time", this is the answer that `tls::client` needs:
//! the chain, **and** the proof that the server holds the key of its first certificate (RFC 9846 section 4.4.3).
//! Both are done here and nowhere else, and a handshake goes on only after both.
//!
//! What the caller has to give, and what it cannot leave out:
//!
//! - **The roots** ([`Roots`]): the certificates to trust, as DER. There is no default set and no way to say "any".
//!   An empty set trusts nothing: every chain is refused as `UnknownIssuer`.
//! - **The name** is the `ServerName` of the `ClientConfig`, which every handshake has: a verifier is never asked
//!   about "no name".
//! - **The time** is read from the system clock **once** for each handshake, when the verifier is asked (`verify`
//!   is called once for a handshake). A clock before 1970 refuses everything. [`RootVerifier::at`] takes a fixed
//!   time instead, for the caller that knows better (a test with recorded chains, a device with no clock), and it
//!   still checks every certificate against that time.
//! - **Nothing here accepts a chain on a weaker rule for convenience**: there is no verifier that skips a check,
//!   in this crate or in the code that tests it (the tests use this one, with chains that they sign).
//!
//! The refusals keep apart what a user can act on: [`CertError::NotForName`] (a good certificate for another
//! name), `Expired`, `UnknownIssuer` (no path to a root that was given), `BadSignature` (the key does not match
//! the proof), `Unsupported` (an algorithm or a constraint that is not applied), `Bad` (the rest). The mapping from
//! `VerifyError` has no catch-all arm, so a new reason has to be placed on purpose.
//!
//! Signature schemes of `CertificateVerify` that are checked (RFC 9846 section 4.2.3), each only with the kind of
//! key it names: `ecdsa_secp256r1_sha256` (a P-256 key), `ecdsa_secp384r1_sha384` (a P-384 key),
//! `rsa_pss_rsae_sha256` and `rsa_pss_rsae_sha384` (an RSA key of 2048 to 4096 bits; a salt as long as the hash).
//! PKCS#1 v1.5 and SHA-1 signatures are not allowed there in TLS 1.3 and are not offered. On a **certificate** PKCS#1 v1.5
//! is allowed and common, so `CERTIFICATE_SCHEMES` names it, in `signature_algorithms_cert`: some servers end the
//! handshake if no list of the client has the signature of their certificate.
//!
//! Path building and name constraints are `verify`'s, and everything here has them. The certificates after the
//! server's may come in any order: `verify` builds the paths from the server's certificate up and takes the one that
//! works. The name constraints of a CA are applied to the names below it, and so are those of a root (they come in
//! with `Roots::add_der` and count as critical). A name outside them is `Bad`. A critical constraint of a kind not
//! applied (not a host name or an address), and name constraints in the server's own certificate, are `Unsupported`.
//! A call that asks for too much (see the budgets of `verify`) is `Bad`, and no other path is tried.
//!
//! # Clients
//!
//! `ClientRootVerifier` differs in what `Verifier::verify_client` differs in: no name, `clientAuth` for `serverAuth`
//! (if the certificate names its purposes: one that names none is accepted, as that of a server is), every name
//! constraint critical, and less work at most. The roots, the clock, the schemes and the names of the refusals are the
//! same. It says that one of the roots vouches for the client and that the client holds the key; **whether this client
//! may do what it asks for is the application's to decide**, from `ServerConnection::client_certificate`, which
//! `Certificate::parse` reads. So give it the roots of the authority that issues to your clients and no others: with
//! the roots of the public web everybody with a certificate for client use is let in.
//!
//! **Each root may vouch for any name.** The verdict does not say which one did, and the issuer that the client's
//! certificate names does not either: an authority can make a CA with another's name. So if two authorities must not
//! speak for each other's clients (one for each customer, say), give each its own `ServerConfig`. And a root may issue,
//! whatever its certificate says, so the certificate of a single client is not a root: its holder could sign one with
//! somebody else's name. To let in certain certificates only, compare `client_certificate` with them, whole. Which kinds
//! of names a CA's constraints limit is in `verify`, "The chain of a client".
//!
//! Nothing here looks at a revocation: a
//! certificate whose key was stolen is good until it expires, unless the application refuses it.
//!
//! Everything here handles public data (certificates, signatures, names), so nothing claims constant time.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use tls::client::{CertError, CertVerifier, Presented, ServerName};
use tls::client_auth::{ClientCertVerifier, PresentedByClient};

use crate::algorithm::{Curve, PublicKey};
use crate::error::Error;
use crate::verify::{self, TrustAnchor, UnixTime, Verifier, VerifyError};

/// `ecdsa_secp256r1_sha256`, `ecdsa_secp384r1_sha384`, `rsa_pss_rsae_sha256` and `rsa_pss_rsae_sha384`
/// (RFC 9846 section 4.2.3), in the order of preference.
pub const SCHEMES: [u16; 4] = [0x0403, 0x0503, 0x0804, 0x0805];

/// The schemes that `verify` checks on a certificate, in the order of preference: ECDSA with SHA-256 and SHA-384,
/// and RSA PKCS#1 v1.5 with SHA-256, SHA-384 and SHA-512. A server that has only a chain with other signatures, or
/// that takes the list of `SCHEMES` for its certificates when it gets no other, can tell from this what to send.
pub const CERTIFICATE_SCHEMES: [u16; 5] = [0x0403, 0x0503, 0x0401, 0x0501, 0x0601];

/// The most roots in one set: the system's bundles have about 150.
pub const MAX_ROOTS: usize = 1024;

/// Why a certificate could not be added to a set of roots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootsError {
    /// Not a certificate that `Certificate::parse` takes.
    NotACertificate(Error),
    /// The set has `MAX_ROOTS` already.
    TooMany,
}

impl std::fmt::Display for RootsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RootsError::NotACertificate(e) => write!(f, "a root that is not a certificate: {}", e.text()),
            RootsError::TooMany => write!(f, "more than {MAX_ROOTS} roots"),
        }
    }
}

impl std::error::Error for RootsError {}

/// The certificates that are trusted, as the name and the key of each (a root's own validity, extensions and
/// signature are not read: see [`TrustAnchor`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Roots {
    anchors: Vec<Anchor>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Anchor {
    subject: Vec<u8>,
    spki: Vec<u8>,
    name_constraints: Option<Vec<u8>>,
}

impl Roots {
    /// A set that trusts nothing.
    pub fn new() -> Roots {
        Roots::default()
    }

    /// Adds one certificate, DER.
    pub fn add_der(&mut self, der: &[u8]) -> Result<(), RootsError> {
        if self.anchors.len() >= MAX_ROOTS {
            return Err(RootsError::TooMany);
        }
        let anchor = TrustAnchor::from_certificate(der).map_err(RootsError::NotACertificate)?;
        self.anchors.push(Anchor { subject: anchor.subject.to_vec(), spki: anchor.spki.to_vec(), name_constraints: anchor.name_constraints.map(<[u8]>::to_vec) });
        Ok(())
    }

    /// A set of the certificates given, DER each. The first one that is not a certificate is the error.
    pub fn from_der<'a>(certificates: impl IntoIterator<Item = &'a [u8]>) -> Result<Roots, RootsError> {
        let mut roots = Roots::new();
        for der in certificates {
            roots.add_der(der)?;
        }
        Ok(roots)
    }

    pub fn len(&self) -> usize {
        self.anchors.len()
    }

    pub fn is_empty(&self) -> bool {
        self.anchors.is_empty()
    }

    fn anchors(&self) -> Vec<TrustAnchor<'_>> {
        self.anchors.iter().map(|a| TrustAnchor { subject: &a.subject, spki: &a.spki, name_constraints: a.name_constraints.as_deref() }).collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Clock {
    System,
    At(i64),
}

impl Clock {
    fn now(self) -> Result<UnixTime, CertError> {
        match self {
            Clock::At(now) => Ok(now),
            Clock::System => {
                let since = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| CertError::Unknown)?;
                i64::try_from(since.as_secs()).map_err(|_| CertError::Unknown)
            }
        }
        .map(UnixTime)
    }
}

/// Judges a server's certificates and its `CertificateVerify` against `roots` (see the module doc). One of these
/// serves any number of handshakes; the clock is read each time `verify` is called.
#[derive(Clone, Debug)]
pub struct RootVerifier {
    roots: Arc<Roots>,
    clock: Clock,
}

impl RootVerifier {
    /// With the system clock, read once for each handshake.
    pub fn new(roots: Arc<Roots>) -> RootVerifier {
        RootVerifier { roots, clock: Clock::System }
    }

    /// With a fixed time, in seconds since 1970-01-01 00:00:00 UTC.
    pub fn at(roots: Arc<Roots>, now: i64) -> RootVerifier {
        RootVerifier { roots, clock: Clock::At(now) }
    }
}

impl CertVerifier for RootVerifier {
    fn schemes(&self) -> &[u16] {
        &SCHEMES
    }

    fn certificate_schemes(&self) -> &[u16] {
        &CERTIFICATE_SCHEMES
    }

    fn verify(&self, presented: &Presented<'_>) -> Result<(), CertError> {
        let now = self.clock.now()?;
        let name = match presented.name {
            ServerName::Dns(host) => verify::ServerName::dns(host),
            ServerName::Ip(address) => Ok(verify::ServerName::ip(*address)),
        }
        .map_err(refusal)?;
        let anchors = self.roots.anchors();
        let verified = Verifier::new(&anchors, &NO_DENIED_KEYS).verify_server(presented.chain, &name, now).map_err(refusal)?;
        // The key that the chain vouches for is the one that has to have signed the handshake.
        let key = verified.leaf_key().map_err(|_| CertError::Bad)?;
        check_handshake_signature(&key, presented.scheme, presented.signature, presented.signed)
    }

    /// The chain of an earlier handshake, judged as `verify` judges one, at the time of this call and against the roots
    /// of this verifier: a session is not resumed past the end of a certificate of its chain, or for a name that the
    /// chain is not good for. There is no signature to check: the server shows by the session's key who it is.
    fn verify_again(&self, chain: &[&[u8]], name: &ServerName) -> Result<(), CertError> {
        let now = self.clock.now()?;
        let name = match name {
            ServerName::Dns(host) => verify::ServerName::dns(host),
            ServerName::Ip(address) => Ok(verify::ServerName::ip(*address)),
        }
        .map_err(refusal)?;
        let anchors = self.roots.anchors();
        Verifier::new(&anchors, &NO_DENIED_KEYS).verify_server(chain, &name, now).map_err(refusal)?;
        Ok(())
    }
}

/// Judges the certificates of a client and its `CertificateVerify` against `roots` (see "Clients" in the module doc), for
/// `tls::client_auth::ClientAuth`. One of these serves any number of handshakes; the clock is read each time.
#[derive(Clone, Debug)]
pub struct ClientRootVerifier {
    roots: Arc<Roots>,
    clock: Clock,
}

impl ClientRootVerifier {
    /// With the system clock, read once for each handshake.
    pub fn new(roots: Arc<Roots>) -> ClientRootVerifier {
        ClientRootVerifier { roots, clock: Clock::System }
    }

    /// With a fixed time, in seconds since 1970-01-01 00:00:00 UTC.
    pub fn at(roots: Arc<Roots>, now: i64) -> ClientRootVerifier {
        ClientRootVerifier { roots, clock: Clock::At(now) }
    }
}

impl ClientCertVerifier for ClientRootVerifier {
    fn schemes(&self) -> &[u16] {
        SCHEMES.as_slice()
    }

    fn certificate_schemes(&self) -> &[u16] {
        CERTIFICATE_SCHEMES.as_slice()
    }

    fn verify(&self, presented: &PresentedByClient<'_>) -> Result<(), CertError> {
        let now = self.clock.now()?;
        let anchors = self.roots.anchors();
        let verified = Verifier::new(&anchors, &NO_DENIED_KEYS).verify_client(presented.chain, now).map_err(refusal)?;
        // The key that the chain vouches for is the one that has to have signed the handshake.
        let client_key = verified.leaf_key().map_err(|_| CertError::Bad)?;
        check_handshake_signature(&client_key, presented.scheme, presented.signature, presented.signed)
    }
}

/// No key is denied: `Roots` has no list of keys that are not to be trusted (`Verifier::new` takes one; a caller that
/// needs it uses `verify` directly).
const NO_DENIED_KEYS: [[u8; 32]; 0] = [];

/// What a user is told for each reason that `verify` can give. No catch-all arm: a new reason is a compile error
/// here until it is placed.
fn refusal(error: VerifyError) -> CertError {
    match error {
        VerifyError::NotValidForName => CertError::NotForName,
        VerifyError::Expired { .. } | VerifyError::NotYetValid { .. } => CertError::Expired,
        VerifyError::UnknownIssuer => CertError::UnknownIssuer,
        VerifyError::UnsupportedAlgorithm | VerifyError::UnsupportedConstraint => CertError::Unsupported,
        VerifyError::BadSignature => CertError::Bad,
        VerifyError::EmptyChain
        | VerifyError::InvalidName
        | VerifyError::Malformed(_)
        | VerifyError::NotACa
        | VerifyError::PathTooLong
        | VerifyError::ConstraintViolated
        | VerifyError::Distrusted
        | VerifyError::WrongUsage
        | VerifyError::TooMuchWork => CertError::Bad,
    }
}

/// Checks that `signature` is the peer's proof (section 4.5.2) over `signed`, with `key`, in `scheme`.
/// A scheme that does not fit the key is a bad signature, and a scheme that is not in `SCHEMES` is refused.
pub fn check_handshake_signature(key: &PublicKey<'_>, scheme: u16, signature: &[u8], signed: &[u8]) -> Result<(), CertError> {
    use crypto::rsa::{self, Hash};
    let good = match (scheme, key) {
        (0x0403, PublicKey::Ec { curve: Curve::P256, point }) => {
            let key = crypto::p256::VerifyingKey::from_bytes(point).map_err(|_| CertError::Bad)?;
            match crypto::p256::Signature::from_der(signature) {
                Ok(signature) => key.verify(signed, &signature).is_ok(),
                Err(_) => false,
            }
        }
        (0x0503, PublicKey::Ec { curve: Curve::P384, point }) => {
            let key = crypto::p384::VerifyingKey::from_bytes(point).map_err(|_| CertError::Bad)?;
            key.verify(Hash::Sha384, signed, signature).is_ok()
        }
        (0x0804 | 0x0805, PublicKey::Rsa { modulus, exponent }) => {
            let hash = if scheme == 0x0804 { Hash::Sha256 } else { Hash::Sha384 };
            let key = rsa::PublicKey::from_components(modulus, exponent).map_err(|_| CertError::Unsupported)?;
            rsa::verify_pss(&key, hash, hash.len(), signed, signature).is_ok()
        }
        (0x0403 | 0x0503 | 0x0804 | 0x0805, _) => false,
        _ => return Err(CertError::Unsupported),
    };
    if good { Ok(()) } else { Err(CertError::BadSignature) }
}

#[cfg(test)]
pub(crate) fn refusal_for_tests(error: VerifyError) -> CertError {
    refusal(error)
}
