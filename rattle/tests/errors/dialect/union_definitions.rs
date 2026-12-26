// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

use std::mem::ManuallyDrop;

union Generic<T: Copy> {
    value: T,
    byte: u8,
}

union Text {
    text: ManuallyDrop<String>,
    word: u64,
}

fn main() {}
