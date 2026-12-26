// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

// Names and values that `set_var` and `remove_var` panic on. The argument chooses one.

use std::env;

fn main() {
    let case = env::args().nth(1).unwrap();
    println!("{case}");
    // SAFETY: no foreign code in this program reads the environment.
    unsafe {
        match case.as_str() {
            "empty" => env::set_var("", "value"),
            "sign" => env::set_var("A=B", "value"),
            "zero" => env::set_var("NAME", "a\0b"),
            "removed" => env::remove_var("A\0"),
            _ => return,
        }
    }
    println!("not refused");
}
