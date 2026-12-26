// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

#[derive(Clone, Copy)]
union Bits {
    whole: u16,
    bytes: [u8; 2],
}

fn reads(bits: Bits) -> u16 {
    bits.whole
}

fn borrows(bits: &mut Bits) -> &mut [u8; 2] {
    &mut bits.bytes
}

fn adds(mut bits: Bits) {
    bits.whole += 1;
}

fn two_fields() -> Bits {
    Bits { whole: 1, bytes: [0; 2] }
}

fn no_field() -> Bits {
    Bits {}
}

fn rest(bits: Bits) -> Bits {
    Bits { whole: 1, ..bits }
}

fn wrong_type() -> Bits {
    Bits { whole: true }
}

fn no_such_field(bits: Bits) -> u16 {
    unsafe { bits.half }
}

fn matches(bits: Bits) -> u16 {
    match bits {
        Bits { whole } => whole,
    }
}

fn destructures(bits: Bits) -> u16 {
    let Bits { whole } = bits;
    whole
}

fn shared(bits: &Bits) {
    bits.whole = 1;
}

fn main() {}
