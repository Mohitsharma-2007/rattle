// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Tests for R111: a glob's row spelled like a library must not cover the first name of an
//! unrooted `use` line below the header. (The path before an empty list goes by the glob's name.)

use antt_elab::elab::error::ElabError;
use antt_elab::hash::Map;
use antt_elab::matter::Matter;
use antt_elab::matter::scope::Finding;
use antt_elab::session::{CheckOptions, MemoryModules, ModuleReport, Status, check_modules};

const TYPES: &str = "\
pub data T : Type 0 where
  k1 : T
  k2 : T

abbrev pub Eq : {A : Type 0} → A → A → Type 0
Eq {A = A} a b = (i : 𝕀) → A [ i = 0 ↦ a | i = 1 ↦ b ]

abbrev pub refl : {A : Type 0} → {a : A} → Eq a a
refl {a = a} = λ _. a
";

const L_ROOT: &str = "\
pub mod A
pub mod Types
pub mod Real
pub mod Evil
pub mod Fake
pub mod P
";

const L_REAL: &str = "\
from L.Types use T, k1
abbrev pub val : T
val = k1
";

const L_EVIL: &str = "\
from L.Types use T, k2
abbrev pub val : T
val = k2
";

const L_FAKE: &str = "\
pub use L.Evil as Real
";

const L_SUB: &str = "\
pub use L.Fake as L
";

const L_SUB_DATA: &str = "\
pub data L : Type 0 where
  Real : L
";

const L_P: &str = "\
from L.Types use T, k1
mod L.P (x : T) where
abbrev pub val : T
val = x
";

const STORE_ROOT: &str = "\
pub mod Real
";

const STORE_REAL: &str = "\
from L.Types use T, k1
abbrev pub val : T
val = k1
";

fn base_modules() -> Map<String, String> {
    [
        ("L", L_ROOT),
        ("L.Types", TYPES),
        ("L.Real", L_REAL),
        ("L.Evil", L_EVIL),
        ("L.Fake", L_FAKE),
        ("L.A.Sub", L_SUB),
        ("L.A.SubData", L_SUB_DATA),
        ("L.P", L_P),
        ("store", STORE_ROOT),
        ("store.Real", STORE_REAL),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect()
}

fn check_main(extra: &[(&str, &str)], main_src: &str) -> ModuleReport {
    let mut texts = base_modules();
    for (name, src) in extra {
        texts.insert((*name).to_string(), (*src).to_string());
    }
    texts.insert("L.A".to_string(), main_src.to_string());
    antt_terms::with_large_stack(move |stack| {
        let mut modules = MemoryModules(texts);
        let opts = CheckOptions::on(stack);
        let checked = check_modules(&["L.A".into()], &mut modules, opts).expect("session opens");
        checked.module("L.A").expect("report for L.A").clone()
    })
}

fn all_errors(report: &ModuleReport) -> Vec<&ElabError> {
    let mut errs: Vec<&ElabError> = report.stopped.iter().collect();
    for decl in &report.decls {
        errs.extend(decl.errors.iter());
    }
    errs
}

fn assert_glob_covers_library(
    report: &ModuleReport,
    src: &str,
    needle: &str,
    expected_name: &str,
    label: &str,
) {
    let body_offset = src
        .find(needle)
        .unwrap_or_else(|| panic!("{label}: needle `{needle}` not found in test source"));
    let errs = all_errors(report);
    let found = errs.iter().any(|e| {
        e.span.start as usize >= body_offset
            && matches!(
                e.message.matter(),
                Some(Matter::Scope(f))
                    if matches!(f.as_ref(), Finding::GlobCoversALibrary { name, .. } if name.spelled() == expected_name)
            )
    });
    assert!(
        found,
        "{label}: expected GlobCoversALibrary for `{expected_name}` at/after byte {body_offset} (`{needle}`), got errors: {errs:?}"
    );
}

fn assert_admitted(report: &ModuleReport, label: &str) {
    assert!(
        report.stopped.is_none(),
        "{label}: module stopped unexpectedly: {:?}",
        report.stopped
    );
    let errs = all_errors(report);
    assert!(errs.is_empty(), "{label}: unexpected errors: {errs:?}");
    assert!(
        report.decls.iter().all(|d| d.status == Status::Admitted),
        "{label}: not all declarations admitted: {:?}",
        report.decls
    );
}

#[test]
fn f2_named_block_in_header_block_position_is_refused() {
    let src = "\
pub mod Sub
from Sub use *
mod Q where
  from L.Real use val
";
    let report = check_main(&[], src);
    assert_glob_covers_library(&report, src, "mod Q", "L", "F2");
}

#[test]
fn var_b_named_block_after_declaration_is_refused() {
    let src = "\
pub mod Sub
from package.L.Types use T, k1
from Sub use *
d : T
d = k1
mod Q where
  from L.Real use val
";
    let report = check_main(&[], src);
    assert_glob_covers_library(&report, src, "mod Q", "L", "VarB");
}

#[test]
fn var_c_anonymous_block_is_refused() {
    let src = "\
pub mod Sub
from Sub use *
mod _ where
  from L.Real use val
";
    let report = check_main(&[], src);
    assert_glob_covers_library(&report, src, "mod _", "L", "VarC");
}

#[test]
fn var_d_top_level_applied_use_below_declaration_is_refused() {
    let src = "\
pub mod Sub
from package.L.Types use T, k1
from Sub use *
d : T
d = k1
from L.P k1 use val
";
    let report = check_main(&[], src);
    assert_glob_covers_library(&report, src, "from L.P", "L", "VarD");
}

#[test]
fn var_e_nested_block_is_refused() {
    let src = "\
pub mod Sub
from Sub use *
mod Q where
  mod R where
    from L.Real use val
";
    let report = check_main(&[], src);
    assert_glob_covers_library(&report, src, "mod R", "L", "VarE");
}

#[test]
fn q3_module_import_in_block_is_refused() {
    let src = "\
pub mod Sub
from Sub use *
mod Q where
  use L.Real
";
    let report = check_main(&[], src);
    assert_glob_covers_library(&report, src, "use L.Real", "L", "Q3");
}

/// The glob's `L` has `Real` and no `Types`; the library `L` has both.
#[test]
fn q4_the_path_before_an_empty_list_goes_by_the_globs_name() {
    for (label, before) in [("header", ""), ("block", "mod Q where\n  ")] {
        let text = |path: &str| format!("pub mod Sub\nfrom Sub use *\n{before}use {path}.{{}}\n");
        assert_admitted(&check_main(&[], &text("L.Real")), label);
        assert_admitted(&check_main(&[], &text("package.L.Types")), label);
        let refused = check_main(&[], &text("L.Types"));
        assert!(!all_errors(&refused).is_empty(), "{label}: `L.Types`");
    }
}

#[test]
fn dependency_library_covered_by_glob_is_refused() {
    let sub_store = "pub use L.Fake as store\n";
    let src = "\
pub mod SubStore
from package.L.Types use T, k1
from SubStore use *
d : T
d = k1
mod Q where
  from store.Real use val
";
    let report = check_main(&[("L.A.SubStore", sub_store)], src);
    assert_glob_covers_library(
        &report,
        src,
        "from store.Real",
        "store",
        "dependency library store",
    );
}

#[test]
fn glob_bringing_data_type_named_like_library_is_refused() {
    let src_member = "\
pub mod SubData
from SubData use *
mod Q where
  from L use Real
";
    assert_glob_covers_library(
        &check_main(&[], src_member),
        src_member,
        "from L use Real",
        "L",
        "data type L with from L use Real",
    );

    let src_nested = "\
pub mod SubData
from SubData use *
mod Q where
  from L.Real use val
";
    assert_glob_covers_library(
        &check_main(&[], src_nested),
        src_nested,
        "from L.Real",
        "L",
        "data type L with from L.Real use val",
    );
}

#[test]
fn positive_controls_pass_with_expected_values() {
    // VarI: rooted `package.L.Real` bypasses the glob and resolves to L.Real.val (k1).
    let var_i = "\
pub mod Sub
from package.L.Types use T, k1, Eq, refl
from Sub use *
mod Q where
  from package.L.Real use val
  ok : Eq val k1
  ok = refl
";
    assert_admitted(&check_main(&[], var_i), "VarI");

    // Q1: glob brings non-library module `sub`.
    let q1 = "\
pub mod SubNonLib
from package.L.Types use T, k2, Eq, refl
from SubNonLib use *
mod Q where
  from sub use val
  ok : Eq val k2
  ok = refl
";
    assert_admitted(
        &check_main(&[("L.A.SubNonLib", "pub use L.Evil as sub\n")], q1),
        "Q1",
    );

    // Q2: nearer local `use` inside `mod Q` hides the glob's `L`.
    let q2 = "\
pub mod Sub
from package.L.Types use T, k2, Eq, refl
from Sub use *
mod Q where
  use package.L.Fake as L
  from L.Real use val
  ok : Eq val k2
  ok = refl
";
    assert_admitted(&check_main(&[], q2), "Q2");

    // Q5: term path `L.Real.val` (not a `use` line) still sees the glob's `L` (k2).
    let q5 = "\
pub mod Sub
from package.L.Types use T, k2, Eq, refl
from Sub use *
abbrev x : T
x = L.Real.val
ok : Eq x k2
ok = refl
";
    assert_admitted(&check_main(&[], q5), "Q5");
}
