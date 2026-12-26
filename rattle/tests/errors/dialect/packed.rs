// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

#[repr(packed)]
enum Either {
    Left(u8),
    Right,
}

#[repr(packed(2), align(8))]
struct Both(u8);

#[repr(packed(3))]
struct Odd(u8);

#[repr(packed(2))]
#[repr(C, packed)]
struct Twice(u8);

#[repr(transparent, packed)]
struct Inside(u8);

#[repr(packed(1, 2))]
struct Many(u8);

#[repr(packed)]
union Shared {
    left: u8,
    right: u8,
}
