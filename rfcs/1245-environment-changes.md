- Start date: 2026-12-22
- RFC PR: #1245
- Tracking issue: #1152
- Status: the design is accepted. Of the two designs in the [amendment](#amendment-what-has-to-change-below-std), design B is decided and built. See [what was built](#what-was-built)

# Summary

Add `std::env::set_var` and `std::env::remove_var`. Today the contracts of `var`, `var_os`, `var_bytes`, `vars` and `vars_os` say that the answer comes from the environment that the program *started* with. The first `set_var` makes that false. So this needs a decision about what those contracts say, before code. The proposal: the run keeps an append-only list of changes to the environment, the readers answer from the starting environment with those changes applied, and the starting environment stays available under a name of its own.

# Motivation

Rust programs set variables for the libraries they call and for the programs they start, and tests set one to try both sides of a branch. Rattle can read the environment but not change it, so such a program can't be ported.

It can't be added as an ordinary patch. This is `var_bytes` in `rattle/library/std/src/env.rt`:

```rattle
pub fn var_bytes(name: &[u8]) -> Option<&'static [u8]>
    ensures { specs.env.bytes_of result ≡ specs.env.first_value name.now (specs.env.environment this-call.ends) }
```

`specs.env.environment` is `environment_in` of `rattle/logic/descriptions/src/Io/Started.antt`, which reads the ghost name that "holds it from the start". It is one fixed value for the whole run. With a `set_var` that works as in Rust, `set_var("A", "1")` followed by `var("A")` would have to return both `1` and what the program started with. The proofs of `var` could then not be finished, and an axiom that closed the gap would prove anything.

# Guide-level explanation

```rattle
use std::env;

fn main() {
    // SAFETY: no foreign code in this program reads the environment.
    unsafe { env::set_var("MODE", "fast") };
    println!("{}", env::var("MODE").unwrap());

    unsafe { env::remove_var("MODE") };
    assert!(env::var("MODE").is_err());
}
```

Both have Rust's signatures and are `unsafe`, as in the 2024 edition. Both panic on what Rust documents as a panic: an empty name, a name with `=` or a zero byte, or a value with a zero byte.

A contract that is about the environment picks one of two meanings:

| A clause says | It means |
|---|---|
| `specs.env.environment this-call.ends` | What the program started with, as now |
| `specs.env.HasNow this-call.ends entries` (name proposed) | `entries` is what the start and the changes so far may give |

`var` and the other readers promise the second. A program that never calls `set_var` or `remove_var` can still prove the first about them, from a fact that says there were no changes.

# Reference-level explanation

## The list of changes

A clause can already speak of something that other threads add to: the log of system calls. `rattle/logic/descriptions/src/Io/Known.antt` holds it as a chain of ghost names, each with one link and the next name, and a clause says what is true of every log that the run may have by now. The changes to the environment get a chain of the same kind. A link is a name with `Some value` for `set_var` or with `None` for `remove_var`.

```antt
Change = List ℕ × Option (List ℕ)

changed : List Change → (start : List (List ℕ)) → List (List ℕ)
```

`changed` follows what Rust programs see on Linux. Setting a variable replaces its first entry, or adds one at the end. Removing one takes out every entry with the name.

The contracts become, in words:

- `set_var name value`: after it, the list has this change, and whatever it had before is still in front of it.
- `var name`: there is a list of changes that the run may have by now, no shorter than any that the caller already knows of, and the result is `first_value name (changed changes start)`.
- `vars`: the same, with `variables` in place of `first_value`. The iterator is a snapshot, as in Rust.

Another thread may add a change between two calls, so `set_var` followed by `var` gives the value only to a caller that knows no one else makes changes. That is the same limit that a program has about its log today, and `MayEndAs` in the same file shows how `main` can rule others out.

## How it runs

- The strings from the loader stay as they are, in read-only memory. The changes are in a table in `std`, behind a lock, that is empty until the first `set_var`. A program that has none reads one atomic more per `var`.
- `var_bytes` returns `&'static [u8]`, so a value that it may have given out can never be freed. The table therefore leaks a value that is replaced. The other way is to leave `var_bytes` on the starting environment and document it. See the unresolved questions.
- `temp_dir` and `home_dir` go through `var_os`, so they follow the changes without an edit.
- `process::Command` has a list of changes of its own for the child (`env`, `env_remove`, `env_clear`). What the child inherits has to become the changed environment, with the command's own changes on top.
- Windows has a module of its own, `env.windows.rt`, that keeps the same contract text although "nothing proves them for Windows". It has to get the same table, with names compared without case.

## Steps

1. The chain and `changed` in the descriptions, with the lemma that the list only grows. No contract changes.
2. The readers get the new contracts, over a list that is always empty. This shows what the change costs existing proofs, with no new behaviour.
3. The table, `set_var` and `remove_var`, with tests for replacing, removing, an entry that is there twice, a name with `=`, two threads, and a started program.
4. The same on Windows.

In this repository, step 2 reaches one proved program outside `std`: `rattle/tests/programs/inputs/variable`. Its `main` promises that the exit status is the first byte of `MODE` in `this-call.inputs.environment`, and its proof goes through `var_bytes`. It has to keep that promise word for word, with one more step in the proof: this program makes no changes. If that step is hard to write, the design is wrong. The other places that name the environment's specs are `std`'s own `env` modules, its `conversions` tests and the `echo` program, which uses only the part about arguments. Code outside this repository may depend on them too.

# Soundness and the trusted base

*This paragraph is incomplete: see the [amendment](#amendment-what-has-to-change-below-std).* Nothing new should be trusted. The table is ordinary Rattle code, and its contracts are proved like those of the rest of `std`. The definition of `changed` is part of what a reader of a contract has to understand, but a mistake in it makes a contract say something unwanted, not a false proof pass.

The risk is in the other direction: adding `set_var` *without* changing the readers. Then either their proofs fail, which is the good case, or someone marks them as assumed, and the two contracts contradict each other. Steps 1 and 2 come first so that this state never exists.

`Known.antt` and `Started.antt` are part of how a claim is stated, so a reviewer should read step 1 as a change to what claims mean, even though existing claims should keep their meaning word for word.

# Drawbacks

- Every reader's contract gets longer, for a function that few programs should call.
- A program that proves something about `var` has to say that nothing changes the environment. Now it gets that for free.
- A lock in `var` means that a signal handler can't safely call it.

# Alternatives

| Design | Why not |
|---|---|
| Do nothing | Programs that call `set_var` can't be ported. The contracts stay simple. This is a fair answer if porting isn't a goal yet |
| Weaken the readers to say nothing about the value | Loses a proved property for everyone, for the sake of a few |
| `set_var` that readers don't see, only started programs do | Simple and sound, but it has Rust's name with another meaning, which is worse than not having it |
| A value that owns the environment, passed to each reader | The strongest contracts, with no lock. But no Rust code has it, so nothing ports |
| `set_var` that needs a proof that no reader's result is used later | Can't be checked across crates |

# Prior art

- Rust: both functions became `unsafe` in the 2024 edition, because C's `getenv` in another thread may read while they write. `std` has a lock, but C code doesn't take it.
- C: `setenv` need not be safe to call from several threads, and what `getenv` returned may be overwritten.

# Unresolved questions

To settle here:

1. Is porting programs that call `set_var` worth a longer contract on every reader? If not, this RFC should be declined, and the two checklist rows should say so.
2. Should `var_bytes` follow the changes and leak replaced values, or stay on the starting environment?

Can wait for the implementation:

3. The names `HasNow`, `Change` and `changed`.
4. Whether foreign code linked into a program should see the changes through C's `environ`. This RFC says no. That would leave the functions `unsafe` only to match Rust.

# Amendment: what has to change below `std`

**Decided 23 Dec 2026: design B.** The question under [What is still open](#what-is-still-open) has an answer, and design B is built: see [What was built](#what-was-built).

The text from here to there is the proposal of 2026-12-22, as it was before anything was built. It comes from reading the definitions, and what follows from them is marked as expected where no proof was tried.

The accepted text says that nothing new should be trusted and that the table is ordinary Rattle code. That misses two things. Without a change under `rattle/logic`, the contracts above can't be proved.

## The two gaps

**The list has no name that a clause can know.** `executable_proofs` in `rattle/logic/contracts/src/Main.antt` sets up two ghost names at launch. Name 0 is the log of system calls, and only `main` gets it. Name 1 is what the program started with, and `tracks_ends` fixes it for the whole run. The hypothesis about statics gets name 1's fixed value and the bytes of the statics, but no name that it could still write to. `std` could allocate a name at the first `set_var`, but then no clause knows its number. A reader could promise "some list of changes", and nothing would tie the lists of two calls together or say that there were none.

**Nothing says that a program makes no changes.** The natural rule is that only an `#[unconfined]` function may call `set_var`. Being unconfined is `Granted usual_permissions`, defined in `rattle/logic/triples/src/Memory.antt`: exits are final for the program's guarantee, and every system call is free in it. A stored formula can hold that fact (`has_permissions`, which `File` uses), but there is no formula or clause for its opposite. So a confined `main` that reads a variable can't rule out that some other code had the permission and changed the variable. That is the step that `rattle/tests/programs/inputs/variable` needs.

## Design A: the accepted list, with its trusted changes named

| File under `rattle/logic` | Change |
|---|---|
| `contracts/src/Proofs/Start.antt` | A third name, `tracks 2 nil ∗ tracks 2 nil`, set up like the first two |
| `contracts/src/Link.antt` | `Proofs.starts` hands it on |
| `contracts/src/Main.antt` | `ExecutableProof.statics` receives it, so that the invariant of `std`'s table can own the end of the chain |
| `descriptions/src/Io/Started.antt` | Name 1 also holds a mark: this program may change its environment |
| `descriptions/src/Linking/Main.antt` | `main`'s `requires` says whether the mark is there. It is there exactly when `main` is unconfined |
| `descriptions/src/Io/` | The chain, `changed` and `HasNow`, as in step 1 above |

`Machine`, `Granted`, `Guarantees` and `IsAdequate` stay as they are. `set_var` and `remove_var` require the mark, and the table's invariant is "no changes, or the program has the mark".

Whoever builds the list of statics has to give the new name to exactly one of them, and to drop it when the program doesn't link `std`'s table. How the link picks that static is not worked out here.

## Design B: only the mark

This leaves the launch theorem and the machine model alone. There is no third name and no chain, so of the table above only the two rows for `Started.antt` and `Linking/Main.antt` remain, with the proofs and the launcher code that name `started_with`. `Executable` already takes `started` as a parameter, so `Main.antt` needs no edit.

The contracts, in words:

- `set_var` and `remove_var` require the mark. They promise nothing about later reads.
- `var` and the other readers promise what they promise today, *if the program doesn't have the mark*. If it has, they promise nothing about the value.

At run time both functions work as in Rust, with the same table in `std`. Its invariant is "empty, or the program has the mark".

What B gives up: no contract can say that `var` returns what `set_var` has set. Tests show it, proofs don't. A gives that only to a caller that can rule out changes by other threads. And because an unconfined `main` "can promise nothing" (REFERENCE.md), A's extra facts can reach contracts of functions inside such a program, but never the claim about the whole program.

## Why no false statement can get through

- The claim about a program is about its MIR and its trace, not about ghost names. `IsAdequate` is a theorem that AnTT checks again after either change. Its statement stays the same, so a mistake in the new names or the mark makes a proof fail.
- In A, the third name only adds to what the launch has to supply. If the launch couldn't supply it, `executable_proofs` would no longer check.
- The mark is a fixed part of name 1's value. No code can add it during a run. `set_var` can't be called without it, so in a program without it the table stays empty, and the readers' condition is proved from the invariant and not assumed.
- If the launch set the mark wrongly, `main`'s `requires` would not follow from `started`, and the link's proof would fail.

One part does need a reader's eye, because no proof can judge it: `Started.antt` is part of how a claim is written down. `arguments_in` and `environment_in` have to give the same values as now, with and without the mark. The lemma `in_a_claim` in `rattle/logic/statements/src/Io/Started.antt` already states that and has to be proved for both cases.

## A program that never changes its environment

- A confined `main` has no mark. The text of its contract and its claim stay word for word the same, including `variable`'s.
- Its proof gets one more step, expected to be small: `main`'s `requires` says that there is no mark, and that meets the condition in `var_bytes`' contract.
- A *function* that promises something about `environment this-call.ends` after calling a reader has to require "no mark" too, or carry the condition into its own promise. This is the real cost, and code outside this repository pays it as well. Both designs have it.
- An unconfined `main` has the mark even if it never calls `set_var`, because the mark follows from `main`'s attribute and not from a search through its code. Its functions lose today's promise about `var`.

## What is still open

Between an unconfined `main` and `set_var`, each function has to pass the mark on. Written as a clause, that would stop ported Rust code, which has no clauses. The contract of an `#[unconfined]` function should therefore include the mark by itself (`rattle/logic/descriptions/src/Function.antt`, where `permissions_if` is). Not checked: whether every place that calls an unconfined function has the mark at hand. `File` stores the permission alone, and closures and trait methods may too. This should be the first thing to try, because if it fails, neither design serves ported code.

## Other ways

| Design | Why not |
|---|---|
| Link the mark to `Granted` with a new field in `Machine` | Solves the open point for certain, but changes the machine model that every proof is stated over |
| A formula that says "not granted" | Smaller than that, but each reader's clause still needs something to name |
| Readers promise "some list of changes" and no more, with a second reader for the starting environment | No change below `std`, but `variable` can't keep its promise through `var_bytes` |
| Only `Command::env` for started programs | Sound today, but a program that calls `set_var` still can't be ported |

## Recommendation

Build B, starting with the open point. It makes ported programs run, keeps every claim about a confined program, and leaves the launch theorem alone. A contains B's mark, so the list can be added later if someone needs to prove what `var` returns after `set_var`.

What the decision for B means: steps 1 to 3 above become the mark, the readers' condition, and the table. The chain, `changed` and `HasNow` wait. No contract can say that `var` returns what `set_var` has set until someone adds A's list on top.

# What was built

**An unconfined function needs no clause.** Being unconfined is `Granted usual_permissions`, and that alone gives the mark. The launch puts one more fact beside what the program started with, in the invariant that every part of a program can already read: `Granted usual_permissions → is_confined ≡ false`. It is proved once for a whole program. If `main` is confined, nothing in it has that permission; if `main` is unconfined, the mark is there. So nothing between `main` and `set_var` passes anything on, closures and trait methods included, and ported code needs no clause.

What differs from the text above:

- The mark is not only in `main`'s `requires`. It also reaches each unconfined function through that invariant, so more files changed than the two rows of the table: those under `statements/src/Io` and `statements/src/Linking` that name what the program started with, and `linux/host/src/Loading.antt`.
- `set_var` and `remove_var` have no `requires`. They are `#[unconfined]`, which says the same.
- The names are `specs.env.IsFixed` (the program makes no changes) and `specs.env.MayChange`. Each reader's clause starts with `IsFixed this-call.ends →`.
- The table is a list that only grows, and takes no lock. So a reader never waits, also in a signal handler.

What a program that calls them should know:

- Each change keeps its name and value until the program ends, and each reader passes all the changes so far. A program that changes variables in a long loop gets slower and larger.
- `var_bytes` follows the changes (the second unresolved question).
- C code that is linked into the program doesn't see the changes, and neither does `GetTempPathW`, which `temp_dir` asks on Windows.
- `std::process` can't start a program yet, so what a started program inherits is still to be done with that.

# Revisions

- 2026-12-22: first draft.
- 2026-12-22: proposed amendment: the changes that the design needs under `rattle/logic`, and a smaller design without the list.
- 2026-12-23: decided for the smaller design, B.
- 2026-12-23: built. An unconfined function has the mark without a clause.
