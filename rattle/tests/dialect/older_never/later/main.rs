// Copyright 2026 The Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Before 2024, a variable that starts with what never gives a value gets its type from a later use.

#![allow(unused, unreachable_code, clippy::all)]

use std::any::{Any, type_name};

fn item_of_option<T: Any>(_: &impl FnOnce() -> Option<T>) -> &'static str {
    type_name::<T>()
}

fn main() {
    println!(
        "later a number {}",
        item_of_option(&|| {
            let mut it = panic!("one");
            it = 1u8;
            Some(it)
        })
    );
    println!(
        "later a letter {}",
        item_of_option(&|| {
            let mut it = loop {};
            it = 'a';
            Some(it)
        })
    );
}
