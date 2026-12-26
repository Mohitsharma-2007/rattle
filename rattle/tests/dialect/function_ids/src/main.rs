// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Function items and closures as `Any`.

use std::any::{type_name, Any, TypeId};

struct Scope {
    calls: Vec<&'static str>,
}

fn page(count: &u32, scope: &mut Scope) -> u32 {
    scope.calls.push("page");
    *count + 1
}

fn footer(count: &u32, scope: &mut Scope) -> u32 {
    scope.calls.push("footer");
    *count + 2
}

fn titles(names: &Vec<&'static str>, scope: &mut Scope) -> u32 {
    scope.calls.push("titles");
    names.len() as u32
}

fn plain() {}

struct Rendered {
    id: TypeId,
    name: &'static str,
    value: u32,
}

/// As a component is told from another by its function.
fn render<P: 'static, F: Fn(&P, &mut Scope) -> u32 + Any>(
    component: F,
    props: P,
    scope: &mut Scope,
) -> Rendered {
    Rendered {
        id: TypeId::of::<F>(),
        name: type_name::<F>(),
        value: component(&props, scope),
    }
}

fn id_of<T: Any>(_value: &T) -> TypeId {
    TypeId::of::<T>()
}

fn is_same<T: Any, U: Any>(_: T, _: U) -> bool {
    TypeId::of::<T>() == TypeId::of::<U>()
}

fn adder(by: u32) -> impl Fn(u32) -> u32 + 'static {
    move |it| it + by
}

fn last(name: &str) -> &str {
    name.rsplit("::").next().unwrap()
}

fn main() {
    let mut scope = Scope { calls: Vec::new() };
    let first = render(page, 1, &mut scope);
    let second = render(page, 2, &mut scope);
    let other = render(footer, 3, &mut scope);
    println!("{} {} {}", first.value, second.value, other.value);
    println!("{:?}", scope.calls);
    println!("the same function: {}", first.id == second.id);
    println!("two functions: {}", first.id == other.id);
    println!("{} {}", last(first.name).ends_with("page"), last(other.name).ends_with("footer"));

    let some = render(titles, vec!["a", "b"], &mut scope);
    let more = render(titles, vec!["c", "d", "e"], &mut scope);
    println!("{} {} the same: {}", some.value, more.value, some.id == more.id);

    let offset = 5;
    let one = move |it: u32| it + offset;
    let two = move |it: u32| it + offset;
    println!("a closure and itself: {}", id_of(&one) == id_of(&one));
    println!("two closures: {}", id_of(&one) == id_of(&two));
    println!("{} {}", one(1), two(2));

    println!("one closure of a function: {}", is_same(adder(1), adder(2)));
    println!("a function and a number: {}", is_same(plain, 0u8));

    let boxed: Box<dyn Any> = Box::new(one);
    println!("a boxed closure is a number: {}", boxed.is::<u32>());
}
