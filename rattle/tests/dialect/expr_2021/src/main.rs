// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! In a file of 2024, `$e:expr_2021` is what `$e:expr` was before. It takes no `_` and no `const` block.

macro_rules! older {
    ($first:expr_2021) => {
        stringify!($first)
    };
    (_) => {
        "an underscore"
    };
    (const $body:block) => {
        "a constant block"
    };
}

macro_rules! newer {
    ($first:expr) => {
        "an expression"
    };
    ($($rest:tt)*) => {
        "tokens"
    };
}

macro_rules! sum {
    ($($each:expr_2021),* $(,)?) => {
        0 $(+ $each)*
    };
}

/// Another macro's `$e:expr` takes it as a whole.
macro_rules! passed_on {
    ($first:expr_2021) => {
        newer!($first)
    };
}

macro_rules! doubled {
    ($first:expr_2021) => {
        $first * 2
    };
}

fn main() {
    println!("{}, {}, {}", older!(1 + 1), older!(_), older!(const { 1 }));
    println!("{}, {}", newer!(_), newer!(const { 1 }));
    println!("{}, {}", sum!(1, 2 * 3, if true { 4 } else { 5 },), passed_on!(1 + 1));
    println!("{}", doubled!(1 + 1));
}
