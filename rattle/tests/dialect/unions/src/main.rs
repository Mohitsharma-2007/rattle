// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Unions. `rustc` accepts this file too, and its program prints the same.

use std::mem::{ManuallyDrop, MaybeUninit, align_of, offset_of, size_of};

#[repr(C)]
#[derive(Clone, Copy)]
union Number {
    float: f32,
    whole: u32,
    bytes: [u8; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Pair {
    low: u16,
    high: u16,
}

/// The largest field isn't the most aligned, so the size is rounded up.
#[repr(C)]
#[derive(Clone, Copy)]
union Padded {
    long: [u8; 9],
    word: u32,
}

/// It holds a union that is declared after it.
#[derive(Clone, Copy)]
union Outer {
    inner: Inner,
    small: u8,
}

#[derive(Clone, Copy)]
union Inner {
    pair: Pair,
    wide: u64,
}

#[repr(C, align(32))]
union Aligned {
    byte: u8,
    word: u64,
}

#[repr(C)]
struct Tagged {
    is_float: bool,
    value: Number,
}

/// Each field has the same type, so it may be generic.
union Either<T: Copy> {
    left: T,
    right: T,
}

union Slot<T> {
    nothing: (),
    value: ManuallyDrop<T>,
}

/// What its pointer leads to can be written through a union that isn't `mut`.
union Handle {
    pointer: *mut u32,
    address: usize,
}

union Late {
    value: MaybeUninit<u32>,
    bytes: [u8; 4],
}

impl Number {
    const fn one() -> Self {
        Self { float: 1.0 }
    }

    fn new(whole: u32) -> Self {
        Self { whole }
    }

    fn bits(&self) -> u32 {
        unsafe { self.whole }
    }

    fn clear(&mut self) {
        self.whole = 0;
    }
}

impl Tagged {
    fn show(&self) -> String {
        if self.is_float {
            format!("float {}", unsafe { self.value.float })
        } else {
            format!("whole {}", unsafe { self.value.whole })
        }
    }
}

fn reads_and_writes() {
    let mut number = Number { float: 1.5 };
    println!("{:#x}", unsafe { number.whole });
    number.whole = 0x4048_0000;
    println!("{} {:?}", unsafe { number.float }, unsafe { number.bytes });

    unsafe {
        number.whole += 1;
        number.bytes[0] = 7;
        let bytes = &mut number.bytes;
        bytes[1] = 2;
        bytes.reverse();
    }
    println!("{:#x} {:#x}", number.bits(), unsafe { number.bytes.len() });

    let copied = number;
    number.clear();
    println!("{} {}", number.bits(), copied.bits() == 0);
    println!("{:#x} {}", Number::one().bits(), Number::new(5).bits());
}

fn pointers() {
    let mut number = Number { whole: 1 };
    let shared = &raw const number.bytes;
    println!("{:?}", unsafe { *shared });
    let unique = &raw mut number.whole;
    unsafe { *unique = 258 };
    println!("{:?}", unsafe { number.bytes });

    let mut target = 1;
    let handle = Handle { pointer: &raw mut target };
    unsafe { *handle.pointer = 7 };
    println!("{target}");

    let through = &mut number;
    through.whole = 3;
    let borrowed: &u32 = unsafe { &through.whole };
    println!("{borrowed}");
}

fn nested() {
    let mut outer = Outer { inner: Inner { wide: 0 } };
    unsafe {
        outer.inner.pair.high = 1;
        outer.inner.pair.low += 2;
        println!("{} {}", outer.inner.wide, outer.small);
    }

    let mut tagged = Tagged { is_float: true, value: Number { float: 2.5 } };
    println!("{}", tagged.show());
    tagged.is_float = false;
    tagged.value.whole = 9;
    println!("{}", tagged.show());

    let mut list = [Number { whole: 1 }; 3];
    list[1].whole = 4;
    let total: u32 = list.iter().map(|it| unsafe { it.whole }).sum();
    println!("{total}");
}

fn owners() {
    let mut slot = Slot { value: ManuallyDrop::new(String::from("kept")) };
    unsafe {
        (*slot.value).push_str(" and grown");
        println!("{} {}", slot.value.len(), &**slot.value);
        ManuallyDrop::drop(&mut slot.value);
    }
    slot.nothing = ();

    let mut late = Late { value: MaybeUninit::uninit() };
    late.bytes = [1, 0, 0, 0];
    println!("{}", unsafe { late.value.assume_init() });
}

fn closures() {
    let mut number = Number { whole: 10 };
    let read = || unsafe { number.whole };
    println!("{}", read() + read());
    let mut add = |more: u32| unsafe { number.whole += more };
    add(1);
    add(2);
    println!("{}", number.bits());
}

fn layouts() {
    println!("{} {}", size_of::<Number>(), align_of::<Number>());
    println!("{} {}", size_of::<Padded>(), align_of::<Padded>());
    println!("{} {}", size_of::<Outer>(), align_of::<Outer>());
    println!("{} {}", size_of::<Aligned>(), align_of::<Aligned>());
    println!("{} {}", size_of::<Tagged>(), offset_of!(Tagged, value));
    println!("{} {}", offset_of!(Number, bytes), offset_of!(Tagged, value.whole));
}

fn main() {
    reads_and_writes();
    pointers();
    nested();
    owners();
    closures();
    layouts();

    let either = Either { left: 'a' };
    println!("{}", unsafe { either.right });
    let aligned = Aligned { word: 6 };
    println!("{}", unsafe { aligned.byte });
    let padded = Padded { word: 8 };
    println!("{}", unsafe { padded.long[0] });
}
