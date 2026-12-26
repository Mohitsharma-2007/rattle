// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! `AsyncFn`, `AsyncFnMut` and `AsyncFnOnce` bounds.

use std::future::Future;
use std::task::{Context, Poll, Waker};

async fn twice<F: AsyncFn(u8) -> u8>(f: F) -> u8 {
    f(1).await + f(2).await + once(f).await
}

async fn once<F: AsyncFnOnce(u8) -> u8>(f: F) -> u8 {
    f(1).await
}

async fn again<F: AsyncFnMut(u8) -> u8>(mut f: F) -> u8 {
    let first = f(1).await;
    first + f(2).await + again_by_ref(&mut f).await
}

async fn again_by_ref<F>(f: &mut F) -> u8
where
    F: AsyncFnMut(u8) -> u8,
{
    f(3).await
}

/// The argument is lent for each call alone.
async fn lent(f: impl AsyncFn(&str) -> usize) -> usize {
    let text = String::from("four");
    f(&text).await + f("text").await
}

async fn silent(f: impl AsyncFn()) {
    f().await;
}

async fn two<T, F: AsyncFn(T, T) -> bool>(f: F, left: T, right: T) -> bool {
    f(left, right).await
}

struct Handler<F>(F);

impl<F: AsyncFn(u32) -> Result<u32, String>> Handler<F> {
    async fn handle(&self, request: u32) -> String {
        match (self.0)(request).await {
            Ok(answer) => format!("ok {answer}"),
            Err(error) => format!("failed: {error}"),
        }
    }
}

async fn double(x: u8) -> u8 {
    x * 2
}

async fn length(text: &str) -> usize {
    text.len()
}

fn run<F: Future>(future: F) -> F::Output {
    let mut pinned = Box::pin(future);
    match pinned.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("it waits"),
    }
}

fn main() {
    let name = String::from("abc");
    println!("closure: {}", run(twice(async |x| x + name.len() as u8)));
    println!("reference: {}", run(twice(&async |x| x + name.len() as u8)));
    println!("function: {} {}", run(twice(double)), run(again(double)));

    let mut total = 0;
    let sum = run(again(|x| {
        total += x;
        double(total)
    }));
    println!("changes: {sum} {total}");

    println!("lent: {} {}", run(lent(length)), run(lent(async |text| text.len() + 1)));
    println!("annotated: {}", run(lent(async |text: &str| text.len() + 2)));
    run(silent(async || println!("silent: {name}")));
    println!("two: {}", run(two(async |a, b| a == b, "x", "y")));

    let handler = Handler(async |request| {
        if request == 0 {
            return Err(String::from("zero"));
        }
        Ok(100 / request)
    });
    println!("handler: {}, {}", run(handler.handle(4)), run(handler.handle(0)));

    println!("moved: {}", run(once(async move |x| x + name.into_bytes()[0])));
}
