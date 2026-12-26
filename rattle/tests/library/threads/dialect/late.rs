// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! What is made or run late: `LazyCell` and `LazyLock` that change, a `Once` that threads wait for.

use std::cell::LazyCell;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Condvar, LazyLock, Mutex, Once};
use std::thread;
use std::time::Duration;

fn make(value: u32) -> u32 {
    println!("making {value}");
    value
}

static START: Once = Once::new();
static SEEN: AtomicU32 = AtomicU32::new(0);

fn main() {
    let mut cell = LazyCell::new(|| make(1));
    println!("{:?}", LazyCell::get(&cell));
    println!("{:?}", LazyCell::get_mut(&mut cell));
    *LazyCell::force_mut(&mut cell) += 10;
    *LazyCell::get_mut(&mut cell).unwrap() += 100;
    println!("{:?} {}", LazyCell::get(&cell), *cell);

    let mut lock = LazyLock::new(|| make(2));
    println!("{:?}", LazyLock::get(&lock));
    println!("{:?}", LazyLock::get_mut(&mut lock));
    *LazyLock::force_mut(&mut lock) += 10;
    *LazyLock::force_mut(&mut lock) += 100;
    println!("{:?} {}", LazyLock::get(&lock), *lock);

    let waiters: Vec<_> = (0..4)
        .map(|number| {
            thread::spawn(move || {
                if number % 2 == 0 { START.wait() } else { START.wait_force() }
                SEEN.load(Ordering::Relaxed)
            })
        })
        .collect();
    // Most of them are asleep by now, but the output is the same if they aren't.
    thread::sleep(Duration::from_millis(50));
    START.call_once_force(|state| {
        println!("{} {state:?}", state.is_poisoned());
        SEEN.store(7, Ordering::Relaxed);
    });
    START.call_once_force(|_| println!("never"));
    let seen: Vec<u32> = waiters.into_iter().map(|waiter| waiter.join().unwrap()).collect();
    println!("{seen:?} {}", START.is_completed());
    START.wait();

    let (mutex, condvar) = (Mutex::new(3), Condvar::new());
    #[allow(deprecated)]
    let (guard, was_notified) = condvar.wait_timeout_ms(mutex.lock().unwrap(), 20).unwrap();
    println!("{} {was_notified}", *guard);
}
