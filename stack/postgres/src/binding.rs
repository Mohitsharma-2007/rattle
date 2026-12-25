//! Channel binding: what ties the SCRAM proof to the TLS connection it is sent on. No I/O here.
//!
//! The one type of binding is `tls-server-end-point` (RFC 5929 section 4), the only one that PostgreSQL has: a hash
//! of the certificate that the server presented. The client puts the hash of the certificate it saw under its
//! proof, and the server compares it with its own. Someone in the middle who has another certificate, even one that
//! the client's roots trust, can pass the proof on, but the server refuses it. They can also see to it that no
//! binding is offered, by going on to the server without TLS: only `Tls::require_channel_binding` stops that.
//!
//! - The hash is the one of the certificate's signature algorithm, over the whole certificate.
//! - **An algorithm with no single hash that this client knows is an error** (Ed25519, for which RFC 5929 leaves the
//!   binding undefined, and what `x509` reads as `Unknown`: RSASSA-PSS, MD5, SHA-1). libpq fails for Ed25519 as
//!   well. To go on without the binding would let whoever chose the certificate turn it off. RFC 5929 has SHA-256
//!   stand in for MD5 and SHA-1; that rule is not here, because `RootVerifier` has refused such a certificate, as it
//!   does each of the others above, before the password is asked for.

use crate::error::Error;
use x509::algorithm::SignatureAlgorithm;
use x509::Certificate;

/// What the client says about channel binding in its first SCRAM message (the `gs2-cbind-flag` of RFC 5802
/// section 6), and signs with the proof.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChannelBinding {
    /// `n`: the client does not do it. Without TLS there is nothing to bind to.
    NoTls,
    /// `y`: the client does it, and saw no offer of it. A server that did offer it now knows that somebody took the
    /// offer out, and has to refuse.
    NotOffered,
    /// `p=tls-server-end-point`, with the hash from `server_end_point`.
    ServerEndPoint(Vec<u8>),
}

impl ChannelBinding {
    /// The `gs2-header`, which the first message starts with. The name for an `authzid` is never sent.
    pub fn header(&self) -> &'static str {
        match self {
            ChannelBinding::NoTls => "n,,",
            ChannelBinding::NotOffered => "y,,",
            ChannelBinding::ServerEndPoint(_) => "p=tls-server-end-point,,",
        }
    }

    /// The `cbind-input`, which the last message carries in `c=`: the same header, then the hash if there is one.
    pub fn input(&self) -> Vec<u8> {
        let mut input = self.header().as_bytes().to_vec();
        if let ChannelBinding::ServerEndPoint(hash) = self {
            input.extend_from_slice(hash);
        }
        input
    }
}

/// The `tls-server-end-point` of a server's certificate (DER).
pub fn server_end_point(certificate: &[u8]) -> Result<Vec<u8>, Error> {
    let parsed = Certificate::parse(certificate).map_err(|_| Error::Auth("the server's certificate cannot be read, so the password cannot be bound to it"))?;
    match parsed.signature_algorithm.algorithm {
        SignatureAlgorithm::EcdsaSha256 | SignatureAlgorithm::RsaPkcs1Sha256 => Ok(crypto::sha256(certificate).to_vec()),
        SignatureAlgorithm::EcdsaSha384 | SignatureAlgorithm::RsaPkcs1Sha384 => Ok(crypto::sha384(certificate).to_vec()),
        SignatureAlgorithm::EcdsaSha512 | SignatureAlgorithm::RsaPkcs1Sha512 => Ok(crypto::sha512(certificate).to_vec()),
        SignatureAlgorithm::Ed25519 | SignatureAlgorithm::Unknown => {
            Err(Error::Auth("the signature algorithm of the server's certificate has no hash to bind the password with"))
        }
    }
}
