// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

use std::cell::Cell;
use std::mem::{ManuallyDrop, MaybeUninit};

union Owner {
    text: String,
}

union Parameter<T> {
    value: T,
}

union InTuple {
    pair: (u8, String),
}

union InArray {
    list: [String; 2],
}

union NotCopy {
    cell: Cell<u8>,
}

union MaybeOwner {
    value: MaybeUninit<String>,
}

union Allowed<'a, T> {
    unique: &'a mut T,
}

union Words<'a> {
    text: &'a mut [u8],
}

union Copied<C: Copy> {
    value: C,
}

union Kept {
    pair: (u8, [ManuallyDrop<String>; 2]),
}

fn main() {}
