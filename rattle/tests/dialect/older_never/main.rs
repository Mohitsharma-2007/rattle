// Copyright 2026 The Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The type of what never gives a value: `()` before 2024, and `!` since.

#![allow(
    unused,
    unreachable_code,
    dependency_on_unit_never_type_fallback,
    clippy::all
)]

use std::any::{Any, type_name};
use std::future::Future;

fn result_of<T: Any>(_: &impl FnOnce() -> T) -> &'static str {
    type_name::<T>()
}

fn result_of_one_argument<T: Any>(_: &impl Fn(i32) -> T) -> &'static str {
    type_name::<T>()
}

fn item_of_option<T: Any>(_: &impl FnOnce() -> Option<T>) -> &'static str {
    type_name::<T>()
}

fn item_of_array<T: Any>(_: &impl FnOnce() -> [T; 2]) -> &'static str {
    type_name::<T>()
}

fn first_of_pair<T: Any>(_: &impl FnOnce() -> (T, u8)) -> &'static str {
    type_name::<T>()
}

fn output_of<T: Any>(_: &impl Future<Output = T>) -> &'static str {
    type_name::<T>()
}

fn give<T: Any>(names: &mut Vec<&'static str>) -> Option<T> {
    names.push(type_name::<T>());
    None
}

/// The branch that returns decides the type of the other one.
fn beside_a_return(names: &mut Vec<&'static str>) {
    let found = match give(names) {
        Some(it) => it,
        None => return,
    };
    names.push("not reached");
}

fn beside_a_break(names: &mut Vec<&'static str>) {
    loop {
        if let Some(it) = give(names) {
            it
        } else {
            break;
        }
    }
}

/// Something else decides it here, in every edition.
fn beside_a_number(names: &mut Vec<&'static str>) -> u8 {
    match give(names) {
        Some(it) => it,
        None => return 3,
    }
}

/// The bound that catch_unwind asks for says nothing about the result.
fn result_of_safe<T: Any>(_: &(impl FnOnce() -> T + std::panic::UnwindSafe)) -> &'static str {
    type_name::<T>()
}

macro_rules! stops {
    () => {
        || panic!("a macro")
    };
}

fn main() {
    println!("panic {}", result_of(&|| panic!("one")));
    println!("block {}", result_of(&|| { panic!("two") }));
    println!(
        "statement {}",
        result_of(&|| {
            panic!("two");
        })
    );
    println!("exit {}", result_of(&|| std::process::exit(1)));
    println!("loop {}", result_of(&|| loop {}));
    println!("return {}", result_of(&|| return));
    println!("macro {}", result_of(&stops!()));
    println!(
        "argument {}",
        result_of_one_argument(&|it| panic!("{}", it))
    );
    println!(
        "branches {}",
        result_of(&|| if true { panic!("a") } else { panic!("b") })
    );
    println!(
        "with a number {}",
        result_of(&|| if true { panic!("a") } else { 1u8 })
    );
    println!("written {}", result_of(&|| -> u16 { panic!("a") }));
    println!("async block {}", output_of(&async { panic!("three") }));
    println!(
        "async statement {}",
        output_of(&async {
            panic!("three");
        })
    );
    println!("safe to unwind {}", result_of_safe(&|| panic!("four")));

    let mut names = Vec::new();
    beside_a_return(&mut names);
    beside_a_break(&mut names);
    let number = beside_a_number(&mut names);
    println!("{:?} {}", names, number);

    // A variable without a type.
    println!(
        "variable {}",
        result_of(&|| {
            let it = panic!("five");
            it
        })
    );
    println!(
        "in a pair {}",
        first_of_pair(&|| {
            let it = panic!("six");
            (it, 1u8)
        })
    );
    println!(
        "in an option {}",
        item_of_option(&|| {
            let it = panic!("seven");
            Some(it)
        })
    );
    println!("some {}", item_of_option(&|| Some(panic!("nine"))));
    println!(
        "array {}",
        item_of_array(&|| [panic!("ten"), panic!("ten")])
    );
    println!("tuple {}", first_of_pair(&|| (panic!("ten"), 2u8)));
}
