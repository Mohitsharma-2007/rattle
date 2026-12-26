// Copyright 2026 The Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! An `async` block captures as a closure does, so before 2021 it takes all of a variable that it takes a field of.
//!
//! Each output is that of `rustc --edition`, version 1.98.0. The edition 2015 has no `async`.

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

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

fn pair() -> Pair {
    Pair {
        first: Noisy("first"),
        second: Noisy("second"),
        number: 7,
    }
}

fn poll<F: Future<Output = u32>>(future: Pin<&mut F>) -> u32 {
    match future.poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(number) => number,
        Poll::Pending => 0,
    }
}

fn takes_one_field() {
    println!("takes one field:");
    let both = pair();
    let mut future = Box::pin(async {
        let taken = both.first;
        println!("  has {}", taken.0);
        1
    });
    println!("  gives {}", poll(future.as_mut()));
    drop(future);
    println!("  after the future");
}

fn is_never_polled() {
    println!("is never polled:");
    let both = pair();
    let future = async move { both.number };
    drop(future);
    println!("  after the future");
}

async fn number_of(both: Pair) -> u32 {
    both.number
}

fn of_a_function() {
    println!("an `async` function's:");
    let mut future = Box::pin(number_of(pair()));
    println!("  gives {}", poll(future.as_mut()));
    drop(future);
    println!("  after the future");
}

fn main() {
    takes_one_field();
    is_never_polled();
    of_a_function();
}
