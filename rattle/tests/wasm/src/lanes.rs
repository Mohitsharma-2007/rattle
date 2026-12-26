// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Loops that the compiler makes work on several numbers at once.

use crate::{mix, next};

fn words(state: &mut u64, count: usize) -> Vec<u32> {
    let mut words: Vec<u32> = Vec::new();
    for _ in 0..count {
        words.push(next(state) as u32);
    }
    words
}

#[inline(never)]
fn add_all(numbers: &[u32]) -> u32 {
    let mut sum = 0u32;
    for number in numbers {
        sum = sum.wrapping_add(*number);
    }
    sum
}

#[inline(never)]
fn add_wide(numbers: &[u64]) -> u64 {
    let mut sum = 0u64;
    for number in numbers {
        sum = sum.wrapping_add(*number >> 3) ^ 5;
    }
    sum
}

#[inline(never)]
fn change(to: &mut [u32], from: &[u32]) {
    for (to, from) in to.iter_mut().zip(from) {
        *to = (*to ^ *from).wrapping_add(*from << 3).wrapping_mul(7) & !(*from >> 9);
    }
}

pub fn sums(seed: u64) -> u64 {
    let (mut state, mut sum) = (seed, 0);
    for count in 0..70 {
        let mut a = words(&mut state, count);
        let b = words(&mut state, count);
        mix(&mut sum, add_all(&a) as u64);
        change(&mut a, &b);
        mix(&mut sum, add_all(&a) as u64);
        let wide: Vec<u64> = a.iter().map(|it| (*it as u64) << 20).collect();
        mix(&mut sum, add_wide(&wide));
    }
    sum
}

#[inline(never)]
fn greatest(numbers: &[i32]) -> i32 {
    let mut found = i32::MIN;
    for number in numbers {
        found = found.max(*number);
    }
    found
}

#[inline(never)]
fn least(numbers: &[u32]) -> u32 {
    let mut found = u32::MAX;
    for number in numbers {
        if *number < found {
            found = *number;
        }
    }
    found
}

#[inline(never)]
fn limit(numbers: &mut [i32], low: i32, high: i32) {
    for number in numbers.iter_mut() {
        *number = if *number < low { low } else if *number > high { high } else { *number };
    }
}

pub fn extremes(seed: u64) -> u64 {
    let (mut state, mut sum) = (seed, 0);
    for count in 0..70 {
        let a = words(&mut state, count);
        mix(&mut sum, least(&a) as u64);
        let mut signed: Vec<i32> = a.iter().map(|it| *it as i32).collect();
        mix(&mut sum, greatest(&signed) as u64);
        limit(&mut signed, -1_000_000_000, 700_000_000);
        for number in &signed {
            mix(&mut sum, *number as u64);
        }
    }
    sum
}

#[inline(never)]
fn count_equal(bytes: &[u8], wanted: u8) -> usize {
    bytes.iter().filter(|it| **it == wanted).count()
}

pub fn bytes(seed: u64) -> u64 {
    let (mut state, mut sum) = (seed, 0);
    for count in 0..90 {
        let mut text: Vec<u8> = Vec::new();
        for _ in 0..count {
            text.push((next(&mut state) % 90 + 33) as u8);
        }
        mix(&mut sum, count_equal(&text, 97) as u64);
        mix(&mut sum, text.iter().position(|it| *it == 65).unwrap_or(1000) as u64);
        let upper = text.to_ascii_uppercase();
        mix(&mut sum, upper.eq_ignore_ascii_case(&text) as u64);
        mix(&mut sum, (upper == text) as u64);
        for byte in &upper {
            mix(&mut sum, *byte as u64);
        }
        text.fill(count as u8);
        mix(&mut sum, text.iter().map(|it| *it as u64).sum());
    }
    sum
}
