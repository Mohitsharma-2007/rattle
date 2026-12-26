// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Enums with fields under `repr(C)`, and `packed` structs. Each enum is read and written as the struct
//! that C would declare for one of its variants. `rustc` accepts this file too, and its program prints
//! the same.

use std::mem::{align_of, size_of, transmute};

/// All variants' fields start right after the tag.
#[repr(C)]
#[derive(Clone, Copy)]
enum Shape {
    Circle(f32),
    Rectangle { width: f32, height: f32 },
    Nothing,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CRectangle {
    tag: i32,
    width: f32,
    height: f32,
}

/// The fields start at 8, and only the empty array puts those of `Key` there. Rust lets an enum with
/// fields write a discriminant only if its `repr` names an integer.
#[repr(C, i32)]
#[derive(Clone, Copy)]
enum Event {
    Moved(u64, u8),
    Key([u64; 0], u8, u16),
    Closed = 9,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CMoved {
    tag: i32,
    distance: u64,
    button: u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CKey {
    tag: i32,
    start: [u64; 0],
    code: u8,
    count: u16,
}

/// It has a small tag.
#[repr(C, u8)]
#[derive(Clone, Copy)]
enum Sample {
    Low(u16),
    High { level: u16, is_loud: bool },
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CHigh {
    tag: u8,
    level: u16,
    is_loud: bool,
}

#[repr(C)]
enum Only {
    One(u8, u32),
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct Header {
    kind: u8,
    length: [u8; 2],
    flag: bool,
}

#[repr(C, packed(2))]
struct Pairs {
    a: u8,
    b: u16,
    header: Header,
}

/// More than its fields need, so it changes nothing.
#[repr(packed(8))]
struct Loose(u32, u8);

#[repr(packed)]
#[derive(Clone, Copy)]
struct Bytes([u8; 3]);

fn area(shape: Shape) -> f32 {
    match shape {
        Shape::Circle(radius) => 3.0 * radius * radius,
        Shape::Rectangle { width, height } => width * height,
        Shape::Nothing => 0.0,
    }
}

fn describe(event: &Event) -> u64 {
    match *event {
        Event::Moved(distance, button) => distance + button as u64,
        Event::Key(_, code, count) => code as u64 * 1000 + count as u64,
        Event::Closed => 1,
    }
}

fn enums() {
    println!("{} {}", size_of::<Shape>(), align_of::<Shape>());
    let shape = Shape::Rectangle { width: 2.0, height: 3.5 };
    let seen: CRectangle = unsafe { transmute(shape) };
    println!("{} {} {}", seen.tag, seen.width, seen.height);
    let back: Shape = unsafe { transmute(CRectangle { tag: 1, width: 4.0, height: 0.5 }) };
    println!("{} {} {}", area(back), area(Shape::Circle(1.0)), area(Shape::Nothing));

    println!("{} {}", size_of::<Event>(), align_of::<Event>());
    let events = [Event::Moved(70, 7), Event::Key([], 5, 600), Event::Closed];
    let moved = unsafe { *(&raw const events[0] as *const CMoved) };
    println!("{} {} {}", moved.tag, moved.distance, moved.button);
    let key = unsafe { *(&raw const events[1] as *const CKey) };
    println!("{} {} {}", key.tag, key.code, key.count);
    println!("{}", unsafe { *(&raw const events[2] as *const i32) });
    let key = CKey { tag: 1, start: [], code: 6, count: 31 };
    let moved: Event = unsafe { transmute(CMoved { tag: 0, distance: 500, button: 2 }) };
    let mut changed = [moved; 2];
    unsafe { *(&raw mut changed[1] as *mut CKey) = key };
    println!("{} {} {}", describe(&changed[0]), describe(&changed[1]), describe(&events[2]));

    println!("{} {}", size_of::<Sample>(), align_of::<Sample>());
    let high: CHigh = unsafe { transmute(Sample::High { level: 300, is_loud: true }) };
    println!("{} {} {}", high.tag, high.level, high.is_loud);
    if let Sample::Low(level) = Sample::Low(12) {
        println!("{}", level);
    }

    println!("{} {}", size_of::<Only>(), align_of::<Only>());
    let Only::One(a, b) = Only::One(1, 2);
    println!("{} {}", a, b);
}

fn structs() {
    println!("{} {}", size_of::<Header>(), align_of::<Header>());
    let header = Header { kind: 1, length: [2, 3], flag: true };
    let bytes: [u8; 4] = unsafe { transmute(header) };
    println!("{:?}", bytes);

    println!("{} {}", size_of::<Pairs>(), align_of::<Pairs>());
    let pairs = Pairs { a: 4, b: 5, header };
    // No field is aligned to more than its struct, so each can be borrowed.
    let (b, inner) = (&pairs.b, &pairs.header.length);
    println!("{} {} {:?}", pairs.a, b, inner);

    println!("{} {}", size_of::<Loose>(), align_of::<Loose>());
    let loose = Loose(6, 7);
    println!("{} {}", loose.0, loose.1);
    println!("{} {}", size_of::<Bytes>(), align_of::<Bytes>());
    println!("{:?}", { Bytes([8, 9, 10]).0 });
}

fn main() {
    enums();
    structs();
}
