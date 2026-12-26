# Statements

The compiler describes each function, type and crate as flat data. `../descriptions` says what a description means. This library states the goals, and links the proofs into one theorem about the program. Every side condition of the link is proved by `refl`.

## Big ideas

- **A goal lists what it uses.** It names its own MIR and contract, and only the contracts and types that its body mentions. So an edit elsewhere leaves its proof alone.
- **A contract is one spec, which is any predicate on the run.** Its triples are read off as rules for callers, and nothing later sees how they were written. The plain clauses are sugar for `partial allows requires run ensures × total allows (requires × total_if) run ensures`, and one proof serves both.
- **A triple says what its call may do.** `allows` is a predicate on the operation, which also reads the arguments. A caller picks the operations that it lets the call do, and refutes `allows` of the rest. `panics_only_if` is the `allows` that limits only panics. `../generated/tests/src/Limits/Tour.antt` has the cases.
- **Locks and handles are stated in the triple.** `partial_triple` and `total_triple` are the triples under `partial` and `total`. Their conditions also bind the thread's account, which is its debts and its shares, before the call and after it. `tests/src/Accounts/Tour.antt` has `lock`, `unlock`, `spawn` and `finish`.
- **A share is the right to start a thread that may never end.** A total `main` starts with none, so every thread of its program returns. A partial `main` may detach. So in a linked program whoever has a share can spawn freely, and needn't give one back (`SharesAreFree`).
- **A total function says which thread locals it uses.** Each is a `finds_alive` constraint, or a condition on `this-call.alive` in its `total_if`. A partial triple asks that all are alive, so only total code runs in a thread local's destructor.
- **Confinement is a mark of its own.** Only an unconfined function is given permission to exit, or to do IO that no clause describes. So an unconfined `main` can't have an `ensures`.
- **IO is system calls.** Clauses about IO read the calls that have returned, and a library says what they mean. A function lists each call that it makes, with its signature from `../linux/signatures`, and the link checks that against the host's table.
- **A trait is a record of ghost members,** which include those two conditions for each method. An impl's method has the trait's contract at the impl's members.
- **An inherited method is one more spec of its trait's default body.** The impl's crate proves it from the default's own spec, and may assume any row while it shows the default's bounds, even the new one. It can't prove one such spec from another (`InheritedGoal`, and `to_inherit` in `Linking/Crates`).
- **No contract names a measure.** The link ranks each function above its callees. Functions in a cycle share a rank, and their proofs give a size that falls.
- **Each crate does its own share of the link.** AnTT limits the steps of each check. So a crate is linked and type checked in parts, and leaves its ids sorted and its exports in a search tree. A program has only to look up each import and merge the ids (`Linking/{Staged,Headers}`). The standard library is the exception: a program uses little of it, and links only the items that its own crates reach (`Items` in `generated`).
- **Any clause can name the program's arguments,** as `arguments_in this-call.ends`, and its environment likewise. `Io/Started` keeps them under a ghost name, so no contract has to pass them on. The same name says whether the program is confined, and so whether its environment may change while it runs.
- **The program's theorem mentions only its MIR, its host and `main`'s clauses.** A mistake in any other description can make a proof fail, but can't make that theorem false.

## What to read

| To believe | Read, in `../descriptions` |
|---|---|
| A program's theorem | [`guarantees`](../guarantees/README.md), and `Program` for how `main`'s clauses become its claim |
| What a function's contract means | `Mode`, `Clauses`, `Callable`, `Function`, `Spec`, `Io/Owning`, `Changing`, `Locking` |
| Its other kinds of clause | `Io`, `Rows` |
| When a call through a `dyn` ends | `Generics/Ending` |
| What a type owns | `DataType`, `Variance`, `Reader`, `Tuple`, `Derived`, `Prototype`, `Pointers`, `Generics/Hiding`, `Generics/Groups` |
| A library's theorem | `Use`, `ThreadLocal`, `Crate`, and what [the logic's README](../README.md#what-to-read) lists |

`Linking/Goals` is what a proof shows. Here, `Proofs/Calls` has what it needs at a call. `tests/src/Scores` is a whole example, with a cycle of calls through a trait in two crates. `tests/src/Queue` gives a task queue plain clauses, and has the ghost steps of its proof but no MIR.

## Words

| Name | Meaning |
|---|---|
| `Account` | What a call may change of its thread: its debts and its shares |
| `Wanted` | Which of a function's triples a caller asks for |
| `Effects`, `Limit` | When a call may do each operation, and that as a function of the call and its arguments |
| `Floor` | What a caller must have: a depth, a measure, a live lifetime, a lock level and the thread locals that are alive |
| `Asked` | A triple that is asked for, in `Rows` and `Pointers` |
| `Budget` | All that a function's proof is told about its caller and the link |
| `Reach` | Whether a callee is used only partially, ranks lower, or is in the same cycle |
| `Offer` | The specs that a function exports |
| `MayRoam` | A function has the permissions to exit and do IO, unless it is confined |

## Limits

- A conjunct that isn't a triple is in its crate's theorem if the crate exports the function's `written_offer`, but no caller can use it, so `terminates` can be proved only of a function that calls nothing. A written triple's conditions bind the parameters themselves, and what they own has to be a formula. Rows written by hand aren't sugar for a spec. No spec can claim that a server never deadlocks.
- Lock levels aren't wholly in user space. A level means a precondition on what the thread owes, but every triple that may be called in debt has that precondition, and plain clauses read it as `lock_limit`.
- A total call through a `dyn` goes to a shallower *depth*, where the code may have any measure. The value's tag names that depth. A function has its total triples at every depth from its rank up, so one that makes a `dyn` can call it with no clause.
- The program's theorem covers only `main`, and a body that aborts for lack of heap meets any contract that doesn't ban that.
- A crate's theorem doesn't ask that its MIR type checks. An ill-formed function can abort on entry, and so meet any contract. Only a program's theorem rules that out.
- A spec with no triple doesn't rule out a fault. No proof can call such a function, and the compiler adds the default triple to a spec that has none.
- A static or a witness can hold a permission. So a confined function may still exit or do IO if its program may.
- No host fact gives the byte order, so a crate can't ask for little-endian targets.
- A weakening's proof can't open the crate's own types.
- A foreign function's contract is assumed.
- Values are in `Type 0`.
- A recursive call can't pass a new closure or impl that is costlier than the caller's own bounds. A size is a natural number, and can't read a `&mut`'s last value.
- That a `ByLifetimes` has one MIR type is a law, and doesn't compute. Generic code can't pass on an impl whose generic associated type wraps one, or have one in the bound of another.
- A `Bound` is small, so it can't quantify over all of a bound's members. One on a generic method has its own bounds' ghost members that are data or laws, and packs when their methods end or panic into a name. One on a method of a `Family`'s bound has none of these, and gives only partial triples.
- A generic method's measure depends on the methods that each caller gives it. So a `Floor` has a cost, from their measure to its own, and a rank raises that cost along with the measure.
- A bound doesn't say that its `Self`, associated types and supertraits are within the build's `max_type_depth`. So a proved call may abort with `type_overflow`, even a total one. A `dyn` says it of `Self` only if a method takes `self` in place, since its box is then freed by that size.
- A bound can't have a method with clauses about IO. Generic code can't call a bound's method under a lock.
- A system call's parameters are numbers, sized buffers, paths and structs that it fills, or a descriptor and a list of buffers, which may be in a message's header. A message has no control data. It answers a number or an error.
- `main` isn't given a bound on retries, so a linked program that retries a call can't be total.
- A triple holds under each decidable list of operations that covers its `allows`, since a fold is small. So it rules out an operation only through such a list that leaves it out.
- A handwritten row that is stated at `asked.needs` holds under any limit, so it has to ask for what it does.
- A function that promises to return, or not to do an operation, has to keep that in each handwritten row that it gives to a caller who asks for it. Nothing checks that there is such a row, or that it can be called, just as with `requires { ⊥ }`.
- `partial` asks that the thread owes nothing, so it doesn't serve under a leveled lock. `partial_triple` does, but in debt its caller has to rank above it, so it can't recur there.
- `partial_triple` holds whether or not its bounds' methods end. So a function that calls one in debt, and then needn't end, has no triple that serves in debt. `total_triple` alone serves in debt only if they end.
- `total_triple` also claims its postcondition when its bounds' methods needn't end. So a generic `spawn` can't say that only its total calls lend no share.
- A trait's method, a function pointer and a `dyn` can't have a triple that binds the account, and a function that has one can't be in a cycle of total calls. An impl's `drop` may have one for its direct callers.
- A precondition on the account can be contradictory, and then any body meets the spec. The easy mistake is `MayTake` at the level of a lock that the thread holds, as for a function that unlocks and locks again. Use `MayWaitFor` of its other debts.
- A `total_triple` that asks `MayDetach`, or that its thread owes nothing, may leave endless threads even if its account is unchanged. No total `main` can reach it.
- `lending_half` and `regaining` claim nothing in a goal, since shares are free there. Only tests use them.
- A partial `main` can't claim that it joins every thread, and a total one can't detach. `../contracts` has both.
- A recursive type's drop is total only if each container's says on which of its elements it relies.
- Bounds between a callee's lifetimes are static. A type variable has a lifetime, which the caller picks. `T: 'a` says that it outlives `'a`, and a bound holds throughout the meet of its types' (`while_it_lasts`). A `dyn` can't name such a lifetime, so it knows only that its hidden type's outlives its own (`tests/src/ImpliedBounds.antt`).
- A type variable's token is `lasts_the_call (life_in T)`, throughout that lifetime if it has one (`tests/src/Tokens.antt`).
- A described type has no valid range. Nothing is known of an address in a static that points into the middle of a static.
- A crate's theorem says nothing if its MIR is ill typed, an item has a built-in type's id, or a static's or a thread local's described type or first value is wrong. The compiler checks those for each crate, at the build's target (`../generated/src/Guards.antt`), and the link checks them again. It would also say nothing if a rule for `Send` or `Sync` were wrong, or a static weren't `Sync`, so `CrateIsProved` itself shows both.
- A function pointer has only plain clauses, and neither it nor a `dyn` has variance. It can be called only while the types in its signature live, and at lifetimes that have the bounds which its parameters imply.
- An opened `dyn`'s type isn't known to be `Copy` or `Sync`.
- A type that recurs through another needs a mutual copy of that one's value, since AnTT has no nested data types. A proof that a type is `Copy` sees its private fields.
- The link reads no body, but it does pass over every item's id and every static's bytes, and look up every import.
- Each crate is type checked against only the headers that it lists. That it would then pass against the whole program's isn't proved.
- A crate whose contents contradict the runtime's, as with a definition at a reserved id, has a theorem for any exports. Only the link refuses it.
