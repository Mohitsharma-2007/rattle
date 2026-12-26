// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! A root and a server certificate for 127.0.0.1, made here: no `openssl`, no files. Keys and dates are fixed.

use client::Roots;
use crypto::p256::SigningKey;
use std::sync::Arc;
use x509::oid;

fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    let n = content.len();
    match n {
        0..=0x7f => out.push(n as u8),
        0x80..=0xff => out.extend([0x81, n as u8]),
        _ => out.extend([0x82, (n >> 8) as u8, n as u8]),
    }
    out.extend_from_slice(content);
    out
}

fn seq(items: &[&[u8]]) -> Vec<u8> {
    tlv(0x30, &items.concat())
}

fn id(content: &[u8]) -> Vec<u8> {
    tlv(0x06, content)
}

fn bits(unused: u8, bytes: &[u8]) -> Vec<u8> {
    tlv(0x03, &[&[unused][..], bytes].concat())
}

fn critical(oid: &[u8], value: &[u8]) -> Vec<u8> {
    seq(&[&id(oid), &tlv(0x01, &[0xFF]), &tlv(0x04, value)])
}

pub fn key(n: u8) -> SigningKey {
    SigningKey::from_bytes(&[n; 32]).unwrap()
}

/// A certificate for `subject`, signed by `issuer`, with these extensions.
fn certificate(cn: &str, subject: &SigningKey, issuer: &SigningKey, extensions: &[&[u8]]) -> Vec<u8> {
    let name = |cn: &str| seq(&[&tlv(0x31, &seq(&[&id(oid::COMMON_NAME), &tlv(0x0C, cn.as_bytes())]))]);
    let spki = seq(&[&seq(&[&id(oid::EC_PUBLIC_KEY), &id(oid::SECP256R1)]), &bits(0, &subject.public_key())]);
    let algorithm = seq(&[&id(oid::ECDSA_WITH_SHA256)]);
    let dates = seq(&[&tlv(0x17, b"250101000000Z"), &tlv(0x17, b"491231235959Z")]);
    let signed = seq(&[
        &tlv(0xA0, &tlv(0x02, &[2])),
        &tlv(0x02, &[1]),
        &algorithm,
        &name("Test Root"),
        &dates,
        &name(cn),
        &spki,
        &tlv(0xA3, &seq(extensions)),
    ]);
    let signature = issuer.sign(&signed).to_der();
    seq(&[&signed, &algorithm, &bits(0, &signature)])
}

/// The text of a `.p8` file with key `n`: PKCS#8 around SEC1.
pub fn p8(n: u8) -> String {
    let inner = seq(&[&tlv(0x02, &[1]), &tlv(0x04, &[n; 32])]);
    let der = seq(&[&tlv(0x02, &[0]), &seq(&[&id(oid::EC_PUBLIC_KEY), &id(oid::SECP256R1)]), &tlv(0x04, &inner)]);
    let mut text = session::base64url::encode(&der).replace('-', "+").replace('_', "/");
    text.extend(std::iter::repeat_n('=', (4 - text.len() % 4) % 4));
    let lines: Vec<&str> = text.as_bytes().chunks(64).map(|line| std::str::from_utf8(line).unwrap()).collect();
    format!("-----BEGIN {0}-----\n{1}\n-----END {0}-----\n", "PRIVATE KEY", lines.join("\n"))
}

/// The root with key `n`.
pub fn root(n: u8) -> Vec<u8> {
    certificate("Test Root", &key(n), &key(n), &[
        &critical(oid::BASIC_CONSTRAINTS, &seq(&[&tlv(0x01, &[0xFF])])),
        &critical(oid::KEY_USAGE, &bits(2, &[0x04])),
    ])
}

pub fn roots(n: u8) -> Arc<Roots> {
    Arc::new(Roots::from_der([root(n).as_slice()]).unwrap())
}

/// The certificate of 127.0.0.1 from the root with key 1; its own key is `key(9)`.
pub fn server() -> Vec<u8> {
    certificate("provider", &key(9), &key(1), &[
        &seq(&[&id(oid::SUBJECT_ALT_NAME), &tlv(0x04, &seq(&[&tlv(0x87, &[127, 0, 0, 1])]))]),
        &critical(oid::KEY_USAGE, &bits(7, &[0x80])),
        &seq(&[&id(oid::EXT_KEY_USAGE), &tlv(0x04, &seq(&[&id(oid::SERVER_AUTH)]))]),
    ])
}
