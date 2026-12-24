// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! As in Rust, `r#` may come before any name, and `r#a` is the name `a`. A lifetime may have it too.

fn f(r#foo: u64) -> u64 {
    foo + r#foo
}

fn g(r#ensures: u64) -> u64 {
    r#ensures
}

fn h<'r#type>(x: &'r#type u64) -> &'r#type u64 {
    x
}

fn k<'r#a>(x: &'r#a u64) -> &'r#a u64 {
    x
}

macro_rules! r#twice {
    ($r#value:expr) => {
        $value * 2
    };
}

struct Point {
    r#x: u64,
    y: u64,
}

mod r#inner {
    pub fn r#seven() -> u64 {
        7
    }
}

fn hidden() -> u64 {
    1
}

fn hides(r#hidden: u64) -> u64 {
    hidden
}

fn sum(first: u64, second: u64) -> u64 {
    let r#total = r#first + second;
    let add = |r#more: u64| total + more;
    add(r#second)
}

fn main() {
    let value = 3;
    println!("{} {} {} {}", f(1), g(2), h(&value), r#k(&value));
    let r#point = Point { x: 1, r#y: 2 };
    let Point { x, r#y } = point;
    println!("{x} {y} {} {}", r#twice!(x + 4), twice!(r#y));
    println!("{} {} {} {named}", inner::seven(), hides(r#hidden()), sum(1, 2), r#named = 9);
}
