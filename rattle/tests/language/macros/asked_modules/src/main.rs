// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! Macros that put a module's name or its `#[path]` in place.

macro_rules! declare { ($($name:ident),*) => { $(mod $name;)* }; }
macro_rules! first { ({ $($kept:item)* } else { $($dropped:item)* }) => { $($kept)* }; }

declare!(one);

first! {
    {
        #[path = "here.rs"]
        mod system;
    } else {
        #[path = "elsewhere.rs"]
        mod system;
    }
}

#[path = r"raw.rs"]
mod raw;

fn main() {
    assert!(one::ONE + one::two() == system::THREE);
    assert!(raw::FOUR == 4);
}
