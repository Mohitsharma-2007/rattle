# An interpreter for MIR

This crate runs a MIR program once, with a seed deciding every choice that [the semantics](../../logic/semantics) leaves open. We use it to test lowering without a backend, as a reference for backends, and to find undefined behavior in programs that aren't proved yet.

```rattle
let mut program = Program::new(CompilationConfig::default());
program.add_function(id, "factorial", function);
println!("{}", program.run(id, &[21], &Options::new()));
```

```text
faulted: Overflow
  thread 0, in factorial at [4]: an assignment
```

`rattle interpret` does the same for a crate's `main`, and takes a `--seed`. It writes how the run ended to its `--output`, and its own status says only whether the program finished:

- **0** if `main` returned or the program exited, with any number. That number is in the file, on its first line, as in `returned 3`. It never becomes the command's status, where it couldn't be told from the command's own failure.
- **1** if something stopped the program: a panic, a fault, a deadlock, a limit, or a part of the program that the interpreter doesn't have, such as a system call. The file is written all the same, and the last message on stderr says why, with the option that raises the limit if there is one. The status is also 1, but with no file, if the program couldn't be run at all.

A position such as `[2, 4]` means the fourth statement inside the function's second, in whichever branch was taken.

The crate is proved safe, and `specs/Holding.antt` says what it keeps true of the handles and values that it holds. It isn't proved to agree with the semantics. The compiler trusts it to compute constants, and a program's proof is about the MIR that holds their values. `tests/` has most of the semantics' examples, ported by hand.

## Reading it beside the semantics

The folders of `src/` are named after the semantics' libraries, with memory under `machine/`, and each file names the one that it follows. Start at `machine.rt`, `denotation/frame.rt` and `denotation/expressions.rt`. Types and layouts come from `compiler/backend/abi/layout`.

There are no trees here. Where the semantics gives a node, the interpreter performs the operation or makes the choice at once.

## What it doesn't explore

Each run is meant to be one that the machine allows, cut off by `Options::limits`. But many that the machine allows are unlikely, and these never happen:

- A run on a target other than x86-64.
- A run with any argument or environment variable.
- A short or interrupted read or write, an interrupted sleep, or a refused map, remap or spawn, unless `Options::is_unreliable` is set.
- Any other failure of a read or a write on a standard stream.
- Running out of stack before `max_interpreted_call_depth`, or of room for tables while a function's terms need fewer than `max_held_types` parts of witnesses.
- A block of more than `max_interpreted_block_bytes`. Mapping one is refused, storage for one overflows the stack, and such a static ends the run as `NoRoomForStatic`.
- A store of over `max_interpreted_elements` bytes in which `[x; N]` and the like stand for more values than that, or a value that holds that many others at any depth, not counting equal elements at the end of an array. The run ends as `NoRoomForArray`, as it does if a value's bytes are needed and wouldn't fit in a block.
- Different bits for the NaNs in one `[x; N]`.
- A block in the gap that a partial unmap leaves, or a remapped block that overlaps its old pages.
- An atomic access that reaches back past the latest `MAX_ATOMIC_MESSAGES` writes.
- A `Fetch` that has to retry. Where the semantics makes it a loop, the first try succeeds.
- A switch of threads within a statement, such as between a bulk copy's load and its store, or between a spawn and the checks that start its function.
- A step after `main` has returned, such as freeing its thread locals.
- A sleeper that wakes for no reason once every thread is blocked. The run ends as `Deadlocked` instead.

A new block goes at a random address, or at the one that was freed last. So blocks are seldom adjacent, and earlier addresses aren't reused. Pointers to functions and tables are random too, so in practice no two are made equal.

## Where it differs

- There is no foreign code, and the only system calls are `read`, `write`, `report`, `exit_group`, `clock_gettime` and `nanosleep`. Another call in `Options::system_calls` ends the run as `LacksSystemCall`, whatever its arguments, and any other faults.
- Time is simulated. A step takes 100 ns, and the clock skips to the first deadline when every thread is asleep.
- Laying out a type that was never added ends the run as `Undeclared`. The semantics aborts, as it does for any type with no layout.
- Laying out a type that holds more than `max_held_types` others ends the run as `TooComplex`, and so does finding one through that many parts of witnesses, except as generic code starts. The semantics has no such limit.
- A place past the end of the address space faults at once. The semantics would allow an access of no bytes there.
- If a statement has both a fault and a type overflow, either may be reported.

## Computing a constant

`Program::compute` differs in five more ways:

- A static is initialized when it is first read. See `machine/lazy_statics.rt`.
- Every static is read-only.
- Reading any byte of a writable static whose first value holds a cell ends the run as `ReadCell`, unless its options allow that.
- A value of no size keeps its fields, so they count toward `max_interpreted_elements`.
- Reading a pointer as a number faults, since the address will differ at run time. `Addr` still works, as the library moves pointers with it.

## Its own limits

The interpreter's process aborts if it runs out of memory. It uses many times the program's own, so a huge array or vector, a gigabyte of heap or tens of thousands of threads can exhaust it.
