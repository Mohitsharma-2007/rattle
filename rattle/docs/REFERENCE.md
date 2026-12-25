# Rattle reference

In Rattle each value has one owner, who can lend it to many readers with `&`, or to one writer with `&mut`. It has structs, enums, pattern matching, generics, traits, closures and `async`.

**Where the types can't show that code is safe, Rattle asks for a proof.** The same proofs can show that it is correct.

Most examples here are from our tests.

## A crate

| Path | What it holds |
|---|---|
| `src/` | The code and its contracts, in `.rt` files. Code with no contracts may be in `.rs` files. |
| `specs/` | The definitions that contracts use, in AnTT |
| `proofs/` | The proofs, in AnTT |
| `lemmas/` | Proofs that other crates may import. They are the modules below `specs/Lemmas.antt`, which lists them. With `pub mod Lemmas` in `specs/Lib.antt`, they are `Rattle.CRATE.specs.Lemmas.NAME`. |
| `BUILD.bazel` | A `rattle_library` or `rattle_binary` rule |

```
load("@rattle//bazel:rules.bzl", "rattle_binary")

rattle_binary(
    name = "program",
    deps = ["@rattle//library/std"],
)
```

The rule's name is the crate's, so it has to be an identifier, and not a keyword. The crate's root is `src/main.rt` or `src/lib.rt`. By default, every rule in a Bazel package takes that package's `src/`, `specs/` and `proofs/`, so give a library with proofs and its binary a folder each.

A crate may be in a Bazel module of your own, as [this one](../tests/outside) is. Copy `.bazelversion` there, and write our labels as `@rattle//library/std`, and our flags as `--@rattle//bazel:max_type_depth`. A crate is visible to every package unless its rule says otherwise, but a `rattle_logic` needs a `visibility` for that. Each module checks the logic and the library's proofs again.

**To use someone else's crates**, don't depend on their Bazel module, since [it could make any claim pass](THREAT_MODEL_DETAILS.md#the-adversary). Make a package of them with cargo rattle: a folder with the crates' sources and a `Rattle.json`, and no build file. Your own `Rattle.json` lists it, and `MODULE.bazel` names that file, as [this module](../tests/packages) shows. Then `@PACKAGE//CRATE` is a `rattle_library` that your build proves. A package is a folder on your disk (`"path"`), or a zip archive (`"url"` and its `"sha256"`, 64 lowercase hex digits) with the folder `NAME-VERSION` in it, which has the `Rattle.json`. The archive is unpacked only after its checksum matches, and nothing outside of that folder is. Use `https://`, or `file:///` for a file. Packages have dependencies only on our library for now. [The design](../../rfcs/0157-packages.md) has the rest.

A crate's name is its target's, up to the first dot. So a second rule for the same proved source, such as one with `o3 = True`, needs a name like `NAME.o3`. With `whole_program = True` as well, O3 optimizes all of a program's crates as one, which can make it faster.

In `specs/`, `proofs/` and `lemmas/`, a folder `NAME` needs a file `NAME.antt` beside it, with a `pub mod` line for each of its files. `proofs/Invariants.antt` takes no such line. A clause writes `specs.name` for what `specs/Lib.antt` exports, and needs [an import](#imports) for anything else. A file of `specs/` imports its crate's types from `Rattle.CRATE.types`, as in `from Rattle.tree.types use Tree`.

To learn what a crate promises, read its contracts and `specs/`, and whatever they import from `lemmas/`. You needn't read `proofs/`, since AnTT checks them.

To import another AnTT library there, list it in a `rattle_logic`, and give that as the `logic` of the crate and of each one above it, as [here](../tests/prover/libraries/order/BUILD.bazel). One above may list more libraries, but has to keep these in the same order. Read whatever the contracts cite of it, as you would `specs/`. AnTT's warnings, such as for a misspelled pattern, aren't errors there, so run `antt check` on it.

Such a library can't share a name with one that our logic uses, which [`bazel/BUILD.bazel`](../bazel/BUILD.bazel) lists. One of those is `collections`, AnTT's `port/collections`. [The recheck's scripts](../bootstrap/recheck/README.md) don't mount it, so they fail on a claim or a spec that imports it directly. The name `mathlib` is free, but these rules have no target for the full Mathlib translation.

A build proves a crate afresh after any edit. While you work on a large one, `bazel run //PACKAGE:NAME.dev` rechecks only what changed. It gives no verdict. Add `-- --only PREFIX` to check just some functions, and run `NAME.tests.dev` for its tests.

A crate's root may list the targets that it supports, as in `#![targets("x86_64-linux")]`, and each of its dependencies has to support those too. The names are `x86_64-linux` and `x86_64-windows`. Without the line a crate supports the targets that all its dependencies support, and one with no dependencies supports both. So a crate above one that lists only Linux supports only Linux, and no error says so.

`std` lists nothing, so it counts as supporting Windows, but only partly. Built with `--target x86_64-windows`, most of its system calls have no Windows body yet and answer `-38` (`ENOSYS`). Linked with `link_windows` against `std` built for Linux, a program that reaches a system call that the Windows runtime doesn't serve fails to link and names it, as in ``error: `std::os::linux::sync` refers to Runtime(SystemCall(..)), which its object doesn't declare``.

Any `#![targets]` line makes every goal assume a 64-bit `usize`, and a crate with no line keeps goals that hold for a 32-bit one too. Both targets have 64 bits, so listing Windows changes no goal and no verdict, which is stated for Linux. A crate that lists only Windows doesn't build for Linux.

The steps that read source and write no proof take `--target x86_64-windows` and `--target wasm32-unknown-unknown` (WebAssembly in a browser), and the default is `x86_64-linux`. For Windows, a file `NAME.windows.rt` takes the place of `NAME.rt` when both are there, or when only it is. The submodules of either are in the folder `NAME/`, and a `NAME.rs` or `NAME/mod.rs` beside it is a second file, as it is beside `NAME.rt`. A crate's root file and a `#[path]` are never replaced. For Linux a `.windows.rt` file is never read. For WebAssembly the same holds of `NAME.wasm.rt`, and each target reads only its own files. WebAssembly reads the lines `#![targets(..)]` as Linux does, since the MIR that it starts from is the one for Linux, and `object`, `link` and `build` refuse it: they write x86-64 code, and `compiler/backend/wasm/dev` writes a module from what `bodies` wrote. In a `.rs` file `cfg` follows the target: for Windows `windows`, `target_os = "windows"`, `target_family = "windows"` and `target_vendor = "pc"` hold, and `unix` and `target_os = "linux"` do not, with `target_env` empty for each target. For WebAssembly `target_arch = "wasm32"`, `target_family = "wasm"` and `target_os = "unknown"` hold, and neither `unix` nor `windows` does, but `target_pointer_width` is `"64"`, as a `usize` has 64 bits there. A step that makes or checks a proof refuses both targets, since nothing models Windows or WebAssembly yet. A step that lays out a crate for a target that its `#![targets]` line doesn't list stops with ``error: this crate doesn't support `x86_64-windows` ``. `build` takes it only in a `rattle` that is built for Windows (it has `compiler/backend/windows`, see below), with `--unproved` and either `--baseline` or `-O3`, and not with `--incremental` or `--watch`: such a `rattle` writes a PE file, and says that nothing models Windows, so nothing about the program is proved. A `rattle` on Linux refuses it before it reads a file, and names `link_windows` and `object --baseline --target x86_64-windows`, which compile a crate. A crate that is already built has its `.rti`, `.rtc` and `.rto` files (for `-O3`, its `.rtb` in place of the `.rto`), as for Linux. The default target of every `rattle` stays `x86_64-linux`. The target also decides what `extern "system"` means, as in Rust: `extern "win64"` when the crate is compiled for `x86_64-windows` and `extern "C"` for `x86_64-linux`. So a crate that writes `"system"` and goes into a program for Windows has to be compiled with `--target x86_64-windows` too. A crate that lists both targets is compiled once for each, and means each one's own.

`rattle --print target-list` lists the targets. `rattle --print cfg` lists the conditions that hold in a crate's `.rs` files, with `--target`, `--crate-name`, `--feature`, `--no-debug-assertions` and `--tests` read as a step reads them, and `rattle --print compiler-path` says which file is running. An error that is printed as `error[CODE]` has a longer text with two short programs, one that gives it and one that doesn't: `rattle --explain CODE`. With no code, `rattle --explain` lists them. So far only errors about borrows, moves, assignments and lost values have one.

A PE executable for x86-64 Windows, instead of an ELF one, comes from the program `link_windows` (`bazel build //compiler/cli/link_windows:link_windows`), which does one step: `link_windows link --unproved --target x86_64-windows --library-crates ... --crate-name app --output app.exe app.object std.object ...`. It takes the same options as `link`. `rattle link --target x86_64-windows` on Linux (and `bootstrap`'s) refuses and names that program, since nothing that has a verdict may reach the Windows linker, which has no proofs (`compiler/backend/windows`). A `rattle` that is built for Windows has no verdict, and links by itself: `cli` reads `windows_link.windows.rt` in place of `windows_link.rt`, and `bootstrap/windows.sh` lists `compiler/backend/windows` among the crates of `cli` for Windows only (`compiler/cli/windows.deps`). It still needs `--unproved`, no theorem covers the file. The foreign code of a Windows program is the Windows functions that its code declares in `unsafe extern "win64"` blocks, and, with an `--image`, the functions of a DLL (next paragraph). The program starts with no C runtime and imports the 13 functions that its runtime calls (`WaitOnAddress`, `WakeByAddressSingle` and `WakeByAddressAll` of `api-ms-win-core-synch-l1-2-0.dll`, and `TerminateProcess`, `GetStdHandle`, `WriteFile`, `VirtualAlloc`, `VirtualFree`, `SetErrorMode`, `CreateThread`, `CloseHandle`, `SwitchToThread`, `GetLastError` of `kernel32.dll`), and the functions that its code reaches, not those that an object only declares. They come from a closed list that `compiler/backend/windows/check/windows_imports.py` writes from the declarations of `std::os::windows` (`compiler/backend/abi/ffi/foreign/src/windows/known_imports.rt`, the DLL being the file's name). The link refuses, and names the function, for an import that is not in the list, for a call in C's convention (`extern "C"`, or a shim) when there is no `--image`, for a call through a pointer to an `extern "C"` function, and for a pointer to an `extern "C"` function that Windows is to call (Windows follows Microsoft's convention, not System V's). A function that is `extern "win64"` may be given to Windows to call, as a thread's start routine (`CreateThread`), a console handler (`SetConsoleCtrlHandler`) or the callback of an `Enum...` function: its pointer is that of an adapter that calls `_enter` (`compiler/backend/windows/src/enter.rt`), which readies the thread for Rattle code. The thread may be one that Windows made, or one of the program that is inside a Windows function that calls back. `_enter` keeps what Microsoft's convention leaves with the caller, finds the thread's record in a thread slot (`TlsAlloc`, `TlsGetValue` and `TlsSetValue`, which only a program with such a callback imports, so the table of any other program is as before), and for a thread with none makes the thread locals in a block of its own, sets the stack limit from the thread's own (`NT_TIB.StackLimit`), runs the function and, when this was the outermost call back on that thread, runs `std`'s destructors of the thread locals and releases the block. A second call back on a thread that is in one already sees the same thread locals. The thread locals of a thread that Windows made last one outermost call back, as Windows tells the program of no other end of the thread. A panic in the function ends the process, as on any thread. `main`'s result is the exit code, and a panic or a stack overflow ends the process with an exception code (`0xC000001D`, `0x80000003`). It starts threads with `CreateThread` and waits with `WaitOnAddress`; the process ends with `TerminateProcess`, which runs no DLL's detach code, so a C library in a DLL that buffers output itself loses what it has not flushed, as with `_exit` on Linux. It has no unwind data, so a Windows exception handler cannot walk its frames.

`link_windows link --image FILE` takes a DLL for x86-64 (a PE32+ file with the DLL flag), and imports from it every function that the program calls in C's convention: the `extern "C"` functions, and the shims that `rattle shims` writes for `extern "Rust"`. They are called in Microsoft's convention, which is the one that the platform's C compiler (and Rust's `extern "C"` on Windows) gives them (`adapters::add_windows`). The link reads the DLL's export table, which is the only thing that it reads of the DLL, and it imports a function by name if the DLL exports it; a function that the program calls and the DLL doesn't export fails the link and names it (`lacks`). Functions that the program only declares are not imported, and the DLL's other exports are not used. A forwarder (an export whose address lies inside the export directory) counts as an export. The convention of a declaration says where its name comes from: an `extern "win64"` function comes from the closed list and from nowhere else, so a DLL never widens that list (a DLL that exports a name that is not in the list doesn't make it importable), and an `extern "C"` function whose name is in the closed list, or is one of the runtime's 13, is refused, so that a name is always one function. The DLL's functions are the last in the import table, in the order of their names, so the table is still a function of the set of functions that the program uses; a program that calls none of them has no DLL in its table. The DLL file is read as untrusted bytes: every offset, count and string is checked against the file, sums can't wrap, names have to be printable ASCII in strictly ascending order (the loader's binary search needs that), and a file that is an ELF, a PE32, an executable, or has no export table is refused with a message that says which. Nothing of the DLL is loaded or run by the link.

The import names the DLL by its file name, with no folder (`--image C:\x\rattle_host.dll` imports `rattle_host.dll`), and a name that is one of the DLLs of the closed list, or starts with `api-ms-` or `ext-ms-`, is refused, since Windows takes those from the system. So the DLL has to be found by Windows when the program starts. For a desktop program with no packaging, [Microsoft's search order](https://learn.microsoft.com/en-us/windows/win32/dlls/dynamic-link-library-search-order) (with safe DLL search mode, the default) is: DLL redirection, API sets, the manifest, the DLLs that the process has loaded already, the known DLLs, the folder that the program was loaded from, the system folder, the 16-bit system folder, the Windows folder, the current folder, and the folders of `PATH`. The folder of the program is searched before the system folders, so the DLL belongs beside the program. If it is not there, Windows goes on to the system and Windows folders, the current folder and `PATH`, and takes a file of that name from the first that has one: a program run from a folder that another user can write to, or with a `PATH` that has one, would load that file instead, and its code runs with the program's rights. So install the program and its DLL in a folder that only trusted users can write to, and don't rely on the current folder or `PATH`. The program does not check the DLL's contents. If no DLL of that name is found, Windows doesn't start the program: it ends with the exit code `0xC0000135` (`STATUS_DLL_NOT_FOUND`, which `cmd` shows as `-1073741515`), and a program run from the desktop gets Windows' own dialog, "The code execution cannot proceed because NAME.dll was not found". If the DLL is found and doesn't export a function that the program imports, the program doesn't start either (`0xC0000139`, `STATUS_ENTRYPOINT_NOT_FOUND`).

`object -O3 --target x86_64-windows` compiles the bodies that `bodies --target x86_64-windows` wrote, with an optimizing generator that keeps nothing below the stack pointer, since Windows has no red zone. The baseline and quick generators, the wrappers that generic code shares, the routines of the tables and of the Windows runtime and the `"win64"` adapters keep nothing below it either. `build -O3 --target x86_64-windows` uses the same generator: it compiles each crate by itself, or all of them as one with `--whole-program`, and links the objects.

A `rattle` that is itself built for Windows reads a source root given with `\`, as in `rattle.exe interface src\lib.rt` or `C:\x\lib.rt`: before it reads a file it writes the path with `/`, and its messages name it so. It refuses a root that begins with two separators, such as `\\server\share\lib.rt` and `\\?\C:\x\lib.rt`, and a drive with no separator after it, as in `C:lib.rt`. Other paths on the command line, such as `--output`, are used as they are written. For Linux, `\` is an ordinary letter of a file name. A compiler on Linux that compiles for Windows is still a Linux program.

A constant or a static that calls the library, such as `AtomicUsize::new(0)` or `size_of`, needs `const_eval = True` in its crate's rule. So does a `thread_local!`.

A program starts at `main`, which may also return its exit status as a `u8`. The build fails unless the proofs check. A rule with `proved = False` skips them, and those of the crates below it. Then nothing is guaranteed, even of safe code, and a proved crate can't depend on it. Its `as` keeps the low bits of a number that doesn't fit, as with `rattle build --unproved` below.

A proved build that passes usually prints nothing. Its verdict prints any axioms, and notes on unusual options, such as changed limits or a small stack. `NAME.verdict` is the verified executable, and `bazel-bin/PACKAGE/NAME` is a copy of it. Both are the last successful build's, and can stay there after a build that fails. So go by Bazel's exit status, and not by whether they exist.

`rattle build --unproved` skips them too, and needs no Bazel. With `--incremental` it keeps running, and builds again each time you press Enter, redoing only what your edits reach. With `--watch` it builds again whenever a file changes. It patches the executable, so the program behaves like a fresh build's but has other bytes. Unlike a fresh build, it needs a definition of each `extern "Rattle"` function, such as the allocator's, even if only unreached code calls it. Leaving out unused crates can avoid that. A session also doesn't recheck an impl for `str` or `[T]` when just its trait changes, so restart it then.

In `rattle build --unproved`, `as` keeps the low bits of a number that doesn't fit, as Rust does: `300u32 as u8` is 44, and `-1i64 as u32` is 4294967295. A float that is cast to an integer saturates, as with `FloatCast`. A step does the same in the crate that `--lossy-casts CRATE` names, and a step that makes or checks a proof refuses that option. A proved build is unchanged: there you prove that the number fits, as for the other [operators that need a proof](#operators-need-a-proof), which no build checks at run time.

[`#[test]` functions](../tests/runner/README.md) are proved like any other, by every build of a proved crate, unless its rule lists their module in `unproved_tests`. Crates that only tests use go in `test_deps`. To call a function with `io` clauses, [a test writes `always io { ⊤ }`](../tests/runner/README.md#tests-that-do-io).

### A rule's attributes

These are the common ones. [`rules.bzl`](../bazel/rules.bzl) and [`proofs.bzl`](../bazel/proofs.bzl) have the rest.

| Attribute | Meaning |
|---|---|
| `deps`, `test_deps` | The crates that it names, and those that only its tests name |
| `o3` | Makes a release build. The default is a dev build. |
| `whole_program` | With `o3`, optimizes all the crates as one |
| `profile` | With `o3`, a file of what ran when it was last measured, which guides the optimizer |
| `fuel` | A dev build's budget for optimizing |
| `stack_size` | The stack size in bytes, when `ulimit -s` is too large. [A library that foreign code calls](../compiler/backend/abi/ffi/README.md#a-library) ignores `ulimit -s`. |
| `processor` | Which processor's `asm fn`s run their code. A verdict with such code holds only there. |
| `const_eval` | Its constants run another crate's `const fn`, or need the layout of another crate's type |
| `crate_edition`, `crate_features`, `crate_env`, `debug_assertions` | The edition, `cfg` features, `env!` values and debug assertions of its `.rs` files |
| `proved` | `False` skips its proofs |
| `unproved` | Modules that its theorem leaves out, except for what the crate's other modules use, which still needs a proof. A program that needs the rest at run time gets no verdict. A constant that is computed while compiling may call into such a module, since proofs see only its value. |
| `axioms` | [The axioms](#axioms) that its specs and proofs may use |
| `logic` | A `rattle_logic`, if its specs or proofs import other AnTT libraries |
| `sliced` | Each verdict takes only the items that the program reaches, which is faster for a large library |
| `large`, `proof_megabytes` | Its steps of proving reserve more memory |
| `threads` | Threads for each step. Raise it for a large crate. |

## Kernels for NVIDIA GPUs

The program `emit_ptx` (`bazel build //compiler/cli/emit_ptx:emit_ptx`) writes a crate's kernels as PTX, the text that NVIDIA's driver and `ptxas` compile. **No theorem covers it**: nothing relates the PTX to the MIR that proofs are about. It takes what `bodies` writes, for the crate and then for every crate below it:

```sh
rattle bodies --crate-name app --output app.bodies ... app.rt
emit_ptx --crate-name app --output app.ptx app.bodies core.bodies
```

A kernel is a `#[kernel] fn` of the first crate that returns nothing. `#[kernel]` makes a kernel with that name, with the C ABI, as `#[unsafe(no_mangle)] extern "C"` does, which makes a kernel too. In a program for the host, the symbol of a `#[kernel]` function has `rattle_kernel_` before the name, so that safe code can't take the place of a function of the C library. Two kernels of a crate can't have one name. It takes numbers, bools and pointers, and a launch passes them in the order of the source. A pointer that the host passes has to lead to the device's memory. The module is for PTX 8.0 and `sm_70`, which drivers compile for that and every later GPU.

A thread learns its place in a launch from foreign functions that the crate declares, each as `safe fn NAME() -> u32` in an `unsafe extern "C"` block. The names are `rattle_gpu_thread_index_x`, `rattle_gpu_block_dim_x`, `rattle_gpu_block_index_x` and `rattle_gpu_grid_dim_x`, and the same for `y` and `z`. The threads of a block can share memory and wait for each other, and all threads can use atomic operations, through foreign functions too:

- `rattle_gpu_shared_memory() -> *mut u8` gives the block's shared memory. The launch chooses its size (`sharedMemBytes`).
- `rattle_gpu_sync_threads()` waits for every thread of the block (`bar.sync`). Each of them has to call it, so a branch that not all take may not hold a call.
- `rattle_gpu_atomic_OP_TYPE(to: *mut TYPE, value: TYPE) -> TYPE` gives what was there before. `add` and `exchange` take `u32`, `i32`, `u64`, `i64`, `f32` or `f64`; `min`, `max`, `and`, `or` and `xor` take the integers. `rattle_gpu_atomic_compare_exchange_TYPE(to, expected, new)` takes the integers too.

The atomic operations are PTX's defaults: relaxed, and seen by all blocks. So they order nothing else.

A kernel may call functions of any crate, and use structs, enums and arrays. An array that is indexed by a number that only the launch knows lies in the thread's own memory, as do the structs in it: each function may have at most 64 KiB of these, and 64 KiB more of variables that have an address. `emit_ptx` refuses a kernel that needs more. It also refuses, and says why: an enum that would have to lie there, recursion, a `dyn` or a function pointer, the heap, a static, the atomics of `core`, a vector, a 128-bit integer, saturating arithmetic, a signed division that wraps, the remainder of two floats, `round`, `minimum` and `maximum`. A panic stops the launch with an error. Threads that write what others use race, and nothing checks that.

An operation gives the same bits as on the CPU, except for which NaN comes out where that is left open. `tests/ptx/run.py` compares the two on a GPU, which no CI job has.

## Starting with no proofs

In a module with `#![dialect(Rust)]`, overflow and bad indices panic, a float may be a NaN, and every type that it declares can be dropped. So [this](../tests/first_programs/word_frequency/src/main.rt) is proved safe with no contract and no `proofs/`:

```rattle
fn normalize(word: &str) -> String {
    word.chars()
        .filter(|c| c.is_alphabetic())
        .collect::<String>()
        .to_lowercase()
}
```

That proof says only that the program is safe. It may still panic, run forever or print anything.

A `.rs` file is in that dialect with no attribute, and you can't write a contract in it. Its comparisons and collections have no laws, unless it imports those of `std::lang::rust::native`. Then a handwritten `Eq` or `Ord` [states its function in `specs/`](../tests/dialect/earliest/specs/Impls.antt) and [proves its laws in `proofs/`](../tests/dialect/earliest/proofs/Impls.antt). If that needs a contract on a helper or a closure, rename the file to `.rt` and add the attribute. To add a first contract to a large `.rs` file, you can instead move just that type or function into a small `.rt` file, and the rest is then verified against it. The two dialects can call each other, and [the dialect's README](../tests/dialect/README.md) has its rules. The rest of this guide is about plain Rattle.

## Contracts

The syntax in this section is still changing.

```rattle
#[total]
pub fn max(x: u8, y: u8) -> u8
    ensures { result ≡ specs.larger x y }
{
    if x < y { y } else { x }
}
```

The text in a clause's braces is AnTT, and is never run. It sees mathematical values, so a `u8` is a natural number and a `Vec` is a list. `≡` is equality, `×` is "and", `⊎` is "or" and `→` is "implies". To write just `larger`, add `ghost { from Rattle.CRATE.specs use larger };` to the file. Unlike an AnTT file, a clause can't skip [the import](#imports) by writing a whole path like `std.List.map`.

AnTT reserves some words, so a clause writes a parameter with such a name between marks, as `«data»`. They are `data`, `record`, `module`, `package`, `open`, `elim`, `axiom`, `abbrev`, `unfold`, `unfolding`, `unfoldable`, `ruleset`, `mutual`, `infix`, `infixl`, `infixr`, `Type`, `coe`, `fcoe`, `tcoe`, `com` and `hcom`. No parameter of a proved function can be called `deriving`. A function with a reserved name needs the marks in `proofs/`, as in `abbrev pub «open» {𝓁} : open-given {𝓁, _}`.

A signed integer is a `ℤ`, which has its own operators, as in `x <ℤ pos 100` and `x +ℤ pos 1`. Write -5 as `pos 0 -ℤ pos 5`. This `ℤ` is `RattleIntegers.Integer`'s, and not `std.Int`'s.

[`specs/Lib.antt`](../tests/programs/separate/a/specs/Lib.antt) defines `larger`. It is an `abbrev` so that proofs can compute with it.

```antt
from Prim.Native.Nat use ℕ
from native.Bool use ltb
from std.Bool use cond

abbrev pub larger : ℕ → ℕ → ℕ
larger x y = cond (ltb x y) y x
```

AnTT's `docs/primer.md` teaches that language. In this module, `bazel build @antt_src//:antt` builds the `antt` command. A clause gets [the prelude's names](../logic/generated/src/Prelude.antt), such as `⊤`, but a file of `specs/` imports what it uses, such as `length` from `native.List`.

| Written | Means |
|---|---|
| Nothing | The function has no undefined behavior and does no IO of its own. It may panic, or never return. |
| `requires { P }` | Each function that calls it proves `P`. |
| `ensures { Q }` | `Q` holds if the function returns. |
| `#[never_panics]` | It doesn't panic. |
| `#[total]` | It doesn't panic, and it ends. A system call may block, so total code does no IO, except through a foreign function whose axiom says that it returns. |
| `#[unconfined]` | It may exit and do any IO, such as `println!`. Such a `main` can promise nothing, but may have a `limited_to`. |

Such a function may still do IO through what it is passed or finds in a static, such as a function pointer or a value that it drops. The code that makes that pointer or value needs the permission instead.

The first row also has an exception. If a crate's root is a `.rs` file, or has `#![dialect(Rust)]` and its `main` has no clause or is written by a macro, any function there with no clause about IO is unconfined, even in a plain Rattle module. We call that an unconfined crate.

That holds for a library too, so confined code can't call those functions. To avoid that, give the library a plain root, with `mod all; pub use all::*;`, and put `#![dialect(Rust)]` in that module.

`#![total]` and `#![never_panics]` set a crate's default. A function's `total_if` or `panics_only_if` replaces that, and `#[partial]` cancels `#![total]`, even on `main`, or on a type for its derives. `#![total(derives)]` leaves out each function whose body you or a macro write, and still covers the standard derives, constants and the closures in statics. On a generic function, each mark assumes the same of its bounds' methods. That includes methods that it never calls. If it calls none, write `total_if { ⊤ }` and `panics_only_if { ⊥ }` in place of the mark, so that its callers needn't show anything of them. Most functions can [say the same in a `spec`](../compiler/proving/statements/README.md#naming-the-other-clauses).

A closure keeps its crate's mark even if its function has a `panics_only_if`. To let it panic, give it its own, as in `|it| panics_only_if { ⊤ } { check(it) }`.

Ending assumes that no thread is starved. For an `async fn` it means that each poll returns, and not that the future finishes. No contract rules out running out of stack. A [limit](../compiler/proving/statements/README.md#what-a-call-may-do) can rule out the heap's abort, for code that uses the `try_` methods, as in [this program](../tests/programs/allowing/frugal).

A clause of several lines has to start below its `{`.

What the compiler computes, such as a constant or an array's length, is run and not proved. So its calls prove no `requires` and assume no `ensures`. A fault in that run is an error, and proofs see only the final value, which has to meet its type's invariants. To have such a call checked, make it in a `const fn`. A constant that holds a tuple or another crate's type, such as `(1 + 1, 2)`, has its operators' goals instead, unless its rule has `const_eval = True`.

A clause sees what a `&` points to as `x.now`. For a `&mut`, `x.old` is the value at the call and `x.new` is its value when the borrow ends. For a `&mut [T]`, the two are equally long.

```rattle
pub fn push(&mut self, value: T)
    ensures { self.new ≡ self.old ++ [ value ] }
```

Contracts can also describe [IO](../tests/programs/cat/src/main.rt), [locks](../tests/programs/counter/src/main.rt) and [cancellation](../tests/programs/cancel/src/main.rt). For a first proof about IO, start from [`cat`'s](../tests/programs/cat/proofs), and std's lemmas on [IO](../library/std/specs/Lemmas/Io.antt) and [claims](../library/std/specs/Lemmas/Claims.antt). [`std::algebra`](../library/core/src/algebra.rt) has ghost state in an algebra that you define, which [this program](../tests/programs/keyed/in_order) uses to prove what a channel delivers. [`core`'s README](../library/core/README.md#reading-a-contract) has the notation for these, and [the contract reference](../compiler/proving/statements/README.md) has the other clauses.

### Imports

An AnTT file starts with its imports. `from` brings items, and `use` brings a module. An operator's name has a `◌` for each operand.

```antt
from RattleGenerated.Prelude use List, length, ℕ, ◌>◌, ◌≡◌
from Rattle.CRATE.specs.Sizes use IsSmall, limit as bound
use Rattle.core.specs.Text.Utf8 as utf8
```

A `.rt` file puts each one in a block of its own, as in `ghost { from std.List use map };`. [The contract reference](../compiler/proving/statements/README.md#imports) has the rules, and [this file](../tests/prover/imports/src/lib.rt) has examples.

- **`RattleGenerated.Prelude` has the names that a clause gets.** Its `ℕ` is `Prim.Native.Nat`'s and its `length` is `native.List`'s. The `ℕ` of `std.Nat` and the `length` of `std.List`, which AnTT's primer uses, don't fit a clause.
- **A path is whole.** Another file of `specs/` is `Rattle.CRATE.specs.File`, and one of `proofs/` is `Rattle.CRATE.crate.proofs.File`. An AnTT file may also start a path at its own `mod` child.
- **`pub mod File` doesn't let a clause write `specs.File.name`.** Add `pub from File use *` to `specs/Lib.antt` for `specs.name`, or `pub use Rattle.CRATE.specs.File as file` for `specs.file.name`.
- **In a library's contract, `specs` is that library's,** also where a goal prints it. To cite `specs.utf8.encode`, import the path that its `specs/Lib.antt` gives for `utf8`, as above. A `ghost` block refuses `Rattle.core.specs.utf8`.
- **A `ghost` block can't import anything that is named like a library,** such as `text`, `native` or `std`. Rename it with `as`. Importing from those libraries is fine.
- **A named module needs a file of its own.** Only `mod _` may have an indented body.
- **A proof sees inside an `abbrev`.** For an `unfoldable` definition, it imports the name from the file that defines it, and has the line `unfolding NAME` under its signature. Any other stays shut outside its module, so prove a `pub` lemma beside it.

### Each clause

Clauses come after the signature and any `where`, in any order. [This crate](../tests/programs/by_hand/clauses/src/lib.rt) has one of each.

| Written | Means |
|---|---|
| `ensures sum { result.0 + result.1 ≡ n }` | A clause with a name, which a `requires` may have too. Its goal is `returns-clause-sum`, and a caller has it among the call's facts, as `.ensures.sum`. One with no name is `.ensures.value`. |
| `ghost limit: { ℕ }` | A parameter that only clauses see. The caller's `Invariants.antt` gives it, as in `below-ghosts = record { limit = 5 }`. |
| `total_if { forever ≡ false }` | It ends if that holds. A total caller has the goal `-ends`. |
| `panics_only_if { n ≡ 0 }` | If it panics, that holds. With `⊥`, it never does. |
| `canceled { n.new ≡ n.old }` | On an `async fn`: it holds if the future is dropped before it is ready. |
| `requires io { io.old ≡ [] }` | Of the caller's own system calls so far |
| `always io { specs.Own (λ calls. length calls ≤ 1) io.log }` | It holds after each system call that the function makes. |
| `ensures io { length io.new ≡ 1 }` | Of those calls, once it returns |
| `requires* { specs.bytes_at place size }`, `ensures* { .. }` | Raw memory that it takes, or gives back. These need [a proof by hand](BY_HAND.md). |
| `spec { λ run. limited_to (λ _ _. no_effects) this-clauses run }` | [A limit](../compiler/proving/statements/README.md#what-a-call-may-do) on what it does. The inner `λ` binds the call, and then each parameter. |

`always`, `canceled`, `panics_only_if`, `spec` and `total_if` start a clause only where one can follow: after a function's result type or its last `where` bound, with a `{` or a name next. Everywhere else they are ordinary names, as in Rust. In a list of bounds, a bound is needed after the `:`, after `impl` or `dyn`, and after a `+`. So `trait Shown: spec {}`, `fn f<T>() where T: always {}` and `fn f() -> impl Tr + spec { .. }` name a trait `spec` or `always`. After a whole bound with no `+`, the word starts a clause and ends the list, as in `fn f() -> impl Tr always { .. } { .. }`. Where no clause can follow, as in `trait A: Sized spec {}`, it is a missing `+`, as in Rust. A closure that starts with one of these words before a `{` reads a clause, so write `|x| { spec { x } }` for a struct literal.

A closure's clauses follow its result's type, and its body is then a block.

```rattle
let next = |n: u8| -> u8
    requires { n < 9 }
    ensures { result ≡ n + 1 }
{ n + 1 };
```

A claim that relies on a hash has to name the two inputs that might collide. For example, `result ≡ file ⊎ Collision` is always true if `Collision` only says that some two inputs share a hash, since some always do. Write `result ≡ file ⊎ Collide result file` instead, where `Collide a b` says that `a` and `b` differ but have the same hash.

### Invariants and models

A `ghost` field states a type's invariant. Code that makes or changes such a value proves it, and code that has one may assume it. An `impl Model` says what clauses see of a type, here a number in place of its fields.

```rattle
use std::marker::Model;

#[derive(Drop)]
pub struct Even {
    n: u8,
    ghost even: { n % 2 ≡ 0 },
}

impl Model for Even {
    ghost Value = { ℕ };
    ghost Even = { λ n. n };
}

impl Even {
    #[total]
    pub fn new() -> Even
        ensures { result ≡ 0 }
    {
        Even { n: 0 }
    }
}
```

A trait can have ghost members too, which its clauses name and each impl defines. This is from [a program's crate](../tests/programs/impl_trait/cards/src/lib.rt), and [the contract reference](../compiler/proving/statements/README.md#a-traits-methods) has the rules.

```rattle
pub trait Score {
    ghost value: { Self → ℕ };

    fn score(&self) -> u8
        ensures { result ≡ value self.now };
}

impl Score for Card {
    ghost value = { λ it. it.rank };

    fn score(&self) -> u8 {
        self.rank
    }
}
```

### Empty slots and snapshots

A `std::slot::Slot<T>` is room for a `T`, with no flag. A clause sees an `Option T`, so a buffer that is partly full can be safe code. Its `put`, `get`, `get_mut`, `take` and `clear` are safe, and all but `put` require that it is full.

```rattle
pub struct Stack<T> {
    slots: [Slot<T>; 8],
    len: usize,
    ghost packed: { len ≤ 8 × specs.AreFullIn slots 0 len },
}

impl<T> Model for Stack<T> {
    ghost Value = { List T };
    ghost Stack = { λ slots len. specs.contents (specs.take len slots) };
}

impl<T> Stack<T> {
    pub fn pop(&mut self) -> T
        requires { 0 < length self.old }
        ensures { self.old ≡ self.new ++ [ result ] }
    {
        self.len -= 1;
        self.slots[self.len].take()
    }
}
```

`slot::empty_array()` makes the array, and `slot::values` lends full slots as a `&[T]`. [`core`'s specs](../library/core/specs/Unsafe/Slot.antt) have `AreFullIn` and `contents`. [The proofs](../tests/programs/by_hand/slots/proofs) take two lemmas on lists, and `Stack-is_parametric`, since the invariant [mentions a `T`](../compiler/proving/statements/README.md#invariants). A slot never drops its value, so a derived `Drop` leaks what is left.

A `std::cell::Seen<T>` is a snapshot that takes no space. After `let before = Seen::of(&x)`, `before.1` is the value that `x` had. A field can keep one, so an invariant or a model can speak of a value that the code no longer has.

```rattle
#[derive(Drop)]
pub struct Countdown {
    start: Seen<u32>,
    left: u32,
    ghost within: { left ≤ start.1 },
}
```

## Proofs

For most safe code, the compiler proves the part about memory and leaves you a list of named goals. It prints each open goal with the facts that you can use. `max` has one goal, and [its proof](../tests/programs/separate/a/proofs/Lib.antt) calls a tactic for each branch.

```antt
from RattleGenerated.Prelude use ThisTarget
mod proofs ⦃this_target : ThisTarget⦄ where

use Rattle.a.crate.needs as needs
from std.Logic use inl, inr

pub max {𝓁} : needs.max-needs {𝓁}
max = record { returns = λ known. elim known.if-x-y.branch [ inl way ↦ grind_qf | inr way ↦ grind_qf ] }
```

Here the crate is `a`. `Rattle.CRATE.crate.needs` has each function's goals, and `Rattle.CRATE.crate.given` has what `Invariants.antt` gives it.

A proof file that cites a goal starts with the first two lines, since contracts take the target as a parameter. They also take a universe level, so an answer binds `𝓁` and passes it on. The name after `mod` is `proofs` only in `Lib.antt`, and is [usually the file's own](../compiler/proving/statements/README.md#a-usizes-width).

One line in `proofs/Lib.antt` asks for [a default tactic](../compiler/proving/derivation/README.md#answers), which tries each goal that you haven't answered.

Write `?` for a part that is missing, and the build prints what it needs. A probe `{! e !}` is a hole too, and the error also says whether `e` fits. In a crate, `bazel run //PACKAGE:NAME.dev` stands for the primer's `antt check --allow-holes`. AnTT's `info`, `type` and `nf` work only on an AnTT project of your own.

To prove a fact once for several goals, state it in the body with `prove!`.

```rattle
let (left, right) = (a / 2, b / 2);
prove! { left + right < 256 };
left + right
```

That adds the goal `prove`, and later goals get its fact as `known.prove`. It is never run, and it is no part of the contract. It can also name an argument as it was on entry, as `args.a`. For a `&mut` variable `n`, `n.old` there is what it points to now. [Here are more examples](../compiler/proving/proof-terms/tests/examples/claims).

A loop's invariant goes in [`proofs/Invariants.antt`](../tests/programs/vec/app/proofs/Invariants.antt), with a decreasing measure if the loop has to end. An invariant sees what a `&` variable points to as its `.now`, and a measure sees it directly. If a function mentions a type like `String`, its answers and invariants may have to take [that type's hidden part](../compiler/proving/statements/README.md#hidden-parts).

A recursive `f` that has to end gives a size there, as `abbrev pub f-size`.

That file also gives a call's ghost arguments. If the caller has parameters whose types have no lifetime or type parameter, they are a function of those. Where a call passes `Brand` for a trait with no methods, it gives that trait's members in [the same way](../compiler/proving/proof-terms/tests/examples/ghosts/proofs/Invariants.antt).

Code that uses raw pointers is [proved by hand](BY_HAND.md) in separation logic, which is much more work. For now, [so is some safe code](../compiler/proving/derivation/README.md#when-you-prove-by-hand), such as [a `join` that has to end](../library/std/README.md#threads-and-locks).

### A loop

This function is in a crate named `spikes`, whose `specs.above` counts a list's numbers that are above a limit.

```antt
abbrev pub above : ℕ → List ℕ → ℕ
above _ [] = 0
above limit (x ∷ rest) = cond (ltb limit x) 1 0 + above limit rest
```

```rattle
#[total]
fn count_above(readings: &[u32], limit: u32) -> usize
    ensures { result ≡ specs.above limit readings.now }
{
    let mut count = 0;
    for &x in readings {
        if x > limit {
            count += 1;
        }
    }
    count
}
```

Here is its `proofs/Invariants.antt`. The loop is named after its variable, and `x-iterator` is the list of what is left. The first half of the invariant gives the `ensures`, and the second shows that `count` doesn't overflow. The default tactic proves each goal.

```antt
from RattleGenerated.Prelude use ThisTarget
mod invariants ⦃this_target : ThisTarget⦄ where

from Rattle.spikes.crate.given use count_above-given
from Rattle.spikes.specs use above
from Prim.Native.Nat use ℕ, ◌+◌, ◌-◌, ◌≤◌
from native.List use length, take
from std.Path use ◌≡◌

abbrev pub count_above {𝓁} : count_above-given {𝓁, _}
count_above = record {
  loop-x = λ now. (now.count + above now.limit now.x-iterator ≡ above now.limit now.readings.now) × (now.count + length now.x-iterator ≤ length now.readings.now);
}
```

This loop needs no measure. One that does has a second field, such as `loop-index-measure = λ now. length now.bytes - now.index`.

### Axioms

By default a proof can use no axiom. To allow excluded middle or choice, list it in the crate's rule:

```
rattle_library(name = "shapes", axioms = ["Prim.Axiom.lem", "Prim.Axiom.ac"])
```

`lem` is only for propositions, and `ac` only for sets. AnTT's `crates/antt-elab/prelude/Axiom.antt` states both.

Each crate above this one has to list those too, as does its `rattle_test`. The verdict prints each one's name and type, and writes that list to `NAME.verdict.axioms`. A test's list is `NAME_harness.verdict.axioms`, for its tests with `io` clauses too. [The threat model](THREAT_MODEL_DETAILS.md#with-axioms-in-proofs) says what that verdict trusts.

A `rattle_logic` lists the axioms that its libraries use or declare, and a crate may list those by their whole names. An axiom can't be in a named block, so give that block a file of its own. A crate can't declare its own. Run by hand, a step that lists a library's axiom needs `--checked-logic`. [This example](../tests/prover/axioms/BUILD.bazel) adds AnTT's classical reals, and a library with an axiom.

## The language

### Operators need a proof

| You write | You prove |
|---|---|
| `a + b`, `a - b`, `a * b`, `-a` | It doesn't overflow. |
| `a / b`, `a % b` | `b` isn't zero, and the quotient doesn't overflow. |
| `a << n`, `a >> n` | `n` isn't negative, and is less than `a`'s number of bits. |
| `a[i]` | `i` is in bounds. |
| `&a[i..j]` | The range fits, and on text it falls on characters' boundaries. |
| `n as u8` | The number fits. |
| Arithmetic on `f32` or `f64` | The result isn't a NaN. |

None of these is checked at run time. Use `wrapping_add` and the like to wrap, and `std::num::MaybeNan<f64>` to allow a NaN. `num::casts::FloatCast` casts a float to an integer by saturating. A float literal with no suffix is a `MaybeNan` where one is expected, as in `m * 2.0`, but not `2.0 * m`.

Only the operators and `f64::sqrt` have that goal, so an `f64` can still be a NaN in a proved program. For example, `mul_add`, `hypot`, an iterator's `sum` and a generic `Add` can each give one. `MaybeNan::new` takes an `f64`, and `MaybeNan::<f32>::new` an `f32`. A float argument may be a NaN, so the default tactic doesn't prove even `a * 2.0`. [This function](../tests/programs/quadratic/roots/src/lib.rt) has clauses about floats, and [here](../tests/programs/quadratic/roots/proofs/NoNan.antt) is its proof.

### A type is linear unless it has `Drop`

A linear value has to be used up, and letting it go out of scope is an error. With `#[derive(Drop)]` it is dropped there instead, and `Copy` types need nothing. Generic code that drops a `T` needs `T: Drop`. A pattern that names every field uses the value up, and its `_` fields are dropped when the value would have gone out of scope. This doesn't rule out a leak, since safe code can leave a linear value in a cycle of `Rc`s, a static or a `Slot`.

A `match` uses up a linear enum only if each arm takes its linear fields. That includes an arm that panics, so write `Some(_rest) => unreachable!()`. A `for` loop drops its iterator, so take linear items with `while let`.

A recursive type's derived drop is total only if you mark the type `#[total]`, or its crate, and give its size in `proofs/Invariants.antt`, as in [`Tree-impl-Drop-drop-size`](../tests/programs/separate/c/proofs/Invariants.antt).

```rattle
#[derive(Drop)]
struct Pause {
    is_over: bool,
}
```

That derive asks `Drop` of each type parameter, even one that is only in a `PhantomData`. `#[derive_where(Drop)]` derives it without those bounds.

A destructor is `fn drop(&mut self) { .. }`. Only the compiler calls it, and it then drops each field, so a type with a linear field can't have `Drop`. Nothing can move a field out of a type with a destructor, so use `mem::take`, an `Option` or `ManuallyDrop`. To consume a container of linear items, [take its parts and call the unsafe `mem::forget_linear`](../tests/programs/linear/src/main.rt). If the type has a `pin` field, write `&pin mut self`.

`fn drop(&mut self);`, with no body, only drops the fields, so a pattern that names every field can still take the type apart, as in `let Holder { bytes, rest: _ } = holder;`. A field can't be moved by itself. Use it in place of the derive when a drop needs its own bounds or contract. Otherwise it counts as a destructor, so the type can't be `Copy`.

### A panic aborts

Nothing unwinds and no destructor runs. A process ends in one of two ways that you can tell apart, and only the first says why:

| How it ends | Linux | Windows | On standard error |
|---|---|---|---|
| A panic | `SIGILL` (status 132 in a shell) | exception `0xC000001D` | The default hook's line starts with `thread 'NAME' ` (`main` for the main thread, `<unnamed>` for a thread with no name): `thread 'main' panicked at FILE:LINE:COL:` and, on the next line, the message. The panics of `core` itself (an `Option`'s `unwrap`, a bad index, an overflow) print `panicked at FILE:LINE:COL:` with no thread. Without a known location it is `panicked: MESSAGE`. |
| Out of heap, stack or table space, or a `thread::spawn` that is refused a thread | `SIGTRAP` (133) | exception `0x80000003` | nothing |

Most of the library's panics print a message to standard error. `panic!` and `assert!` print one only in [an unconfined crate](#contracts), and only there do `expect` and `unwrap` show a value. `#[unconfined]` on `main` doesn't make a crate one. A bad index or an overflow in the Rust dialect prints its message and where it happened.

A stack overflow, a full heap, a full table space and a refused `thread::spawn` print nothing, so a server that dies this way leaves no trace in its log. To stay alive when the system refuses a thread, start it with `thread::Builder::spawn` (or `spawn_scoped`): it gives `Err` instead of ending the process, always with error 11. For now a Windows executable has one thread: there `thread::spawn` always ends the process and `Builder::spawn` always gives `Err`.

### Generic code is compiled once

A generic function takes its types' sizes and methods at run time. It is also proved once, for every type that meets its bounds.

An executable reserves 256 MiB of address space for the tables that hold those, and its rule's `table_space` sets how much. Under a `ulimit -v` that is too low for that, it dies by `SIGSEGV` with no message. Tables are never freed, and a program that fills that space aborts, even a proved one. A function that keeps the values of many opened `dyn`s at once may need [a table for each combination of their types](../compiler/backend/abi/tables/README.md). A block around each opening avoids that.

A build picks how deeply types may nest, with `--//bazel:max_type_depth` (`--max-type-depth` on the compiler's command line). The default is 128, and all of a program's crates share it, so a step refuses code that was built with another. Generic code that lays out a deeper type, or one that is too large or contains itself, aborts as it runs. A recursion may grow its types until then, or until a function's generic arguments nest twice that deep. Each impl behind a bound counts as a level there, so a recursion that adds three impls with each call aborts after about 85 calls. A crate's proof holds for the build's depth and any larger one, or from its rule's `needs_type_depth` up.

### The compiler may give up

A macro, a constant or a search for an impl may never end, so the compiler stops at a limit and refuses the crate. The error names the option that raises the limit, such as `--max-macro-depth` (`--//bazel:max_macro_depth` in Bazel), and `rattle --help` lists them all. Crates may be built with different ones, and we know of only one that changes what a crate means: when `--max-implied-bounds` runs out, a `for<'a>` bound can silently be stated in another form. In the cases that we tried, AnTT refuses a call between two crates that disagree on it, as a "compiler bug".

### Every type has a size

A `&[T]` or a `Box<dyn Trait>` is a library struct of two words. `str`, `[T]` and `dyn Trait` aren't types, so they can be the argument only of an item that has a form for them. A crate can give [its own pointer](../tests/programs/owner/pointer/src/lib.rt) one for a `dyn`.

### Threads

- A plain `Mutex` needs no proof, and may deadlock. A `Mutex<T, Leveled>` may be given a number, its level, which is a ghost argument of `Mutex::with_level`. [`Invariants.antt`](../tests/programs/counter/proofs/Invariants.antt) gives it, as in `with_level-locked-ghosts = record { level = some 0 }`. You prove that such locks are taken from the highest level to the lowest, and that each guard is dropped or unlocked. Only a program whose `main` is `#[total]` is proved free of deadlock. Such a `main` can't read or write, so its only output is its exit status.
- Levels help in partial and async code too. While a lock with a level is held, every call must be total, so the proof catches taking it again, or waking or dropping a `Waker` under it.
- Dropping a `JoinHandle` detaches its thread.
- A `Relaxed` atomic acts as an acquire or a release.

### Vectors

`Simd<T, N>` has `N` lanes, a power of two up to 64. Its operators need no proof: integers wrap, and a shift takes its amount modulo the width. So unlike a lone `f32` or `f64`, a lane may become a NaN, with any bits.

A clause sees the list of its lanes, and each contract says [what happens in one lane](../library/core/specs/Numbers/Simd.antt). A comparison gives a `Mask`, and that file's `bools` says which of its lanes are set. Your `specs/` imports what it needs of these, as [here](../tests/prover/vectors). [A ruleset](../tests/library/simd/contracts/proofs/Lib.antt) proves simple goals.

A cast from or to floats works a lane at a time. `simd_swizzle!` calls `swizzle` or `shuffle`, which panic at an index past their vectors, as `extract` does. Such a call is one operation if its types are known and its indices are literals, and otherwise works a lane at a time. `reverse`, the rotations, `interleave` and `deinterleave` use such operations on 16 bytes, and on 32 whose lanes have 8 or 16 bits. For a table lookup, `swizzle_dyn` takes its indices as a vector and gives 0 for one that is past the end, and `swizzle_dyn_within` does that in each block of lanes. Lanes of `usize` have no casts or arithmetic.

An integer `/` or `%` works a lane at a time, and panics at a divisor of zero. `strict_add` and `strict_sub` panic where a lane overflows, and the `unchecked_` forms require that none does, so [their results are exact](../library/core/specs/Numbers/Lanes.antt).

Code that is generic in the count needs `LaneCount<N>: SupportedLaneCount`. Code that is generic in the lanes also needs `T: Lanes<N>`, and a bound for each operator.

### Other rules

- Each impl of a trait verifies the provided methods that it inherits, which can take a lot of memory for a large trait. If no impl overrides a method, mark it `final` to avoid this.
- If a generic call is refused over a bound like `F: Fault<Halves<S>>`, try stating the inner type's bound before it, as in `where Halves<S>: Source`.
- Calling an `F: Fn(u8)` has a goal for that closure's `requires`, unless `F: Unconditional`.
- A written `PartialEq` or `Ord` states its function in `specs/Impls.antt`, and proves its laws in `proofs/Impls.antt`.
- `unsafe` marks where the borrow checker isn't enough and safety is shown in the logic, as in a `Drop` impl with `#[may_dangle]`.
- A function assumes that the borrows in each of its type arguments last through the call. One that marks a type parameter `#[may_dangle]`, or whose impl does, doesn't assume it of that one. So it can pass that type only for parameters that are marked too. It can't call a function pointer or a `dyn` that mentions that type. It may call the methods of a bound that mentions it, except in a `drop`, which may only drop it. A destructor's callers may still have to keep `T` alive if a bound with an associated type names it, as `V: Visit<Item = T>` does.
- A type holds the impl of each of its bounds that has an associated type, and two routes to one impl can make two types. So `struct Map<R: Region>(R::Place)` may not pass through a `dyn Survey<R>`, a trait whose bounds name each other, or a second subtrait of `Region`. In the first two, nor may an associated type itself. Make each associated type a parameter, as in `struct Map<Place>(Place)` and `trait Survey<R: Region<Place = Place>, Place>`.
- `repr(packed)`, `repr(packed(N))` and `repr(C)` on an enum with fields give the layout that Rust gives, or are refused. A packed struct's fields may have an alignment of at most `N`, so none has to move and a reference to any is fine. A `repr(C)` enum starts all its variants' fields at one offset, after the tag, so [each variant's first field has to lie there](../tests/dialect/c_layouts/src/main.rs) by its own alignment. If one's doesn't, start that variant with a `[u64; 0]`, or an empty array of whatever type has the largest alignment. A field whose layout depends on a type parameter is refused in both.
- A contract ignores the `where Self: 'a` of an associated type with a bound, such as `type Edges<'a>: Iterator`, if its trait has a method that takes a closure over that type. So generic code may get no proof when it passes such an impl at its own parameter `W`. Write `W: 'static`.
- Pinning is part of the language, so a future is polled through `&pin mut`. A field of a pinned value is pinned if it is marked `pin`. A type can be `Unpin` only if those fields are. It doesn't get that from one if any impl of `Unpin` for that field's struct or enum, or for one inside it, names `'static`, repeats a parameter, relates two lifetimes, or has a function pointer, a `dyn` or an associated type in its header. In a proved crate, one with such a field and an `impl Owns` must not be. A variable that has been pinned can't move, unless its type is `Unpin`. A closure can't pin a variable that it captures.
- A `pin` parameter takes its argument where it lies, so the argument may already be pinned. An `async fn` with one has a linear future, and can only be called by name. As a value, any other such function takes the argument by value, and its `impl Trait` result needs `use<>`.
- `pin!` moves a value to a temporary, and gives a `&pin mut` of that.
- `Box::pin` pins a value on the heap, `as_mut` lends it, and `set` drops it in place for another. `Pin` is only an alias: `Pin<Box<T>>` is `PinBox<T>`, and `Pin<&mut T>` is `&pin mut T`. Either may point to a `dyn`, and be upcast. `Pin::new` pins a pointer to an `Unpin` value. A `&pin mut` of a future is a future, and so is a `&mut` or a `Box` of an `Unpin` one, unless that is a `dyn`.
- `&pin const T` is a shared pinned reference, and taking one pins its place. A `&pin mut T` coerces to it, and it coerces to `&T`. In a clause, what it points to is `x.reference.now`.
- A pinned reference to an array coerces to `&pin mut [T]` or `&pin const [T]`. Its elements are pinned, and are reached by index.
- A linear value can't live across an `await`, since the future may be dropped there.
- An `async` block captures as a closure does, and [takes an `async fn`'s clauses](../tests/programs/blocks/src/main.rt). It can't capture a linear value, and it outlives only what its function's type parameters do. There are no generators.
- An `async` closure is a closure that returns such a block, which takes the arguments. It can't lend its captures yet. So it is `FnOnce` if it changes one, and if it is `move`, it can't change a copy or only read what has a destructor, unless it is passed as `FnOnce`. With `|x: &T|` each call picks its lifetime, which the output can't have. It takes no clauses.
- `AsyncFn(A) -> R` is an `Fn(A)` whose result is a future that gives an `R`, and [any such type has it](../tests/dialect/async_bounds/src/main.rs), as an `async` closure or an `async fn`'s name does. `AsyncFnMut` and `AsyncFnOnce` are the same for `FnMut` and `FnOnce`. The future can't borrow from the closure yet, so a closure that lends what it changes is only `AsyncFnOnce`. Unlike in Rust, an `AsyncFn` bound gives the `Fn` one too. A `dyn` of one can't be called, and a function can't return an `impl` of one yet.
- Polling an `async fn`'s future after it was ready panics.
- `#[total]` on an `async fn` says that each poll ends. A loop's measure needn't fall in a turn that awaits a future whose `suspends` is true.
- A future is `Send` or `Sync` if its arguments are, and all that it holds across an `await`. A variable that was ever borrowed counts to the end of its block. A returned `impl Trait` likewise goes by its real type. So editing a body can break a caller.
- That test doesn't see lifetimes. So a held type's `unsafe impl` can ask `T: 'static` only of a type with no lifetime, and can't have a bound such as `F: Fn(&u8)`. It may repeat the `T: 'a` that a field `&'a T` implies.
- A returned `impl Trait` is `Unpin` only if it says so.
- A crate that calls an `extern "Rattle"` function with an `impl Trait` parameter gets no unproved O3 object of its own. `rattle build -O3` works.
- To prove that a future is sent, each value that it has lent by `&` across an `await` has to be `Sync` too. If it isn't, lend it by `&mut` first, as in `write((&mut connection).name()).await`. The same goes for sharing one, and then what it holds may also have to be `Send`.
- A future holds those that it awaits, so an `async fn` can't await itself, and a chain of awaits counts toward the type depth. An `async fn` that hands its future on to another wrapper, or awaits it in a branch or through `pin!`, doubles its size, so many of them can overflow the stack.
- A returned `impl Trait` holds the impls that its function was given, so its size multiplies as such calls nest. About 12 that take an iterator may nest, or 9 that take a closure, and about 6 in a closure's type or in a proved build. A function that isn't generic starts the count again.
- A type that holds itself isn't `Send` or `Sync` if a field's `unsafe impl` has a bound such as `T: 'static`. It can also lose them if a field's type holds a supertrait's associated type. Any type can, if one impl's associated type holds another's.
- The future of `async fn f` has the path `f::future`, so a module `f` beside it can't have that item. Likewise, a generic associated type can't have the name of one of its trait's methods or constants.
- A tuple or a parameter list may have any length. Every 16 fields count as one level of type depth. A `dyn` may list 16 traits, counting `Drop`.
- A type such as `struct S<I: Iterator>(I::Item)`, which holds an impl for its argument, isn't `Any` if that impl comes from a bound or an `impl Trait`, or clones a tuple or an array. It could have two ids.
- Any crate may write [a named impl](../tests/programs/orders/README.md), such as `impl Ord for Point as ByX`.
- [An `asm fn`](../logic/assembly/README.md) has machine code that is proved to meet its contract.
- Two bounds can't name each other's associated types. Name one of those types by a new type parameter, as in `A: Pair<X = B::Y, Y = T>, B: Pair<X = T>`.
- An iterator can override only `size_hint`, `nth`, `nth_back`, `count` and `last`.
- Inference asks for an annotation when a bound and an impl could each decide a type, except in `value.method()` and `T::function`. No impl decides what a `&_` or a `Box<_>` points to, since that could be a slice or a `dyn`.
- [The borrow checker](../compiler/borrowck/README.md) follows a loan path by path, so returning a borrow in one branch doesn't block the others.

The READMEs of [`core`](../library/core/README.md) and [`std`](../library/std/README.md) describe the libraries.

### Warnings

`rattle lint ROOT --crate-name NAME --output FILE` warns about:

- `unused_variables`: a variable or a parameter that its function never uses.
- `dead_code`: a private or `pub(crate)` item that the crate never uses.
- `unused_imports`: a private import that nothing names in its file or in the modules below it. A trait and a named impl work without being named. So it is silent about a name with a capital from another crate, except for some types of `std`.
- `unused_mut`: a `mut` variable that nothing changes. It knows no types, so a call of nearly any method counts as a change.
- `unused_must_use`: a call `name(..);`, `self.name(..);` or `Self::name(..);` of the crate's own function that returns a `Result` or is `#[must_use]`. It is silent about any other method, and about functions of other crates.
- `deprecated`: a use of the crate's own item, macro, variant or function of an `impl` that is `#[deprecated]`. It finds one that a path, an import, `self.name(..)` or `Self::name` leads to, but no field, no method of a trait or of another value, no function that isn't called right there, and nothing that a glob brings in or that another crate has. What is itself deprecated may use it.
- `unfulfilled_lint_expectations`: an `#[expect(..)]` of `unused_variables` or `unused_mut` where there is surely no such thing. It is silent where the words leave a doubt: a name that two variables share, a `mut` variable with no `+=` or the like, a macro's call or an item in the function's body, and a constant. It is silent about each other lint, `dead_code` included.

No other step warns. It only parses the crate, so it needs no `--interface`. A name counts as used if its word is anywhere else in the function, or in the crate for an item, even in a string, a contract or a macro's arguments. So it misses some unused things, such as a variable that another one with its name hides. A use in a `proofs/` file doesn't count.

`#[allow(..)]`, `#[warn(..)]`, `#[deny(..)]` and `#[forbid(..)]` set these lints for an item, a statement or a parameter, and with `#![..]` for a file or a module and the files below it. They also take `unused`, for the first five, and `warnings`, for all. The step fails if it finds what a `deny` or a `forbid` is about. An `#[expect(..)]` is the same as an `allow`, except for that last lint. A lint of any other name is ignored.

## What is missing

- **Some of the language.** There is no 128-bit `repr` on an enum, `asm!` or `core::arch`, and no procedural macro or build script. `cargo rattle` packs crates into archives, but there is no full package manager with an index and dependency resolution yet. `GlobalAlloc`, `#[link]` and statics in `extern` blocks other than `extern "C"` are refused too.
- **Non-ASCII identifiers.** Identifiers use ASCII letters, digits and `_` only. A non-ASCII character where a token starts has its own error. Unicode `XID_Start` and `XID_Continue` names aren't supported yet.
- **A full standard library.** It has most of the usual types, but lacks their rarer methods, and can't start a process. `Vec`, `Box` and `BinaryHeap` take an allocator, but `String`, the maps, `VecDeque`, `Rc` and `Arc` don't. `os::linux` has only some system calls, and not `mmap`, `mprotect`, `sigaltstack` or `io_uring`.
- **Contracts for most of that library.** It is proved safe, but for a few modules that its READMEs name. Nothing yet says what some iterators yield, or what the collections' rarer methods do. So you can't prove a claim that depends on those.
- **Proofs of foreign code.** A program that calls [a foreign function](../compiler/backend/abi/ffi/README.md#with-a-verdict) takes its contract as an axiom, and no theorem covers its executable. One that foreign code calls needs `proved = False`.
- **Generated proofs for [some safe code](../compiler/proving/proof-terms/README.md#what-is-unsupported).** The compiler names the statement and the reason.
- **Generated proofs that always check.** Some valid functions get "compiler bug: the proof generated .. doesn't check".
- **A build-time check of generic code's types.** One that is too large, nests too deeply or contains itself may compile, and then abort as the program runs, even a proved one. [A future](../tests/language/futures/aborts) can be such a type.
- **Debug information.** Executables name their functions, but have no unwind tables, and line tables only at the level of functions. `rattle build --unproved -g` (or `--debug-info`) gives the executable DWARF 5 line tables: a function's first instruction maps to the line of its `fn`; statements inside are not mapped yet, and nor are the functions of a crate that it is given already built. So `addr2line`, `perf` and a debugger's backtrace show each function's file and line, and gdb's `break name` and `break file.rt:N` on the line of a `fn` work. But on a line inside a body, gdb puts the breakpoint at the next function below it instead. No segment loads the tables, and the loaded bytes are the same with and without them. A proved build, `--incremental`, `--watch`, `--image` and Windows refuse `-g`. An inlined function loses its name, so a profile or a breakpoint sees only its caller. With `fuel = 0` in its rule, a proved program inlines nothing, and an unproved one nothing in that crate. `rattle build --fuel 0` does that for each crate that it compiles. At O3, [a tool](../tools/frames/README.md) gives a profile the inlined functions' names. At O3, a call just before a return may be a jump, so its caller is gone from the stack too. An endless recursion may then spin, where other levels abort with a stack overflow.
- **Proofs of very large crates.** One of 3,000 generated functions takes over half of AnTT's step limit, which `rattle` has no option to raise.
