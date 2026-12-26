*Part of the AnTT elaborator specification; [`README.md`](README.md) in this directory is the entry and indexes the chapters.*

## 4. The bidirectional rules

`e ⇐ A` checks, `e ⇒ A` synthesizes, `↝ t` is the kernel's term.
"`A` is `H`" speaks of the head form of `A`, definitions unfolded; "as it stands" unfolds none.
A type is *open* if its head form is stuck on an unsolved blank or hole (s5 §5.9, B3).
`A ≡ B` is a comparison of s5: it solves what is forced, and may wait.
✗ names the code of a refusal (`codes/` has each code's kind and fields, and those that a rule leaves unnamed); ✗w is one that waits first (R4.5.12).
A refusal stands at the rule's whole term unless @ says otherwise.
The rules have the shape of cooltt's refiner, the cubical form of Slattery–Sterling's judgments.
Code: `antt-refiner`, whose comments cite these sections.

### 4.1 Judgments, context, and the discipline

- R4.1.1 A context has terms `x : A`, definitions `x : A = v`, dimensions, cofibration variables and unnamed proofs.
  The judgments are **check**, **synth**, **type** (a type and its sort: Kan `ℓ`, a pretype, or the binder sorts `𝕀`, `𝔽`, `[φ]`), **dim** and **cof**.
- R4.1.2 **check**, in this order: an implicit place of the signature (R4.11.6); `unfold … in` (§4.15); `A` a subtype (R4.8.3) or `[φ] → B` (R4.4.5); the rule of `e`'s form; else the mode switch.
- R4.1.3 **The mode switch.**
  `e ⇒ A′`.
  If `A′` is a subtype or `[φ] → B`, the proofs and `out`s are put in first (not at a hole's type): check has entered these in `A`, and no blank is solved by one.
  Then `A′ ≡ A` ✗ `type-of-a-term`.
- R4.1.4 Whether a type is a binder sort, a subtype or a partial type is asked as it stands: these lie in no universe, so no call of a definition is one.
- R4.1.5 **type** of a term that is no former: `e ⇒ S`, unwrapped as in R4.1.3, `S` is `Type ℓ` ✗ `not-a-type`.
  If `S` is open, the term waits behind `Type ?ℓ` inside a check, and is refused outside one, or at a hole's type ✗w `whether-it-is-a-type`.
  But `S ≡ Type ?ℓ` at once, which is forced, if `S` is a step's blank, or each check around that is younger than it has already solved, posted or made something outside itself.
  With no check around that holds of a blank that the term has made, inside an `unfold … in`; and, outside forms, of any blank inside a `let` whose type is inferred.
  A system, `hcom`, `_`, `?` and an `elim` with no motive are checked against `Type ?ℓ`.
- R4.1.6 **synth** of a former goes by **type**: Kan `ℓ` ⇒ `Type ℓ`; else ✗ `pretype-as-a-term`, `binder-sort-as-a-term`, `cofibration-as-a-term`.
- R4.1.7 These do not synthesize ✗ `no-type-is-known-here`: a λ but for R4.4.1, tuple, record value, system, `hcom`, `vin`, `elim` with no motive, `unfold … in`, numeral, text.
  There is no ascription: a typed `let` serves.
- R4.1.8 **dim**: `0`, `1`, a variable at `𝕀`.
  **cof**: `=`, `∧`, `∨`, variables at `𝔽`; `∀ i. φ` is the clauses of `φ`'s written normal form that do not name `i`.
  Neither waits, and neither takes a blank or a hole.
- R4.1.9 **Text under `φ`** is read once in each branch of `φ`'s normal form (a clause that lies within another is none), with the branch put into the context.
  One branch ↝ its term; several ↝ `[ cl₁ ↦ t₁ | … ]`, whose parts are compared where they meet ✗ `text-differs-between-alternatives`, `parts-disagree`; none ↝ `[ ]`.
  Text that every visit passes over gets a note (but a bare `[ ]`), and its holes are unreachable goals.
- R4.1.10 **A type under several branches**: each reading is a text, closed at its end but for what is older than a check around that can wait ✗ `term-for-the-kernel-mentions-something-open`.
  A term that waits there for a blank of that reading waits no longer than its part of the type is read (a binder's type, a cube's family, a subtype's base, a `let`'s value in a check), if no check, `let` or form that began under the face stands around that part.
  The readings agree where they meet ✗ `type-differs-under-the-faces`, and that does not wait (R4.3.4).
  If they differ only in what one passed over, they are one term; else one of them serves, if in each branch it is a type and converts with that branch's own; else the split goes inside the function types with which all begin, so that a signature keeps its binders.
- R4.1.11 A boundary is compared by the rule that makes it (R4.4.6, R4.8.2, R4.8.3, R4.8.7), after the term is read.
  It is carried inward for holes and `unfold … in` alone.
- R4.1.12 **The last comparison.**
  In a body, a comparison that the kernel repeats on the finished term is left to it, as far as nothing in it is open and nothing evaluates the term (s5 §5.3, G1).
  So a long computation runs once.
  These are the comparisons at a change of mode from a term that stays and whose type the kernel infers (no recursive call), at a constructor's indices, at a boundary and where faces overlap; none is left in a declared type, in a try, or in the lists of a row's call (R4.13.8).
  Nothing is left in a group with a hole, but inside an `unfold … in` that holds none and no call, where nothing is open.
  Any other comparison with nothing open that is long to make is closed over its context and asked of the kernel on the spot.
  If the question is long to write, writing it and comparing take turns, so no verdict turns on it short of a limit; where the kernel is needed all the same, that takes up to twice the steps.
  Its yes is remembered in that task, for the pair and for up to 64 comparisons that follow from it.
- R4.1.13 **One run decides.**
  If it ends refused, unsolved or at the step limit (where a fault may have been left to the kernel), the group is run once more *for words*, with room to read the text again and 2,000,000 steps besides (after a stop, an eighth of the limit at most): what was left to the kernel is compared here, within 2²¹ units of work each, late failures are gathered, a `let` is read past a tactic's no in its value, and tactics' answers are taken from the first run, but for tasks that asked the elaborator something (a no after look-ups alone is taken too).
  That run never admits; if it runs out, the first refusal stands.
  (A run over a text with a written hole, a *sketch*, that met none is first made again as over a finished text.)
  A run that guesses may come before it (s5 §5.3, "What would fit"), and if it finds no words the first run is made again to tell its own.
  Inside a run text is read again for recursive calls (R4.10.13), the check of clauses (s6 R6.8.4), names that share a type (R4.3.1) and a `where` function in a tactic's list; the session's own further runs are R4.7.3, R4.14.6 and one up to an `open` line whose names hang on a type.

### 4.2 Names, universes, `let`

- R4.2.1 A variable ⇒ its entry's type.
  A definition, data type, record, projection function or derived name ⇒ its type at levels `ℓ̄`, applied to the parameters of shared blocks (R4.12.9).
  `f {ℓ̄}` stands right after the name and gives all its own levels ✗ `wrong-number-of-level-arguments`, `takes-no-level-arguments`; left out, each is found or a blank.
  A name that was not admitted ✗ `not-admitted` skips the declaration.
- R4.2.2 `Type ℓ ⇒ Type (ℓ + 1)`.
  A blank in a level is a level blank.
  Under `⊔`, with `k` the least offset of a blank and no parameter's offset below it, the whole level is ONE blank `?y + k`, held at the end to what is written with blanks at 0 ✗ `written-level-above-what-is-needed`.
  A level over 2²⁴ is `LevelTooLarge`.
- R4.2.3 `let x : A = e₁ in e₂`: `A` a type or pretype ✗ `let-binds-a-binder-sort`, `e₁ ⇐ A` (no `A`: `e₁ ⇒ A`), then `e₂` in the mode of the whole under `x : A = v₁`.
  Synthesized, the type is `e₂`'s, as a value.
- R4.2.4 `let p = e₁ in e₂`, `p` a pattern: an unnamed `let`, then R4.4.3 or R4.6.5.

### 4.3 Function types, extension types, partial types, subtypes

- R4.3.1 `(x̄ : A) → B` is Kan at `ℓA ⊔ ℓB` if both are, else a pretype; `B` is no binder sort.
  `A` is read once for the group if that leaves nothing of its own open (but a form, or a call whose text is names alone, that waits for what is older than the group, and leaves nothing of its own open when it is made), else again for each name, blind to the group's names: `(A x : _)` has two blanks.
  A text that *makes a term* (it holds a tactic's call or an `unfold … in`) is never read again: left open otherwise, it is refused ✗ `read-again-while-something-is-open`.
  Nor is one in which a section, or a block's constructor, leaves part of its type unsaid.
  So it is with constructors that share a type.
  In a type under several branches, and in `data`, `record` and block parameters, such a form or call waits no longer than its type is read, and neither does text that waits unread around one; in a type in the copies of a catch-all that holds of a call.
  Behind `[φ]` the rest is a type under `φ`; the proof has no name.
  `{x : A}` and `⦃x : A⦄` stand in declared telescopes alone ✗ `implicit-binder-inside-a-type`.
- R4.3.2 `(ī : 𝕀) → A [ φ̄ ↦ ū ]` is the extension type, Kan at `ℓA`.
  Each `φ` names only `ī`, `0`, `1` and can hold ✗ `face-mentions-an-outer-dimension`, `dead-face-of-an-extension-type`; `u ⇐ A` under `φ`; R4.8.2.
  Nothing coerces between it and the pretype `(ī : 𝕀) → A`.
- R4.3.3 `A [ φ̄ ↦ ū ]` elsewhere is the subtype, a pretype; `A` is a type or pretype; the faces need not cover.
- R4.3.4 The faces of a type agree by its last face ✗ `agreement-of-faces-waits` (s5 §5.3, G2).
- R4.3.5 A system as a type: if a face that can hold is a pretype by its written formers, each body is a type under its face, they agree and cover, and the whole is a pretype.
  Else R4.1.5.
- R4.3.6 `(a : A) × …` is the record type labeled `0`, `1`, …, `record { a : A ; … }` the one with its labels; each part is Kan, and the whole at their join.
  Later parts name a field by its label, or by the name behind `as`: `a as x : A`.
  `record {}` as a type is at level 0.
  A *product* has two fields or more, labeled `0`, `1`, … in order.

### 4.4 Abstraction

- R4.4.1 `λ (x̄ : Ā). e ⇒ (x̄ : Ā) → B` if every binder is a typed name, no `A` a binder sort, and `e ⇒ B`.
  Against a type `C` every λ is checked, binder by binder, and each binder can wait by itself.
- R4.4.2 `C` is `(x : A) → B`: the name is bound at `A`, and the λ's sort follows `A` (term, `𝕀`, `𝔽`).
  An annotation `A′` is a type, and `A′ ≡ A` ✗ `annotation-against-the-domain`.
  **A typed binder's annotation stays in a body**, as `λ x. let _ : A′ = x in t`, so the kernel types it in place; in a declared type it is dropped and asked apart (§4.16).
- R4.4.3 A tuple pattern binds the whole unseen, then each name or `_` as a `let` of its projection.
  Its type, unwrapped, is a product of that length; open ✗w `tuple-pattern-at-an-open-type` (R4.5.15).
- R4.4.4 A record's pattern (R4.6.5) binds in the same way, and either pattern may state its type, `λ ((x , y) : A′). e`, which is an annotation as in R4.4.2, outside the pattern's names.
- R4.4.5 (Cited as §4.4 (ii).)
  `C` is `[φ] → B`: no binder is used; ANY term is checked whole against `B` under `φ`, also between two binders.
  A system: R4.8.1.
- R4.4.6 `C` an extension type of `n` dimensions takes `n` plain names, from this λ and those directly inside it ✗ `lambda-binds-too-few-dimensions`.
  `e ⇐ A[ī]`, then `e ≡ u` on each face ✗ `differs-from-the-boundary-of-its-extension-type` @`e`.
- R4.4.7 Else ✗ `lambda-at-no-function-type`, ✗w `lambda-at-an-open-type` @the binder.
  A λ solves no blank that stands for its type.

### 4.5 Application, projections, constructors

- R4.5.1 The head is read first; its type's binders are *places*, to which the written arguments are given in order (R4.11.2).
  At `(x : A) → B`: `e ⇐ A`; over `𝕀` by **dim**, over `𝔽` a formula.
- R4.5.2 A place `[φ]` takes no argument; `φ` must hold here ✗ `partial-element-off-its-face`.
  At the end of the arguments it is filled only if an implicit place follows.
- R4.5.3 An extension type of `n` dimensions takes `n` arguments at once ✗ `cube-applied-to-too-few-dimensions`.
- R4.5.4 A subtype is left by `out`.
  Else ✗ `applied-at-no-function-type`, ✗w `applied-at-an-open-type`.
- R4.5.5 **Projection** `t.f`: `t ⇒ F`, unwrapped.
  The field's type is at `t`'s earlier projections, and a declared field's skeleton heads the spine.
  A name that is not the record's own is sought depth first through the fields that it opens (R4.9.15).
  `.k` is the label `k`.
  ✗ `record-has-no-field`, `private-field`; ✗w `projection-at-an-open-type`.
- R4.5.6 **A constructor** `c ā ⇐ C`: behind its binders of terms, then of dimensions, `C` is `X p̄ ī`, which picks `c` among those of that name ✗ `constructor-of-another-data-type`.
  The fields are places at `p̄`, and the target meets `X p̄ ī` ✗ `index-of-a-constructor`.
- R4.5.7 A point constructor that lacks an explicit argument is the function of its signature, and meets `C` as a name does: its parameters and the fields that are left out before the first missing one do not depend on `C`'s binders, which must be as many as the fields that remain ↝ `λ ȳ. c ā ȳ` ✗ `constructor-given-too-few-arguments`, `constructor-used-as-a-function`.
  Each parameter that `C` shows is met before what is written is read, but for one that no later parameter's type names and that is a bare blank over a binder or is stuck on a blank, and for one whose type names one that has not held.
  While the type that it builds holds a hole, it is read as its λ.
  A section is its λ: the fields from the first that lacks an argument take `C`'s binders in order, each met as a written variable is, and out of reach of what is written, as in R4.5.16.
- R4.5.8 A path constructor is a function of its parameters, fields and dimensions, applied to what is written and then to `C`'s binders and dimensions; each cube's boundary is held as in R4.4.6.
  One with a single dimension meets a cube with just its faces.
- R4.5.9 Synthesized, a constructor of ONE data type *states* its type: at blanks for levels and parameters, but for those that its name passes (R4.12.9).
  Short of arguments it is the function of all its fields, with its type written on it; a path constructor only if it has one dimension and is no operator's operand form ✗ `path-constructor-short-of-its-dimensions`.
  A shared name ✗ `constructor-needs-its-type`.
- R4.5.10 At an open type, a constructor of one data type says that type at once if it fits exactly, with the binders before it.
  Such a constructor of points that lacks an explicit argument states its type (R4.5.9), unless the binders that are known are all that it takes (R4.5.7).
  A section, or a short path constructor, states its type if it has just one: no parameter, level or implicit field (of paths: one dimension, and implicit fields may be left out but in a section).
  Any other section of a point constructor refines the open type to a function type over new blanks, each over the binders before it, which is forced, and is checked against that.
  Others ✗w `constructor-at-an-open-type`, `shared-constructor-at-an-open-type`.
- R4.5.11 **The order at a call.**
  Arguments are read from left to right.
  One whose domain is known is checked; one that states its own type and holds nothing that may choose (a constructor that leaves something out, a section, a tactic's call, a hole) is synthesized, and that type is *matched* against the text of its domain, so that what is forced (s5 §5.4) fills omitted places and levels before a blank is made; any other is checked, with blanks for what its domain lacks.
  The result meets the expected type `C` ONCE ✗ `type-of-a-term`: last, or **looking ahead**, before the first argument that *needs* its type, if `C` as it stands is not open and the rest of the telescope can be gone through without an explicit argument's value, a dimension or a face.
  These need it: a λ, tuple, record value, constructor, hole or literal whose type, or that of a written part, is open at its head; a pattern at an open domain; an `elim`, system, `hcom`, `vin`, tactic's call or `unfold … in` whose type holds a blank; a call that will itself look ahead, as its text and its head's declared type tell.
  An argument that holds a tactic's call asks too, and one whose domain is open and on which nothing depends is put off until a later argument has closed it, or to the end.
  A constructor does not look ahead, nor does an argument given by name ask.
  It is the same equation early or late, and all that it solves is forced; the order decides cost, spelling, where a refusal stands, and at times whether all is solved (s5's law).
- R4.5.12 **A check waits for its type.**
  A rule that needs the head of an open type asks before it has done anything, gives a stand-in of the expected type, and goes on when the head is known (Norell §3.7.2; EZ 06).
  A term that comes to name its own stand-in ✗ `type-depends-on-the-term-itself`.
- R4.5.13 What still waits at the end of its TEXT has its last word there (s5 §5.7, G6): the ✗w, at its own place.
  Nothing is defaulted.
  **The order of last words.**
  When nothing forced is left, they come in this order: patterns that say what a type must be, forms read as things stand, calls that match (last those with something open in an equation), calls that go by the hypotheses, calls that cannot work on their text as it is; within a kind as written; refusals last, and with them each call that can pass over nothing (R4.13.5).
  But none speaks while another may still tell something that it sees (that one's term, or what is open in its type; directly, or through terms that wait): that one speaks first.
  Where several wait so on one another, one that does not go by the hypotheses speaks; if all do, the first is refused, as is such a call at the end of an entry, clause or branch while it waits for something older and older text may still speak.
  A plain ✗ ends the declaration at once.
- R4.5.14 **A step waits.**
  Synthesized, `t.f`, `t ē`, `elim … as` and a pattern `let` at an open type wait behind a type blank of their own (a pattern only inside a call); `tcoe`, `vproj` and `cap` only for a blank that is older than the check in hand.
- R4.5.15 The last word of a tuple pattern at a type blank `?m[σ]`, `σ` a pattern, is forced: `?m` is a product of new types, each over the parts before it.
  A record's pattern, and one in a tactic's text, says nothing.
- R4.5.16 **An operator section.**
  Checked: `C` is entered as by a λ for the open places, whose variables are met as written ones.
  Synthesized: the operands are arguments, and each open place binds at the next binder of the operator's type.
  At an open `C` it is synthesized if the operator leaves nothing out or open, so that it has just one type (with an open dimension, once no term waits by choice, or at its last word); else, if its open places take terms, it refines `C` as in R4.5.10, and so it does with an open rest of `C`; else it waits.
  Where a hole binds the rest, it is synthesized.
  At a rest of `C` that is stuck it waits too, and at its last word states its one type, if no operand stands before that rest.
  A written operand is out of reach of the open places after it, unless its domain, as the head's type writes it, names a parameter, a place that is left out, or such an operand; open dimensions and cofibrations are in reach.
  The open places before it are in reach.
  Of a constructor: R4.5.7, open places first.
- R4.5.17 **Numerals** ⇐ `A`: a literal of the native extension whose type `A` is; or, `A` shaped like ℕ (one plain sort, a constructor with no field and one with just itself), so many successors, 700,000 at most.
  `0` and `1` are numerals at a term's place and ends at a dimension's; a closed term of such a type is shown as the numeral that reads as it.
  **Quoted texts**: extensions only.
  ✗w at an open type.

### 4.6 Tuples and record literals

- R4.6.1 `(e₀ , … , eₙ)` ⇐ a product of that length, or a declared record labeled just `0 … n`; each part at the earlier ones.
  A composite type: R4.8.10.
- R4.6.2 `record { f = e ; … }` ⇐ a record type: just its fields, read in the type's order; a declared field with implicit places as a body (R4.11.6).
  A record with a field that is private here cannot be built.
  Both forms wait at an open type.
- R4.6.3 In the run for words a wrong part does not end the value: later parts with closed types are read, and the first refusal carries the others.
- R4.6.4 `record r { f = e } ⇐ C`: `r ⇐ C`, bound by a `let` unless it is a variable or a field of one; each unwritten field is `r.g`, held to its new type if that names a changed field ✗ `kept-field-has-another-type`.
  A dotted label, or one behind opened fields, updates `r.f` in part.
  It synthesizes if `r` does.
- R4.6.5 A record's pattern binds by label, in the written order; it names each field, or ends in `..`.

### 4.7 Holes and placeholders

- R4.7.1 `? ⇐ A` records a goal (s7 §7.2: context, `A`, the carried faces that can hold) ↝ a blank that nothing solves.
  At a subtype it has the whole type, shown as base and faces; where a type is written, `Type ?ℓ`, a level that no one owes.
  Work goes on, so one run tells every goal; a comparison that turns on the hole waits, and the goal lists it.
- R4.7.2 `_ ⇐ A` is a free blank; none at a binder sort.
  Neither form synthesizes.
- R4.7.3 A **probe** `{! e !}` asks whether `e` fits, and is no part of the text: checked, it is a bare hole.
  The session runs the declaration once more for each probe that left a goal, with `e` in its place, through the kernel and withdrawn; the probe fits iff that text is not rejected.
  A probe that could not be judged (a limit, a skipped run, a refused declaration, a `data` or `record`, a probe inside a probe) gets a note.
  Synthesized, `e ⇒ A` is part of the text, and the hole is at `A`; it is judged too, and in a refused declaration told if it fits.
- R4.7.4 A blank as AnTT prints it, `?0 k v`, is the blank alone; an argument that is no variable or literal is synthesized and kept under `let _`.

### 4.8 Cubical terms

Cubical structure is written, never inferred.

- R4.8.1 `[ φ̄ ↦ ē ] ⇐ A`: face by face, `e ⇐ A` under `φ`; last, a face holds here ✗ `faces-do-not-cover-the-context`.
  At `[ψ] → A`: each under `ψ ∧ φ`, and in each branch of `ψ` a face holds ✗ `faces-do-not-cover-a-partial-type`.
- R4.8.2 Each face's term ≡ each earlier one where both hold ✗ `parts-disagree` @the later.
- R4.8.3 `e ⇐ A [φ ↦ u]`, ANY `e` but a hole or `unfold`: `e ⇐ A`, then `e ≡ u` under `φ` ✗ `differs-from-the-faces-of-its-subtype` ↝ `in`.
  `in` and `out` are never written.
- R4.8.4 `coe r s (i. A) e ⇒ A[s]`: `A` Kan, `e ⇐ A[r]`.
- R4.8.5 `fcoe`: the same, the line being a data type with an index whose parameters do not vary ✗ `fcoe-varies-the-parameters`.
- R4.8.6 `tcoe r s (i. X p̄) e`: first `e ⇒ X p̄₀ ē` with an index; the line is `X` at just its parameters; `X p̄₀ ē ≡ X p̄[r] ē` does not wait ✗ `tcoe-may-begin-elsewhere`, since the form's type reads `ē` at the line's types.
- R4.8.7 `hcom r s e [ φ̄ ↦ j. ū ] ⇐ A`, no pretype: `e ⇐ A`; `u ⇐ A` under `j` and `φ`; `u[r] ≡ e` ✗ `tube-does-not-start-at-the-cap`; R4.8.2.
- R4.8.8 `com r s (i. A) e [ … ] ⇒ A[s]`; checked, `A[s]` meets the type before the cap ✗ `com-lands-elsewhere`.
  The line is read once; the tubes are at `A[j]` ↝ `hcom r s A[s] [φ ↦ j. coe j s A u] (coe r s A e)`.
- R4.8.9 `V r A B e ⇒ Type ℓ`: `B` Kan `ℓ`; under `r = 0`, `A ⇐ Type ℓ` and `e ⇐ Equiv A B`.
  `vin r a b ⇐ V r A B e`: `b ⇐ B`; under `r = 0`, `a ⇐ A` and `e.0 a ≡ b`.
  `vproj r v e ⇒ B` for `v ⇒ V r A B e′`, with `e ≡ e′` under `r = 0`.
- R4.8.10 `(w , a) ⇐ hcom r s A [φₖ ↦ z. Bₖ]` ↝ `box`: `a ⇐ A`; each side ⇐ `Bₖ[s]` under `φₖ` (the faces of `w` if it is a system of just these, else `w` whole), `coe s r Bₖ side ≡ a`, and the sides agree.
  `cap u`, a name of `Prim`, takes `u ⇒` such a type.

### 4.9 Declarations: functions, `data`, `record`

Γ is the parameters of the blocks around (R4.12.8).

- R4.9.1 **A function**, in order: Γ; the guard of its `unfolding` line; the signature `S`, a type or pretype, with nothing unfolded; its end (s5 §5.7); determinedness of `Π Γ. S` (R4.11.7); the body under the guard; its end; dropped text; the items; the check of clauses (s6 §6.8).
  The *skeleton* has Γ's places, then one for each binder of `S`'s leading Πs as written.
- R4.9.2 Something open at the signature's end: the body is not read.
  A hole alone: it is read for its goals.
  Signatures and parameters with no hole are read as finished text, also in a sketch.
  The body of an `abbrev` with no line, outside `mutual`, that does not name itself, decides the levels that its own signature leaves open (not one that a constructor has from the blocks around, nor one that a type's or a function's whole path leaves out by itself), if nothing else is open and no hole stands there.
- R4.9.3 `f = e`, or ONE clause of names and `_`, is read directly, unless it calls a function that is being defined, or its body is `elim y [ ]` at one of its names.
  All else goes to the compiler of matches (`matches/`).
- R4.9.4 Directly, each pattern takes a binder of the goal: implicit places that are not written and each `[φ]` before a pattern are entered unseen; an extension type takes all its dimensions at once, as in R4.4.6.
- R4.9.5 Then the `where` block, then the body against what is left of goal and skeleton.
- R4.9.6 An `axiom` is its signature alone, in a universe.
- R4.9.7 Items go to the kernel as they are made, each after what it names, all or none: constants of `unfold … in`, `where` functions, shared parts (`f.@k`, `f.@call-k`), then the function (R4.14.5).
- R4.9.8 **`data` and `record`.**
  Parameters (Γ leads) are named and Kan.
  The type after the colon is read off the TEXT: Πs of Kan indices that end in `Type ℓ`.
  A blank in `ℓ` is the join of the levels of indices, external fields and recursive fields' arguments (of a record, its fields).
- R4.9.9 A constructor's type is read off the text too.
  A binder whose type mentions a sort of the group is *recursive*: `(ȳ : B̄) → X p̄ ē`, `ȳ` explicit, `B̄` Kan and free of sorts (else `NotStrictlyPositive`, `NestedRecursion`).
  Others are *external*: Kan, over parameters and earlier external fields.
- R4.9.10 A target `X p̄ ē` has its own sort at the head, no levels, each parameter as the very variable (an implicit one may be left out), and indices checked at the earlier ones; an omitted implicit index is a blank or is looked up.
- R4.9.11 An implicit field is refused only if it is recursive, or has no name and is not determined.
- R4.9.12 A path constructor has its fields, then `(ī : 𝕀) → X p̄ ē [ faces ]`, `ē` free of `ī`.
  A face's body is read under its formula if that has one branch.
  Shapes, agreement and types of faces are the kernel's premises.
- R4.9.13 A type that ends in `h ā` is a path constructor if `h`'s call at its own places computes to `(i : 𝕀) → F [ i = 0 ↦ a | i = 1 ↦ b ]` with `F`, `a`, `b` places, no other place, `F` declared at the sort's universe and `a`, `b` at `F`.
  Target and ends are the arguments there; `F` may be left out at a sort with no index.
- R4.9.14 **Face terms**: a recursive field at external terms; an EARLIER constructor (external arguments checked, recursive ones face terms, under λs at an infinitary field, then dimensions); `hcom` of face terms, one tube for each branch; `fcoe` of one along the sort's indices.
  Else `NotASignature`.
  While something is open, a term's indices meet those of its position; a check waits to its face's end.
- R4.9.15 A record's fields are a telescope, each Kan and a declared type with a skeleton of its own, named as in R4.3.6; `R` is out of scope.
  `open f use …` under a field of a declared record type lends its names; no two names that lines lead to are alike.
- R4.9.16 A term that waits in the type of a parameter, field or constructor has its last word at that type's end.
  Later text may solve earlier blanks, up to the declaration's end; then determinedness of the former and of each field.
- R4.9.17 `R.f : (p̄) → (r : R p̄) → A[fⱼ ≔ r.fⱼ]` is `λ p̄ r. r.f`, with skeleton `{p̄} (r)` and then the field's own.
- R4.9.18 `mutual` data are one signature: each member repeats the parameters (types by conversion alone; the text is dropped), their implicit names, the levels and the universe.

### 4.10 `elim`

The compiler's rules are `matches/` §12; these are the elaborator's part.

- R4.10.1 The form is read off the text: `elim [ … ]`, `elim e [ … ]`, `elim e as P̄ [ … ]`.
  Only the last synthesizes, `P ē e`.
- R4.10.2 `e ⇒ T`, unwrapped.
  **With `as P̄`**, `T` is `X p̄ ē`; the form waits while `T` is open or `p̄` holds a blank ✗w `term-for-the-kernel-mentions-something-open`.
- R4.10.3 **Motive.**
  `P` is read against the eliminator's motive at `p̄` and `κ`, the level of the goal's universe if that shows, else a blank.
  A name, application or projection is synthesized and compared ✗ `motive-has-another-type`; then `P ē e ≡` the goal ✗ `motive-gives-another-type`.
  **Several motives** are one for each sort, in order; under one, the other sorts get `Unit`.
- R4.10.4 `elim [ … ]` opens the signature's leading implicit places itself, and its cases go on with the rest of the skeleton; a `[φ]` or `⦃x⦄` before the first explicit place is bound outside, with the implicit places before it.
- R4.10.5 With no motive, a subject that is a local NAME is out of reach in the cases, where it would mean the unmatched value ✗ `scrutinee-used-in-a-case`.
  It may stand in a recursive call where it is only compared (R4.10.10), unless a case names its hypothesis; then a call at a name from outside the function is refused too.
- R4.10.6 **The form waits whole.**
  If something is open in its types, the compiler is first run with no body read, to learn whether a judgment waits; then the form waits for that blank ✗w `match-needs-what-is-still-open`.
  With no motive, and a call around, it also waits while its goal names an open blank; at its last word it is read as things stand.
  The compiler's judgments solve nothing; a type's universe is taken as computed, open or not.
- R4.10.7 **A hole in a written motive** is a goal; the cases' checks wait and are listed; a missing case is told beside it.
- R4.10.8 A refusal of the compiler stands at the pattern, clause or call that it names; a stuck index equation at the pattern of the case's own constructor; a face that is not met, at the body of the one clause that makes the case.
- R4.10.9 **A leaf.**
  A clause's right side is a text, and is closed at its end: no other clause decides what it leaves open.
  A blank of its own is then an obligation; an older one, or a level of its own with no such blank beside it ✗ `term-for-the-kernel-mentions-something-open`; an older level may stay.
  A case is not: what waits or is open in it goes on to the end of the text around, and a face check that waits is owed behind a stand-in; it solves no blank that is older than the form, unless a case was left open.
  But a copy of a catch-all case leaves no level of its own open, since a level that is left out is one level.
  All else in a copy waits as in any case, so later text may tell each copy another thing (a known fault).
  Inside a call, what a case leaves open from outside the form is first the call's to decide: the later cases wait for it, by choice.
  In a sketch (a group with a hole) clauses are left open too.
- R4.10.10 What a served call TAKES (the part on which it descends, the columns that it passes on, all beyond them) may not hang on a hidden subject that it names, nor come to hang on it through a blank or an omitted argument.
  Nor may a blank from outside the call come to hang on it through the call's text.
- R4.10.11 A function that is being compiled is a variable; a recursive call is read as an application of it, and served where it stands (`matches/` §11).
  One whose service waits is a stand-in with no last word.
- R4.10.12 In a sketch, a call with a hole where the pattern binds a name, and no part of the pattern passed, is not counted (`matches/` §16.6).
- R4.10.13 **The blanks of recursive calls.**
  If the recursion is refused and a call has a blank, the run goes on to read what the blanks are forced to be, and the function is compiled with these as text (`matches/` §11.2a), or so that a call may keep a place (§11.3).
  What the text alone refuses is asked of the tree without bodies.
  If that does not serve, the first refusal stands.
  A known fault: what a tactic's call has found in that run may be taken for text, so the eliminator may be another than with the blank written.

The rules on patterns that a definition heads are numbered RP.

- RP.1 **A pattern headed by a definition** marked `pattern` is written out as what its call at variables computes to, under the group's line: constructors and tuples over each explicit argument; a repeat is `_` ✗ `definition-is-no-pattern`.
- RP.2 Where the clause takes a case, what the pattern matched must BE the call: arguments read off the value, other places blanks (none for a dimension or a face), all solved.
  A recursive call waits for what it gives such a name beside the places of its pattern, and that text goes to the kernel.
- RP.3 The mark stands on an `abbrev` outside `mutual` that passes RP.1, and matching forces each repeat.
- RP.4 A body meets its goal with the calls of the group's such names put for the constructors that they spell, so that goals and solutions show them; the two goals convert.
  A name is put only where the match of RP.2 leaves nothing waiting, and if its result type names each parameter of its blocks.

### 4.11 Implicit arguments and level arguments

- R4.11.1 Implicitness belongs to NAMES; the kernel sees plain Πs.
  A skeleton goes with a definition, axiom, constructor, type former, `where` function, `r.f`, and an earlier field in a later field's type.
  A variable has none.
- R4.11.2 An implicit place takes a next `{x = e}` of its name and brackets; else it is omitted: found by the match (R4.5.11), or `record {}` at a record type with no field as it stands, or a blank; `⦃x⦄` is looked up.
  A label that fits none of the run of implicit places ✗ `no-implicit-argument-of-that-name`, `in-other-brackets`.
  None is omitted at a binder sort.
- R4.11.3 At the end of the arguments the implicit places up to the next explicit one are filled, in check and synth alike; not in a `tcoe`'s line, nor where a tactic keeps them (R4.13.2).
- R4.11.4 `{h ≥ L}`: inside, `h` means `L ⊔ h`; a use passes `L ⊔ a`.
- R4.11.5 A blank or level that nothing forces is an obligation at its place (status `unsolved`), no refusal.
- R4.11.6 **Implicit λ-insertion**, where a body meets its own signature or a value its field: at an implicit place `λ {x}` or `{x = y}` binds it, else a λ is inserted, out of the text's reach (an instance is still a candidate).
  A clause's `λ {x}` is for the first place of that name past its own left side, and is refused if another clause has that place on its left.
  The places ahead go on into a `let`'s body, `unfold`, cases with no motive, faces, cap and tubes, sections; not into arguments.
- R4.11.7 **Determinedness** walks the VALUE of each later explicit binder's type (*by arguments*) and of the result (*by result*), unfolding calls as far as the answer needs.
  An implicit counts where it stands bare, or under projections and applications to distinct variables that the type binds.
  The walk enters formers, constructors, λ, `in`, faces on the type's own dimensions, and the arguments of a head that the type binds, or that a use gives unless a match takes it apart (but a match on an empty type).
  It does not enter another implicit's arguments, an axiom or a name that does not unfold here, Kan and V forms, a given variable applied as a path, or an instance's type.
- R4.11.8 A record counts leaf by leaf, and a type with one element needs nothing. An argument of a stuck term counts also where that term's type has one element at most; a use may then have to write it.
  For what is left, an implicit that earlier explicit binders determine whole counts as a given head, and the type of each implicit met whole is walked too (not behind an instance).
  Behind `[φ]`: in every branch.
- R4.11.9 An undetermined implicit is accepted, and written where a use does not decide it.
  Refused (`ImplicitNotDetermined`): one at `𝕀`, `𝔽`, `[φ]`, a recursive field, one with no name.
  Levels are not examined.
  A determined one is found at a use whose argument at the telling place states a rigid type (by result: whose expected type is rigid).
- R4.11.10 The row also tells which of the next 64 places determine an implicit exactly, within a share of steps: prints leave such arguments out.
  No verdict rests on it.

### 4.11a The look-up of an instance argument

An omitted `⦃x⦄` is the one fit in scope: no priorities, no backtracking.

- K1 **Candidates**: variables bound in `⦃ ⦄` (named or not, hidden or not) and by `let instance`; definitions, axioms and members of `mutual` blocks that are marked `instance` and stand above, or that a `use` line brings by a bare name (which counts as a use of it), or through a set, `instances S = (x, y, T)`, which lists such names and sets (under parameters, none to which a line gives arguments) and stands in no tactic's list; those of `where` blocks around; one of a block with an explicit parameter only inside it.
  A block's parameters go by what stands above the block; a host may list more for a term that is read for it.
  A marked type's result determines each argument but premises and the blocks' explicit parameters (R4.11.7, where a name that does not unfold shows its arguments), and its end is not stuck on one of its own arguments, which would fit any type ✗ `instance-ends-in-an-argument`.
- K2 **When**: once the goal and each candidate variable (type, and a `let`'s value) hold nothing open, a candidate's holes apart; until then it waits.
  A comparison may solve it whole, but the look-up is made all the same, and must agree; `⦃x = _⦄` is a plain blank.
  Open at the text's end it is refused, unless it hangs on a hole.
- K3 **How**: a goal with one element gets it.
  Function types over terms, and subtypes, are entered; a goal or candidate that binds a dimension, cofibration or proof is undecided, and so is a function type beside a candidate whose end is stuck on one of its arguments.
  Each candidate is applied as far as its type is a function type, out of subtypes, and its end meets the goal in a trial; its places in `⦃ ⦄` are *premises* (a variable has none).
  A premise or another argument at a type with one element gets it.
- K4 A candidate is *apart* if goal and end show different heads of TYPES, at the root or at a parameter, field or family (not constructors or stuck terms, and nothing inside a function type or under a stuck head), or differ whatever the premises are, or a premise that the goal does not name has no fit, or it misses a face of an entered subtype.
  It *fits* if all arguments are found and nothing in its trial still waits.
  Else it is *undecided*; so is a variable of type `A → C` at the goal `A → C`.
- K5 A premise is looked up once its type is closed; what the goal names for it must be the fit, unless its type has at most one element.
  But else one whose variable stands in the end under record, data and function types alone is an argument like any other.
  One that is the goal, with its binders or behind them, gets the first fit of the other candidates, and with none has no fit; in a subtype it is undecided.
  A type *speaks of* the arguments of the name or variable at its end, but those in `⦃ ⦄` if it has others; beneath plain paths, or `Dec` of one, of the type and the ends that no look-up has bound; else of itself.
  A premise *leads to* those of each marked name whose end shows no other head, and other names with premises are apart for it; a *ring* is a set that lead to one another; a *level* one speaks of just what its instance's end does.
  It goes *down* from its goal if each term is found as one of the goal's, none twice, or as a proper part of one that is not kept, and one is not kept.
  Parts are those of head forms, with no η at records, and `f` of a function type has `f x` for a part, at a look-up's variable `x`, unless it is stuck on one. Such variables, and binders above a part, stand for one another; one that the premise binds wants a term dropped that is more than such a variable.
  Of two such terms with one shut name, declared type, constructor or list of labels, that is found below the other whose arguments are each found as their own or below, one at least below.
  It is *barred* if it is in a ring and does not go down, unless all are kept, it is level, and one of these holds: no chain of level ones leads back to it; it goes down in the `⦃ ⦄`; both are paths and it has fewer, `Dec` counting half a one.
  Of its candidates' premises those in its ring are then undecided; if it is level, those in its ring of level ones that go down neither in their terms nor, if it kept them, in the `⦃ ⦄`.
  So a look-up ends. Within a ring, what a premise's terms are found as is what it speaks of as a goal, so these are nodes of one goal's finite trees; let `M` be the multiset of their weights: the size of the tree beneath, then how many arguments its heads still take.
  A chain of look-ups is a path among finitely many premises, so an endless one stays in one ring, where each step lowers `M`, or keeps it and is level.
  A row of level steps passes each of their rings once, and in one it lowers the multiset in the `⦃ ⦄`, or else the paths, or is barred.
- K6 If none is undecided and all fits convert, the first is taken: variables innermost first, then other files' that lines bring, in the header or below it, by whole names, then the file's own, then those that lines bring out of its blocks, as the lines have them. One instance at the terms of several lines goes by the header's lines that give none themselves, then by the outer line, then the upper.
  Else ✗ `instance-is-not-filled`; skipped if nothing fits and a candidate was not admitted, and whatever fits if a set was not.
  A private instance (a host's under a generated name is one) is refused where other modules read the text, if it is in scope, stands anywhere in the fit, and does not unfold everywhere, or names something private that has no body there (a type, a constructor, a shut definition); the terms of a `use` line count as read there, and take any plain `abbrev`, as a look-up that a tactic asks for does.
- K7 In an entry of a tactic's list, one whose type is open is the entry's blank (R4.13.3): what the tactic's match gives stands, and what it leaves is looked up.
  One beneath a binder of the entry is looked up where it stands, once its type is closed, and must agree (K2).
  Any other is filled or refused as in any term.
- K8 A candidate that is out of reach as the subject of an `elim` (R4.10.5) is tried as any other, last; if it fits, another fit has to convert with it, and that is taken. It does not count for a look-up that a tactic asks for.

So a text that is substituted into, unfolds more or is spelled otherwise keeps its fills or is refused, while the candidates stay in scope.
A known fault is left: where a premise whose type has at most one element has no fit, its candidate may fit a goal that names the premise and be apart for one that does not.

### 4.12 `where`, blocks, `open`, `mutual`

- R4.12.1 A **`where`** block is read at each leaf of its clause (once for each case of a catch-all and each branch of a written `[φ ∨ ψ]`), before the right side, members in order, under the written patterns' binders.
  The function and its siblings are out of scope; hypotheses are out of reach.
- R4.12.2 `g : S` is a text, with the first two stages of a horizon alone (s5 G6), closed where it stands ✗ `type-of-a-where-function-mentions-something-open`; then determinedness, and the body as in R4.9.3.
  `g` takes the function's levels.
- R4.12.3 The body is closed by the block's own text ✗ `not-determined-by-the-where-block`; only a level from outside is waited for.
- R4.12.4 **Closing over a context**: Ξ is the bound entries that the body names as written, and its solutions and type when all but calls is computed, closed under their types, in order, with a proof binder for each symbol and face that is assumed; `let`s come after all λs.
  `f.@where.g : Π Ξ. S = λ Ξ. b` is admitted at once, used or not, so nothing computes with it unchecked (with a hole it is not lifted, and G1 guards it); a repeat is `.@again-k`.
  A use is the item at the clause's variables, then `g`'s skeleton.
- R4.12.5 So it is in a `mutual` block too.
- R4.12.6 **`open t use …`**: `t ⇒` a record type with each field, visible here.
  If `t` is a name or its projections, nothing is admitted, and it may omit no `⦃x⦄`, since each use reads it again.
  Else it is the item `a.@generated` (in a `where` block a helper), closed.
- R4.12.7 Each use of an opened name is the projection (R4.5.5).
- R4.12.8 **`mod _ {ℓ̄} (Γ) where`**: Γ is a declared telescope of named terms, dimensions and cofibrations, which leads each declaration: `Π Γ. S`, `λ Γ. b`.
  What Γ leaves open, each signature decides for itself; a term that waits in a parameter's type has its last word at that type's end.
- R4.12.9 **A reference from inside the block to a sibling** passes the levels and parameters of the blocks that both share; by its module's whole path it has the full type.
  So it is with a constructor in a term: its bare name always has the parameters of the blocks that it shares, whatever type is expected; its whole path has none, nor has one that a front end builds (or a plug-in in its text), or that a lent path names.
  A list literal, a `do` block and a host's text are read as their written forms, and a set's member as its bare name, however the set writes it; so is a constructor that a plug-in's syntax puts into a file.
  Where others read the term, a call with a last term (`rw`, `simp`, `grw`) whose list names a constructor of the blocks around gets a note, since where it rewrites may turn on their parameters.
  A `use` line passes those of a `mod … where` line (s3 §3.1).
- R4.12.10 Γ, and a `where` block's outer variables, are fixed for matches.
- R4.12.11 **The twin.**
  An `abbrev` with no guard, outside `mutual`, with no made item or hole, whose body is a shorthand (256 nodes at most; no eliminator, `let`, cube or line; if `pub`, nothing private without a body) and leaves part of Γ unused is `h = λ Γ. h.@abbrev ξ̄`, the twin taking the used part.
  What was inferred is computed for that: in the signature if the marks allow a twin (a closed part within a bound), in the body if its text does too.
  A use from inside all its blocks is the twin, so lemmas do not carry what `h` ignores; the two convert.
- R4.12.12 **`mutual` functions** are one task with one symbol: Γ once, all signatures (none names a member), then the bodies by `matches/` §11.9.
  A hole or an open blank in a signature withholds all bodies; a refusal rejects all members.
  A block that mixes data and functions is refused, by what its members name.
- R4.12.13 `use`, `from`, `mod` and `pub` are s3's and `docs/packaging.md`'s.
  The elaborator tests privacy itself where a type finds the thing, at a record's fields (conversion ignores it) and at instances, and on the finished terms of a `pub` declaration (R4.14.0).

### 4.13 Tactics and elaboration forms

A **tactic** is an item of a module that stands for Rust code; its name is resolved as any name is.
`Prim` exports `rw`, `rw⁻¹`, `simp`, `search`, `grw`, `cc`, `omega`, `grind`, `grind_qf`, `hlevel`, `assumption`, `reify`, `first_of` and `cap`, and on the same terms the forms `V`, `vin`, `vproj`, `in_s` and `out_s` (which refuse), and the connectives of `Prim.Cof`; a plug-in may export others.
A call gives an ordinary term, which the kernel checks.
It depends on its goal, its context and what it lists, takes no names from a type's binders, and keeps no state.
The departures: a tactic may answer two goals that convert differently, since it goes by how terms are written; a last word goes by what is known (R4.13.5); `search` and `grind` hold some means back where others read the term; hypotheses go by the text's names and order (R4.13.6); at a goal that is data the call chooses, mostly with a note.
Code: `antt-refiner`'s `task/` (the call), `antt-tactics` (the tactics); `docs/primer-tactics.md` has the examples and fine print.

**A call.**
The name at the head of an application takes the items after it by one of its *shapes*, a row of places: a term, a *list* (one entry or a tuple; an entry may be marked `←`), or a word (`at`, `only`).
The longest shape that the items fill is taken; options (a word and a numeral) follow.
Shapes: `L at h`, `L t`, `L` for `rw` and `simp`; `L t`, `L` for `rw⁻¹` and `grw`; a list of calls for `first_of`; a term for `cap`; `L` or nothing for `reify`, and, with or without `only`, for the other seven.
Options: `steps` for each of these that has a ceiling (R4.13.11); `depth`, `fits` and `parts` for `search`.
An option's word is refused (`Scope`) if it is also a part of an operator in scope, or, behind a shape that synthesizes, a name there (one that a host lends too).
Behind a bare call that has it too it is no option.
A plug-in's tactic has `steps` if it lists `tactic::STEPS`, and is then handed the default in a second course (R4.13.11); another option of that name is its own.

- R4.13.1 A call is checked, at the goal that check has entered; `rw L at h`, `simp L at h` and `cap u` synthesize.
- R4.13.2 The elaborator reads ALL the text, once, where the call stands: `h`, then the entries, each synthesized; `t` is read after the answer.
  The bare name of a definition (or of a constructor, for `simp`, `search`, `hlevel`, `assumption`, `grind` and `reify`) is handed over unread, with what its blocks pass here (so is a whole path, with nothing passed); any other name, a field's too, is a term.
  But for `rw`, `rw⁻¹`, `cc`, `grw` and `omega`, an entry keeps the implicit places after its last written argument.
- R4.13.3 An entry's *own* blanks are those that its reading made and that nothing outside names.
  A tactic that matches (`rw`, `rw⁻¹`, `cc`) settles them.
  To any other `l a _ h` is `λ x. l a x h`, and an entry with more open (a check, a hole, a blank under a binder) is refused; so is one that holds an `unfold … in` or a dropped annotation beside its blanks, or has met what is open outside.
  They are gone when the task ends, but for one that the term still names.
- R4.13.4 **What a call goes by.**
  It is made when nothing is open in its goal, in its text beside own blanks, in the types and values of the variables that these name, and of each variable in reach (for `rw`, `rw⁻¹`, `simp`, `grw` and `reify`, not the value of a `let`).
  The lists of a call that is not made end when nothing from outside is open in them.
  Until then it waits, wherever it stands; a hole is never waited for.
  When a call that has waited is made, what stands for it, or for a term around it, does not count as open.
  So it gives what the text with the solutions written in gives, in whatever order they were found.
- R4.13.5 Else it has ONE last word, at the end of its text: at an open goal it refuses.
  **The door**, in a group with no hole: a call passes over nothing that is open (`RewriteUndetermined`, naming the blank), unless its tactic chooses nothing, or *passes over* and its goal (of `L at h`, the type of `h`) is no data.
  These pass over: `rw`, `rw⁻¹`, `simp`, `cc`, `omega`, `hlevel`, and a plug-in's that says so.
  For `rw`, `rw⁻¹` and `simp` data is plain data, with no statement in it; for the others also what holds such data, a sum or a variable's type in a field, or ends in a variable's type, a stuck one, or a path between types or between what holds types.
  The type is read through 64 parts; what lies deeper counts as data.
  For a tactic that takes no `only`, hypotheses that it does not name count only if it asks for them (always, if it is a plug-in's that sees all variables, but at a plain proposition: a path in a plain set, an empty type, a record of such or a function into such); it gets none while one is open, if it states a type, rewrites a path or what may hold data (in any part: data, a stuck type that is not sealed, a path between types, a type with indices, paths or recursion; not where the goal and each type that the group declares are propositions at sight, R4.13.8), or would look past the term of a call that waits; but a variable whose type has one element still serves `simp`.
  No call passes over an entry whose type's end waits, also through a term of its own, for what is open outside, and `simp` at a goal over none that holds a blank from outside; at a goal that is no plain proposition, or an `h` whose type may hold data, over none that holds such a blank or level, nor do `hlevel` and `omega` at what may hold data.
  Unless it proves a plain proposition, no call passes over the term of another that is barred at a closed goal of such data; hypotheses for which it has to ask do not count.
  None gives a term while the type of an entry or of `h` names a term that waits outside the call; for the prelude's tactics equations do not count.
  Inside an entry or a try a call passes over no blank or level of that text's own, and needs a closed goal, unless its last term may tell it.
  Past the door it is made as things stand, with a note, and takes a blank or level from outside for a constant: a task never solves one, and its refusal names it; it gives no term if one of its comparisons has waited for one.
  A `let` whose value waits is handed as a variable, and is rigid to the task.
  If what a look-up finds, or a match settles, names a variable that was handed with no type, the call is made again with that type, unless one of its texts has been checked.
  What the call's text or its result forces by comparison is solved as anywhere, and so is what its last term (or a plug-in's rest) forces at the type that the call leaves to it, though the call chose that type.
  **Where others read the term** (a signature, `data`, `record`, block parameters, an `open` line, the body of an `abbrev` or `unfoldable` definition; not beside a hole) it waits for EVERY variable around, levels too, before its text is read, and has no last word (`RewriteUndetermined`), but that a blank at a type with one element gets it.
  There `rw`, `rw⁻¹`, `simp` and `grw` carry the note `tactic-read-by-others` if their list names a constructor that takes parameters or levels of the blocks around, since these decide where the call rewrites.
- R4.13.6 *In reach* are the variables that the author could write there, the last bound innermost, and instance variables; not `_`, a hidden name, or a hidden subject.
  Under `only`: none.
- R4.13.7 **A call's task** has goal, context and entries read back as one graph, a machine of its own, and the step limit to itself.
  It works without the equation at an empty type (E5), by how such elements are written, and so are the blanks of its entries solved (s5 §5.3). One that shows only inside such an element and is not solved so stays open, and the call may then choose it as it does any argument that an entry leaves open.
  `hlevel` and `assumption` have it if nothing is found without and that refusal would stand; the last check of a proof has it too. A look-up has it wherever it is made, so two instances that differ in such elements alone both fit. A plug-in's comparisons go without it too, and have it after a refusal of `assumption` or `hlevel` that it calls. Its checks of terms have it, unless it asks by spelling, as AnTT's tactics do, whoever calls them.
  In an `unfold … in` a type or goal is handed computed where a variable goes from it so, within 2¹⁶ units of work.
  The declaration pays for what each of its calls is handed.
  While it runs it may ask the elaborator to look up an instance, to settle an entry's blanks, to read a name or (a plug-in's) a text, and to put a proof to the kernel.
  The answer is a term, with `t` checked where the call stands against what is left (its last comparison is left to the kernel only if the term holds `t` once, at a place that the kernel checks against a stated type); entries that the term omits go to the kernel (§4.16).
  A tactic type-checks what it builds wherever it could go another way.
  It is made again if it lacks a variable's type (R4.13.5), each time with what it lacked.
  To hand it over counts among the declaration's steps; past 64 hypotheses `rw`, `simp` and `grw` get first those that something names, and are made again with all if they look for more; so does a plug-in's tactic that does not see all, which has to ask before it looks.
  Else a call is never made again for more means: what could lose a proof or use up the steps comes later inside the call.
  Its **last tries** are those that are made only where nothing of its own follows a refusal: a wait for what is open, a second course (R4.13.11), another reading of its text (R4.10.13), or the task again beside a hole or after an `open` line. They don't go by the call or term that comes next.
  None is made under `steps n` below the default, so a tactic that takes no `steps` (`hlevel`, `assumption`) always makes them.
  If a call with a last term answers by one, in a row's list or before a term in reserve too, a misfit of that term stands.
- R4.13.8 **`first_of (c₁, …, cₙ)`**: calls with lists alone, read and made in turn, each with its last tries; they share what they compute.
  So the first gives what it gives alone, unless something is open around it, or the check of its term, which no call of a row leaves to the kernel, meets its ceiling.
  The next is made if the tactic says no or meets its ceiling, and what the try had found is undone.
  So too if a call inside an entry is refused: it is stood for, the entry is read on and checked, and only what needs that call's term is passed over, with a note; if anything else there is left undecided, its no stands, or that stays open.
  If that call has looked in vain, short of its ceiling, in the value of a `let` whose written type is no plain data, or the list has lifted a form, all must have been read; and if what is read after it would decide something outside, its no stands.
  What the lists of a call that is passed have lifted is undone if nothing else was open and they can go to the kernel whole; else the row ends there, unless something else was open and a call inside was refused before the first form.
  The row stops at a hole, at the no of a call whose text has solved something from outside, or that was handed, saw or asked for something open (not a blank of its own list, which it has not found; beside a hole, only if the no names it), at a refusal of the elaborator's own, at a `vin` whose type a tactic lacks, at a limit of the run, and at a no with checked values if the later calls list names alone.
  But **in a proof** it goes past the no of a call inside one of its entries, on five terms:
  1. that call stands in no list of another call, value of such a `let` or case, and nothing was open to it but blanks of the passed call that its goal shows and no variable names;
  2. the row's goal is closed and a proposition *at sight*, and so is each type that the group declares: plainly one (R4.13.5) with no match run, or a family over sets whose indices tell its constructors apart and each field that is no proposition, as `≤`;
  3. the row stands in no text that is checked as a type or that others read, and in no form, try or list of another call;
  4. what it drops holds no form or row, each entry is a function of its blanks, each call has run, a refused one has no last term, and one that serves by the hypotheses proves such a proposition, with nothing open to it (a plug-in's call that sees all variables is not passed, nor one in a list that is read on demand);
  5. nothing there is unread, waits, stays open or was given up.

  What stops a row stops the rows around it, but for checked values.
  It waits for what is in reach before its lists are read.
  The entries of calls that are not made are read too, in the same way, decide nothing outside, and go to the kernel; a call in them has no last tries and no second course, one that waits for its goal is not made (but in a case of an `elim` there), and one that meets its ceiling stops the row.
  So does the ceiling of a call inside a call that is tried, if another entry has failed or, but for `rw`, a call in an earlier one is undecided; no such ceiling stops a row in a try or in another's lists, nor at a call that is written in a row inside.
  Told is the refusal that says most, with a line for each other call that stopped at a bound of its own, unless the goal fails at checked values.
- R4.13.9 A plug-in's tactic may take a term with another in reserve, at a goal that is closed: the first is undone if a tactic in it has looked in vain where a row would go on (past a ceiling only if a row inside has), and its text has no hole, has lifted no form and leaves nothing waiting; then the second is checked, and nothing more of the first is read.
  If the first is a call with lists alone, or a row, the second is checked after all that a row goes past, and after checked values.
  What it does not go past is gone past by nothing around.
  A plug-in's tactic may also leave a term unread, as the branch that it does not take.
  A hole in such a term, or in a second term that is never read, is spared only in a body, outside entries, types and recursive calls, and not if a row in the call's text has gone past a no in its lists or a call there that could not be made, which then stands; no other text with a hole is admitted.
- R4.13.10 **Once.**
  A call is made once for each place where its text is read: each branch of a face, each leaf.
  Inside that one call a tactic may go over its goal again; where `simp` begins anew (below), the steps before are given back, so it may take two fifths more than its ceiling, at worst a whole ceiling more.
  In a type, a call gives one term each time it is read, unless each reading went by a closed goal alone ✗ `call-in-a-type-gives-two-terms` (not held yet in a constructor's target and faces, nor of a choice at what is no plain data).
  A no may be asked again for advice, and beside a hole with the `let`s that hold it hidden or shown.
  The check of clauses takes the term that was made; one of 128 nodes or more becomes `f.@call-k`, but in a type.
- R4.13.11 **A call's ceiling**: its work may nest 306,000 computations one inside the other (what a native operation's argument opens counts two thirds; in a call of `grind` or `grind_qf` a comparison inside another counts too), and take 10,000,000 steps unless the tactic always ends (`hlevel`, `assumption`); no `--step-limit` moves that, so it is a refusal (`TacticRefused`).
  `steps n` sets it, up to 32,000,000, as which a larger number counts. For `grind` and `grind_qf` it is what one search may take, up to 12,800,000, and only raises the ceiling.
  Below the default it ends the call sooner, with no last tries; `search`, `grind` and `grind_qf` also size their searches by it.
  Above the default, a call that does not match first goes with its usual counts, under the usual ceiling. If that finds nothing, and no values at which the goal fails, it is made again, apart from its row, with its ceiling, its shares of steps and most counts raised in proportion; that answer stands. If it is refused in another way after it has left out a last try, it is made again as at the default; if that is refused too, the first refusal stands.
- R4.13.12 **Named sets.**
  `ruleset S = L` names a list of bare names of definitions or constructors, marked `←` or not, and of sets.
  As an entry, `S` is its members in place, written out before anything is read (past 65,536 entries that is a limit, `rows`); notes on idle entries name no member.
  A `pub` set has `pub` members.

**The matcher** reads a pattern and a value side by side, solves nothing, and proposes what stands for a lemma's arguments and levels; conversion confirms each proposal, and a no passes on.
Calls fit by head and arguments, at any stage of unfolding; a projected argument fits a variable, a sealed name, or a bundle that another part shows, but nothing of another declared record type.
One in `⦃ ⦄` may be looked up, and the pattern read at what is found; not for a place whose type shows at sight, within 1,000 steps, that η makes its elements equal (there another place, or another value, may be taken), nor, by `simp`, for a call that has no explicit argument yet and is short of one in `⦃ ⦄`.
*Late* fits (an eliminated or applied argument, η at records) and the second reading **under binders** come after what fits plainly, within counts of steps.
Under binders an argument is found where it stands alone, is projected, or is applied to distinct bound variables (Miller's patterns); `search` alone guesses further, as a last try.
As a last try (R4.13.7), where `simp` or `rw` would be refused, if no count has cut anything short (but where `simp` has to close a goal that is a statement at sight), an instance may come by *another road*: an argument that is projected inside a record value is looked up too, what is found may be stuck, and `simp` reads under binders with the arguments put in that it has found.

**`rw L t`, `rw⁻¹ L t`, `rw L at h`.**
An entry that ends in a path is an *equation* (`←`: the other way); one of no function type is also a *given*; a bare name that ends in no path has its calls *opened*, and a function is a *rule* for side conditions.
One kind of function is no rule: a point constructor that is read as a term (as under a `let`), is given no explicit argument, and has no implicit field after an explicit one and none in `⦃ ⦄`.
`simp`, `search`, `hlevel` and `grw` apply such a one all the same if it leaves something to find beyond what its blocks pass to its bare name.
The equations are applied once each, in order.
For `e : a ≡ b` at `A`, a constant line (`RewriteNeedsPath`), and a Kan goal `G`:
1. arguments left off are blanks;
2. those at a declared record type are filled from the givens;
3. if `a` is still open (with no blank left, as a last try, in levels of `e`'s own, if it shows them all, the place tells each, and no entry without a hole leaves one open), the first *instance* in `G`, outermost and leftmost, settles it (beside a refusal or a hole, or at data, or at a hypothesis, that others may read, a note counts those that differ); then the givens again, then side conditions;
4. the *occurrences* are the outermost positions of type `A` that convert with `a` (none: `RewriteNoOccurrence`);
5. the motive `M = λ x. G[x / occurrences]` is type-checked; if it fails, it is tried with `let`s written out; then the occurrences that typing ties to `a` are left, with a note; if none is left, it is tried with calls around records opened, calls as written, records whole and `let`s written out, and then refused (`RewriteMotiveIllTyped`);
6. `t ⇐ M b` ↝ `coe 1 0 (i. M (e i)) t`; on `h`, the other way.

**Where it looks**: the computed form, that is the goal with what can fire fired, and each stuck call shown as the call, its arguments being positions.
Positions are arguments, prefixes of spines, binders' domains and bodies, fields, faces, lines, caps and tubes; not dimensions or the types that a form carries.
A call whose clause has fired is opened by that clause as it is written (s6 R6.8.8), so the recursive calls that it leaves are calls, and it is written back so.
A first walk into the cases of stuck eliminators breaks off at 100,000 nodes written, a later one at 100,000 steps.
What was opened on the way to a rewritten place stays open; all else stays as written.
A part is passed by if it cannot hold the term: it does not name a variable that the term needs, or names other fields of it alone; where the places of a list's last equation are abstracted, the text of an argument shows that before it is computed (an entry that has served as a fact is no equation).

**`simp L t`, `simp L at h`** rewrite by all equations, innermost first and in the order listed (in each pass one round of unmarked ones, then one of those marked `←`, then `↔`), until none applies.
A lemma's arguments and levels are found anew at each instance; one with an argument at a declared record type is taken once for each given that fits.
A round is one line of types, with `(e σ) i` at each instance, so rewriting goes under binders with no congruence; the kernel's rules check each line, and a place at which it fails is left alone.
If all are, or a late stage was stopped and a line was refused and the call has to close a goal that holds no data as its last word, the calls are read as written.
So too, on a hundredth of its steps more, if the rounds of such a call meet its ceiling after a line was refused.
A call that has to close a path that holds no data, or a proposition at sight, outside signatures, types and bodies that others unfold, with nothing open around it, and not where `steps n` or the run's limit leaves less room by more than a tenth, at first looks nothing up past 100,000 steps for a place inside an argument in `⦃ ⦄` of a definition or record (a refused line that began before is walked again). Rounds that have left such a place out are a try, on two fifths of the call's steps and with no later stage: if what they leave is not closed within 100,000 steps, the call begins anew, its steps given back (they count among those of the first rounds), and leaves nothing out; nor do side conditions.
An instance that changes nothing is no step; a permutation is applied only toward the smaller side.
- **The later attempts** of a call that does not serve, in this order, each on its own steps: at what a clause has fired (1,000,000); at function parts (four times the first rounds' steps and 100,000); on the goal with what has computed written out (1,000,000); with an equation that ran on at one place alone (100,000); past a stage that was stopped (twice at most), and by other roads to an instance (each the first rounds' steps and 100,000). All lie under the call's ceiling. If the first rounds of a call that has to close its goal rewrote nothing, and what those at function parts leave is seen within 100,000 steps to be closed by none of these, the attempts from the written-out goal to the stopped stage, then the constant path, are made once more as after the first rounds (not under `steps n` below the default, nor with something open, nor if a second course follows, unless a line was refused).
- **Side conditions.**
  An argument on which nothing depends is filled by a given, the constant path, a hypothesis, or backward search over hypotheses and listed rules, 3 deep and 200 fits; a path also by rounds.
  No unknown is shared between goals; the first proof found is taken.
- **What goes on for ever** is refused early (`RewriteUndetermined`): a goal met again within eight rounds; the same term rewritten inside its own result three rounds running (eight, if one of them reads under binders); an equation that nests its own side applied to its result eight times.
- **`↔` steps.**
  An entry that ends in `(A → B) × (B → A)` rewrites at *type places*: the goal, codomains, domains and fields on which nothing depends, and under a listed congruence.
  Such a round is a map; beside it a fact `P` is `P ↔ Unit`.
- **What the refusal tells**: each equation that looked fitting, and why it was not applied.
  **What a call of `simp` used** is shown on hover, as a list.

**`rw L`, `rw⁻¹ L`, `simp L`** close what is left by the constant path (`NoProofFound`).
As a last try, if nothing is open, on 100,000 steps, `simp L` does so though it has rewritten nothing (with a note), and takes the element of a type that has just one by η (`Unit`, records of such with no hidden field, functions into such).
Unless the goal is a proposition at sight, it does neither once a count has cut something short, or a look-up was refused or not decided (that nothing fits is no refusal); nor does it take the constant path for nothing in a universe or in a data type with path constructors, none of which has a recursive field (as a truncation's has).

**`search L`** proves the goal by backward chaining: a given, the constant path, a hypothesis; then hypotheses that are functions and listed rules, fewer premises first; a function type is entered.
Shallowest proofs first, 5 deep and 1,000 fits by default.
Each later pass is made only if those before found nothing, most on 1,000,000 steps:
**unknowns** (an argument on which something depends is settled by what closes a premise); **arithmetic** (`omega`, if the list holds `arith`); **a record's fields** as hypotheses, never as rules; **under a binder**; **a goal that is a record**; **forward** (64 facts); every premise; **a path between two applications of one constructor**; **rewriting** by the list's equations; **the closure** (a short course of `cc`); **an empty type**; **the parts of a goal**, each searched as the goal was.
As a last try all is tried once more, on 1,000,000 steps, with premises in `⦃ ⦄` that are given or found out of the way: an argument behind them is read under a binder, and a lemma with one other premise runs forward.
Then one search more, on half of that, with records built (not if the goal holds data, nor in a `let` or `where` if it may and is no proposition at sight; in a signature, a type or a body that others unfold only if it is a proposition at sight): under a binder a variable that is applied, and is no pattern, fits a stuck place by its last frames (`g (f x)`, `(f x).0`, `f x i`; no type that is read so is a proposition at sight), and an argument is read, or in `⦃ ⦄` looked up, behind any premise.
Last, a search of that kind on the same terms, if a rule's `λ` was read at a call and the goal names a definition `f` short of the arguments that its type shows: at the goal with `λ x̄. f x̄` for each such one.
All from *every premise* to the empty type is left out once a later pass has broken off.
**`search` asks `grind`** if the list holds `arith`: before the parts, or right after the fields if the goal is plainly a proposition and no signature or `abbrev` reads the term.
**What a set costs**: a rule is looked at only when a goal's heads may fit its end.
The first proof is the choice, and a note shows it where others read the term or the goal is data.

**`grw L t`, `grw L`**, **rewriting by a relation** whose sides are its last two arguments.
An entry is a reflexivity `R a a`, a transitivity, a congruence (a premise relates parts), or a rule.
Each rule in turn rewrites one side of the goal, which a transitivity splits, through congruences, in the direction that is sound; no side condition is searched for.

**`cc L`** proves a path from ground equations (entries and hypotheses) by congruence closure; another Kan goal from two constructors made equal.
It goes by the places of the folded terms; while the sides are apart, a term's unfoldings, its normal form and what it comes to after an equation count as one with it; then fields of records, and the laws of constructors (injective in plain fields, apart; none at a type with paths).
All goes first on small shares of steps.
Last of all, as a last try (R4.13.7), and not in a run that has turned to reading a recursion's blanks (R4.10.13), some calls of one function that hold forms of the cube are compared by conversion, since lines and tubes are read as they are written.
It enters the goal's leading binders and no other, and finds instances only for an entry's own blanks.

**`omega L`** proves `a ≤ b`, `a ≡ b` on native numbers, or `⊥`, by linear arithmetic.
A call imports `Prim.Native.Nat.Arith`.
It reads numerals, `+`, `*` by a number, and splits on `-`, `/`, `%`, `min`, `max`, `pred`; all else is an atom.
**A goal's parts**: records, functions and sums of statements are taken apart.
Later attempts, in order: a record's fields; **products** multiplied out; **sums** of up to 16 cases among the hypotheses, and division by an unknown; **lemmas at an atom**; **functions at hand**; all again **past the counts** (64 atoms, 128 facts, 24 splits); last each atom, exponents, lemmas at calls that have fired, and, as a last try, lemmas at the other writings of an atom, if one said only that it equals itself.
An entry that turns a statement into another form, or back, is a rule.

**`grind L`** (4,000,000 steps by default) combines congruence closure, linear arithmetic, case splits on sums, data and order, and instances of lemmas.
`steps n` below the default lowers its counts in proportion. In a second course (R4.13.11) it makes each later search, whether a count was met or not.
**A lemma's key** is the first outermost call in its conclusion that shows all its variables; failing that, calls of the premises too.
It answers with a proof; "the goal does not follow", only with values that the task has checked; or what it tried.
A search whose proof does not check is made once more, whatever follows the call, but not for `search`: it checks each congruence through code. One whose proof names something open is made once more without the hypotheses that hold such.
Means that the search has left out are first tried in the case that stayed open, each on a share of steps; one that closes it stays on.
While the text is to be read again for a recursion's blanks (R4.10.13), a call whose goal is not plainly a proposition has no late means.
**The last courses.**
After a no there are up to six, all last tries (R4.13.7), each one search on an eighth of the steps.
All but the third and the fifth are made only if the goal asks for no value.
The first leaves functions long.
The second, which the `grind` of `search` has too, is made if no second course of the call is due (R4.13.11), nothing is open outside the call, and its text is not to be read again.
It reads the cases of matches and long functions over one code if they differ only in parts which name none of their binders, so that these parts are congruent and a key fits them.
The third is made if a try or an instance of a lemma has nested too deep: one that nests 30,000 computations deep is given up, and the search goes on.
The fourth is made if a value was cut far down: it is the second again, on a thirty-second of the steps, and reads such values to 256 constructors.
The fifth is made if no value was found for a field of the goal: it is the call as one of `grind_qf`, on a quarter of the steps, and passes over the lemmas with variables.
The sixth, which goes before the others, is made if a comparison or a key has met an element of an empty type: it takes all proofs of a type that ends in such a type for one term.
The third and the fifth are made only if nothing at all follows the refusal: also no second ask beside a hole, no hole whose `let` a type names, no reading of the whole text after that up to an `open` line, and no code of a plug-in, unless it goes by the hypotheses and has said so.
In a type, or where other declarations may read the term, these two are made at a plain proposition alone.
Each match of a part of a key is counted, and once more for each 64 arguments of the lemma.
`grind` does no induction.
**`grind_qf L`** is its ground part (Nelson–Oppen): on first-order, simply typed statements it finds a proof if the goal follows constructively with stuck calls as unknowns, short of its steps; it takes no lemma with a variable, but for one whose variables the look-up fills.
A hypothesis with a variable serves whole, at the variables that the goal binds, and at that at which two functions are compared.
Where the goal asks for no value and no one reads the term, it learns from the cases that it closes, as `grind` does.

**`hlevel L`** proves `IsProp T`, `IsSet T`, `Discrete T` and their like by rules whose premises speak of less than their goal, or of just the same, so it ends with no count; last, by the derived `set_by_fields` and `discrete_by_fields`.
**`assumption L`** takes the constant path or a term at hand (entries, hypotheses, their fields), entering functions and independent records.
**`reify L`** fills the data fields `e` of a record goal from its paths `run … e ≡ t`, by reading `t` as the evaluator's clauses build it; `L` names the constructors for atoms.

### 4.14 Controlled unfolding: `unfolding`, `abbrev`, `unfoldable`

This is the elaboration of Gratzer, Sterling, Angiuli, Coquand and Birkedal, *Controlling unfolding in type theory* (§2, §3.2, §4.3); the kernel's part is `docs/kernel/sealed.md`.
A definition equals its body only where it is unfolded, unless it is an `abbrev`.

```
double-one : double (suc zero) ≡ suc (suc zero)      -- read with nothing unfolded
unfolding double                                     -- a line of its own, under the signature
double-one = refl                                    -- read with `double` unfolded
```

- R4.14.0 **What is written.**
  The marks stand before a signature, in the order `instance` or `pattern`, `unfoldable`, `abbrev` or `axiom`, `pub`.
  In a `mutual` block of functions `unfoldable` and `abbrev` stand on the block, the others on a member; in a `where` block, which unfolds what its function does, `instance` alone.
  A block unfolds as a whole; a line first in a `mod _` block is on each definition inside but an `abbrev`.
  What other modules can see (a `pub` signature, the body of a `pub` `abbrev` or `unfoldable` definition) names a private definition only if it unfolds there.
  That is held of the text and, for values, of the finished term, so also of what a tactic, a look-up or a solved blank has put there (s3 §3.1).
- R4.14.1 **The guard** of `x`: its own symbol if it is abstract; the guards of its line if it is an `abbrev`.
  A symbol entails its line's guards, so unfolding is transitive.
- R4.14.2 **A mention** of `x` unfolds where the symbols assumed entail its guard.
  Elsewhere it is rigid: **two stuck mentions** are equal by their arguments, tactics match it by name, and it determines no implicit.
- R4.14.3 **What a name on the line must be**: a definition above, declared in this module or one above it, or `unfoldable` and passed on so by each `pub from` line ✗ `unfolding-of-what-does-not-unfold-here`.
  An axiom or plain `abbrev` is idle, with a note.
  The guards, less those that another entails, sorted by name, are `ψ′`.
- R4.14.4 **The body is read under the guards** `ψ′`, assumed before Γ; every lifted item and question binds their proofs first.
  The signature is read with nothing unfolded, and by its own text and marks alone: what the body holds does not move what it states, but for the levels of R4.9.2.
- R4.14.5 **What goes to the kernel**, if the guard is not empty:
  ```
  symbol @{x} ≤ ψ′                            -- if x is abstract; a block's: @{even,odd}
  x.@unfolding : [ψ′] → S = λ[ψ′]. M          -- ψ′ empty: x.@unfolding : S = M
  sealed x : S [ψ ↦ x.@unfolding *]           -- ψ: the symbol, else ψ′
  ```
  The statement of `x` is `S` alone.
- R4.14.6 **What a refusal asked for.**
  A refusal names the sealed definitions on which a wanted head form, or the normal forms of two compared sides, are stuck (`related`, kind `does-not-unfold`); so does a tactic that searched in vain.
  A call that looked, or stopped at a bound or a limit, and asks for none guesses: the first four that a line would open, of its goal's head form, its words, its list's terms (not what they apply), the types around and what `grind` has read; no lemma among them.
  No run tries a guess: `related` and a line of the refusal tell those that the file can write.
  If the signature stood, of a function with no probe and outside `mutual`, and the module may unfold some of them, by their names or by a bundle that the header brings by name, the session runs the same function with a longer line, through the kernel and withdrawn: 16 runs at most; none is begun once they have taken a fifth of a task's steps, and no task of a run takes more than is left of that.
  Past 800,000 steps, if the tactic's call that refused has refused again, three more are made at most, with 60,000 steps a task; one that ends at that limit or at a tactic's no is not told, and what it asks for is tried; at another call's no it is first made again in full, if the share has room.
  A note and `unfolding_help` (s7 §7.1) say what came of it: `admitted` or `holes-left` with the line as the file can write it, `still-refused`, `may-not-unfold`, `not-known`.
  The verdict, the kernel, the cache and the step counts are those of the text as written.
- R4.14.7 **What is shown** is the name, folded, and a goal lists what is unfolded as a line.
  `antt nf` reads under every symbol that the definition reaches, but opens no native operation, and no proof without `--proofs`.
- R4.14.8 **The cache.**
  Marks and line are in a declaration's key; who does not unfold `x` reads its interface alone, so an edit to its clauses reaches only those who do.
- R4.14.9 **A bundle**, `unfolding K = (f, g)`, sends `symbol K ≤ ψ′` alone, and that symbol is its guard.
  On lines, in forms and for what other modules see it counts as an `unfoldable` definition with that line and no body; as a term ✗ `bundle-as-a-term`.

### 4.15 `unfold ḡ in e`

It is `e` read with `ḡ` unfolded, and equals `e` only where they unfold (the paper's §2.5; cooltt's shape).

- R4.15.1 Checked only, and met before a subtype or `[φ]` is entered, but for a `[φ]` with implicit places of the signature ahead; as a type, `e` is Kan and the form an element of its universe.
  `ψ` is the guards of `ḡ` (R4.14.3) that do not hold yet; if none, the form is `e`.
- R4.15.2 `e ⇐ T` under `ψ` ↝ `M`.
  **Blanks** from outside are not solved inside (s5 §5.3 (4)); levels are.
  With `ψ₀` the symbols assumed and Δ the support:
  ```
  x.@unfold-k.@unfolding : [ψ₀ ψ] → Π Δ. T = λ[ψ₀ ψ]. λ Δ. M
  sealed x.@unfold-k : ([ψ₀] → Π Δ. T) [ψ ↦ λ[ψ₀]. λ Δ. x.@unfold-k.@unfolding * Δ̄]
  ```
  The form is the constant at `*` and Δ; an `M` of one node stands in the face itself.
  `k` numbers the forms of a signature or right side as they are written, when the first is lifted; later readings follow.
  Δ is what `M` names as it is written, `where` functions written out, and what its solutions, `T`, and the types and values of those entries name when all but calls is computed.
  A field that stands by having one element at most (s3 §3.1) also takes the variables around the value that the body is, if no pattern takes them apart.
  The rest lies within what the text that is read, `T` and the terms that look-ups have found name, closed under types and values; a form with no hole that would take another variable is refused (`NotYetSupported`).
  For that a call counts by its text and its term, computed where others read it or the form is at plain data (else, in a shut body, what it takes is its choice), a `where` function by its text, a name with a twin by what the twin keeps.
  What a call takes of a `let` that its text does not name, the whole or a field, is put in computed, if the form then takes fewer variables (within 2¹⁶ units of work).
- R4.15.2a **Over a recursive call's result.**
  Where Δ would take a function being compiled or one of its hypotheses, each recursive call in `M` and `T` that is served (it holds what serves it beside what is written: `matches/` §11.8) and names nothing bound inside them is put aside: Δ takes a variable `result` at the call's type, which the kernel's rules infer outside the form, and the form hands in the call itself.
  So the compiled function applies the constant to what serves the call, and the check of the clause meets the call as it is written.
  A `let` of the context whose value names such a function or hypothesis, or such a `let`, is taken as a variable of Δ.
  The holder, so closed, must be well typed (the text may lean on what a call or such a `let` computes to), and Δ must name no function and no hypothesis. If either fails, two more ways are tried, in this order and by the same test:
  - *The calls as functions.* Calls that one hypothesis serves by the same fields are one variable `result` of Δ, a function of what may differ between them: an argument that the hypothesis is applied to, and each column that it binds again.
    An argument that stands at two of these places is one variable. What is no such argument must name nothing bound inside `M` and `T`.
    The form hands in `λ ȳ.` the call at `ȳ`, served outside the form, with no `λ` for the last arguments where the call without them will do; the type is that of the written call, by the kernel's rules, outside the form.
    Each call in `M` and `T` is then that variable at the call's own arguments, which must give the call back exactly.
  - *The same, with the `let`s.* A `let` that holds a call, in its type too, is no variable of Δ but is bound again after the functions, its type and value over them.
  Else, ✗ `unfold-in-uses-a-recursive-call`: so if the argument that gets smaller names a variable bound inside the form (as a part of a tuple may), or fits the call only there, or a call is not served where the form is lifted (its blank is read by what is forced), or stands in the type of a variable around the form.
- R4.15.3 **When it is lifted**: once `M`, `T` and Δ are closed (in a case of an `elim` outside calls the later cases wait behind it, so they do not decide what it waits for); until then a stand-in holds its place ✗w `unfold-in-mentions-something-open`, after the checks for which it may wait.
  With a hole there nothing is lifted.
- R4.15.4 A carried boundary `β ↦ b` cannot be compared with a stuck constant, so it is lifted at `T [β ↦ b]`, and the form is its `out`.
  Nothing is carried to a form at a subtype or partial type, nor from the earlier faces of an extension type.
- R4.15.5 A text that names share is read once (R4.3.1), so they have one constant.
  Each branch of a face and each copy of a clause has its own, and those of earlier branches join its boundary where they meet.
  Branches are lifted in the text's order, or refused; and under several branches a call that would wait is refused, in a term too.
- R4.15.6 **Not yet**: the result of a recursive call over which R4.15.2a cannot lift the form; readings that meet at a subtype or partial type; a block's parameters; a `ruleset`.

### 4.16 Text that is dropped

Of a group that is admitted, all text that is read reaches the kernel, but a term that is undone for one in reserve (R4.13.9).
Not read: text under a face that cannot hold (R4.1.9), the bare names of a tactic's list, the variables and literals behind a printed blank (R4.7.4), what a plug-in's tactic leaves, and what needs the term of a refused call in an entry that `first_of` goes past (R4.13.8).
The term of an `open` line that admits nothing reaches it only where a field is used (R4.12.6).
A known fault: before or inside an inner call that is refused, a term that waits for a type which nothing tells may be passed over too; it is in no term that is admitted.

- R4.16.1 What is read and put in no term is a question of its own: an annotation in a declared type (is `(x : A) → let _ : A′ = x in A′` a type); a `where` function's type that names a `let` of its context; a later `mutual` data member's parameter types; entries that a tactic's term omits.
  A recursive call's arguments reach it in the check of clauses; one in a tactic's text that the term does not use stays in it under a `let`, but inside an `unfold … in`.
- R4.16.2 Each is closed over the entries that it needs, in their order, under the symbols and faces assumed, and over the levels that an entry leaves open; "`A` is a type" is `λ _. Type 0 : (_ : A) → Type 1`.
- R4.16.3 They are asked once nothing is open and no hole has been met (a signature's before the body is read), before the declaration's own items; a no refuses at the text.
  A group that would be admitted while a question is still owed, a clause is unchecked, or a written term was neither read nor passed over by a rule, is `Internal`.
