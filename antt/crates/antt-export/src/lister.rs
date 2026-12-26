// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! THE LISTER: what the kernel says of the session and of each item it holds. NO READER OF A FILE
//! CAN CHECK MOST OF WHAT THIS MODULE GIVES (`docs/export-format.md`, "What is believed and what is
//! checked"); only a test inside antt can, and `tests/asks_the_kernel.rs` does. A reader believes
//! that the list is the session's, whole and in order, that the name and admission written
//! for an item are the ones that the kernel's public API gives for that one item, that its digests are
//! `antt_text::digest`'s of that item, and that the session's
//! byte is the trust report's answer. So this module copies them, gives each its byte, puts the
//! items in order, and does nothing else; [`crate::file`] only puts what it gives beside the
//! messages.

use antt_terms::Globals;
use antt_terms::globals::{DefBody, ItemRef};
use antt_terms::syntax::{DataId, DefId, RecordId};
use antt_terms::trust::Admission;
use antt_text::hash::Digest;
use std::sync::Arc;

/// One item as the kernel holds it.
pub struct Listed {
    pub item: ItemRef,
    /// A data declaration's is its first sort's.
    pub name: Arc<str>,
    pub admission: Admission,
    /// A definition's interface and body digests (its interface alone while its body is withheld); a
    /// declaration's one.
    pub digests: Vec<Digest>,
    /// Where its block of terms begins and ends in the session's arena: what the items are put in
    /// order by (an empty block stands before the one that begins where it does).
    pub block: (u32, u32),
}

/// 1 a definition, 2 a data declaration, 3 a record declaration.
pub fn kind_byte(item: ItemRef) -> u8 {
    match item {
        ItemRef::Def(_) => 1,
        ItemRef::Data(_) => 2,
        ItemRef::Record(_) => 3,
    }
}

impl Listed {
    /// 1 checked, 2 assumed, 3 on trust.
    pub fn admission_byte(&self) -> u8 {
        match self.admission {
            Admission::Checked => 1,
            Admission::Assumed => 2,
            Admission::Trusted => 3,
        }
    }
}

/// 1 if the kernel's trust report is clean, with the word of a `K` for the kernel's own, else 0.
pub fn session_byte<K: 'static>(g: &Globals) -> u8 {
    u8::from(g.trust_report().is_clean_under::<K>())
}

/// The header's lines `native` (section 7).
pub fn natives(g: &Globals) -> Vec<String> {
    let mut lines = Vec::new();
    for (_, extension) in g.natives().iter() {
        let name = extension.name();
        lines.push(format!("native {name}"));
        if let Some(scalar) = extension.scalar() {
            lines.push(format!("native {name} type {}", scalar.sort()));
            let operations = scalar.ops().iter();
            lines.extend(operations.map(|op| format!("native {name} operation {op}")));
        }
    }
    lines
}

/// Every item of the session, in the order in which the kernel closed their blocks of terms.
pub fn list(g: &Globals) -> Vec<Listed> {
    // (an id whose item was refused or withdrawn has an empty row)
    fn held<T>((row, id): (Option<&T>, u32)) -> Option<(&T, u32)> {
        Some((row?, id))
    }
    use antt_text::digest::Hashed as _;
    let hashed = "there is a hash of every item that the kernel holds";
    let defs = (g.defs().iter().zip(0..)).filter_map(held).map(|(d, i)| {
        let iface = g.iface_hash(DefId(i)).expect(hashed);
        let digests = match d.body {
            DefBody::Withheld => vec![iface],
            _ => vec![iface, g.body_hash(DefId(i)).expect(hashed)],
        };
        Listed {
            item: ItemRef::Def(DefId(i)),
            name: Arc::clone(&d.name),
            admission: d.admission,
            digests,
            block: (d.block.start, d.block.end),
        }
    });
    let datas = (g.datas().iter().zip(0..))
        .filter_map(held)
        .map(|(d, i)| Listed {
            item: ItemRef::Data(DataId(i)),
            name: Arc::clone(&d.sorts[0].name),
            admission: d.admission,
            digests: vec![g.data_hash(DataId(i)).expect(hashed)],
            block: (d.block.start, d.block.end),
        });
    let records = (g.records().iter().zip(0..))
        .filter_map(held)
        .map(|(r, i)| Listed {
            item: ItemRef::Record(RecordId(i)),
            name: Arc::clone(&r.name),
            admission: r.admission,
            digests: vec![g.record_hash(RecordId(i)).expect(hashed)],
            block: (r.block.start, r.block.end),
        });
    let mut all: Vec<Listed> = defs.chain(datas).chain(records).collect();
    all.sort_by_key(|l| l.block);
    all
}
