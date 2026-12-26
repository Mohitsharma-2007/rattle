// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! 14.4 (a): what [`super::out_of_the_cube`] moves in Δ, on texts through the model's reader.

use std::rc::Rc;

use crate::model::read::{Program, Serve};
use crate::model::{M, Model};
use crate::rec;
use crate::state::{Entry, State};
use crate::text::{Form, Function};

const DECLARED: &str = "
data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
data S¹ : Type 0 where
  base : S¹
  loop : (i : 𝕀) → S¹ [ i = 0 ↦ base | i = 1 ↦ base ]
data Le (T : Type 0) : ℕ → T → Type 0 where
  le : (n : ℕ) (t : T) → Le T n t
";

/// Δ of `text`'s function when its last variable has been asked out of the cube: each entry's position in the Δ of the root.
fn order(text: &str) -> Vec<usize> {
    let serve: Serve = Rc::new(rec::serve);
    let mut order = Vec::new();
    let mut p = Program::new();
    let mut compile = |m: &mut Model, f: &Function<M>| {
        let Ok(mut st) = State::initial(m, Form::Clauses, f) else {
            panic!("the root is made")
        };
        let root: Vec<_> = st.delta.iter().map(Entry::key).collect();
        let x = *root.last().expect("Δ is not empty");
        assert!(super::out_of_the_cube(m, &mut st, x, f.at).is_ok());
        let at_the_root = |entry: &Entry<M>| root.iter().position(|key| *key == entry.key());
        order = (st.delta.iter())
            .map(|entry| at_the_root(entry).expect("no entry is new"))
            .collect();
        Err("read".to_owned())
    };
    (p.read(DECLARED, &serve, &mut |_, _| unreachable!("no function"))).expect("they are read");
    let said = p.read(text, &serve, &mut compile);
    assert_eq!(said, Err("read".to_owned()), "{text}");
    order
}

/// `n` can leave the cube in both texts, and in the second `d` cannot: its type names the cube's dimension.
#[test]
fn a_variable_and_what_its_type_hangs_on_leave_a_cube_together_or_not_at_all() {
    let both = "
f : (i : 𝕀) → ((n : ℕ) → Le S¹ n base → ℕ) [ i = 0 ↦ λ n d. zero ]
f i n (le m t) = zero
";
    assert_eq!(order(both), [1, 2, 0]);
    let neither = "
f : (i : 𝕀) → ((n : ℕ) → Le S¹ n (loop i) → ℕ) [ i = 0 ↦ λ n d. zero ]
f i n (le m t) = zero
";
    assert_eq!(order(neither), [0, 1, 2]);
}
