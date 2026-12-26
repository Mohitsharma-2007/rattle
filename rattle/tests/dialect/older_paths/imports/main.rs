// Copyright 2026 The Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! A `use` of 2015 starts at the crate's root, and a later one where it is written.

mod shape {
    pub const NAME: &str = "the root's";

    pub mod inner {
        pub fn depth() -> u32 {
            1
        }
    }
}

mod tools {
    pub mod shape {
        pub const NAME: &str = "the module's";

        pub mod inner {
            pub fn depth() -> u32 {
                2
            }
        }
    }

    use shape::inner::*;
    use shape::{self as named, NAME};

    pub fn show() {
        println!("a name: {}", NAME);
        println!("a module: {}", named::NAME);
        println!("a glob: {}", depth());
        println!("a path in an expression: {}", shape::NAME);
    }

    pub fn show_in_block() {
        use shape::NAME as in_block;
        println!("in a block: {}", in_block);
    }
}

fn main() {
    tools::show();
    tools::show_in_block();
}
