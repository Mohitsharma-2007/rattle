// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! A part of a session (`part::Part`): what it holds, in which order, and that its bytes go by names and terms alone.

mod common;

use antt_elab::session::kernel::core_session;
use antt_export::file::write;
use antt_export::part::Part;
use antt_terms::Globals;
use antt_terms::globals::ItemRef;
use antt_terms::syntax::Tm;
use antt_text::digest::Hashed as _;
use common::HEADER;
use common::reader::{Read, read, read_a_part};
use std::collections::BTreeSet;

const TYPES: [&str; 2] = [
    "data N : Type 0 where\n  z : N\n  s : N → N\n\n",
    "data U : Type 0 where\n  tt : U\n\n",
];
const LEMMAS: [&str; 3] = [
    "one : N\none = s z\n\n",
    "axiom any : N\n\n",
    "unused : U\nunused = tt\n\n",
];
const TOP: &str = "drop : N → N → U\ndrop = λ _ _. tt\n\ntop : U\ntop = drop one any\n";

fn session(parts: &[&str], trusted: bool) -> Globals {
    let mut s = core_session(antt_terms::StackBudget::UNLIMITED);
    let grant = antt_terms::trust::TrustedAdmission::granted_by_the_user();
    match trusted {
        true => s.load_trusted(&parts.concat(), grant).map(drop),
        false => s.load(&parts.concat()).map(drop),
    }
    .expect("admitted");
    s.into_globals()
}

fn in_order() -> Globals {
    session(&[&TYPES[..], &LEMMAS, &[TOP]].concat(), false)
}

fn definitions(g: &Globals, names: &[&str]) -> Vec<ItemRef> {
    let definition = |name: &&str| ItemRef::Def(g.lookup(name).expect("a definition"));
    names.iter().map(definition).collect()
}

fn bytes(g: &Globals, whole: &[ItemRef]) -> Vec<u8> {
    let mut out = Vec::new();
    let part = Part::of(g, whole, &|_| true).expect("each body is there");
    let said = |item| vec![antt_export::lister::kind_byte(item)];
    part.write(&HEADER, &said, &mut out).expect("written");
    out
}

/// Each item's name with its digests, in the order of the names.
fn digests(read: Read) -> Vec<(String, Vec<[u8; 32]>)> {
    let mut items = Vec::from_iter(read.names.into_iter().zip(read.digests));
    items.sort();
    items
}

/// A whole item stands after what it mentions. Nothing is followed from an item that is only named, so it can stand before a
/// whole one that it mentions. An axiom that is whole says so.
#[test]
fn a_part_holds_its_items_and_names_what_they_mention() {
    let g = in_order();
    let part = bytes(&g, &definitions(&g, &["top", "any"]));
    let part = read_a_part(&part, "a build", "a test");
    assert!(!part.clean);
    assert_eq!(part.names, ["N", "any", "U", "drop", "one", "top"]);
    assert_eq!(part.admissions, [4, 2, 4, 4, 4, 3]);
    let above = "a : U\na = top\n";
    let g = session(&[&TYPES[..], &LEMMAS, &[TOP, above]].concat(), false);
    let part = bytes(&g, &definitions(&g, &["a", "one"]));
    let part = read_a_part(&part, "a build", "a test");
    assert_eq!(part.names, ["U", "top", "a", "N", "one"]);
}

/// Beside a whole item stand the names of its binders, the type's before the body's, and the caller's bytes.
#[test]
fn a_whole_item_has_its_binders_names() {
    let id = "id : (A : Type 0) → (a : A) → A\nid = λ B b. b\n";
    let g = session(&[id], false);
    let part = bytes(&g, &definitions(&g, &["id"]));
    let (names, said) = &read_a_part(&part, "a build", "a test").said["id"];
    assert!(*names == ["A", "a", "B", "b"] && *said == [1], "{names:?}");
}

/// The order in which the items came in, the order in which they are asked for, and whether an item was checked or taken on trust
/// change no byte.
#[test]
fn a_parts_bytes_go_by_names_and_terms_alone() {
    let turned = [TYPES[1], TYPES[0], LEMMAS[2], LEMMAS[1], LEMMAS[0], TOP];
    let (a, b) = (in_order(), session(&turned, true));
    assert_ne!(
        write(&a, &HEADER).expect("written"),
        write(&b, &HEADER).expect("written"),
        "PREMISE"
    );
    assert_eq!(
        bytes(&a, &definitions(&a, &["top", "unused", "one"])),
        bytes(&b, &definitions(&b, &["one", "unused", "top"]))
    );
}

/// A definition whose body the session was not given is refused whole, as is one with no body that is no axiom. The first is named
/// as where the body is there.
#[test]
fn a_withheld_body_can_only_be_named() {
    let mut g = session(&[&TYPES[..], &LEMMAS[1..]].concat(), false);
    let any = g.lookup("any").expect("admitted");
    let ty = g.def(any).expect("held").ty;
    let one = g.prepare_withheld_definition("one", &[], ty, &[]);
    let grant = antt_terms::trust::TrustedAdmission::granted_by_the_user();
    let one = antt_terms::globals::PreparedItem::Def(one);
    let checking = g.begin_checking(&[&one]);
    (checking.worker(antt_terms::StackBudget::UNLIMITED))
        .admit_trusted(grant, one)
        .expect("in scope");
    g.finish_checking(checking);
    for (name, is_axiom) in [("one", true), ("any", false)] {
        let refused = Part::of(&g, &definitions(&g, &["unused", name]), &|_| is_axiom).err();
        assert_eq!(refused.as_deref(), Some(name));
    }
    let [without, with] = [g, in_order()].map(|mut g| {
        let one = g.lookup("one").expect("admitted");
        let ty = g.def(one).expect("held").ty;
        let body = g.terms().add(Tm::Def(one, g.terms().level_args(&[])));
        let same = g.add_definition("same", &[], ty, body).expect("checked");
        bytes(&g, &[ItemRef::Def(same)])
    });
    assert_eq!(without, with);
}

/// A whole file of a session with a withheld definition is refused, naming that definition; the
/// lister still lists every item, with the interface digest alone for the withheld body.
#[test]
fn a_whole_file_with_a_withheld_body_is_refused() {
    let mut g = session(&[&TYPES[..], &LEMMAS[1..]].concat(), false);
    let any = g.lookup("any").expect("admitted");
    let ty = g.def(any).expect("held").ty;
    let one = g.prepare_withheld_definition("one", &[], ty, &[]);
    let grant = antt_terms::trust::TrustedAdmission::granted_by_the_user();
    let one = antt_terms::globals::PreparedItem::Def(one);
    let checking = g.begin_checking(&[&one]);
    (checking.worker(antt_terms::StackBudget::UNLIMITED))
        .admit_trusted(grant, one)
        .expect("in scope");
    g.finish_checking(checking);
    let refused = write(&g, &HEADER).err();
    assert_eq!(refused.as_deref(), Some("one"));
    let refused =
        antt_export::file::write_under::<antt_elab::session::kernel::Decides>(&g, &HEADER).err();
    assert_eq!(refused.as_deref(), Some("one"));
    let one = g.lookup("one").expect("admitted");
    let refused = antt_export::file::messages::<Vec<u8>>(&g, ItemRef::Def(one)).err();
    assert_eq!(refused.as_deref(), Some("one"));
    let listed = antt_export::lister::list(&g);
    assert_eq!(listed.len(), g.item_refs().count());
    let at = listed.iter().find(|l| &*l.name == "one").expect("listed");
    assert_eq!(at.digests, vec![g.iface_hash(one).expect("held")]);
}

/// The standard library, as the elaborator makes it, is the same part on one thread with no cache and on eight over an empty
/// cache. Loaded from the cache by statements alone, it names each item under the same digest.
#[test]
fn a_librarys_part_is_the_same_on_threads_and_over_a_cache() {
    use antt_elab::session::{Cache, CheckOptions, Threads, check_library};
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lib/antt-project.json");
    let dir = std::env::temp_dir().join(format!("antt-export-parts-{}", std::process::id()));
    antt_terms::with_large_stack(move |stack| {
        let project = antt_elab::project::Project::read(&file).expect("the project file");
        let runs = [(1, false, false), (8, true, false), (8, true, true)];
        let [alone, cold, stated] = runs.map(|(jobs, cache, by_statement)| {
            let mut options = CheckOptions::on(stack);
            options.places = Some(std::sync::Arc::new(Threads::new(jobs, || None)));
            let (dir, threads) = (dir.clone(), 0);
            options.cache = cache.then_some(Cache { dir, threads });
            (options.session_wanted, options.by_statement) = (true, by_statement);
            let checked = check_library(&project, 0, options).expect("checked");
            assert!(checked.accepted());
            let g = &checked.globals;
            let has_its_body = |it: &ItemRef| Part::of(g, &[*it], &|_| true).is_ok();
            bytes(g, &Vec::from_iter(g.item_refs().filter(has_its_body)))
        });
        assert!(alone == cold);
        let firsts = |part: &[u8]| {
            let read = digests(read_a_part(part, "a build", "a test")).into_iter();
            BTreeSet::from_iter(read.map(|(name, digests)| (name, digests[0])))
        };
        assert!(firsts(&stated).is_subset(&firsts(&alone)));
        std::fs::remove_dir_all(dir).expect("removable");
    });
}

/// Over the accept fixtures: a part with every item whole has the session's items under the session's digests, and one with the
/// last item alone names the others under the first of theirs.
#[test]
fn a_part_has_the_sessions_digests() {
    for (path, g) in common::sessions() {
        let file = write(&g, &HEADER).expect("written");
        let session = digests(read(&file, "a build", "a test"));
        let all = Vec::from_iter(antt_export::lister::list(&g).iter().map(|it| it.item));
        let whole = read_a_part(&bytes(&g, &all), "a build", "a test");
        assert_eq!(digests(whole), session, "{path}");
        let last = read_a_part(&bytes(&g, &all[all.len() - 1..]), "a build", "a test");
        for (name, named) in digests(last) {
            let at = session.binary_search_by(|it| it.0.cmp(&name));
            let (_, there) = &session[at.expect("an item of the session")];
            assert_eq!(named[0], there[0], "{path}: {name}");
        }
    }
}
