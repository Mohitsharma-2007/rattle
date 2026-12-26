// Copyright 2026 The Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Paths that only 2015 has: `::name` is one of the root's names, and an import needs no `crate`.

extern crate std as library;

use std::collections::HashMap;

#[macro_export]
macro_rules! twice {
    ($it:expr) => {
        2 * $it
    };
}

const LIMIT: u32 = 7;

mod numbers {
    pub fn four() -> u32 {
        4
    }

    pub mod large {
        pub fn million() -> u32 {
            1_000_000
        }
    }
}

mod user {
    use library::fmt;
    use numbers::large::{self, million};
    use numbers::*;
    use HashMap;
    use LIMIT;
    use {Shape, numbers as all};

    pub struct Shown(pub u32);

    impl fmt::Display for Shown {
        fn fmt(&self, f: &mut fmt::Formatter) -> ::std::fmt::Result {
            write!(f, "<{}>", self.0)
        }
    }

    pub mod inside {
        pub(in user) fn near() -> &'static str {
            "near"
        }

        pub fn far() -> u32 {
            ::numbers::four() + ::LIMIT + ::user::Shown(1).0
        }
    }

    pub fn show() {
        use numbers::large::million as in_block;
        let mut counts: HashMap<u32, &str> = ::std::collections::HashMap::new();
        counts.insert(LIMIT, "seven");
        println!("{:?}", counts);
        println!("{} {} {}", four(), million(), large::million());
        println!("{} {}", all::four(), in_block());
        println!("{} {}", inside::near(), inside::far());
        println!("{} {}", Shown(5), Shape { side: 3 }.area());
        println!("{}", twice!(LIMIT));
    }
}

pub struct Shape {
    side: u32,
}

impl Shape {
    fn area(&self) -> u32 {
        self.side * self.side
    }
}

fn main() {
    user::show();
    println!("{}", ::library::cmp::max(1, 2));
}
