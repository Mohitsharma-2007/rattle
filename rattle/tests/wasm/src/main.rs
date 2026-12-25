// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Cases that have to give the same number as a WebAssembly module and as a native program. `check.mjs` compares them,
//! and tries `stops`, `read`, `read_turns` and `copy`, which only a module has a use for.

mod integers;
mod lanes;
mod library;
mod numbers;

const CASES: [(&str, fn(u64) -> u64); 21] = [
    ("wide products", integers::wide_products),
    ("wide quotients", integers::wide_quotients),
    ("quotients", integers::quotients),
    ("shifts", integers::shifts),
    ("comparisons", integers::comparisons),
    ("saturating", integers::saturating),
    ("bits", integers::bits),
    ("switches", integers::switches),
    ("float to integer", numbers::to_integers),
    ("integer to float", numbers::from_integers),
    ("float math", numbers::math),
    ("literals", numbers::literals),
    ("sums of lanes", lanes::sums),
    ("least and greatest of lanes", lanes::extremes),
    ("bytes of lanes", lanes::bytes),
    ("sorting", library::sorting),
    ("maps", library::maps),
    ("text", library::text),
    ("copies and fills", library::moves),
    ("thread locals", library::thread_locals),
    ("blocks", library::blocks),
];

pub fn count() -> u32 {
    CASES.len() as u32
}

/// The number that a case gives for this seed.
pub fn run(case: u32, seed: u64) -> u64 {
    (CASES[case as usize].1)(seed)
}

/// The next number of a generator, which is enough to look random.
fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Like `next`, but often a number at an edge, where mistakes are.
fn edge(state: &mut u64) -> u64 {
    let number = next(state);
    match number % 7 {
        0 => 0,
        1 => u64::MAX,
        2 => 1 << 63,
        3 => number >> 40,
        4 => 0u64.wrapping_sub(number >> 50),
        5 => 1 << (number >> 58),
        _ => number,
    }
}

fn mix(sum: &mut u64, number: u64) {
    *sum = (sum.rotate_left(5) ^ number).wrapping_mul(0x517c_c1b7_2722_0a95);
}

pub fn stops(how: u32) -> u32 {
    let numbers = vec![1u32, 2, 3];
    match how {
        0 => panic!("the reason is {}", numbers.len()),
        1 => numbers[how as usize + 5],
        2 => "no number".parse::<u32>().unwrap(),
        3 => {
            eprintln!("{}", "x".repeat(5000));
            panic!("after a long text")
        }
        4 => {
            println!("nobody reads this");
            eprint!("a warning");
            0
        }
        // Nothing wakes the only thread.
        5 => {
            std::thread::park();
            std::thread::park();
            0
        }
        _ => deeper(how) as u32,
    }
}

#[inline(never)]
fn deeper(n: u32) -> u64 {
    let numbers = [n as u64; 64];
    if n == 0 { 0 } else { numbers[(n % 64) as usize].wrapping_add(deeper(n.wrapping_add(1))) ^ numbers[1] }
}

/// Reads 8 bytes from the address `at` plus 16 times `index` plus 8.
pub unsafe fn read(at: u64, index: u64) -> u64 {
    let pairs = at as usize as *const (u64, u64);
    unsafe { (*pairs.wrapping_add(index as usize)).1 }
}

/// Adds up the 8 bytes at `at`, which moves on by `step` in the middle of each turn.
pub unsafe fn read_turns(mut at: u64, step: u64, turns: u32) -> u64 {
    let mut sum = 0u64;
    for turn in 0..turns {
        sum = sum.wrapping_add(unsafe { *(at as usize as *const u64) });
        if turn % 2 == 0 {
            at = moved(at, step);
        }
        sum = sum.wrapping_add(unsafe { *(at as usize as *const u64) });
    }
    sum
}

/// A call, so that the turn doesn't compute both places at once.
#[inline(never)]
fn moved(at: u64, step: u64) -> u64 {
    at.wrapping_add(step)
}

pub unsafe fn copy(from: u64, to: u64, size: u64) {
    unsafe { std::ptr::copy(from as usize as *const u8, to as usize as *mut u8, size as usize) }
}

/// Refers to what `check.mjs` calls, since a program has only what its `main` reaches.
pub fn every() -> u8 {
    std::hint::black_box(count as fn() -> u32);
    std::hint::black_box(run as fn(u32, u64) -> u64);
    std::hint::black_box(stops as fn(u32) -> u32);
    std::hint::black_box(read as unsafe fn(u64, u64) -> u64);
    std::hint::black_box(read_turns as unsafe fn(u64, u64, u32) -> u64);
    std::hint::black_box(copy as unsafe fn(u64, u64, u64));
    0
}

fn main() {
    for (at, (name, _)) in CASES.iter().enumerate() {
        for seed in 0..4 {
            println!("{at} {seed} {} {name}", run(at as u32, seed));
        }
    }
}
