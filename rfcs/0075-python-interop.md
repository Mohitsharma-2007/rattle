- Start date: 2026-12-19
- RFC PR: #75
- Tracking issue: #26

# Summary

Call proved Rattle functions from Python as a CPython extension module, built with the stable ABI (`abi3`) so one wheel serves many Python versions. This note covers step 1 of #26 only: what an exported function's contract means at a Python boundary, and what has to be assumed because Rattle code now runs inside a process it did not start. The design in one line: **the exported function is total and checks its own inputs in proved Rattle code, so the generated binding only has to convert types, and everything the proof cannot cover is a numbered, printed hypothesis (H1 to H8 below).** Wheels, the `torch.library` operator and StableHLO are sketched at the end and left to later RFCs.

# Motivation

Python is where numerical code gets called from. A proved routine that Python can't call is a routine few will use, and a hand-written `ctypes` wrapper around it quietly drops the guarantees: nothing says which of the contract's clauses the wrapper enforces.

Much of what #26 asks for already exists, which this RFC corrects in the issue text. Checked against the source:

| #26 says | The source says |
|---|---|
| Rattle doesn't export functions for C to call | It does. `#[unsafe(no_mangle)] pub extern "C" fn` exports one, and a crate with exports and no `main` is a *library*, joined to an image that may be "any shared object that stays loaded" ([`ffi/README.md`](../rattle/compiler/backend/abi/ffi/README.md#a-library)). `rattle/tests/ffi/library` builds one and loads it from C. |
| Rattle builds static, libc-free executables only | Without foreign code, yes. With foreign code the image is linked by the system's tools, may be dynamic, and libc starts the process. A library's image is already outside the libc-free case. |

What is missing is not the export mechanism but (a) the statement of what is guaranteed when the caller is Python, (b) a binding generator, and (c) packaging. Today `rattle_join` makes an unproved build and checks no proof ([`THREAT_MODEL_DETAILS.md`](../rattle/docs/THREAT_MODEL_DETAILS.md#with-foreign-code)), and the foreign-code verdict refuses an `extern "C" fn`. So a Rattle library has **no executable-level theorem today**. That matches the A1 level the roadmap already assigns to Python wheels: proved down to MIR, host runtime trusted.

# Guide-level explanation

A Rattle crate for Python looks like this. The contract is the whole point; the checks live in Rattle where they are proved.

```rattle
#![never_panics]

/// Dot product of two f32 buffers. Returns 1 for mismatched lengths, so no
/// precondition is left for the caller.
#[unsafe(no_mangle)]
pub extern "C" fn dot(a: &[f32], b: &[f32], out: &mut f32) -> c_int
    ensures { (result ≡ 0 ∧ a.len ≡ b.len ∧ out.new ≡ spec_dot(a, b))
            ∨ (result ≡ 1 ∧ a.len ≢ b.len ∧ out.new ≡ out.old) }
{ .. }
```

(Spelling follows the contract syntax in [`REFERENCE.md`](../rattle/docs/REFERENCE.md); the exact form is illustrative until step 2.)

From that crate one command produces an extension module:

```sh
rattle pyext --crate-name fast --output fast.abi3.so   # proposed
```

and Python sees:

```python
import numpy as np, fast
fast.dot(np.ones(3, np.float32), np.ones(3, np.float32))   # 3.0
fast.dot(np.ones(3, np.float32), np.ones(4, np.float32))   # raises ValueError
```

What a user can rely on, in plain terms:

| Situation | Result |
|---|---|
| Arguments of the right Python types, buffers valid | The function meets its `ensures`, never panics, and the mismatch case is reported as `ValueError` from the `result` code |
| Wrong type, wrong dtype, non-contiguous, read-only buffer passed as `&mut`, same buffer passed to two `&mut` | `TypeError` or `ValueError` raised by the binding before Rattle runs |
| Another thread writes the buffer during the call | Not covered (H4) |
| `fast` loaded twice, or a Python built with unusual float settings | See H1 to H8 |

# Reference-level explanation

## 1. The contract rule: total at the boundary

An exported function for Python must:

1. be `never_panics` (and `total` if it can be, so a call cannot hang). A panic **ends the process** ([`ffi/README.md`](../rattle/compiler/backend/abi/ffi/README.md#callbacks-and-exports)), which would kill the interpreter with no traceback and lose the user's session;
2. have no `requires` beyond what C's types already carry (non-null, aligned, valid length, which the verdict already "mends" for an exported function's slice parameters);
3. report every input problem through its result, with the contract saying exactly when.

Why not let `requires` stand and have the generator check it at the boundary, as the issue suggests? A generated check of an arbitrary `requires` needs an executable reading of AnTT propositions, and that reader would join the trusted base: a bug in it lets a call through that the proof assumed away. The threat model already warns that a contract can "say less than it appears to". Checks written in Rattle are proved to be what they say; checks generated by a new translator would not be. Rule 2 trades a little user effort (write the checked wrapper) for a smaller trusted base. The generator may later get opt-in support for a decidable subset (scalar comparisons, `len` equalities) once there is a verified translation; that is an unresolved question, not part of v1.

## 2. What the binding generator is

`rattle pyext` (name provisional) reads the crate's exported signatures and writes one C file, compiled by the system compiler into the image, using `Py_LIMITED_API` (`abi3`). It is **trusted code**, like the adapters and shims that already exist. To keep it small, v1 accepts only:

| Rattle type | Python side |
|---|---|
| `bool`, integer types, `f32`, `f64` | `bool`, `int` (range checked, `OverflowError`), `float` |
| `&[T]`, `&mut [T]` for numeric `T`, and `&T`, `&mut T` out-parameters | A buffer (PEP 3118): `bytes`-like, `array.array`, NumPy; `&mut` needs writable, C-contiguous, matching itemsize and format |
| `c_int` result | Mapped to `None`, or to an exception by a declared table |

No structs, strings, callbacks or returned allocations in v1. That excludes the cases where the layout and ownership rules are subtle. DLPack (for PyTorch tensors) is added with step 3.

The generator must itself enforce what Python can violate and Rattle assumes:

- **No aliasing between a `&mut` argument and any other buffer argument.** Rattle's `&mut` means unique. Python happily passes the same array twice. The generator compares address ranges and raises `ValueError` on overlap.
- **Buffer lifetime.** It holds the PEP 3118 view for the call's duration and releases it after.
- **Float environment.** Foreign code "mustn't change the float mode" and Rattle assumes round-to-nearest, with subnormals and no traps. Python extensions, and PyTorch (`torch.set_flush_denormal`), can change MXCSR. The generated entry saves the floating-point control state, sets the default, and restores it on return.
- **No allocation crossing.** Outputs are caller-allocated (an `out` buffer), never returned. This avoids "each shared object has its own heap, so free memory through the one that allocated it, and nothing catches a free through another".

## 3. Loading and process facts the library rules already give us

From [the library section](../rattle/compiler/backend/abi/ffi/README.md#a-library) and what follows it, and what each means for CPython:

| Rule | Consequence here |
|---|---|
| The shared object has to stay loaded: link with `-z nodelete` | Python never unloads the module in practice, but the flag is required, so `rattle pyext` passes it |
| The library starts first among the constructors in `.init_array`; a call panics if it comes earlier | The import system `dlopen`s the module, which runs its constructors before the module init. The generator emits no constructors of its own; whether another library's constructor could call Rattle first is for step 2 to test |
| An image holds one library | One Rattle crate group per extension module. Two Rattle-built modules in one process means two runtimes (see unresolved questions) |
| Calls may arrive on any thread; a foreign thread gets its thread locals at its first call and they are dropped when it ends | Fine for Python threads. The call must not be made from a signal handler, which Python's own `signal` module doesn't do |
| A call off a Rattle stack borrows a default-size stack | Python's own threads have their own stack sizes; whether the default Rattle stack suffices is a contract matter for the author, and `stack_size` applies |
| Only a crate with `main` gets the default allocator; a library using `std` marks a `#[global_allocator]` | The `rattle pyext` template supplies the standard one |
| Constructors, `.preinit_array`, `.init` | Not used |

## 4. Plan, in reviewable steps (this RFC's follow-ups)

1. This note. Decide the contract rule (§1), the hypotheses (below) and the generator's scope (§2).
2. A hand-written C extension for one function in `rattle/tests/ffi`, loaded by `pytest` on Linux x86-64 in CI. It exercises §3 and the aliasing/float cases before there is a generator.
3. `rattle pyext` for the v1 types, then the same function through the generator, byte-compared against step 2's file.
4. Wheel packaging (`manylinux_2_28` first), driven by `maturin`-like CLI conventions but without Rust.
5. Other platforms follow the platform rows of the roadmap, each needing its own OS statement.

# Soundness and the trusted base

**What stays proved.** The crate's functions meet their contracts as MIR, for the cases the types admit. `never_panics` and `total` are checked as usual. Nothing in this RFC weakens a check or adds an axiom.

**What becomes trusted, newly:**

| | Trusted | Why it can't be avoided |
|---|---|---|
| T1 | The generated C binding | It is the only code that sees Python objects |
| T2 | CPython and its import machinery, and NumPy's buffer export | They own the memory |
| T3 | The system C compiler and linker for the extension | As for any image |
| T4 | The hypotheses H1 to H8 | Nothing proves them |

**Hypotheses.** These replace the OS model's assumptions, which do **not** carry over: that model describes a process Rattle's loader started, and says "no other process modifies the program's memory" and "the process only receives certain signals". An interpreter breaks both routinely. Because the claim here is A1 (no executable theorem), these are not model assumptions to restate in Lean; they are stated hypotheses of the guarantee, to be listed in the wheel's documentation and printed with its build:

- **H1** The interpreter runs on Linux x86-64-v3, and the extension's code is what the build produced.
- **H2** The generated binding is correct (T1).
- **H3** No signal handler, `atexit` hook or other thread calls into Rattle, or unwinds or jumps past a Rattle frame.
- **H4** While a call runs, no other thread writes a buffer it borrowed. The GIL protects pure Python callers, but NumPy can release it, and the free-threaded build removes it. v1 does not claim support for free-threaded builds, and the wheel tags state that.
- **H5** The float environment at entry is the default. The generated entry enforces it (§2); a failure of that enforcement is covered by H2.
- **H6** The process has resources to run: stack for the foreign-stack allowance (100 KiB default), threads, and no seccomp filter blocking calls the runtime needs.
- **H7** No other copy of the Rattle runtime in the process shares its allocator or state. Two modules are two runtimes (unresolved).
- **H8** The module stays loaded for the life of the process (`-z nodelete`).

**Threat model.** The PR that implements step 3 updates [`THREAT_MODEL.md`](../rattle/docs/THREAT_MODEL.md) with a "With a host runtime" section listing T1 to T4, in the same PR, as the template requires.

**Why a false proof can't pass.** The binding doesn't affect any proof: it is not input to the verdict, and `rattle_join` already declines to claim an executable theorem. A bug in the binding can make a call violate a contract's precondition, which is why §1 leaves the precondition empty and puts the checking in proved code.

# Drawbacks

- Rule 2 is stricter than the roadmap's "binding checks the preconditions at the boundary". Authors write one more function.
- v1 supports few types, so many real Python APIs aren't expressible yet.
- A1 means the wheel's guarantee is weaker than a Rattle executable's. That has to be said in the wheel's README, not only here.
- The extension needs a C compiler and a Rattle toolchain that takes hours to build today.
- A Python process can be killed by one broken hypothesis. It is not a sandbox.

# Alternatives

| Option | Why not (or later) |
|---|---|
| Do nothing: users write a C shim and load it with `ctypes` | Works now, and v1 step 2 *is* that. But each user re-decides aliasing, float state and ownership, and nobody states the hypotheses. |
| Generate checks from `requires` | Adds an AnTT-to-C translator to the trusted base (§1) |
| Write the CPython glue in Rattle itself | Needs the CPython C API as a large, unproved extern block, or `abi3` struct layouts in Rattle; the trusted surface is then the same, and bigger |
| `cffi`/`ctypes` only, no generator | Fine for experts; gives no `ValueError`s, no overlap check, no float reset |
| Embed Python in Rattle (PyO3's other direction) | Different problem; out of scope |
| Emit Rust for PyO3 | Rattle already has `extern "Rust"`, but this puts Rust, a second compiler and its panics between the proof and the call |

# Prior art

- **PyO3 / maturin / rust-numpy.** The shape of the generator, `abi3`, and `maturin`'s one-command wheels. Rust has no proofs to protect, so a failed borrow check on a NumPy array is a runtime error, which is what §2's overlap check copies.
- **HACL\* / EverCrypt (F\*).** Proved code is extracted to C and shipped to other languages through thin bindings; the proof covers the C, and the binding is trusted. That is the same split as here.
- **Verus, Creusot, Prusti.** Contracts on Rust; the `unsafe` boundary and FFI are where their guarantees stop, and they say so. This RFC does the same, with numbered hypotheses.
- **DLPack.** The boundary type for tensors in step 3, since it says "borrowed, strides, device" in one struct.
- **CPython's `abi3` and PEP 3118.** What the binding is made of. The free-threaded build's separate ABI is why H4 excludes it.

# Unresolved questions

To settle in discussion:

1. Is rule 2 (empty `requires`) right for v1, or should the generator get a decidable subset sooner?
2. How are errors reported: a result code table in the contract, or a `Result`-like return type once the generator can read one?
3. Do we promise A1 text in the wheel's metadata, and where?

Can wait for implementation:

4. **Two Rattle modules in one process.** The library rules say an image holds one library. Whether two modules can coexist (two heaps, two sets of thread locals) needs a test, and may force "one wheel per environment" or a shared runtime package.
5. **`repr(C)`.** [`REFERENCE.md`](../rattle/docs/REFERENCE.md) lists `repr(C)` under what is missing, but `ffi/README.md` and `rattle/tests/ffi/called` use `#[repr(C)]` structs. One of them is out of date, and DLPack needs it. I could not build the compiler to check, so this is unverified.
6. Whether step 2 should run under `-fsanitize` or Valgrind in CI.
7. `manylinux` versus `musllinux`: the image uses libc, so which libc the proofs were checked against is unresolved. The foreign-code claims already assume "libc and everything else in the executable", and a wheel brings CPython's libc (usually glibc), which no model describes.
8. Whether `torch.library` registers through Python's `torch.library.custom_op` over this module, or through C++, and how a `mutates_args` declaration derives from `&mut` parameters. (Step 3's RFC.)

# What comes after (not decided here)

- **Step 3, `torch.library` operator.** Wrap the abi3 function with `torch.library.custom_op`, with `mutates_args` taken from the `&mut` parameters and a fake (meta) implementation for `torch.compile`. Tensors cross as DLPack, CPU first, GPU after #22.
- **Step 4, StableHLO,** together with #24: `torch.export` through PyTorch/XLA gives StableHLO that the model from #24 can reason about.

# Revisions

- 2026-12-19: first draft.
