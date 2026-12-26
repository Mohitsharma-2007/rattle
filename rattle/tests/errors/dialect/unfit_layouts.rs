// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

/// C starts both variants' fields at 8, and a `Small`'s field would be at 4.
#[repr(C)]
pub enum Mixed {
    Small(u8),
    Large(u64),
}

#[repr(C)]
pub enum Late {
    Small(u8),
    Large { small: u8, large: u64 },
}

#[repr(C)]
pub enum Generic<T> {
    One(T),
    None,
}

#[repr(C, packed)]
pub struct Moved {
    kind: u8,
    length: u32,
}

#[repr(packed(4))]
pub struct Parameter<T>(T);

#[repr(align(2))]
pub struct Aligned(u8);

pub struct Holder(Aligned);

#[repr(packed(2))]
pub struct HoldsAligned(u8, Holder);

/// These need no padding that C or `packed` would change.
#[repr(C)]
pub enum Fits {
    Small([u64; 0], u8),
    Large(u64),
}

#[repr(C, packed(4))]
pub struct FitsToo(u8, u32);
