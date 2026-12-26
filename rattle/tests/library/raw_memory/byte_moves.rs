// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Moving pointers by bytes, and measuring between them.

use std::num::NonZero;
use std::ptr::{self, NonNull};

fn wrapping() {
    let start = ptr::without_provenance::<u32>(16);
    println!("{} {}", start.wrapping_byte_add(3).addr(), start.wrapping_byte_sub(5).addr());
    println!("{} {}", start.wrapping_byte_offset(-7).addr(), start.wrapping_byte_offset(9).addr());
    let around = start.wrapping_byte_sub(17);
    println!("{} {}", around.addr() == usize::MAX, around.wrapping_byte_add(2).addr());
    println!("{}", ptr::without_provenance_mut::<u8>(1).wrapping_byte_offset(-1).is_null());
}

fn between() {
    let mut numbers = [10u32, 20, 30, 40];
    let first = numbers.as_mut_ptr();
    unsafe {
        let third = first.byte_offset(8);
        println!("{} {}", *third, *third.byte_offset(-4));
        println!("{} {}", third.byte_offset_from(first), first.byte_offset_from(third));
        println!("{}", third.byte_offset_from_unsigned(first.cast::<u8>()));
        println!("{}", first.cast_const().byte_offset(12).byte_offset_from(first.cast::<u16>()));
    }
}

fn never_null() {
    let mut numbers = [1u16, 2, 3, 4];
    let first = NonNull::from(&mut numbers).cast::<u16>();
    unsafe {
        let last = first.byte_add(6);
        println!("{} {}", last.read(), last.byte_sub(2).read());
        println!("{} {}", last.byte_offset(-6).read(), last.byte_offset_from(first));
        println!("{}", last.byte_offset_from_unsigned(first.cast::<u8>()));
        last.write_volatile(9);
        println!("{} {}", last.read_volatile(), numbers[3]);
    }

    let address = NonZero::new(40).unwrap();
    println!("{}", NonNull::<u64>::without_provenance(address).as_ptr().addr());
    println!("{}", first.with_addr(address).as_ptr().addr());
}

fn unchecked() {
    let mut text = String::from("one");
    let pointer = &raw mut text;
    unsafe {
        pointer.as_mut_unchecked().push_str(" two");
        println!("{} {}", pointer.as_ref_unchecked(), pointer.cast_const().as_ref_unchecked().len());
    }
}

fn main() {
    wrapping();
    between();
    never_null();
    unchecked();
}
