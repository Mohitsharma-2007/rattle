// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Code for the editions before 2021. A closure captures whole variables, an array lends its items to `into_iter`,
//! the prelude has fewer traits, and a macro's `pat` takes no `|`.

use std::any::{Any, type_name};
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

struct Loud(&'static str);

impl Drop for Loud {
    fn drop(&mut self) {
        print!("{} ", self.0);
    }
}

struct Pair {
    left: Loud,
    right: Loud,
    count: u8,
}

fn pair() -> Pair {
    Pair {
        left: Loud("left"),
        right: Loud("right"),
        count: 1,
    }
}

/// All of the pair moves into the closure, which drops what it doesn't use.
fn moved_field() {
    let both = pair();
    {
        let take = move || both.left.0.len();
        print!("{} ", take());
    }
    println!("after");
}

fn taken_field() {
    let both = pair();
    let take = || drop(both.left);
    print!("made ");
    take();
    println!("after");
}

/// Even a field that is copied brings the rest with it.
fn copied_field() {
    let both = pair();
    {
        let _count = move || both.count;
    }
    println!("after");
}

/// The closure's `_` uses nothing, but it still captures.
fn only_mentioned() {
    let loud = Loud("mentioned");
    {
        let _ignore = move || {
            let _ = loud;
        };
    }
    println!("after");
}

fn tuple_in_order() {
    let first = (Loud("a"), Loud("b"));
    let second = (Loud("c"), Loud("d"));
    {
        let _names = move || (second.1.0, first.1.0);
    }
    println!("after");
}

fn nested_closures() {
    let both = pair();
    {
        let outer = move || {
            let inner = move || both.right.0;
            print!("{} ", inner());
            drop(inner);
            print!("inner ");
        };
        outer();
    }
    println!("after");
}

fn changed_field() {
    let mut both = pair();
    let mut add = || both.count += 1;
    add();
    add();
    print!("{} ", both.count);
    drop(both);
    println!("after");
}

fn behind_references() {
    let mut both = pair();
    let shared = &both;
    let read = || shared.count + 1;
    print!("{} ", read());
    let unique = &mut both;
    let mut write = || unique.count = 7;
    write();
    print!("{} ", unique.count);
    drop(both);
    println!("after");
}

fn run<F: Future>(future: F) -> F::Output {
    let mut context = Context::from_waker(Waker::noop());
    match pin!(future).as_mut().poll(&mut context) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("not ready"),
    }
}

fn async_block() {
    let both = pair();
    let future = async move { both.left.0.len() };
    print!("made ");
    print!("{} ", run(future));
    println!("after");
}

fn type_of<T: Any>(_: T) -> &'static str {
    type_name::<T>()
}

fn arrays() {
    let numbers = [1u8, 2];
    for number in numbers.into_iter() {
        print!("{} ", type_of_borrowed(number));
    }
    for number in numbers {
        print!("{} ", type_of(number));
    }
    for number in IntoIterator::into_iter(numbers) {
        print!("{} ", type_of(number));
    }
    println!("{}", numbers.into_iter().map(|it: &u8| *it).sum::<u8>());

    let louds = [Loud("x"), Loud("y")];
    print!("{} ", louds.into_iter().count());
    println!("after {}", louds.len());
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

fn type_of_borrowed<T: Kind>(it: T) -> &'static str {
    it.kind()
}

fn boxed_slices() {
    let numbers: Box<[u8]> = vec![1, 2].into_boxed_slice();
    for number in numbers.into_iter() {
        print!("{} ", type_of_borrowed(number));
    }
    println!("{}", numbers.len());
}

/// The prelude's trait of this name isn't in scope, so this one's method is not ambiguous.
trait TryInto<T> {
    fn try_into(self) -> T;
}

impl TryInto<&'static str> for u32 {
    fn try_into(self) -> &'static str {
        "the crate's own try_into"
    }
}

/// These have other names than the prelude's, which only brings its methods.
trait Attempt: Sized {
    fn try_from(it: u32) -> Self;
}

impl Attempt for u8 {
    fn try_from(it: u32) -> Self {
        it as u8
    }
}

trait Collect {
    fn from_iter(it: std::vec::IntoIter<u8>) -> usize;
}

impl Collect for Vec<u8> {
    fn from_iter(it: std::vec::IntoIter<u8>) -> usize {
        it.count()
    }
}

fn prelude() {
    println!("{}", 5u32.try_into());
    println!("{}", u8::try_from(300u32));
    println!("{}", Vec::<u8>::from_iter(vec![1u8, 2, 3].into_iter()));
}

mod imports {
    use std::convert::TryInto;

    pub fn import() {
        let small: Result<u8, _> = 300u32.try_into();
        println!("{}", small.is_err());
    }
}

fn made_by<T: Any>(_: impl FnOnce() -> T) -> &'static str {
    type_name::<T>()
}

fn diverging() {
    println!("{}", made_by(|| panic!("never called")));
}

macro_rules! patterns {
    ($first:pat) => {
        "one pattern"
    };
    ($($each:pat_param)|+) => {
        "alternatives"
    };
}

/// These rules are in the macro that writes them, and follow the file all the same.
macro_rules! declare {
    ($name:ident, $kind:ident) => {
        macro_rules! $name {
            ($first:$kind) => {
                "one"
            };
            ($first:$kind | $second:tt) => {
                "two"
            };
        }
    };
}

declare!(numbers, pat);

fn fragments() {
    macro_rules! inside {
        ($first:expr) => {
            "an expression"
        };
        (_) => {
            "an underscore"
        };
        ($first:pat) => {
            "a pattern"
        };
        ($($rest:tt)*) => {
            "tokens"
        };
    }
    println!("{}, {}", patterns!(Some(_)), patterns!(1 | 2));
    println!("{}, {}", numbers!(1), numbers!(1 | 2));
    println!("{}, {}, {}", inside!(1 | 2), inside!(_), inside!(1..=2 | 5));
}

fn main() {
    fragments();
    moved_field();
    taken_field();
    copied_field();
    only_mentioned();
    tuple_in_order();
    nested_closures();
    changed_field();
    behind_references();
    async_block();
    arrays();
    boxed_slices();
    prelude();
    imports::import();
    diverging();
}
