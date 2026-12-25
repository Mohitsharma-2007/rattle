// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

use antt_elab::elab::error::ElabError;
use antt_elab::hash::Map;
use antt_elab::matter::{
    Matter,
    scope::{Finding, Hint, NoItem, Unbound},
};
use antt_elab::session::{CheckOptions, Checked, MemoryModules, check_with};

const K_MOD: &str = r#"pub data N : Type 0 where
  a : N
  b : N
abbrev pub Eq : {A : Type 0} → A → A → Type 0
Eq {A = A} x y = Path A x y
abbrev pub refl : {A : Type 0} → {x : A} → Eq x x
refl {x = x} = λ i. x
"#;

const B_SWAPPED: &str = r#"pub from L.K use N, a as b, b as a
"#;

const B_RENAMED_NON_CON: &str = r#"pub from L.K use N, a as x
"#;

const B_OWN_AND_ALIAS: &str = r#"pub from L.K use N, a, b, a as x
"#;

const B_SIMPLE: &str = r#"pub data N : Type 0 where
  a : N
"#;

const O_OTHER: &str = r#"pub data N : Type 0 where
  a : N
"#;

fn check_errors(text: &str, entry: &str, modules: &[(&str, &str)]) -> Vec<ElabError> {
    let map: Map<String, String> = modules
        .iter()
        .map(|(name, src)| ((*name).to_string(), (*src).to_string()))
        .collect();
    let text = text.to_string();
    let entry = entry.to_string();
    antt_terms::with_large_stack(move |stack| {
        let c: Checked = check_with(
            &text,
            &entry,
            &mut MemoryModules(map),
            CheckOptions::on(stack),
        );
        let mut errors = Vec::new();
        if let Some(error) = &c.stopped {
            errors.push(error.clone());
        }
        for decl in &c.decls {
            for error in &decl.errors {
                errors.push(error.clone());
            }
        }
        for module in &c.modules {
            if let Some(error) = &module.stopped {
                errors.push(error.clone());
            }
            for decl in &module.decls {
                for error in &decl.errors {
                    errors.push(error.clone());
                }
            }
        }
        errors
    })
}

fn has_ends_in_no_item(errors: &[ElabError], expected: NoItem) -> bool {
    errors.iter().any(|err| {
        matches!(
            err.message.matter(),
            Some(Matter::Scope(f)) if matches!(f.as_ref(), Finding::EndsInNoItem { why, .. } if *why == expected)
        )
    })
}

#[test]
fn header_dotted_swapped_constructor_is_refused() {
    let src = r#"from L.K use Eq, refl
from L.B use N.a
proof : Eq a L.K.b
proof = refl
"#;
    let errors = check_errors(src, "L.A", &[("L.K", K_MOD), ("L.B", B_SWAPPED)]);
    assert!(
        has_ends_in_no_item(&errors, NoItem::ConstructorNotPassedOn),
        "expected EndsInNoItem(ConstructorNotPassedOn), got: {errors:?}"
    );
}

#[test]
fn header_two_line_swapped_constructor_is_refused() {
    let src = r#"from L.K use Eq, refl
from L.B use N
from N use a
proof : Eq a L.K.b
proof = refl
"#;
    let errors = check_errors(src, "L.A", &[("L.K", K_MOD), ("L.B", B_SWAPPED)]);
    assert!(
        has_ends_in_no_item(&errors, NoItem::ConstructorNotPassedOn),
        "expected EndsInNoItem(ConstructorNotPassedOn), got: {errors:?}"
    );
}

#[test]
fn body_dotted_swapped_constructor_is_refused() {
    let src = r#"from L.K use Eq, refl
mod Q where
  from L.B use N.a
  proof : Eq a L.K.b
  proof = refl
"#;
    let errors = check_errors(src, "L.A", &[("L.K", K_MOD), ("L.B", B_SWAPPED)]);
    assert!(
        has_ends_in_no_item(&errors, NoItem::ConstructorNotPassedOn),
        "expected EndsInNoItem(ConstructorNotPassedOn), got: {errors:?}"
    );
}

#[test]
fn body_two_line_swapped_constructor_is_refused() {
    let src = r#"from L.K use Eq, refl
mod Q where
  from L.B use N
  from N use a
  proof : Eq a L.K.b
  proof = refl
"#;
    let errors = check_errors(src, "L.A", &[("L.K", K_MOD), ("L.B", B_SWAPPED)]);
    assert!(
        !errors.is_empty(),
        "expected body two-line swapped constructor to be refused"
    );
    assert!(
        errors.iter().any(|e| {
            matches!(
                e.message.matter(),
                Some(Matter::Scope(f))
                    if matches!(
                        f.as_ref(),
                        Finding::EndsInNoItem {
                            why: NoItem::ConstructorNotPassedOn,
                            ..
                        }
                    )
            ) || e
                .message
                .to_string()
                .contains("no line has brought it from a module that shows a member `a`")
        }),
        "expected refusal of swapped constructor through type name, got: {errors:?}"
    );
}

#[test]
fn renamed_constructor_under_non_constructor_name_is_refused() {
    let cases = [
        ("header dotted", "from L.B use N.x\n"),
        ("header two-line", "from L.B use N\nfrom N use x\n"),
        ("body dotted", "mod Q where\n  from L.B use N.x\n"),
    ];
    for (label, src) in cases {
        let errors = check_errors(src, "L.A", &[("L.K", K_MOD), ("L.B", B_RENAMED_NON_CON)]);
        assert!(
            has_ends_in_no_item(&errors, NoItem::NoConstructor),
            "{label}: expected EndsInNoItem(NoConstructor), got: {errors:?}"
        );
    }
}

#[test]
fn constructor_passed_under_own_name_succeeds() {
    let cases = [
        (
            "header dotted",
            r#"from L.K use Eq, refl
from L.B use N.a
proof : Eq a L.K.a
proof = refl
"#,
        ),
        (
            "header two-line",
            r#"from L.K use Eq, refl
from L.B use N
from N use a
proof : Eq a L.K.a
proof = refl
"#,
        ),
        (
            "body dotted",
            r#"from L.K use Eq, refl
mod Q where
  from L.B use N.a
  proof : Eq a L.K.a
  proof = refl
"#,
        ),
        (
            "body two-line",
            r#"from L.K use Eq, refl
mod Q where
  from L.B use N
  from N use a
  proof : Eq a L.K.a
  proof = refl
"#,
        ),
    ];
    for (label, src) in cases {
        let errors = check_errors(src, "L.A", &[("L.K", K_MOD), ("L.B", B_OWN_AND_ALIAS)]);
        assert!(
            errors.is_empty(),
            "{label}: expected zero errors, got: {errors:?}"
        );
    }
}

#[test]
fn line_above_the_line_bringing_the_type_is_refused() {
    let src = r#"from L.O use N
mod Q where
  from N use a
  from L.B use N
"#;
    let errors = check_errors(src, "L.A", &[("L.O", O_OTHER), ("L.B", B_SIMPLE)]);
    assert!(
        errors.iter().any(|err| {
            matches!(
                err.message.matter(),
                Some(Matter::Scope(f))
                    if matches!(
                        f.as_ref(),
                        Finding::NoSuchName {
                            hint: Some(hint),
                            ..
                        } if matches!(hint.as_ref(), Hint::FurtherDownInTheBlock { .. })
                    ) || matches!(
                        f.as_ref(),
                        Finding::NotInScope { what }
                            if matches!(what.why, Unbound::OpenedFurtherDown { .. })
                    )
            )
        }),
        "expected further-down refusal, got: {errors:?}"
    );
}
