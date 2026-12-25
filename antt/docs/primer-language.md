# AnTT's primer, the fine print of §4: the language

The short form is `primer.md`, beside this page, under the same section numbers.
Read that first.
§4.9 and §4.10, the tactics, are in `primer-tactics.md`.
`rg -n '^#' docs/primer-language.md` lists what is here.
AnTT's tests (`crates/antt/tests/primer.rs`) check the snippets and the errors named.

## 4. The language

The full account is `docs/surface-syntax.md`.

### 4.1 Names, spaces, Unicode, `λ x. e`, reserved words, comments, numerals, quoted text

- Unicode only: `→ λ × ≡ ↦ 𝕀` have no ASCII spelling.
  `λ x y. body`: a dot ends the binders.
- A name is any run of characters other than spaces and `( ) { } ⦃ ⦄ . ; , @ " « »`.
  So `n+n` is one name: put spaces around every operator (`n + n`, `x ≡ y`, `¬ A`).
  These are no names: a numeral, `_`, what begins with `?` or `--`, and `→ × ↦ = | : [ ]` alone or as a part of an operator's name.
- `◌` (U+25CC) in a name marks an operator's argument places (`◌≡◌`, `¬◌`, `∥◌∥₁`).
  A word that holds a `◌` must be an operator's name: places and parts alternate, and each part is itself a name.
  A `_` in a name marks nothing: `max_len`, `x_2` and `_+_` are plain names.
- `«in»` is an escaped name.
  What stands between `«` and `»` is one atom, such as a reserved word or a number. It holds a name's characters only and no `◌`, and is no hole or `_`.
  Where the bare word is a name too, the two are the same name: `«x»` is `x`.
  Most of AnTT's messages write a name as an escaped name when the name would not read back bare.
  AnTT's messages advise an escaped name in most places where a reserved word is declared or bound.
  You rarely need to write one: choose another name, unless the name is not yours to choose (a rendering of another language's `as` or `in`).
- An operator is used infix once a fixity is in scope (`infixl 70 ◌⊓◌`; an operator of another module brings its own), and prefix by its full name always: `◌⊓◌ a b`.
  An operator whose name neither begins nor ends with `◌` needs no fixity.
  Without a `use` line for it, write its module before its first part only: `a X.* b`, `X.if b then x else y`.
  `(◌+ 1)` and `(1 +◌)` are sections.
- A `λ`, a `let` or a `do` block (§4.6) that is the LAST thing in an application needs no parentheses.
  A `λ`, a `let` or a `do` block (§4.6) that is the LAST thing after an operator needs no parentheses.
  Such a `λ`, `let` or `do` block reaches as far right as it can.
  Examples are `Π_prop λ a. …`, `m >>= λ a. f a` and `rw e λ x. …`.
  Anywhere else as an explicit argument it is parenthesized, also between the parts of an operator: `map (λ x. x) xs`, `if (λ n. n) then a else b`.
  Between two parts a `do` block needs none, if the next part, such as `else`, begins a line left of the block's statements. Inside another `do` block, indent that line past that block's statements.
- A constructor that lacks an explicit argument is a function of every field from there on, implicit ones too. To leave those out, write a λ.
- Comments are `-- …` and `{- … -}`.
  Layout is by indentation.
- A reserved word written bare cannot be a name.
  Escaped it can: `«in»`, `«package»`.
  So can a number, `«0»`.
  The reserved word `deriving` cannot be a name even when escaped.
  The reserved words are these:
  `data record deriving module where use mod pub package open as`,
  `unfoldable abbrev axiom unfold unfolding ruleset mutual infix infixl infixr elim let in do`,
  `λ Type 𝕀 𝔽 coe fcoe tcoe hcom com`.
  `from` is none of them: it is a word only first on a line, after marks, with a `use` outside all brackets before any `:` or `=`.
  (`rw`, `rw⁻¹`, `simp`, `search`, `grw`, `cc`, `omega`, `grind`, `grind_qf`, `hlevel`, `assumption`, `reify`, `first_of` and `cap` are `Prim`'s names, §4.9.
  A name of yours so spelled shadows them, and `Prim.rw` still reaches the tactic.
  So are `V`, `vin`, `vproj`, `in_s` and `out_s`.)
  The prelude's `∨` and `∧` join cofibrations; disjunction of propositions is `◌∨₁◌`, conjunction is `×`.
- In a pattern a bare name that is a constructor or a `pattern abbrev` in scope matches that, and binds no variable.
  (Only `{no}` in braces does: it binds the implicit argument `no` under its own name.)
  `yes` and `no` are `Prim`'s constructors, and so is `refl` until a `use` line brings in the path `refl`: `f no = …` is a match unless the file hides that name by a definition.
  Give the binder another name.
  A plain binder of a `λ`, a `let` or a signature may take such a name; a component of their tuple patterns may not, nor the `y` of `λ {x = y}.`.
- A numeral takes its meaning from the type expected where it stands (`three : ℕ`, `three = 3`) and is an error where none is known.
  It cannot stand in a pattern: for `f 0 = …` write `f zero = …`.
  It is written in decimal, or in hexadecimal, octal or binary as in Rust: `0x1f`, `0o37`, `0b11111`.
  A byte is written as in Rust too: `b'a'` is 97, `b'\n'` 10, `b'\xEF'` 239.
  One `_` may stand between two digits: `1_000`, `0x9e37_79b1`.
  A term does not keep how a numeral was written, so goals and type errors show every number in decimal; a syntax error quotes it as written.
- So does a quoted text, `"aλ\n"`: it is a `String` or, with one character, a `Char`, of `Prim.Native.String` and `Prim.Native.Char`, under `--allow-native-ext nat,char,string`.
  The escapes are Rust's, but a text ends on its line: no backslash carries it over.
  In a text nothing begins a comment.
  `String` has the constructors `[]` and `◌∷◌`, which a `use` line may bring beside `List`'s, or under other names (`[] as []ˢ`).
  Recurse on them for a literal's characters; `code c` is a character's number.
  A quoted text is no pattern: test in the body, as in `elim (compare (code c) b'+') [ Ordering.eq ↦ 1 | _ ↦ 0 ]`.
  `grind` and `grind_qf` don't treat a text or `String`'s `[]` as constructors, but `cc` proves `c ∷ s ≡ [] → ⊥`. No library declares `Discrete Char` yet.
  `to_list` of `text.TextBridge` (AnTT's `lib/native-text`) is shut (§4.11). The laws of `◌++◌`, `len` and their kin are their clauses:
  `append.cons` and `len.cons`, after `use Prim.Native.String.append` and `use Prim.Native.String.len`.

### 4.1b How names are spelled: snake case, and what a dash joins

One style holds in every library, the ports too. The checker does not enforce it.

- Types are `UpperCamel`, and so is a module, unless it stands beside a function of its name (`add.zero`).
  An acronym there is one word, as in Rust: `UraCat`, not `URACat`.
  A function into `Type` is a type: `OpDef`, `IsContr`.
  An instance is named as any definition is: `by_x`, `list_ord`.
  All else is snake case: functions, lemmas, fields, AnTT's constructors, keywords, as `to_list`.
  A capital, an acronym and a type's symbol are words: `count_p`, `inst_ra`, `to_ℕ`, `transp_S¹`.
- A dash joins two names: `length-drop`, `mul-eq-zero`, `to_ℕ-*`.
  It also joins a type to a name where the type has no module: `IsPrefix-mem`.
  An isomorphism or an equivalence is named as a lemma is: `PathP-Iso-Path`.
  A predicate is a type, and keeps its capital there: `All-append`, `card-StrictMono`.
  But a lemma whose name is one word is in snake case: `IsCompact.is_closed`.
  The words for operators stay in lower case: `le`, `lt`, `mem`, `subset`, `sublist`, `perm`.
  They count as names, as do `and`, `or`, `not`, `pos` and `neg`: `eq-or-lt_of_le`, `mul-pos`. `nonneg` and `nonpos` are plain words: `mul_nonneg`.
  A plain word hangs on by `_`: `add_comm`, `≤_refl`, `get_or-set_same`.
  But a type at the head of a name keeps its dash there too, as a module its dot: `Unit-prop`, `Bool-set`. A symbol doesn't: `ℕ_set`.
- Words are spelled the American way: `fiber`, `normalize`, `center`.
- There is one prime, `'`: `x'`, `ℓ'`, `filter-eq'`. The checker reads `′` as a letter too; write none.
- A lemma that would have its function's name ends in `_lem`: `of_dual`, `of_dual_lem`.
  The proof of a Rattle function `f` is `f_spec`.
- A name from Rattle source keeps its spelling.
  In a name that Rattle makes, a dash joins the parts: `loop-my_var-preserved`, `returns-in_ok`, `returns-2`, `the_row`.
  A module that Rattle makes follows the first rule: `TheVariants`.

### 4.2 Declarations, signatures, universe levels `{ℓ}`, binders, no type ascription

A declaration is a signature line followed by clauses or `name = term`.
Marks may stand in front of the signature, in the order `pattern unfoldable abbrev pub`, or `axiom pub`; `instance` goes first, and not with `pattern`.
The mark `pub` is described in §4.8, and the marks `unfoldable` and `abbrev` are described in §4.11.
A line `unfolding f g` may stand between the signature and the clauses.
Without the line `unfolding f g`, the clauses are read with `f` and `g` stuck (§4.11).
Level parameters stand in braces right after the name, in the signature only.
`f {ℓ (h ≥ ℓ + 1)}` gives `h` a lower bound: write it where you would write `(ℓ + 1) ⊔ h` throughout, and a use finds `h`.
At a use they are inferred, or written all or none, first, in braces, with commas.

```antt
const' {ℓ κ} : {A : Type ℓ} {B : Type κ} → A → B → A
const' a b = a

at_levels : ℕ
at_levels = const' {0, 0} zero zero
```

Universes are `Type 0`, `Type ℓ`, `Type (ℓ ⊔ κ)`, `Type (ℓ + 1)`, and there is no cumulativity.
Binders: `(x : A) → B`, `(x y : A) → B`, `{x : A} → B`, `A → B`.
`{x : A}` and `⦃x : A⦄` stand only among the outer binders of a signature, a constructor or a declared record's field, and among parameters and indices: elsewhere write `(x : A)`.
There is no type ascription; a typed `let x : T = e in body` or a helper with a signature serves.
Where `e` has a type of its own (a name, an application, a λ with typed binders over such a body), `let x = e in body` does without the type.

### 4.3 Implicit arguments: `{x : A}`, `f {x = e}`, `_`, "unsolved", `ImplicitNotDetermined`

AnTT solves an implicit only when something forces it, and never guesses (a tactic's match may choose one).
Still, do not write universe levels or implicit arguments in advance: leave them out, and add one when AnTT asks for it by name (`to decide it, write:`), which costs one check.
Of the ports' declarations with implicit arguments given by name, 89% check with all of them removed (measured once).
So the ports write far more of them than are needed: when you copy a neighbor's proof as a template, drop its `{x = …}`.
A level that a library still writes is mostly needed, or saves steps.
The explicit arguments that a lemma takes from its section are another matter: write them out.
With `_` for every law record or bundle, 1 declaration of 438 still checked.
Only that declaration still checked because a lemma's statement does not mention the record that proves its laws.
With `_` for the operations, units and carriers, a third of the 438 declarations still checked.
In a signature, `{x : A} →` is found at each use where `x` stands in pattern position in a later explicit argument's type or in the result.
It may also stand so in the type of an implicit that appears there whole, and not under an instance, as `a` and `b` in `{a b : A} {p : a ≡ b} → ((i : 𝕀) → B (p i)) → …`.
So is one of a type `A` with just one value, such as `Unit {0}` or a record with no field: there nothing has to determine `x`.
A variable `x` stands in pattern position when `x` appears bare, applied to variables that the type itself binds, or with each of its fields projected.
It may stand so under constructors, type formers or bound variables.
So `((n : ℕ) → P n) → ℕ` determines `P`, and `(n : ℕ) → P n → ℕ` does not, since there the signature binds `n`.
A variable `x` that appears only under an axiom, or under a definition that is shut, or stuck on it, does not stand in pattern position.
Nor does one that appears only behind a face `φ`: `A` in `[ φ ] → A`, `a` in `ℕ [ φ ↦ a ]`.
Elsewhere a use may have to give it. A dimension, a face, and a `{_ : A}` that nothing determines are refused.
At a use you may give one by name, at the place its binder has in the signature:

```antt
some_path : (a b : ℕ) → a ≡ b → some a ≡ some b
some_path a b p = ap {B = Option ℕ} some p
```

On the left of a clause `{u}` binds the implicit named `u`, and `{a = x}` binds the implicit `a` as `x`.
An instance argument `⦃o : Ord A⦄ →` needs nothing to determine it, and goes in its own brackets everywhere: `f ⦃o = e⦄`, and `⦃o⦄` or `⦃o = x⦄` in a clause or a λ.
Left out, it is the one fit in scope: a variable that `⦃ ⦄` binds, whether or not the clause names it, or a marked definition.
A clause that takes it apart, `⦃o = yes p⦄`, binds no such variable.
At a type with just one value, such as a record with no field, it is that value, also where no instance is in scope.
So a class with no field keeps no instance out: to mark some types and not others, declare the class by `data`.
An instance of `C [ φ ↦ c ]` also fits `C`. An instance of `C` fits `C [ φ ↦ c ]` if it equals `c` where `φ` holds.
The mark is `instance nat_ord : Ord ℕ` (also in `where`) or `let instance o = e in …`; from another module, name it on a `use` line.
A marked definition of a `mod _` block that has an explicit parameter is found only inside that block.
One name brings many: after `pub instances ring = (ring_monoid, ring_group, other_set)`, a `use` line that names `ring` brings them all.
Pass on members of a private module by `pub from … use` too, or goals print them as out of reach.
Only a signature or a `let` takes the mark: there is no `instance` block, and `instance c : T` under `data` declares two constructors, `instance` and `c`.
In a `pub` signature, or a body that other modules can unfold, a marked definition that fits must be `pub` or an `abbrev`.
An instance's own `⦃ ⦄` are looked up in turn, but not one that can lead back to itself without getting smaller, as `C (A × A)` under `C A`, or `C p.car` under `C (F p)`.
That one is refused if an instance on the way back may fit it: write the argument. The refusal names a way back. Two classes that give each other are such a cycle: mark one way alone.
An instance that leads back along a ladder of classes at one type former, `⦃n : NoZero (ZMod p)⦄ → Field (ZMod p)`, closes the cycle for all types: leave it unmarked.
So does one whose premise and result compute to the same size, also through the functions of a `mutual` block.
A premise's native number that is not yet computed, as in `⦃q : C (suc two) n⦄ → C 3 (a n)`, is not seen to equal the result's `3`: write the numeral.
An instance over a point, `⦃h : P A p.0⦄ ⦃k : P B p.1⦄ → P (A × B) p`, is refused at a variable `p` of a pair inside a pair: split `p` in the clause, or write the argument `h`.
Parameters in `⦃ ⦄` have no size beside others. One that the result type holds, as `m` in `⦃m : M A⦄ → C (Hom A ⦃m⦄)`, is read off the wanted type.
But if its type has at most one value it may be looked up, and so close a cycle: bind it in `{ }`.
A `⦃ ⦄` that is the wanted type itself, as from `C A` to `C (W A)` where `W A = A` unfolds, gets what the other instances give, and the two have to be equal: mark such an instance `abbrev`.
An instance's result type has to determine its other arguments.
It may not itself be an argument, or a field or call of one, as in `{A : Type 0} ⦃d : Default A⦄ → A` or `⦃p : Pointed⦄ → p.Carrier`.
Where a result type unfolds to an argument, that instance stops the look-ups at function types, `IsSet A` too.
An explicit one may stand under a shut definition, as in `NonZero (times a b)`, and is read off its call.
Where `times` unfolds, such an instance stops look-ups like `NonZero (suc k)`; so does one over a class's operator, at a type where that computes to a native operation.
An `unfolding T` line opens `T` to the instances of what it unfolds to: in the body, `*` at a type of matrices may then be the product of functions, entry by entry.
An instance out of a bundle, `⦃B : Bundle⦄ → Pt B.carrier`, serves the one bundle in scope, and stops the look-ups of `Pt` at other types there; beside two write `⦃p = M.str⦄`.
Or take bundles as explicit arguments, and write `let instance s = M.str in …`.
An instance whose premises speak of `p.0` and `p.1`, `{p : A × B} ⦃a : At A p.0⦄ ⦃b : At B p.1⦄ → At (A × B) p`,
serves a variable `p` one pair deep: write an instance at each level, or split `p` first.
Two fits that are not equal are refused, and so is a type with a blank: write the argument.
In the cases of `elim c` with no motive the instance `c` still counts, though it can't be taken: where it fits write the argument, also beside `let instance k = yes p`.
So too where it fits a premise of another instance: write that instance, `⦃m = …⦄`, or match by clauses.
Of equal fits the first is taken: variables, then other files' by their whole names, then your own. Its spelling, axioms and privacy come with it: to have another, write it.
A class that you bind serves a look-up only if it fits, or an instance in scope leads to it; else the type's own instance is taken, with no note. A binder in `{ }` or `( )` is no instance.
Where the types name another instance than the one in scope, write `⦃o = _⦄`.
`IsProp T` and `IsSet T` are looked up like any type. Two proofs are seldom equal: where two fit, or none, write `⦃s = hlevel⦄`.
An instance is abstract like any definition: mark it `abbrev` too if its fields are to compute.

```antt
record Default (A : Type 0) : Type 0 where
  value : A

instance abbrev nat_default : Default ℕ
nat_default = record { value = zero }

instance abbrev pair_default : {A B : Type 0} ⦃a : Default A⦄ ⦃b : Default B⦄ → Default (A × B)
pair_default ⦃a⦄ ⦃b⦄ = record { value = (a.value, b.value) }

abbrev default : (A : Type 0) ⦃d : Default A⦄ → A
default A ⦃d⦄ = d.value

looked_up : default (ℕ × ℕ) ≡ (zero, zero)
looked_up = refl

written_out : default ℕ ⦃d = record { value = suc zero }⦄ ≡ suc zero
written_out = refl
```

### 4.4 Tuples, pairs, Σ-types: `×` is flat, `.0 .1 .2`; `↔`; records, `open`

`(x : A) × B x` is the Σ-type.
It is flat: `(a : A) × P a × Q a` is one type with three fields `.0 .1 .2`, and differs from `(a : A) × (P a × Q a)`.
`A ↔ B` is the pair `(A → B) × (B → A)`.
`×` binds tighter than `⊎` and `∨₁` (`or_of_pairs`, below), those than `↔` and `≃`, and all of them than `→`: `A ↔ B → C` is `(A ↔ B) → C`.
Lean has `↔` looser than `→`. Here `A → B ↔ C` is `A → (B ↔ C)`, which says nothing where `A` fails; for Lean's reading write `(A → B) ↔ C`.
To use a lemma that states one, take a half: `.0` is `A → B`, as in `suc-le-suc_iff.0 h` (`le_down`, below).

```antt
Triple : Type 0
Triple = (n : ℕ) × (n ≡ n) × ℕ

triple : Triple
unfolding Triple
triple = (zero, refl, suc zero)

third : Triple → ℕ
unfolding Triple
third t = t.2

swap_iff : {A B : Type 0} → A ↔ B → B ↔ A
swap_iff e = (e.1, e.0)

le_down : {n m : ℕ} → suc n ≤ suc m → n ≤ m
le_down h = suc-le-suc_iff.0 h

or_of_pairs : {A B C D : Type 0} → A × B ⊎ C × D → (A × B) ⊎ (C × D)
or_of_pairs h = h
```

A declared record is nominal, is built by a literal that gives every field (by a tuple too, if its labels are `0`, `1`, …), and is used by `r.field`.
A later field's type mentions an earlier field by its label, and a numbered one in marks: under `0 : ℕ` write `ok : Vec ℕ «0»` (bare, `0` is the number; a part of the field is `«0».1`).
A name behind `as` binds the field in the label's place: `0 as n : ℕ`, then `ok : Vec ℕ n`.
A projection binds tighter than application: `h r.f` is `h (r.f)`.
After anything that is no name and no use of a plug-in's syntax (`⟦…⟧.f`), put the term in parentheses: `(g x).f`.
So too where a definition `r` shares its name with a module, and `r.f` is a path: `(r).f` is the field.
Records have η.
`record r { f = a }` is the literal whose other fields are those of `r`, at the type of `r`; `r` is a name, or a term in parentheses. Goals and refusals print it too.
A later field whose type names `f` must be given too, unless its type stays the same.
A label gives the field that `r.label` reads: `record r { p.f = a; p.g = b }` is `record r { p = record r.p { f = a; g = b } }`; `0.1` is written `«0».1`.
So is `record r { f = a; g = b }` if the declaration opens `p` (`open p use *`). `record { … }` names the record's own fields alone.
`open t use x, y as z, f.{a, b}` names fields of one record value `t`; `a` and `b` are fields of `t.f`.
`t` is any term whose type can be inferred, such as `M.to_semigroup` or `mk x`.
The line stands at the top level, in a `mod _` body, in a named block or in a `where` block.
The names in `t` mean what they mean where the `open` stands, also at a use under a binder of the same spelling.
Unless `t` is a variable or a definition with `.f` projections, AnTT makes a hidden definition of it, named after the first opened name (in a `where` block, `opened`).
If such a name takes a `⦃x⦄`, write it: `open pick ⦃x = e⦄ use f`, `open (pick ⦃x = e⦄).r use f`.
Goals and refusals print the opened names, `a ⊛ b`, where `t` is made only of variables, definitions, named types, calls and projections.
Else, and in any `where` block, they print the projections of `t`.
The part in which a text is cut, and a refusal that the kernel words itself, show the projections too: `(mk x).op a b`.

```antt
pub record Pointed : Type 1 where
  pub carrier : Type 0
  pub point : carrier

abbrev ℕ• : Pointed
ℕ• = record { carrier = ℕ; point = zero }

open ℕ• use point as base
```

A record type needs no name: `record { x : A; y : B x }` is a type, `record { x = a; y = b }` a value of it, and `p.x` a field.
Two such types are equal if they have the same labels in the same order, at equal types.
`A × B` is `record { 0 : A; 1 : B }`, so a tuple fits only the labels `0`, `1`, ….
`record {}` is the type with no field, and its one value.
A value needs its type, as a tuple does.
Its pattern is `record { x = a; y = b }`: it names every field, in any order, or ends in `..`, which binds nothing.
In a clause, and beneath a case's constructor, its parts may be constructors. It is no whole case of an `elim`.
Such a clause has no name for the whole value: to update it, match in a `where` function and name it outside.
If `f` matches first on a field `x` of a declared record, and neither a clause nor a type ties `y` to it, `f (record r { y = b }) ≡ f r` is `refl`.
A recursion, an indexed or higher type, a dimension argument or an earlier match on another argument can lose that: prove it by clauses.
A recursive call through the record writes every field, `f (record { x = a; y = b })`.
`open t use x, y as z` names fields of one such value `t`; an opened operator takes its fixity from a line of the block.
Without such a line it has the record's fixity, under a new name too: `◌·◌ as ◌+◌` still binds as `·`.
The pattern takes a declared record apart too, and `..` may leave its private fields out; at a field that takes implicit arguments write `_`.

```antt
far : record { x : ℕ; y : ℕ } → ℕ
far p = p.y

corner : ℕ
corner = far (record { x = zero; y = suc zero })

near : record { x : ℕ; y : ℕ } → ℕ
near = λ record { x = a; y = b }. a

sum_of : record { x : ℕ; y : ℕ } → ℕ
sum_of p = let record { y = b; x = a } = p in a + b

first_of_two : record { x : ℕ; y : ℕ } → ℕ
first_of_two p = let record { x = a; .. } = p in a

x_less_one : record { x : ℕ; y : ℕ } → ℕ
x_less_one record { x = suc a; .. } = a
x_less_one _ = zero
```

### 4.5 `data`, clauses, pattern matching, `elim`, recursion, termination, `mutual`

Parameters stand left of the colon, indices right of it, constructors under `where`.
An index may be implicit, best where a later index's type determines it: `data Le : {n : ℕ} → Fin n → Fin n → Type 0`, used as `Le i j`.
An impossible case is left out only when an index of the matched value itself rules it out: `nil` below, whose index `zero` is no `suc n`.

```antt
data Vec (A : Type 0) : ℕ → Type 0 where
  nil : Vec A zero
  cons : {n : ℕ} → A → Vec A n → Vec A (suc n)

head : {A : Type 0} {n : ℕ} → Vec A (suc n) → A
head (cons a v) = a
```

AnTT does not search a case's other arguments for one of an empty type.
Where only such an argument shows that a case is impossible, write the clause: name the argument, and let `elim i [ ]` be the clause's whole body.
Left out, the case is missing (`MissingCases`), and the refusal shows the clause to write.

```antt
data Fin : ℕ → Type 0 where
  fz : {n : ℕ} → Fin (suc n)
  fs : {n : ℕ} → Fin n → Fin (suc n)

room : (n : ℕ) → Fin n → ℕ
room zero i = elim i [ ]
room (suc n) i = n
```

Where clauses overlap the first match wins, and a catch-all is checked once for each case that it covers.
AnTT splits the leftmost argument at which every clause still in play has a constructor; if there is none, the first such clause's leftmost constructor.
So after `f zero zero = a` and `f _ _ = b`, `f zero (suc m)` and `f (suc n) m` compute to `b`, and `f n (suc m)` is stuck.
A costly body is paid for in each case: move it into a function of its own.
Nested, the copies multiply: over six kinds of token, five early exits `elim t [ some eof ↦ … | _ ↦ do … ]` are checked in every case of every case (a known fault).
A blank is solved in each copy, at its constructor: where it is found only at a variable, move the body into a function too.
Recursion is structural: a call is on a part of the clause's own pattern, at any depth; only one constructor deep if the type, or a type of its `mutual` block, has a path constructor.
Outside `mutual` it may also write the pattern's constructor or tuple again, with a part of one field's pattern in that field.
The other fields may change: `t (suc a, b) = t (a, suc b)`. Beside a call on a field itself, such a call is often refused.
A call may stop behind the argument that gets smaller, or be a section, `map (xs ⊕◌) l`; the bare name, `map f l`, is refused.
Whether a call repeats an argument or changes it is read off the call's text: to repeat one, write the clause's own variable or pattern again.
So is the argument on which a function recurses: under `f {m = suc m} (fs i)`, `f i` recurses on `i`, and `f {m = m} i` on `m`.
The two functions don't convert at a variable; where two must convert, spell their calls alike.

```antt
half : ℕ → ℕ
half zero = zero
half (suc zero) = zero
half (suc (suc n)) = suc (half n)
```

For any other recursion, such as `log2 (suc n) = suc (log2 (half (suc n)))`, recurse on one more argument that bounds how deep the calls go.
Another choice for such a recursion is well-founded recursion.
Well-founded recursion is `WellFounded.fix`, the `fix` of `std.WellFounded`.

```antt
log2_fuel : ℕ → ℕ → ℕ
log2_fuel zero n = zero
log2_fuel (suc k) zero = zero
log2_fuel (suc k) (suc n) = suc (log2_fuel k (half (suc n)))

log2 : ℕ → ℕ
log2 n = log2_fuel n n
```

A recursive call may leave out an argument that gets smaller or changes, if its other arguments or its expected type force it.
A recursive part of the pattern, as the tail `xs` of `x ∷ xs`, and `x ∷ acc` at an argument on which the clause does not match, may be left out whatever their types name.
Not where it shows only under a function that unification cannot invert: in `e (x ∷ xs) = ap (λ n. x + n) (e _)` at `sum xs ≡ sum xs` write `e xs`.
Of two parts that differ in their elements alone, as `leaf a` and `leaf b` in a section over their type, only the first may.
Else write it where its value hangs on a module's parameter, an enclosing clause's variable or a definition that does not unfold there (`NotStructural`).
Write it where its type is stuck on one of those, as the head `x` in a section over `A`.
Write it too where the call stands under a face that constrains such a parameter or variable, or where only the ends of a path say what it is (`f {n = suc n} = λ i. suc (f i)` at `n ≡ n`).
`rw` and `cc` can find a `_` before the argument of recursion, as in `f m (suc n) = rw (f _ n)`, but not one of the kinds above.
`search`, `simp` and `grind` want it written there.

For a match the order of a function's arguments seldom counts; for a recursion it can.
A match on a value of an indexed type solves a variable `m` by a term over later arguments too, unless the term names one whose type depends on `m`.
Nor does it where `m` is a function or a path, or where the later argument's type is a path type, is shut, or is bound outside the signature (a section's parameter, an outer clause's variable).
Nor where the later one stands only under a shut definition, a native operation (`n + 1`) or a variable bound outside the signature.
The refusal says what to move, or what helper to write (`IndexEquationNotSolved`).
A recursion on such a value binds again every argument from the first index variable on.
So what the type's parameters name is declared before the indices.
With `{n : ℕ} {A B : Type 0}` the function below is refused (`NotStructural`): `A` is to be declared before `n`.

```antt
vmap : {A B : Type 0} {n : ℕ} → (A → B) → Vec A n → Vec B n
vmap f nil = nil
vmap f (cons a v) = cons (f a) (vmap f v)
```

A type cannot hold itself inside another type, as `node : List T → T` (`NestedRecursion`): declare a copy of that type with it in a `mutual` block.
Or take the fixed point from the library: `std.Former` and `std.Mu`, or `std.Sorted` for types that hold one another.
Their first lines list what they have, `crates/antt/tests/formers/` has worked files, and a `pattern abbrev` names each case.
Prefer the copy: clauses over `Mu` cost 20 to 30 times as much to declare, and computing on a value moved by `subst`, `rw` or `coe` meets the step limit (a known fault).

In a `mutual` block of functions each function matches one argument of a data type on which the calls between them recurse; it may match others too, and call itself on a part of one.
Those types are one type, or types of one `mutual` block of types, at the same parameters; a type may go without a function.
A parameter may be a term over arguments that every call passes on, as in `Tree (A × B)`.
Several functions may match on one type.
A call of another function of the block is made, like a recursive call, on a part of the pattern at that one argument.
That part may lie several constructors deep, also through the types of a `mutual` block, if none of them has a path constructor.
So keep in the block only functions that call each other: a helper that never calls back goes before it.
The functions' types stand in one universe `Type κ`: the other arguments count with the result, but not the matched one or what its type's parameters name.

```antt
mutual
  even : ℕ → Bool
  even zero = true
  even (suc n) = odd n

  odd : ℕ → Bool
  odd zero = false
  odd (suc n) = even n
```

`elim` is the one matching expression. It has three forms.
`elim [ … ]` is a function: against the type `(x : T) → B` each case's goal is `B` with the case's pattern for `x`.
It needs that type from outside, and is read alike wherever it stands: as a whole body, as an argument, under a λ, as the value of a typed `let`.
`elim t [ … ]` is that function at the type `T → G`, applied to `t`, where `G` is the goal.
So it leaves the goal alone: `G` stands in every case as it stands outside, whether `t` is a variable or any other term, and also where `G` names `t`.
Where the goal must change with `t`, write the function form, state the motive, or write clauses.
`elim t as (λ x. M x) [ … ]` states the motive: `M x` is the goal with `x` for the scrutinee, and each case's goal is `M` at the case's pattern.
With a motive every constructor has a case, or a catch-all covers it: none is ruled out by an index.
On a type of a `mutual` block of types, one motive is that type's, and nothing is computed at the others.
`elim t as P Q [ … ]` has a motive for each type of the block, in declaration order, and cases for each constructor of each type, or a catch-all; a nested pattern names no hypothesis.
In such an `elim`, `(f → h)` names the hypothesis of a recursive field of any type of the block.
`suc (n → ih)` names the induction hypothesis.

```antt
pred : ℕ → ℕ
pred = elim [ zero ↦ zero | suc n ↦ n ]

is_zero : (n : ℕ) → Option (n ≡ zero)
is_zero = elim [ zero ↦ some refl | suc m ↦ none ]
```

Written `is_zero n = elim n [ … ]`, it is refused: in the case of `zero` the goal is still `Option (n ≡ zero)`, and `refl` does not fit (`TypeMismatch`).
On a scrutinee the form serves where the goal does not hang on the scrutinee. With the motive the goal follows it.

```antt
or_one : ℕ → ℕ
or_one n = elim n [ zero ↦ suc zero | suc m ↦ suc m ]

is_zero' : (n : ℕ) → Option (n ≡ zero)
is_zero' n = elim n as (λ x. Option (x ≡ zero)) [ zero ↦ some refl | suc m ↦ none ]
```

`elim x [ … ]` is the eliminator of `x`'s data type: a fold over `x`, and no case split.
Nothing outside the cases' own binders is refined: inside a case every other variable means what it means outside the `elim`, also one that is equal to `x`.
Below, `j` is the whole `m` at every step, so `fold_3` holds: three steps of 1 + 3.
Whoever reads `suc k` for `j` expects 9, and `fold 3 ≡ 9` by `refl` is refused.

```antt
fold : ℕ → ℕ
fold m = let j = m in elim m [ zero ↦ zero | suc (k → hk) ↦ suc (hk + j) ]

fold_3 : fold 3 ≡ 12
unfolding fold
fold_3 = refl
```

That misreading lies nearest for `x` itself, so without an `as` motive AnTT refuses a use of `x`'s own name inside the cases (`ScrutineeInCase`).
Only a recursive call may take `x`, at the argument that gets smaller, and not where a case names its hypothesis.
For the matched value, write the case's pattern.
If an inner case, a `let` or a `λ` has bound one of its names anew, rename that one first: the refusal quotes the pattern all the same, and it then means another value.
The type of a variable bound before the `elim` has the unmatched value.
To write that type, put `_` for `x` where the rest decides it, or give the `elim` a motive, `elim x as (λ y. T) [ … ]`.
There `T` is the type of the whole `elim`, with `y` for `x`.
If the type of `x` has indices, the motive binds them first, implicit ones too: `elim v as (λ i y. T) [ … ]`.
The check is a guard with gaps: another name for `x`, such as `j` above, can pass it.

All that is in scope where an `elim` stands is fixed, so no index equation of a case solves it.
An implicit argument that comes next in the signature is in scope there too, named or not: no case of `elim t [ … ]` binds or refines it.
So a hypothesis `(r → h)` stands at that very argument: to use it at another, write clauses or a motive, or make the argument explicit.
At `v : Vec A n`, with `n` in scope, `elim v [ nil ↦ … | cons a w ↦ … ]` is refused: `zero = n` cannot be solved (`IndexEquationNotSolved`).
Write clauses, or the function form where the index is one of the implicit arguments that it opens, or the motive:

```antt
len : {A : Type 0} {n : ℕ} → Vec A n → ℕ
len v = elim v as (λ k w. ℕ) [ nil ↦ zero | cons a (w → h) ↦ suc h ]
```

A function whose whole body is `elim [ … ]` has no clause patterns, so a call of the function itself in a case is on no part of a pattern (`NotStructural`).
Name the hypothesis, `suc (n → ih)`, or write clauses.
To name one, bind on the left each implicit before the matched argument that its type does not name.
That binds the implicits before it too, so declare it before the indices: `f {B} = elim [ … ]` serves at `{A B : Type 0} {n : ℕ} → Vec A n → …`, and not at `{A} {n} {B}`.

A hypothesis `h : Q t` that must change with `t` is matched together with `t` in clause form, or moved into the goal.
An `elim` without a motive needs its type from outside, so it cannot be applied to `h` directly (`CannotInfer`). With its motive it states its type, and can:

```antt
pred_pos : (n : ℕ) → ¬ (n ≡ zero) → ℕ
pred_pos n h =
    (elim n as (λ x. ¬ (x ≡ zero) → ℕ) [ zero ↦ λ h'. absurd (h' refl) | suc m ↦ λ h'. m ]) h
```

To match on a computed value and keep the equation between it and the constructor that it was matched to, hand the value and `refl` to a helper by clauses: in each clause `e` is that equation.

```antt
half-pred : (n : ℕ) → ¬ (half n ≡ zero) → (m : ℕ) × (half n ≡ suc m)
half-pred n h = go (half n) refl
  where
    go : (k : ℕ) → half n ≡ k → (m : ℕ) × (half n ≡ suc m)
    go zero e = absurd (h e)
    go (suc m) e = (m, e)
```

A typed `let` may bind the helper, in the function form: `let go : … = elim [ zero ↦ λ e. absurd (h e) | suc m ↦ λ e. (m, e) ] in go (half n) refl`.
One that binds the value does not serve: after `let x : ℕ = half n`, the cases of `elim x` bring no equation and leave the context as it was.

The helper's equation then rewrites the goal, `rw e t` (§4.9).
Below, `pick n ≡ zero` shows no `half n`, and `rw e` finds it in what `pick n` computes to.
Where the value stands only in a clause that has not fired, `rw e` finds no occurrence; if `rw (e, g)`, with the function in the list, reaches it, the refusal says so.

```antt
pick : ℕ → ℕ
pick n = elim (half n) [ zero ↦ zero | suc k ↦ n ]

pick-zero : (n : ℕ) → half n ≡ zero → pick n ≡ zero
unfolding pick
pick-zero n e = rw e
```

A `pattern abbrev` names a pattern: its call must compute to constructors and tuples that hold each explicit argument; one may stand a second time where matching forces that place.
It holds no path constructor, no record with named fields and no native literal; the native `zero`, `suc zero` and `[]` count as literals.
Used as a pattern it takes explicit arguments only: no `{x = p}`, no `⦃x = p⦄`, and no parameter of its `mod _` block, which outside the block the matched type has to tell.
The name matches as a constructor's does (a tuple's heads no `elim` case), and a goal shows it where the text wrote it or a pattern matched on it.
One that stands for a tuple, has an `unfolding` line, or takes a level or a `⦃x⦄` is shown only where the text wrote it.
If it has an `unfolding` line, a function that matches on it, or passes it in a recursive call for its constructors, names it, or what that line names, on its own line.
A `data` or `record` declaration and an `open` line have no such line: write the constructors there.
A recursive call may write such a name where it could write the pattern that the name stands for.
A missing case is proposed by such names where they cover it.

```antt
pattern abbrev two+ : ℕ → ℕ
two+ n = suc (suc n)

less_two : ℕ → ℕ
less_two zero = zero
less_two (suc zero) = zero
less_two (two+ n) = n
```

### 4.6 `where` helpers, `let`, `do`

A `where` block follows a body, indented.
Each helper needs a signature, sees the clause's variables, and is in scope for the body and for later helpers.
A helper does not see the function it hangs under.
So make the recursive call in the clause's own body and pass the result in, as in `go (f n) y`.
Alternatively, pass the recursive call in as a function, as in `go (λ k. f n k) y`.
Pass the call as a function where the helper varies an argument of the call.
A call passed as a value is made only if the helper reads it (`primer-pitfalls.md` §6.7).
A declaration is elaborated together with all its helpers, under one step limit.
Where a proof is long or near the limit, make its helpers top-level declarations without `pub` (§4.8).
Hand each such helper the variables that the helper uses.
On the proof's `unfolding` line, name each helper that the proof computes with (§4.11).
A `where` helper unfolds in the declaration that it hangs under, but a top-level helper does not.
Each top-level helper then has a limit of its own (`docs/slow-checks/0-where.md`).

```antt
twice-half : ℕ → ℕ
twice-half n = let h : ℕ = half n in h + h
```

`do` opens a block of statements, one to a line at one column, or several to a line with `;` between them.
It is sugar for whatever `◌>>=◌` and `◌>>◌` are in scope where the block stands; `do` itself inserts nothing, and a `⦃x⦄` of those operators is looked up as at any use.
`x ← e` followed by the rest is `◌>>=◌ e (λ x. rest)`.
In `x ← e`, `x` is one explicit binder of a λ: `x`, `_`, `(x : A)`, `(x, y)` or a record's pattern.
`e` followed by the rest is `◌>>◌ e rest`.
`let x = e` holds for the rest.
The last statement is an expression.
A nested action `(← e)` inside a statement saves the name: `f (← e)` is `x ← e` just before that statement, and then `f x`.
The actions of a statement run before it, from left to right, one inside another first.
An action may stand in an application or beside operators, in brackets, a tuple, a list, an implicit argument or a record's value.
It may also stand on either side of `A → B`, and be what an `elim` matches on: `elim (← e) [ … ]`.
No arrow or operator guards it: in `P → f (← e)` it runs whether or not `P` holds.
A goal there shows what the action gave by a name marked "not in scope": to use it, write `x ← e` as a statement, and `x` for the action.
Under anything that binds or assumes (a `λ`, a `let … in`, `(x : A) →`, `[φ] →`, a case) it is refused: there write `x ← e` as a statement, or a `do` block.
In a tactic's call and under `unfold … in` it is refused too.
The block ends at a line left of its statements, or at the closer, `,` or `|` of the bracket around it; a clause's `where` may stand at the statements' column.
A `;` is the innermost open block's, so in `do a ; k λ r. do b ; c` the inner block takes the rest of the line.
Only directly in the braces of `record { … }` or `record r { … }` is it the record's, and ends the block: `record { f = do a ; g = b }` has two fields, and `record { f = (do a ; b) }` has one.
It stands between two statements: a block does not end in one, and a statement that begins a line at the column has none before it.

```antt
abbrev State : Type 0 → Type 0
State A = ℕ → A × ℕ

◌>>=◌ : {A B : Type 0} → State A → (A → State B) → State B
◌>>=◌ m f = λ s. let (a, s') = m s in f a s'

tick : State ℕ
tick = λ s. (s, suc s)

two_ticks : State ℕ
two_ticks = do
  a ← tick  -- a statement a line, or `;` between them as below
  b ← tick
  λ s. (a + b, s)

two_ticks' : State ℕ
two_ticks' = do a ← tick; b ← tick; λ s. (a + b, s)
```

### 4.7 Sections: `mod _ (params) where`, assumptions, structures as parameters

`mod _ (params) where` generalizes every declaration inside over the parameters.
A `mod _` block with parameters must declare a definition, an axiom, a `data` or a `record`, perhaps in an inner block: one that does not is refused, also if it holds a `ruleset`.
Inside the block a sibling is used as it is written, and AnTT prints it so.
So is a constructor in a term: bare or as `T.c`, it has the block's parameters. At other parameters write its whole path, `toy.Toy.T.c`, also in place of a list literal.
So a `map` inside the type's own block, or under the file's `mod … where` line, from `T` to `toy.Toy.T {A = B}`, builds its result by whole paths; or declare it below the block.
Patterns stay bare, and an operator goes in prefix form: `map f (x ∷ xs) = lib.L.◌∷◌ (f x) (map f xs)`.
Where it stands at something other than the block's own parameters, AnTT prints its whole name and all its arguments (`toy.Toy.f zero`).
That whole name can be written there too: inside the block the module's whole path takes the block's parameters as arguments.
A constructor's takes none, so a type has to tell them: where none does, as in `drop lib.M.nb`, write the bare name.
From outside it takes the block's explicit parameters first, in order: `Toy.antt`'s `units_agree hu hv` is `units_agree ◌⊓ᵗ◌ tri_meet hu hi_unit` at the instance.
A parameter named as an operator (`◌⊓◌`) is used infix once the block declares its fixity.
The libraries pass structures this way: a law record over explicit operations, taken as a section parameter.
A header line `mod M {ℓ} (A : Type ℓ) where` in `M.antt`, with no indented body, makes the whole file one section.
`from M {ℓ} use f` and `use M {0} as N` apply such a module: `f` means `M.f {ℓ}`, and `N.f` means `M.f {0}`.
With levels alone, give one for each level parameter, with commas between them and no `_`.
`from M G use f` gives terms too: every explicit parameter, as in a call; levels and implicit arguments are solved at the line.
In the header such a line is read after the `mod … where` line, whose types cannot use its names; nor does it cover a glob's name.
Such a line may also stand among declarations, in a `mod _` block too; its names then hold to the end of the block, and a fixity line there may name them.
If one such line brings an item under a name and a later one a module, or the reverse, a path that begins with the name is refused above the later line.
Levels that you write after such a name are the item's own.
A constructor gets nothing from such a line: the type that is expected gives its parameters, while inside its own block it has the block's.
The whole path to the module that declares `f` passes nothing.
`pub from M {ℓ + 1} use f` passes the name on at that level, and whoever takes it from your module gives your module its arguments.
`pub from M .. use f` makes your module take what `M` takes: a client gives it that, or nothing. Such a file has no `mod … where` line and declares nothing.
Its `..` lines name one module, or several that take as many levels and no terms.
A facade over several modules at the same parameters is a file that has them, not a named block.
Below its line `mod F (G : Monoid A) where` its header holds `pub from M G use f` and `pub from N G use g`.
What `use M G as N` gives reaches the items and the named blocks of `M`.
It does not reach a child file, nor a module that `M` passes on without arguments: the names of one that takes terms are refused there, so apply it by a line of its own.
An `unfoldable pub from` line lists only names that can be unfolded; the others go on a line without the mark.

`mod X (params) where`, with declarations indented below it, is a named block.
Below it write `X.f`, or bring names back with `from X use f`; so too its instances, which are not looked up outside it until a line names them.
Another file brings the block by `use lib.M.X`, also where it has the type `X` by `from lib.M use X`.
In all its openings a name means one thing: what a later opening declares hides an outer name in the earlier ones too, a library or a child of that name included (write `package.`).
Constructors go on sharing a name; one that a lemma hides is written `T.c`.
A later opening stands in the same file and the same `mod _` as the first; an inner block is opened again inside its outer one.
It leaves out a parameter that is written `_`, which its declarations still take; `antt info` shows the first line.
To add to another file's block, open one of that name and gather the old names in it: `pub from lib.M.X use f, g`.
`from X t use f` applies a block, below its last opening, and `from lib.M.X G t use f` gives the file's arguments first; after `use lib.M G as N` it is `from N.X t use f`.
Inside `X`, `f` and `X.f` are at the block's parameters; at others write the whole path, `lib.M.X.f`, which takes them all.
What is `pub` in a block mentions nothing private, even if the block is private.

### 4.8 Modules and imports: `use`, `from`, `mod`, `pub`, private names, the prelude `Prim`

A file's header stands above every declaration, fixity lines included, and holds its `use` and `mod` lines.
Below it a `use` line has to apply a module (§4.7), stand in a named block or begin at one.
A `mod _` block may also hold `from M use x`, which brings new names alone, to the end of the block.
A `use` line is an import of either form: `from M use …` for items, `use M` for a module.
`from M use a, b as c, N.d` brings in the name at the end of each path, here `a`, `c` and `d`, and `as` renames.
An item always stands in such a list, one alone too: `from M use a`.
The list has no brackets and does not nest; a long one goes on indented lines, and a comma may end it.
A line that begins with `use` names a module, `use M.N`, and is refused for an item, `use M.a`.
Older text writes `use M.{a, b}` for `from M use a, b`, and `use (M t).{a}` for `from M t use a`. Those are still read: write the new forms.
A name in the list is an item, and is refused for a module: write `use M.N`, not `from M use N`.
Where the name is a module's, that module's names are written through it: after `use std.Nat`, `Nat.zero-add`.
A path goes on down from there to the modules below, by their `mod` lines: after `use std.Circle`, `Circle.Winding.winding-loop`, with no line for `Winding`.
So too behind an `as` name (but see §4.7 on `use M G as N`), and more than one step down.
A `mod` line without `pub` stops it, as it stops a `use` path, and the refusal says so.
`Prim.Axiom.lem` is read with no `use` line too.
A `mod` child of the module that you write in heads a path too: under `mod kid`, `kid.x`, with no `use` line.
Where something hides a library's name, a child, an `as` name or a name of the prelude too, begin the path with `package`: `package.std.Nat.zero-add`.
Behind `package.` the next name is read among the libraries and `Prim` alone, whatever the file binds, on a `use` line too; `package.c` is the root of your own library `c`.
Name no block `«package»`: beside its operators, an operator behind the keyword is read as the block's.
`package` is a reserved word: a thing of that name is written `«package»`.
A native extension's module is named by its path too, `Prim.Native.Nat.ℕ`, where the extension is enabled.
The only glob is of a module below your own, at any depth: `from Basic use *` in `c/Set.antt` brings every `pub` name of its child `c.Set.Basic`.
`pub from Basic use *` passes them on, so that others write `Set.x`.
Any other glob is refused, and so is one below the header, in a named block too: list the names, or bring the module in.
It brings items, constructors too, and the modules that the child passes on by `pub use`; not the child's own `mod` children or named blocks, and not syntax, but an operator comes with its fixity.
Whatever your file names itself covers a glob's name of that spelling, in whichever order the lines stand (but see §4.7 on lines that give terms).
That is a declaration, further down too, but not one in a `where` block or a named block; a `use` line that names it; a `mod` line.
A glob's name covers the prelude's: a child's new `pub` name can change what your file's own text means, with no word from AnTT.
Two globs that bring two different things under one name are refused, unless both are constructors; a `use` line that names one of them settles it, and so does a declaration.
`unfoldable pub from Basic use *` passes on the right to unfold wherever the child marks a definition `unfoldable`.
A thing that is itself named `*` is written `from M use «*»`.
In the header a `use` path cannot begin with a name that only a glob brings.
A glob's name that is spelled like a library which another `use` line begins with is refused: write that line behind `package.`.
For a line below the header, that line is refused instead.
To bring in one more name, add a line `from M use name` below the others; there is no need to read a list and merge it in.
A `use` line's path begins with `package`, or with one of four things, and the first of them that has the name wins.
A `mod` child or a named block of the module that you write in; a name that another `use` line brings (`use c.M as Q`, then `from Q use x`);
a library's name, your own or the key under which `"mounts"` lists a dependency (`from std.Path use ◌≡◌, refl`); or `Prim`.
In a named block the first name is read in the block first, then further out.
A sibling, or a module at the top of your own library, is written through the library: `from c.Top use T`.
Declare nothing that is spelled like the first name of a `use` line which means a library, or begin that line's path with `package.`.
A `pub` item can also be written by its module's whole path, library first, with no `use` line: `toy.Toy.IsMeet`.
So a printed `toy.Toy.IsMeet` can be written back as it stands, if `toy` means nothing else where you write it.
In `toy/Toy.antt` itself the path names any item that is declared above, private or not, whatever nearer name is spelled like it.
Inside a `mod _ (Γ)` block that declares the item, the path takes Γ as arguments, as it does in another file; the bare name stands for the item at the block's own Γ.
The library is your own, or one that yours declares, and the file then depends on that module as if a `use` line named it.
Shorter: `IsMeet` after `from toy.Toy use IsMeet`, or `Toy.IsMeet` after `use toy.Toy`.
A constructor can be written behind its data type, as in `ℕ.zero`, wherever you can write the type.
If a constructor has the name of a definition that AnTT derives for the type, the definition takes a prime behind its word, as many as it needs: `W.below'`, `W.ap'_c`.
A constructor cannot be written behind its data type inside the type's own declaration or inside the type's `mutual` block.
Outside their file AnTT prints a constructor behind its data type where two types of one module share the spelling of that constructor.
In a file whose constructor shares its spelling with an imported one, it prints the imported one so, if the type can be written there.
A name of the file's own module is written bare, or, below its declaration, by that module's whole path; the path without its library's name is not read.
A file brings a module in under one name: `use A.X` beside `use A.X as Y` is refused, unless one takes other levels or gives terms (§4.7).
A name and a module may share a spelling: `use c.List` and `from c.List use List` stand together, in either order.
`List` alone is then the type.
`List.x` is the type's member `x` if it has one (a constructor, a field, a derived definition such as `List.below`), and else the module's `x`, as in `List.map`.
A longer path, `List.Sub.f`, goes to the module; if `List.x` is a value, `List.x.f` is `(List.x).f`.
A name of the module that a member covers is written `package.c.List.x`, or behind another name for the module (`use c.List as L`, in place of `use c.List`).
A warning at the `use` line names such names.
A constructor has no members, and neither has a definition.
So beside a module of its spelling the bare name is the item, and before a dot the module answers.
A module may also be spelled like a type of the prelude, whose members then come first: after `use c.Dec`, `Dec` is the prelude's type, `Dec.yes` its constructor, and `Dec.x` the module's `x`.
Under `mod Dec` the child alone answers behind the dot: write `Prim.Dec.yes`.

A name can be named in its own module and in the modules below that one.
`pub` opens it to everybody who can name the module: each module on a path must itself be nameable from where you stand (`pub mod`, unless you are in its parent or below that).
It stands in front of a signature, `data`, `record`, `ruleset`, `instances`, `unfolding K = …`, a field or an `open` in a record's body, `use`, `from` or `mod`.
In a `mod _` or `mutual` block it stands on each declaration, never on the block.
Constructors go with their type.
A record's fields are marked one by one (`pub val : ℕ`).
Outside the record's module and the modules below it, a field without the mark cannot be projected, opened or named, and no `record { … }` written there can build a record that has one.
That is a rule about what a text writes: a value of such a record can still reach a term by other roads, and a module that wants more states it in a type (`packaging.md` §1).
`pub from M use a` passes a `pub` name on as a name of your module (`unfoldable pub from`, if those who get it from you may also unfold it: §4.11).
In a module one name means one thing, but for constructors of two types outside one `mutual` block.
A declaration spelled like a name that a `use` or `mod` line brings is refused, unless in a `where` block, or where a named block holds one of the two and not the other.
Rename the declaration, or bring the other name in under another with `as`.
A constructor may share its name with constructors that a `use` line names (not a `pub` one); an operator keeps the fixity that was brought, so it needs no fixity line.
But a definition may be spelled like a child: beside `pub mod min`, `min` and `from P use min` are the definition, `min.zero` and `use P.min` the child.
What the prelude brings can be hidden, by a declaration or a `use` leaf of that spelling, and so can what a glob brings.
A declaration hides the prelude's name in the whole file: above the declaration the name is refused, and `Prim.x` is the prelude's.
An `open` line takes its names in its whole block: above the line they are refused, unless a binder or a nearer block has them.

A file is a module because its parent's header says so.
`src/Lib.antt` is the library's root module and is named as the library; `mod A` or `pub mod A` there makes `src/A.antt` a module, and `mod B` in `A.antt` makes `src/A/B.antt` one.
A module's file may also be `Lib.antt` in its own folder, `src/A/Lib.antt` for `A`; two files for one module are refused, and no module is called `Lib`.
So a new file is a file and a line: a file that no `mod` line names is refused in a check of it or of its folder, and the refusal gives the line to add.
A child may also be a library that `"mounts"` puts at the child's path (`packaging.md` §2.2); no glob reaches it.
A `mod` line loads nothing: a parent that wants a child's names writes a `use` line like anybody.
A file is checked as a whole, so a child's file comes wholly before its parent or wholly after it: the imports decide which, and they may not form a cycle.
Of a parent and its child only one may `use` the other, or name an item of it by a path.
Only a named block, `mod X where` with a body, stands in the middle: it sees what is above it and is seen below, as a part of its file (`packaging.md` §1.1).
Private fields and the right to unfold go by the file, not by the block.
The prelude `Prim` is open in every file.
The prelude `Prim` provides `IsProp IsSet ⊥ absurd ¬◌ Dec yes no Discrete ∥◌∥₁ ∣◌∣₁ squash₁ Unit tt Id J Path` and more.
The text of the prelude `Prim` is `crates/antt-elab/prelude/Prim.antt`.
The text of `Prim.Axiom` is `Axiom.antt` beside it.
It has the axioms `lem` and `ac` (`from Prim.Axiom use lem`), their types `Lem` and `Ac`, and `resize`, which is proved from `lem`.
A name with a type and no definition is `axiom f : A`. It is not proved: a check of the file that declares it, or of anything that rests on it, lists it.
The check is refused unless `antt-project.json` has the whole name in its list `"axioms"`, or `--allow-axioms` names it.
The verdict is then `accepted:with-axioms`. The whole name begins with the library's own name, wherever it is mounted.
The list goes by names: an accepted axiom whose type changes stays accepted. `antt type FILE NAME`, at the file that declares it, prints what it states.
`Ac` implies `Lem` at every level (HoTT Book Theorem 10.1.14). So `ac` alone proves excluded middle, and such a proof lists `ac` alone.

### 4.11 "does not unfold here": `unfolding`, `unfold … in`, `abbrev`, `unfoldable` (opaque, abstract, sealed)

A definition's clauses are shut to everything, the rest of its own file too: `f x` is stuck, and two calls are equal when their arguments are.
A declaration that needs the clauses says `unfolding f` (or `unfolding f g`) on a line of its own, directly under its signature.
Its body is then read with `f` unfolded.
Its signature is not, ever.
`unfold f g in e` opens `f` and `g` for the one expression `e`.
`unfold f g in e` can be used in a signature too.
For example, take a shut `plus` that matches on its first argument.
`lemma : (n : ℕ) (e : D n) → unfold plus in (◌≡◌ {A = D (plus zero n)} e e)` is a statement that is well formed only where `plus` computes.
The whole equals `e` only where `f` and `g` unfold; elsewhere it is a stuck constant, shown as `lemma.@unfold-1 n e`, which no text can write.
Among arguments a goal shows it as `_` if its type plainly has one element at most.
So whoever uses such a lemma names `plus` on its own line, or hands the lemma on as it is.
A `pub` lemma of this kind needs `plus` to be `unfoldable pub`.
As a term it needs a type to be checked against (a typed `let` gives one); as a type, what follows `in` must be in some `Type ℓ`.
A blank in that type is for the text around it to decide, later text too: `(unfold plus in refl) ∙ p` is fine. What follows `in` decides none, but for a level.
It can use the result of a recursive call, which it then takes as an argument, but not a call that names a variable bound inside it: hand that result to a `where` function that holds the form.
It cannot stand in the parameters of a `mod _` block.
What else is refused for now: `docs/elaborator/s4-bidirectional-rules.md` §4.15, "Not yet".
`abbrev f : A` is the exception: such an `f` unfolds everywhere, so on a line its name is idle (a note says that it can go).
Mark what a signature has to compute with, like a type-valued function, and little else.
An abbreviation that has an `unfolding` line of its own unfolds only where all that its line names does, so to name it on a line does something.
Who may say `unfolding f`: the module that declares `f` and the modules below it.
`unfoldable` lets whoever can name `f` say it, so it goes with `pub`: `unfoldable pub f : A`.
On an `abbrev` that has no `unfolding` line the word is refused.
The marks stand in the order `pattern unfoldable abbrev pub`, on the signature's line (an axiom takes only `instance`, `axiom` and `pub`; `instance` goes first, and not with `pattern`).
Where `pub from M use f` passes `f` on, that line begins `unfoldable pub`, or those who get `f` through it cannot unfold it.
Otherwise prove what users need of `f` as lemmas.
`rw` and `simp` take such a lemma like any other.
What unfolds `f` is shut with it: the lemma's own proof is stuck wherever `f` does not unfold, and to unfold a definition is to unfold whatever its own line names.
Other modules can come to see the body of an `abbrev pub` or an `unfoldable pub` definition.
So that body may name no private definition that stays shut for them.
The refusal says "`p` is private and `x` is `abbrev pub`, so other modules would meet a name that they cannot write", with the mark that `x` has.
A private `abbrev` is allowed there, and so is a private definition on the `unfolding` line.
What is allowed so unfolds for them, so its own body is held to the same, and so on: to name `p` on the line asks the same of what `p` names.
The body of a `pub` definition on the line of an `unfoldable pub` one counts too.
An `abbrev` with a line of its own is allowed only where what its line names unfolds.
An `unfold g in e` there needs `g` on the line too, or they would meet the stuck constant that it makes.
A field of the body, `law = unfold g in e`, needs only an `unfoldable pub` `g`, if its type has one element at most by η, as a negation or a record of such has.
Only λs, `let`s, record values and tuples may stand around it, no match or call, and it has to use the variable of each λ in a field. Goals show it as `x.law`.
The signature may have no `unfold … in` then.
A line shuts an `abbrev pub` wherever `g` is shut; to keep it open, move the `unfold … in` into a `pub` definition of its own.
The ways out: mark `p` `pub`; mark it `abbrev`; name it on `x`'s `unfolding` line, if `x` is `unfoldable` or has a line already; or take the mark off `x`.
The signature of every `pub` declaration is held to it as well, abstract ones too, and nothing unfolds there but an `abbrev` with no line.
What AnTT fills in counts too: a private lemma that `search` takes from a `ruleset` is refused in both places.
A private `instance abbrev` that a look-up finds there is held to the same as if you had written it.
A private data type, record or constructor has no body, so it stands in neither place; a constructor in a pattern is not looked at, nor is a type that AnTT fills in.
A private field's label is not held to this: it passes, and other modules' goals show it as `r.‹private …›`.
What AnTT fills in from that field's type passes too, and so does what it fills in from the type of a private definition.
Privacy is about names: if `T` is an `abbrev pub` for a `pub data Q` of a private module, `grind` may build a `T` by `Q`'s constructors. To hide them, leave `T` abstract.
A `mutual` block of functions unfolds as a whole.
The keywords `unfoldable` and `abbrev` stand on the `mutual` block (`unfoldable mutual`), not on the members of the block.
The `unfolding` line of a `mutual` block stands first inside the block.
To name one member of a `mutual` block on an `unfolding` line is to unfold all the members of the block.
A line first in a `mod _` block is added to the line of each definition inside, but not to an `abbrev`'s.
Whoever unfolds a definition of the block unfolds those names too, whether it needs them or not.
The line often has to name a definition that the proof never writes.
Suppose the check looks through `foo` and then through `bar`.
Suppose also that `foo`'s body mentions `bar`, and that the `unfolding` line of `foo` does not name `bar`.
In that case, name both `foo` and `bar` on the proof's `unfolding` line, `bar` by its whole path or after a `use` line that brings it.
To run a function on values, as `f 3 ≡ 7` by `refl` does, the line names all that `f` computes with; the note under the refusal gives those names, if they are no more than some 80.
Write such a list once, `unfolding K = (f, g, h)`, and let each example say `unfolding K` or `unfold K in e`.
`K` is a name for lines alone, and no term. It stands at the top of a file or of a `mod _` block (one with parameters must hold something else too), and may list other such names.
With `pub`, whoever can name `K` may unfold all that it lists, private names too, so what those show is held to the rule above. `unfoldable pub from` passes it on.
What it buys: an edit to the clauses re-checks only `f` and the declarations that unfold it, and a comparison that meets `f` fails at once where it would have unfolded both sides.
When the declaration itself names `f`, a `TypeMismatch` that shows `f` usually says that `f` does not unfold there.
A goal under the line has the line `unfolding f` beneath its context, and still shows `f` by its name.
The rules: `docs/elaborator/s4-bidirectional-rules.md` §4.14.

```antt
twice : ℕ → ℕ
twice n = n + n

twice-zero : twice zero ≡ zero
unfolding twice
twice-zero = refl

twice-zero' : suc (twice zero) ≡ suc zero
unfolding twice
twice-zero' = rw twice-zero refl
```
