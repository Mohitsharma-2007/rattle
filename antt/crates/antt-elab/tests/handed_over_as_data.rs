// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! What antt hands a host as data, through the public API alone, as a host uses it. Without these calls a host would take a string apart or go by a spelling: the
//! path of a text's syntax import, a comment's kind, what an exported name is, who may name a module, a numeral from a number, a tactic's shape by its places, one segment of a
//! module's name, a child of a module.

use antt_elab::build::{Group, Lhs, Node};
use antt_elab::exports::{self, What};
use antt_elab::message::WhyNot;
use antt_elab::names::{Name, NameRef, NameTable, branded};
use antt_elab::plugin::{
    comments, comments_by_kind, syntax_of_the_header, uses_in_file, uses_in_term,
};
use antt_elab::project::{Project, check_module_name, check_module_segment};
use antt_elab::session::entry::{Built, Entry, GuestBrings, GuestScope, GuestUse};
use antt_elab::session::{
    CheckOptions, Child, MemoryModules, Modules, NoModules, ProjectModules, may_name, prim_tactics,
};
use antt_elab::span::Span;
use antt_elab::tactic::{Mode, Place, Shape, ill_shaped, shape_with};
use antt_elab::token::{Comment, ImportPath};
use antt_terms::StackBudget;

// ------------------------------------------------------------------------------- the path of a syntax import

/// A path as a test states it: whether it is rooted, and each segment's text with the segment as it is written.
type Stated = (bool, &'static [(&'static str, &'static str)]);

/// `path`, which a text wrote, in that form.
fn written<'a>(src: &'a str, path: &'a ImportPath) -> (bool, Vec<(&'a str, &'a str)>) {
    let ImportPath::Written { rooted, segments } = path else {
        panic!("a `use` line of the text wrote it: {path:?}");
    };
    let segment = |s: &'a antt_elab::token::PathSegment| (&*s.text, s.at.text(src));
    (*rooted, segments.iter().map(segment).collect())
}

const UNROOTED: bool = false;
const ROOTED: bool = true;

/// Each header, with the path of each of its syntax imports in the order written.
const HEADERS: &[(&str, &[Stated])] = &[
    ("from L use syntax ⟦◌⟧\n", &[(UNROOTED, &[("L", "L")])]),
    (
        "from L.a.b use syntax ⟦◌⟧\n",
        &[(UNROOTED, &[("L", "L"), ("a", "a"), ("b", "b")])],
    ),
    // (groups in groups: every group's path counts, and not the innermost alone)
    (
        "use L.{a.b.{syntax ⟦◌⟧}}\n",
        &[(UNROOTED, &[("L", "L"), ("a", "a"), ("b", "b")])],
    ),
    (
        "use L.{x, a.{y, b.c.{z, syntax ⟦◌⟧ as ⟪◌⟫}}}\n",
        &[(UNROOTED, &[("L", "L"), ("a", "a"), ("b", "b"), ("c", "c")])],
    ),
    // (a group that has been closed is no part of a later leaf's path)
    (
        "use L.{a.{syntax ⟦◌⟧}, b.{syntax ⟪◌⟫}, syntax quote {◌}}\n",
        &[
            (UNROOTED, &[("L", "L"), ("a", "a")]),
            (UNROOTED, &[("L", "L"), ("b", "b")]),
            (UNROOTED, &[("L", "L")]),
        ],
    ),
    // (`package.` is no segment)
    (
        "from package.L.a use syntax ⟦◌⟧\n",
        &[(ROOTED, &[("L", "L"), ("a", "a")])],
    ),
    (
        "use package.L.{a.{syntax ⟦◌⟧}, syntax ⟪◌⟫}\n",
        &[(ROOTED, &[("L", "L"), ("a", "a")]), (ROOTED, &[("L", "L")])],
    ),
    // (it is said of the line, and each line says it for itself)
    (
        "from package.L use syntax ⟦◌⟧\nfrom M use syntax ⟪◌⟫\nfrom package.N use syntax quote {◌}\n",
        &[
            (ROOTED, &[("L", "L")]),
            (UNROOTED, &[("M", "M")]),
            (ROOTED, &[("N", "N")]),
        ],
    ),
    // (the word is a name where it is escaped, and in a later segment)
    (
        "from «package».a use syntax ⟦◌⟧\n",
        &[(UNROOTED, &[("package", "«package»"), ("a", "a")])],
    ),
    (
        "from L.package.M use syntax ⟦◌⟧\n",
        &[(UNROOTED, &[("L", "L"), ("package", "package"), ("M", "M")])],
    ),
    (
        "from L.«in».a_b use syntax ⟦◌⟧\n",
        &[(UNROOTED, &[("L", "L"), ("in", "«in»"), ("a_b", "a_b")])],
    ),
    // (a comment before the path is no part of the line's words)
    (
        "from {- package. -} L use syntax ⟦◌⟧\n",
        &[(UNROOTED, &[("L", "L")])],
    ),
];

/// The path of a text's syntax import is handed over as the tokens have it: segment by segment, each at its place, over all the groups around the item, with whether the line is
/// rooted. `module` is those segments joined, and `module_at` is the innermost group's place alone.
#[test]
fn the_path_of_a_syntax_import_is_given_segment_by_segment() {
    for (src, stated) in HEADERS {
        let imports = syntax_of_the_header(src).unwrap_or_else(|e| panic!("{}", e.render(src)));
        let got: Vec<_> = imports.iter().map(|i| written(src, &i.path)).collect();
        let want: Vec<_> = (stated.iter().map(|(r, s)| (*r, s.to_vec()))).collect();
        assert_eq!(got, want, "{src}");
        for (import, (_, segments)) in imports.iter().zip(&got) {
            let texts: Vec<&str> = segments.iter().map(|(text, _)| *text).collect();
            assert_eq!(*import.module, texts.join("."), "{src}");
        }
    }
    // (what `module_at` gives for groups in groups, which is why a host could not cut the path out of the text by it)
    let src = "use L.{a.b.{syntax ⟦◌⟧}}\n";
    let import = &syntax_of_the_header(src).expect("lexes")[0];
    assert_eq!(
        (&*import.module, import.module_at.text(src)),
        ("L.a.b", "a.b")
    );
}

/// It says of a line what the parse tree's leaf says of it: `rooted` is [`antt_elab::cst::UseLeaf::rooted`], and each segment ends where the loader reports the beginning of the
/// path that ends with it ([`antt_elab::cst::UseLeaf::places`]).
#[test]
fn the_path_agrees_with_the_leaf_of_the_parse_tree() {
    for (src, _) in HEADERS {
        let imports = syntax_of_the_header(src).expect("lexes");
        let (toks, cst) = antt_elab::parse_file(src, StackBudget::UNLIMITED).expect("parses");
        let leaves: Vec<_> = cst.uses().into_iter().filter(|l| l.syntax).collect();
        assert_eq!(leaves.len(), imports.len(), "{src}");
        for (leaf, import) in leaves.iter().zip(&imports) {
            let ImportPath::Written { rooted, segments } = &import.path else {
                panic!("{src}: {:?}", import.path);
            };
            assert_eq!(*rooted, leaf.rooted(src, &toks), "{src}");
            let ends: Vec<u32> = segments.iter().map(|s| s.at.end).collect();
            let places = leaf.places(src, &toks);
            let reported: Vec<u32> = places[..ends.len()].iter().map(|p| p.end).collect();
            assert_eq!(ends, reported, "{src}");
            // (what is left of the leaf's whole path is the item's own name)
            assert_eq!(places.len(), ends.len() + 1, "{src}");
        }
    }
}

/// A use of syntax has the path of the line that brought the syntax, whichever of several lines that is.
#[test]
fn a_use_of_syntax_has_the_path_of_its_import_line() {
    let src = "\
from package.L.a use syntax ⟦◌⟧
from M.b use syntax ⟦◌⟧ as ⟪◌⟫
x = ⟪p⟫ ⟦q⟧ ⟪r⟫
";
    let uses = uses_in_file(src).expect("lexes");
    let got: Vec<_> = (uses.iter())
        .map(|u| (u.body.text(src), &*u.module, written(src, &u.path)))
        .collect();
    let (l, m) = (
        (ROOTED, vec![("L", "L"), ("a", "a")]),
        (UNROOTED, vec![("M", "M"), ("b", "b")]),
    );
    assert_eq!(
        got,
        [("p", "M.b", m.clone()), ("q", "L.a", l), ("r", "M.b", m)]
    );
    // (the places are the import line's, not the use's)
    let ImportPath::Written { segments, .. } = &uses[0].path else {
        unreachable!()
    };
    assert_eq!(segments[0].at.start as usize, src.find("M.b").unwrap());
}

/// Of a leaf that a host gives as data antt reports the module by its whole name, and its path as `ImportPath::Given`, with no segments.
#[test]
fn a_line_given_as_data_has_no_segments() {
    let brings = GuestBrings::Syntax {
        name: "⟦◌⟧".into(),
        rename: None,
    };
    let path = ["L", "a", "b"].map(|name| Name::read(name).expect("a name"));
    let scope = GuestScope {
        uses: vec![GuestUse::new(path.into(), true, brings)],
        ..GuestScope::default()
    };
    let syntax = scope.syntax();
    let said: Vec<_> = syntax.iter().map(|s| (&*s.module, &s.path)).collect();
    assert_eq!(said, [("L.a.b", &ImportPath::Given)]);
    let src = "f ⟦x⟧";
    let uses = uses_in_term(src, Span::new(0, src.len()), &syntax).expect("lexes");
    let said: Vec<_> = (uses.iter())
        .map(|u| (u.body.text(src), &*u.module, &u.path))
        .collect();
    assert_eq!(said, [("x", "L.a.b", &ImportPath::Given)]);
}

// ------------------------------------------------------------------------------- a comment's kind

#[test]
fn a_comment_comes_with_its_kind() {
    const CLOSED: Comment = Comment::Block { closed: true };
    const OPEN: Comment = Comment::Block { closed: false };
    let src =
        "a -- one\nb {- two {- in -} -- -} c \"-- no {- no\" x--y {--} -- {- three\n{- open -- ";
    let within = |at: Span| -> Vec<(&str, Comment)> {
        let found = comments_by_kind(src, at);
        // (the places are those of `comments`)
        let places: Vec<Span> = found.iter().map(|(place, _)| *place).collect();
        assert_eq!(places, comments(src, at));
        (found
            .into_iter()
            .map(|(place, kind)| (place.text(src), kind)))
        .collect()
    };
    assert_eq!(
        within(Span::new(0, src.len())),
        [
            ("-- one", Comment::Line),
            ("{- two {- in -} -- -}", CLOSED),
            ("{--}", CLOSED),
            ("-- {- three", Comment::Line),
            ("{- open -- ", OPEN),
        ]
    );
    // nothing after the stretch's end is read: a block comment that the end cuts is not closed there, and a line comment is a line comment still
    let to = |what: &str| Span::new(0, src.find(what).unwrap() + what.len());
    assert_eq!(within(to("a -- o")), [("-- o", Comment::Line)]);
    assert_eq!(
        within(to("{- two {- in -}")),
        [("-- one", Comment::Line), ("{- two {- in -}", OPEN)]
    );
    assert!(within(to("a ")).is_empty());
    // nor is anything before its start
    let from = |what: &str| Span::new(src.find(what).unwrap(), src.len());
    assert_eq!(
        within(from("c \"")),
        [
            ("{--}", CLOSED),
            ("-- {- three", Comment::Line),
            ("{- open -- ", OPEN)
        ]
    );
}

#[test]
#[should_panic(expected = "comments_by_kind: no range of the text between characters")]
fn a_stretch_that_cuts_a_character_is_a_misuse() {
    let src = "⟦ x";
    comments_by_kind(src, Span::new(1, src.len()));
}

// ------------------------------------------------------------------------------- what an exported name is

#[test]
fn an_exported_name_comes_with_what_it_is() {
    let src = "\
pub data Tri : Type 0 where
  lo mid : Tri

pub record Pair (A : Type 0) : Type 0 where
  pub fst : A
  kept : A
  pub ◌∙◌ : A
  pub «in» : A
  pub a_b : A

pub twice : Tri → Tri
twice t = t

pub ruleset Tri·simp = (twice)

helper : Tri → Tri
helper t = t

mod _ (a : Tri) where
  pub same : Tri
  same = a

  mod _ (b : Tri) where
    hidden : Tri
    hidden = b

    pub data Empty : Type 0 where

mod _ (p : Pair Tri) where
  open p use fst as first

  mutual
    pub via-open : Tri
    via-open = first
";
    let (toks, cst) = antt_elab::parse_file(src, StackBudget::UNLIMITED)
        .unwrap_or_else(|e| panic!("{}", e.render(src)));
    let rows = exports::list("Lib.M", src, &toks, &cst);
    let field = |field: &str| What::Field {
        record: "Pair".into(),
        field: field.into(),
    };
    let got: Vec<_> = (rows.iter())
        .map(|r| (&*r.name, r.kind, r.what.clone()))
        .collect();
    assert_eq!(
        got,
        [
            ("Tri", "data", What::Data),
            ("lo", "constructor", What::Constructor),
            ("mid", "constructor", What::Constructor),
            ("Pair", "record", What::Record),
            ("Pair.fst", "field", field("fst")),
            ("Pair.◌∙◌", "field", field("◌∙◌")),
            // (a field has the spelling that the row's name has, not the written one)
            ("Pair.in", "field", field("in")),
            ("Pair.a_b", "field", field("a_b")),
            ("twice", "def", What::Def),
            ("Tri·simp", "ruleset", What::Ruleset),
            // (left out: `helper` and `hidden`, which have no `pub`, and `first`, which an `open` brings)
            ("same", "def", What::Def),
            ("Empty", "data", What::Data),
            ("via-open", "def", What::Def),
        ]
    );
}

// ------------------------------------------------------------------------------- who may name a module

fn library() -> MemoryModules {
    let texts = [
        // (`NoText` is declared, and there is no text for it)
        ("lib", "pub mod A\nmod B\npub mod NoText\n"),
        ("lib.A", "pub mod Open\nmod Shut\n"),
        ("lib.A.Open", ""),
        ("lib.A.Shut", "pub mod Deep\n"),
        ("lib.A.Shut.Deep", ""),
        ("lib.B", "pub mod In\n"),
        ("lib.B.In", ""),
        // (no text for `given`: its children are given, each `pub`)
        ("given.K", ""),
        ("bad", "mod (\n"),
        ("bad.X", ""),
    ];
    MemoryModules((texts.into_iter().map(|(m, t)| (m.into(), t.into()))).collect())
}

fn asked(name: &str, from: &str) -> Result<(), WhyNot> {
    may_name(name, from, &mut library(), StackBudget::UNLIMITED)
}

fn private(parent: &str, child: &str) -> Result<(), WhyNot> {
    Err(WhyNot::Private {
        parent: parent.into(),
        child: child.into(),
        named_from: None,
        children_given: false,
    })
}

fn no_child(parent: &str, child: &str, children_given: bool) -> Result<(), WhyNot> {
    Err(WhyNot::NoSuchChild {
        parent: parent.into(),
        child: child.into(),
        children_given,
    })
}

#[test]
fn who_may_name_a_module_is_asked_with_no_session() {
    // from another library: a chain of `pub mod` lines, and the first line on the way that is not `pub` is the reason
    for open in ["lib", "lib.A", "lib.A.Open"] {
        assert_eq!(asked(open, "other.X"), Ok(()), "{open}");
    }
    assert_eq!(asked("lib.A.Shut", "other.X"), private("lib.A", "Shut"));
    assert_eq!(
        asked("lib.A.Shut.Deep", "other.X"),
        private("lib.A", "Shut")
    );
    assert_eq!(asked("lib.B", "other.X"), private("lib", "B"));
    assert_eq!(asked("lib.B.In", "other.X"), private("lib", "B"));
    // from the module that declares a private child, and from below that module
    for from in ["lib.A", "lib.A.Open", "lib.A.Shut", "lib.A.Shut.Deep"] {
        assert_eq!(asked("lib.A.Shut", from), Ok(()), "{from}");
        assert_eq!(asked("lib.A.Shut.Deep", from), Ok(()), "{from}");
        assert_eq!(asked("lib.B.In", from), Ok(()), "{from}");
    }
    // from beside it, and from a module whose name only begins with the same characters
    for from in ["lib", "lib.B", "lib.AB", "lib.A·"] {
        assert_eq!(
            asked("lib.A.Shut", from),
            private("lib.A", "Shut"),
            "{from}"
        );
    }
    // no such child, whoever asks
    for from in ["other.X", "lib.A"] {
        assert_eq!(asked("lib.A.None", from), no_child("lib.A", "None", false));
        assert_eq!(asked("lib.None.Open", from), no_child("lib", "None", false));
    }
    // children that are given and not declared by `mod` lines
    assert_eq!(asked("given.K", "other.X"), Ok(()));
    assert_eq!(asked("given.Z", "other.X"), no_child("given", "Z", true));
    // a header that cannot be read: in words
    let Err(WhyNot::InWords { words, .. }) = asked("bad.X", "other.X") else {
        panic!("{:?}", asked("bad.X", "other.X"));
    };
    let begins = "whether `bad` has a child module `X` cannot be seen: module `bad`: ";
    assert!(words.starts_with(begins), "{words}");
    // (`Ok` says nothing of whether the module can be had: a module declared with no text, a name with no line above it, and what antt has built in)
    for name in [
        "lib.NoText",
        "nowhere",
        "Prim",
        "Prim.Axiom",
        "Prim.Native.Nat",
    ] {
        assert_eq!(asked(name, "other.X"), Ok(()), "{name}");
    }
}

/// Over a project's files, through the resolver that a check of them is handed. The libraries' declared dependencies are not asked about: that is the resolver's own question.
#[test]
fn who_may_name_a_module_of_a_projects_library() {
    let dir = option_env!("CARGO_TARGET_TMPDIR")
        .map_or_else(std::env::temp_dir, std::path::PathBuf::from)
        .join(format!("who-may-name-{}", std::process::id()));
    let files = [
        (
            "antt-project.json",
            r#"{"name": "all", "mounts": {"a": "a", "b": "b"}}"#,
        ),
        ("src/Lib.antt", ""),
        ("a/antt-project.json", r#"{"name": "a", "src": "."}"#),
        ("b/antt-project.json", r#"{"name": "b", "src": "."}"#),
        ("a/Lib.antt", ""),
        ("b/Lib.antt", "pub mod M\nmod P\npub mod Gone\n"),
        ("b/M.antt", ""),
        ("b/P.antt", ""),
    ];
    for (file, text) in files {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().expect("in the folder")).expect("a folder");
        std::fs::write(path, text).expect("a file");
    }
    let project = Project::read(&dir.join("antt-project.json")).expect("a project");
    assert_eq!(project.libraries[1].name, "a");
    let mut resolve = ProjectModules::new(project, 1);
    let mut asked = |name: &str| may_name(name, "a", &mut resolve, StackBudget::UNLIMITED);
    assert_eq!(asked("b"), Ok(()));
    assert_eq!(asked("b.M"), Ok(()));
    assert_eq!(asked("b.P"), private("b", "P"));
    assert_eq!(asked("b.None"), no_child("b", "None", false));
    assert_eq!(asked("b.Gone"), Ok(()));
    // (it may be a child of a native extension's module)
    assert_eq!(asked("Prim.Native.X.y"), Ok(()));
    // (below a module whose file is not there: its children cannot be seen)
    let Err(WhyNot::InWords { words, .. }) = asked("b.Gone.X") else {
        panic!("{:?}", asked("b.Gone.X"));
    };
    let begins = "whether `b.Gone` has a child module `X` cannot be seen: module `b.Gone`: ";
    assert!(words.starts_with(begins), "{words}");
    // a name that no module can have is refused in `check_module_name`'s words: this resolver panics if it is asked to read one
    let unfit = [
        "",
        ".x",
        "deriving",
        "deriving.x",
        "a/b.c",
        "«in».x",
        "a b.c",
        "Prim.Nope",
        "Prim.Native",
        "Prim.Native.X.y.z",
        "Prim.Axiom.x",
    ];
    for name in unfit {
        let refused = WhyNot::InWords {
            module: None,
            words: check_module_name(name).expect_err(name),
            goes_on: false,
        };
        assert_eq!(asked(name), Err(refused), "{name}");
    }
    // (`a` does not declare `b`, so a path in `a` cannot begin with it)
    assert!(resolve.resolve(Some("a"), "b.M").is_err());
    std::fs::remove_dir_all(&dir).ok();
}

// ------------------------------------------------------------------------------- a numeral from a number

const F: &str = "f";
const AT: Span = Span { start: 0, end: 1 };

/// `f : 𝕀`, `f = body`.
fn defined<'t>(
    entry: &mut Entry<'t>,
    f: NameRef<'t>,
    body: impl FnOnce(&mut Group<'t>) -> Node,
) -> Built<'t> {
    let mut builder = entry.builder();
    let mut g = builder.group(&[], &[]);
    let body = body(&mut g);
    g.clause(Lhs::Alias, body, Vec::new(), AT);
    let ty = g.interval(AT);
    g.function(f, ty).expect("well shaped")
}

#[test]
fn a_numeral_is_made_from_a_number() {
    let numbers: [(u128, &str); 6] = [
        (0, "0"),
        (1, "1"),
        (10, "10"),
        (1_000_000, "1000000"),
        (u64::MAX as u128, "18446744073709551615"),
        (u128::MAX, "340282366920938463463374607431768211455"),
    ];
    branded(|brand| {
        let opts = CheckOptions::on(StackBudget::UNLIMITED);
        let mut entry = Entry::open("M", &[], &mut NoModules, opts).expect("opens");
        let mut names = NameTable::new(F, brand);
        let f = names.name(&Name::read(F).expect("a name"), AT).expect("f");
        for (n, digits) in numbers {
            let of_the_number = defined(&mut entry, f, |g| g.numeral_of(n, AT));
            let of_the_digits = defined(&mut entry, f, |g| g.numeral(digits, AT));
            assert_eq!(of_the_number, of_the_digits, "{n}");
            // (the comparison tells two numerals apart)
            let another = defined(&mut entry, f, |g| g.numeral_of(n ^ 1, AT));
            assert_ne!(another, of_the_digits, "{n}");
        }
    });
}

// ------------------------------------------------------------------------------- a tactic's shape by its places

#[test]
fn a_shape_is_found_by_its_places() {
    use Place::{List, Term, Word};
    let shape = |places: &'static [Place]| Shape {
        places,
        mode: Mode::Check,
        shown: "",
    };
    // `L at h`, `L t`, `L`, and nothing
    let shapes = [
        shape(&[List, Word("at"), Term]),
        shape(&[List, Term]),
        shape(&[List]),
        shape(&[]),
    ];
    assert_eq!(ill_shaped(&shapes), None);
    assert_eq!(shape_with(&shapes, &[List, Word("at"), Term]), Some(0));
    assert_eq!(shape_with(&shapes, &[List, Term]), Some(1));
    assert_eq!(shape_with(&shapes, &[List]), Some(2));
    assert_eq!(shape_with(&shapes, &[]), Some(3));
    // (all the places count, each as it is: no beginning of a shape, no other word, no other kind of place)
    assert_eq!(shape_with(&shapes, &[List, Word("at")]), None);
    assert_eq!(shape_with(&shapes, &[List, Word("in"), Term]), None);
    assert_eq!(shape_with(&shapes, &[Term]), None);
    assert_eq!(shape_with(&shapes[..3], &[]), None);
    // each shape of each of antt's own tactics is found by its places
    for (name, tactic) in prim_tactics() {
        let shapes = tactic.shapes();
        for (k, shape) in shapes.iter().enumerate() {
            assert_eq!(shape_with(shapes, shape.places), Some(k), "{name}");
        }
    }
}

// ------------------------------------------------------------------------------- one segment of a module's name

#[test]
fn one_segment_of_a_modules_name_is_asked_about_by_itself() {
    let fit = [
        "A", "a_b", "x'", "ℕ", "·x", "0x1", "1_0", "--x", "_a", "→", "in", "where", "package",
        "Prim", "0",
    ];
    // (each with how its refusal shows it: what a reader cannot see, a quote and a backslash are written out)
    let unfit = [
        ("deriving", "deriving"),
        ("@3", "@3"),
        ("a b", "a b"),
        ("a/b", "a/b"),
        ("a\\b", r"a\\b"),
        ("a:b", "a:b"),
        ("«a»", "«a»"),
        ("a(b", "a(b"),
        ("a\tb", r"a\u{9}b"),
        ("a\u{202e}b", r"a\u{202e}b"),
        ("a\"b", r#"a\"b"#),
        ("_", "_"),
        ("?x", "?x"),
    ];
    for segment in fit {
        assert_eq!(check_module_segment(segment), Ok(()), "{segment}");
        assert!(antt_elab::names::Name::atom(segment).is_ok(), "{segment}");
        assert_eq!(
            check_module_name(&format!("m.{segment}")),
            Ok(()),
            "{segment}"
        );
    }
    // it is refused as a whole name with that segment is, in the same words, which quote what was asked about
    for (segment, shown) in unfit {
        let alone = check_module_segment(segment).expect_err(segment);
        let in_a_name = check_module_name(&format!("m.{segment}")).expect_err(segment);
        assert!(alone.starts_with(&format!("`{shown}`")), "{alone}");
        assert_eq!(format!("`m.{}", &alone[1..]), in_a_name);
    }
    // a dot separates two segments, so what holds one is not ONE segment, though it can stand in a name
    assert_eq!(check_module_name("m.a.b"), Ok(()));
    assert_eq!(
        check_module_segment("a.b"),
        Err("`a.b` is not one segment of a module's name: a dot separates two segments".into())
    );
    assert_eq!(
        check_module_segment(""),
        Err("an empty segment of a module's name".into())
    );
    // what is asked of the first segment alone is not asked here
    assert!(check_module_name("Prim.a").is_err());
}

// ------------------------------------------------------------------------------- a child of a module

#[test]
fn a_child_is_made_by_a_call() {
    for public in [true, false] {
        let name = String::from("B");
        assert_eq!(Child::new("B", public), Child { name, public });
    }
}
