# lib/ — AnTT's surface library

The first library tree in the sense of `docs/packaging.md` §2.2: a project file
(`antt-project.json`, naming the one library `std`) at its root and modules under `src/`,
their names their paths below it (`Path`, `Circle.Winding`), each named by a `mod` line of its parent,
from the root module `src/Lib.antt` down. Check a module the way any file is
checked — `cargo run -p antt -- check lib/src/Circle.antt` — its imports are read through the
project file; a client mounts this folder as `std` and writes `from std.Path use ◌≡◌, refl, sym`.

Every module here must be admitted in full: the `library_gate` test in
`crates/antt/tests/fixture_gate.rs` (part of `./devloop.sh`) checks each `lib/src/**.antt` and
fails on any rejected or unfinished declaration, so the library never rots behind the language.
A library module carries no `-- expect:` header; what it states is argued in its own comments
and in the kernel-format fixtures it cites, and a computation it relies on is stated as a
judgmental equality (`not_by_transport = refl`), which the gate then guards. One module also pins
a printed normal form the way a surface fixture does — a first line `-- nf: NAME` (below the license head) and a sidecar
`<Name>.nf`, compared by the same gate: `Circle/Winding`, the closed winding numbers, which are
goldens rather than library. Names follow one style: types and modules UpperCamelCase, all else
snake_case, with a dash between two names after which a lemma is named, or behind a type.
A definition is abstract unless it is marked. For a client, what this page says computes does so through an `abbrev`, or under an `unfolding` line where the definition is `unfoldable`. What has neither mark computes only in its module and those below it. In `std` the functions, deciders, eliminators and all that is about paths or accessibility have a mark, but `take_d`. Most lemmas of numbers, lists, options, sums and formers have none. `M.Indexed` and `Quot.FinMap` are used by their laws.

Modules, in dependency order. Those that follow Lean's core library keep its names, in the style above (`port/collections/README.md` says how Lean is rendered), and cite Lean's files in their comments. `std` accepts no axiom.

- `Path` — the path type and its vocabulary: `◌≡◌`, `Path`, `PathP`, `refl`, `sym`, `◌∙◌`, chains `x ≡⟨ p ⟩ y ∎`, `ap`, `fun_ext`, `Σ_path`, `subst`, `transport`.
  Also the connection squares (`conn`, `conn_and`), path induction `path_j`, dependent paths against paths in the end type (`from_path_p`, `to_path_p`) and the groupoid laws, including `sym-sym`, `ap-∙`, and `sym-∙`.
  `transport` and `transport⁻¹` compute under an `unfolding` line.
- `Identity` — the prelude's identity family `Id` against paths: both maps, both round trips, `id_ap` and `id_subst` (they compute at `Prim.refl`), and `id_fun_ext`.
- `HLevel` — propositions and sets: closure under Π, × and Σ, dependent paths and squares in families of propositions, `Discrete`, `Stable`, and Hedberg's theorem `hedberg : Discrete A → IsSet A`.
- `Logic` — `◌↔◌`, `◌≢◌`, the sum `◌⊎◌`, the truncated disjunction `◌∨₁◌`, the truncation's eliminators (`∥∥₁_elim`, `∥∥₁_map`, the element first), `ite` and `dite` over a `Dec`, `Lift`, `Empty` at any level, `Equivalence`.
  The children `Iff`, `Or` and `Dec` hold Lean's namespaces: `Iff.trans`, `Or.inl`, `Dec.em`.
- `Equiv` — `Fiber`, `IsContr`, `IsEquiv` and `◌≃◌` in the shape that the kernel's V type takes, the record `Iso`, `iso_to_equiv` and back, inverses, composites, the congruences of Σ.
  Also contractible types, `equiv_eq` (equivalences with one function are equal) and `fiberwise_IsEquiv`.
- `HProp` — the types `HProp` and `HSet`, `IsProp-prop`, propositional extensionality (`h_prop_ext`, `HProp-ext`) and `HProp-set`.
- `Nat` — `ℕ` in unary with `+ * - ^ / % min max`, the order `◌≤◌` as an inductive family, divisibility, `Fin n`, the decisions (`ℕ_discrete`, `dec_le`), `ℕ_set`, and Lean's lemmas.
  `+` and `*` recurse on the second argument: `n + zero` and `n + suc m` compute, and `zero-add` and `suc-add` are lemmas. The child `Fin` has `Fin.zero` and `Fin.succ`.
- `Nat.Compare` — `compare : (m n : ℕ) → Compared m n`, which is `less`, `same` or `more` with its proof.
- `Nat.Identity` — transport along an equation of numbers that computes: `to_id : m ≡ n → Id ℕ m n` is `Prim.refl` at closed numbers, whatever the path.
  So `id_subst P (to_id p) d` is `d` there, where `subst P p d` at an indexed family stays a coercion (a known fault).
- `Univalence` — `ua e = λ i. V i A B e`, `ua-β`, paths over `ua e`, `path_to_equiv`, equivalence induction `equiv_j`, `ua-id_equiv`, and `univalence : (A ≡ B) ≃ (A ≃ B)`. After redtt's library.
  Not yet: cubical Agda's `univalencePath` and `ua→` family.
- `HLevel.Hierarchy` — `IsOfHLevel n A`, and its closure under retracts, equivalences, paths, Π and Σ; `path_to_prop_prop`: a type has at most one path to a proposition.
- `Bool` — `false` and `true`, the connectives and their laws, `So b = b ≡ true`, `decide`, `Bool-set`.
  The child `Negation` has `not_equiv` and the first computations through univalence, such as `transport (ua not_equiv) true ≡ false` by `refl`.
- `Fin` — Lean's operations on `Fin n`: `last`, the casts, the case principles and induction.
- `Int` — `ℤ` as `pos n` or `negsuc n`, with `+ℤ`, `-ℤ`, `*ℤ`, `neg_ℤ`, `pow`, their laws, induction and `ℤ_set`. It counts in unary: new text takes `native.Int`.
- `Option`, `Sum`, `Ordering` — Lean's `Option`, its lemmas about `◌⊎◌`, and the result of a three-way comparison.
- `List` — lists and Lean's functions on them, over an explicit decision where Lean has `BEq` or a `Bool`-valued test.
  Membership, sublists, permutations and the lexicographic order have two layers: derivations (`Memᴰ`) under a truncation (`Mem`). The head of the file lists what is there.
- `WellFounded` — `Acc`, `WellFounded`, recursion by `fix` with `fix-eq`, strong induction on ℕ, `measure`, the lexicographic orders.
- `Algebra` — the records `Group`, `GroupHom`, `GroupIso` (a carrier is a set), and `loop_group`. The child `Int` has `ℤ+_group`, and `Ring` has `CommRing`, `RingHom` and `IsUnit`.
- `Binary` — numerals in bijective base 2, the path `ℕ≡Bin`, addition and its laws carried along it, and the addition on the digits `◌+ᶠ◌`. After agda/cubical's `Cubical.Data.BinNat.BinNat`.
- `Circle` — `S¹` and `ΩS¹`. The child `LoopSpace` has the cover `Helix`, `winding`, `int_loop`, `ΩS¹≃ℤ` and the isomorphism of groups `ΩS¹-GroupIso-ℤ`.
  The child `Winding` has the goldens: ten winding numbers by `refl`, pinned in `Winding.nf`. `bench/winding.sh` measures longer loops.
- `Torus` — `T² ≃ S¹ × S¹`, both round trips by `refl` case by case, and two goldens.
- `Sip` — the structure identity principle: `sip` turns an equivalence that preserves a structure into a path, where the notion of preserving is univalent (`UnivalentStr`).
  `sns→univalent` proves that from the identity equivalences alone, and `sns→univalent_by` does so with a map of one's own. Instances: pointed types and raw monoids.
  The child `Binary` has the worked case: ℕ and `Bin` are equal raw monoids, and one `subst` carries the laws (`Bin-laws`). After agda/cubical's `Cubical.Foundations.SIP`.
  Not yet: structures put together from smaller ones.

  **A caution to authors: which way to prove a structure univalent.** Write the map outright
  (`sns→univalent_by`) where somebody will COMPUTE through what is carried. Use the plain criterion
  (`sns→univalent`), which makes a map of its own, where it will only be carried and applied. To
  carry and to apply costs next to nothing either way. To compute through a carried law costs as
  follows, in the kernel steps (the figures move with the
  kernel) of `c : subst Code (law n n) zero ≡ zero`, `c = refl`, where `law` is
  the row's commutativity and `Code : Bin → Type 0` is ℕ at each of the three constructors:

  | commutativity on `Bin` at n + n | 0 | 20 | 80 | 160 |
  |---|---|---|---|---|
  | carried along the plain criterion's path | 72,299 | 268,549 | 1,846,098 | 6,162,614 |
  | carried along the path of the outright map (`Bin-laws`) | 2,772 | 61,992 | 562,807 | 1,987,432 |
  | `Binary`'s own `+ᶠ_comm` | 3,091 | 71,231 | 637,997 | 2,244,181 |

  The plain criterion's path holds a composition of types, from `ua-id_equiv`, which is most of what
  is paid at 0 + 0, and an equivalence induction, which multiplies what grows with n (3.1 times
  at 80, by a control that has the induction and not `ua-id_equiv`, and is not in the table). What grows, on every row, grows about with the square of n. A law carried from unary
  numbers runs the unary proof, which by itself at ℕ is nearly half of the second row (262,096 at
  80). The rest is not attributed.
- `HubSpoke` — how a higher inductive type is made a set (`docs/kernel/hits.md`, "Set quotients and set truncation, inside the schema"): by `hub : (S¹ → T) → T` and `spoke : (s : S¹) (f : S¹ → T) → hub f ≡ f s`.
  Proved once, for any `T` with such data: `hub_spoke→set`, and the cases that an eliminator owes, into a family of sets (`set_hub`, `set_spoke`), of propositions (`prop_spoke`), or one set (`rec_hub`, `rec_spoke`).
- `SetTrunc` — `∥ A ∥₂` with its eliminators (one- and two-argument, into families of sets or propositions), and `set_trunc_iso`: a set is its own truncation.
- `M`, `W` — the M-type of a container, with its operations sealed (`M.Indexed` is the indexed one), and the indexed W-type.
- `Former`, `Mu`, `Sorted` — type formers with finitely many children, their initial algebras, and the same over many sorts.
- `Quot` — the set quotient `Quot R`, written `A / R` with its carrier, under Lean's names: `mk`, and `eq` or
  `sound` for the path between the classes of related elements. R is any relation, at a level of its own.
  `Quot-set`; `rec` into a family of sets, `ind` into a family of propositions, `lift` into a set, and
  `rec_on`, `induction_on`, `lift_on` with the element before the functions; `exists_rep` (every element is
  merely a class); `lift_prop`, which takes a predicate down to the quotient. Over them Lean's `Setoid` and
  `Quotient s`, with the setoid explicit, and `Quotient.exact`: for a relation valued in propositions, equal
  classes are classes of related elements, by eliminating into `HProp`.

  **To authors.** Write functions on a quotient with these eliminators, not by clauses: a function by
  clauses owes the `hub` and `spoke` cases each time, and one of two quotients owes them for each
  argument, with a helper for the `eq` case: that is `Quot.Lemmas`' `lift₂`. `mk a` does not say which R, so
  `mk a ≡ mk b` alone is refused. Write the type, `◌≡◌ {A = A / R} (mk a) (mk b)`, or let one side
  have a known type. (An `eq a b r` under `sym`, or first under `◌∙◌`, does not need the type
  named: its check waits for the rest of the application, `docs/elaborator/s4` §4.5.) Likewise a λ given to
  `lift` or `map` that projects from its binder, builds a tuple, or takes the relation's proof apart
  waits until the element or the type expected of the whole says what A and R are (and, for a tuple given
  to `map`, until the type expected says what B is). It is refused only where neither says so. Then use `lift_on` or
  `map_on S x`, or name the relations, `lift {r = R} …`, `map {ra = R} {rb = S} …`, or write the
  binders' types, `λ (x : A). …`, or give the function a signature of its own, as `Quot.Int` does
  with `add`. `ind`, `ind₂` and `ind₃` read their motive off the type expected; where AnTT asks for a part of it,
  name it, `ind {β = …}`, `ind₂ {δ = …}`, as `kernel_map-injective` does.
- `Quot.Lemmas` — `ind₂`, `ind₃`; `rec₂`, recursion on two quotients into a family of sets, with a dependent
  path along each relation while the other argument is held at a class; `lift₂`, which asks that each relation be
  respected with the other argument held; `map`, `map₂` between quotients, and `map_on S x …` with the element
  before the functions. For an equivalence relation (`Logic`'s `Equivalence`) valued in propositions:
  `effective : mk a ≡ mk b → R a b`, `effective_equiv`, and `discrete`, decidable equality from a decidable R.
  After agda/cubical's `Cubical.HITs.SetQuotients` and mathlib's `Data/Quot.lean`.
  **Split quotients**: a `Normalizer R` is a function `nf` with `R a (nf a)` and `R a b → nf a ≡ nf b`.
  Over a set it gives what a quotient as such has not, a function back, `representative : A / R → A`,
  which on a class computes to `nf`, with `mk-representative`; and `split_iso`,
  `split_equiv : A / R ≃ Normal N`, the quotient is the type of normal forms `(a : A) × (nf a ≡ a)`.
  **Kernel quotients**: `Kernel f a a'` is `f a ≡ f a'`. For `f` into a set the induced `kernel_map` is
  injective (`kernel_map-injective`), which is an extensionality theorem for the quotient.
  `kernel_lift f f' g g' h` takes a function `g` down to the quotients from one lemma
  `h : f' (g a) ≡ g' (f a)`, with no proof that `g` respects the relations; `kernel_lift₂` does so for an
  operation of two arguments; `kernel_map-lift` and `kernel_map-lift₂` say what `kernel_map` sees of them.
  Not yet: the universal property as an equivalence; quotients of quotients;
  effectiveness up to truncation for a relation not valued in propositions (cubical's
  `isEquivRel→TruncIso`), and with it `discrete` for such a relation.
- `Quot.Int` — the integers as differences of naturals (HoTT Book §6.10; cubical Agda's
  `Data.Int.MoreInts.DiffInt`), `ℤ' = (ℕ × ℕ) / ◌~◌` with `(a, b) ~ (c, d)` when `a + d ≡ c + b`. `~-Equivalence`, so `ℤ'_effective` and `ℤ'_discrete`. Addition and negation are
  written on pairs with no case distinction (`◌+'◌`, `neg'`, by `map₂` and `map`, with three short
  lemmas that they respect the relation), and the laws of `ℤ'_group` and `+'_comm` come from ℕ's.
  `ℤ'-Iso-ℤ` onto `Int`'s ℤ by `◌⊖◌`, which respects the relation with no case on the sign (by `⊖_cancel`);
  `to_ℤ-+'`, so `ℤ'-GroupIso-ℤ`, an isomorphism of groups onto `Algebra.Int`'s `ℤ+_group`; `ℤ'≡ℤ`; and
  `ℤ_group_carried = subst Group ℤ'≡ℤ ℤ'_group`, which computes: 2 + (−3) is −1 and −(−1) is 1, by `refl`;
  its operation is `Int`'s `◌+ℤ◌` (`carried_+`).
  `~_normalizer`: the chosen member of the class of (5, 7) is (0, 2), by `refl`.
- `Quot.FinMap` — finite maps from ℕ to a set, `Map B`: association lists up to having the same
  lookups, a kernel quotient. `empty`, `insert`, `remove`, `union` (the first map's value stands) ask
  nothing of B. Over a set: `get`, `get-injective` and `Map-ext` (two maps with the same lookups are
  equal); what `get` sees of each operation (`get-insert`, `_same`, `_other`; `get-remove`, `_same`,
  `_other`; `get-union`); and the laws `insert_shadow`, `insert_comm`, `remove-insert`,
  `remove-insert_other`, each from a law of functions ℕ → Option B (`update`, `erase`, `merge` and their
  lemmas). Sorted lists are the normal forms: `Sorted`, `sort`, `lookup-sort`, `Sorted-sort` and
  `Sorted-ext` (sorted lists with the same lookups are equal) make `sort_normalizer`, whence
  `entries : Map B → List (ℕ × B)` with `mk-entries`, `lookup-entries`, `Sorted-entries`, `sort-Sorted`,
  and `keys : Map B → List ℕ`. In the module all compute on closed maps, by `refl`; a client can unfold `keys` alone, and uses the lemmas. But two closed maps that are equal
  are two classes and not convertible: their equality is a path, by `Map-ext`. Not yet: keys other than
  ℕ (the quotient half needs decidable equality, the sorted half a decidable strict total order);
  `Sorted` is a proposition; `Map B ≃ (l : List (ℕ × B)) × Sorted l`; k is among `keys m` exactly when
  `get m k` is `some`; laws of `union`.

## `native/`: the bridge to the native ℕ

A second library, `native`, with a project file of its own (`native/antt-project.json`, which mounts `std` from `..`), because it is checked with a native extension on.
That project file names it itself, `"native-extensions": ["nat"]`,
so `cargo run -p antt -- check lib/native` needs no flag. It needs `nat` alone. What needs another extension went into a library of its own, `native-text/` below.
Nothing that reads
`lib/antt-project.json` meets `native`, and `std` never meets a native numeral. The `native_library_gate` test, beside
`library_gate`, holds it to the same rule: every declaration admitted.

It is for a text that does its arithmetic at the native ℕ and wants the lemmas that `std.Nat` proves of the unary one.
They are carried by the structure identity principle (`Sip`, above), and not proved again.
`Compare`, `Bool`, `Bits`, `List`, `Gcd`, `Int` and `Rat` are written by hand.

- `Bridge`: the two maps between `std`'s ℕ and the native one, their round trips, and the proof that the maps respect each operation and the order. `le_by_compare` gives `m ≤ n` from the native comparison's answer.
- `DivMod`: the same for `/` and `%`.
- `Str`: the numbers as a kind of structure (`NatStr`: twelve fields), and the proof that its homomorphisms are univalent.
- `Laws` (generated): the record `CoreNatLaws`, one field for each statement.
- `Nat` (generated): `std`'s instance of that record, ONE `subst` along the path that `sip` gives, and each lemma exported under `std`'s name and signature. `from native.Nat use add_comm, le_trans, …`.
- `Decide`: what is run and so is written by hand: the deciders, by the native comparison; the recursors.
- `Fin`: the record of a number `val` below n, with the bound stored as a negation, so that two with one number are equal by `refl`; `Fin.mk`, `Fin.is_lt`, `Fin.zero`, `Fin.succ` and lemmas. The `Fin` of `Prim.Native.Nat` stores `i < n` and is another type.
- `Numerals`: laws about small numerals, and the sets `unary_clauses`, `toward_suc`, `toward_numerals`, `bound` and `order`.
- `OmegaExamples`: what `omega` proves.
- `Compare`: `is_eq`, `is_lt` and `is_le`, a comparison's answer as a boolean.
- `Bool`: the tests `leb`, `ltb` and `eqb` into `std`'s `Bool`, what their answers mean, and `all_below`, for a fact about each number under a numeral.
- `Bits`: the laws of `bit_and`, `bit_or`, `bit_xor` and `log2`, with `bit_not` and `test_bit`, and the sets `bit_laws` (into arithmetic) and `digit_laws` (digit by digit).
- `List`: `std`'s list functions that count (`length`, `take`, `drop`, `get_or`, `get_elem?`, `set`, `replicate`) over the native ℕ, their laws, the sets `lengths` and `elements`, and that each is `std`'s across `from_ℕ`.
- `Gcd`: `gcd` by Euclid's algorithm, `Coprime`, and Gauss's lemma.
- `Int`: ℤ, the sealed set quotient of ℕ × ℕ, as an ordered ring with Euclid's division and divisibility. Its views are `cases` (`of_nat` or `neg_succ`), `induction` and `succ_equiv_ind`, and `completion` is its universal property as a group.
  `omega linear` proves linear facts, and `simp ring_laws` multiplies out and sorts; the head of the file says what they leave. Closed terms compute under `unfolding computes`. The child `Bridge` has the maps to and from `std.Int`'s ℤ.
  `std.Quot.Int` is the same quotient over the unary ℕ, as an example: it is not sealed, and its only operations are addition and negation.
- `Rat`: ℚ, the sealed set quotient of the fractions in the child `Frac`, as an ordered field, with `ℚ_discrete`, `num` and `den` through the one fraction in lowest terms, `fraction`, `of_int`, `floor` and `ceil`. `mk`, `sound`, `ind`, `lift` and `lift-mk` are the quotient's rules. `field_of_fractions` is its universal property. The child `Dec` has `T`, which reads a test's answer as a type.
  Closed terms compute under `unfolding computes`, but not to lowest terms: the head of the file says where to put `reduce`, and how to prove an equation.
- `Examples`: the lemmas used at twelve-digit numerals.

USING a carried lemma compares its type and never unfolds its proof: a few hundred steps at twelve-digit numerals, both passes together (`Examples`).
A carried lemma does not RUN in a user's proof: it is shut, so a `subst` along it is stuck. `antt nf` unfolds it through the unary numbers, as far as the native operations' own lemmas, which stay shut, and can meet the step limit at numerals of some hundreds.
`tools/carry-nat/` writes the two generated files from the text of `lib/src/Nat.antt`'s signatures; its README says what it leaves out and why.

## `native-text/`: texts

A third library, `text`, with a project file of its own (`native-text/antt-project.json`), which mounts `native` and `std` and names the extensions `nat`, `char` and `string`.
So `cargo run -p antt -- check lib/native-text` needs no flag.
It stands apart from `native` so that a project that reaches `native` needs `nat` alone.
The `native_text_library_gate` test holds it to the same rule as the others: every declaration admitted.
Its modules are for the texts of the `string` extension what those of `native` are for the native ℕ. `from text.TextLemmas use append_assoc, …`.

- `Text`: what Rust's `str` answers in a `bool` or an `Option`, for the texts of the `string` extension, into `std`'s `Bool` and `Option`: `◌==◌`, `starts_with`, `is_char_boundary`, `get?`, `char_at?`, `find?`. Each is an open definition over the extension's own operations, by matches on comparisons' answers, so nothing is added to what is trusted, and at literals Rust still computes. Twenty statements at literals.
- `TextBridge`: the two maps between `std`'s `List Char` and the extension's `String`, their round trips, the equivalence `Text≃`, and the proof that `of_list` respects `[]`, `∷`, `++` and the length. `std`'s relations `IsPrefix`, `IsSuffix`, `IsInfix`, in its words, for texts.
- `TextBytes`: a character's and a text's UTF-8 as a list of numbers, `encode_utf8` and `bytes`, which compute at literals. Their lengths are `len_utf8` and `len`, each element is below 256 (`get_or-bytes-lt`, `lt_of_mem-bytes`), `bytes` respects `++`, and texts with the same bytes are equal (`bytes_inj`). Not proved: what `slice`, `char_at` and `find` are in bytes.
- `TextStr`: texts over numbers as a kind of structure (`TextStr`: four fields, beside the numbers' `NatStr`), and `text_path`: two equivalences that respect the operations give a path between two such structures. The numbers are part of it because `std`'s `length` counts in `std`'s ℕ and the extension's `count` in the native one.
- `TextLaws` (generated): the record `CoreListLaws`, one field for each statement.
- `TextLemmas` (generated): `std`'s instance of that record at `List Char`, ONE `subst` along the path, and each lemma exported under `std`'s name, with `String` for `List A`, `Char` for `A` and `count` for `length`. 30 lemmas and four of `std`'s defining clauses: those that speak of `[] ∷ ++ length`, the three relations and the numbers alone. `tools/carry-text/` writes the two generated files; its README says what is left out and why.
- `TextExamples`: the carried lemmas used at variables and at literals.
- `TextPositions`: laws of BYTE positions, which `std`'s lists do not have, proved here, some by induction on the text and the others from those: `len-append`; `slice_all`, `slice-append_left`, `slice-append_right`, `slice-append_middle`; `char_at_begin`; `len_utf8-pos`; `compare_refl`; and what `Text`'s functions answer where texts meet: `boundary-zero`, `boundary-len`, `boundary-append`, `starts_with-append`, `starts_with_of_prefix`, `eq_refl`, `get?-append_middle`.
- `TextEquality`: the converses of `TextPositions`' `compare_refl`, `eq_refl` and `starts_with_of_prefix`. Being a scalar value is a proposition (`IsScalar-prop`) and comes to two ranges (`IsScalar-iff`), so two characters with one number are equal (`Char-path`), two texts that `compare` finds equal are equal (`path_by_compare`), `s == t` is true of equal texts alone (`eq_iff`), and `starts_with s t` is true just where `t` is a prefix of `s` (`starts_with_iff`, with `slice-prefix`).
- `TextFind`: what `find`'s answer means. Either the text falls into three parts, of which the middle one is what was looked for and the first has as many bytes as the answer says (`Hit`), or the answer is one more than the text's length (`find_cases`). At a hit, what lies at the answer is what was looked for (`slice_at_Hit`). No occurrence stands before the answer (`find_first`), so a hit is the first, and a miss means that there is none (`miss_means_none`).

## `reals/` and `reals-classical/`: the real numbers

`reals` mounts `native` and `std`, needs `nat` and accepts no axiom. Read `Theorems` first.
`ℝ : Type 1` is the located Dedekind cuts of ℚ (`Dedekind`; HoTT Book §11.2). Its fields are private: read a real by `Below`, `Above` and `ℝ-IsCut`, or by `Dedekind.Real`'s `cut_of`, and make one by `cut` or `of_cut`.
Three records in `Field.CompleteField` say what analysis asks of a field: `OrderedField R`, where `inv` takes a proof of `x # 𝟘`; `Archimedean R`; and `Complete R`, where each Cauchy sequence converges, with no modulus asked. A statement asks only for those that its proof uses, and `Archimedean_prop` and, in an Archimedean field, `Complete_prop` equate two instances. Only under `lem` is each field with all three shown to be ℝ.
The order, cuts of reals and the index of a located family lie in `Type 0` (a family may lie at any level, given `PropResizing`). Each ε has its δ or N under a truncation, so `Converges-∫` and `deriv_of_∫` give no rate.
The operations take the field as an instance argument. So `x + y` reads alike in any field, and at ℝ after `from reals.Dedekind.Real use ℝ_field, ℝ_archimedean, ℝ_complete`; `ℝ_field` stays shut, and `unfolding operations ℝ_field` opens it to the cuts.
ℚ has the first two, after `from reals.Field.RatField use ℚ_field, ℚ_archimedean`. That module also moves `rat` over each operation, finite sums and limits.
`Field.Sequence` has limits and `Field.Sum` finite sums. `Analysis` has continuity, derivatives, the integral, Taylor's theorem, series, uniform limits, Banach's fixed point, exp, log, real powers, sqrt, sin, cos, tan, π and atan, much of it in every complete Archimedean field. The rules of derivatives, the mean value inequality and Taylor's bound need no completeness.
Series and fixed points are in `InfiniteSum`, the product and chain rules in `Rules`, parts and substitution in `Taylor`, the integral's constants, bounds and limits, and contractions from a derivative, in `Limits`, 1 / x in `Inverse`, the laws of log in `Power`.

A number is written `whole 3`, `rat (2 // 3)`, `𝟘`, `𝟙` or `½`.
A statement in which no variable shows the field takes it as an explicit argument, `(R : Type ℓ)`, and names it once in each `≤`, `<`, `≡` or `Converges`: `whole {R = R} n ≤ 𝟙 → whole {R = R} n ≤ whole 2`. Under `{R : Type ℓ}` it is refused, unless it holds an equation between members of R.
ℚ is `native.Rat`'s, and the modules below `Rational` pass on the names that `reals` uses; their `computes` is its `field_computes`, and their `ind₁` its `ind`. `Rational.RatLaws` adds `same` (`sound` with its fractions written) and `ℚ_algebra`, which the solvers take, and `Rational.RatFacts` four facts about small and large numbers.
The laws of a field are in `Field.FieldLaws`, `Field.Size` and `Field.Strict`; those of `abs`, `max` and `min` also in `Solver.Order`, which take `(algebra R)`.

The solvers prove ring identities (`ring`) and linear arithmetic over products of facts (`lin`, `decide`, `refute`).
A lemma in three variables is `over (algebra R) 3 _ λ ρ. simp (reify, fold-rat ρ) λ h k. lin (h & k) (unfold follows in tt)`.
Read `Field.Solve` before the first call: it passes on their names, says what they read and what their refusals mean, and has an example of each use. Call them where the field is shut, not under `unfolding operations ℝ_field` or `ℚ_field`. `Solver.Examples` calls them on ℚ's own operations.

`reals_classical` mounts `reals`, and accepts `lem` and `ac`: suprema, trichotomy, a total inverse, the whole part, the interval theorems, Bolzano–Weierstrass, uncountability, uniqueness. One statement uses `ac`.

The test in `project_gate.rs` checks both libraries.
ℚ, the solvers and parts of the analysis were adapted from Rattle's crates.
Not yet: a floor of negative reals, limits of functions, l'Hôpital's rule, Lagrange's remainder, the quotient rule on an interval, the derivative of an inverse function, the continuity and derivatives of asin and atan, the binomial theorem, general power series, the root and alternating tests, products of series, rearranged series, an integral whose ends are in the other order, improper integrals, complex numbers, topology beyond intervals.

## `solver/`: verified solvers for algebra and order

`solver` mounts `native` and `std`, needs `nat` and accepts no axiom. Each solver reads its goal by `reify`, runs a test on what was read, and is proved sound once.

| call | proves | in |
|---|---|---|
| `ring (reify atoms) tt` | an identity of commutative semirings, rings, semifields or fields; exponents may hold variables | `Ring`, `Settings` |
| `field (reify atoms) tt h` | an identity in a field of characteristic 0, where `h` proves the denominators nonzero (often `search`); `any_field` in any characteristic | `Field` |
| `linear V (reify vectors) tt` | an identity of modules, groups or monoids | `Module` |
| `combination e (reify atoms) tt` | an equation from a combination `e` of equations that you write | `Ideal` |
| `ideal (given R & h & k) (reify atoms) found tt` | the same, with the factors found by a Gröbner basis | `Ideal`, `Groebner` |
| `linarith (over L & h & k) (reify atoms) found tt` | an order, an equation or `⊥` from the listed facts; `nlinarith` also tries products | `Linarith`, `Linear`, `Simplex` |
| `normal t (reify atoms) found` | that `t` equals its normal form; `normal_goal` and `normal_at` rewrite both sides of a relation | `Normal` |
| `field_simp (equal C) (reify atoms) found h k` | an equation or an order from `k`, its form with the denominators cleared | `FieldSimp` |
| `apart (reify atoms) tt`, `by_numbers (over L) (reify atoms) tt` | that two terms differ, or are in order, by a number | `NormNum` |
| `tauto (over L & h & k) (reify atoms) tt` | what follows from the listed facts by classical propositional logic, if it ends in `El`, `¬` or `⊥`; `not_not` the double negation of any goal that follows | `Tauto` |
| `order (over C & h & k) (reify atoms) tt` | what follows by that logic and the laws of `≤`, `<` and equality in a preorder, a partial or linear order or a lattice, between joins, meets, top and bottom | `Order`, `OrderSearch` |
| `search (positive, positive_quotients) depth 30 fits 20000` | a sign; with `monotone`, an order between like terms | `OrderLaws`, `OrderFieldLaws`, `LatticeLaws` |

`NormNum`'s children fold numerals inside terms for `simp`, and decide primes, divisibility, gcd, factorials, binomials, logarithms and roots of native numbers.
The solvers go by the records of `Algebra` and `Ordered`, which a hierarchy of structures gives once, as `abbrev`s; `examples/` does that for classes by instance, ℚ and ℝ. `tauto` goes by a record of connectives, and `order` by that and a record of its own.
The operations of a carrier must be shut at the call, or `reify` takes the whole term for an atom. The searches (`Simplex`, `Groebner`) are not proved: `found` stands for what they find, and a proved test checks it.
Rational coefficients need characteristic 0; elsewhere `of_any_field`, `of_any_semifield` and `any_field` compute with whole numbers. Each file's head says what its solver reads, and each has a file of calls in `examples/`.
The solvers of `reals` are older, and serve ordered algebras over ℚ alone.
