// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

/// Only a `Copy` union can be cloned, since nothing tells which field it holds.
#[derive(Clone)]
union Bits {
    whole: u16,
}

fn main() {}
