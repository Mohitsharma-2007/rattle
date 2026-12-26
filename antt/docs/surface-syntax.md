# AnTT surface syntax

*AnTT's elaborator (`elaborator/s1-pipeline.md` names its crates) reads this language and lowers it to the kernel's core. §1 is a page of examples; §2 has the rules that need words; §3 has what is deliberately absent, and eight settled questions. "elaborator §4.13" means `elaborator/s4-…`, and "matches §11.3" means `elaborator/matches/s11.md`. Names follow one convention (types UpperCamelCase, constructors and all else snake case).*

**The design** is roughly a minimal Agda with some rough edges sanded off. A match needs no auxiliary definition, since `elim` is an expression, and there is no `with`. Keywords have no ASCII alternatives. Σ-types are flat, n-ary and anonymous, with components `.0`, `.1`, `.2`. Declared records are nominal; a record type with no name is structural (§2.2). `data` is recursive and `record` is not. Separators are OCaml's: an optional leading `|`, an optional trailing `;` (§2.1). Cases are written `pattern ↦ body`, so that `→` inside a pattern means only "names its induction hypothesis" (`suc (n → ih)`, redtt's form).

## 1. The examples

Assumed from a small library, all definable in this surface (§1.6 defines the path ones): `ap`, `sym`, `◌∙◌`, `refl`, `data ◌⊎◌` with `inl`/`inr`, and `+_assoc` proved like `+_comm`; `IsSet` and `data ⊥` are the prelude's (`elaborator/s1-pipeline.md` §1.4).

### 1.1 Natural numbers — clauses, `elim`, a match on an intermediate value, a mutual pair

```
data ℕ : Type 0 where
  zero : ℕ
  suc  : ℕ → ℕ

infixl 6 ◌+◌
◌+◌ : ℕ → ℕ → ℕ                    -- no mark, so abstract (§2.1):  zero + n  is stuck everywhere but in the body of a
zero  + n = n                      --   declaration that has  unfolding ◌+◌  under its signature, and under  unfold ◌+◌ in
suc m + n = suc (m + n)            -- clauses are sugar for elim (§2.3); the call  m + n  is m's hypothesis at n

pred : ℕ → ℕ
pred = elim [ zero ↦ zero | suc n ↦ n ]                    -- elim as a λ: checked against (x : ℕ) → ℕ

+_idr : (m : ℕ) → m + zero ≡ m                             -- the statement is read with nothing unfolded,
unfolding ◌+◌                                              --   the body with ◌+◌ unfolded: the first goal is  zero ≡ zero
+_idr = elim [ zero ↦ refl | suc (m → h) ↦ ap suc h ]      -- (m → h) names the induction hypothesis h

+-suc : (m n : ℕ) → m + suc n ≡ suc (m + n)
unfolding ◌+◌
+-suc = elim [ zero ↦ λ n. refl | suc (m → h) ↦ λ n. ap suc (h n) ]

+_comm : (m n : ℕ) → m + n ≡ n + m
unfolding ◌+◌
+_comm m n = elim m as (λ x. x + n ≡ n + x)   -- elim on a scrutinee. The motive is written: with none the goal is taken
  [ zero        ↦ sym (+_idr n)     --   as it stands and does not follow m.  goal here: n ≡ n + zero
  | suc (k → h) ↦ ap suc h ∙ sym (+-suc n k) ]   -- h : k + n ≡ n + k;  goal: suc (k + n) ≡ n + suc k

data Bool : Type 0 where
  true false : Bool

infix 5 ◌≤?◌
◌≤?◌ : ℕ → ℕ → Bool
zero  ≤? n     = true
suc m ≤? zero  = false
suc m ≤? suc n = m ≤? n            -- split on the first argument, then (under suc) on the second

decide_≤ : (m n : ℕ) → (m ≤? n ≡ true) ⊎ (m ≤? n ≡ false)
decide_≤ m n = elim (m ≤? n) as (λ b. (b ≡ true) ⊎ (b ≡ false))   -- the no-with showcase: Agda needs  with m ≤? n  or the
  [ true ↦ inl refl                --   inspect idiom here. The motive is written because the scrutinee is no variable:
  | false ↦ inr refl ]             --   without  as  the goal is left as it is (§2.3, rule 2). Nothing is unfolded.

mutual                             -- one block = one kernel signature with two sorts, one eliminator family
  data Even : ℕ → Type 0 where
    ezero : Even zero
    esuc  : {n : ℕ} → Odd n → Even (suc n)
  data Odd : ℕ → Type 0 where
    osuc  : {n : ℕ} → Even n → Odd (suc n)

mutual
  depth_e : {n : ℕ} → Even n → ℕ
  depth_e ezero    = zero
  depth_e (esuc o) = suc (depth_o o) -- a sibling call on a recursive field is that field's hypothesis
  depth_o : {n : ℕ} → Odd n → ℕ
  depth_o (osuc e) = suc (depth_e e)
```
`+_comm` compiles to `λ m n. elim_ℕ (λ x. x + n ≡ n + x) (sym (+_idr n)) (λ k h. ap suc h ∙ sym (+-suc n k)) m`, which `antt print` shows as core text; the kernel is asked that both clauses of `◌+◌` hold by `refl`.

### 1.2 Lists

```
infixr 5 ◌∷◌ ◌++◌
data List {ℓ} (A : Type ℓ) : Type ℓ where       -- {ℓ}: level parameters, right after the name (§2.2)
  []  : List A
  ◌∷◌ : A → List A → List A

map {ℓ ℓ'} : {A : Type ℓ} {B : Type ℓ'} → (A → B) → List A → List B
map f []       = []
map f (x ∷ xs) = f x ∷ map f xs    -- f sits left of the split position: a fixed parameter of the motive

◌++◌ {ℓ} : {A : Type ℓ} → List A → List A → List A
[]       ++ ys = ys
(x ∷ xs) ++ ys = x ∷ (xs ++ ys)

map-++ {ℓ ℓ'} : {A : Type ℓ} {B : Type ℓ'} (f : A → B) (xs ys : List A)
       → map f (xs ++ ys) ≡ map f xs ++ map f ys
unfolding map ◌++◌                             -- one line for all that the body computes with, under the whole signature
map-++ f = elim
  [ []           ↦ λ ys. refl                  -- both sides compute to  map f ys
  | x ∷ (xs → h) ↦ λ ys. ap (f x ∷◌) (h ys) ]  -- h : (ys : List A) → map f (xs ++ ys) ≡ map f xs ++ map f ys

length {ℓ} : {A : Type ℓ} → List A → ℕ
length = elim [ [] ↦ zero | _ ∷ (_ → n) ↦ suc n ]          -- a hypothesis for an unnamed field
```

### 1.3 Vectors — the motive rule doing an auxiliary definition's work

```
data Vec {ℓ} (A : Type ℓ) : ℕ → Type ℓ where     -- left of the colon: parameters; right: indices
  []  : Vec A zero
  ◌∷◌ : {n : ℕ} → A → Vec A n → Vec A (suc n)    -- a constructor implicit: a real field, determined by the target

vhead {ℓ} : {A : Type ℓ} {n : ℕ} → Vec A (suc n) → A
vhead (x ∷ xs) = x                 -- each split states an equation for the index, here with  suc n :
                                   --   the [] case would need zero = suc n and is impossible (omitted);
                                   --   the ∷ case solves the field's index as n.  antt print  shows the equation (§2.3, Q4)
vtail {ℓ} : {A : Type ℓ} {n : ℕ} → Vec A (suc n) → Vec A n
vtail (x ∷ xs) = xs

infixr 5 ◌++ᵥ◌
◌++ᵥ◌ {ℓ} : {A : Type ℓ} {m n : ℕ} → Vec A m → Vec A n → Vec A (m + n)
unfolding ◌+◌                       -- the signature only mentions ◌+◌; the clauses' goals compute with it
[]       ++ᵥ ys = ys                -- the index m IS a variable: its index equation solves it,
(x ∷ xs) ++ᵥ ys = x ∷ (xs ++ᵥ ys)   --   as zero and as suc of the field's index; the [] case's goal is
                                   --   Vec A (zero + n), i.e. Vec A n by computation — nothing to transport by hand.
                                   --   (A SIGNATURE that has to compute with ◌+◌ is refused while ◌+◌ is abstract, except under  unfold ◌+◌ in …:
                                   --   in  vhead ((x ∷ xs) ++ᵥ ys) ≡ x  the index  suc m + n  has to be a suc. A library
                                   --   that states such things writes  abbrev ◌+◌ : … , and no line then names ◌+◌.)

vfilter_len {ℓ} : {A : Type ℓ} {n : ℕ} (p : A → Bool) (xs : Vec A n) → (k : ℕ) × Vec A k
vfilter_len {A = A} p v = elim v as (λ _ _. (k : ℕ) × Vec A k)   -- the motive is written: n, the index, is a variable in
  [ []           ↦ (zero , [])                                  --   scope, which a local elim does not solve
  | x ∷ (xs → r) ↦ elim (p x)      -- match on p x mid-definition; the goal does not mention it, so the
      [ true  ↦ (suc r.0 , x ∷ r.1)          -- motive need not be written (§2.3, rule 2)
      | false ↦ r ] ]

vlast {ℓ} : {A : Type ℓ} {n : ℕ} → Vec A (suc n) → A
vlast {A} (x ∷ xs) = go x xs  where  -- go is lifted to a top-level definition of its own over the clause's
  go : {k : ℕ} → A → Vec A k → A     --   variables that it needs, vlast.@where.go (§2.1); the call  go y ys  IS a hypothesis (§2.3);
  go x []       = x                  --   {A} binds the signature's implicit by name so the where block can use it.
  go x (y ∷ ys) = go y ys            --   (Agda's direct  vlast (x ∷ y ∷ ys) = vlast (y ∷ ys)  is accepted too: the
                                     --   call is the outer match's hypothesis for its field, one constructor deep,
                                     --   §2.3 — as built.)
```

### 1.4 Higher inductive types — the circle and the set quotient

```
data S¹ : Type 0 where
  base : S¹
  loop : (i : 𝕀) → S¹ [ i = 0 ↦ base | i = 1 ↦ base ]   -- a path constructor: its dimensions, then its boundary
                                                        --   as a system; equivalently  loop : base ≡ base  (§1.6)
data ∥◌∥₋₁ {ℓ} (A : Type ℓ) : Type ℓ where                   -- (the prelude has this as
  inc    : A → ∥ A ∥₋₁                                          --   ∥◌∥₁ / ∣◌∣₁ / squash₁, cubical Agda's names;
  squash : (x y : ∥ A ∥₋₁) → x ≡ y                              --   elaborator/s1-pipeline.md §1.4)

infix 7 ◌/◌
data ◌/◌ {ℓ} (A : Type ℓ) (R : A → A → Type ℓ) : Type ℓ where   -- the set quotient: the relation
  cls   : A → A / R                                              --   part (cls, eq) plus hub-and-spokes
  eq    : (a b : A) → R a b → cls a ≡ cls b                       --   truncation over S¹ (hub, spoke)
  hub   : (S¹ → A / R) → A / R
  spoke : (s : S¹) (f : S¹ → A / R) → hub f ≡ f s

loop² : S¹ → S¹
loop² = elim
  [ base   ↦ base
  | loop i ↦ (loop ∙ loop) i ]      -- a path case binds its dimension; the body is checked against
                                    --   S¹ [ i = 0 ↦ base | i = 1 ↦ base ] — loop's boundary read through
                                    --   the base case. No  unfolding ◌∙◌ : the ends of  loop ∙ loop  are read
                                    --   off its type,  base ≡ base
rec_S¹ {ℓ} : {B : Type ℓ} (b : B) (l : b ≡ b) → S¹ → B
rec_S¹ b l = elim [ base ↦ b | loop i ↦ l i ]

mod _ {ℓ} {A B : Type ℓ} {R : A → A → Type ℓ} (setB : IsSet B) where   -- an anonymous parametrized block (Q2)

  -- the everyday recursor into a set takes two methods; this is its definition, with the hub and spoke
  -- cases discharged by library definitions written once (rec_hub, and rec_spoke by S¹-elimination using setB):
  rec_quot : (f : A → B) → ((a b : A) → R a b → f a ≡ f b) → A / R → B
  rec_quot f resp = elim
    [ cls a              ↦ f a
    | eq a b r i         ↦ resp a b r i          -- against  B [ i = 0 ↦ f a | i = 1 ↦ f b ]
    | hub (g → gᴮ)       ↦ rec_hub (A / R) setB g gᴮ   -- g : S¹ → A / R;  gᴮ : S¹ → B  is its (infinitary) hypothesis
    | spoke s (g → gᴮ) i ↦ rec_spoke (A / R) setB s g gᴮ i ]   -- against  B [ i = 0 ↦ rec_hub (A / R) setB g gᴮ | i = 1 ↦ gᴮ s ]

  -- rec_hub T setB g gᴮ = gᴮ base,   rec_spoke T setB s g gᴮ : rec_hub T setB g gᴮ ≡ gᴮ s   (library: lib/src/HubSpoke.antt;
  --                                     std.Quot has this type as Quot R, with mk for cls and lift for rec_quot)
```

### 1.5 Records (nominal), record types with no name, and Σ-types by `×`

```
record Monoid {ℓ} (A : Type ℓ) : Type ℓ where    -- nominal; fields directly under where; non-recursive
  infixl 7 ◌·◌                                  -- a fixity among the fields, in force for all of them (and for names an `open` brings in)
  ε     : A
  ◌·◌   : A → A → A
  assoc : (x y z : A) → (x · y) · z ≡ x · (y · z)
  idl   : (x : A) → ε · x ≡ x
  idr   : (x : A) → x · ε ≡ x

+_monoid : Monoid ℕ
unfolding ◌+◌                                   -- for idl, whose  refl  is checked against  zero + x ≡ x
+_monoid = record { ε = zero ; ◌·◌ = ◌+◌ ; assoc = +_assoc ; idl = λ x. refl ; idr = +_idr }

mconcat {ℓ} : {A : Type ℓ} → Monoid A → List A → A
mconcat M = elim [ [] ↦ M.ε | x ∷ (xs → r) ↦ M.◌·◌ x r ]   -- the projection  M.ε ; a projected
                                                               --   operator is used prefix (no  x M.· r)

mod _ {ℓ} {A : Type ℓ} (M : Monoid A) where  -- open: the listed fields of the VALUE M as names of this
  open M use ◌·◌, ε as unit  --   block — ◌·◌ infixl 7 as the record body declared, ε renamed —, each use

  msquare : A → A  --   the projection from M:  x · x · unit  is exactly
  msquare x = x · x · unit  --   M.◌·◌ (M.◌·◌ x x) M.ε; the list is mandatory (no glob)

record Iso {ℓ} (A B : Type ℓ) : Type ℓ where
  fun  : A → B
  inv  : B → A
  rinv : (b : B) → fun (inv b) ≡ b
  linv : (a : A) → inv (fun a) ≡ a

not : Bool → Bool
not = elim [ true ↦ false | false ↦ true ]

not-not : (b : Bool) → not (not b) ≡ b
unfolding not
not-not = elim [ true ↦ refl | false ↦ refl ]

not_iso : Iso Bool Bool
not_iso = record { fun = not ; inv = not ; rinv = not-not ; linv = not-not }

iso_comp {ℓ} : {A B C : Type ℓ} → Iso A B → Iso B C → Iso A C
iso_comp f g = record
  { fun  = λ a. g.fun (f.fun a)
  ; inv  = λ c. f.inv (g.inv c)
  ; rinv = λ c. ap g.fun (f.rinv (g.inv c)) ∙ g.rinv c
  ; linv = λ a. ap f.inv (g.linv (f.fun a)) ∙ f.linv a }

-- Σ-types: built-in binder notation, positional projections .0 .1 .2, flat.
-- The three names below are marked  abbrev  and so unfold everywhere (§2.1). Each only names a Σ-shape, which its
-- users build by tuples and take apart by projections, in signatures too (center's has  e.0), where nothing else unfolds.
abbrev Fiber {ℓ} : {A B : Type ℓ} → (A → B) → B → Type ℓ
Fiber {A} f b = (a : A) × f a ≡ b                     -- × parses as infixr 2, looser than ≡

abbrev IsContr {ℓ} : Type ℓ → Type ℓ
IsContr A = (c : A) × ((x : A) → x ≡ c)           -- contraction toward the center, as the kernel's universe.md

infix 1 ◌≃◌
abbrev ◌≃◌ {ℓ} : Type ℓ → Type ℓ → Type ℓ
A ≃ B = (f : A → B) × ((b : B) → IsContr (Fiber f b))   -- the shape the kernel expects of a V type's equivalence
                                                  -- (lib/src/Equiv.antt states Fiber, ◌≃◌ and Iso over TWO levels,
                                                  --  landing at ℓ ⊔ ℓ' as cubical Agda's do; this is their
                                                  --  one-level instance, which is all a V type takes)

fwd {ℓ} : {A B : Type ℓ} → A ≃ B → A → B
fwd e = e.0                                      -- never by binder name: (a : A) × B a  and  (x : A) × B x  are
                                                  --   the same type
center {ℓ} : {A B : Type ℓ} → (e : A ≃ B) → (b : B) → Fiber e.0 b
center e b = (e.1 b).0                            -- a projection binds tighter than application

swap {ℓ} : {A B : Type ℓ} → A × B → B × A
swap (a , b) = (b , a)                            -- tuple literal; tuple patterns are irrefutable (η), not a match

triple : ℕ × ℕ × ℕ                                -- ONE flat three-field type: p.2 exists, p.1.1 does not;
triple = (zero , zero , suc zero)                 --   ℕ × (ℕ × ℕ) is the nested pair — equivalent, different type

-- iso_to_equiv {ℓ} : {A B : Type ℓ} → Iso A B → A ≃ B     library (the usual proof); where it unfolds,  (iso_to_equiv i).0 = i.fun
```

### 1.6 Cubical proofs, with the spelling crib

```
-- the crib (Cartesian: no ~ ∧ ∨ on 𝕀; coe/hcom take two endpoints; V rather than Glue)
𝕀   0   1                                   -- the interval and its endpoints          (cubical Agda: I, i0, i1)
i = 0    i = j    φ ∧ ψ    φ ∨ ψ    ∀ i. φ   -- cofibrations; a variable for one is bound as (φ : 𝔽)
(i j : 𝕀) → A [ i = 0 ↦ a | j = 1 ↦ b ]    -- extension type: paths, squares, cubes with any partial boundary
(i : 𝕀) → A [ ]                             -- …with no boundary: the TYPE of lines in A (abstraction and application as for paths)
(i : 𝕀) → A                                 -- a function from the interval: a pretype (fine as the type of a definition or an argument; in no universe, no coe or hcom, no record or data field)
[ φ ] → A                                   -- partial elements (brackets free-standing) (Partial, PartialP; the proof is never named — a λ at this type binds A's first argument, and so does a name on a clause's left; such a function's clause takes names alone, and matches in its body (matches §3.8); in a call nothing is written for it)
[ i = 0 ↦ a | i = 1 ↦ b ]                   -- a system                                 (λ { (i = i0) → a ; … })
[ ]                                         -- the empty system: what stands, as a term or a type, for whatever is written under faces or hypotheses that can never hold together (kernel/cubical.md "Dead positions")
A [ φ ↦ u ]      in_s a      out_s t         -- cubical subtype; antt inserts in_s and out_s, a text cannot write them   (inS, outS)
λ i. e     p i                              -- the ordinary λ and application serve for paths too (§2.4)
coe r s (i. A) a                            -- coercion along i.A from r to s           (transp, endpoints only)
fcoe r s (i. X p e) a    tcoe r s (i. X p) a -- what coe computes to at a data type X with indices: between the indices e, and along the parameters p. antt prints them; one rarely writes them
hcom r s a [ φ ↦ j. u ]                     -- composition: cap first, each face binds its j   (hcomp)
com r s (i. A) a [ φ ↦ j. u ]               -- heterogeneous composition
V r A B e      vin r a b      vproj r v e   -- univalence                              (Glue, glue, unglue)
hcom r s A [ φ ↦ j. B ]                     -- …at cap A : Type ℓ this IS a type (composition in the universe), and may be written where a type is
([ φ ↦ u ], a)      cap v                   -- …its elements: a pair of the sides and the cap, checked against that type; cap is a name of Prim, not a keyword
rw L t         rw⁻¹ L t                    -- rewrite the goal along the equations of L, found arguments and motives (§2.5)     (subst with the motive written; Lean's rw)
rw L at h                                  -- h at its type rewritten along the equations of L (§2.5)     (Lean's rw … at h)
simp L t       simp L at h                 -- the same by all the equations of L together, anywhere, until none applies (§2.5)     (Lean's simp only […])
search L       search L depth 7 fits 2000 parts 0  -- a proof by the lemmas of L applied backward; after the list, options: a word and a numeral
omega only L   grind only L   search only L       -- by the goal, what it binds, and L: the hypotheses are kept out (§2.5)     (Mathlib's linarith only […])

-- library definitions, not keywords. The first two are marked  abbrev  and so unfold everywhere (§2.1): a signature
-- that applies a path, a path constructor's type and every  λ i. …  checked against  a ≡ b  have to see the extension type.
-- The others are abstract here (lib/ marks more of them  abbrev ). Their ends still compute, because their types state them:  (p ∙ q) 0  is  a.
abbrev PathP {ℓ} : (A : 𝕀 → Type ℓ) → A 0 → A 1 → Type ℓ
PathP A a b = (i : 𝕀) → A i [ i = 0 ↦ a | i = 1 ↦ b ]

infix 4 ◌≡◌
abbrev ◌≡◌ {ℓ} : {A : Type ℓ} → A → A → Type ℓ
◌≡◌ {A = A} a b = PathP (λ _. A) a b         -- an implicit given by name; a path constructor's  base ≡ base
                                             --   is literally (i : 𝕀) → S¹ [ i = 0 ↦ base | i = 1 ↦ base ]
refl {ℓ} : {A : Type ℓ} {a : A} → a ≡ a
refl {a = a} = λ i. a

ap {ℓ ℓ'} : {A : Type ℓ} {B : Type ℓ'} (f : A → B) {x y : A} → x ≡ y → f x ≡ f y
ap f p = λ i. f (p i)

fun_ext {ℓ ℓ'} : {A : Type ℓ} {B : A → Type ℓ'} {f g : (x : A) → B x} → ((x : A) → f x ≡ g x) → f ≡ g
fun_ext h = λ i x. h x i            -- f, g are inferable: they occur as  f x  (a pattern) in h's type

sym {ℓ} : {A : Type ℓ} {a b : A} → a ≡ b → b ≡ a
sym {a = a} p = λ i. hcom 0 1 a [ i = 0 ↦ j. p j | i = 1 ↦ j. a ]     -- by composition: cap a, faces p and a

sym' {ℓ} : {A : Type ℓ} {a b : A} → a ≡ b → b ≡ a
sym' {a = a} p = coe 0 1 (i. p i ≡ a) refl                             -- by coercion of refl along i. (p i ≡ a)

infixr 30 ◌∙◌
◌∙◌ {ℓ} : {A : Type ℓ} {a b c : A} → a ≡ b → b ≡ c → a ≡ c
◌∙◌ {a = a} p q = λ i. hcom 0 1 (p i) [ i = 0 ↦ j. a | i = 1 ↦ j. q j ]

transport {ℓ} : {A B : Type ℓ} → A ≡ B → A → B        -- this ≡ is at Type ℓ, so it lives in Type (ℓ + 1)
transport p a = coe 0 1 (i. p i) a

ua {ℓ} : {A B : Type ℓ} → A ≃ B → A ≡ B
ua {A = A} {B = B} e = λ i. V i A B e

not_by_transport : transport (ua (iso_to_equiv not_iso)) true ≡ false
unfolding transport ua iso_to_equiv not_iso not        -- the abstract definitions that the computation below goes through
not_by_transport = refl
  -- definitional HERE: coe 0 1 (ua e) a computes to coe 0 1 (_. B) (e.0 a) (the kernel adopts redtt's filler for
  -- coe at V, universe.md), coe at the closed data type Bool is the identity, and (iso_to_equiv not_iso).0 true is
  -- not true, i.e. false. At a general B only the PATH  ua-β e a : transport (ua e) a ≡ e.0 a,
  -- ua-β e a = λ i. coe i 1 (_. B) (e.0 a), under  unfolding transport ua , is available — as in redtt (cool/ua-beta.red)
  -- and cubical Agda.
```

## 2. The rules that need words

### 2.1 Lexical structure, layout, files

- **Unicode only, one spelling per token**: `→ λ × ≡ ↦ ⊔ 𝕀`; no `->`, `\`, `forall`. `=` defines, `:` types, `.` ends a λ's binders (`λ x y. t`).
- **Names and mixfix as in Agda, but for the mark of a place**: a name is any run of non-space characters other than `( ) { } ⦃ ⦄ . ; , @ " « »` (a character that cannot be seen, or that is laid out from right to left, is an error anywhere in a file: elaborator §2.1); `◌` marks argument places (`◌+◌`, `if◌then◌else◌`, `[[◌]]`; a `_` in a name marks nothing, so `max_len` is a plain name), and as in Agda each part between them must itself be a name — `◌in◌`, `◌↦◌` or `x◌1`, with a reserved word or a numeral as a part, is refused at that part (elaborator §2.1); `infixl 6 ◌+◌` / `infixr` / `infix` declare fixity, and — a sanded edge — using an operator with no fixity declaration in scope is an error, unless its name neither begins nor ends with `◌`, as `[[◌]]`. `[` and `]` are name characters (so `[[◌]]` and the constructor `[]` are names); the brackets of systems, `elim` and lists are the *free-standing* tokens `[` `|` `]`, which is why the examples space them (Q8). `[ a, b ]` is `a ∷ b ∷ []`, in terms and patterns, by the `◌∷◌` and `[]` in scope (elaborator §2.3). A section is the operator's name less the outer `◌`s that it fills, and leaves the others open, `(x +◌)` or `(◌+ x)`. An escaped reserved word is a name, `«in»` (not `deriving`, `_` or `?`), and so is an escaped number, `«0»` (`primer-language.md` §4.1). Hover and go-to-definition work from any part of a mixfix application (tooling.md).
- **Layout is Agda's offside rule**: `where`, `data … where`, `record … where`, `mutual` and `do` open blocks; no brace-and-semicolon alternative, but that a `;` may part two statements of a `do` block.
  `elim [ … | … ]` cases may share a line.
  Comments `--` and `{- -}`.
  No pragmas, no options: `{-# … #-}` is a comment.
- **Separators, the OCaml convention**: `|` separates the cases of an `elim` and the faces of a system, with an optional *leading* `|` before the first; `;` separates record fields — and `,` tuple components, a list's items, the items of a `from` line's list and those of `open`'s — with an optional *trailing* separator after the last. The formatter (100 columns; elaborator §7.5) writes the optional separator in the multi-line form, so that every line has the same shape (`| pat ↦ body`, `field = e;`) with the closing bracket on its own line and appending or reordering is a one-line diff (a `from` or `open` list and a tuple of bare names are filled, several names to a line), and omits it on one line (`elim [ zero ↦ zero | suc n ↦ n ]`, `record { ε = zero; assoc = +_assoc }`). Considered and not made the default: `elim` and `record` as layout keywords like Agda's `λ where` (no brackets or separators in the multi-line form), because that puts the offside rule inside expressions. §1's examples are not yet in the formatter's layout.
- **`do`** (elaborator §2.2 (5), §2.3) opens a block of statements and is sugar for whatever `◌>>=◌` and `◌>>◌` are in scope where the block stands, at whatever types they have; a `⦃x⦄` of theirs is looked up as at any use.
  `x ← e` then REST is `◌>>=◌ e (λ x. REST)`, with `x` one binder of a λ; `e` then REST is `◌>>◌ e REST`; `let x = e` then REST is `let x = e in REST`; the last statement is an expression and stands for itself.
  Nothing is inserted and no constructor is matched.
  The block ends at a line left of its statements, at the closer or a `,` `|` of the bracket around it, or at a `where`, `in` or `=` that begins a line at its column.
  A `;` stands between two statements of the innermost open block, as a new line at its column does, so a block may stand on one line, `do v ← f x ; claim v`, and an inner block there takes the rest; only directly in the braces of `record { … }` or `record r { … }` is the `;` the record's, and ends the block (elaborator §2.2 (6)).
  `←` stays a name everywhere but at the top level of a statement, and in `(← t)`, alone in its bracket, which is refused as an action where `←` is also a name in scope.
  **A nested action** `(← t)` in a statement stands for what `t` gives (Lean 4's): `f (← t)` is `x ← t` just before that statement, and then `f x`. The actions of a statement run before it, from left to right, one inside another first, whatever the statement then does with them. An action is lifted out of applications and operators, brackets, tuples, lists, implicit arguments, a record's values, both sides of `A → B` and `A × B`, and the scrutinee of an `elim`. So nothing guards it: in `P → f (← t)` it runs whether or not `P` holds. Anywhere else it is refused: under anything that binds or assumes (a `λ`, a `let … in`, a binder `(x : A) →` or `(x : A) ×`, a case, a line, a face), as another keyword's argument, in a tactic's call, in a pattern, outside a `do`. There write `x ← t` as a statement, or a `do` block. *What AnTT refuses and Lean lifts*: Lean names the binders that refuse (`fun`, a `match` alternative, `let rec`, a `let` that takes arguments) and lifts through everything else. AnTT also refuses under the binder of `(x : A) → B` or `(x : A) × B`, where Lean lifts in silence over `∀ x,` and `(x : A) →`; under a face, a tube, a line or `unfold … in`, which Lean has not; as the argument of a keyword other than `elim` (`coe`, `hcom`, `com`), or of `V`, `vin` or `vproj`; in the type of a `let` statement or of a binder; in a hole; in a tactic's call. *The other way round*: Lean refuses an action in a branch of a pure `if`; AnTT has no `if`, and a user's `if◌then◌else◌` is an operator like any other, which is lifted through. As a tactic's list, `rw (← e) t`, the form keeps its meaning: the equation backward.
  An error in what the sugar makes is reported at its statement.
- **A λ, a `let`, an `unfold … in` or a `do` block may end an application or an operator sequence** without parentheses, reaching as far right as it can (elaborator §2.3): `m >>= λ a. f a >>= λ b. g a b`, `after λ r. e`, `coe 0 1 (i. A) λ x. e`. As any other argument it is parenthesized, `map (λ x. x) xs`, also in an operator's inner place, `if (λ n. n) then a else b`. There a `do` block needs none if the operator's next part begins a line left of its statements and right of those of a block around it.
- **Numerals** (Q1 below is superseded): a numeral at term level is checked, never synthesized, and means what the type expected says: that many successors of zero (700,000 at most, and near that bound the stack can end first) at a data type shaped like the natural numbers, a native extension's literal at the type bound to it (`docs/elaborator/s4-bidirectional-rules.md` §4.5). The one other literal is a **quoted text** `"…"`, read likewise at the type expected: a native extension's literal at `Prim.Native.String`'s `String`, or, for one character, at `Prim.Native.Char`'s `Char`, and refused anywhere else; it ends on its line, and its escapes are Rust's, but for the backslash before a line break (elaborator §2.1). Numerals also occur in `Type 0`, level expressions, the endpoints `0 1` and projections `.0 .1`. A numeral is written in decimal, or as in Rust as a byte, `b'a'`, or in hexadecimal, octal or binary, `0x1f`, `0o37`, `0b1_1111`, with one `_` between two digits where that helps, `1_000` (elaborator §2.1).
- **Files and modules, the minimum** (the whole account is docs/packaging.md §1, and libraries and the project file are its §2). Visibility is Rust's: things are private to a module and all the modules below that module by default and you can write `pub` to make them public.
  A library's root module is `src/Lib.antt` and is named as the library. Every other file is a module only because its parent's header says so: "Have `mod` and `pub mod` in the parent, like in Rust".
  A file begins with its header, the `use` and `mod` lines and perhaps its own `mod … where` line, which stand above its first declaration; below it stand only `use` lines that apply a module, or stand in a named block or begin at one, and `from` lines in `mod _`.
  `mod X (Γ) where`, with declarations indented below it, is a section whose names are written behind `X` from its end on (packaging.md §1.1).
  `from lib.Data.Nat use ℕ, ◌+◌ as ◌⊕◌` brings each name of the list into the module, the second under another name. `from` is a word only where it begins such a line. Lists do not nest, but a name may be a path through modules (`from lib.Data use Nat.ℕ, List.List`).
  `use lib.Data.Nat` brings the one name `Nat`, through which the module's `pub` names are written `Nat.◌+◌`; after `use lib.Data.Nat as N` they are written `N.◌+◌`. A name in a `from` line's list is an item, and a line that begins with `use` names a module.
  `from c.Set.Basic use *`, a glob, brings every `pub` item of a module below the file's own, and the modules that it passes on by `pub use`, but not its `mod` children, and is refused for any other module; what the file names itself covers what a glob brings, but for a `use` line that gives terms.
  There is no `hiding` and no `open` of a MODULE (`open` exists only for a record value and under a record's field, §2.2); nor `self`, `super` or `crate`. A path's first name is read in the scope of the module that writes it, among its `mod` children and the names that its `use` lines bring, and then among the libraries, one's own and the declared dependencies (each at the path where a host mounts it, if one does), and `Prim`; behind `package.` among these alone (`packaging.md` §1.2). The prelude, the built-in module `Prim`, is open in every file with no line.
  `pub` takes no path and stands in front of a signature, `data`, `record`, `ruleset`, `unfolding K = …`, a record's field and the `open` line under it (§2.2), `mod`, `use` and `from`; on the last two it passes a name on to whoever can name this module.
  A data type's constructors are as public as the type; a record's fields are marked one by one (§2.2).
  A constructor can also be written behind the name of its data type, `ℕ.zero` or `Nat.ℕ.zero`, in a term and in a pattern, whether or not a `use` line brings it. A definition that is derived for the type, `ℕ.Below`, gives way to a constructor of its name and takes a prime, `W.Below'`.
  A module has one thing under one name, but for constructors of two types that are not of one `mutual` block: a declaration spelled like a name that a `use` or `mod` line names is refused, unless in a `where` block or where both are constructors, which then share the name (not beside a `pub from` line); `as` renames.
  But a name and a module that `use` lines bring may share a spelling: after `use Data.List` and `from Data.List use List`, `List A` is the type, `List.nil` its constructor and `List.map` the module's function. Behind the shared name the type's members come first and cover the module's names, which are still written `package.lib.Data.List.x`; a longer path, `List.Sub.f`, goes to the module. So may a definition and a `mod` child of its module.
    Beside these there are anonymous parametrized blocks `mod _ (Γ) where` (§1.4), whose telescope the elaborator prepends to each definition inside (so from inside the block a name that the block declares is written WITHOUT those parameters, at a recursive call too, and from outside with them: `elaborator/s4` §4.12; by its module's whole path it is written with them inside the block too) — the same lifting a `where` block gets (each `where` definition becomes a top-level definition of its own over those of the clause's variables that it needs, which no text can name and which is printed as `f.@where.go`). A header line `mod M {ℓ} (Γ) where` in `M.antt`, with no indented body, makes the whole file such a block, and `from M {ℓ} t̄ use f` applies such a module, while `from M .. use f` gives the file the parameters of `M` (docs/packaging.md §1.1). Nothing else of Agda's module system (Q2).
- **Unfolding** (the rules are `elaborator/s4` §4.14): a definition is abstract unless it is marked. After `f : A` and its clauses `f x` is stuck, in the rest of `f`'s own file too, and two calls are equal when their arguments are. A declaration that needs the clauses says `unfolding f g …` on a line of its own, directly under its signature. Its body is then read with those definitions unfolded. Its signature is read with nothing unfolded, whatever the line says. `unfold f g … in e` (`elaborator/s4` §4.15) is the expression `e` read with those definitions unfolded, wherever a type is expected for it, in a signature too, but not in a block's parameters, nor round a recursive call whose smaller argument names a variable bound inside it or fits only there (`elaborator/s4` R4.15.2a); it reaches as far right as a `let`'s body, and it equals `e` only where they unfold. What is so defined equals its own body only where `f` unfolds, and to unfold a definition is to unfold what its own line names. `abbrev f : A` unfolds everywhere: it is for what a signature has to compute with (`◌≡◌`, `PathP`, a type-valued function). On a line its name is idle, since it unfolds already, and a note says that it can go. An abbreviation that has an `unfolding` line of its own unfolds only where all that its line names does, so to name it on a line does something. `unfoldable pub f : A` lets whoever can name `f` unfold it; without `unfoldable` only `f`'s module and the modules below it may, and where `pub from M use f` passes `f` on, that line begins `unfoldable pub`, or those who get `f` through it cannot unfold it. The marks stand in the order `pattern unfoldable abbrev pub`, or `axiom pub` (§2.2); `instance` stands before them all, and not with `pattern`. On a `mutual` block of functions `unfoldable` and `abbrev` stand on the block and the line stands first inside it. A line first in a `mod _` block is added to the line of each definition inside that is no `abbrev`. A `data`, a `record` and what they generate take neither of those two and compute everywhere. A `where`-bound function takes no mark but `instance`, and unfolds what its enclosing definition unfolds. After Gratzer, Sterling, Angiuli, Coquand and Birkedal, "Controlling unfolding in type theory", whose default this is.
- **Imported syntax**: `from Host.code use syntax ⟦◌⟧, function` brings, beside ordinary names, a pair of delimiters that encloses text of ANOTHER language: `lemma : P ⟦len⟧ ⟦*src⟧`. The module is supplied by a plug-in of the program that embeds AnTT, which also builds the term that each use stands for (elaborated and kernel-checked like written text) and formats its body. Three rules: the item marked `syntax` stands in the list of a `from` line, so in the file's header; the pair is no term (`map ⟦◌⟧ xs` is refused); a body ends at the closer that the plug-in says: unless it says otherwise at the matching one, the pair counted wherever it stands. From the opener to that closer the text is the plug-in's: nothing there is a comment or a quoted text of AnTT's, so `--`, `{-` and `"` are the other language's to use. `syntax ⟦◌⟧ as ⟪◌⟫` picks other delimiters. A word may stand before the pair, and the pair may then be brackets of AnTT's: `from R use syntax quote {◌}` brings `quote { … }`. (But `quote {-x}` is refused: `{-` is one token, which opens a comment, so no `{` stands there. So too `{!`. `quote { -x }` is fine.) In a file that brings it in, nothing else is called `quote`, escaped or not; `M.quote` and `r.quote` pass. The brackets and the word are special only in a file that marks them. Plain `antt` has no plug-in and refuses such a file at the `use` line, `antt fmt` included.

### 2.2 Declarations

- A definition is a mandatory signature then `f = e` or clauses. **Level parameters**, each perhaps with a lower bound (`{h ≥ 1}`, `{ℓ (h ≥ ℓ + 1)}`: elaborator §4.11), are the brace group right after the name, before the colon — `id {ℓ} : …`, `map {ℓ ℓ'} : {A : Type ℓ} … → …` as in every example of §1, the same place `data`, `record` and `mod _` take theirs (`List {ℓ} (A : Type ℓ)`) and the core text format's spelling; they are schematic parameters of the declaration, not binders of the type — instantiated positionally when needed, all or none and with commas, `id {1}`, `map {0, 1}` — not Agda's `∀ {ℓ} →`, because the kernel has no `Level` type to bind (levels are prenex and schematic); levels are otherwise solved by equations, and what a `data` or `record` holds decides its `Type _`. `Type ℓ`, `ℓ + 1`, `ℓ ⊔ ℓ'`; no bare `Type`, no `Setω`.
- **`axiom f : T`** (*a hole not intended to be filled in*) declares a name with a type and no definition. The type is checked as any signature is; it stands on its own, so a hole or an undetermined `_` in it makes no axiom; and it lies in some `Type ℓ` (a pretype is refused). Nothing unfolds the name: `f x` is stuck everywhere, two calls are equal when their arguments are, and to whoever uses it an axiom is an abstract definition that nobody can unfold. In its own module and those below it, its name on an `unfolding` line or in an `unfold … in` is idle and draws a note; elsewhere it is refused there, as an abstract definition's is. In a list of `rw` or `simp` (§2.5) an axiom that states an equation is a lemma; one that is a function and states none has no calls to open, and serves only to prove a side condition. The word is a mark and stands where `abbrev` would, `axiom pub f {ℓ} : T`; it goes with neither `abbrev` nor `unfoldable`, and the signature takes no clauses and no `unfolding` line. The word is reserved: a text that used it as a name writes `«axiom»`, which is the same name. An axiom stands at a file's top level or in a `mod _` block, whose parameters then lead its type; not in a `mutual` block, a `where` block, a `data` or a `record`. An axiom is not proved. Its status is `axiom`. A check of something that declares one or rests on one says at best `accepted:with-axioms`, never `accepted`, and `antt check` and `antt report` list those axioms, from the cache too. An imported module's axiom on which nothing that was checked rests does not count. The project file or a flag must name the axioms that do count, or the check is refused. What only a few declarations assume is better taken as a parameter, `mod _ (h : A) where`. Excluded middle and choice are the built-in axioms `Prim.Axiom.lem` and `Prim.Axiom.ac`.
- `data`: parameters left of the colon are uniform; everything right of it is an index (the kernel has no non-uniform parameters, so Agda's distinction is enforced, not inferred). Either may be implicit or an instance argument. Constructor types are ordinary Π-types that must fit the signature grammar — a field's type either does not mention the types being declared, or is `X ē` / `(ȳ : B̄) → X ē` with `B̄` free of them; anything else is the front end's `NotStrictlyPositive` or `NotASignature` error naming the position (there is no positivity checker to outwit). In particular a *nested* occurrence, the type being declared inside another type former as in `node : A → List (Rose A) → Rose A`, is refused (`kernel/signatures.md` R5), with a kind of its own, `NestedRecursion`: such an occurrence may well be strictly positive, and what AnTT lacks is a form for it. When that type former is itself a data type, as `List` is, the way to write it is to declare the collection as a second `data` declaration in one `mutual` block with the type (laid out as §1.1's `Even`/`Odd`, both with the same parameters and universe): `Forest A` with constructors `fnil : Forest A` and `fcons : Rose A → Forest A → Forest A`, and `node : A → Forest A → Rose A` (Kovács's own way round: thesis §4.1, p. 46). After the block `List (Rose A)` is an ordinary type, so the conversions `Forest A → List (Rose A)` and back are clause functions the user writes, their round trips proved by induction; `Forest A` is equivalent to `List (Rose A)`, not judgmentally equal, so a list lemma is restated for `Forest` or carried across by the conversion. Only a collection of the types being declared needs this: a list of a type declared earlier (`List ℕ`) is an ordinary field. A pair or a record around the type, as in `one : A × Tree A → Tree A`, needs no second declaration: give the constructor one field per component, `one : A → Tree A → Tree A`; a function that takes the pair or the record is then an ordinary definition after it (`one' p = one p.0 p.1`). A parameter applied to the type, as in `inn : F (Mu F) → Mu F`, has no rewrite of either kind: whether the occurrence is strictly positive depends on `F`. A path constructor lists its dimensions and a boundary system on its target (§1.4), i.e. its type ends in an extension type — several dimensions allowed, faces over them whose left side is one equation (both endpoints, one side, a diagonal, `[ ]` for none; no compound face), each face a recursive field or an earlier constructor over its fields and, if it has dimensions, its dimension terms (the torus: `surf : (i j : 𝕀) → T² [ i = 0 ↦ q j | i = 1 ↦ q j | j = 0 ↦ p i | j = 1 ↦ p i ]`), or an `hcom` of such terms (RP²'s `square`, whose far side `sym line` is written out as `hcom 0 1 point [ i = 0 ↦ k. line k | i = 1 ↦ k. point ]` — a face is a term of the kernel's closed boundary grammar, `kernel/hits.md`, and an applied definition is refused there, with the composite to write; faces that unfold definitions are not offered, and nobody has asked for them), or a `λ` over an infinitary field's arguments around such a term, or, between indices of a family, an `fcoe` along the family around one; for one dimension with both endpoints, `x ≡ y` there is the same type (at an indexed family write the family: `Path (F n) x y`). Constructors may be used unapplied (`loop ∙ loop`, `map (x ∷◌)`): the elaborator η-expands them over every field from the first missing one on, implicit ones too, a path constructor to `λ j. loop j` checked against an extension type whose endpoints come from the goal; its arguments cannot depend on `j` or on a missing field, and with one dimension it has just its declared faces. Overloaded constructor names resolve by the type checked against. `mutual` groups data declarations into one kernel signature and clause-defined functions into one tupled recursion (§2.3).
- `record` (nominal, non-recursive): parameters, fields (possibly none — the empty record is a unit type with η), later fields may mention earlier ones, η definitional; a field's label is a name or a numeral, `pub 0 : N`, as Rust's tuple struct numbers its fields (`v.0` projects it; a later field mentions it in marks, `ok : P «0»`; any field's line may give the later fields a name for it in place of its label, `pub 0 as a : N`; where the labels are just `0`, `1`, …, two or more, a tuple `(a , b)` is a value too, being sugar for `record { 0 = a ; 1 = b }`, but a tuple pattern does not take it apart); construction only by `record { f = e ; … }`, but for that tuple, and from another value by Agda's `record r { f = e }`, where a label gives the field that `r.label` reads, so that `record r { f.g = e }` is `record r { f = record r.f { g = e } }`; projection `r.f` behind a value's name and `(g x).f` behind a term in parentheses or a use of a plug-in's syntax, one atom: `h r.f` is `h (r.f)`; `Monoid.ε` (no space, behind the record's name: a qualified name) is the projection *function*. A path ends at its first value: `M.d.f` is `(M.d).f`, but where `M` has a module `d` it is that module's `f`. A field is private unless it is marked, `pub f : T`, as in a Rust struct. Outside the record's module and the modules below it a private field cannot be projected, opened or named, and `record { … }` can neither make a value of a record that has one nor, as a pattern with no `..`, take one apart. No `constructor` keyword, no copatterns (Q3). **`open`** for one record VALUE: `open t use f, g as h, k.{x, y}` — `t` any term whose type can be inferred and is a record type (`M`, `𝓜.is_monoid`, `MonoidOps-of ◌*◌ 𝟙`), the list mandatory and non-empty (there is no glob open, no `hiding`), a group `k.{x, y}` naming fields of `t.k`, and `k.x` one — brings the listed fields of THAT value into scope as block-scoped names, each carrying the fixity the record's body declared for the field (also under `as`) unless the block declares one for the name itself: a use of an opened name is the projection from the opened value (`x · y` under `open M use ◌·◌` is exactly `M.◌·◌ x y`, so the operator is written infix with the body's fixity where the written projection is prefix only); no kernel or typing rule changes — the check the `open` itself makes is that `t` elaborates, under the block's parameters, to a value of a record type that has the fields (so a wrong or misspelled value is reported at the `open`, used or not, under its first item's name; where the `open` makes a definition of a term, what the elaborator refuses of it is reported under that definition's name, and what the scope checker refuses, a misspelled name say, under the first item's); each use is then checked as the application it is. Where `t` is more than a variable or a definition with `.f` projections (a name that an earlier `open` brought counts as more), the `open` itself makes the definition that one would otherwise write by hand: `t` is scoped and elaborated ONCE, where the `open` stands, before the `open`'s own names are bound, and is admitted as a private definition that unfolds everywhere, closed over the block's parameters, under a name that no text can write (`◌·◌.@generated`, after the first opened name). A use of an opened name is the projection from that definition. So whatever is bound later under the spelling of a name of `t` (a clause's variable, a `λ`'s, a `let`'s, a `where` function) does not capture it. An implicit argument or a blank `_` that `t` leaves undetermined is refused at the `open` (not so for a name, or a name with projections, outside a `where` block: there each use solves such an implicit anew, a known fault), and so is an instance argument left out where `t` is a name, or a name with projections; a hole cannot stand in `t` (a `Parse` error). `t`'s type is inferred: a record literal or a bare `λ` is `CannotInfer`, and is named in a definition first. Opened names must be fresh as a declaration at that point would be, with the one exception named below (in the block, and from a `mod _` body also in the blocks its declarations join — so an opened name never hides a constructor or definition further out in the file (in a `where` block it may, as a function of the block may), while it may hide a name of the prelude and, as a declaration may not, one that a `use` line brought; a clash is an error, resolved with `as`), may not be spelled like a variable in scope there (it would hide them everywhere below), are shadowed by later binders as any name is, take effect from where the `open` stands (above it, in its block, a name so spelled is refused, unless a binder or a nearer block has it, and but for a record's body), leave with the block (a `mod _` body's opened names do not join the enclosing block with its definitions) and are no names of the module, so no other module can name them; `open` stands among the declarations at the top level of a file and inside `mod _` bodies, and in a `where` block, where the value is typed under the clause's patterns before the text below the line is parsed, a name from an earlier `open` counts as its projection, and any other term is made a function of the block; not in a `mutual` block; and it takes no `pub`. An `open` that is refused is reported once, and what uses its names below is skipped; a name that was refused for a clash keeps its other meaning there. §1.5 shows it. Underneath this is the kernel entry `add_record` beside `add_data` — the existing telescope rules plus a name with its own identity.
  **`open` under a field**: `open p use *` or `pub open p use *` stands directly under a field `p`, whose type computes to a declared record where the record is declared. Where the record of `c` has no field `x`, `c.x` is `c.p.x`, and so on down; the kernel gets the long path. That holds in the record's module and the modules below it, and everywhere if the line is `pub`, which asks for a `pub` field. A field that is named like a field further down is refused at the declaration, whoever can see that one; an opened field named like an opened field further down is not, and the nearest is meant. Literals, patterns and `R.x` look through nothing; the list of an `open t use …` and the labels of `record t { x = e }` do, as `t.x` does. Several fields may be opened; two that lead to fields of one name, or to one record that has a field, are refused.
  **What such a line brings**: in the types of the fields below `open p use *`, `x` is `p.x`, an operator with its fixity, unless that would move the reading of a name or of an operator's part that is in scope or bound below, or a line or declaration further down takes the name, so that it is refused here (`packaging.md` §1) (what several `*` bring comes together, as one block's names do); before a dot a module of that name comes first, and `(x).f` is the field's. With a list, `open p use x, y`, the names are bound there, hide what is so named outside the record as a field does, and alone come through, at `c.x` too. `y as z` makes `c.z` mean `c.p.y`, and `k.{a}` makes `c.a` mean `c.p.k.a`; a fixity line of the body may name a listed name, and goes with it.
- **Σ by `×`** (ruled): `(a : A) × (b : B a) × C a b` is one flat structural record type with fields `0, 1, 2` (binder names are surface-only, hence α-equivalence); tuples `(x , y , z)`, projections `p.0`; tuple patterns in λ/`let` binders, clauses and `elim` cases (there beneath the case's constructor only) are irrefutable (the record's η; in binders, sugar for projections, their components names, `_` or tuples — a constructor's name there is refused, since it would only bind a variable, and so in `(x → h)`); in clauses and `elim` cases a tuple's components are patterns in turn — a constructor (or a constructor-spelled name) there is matched, and for generalization and recursive calls the components of an argument count as arguments, so a function on a pair is its curried self (`elaborator/matches/` §8.1 as built). Record types with named fields and no name are the next item (Q7).
- **A record type with no name**: `record { x : A ; y : B x }` is a type: the kernel's structural record type with those labels. A later field's type may mention an earlier field by its label. The fields are parted by `;`, and a trailing one is allowed. A value is `record { x = a ; y = b }`, with exactly the type's fields, in any order; `t.x` projects. Two such types are equal if they have the same labels in the same order, with equal types; η is definitional; the level is the greatest of the fields'. `record {}` is the type with no field and also its one value: where a type is read or a universe is expected it is the type, and where nothing is expected it is refused. **`×` is sugar for it** ("`(x : A) × B x` will stay sugar for `record { 0: A, 1: B x }`"): a numeral is a label, in plain digits; `A × B` and `record { 0 : A ; 1 : B }` are one type; a tuple is the value with the labels `0`, `1`, …; `.k` projects by the label `k`. So a tuple, and a tuple pattern, fit no such type with other labels, or with these in another order. A later field mentions one whose label is a numeral in marks: `record { 0 : A ; 1 : B «0» }` is `(x : A) × B x`. `LABEL as NAME : A` parts the label from the name by which the later fields mention the field. A field's type is a type like another: no implicit binder, no `pub`, no fixity line. No type is inferred for a value. **Its pattern**: `record { x = p ; y = q }` stands after a `λ` (bare: `λ record { x = a ; y = b }. e`), before a `←`, in a `let`, and inside a tuple pattern or another such pattern. It names every field, each once, in any order, or it ends in `..`, which is `_` at each field that it does not name (`record { x = p ; .. }`); each part is a name, `_`, a tuple pattern or a record's pattern, and is bound to the projection by its label. It cannot fail. At a type that is not yet known it waits for whatever decides the type, and says nothing of it itself. In a clause and beneath a case's constructor it stands where a tuple pattern may, and its parts are patterns in turn. **A pattern with its type**: after a `λ` and before a `←`, a tuple pattern or a record's pattern may state its type, in parentheses: `λ ((x , y) : A × B). e`, `λ (record { x = a } : T). e`. The type is held to the function's domain as a named binder's is, and may determine it; it stands under none of the pattern's names. **Its `open`** is the one above, `open t use x, y as z`. Such a type declares no fixity, so an opened operator has the fixity that the block declares for the name, if it does. A `×` type's component is opened by its number: `open p use 0, 1 as b` brings `«0»` and `b`. **The pattern at a declared record** goes by the same rules, with two refusals more: where a field of the record is private and cannot be named, the pattern is refused unless its `..` leaves that field out; and at a field that takes implicit arguments only `_` stands, since a name that a pattern binds would take them as explicit ones.
- **Implicit arguments** `{x : A} →` are inferred at each use where the signature determines them — each occurs in pattern position (whole, or by each of its fields) in a later explicit argument's type, the result type or the type of an implicit that occurs so whole, or its type has one value up to η (a record type whose fields, if any, all have such types, or a function into one), found once at the declaration (elaborator §4.11) — and are given explicitly **by name**, `f {A = ℕ}`; in binders and patterns `{n}` puns the name (`sym {a = a} p`, `◌∷◌ {n} x xs`) and is never a level. An **instance argument** `⦃x : A⦄ →` needs nothing to determine it, and is given, matched and bound in its own brackets, `f ⦃x = e⦄`. Left out, it is the one fit in scope: a variable that `⦃ ⦄` binds, or a definition marked `instance` (`instance m : Monoid ℕ`, also in a `where` block; `let instance m = e in t`; from another module, brought by a `use` line). No fit, or two that are not equal, is refused, but at a type with just one value, where it is that value (elaborator §4.11a). No `variable`. `let x : A = e in t` (type optional when `e` synthesizes); holes `?`, `?name` (a name that is not all digits), `{! e !}` do not stop the check of their declaration, and what uses it is checked only under `--allow-holes`; `_` asks for a forced solution, also as a level and where a type is written; `?12 x y` and, as a level, `?ℓ3`, as a goal prints what is not yet decided, are read as `_`. There is no ascription form (Agda has none; a typed `let` or a helper with a signature serves). Which definitions unfold where is §2.1, "Unfolding".

### 2.3 `elim`, clauses, and how the motive is found

Clauses and `elim` expressions are compiled by the compiler of matches. Its rules are `elaborator/matches/`. Its `README.md` has them on a page, each section says what it refuses, and §18.3 has each refusal's code. The kernel has eliminators only, and it checks every term that is emitted.

**Forms.** There are three forms of `elim`:

- `elim [ c p̄ ↦ e | … ]`, as a λ.
- `elim e [ … ]`, on a scrutinee.
- `elim e as P [ … ]`, with the motive given. This form states its own type, `P ē e`, and so may stand where none is expected, as in `(elim n as (λ x. ℕ → ℕ) [ … ]) m`, and AnTT prints an eliminator so.

For a `mutual` family there are two ways to write the motive (matches §12.1):

- ONE motive is the scrutinee's type's. Then the cases are that type's alone, and nothing is computed at the other types of the block.
- There is one motive for each type of the block, in declaration order, `as P Q`. Then there is one case for each constructor of each type, or a catch-all covers it.

A wrong number of motives is the elaborator's to refuse.

A case pattern is a constructor over its explicit fields, in order, a `pattern abbrev` over its arguments, or, after the first case, a name or `_`; an implicit field may be matched by name, `{z = p}`, and an instance field by `⦃z = p⦄` (matches §4.6). Each field is one of the following:

- a variable, not spelled like the function that is being defined (in a clause's patterns too);
- `_`;
- `(x → ih)`, naming the hypothesis of a recursive field of the case's own constructor (for an infinitary field `(h → ihh)`, `ihh : (y : B) → P (h y)`);
- a tuple pattern or a record's pattern;
- a nested constructor pattern or `pattern abbrev` (matches §12.5).

`(x → _)` is read as `x`. With a motive written, `ih` is the kernel's hypothesis. With one motive at a `mutual` family, a name on a field of another type is refused. With no motive written, `ih` stands for this `elim` applied to the field (for an infinitary field, to its value at each argument). With a motive or without, that field is a variable or `_`; without, its type must end in the scrutinee's own type (matches §12.4). A path constructor's dimensions follow its fields (`squash (x → hx) (y → hy) i ↦ …`, matches §4.6). At its faces the case must agree with its neighbors (matches §14). Cases may come in any order.

**The motive.** Write `G` for the goal.

1. *As a λ*, `G` must have the head form `{z̄} → (x : T) → B`, with `T` a data type. The form opens the leading implicits itself, and it is compiled alike wherever it stands. A `⦃y⦄` or a `[ φ ] →` in front of `x` is bound first, outside the form, with the implicits before it. All that is in scope is fixed: nothing in it is solved, split or bound again (matches §12.2). With no expected type, the form is refused.
2. *On a scrutinee* with no motive, `elim e [ … ]` is rule 1 at `T → G`, with `e` for its variable. An implicit argument that comes next in the signature is bound in front of the `elim`, so the cases neither bind nor refine it. The indices of `e`'s type solve fields and refute cases. **The goal is not refined**, however: `G` stands in every case as it stands outside, whether or not it names `e` (matches §12.3). Where the goal must follow `e`, use the λ form, `as`, or clauses. Where `e` is a named variable, that name is out of reach in the cases, but for a recursive call that descends on it where no case names a hypothesis (matches §12.1). Applied at once, `elim e [ … ] h`, the expression has no type to be checked against, so there the motive must be given. Not applied, it needs none where a type is written, if a case decides its level.
3. *With `as P`*, this is the kernel's rule. Every constructor has a case, or a catch-all covers it, and the scrutinee's indices state no equation (matches §12.1).

**Index equations.** Rules 1 and 2, a nested pattern, and every split of a clause tree state an equation for each index. The motive binds the indices, the scrutinee, the equations, and then all that stands after the scrutinee. Nothing before it is bound again (matches §5).

The equations are taken left to right. Each is taken by the first step that applies:

1. a type with one element, or a record at a place that is already opened;
2. conflict or cycle;
3. solution of a constructor's forced field;
4. solution of a variable;
5. injectivity;
6. a record, field by field.

Otherwise the match is refused, and nothing is retried (matches §7), but for a path constructor's equations, which are taken again in front of its dimensions (matches §14.2). A step is never deletion (matches §7.10). A variable is solved by a term over what is declared before it (matches §7.6), and over a later argument only as matches §7.6a allows. Where that is refused, declare the later argument first; where the recursion varies that argument, take the equation as a variable and match `refl` in a helper with no recursion. A case whose equations conflict is impossible and omitted. A case under a stuck equation is refused (matches §12.2).

**Clauses are sugar.** A clause's pattern names no induction hypothesis. `(x → ih)` stands in the cases of an `elim` only; in a clause it is a `Scope` error. A clause writes the recursive call in its body, and a `where`-bound function that needs its result is passed it.

`f p̄₁ = e₁; …` is compiled to a tree of splits. At each node the leftmost open column that qualifies is taken. It is split where every remaining clause has a constructor pattern there, and opened where some clause has a tuple or a record's pattern and the rest such a pattern, a variable or `_` (matches §4.5).

**Catch-all clauses**. Where no place has a constructor in every remaining clause, the first remaining clause's leftmost constructor pattern is taken, and a clause with a name or `_` there goes to every case. The first clause that matches takes a case (matches §4.4). So a catch-all stands for one copy of itself in each case that no clause above it takes; its body is checked in each, and each copy holds by `refl`. A clause that covers no case is refused. So is a catch-all that is spelled like a constructor of the matched type that is hidden or not imported. Any case of an `elim` but the first may be `x ↦ e` or `_ ↦ e`, by the same rule.

There is one order of matching, with no search and no second attempt (matches §4.10). A case that no clause reaches, and that its own equations do not refute, is a missing case. To close it, write the absurd clause `f … y = elim y [ ]` (matches §4.8). After compiling, the kernel is asked that each written clause, or each copy of a catch-all, holds by `refl` (`elaborator/s6-what-the-kernel-is-asked.md`).

**Recursive calls.** The kernel has no recursion, and it checks a body with its own name out of scope. Recursion is therefore a node of its own, placed by the calls' text (matches §11.3).

A call is read by its TEXT against the clause's patterns, and at first no value is read (matches §11.2). At an argument's place:

- the call *descends* if what it writes is, constructor for constructor, a proper part of the pattern through recursive fields;
- it *repeats* if it writes `_` or a hole, leaves an implicit argument out, or writes the pattern again.

Where that refuses the recursion, it is tried again. A blank that unification forces is read as if it were written, unless its value hangs on a variable bound outside the function or on a definition that does not unfold there (matches §11.2a). And a call may write the matched constructor again around its recursive fields' own variables (matches §11.3).

A node stands on a variable at which every call not yet served descends or repeats, and at which one call descends.

- **One constructor deep.** Where the tree splits the node's variable there, and every call that the node serves is one constructor deep, the node is the split itself, with its hypotheses.
- **Deeper.** Otherwise the node goes through the type's course-of-values `Below`. That is derived for a type with no path constructor, if no type of its `mutual` block has one (matches §11.4). So `half (suc (suc n)) = suc (half n)` and `fib` are written as they read.
- **Path constructors.** At a type with a path constructor, only calls one constructor deep are served (matches §11.10).

Nodes nest. In `f x zero = zero ; f zero (suc n) = f zero n ; f (suc m) (suc n) = plus (f m (suc n)) (f (suc m) n)` the inner node is on an earlier column (matches §11, worked example 1).

A node generalizes the earlier arguments from the earliest one that a call varies or that an index names (matches §11.5). A blank does not count as varying its argument, unless it is read as written (above). So a call that varies an argument before all that the node generalizes, and leaves it unwritten, is refused where that reading fails: write the argument (matches §11.5, §11.8).

Two more rules on what counts as a call (matches §11.1):

- A call writes no level arguments, or else the function's own.
- An operator section of the function being defined, such as `(n +◌)`, is a call that leaves its open places out.

Any other occurrence of `f` in its body is refused (`NotStructural`). In `f = elim [ … ]` no call of `f` can descend, so write clauses or name the hypothesis (matches §12.6). The functions of a `mutual` block are compiled together, as one tupled recursion (matches §11.9). So `even`/`odd` on ℕ are written as clauses.

### 2.4 Cubical spellings and the differences from cubical Agda

One λ and one application serve every binder sort: checked against a path, line or extension type `λ i. e` is interval abstraction, against `[ φ ] → A` a partial element — the expected type gives the binder its sort and the core term records it; a separate `⟨i⟩ t`/`p @ i` (cubicaltt's; cooltt, redtt, cctt have one λ) would only help infer unannotated λs, which the elaborator refuses. So a path or a cube is applied like a function, `p i`, `s i j`, `p i x`, and AnTT prints it so (the core text format keeps `e @ r`). The language has no use for the character `@`, and refuses it outside a comment, a quoted text or a byte, `b'@'`. A name that AnTT made holds it, `f.@where.g`, and no text can write one. A name, `@` and a digit with no space between them, `n@1`, is the mark that AnTT prints on a variable which a nearer name of its spelling hides, where it has no other way to write it: it is refused in words of its own. `PathP`, `Path`, `◌≡◌`, `refl`, `transport`, `ua` are library definitions over the one extension-type former (§1.6); the prelude has `Path` too. **Implicit endpoints are determined**: unifying `?a ≡ ?b` against a path type compares the endpoint components under the faces of the path type's *own bound* dimension, which after substituting that dimension is a total constraint in the metavariable's context — a forced solution; the elaborator's "a constraint under a face never solves a metavariable" concerns faces of dimensions in the metavariable's context (elaborator §5.3 has the precise form). A system directly after a term is restriction — `(ī : 𝕀) → A [ sys ]` is always the extension type (any number of dimensions, any faces over them including a diagonal `i = j` or none, `[ ]` — the boundary-less cube, which is the TYPE of lines: `(ī : 𝕀) → A` with no system after it is a pretype (the crib, §1.6), and one passes between the two by a λ; a face may not mention a dimension bound outside the telescope — for that write the cubical subtype under the binder, `(i : 𝕀) → (A [ j = 0 ↦ u ])`), any other `A [ sys ]` the cubical subtype — and standing alone it is a partial element (parenthesize to pass one as an argument); a tube face always binds its dimension, `i = 0 ↦ j. u`, cap before tube; `hcom` is checkable only (its type comes from the goal or a typed `let`; but see the crib, §1.6, for one that stands as a type); `in_s`/`out_s` cannot be written: they are inserted where a subtype meets its base, as a face's proof is where a partial element is used under its face, and neither insertion is reported. **Deliberate differences from cubical Agda:** `0 1` for `i0 i1`; no `~ ∧ ∨`, so `sym` is by `hcom` or `coe`; `coe r s`/`hcom r s` with two endpoints for `transp`/`hcomp` (Agda's `transp` goes `0→1` with a cofibration on which the line is constant); V and `ua e = λ i. V i A B e` for `Glue`; faces `i = 0` rather than `(i = i0)`; systems in `[ … | … ]` rather than pattern λs; path constructors by dimensions-and-boundary or, for one dimension, `≡` (at an indexed family, with the family written).

**`fcoe` and `tcoe`** (the rules: elaborator §4.8). At a data type `X` with indices `coe r s (i. X p e) a` computes to `fcoe r s (i. X p' e') (tcoe r s (i. X p) a)`, and an `fcoe` is a value: so goals and normal forms show the two, and AnTT reads what it shows. Both are reserved words and are written in the shape of `coe`. The line of an `fcoe` is `X` at parameters that do not vary and at its indices. In a path constructor's face an element of the type being declared is moved by `fcoe`: `coe` and `tcoe` are refused around it. The line of a `tcoe` is `X` at its parameters alone, which is no type; the indices of `a`, which the kernel's form carries, are not written: AnTT reads them off the type that it synthesizes for `a`. Where the text of `a` does not fix that type AnTT prints it in a `let`, `tcoe r s (i. X p) (let x : X p[r/i] e = a in x)`.

### 2.5 Tactics: `rw`, `simp`, `search`, `grw`, `cc`, `omega`, `grind`, `grind_qf`, `hlevel`, `assumption`, `reify`, `first_of`

A tactic is an item of a module that stands for code of the elaborator. Its name is followed by the atoms of one of its shapes, a fixed number for each (`search`, `cc`, `omega`, `grind`, `grind_qf`, `hlevel`, `assumption` and `reify` have a shape with none); the call is checked against the goal it stands at and elaborated to an ordinary kernel term (elaborator §4.13). The name is a name like any other, and no word is reserved for it: `Prim` exports `rw`, `rw⁻¹`, `simp`, `search`, `grw`, `cc`, `omega`, `grind`, `grind_qf`, `hlevel`, `assumption`, `reify`, `first_of`, and also `cap` (the cap of an element of a composite type), `V`, `vin`, `vproj`, `in_s` and `out_s`, so they are in scope in every file, `from Prim use rw as rewrite` and `Prim.rw` work, a definition, binder or constructor of yours so spelled shadows them, and a field may be so called (`x.rw`, `R.rw`). A tactic is no term: it cannot be named by itself, passed or applied in part. (`search`, `cc`, `omega`, `grind`, `grind_qf`, `hlevel`, `assumption` or `reify` by itself is a call with no list, not the tactic's name.) The first is the rewrite along paths:

    total_mono : (f g : ℕ →ᶠ ℕ) → g ≤ᶠ f → total g ≤ total f
    total_mono f g h = rw⁻¹ (total-tsub-add f g h) (le-add_left (total g) (total (f ∸ᶠ g)))

    +_comm (suc k) n = rw (+_comm k n) (sym (+-suc n k))        -- goal: suc k + n ≡ n + suc k;  after the rewrite: suc (n + k) ≡ n + suc k
    +_comm (suc k) n = rw (+-suc, +_comm k n) refl              -- the same by a list: +-suc's arguments are found in the goal

    law : (L : IsComm A op) (x y : A) → f (op x y) ≡ f (op y x)
    law L x y = rw (op_comm, L) refl                            -- L fills op_comm's law record, which fixes the operation that its side is about

    lower : P (k + zero) → P k
    lower h = rw +-zero at h                                    -- +-zero is §1.1's +_idr

**The list.** `L` is one entry or a tuple of entries. An entry whose type ends in a path, under whatever arguments it still takes, is an *equation*. The equations are applied once each, in the order written, each to what the one before has left: `rw (e₁, e₂) t` is `rw e₁ (rw e₂ t)`. But an equation that has filled an argument of an earlier one, as a given, is not applied as well. `← e` at the head of an entry takes `e` right to left (elsewhere `←` is a name, but `(← t)`, alone in its bracket, is a nested action, §2.1, and the name is written `(«←» t)` there). `rw⁻¹ L t` takes every equation of `L` the other way. An entry that takes no further argument is also a *given* (below). The bare name of a definition that is neither has its stuck calls *opened* too (below). A function that is no equation, a lemma's bare name or any other term, is a *rule* for the search for a side condition (but for a constructor's bare name, which is a known fault; below); a note names one that proves nothing and fills nothing, unless it unfolds where the call stands.

**One equation.** `rw e t` checked against `G`, with `e : (x̄ : …) → a ≡ b` ending in a homogeneous path at a Kan type `A`. Each argument of `e` that is not written is a blank, as if `_` stood there, but for this: a side condition that is left off is looked for, and a written `_` is not (below). The first part of `G`, outermost and leftmost, that is an instance of `a` settles the blanks that `a` mentions. If other parts of `G` are instances that differ from it, the rewrite goes on with the first, and a note on the declaration says how many there are (beside a refusal or a hole, or where others read a value): write the arguments to choose another. A blank whose type is a declared record (a law record or a bundle: the goal shows its fields, never the record) is filled before that search, and one that `a` does not mention (a side condition) after it, by the first *given* in the list whose type fits. A side condition that is then still open is looked for among the hypotheses, as `simp` looks for one, if it is an argument that the entry's text leaves off and nothing else in the equation's type depends on it; a `_` that is written is not. The list's rules are tried after the hypotheses: `rw (l, pos-suc)`, with `pos-suc` a lemma; a constructor is written with its blank, `pos-suc _` (a known fault). Then every position of `G` **as it computes** that is judgmentally equal to `a` at type `A` is an occurrence (all of them, outermost); the motive `M = λ (x : A). G[x / occurrences]` must be a well-typed family (where it is not, the occurrences that another term's type ties to `a` are left, with a note, and the call is refused if none remains); `t` is checked against `M b`; the result is the kernel's `coe 1 0 (i. M (e i)) t`, written as a call of the prelude's private `coerced`, whose type `M a` is `G` judgmentally. Taken the other way, `b` is abstracted, `t` is checked against `M a`, and the result is `coe 0 1`: it is `subst M e t` with the motive found rather than written.

**Where it looks.** At `G` with every definition opened that unfolds there (§2.1, "Unfolding": an `abbrev`, and what the declaration's `unfolding` line names) and every eliminator and projection fired that can fire. In the first `+_comm` line, whose declaration has `unfolding ◌+◌` under its signature, the displayed goal does not contain `k + n` at all; `suc k + n` computes to `suc (k + n)`, which does. With `quadruple n = double (double n)` and `double m = m + m`, under `unfolding quadruple double` the goal `quadruple n ≡ k` shows `n + n`, twice. A call of a definition that does not unfold there (`quadruple (n + zero)` with no line), and a call whose own eliminator is stuck (`n + n`, stuck on `n`), stays a call, and its arguments are the positions inside it. What that eliminator waits on, where the definition computes it from its arguments (`g n m = elim (n + m) […]`: `g a b` shows no `a + b`), is seen by `rw` with all arguments written, else only if nothing else is found, or if the list names the definition, which opens the call (where the definition does not unfold it cannot be opened, and a note or the refusal says so unless it proves a side condition); so it is with what stands in a stuck eliminator's cases, and with a call that has taken one step and is stuck again (`max (suc m) n`), which is opened if one of its clauses has fired, unless a stuck term is written in its arguments alone; and a call that is still a function hides its body in the same way (with `plus2 a = λ b. (a + zero) + b`, `Q (plus2 a)` shows no `a + zero`). In those four respects two goals that convert may still rewrite differently. In the goal that is left, what was opened on the way to a rewritten place stays open: after a rewrite under `Le m n`, an `abbrev`, the goal shows what `Le m n` stands for, and a later equation about `Le` has to fit that form, which it does not where a match in `Le` has fired. Searching the whole normal form and folding it back for display comes at a price that many goals cannot pay.

**A hypothesis.** `rw L at h` is `h` with its type rewritten by the same rule. It states its own type, so it can stand under an unannotated `let`.

**No last term.** `rw L` and `rw⁻¹ L` close what is left by the constant path, where it is a path whose two ends are equal, and are refused, showing it, where it is not. What stands after the list is taken for `t`, unless it ends the call. Among arguments the call stands in parentheses: `f (rw e) x`.

`rw L t`, `rw⁻¹ L t`, `rw L` and `rw⁻¹ L` are checked only: under an unannotated `let` there is no goal, and a typed `let` is the remedy; as an argument whose type a LATER argument decides, the call waits for that argument. The motive the form finds is shown on hover over the tactic's name with its occurrences numbered; a hole in `t` shows the rewritten goal. Dimension and cofibration terms are not positions, nor are the boundary a path application carries, and a constructor's parameters; nothing in the context is generalized (a hypothesis `v : T (n + zero)` that must follow `n + zero` goes into the goal first, as for `elim` in §2.3 — through a typed `let`, since the form needs its goal: `let r : (v : T (n + zero)) → … = rw e (λ v. …) in r v`).

Refused, each with its own error kind: no instance, or no occurrence; an ill-typed motive (shown, with the kernel's complaint located in it); an argument that neither the goal, nor the list, nor (if it is left off) a hypothesis, nor the look-up of a `⦃x⦄` settles, a side that is a bare variable (`← +-zero`: every part of the goal fits it), or a goal still mentioning an unsolved metavariable; an entry that is not a homogeneous path where one is needed (a `PathP` over a line that varies, `Prim.Id`); a pretype goal.

Not in this version, on purpose: occurrence selection, an instance that names a variable bound inside the goal (that is for `simp`), `↔`. Its result is a kernel coercion and computes as one: Cartesian `coe` has no regularity, so a rewrite along a path that happens to be `refl` does not vanish on closed terms — at an indexed family a formal coercion remains (`cast_v zero nil` with `cast_v n v = rw (+-zero n) v` is not `nil` by `refl`), exactly as for the `subst` it abbreviates. The price is search: a closed `a` (`suc zero ≡ m`) is looked for everywhere in what the goal computes to; an open one everywhere but inside subterms that cannot hold it (where the context binds a dimension or a cofibration, a position with free variables is searched whatever they are, since beneath a face a term over other variables can be `a`; and where a face makes `a` itself closed — `p i` under `i = 1` — everything under that face is searched). The residue, stated: a system is searched on its minimal clause cover, so of two differently written but equal systems the occurrences found may be numbered differently; and this version has limits around the stuck cubical operations, each reported rather than silent — a `box` (the pair `([ φ ↦ u ], a)` of §1.6) is not searched inside, a position whose type the search cannot derive there is searched inside but not tested itself, and an occurrence beneath a stuck `vproj`, `cap` or total-space coercion (`tcoe`) is refused as `NotYetSupported` (elaborator §4.13 lists them).

**`simp`.** `simp L t` rewrites the goal by all the equations of `L` together, wherever one has an instance, and goes on until none has; `t` is checked against what is left. `simp L at h` does the same to the type of `h`. `simp L`, with no last term, closes what is left as `rw L` does.

    s3 : f (k + suc (n + zero)) ≡ f (suc (k + n))
    s3 = simp (+-suc, +-zero) refl                              -- several places, several rounds, in whatever order the list is written

    s6 : P (λ n. n) → P (λ n. n + zero)
    s6 h = simp +-zero h                                        -- under a binder: the instance names the bound n

    s16 : f ((c + a) + b) ≡ f (b + (a + c))
    s16 = simp (+_assoc, +_comm, +_left_comm) refl              -- both sides are sorted

The list is `rw`'s: equations with or without their arguments, `← e`, givens, names of definitions to open. It looks where `rw` looks, but inside no record that stands whole, and in cases and fired calls only where its own rounds fail; at terms only (a type that stands as an argument is one), innermost first; at each position the first equation that has an instance is taken, the unmarked ones before those marked `←`. An argument of an equation that the instance does not show (a side condition) is filled by a given of that type (here a function is a given too, such as `hf : Injective f`), or by the look-up if it stands in `⦃ ⦄`, or by `refl` where its two ends compute alike, or by `simp` itself with the same list. If nothing after it depends on it, it is also searched for: a hypothesis of its type, listed or not, proves it; so does an instance of a hypothesis that is a function, or of a lemma of the list or of its sets that ends in no path (`≤_refl` for `k ≤ k`), whose own premises are proved in the same way, at most three lemmas deep; and a function type is entered. An equation that only permutes its variables (commutativity) is applied only where that makes the term smaller in a fixed order, so it ends. Where a rewritten place would leave something beside it ill-typed (`P (n + zero) v` with `v : W (n + zero)`), that place is left alone, the rest is rewritten, and a note says so. With a last term nothing is tried at the end: where `x ≡ x` is left, write `simp L refl` or `simp L`.

**`↔` lemmas**. An entry that ends in a pair of converse functions, `(A → B) × (B → A)`, which is what the libraries' `A ↔ B` stands for, is an equation between two types: `simp` puts `B` for an instance of `A`, and `← e` puts `A` for `B`. No path need lie between the two, so it is applied only where a function can be carried through: at the goal itself, at the codomain of a function type, at its domain if the codomain does not mention the variable, and at a field's type of a record type `×` if no later field's type mentions the field, or at its last fields read as a pair; and so on inward, through what `¬`, `↔` and any other definition that unfolds there stand for. A place is tried before its parts. An argument of anything else (`∥ A ∥₁`, `Dec A`, `F A`) is such a place only if the list holds a congruence for it, `(X ↔ Y) → (F X ↔ F Y)`. Arguments, side conditions, permutations and loops are treated as for a path. The term is made of `let`s, λs, record values, projections and the lemma's two halves. A list that held such a lemma only to prove a side condition now rewrites by it too.

    mem : ((x : α) → x ∈ s → x ≡ a ⊎ x ∈ t) → (x : α) → x ∈ s → x ∈ insert a t
    mem h = simp mem-insert h                                   -- with mem-insert : x ∈ insert a t ↔ (x ≡ a ⊎ x ∈ t)

**Named sets.** `ruleset nat_laws = (+-zero, +-suc, ← lemma, other_laws)`, at the top level of a file or of a `mod _` block (one with parameters must hold something else too), names a list of lemmas. Each entry is the bare name of a declared lemma or of a constructor (perhaps marked `←`), of a definition to open, or of another set. A set is a named list and nothing more: nothing is asked of a lemma there. The name takes `pub` (its members must then be `pub` too) and is brought in by a `use` line like any other name. It stands as an entry of the list of any tactic's call, `simp (nat_laws, h) t`, for its members in their order, and the call does what it would do with them written there. It is no term, and takes no `←`.

Refused: a list none of whose equations can be applied in the goal (the message says why of each that looked fitting); an equation whose side to be found is a bare variable; a pretype goal. Three kinds of list that go on for ever are refused early, and the equations named: a list whose equations undo one another within eight rounds, and, by a rule of thumb, a list with an equation that puts back the very term that it has rewritten, three rounds running, or that fits its own result eight rounds running. Others that go on for ever end at the call's own ceiling of 10,000,000 steps, which a higher `--step-limit` does not raise, and the refusal names those of the last round. Not in this version: rewriting by a path at type positions. The rule is elaborator §4.13.

**`search L`** proves the goal that it stands at by applying lemmas backward (elaborator §4.13). The goal is closed by a hypothesis or a listed term of its type, or by `refl`. Otherwise a hypothesis that is a function, or a lemma of `L` or of a set that `L` names, is applied if it proves an instance of the goal, and its own premises are proved in the same way, at most five lemmas deep unless the call says otherwise (`search L depth 7`). A function type is entered: its argument becomes a hypothesis. The shallowest proof is found first, with the exceptions below. The hypotheses count whether or not they are listed, unless the call begins with `only` (below). They are the variables that can be written where the call stands, and those that `⦃ ⦄` binds, also unwritten or as `_` (elaborator §4.11a), the last bound in the text first: a variable bound as `_`, an implicit argument that the text does not bind, the scrutinee of an `elim` inside its cases where writing it is refused (`ScrutineeInCase`), a clause's induction hypothesis and the function under definition are none, so `search` writes no recursive call; nor is a `where`-bound function, which is no variable. `simp`'s side conditions go by the same list. Nothing outside the context and the list is looked at but the instances in scope, for a lemma's `⦃x⦄`, nothing is rewritten but as a late rule (a goal that nothing else proves is rewritten by the entries that end in a path, as `simp` rewrites, an entry marked `←` from right to left, and what is left is proved in the same way; a deeper proof without rewriting is taken before a shallower one with it), and an argument of a lemma that its conclusion does not show and on which a premise depends, such as transitivity's middle term, is taken from a hypothesis or a listed term that proves a premise which shows it, or, in a later attempt, from `refl` at such a premise, if both its ends are constructors' applications or it is a field of a record that is being built. Until the argument is known no lemma is tried at such a premise. Such a proof is looked for only where the search without it has found nothing: a deeper proof without it, if that search finds one, is taken before a shallower one with it. Late searches also try the fields of records, prove a record by its fields and a path by congruence closure, look for an empty type, and ask `omega` and `grind` if the list holds `arith`: `primer-tactics.md` has them in order. Where no proof is found the call is refused (`NoProofFound`), and the refusal says whether a bound was met and which lemmas fit the goal. There is no `Prop`: the term is the first proof found, and a goal that is data is proved like any other. In a signature a note shows the term, since others read it there.

    le-two : (k : ℕ) → k ≤ suc (suc k)
    le-two k = search (≤_step, ≤_refl)

**`search`** with no list is the same by the hypotheses alone. The bare name is a call at the end of a clause, among arguments, and in parentheses. Elsewhere an item that stands after the name is taken for its list, unless it is the word `only` before a list, an option's word before its numeral (`search depth 7`) or a part of an operator that comes after an operand, as the `∙` of `search ∙ p`. Among arguments a call with a list, a word or an option stands in parentheses: `f (search L) x`.

    climb : (P : ℕ → Type 0) (step : (n : ℕ) → P n → P (suc n)) (base : P zero) → P (suc (suc zero))
    climb P step base = search

**`grw L t`**, or **`grw L`**, rewrites the goal `R a b` by lemmas that end in a relation which need be no path (elaborator §4.13). The list holds the *rules* to rewrite by, `h : S x y` or `← h`, taken in order, each once; the *congruences* that the walk may go under, `Rᵢ a b → R (f … a …) (f … b …)`, whose premise may stand under binders or run the other way; `R`'s *transitivity*; and its *reflexivity*, for a congruence that varies several arguments. They are told apart by the shape of their types, and any of them may come from a named set: a rule that a set holds is taken where the set's name stands. `h` puts `y` for an instance of `x` at a covariant place of the goal's left side or a contravariant place of its right side, and `← h` puts `x` for `y` at the others. `t` is checked against what is left; `grw L`, with no `t`, closes what is left by the listed reflexivity.

    step : d ∗ upd (a ∗ e) ⊢ c                                  -- with ab : a ⊢ b
    step = grw (via, mono_l, mono_r, upd_mono, ab) rest           -- rest : d ∗ upd (b ∗ e) ⊢ c

**`cc L`**, or **`cc`**, proves the goal `a ≡ b` from equations by congruence closure (elaborator §4.13). The equations are the entries of `L`, each a path with its explicit arguments written, and the hypotheses that are paths; if those do not do, the fields of hypotheses that are records, and then the laws of constructors (`primer-tactics.md`). They are taken in any order and either way round, so the list needs no `←` and no thought about what comes first. (Where a type depends on what is rewritten, the kernel may refuse the proof that is read off, and an equation that is true and not needed can be the cause: elaborator §4.13.) `x ≡ y` gives `f x ≡ f y`, under applications, constructors, pairs and record values, and projections. A term and what it computes to count as one, and so does each form on the way, as one definition after another is opened. A lemma wants its explicit arguments written (`cc +-zero` is refused: write `+-zero a`); an implicit argument that is left open is found in the terms of the goal and of the other equations. After an equation has been used `cc` computes again where that has put a constructor's application, a numeral, a record value or an applied λ into a term (elaborator §4.13). A goal `(x : A) → B` is entered, with `x` for a hypothesis. In a term it does not go under a binder, or into a type that is no application (`List A` is one, `A → B` and `A × B` are not): `rw` and `simp` do. Equations that make two constructors equal prove any goal that lies in a universe, `⊥` too.

    join : f (g a c) ≡ f (g b d)                                -- with p : b ≡ a, q : c ≡ d
    join = cc (q, p)                                            -- or `cc`, if p and q are hypotheses

**`omega L`**, or **`omega`**, proves an order or an equation between native numbers, or `⊥`, by linear arithmetic (elaborator §4.13). `L` holds any facts that are no hypotheses. The hypotheses in reach are read without being listed. A goal that is a record, a pair or a function of such statements is proved part by part.

    grows : i + i + 2 ≤ n + n                                   -- with h : i < n
    grows = omega

**`grind L`** proves a goal by arithmetic, equations, cases and lemmas in one search, **`grind_qf L`** does so from facts alone, **`hlevel L`** proves `IsProp T`, `IsSet T` or `Discrete T` by the structure of `T`, **`assumption L`** proves a goal by its parts from what is at hand, and **`first_of (c₁, …, cₙ)`** makes the next call where one is refused. `primer-tactics.md` has all five.

**`only`** before the list keeps the hypotheses out of a call: `grind_qf only (s.test, e)` reads its goal, what the goal binds, and its list, and `grind_qf only` has no list. It is a word at that place alone. `rw`, `simp`, `grw`, `reify` and `first_of` do not take it.

**`reify L`** finds the expressions for a proof by reflection. That page has it too.

## 3. Absent on purpose, and the settled questions

**Absent:** `with`, `rewrite` (Agda's, which abstracts in the context and matches on `refl`; the `rw` form of §2.5 is a checked term former and not that), λs that match a constructor, other than `elim`, simultaneous abstraction over several terms (nest `elim`s); `variable`; `constructor`, copatterns, records-as-modules; coinduction (no kernel change, and M-types go in a library), sized types; irrelevance and `Prop`; `postulate` blocks (an axiom is declared by itself, `axiom f : T`: §2.2); `abstract` blocks (every definition is abstract unless it is marked: §2.1, "Unfolding"); pragmas, options, `BUILTIN`, literal overloading that a user can extend (a numeral's meaning is fixed by the expected type, §2.1); Agda's `syntax` and `pattern` declarations (a `pattern abbrev` names a pattern); reflection, macros, idiom brackets; `~ ∧ ∨` on the interval and `Glue`; ASCII alternates; a termination checker to persuade (recursion exists only as the translation in §2.3, whose output the kernel checks).

**Q1–Q8, settled:**
- **Q1.** No numeric literals at term level for now; numeral sugar for the one structurally-recognized ℕ type when a fixture needs it; kernel arithmetic stays a separate, later decision. *(Superseded: numerals are check-only; they go by the expected type's shape, at every type of that shape and not at one; §2.1 "Numerals".)*
- **Q2.** Anonymous parametrized blocks `mod _ (Γ) where` are kept — the only module feature beyond `import` (docs/packaging.md §1) and `private`. *(Those two are now `use`, `from`, `mod` and `pub`, and a whole file may be a block that a `use` line applies: §2.1 "Files and modules".)*
- **Q3.** Records have no `constructor` line and no copatterns: construction by literal (also from another value), use by `r.f` — and by `open r use …` for block-scoped field names with their fixities (§2.2 "record"); no glob `open` but `open p use *` under a field (§2.2), none for modules.
- **Q4.** When an index is not a variable (`vhead (x ∷ xs) = x`) the elaborator inserts and solves the index equation automatically as in §2.3, "Index equations"; `antt print` shows them in the compiled term.
- **Q5.** Deferred to the elaborator's second stage, with the first version saying so in its error messages: mutual recursion over one type without hand-tupling (built, `elaborator/matches/` §11.9), and constructor patterns on fields of indexed type (built too). (Course-of-values recursion — `fib`, via the derived `Below` — is built, `elaborator/matches/` §11.7; at indexed families too.)
- **Q6.** A missing `elim` case is an error; write `c p̄ ↦ ?` for a hole.
- **Q7.** No anonymous named-field record types (`→ record { x : A ; y : B x }`) in the surface; `×` and declared `record`s only. *(Reversed: the surface has anonymous records, and `(x : A) × B x` stays sugar for `record { 0: A, 1: B x }`: §2.2, "A record type with no name".)*
- **Q8.** `[` and `]` are name characters as in Agda (`[[◌]]`, `[]` are names); systems, `elim` and lists use free-standing `[ | ]`, and a tightly written `[i = 0 ↦ a]` gets a pointed lexical error.
