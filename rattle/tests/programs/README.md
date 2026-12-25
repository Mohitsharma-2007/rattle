# The programs

Each is ordinary source, and most have variants that must not prove. `variants.sh` checks that each fails for its own reason, and usually that a harmless edit in the same place still proves.

Start with a program's `main`, whose contract is its claim. The build gives an executable only if AnTT proves that the program's MIR meets it. [The backend's theorem](../../compiler/backend/codegen/specs/Program.antt) then says that the executable [meets it too](../../compiler/backend/refinement/linux/specs/Claim.antt), on the model of x86-64 and Linux. A claim to end holds only of fair runs, in which no thread is starved. Any system call may block, so a program that does IO has no such claim.

| Folder | What it shows | Exits with | Must not prove |
|---|---|---|---|
| `quadratic` | Plain floats never give a NaN, and only a `MaybeNan`'s bits are nondeterministic | 3 | The square root of a number that may be negative. That a NaN's sign is clear. |
| `quadratic/solve` | The same formula, for coefficients from its input, up to 2^500 and with `a` not 0 | 0 to 3 | Letting `a` be 0. Claiming another formula. |
| `vec` | Unsafe code, generics compiled once, a returned `&mut`, and termination across crates | 33 | Keeping the old buffer after growing |
| `counter`, `dekker` | Starting and joining threads, atomics and a `Mutex` | 200, 0 | Dekker's lock with only acquire and release |
| `mutex` | A `Mutex` with no level, and no clauses | 0 | Taking it under a lock with a level |
| `endless` | A total function that starts a thread which never ends | 7 | Calling it from a total `main` |
| `queue` | A `&mut` inside a `dyn` closure behind a lock | 15 | Forgetting to spawn a task |
| `assuming` | Calling C, whose contracts the verdict lists as axioms | 42 | Dividing by zero. An import that the build doesn't list, even a dependency's. |
| `importing` | A claim through an import that gives its module terms | 42 | Giving it another term |
| `cat` | A contract about IO, for a run that may never end | 0 | Ignoring a short write |
| `cat/vectored` | The same with `readv` and `writev`, on a list whose length depends on the input | 0 | Ignoring a short write. Listing the wrong buffer. |
| `inputs/echo` | A claim that names the program's arguments | 0 | Skipping an argument. Printing a fixed string. |
| `inputs/variable` | A claim about its environment | 102 | Reading another variable |
| `cp` | A claim about two files | 0 or 1 | Copying a file onto itself. A use after close. Swapping the files. A zero byte in a path. |
| `cp/named` | A claim about files that names the program's arguments | 0 to 2 | |
| `linux/others` | Raw calls with unusual parameters | 42 | `openat2` without `O_NOCTTY`. A message of another size. |
| `linux/unclaimed` | Raw system calls | 42 | A path with no zero. A call from total code. |
| `linux/exists` | A claim about raw calls | 1 | Closing another descriptor. |
| `linux/signals` | Reading a signal while another thread runs | 15 | |
| `linux/sockets` | Raw calls whose buffer's size is in memory, over the loopback | 42 | |
| `linux/options` | A socket's options, by raw calls | 0 | |
| `linux/tcp` | A connection's options, counts and abrupt close, and a thread's name, by raw calls | 0 | |
| `reopen` | One thread drops a file while another opens and writes a second | 0 | |
| `replace` | Renames a file into place only after it has written and closed it | 0 | |
| `replace/durable` | The same, after a sync, with `OpenOptions` and a clock | 0 | Renaming before the sync. Ignoring its failure. |
| `save` | Copies its input to a file, and writes only what a read gave. | 0 or 1 | |
| `head` | Reads its input through a buffer, and prints the first line of all that it read. | 0 or 1 | |
| `printers` | Two threads print with no lock. The claim is of attempts, which may fail. | 0 | |
| `ended` | A session ends, so its one write is all that it made. | 0 | |
| `removers` | Each thread gets its own session. On return the log contains one attempt to remove `a` and one to remove `b`, in either order. | 0 | |
| `removers/reuse` | One session makes seven calls and ends. It makes `p`, tries to remove and rename a `p/a` that isn't there, makes it, renames it there and back, and removes it. The claim is of those seven attempts, which may fail. | 0 or 1, aborts if `p` can't be created | |
| `creators` | Each thread creates its own file from its own session and writes its text to it. If `p/a` or `p/b` can't be created, it tries `a` or `b`. The claim says which session made which file, and that it then tried once to write its text there and closed it. Any attempt may fail. | 0 | |
| `cancel` | `async`, a borrow across an `await`, pinning and cancellation | 0 | Breaking its `canceled` clause |
| `allocator` | A trait whose methods own memory, and whose impls each say what, also through a `dyn` | 1 | Freeing a block twice. An impl that gives too small a block. A `dyn` whose clauses aren't its hidden type's. |
| `bare` | A program without `std` that picks its global allocator | 5 | |
| `chosen` | A program that picks its global allocator, and allocates in a destructor | 42 | An allocator that calls `Global`. A destructor that doesn't declare `Global`. |
| `noting` | A global allocator in the program's own crate, with a thread local that is destroyed | 7 | An allocator that calls `std`, directly or through another definition, may not end, lends for less than the run or has a heap for each handle. One whose thread local uses `Global` or an `extern "Rattle"` type. One whose static holds an `UnsafeCell` directly. |
| `text` | Showing an integer and parsing it gives it back, and so does pushing and popping a character. Every text is UTF-8. | 42 | Parsing at a type that is too small. Claiming the digits of a padded or hex number. Learning what a `dyn` iterator gives. Making text from bytes that aren't UTF-8. |
| `boxes` | `core`'s `Allocator`, by hand and through a `Box<T, A>`, over the heap and an arena | 7 | Using a freed block. Freeing twice, or with another size, alignment or heap. A box that outlives its arena. An impl that ignores the alignment. |
| `separate` | Separate, pipelined proofs that stop early | 42 | `b`'s old proof, after `a` weakens a contract |
| `reports` | A panic prints, under a claim of no IO. `reports/never` is proved not to panic. | Aborts | |

`steps`, `narrow_inline`, `triples`, `allowing` and `local` are small extra ones. `steps` is proved to end, though it calls through a function pointer, and has a destructor that allocates through one. `narrow_inline` does `u16` arithmetic on the low bits of larger numbers, in every kind of build. `triples` shows `spec { λ run. .. }`, which the other clauses are sugar for, `triples/marks` writes each mark as one, and `allowing` limits what a call does. `local` has a thread local, and exits with 42 only if each thread has its own, though its claim is just a bound. `operations` uses MIR's operations from outside `core`. `destructors` has programs whose thread locals have destructors. Start with `initial` and `cache`, which use `thread_local!`. `diamond` and `chain` test the order, and `uses` and `layers` rely on it across crates. `branch` proves that a use which isn't declared is never reached, and `late` makes one and aborts. `nested` takes two locks in a destructor. `levels` has a clause and a ghost parameter in `Type 1`, and items with several levels.

`by_hand` has the worked examples of [the page on proofs by hand](../../docs/BY_HAND.md) and [the reference](../../docs/REFERENCE.md). `hello` prints a line in the dialect. `asm_identity` and `assembly` have an `asm fn`, and `blocks` has an `async` block with clauses. `linear` holds linear items in a container, `migrating` moves futures between threads, and `showing` claims what a `Display` writes.

`macros` shows proofs about code that macros wrote. `impl_trait` shows that a caller's proof needs no edit when the type behind an `impl Trait` changes. [`orders`](orders/README.md) shows named impls, and `keyed` shows invariants that cite a bound, whose members `keyed/bank` picks at run time. `keyed/channel` is a library's channel, over a `KeyedMutex`.

`later` has generic `async fn`s, which another crate runs without seeing their frames.

`forks` has total generic code that forks and joins to any depth, and a join under a lock.

`feeding` has a total generic method whose clause names its own bound's ghost members, as a hash's does.

`families` has a generic associated type and generic methods, which another crate's generic code uses. `lending` does the same for associated types that take lifetimes, and also calls through a `dyn`. `shapes` calls a `dyn`'s methods that return `Self`.

In `owner`, a crate outside the library defines a pointer that can own a `dyn`.

In `tied`, two threads each use a cell of their own, with no atomics.

`cells` uses a `Cell` with plain writes: through two aliases, inside another cell, moved to a thread, and under a lock.

In `writers`, one `write_all` serves a buffer and a file that owns the log of system calls, both generically and through a `dyn`.

`set` shows a search tree with an invariant, and a client that sees neither that nor its fields.

## What `main`'s contract claims

- `ensures` holds if it returns or exits. With no mark, it may still panic or run forever.
- `#[never_panics]` rules out a panic, and `#[total]` also says that it ends. A crate's mark counts too, though `main`'s own `#[partial]` cancels `#![total]`. `main` can't have a `total_if` or a `panics_only_if`.
- With no `io` clause it makes no system call, unless it has no clause at all and its crate's root is in the Rust dialect. `always io` is checked after each completed call. A verdict allows any way of sharing the calls out among sessions, so its `always io` should use `Own`, or `Kept` with a claim about every session. Those are about the last call, and don't belong in an `ensures io`.
- An `#[unconfined]` `main` claims nothing of its IO or its status.

Many programs spell out their claim in `proofs/Guarantee.antt`. That is only a test, which a program doesn't need.

## What is trusted

- The definitions: MIR's semantics, `logic/guarantees`, `logic/linux/calls` with what `logic/linux/table` copies from the model of x86-64 and Linux, `logic/linux/inputs`, for an `asm fn` `logic/assembly` and `logic/routines`, and [those that state the backend's theorem](../../compiler/backend/refinement/DETAILS.md#reading-order), with [what they assume](../../compiler/backend/refinement/DETAILS.md#what-is-assumed).
- With foreign functions, also `logic/foreign`'s `Verified` and `contents_of`, `logic/statements`' `code_of`, `all_contents` and `all_linked` with what they cite, `linux_host`, the prover's `theorem/foreign.rt`, `theorem/misread.rt`, `theorem/spelling.rt` and `verdict/assuming.rt`, the command line's `axioms.rt` and `hosted.rt`, and [what the threat model adds](../../docs/THREAT_MODEL_DETAILS.md#with-foreign-code). `compiler/proving/statements` is trusted to give an import's contract only the instances that its header describes, and for what `theorem/foreign.rt` reads from it.
- How `main`'s clauses and its crate's marks are read: the front end with the driver's erasing of tests, `compiler/proving/descriptions` and `drafts`, the prover's `source.rt`, `headers.rt`, `hiding.rt`, `headers/metavariables.rt`, `headers/unsupported.rt` and `constants/scalars.rt`, and `logic/generated`. In `compiler/proving/statements` it includes `declared.rt`, `data/rules/impls.rt`, `summary.rt`'s `Marks::of` and how `functions/allowances.rt` applies `Allows.antt`, of which AnTT checks only that the list was read right. The prover's `headers/validating.rt`, `theorem.rt` and `select.rt` are trusted to have AnTT check the claim against that reading. Its `contracts/owed.rt` is trusted to write the check of `Allows.antt`, to keep `proofs/Impls.antt` apart from the specs, and to make opaque each definition that cites that file.
- The specs that those clauses cite, including any part of a library that a `rattle_logic` adds. Such a library comes after ours, can't take one of their names, and may have only the axioms that the build lists. Those that the verdict prints are trusted, as are the facade's `axioms.rs` and the command line's `axioms.rt`, which print them. Every claim about IO cites `logic/descriptions/src/Io/Sessions.antt`. Most cite `library/std/specs/System/Io.antt`, for `Own` and how it reads system calls as input and output. For `inputs/` those specs include `library/std/specs/System/Env.antt`'s `first_value`, and `logic/descriptions/src/Io/Started.antt`. For `cp`, `reopen`, `replace`, `save`, `durable`, `head`, `ended`, `printers`, `creators` and both `removers` programs they also include its `Files`, `Fs/Clauses` and `Fs/Paths`. For `linux/exists` they include `library/std/specs/System/Linux.antt`.
- That AnTT checked the same MIR that was compiled. A `Verdict` carries `WasChecked` (`compiler/proving/prover/specs/Verdict.antt`) as a premise, from which nothing is derived. It names the logic's axioms that the check accepted, and the command line lists those. It rests on `Accepted`: that `Project::check_last` and the facade hand AnTT those libraries and axioms, that a check passes only with no error, hole or other axiom, and that it refuses a second library at one path (AnTT's `Plugins::new`, which also gets the interfaces' libraries), a library under a folder's name (the facade's `find_shadowing_folder`) and a second definition of one name (the facade's test `a_name_is_defined_only_once`). Any proof in `compiler/antt` could give `Accepted`, so those are trusted, and so is the visibility of `compiler/antt/accepted`. It also rests on quote's specs, whose names only `compiler/proving/quote/tests` checks (it is manual: run it when quote or MIR's syntax changes), `code_term`, the names that quotes take from `logic/generated` (such as `nil`, `cons` and `string_of`) and `logic/glue`'s `targeting`, and the command line's steps. The theorem doesn't mention an `asm fn`'s own body, so that a theorem file holds it is trusted. `WasChecked` would still hold if `Module::take_instance` gave the theorem an extra hypothesis, so the prover is trusted not to call it on the program's module. It would also hold if the prover gave AnTT other logic folders, interfaces or caches, or a `main-guarantee` that it wrote itself, so the prover is trusted not to do those either.
- That theorem files and AnTT's caches hold what this compiler wrote, and so Bazel, its caches, and any prechecked proofs that you take. Bazel keeps them current. By hand, a theorem file lists its crate's files and its dependencies' specs and interfaces, by the paths that its steps were given, and the verdict refuses it if one has changed. Their checksums catch damage, but not forgery.
- The list of the logic's libraries that a build declares, which Bazel makes from the tree. For those in `//bazel:stated_logic`, which include Linux's calls and what each does, the compiler accepts only the ones that it was built with. The rest, such as `logic/checker`, are only declared. Each step checks its libraries against the list before AnTT reads them, so they must not change during a step, and it refuses a file that was made in another logic. By hand, empty a step's cache after changing that list.
- That the command line says which `--processor` a verdict is for, and which `asm fn`s run their bodies.
- AnTT, and the compiler's binary: [the bootstrap](../../bootstrap/BACKEND.md#what-is-trusted), and the foreign code that is linked into it.
- For other functions' contracts, also that the source means its MIR, which includes expanding macros and computing constants, and [the logic's types and contracts](../../logic/README.md#what-to-read), with each `impl Owns`. AnTT checks each statement against `compiler/proving/descriptions`, except for a closure's clauses. A returned closure's are part of its function's contract, so `compiler/proving/statements/src/closures` is trusted for what they say. A `prove!` is only a hint, and is in no statement. Both sides write their terms with `drafts`, and take a contract's assumptions from `compiler/types/src/handles`, so that check could miss a bug there. The prover's `headers/accounting.rt` is trusted to find any function that a theorem leaves out. Its `closures/returned.rt` is trusted to put the real type in place of a returned `impl Trait`, which it does before either side reads the header. With no verdict above it, a library's theorem also rests on how `compiler/proving/goals` and the prover list its imports.
- For a clause that cites a derived `Clone`'s `is_clone`, also `compiler/proving/statements/src/data/clones.rt`, with the search for impls in `derived.rt` beside it. AnTT checks that `clone` ensures it, but not that it says as much as it should. The same goes for a derived `Debug`'s text, with `debugs.rt` and `library/std/specs/Derive.antt`, a derived `Default`'s `is_default`, with `defaults.rt`, and a derived drop's claims, with `drops/claims.rt`.

The type checker has known holes. So with `proved = False`, safe code can crash. The known cases get no verdict, though only because proofs don't support them yet.

## What the claims don't say

- **Nothing is claimed, not even memory safety, once a program opens a special file,** such as `/proc/self/mem` or most devices. No proof checks this, and any path can be a link to one. So a program that takes paths from others needs a sandbox.
- **Any program may abort for lack of heap, stack or room for tables, or for a type that is too large or nests too deeply.** Nothing bounds those, though a limit on `main` can ban the heap's abort, as in `allowing/frugal`. So even an executable that aborts at once meets the backend's theorem.
- **A smaller `--max-type-depth` makes a claim say less,** since more types are then too deep, and that abort meets any contract.
- **A claim with no `io` clause is about one status,** and a `main` that just returns it would do. What `Vec`'s methods, the queue and cancellation do, and that a score is the largest leaf, are only in contracts.
- **`queue`, `solve`, `cat`, `cp`, `reopen`, `replace`, `save`, `printers`, `creators` and both `removers` programs aren't proved to make progress,** so a program that hangs meets their claims, even a `cp` that has just emptied its target. `quadratic` has fixed coefficients so that it can be. The statuses of `cancel` and `separate` don't show that a future finished.
- **`cp/named`, `reopen`, `replace`, `replace/durable`, `save` and `showing` claim only which calls they may make,** so a `main` that does nothing and exits with 0 meets their claims.
- **`head` says what it printed only if it exits with 0,** and it may exit with 1 for no reason.
- **`solve`'s root is the formula with each step rounded,** which can be far from the true one. For (1, 1e9, 1) it is 0.
- **`cat`'s input is what `read` returned.** On a socket of records, that may not be all that was sent.
- **`replace` may write any number of times, and `cat` may go on after a failed call,** by their claims. Neither does.
- **`replace/durable` may panic,** if Linux refuses it the clock. It takes an existing `new` for another run's, so one that a crash or an error leaves has to be removed by hand.
- **`cp`'s claim is about its calls.** It goes by what `fstat` says of the two files. `cp/named` doesn't ask, so it empties a file that both paths name.
- **A freed block, and the block after a `Vec`'s, are still memory in MIR.** Only the contracts rule out a use after free or a heap buffer overflow.
- **Constants are computed for a 64-bit target.** A theorem is about the MIR that holds those values. Computing one owes no goals, so it may break a `const fn`'s `requires`.
- **A variant shows where a proof gets stuck,** not that there is none.
