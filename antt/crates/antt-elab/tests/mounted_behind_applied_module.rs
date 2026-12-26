// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

use antt_elab::elab::error::ElabError;
use antt_elab::matter::Matter;
use antt_elab::matter::scope::Finding;
use antt_elab::project::{Library, Mount, Project};
use antt_elab::session::{CheckOptions, check_library};
use antt_terms::with_large_stack;
use std::path::PathBuf;

/// A folder that is removed when this goes, also if the test panics.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.0);
    }
}

fn check_errors(name: &str, source: &str) -> Vec<ElabError> {
    let dir = std::env::temp_dir().join(format!("antt-r131-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _scratch = Scratch(dir.clone());
    let write = |file: &str, text: &str| {
        let at = dir.join(file);
        std::fs::create_dir_all(at.parent().expect("a folder")).expect("made");
        std::fs::write(at, text).expect("written");
    };
    write(
        "base/Lib.antt",
        "pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

infix 4 ◌≡◌
abbrev pub ◌≡◌ {a} : {A : Type a} → A → A → Type a
◌≡◌ {A = A} x y = Path A x y

abbrev pub refl {a} : {A : Type a} → {x : A} → x ≡ x
refl {x = x} = λ i. x

pub record Some : Type 0 where
  pub n : ℕ
",
    );
    write("lib/Lib.antt", "pub mod P\n");
    write(
        "lib/P.antt",
        "from base use ℕ
mod P (j : ℕ) where
pub x : ℕ
x = j
",
    );
    write(
        "ext/Lib.antt",
        "from base use ℕ, Some
mod ext ⦃c : Some⦄ where
unfoldable pub v : ℕ
v = c.n
",
    );
    write(
        "plain/Lib.antt",
        "from base use ℕ, zero
pub v : ℕ
v = zero
",
    );
    write("r/Lib.antt", source);
    let project = Project {
        file: dir.join("antt-project.json"),
        libraries: vec![
            Library::of_files("r", dir.join("r"), vec![1, 2, 3, 4]),
            Library::of_files("base", dir.join("base"), vec![]),
            Library::of_files("lib", dir.join("lib"), vec![1]),
            Library::of_files("ext", dir.join("ext"), vec![1]),
            Library::of_files("plain", dir.join("plain"), vec![1]),
        ],
        native_extensions: Vec::new(),
        axioms: Vec::new(),
        mounts: vec![
            Mount {
                by: 0,
                library: 3,
                at: "lib.P.seen".to_string(),
            },
            Mount {
                by: 0,
                library: 4,
                at: "lib.P.plain".to_string(),
            },
        ],
        unread: Vec::new(),
    };
    let (unusable, errs) = with_large_stack(move |stack| {
        let checked = check_library(&project, 0, CheckOptions::on(stack)).expect("listed");
        let mut out = Vec::new();
        for m in &checked.modules {
            if let Some(e) = &m.stopped {
                out.push(e.clone());
            }
            for d in &m.decls {
                out.extend(d.errors.iter().cloned());
            }
        }
        (checked.unusable, out)
    });
    assert!(
        unusable.is_empty(),
        "unexpected unusable files: {unusable:?}"
    );
    errs
}

fn has_not_given(errs: &[ElabError]) -> bool {
    errs.iter().any(|e| {
        matches!(
            e.message.matter(),
            Some(Matter::Scope(f)) if matches!(**f, Finding::PassedOnAtLevelsThatAreNotGiven { .. })
        )
    })
}

fn has_not_given_or_no_module(errs: &[ElabError]) -> bool {
    errs.iter().any(|e| {
        matches!(
            e.message.matter(),
            Some(Matter::Scope(f)) if matches!(
                **f,
                Finding::PassedOnAtLevelsThatAreNotGiven { .. } | Finding::LevelsReachNoModule
            )
        )
    })
}

#[test]
fn term_access_to_mounted_parameterized_library_behind_applied_name_is_refused() {
    let source = "from base use ℕ, suc, zero, Some
use lib.P zero as Q

instance pub local : Some
local = record { n = suc zero }

bad : ℕ
bad = Q.seen.v
";
    let errs = check_errors("term", source);
    assert!(has_not_given(&errs), "{errs:#?}");
}

#[test]
fn header_use_lines_into_mounted_parameterized_library_behind_applied_name_are_refused() {
    let lines = ["from Q.seen use v", "use Q.seen", "use Q.seen.*"];
    for (i, line) in lines.iter().enumerate() {
        let source = format!(
            "from base use ℕ, suc, zero, Some
use lib.P zero as Q
{line}

instance pub local : Some
local = record {{ n = suc zero }}
"
        );
        let errs = check_errors(&format!("header-{i}"), &source);
        let ok = if *line == "use Q.seen.*" {
            has_not_given_or_no_module(&errs)
        } else {
            has_not_given(&errs)
        };
        assert!(ok, "{line}: {errs:#?}");
    }
}

#[test]
fn late_use_lines_into_mounted_parameterized_library_behind_applied_name_are_refused() {
    let source = "from base use ℕ, suc, zero, Some
use lib.P zero as Q

instance pub local : Some
local = record { n = suc zero }

mod _ where
  from Q.seen use v
";
    let errs = check_errors("late-from", source);
    assert!(has_not_given(&errs), "{errs:#?}");
}

#[test]
fn explicitly_applying_mounted_library_behind_applied_name_is_accepted() {
    let source = "from base use ℕ, suc, zero, Some, ◌≡◌, refl
use lib.P zero as Q

s1 : Some
s1 = record { n = zero }

instance pub local : Some
local = record { n = suc zero }

from Q.seen ⦃c = s1⦄ use v

proof : v ≡ zero
unfolding v s1
proof = refl
";
    let errs = check_errors("explicit", source);
    assert!(errs.is_empty(), "{errs:#?}");
}

#[test]
fn unparameterized_mounted_library_behind_applied_name_remains_accepted() {
    let source = "from base use ℕ, zero
use lib.P zero as Q

from Q.plain use v

a : ℕ
a = v

b : ℕ
b = Q.plain.v
";
    let errs = check_errors("plain", source);
    assert!(errs.is_empty(), "{errs:#?}");
}
