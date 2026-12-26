// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Integers.

use crate::{edge, mix, next};

pub fn wide_products(seed: u64) -> u64 {
    let (mut state, mut sum) = (seed, 0);
    for _ in 0..500 {
        let (a, b) = (edge(&mut state), edge(&mut state));
        let product = a as u128 * b as u128;
        mix(&mut sum, product as u64);
        mix(&mut sum, (product >> 64) as u64);
        let signed = (a as i64 as i128).wrapping_mul(b as i64 as i128);
        mix(&mut sum, (signed >> 64) as u64);
        let total = product.wrapping_add((b as u128) << 64).wrapping_sub(a as u128);
        mix(&mut sum, (total >> 64) as u64);
    }
    sum
}

pub fn wide_quotients(seed: u64) -> u64 {
    let (mut state, mut sum) = (seed, 0);
    for _ in 0..200 {
        let number = ((edge(&mut state) as u128) << 64) | edge(&mut state) as u128;
        let by = (((edge(&mut state) as u128) << 64) | edge(&mut state) as u128) >> (next(&mut state) % 128);
        let by = if by == 0 { 7 } else { by };
        let (quotient, rest) = (number / by, number % by);
        for part in [quotient, rest] {
            mix(&mut sum, part as u64);
            mix(&mut sum, (part >> 64) as u64);
        }
    }
    sum
}

pub fn quotients(seed: u64) -> u64 {
    let (mut state, mut sum) = (seed, 0);
    for _ in 0..500 {
        let (a, b) = (edge(&mut state), edge(&mut state) | 1);
        mix(&mut sum, a / b);
        mix(&mut sum, a % b);
        mix(&mut sum, a / 10);
        mix(&mut sum, (a as i64).wrapping_div(b as i64) as u64);
        mix(&mut sum, (a as i64).wrapping_rem(b as i64) as u64);
        mix(&mut sum, (a as i64 / 7) as u64);
        mix(&mut sum, (a as i32).wrapping_div(b as i32) as u64);
        mix(&mut sum, (a as u32 % 1000) as u64);
        mix(&mut sum, (a as i8).wrapping_div(b as i8) as u64);
        mix(&mut sum, (a as u16 / (b as u16)) as u64);
    }
    sum
}

pub fn shifts(seed: u64) -> u64 {
    let (mut state, mut sum) = (seed, 0);
    for _ in 0..500 {
        let (a, by) = (edge(&mut state), next(&mut state) as u32);
        mix(&mut sum, a.wrapping_shl(by) ^ a.wrapping_shr(by));
        mix(&mut sum, (a as i64).wrapping_shr(by) as u64);
        mix(&mut sum, (a as i32).wrapping_shr(by) as u64);
        mix(&mut sum, (a as u32).wrapping_shl(by) as u64);
        mix(&mut sum, (a as i16).wrapping_shr(by) as u64);
        mix(&mut sum, (a as u8).wrapping_shl(by) as u64);
        mix(&mut sum, a.rotate_left(by % 64) ^ (a as u32).rotate_right(by % 32) as u64);
        mix(&mut sum, (a as u8).rotate_left(by % 8) as u64);
        let wide = ((a as u128) << 64 | by as u128) >> (by % 128);
        mix(&mut sum, wide as u64 ^ (wide >> 64) as u64);
    }
    sum
}

pub fn comparisons(seed: u64) -> u64 {
    let (mut state, mut sum) = (seed, 0);
    for _ in 0..500 {
        let (a, b) = (edge(&mut state), edge(&mut state));
        let mut bits = 0u64;
        for is_so in [
            a < b,
            a <= b,
            (a as i64) < b as i64,
            (a as i64) >= b as i64,
            (a as i32) < b as i32,
            a as u32 > b as u32,
            (a as i8) <= b as i8,
            a as u16 == b as u16,
            (a as u128) << 64 < (b as u128) << 63,
            a as i64 as i128 > b as i64 as i128,
        ] {
            bits = bits * 2 + is_so as u64;
        }
        mix(&mut sum, bits);
        mix(&mut sum, a.max(b) ^ (a as i64).min(b as i64) as u64);
        mix(&mut sum, a.abs_diff(b));
    }
    sum
}

pub fn saturating(seed: u64) -> u64 {
    let (mut state, mut sum) = (seed, 0);
    for _ in 0..500 {
        let (a, b) = (edge(&mut state), edge(&mut state));
        mix(&mut sum, a.saturating_add(b));
        mix(&mut sum, a.saturating_sub(b));
        mix(&mut sum, (a as i64).saturating_add(b as i64) as u64);
        mix(&mut sum, (a as i32).saturating_sub(b as i32) as u64);
        mix(&mut sum, (a as i8).saturating_mul(b as i8) as u64);
        mix(&mut sum, a.checked_mul(b).unwrap_or(3));
        mix(&mut sum, (a as u8).checked_add(b as u8).map_or(300, |it| it as u64));
        let (total, has_wrapped) = (a as i64).overflowing_add(b as i64);
        mix(&mut sum, total as u64 ^ has_wrapped as u64);
    }
    sum
}

/// A `match` is written as a table when its keys are close together, and else as a comparison for each key.
pub fn switches(seed: u64) -> u64 {
    let (mut state, mut sum) = (seed, 0);
    for _ in 0..500 {
        let a = edge(&mut state);
        let few = next(&mut state) as u32 >> 29;
        for number in [a, few as u64, few as u64 + 0xffff_fffe] {
            dense(&mut sum, number);
            sparse(&mut sum, number);
            above_32_bits(&mut sum, number);
        }
        // The upper 32 bits of these are clear, so that no key above them can be theirs.
        for number in [a as u32, few] {
            dense(&mut sum, number as u64);
            sparse(&mut sum, number as u64);
            above_32_bits(&mut sum, number as u64);
            without_otherwise(&mut sum, number as u64 % 8);
        }
        negative(&mut sum, a as i64);
        negative(&mut sum, -(few as i64));
        negative_half(&mut sum, a as i32);
        negative_half(&mut sum, few as i32 - 5);
        negative_byte(&mut sum, a as i8);
        negative_byte(&mut sum, few as i8 - 5);
    }
    sum
}

/// A call, so that a `match` stays one and doesn't become a table of numbers.
#[inline(never)]
fn note(sum: &mut u64, number: u64) {
    mix(sum, number);
}

#[inline(always)]
fn dense(sum: &mut u64, number: u64) {
    match number {
        1 => note(sum, 11),
        2 => {
            note(sum, number);
            note(sum, 12)
        }
        3 => note(sum, 13),
        5 => {
            note(sum, number);
            note(sum, 14)
        }
        6 => note(sum, 15),
        _ => note(sum, number),
    }
}

#[inline(always)]
fn sparse(sum: &mut u64, number: u64) {
    match number {
        0 => note(sum, 21),
        5 => {
            note(sum, number);
            note(sum, 22)
        }
        1000 => note(sum, 23),
        0xffff_ffff => {
            note(sum, number);
            note(sum, 24)
        }
        0x7_0000_0005 => note(sum, 25),
        u64::MAX => {
            note(sum, number);
            note(sum, 26)
        }
        _ => note(sum, number),
    }
}

#[inline(always)]
fn above_32_bits(sum: &mut u64, number: u64) {
    match number {
        0x1_0000_0000 => note(sum, 31),
        0x1_0000_0001 => {
            note(sum, number);
            note(sum, 32)
        }
        0x1_0000_0002 => note(sum, 33),
        0x1_0000_0003 => {
            note(sum, number);
            note(sum, 34)
        }
        0x1_0000_0004 => note(sum, 35),
        0x1_0000_0006 => {
            note(sum, number);
            note(sum, 36)
        }
        _ => note(sum, number),
    }
}

#[inline(always)]
fn without_otherwise(sum: &mut u64, number: u64) {
    match number {
        0 => note(sum, 41),
        1 => {
            note(sum, number);
            note(sum, 42)
        }
        2 => note(sum, 43),
        3 => {
            note(sum, number);
            note(sum, 44)
        }
        4 => note(sum, 45),
        5 => {
            note(sum, number);
            note(sum, 46)
        }
        6 => note(sum, 47),
        7 => {
            note(sum, number);
            note(sum, 48)
        }
        0x1_0000_0000 => note(sum, 49),
        // SAFETY: the caller gives a remainder by 8.
        _ => unsafe { std::hint::unreachable_unchecked() },
    }
}

#[inline(always)]
fn negative(sum: &mut u64, number: i64) {
    match number {
        -1 => note(sum, 51),
        -2 => {
            note(sum, number as u64);
            note(sum, 52)
        }
        -3 => note(sum, 53),
        -5 => {
            note(sum, number as u64);
            note(sum, 54)
        }
        -6 => note(sum, 55),
        i64::MIN => {
            note(sum, number as u64);
            note(sum, 56)
        }
        _ => note(sum, number as u64),
    }
}

#[inline(always)]
fn negative_half(sum: &mut u64, number: i32) {
    match number {
        -1 => note(sum, 71),
        -2 => {
            note(sum, number as u64);
            note(sum, 72)
        }
        -3 => note(sum, 73),
        -5 => {
            note(sum, number as u64);
            note(sum, 74)
        }
        -6 => note(sum, 75),
        i32::MIN => {
            note(sum, number as u64);
            note(sum, 76)
        }
        _ => note(sum, number as u64),
    }
}

#[inline(always)]
fn negative_byte(sum: &mut u64, number: i8) {
    match number {
        -1 => note(sum, 61),
        -2 => {
            note(sum, number as u64);
            note(sum, 62)
        }
        -3 => note(sum, 63),
        -5 => {
            note(sum, number as u64);
            note(sum, 64)
        }
        -6 => note(sum, 65),
        i8::MIN => {
            note(sum, number as u64);
            note(sum, 66)
        }
        _ => note(sum, number as u64),
    }
}

pub fn bits(seed: u64) -> u64 {
    let (mut state, mut sum) = (seed, 0);
    for _ in 0..500 {
        let a = edge(&mut state);
        mix(&mut sum, (a.leading_zeros() + 100 * a.trailing_zeros() + 10000 * a.count_ones()) as u64);
        mix(&mut sum, ((a as u16).leading_zeros() + 100 * (a as u8).trailing_zeros()) as u64);
        mix(&mut sum, a.swap_bytes() ^ (a as u32).swap_bytes() as u64);
        mix(&mut sum, (a as u16).swap_bytes() as u64);
        mix(&mut sum, a & a.wrapping_neg() ^ !(a >> 3));
    }
    sum
}
