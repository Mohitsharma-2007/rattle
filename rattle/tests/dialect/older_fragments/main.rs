// Copyright 2026 The Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! What a macro's fragments take in each edition.

#![allow(unused, clippy::all)]

macro_rules! expression {
    ($e:expr) => {
        concat!("an expression: ", stringify!($e))
    };
    (_) => {
        "an underscore"
    };
    (_ = $($rest:tt)*) => {
        "an underscore that is assigned to"
    };
    (const $($rest:tt)*) => {
        "a const and more"
    };
}

macro_rules! older_expression {
    ($e:expr_2021) => {
        concat!("an expression: ", stringify!($e))
    };
    (_) => {
        "an underscore"
    };
    (const $($rest:tt)*) => {
        "a const and more"
    };
}

macro_rules! list {
    ($($e:expr),* $(,)?) => {
        "expressions"
    };
    ($($t:tt)*) => {
        "tokens"
    };
}

macro_rules! pattern {
    ($p:pat) => {
        "a pattern"
    };
    ($($p:pat_param)|+) => {
        "patterns with bars"
    };
    ($($t:tt)*) => {
        "tokens"
    };
}

macro_rules! parameter {
    ($p:pat_param) => {
        "a pattern"
    };
    ($($t:tt)*) => {
        "tokens"
    };
}

/// A macro that another one writes.
macro_rules! writes_macro {
    ($name:ident, $d:tt) => {
        macro_rules! $name {
            ($d e:expr) => {
                "an expression"
            };
            ($d p:pat) => {
                "a pattern"
            };
            ($d($d t:tt)*) => {
                "tokens"
            };
        }
    };
}
writes_macro!(written, $);

/// The fragment that one macro took is an expression for the next.
macro_rules! passes_on {
    ($e:expr) => { expression!($e) };
    ($($t:tt)*) => { expression!($($t)*) };
}

mod inner {
    #[macro_export]
    macro_rules! exported {
        ($e:expr) => {
            "an expression"
        };
        ($($t:tt)*) => {
            "tokens"
        };
    }
}

fn is_small(number: u32) -> bool {
    macro_rules! any_of {
        ($value:expr, $p:pat) => { matches!($value, $p) };
        ($value:expr, $($p:pat_param)|+) => { matches!($value, $($p)|+) && $value != 2 };
    }
    any_of!(number, 1 | 2)
}

fn main() {
    println!("1 + 1: {}", expression!(1 + 1));
    println!("_: {}", expression!(_));
    println!("_ = 1: {}", expression!(_ = 1));
    println!("(_ = 1): {}", list!((_ = 1)));
    println!("const block: {}", expression!(const { 1 + 1 }));
    println!("a const in a block: {}", expression!({ const { 1 } }));

    println!("older 1 + 1: {}", older_expression!(1 + 1));
    println!("older _: {}", older_expression!(_));
    println!("older const block: {}", older_expression!(const { 1 + 1 }));

    println!("list: {}", list!(1, 2 + 3,));
    println!("list with const: {}", list!(1, const { 2 }));
    println!("list with _: {}", list!(1, _, 3));

    println!("1: {}", pattern!(1));
    println!("1 | 2: {}", pattern!(1 | 2));
    println!("| 1: {}", pattern!(| 1));
    println!("(1 | 2): {}", pattern!((1 | 2)));
    println!("Some(1 | 2): {}", pattern!(Some(1 | 2)));
    println!("parameter 1 | 2: {}", parameter!(1 | 2));

    println!("written 1: {}", written!(1));
    println!("written _: {}", written!(_));
    println!("written 1 | 2: {}", written!(A(1) | A(2)));
    println!("written _ | _: {}", written!(_ | 2));

    println!("passed 1: {}", passes_on!(1));
    println!("passed _: {}", passes_on!(_));
    println!("passed const: {}", passes_on!(const { 1 }));

    println!("exported _: {}", exported!(_));
    println!("exported const: {}", exported!(const { 1 }));

    println!("small: {:?}", [0, 1, 2, 3].map(is_small));
}
