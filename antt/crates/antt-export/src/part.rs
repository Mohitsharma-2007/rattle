// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! A PART of a session (`docs/export-format.md`, section 4, "A part").

use crate::file::{Header, messages};
use crate::stream::Bytes;
use antt_terms::Globals;
use antt_terms::globals::{DefBody, ItemRef};
use antt_terms::syntax::Name;
use antt_text::digest::Hashed;
use antt_text::hash::Sha256;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

const HELD: &str = "a part holds what the session holds";

/// The items of a part, in its order, each with whether it is whole.
pub struct Part<'g> {
    g: &'g Globals,
    items: Vec<(ItemRef, bool)>,
}

/// A message, with the names of the variables that its records bind.
#[derive(Default)]
struct Named {
    message: Vec<u8>,
    binders: Vec<Name>,
}

impl Bytes for Named {
    fn u8(&mut self, x: u8) {
        self.message.u8(x);
    }
    fn u32(&mut self, x: u32) {
        self.message.u32(x);
    }
    fn u64(&mut self, x: u64) {
        self.message.u64(x);
    }
    fn bytes(&mut self, b: &[u8]) {
        self.message.bytes(b);
    }
    fn binder(&mut self, name: Name) {
        self.binders.push(name);
    }
}

impl<'g> Part<'g> {
    /// `Err`: the name of one of `whole` that lacks its body and is no axiom.
    pub fn of(
        g: &'g Globals,
        whole: &[ItemRef],
        is_axiom: &dyn Fn(&str) -> bool,
    ) -> Result<Part<'g>, Arc<str>> {
        let name = |item| g.items().name_of(item).expect(HELD);
        let last_first = |items: &[ItemRef]| {
            let by_name: BTreeMap<_, _> = items.iter().map(|&it| (name(it), it)).collect();
            by_name.into_values().rev().map(|it| (it, false))
        };
        let is_whole: BTreeSet<ItemRef> = whole.iter().copied().collect();
        let mut todo: Vec<(ItemRef, bool)> = last_first(whole).collect();
        let (mut met, mut items) = (BTreeSet::new(), Vec::new());
        while let Some((item, its_turn)) = todo.pop() {
            if its_turn {
                items.push((item, true));
            } else if !met.insert(item) {
                continue;
            } else if !is_whole.contains(&item) {
                items.push((item, false));
            } else if match body(g, item) {
                Some(DefBody::Assumed) => !is_axiom(name(item)),
                other => other == Some(DefBody::Withheld),
            } {
                return Err(Arc::clone(name(item)));
            } else {
                todo.push((item, true));
                todo.extend(last_first(g.mentions_of(item)));
            }
        }
        Ok(Part { g, items })
    }

    /// `said`: the caller's own bytes for a whole item.
    pub fn write(
        &self,
        header: &Header<'_>,
        said: &dyn Fn(ItemRef) -> Vec<u8>,
        to: &mut dyn std::io::Write,
    ) -> std::io::Result<()> {
        let g = self.g;
        let mut out = Vec::new();
        out.str("antt stored items 2, a part");
        out.str(header.build);
        let natives = crate::lister::natives(g).into_iter();
        let lines = String::from_iter(natives.map(|line| format!("\n{line}")));
        out.str(&format!("{}{lines}", header.made_by));
        out.u8(0);
        out.count(self.items.len());
        let places: BTreeMap<ItemRef, u32> = self.items.iter().map(|it| it.0).zip(0..).collect();
        for &(item, whole) in &self.items {
            out.u8(crate::lister::kind_byte(item));
            out.str(g.items().name_of(item).expect(HELD));
            out.u32(places[&item]);
            if whole {
                out.u8(3 - u8::from(body(g, item) == Some(DefBody::Assumed)));
                let (mut binders, mut beside) = (Vec::new(), Vec::new());
                let ms = messages::<Named>(g, item).expect("Part::of refused a withheld item");
                for m in ms {
                    out.extend_from_slice(&Sha256::digest(&m.message).0);
                    out.bytes(&m.message);
                    binders.extend(m.binders);
                }
                let mut mentions = Vec::from_iter(g.mentions_of(item).iter().map(|m| places[m]));
                mentions.sort_unstable();
                crate::beside::write(g, item, &mentions, &mut beside);
                beside.count(binders.len());
                for x in binders {
                    beside.str(&g.terms().name_str(x));
                }
                beside.bytes(&said(item));
                out.bytes(&beside);
            } else {
                out.u8(4);
                let digest = match item {
                    ItemRef::Def(d) => g.iface_hash(d),
                    ItemRef::Data(x) => g.data_hash(x),
                    ItemRef::Record(r) => g.record_hash(r),
                };
                out.extend_from_slice(&digest.expect(HELD).0);
                out.bytes(&[]);
            }
            to.write_all(&out)?;
            out.clear();
        }
        to.write_all(&out)
    }
}

fn body(g: &Globals, item: ItemRef) -> Option<DefBody> {
    match item {
        ItemRef::Def(d) => Some(g.def(d).expect(HELD).body),
        ItemRef::Data(_) | ItemRef::Record(_) => None,
    }
}
