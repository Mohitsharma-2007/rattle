// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! Small items with their messages and digests written out, and one whole file, for whoever writes a
//! reader (`docs/export-format.md`, "Vectors").

mod common;

use antt_elab::session::kernel::core_session;
use antt_export::{file, lister};

/// Between them: level parameters and level arguments; a structural record type, a record term and
/// a projection; a declared record; an indexed family with a recursive field; path constructors with
/// faces `i = ε` and `i = j`; and, in `Vec`'s message, a node that is met twice.
const TEXT: &str = "\
id {α} : (A : Type (α + 1)) → A → A
id = λ A x. x

at1 : (A : Type 1) → A → A
at1 = λ A x. id {0} A x

record R {α} (A : Type α) : Type α where
  f : A

data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

pair : (x y : ℕ) → {fst : ℕ; snd : ℕ}
pair = λ x y. record {fst = x; snd = y}

first : ℕ → ℕ
first = λ n. (pair n zero).fst

data Vec (A : Type 0) : ℕ → Type 0 where
  vnil : Vec A zero
  vcons : (m : ℕ) → A → Vec A m → Vec A (suc m)

data S¹ : Type 0 where
  base : S¹
  loop : (i : 𝕀) → S¹ [i = 0 ↦ base | i = 1 ↦ base]

data D : Type 0 where
  pt : D
  sq : (i j : 𝕀) → D [i = 0 ↦ pt | i = j ↦ pt]
";

fn session() -> antt_terms::Globals {
    let mut s = core_session(antt_terms::StackBudget::UNLIMITED);
    s.load(TEXT).expect("all are admitted");
    s.into_globals()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Compare `now` with the pinned file `name`, or write it under `ANTT_EXPORT_WRITE_VECTORS`.
fn pinned(name: &str, now: &str) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join(name);
    if std::env::var_os("ANTT_EXPORT_WRITE_VECTORS").is_some() {
        std::fs::write(&path, now).expect("writable");
    }
    let pinned = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("tests/{name}: {e}"));
    assert!(
        now == pinned,
        "tests/{name} is no longer what is written. If the kernel's encoding, or what the texts in \
         tests/vectors.rs are read as, was changed on purpose, every digest has moved: tell the \
         readers of docs/export-format.md, and write the file again by running this test with \
         ANTT_EXPORT_WRITE_VECTORS=1."
    );
}

/// Each message of each item of the text above, one line per message, four fields with one space
/// between them: the item's name, the message's number, the digest, the message; the last two in
/// hexadecimal.
#[test]
fn the_messages_are_as_pinned() {
    let g = session();
    let prelude = lister::list(&antt_terms::Globals::on(antt_terms::StackBudget::UNLIMITED)).len();
    let lines: Vec<String> = (lister::list(&g).iter().skip(prelude))
        .flat_map(|l| {
            let messages = file::messages::<Vec<u8>>(&g, l.item).expect("every body is there");
            l.digests
                .iter()
                .zip(messages)
                .enumerate()
                .map(|(k, (d, m))| format!("{} {k} {} {}\n", l.name, d.to_hex(), hex(&m)))
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(
        lines.len(),
        4 * 2 + 5,
        "four definitions, five declarations"
    );
    pinned("vectors.txt", &lines.concat());
}

/// The whole file of that session, the prelude's items first, in hexadecimal, 64 bytes to a line. Its
/// header's two strings are "a build" and "a test".
#[test]
fn the_whole_file_is_as_pinned() {
    let bytes = common::written(&session());
    let read = common::reader::read(&bytes, "a build", "a test");
    let prelude = common::written(&antt_terms::Globals::on(antt_terms::StackBudget::UNLIMITED));
    let prelude = common::reader::read(&prelude, "a build", "a test");
    assert!(
        read.back_references > prelude.back_references,
        "the text's own items are to show a node met twice"
    );
    let lines: Vec<String> = bytes.chunks(64).map(|c| hex(c) + "\n").collect();
    pinned("vectors.file.txt", &lines.concat());
}
