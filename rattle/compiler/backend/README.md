# The backend

The backend takes MIR to an executable. A preset chooses its passes and its code generator.

| Preset | MIR to MIR | MIR to x86-64 |
|---|---|---|
| dev | `passes/quick-specialize/`, in one walk | `codegen/quick/`, which gives values registers |
| O3 | `passes/optimize/`, in rounds, and the smaller passes beside it | `codegen/optimizing/`, through two more IRs |

Either generator may leave a function to a third, `codegen/baseline/`, which compiles it in one pass. All three have one ABI, one linker and [one theorem](codegen/specs/Program.antt), so their code can be mixed.

Each preset has its own specializer, since one for both is slower. A dev build's specializes, inlines and folds in one walk, on a budget for each function. O3's is a step of `passes/optimize/` that only copies, by a plan for the crate or the program.

| Folder | What it has |
|---|---|
| `build/` | Runs those stages. Start here. |
| `passes/` | The passes over MIR, with the theory that they share. |
| `codegen/` | The three code generators, what they share, and the crate that calls them. |
| `x86/` | x86-64's instructions, their bytes and the assembler. |
| `abi/` | Layouts, the tables that generic code reads, and foreign calls. |
| `wasm/` | Writes a program as [a WebAssembly module](#webassembly) instead, without a proof. |
| `object/`, `link/`, `runtime/` | Object files, the linker, and the code that every executable has. |
| `refinement/` | What it means for machine code to do what its MIR does. |
| `bodies/` | Holds a crate's MIR, and picks the bodies that other crates may see. |
| `fallback/` | Names a function that a pass gave up on, with the pass and its reason. |
| `hooks/` | Empty functions, by which O3 shows each version of a function to [a profiling tool](../../tools/frames/README.md). |

## Choosing a preset

The baseline generator shares one copy of each generic function, so its code is slow. A dev build, which is the default, specializes that code and gives it registers, for little more build time. Its *fuel* bounds how much it copies. `--baseline` uses that generator alone, for bootstrapping and testing the compiler.

```python
rattle_binary(name = "app")
```

- **A proved program is compiled whole, by its verdict,** and has the backend's theorem, unless it calls foreign code. [The specializer's README](passes/quick-specialize/README.md) says how that is proved.
- **With `proved = False` it is compiled a crate at a time,** by the steps below. No theorem covers those.

## Steps

1. `rattle bodies` checks a crate and writes its MIR.
2. `rattle export`, or `--export-output` in the first step, keeps the generic and the inline bodies that another crate can reach. Editing any other body doesn't change that file.
3. `rattle object` writes an object, from a crate's bodies and the exports below it.

There is one ABI, so `rattle link` takes baseline objects above specialized ones. A specialized object lists a version of each file of bodies that it read, so the crates below it have to be specialized too, and `link` refuses one that copied an old body. It also refuses one that was compiled against an old signature, but not one that followed an old `pub use`.

## In one process

```sh
rattle build --unproved --crate-name app --output app core=core.rti lib=lib/lib.rt,core app=main.rt,core,lib
```

This is the fastest clean build. It checks no proof, so no theorem covers it. The crates that it has the source of are specialized together. With `--baseline` it gives the executable that `object` and `link` would. At O3 it compiles every crate, as a verdict does.

In a dev build and at O3, a `dyn` or a function pointer may also lead to a specialized copy, which is put behind its descriptor before `main`. That holds for one that a static holds, too. A generic method that is called through a `dyn` stays shared.

A crate that is already built is named by its `.rti`. Its `.rtc` lies beside that, with its `.rtg` and `.rts`, or its `.rtb` for O3, or its `.rto` for `--baseline`. Bazel builds the standard library's `.rto` and `.rts` at O3, so its code is fast whatever the level of an unproved program's own. A verdict reads no object, and compiles the library at the program's level.

## Stack

A specialized function's frame has room for all its branches, so deep recursion may need more stack than with the baseline generator. That goes for each copy of a coroutine's code too, and each loop around an `await` adds a copy.

Two builds of one program can need very different amounts of stack. In a test that dropped nested `Vec`s, a proved dev build took three times as much as an unproved dev build, and a proved baseline build over ten times as much.

## O3

`o3 = True` optimizes each of a binary's crates with what it imports, and `whole_program = True` optimizes them as one. A proved binary keeps its theorem, as [the build's README](build/README.md) explains. A build prints a note for each try that is set aside. At O3, or with `--notes`, it also names each function that a pass gives up on, with that pass and its reason, and each `#[inline(always)]` function outside the standard library that a loop still calls. The library's own crates do so only with `--notes`.

`--profile FILE`, or a binary's `profile`, names [what ran](profile/src/lib.rt) when the program was last measured. O3 then inlines the hot calls, places spills, and orders blocks and functions by the counts. The file reaches only those choices, so a stale or wrong one costs only speed, and stack where it has a call inlined. There is no tool yet that makes a profile of your own program, only [one for the compiler's](../../tools/profile/README.md).

`rattle object -O3` writes one crate's object at O3, which no theorem covers. Given a crate's bodies in place of its export, it may inline any of them, so rebuild the object whenever any of its inputs changes. With `--whole-program` it takes every crate's bodies, and writes one object for them all. An unproved program with foreign code is built from either kind.

## WebAssembly

`wasm/` writes a WebAssembly module that a page can load. **No theorem covers it.** It runs O3's passes and then, in place of `codegen/optimizing/x86/`, [the crate that writes WebAssembly's instructions](codegen/optimizing/wasm/src/lib.rt). The `rattle` command has no option for it yet. Only [a program for tests](wasm/dev/src/main.rt) calls it.

- **Addresses have 64 bits, and the memory's have 32.** Each access is checked in 64 bits, with its whole length. One that doesn't fit stops the program, and never wraps to another address. This layout isn't that of WASI Preview 1, whose pointers have 32 bits.
- **What it can't write is an error,** which names the function, the reason and the functions that lead to it. No module is written then. A module has one thread and imports nothing, so it can't start another thread or call the system.
- **Exports take and give numbers.** A `usize` is a number of 32 bits for JavaScript, and is checked. A `u64` is a `BigInt`.
- **The default allocator is a small one,** [`free_lists`](../../library/free_lists), when `std` is built for `wasm32-unknown-unknown`. With one thread, nothing needs `heap`'s caches. [Its file in `std`](../../library/std/src/default_heap.wasm.rt) says why there is only one.
- **The browser has to know vectors of 128 bits.**
- **A panic's message stays readable.** What the program writes to standard error is kept in the module's memory, up to the last 4096 bytes. The export `report` gives its address, and `report_bytes` its length, which the page may set to 0. What it writes to standard output is lost.

[The cases in `tests/wasm`](../../tests/wasm/run.sh) run as a module and as a native program, and their results have to agree.

## Unproved tests

The test programs with `proved = False` and no `NAME.proved` rule have no verdict, so run them only in a sandbox. They are in the `tests/` folders here, with their generators in `codegen/baseline/tests/programs` and `../driver/tests/programs`. The command depends on none of them.
