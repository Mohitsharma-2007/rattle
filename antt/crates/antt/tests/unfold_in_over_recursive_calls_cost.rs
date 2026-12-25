// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! An `unfold … in` over many recursive calls, over a long chain of `let`s, or in many others costs in proportion to its text.
//!
//! Each text is measured at a size and at twice that size. Where forms stand in forms it is held to the same text with the call's
//! function handed in by a `let`, since the forms by themselves cost more the deeper they stand.

use antt_elab::session::{Status, check_file};

const PRELUDE: &str = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\n\
    infix 4 ◌≡◌\nabbrev ◌≡◌ {ℓ} : {A : Type ℓ} → A → A → Type ℓ\n\
    ◌≡◌ {A = A} x y = (i : 𝕀) → A [ i = 0 ↦ x | i = 1 ↦ y ]\n\n\
    infixl 6 ◌+◌\n◌+◌ : ℕ → ℕ → ℕ\nzero + n = n\nsuc m + n = suc (m + n)\n\n";

/// The elaboration steps of `r` in this text, which must be admitted.
fn steps_of_r(src: String) -> u64 {
    antt_terms::with_large_stack(move |stack| {
        let checked = check_file(&format!("{PRELUDE}{src}"), stack);
        assert!(checked.stopped.is_none(), "{:?}", checked.stopped);
        let r = checked.decls.iter().find(|d| d.name == "r").expect("r");
        assert_eq!(r.status, Status::Admitted, "{:?}", r.errors);
        r.steps.elaboration
    })
}

/// Shut functions `{name}0`, `{name}1`, …
fn functions(name: char, count: usize) -> String {
    (0..count)
        .map(|k| format!("{name}{k} : ℕ → ℕ\n{name}{k} m = suc m\n\n"))
        .collect()
}

/// `r (suc n) = unfold ◌+◌ in λ m. r n (c0 m) + (r n (c1 m) + …)`
fn many_calls(count: usize) -> u64 {
    let calls: String = (0..count).map(|k| format!("r n (c{k} m) + (")).collect();
    let close = ")".repeat(count);
    steps_of_r(format!(
        "{}r : ℕ → ℕ → ℕ\nr zero = λ m. m\nr (suc n) = unfold ◌+◌ in λ m. {calls}m{close}\n",
        functions('c', count)
    ))
}

/// `r (suc n) = let x0 : ℕ = r n in let x1 : ℕ = suc x0 in … unfold ◌+◌ in (let e : x0 ≡ zero + r n = λ _. x0 in …)`
fn many_lets(count: usize) -> u64 {
    let lets: String = (1..count)
        .map(|k| format!("let x{k} : ℕ = suc x{} in ", k - 1))
        .collect();
    let last = count - 1;
    steps_of_r(format!(
        "r : ℕ → ℕ\nr zero = zero\nr (suc n) = let x0 : ℕ = r n in {lets}\
         unfold ◌+◌ in (let e : x0 ≡ zero + r n = λ _. x0 in x{last})\n"
    ))
}

/// `r (suc n) m = unfold ◌+◌ in (r n (c0 m) + (r n (c1 m) + …))`: each call passes another argument to one function.
fn many_arguments(count: usize) -> u64 {
    let calls: String = (0..count).map(|k| format!("r n (c{k} m) + (")).collect();
    let close = ")".repeat(count);
    steps_of_r(format!(
        "{}r : ℕ → ℕ → ℕ\nr zero m = m\nr (suc n) m = unfold ◌+◌ in ({calls}m{close})\n",
        functions('c', count)
    ))
}

/// `r (suc n) = let x : ℕ = r n in f (unfold ◌+◌ in (let e : x ≡ zero + r n = λ _. x in x)) (f (unfold ◌+◌ in …) …)`
fn many_forms(count: usize) -> u64 {
    let form = "f (unfold ◌+◌ in (let e : x ≡ zero + r n = λ _. x in x)) (";
    let (forms, close) = (form.repeat(count), ")".repeat(count));
    steps_of_r(format!(
        "f : ℕ → ℕ → ℕ\nf m n = m\n\nr : ℕ → ℕ\nr zero = zero\nr (suc n) = let x : ℕ = r n in {forms}zero{close}\n"
    ))
}

/// `unfold s0 in s0 (unfold s1 in s1 (… m))` under `λ m`, with a call in each form.
fn forms_in_forms(depth: usize, handed_in: bool) -> u64 {
    let (given, call) = match handed_in {
        true => ("let f : ℕ → ℕ = r n in ", "f"),
        false => ("", "r n"),
    };
    let forms: String = (0..depth)
        .map(|k| format!("unfold s{k} in s{k} ({call} ("))
        .collect();
    let close = "))".repeat(depth);
    steps_of_r(format!(
        "{}r : ℕ → ℕ → ℕ\nr zero = λ m. m\nr (suc n) = {given}unfold ◌+◌ in λ m. zero + ({forms}m{close})\n",
        functions('s', depth)
    ))
}

fn grows_with_its_text(what: &str, steps: impl Fn(usize) -> u64, size: usize) {
    let [once, twice] = [size, 2 * size].map(steps);
    println!("{what}: {once} elaboration steps at {size}, {twice} at twice that");
    assert!(
        2 * twice <= 5 * once,
        "{what}: {once} elaboration steps at {size} and {twice} at twice that"
    );
}

#[test]
fn a_form_over_many_calls_costs_in_proportion_to_them() {
    grows_with_its_text("calls in a form", many_calls, 60);
}

#[test]
fn a_form_over_many_arguments_costs_in_proportion_to_them() {
    grows_with_its_text("arguments of a call in a form", many_arguments, 60);
}

#[test]
fn many_forms_cost_in_proportion_to_them() {
    grows_with_its_text("forms after a `let`", many_forms, 30);
}

#[test]
fn a_form_after_many_lets_costs_in_proportion_to_them() {
    grows_with_its_text("`let`s before a form", many_lets, 60);
}

#[test]
fn forms_in_forms_cost_no_more_than_with_the_function_handed_in() {
    for depth in [8, 16] {
        let [over, handed_in] = [false, true].map(|it| forms_in_forms(depth, it));
        println!(
            "{depth} forms: {over} elaboration steps, {handed_in} with the function handed in"
        );
        assert!(2 * over <= 3 * handed_in, "{over} against {handed_in}");
    }
}
