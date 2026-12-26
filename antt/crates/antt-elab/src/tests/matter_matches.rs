// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! The findings of the compiler of matches, each on a real text: its kind, its place, and its data as the report's `matter` has them, pinned in the golden text beside this file
//! (`matter_matches.golden.txt`). Nothing else reads the fields that no word prints. WHAT IT DOES NOT PIN: a term that no word of the message prints, which the report writes as `{"term": null}`
//! whatever the term is; the fields of the codes in [`NOT_DRAWN`]; what a field holds elsewhere, where it is absent in its row; and a form of a small enum that no row reaches. To make it anew: `ANTT_BLESS_MATTER_MATCHES=1 cargo test -p antt-elab --lib tests::matter_matches::`; then READ its
//! difference: each datum is to be true of its text. (The words of these findings are pinned on samples built by hand, in `matches_words`, and on texts in `matches_words_of_texts`.)

use super::matter_decl::{first_error, in_the_report};
use crate::matter::matches::CODES;
use std::collections::BTreeSet;

/// A code, and a text whose last refused declaration is first refused under it.
const ROWS: &[(&str, &str)] = &[
    // (fixtures/matches/R.18.3-Arity-two-numbers-of-patterns)
    (
        "match-clauses-differ-in-their-number-of-patterns",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

abbrev pub f : ℕ → ℕ → ℕ
f zero = λ m. m
f (suc n) m = m
"#,
    ),
    // (written for this test)
    (
        "pattern-at-no-function-type",
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

more : ℕ → ℕ
more zero b = b
more (suc a) b = a
"#,
    ),
    // (written for this test)
    (
        "clause-binds-too-few-dimensions",
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

sq : ℕ → (i j : 𝕀) → ℕ [ ]
sq zero i = λ j. zero
sq (suc n) i = λ j. n
"#,
    ),
    // (fixtures/matches/R.18.3-NotExactSplit-no-column-qualifies)
    (
        "match-not-exact-split",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

abbrev pub f : ℕ → ℕ → ℕ
f zero m = zero
f (n , k) zero = n
f n (suc m) = m
"#,
    ),
    // (fixtures/matches/R.18.3-Scope-a-clause-names-a-hypothesis)
    (
        "match-hypothesis-named-in-a-clause",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

abbrev pub f : ℕ → ℕ
f zero = zero
f (suc (n → h)) = h
"#,
    ),
    // (fixtures/matches/R.18.3-HypothesisOnANestedPattern-on-a-nested-pattern)
    (
        "match-hypothesis-on-a-nested-pattern",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

abbrev pub f : ℕ → ℕ
f = elim [ zero ↦ zero | suc zero ↦ zero | suc (suc (m → h)) ↦ h ]
"#,
    ),
    // (fixtures/matches/R.18.3-HypothesisBlank-a-blank-that-the-field-does-not-decide)
    (
        "match-blank-of-a-hypothesis-undecided",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
pub data W : ℕ → Type 0 where
  w0 : W zero
  ws : (m k : ℕ) → W k → W (suc m)

abbrev pub f : {n : ℕ} → W (suc n) → ℕ
f = elim [ ws m k (r → h) ↦ h ]
"#,
    ),
    // (fixtures/matches/R.18.3-Overlap-two-clauses-at-a-leaf)
    (
        "match-overlap",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

abbrev pub f : ℕ → ℕ → ℕ
f zero m = zero
f (suc n) m = m
f (suc k) j = k
"#,
    ),
    // (fixtures/matches/R.18.3-WrongConstructor-a-constructor-of-another-type)
    (
        "match-wrong-constructor",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
pub data Bool : Type 0 where
  true : Bool
  false : Bool

abbrev pub f : ℕ → ℕ
f true = zero
f (suc n) = n
"#,
    ),
    // (written for this test)
    (
        "match-constructor-arity",
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

f : ℕ → ℕ
f zero = zero
f (suc n m) = n
"#,
    ),
    // (written for this test)
    (
        "match-no-such-implicit-field",
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

data Vec : ℕ → Type 0 where
  nil : Vec zero
  cons : {n : ℕ} → ℕ → Vec n → Vec (suc n)

h : {k : ℕ} → Vec k → ℕ
h nil = zero
h (cons {z = m} x xs) = m
"#,
    ),
    // (written for this test)
    (
        "implicit-named-again",
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

data Vec : ℕ → Type 0 where
  nil : Vec zero
  cons : {n : ℕ} → ℕ → Vec n → Vec (suc n)

h : {k : ℕ} → Vec k → ℕ
h nil = zero
h (cons {n} {n = m} x xs) = m
"#,
    ),
    // (written for this test)
    (
        "match-implicit-field-named-out-of-order",
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

data Vec : ℕ → Type 0 where
  nil : Vec zero
  cons : {n : ℕ} → ℕ → Vec n → Vec (suc n)

h : {k : ℕ} → Vec k → ℕ
h nil = zero
h (cons x {n = m} xs) = m
"#,
    ),
    // (fixtures/matches/R.18.3-HypothesisOfNoRecursiveField-on-a-field-that-is-not-recursive)
    (
        "match-hypothesis-of-no-recursive-field",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
pub data L : Type 0 where
  nil : L
  cons : ℕ → L → L

abbrev pub f : L → ℕ
f = elim [ nil ↦ zero | cons (a → h) t ↦ h ]
"#,
    ),
    // (fixtures/surface/reject/clauses/ElimWithOneMotiveStillCannotNameAHypothesisOfAnotherSort.antt)
    (
        "match-hypothesis-where-no-motive-is-written",
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

infixl 6 ◌+◌
abbrev ◌+◌ : ℕ → ℕ → ℕ
zero + n = n
suc m + n = suc (m + n)

infixl 7 ◌*◌
abbrev ◌*◌ : ℕ → ℕ → ℕ
zero * n = zero
suc m * n = n + m * n

abbrev n1 : ℕ
n1 = suc zero

abbrev n2 : ℕ
n2 = suc n1

abbrev n3 : ℕ
n3 = suc n2

abbrev n10 : ℕ
n10 = (n2 + n3) + (n2 + n3)

mutual
  data Tree : Type 0 where
    leaf : ℕ → Tree
    node : Forest → Tree

  data Forest : Type 0 where
    nil : Forest
    cons : Tree → Forest → Forest

a : Tree → ℕ
a t = elim t as (λ _. ℕ) [ leaf n ↦ n | node (f → h) ↦ zero ]
"#,
    ),
    // (fixtures/matches/R.18.3-MissingCase-local-elim-leaves-a-case-out)
    (
        "match-missing-case",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

abbrev pub f : ℕ → ℕ
f n = suc (elim n [ zero ↦ zero ])
"#,
    ),
    // (fixtures/matches/R.18.3-MissingCase-absurd-clause-at-a-case-that-stands)
    (
        "match-elim-with-no-cases-is-missing-a-case",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

abbrev pub f : ℕ → ℕ
f x = elim x [ ]
"#,
    ),
    // (fixtures/matches/R.18.3-CaseLeftOut-written-motive-leaves-a-case-out)
    (
        "match-no-case-for-a-constructor-under-a-written-motive",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

abbrev pub f : ℕ → ℕ
f n = elim n as (λ _. ℕ) [ zero ↦ zero ]
"#,
    ),
    // (fixtures/matches/R.18.3-Unreachable-clause-for-a-refuted-case)
    (
        "match-unreachable-clause",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
pub data Fin : ℕ → Type 0 where
  fz : (n : ℕ) → Fin (suc n)
  fs : (n : ℕ) → Fin n → Fin (suc n)

abbrev pub g : Fin zero → ℕ
g (fz k) = zero
g (fs k i) = zero
"#,
    ),
    (
        "match-clause-covers-nothing",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

abbrev pub g : ℕ → ℕ
g zero = zero
g (suc n) = n
g n = n
"#,
    ),
    // (fixtures/matches/R.18.3-NotData-head-a-record)
    (
        "match-on-no-data-type",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

abbrev pub f : ℕ × ℕ → ℕ
f zero = zero
"#,
    ),
    (
        "match-argument-of-a-call-is-at-no-record-type",
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

data Bool : Type 0 where
  true false : Bool

abbrev U : Bool → Type 0
U true = ℕ × ℕ × ℕ
U false = ℕ × ℕ

f : (c : Bool) → U c → ℕ
f true (k, zero, m) = zero
f true (k, suc n, m) = f false (k, n)
f false r = zero
"#,
    ),
    // (fixtures/matches/R.18.3-ExpectedRecord-tuple-at-a-data-type)
    (
        "match-tuple-pattern-at-no-record",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

abbrev pub f : ℕ → ℕ
f (a , b) = a
"#,
    ),
    // (written for this test)
    (
        "match-records-pattern-at-no-record",
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

f : ℕ → ℕ → ℕ
f zero record { x = a } = a
f (suc n) m = m
"#,
    ),
    // (fixtures/matches/R.18.3-TupleArity-three-parts-at-a-pair)
    (
        "tuple-pattern-of-another-length",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

abbrev pub f : ℕ × ℕ → ℕ
f (a , b , c) = a
"#,
    ),
    // (fixtures/matches/R.18.3-Inaccessible-at-a-neutral)
    (
        "match-constructor-pattern-at-a-decided-value",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
pub data Holds : ℕ → Type 0 where
  holds : (n : ℕ) → Holds n

abbrev pub f : (g : ℕ → ℕ) (a : ℕ) → Holds (g a) → ℕ
f g a (holds zero) = zero
f g a (holds (suc m)) = m
"#,
    ),
    // (fixtures/matches/R.18.3-GoalIsAPretype-a-subtype-goal)
    (
        "match-goal-is-a-pretype",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
pub data Bool : Type 0 where
  true : Bool
  false : Bool

abbrev pub f : (i : 𝕀) → Bool → (ℕ [ i = 0 ↦ zero ])
f i true = zero
f i false = zero
"#,
    ),
    // (fixtures/matches/R.18.3-GoalIsNoFunction-goal-is-a-number)
    (
        "match-goal-is-no-function",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

abbrev pub f : ℕ
f = elim [ zero ↦ zero | suc n ↦ n ]
"#,
    ),
    // (fixtures/matches/R.18.3-GoalIsNoFunction-goal-over-a-function-domain)
    (
        "match-goal-has-no-argument-to-match-on",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

abbrev pub f : (ℕ → ℕ) → ℕ
f = elim [ zero ↦ zero | suc n ↦ n ]
"#,
    ),
    // (fixtures/matches/R.18.3-StaysOver-at-an-opening)
    (
        "match-argument-at-a-pretype-depends-on-what-is-matched-on",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

abbrev pub f : (i : 𝕀) (p : ℕ × ℕ) (y : ℕ [ i = 0 ↦ p.0 ]) → ℕ
f i (a , b) y = a
"#,
    ),
    // (fixtures/matches/R.21.2.18-direction-fixed-by-a-pretype)
    (
        "match-equation-changes-the-type-of-an-argument-at-a-pretype",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

abbrev pub f : (i : 𝕀) (c n : ℕ) (e : Id ℕ c n) (y : ℕ [ i = 0 ↦ n ]) → ℕ
f i c n refl y = zero
"#,
    ),
    // (fixtures/matches/R.21.2.3-sides-convert-refl)
    (
        "match-equation-sides-are-the-same",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

abbrev pub g : (A : Type 0) (a : A) → Id A a a → ℕ
g A a refl = zero
"#,
    ),
    // (fixtures/matches/R.18.3-Stuck-LeftOut-block-typed-over-a-later-argument)
    (
        "match-solving-an-equation-leaves-behind-what-depends-on-it",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
pub data G (B : ℕ → Type 0) (k : (p : ℕ) → B p → ℕ) (p : ℕ) : ℕ → Type 0 where
  c : (f : B p) → G B k p (k p f)

mod _ (B : ℕ → Type 0) (k : (p : ℕ) → B p → ℕ) where
  abbrev pub t : (n p : ℕ) → G B k p n → ℕ
  t n p (c f) = zero
"#,
    ),
    // (fixtures/matches/R.21.2.23-solved-from-inside-a-cube)
    (
        "match-equation-solves-across-a-dimension-with-faces",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
pub data S¹ : Type 0 where
  pt : S¹
  loop : (i : 𝕀) → S¹ [ i = 0 ↦ pt | i = 1 ↦ pt ]
pub data Z0 : ℕ → Type 0 where
  z0 : Z0 zero

abbrev pub fz0 : (n : ℕ) → S¹ → Z0 n → ℕ
fz0 n pt z0 = zero
fz0 n (loop i) z0 = zero
"#,
    ),
    // (fixtures/matches/R.21.2.1-crossing-at-a-function-type)
    (
        "match-equation-solves-a-variable-by-what-stands-after-it",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
pub data Eq (x : ℕ → ℕ) : (ℕ → ℕ) → Type 0 where
  rf : Eq x x

abbrev pub f3 : (w : ℕ → ℕ) (k : ℕ → ℕ → ℕ) (y : ℕ) → Eq w (k y) → ℕ
f3 _ k y rf = y
"#,
    ),
    // (fixtures/matches/R.21.2.72-a-side-may-become-a-variable)
    (
        "match-side-of-an-equation-at-a-record-type-may-become-a-variable",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
pub data E2 : ℕ × ℕ → Type 0 where
  c2 : (c d : ℕ) → E2 (c , d)

mod _ (h : ℕ → ℕ) where
  abbrev pub f : (p : ℕ × ℕ) → E2 (h p.0 , p.1) → ℕ
  f p (c2 c d) = c
"#,
    ),
    // (fixtures/matches/R.21.2.15-index-a-variable-in-scope)
    (
        "match-no-step-solves-the-equation",
        r#"abbrev pub sym : (A : Type 0) (a b : A) → Id A a b → Id A b a
sym A a b p = elim p [ refl ↦ refl ]
"#,
    ),
    // (written for this test)
    (
        "match-split-inside-a-cube",
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
data S¹ : Type 0 where
  pt : S¹
  loop : (i : 𝕀) → S¹ [ i = 0 ↦ pt | i = 1 ↦ pt ]
data D (s : S¹) : ℕ → Type 0 where
  d : D s zero

f : (i : 𝕀) → (D (loop i) zero → ℕ) [ i = 0 ↦ λ _. zero ]
f i d = zero
"#,
    ),
    // (fixtures/matches/R.18.3-PatternAtAPretype-constructor-at-a-subtype)
    (
        "match-pattern-at-a-pretype",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

abbrev pub f : (i : 𝕀) (y : ℕ [ i = 0 ↦ zero ]) → ℕ
f i zero = zero
f i (suc n) = n
"#,
    ),
    // (written for this test)
    (
        "match-pattern-at-a-dimension",
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

f : ℕ → (i : 𝕀) → ℕ
f zero i = zero
f (suc n) (i , j) = n
"#,
    ),
    // (fixtures/matches/R.18.3-NotDesigned-a-proof-in-the-telescope)
    (
        "match-proof-among-the-arguments",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
pub data Bool : Type 0 where
  true : Bool
  false : Bool

abbrev pub f : Bool → (k : 𝕀) → [ k = 0 ] → ℕ
f true k = zero
f false k = zero
"#,
    ),
    // (written for this test)
    (
        "match-call-beside-a-dimension-or-an-argument-at-a-pretype",
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

f : ℕ → (i : 𝕀) → ℕ [ i = 0 ↦ zero ] → ℕ
f zero = λ i x. zero
f (suc n) = λ i x. f n i x
"#,
    ),
    // (fixtures/surface/reject/clauses/MutualInModuleParamDiffers.antt)
    (
        "match-mutual-functions-differ-in-parameters",
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc  : ℕ → ℕ

mutual
  data Tree (A : Type 0) : Type 0 where
    node : A → Forest A → Tree A
  data Forest (A : Type 0) : Type 0 where
    fnil  : Forest A
    fcons : Tree A → Forest A → Forest A

mod _ (A B : Type 0) where
  abbrev mutual
    sizeT : Tree A → ℕ
    sizeT (node a f) = suc (sizeF f)
    sizeF : Forest B → ℕ
    sizeF fnil        = zero
    sizeF (fcons t f) = sizeT t
"#,
    ),
    // (fixtures/surface/reject/clauses/MutualInModuleParamMixed.antt)
    (
        "match-mutual-functions-differ-in-the-kind-of-a-parameter",
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc  : ℕ → ℕ

mutual
  data Tree (A : Type 0) : Type 0 where
    node : A → Forest A → Tree A
  data Forest (A : Type 0) : Type 0 where
    fnil  : Forest A
    fcons : Tree A → Forest A → Forest A

mod _ (A : Type 0) where
  abbrev mutual
    sizeT : {X : Type 0} → Tree X → ℕ
    sizeT (node a f) = suc (sizeF f)
    sizeF : Forest A → ℕ
    sizeF fnil        = zero
    sizeF (fcons t f) = sizeT t
"#,
    ),
    // (written for this test)
    (
        "match-mutual-function-has-a-dimension-or-an-argument-at-a-pretype",
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

mutual
  f : ℕ → (k : 𝕀) → (s : ℕ [ k = 0 ↦ zero ]) → ℕ
  f zero = λ k s. zero
  f (suc n) = λ k s. g n k s

  g : ℕ → (k : 𝕀) → (s : ℕ [ k = 0 ↦ zero ]) → ℕ
  g zero = λ k s. zero
  g (suc n) = λ k s. f n k s
"#,
    ),
    // (written for this test)
    (
        "match-mutual-function-has-no-argument-to-recurse-on",
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

mutual
  data T1 : Type 0 where
    t0 : T1
    t1 : T2 → T1
  data T2 : Type 0 where
    u1 : T1 → T2
  data Ring : Type 0 where
    knot : Ring
    round : (i : 𝕀) → Ring [ i = 0 ↦ knot | i = 1 ↦ knot ]

mutual
  a : T1 → ℕ
  a t0 = zero
  a y = zero

  b : T2 → ℕ
  b (u1 x) = a x
"#,
    ),
    // (fixtures/matches/R.21.2.11-call-in-a-case-of-elim)
    (
        "match-not-structural",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

abbrev pub g : ℕ → ℕ
g = elim [ zero ↦ zero | suc m ↦ suc (g m) ]
"#,
    ),
    // (written for this test: each of the two calls gets smaller between either of two pairs of arguments)
    (
        "match-no-choice-of-arguments-serves-the-calls",
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

mutual
  f : ℕ → ℕ → ℕ
  f zero b = zero
  f (suc a) zero = zero
  f (suc a) (suc b) = g a b

  g : ℕ → ℕ → ℕ
  g zero b = zero
  g (suc a) zero = zero
  g (suc a) (suc b) = f b a
"#,
    ),
    // (fixtures/matches/R.18.3-NoBelow-depth-two-at-a-path-type)
    (
        "match-call-too-deep-for-its-type",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
pub data W : Type 0 where
  w0 : W
  w1 : W → W
  p : (i : 𝕀) → W [ i = 0 ↦ w0 | i = 1 ↦ w0 ]

abbrev pub g : W → ℕ
g w0 = zero
g (w1 w0) = zero
g (w1 (w1 t)) = suc (g t)
g (w1 (p i)) = zero
g (p i) = zero
"#,
    ),
    // (fixtures/matches/R.21.2.8-parameter-in-the-reach)
    (
        "match-parameter-depends-on-what-the-recursion-generalizes",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
pub data L (b : ℕ) : Type 0 where
  l0 : L b
  l1 : L b → L b

abbrev pub f : (a b : ℕ) → L b → ℕ
f a b l0 = a
f a b (l1 t) = f (suc a) b t
"#,
    ),
    // (written for this test)
    (
        "match-recursion-generalizes-a-dimension-or-an-argument-at-a-pretype",
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

f : (i : 𝕀) → ℕ → (s : ℕ [ i = 0 ↦ zero ]) → ℕ
f i zero s = s
f i (suc n) s = f 0 n zero
"#,
    ),
    // (fixtures/matches/R.21.2.22-neutral-index-no-parameter)
    (
        "match-index-of-the-recursion-is-neither-fixed-nor-a-variable",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
pub data D2 : ℕ → Type 0 where
  d0 : (m : ℕ) → D2 m
  d1 : (m : ℕ) → D2 m → D2 m

mod _ (k : ℕ → ℕ) where
  abbrev pub gd : (x : ℕ) → D2 (k x) → ℕ
  gd x (d0 m) = zero
  gd x (d1 m t) = suc (gd x t)
"#,
    ),
    // (fixtures/matches/R.18.3-CallHasNoHead-call-with-another-constructor)
    (
        "match-call-lacks-the-constructor-of-the-pattern",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
pub data Cq : Type 0 where
  c0 : Cq
  c1 : (l : Cq) → Cq
  sw : (l : Cq) (i : 𝕀) → Cq [ i = 0 ↦ c1 l | i = 1 ↦ c1 l ]

abbrev pub r : ℕ → Cq → ℕ
r zero c0 = zero
r (suc k) c0 = zero
r zero (c1 l) = zero
r (suc k) (c1 l) = r zero l
r zero (sw l i) = zero
r (suc k) (sw l i) = r zero l
"#,
    ),
    // (as fixtures/matches/R.21.2.5-blank-that-varies, through a definition that does not unfold: 11.2a reads nothing)
    (
        "match-call-changes-an-argument-that-the-recursion-keeps",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
pub data Q (x : ℕ) : Type 0 where
  q : Q x
pub data L : Type 0 where
  nil : L
  cons : ℕ → L → L
pub next : ℕ → ℕ
next a = suc a
abbrev pub up : {a : ℕ} → Q a → Q (next a)
up v = q

abbrev pub r : {a : ℕ} → Q a → L → ℕ
r v nil = zero
r v (cons x l) = r (up v) l
"#,
    ),
    // (`search` binds the blank, so 11.2a reads nothing)
    (
        "match-call-leaves-to-a-tactic-an-argument-that-the-recursion-keeps",
        r#"pub data L (A : Type 0) : Type 0 where
  nil : L A
  cons : A → L A → L A

mod _ (A : Type 0) (P : Type 0) (p : P) where
  pub f : A → L A → P
  f x nil = p
  f x (cons a l) = search (f _ l)
"#,
    ),
    // (fixtures/matches/R.18.3-CallsEquationFails-a-name-whose-field-is-no-instance)
    (
        "match-equation-of-a-call-fails",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
pub data Fin : ℕ → Type 0 where
  fz : (n : ℕ) → Fin (suc n)
  fs : (n : ℕ) → Fin n → Fin (suc n)
abbrev pub ap6 : (m : ℕ) → (Fin (suc m) → ℕ) → ℕ
ap6 m f = zero

abbrev pub h6 : ℕ → ℕ
h6 m = ap6 m (elim [ fz k ↦ zero | fs k (i → h) ↦ suc h ])
"#,
    ),
    // (fixtures/matches/R.18.3-WaitsOn-a-hole-as-scrutinee)
    (
        "match-needs-what-is-still-open",
        r#"pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
abbrev pub idt : {A : Type 0} → A → A
idt x = x

abbrev pub f : ℕ
f = elim (idt ?) [ zero ↦ zero | suc k ↦ k ]
"#,
    ),
    // (fixtures/matches/R.18.3-FaceNotMet-at-a-copy)
    (
        "match-face-not-met",
        r#"pub data Bool : Type 0 where
  true : Bool
  false : Bool
pub data S¹ : Type 0 where
  pt : S¹
  loop : (i : 𝕀) → S¹ [ i = 0 ↦ pt | i = 1 ↦ pt ]

abbrev pub sw3 : Bool → S¹ → Bool
sw3 b pt = b
sw3 true (loop i) = false
sw3 false (loop i) = false
"#,
    ),
    // (tests::matches_words_of_texts::a_tuple_pattern_is_advised_at_a_product_alone, at a declared record)
    (
        "match-equation-solves-a-field-by-what-stands-after-it",
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

record XY : Type 0 where
  pub x : ℕ
  pub y : ℕ

data EP : XY → ℕ → Type 0 where
  ep : (c d : ℕ) → EP (record { x = d ; y = c }) c

mod _ (k : ℕ → ℕ) where
  f : (p : XY) → EP p (k p.x) → ℕ
  f p (ep c d) = c
"#,
    ),
    // (written for this test: at so high a level nothing is derived)
    (
        "match-needs-derived-definitions-that-were-not-admitted",
        r#"data Big : Type 16777216 where
  b0 : Big
  b1 : Big → Big

f : Big → Big
f b0 = b0
f (b1 b0) = b0
f (b1 (b1 x)) = b1 (f x)
"#,
    ),
];

/// The codes that no row draws, each with why.
const NOT_DRAWN: &[(&str, &str)] = &[
    (
        "match-constructor-of-two-types",
        "it takes two modules: a test in `modules.rs` draws it",
    ),
    (
        "match-name-bound-twice",
        "the scope checker refuses such a text first (`bound-twice`)",
    ),
    (
        "match-no-expected-type",
        "the elaborator refuses such a text first (`no-type-is-known-here`)",
    ),
    (
        "match-clause-does-not-hold-by-computation",
        "no run states a clause today (the matches specification, 13.9)",
    ),
    (
        "match-type-of-an-equation-depends-on-what-it-solves",
        "no text is known that draws it",
    ),
    (
        "match-internal-rejected-by-the-kernel",
        "a fault of antt's: no text is meant to draw it",
    ),
    (
        "match-internal-state-breaks-an-invariant",
        "a fault of antt's: no text is meant to draw it",
    ),
    (
        "match-internal-no-witness-found",
        "a fault of antt's: no text is meant to draw it",
    ),
    (
        "match-internal-witness-names-what-it-avoids",
        "a fault of antt's: no text is meant to draw it",
    ),
    (
        "match-internal-witness-differs-from-its-value",
        "a fault of antt's: no text is meant to draw it",
    ),
    (
        "match-internal-value-ill-typed-at-a-judgment",
        "a fault of antt's: no text is meant to draw it",
    ),
    (
        "match-internal-derived-definition-wanting",
        "a fault of antt's: no text is meant to draw it",
    ),
    (
        "match-internal-statement-and-tree-differ-on-a-case",
        "a fault of antt's: no text is meant to draw it",
    ),
    (
        "match-internal-statement-and-term-differ-at-a-clauses-body",
        "a fault of antt's: no text is meant to draw it",
    ),
    (
        "match-internal-first-stop-asked-for-with-none",
        "a fault of antt's: no text is meant to draw it",
    ),
    (
        "match-mutual-functions-recurse-on-unrelated-types",
        "after #32's cut a block whose members do not call each other is split, each member admitted alone; a connected block trips NotStructural first; no text is known that draws it",
    ),
    (
        "mutual-functions-in-different-universes",
        "after #32's cut a block whose functions do not call each other is split, each admitted alone; no connected text is known that draws it",
    ),
    (
        "match-mutual-functions-differ-in-level-arguments",
        "after #32's cut a block whose members do not call each other is split, each admitted alone; no connected text is known that draws it",
    ),
];

/// Every code of a match's refusal has a row, or is said to have none: so a code that is added must be drawn too.
#[test]
fn every_code_is_drawn_or_said_not_to_be() {
    let drawn: BTreeSet<&str> = ROWS.iter().map(|(code, _)| *code).collect();
    let not_drawn: BTreeSet<&str> = NOT_DRAWN.iter().map(|(code, _)| *code).collect();
    assert_eq!(drawn.len(), ROWS.len(), "a code has two rows");
    assert!(
        drawn.is_disjoint(&not_drawn),
        "{:?}",
        drawn.intersection(&not_drawn)
    );
    let listed: BTreeSet<&str> = CODES.iter().copied().collect();
    let told: BTreeSet<&str> = drawn.union(&not_drawn).copied().collect();
    assert_eq!(told, listed);
}

/// Each row's text is refused under the row's code, by a finding of the compiler of matches; and its place and its data are what the golden text has.
#[test]
fn each_finding_has_its_data() {
    let (mut wrong, mut drawn) = (Vec::new(), String::new());
    for (code, text) in ROWS {
        let e = match first_error(text) {
            Ok(e) => e,
            Err(why) => {
                wrong.push(format!("{code}: {why}\n{text}"));
                continue;
            }
        };
        let words = e.words().into_owned();
        let Some(matter) = e.message.matter() else {
            wrong.push(format!("{code}: no matter: {words}\n{text}"));
            continue;
        };
        if matter.code() != *code {
            wrong.push(format!("{code}: it is {}: {words}\n{text}", matter.code()));
            continue;
        }
        assert_eq!(matter.kind(), e.kind, "{words}");
        let data = serde_json::to_string_pretty(&in_the_report(&e, text)).expect("it is JSON");
        let indented = |s: &str| s.lines().map(|l| format!("  {l}\n")).collect::<String>();
        drawn.push_str(&format!(
            "{code}\n{}  --\n  {:?}, at `{}`\n{}\n",
            indented(text.trim_end()),
            e.kind,
            e.span.text(text),
            indented(&data),
        ));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/tests/matter_matches.golden.txt"
    );
    if std::env::var_os("ANTT_BLESS_MATTER_MATCHES").is_some() {
        std::fs::write(path, &drawn).expect("the golden text is written");
        return;
    }
    let pinned = std::fs::read_to_string(path).unwrap_or_default();
    assert!(
        pinned == drawn,
        "the data of a match's findings are not what src/tests/matter_matches.golden.txt has: make it anew (this file's head says how), and read the difference"
    );
}
