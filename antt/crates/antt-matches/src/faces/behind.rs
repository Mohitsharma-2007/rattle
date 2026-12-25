// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! 14.4 (a): a split of a variable whose type names a dimension of a cube before it, on texts through the model's reader.

use std::rc::Rc;

use crate::model::read::{Program, Serve};
use crate::model::{M, Model};
use crate::text::Function;
use crate::why::{Ended, Why};
use crate::{rec, tree};

const DECLARED: &str = "
data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
data Bool : Type 0 where
  true false : Bool
data S¹ : Type 0 where
  base : S¹
  loop : (i : 𝕀) → S¹ [ i = 0 ↦ base | i = 1 ↦ base ]
data T² : Type 0 where
  pt : T²
  p : (i : 𝕀) → T² [ i = 0 ↦ pt | i = 1 ↦ pt ]
  q : (i : 𝕀) → T² [ i = 0 ↦ pt | i = 1 ↦ pt ]
  surf : (i j : 𝕀) → T² [ i = 0 ↦ q j | i = 1 ↦ q j | j = 0 ↦ p i | j = 1 ↦ p i ]
data Tr : Type 0 where
  inc : ℕ → Tr
  squash : (x y : Tr) (i : 𝕀) → Tr [ i = 0 ↦ x | i = 1 ↦ y ]
data D (s : S¹) : Type 0 where
  d0 : D s
  d1 : ℕ → D s
data L (s : S¹) : Type 0 where
  nil : L s
  cons : ℕ → L s → L s
data P (s : S¹) : Type 0 where
  here : P s
  round : (j : 𝕀) → P s [ j = 0 ↦ here | j = 1 ↦ here ]
data Tree (s : S¹) : Type 0 where
  leaf : Tree s
  node : (ℕ → Tree s) → Tree s
data T (t : T²) : Type 0 where
  t0 t1 : T t
data W (t : Tr) : Type 0 where
  w0 : W t
  w1 : ℕ → W t
data Le (s : S¹) : ℕ → Type 0 where
  le : (n : ℕ) → Le s n
data Two (s : S¹) (n : ℕ) : Type 0 where
  two : Two s n
data S² : Type 0 where
  pole : S²
  cell : (i j : 𝕀) → S² [ i = 0 ↦ pole | i = 1 ↦ pole | j = 0 ↦ pole | j = 1 ↦ pole ]
data D² (s : S²) : Type 0 where
  e0 : D² s
  e1 : ℕ → D² s
";

/// How many statements were read, all of which hold; or a refusal's variant; or the statements that do not hold.
fn said(text: &str) -> Result<usize, String> {
    let serve: Serve = Rc::new(rec::serve);
    let mut p = Program::new();
    let mut compile = |m: &mut Model, f: &Function<M>| {
        let made = tree::compile(m, f).map_err(|ended| match ended {
            Ended::Refused(failed) => match (failed.into_parts().0, m.refused_call.take()) {
                (Why::RefusedOutside, Some(call)) => call.into_parts().0.name().to_owned(),
                (why, _) => why.name().to_owned(),
            },
            Ended::Stopped(_) => "a stop".to_owned(),
        })?;
        assert!(m.unbound(&made).is_empty(), "{}", m.show_term(&made));
        Ok(made)
    };
    for text in [DECLARED, text] {
        p.read(text, &serve, &mut compile)?;
    }
    let fail = Vec::from_iter(p.statements.iter().filter(|s| !s.1).map(|s| s.0.as_str()));
    match fail.is_empty() {
        true => Ok(p.statements.len()),
        false => Err(format!("these do not hold: {}", fail.join(" "))),
    }
}

/// Each text with its number of statements, one for each clause among them.
const ACCEPTED: &[(&str, usize)] = &[
    // ---- a face of the goal's own boundary
    (
        "
f : (u : D base → ℕ) (i : 𝕀) → (D (loop i) → ℕ) [ i = 0 ↦ u ]
f u i d0 = u d0
f u i (d1 n) = u (d1 n)
s0 : (u : D base → ℕ) (i : 𝕀) → Id ℕ (f u i d0) (u d0)
s0 u i = refl
s1 : (u : D base → ℕ) (i : 𝕀) (n : ℕ) → Id ℕ (f u i (d1 n)) (u (d1 n))
s1 u i n = refl
s2 : (u : D base → ℕ) (d : D base) → Id ℕ (f u 0 d) (u d)
s2 u d = refl
",
        3,
    ),
    // what follows x is bound again, and a variable before it stands between
    (
        "
f : (u : ℕ → D base → Bool → ℕ) (i : 𝕀) → ((n : ℕ) → D (loop i) → Bool → ℕ) [ i = 0 ↦ u | i = 1 ↦ u ]
f u i n d0 true = u n d0 true
f u i n d0 false = u n d0 false
f u i n (d1 m) b = u n (d1 m) b
s0 : (u : ℕ → D base → Bool → ℕ) (i : 𝕀) (n : ℕ) → Id ℕ (f u i n d0 true) (u n d0 true)
s0 u i n = refl
s1 : (u : ℕ → D base → Bool → ℕ) (i : 𝕀) (n : ℕ) → Id ℕ (f u i n d0 false) (u n d0 false)
s1 u i n = refl
s2 : (u : ℕ → D base → Bool → ℕ) (i : 𝕀) (n m : ℕ) (b : Bool) → Id ℕ (f u i n (d1 m) b) (u n (d1 m) b)
s2 u i n m b = refl
",
        3,
    ),
    // two such arguments
    (
        "
f : (u : D base → D base → ℕ) (i : 𝕀) → (D (loop i) → D (loop i) → ℕ) [ i = 0 ↦ u ]
f u i d0 d0 = u d0 d0
f u i d0 (d1 n) = u d0 (d1 n)
f u i (d1 m) d0 = u (d1 m) d0
f u i (d1 m) (d1 n) = u (d1 m) (d1 n)
s0 : (u : D base → D base → ℕ) (i : 𝕀) (m n : ℕ) → Id ℕ (f u i (d1 m) (d1 n)) (u (d1 m) (d1 n))
s0 u i m n = refl
",
        1,
    ),
    // two dimensions
    (
        "
f : (u : T pt → ℕ) (i j : 𝕀) → (T (surf i j) → ℕ) [ i = 0 ↦ λ t. zero | i = 1 ↦ λ t. zero | j = 0 ↦ λ t. zero ]
f u i j t0 = zero
f u i j t1 = zero
s0 : (u : T pt → ℕ) (i j : 𝕀) → Id ℕ (f u i j t0) zero
s0 u i j = refl
s1 : (u : T pt → ℕ) (i j : 𝕀) → Id ℕ (f u i j t1) zero
s1 u i j = refl
",
        2,
    ),
    // recursion, where the face's value is made by the same
    (
        "
len : L base → ℕ
len nil = zero
len (cons a l) = suc (len l)
f : (i : 𝕀) → (L (loop i) → ℕ) [ i = 0 ↦ len | i = 1 ↦ len ]
f i nil = zero
f i (cons a l) = suc (f i l)
s0 : (i : 𝕀) → Id ℕ (f i nil) zero
s0 i = refl
s1 : (i : 𝕀) (a : ℕ) (l : L (loop i)) → Id ℕ (f i (cons a l)) (suc (f i l))
s1 i a l = refl
",
        2,
    ),
    // a call that changes the argument between the two
    (
        "
plus : ℕ → L base → ℕ
plus n nil = n
plus n (cons a l) = plus (suc n) l
f : (i : 𝕀) → (ℕ → L (loop i) → ℕ) [ i = 0 ↦ plus ]
f i n nil = n
f i n (cons a l) = f i (suc n) l
s0 : (i : 𝕀) (n a : ℕ) (l : L (loop i)) → Id ℕ (f i n (cons a l)) (f i (suc n) l)
s0 i n a l = refl
",
        1,
    ),
    // a call at another dimension after the cube
    (
        "
f : (i : 𝕀) → ((j : 𝕀) → (L (loop i) → ℕ) [ ]) [ i = 0 ↦ λ j x. zero ]
f i j nil = zero
f i j (cons a l) = f i 0 l
s0 : (i j : 𝕀) (a : ℕ) (l : L (loop i)) → Id ℕ (f i j (cons a l)) (f i 0 l)
s0 i j a l = refl
",
        1,
    ),
    // the case of a point moves the variable in front of the cube, and that of the path, whose faces are the point's, does not
    (
        "
h : S¹ → 𝕀 → S²
h base i = pole
h (loop j) i = cell j i
f : (u : (s : S¹) → D² (h s 0) → ℕ) (s : S¹) → ((i : 𝕀) → (D² (h s i) → ℕ) [ i = 0 ↦ u s ])
f u base i e0 = u base e0
f u base i (e1 n) = u base (e1 n)
f u (loop j) i e0 = u (loop j) e0
f u (loop j) i (e1 n) = u (loop j) (e1 n)
s0 : (u : (s : S¹) → D² (h s 0) → ℕ) (j i : 𝕀) (n : ℕ) → Id ℕ (f u (loop j) i (e1 n)) (u (loop j) (e1 n))
s0 u j i n = refl
",
        1,
    ),
    // ---- a face at which a recursive field stands
    (
        "
g : (t : Tr) → W t → Tr
g (inc a) w0 = inc a
g (inc a) (w1 n) = inc n
g (squash x y i) w0 = squash (g x w0) (g y w0) i
g (squash x y i) (w1 n) = squash (g x (w1 n)) (g y (w1 n)) i
s0 : (x y : Tr) (i : 𝕀) → Id Tr (g (squash x y i) w0) (squash (g x w0) (g y w0) i)
s0 x y i = refl
s1 : (x y : Tr) (i : 𝕀) (n : ℕ) → Id Tr (g (squash x y i) (w1 n)) (squash (g x (w1 n)) (g y (w1 n)) i)
s1 x y i n = refl
",
        2,
    ),
];

const REFUSED: &[(&str, &str)] = &[
    // a value that is not the face's
    (
        "
f : (u : D base → ℕ) (i : 𝕀) → (D (loop i) → ℕ) [ i = 0 ↦ u ]
f u i d0 = u d0
f u i (d1 n) = zero
",
        "FaceNotMet",
    ),
    (
        "
g : (t : Tr) → W t → Tr
g (inc a) w0 = inc a
g (inc a) (w1 n) = inc n
g (squash x y i) w0 = squash (g x w0) (g y w0) i
g (squash x y i) (w1 n) = squash (g y (w1 n)) (g x (w1 n)) i
",
        "FaceNotMet",
    ),
    // a value that is not the neighbor's
    (
        "
h : S¹ → 𝕀 → S²
h base i = pole
h (loop j) i = cell j i
f : (s : S¹) → ((i : 𝕀) → (D² (h s i) → ℕ) [ i = 0 ↦ λ d. zero ])
f base i d = zero
f (loop j) i e0 = zero
f (loop j) i (e1 n) = suc zero
",
        "FaceNotMet",
    ),
    // recursion: wrong at a constructor with no recursive field, and at one with such a field, where the call is on the face what the face's value says of it
    (
        "
len : L base → ℕ
len nil = zero
len (cons a l) = suc (len l)
f : (i : 𝕀) → (L (loop i) → ℕ) [ i = 0 ↦ len ]
f i nil = suc zero
f i (cons a l) = suc (f i l)
",
        "FaceNotMet",
    ),
    (
        "
f : (u : L base → ℕ) (i : 𝕀) → (L (loop i) → ℕ) [ i = 0 ↦ u ]
f u i nil = u nil
f u i (cons a l) = f u i l
",
        "FaceNotMet",
    ),
    (
        "
plus : ℕ → L base → ℕ
plus n nil = n
plus n (cons a l) = plus (suc n) l
f : (i : 𝕀) → (ℕ → L (loop i) → ℕ) [ i = 0 ↦ plus ]
f i n nil = n
f i n (cons a l) = f i n l
",
        "FaceNotMet",
    ),
    // a right text: beneath the later split nothing knows what the call is on the face
    (
        "
len : L base → Bool → ℕ
len nil b = zero
len (cons a l) true = suc (len l true)
len (cons a l) false = len l false
f : (i : 𝕀) → (L (loop i) → Bool → ℕ) [ i = 0 ↦ len ]
f i nil b = zero
f i (cons a l) true = suc (f i l true)
f i (cons a l) false = f i l false
",
        "SplitInsideACube",
    ),
    // a call two constructors deep
    (
        "
f : (i : 𝕀) → (L (loop i) → ℕ) [ i = 0 ↦ λ x. zero ]
f i nil = zero
f i (cons a nil) = zero
f i (cons a (cons b l)) = f i l
",
        "SplitInsideACube",
    ),
    // an argument that stays where it is
    (
        "
f : (i : 𝕀) → (D (loop i) → (y : ℕ [ i = 0 ↦ zero ]) → ℕ) [ i = 0 ↦ λ x y. zero ]
f i d0 y = zero
f i (d1 n) y = zero
",
        "SplitInsideACube",
    ),
    // a type of a `mutual` signature
    (
        "
mutual
  data Ev (s : S¹) : Type 0 where
    v0 : Ev s
    v1 : Od s → Ev s
  data Od (s : S¹) : Type 0 where
    o1 : Ev s → Od s
f : (i : 𝕀) → (Ev (loop i) → ℕ) [ i = 0 ↦ λ x. zero ]
f i v0 = zero
f i (v1 o) = zero
",
        "SplitInsideACube",
    ),
    // a type with an index
    (
        "
f : (i : 𝕀) → (Le (loop i) zero → ℕ) [ i = 0 ↦ λ x. zero ]
f i (le n) = zero
",
        "SplitInsideACube",
    ),
    // a type that names a variable between the two
    (
        "
f : (i : 𝕀) → ((n : ℕ) → Two (loop i) n → ℕ) [ i = 0 ↦ λ n x. zero ]
f i n two = zero
",
        "SplitInsideACube",
    ),
    // a type with a path constructor
    (
        "
f : (i : 𝕀) → (P (loop i) → ℕ) [ i = 0 ↦ λ x. zero ]
f i here = zero
f i (round j) = zero
",
        "SplitInsideACube",
    ),
    // recursion through a function
    (
        "
f : (i : 𝕀) → (Tree (loop i) → ℕ) [ i = 0 ↦ λ x. zero ]
f i leaf = zero
f i (node g) = f i (g zero)
",
        "SplitInsideACube",
    ),
];

#[test]
fn a_split_goes_into_the_type_of_the_cube_before_it() {
    let mut wrong = Vec::new();
    for (text, statements) in ACCEPTED {
        let said = said(text);
        if said != Ok(*statements) {
            wrong.push(format!("{said:?}: {text}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn what_does_not_go_there_is_refused() {
    let mut wrong = Vec::new();
    for (text, why) in REFUSED {
        let said = said(text);
        if said.as_ref().map_err(String::as_str) != Err(why) {
            wrong.push(format!("{said:?}: {text}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
