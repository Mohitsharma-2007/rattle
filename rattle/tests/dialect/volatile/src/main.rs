// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Volatile reads and writes of each size, and of types that take more than one access.

use std::ptr;

#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(C)]
struct Registers {
    status: u8,
    mode: u8,
    count: u16,
    address: u32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(C)]
struct Padded {
    small: u8,
    wide: u64,
    last: u16,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    Idle,
    Busy(u32),
}

#[repr(C, align(16))]
#[derive(Clone, Copy, PartialEq, Debug)]
struct Block([u8; 32]);

struct Named(String);

impl Drop for Named {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}

fn round<T: Copy + PartialEq + std::fmt::Debug>(first: T, second: T) {
    let mut place = first;
    let pointer = &raw mut place;
    unsafe {
        assert_eq!(ptr::read_volatile(pointer), first);
        ptr::write_volatile(pointer, second);
        assert_eq!(pointer.read_volatile(), second);
        pointer.write_volatile(first);
        assert_eq!(pointer.cast_const().read_volatile(), first);
        pointer.write_volatile(second);
    }
    println!("{:?}", place);
}

/// Every write reaches its own element only.
fn fills() {
    let mut words = [0xffffu16; 6];
    let start = words.as_mut_ptr();
    for index in 1..5 {
        unsafe { start.add(index).write_volatile(index as u16) };
    }
    println!("{:?}", words);
}

fn moves() {
    let mut place = Named(String::from("first"));
    let pointer = &raw mut place;
    unsafe {
        let old = pointer.read_volatile();
        pointer.write_volatile(Named(String::from("second")));
        println!("read {}", old.0);
    }
    println!("left {}", place.0);
}

fn main() {
    round(1u8, 0xfe);
    round(1u16, 0xfedc);
    round(1u32, 0xfedc_ba98);
    round(1u64, 0xfedc_ba98_7654_3210);
    round(1u128, 0xfedc_ba98_7654_3210_0123_4567_89ab_cdef);
    round(-1i8, i8::MIN);
    round(-1isize, isize::MIN);
    round(1.5f32, -0.25);
    round(1.5f64, -0.25);
    round(false, true);
    round('a', '\u{1f600}');
    round((), ());
    round([1u8, 2, 3], [4, 5, 6]);
    round([1u16; 5], [7; 5]);
    round((1u8, 2u32), (3, 4));
    round(State::Idle, State::Busy(9));
    round(Some(&3), None);
    round(
        Registers { status: 1, mode: 2, count: 3, address: 4 },
        Registers { status: 5, mode: 6, count: 7, address: 8 },
    );
    round(
        Padded { small: 1, wide: 2, last: 3 },
        Padded { small: 4, wide: 5, last: 6 },
    );
    round(Block([1; 32]), Block([2; 32]));
    fills();
    moves();
}
