// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! What isn't an `AsyncFn`.

fn each(_: impl AsyncFn(u8) -> u8) {}

fn once(_: impl AsyncFnOnce(String) -> usize) {}

fn plain(x: u8) -> u8 {
    x
}

async fn wide(x: u8) -> u64 {
    x as u64
}

fn no_future() {
    each(plain);
    each(|x: u8| x);
}

fn other_output() {
    each(wide);
    each(async |x| x as u16);
}

fn other_parameters() {
    once(async |x: u8| x as usize);
    each(async || 1);
}

fn moves_out(text: String) {
    each(async move |_| {
        drop(text);
        1
    });
}

async fn object(f: &dyn AsyncFn(u8) -> u8) -> u8 {
    f(1).await
}

fn main() {}
