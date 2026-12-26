//! `Verifier::verify_client` and `ClientRootVerifier`: a chain that a client sent, and its `CertificateVerify`.

use super::verify::{anchor_of, ca, ca_exts, key, sign, spki, NOT_AFTER, NOT_BEFORE, NOW};
use super::*;
use crate::oid;
use crate::trust::{ClientRootVerifier, Roots, CERTIFICATE_SCHEMES, SCHEMES};
use crate::verify::{Verifier, VerifyError, MAX_CLIENT_CANDIDATES, MAX_CLIENT_SIGNATURE_CHECKS};
use std::sync::Arc;
use tls::client::CertError;
use tls::client_auth::{ClientCertVerifier, PresentedByClient};

const SIGNED: &[u8] = b"the bytes of section 4.5.2";

/// `[1] rfc822Name`
fn email(address: &str) -> Vec<u8> {
    tlv(0x81, address.as_bytes())
}

fn client_exts() -> Vec<Vec<u8>> {
    vec![san(&[&email("ann@corp.example")]), key_usage_digital_signature(), eku(&[oid::CLIENT_AUTH])]
}

/// The certificate of key 9 with these extensions, issued by "Inter" (key 2).
fn client(exts: Vec<Vec<u8>>) -> Vec<u8> {
    let mut p = Parts::new();
    p.issuer = name("Inter");
    p.subject = name("Ann");
    p.spki = spki(&key(9));
    p.exts = Some(exts);
    sign(&mut p, &key(2))
}

fn root() -> Vec<u8> {
    ca("Root", "Root", &key(1), &key(1), ca_exts(None))
}

/// The CA "Inter", with these extensions besides those of a CA.
fn inter(more: Vec<Vec<u8>>) -> Vec<u8> {
    ca("Inter", "Root", &key(2), &key(1), [ca_exts(Some(0)), more].concat())
}

/// What the check of the chain alone says.
fn check(leaf: Vec<u8>, inter: Vec<u8>) -> Result<(), VerifyError> {
    let root = root();
    Verifier::new(&[anchor_of(&root)], &[]).verify_client(&[&leaf, &inter], NOW).map(|verified| {
        assert_eq!(verified.leaf_spki(), spki(&key(9)));
    })
}

/// What a server that trusts `root` says at `now` to a client that sends `chain` and signs with `signer`.
fn judge(root: &[u8], now: i64, chain: &[&[u8]], signer: u8) -> Result<(), CertError> {
    let verifier = ClientRootVerifier::at(Arc::new(Roots::from_der([root]).unwrap()), now);
    let signature = key(signer).sign(SIGNED).to_der();
    verifier.verify(&PresentedByClient { chain, scheme: 0x0403, signature: &signature, signed: SIGNED })
}

#[test]
fn a_client_with_a_chain_to_the_root_and_the_right_key_is_accepted_and_each_wrong_one_is_told_why() {
    let (root, leaf, inter) = (root(), client(client_exts()), inter(vec![]));
    let chain = [&leaf[..], &inter];
    assert_eq!(judge(&root, NOW.0, &chain, 9), Ok(()));
    // Old, and not valid yet.
    assert_eq!(judge(&root, NOT_AFTER, &chain, 9), Ok(()));
    assert_eq!(judge(&root, NOT_AFTER + 1, &chain, 9), Err(CertError::Expired));
    assert_eq!(judge(&root, NOT_BEFORE, &chain, 9), Ok(()));
    assert_eq!(judge(&root, NOT_BEFORE - 1, &chain, 9), Err(CertError::Expired));
    // A root that the server does not have, one with the right name and another key, and a chain with a hole.
    let other = ca("Other", "Other", &key(1), &key(1), ca_exts(None));
    assert_eq!(judge(&other, NOW.0, &chain, 9), Err(CertError::UnknownIssuer));
    let imposter = ca("Root", "Root", &key(5), &key(5), ca_exts(None));
    assert_eq!(judge(&imposter, NOW.0, &chain, 9), Err(CertError::Bad));
    assert_eq!(judge(&root, NOW.0, &chain[..1], 9), Err(CertError::UnknownIssuer));
    assert_eq!(judge(&root, NOW.0, &[], 9), Err(CertError::Bad));
    // Another key signed: a stranger's, and that of the client's own issuer.
    assert_eq!(judge(&root, NOW.0, &chain, 10), Err(CertError::BadSignature));
    assert_eq!(judge(&root, NOW.0, &chain, 2), Err(CertError::BadSignature));
}

#[test]
fn a_server_without_roots_knows_no_client() {
    let (leaf, inter) = (client(client_exts()), inter(vec![]));
    let verifier = ClientRootVerifier::at(Arc::new(Roots::new()), NOW.0);
    let signature = key(9).sign(SIGNED).to_der();
    let presented = PresentedByClient { chain: &[&leaf, &inter], scheme: 0x0403, signature: &signature, signed: SIGNED };
    assert_eq!(verifier.verify(&presented), Err(CertError::UnknownIssuer));
}

#[test]
fn a_client_verifier_reads_the_system_clock_and_offers_the_schemes_that_are_checked() {
    let dated = |from: &str, to: Vec<u8>| {
        let mut p = Parts::new();
        p.validity = seq(&[&utc(from), &to]);
        p.issuer = name("Root");
        p.spki = spki(&key(9));
        p.exts = Some(client_exts());
        sign(&mut p, &key(1))
    };
    let verifier = ClientRootVerifier::new(Arc::new(Roots::from_der([&root()[..]]).unwrap()));
    assert_eq!((verifier.schemes(), verifier.certificate_schemes()), (&SCHEMES[..], &CERTIFICATE_SCHEMES[..]));
    let signature = key(9).sign(SIGNED).to_der();
    let judge = |leaf: Vec<u8>| {
        verifier.verify(&PresentedByClient { chain: &[&leaf], scheme: 0x0403, signature: &signature, signed: SIGNED })
    };
    assert_eq!(judge(dated("700101000000Z", generalized("99991231235959Z"))), Ok(()));
    assert_eq!(judge(dated("200101000000Z", utc("200102000000Z"))), Err(CertError::Expired));
}

#[test]
fn the_purpose_of_a_client_certificate_is_client_auth() {
    let with = |purposes: Option<&[&[u8]]>| {
        let mut exts = client_exts();
        exts.pop();
        exts.extend(purposes.map(eku));
        exts
    };
    let ca_with = |purposes: &[&[u8]]| inter(vec![eku(purposes)]);
    let wrong = Err(VerifyError::WrongUsage);
    // The client's own: any purpose, both, none said; not that of a server alone.
    for purposes in [None, Some(&[oid::ANY_EXTENDED_KEY_USAGE][..]), Some(&[oid::SERVER_AUTH, oid::CLIENT_AUTH])] {
        assert_eq!(check(client(with(purposes)), inter(vec![])), Ok(()), "{purposes:?}");
    }
    assert_eq!(check(client(with(Some(&[oid::SERVER_AUTH]))), inter(vec![])), wrong);
    // A CA that may only issue to servers.
    assert_eq!(check(client(client_exts()), ca_with(&[oid::CLIENT_AUTH])), Ok(()));
    assert_eq!(check(client(client_exts()), ca_with(&[oid::SERVER_AUTH])), wrong);
    // A key that is not for signatures, and a CA in the place of a client.
    let mut exts = client_exts();
    exts[1] = key_usage_key_encipherment();
    assert_eq!(check(client(exts), inter(vec![])), wrong);
    let mut exts = client_exts();
    exts.push(basic_constraints(true, None));
    assert_eq!(check(client(exts), inter(vec![])), wrong);
    // The certificate of a client is not that of a server.
    let (root, leaf, inter) = (root(), client(vec![san(&[&dns("example.com")]), eku(&[oid::CLIENT_AUTH])]), inter(vec![]));
    let host = crate::verify::ServerName::dns("example.com").unwrap();
    let as_server = Verifier::new(&[anchor_of(&root)], &[]).verify_server(&[&leaf, &inter], &host, NOW);
    assert_eq!(as_server.unwrap_err(), VerifyError::WrongUsage);
}

#[test]
fn a_name_constraint_that_is_not_applied_fails_the_chain_of_a_client() {
    // The CA may issue for one domain of e-mail addresses only. This crate does not compare those, so it must not say
    // that Ann is who the certificate says, even where the CA did not mark the constraint as critical.
    let limit = |critical: bool, subtree: Vec<u8>| {
        inter(vec![ext(oid::NAME_CONSTRAINTS, critical, &seq(&[&tlv(0xA0, &seq(&[&subtree]))]))])
    };
    for critical in [true, false] {
        let elsewhere = limit(critical, email("other.example"));
        assert_eq!(check(client(client_exts()), elsewhere), Err(VerifyError::UnsupportedConstraint), "{critical}");
        // Host names are applied, as for a server.
        let host = |host: &str| client(vec![san(&[&dns(host)]), eku(&[oid::CLIENT_AUTH])]);
        assert_eq!(check(host("a.corp.example"), limit(critical, dns("corp.example"))), Ok(()));
        let outside = check(host("a.other.example"), limit(critical, dns("corp.example")));
        assert_eq!(outside, Err(VerifyError::ConstraintViolated));
        // And they limit host names alone (which the module doc of `verify` warns of).
        assert_eq!(check(client(client_exts()), limit(critical, dns("corp.example"))), Ok(()));
    }
}

#[test]
fn a_client_may_cause_less_work_than_a_server() {
    let (root, leaf) = (root(), client(client_exts()));
    // Certificates of the right name and another key, and then the right one.
    let sent = |wrong: usize| {
        let wrong = (0..wrong).map(|i| ca("Inter", "Root", &key(20 + i as u8), &key(1), ca_exts(Some(0))));
        let chain: Vec<Vec<u8>> = std::iter::once(leaf.clone()).chain(wrong).chain([inter(vec![])]).collect();
        let refs: Vec<&[u8]> = chain.iter().map(|c| c.as_slice()).collect();
        Verifier::new(&[anchor_of(&root)], &[]).verify_client(&refs, NOW).map(|_| ())
    };
    assert_eq!(sent(MAX_CLIENT_CANDIDATES - 1), Ok(()));
    assert_eq!(sent(MAX_CLIENT_CANDIDATES), Err(VerifyError::TooMuchWork));
    // Roots of the right name and another key.
    let given = |wrong: usize| {
        let wrong: Vec<Vec<u8>> =
            (0..wrong).map(|i| ca("Inter", "Inter", &key(20 + i as u8), &key(20 + i as u8), ca_exts(None))).collect();
        let anchors: Vec<_> = wrong.iter().map(|c| anchor_of(c)).collect();
        Verifier::new(&anchors, &[]).verify_client(&[&leaf], NOW).map(|_| ())
    };
    assert_eq!(given(MAX_CLIENT_SIGNATURE_CHECKS), Err(VerifyError::BadSignature));
    assert_eq!(given(MAX_CLIENT_SIGNATURE_CHECKS + 1), Err(VerifyError::TooMuchWork));
}
