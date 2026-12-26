// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! The second writing of the encoding is held to the digests of the first, `antt_text::digest`: over every item
//! of every accept fixture's session, the prelude's among them; and, for the definitions of every
//! seventh fixture, over every subterm, by that module's public hash of a term.

mod common;

use antt_export::{file, lister, stream};
use antt_terms::globals::ItemRef;
use antt_text::hash::{Digest, Sha256};

fn sha256(m: &[u8]) -> Digest {
    let mut h = Sha256::new();
    h.update(m);
    h.finish()
}

/// SHA-256 of each message is the digest the kernel holds for it.
///
/// This fails if a byte of the stream or of a message's framing is not the kernel's.
#[test]
fn every_message_hashes_to_the_kernels_digest() {
    let (mut defs, mut datas, mut records, mut paths) = (0, 0, 0, 0);
    for (file, g) in common::sessions() {
        for l in lister::list(&g) {
            let messages = file::messages::<Vec<u8>>(&g, l.item).expect("every body is there");
            for (k, (digest, m)) in l.digests.iter().zip(messages).enumerate() {
                assert_eq!(sha256(&m), *digest, "{file}: {}, message {k}", l.name);
            }
            match l.item {
                ItemRef::Def(_) => defs += 1,
                ItemRef::Record(_) => records += 1,
                ItemRef::Data(x) => {
                    datas += 1;
                    let d = g.data(x).expect("listed");
                    paths += d.cons.iter().filter(|c| c.path.is_some()).count();
                }
            }
        }
    }
    // (so that the test cannot come to hold nothing of a kind)
    assert!(
        defs > 2000 && datas > 100 && records > 10 && paths > 10,
        "{defs} definitions, {datas} data and {records} record declarations, {paths} path constructors"
    );
}

/// The stream of every node that a definition reaches hashes to the kernel's public hash of that
/// term.
///
/// This fails if a form's record is wrong in a way that some whole item's digest does not show.
#[test]
fn every_subterm_of_a_definition_hashes_as_the_kernel_hashes_it() {
    let mut nodes = 0;
    for (file, g) in common::sessions().step_by(7) {
        let ts = g.terms();
        for d in g.defs().iter().flatten() {
            let mut todo: Vec<_> = [Some(d.ty), d.body.term()].into_iter().flatten().collect();
            let mut met = std::collections::HashSet::new();
            while let Some(t) = todo.pop() {
                if !met.insert(t) {
                    continue;
                }
                let mut m = Vec::new();
                stream::root(ts, &g, t, &mut m);
                let theirs = antt_text::digest::hash_term(ts, &g, t);
                assert_eq!(sha256(&m), theirs, "{file}: in {}", d.name);
                todo.extend(ts.children(t));
                nodes += 1;
            }
        }
    }
    assert!(nodes > 10_000, "only {nodes} nodes");
}

/// The list is complete; each item's name, looked up in the kernel, gives that item; an item
/// mentions only items that stand before it; and no two begin at one place, so that the order does
/// not depend on how a tie is settled.
///
/// This fails if the lister leaves an item out, gives one another's name, or the order stops being
/// one in which a reader meets every item after what it depends on.
#[test]
fn the_list_is_whole_and_in_an_order_that_puts_an_item_after_what_it_mentions() {
    use antt_terms::globals::DataName;
    for (file, g) in common::sessions() {
        let items = lister::list(&g);
        assert_eq!(items.len(), g.item_refs().count(), "{file}");
        let place = |r| items.iter().position(|l| l.item == r).expect("listed");
        for (n, l) in items.iter().enumerate() {
            let (found, mentions) = match l.item {
                ItemRef::Def(d) => (
                    g.lookup(&l.name) == Some(d),
                    &g.def(d).expect("listed").mentions,
                ),
                ItemRef::Data(x) => (
                    matches!(g.lookup_data(&l.name), Some(DataName::Sort(s)) if s.data == x && s.sort == 0),
                    &g.data(x).expect("listed").mentions,
                ),
                ItemRef::Record(r) => (
                    matches!(g.lookup_data(&l.name), Some(DataName::Record(q)) if q == r),
                    &g.record(r).expect("listed").mentions,
                ),
            };
            assert!(found, "{file}: the kernel knows {} as another item", l.name);
            for &m in mentions {
                assert!(place(m) < n, "{file}: {} mentions a later item", l.name);
            }
            assert!(n == 0 || items[n - 1].block < l.block, "{file}: {}", l.name);
        }
    }
}
