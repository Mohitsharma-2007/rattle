//! `RootVerifier`: the chain and the `CertificateVerify` signature together, and what each refusal is called.

use crate::algorithm::{Curve, PublicKey};
use crate::oid;
use crate::trust::{check_handshake_signature, RootVerifier, Roots, RootsError, CERTIFICATE_SCHEMES, MAX_ROOTS, SCHEMES};
use crate::verify::VerifyError;
use super::*;
use crypto::p256::SigningKey;
use std::net::IpAddr;
use std::sync::Arc;
use tls::client::{CertError, CertVerifier, Presented, ServerName};

/// 2026-06-01, inside the validity of everything that `Parts::new` builds.
const NOW: i64 = 1_780_272_000;
const NOT_BEFORE: i64 = 1_767_225_600;
const NOT_AFTER: i64 = 1_798_761_600;
const SIGNED: &[u8] = b"the bytes of section 4.4.3";

fn key(n: u8) -> SigningKey {
    SigningKey::from_bytes(&[n; 32]).unwrap()
}

fn spki(k: &SigningKey) -> Vec<u8> {
    seq(&[&alg(oid::EC_PUBLIC_KEY, Some(&oid_el(oid::SECP256R1))), &bits(0, &k.public_key())])
}

fn sign(parts: &mut Parts, issuer: &SigningKey) -> Vec<u8> {
    let der = parts.build();
    let sig = issuer.sign(crate::Certificate::parse(&der).unwrap().tbs).to_der();
    parts.signature = bits(0, &sig);
    parts.build()
}

fn ca(subject: &str, issuer: &str, subject_key: &SigningKey, issuer_key: &SigningKey) -> Vec<u8> {
    let mut p = Parts::new();
    p.subject = name(subject);
    p.issuer = name(issuer);
    p.spki = spki(subject_key);
    p.exts = Some(vec![basic_constraints(true, None), key_usage_cert_sign()]);
    sign(&mut p, issuer_key)
}

fn server(issuer: &str, issuer_key: &SigningKey, names: &[&[u8]]) -> Vec<u8> {
    let mut p = Parts::new();
    p.issuer = name(issuer);
    p.spki = spki(&key(9));
    p.exts = Some(vec![san(names), key_usage_digital_signature(), eku_server_auth()]);
    sign(&mut p, issuer_key)
}

struct Pki {
    root: Vec<u8>,
    chain: Vec<Vec<u8>>,
}

/// root (key 1), intermediate (key 2), server (key 9) for `example.com` and `192.0.2.7`.
fn pki() -> Pki {
    let root = ca("Root", "Root", &key(1), &key(1));
    let inter = ca("Inter", "Root", &key(2), &key(1));
    let leaf = server("Inter", &key(2), &[&dns("example.com"), &ip_entry(&[192, 0, 2, 7])]);
    Pki { root, chain: vec![leaf, inter] }
}

fn roots(der: &[&[u8]]) -> Arc<Roots> {
    Arc::new(Roots::from_der(der.iter().copied()).unwrap())
}

fn dns_name(host: &str) -> ServerName {
    ServerName::Dns(host.to_string())
}

/// What the verifier says to a server that proves its key with `proof`, in `scheme`.
fn judge(verifier: &RootVerifier, chain: &[Vec<u8>], name: &ServerName, scheme: u16, proof: &[u8]) -> Result<(), CertError> {
    let refs: Vec<&[u8]> = chain.iter().map(|c| c.as_slice()).collect();
    verifier.verify(&Presented { chain: &refs, name, scheme, signature: proof, signed: SIGNED })
}

fn proof() -> Vec<u8> {
    key(9).sign(SIGNED).to_der()
}

fn good(p: &Pki) -> RootVerifier {
    RootVerifier::at(roots(&[&p.root]), NOW)
}

#[test]
fn a_chain_for_the_name_with_the_right_signature_is_accepted_by_name_and_by_address() {
    let p = pki();
    let v = good(&p);
    assert_eq!(judge(&v, &p.chain, &dns_name("example.com"), 0x0403, &proof()), Ok(()));
    let address: IpAddr = "192.0.2.7".parse().unwrap();
    assert_eq!(judge(&v, &p.chain, &ServerName::Ip(address), 0x0403, &proof()), Ok(()));
}

#[test]
fn the_schemes_offered_are_the_four_that_are_checked_and_no_pkcs1_and_no_sha1() {
    let v = good(&pki());
    assert_eq!(v.schemes(), &SCHEMES[..]);
    assert_eq!(SCHEMES, [0x0403, 0x0503, 0x0804, 0x0805]);
    // rsa_pkcs1_sha256 (0x0401), ecdsa_sha1 (0x0203) and ed25519 (0x0807) are not among them, and are refused.
    for scheme in [0x0401u16, 0x0203, 0x0807, 0x0806, 0x0000] {
        assert!(!SCHEMES.contains(&scheme));
        let p = pki();
        assert_eq!(judge(&good(&p), &p.chain, &dns_name("example.com"), scheme, &proof()), Err(CertError::Unsupported), "{scheme:#06x}");
    }
}

#[test]
fn the_schemes_for_certificates_are_those_that_the_chain_check_knows() {
    let v = good(&pki());
    assert_eq!(v.certificate_schemes(), &CERTIFICATE_SCHEMES[..]);
    // ecdsa_secp256r1_sha256, ecdsa_secp384r1_sha384, rsa_pkcs1_sha256, rsa_pkcs1_sha384, rsa_pkcs1_sha512
    assert_eq!(CERTIFICATE_SCHEMES, [0x0403, 0x0503, 0x0401, 0x0501, 0x0601]);
}

#[test]
fn a_certificate_for_another_name_is_not_for_the_name() {
    let p = pki();
    let v = good(&p);
    for host in ["example.org", "www.example.com", "xexample.com", "example.com.evil.test"] {
        assert_eq!(judge(&v, &p.chain, &dns_name(host), 0x0403, &proof()), Err(CertError::NotForName), "{host}");
    }
    let other: IpAddr = "192.0.2.8".parse().unwrap();
    assert_eq!(judge(&v, &p.chain, &ServerName::Ip(other), 0x0403, &proof()), Err(CertError::NotForName));
}

#[test]
fn a_name_that_cannot_be_a_host_name_is_refused_and_not_skipped() {
    let p = pki();
    for host in ["", "exa mple.com", "example.com\0.evil.test", "127.1"] {
        assert_eq!(judge(&good(&p), &p.chain, &dns_name(host), 0x0403, &proof()), Err(CertError::Bad), "{host:?}");
    }
}

#[test]
fn the_time_is_checked_to_the_second_at_both_ends() {
    let p = pki();
    let at = |now| RootVerifier::at(roots(&[&p.root]), now);
    let run = |v: &RootVerifier| judge(v, &p.chain, &dns_name("example.com"), 0x0403, &proof());
    assert_eq!(run(&at(NOT_BEFORE)), Ok(()));
    assert_eq!(run(&at(NOT_AFTER)), Ok(()));
    assert_eq!(run(&at(NOT_BEFORE - 1)), Err(CertError::Expired));
    assert_eq!(run(&at(NOT_AFTER + 1)), Err(CertError::Expired));
}

/// What `verify_again` says of a chain: the question before a session is resumed.
fn again(verifier: &RootVerifier, chain: &[Vec<u8>], name: &ServerName) -> Result<(), CertError> {
    let refs: Vec<&[u8]> = chain.iter().map(|c| c.as_slice()).collect();
    verifier.verify_again(&refs, name)
}

#[test]
fn a_chain_is_judged_again_for_a_resumption_by_time_name_and_roots_and_without_a_signature() {
    let p = pki();
    let at = |now| RootVerifier::at(roots(&[&p.root]), now);
    let name = dns_name("example.com");
    assert_eq!(again(&at(NOW), &p.chain, &name), Ok(()));
    assert_eq!(again(&at(NOW), &p.chain, &ServerName::Ip("192.0.2.7".parse().unwrap())), Ok(()));
    // a session does not outlive its certificate, to the second
    assert_eq!(again(&at(NOT_AFTER), &p.chain, &name), Ok(()));
    assert_eq!(again(&at(NOT_AFTER + 1), &p.chain, &name), Err(CertError::Expired));
    assert_eq!(again(&at(NOT_BEFORE - 1), &p.chain, &name), Err(CertError::Expired));
    // nor is it good for another name, for roots that changed, or for a chain that is not the one that was judged
    assert_eq!(again(&at(NOW), &p.chain, &dns_name("example.org")), Err(CertError::NotForName));
    assert_eq!(again(&at(NOW), &p.chain, &dns_name("exa mple.com")), Err(CertError::Bad));
    assert_eq!(again(&RootVerifier::at(Arc::new(Roots::new()), NOW), &p.chain, &name), Err(CertError::UnknownIssuer));
    assert_eq!(again(&at(NOW), &p.chain[..1], &name), Err(CertError::UnknownIssuer));
    assert_eq!(again(&at(NOW), &[], &name), Err(CertError::Bad));
    let mut changed = p.chain.clone();
    let last = changed[0].len() - 1;
    changed[0][last] ^= 1;
    assert_eq!(again(&at(NOW), &changed, &name), Err(CertError::Bad));
}

#[test]
fn the_system_clock_is_used_when_no_time_is_given() {
    // The certificates of `Parts::new` end in 2027-01-01, so on a clock that is right they are valid only until
    // then. What this test needs is that the clock and not a fixed time decides: it judges a chain that is valid
    // for the whole range of times (1970 to the year 9999) against the real clock, and one that ended in 2027.
    let forever = |subject_key: &SigningKey| {
        let mut p = Parts::new();
        p.validity = seq(&[&utc("700101000000Z"), &generalized("99991231235959Z")]);
        p.issuer = name("Root");
        p.spki = spki(subject_key);
        p.exts = Some(vec![san(&[&dns("example.com")]), key_usage_digital_signature(), eku_server_auth()]);
        sign(&mut p, &key(1))
    };
    let mut root = Parts::new();
    root.subject = name("Root");
    root.issuer = name("Root");
    root.spki = spki(&key(1));
    root.exts = Some(vec![basic_constraints(true, None), key_usage_cert_sign()]);
    let root = sign(&mut root, &key(1));
    let leaf = forever(&key(9));
    let v = RootVerifier::new(roots(&[&root]));
    assert_eq!(judge(&v, &[leaf], &dns_name("example.com"), 0x0403, &proof()), Ok(()));
    // A certificate that ended before the year 2027 is refused by the real clock (the tests run in 2026 or later;
    // this one ended in 2020).
    let mut old = Parts::new();
    old.validity = seq(&[&utc("200101000000Z"), &utc("200102000000Z")]);
    old.issuer = name("Root");
    old.spki = spki(&key(9));
    let old = sign(&mut old, &key(1));
    assert_eq!(judge(&v, &[old], &dns_name("example.com"), 0x0403, &proof()), Err(CertError::Expired));
}

#[test]
fn a_chain_that_ends_in_a_root_that_was_not_given_has_no_issuer() {
    let p = pki();
    let other = ca("Other Root", "Other Root", &key(1), &key(1));
    assert_eq!(judge(&RootVerifier::at(roots(&[&other]), NOW), &p.chain, &dns_name("example.com"), 0x0403, &proof()), Err(CertError::UnknownIssuer));
    // No roots at all trusts nothing.
    let none = RootVerifier::at(Arc::new(Roots::new()), NOW);
    assert_eq!(judge(&none, &p.chain, &dns_name("example.com"), 0x0403, &proof()), Err(CertError::UnknownIssuer));
    // The right name of a root with another key is not that root.
    let imposter = ca("Root", "Root", &key(5), &key(5));
    assert_eq!(judge(&RootVerifier::at(roots(&[&imposter]), NOW), &p.chain, &dns_name("example.com"), 0x0403, &proof()), Err(CertError::Bad));
}

#[test]
fn a_server_that_does_not_hold_the_key_of_its_certificate_is_refused_after_the_chain_is_good() {
    let p = pki();
    let v = good(&p);
    let name = dns_name("example.com");
    // Signed with another key.
    let wrong_key = key(10).sign(SIGNED).to_der();
    assert_eq!(judge(&v, &p.chain, &name, 0x0403, &wrong_key), Err(CertError::BadSignature));
    // Signed over other bytes.
    let wrong_bytes = key(9).sign(b"other bytes").to_der();
    assert_eq!(judge(&v, &p.chain, &name, 0x0403, &wrong_bytes), Err(CertError::BadSignature));
    // Not a signature at all, and an empty one.
    assert_eq!(judge(&v, &p.chain, &name, 0x0403, &[1, 2, 3]), Err(CertError::BadSignature));
    assert_eq!(judge(&v, &p.chain, &name, 0x0403, &[]), Err(CertError::BadSignature));
    // A scheme for another kind of key than the certificate has: P-384, RSA.
    for scheme in [0x0503, 0x0804, 0x0805] {
        assert_eq!(judge(&v, &p.chain, &name, scheme, &proof()), Err(CertError::BadSignature), "{scheme:#06x}");
    }
}

#[test]
fn the_proof_is_checked_with_the_key_of_the_first_certificate_and_of_no_other() {
    // The chain is good, and the server proves the key of its intermediate (key 2), which it does not hold.
    let p = pki();
    let by_inter = key(2).sign(SIGNED).to_der();
    assert_eq!(judge(&good(&p), &p.chain, &dns_name("example.com"), 0x0403, &by_inter), Err(CertError::BadSignature));
}

#[test]
fn a_bad_signature_in_the_chain_is_refused_before_the_proof_is_looked_at() {
    let mut p = pki();
    let last = p.chain[1].len() - 1;
    p.chain[1][last] ^= 1;
    assert_eq!(judge(&good(&p), &p.chain, &dns_name("example.com"), 0x0403, &proof()), Err(CertError::Bad));
}

#[test]
fn each_reason_of_the_chain_check_has_its_answer() {
    use crate::error::Error;
    let table = [
        (VerifyError::EmptyChain, CertError::Bad),
        (VerifyError::InvalidName, CertError::Bad),
        (VerifyError::Malformed(Error::Truncated), CertError::Bad),
        (VerifyError::UnknownIssuer, CertError::UnknownIssuer),
        (VerifyError::NotValidForName, CertError::NotForName),
        (VerifyError::Expired { by_seconds: 1 }, CertError::Expired),
        (VerifyError::NotYetValid { in_seconds: 1 }, CertError::Expired),
        (VerifyError::BadSignature, CertError::Bad),
        (VerifyError::UnsupportedAlgorithm, CertError::Unsupported),
        (VerifyError::NotACa, CertError::Bad),
        (VerifyError::PathTooLong, CertError::Bad),
        (VerifyError::ConstraintViolated, CertError::Bad),
        (VerifyError::Distrusted, CertError::Bad),
        (VerifyError::UnsupportedConstraint, CertError::Unsupported),
        (VerifyError::WrongUsage, CertError::Bad),
        (VerifyError::TooMuchWork, CertError::Bad),
    ];
    // The three that a user acts on are three answers, and none of them is the catch-all.
    assert!(CertError::NotForName != CertError::Expired && CertError::Expired != CertError::UnknownIssuer);
    assert!(CertError::NotForName != CertError::UnknownIssuer && CertError::Bad != CertError::NotForName);
    for (reason, answer) in table {
        assert_eq!(super::super::trust::refusal_for_tests(reason), answer, "{reason:?}");
    }
}

#[test]
fn the_name_constraints_of_a_certificate_authority_are_applied() {
    let p = pki();
    let chain_with = |excluded: &str| {
        let mut constrained = Parts::new();
        constrained.subject = name("Inter");
        constrained.issuer = name("Root");
        constrained.spki = spki(&key(2));
        constrained.exts = Some(vec![basic_constraints(true, None), key_usage_cert_sign(), name_constraints_excluding(excluded)]);
        let inter = sign(&mut constrained, &key(1));
        vec![p.chain[0].clone(), inter]
    };
    // A constraint that excludes the name that was asked for refuses the chain, and one that excludes another name
    // does not.
    assert_eq!(judge(&good(&p), &chain_with("example.com"), &dns_name("example.com"), 0x0403, &proof()), Err(CertError::Bad));
    assert_eq!(judge(&good(&p), &chain_with("evil.test"), &dns_name("example.com"), 0x0403, &proof()), Ok(()));
}

#[test]
fn the_name_constraints_of_a_root_that_the_caller_trusts_are_applied() {
    let p = pki();
    let root_with = |excluded: &str| {
        let mut constrained = Parts::new();
        constrained.subject = name("Root");
        constrained.issuer = name("Root");
        constrained.spki = spki(&key(1));
        constrained.exts = Some(vec![basic_constraints(true, None), key_usage_cert_sign(), name_constraints_excluding(excluded)]);
        sign(&mut constrained, &key(1))
    };
    let verifier = |root: &[u8]| RootVerifier::at(roots(&[root]), NOW);
    assert_eq!(judge(&verifier(&root_with("example.com")), &p.chain, &dns_name("example.com"), 0x0403, &proof()), Err(CertError::Bad));
    assert_eq!(judge(&verifier(&root_with("evil.test")), &p.chain, &dns_name("example.com"), 0x0403, &proof()), Ok(()));
}

#[test]
fn roots_are_certificates_and_at_most_a_thousand_and_twenty_four() {
    let p = pki();
    let mut set = Roots::new();
    assert!(set.is_empty());
    set.add_der(&p.root).unwrap();
    assert_eq!(set.len(), 1);
    assert!(matches!(set.add_der(&[1, 2, 3]), Err(RootsError::NotACertificate(_))));
    assert!(matches!(set.add_der(&[]), Err(RootsError::NotACertificate(_))));
    assert_eq!(set.len(), 1, "a refused certificate is not added");
    let mut full = Roots::new();
    for _ in 0..MAX_ROOTS {
        full.add_der(&p.root).unwrap();
    }
    assert_eq!(full.add_der(&p.root), Err(RootsError::TooMany));
    assert_eq!(full.len(), MAX_ROOTS);
    assert!(Roots::from_der([&p.root[..], &[0u8][..]]).is_err());
}

#[test]
fn the_handshake_signature_of_a_p256_key_is_checked_and_only_for_its_scheme() {
    let k = key(9);
    let point = k.public_key();
    let ec = PublicKey::Ec { curve: Curve::P256, point: &point };
    let signature = k.sign(SIGNED).to_der();
    assert_eq!(check_handshake_signature(&ec, 0x0403, &signature, SIGNED), Ok(()));
    assert_eq!(check_handshake_signature(&ec, 0x0403, &signature, b"other"), Err(CertError::BadSignature));
    let mut flipped = signature.clone();
    let last = flipped.len() - 1;
    flipped[last] ^= 1;
    assert_eq!(check_handshake_signature(&ec, 0x0403, &flipped, SIGNED), Err(CertError::BadSignature));
    assert_eq!(check_handshake_signature(&ec, 0x0503, &signature, SIGNED), Err(CertError::BadSignature));
    assert_eq!(check_handshake_signature(&ec, 0x0804, &signature, SIGNED), Err(CertError::BadSignature));
    assert_eq!(check_handshake_signature(&ec, 0x0401, &signature, SIGNED), Err(CertError::Unsupported));
    // A point that is not on the curve is a bad certificate, not a bad signature.
    let off = {
        let mut p = point;
        p[64] ^= 1;
        p
    };
    let bad = PublicKey::Ec { curve: Curve::P256, point: &off };
    assert_eq!(check_handshake_signature(&bad, 0x0403, &signature, SIGNED), Err(CertError::Bad));
    // Ed25519 and unknown keys cannot sign a TLS 1.3 handshake here.
    assert_eq!(check_handshake_signature(&PublicKey::Ed25519(&[0; 32]), 0x0403, &signature, SIGNED), Err(CertError::BadSignature));
}
