// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

/// `C` fixes the tag, but only a named integer allows discriminants beside fields.
#[repr(C)]
enum Numbered {
    One(u8) = 1,
    Two = 2,
}

#[repr(C, u8)]
enum Named {
    One(u8) = 1,
    Two = 2,
}
