// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! Trees as a host builds them: their bytes, their keys, and the order of a walk.

use antt_tree::bytes::{Bytes, Keyed};
use antt_tree::finding::Kind;
use antt_tree::looks::at_home;
use antt_tree::rows::{Block, Implicit, Kernel, Row};
use antt_tree::syntax::{
    Arg, ArgKind, Clause, Decl, DeclKind, Label, LamBinder, List, Marks, Origin, Passes, Tm, TmId,
    VarInfo,
};
use antt_tree::{Item, Place, Tree};

/// f : _; f = λ x → g x h g, from byte `from` on, with so many bytes to a node; and the body.
fn sample(from: u32, wide: u32, [g, h]: [Item; 2]) -> (Tree, TmId) {
    let (mut tree, mut next) = (Tree::default(), from);
    let mut place = || {
        next += wide;
        Place {
            start: next - wide,
            end: next,
        }
    };
    let [f, x] = ["f", "x"].map(|it| tree.add_name(it));
    let x = tree.add_var(VarInfo {
        name: x,
        at: place(),
        slot: 0,
        origin: Origin::Written,
        instance: false,
    });
    let global = |it| Tm::Global(it, Passes::default());
    let [ty, head, a, b, c] = [Tm::Blank, global(g), Tm::Var(x), global(h), global(g)]
        .map(|it| tree.add_tm(it, place(), Marks::default()));
    let args = tree.add_list([a, b, c].map(|it| Arg {
        kind: ArgKind::Explicit(it),
        upto: place(),
    }));
    let call = tree.add_tm(Tm::App(head, args), place(), Marks::default());
    let binders = tree.add_list([LamBinder::Var(x)]);
    let body = tree.add_tm(Tm::Lam(binders, call), place(), Marks::default());
    let clauses = tree.add_list([Clause {
        at: place(),
        pats: None,
        wheres: List::EMPTY,
        body,
    }]);
    tree.add_decl(Decl {
        name: Label {
            name: f,
            at: place(),
        },
        origin: Origin::Written,
        kind: DeclKind::Function { ty, clauses },
        private: true,
        sealing: Default::default(),
        levels: List::EMPTY,
        bounds: List::EMPTY,
        slots: 0,
    });
    (tree, body)
}

fn bytes(it: &impl Bytes) -> Vec<u8> {
    let mut out = Vec::new();
    it.put(&mut out);
    out
}

fn key(tree: &Tree, from: Option<u32>) -> (Vec<u8>, Vec<Item>) {
    let mut w = Keyed::default();
    w.from = from;
    tree.key(&mut w);
    (w.bytes, w.cited)
}

const ITEMS: [Item; 2] = [Item(900), Item(5)];

#[test]
fn a_tree_comes_back_from_its_bytes() {
    let (tree, body) = sample(40, 3, ITEMS);
    let all = bytes(&tree);
    let r = &mut &all[..];
    let back = Tree::take(r).expect("a tree");
    assert!(r.is_empty());
    assert_eq!(bytes(&back), all);
    assert_eq!(back.at(body), tree.at(body));
    assert!((0..all.len()).all(|len| Tree::take(&mut &all[..len]).is_none()));
}

#[test]
fn parts_come_first_whatever_their_numbers() {
    let (mut tree, body) = sample(40, 3, ITEMS);
    let (at, marks) = (tree.at(body), tree.marks(body));
    let early = tree.add_tm(Tm::Blank, at, marks);
    let late = tree.add_tm(Tm::InS(body), at, marks);
    tree.set_tm(early, Tm::OutS(late), at, marks);
    let mut met = Vec::new();
    tree.parts_first(|t| {
        tree.kids(t, |kid| assert!(met.contains(&kid)));
        met.push(t);
    });
    assert_eq!(met.len(), tree.tms());
}

#[test]
fn a_bool_is_only_zero_or_one() {
    assert_eq!(bool::take(&mut &[0u8][..]), Some(false));
    assert_eq!(bool::take(&mut &[1u8][..]), Some(true));
    for byte in 2..=u8::MAX {
        assert_eq!(bool::take(&mut &[byte][..]), None, "{byte}");
    }
    assert_eq!(<Option<u8> as Bytes>::take(&mut &[2u8, 0][..]), None);
}

#[test]
fn values_come_back_and_bytes_that_end_early_are_none() {
    for n in [0, 127, 128, u64::from(u32::MAX), u64::MAX] {
        assert_eq!(u64::take(&mut &bytes(&n)[..]), Some(n));
    }
    assert_eq!(u32::take(&mut &bytes(&(1u64 << 32))[..]), None);
    assert_eq!(u64::take(&mut &[0x80; 11][..]), None);
    assert_eq!(String::take(&mut &[1, 0xff][..]), None);
    assert_eq!(Kernel::take(&mut &[99][..]), None);
    let implicit = Implicit {
        name: "ℓ".into(),
        instance: true,
    };
    let it = (vec![Some(implicit), None], Kernel::Sealed(300));
    let all = bytes(&it);
    assert_eq!(Bytes::take(&mut &all[..]), Some(it));
    for len in 0..all.len() {
        let cut = <(Vec<Option<Implicit>>, Kernel)>::take(&mut &all[..len]);
        assert_eq!(cut, None);
    }
}

#[test]
fn a_key_leaves_places_out_or_counts_them_from_the_start() {
    let [here, moved, wider] = [(0, 3), (500, 3), (0, 4)].map(|it| sample(it.0, it.1, ITEMS).0);
    assert_ne!(bytes(&here), bytes(&moved));
    assert_eq!(key(&here, None), key(&moved, None));
    assert_eq!(key(&here, None), key(&wider, None));
    assert_eq!(key(&here, Some(0)), key(&moved, Some(500)));
    assert_ne!(key(&here, Some(0)), key(&wider, Some(0)));
}

#[test]
fn a_key_numbers_items_as_they_are_cited() {
    let [first, other, one] = [ITEMS, [Item(1), Item(2)], [Item(1); 2]];
    let [first, other, one] = [first, other, one].map(|it| key(&sample(0, 1, it).0, None));
    assert_eq!(first.0, other.0);
    assert_eq!((first.1, other.1), (ITEMS.into(), vec![Item(1), Item(2)]));
    assert_ne!(first.0, one.0);
}

#[test]
fn a_walk_meets_a_term_before_its_parts_in_the_order_of_the_text() {
    let (tree, body) = sample(0, 1, ITEMS);
    let met = |into_calls: bool| {
        let mut met = Vec::new();
        tree.walk(body, |t| {
            met.push(match tree[t] {
                Tm::Lam(..) => 'λ',
                Tm::App(..) => '@',
                Tm::Var(_) => 'x',
                Tm::Global(it, _) if it == ITEMS[0] => 'g',
                _ => 'h',
            });
            into_calls || !matches!(tree[t], Tm::App(..))
        });
        String::from_iter(met)
    };
    assert_eq!(met(true), "λ@gxhg");
    assert_eq!(met(false), "λ@");
}

#[test]
fn a_tree_goes_back_to_how_far_it_was_built() {
    let (mut tree, body) = sample(0, 1, ITEMS);
    let (before, built) = (bytes(&tree), tree.built());
    let name = tree.add_name("more");
    tree.add_tm(Tm::Numeral(name), Place::default(), Marks::default());
    tree.add_list([body, body]);
    tree.back_to(&built);
    assert_eq!(bytes(&tree), before);
}

#[test]
fn a_kind_is_found_by_its_name() {
    for name in ["TypeMismatch", "MissingCases", "NotKan", "Internal"] {
        assert_eq!(Kind::named(name).map(Kind::name).as_deref(), Some(name));
    }
    assert_eq!(Kind::named("TypeMismatch"), Some(Kind::TypeMismatch));
    assert_eq!(Kind::named("Mismatch"), None);
}

#[test]
fn home_is_the_module_that_declares_an_item_and_those_below_it() {
    let from = |prefix| at_home("Data.Nat.add", "add", prefix);
    assert!(from("Data.Nat.") && from("Data.Nat.Laws."));
    assert!(!from("Data.") && !from("Data.Natural.") && !from(""));
    assert!(at_home("add", "add", "") && !at_home("add", "add", "Data."));
}

#[test]
fn a_use_shares_the_outermost_blocks_that_it_has_in_common_with_the_item() {
    let block = |number, levels, params| Block {
        file: 1,
        number,
        levels,
        params,
    };
    let row = Row {
        name: "f".into(),
        kind: antt_tree::rows::Kind::Def,
        kernel: Kernel::Def(1),
        level_names: Vec::new(),
        level_bounds: Vec::new(),
        telescope: Vec::new(),
        determined: Vec::new(),
        blocks: vec![block(0, 1, 2), block(1, 0, 1)],
        set: Vec::new(),
        unfoldable: false,
        private: false,
        axiom: false,
        pattern: false,
        instance: false,
        lends: Vec::new(),
    };
    assert_eq!(row.shared_with(&row.blocks), Some((1, 3)));
    let apart = [block(0, 1, 2), block(2, 0, 5), block(1, 0, 1)];
    assert_eq!(row.shared_with(&apart), Some((1, 2)));
    assert_eq!(row.shared_with(&apart[1..]), None);
    assert_eq!(Row::take(&mut &bytes(&row)[..]), Some(row));
}
