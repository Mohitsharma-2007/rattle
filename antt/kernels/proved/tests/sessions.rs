// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

use antt_proved::{Census, Kernel};

/// The first byte of the answer to a frame of one part, or 255 if that is no frame.
fn ask(kernel: &Kernel, part: &[u8]) -> u8 {
    let (limits, mut answer) = ([0xff, 0xff, 0x7f, 0xff, 0xff, 0xff, 0x7f], Vec::new());
    let frame = [&limits, part].concat();
    let deep = std::thread::Builder::new().stack_size(1 << 26);
    let exchange = || kernel.connect().exchange(&frame, 0, &mut answer);
    let framed = std::thread::scope(|s| deep.spawn_scoped(s, exchange).expect("a thread").join());
    let framed = framed.expect("it never unwinds");
    assert_eq!(framed, !answer.is_empty());
    answer.first().map_or(255, |it| *it)
}

#[test]
#[cfg_attr(miri, ignore = "too many for Miri")]
fn many_sessions_at_once() {
    let all = Vec::from_iter((0..3000).map(|_| Kernel::open()));
    for kernel in &all {
        assert_eq!(ask(kernel, b"\0\0\x0aPrim.Fiber"), 0);
    }
}

/// `data E` with no constructor, as data 0
const EMPTY: &[u8] = &[2, 0, 0, 0, 0, 0, 0, 1, 0, 0];
/// `4 : E = 3`
const PROOF: &[u8] = &[1, 4, 2, 11, 0, 0, 0, 1, 3, 0, 0, 0, 0, 0, 1];

#[test]
fn the_census_counts_what_came_on_trust() {
    let kernel = Kernel::open();
    // 3 : E = E
    let false_one = |tag| [tag, 3, 1, 11, 0, 0, 0, 0, 0, 0, 0, 0];
    let said = [EMPTY, &false_one(1), &false_one(17), PROOF].map(|it| ask(&kernel, it));
    assert_eq!(said, [0, 2, 0, 0]);
    assert_eq!(kernel.census(&[(0, 4)]).on_trust, 1);
}

#[test]
fn the_census_finds_a_body_that_never_came() {
    let kernel = Kernel::open();
    // 3 : E, its body to come; then the judgment 3 : E, which gives it none
    let late = [1, 3, 1, 11, 0, 0, 0, 0, 0, 4, 0];
    let judged = [5, 2, 11, 0, 0, 0, 1, 3, 0, 0, 0, 0, 0, 1];
    let said = [EMPTY, &late, &judged, PROOF].map(|it| ask(&kernel, it));
    assert_eq!(said, [0; 4]);
    let (absent, without_a_body) = (1, vec![3]);
    let found = Census {
        on_trust: 0,
        absent,
        without_a_body,
    };
    assert_eq!(kernel.census(&[(0, 4), (0, 5)]), found);
    assert_eq!(kernel.census(&[(1, 0)]), Census::default());
}

/// More nodes than a definition needs to go on the shelf.
const LARGE: u64 = if cfg!(miri) { 16 } else { 8200 };

fn bytes(numbers: &[u64]) -> Vec<u8> {
    let mut out = Vec::new();
    for &(mut n) in numbers {
        while n >= 128 {
            out.push(n as u8 | 128);
            n >>= 7;
        }
        out.push(n as u8);
    }
    out
}

/// The nodes Type 1, Type 0, Type 0 → Type 0, and so on: the last, of number `arrows + 1`, has so many arrows.
fn chain(arrows: u64) -> Vec<u64> {
    let mut nodes = vec![4, 0, 1, 0, 4, 1, 0, 0, 5, 0, 1, 120, 1, 1];
    (2..=arrows).for_each(|k| nodes.extend([5, 0, k, 1]));
    nodes
}

/// `id : Type 1`, such a chain
fn large(id: u64, arrows: u64) -> Vec<u8> {
    let end = [0, id, 0, 0, arrows + 1];
    bytes(&[&[1, id, arrows + 2], &chain(arrows)[..], &end].concat())
}

/// Whether `id` is such a chain, where the symbol holds.
fn is_chain(id: u64, arrows: u64, symbol: u64) -> Vec<u8> {
    let sides = [49, symbol, 25, 1, 1, id, 0, 5, 0, 2, 1, 5, 0, 3, 5];
    let end = [0, 0, 1, arrows + 5, arrows + 6];
    bytes(&[&[5, arrows + 7], &chain(arrows)[..], &sides, &end].concat())
}

/// The symbols 3, and 4 which entails 3.
const SYMBOLS: [&[u8]; 2] = [&[1, 3, 1, 23, 0, 0, 3, 0], &[1, 4, 1, 49, 3, 0, 0, 3, 0]];

#[test]
fn a_large_body_comes_back_for_a_task_that_does_not_name_it() {
    let kernel = Kernel::open();
    // 6 : Type 1, sealed by 3 over 5
    let seal = [1, 6, 4, 4, 0, 1, 0, 49, 3, 1, 5, 0, 35, 3, 2, 1, 0, 6, 2, 3];
    let body = large(5, LARGE);
    let said = [SYMBOLS[0], SYMBOLS[1], &body, &seal].map(|it| ask(&kernel, it));
    assert_eq!(said, [0; 4]);
    assert_eq!(kernel.census(&[(0, 6)]), Census::default());
    // (it has a body, so it takes no other and cannot be made an axiom)
    let said = [&[4, 5, 1, 4, 0, 0, 0, 0][..], &[8, 5], &body].map(|it| ask(&kernel, it));
    assert_eq!(said, [255; 3]);
    let said = [LARGE + 1, LARGE].map(|arrows| ask(&kernel, &is_chain(6, arrows, 4)));
    assert_eq!(said, [1, 0]);
}

/// `3 : Type 1 = Type 0`, with `count` more nodes that nothing refers to
fn beside(count: u64, more: &[u64]) -> Vec<u8> {
    let (types, end) = ([4, 0, 1, 0, 4, 1, 0, 0], [1, 0, 0, 0, 0, 1]);
    bytes(&[&[1, 3, 2 + count], &types[..], more, &end].concat())
}

#[test]
#[cfg_attr(miri, ignore = "too long for Miri")]
fn long_lists_that_many_nodes_copy_meet_a_limit() {
    for (n, said) in [(600, 0), (6000, 3)] {
        // a level of 16n entries, used by n nodes
        let level = [&[4, 2, 0, 16 * n][..], &[0, 0].repeat(16 * n as usize)].concat();
        let used = [level, [4, 2].repeat(n as usize - 1)].concat();
        assert_eq!(ask(&Kernel::open(), &beside(n, &used)), said);
        // a system of n rows, which n extension types have for their boundary
        let rows = [
            &[0, 0, 17, 20, 2, 1, 38, 2 * n][..],
            &[1, 4].repeat(n as usize),
        ]
        .concat();
        let used = Vec::from_iter((1..=n).flat_map(|k| [32, k + 4, k]));
        assert_eq!(
            ask(&Kernel::open(), &beside(4 + n, &[rows, used].concat())),
            said
        );
    }
}

#[test]
fn an_overlong_number_is_no_frame() {
    let kernel = Kernel::open();
    // nine continuation bytes and a last one that would take the number past 2^64
    let overlong = [&[0xff; 9][..], &[0x02]].concat();
    let mut answer = Vec::new();
    assert!(!kernel.connect().exchange(&overlong, 0, &mut answer));
    // (the door is spent, but the number was refused as no frame, not as the kernel breaking)
    assert!(answer.is_empty());
    assert_eq!(ask(&kernel, b"\0\0\x0aPrim.Fiber"), 0);
}

#[test]
fn threads_shelve_bodies_and_take_them_back() {
    let kernel = &Kernel::open();
    assert_eq!(ask(kernel, SYMBOLS[0]), 0);
    std::thread::scope(|s| {
        for k in 0..3 {
            s.spawn(move || assert_eq!(ask(kernel, &large(5 + k, LARGE + k)), 0));
        }
    });
    std::thread::scope(|s| {
        for k in 0..3 {
            s.spawn(move || {
                let next = (k + 1) % 3;
                assert_eq!(ask(kernel, &large(8 + k, LARGE + next)), 0);
                assert_eq!(ask(kernel, &is_chain(5 + next, LARGE + next, 3)), 0);
                assert_eq!(ask(kernel, &is_chain(8 + k, LARGE + k, 3)), 1);
            });
        }
    });
}
