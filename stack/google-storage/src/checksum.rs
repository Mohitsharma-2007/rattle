// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! CRC32C (the polynomial of Castagnoli), in the spelling of the service: the base64 of its four bytes, the highest
//! first. It finds damage, not an attacker: against those there is TLS.

const TABLE: [u32; 256] = table();

const fn table() -> [u32; 256] {
    let mut table = [0; 256];
    let mut byte = 0;
    while byte < 256 {
        let mut crc = byte as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 == 1 { (crc >> 1) ^ 0x82f6_3b78 } else { crc >> 1 };
            bit += 1;
        }
        table[byte] = crc; // no-panic-ok: byte < 256, and this runs while it is compiled
        byte += 1;
    }
    table
}

pub fn crc32c(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |crc, byte| {
        (crc >> 8) ^ TABLE[usize::from(crc as u8 ^ byte)] // no-panic-ok: a u8 is below 256
    })
}

/// Such as `4waSgw==`.
pub fn encoded(crc: u32) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    // 32 bits are five digits of six bits and one of two, whose other four are zero.
    let bits = u64::from(crc) << 4;
    let digits = (0..6).rev().map(|place| {
        char::from(DIGITS[(bits >> (6 * place)) as usize % 64]) // no-panic-ok: a rest of 64 is below 64
    });
    digits.chain("==".chars()).collect()
}
