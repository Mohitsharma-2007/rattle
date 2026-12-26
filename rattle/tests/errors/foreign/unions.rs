// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! C passes a union by the classes of all its fields.

#[repr(C)]
#[derive(Clone, Copy)]
pub union Bits {
    float: f32,
    whole: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Held {
    bits: Bits,
}

unsafe extern "C" {
    fn by_value(bits: Bits);
    fn inside(held: Held);
    fn given() -> Bits;
    fn by_pointer(bits: *mut Bits, held: &Held);
}

#[unsafe(no_mangle)]
pub extern "C" fn exported(bits: Bits) {}

fn main() {}
