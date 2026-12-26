// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Floats.

use crate::{edge, mix, next};

/// A float of any size, an infinity or no number.
fn float(state: &mut u64) -> f64 {
    let number = next(state);
    match number % 6 {
        0 => f64::from_bits(next(state)),
        1 => (number >> 32) as f64 / 8.0,
        2 => -((number >> 3) as f64),
        3 => [0.0, -0.0, f64::INFINITY, f64::NEG_INFINITY, f64::NAN, 0.49999999999999994][(number >> 20) as usize % 6],
        4 => edge(state) as f64,
        _ => (number >> 50) as f64 + 0.5,
    }
}

/// The bits, with one form for all that aren't numbers, since a processor may choose theirs.
fn seen(number: f64) -> u64 {
    if number.is_nan() { 1 } else { number.to_bits() }
}

pub fn to_integers(seed: u64) -> u64 {
    let (mut state, mut sum) = (seed, 0);
    for _ in 0..500 {
        let a = float(&mut state);
        mix(&mut sum, a as u64);
        mix(&mut sum, a as i64 as u64);
        mix(&mut sum, a as u32 as u64);
        mix(&mut sum, a as i32 as u64);
        mix(&mut sum, a as u8 as u64);
        mix(&mut sum, a as i16 as u64);
        mix(&mut sum, a as f32 as i32 as u64);
        mix(&mut sum, a as f32 as u64);
    }
    sum
}

pub fn from_integers(seed: u64) -> u64 {
    let (mut state, mut sum) = (seed, 0);
    for _ in 0..500 {
        let a = edge(&mut state);
        mix(&mut sum, seen(a as f64));
        mix(&mut sum, seen(a as i64 as f64));
        mix(&mut sum, (a as f32).to_bits() as u64);
        mix(&mut sum, (a as i64 as f32).to_bits() as u64);
        mix(&mut sum, seen(a as u32 as f64) ^ seen(a as i8 as f64));
    }
    sum
}

pub fn math(seed: u64) -> u64 {
    let (mut state, mut sum) = (seed, 0);
    for _ in 0..500 {
        let (a, b) = (float(&mut state), float(&mut state));
        for number in [a + b, a - b, a * b, a / b, a.sqrt(), a.abs(), -a, a.floor(), a.ceil(), a.trunc(), a.round()] {
            mix(&mut sum, seen(number));
        }
        let (c, d) = (a as f32, b as f32);
        mix(&mut sum, seen((c * d + c / 3.0) as f64));
        mix(&mut sum, (a < b) as u64 + 2 * (a >= b) as u64 + 4 * (a == b) as u64 + 8 * (a != b) as u64);
    }
    sum
}

/// A function's literals lie `pool::FIRST` bytes after the address that its code counts from. Code that leaves this
/// out reads the literals of another function, or what lies before them all.
pub fn literals(seed: u64) -> u64 {
    let (mut state, mut sum) = (seed, 0);
    for _ in 0..100 {
        let number = next(&mut state);
        let (double, single) = ((number >> 40) as f64, (number >> 50) as f32);
        mix(&mut sum, seen(double * 0.1 + 1234.5678));
        mix(&mut sum, (single * 0.3 - 7.25).to_bits() as u64);
        let mut words = [number as u32; 8];
        let keys = [0x0123_4567, 0x89ab_cdef, 0x0f1e_2d3c, 0x4b5a_6978, 0x8796_a5b4, 0xc3d2_e1f0, 0x0246_8ace, 0x1357_9bdf];
        for (word, key) in words.iter_mut().zip(keys) {
            *word ^= key;
        }
        for word in std::hint::black_box(words) {
            mix(&mut sum, word as u64);
        }
    }
    sum
}
