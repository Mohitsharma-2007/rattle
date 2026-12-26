// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Layouts of many values, with padding and without it.

use std::alloc::{Layout, LayoutError};

fn shown(layout: Result<Layout, LayoutError>) -> String {
    match layout {
        Ok(layout) => format!("{} {}", layout.size(), layout.align()),
        Err(error) => error.to_string(),
    }
}

fn repeated(layout: Layout, count: usize) -> String {
    match layout.repeat(count) {
        Ok((all, step)) => format!("{} {} {step}", all.size(), all.align()),
        Err(error) => error.to_string(),
    }
}

fn main() {
    let odd = Layout::from_size_align(6, 4).unwrap();
    for count in [0, 1, 3] {
        println!("{} | {}", repeated(odd, count), shown(odd.repeat_packed(count)));
    }
    println!("{} | {}", repeated(odd, usize::MAX / 7), shown(odd.repeat_packed(usize::MAX / 5)));

    let next = Layout::new::<u64>();
    println!("{} | {}", shown(odd.extend_packed(next)), shown(next.extend_packed(odd)));
    let large = Layout::from_size_align(isize::MAX as usize - 3, 4).unwrap();
    println!("{} | {}", shown(large.extend_packed(odd)), repeated(large, 1));
    println!("{} | {}", repeated(large, 0), repeated(large, 2));
    println!("{} {}", odd.dangling_ptr().as_ptr().addr(), next.dangling_ptr().as_ptr().addr());
}
