- Start date: 2026-12-22
- RFC PR: #1239
- Tracking issue: #

# Summary

Close the gap between what a Rattle programmer writes and what AnTT proves, by translation validation: after every
compile, a small checker that is itself proved in AnTT relates the parsed source of each function to the program the
front end made of it, and refuses a function whose two meanings differ. The meaning of the source is defined on the
parser's own tree (`Ast`), for a core of the language that grows slice by slice; the meaning of the output reuses the
operators that the MIR semantics already has. The front end (expansion, resolution, type checking, elaboration) is not
reproved and can change freely. What it cannot do is hand on a function in the core with a different meaning without the
checker saying so. A first slice (functions over `u32` and `bool` with `let`, arithmetic, comparison and `if`) is
checked in AnTT for the real `max2`, with controls that refuse wrong MIR and a dropped `ensures` clause.

# Motivation

The compiler is proved from MIR down to x86-64 bytes. The step before it, from source text to MIR, is trusted:
`THREAT_MODEL.md` says the surface language has no defined semantics and the front end can silently miscompile some
programs. Only the parser is tied to a grammar (`compiler/syntax/specs`). So today a user who reads `ensures { result ≥ a }`
and a function body may rely on a proof that is about something else: the MIR whose relation to the text nobody states.
The worst case is not a crash. It is a clause dropped or reread on the way to AnTT, and a proof of the wrong
statement that checks.

What the pipeline looks like, as read from the repository:

| Step | Where | Status |
|---|---|---|
| text to `Ast` | `compiler/syntax` | proved against `specs/Grammar.antt`, which AnTT can also run |
| `Ast` to typed body | resolve, typeck, elaborate, borrowck (about 570 `.rt` files) and what they use | not proved, no spec says what a source function means (`compiler/body/README.md`, "Not here yet") |
| typed body to MIR | `compiler/lower` | proved to produce `body/specs/Lowering.antt`'s MIR |
| MIR to x86-64 | backend | proved |
| clause text to an AnTT statement | the `contracts` step, AnTT's elaborator | trusted: "which variable each name in a clause means is decided with the clauses, and that step is trusted" |

The unproved link is therefore short in the number of steps and long in code: from `Ast` to the typed body, and from
clause text to a statement. `rattle/reference` is a second front end written in AnTT. It is used for the bootstrap,
but it is not proved against any meaning and its MIR "isn't the same text" as the compiler's.

No earlier plan exists: the roadmap says only that the step is trusted at every level.

# Guide-level explanation

A user of the proved compiler sees one more line per function in the build report:

```
validated  max2         source and MIR agree (core: u32, bool, let, if)
unvalidated sort3       outside the validated core: calls, loops
```

and, when the front end gets a function in the core wrong, a refusal at build time instead of a proof about the wrong
program:

```
error: max2: the MIR does not mean what the source says
  at a = 1, b = 2 the source returns 2, the MIR returns 1
```

What a user may claim: for a function reported `validated`, the contracts and proofs they wrote are about the program they
read, up to the trusted items listed below. For `unvalidated`, nothing changes from today.

For a contributor of the checker, the work is to add one construct at a time to two definitions in AnTT, the meaning of
the source and the meaning of the output, and to the proof that the checker is sound for it. A construct is in the core
once its two meanings and the soundness lemma are checked.

# Reference-level explanation

## Where to cut

Validation can sit at three places. They differ in how much of the pipeline they leave outside.

1. `Ast` against MIR. Leaves the whole front end outside (good), but the checker has to know what typed-body-to-MIR does,
   which is already proved. Relating it again is redundant work.
2. `Ast` against the typed body. The typed body is "MIR's structured control flow with the source's types, places,
   moves and names". It is the first thing in the pipeline that has the structure of MIR and the names of the source.
   `compiler/lower` is proved to turn it into MIR, so a relation proved here carries down to MIR. Recommended.
3. Typed body against MIR. Nothing to do: proved.

The recommendation is the second cut, with the proved lowering for the rest. The slice below checks the first cut
directly on the real MIR of `max2`, because that is what can be run today without changing the compiler. The slice is
written so that its meaning of the output is a small evaluator over the `Function` record of the MIR syntax, and the same
evaluator shape applies to the typed body.

## The meaning of the source

The source meaning is a function on the parser's tree, `Ast`, not a new language with a new parser. It is defined for a
core and is partial: anything outside the core gives `unsupported`, not an answer. A run ends in one of three ways:
`ok value`, `faulted` (a case that MIR also calls undefined, such as overflow in strict mode), or `unsupported`.

Operators are not redefined. Source `a + b` on `u32` means whatever `RattleLanguage.Operators.binary_value` says for the
corresponding MIR operator, in `strict` mode, because the language's meaning of arithmetic is the MIR's. What the source
meaning adds is what the elaborator decides: which name is which variable, what a literal's type is, which operator an
`Ast` token means, and what `if`, `let` and a block's last expression do.

## The meaning of the output

For the slice: `Mir.run : Function → List Value → Result Value`, a structural evaluator over `Body` and `Statement`
for assignment, `cond` and `return` with operands and binary operators. It uses `binary_value` and `constant_value`
of the language semantics. It is not the denotation of the full machine, and this is the first thing a later slice must
change: the evaluator should be shown to agree with the machine's meaning (`logic/semantics/denotation`) for the
statements it covers, so that "the MIR runs to this value" is the real notion.

## The relation and the checker

Slice 1 states the relation per function, as a theorem in AnTT:

```
agree : (a b : ℕ) → a < 2^32 → b < 2^32 →
    (source_side a b ≡ mir_side a b) × Defined (source_side a b)
```

`Defined` rules out the case where both sides are `unsupported`, which would be an equality that says nothing.

The step after, which is what the recommendation needs, replaces the per-function theorem by a checker: a function in
AnTT from (`Ast` function, MIR function) to a Boolean, with a proof that `check ast mir = true` implies the two agree on
all arguments. The checker normalizes both sides into one small symbolic form (a sequence of `let x = op a b`, ending in
`return` or in `if c then … else …`) and compares them as trees. This does not need the evaluator to be run on each
argument. It handles different names and temporary variables on the two sides, because the normal form drops names.

## Contracts

A clause is read twice today: once by the elaborator into an AnTT statement, and once by the user. The first slice makes
the target of the reading a small language (`Clause`) with a `meaning`, and shows that the meaning of the hand reading of
`max2`'s clause equals the compiler's term `Rattle-t1-contracts.max2-ensures-as-written` (compared by reading the printed kernel terms), and that a reading that drops a conjunct is not that statement. The step to take afterwards is a reader
from clause text to `Clause`, written and proved in AnTT. Then the compiler's term is checked against the meaning of the
reading, per function, by the same checker.

## What Slice 1 contains

The project `rattle/reference/validate` (library `RattleValidate`):

| File | Content |
|---|---|
| `Result.antt` | `ok`, `faulted`, `unsupported`; `Defined` |
| `Source.antt` | meaning of `u32`/`bool` functions on `Ast`: literals, names, arithmetic and comparison, `if`/`else`, blocks, `let` |
| `Mir.antt` | the evaluator over `Function` (assign, cond, return) |
| `Max2Text.antt`, `Max2Ast.antt` | the source text of `max2` and its tree. That the grammar makes that tree of that text is run by `tools/check_loop.sh`, not proved: the kernel stops the proof at its step limit (see below) |
| `Max2Mir.antt` | the compiler's MIR for `max2`, as AnTT source written from the compiler's own term |
| `Max2.antt` | the theorem `agree` |
| `Controls.antt` | three wrong MIR programs, each refused |
| `Clauses.antt` | the clause reading, equal to the compiler's term, and a dropped clause refused |
| `tools/` | scripts that write the files above from the compiler's output, and a script that compares terms |

# Slices

Each slice has a "done when". After it, the claim a user may make is stated.

**Slice 1 (written, a pull request of its own): one function, checked by a theorem.**
Done when: `antt check` of `rattle/reference/validate` admits every declaration with no hole, axiom or `proved = False`;
the `agree` theorem for `max2` is checked; the three controls are refused; `tools/check_loop.sh` finds the kernel form of `Max2Mir.max2_mir` equal to the
compiler's printed term and the tree of `Max2Ast` equal to `Grammar.file` of the text.
A user may claim: nothing about their programs. The claim is about the method: for one real function and one real
contract, the source meaning, the MIR and the clause meaning can be defined and related in AnTT, and wrong MIR is
refused.

**Slice 2: a checker, not a theorem per function.**
Done when: a function `check : Ast → Function → Bool` in AnTT and a theorem that `check ast mir = true` implies `agree`
for all arguments, for the core of slice 1 (`u32`, `bool`, `let`, arithmetic, comparison, `if`, blocks); `max2` and at
least ten more functions from the library pass it, and the three controls and a second set of mutations (a changed
constant, a changed operator, a dropped `let`) fail it; the compiler calls it on every function and prints
`validated` or `unvalidated` per function.
A user may claim: for a function reported `validated` and in this core, the MIR computes what the source says, for
values in range, and overflow faults where MIR faults.

**Slice 3: calls, every integer type, `usize`.**
Done when: the checker covers non-recursive calls, `u8` to `u128`, `i8` to `i128`, `usize` and `bool` operators, with the
callee related by its contract or its body; `usize` is added to `constant_value` (it has no case there today).
A user may claim: the same, for straight-line and branching code with calls.

**Slice 4: contracts end to end.**
Done when: a reader from clause text to `Clause` is written in AnTT and proved against the grammar of clauses; the checker
compares the compiler's emitted statement with the reader's meaning for every `requires`, `ensures` and `total_if`; a
dropped or reordered clause is a build error.
A user may claim: what they read in a clause (for the clause language covered) is what AnTT proves.

**Slice 5: loops, references, drops, traits.**
Done when: each construct is in the core with its meaning and soundness lemma. This is not one slice. Loops need
invariants or fuel on both sides; references need the ownership model that the typed body already carries; traits and
generics need the dictionary-passing choice to be stated.
A user may claim: coverage grows by construct; `unvalidated` stays visible in the report for the rest.

# Soundness and the trusted base

What stops being trusted, once slice 2 is in: for a function in the core, the elaborator's choices (name resolution,
literal typing, operator selection, branch structure).

What stays trusted:

- The parser is proved against the grammar spec; the grammar spec itself can only be checked by
  reading it.
- The meaning of the source on the core is a definition. It is a meaning the maintainers must be willing to call "the
  language". If it is wrong for a construct, a wrong compiler can agree with a wrong meaning. This is why slice 1 reuses
  the MIR's operators and why the core grows slowly.
- The evaluator for MIR in slice 1 is not the denotation of the full machine (see above); closing that is a named step.
- The text-to-clause step, until slice 4.
- That the tree of `Max2Ast` is what `Grammar.file` makes of the text: run (`tools/check_loop.sh`), not proved, in
  slice 1. The kernel's step limit stops `refl` on the whole file (more than 346,530 steps), although the kernel does
  run the same grammar on the function body inside `agree`. Slice 2 parses with `Grammar.body` inside the proof, or
  takes the parse as an input of the theorem, as `compiler/syntax/specs/Parsing.antt` does (`IsBody`).
- Extracting the compiler's terms into AnTT source (`tools/kernel_to_antt.py`, `tools/nf_to_antt.py`). This is not
  trusted in the sense that matters: `tools/compare_terms.py` prints both again and compares them. The comparison tool is
  a short script that a reviewer can read.
- The driver that decides which function is passed to the checker and the one that reports "validated".
- The AnTT kernel, the bootstrap binary and the rest of the current trusted base.

A false proof cannot come from this change: nothing in it adds an axiom or weakens a check, and the checker's verdict
can only turn a build into a failure, not a failure into a pass, as long as the compiler treats `unvalidated` as
unchanged from today.

# Drawbacks

- A meaning of the source that someone has to own and keep in step with the language.
- The checker adds build time per function; slice 2 must measure it.
- The report line "validated" can be read as more than it says. The wording must name the core and the trusted items.
- Coverage grows slowly. The constructs that carry the most risk (references, traits, loops, drops) come last.

# Alternatives

(a) **A meaning for the whole surface language, and a proof of the front end against it.** The right end state, and years
of work: the front end is large, and elaboration (traits, inference, borrow checking) is the part for which
no spec exists. Proving it would make the front end impossible to change without reproving. Not chosen as a route, but
slice 5 is where its pieces appear.

(b) **Translation validation.** Chosen. The front end stays free; each function is checked after the fact; the checker is
small. Its cost is that the meaning of the core has to be defined, and that the checker can only say yes or no per
function.

(c) **A second proved lowering in AnTT, compared with the compiler's output.** `rattle/reference` is already a second
front end, but it is 10,000 lines and not proved. Comparing two independent programs only finds a bug that the two do
not share, and it needs the output to have the same shape, which breaks on temporaries and padded variable lists (the MIR
of `max2` has ten variables, six of which are filler). A symbolic normal form, as in (b), is more robust than comparing
text. If the reference front end is later proved, it becomes a producer of candidates for the checker, not a replacement.

(d) **Contracts only.** Narrower, and the part with the worst failure (a silently dropped clause). It is included as
slice 4 and started in slice 1, because the trusted clause step is small enough to reach early. It does not by itself say
the function body means what the source says, so it is not the whole recommendation.

If nothing is done: the guarantee of a proved compiler stays "from MIR", and a user must trust the front end without a
way to tell which functions it handled correctly.

# Prior art

CompCert validates some passes by translation validation, such as register allocation. CakeML proves its
compiler against a source semantics, with a verified parser. Alive2 checks LLVM optimizations per function and refuses
a wrong one. seL4's C-to-Isabelle and Verus/Creusot reuse a front end (rustc) and trust it. Lean and Coq elaborate
untrusted and check the result by a small kernel: the same split is used here, with the checker as the small thing.

# Unresolved questions

- Whether the second cut (against the typed body) can use the typed body as the compiler holds it, or needs it emitted
  as a file like the MIR; the first slice was done on MIR because that is what a build leaves on disk.
- How many integer-typed constructs can share one soundness lemma (overflow modes).
- Whether `unsupported` should be an error for a function with a contract (a function the checker does not cover has
  an unchecked reading).
- Where the clause language ends: the clauses in the library use names, arithmetic, quantifiers and calls.

# Revisions

- 2026-12-22: first draft, with slice 1 written and checked.
