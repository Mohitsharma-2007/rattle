// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Exports that a WebAssembly module can't have yet. Writing one has to fail with a message that names the reason, so
//! that no module stops at run time for it. `expected.txt` has a part of each message.

use std::num::NonZeroUsize;

pub fn opens_a_file() -> u32 {
    std::fs::File::open("file").is_ok() as u32
}

pub fn reads_the_time() -> u64 {
    std::time::Instant::now().elapsed().as_secs()
}

pub fn starts_a_thread() -> u32 {
    std::thread::spawn(|| 1).join().unwrap_or(0)
}

pub fn exits() -> u32 {
    std::process::exit(1)
}

pub fn rounds_once(a: f64, b: f64, c: f64) -> f64 {
    a.mul_add(b, c)
}

pub unsafe fn calls_c(address: usize) -> u32 {
    let function: extern "C" fn(u32) -> u32 = unsafe { std::mem::transmute(address) };
    function(1)
}

pub fn takes_a_pointer(_: extern "C" fn(u32) -> u32) -> u32 {
    0
}

pub fn takes_128_bits(number: u128) -> u32 {
    number as u32
}

pub fn takes_a_wrapper(number: NonZeroUsize) -> u32 {
    number.get() as u32
}

pub fn takes_text(text: &str) -> u32 {
    text.len() as u32
}

pub fn gives_a_pair() -> (u32, u32) {
    (1, 2)
}

pub fn is_generic<T>(_: T) -> u32 {
    size_of::<T>() as u32
}

/// Refers to all of them, since a program has only what its `main` reaches.
pub fn every() -> u8 {
    std::hint::black_box(opens_a_file as fn() -> u32);
    std::hint::black_box(reads_the_time as fn() -> u64);
    std::hint::black_box(starts_a_thread as fn() -> u32);
    std::hint::black_box(exits as fn() -> u32);
    std::hint::black_box(rounds_once as fn(f64, f64, f64) -> f64);
    std::hint::black_box(calls_c as unsafe fn(usize) -> u32);
    std::hint::black_box(takes_a_pointer as fn(extern "C" fn(u32) -> u32) -> u32);
    std::hint::black_box(takes_128_bits as fn(u128) -> u32);
    std::hint::black_box(takes_a_wrapper as fn(NonZeroUsize) -> u32);
    std::hint::black_box(takes_text as fn(&str) -> u32);
    std::hint::black_box(gives_a_pair as fn() -> (u32, u32));
    std::hint::black_box(is_generic::<u8> as fn(u8) -> u32);
    0
}

fn main() {
    every();
}
