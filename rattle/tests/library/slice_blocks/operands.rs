// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Which side's `eq` the methods of a slice call: an `eq` can see it, and `strip_prefix` differs from `starts_with`.

use std::cell::Cell;

struct Sided<'a> {
    name: &'static str,
    left: &'a Cell<&'static str>,
}

impl PartialEq for Sided<'_> {
    fn eq(&self, _: &Self) -> bool {
        self.left.set(self.name);
        true
    }
}

fn main() {
    let left = Cell::new("nobody");
    let item = |name| Sided { name, left: &left };
    let (items, part) = ([item("items"), item("items")], [item("part")]);
    let says = |method: &str, holds: bool| {
        assert!(holds);
        println!("{method} {}", left.replace("nobody"));
    };
    says("==", items[..1] == part[..]);
    says("contains", items.contains(&part[0]));
    says("starts_with", items.starts_with(&part));
    says("ends_with", items.ends_with(&part));
    says("strip_prefix", items.strip_prefix(&part).is_some());
    says("strip_suffix", items.strip_suffix(&part).is_some());
}
