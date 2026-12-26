# Calling C and Rust

An `extern` block declares functions that the program calls in its own process, and foreign code can call an `extern "C" fn`. The link writes [an adapter](adapters/src/plan.rt) between the two calling conventions for each.

## C

```rattle
unsafe extern "C" {
    fn strlen(text: *const c_char) -> usize;

    #[link_name = "htons"]
    safe fn swap_bytes(value: u16) -> u16;
}
```

A function is `unsafe` unless it is marked `safe`. It takes and returns:

- numbers, `bool` and `char`;
- raw pointers, references, `NonNull` and `extern "C" fn`, and an `Option` of the last three;
- `#[repr(C)]` structs with no `align`, and enums with a `repr(C)` or an integer `repr`, whose fields are any of these, arrays or slices. Another crate's private fields aren't checked.
- Only as such a field: a `#[repr(transparent)]` struct around one of these. If its field is another crate's private one, it has to be a `MaybeUninit`.

The check of this list is tested, and no spec states it.

A block of `"win64"`, or of `"system"` in a build for Windows, may have one `#[link(name = "kernel32")]`, with `kind = "dylib"` or `"raw-dylib"` or no `kind`, so that a file which `rustc` builds too needs no second version. The compiler checks the name against [the closed list](foreign/src/windows/known_imports.rt), which has the DLL of each function that a program may import: a library or a function that is not there, and a function of another library, are errors. The list says what the program names, not all that it can reach: `GetProcAddress` is in it, and gives the address of any function of a DLL. A `link` on any other block is refused too, since our link finds those functions by name in the `--image`, whatever library they came from. So is one that asks for more, like `kind = "static"`.

Rattle masks a `bool` that comes from foreign code, but not an enum. If the other side leaves stray high bits in one, the import's or callback's result is invalid, and an import's axiom is false. For two values, use a `bool`, or `repr(u32)`, on both sides.

A slice parameter is two of C's: its address and its length. The other side has to declare two as well, since a struct of both can be passed differently. C may pass null for an empty one, but not for a slice in a field. An import ends its parameters with `...` when C's function is variadic, as in Rust: `unsafe extern "C" { fn printf(format: *const c_char, ...) -> c_int; }`. It needs a parameter before the `...`, and can't be `safe`, since a call may pass what the callee won't read. A call passes the fixed arguments and then any number of others, typed as a call of any function is, so that an integer literal is a `c_int` and a float literal a `c_double`. The others are what C's default argument promotions leave: a call refuses an `f32`, a `bool`, a `char`, an integer that is narrower than 32 bits, an `i128` or `u128`, and `()` (cast it to `c_int`, `c_uint` or `c_double` first), as Rust does, and one with fewer arguments than the fixed parameters. The elaborator makes an import of its own for each such call, with the symbol of the declared one and the types of this call's arguments, so that the adapter that it gets passes each as C does; the stub of every import sets `al` to 8, which System V takes as an upper bound of the vector registers that the call uses, and the adapter of `"win64"` puts a float in the first four positions into the integer register of its position as well. A pointer to a variadic import takes only its fixed parameters. No verdict covers a variadic import: the prover refuses a program that declares one, and says so, as it does for an import that has no contract.

## Statics

```rattle
unsafe extern "C" {
    static environ: *const *const c_char;
    static mut optind: c_int;
    safe static primes: [c_int; 4];
}
```

A static has the type of a parameter, or is an array of such types that C sees by its address. The compiler checks only that the type has a size, not that C declares the same. As in Rust, each use of it needs `unsafe`, unless it is marked `safe`, and `&raw const optind` never does. A constant can't name one.

The item is a function that gives the static's address, which [a routine in the program](hosted/src/routines.rt) reads from the image's import table. So a static that the compiler can see through isn't inlined, and a program that names one gets no verdict. A `_Thread_local` one, such as `errno`, isn't supported: its link fails or its address is wrong, so call `__errno_location`. Nor is a static in a `"win64"` or `"Rust"` block.

## Callbacks and exports

```rattle
extern "C" fn compare(a: &i32, b: &i32) -> c_int { .. }

unsafe extern "C" {
    fn qsort(all: &mut [i32], size: usize, by: extern "C" fn(&i32, &i32) -> c_int);
}

#[unsafe(no_mangle)]
pub extern "C" fn area(size: Size) -> f64 { .. }
```

An `extern "C" fn` has the same kinds of signature, and can't be generic except in lifetimes. Its name, like an import's, is a pointer of an `extern "C" fn` type, which either language can call. That is another type than `fn`, and implements no `Fn` trait. The pointer isn't equal to the one that C has for the same import or export, so neither side can recognize a function by its address. What a call passes by value can name a generic parameter only behind a pointer. To pass a closure, give C the address of a `&mut dyn FnMut`.

`#[unsafe(no_mangle)]` exports a function under its own name, and `#[unsafe(export_name = "..")]` under another. An export with the name of one of libc's functions, like `close`, replaces it with no warning. A panic ends the process, and foreign code mustn't unwind or jump past a Rattle frame, as `pthread_exit` and cancellation do.

An import can't return twice, as `setjmp` and `vfork` do. After a `fork`, only the calling thread goes on in the child. It mustn't return to Rattle code if another thread may have held a lock or been in the allocator. A child process inherits the runtime's ignored `SIGPIPE` and any signals that `Signals::new` blocked, even across an `exec`, so reset those in the child.

## Microsoft's x64 convention

```rattle
unsafe extern "win64" {
    safe fn GetCurrentProcessId() -> u32;
}

#[unsafe(no_mangle)]
pub extern "win64" fn thread_start(parameter: usize) -> u32 { .. }
```

`"win64"` is the second language of a block, as in Rust, where `extern "win64"` stands beside `extern "sysv64"`. It takes the same kinds of signature as `"C"`, and the adapters for it follow Microsoft's [x64 calling convention](https://learn.microsoft.com/en-us/cpp/build/x64-calling-convention): the first four arguments, by position, in `rcx`, `rdx`, `r8` and `r9`, or `xmm0` to `xmm3` for a float; 32 bytes of shadow space; the rest of them on the stack, 8 bytes each; a struct of 1, 2, 4 or 8 bytes in a register and any other by the address of a copy that lies on 16 bytes; a result of another size by an address that is the hidden first argument, and that comes back in `rax`. A float in the first four positions is in the integer register of its position as well, which is where a variadic function reads it. The adapter of an export keeps `rbx`, `rbp`, `rdi`, `rsi`, `r12` to `r15` and `xmm6` to `xmm15`, which Rattle's own code may change. Nothing is below `rsp` while an adapter runs, and a frame of a page or more touches its pages in order, as Windows wants. Bits above a narrow integer are unspecified in both directions, and are masked or extended.

`extern "win64" fn(..) -> ..` is a pointer type of its own, which is never null and is not the type of an `extern "C" fn` with the same parameters. A name of a `"win64"` import or export, used as a value, is such a pointer, which Windows can be handed as a callback.

An import can end its parameters with `...` as for `"C"`. A block of `"win64"` must be `unsafe`. No other convention of Windows (`"win32"`, `"stdcall"`, `"fastcall"`) is accepted. The tests that follow Microsoft's rules run on Linux, with a C compiler's `ms_abi`: [`tests/ffi/win64`](../../../../tests/ffi/win64) and [`tests/errors/foreign`](../../../../tests/errors/foreign).

### `"system"`

```rattle
unsafe extern "system" {
    safe fn GetCurrentProcessId() -> u32;
}

extern "system" fn callback(parameter: usize) -> u32 { .. }
```

`"system"` is the platform's own convention, with Rust's meaning: `"win64"` in a build for `x86_64-windows` and `"C"` in any other. It is a spelling and no more. The compiler reads it where it reads any ABI (a block, an `extern fn` item, a pointer's type) and puts `"win64"` or `"C"` in its place, so the types, the adapters, the linker and the prover never see it. A block of `"system"` must be `unsafe` and can't be variadic, as one of the convention that it stands for, and the type `extern "system" fn(..) -> ..` is the type of `extern "win64" fn(..) -> ..` in a build for Windows and the type of `extern "C" fn(..) -> ..` in a build for Linux, and never the other one. In Rust, [`"system"` is `"C"`](https://doc.rust-lang.org/reference/items/external-blocks.html#abi) except on 32-bit Windows, where it is `"stdcall"`, and Rust's `"C"` on 64-bit Windows is Microsoft's convention. Rattle's `"C"` is always System V's, so `"system"` is what stands for the platform's own, and it is `"win64"` on the one Windows that Rattle builds for.

The build's target decides, one build at a time. A crate that lists both targets in `#![targets(..)]` is compiled twice, as for a `NAME.windows.rt` file, and means the platform of each build. So compile a crate that writes `"system"` for Windows with `--target x86_64-windows`: without it, the crate is built for Linux, and `"system"` there is C's. A program that mixes the two can't run by mistake: the link for Windows refuses an `extern "C"` import without an `--image`, and a pointer to an `extern "C"` function that Windows is to call. The tests are the ones of `"win64"` and [`tests/ffi/system`](../../../../tests/ffi/system) (Linux, where it is C's), [`tests/errors/foreign/system.rt`](../../../../tests/errors/foreign/system.rt), and, for Windows, `tests/windows/imports` and `tests/windows/callbacks` (`system.rt` in each).

What this does not do:

- No adapter has unwind data, and neither has Rattle's own code, so a Windows exception handler cannot walk the frames of a program. Nothing is kept below `rsp`, where Windows has no red zone.
- No verdict covers a program that has a `"win64"` import or export: the prover refuses it. A `"system"` one is the same in a build for Windows, which no step that proves takes, and is C's in a build for Linux.
- The `xmm6` to `xmm15` of an export are kept by instructions that the adapters write as bytes, since the assembler can name no `xmm8` to `xmm14`. No proof covers those bytes.

## Rust

```rattle
#[rust_path = "std::string"]
extern "Rust" {
    type String: Drop + Send + Sync;

    #[rust_name = "String::new"]
    fn new_text() -> String;

    #[rust_name = "String::push_str"]
    fn push(to: &mut String, more: &str);
}
```

`rust_path` names a crate or a module, and `rust_name` gives an item's path below it.

- A `type` is opaque, and Rattle holds a `Box` of it. It is `Drop`, `Send` or `Sync` only if it says so. Only its own crate's imports can take or return it.
- A parameter is a scalar or an opaque type, a `&` or `&mut` to one, a slice of scalars, or a `&str`. It can also be a raw pointer to a scalar, or an `extern "C" fn` of such pointers and scalars. For a struct by value, use `extern "C"` on both sides.
- A result is any of those but a `&mut` or a reference to an opaque type. It can also be `()` or `!`.
- A panic that leaves a function aborts the process.
- Rust's exit code doesn't run, so flush Rust's standard output before a call returns.

`rattle shims` writes a Rust function for each import, so rustc refuses a wrong name, type, marker or lifetime.

## Building

Under Bazel, a crate that has an `extern` block or calls through a C pointer names its libraries in `cc_deps` or `rust_deps`, and so does a binary above one. An empty list is enough for libc and Rust's std. The image is linked with Rust's toolchain and std even if there are only `cc_deps`, which can add a few megabytes of trusted code.

The system's tools link all the foreign code into an *image*, which is an executable. It may be static or dynamic, and position independent or not. Our linker then adds the Rattle program to it:

```sh
rattle imports --crate-name app --output imports.o OBJECTS..
cc imports.o helpers.c -o image
rattle link --unproved --crate-name app --output app --image image OBJECTS..
```

The objects may be [specialized or at O3](../../README.md#o3). For Rust, link the image with rustc, from a `#![no_main]` root that has each crate's shims. To strip a program, strip its image, since `strip` breaks the joined file. That file keeps the image's build id, so programs that share an image share an id.

libc starts the process, and each Rattle thread is a pthread. A program ends by libc's `exit`, which runs C's handlers and destructors while other threads go on and may still call foreign code. Nothing keeps two threads from calling it at once.

Foreign code runs on its caller's stack, which has a guard below it. It can count on `--foreign-stack` bytes there (`foreign_stack` in Bazel), 100 KiB by default. The room is never under 4,112 bytes, which the runtime needs. libc's `pthread_create` and `exit` and C's signal handlers run in it too, and code that needs more may fault at the guard. A verdict doesn't print the size. For `main` the room comes out of `ulimit -s`, so a program traps as it starts if it doesn't fit. In a spawned thread, that isn't the stack that libc reports. libc maps that one too, so a spawn fails if `ulimit -s` is more than Linux gives. Foreign code mustn't raise that limit before `main`. Rattle starts with its `main`, so a call from one of C's constructors panics.

The program gets a copy of the arguments and the environment that libc passes to `main`. It doesn't see later changes.

### With a verdict

A proved binary says whose foreign contracts it takes as axioms. Each path is a crate, a function, or a module with `::*` for all that is below it, as in [this example](../../../../tests/programs/assuming).

```starlark
rattle_binary(name = "app", axioms = ["app::strlen", "app::ffi::*", "zlib"], cc_deps = [])
```

Each dependency with `cc_deps` or `rust_deps` needs a path even if it has no import, since a constructor runs without one. Only Bazel checks that.

By hand, that is `rattle verdict --image image --axiom PATH..`, with core's theorem made by `--sliced`. It refuses any other import, even a dependency's private one. It prints each axiom, with its type and the definitions that it relies on as the compiler resolved them, and writes that list beside the executable, with `.axioms` after its name. It compiles the program as any verdict does, but never makes its atomic operations plain, since foreign code may start threads.

### Writing an axiom

An import's contract has to hold of every call, in every run and on any thread. So a clause about state that foreign code keeps in its own statics is easily false. Keep such state in a struct that the caller owns.

No proof checks an import's contract, so [read it as the logic does](../../../../docs/THREAT_MODEL_DETAILS.md#with-foreign-code). For example, `p.new` is the value when the borrow ends, and a result that borrows from `p` puts that off. So this is false of `memset`, since its caller can still write through the result:

```rattle
safe fn memset(p: &mut u8, c: u32, n: usize) -> &mut u8
    requires { (n ≡ 1) × (c < 256) }
    ensures { p.new ≡ c };
```

The true clause says what the result starts as, and that `p` ends with the result's last value:

```rattle
    ensures { (result.old ≡ c) × (p.new ≡ result.new) };
```

An import that takes a raw pointer and has no starred clause says that it touches nothing there. That is false of a function that fills a buffer, and after `memset` on a `MaybeUninit`'s `as_mut_ptr()`, a caller proves that it is as it was. Take a `&mut`, or ask for the bytes by `requires*`.

### A library

A crate that has exports and no `main` is a library, and its image is any executable, or any shared object that stays loaded. The steps are the same. Under Bazel:

```starlark
rattle_exports(name = "exports", crate = ":parser")
cc_binary(name = "image", srcs = ["main.c"], deps = [":exports"])
rattle_join(name = "app", crate = ":parser", image = ":image")
```

`rattle_shared_library(name = "libparser.so", crate = ":parser")` is all three for a shared object with no C of its own.

`rattle_static_library(name = "parser_c", crate = ":parser")` makes `libparser_c.a`, which any linker for x86-64 Linux takes like C's own, with no image and no join. By hand, that is `rattle archive --unproved --output libparser_c.a OBJECT...`. It has all the Rattle code, as one object. These points are the archive's own:

- It lacks the crate's foreign code, so link the crate's `cc_deps` and libc beside it.
- An executable or a shared object can hold only one, and only one that calls an export, unless it is linked with `--whole-archive` or `--undefined`.
- As the library starts, it makes its own data writable with `mprotect`, which has to be allowed. Pages have 4 KiB.
- The file holds the program's zeros, so a large `static` makes it large.
- A debugger or a profiler finds none of the names in the Rattle code.

For both kinds, and for an image that is joined by hand:

- Run or load the joined file, and not the image. An executable that isn't joined dies before its `main`.
- An image holds one library, which exports the functions of all its crates.
- Only a crate with `main` gets the default allocator, so a library that uses `std` marks a `#[global_allocator]`.
- Each shared object has its own heap, so free memory through the one that allocated it. Nothing catches a free through another.
- A shared object has to stay loaded, so link it with `-z nodelete`.
- A library starts first among the constructors in its image's `.init_array`. A call panics if it comes earlier, as from `.preinit_array`, `.init` or a constructor of a shared object that the image needs. A library has no arguments or environment, takes its sizes only from the link, and leaves `SIGPIPE` alone.

### Calls from foreign code

Foreign code may call Rattle on any thread. A thread that it started gets its thread locals at its first call, and they are dropped when it ends. They aren't dropped if the process exits first, as it does when the thread itself calls `exit` or returns from `main`.

A call that doesn't come on one of Rattle's stacks borrows one of the default size, so C's own may be small or belong to a coroutine. But a coroutine's stack mustn't lie within one of Rattle's, as a local array would, since a call would then stay on it and could overrun it. Each call has to return, on the thread that made it. Nothing may unwind or `longjmp` past it, and it can't come from a signal handler.

A coroutine may still hold a call as its thread ends, and one of C's destructors may resume it. On a thread that foreign code started, the thread locals are dropped after that call returns, if libc still has a round of destructors to run. On one that Rattle spawned they are dropped already. So the call can't use or hold a borrow of one that has a destructor, the default heap's included, and the thread's memory is never freed.

On a thread that foreign code started, those drops don't wait for a call that one of them opens. If a thread local's destructor calls C, which calls back and then suspends that call, another local may be dropped under it. Only an unproved build can do this.

## Rattle

An `extern "Rattle"` block declares functions and types that a later crate defines, as [`global`](../../../../library/global/src/lib.rt) does for the allocator. This syntax is provisional. A crate that calls such a function takes its contract as a hypothesis, and only a verdict discharges it. So the block has to be `unsafe`, and as in C's, a function is `unsafe` unless it is marked `safe`.

- **`#[unsafe(defines(path))]` on a function makes it the body.** It has no name, has the declared signature and bounds, and is proved to meet each clause of the declared contract. Its closures have that contract's marks and ghost parameters. Proofs call the body of `low::f` `low-extern-f`. A crate marked `total` or `never_panics` can define only a function that is too, though the declaration's `total_if` or `panics_only_if` overrides its crate's mark.
- **On an alias, it says what the type owns.** The declaring crate's specs give the meaning, as `owned_as`, and prove that it is `Send`, as `owned_anywhere`.
- **The type is an empty struct in every crate,** which no code can make. It is `Send` but not `Sync`, and a proved crate can't implement `Copy`, `Drop`, `Model` or `Owns` for it. A proved program has to define it if any code names it.
- **The type has a place in the drop order,** above every thread local that doesn't use it. The functions of its module need it alive.
- **A body can't reach a crate that calls it,** or the program gets no verdict.

## What is proved

A foreign function has a contract like any other, and its crate's theorem takes that as a hypothesis. Only an `unsafe` block can have clauses, `#[total]` or `#[never_panics]`, and the crate's own marks don't apply. Without a `requires`, a safe function is assumed to be safe at any arguments, and proved code can't call an `unsafe` one. A function is also assumed not to exit the process, unless it is `#[unconfined]`. An `io` clause says nothing of the system calls that foreign code makes.

For a contract on a `type`'s drop, leave `Drop` out of its declaration, and write an `unsafe impl Drop` whose `drop` has no body. It can say when the drop ends and panics, but has no `requires` or `ensures`, and `specs/Impls.antt` can't give it a member. The type can't have a `Model` or an `Owns`, and no proof knows what it owns. Proofs give it just the `Send` and `Sync` that it lists, so no `unsafe impl` can add one, even to a type that holds it. It can't list `Sync` alone.

A proved crate can't declare a foreign or `extern "Rattle"` function inside a body, where it would add a hypothesis out of a reader's sight. A proved library can make a pointer to an `extern "C" fn` that has no clause, but not to one with a `requires`. A call through such a pointer has no generated proof yet, and a program that uses one gets no verdict.

An `extern "C" fn` is proved like any function. Nothing checks that foreign code meets its `requires`, passes valid values that meet their types' invariants, or keeps the default float mode: round to nearest, with subnormals and no traps. A value that isn't `Send`, such as an `Rc` or a `&Cell`, is valid only on the thread that it came from.

[A verdict with axioms](../../../../docs/THREAT_MODEL_DETAILS.md#with-foreign-code) is about the program's MIR. It refuses an `extern "C" fn`, any use of a pointer to one, and an `asm fn`. It also refuses an import that a macro wrote, that a sliced crate calls, whose contract is about IO or locks, or whose header has a function pointer, a `dyn` or a type with ghost parameters, whose meaning a proof would pick. Outside raw pointers, `NonNull` and `PhantomData`, the header can't reach an invariant, a `Model`, an `Owns`, a field that is a `dyn`, a function pointer or an associated type, an enum with no variant, another crate's private field, or an `UnsafeCell`. Nor can it reach a tuple, a type outside core with no `repr`, or an enum of core's with none, even through a reference. An `Option` of a reference or a `NonNull` is fine. Most of core's structs are allowed, and only their arguments are checked. So one like `option::IntoIter<bool>` passes, though C doesn't know its layout or that of the enum in it.

It also refuses a clause with an escaped name, a constant's name in a pattern, or a name that only looks like a parameter's. That is a check of the text, which misses some, such as a constant that a `use` renames.

It refuses a parameter's name or `result` in a pattern too, where it would match any value. And it refuses `≡` or `≢` whose right side is a path like `b.now` that holds a cell or an atomic, or `Some` of such a path, since a clause sees nothing inside those. That misses some too, such as a pattern's variable.
