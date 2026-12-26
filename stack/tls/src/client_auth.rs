//! Who the client is, by certificate (RFC 9846 sections 4.4.2 and 4.5): what a server asks for, and the
//! [`ClientCertVerifier`] that judges what the client presents. The state machine is `connection`'s.
//!
//! **This crate does not check certificate chains.** `connection` reads the client's chain and `CertificateVerify`
//! and hands them to the verifier that the caller put into [`ClientAuth`]; the client is known only if that says yes.
//! `x509::trust::ClientRootVerifier` is one that builds a path to the roots that the caller gives.
//!
//! | `ServerConfig::client_auth` | The server | A client with no certificate | One with a certificate that is refused |
//! |---|---|---|---|
//! | `Off` | does not ask | goes on | cannot come: `unexpected_message` |
//! | `Optional` | asks | goes on, and `client_certificate()` is `None` | the alert of the refusal |
//! | `Required` | asks | `certificate_required` | the alert of the refusal |
//!
//! With `Optional` a certificate that was refused does not count as none (section 4.5.1.3 would allow that): a client
//! whose certificate has expired is told so, and is not taken for a stranger.

use crate::client::CertError;

/// What the client presented, for the verifier to judge.
#[derive(Clone, Copy, Debug)]
pub struct PresentedByClient<'a> {
    /// The `Certificate` message's list, DER, the client's own first. Never empty.
    pub chain: &'a [&'a [u8]],
    /// The `SignatureScheme` of `CertificateVerify`; it is one of `ClientCertVerifier::schemes`.
    pub scheme: u16,
    pub signature: &'a [u8],
    /// The bytes that the signature is over (section 4.5.2): 64 spaces, the context string of a client, a zero byte
    /// and the transcript hash up to the client's `Certificate`. The key of the first certificate must have signed them.
    pub signed: &'a [u8],
}

/// Judges the certificate chain of a client and the signature that proves that it holds the key. A handshake with a
/// client that presents a certificate goes on only if `verify` says `Ok`.
pub trait ClientCertVerifier: Send + Sync {
    /// The signature schemes that `verify` can check, in the order of preference: they go into the
    /// `signature_algorithms` of the `CertificateRequest`, and a `CertificateVerify` with another scheme is refused
    /// before `verify` runs. If the list is empty, every handshake fails with `internal_error`.
    fn schemes(&self) -> &[u16];
    /// The schemes that `verify` can check on the certificates of the chain, for `signature_algorithms_cert`. If the
    /// list is empty (as here), the extension is not sent, and `schemes` speaks for the certificates too.
    fn certificate_schemes(&self) -> &[u16] {
        &[]
    }
    /// Both the chain (to a root, for a client) and the signature over `presented.signed`: neither is done anywhere
    /// else. A stranger chose every byte of `presented` but `signed`.
    fn verify(&self, presented: &PresentedByClient<'_>) -> Result<(), CertError>;
}

/// Whether a server asks its clients for a certificate (see the module doc).
#[derive(Default)]
pub enum ClientAuth {
    /// The server does not ask.
    #[default]
    Off,
    /// The server asks, and lets a client in that has none.
    Optional(Box<dyn ClientCertVerifier>),
    /// The server asks, and refuses a client that has none. (A client is refused in the handshake: over QUIC, wait for
    /// `QuicHandshake::is_complete` before anything is sent that not everybody may see. Over records `write` waits.)
    Required(Box<dyn ClientCertVerifier>),
}

impl ClientAuth {
    pub(crate) fn verifier(&self) -> Option<&dyn ClientCertVerifier> {
        match self {
            ClientAuth::Off => None,
            ClientAuth::Optional(verifier) | ClientAuth::Required(verifier) => Some(&**verifier),
        }
    }

    pub(crate) fn is_required(&self) -> bool {
        matches!(self, ClientAuth::Required(_))
    }
}

#[cfg(test)]
pub(crate) mod harness {
    use super::*;
    use crate::client::ECDSA_SECP256R1_SHA256;

    /// Knows one client: the chain's first certificate must be exactly these bytes, and the signature must verify under
    /// this P-256 key. For the tests only.
    pub(crate) struct Known {
        pub leaf: Vec<u8>,
        pub key: crypto::p256::VerifyingKey,
    }

    impl ClientCertVerifier for Known {
        fn schemes(&self) -> &[u16] {
            &[ECDSA_SECP256R1_SHA256]
        }

        fn verify(&self, p: &PresentedByClient<'_>) -> Result<(), CertError> {
            if p.chain[0] != self.leaf {
                return Err(CertError::UnknownIssuer);
            }
            let signature = crypto::p256::Signature::from_der(p.signature).map_err(|_| CertError::BadSignature)?;
            self.key.verify(p.signed, &signature).map_err(|_| CertError::BadSignature)
        }
    }
}
