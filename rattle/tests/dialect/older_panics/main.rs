// Copyright 2026 The Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Before 2021, a `panic!` with one argument gives that value itself to the hook, even a string with
//! braces. Each case runs on a thread of its own, and its hook never returns, since the panic would then end
//! the program.

use std::panic;
use std::panic as stop;
use std::sync::Barrier;
use std::thread;

const CASES: u32 = 20;

/// The main thread and the hook of the case that runs meet here once the hook has printed.
static SAID: Barrier = Barrier::new(2);

macro_rules! fail {
    ($message:expr) => {
        panic!($message)
    };
    () => {
        panic!("{from} a macro")
    };
}

const fn half(number: u32) -> u32 {
    assert!(number % 2 == 0, "{number} is odd");
    number / 2
}

#[derive(Debug)]
struct Code(#[allow(dead_code)] u8);

fn run(case: u32) {
    let (name, no) = ("Ada", case == CASES);
    match case {
        0 => panic!(),
        1 => panic!("{}"),
        2 => panic!("{name} {{}}",),
        3 => panic!(name),
        4 => panic!(format!("{} made this", name)),
        5 => panic!(7),
        6 => panic!(Code(3)),
        7 => panic!("{} and {{}}", name),
        8 => panic!("{name} and {}", 1, name = name),
        9 => assert!(no, "{}"),
        10 => assert!(no, name),
        11 => assert!(no, "{:>5}", name),
        12 => assert!(no),
        13 => debug_assert!(no, "{name}"),
        14 => unreachable!("{}"),
        15 => unreachable!(case),
        16 => unreachable!("{:?}", name),
        17 => fail!(),
        18 => fail!("{passed}"),
        19 => stop!("{renamed}"),
        _ => std::panic!("{}", half(case + 1)),
    }
}

fn main() {
    println!("{}", half(8));
    for case in 0..CASES + 1 {
        print!("{}: ", case);
        // A panic takes the hook out, so each case sets it again.
        panic::set_hook(Box::new(|info| {
            let payload = info.payload();
            if let Some(text) = payload.downcast_ref::<&'static str>() {
                println!("{}", text);
            } else if let Some(text) = payload.downcast_ref::<String>() {
                println!("{}", text);
            } else if let Some(number) = payload.downcast_ref::<i32>() {
                println!("the number {}", number);
            } else {
                println!("the code {:?}", payload.downcast_ref::<Code>());
            }
            SAID.wait();
            loop {
                thread::park();
            }
        }));
        thread::spawn(move || run(case));
        SAID.wait();
    }
}
