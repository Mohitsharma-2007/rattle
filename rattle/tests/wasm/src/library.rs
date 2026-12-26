// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The library.

use crate::{mix, next};
use std::alloc::{Layout, alloc, dealloc};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};

pub fn sorting(seed: u64) -> u64 {
    let (mut state, mut sum) = (seed, 0);
    for count in [0, 1, 2, 20, 21, 100, 1000] {
        let mut pairs: Vec<(u32, usize)> = Vec::new();
        for at in 0..count {
            pairs.push((next(&mut state) as u32 % 50, at));
        }
        pairs.sort_by_key(|pair| pair.0);
        for pair in &pairs {
            mix(&mut sum, pair.0 as u64 * 1000 + pair.1 as u64);
        }
        pairs.sort_unstable();
        pairs.dedup_by_key(|pair| pair.0);
        mix(&mut sum, pairs.len() as u64);
    }
    sum
}

pub fn maps(seed: u64) -> u64 {
    let (mut state, mut sum) = (seed, 0);
    let mut table: HashMap<u64, u64> = HashMap::new();
    let mut tree: BTreeMap<u64, u64> = BTreeMap::new();
    for _ in 0..3000 {
        let number = next(&mut state);
        let key = number % 500;
        if number >> 60 < 6 {
            mix(&mut sum, table.remove(&key).unwrap_or(1));
            mix(&mut sum, tree.remove(&key).unwrap_or(1));
        } else {
            mix(&mut sum, table.insert(key, number).unwrap_or(2));
            mix(&mut sum, tree.insert(key, number).unwrap_or(2));
        }
    }
    for (key, value) in &tree {
        mix(&mut sum, key ^ value);
        mix(&mut sum, table[key]);
    }
    sum
}

pub fn text(seed: u64) -> u64 {
    let (mut state, mut sum) = (seed, 0);
    for _ in 0..100 {
        let number = next(&mut state);
        let text = format!(
            "{number} {:x} {:>8} {:?} {:.3} {}",
            number as u32,
            number as i16,
            Some("a\n\u{e9}"),
            (number >> 40) as f64 / 64.0,
            (number >> 50) as f32,
        );
        for byte in text.bytes() {
            mix(&mut sum, byte as u64);
        }
        for word in text.split(' ') {
            mix(&mut sum, word.parse::<u64>().unwrap_or(9));
            mix(&mut sum, word.parse::<f64>().map_or(8, |it| it.to_bits()));
        }
        mix(&mut sum, text.to_uppercase().chars().count() as u64);
    }
    sum
}

/// Copies and fills of every small length and some long ones, also of parts that overlap and of nothing.
pub fn moves(seed: u64) -> u64 {
    let (mut state, mut sum) = (seed, 0);
    for size in (0..70).chain([127, 128, 129, 1000, 5000]) {
        let bytes: Vec<u8> = (0..size).map(|_| next(&mut state) as u8).collect();
        let mut copy = bytes.clone();
        copy.extend_from_slice(&bytes);
        let from = next(&mut state) as usize % (size + 1);
        let to = next(&mut state) as usize % (size + 1);
        copy.copy_within(from..from + size, to);
        copy.copy_within(from..from, to);
        copy[to..to + size / 3].fill(next(&mut state) as u8);
        copy.insert(from, 7);
        copy.remove(to);
        let mut words = vec![next(&mut state); size];
        for (word, byte) in words.iter_mut().zip(&copy) {
            *word = *word ^ *byte as u64;
        }
        let mut others = vec![0u64; size];
        for at in 0..size {
            others[at] = words[at];
        }
        others.rotate_left(size / 2);
        for byte in &copy {
            mix(&mut sum, *byte as u64);
        }
        for word in &others {
            mix(&mut sum, *word);
        }
    }
    sum
}

thread_local! {
    static STEPS: Cell<u8> = const { Cell::new(3) };
    static SUMS: [Cell<u64>; 9] = const { [const { Cell::new(5) }; 9] };
    static NAMES: RefCell<Vec<String>> = RefCell::new(vec![String::from("first")]);
}

/// Variables of a thread: of one byte, with an index, and one that is made at its first use.
pub fn thread_locals(seed: u64) -> u64 {
    let (mut state, mut sum) = (seed, 0);
    for _ in 0..200 {
        let number = next(&mut state);
        STEPS.set(STEPS.get().wrapping_add(number as u8));
        let step = STEPS.get();
        SUMS.with(|sums| {
            let place = &sums[step as usize % sums.len()];
            place.set(place.get().rotate_left(7) ^ number);
            mix(&mut sum, sums[number as usize % sums.len()].get());
        });
        NAMES.with_borrow_mut(|names| {
            if step % 3 == 0 {
                names.push(step.to_string());
            }
            mix(&mut sum, names[number as usize % names.len()].len() as u64);
        });
    }
    let names = NAMES.replace(Vec::new());
    mix(&mut sum, names.len() as u64);
    NAMES.set(vec![names.concat()]);
    sum
}

/// Blocks of the default allocator keep what is written to them, and start where they have to.
pub fn blocks(seed: u64) -> u64 {
    let (mut state, mut sum) = (seed, 0);
    let mut live: Vec<(*mut u8, Layout, u8)> = Vec::new();
    for _ in 0..3000 {
        let number = next(&mut state);
        if number % 5 < 3 {
            let layout = Layout::from_size_align(1 + (number >> 8) as usize % 700, 1 << ((number >> 32) % 9)).unwrap();
            let (block, mark) = (unsafe { alloc(layout) }, (number >> 40) as u8);
            mix(&mut sum, (block as usize % layout.align()) as u64);
            for at in 0..layout.size() {
                unsafe { *block.add(at) = mark };
            }
            live.push((block, layout, mark));
        } else if !live.is_empty() {
            let (block, layout, mark) = live.swap_remove((number >> 8) as usize % live.len());
            let changed = (0..layout.size()).filter(|at| unsafe { *block.add(*at) } != mark).count();
            mix(&mut sum, changed as u64);
            unsafe { dealloc(block, layout) };
        }
    }
    mix(&mut sum, live.len() as u64);
    sum
}
