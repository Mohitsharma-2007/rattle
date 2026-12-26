// Copyright 2026 The Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! A type derives each trait, whatever the defaults of its parameters have in them.
//!
//! What a header keeps of them is checked by the expander's own tests, in `derived_headers.rt`.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
struct Pair<T = (u8, u8)>(T);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
struct Nested<A = Pair<Pair<u8>>, B = [(u8, A); 2]> {
    first: A,
    second: B,
}

// The bracket that closes the list is one token with the one before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
struct Closed<T = Pair<u8>>(T);

// So is the `=` with the bracket before it.
#[rustfmt::skip]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
struct Bounded<T: Into<u16>= u8, U: PartialEq<Pair<T>>= Pair<T>>(T, U);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
struct Less<const N: usize = { (1 < 2) as usize }>(u8);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
struct Greater<const IS_SET: bool = { 1 > 0 }, T = u8>(T);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
struct Shifted<const N: u8 = { 1 << 3 >> 1 }, const M: i8 = -1>(u8);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
struct Function<T = fn(u8, u8) -> Pair<u8>>(Option<T>);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
enum Choice<'a, L = (u8, &'a str), R = Pair<Pair<u8>>>
where
    L: Copy,
{
    #[default]
    Neither,
    Left(L),
    Right {
        name: &'a str,
        value: R,
    },
}

fn hash_of<T: Hash>(value: &T) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// Uses the impl of each derived trait.
fn show<T: std::fmt::Debug + Copy + Ord + Hash + Default>(value: T) {
    #[allow(clippy::clone_on_copy)]
    let copy = value.clone();
    println!(
        "{:?} {:?} {} {:?} {}",
        value,
        T::default(),
        copy == value,
        T::default().cmp(&value),
        hash_of(&copy) == hash_of(&value),
    );
}

// Each type has its defaults here.
fn main() {
    let pair: Pair = Pair((1, 2));
    let nested: Nested = Nested {
        first: Pair(Pair(3)),
        second: [(4, Pair(Pair(5))); 2],
    };
    let closed: Closed = Closed(Pair(6));
    let bounded: Bounded = Bounded(7, Pair(8));
    let less: Less = Less(9);
    let greater: Greater = Greater(10);
    let shifted: Shifted = Shifted(11);
    let left: Choice = Choice::Left((13, "left"));
    let right: Choice = Choice::Right {
        name: "right",
        value: Pair(Pair(14)),
    };

    show(pair);
    show(nested);
    show(closed);
    show(bounded);
    show(less);
    show(greater);
    show(shifted);
    show(Function::<u8>(Some(12)));
    show(left);
    show(right);
}
