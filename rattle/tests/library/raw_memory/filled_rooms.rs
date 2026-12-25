// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Slices of rooms that a program fills, and a vector and a string taken apart.

use std::cell::Cell;
use std::mem::MaybeUninit;

struct Counted<'a>(&'a Cell<usize>, u32);

impl Clone for Counted<'_> {
    fn clone(&self) -> Self {
        Counted(self.0, self.1 + 1)
    }
}

impl Drop for Counted<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

fn boxed() {
    let mut rooms = Box::<[u32]>::new_uninit_slice(4);
    rooms.write_copy_of_slice(&[1, 2, 3, 4])[1] = 20;
    let numbers: Box<[u32]> = unsafe { rooms.assume_init() };
    println!("{numbers:?}");

    let zeros: Box<[u16]> = unsafe { Box::<[u16]>::new_zeroed_slice(3).assume_init() };
    println!("{zeros:?} {}", Box::<[u64]>::new_uninit_slice(0).len());
}

fn counted() {
    let drops = Cell::new(0);
    {
        let sources = [Counted(&drops, 1), Counted(&drops, 5)];
        let mut rooms = [const { MaybeUninit::uninit() }; 2];
        let clones = rooms.write_clone_of_slice(&sources);
        clones[0].1 += 100;
        println!("{} {}", clones[0].1, clones[1].1);
        unsafe {
            rooms.assume_init_mut()[1].1 += 200;
            let seen = rooms.assume_init_ref();
            println!("{} {} {}", seen.len(), seen[0].1, seen[1].1);
            rooms.assume_init_drop();
        }
        println!("{} drops", drops.get());
    }
    println!("{} drops", drops.get());
}

fn chunks() {
    let mut numbers = [1, 2, 3, 4, 5, 6];
    unsafe {
        numbers.as_chunks_unchecked_mut::<3>()[1][0] = 40;
        println!("{:?}", numbers.as_chunks_unchecked::<2>());
    }
}

fn parts() {
    let mut numbers = Vec::with_capacity(10);
    numbers.extend([7u8, 8, 9]);
    let (start, len, capacity) = numbers.into_raw_parts();
    println!("{len} {}", capacity >= 10);
    let numbers = unsafe {
        *start = 70;
        Vec::from_raw_parts(start, len, capacity)
    };
    println!("{numbers:?}");

    let (start, len, capacity) = String::from("text").into_raw_parts();
    println!("{}", unsafe { String::from_raw_parts(start, len, capacity) });
}

fn main() {
    boxed();
    counted();
    chunks();
    parts();
}
