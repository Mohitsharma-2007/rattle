// Copyright 2026 The Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! A closure that takes one field of a variable takes all of the variable before 2021, and only that field since.
//! What it takes is dropped with it, so the other fields are dropped at another time.
//!
//! Each output is that of `rustc --edition`, version 1.98.0.

use std::rc::Rc;

struct Noisy(&'static str);

impl Drop for Noisy {
    fn drop(&mut self) {
        println!("  drops {}", self.0);
    }
}

struct Pair {
    first: Noisy,
    second: Noisy,
    number: u32,
}

fn pair(first: &'static str, second: &'static str) -> Pair {
    Pair {
        first: Noisy(first),
        second: Noisy(second),
        number: 7,
    }
}

fn takes_one_field() {
    println!("takes one field, and is called:");
    let both = pair("first", "second");
    let taking = || {
        let taken = both.first;
        println!("  has {}", taken.0);
    };
    taking();
    println!("  after the call");
}

fn is_never_called() {
    println!("takes one field, and is never called:");
    let both = pair("first", "second");
    let taking = || drop(both.first);
    drop(taking);
    println!("  after the closure");
}

fn copies_a_number() {
    println!("a `move` closure that reads a number:");
    let both = pair("first", "second");
    let reading = move || both.number + 1;
    println!("  {} and {}", reading(), reading());
    drop(reading);
    println!("  after the closure");
}

fn only_mentions() {
    println!("a `move` closure that only mentions a variable:");
    let noisy = Noisy("mentioned");
    let idle = move || {
        let _ = noisy;
        println!("  is called");
    };
    idle();
    drop(idle);
    println!("  after the closure");
}

fn matches_nothing() {
    println!("a `move` closure whose match takes nothing:");
    let both = (Noisy("left"), Noisy("right"));
    let matching = move || match both {
        (_, _) => println!("  is called"),
    };
    matching();
    drop(matching);
    println!("  after the closure");
}

fn one_in_another() {
    println!("a closure in a closure:");
    let both = pair("first", "second");
    let outer = move || {
        let inner = move || println!("  has {}", both.first.0);
        inner();
        println!("  after the inner closure's call");
    };
    outer();
    println!("  after the outer closure's call");
}

fn in_a_box() {
    println!("a field in a box:");
    let both = Box::new((pair("first", "second"), Noisy("third")));
    let taking = || drop(both.0.second);
    taking();
    println!("  after the call");
}

fn beside_a_borrow() {
    println!("takes one field and borrows another:");
    let both = pair("first", "second");
    let taking = || {
        println!("  has {}", both.second.0);
        drop(both.first);
    };
    taking();
    println!("  after the call");
}

fn is_returned() -> impl Fn() -> u32 {
    println!("a closure that is returned:");
    let both = pair("first", "second");
    move || both.number * 2
}

struct Shared {
    counted: Rc<()>,
    name: String,
}

fn counts() {
    println!("how many hold what is beside a name:");
    let counted = Rc::new(());
    let shared = Shared {
        counted: counted.clone(),
        name: String::from("a name"),
    };
    let naming = move || shared.name.len();
    println!("  {} of {}", Rc::strong_count(&counted), naming());
    drop(naming);
    println!("  {}", Rc::strong_count(&counted));
}

struct Counter<'a> {
    count: &'a mut u32,
    step: u32,
}

/// Nothing is taken here, and every edition does the same.
fn only_borrows() {
    println!("only borrows:");
    let mut count = 0;
    let counter = Counter {
        count: &mut count,
        step: 2,
    };
    let mut add = || *counter.count += counter.step;
    add();
    add();
    println!("  {}", counter.count);

    let mut both = pair("first", "second");
    let mut rename = || both.first.0 = "renamed";
    rename();
    let read = || both.second.0.len() + both.number as usize;
    println!("  {} and {}", read(), read());
}

fn main() {
    takes_one_field();
    is_never_called();
    copies_a_number();
    only_mentions();
    matches_nothing();
    one_in_another();
    in_a_box();
    beside_a_borrow();
    let returned = is_returned();
    println!("  {}", returned());
    drop(returned);
    counts();
    only_borrows();
}
