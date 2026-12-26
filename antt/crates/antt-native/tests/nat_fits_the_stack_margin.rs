// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! The library behind `nat` knows nothing of the kernel's stack budget. So a call that starts just above
//! the budget's floor must fit into `StackBudget::MARGIN`.
//!
//! The test fills a stretch of its own thread's stack with one byte, makes the call, and reads the stretch back through
//! `/proc/self/mem`. The thread's stack is eight margins long, so a call that takes too much is reported, not a crash.
#![cfg(target_os = "linux")]

use antt_native::nat::{DIV, MOD, MUL, Nat, OPS, POW};
use antt_terms::StackBudget;
use antt_terms::native::ScalarLiterals;
use std::hint::black_box;
use std::os::unix::fs::FileExt;

const FILL: u8 = 0xA5;
const FILLED: usize = StackBudget::MARGIN;

/// Fills the stack below the caller's frame, and gives the lowest address filled.
#[inline(never)]
fn fill() -> usize {
    let mut stretch = [FILL; FILLED];
    black_box(&mut stretch).as_ptr().addr()
}

/// How many bytes of stack `call` took, and at most a frame or two more; `FILLED` or more if it took all that was filled.
///
/// The count starts in this function's own frame, which lies above all that `call` can write to. The top of the filled
/// stretch would not do: `fill` keeps saved registers above it, how many depends on the processor, and a call's first
/// bytes would be missed.
#[inline(never)]
fn stack_taken(call: &mut dyn FnMut()) -> usize {
    let here = 0u8;
    let top = std::ptr::from_ref(black_box(&here)).addr();
    let memory = std::fs::File::open("/proc/self/mem")
        .expect("cannot open /proc/self/mem, through which this test reads its stack");
    let mut read = vec![0; FILLED];
    let lowest = fill();
    call();
    (memory.read_exact_at(&mut read, lowest as u64))
        .expect("cannot read the stretch of stack back through /proc/self/mem");
    top - (lowest + read.iter().take_while(|byte| **byte == FILL).count())
}

/// A number of `limbs` 64-bit words whose highest bit is clear, so that a division has to shift its operands.
fn number(limbs: usize, seed: u64) -> Vec<u8> {
    let mut state = seed;
    let mut bytes: Vec<u8> = (0..limbs * 8)
        .map(|_| {
            state = (state.wrapping_mul(6_364_136_223_846_793_005))
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 56) as u8
        })
        .collect();
    bytes[limbs * 8 - 1] = 1;
    bytes
}

#[test]
fn no_call_takes_a_third_of_the_margin() {
    let on_a_long_stack = std::thread::Builder::new().stack_size(8 * StackBudget::MARGIN);
    let measured = on_a_long_stack.spawn(|| {
        let known = stack_taken(&mut || {
            black_box(&mut [0u8; 100_000]);
        });
        assert!(
            (100_000..110_000).contains(&known),
            "the measure is off, so this test shows nothing: a frame of 100,000 bytes was read as {known}"
        );
        let mut most = (0, String::new());
        let mut measure = |what: String, call: &mut dyn FnMut()| {
            most = std::mem::take(&mut most).max((stack_taken(call), what));
        };
        // (one pair with a divisor of one word, which the sizes below don't hold)
        let mut pairs = vec![(4000, 1)];
        let sizes = || {
            std::iter::successors(Some(64usize), |n| Some(n + n / 5)).take_while(|n| *n < 20_000)
        };
        pairs.extend(
            sizes().flat_map(|m| sizes().take_while(move |n| *n <= m).map(move |n| (m, n))),
        );
        for (m, n) in pairs {
            let (x, y) = (number(m, 1), number(n, 2));
            for op in [MUL, DIV, MOD] {
                measure(format!("{} on {m} and {n} limbs", OPS[op]), &mut || {
                    black_box(Nat.reduce(op, &[&x, &y]));
                });
            }
            if n == 1 || n == m {
                let mut text = String::new();
                measure(format!("printing {m} limbs"), &mut || text = Nat.print(&x));
                measure(format!("parsing {m} limbs"), &mut || {
                    black_box(Nat.parse(&text));
                });
                for exponent in [2, 3, 5, 10] {
                    measure(format!("{m} limbs to the power {exponent}"), &mut || {
                        black_box(Nat.reduce(POW, &[&x, &[exponent]]));
                    });
                }
            }
        }
        most
    });
    let (bytes, what) = (measured.unwrap().join())
        .expect("the measuring thread panicked; its message stands above");
    eprintln!("the most stack: {bytes} bytes, for {what}");
    assert!(
        bytes < StackBudget::MARGIN / 3,
        "`nat` took {bytes} bytes of stack for {what}, a third or more of `StackBudget::MARGIN` ({} bytes), the room kept free below \
         the kernel's last check of the stack. Find out why the need grew, or raise the margin.",
        StackBudget::MARGIN
    );
}
