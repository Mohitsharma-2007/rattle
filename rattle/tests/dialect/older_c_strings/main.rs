// Copyright 2026 The Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! How many tokens a `c"a"` in a macro's arguments is in each edition.

#![allow(unused, clippy::all)]

macro_rules! kind {
    ($l:literal) => {
        "a literal"
    };
    (c $l:literal) => {
        concat!("c and the literal ", $l)
    };
    ($i:ident $l:literal) => {
        concat!("a name and the literal ", $l)
    };
    ($i:ident # $l:literal #) => {
        concat!("a name and the literal ", $l, " between two #")
    };
    ($($t:tt)*) => {
        "tokens"
    };
}

macro_rules! count {
    () => { 0 };
    ($first:tt $($rest:tt)*) => { 1 + count!($($rest)*) };
}

macro_rules! passes_on {
    ($($t:tt)*) => { (kind!($($t)*), count!($($t)*)) };
}

/// Its own rules have such tokens too.
macro_rules! in_rules {
    (c"a") => {
        kind!(c"b")
    };
    ($i:ident "z") => {
        "a name before z"
    };
    ($l:literal) => {
        "another literal"
    };
}

macro_rules! message {
    (c $text:literal) => {
        format!($text, 1 + 1)
    };
    ($text:literal) => {
        format!("{:?}", $text)
    };
}

fn in_a_body() -> &'static str {
    macro_rules! local {
        ($i:ident $l:literal) => {
            stringify!($i)
        };
        ($l:literal) => {
            "one literal"
        };
    }
    local!(c"a")
}

fn main() {
    println!("{} {}", kind!(c"a"), count!(c"a"));
    println!("{} {}", kind!(c "a"), count!(c "a"));
    println!("{} {}", kind!(cr"a"), count!(cr"a"));
    println!("{} {}", kind!(cr#"a"#), count!(cr#"a"#));
    println!("{} {}", kind!(c"\"\\"), count!(c"\"\\"));
    println!("{} {}", kind!(b"a"), count!(b"a"));
    println!("{} {}", kind!(r"a"), count!(r"a"));
    println!("{}", count!(c"a", [c"b" c"c"] c"d"));
    println!("{:?}", passes_on!(c"a"));
    println!("{}", in_rules!(c"a"));
    println!("{}", in_rules!(c"z"));
    println!("{}", message!(c"{}"));
    println!("{}", in_a_body());
    println!(
        "{}",
        kind!(
            /// A doc comment.
            c"a"
        )
    );
}
