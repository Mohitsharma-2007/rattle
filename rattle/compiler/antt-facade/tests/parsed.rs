// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

use antt_facade::Parsed;

#[test]
fn spelling_leaves_no_trace() {
    for (one, other) in [
        ("λ _ _. ⊤", "(λ (a : ℕ). -- always\n  λ b. (⊤))"),
        ("m.f a (g b)", "((m).f (a)) ((g) b)"),
        ("f λ x. x", "f {l} (λ y. y)"),
        ("(_ : A) (_ : B) → P × Q", "A → (b : B) → ((P) × (Q))"),
        ("P × Q × R", "P × (Q × R)"),
        (
            "elim (f a) [ None ↦ ⊤ ]",
            "(elim (f (a)) [\n None ↦ (⊤)\n])",
        ),
        (
            "elim t [ some x ↦ x | none ↦ 0 ]",
            "elim t [ (some (x)) ↦ x | none ↦ 0 ]",
        ),
        (
            "elim t [ some _ ↦ λ z. z | none ↦ λ z. z ]",
            "elim t [ (some _) ↦ λ z. z | none ↦ λ z. z ]",
        ),
    ] {
        assert_ne!(Parsed::new(one).kind(0), 0, "{one}");
        assert_eq!(Parsed::new(one), Parsed::new(other));
    }
}

#[test]
fn a_binder_hides_a_name_only_in_its_scope() {
    assert_ne!(Parsed::new("λ Unit. Unit"), Parsed::new("λ _. Unit"));
    assert_eq!(Parsed::new("f x (λ x. x) x"), Parsed::new("f x (λ y. y) x"));
}

#[test]
fn an_operator_hides_the_form() {
    for text in [
        "f a ≡ b",
        "(f ≡ g) a",
        "P × Q ⊎ R",
        "(x : A) × P",
        "(f a).b",
    ] {
        assert_eq!(Parsed::new(text).kind(0), 0, "{text}");
    }
}

#[test]
fn an_escaped_name_is_found_by_its_spelling() {
    assert_eq!(antt_facade::arguments("«total» a b", "total", 1).get(0), "b");
    assert_eq!(antt_facade::arguments("m.«f» a", "m.f", 0).get(0), "a");
    assert!(antt_facade::binds_elsewhere("λ «x» y. y", "x", 1));
    assert_eq!(antt_facade::arguments("partial a", "total", 0).count(), 0);
}

#[test]
fn threads_parse_side_by_side() {
    std::thread::scope(|scope| {
        for index in 0..8 {
            scope.spawn(move || {
                let name = format!("x{index}");
                for _ in 0..100 {
                    assert_eq!(antt_facade::binders(&format!("λ {name}. {name}")).get(0), name);
                }
            });
        }
    });
}
