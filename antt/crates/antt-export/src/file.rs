// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! The file (`docs/export-format.md`, section 4): a header, then each item as the lister gives it, the
//! messages under its digests, and what stands beside them.

use crate::lister::{kind_byte, list, session_byte};
use crate::message;
use crate::stream::Bytes;
use antt_terms::Globals;
use antt_terms::globals::ItemRef;
use std::sync::Arc;

/// What the caller says of the session. The writer holds none of it to the kernel.
pub struct Header<'a> {
    /// which sources this antt was built from
    pub build: &'a str,
    /// how the session was made, in words: what was read, and the flags that bear on what its
    /// verdicts rest on
    pub made_by: &'a str,
}

/// The messages under `item`'s digests, in the digests' order. `Err`: the name of a definition
/// whose body the session was not given.
pub fn messages<M: Bytes + Default>(g: &Globals, item: ItemRef) -> Result<Vec<M>, Arc<str>> {
    let held = "the lister lists what the session holds";
    match item {
        ItemRef::Def(d) => {
            let d = g.def(d).expect(held);
            let body = message::def_body(g, d).ok_or_else(|| Arc::clone(&d.name))?;
            Ok(vec![message::def_interface(g, d), body])
        }
        ItemRef::Data(x) => Ok(vec![message::data(g, g.data(x).expect(held))]),
        ItemRef::Record(r) => Ok(vec![message::record(g, g.record(r).expect(held))]),
    }
}

/// The whole session. `Err`: the name of a definition whose body the session was not given.
pub fn write(g: &Globals, header: &Header<'_>) -> Result<Vec<u8>, Arc<str>> {
    write_under::<Globals>(g, header)
}

/// The same of a session that is clean if a `K` checked it. `Err`: the name of a definition whose
/// body the session was not given.
pub fn write_under<K: 'static>(g: &Globals, header: &Header<'_>) -> Result<Vec<u8>, Arc<str>> {
    let mut out = Vec::new();
    out.str("antt stored items 2");
    out.str(header.build);
    out.str(header.made_by);
    out.u8(session_byte::<K>(g));
    let items = list(g);
    let places: std::collections::HashMap<ItemRef, u32> =
        (items.iter().zip(0..)).map(|(l, n)| (l.item, n)).collect();
    out.count(items.len());
    for l in &items {
        // (the lister's three; that they stand before THIS item's messages is believed)
        out.u8(kind_byte(l.item));
        out.str(&l.name);
        out.u32(places[&l.item]);
        out.u8(l.admission_byte());
        let ms = messages::<Vec<u8>>(g, l.item)?;
        for (digest, m) in l.digests.iter().zip(ms) {
            out.extend_from_slice(&digest.0);
            out.bytes(&m);
        }
        let mut beside = Vec::new();
        let mentions = Vec::from_iter(g.mentions_of(l.item).iter().map(|m| places[m]));
        crate::beside::write(g, l.item, &mentions, &mut beside);
        out.bytes(&beside);
    }
    Ok(out)
}
