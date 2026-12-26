// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Code for edition 2021. A closure captures only what it uses and an array gives its items, as in 2024, but a boxed
//! slice still lends them, the prelude has no `Future`, and a macro's `expr` takes no `_` and no `const` block.

use std::any::{Any, type_name};

struct Loud(&'static str);

impl Drop for Loud {
    fn drop(&mut self) {
        print!("{} ", self.0);
    }
}

fn moved_field() {
    let both = (Loud("left"), Loud("right"));
    {
        let _take = move || both.0.0.len();
    }
    println!("after");
}

/// Which of a reference and a value this is.
trait Kind {
    fn kind(&self) -> &'static str;
}

impl Kind for u8 {
    fn kind(&self) -> &'static str {
        "value"
    }
}

impl Kind for &u8 {
    fn kind(&self) -> &'static str {
        "reference"
    }
}

fn kind_of<T: Kind>(it: T) -> &'static str {
    it.kind()
}

fn iterators() {
    for number in [1u8].into_iter() {
        print!("{} ", kind_of(number));
    }
    let numbers: Box<[u8]> = vec![1, 2].into_boxed_slice();
    for number in numbers.into_iter() {
        print!("{} ", kind_of(number));
    }
    for number in numbers {
        print!("{} ", kind_of(number));
    }
    println!();
}

/// The prelude has no trait of this name, so its method isn't ambiguous.
trait IntoFuture {
    fn into_future(self) -> &'static str;
}

impl<T: std::future::Future> IntoFuture for T {
    fn into_future(self) -> &'static str {
        "the crate's own into_future"
    }
}

trait Later {
    fn into_future(self) -> &'static str;
}

impl Later for u8 {
    fn into_future(self) -> &'static str {
        "a number's into_future"
    }
}

fn prelude() {
    println!("{}", std::future::ready(1).into_future());
    println!("{}", 1u8.into_future());
    let small: Result<u8, _> = 300u32.try_into();
    println!("{}", small.is_err());
}

fn made_by<T: Any>(_: impl FnOnce() -> T) -> &'static str {
    type_name::<T>()
}

macro_rules! expressions {
    ($first:expr) => {
        "an expression"
    };
    (_) => {
        "an underscore"
    };
    (const $body:block) => {
        "a constant block"
    };
}

macro_rules! patterns {
    ($first:pat) => {
        "one pattern"
    };
    ($($each:pat_param)|+) => {
        "alternatives"
    };
}

fn fragments() {
    println!("{}, {}", expressions!(1 + 1), expressions!(_));
    println!("{}", expressions!(const { 1 }));
    println!("{}, {}", patterns!(Some(_)), patterns!(1 | 2));
}

fn main() {
    fragments();
    moved_field();
    iterators();
    prelude();
    println!("{}", made_by(|| panic!("never called")));
}
