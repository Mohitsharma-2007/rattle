# A guide to Rattle

Rattle should feel familiar if you know Rust. Each value has a single owner, who can lend it to many readers with `&` or to one writer with `&mut`, and the language has structs, enums, pattern matching, generics, traits, closures and `async`.

The main difference is that Rattle asks for a proof wherever the type system can't show that code is safe. You can then use the same machinery to prove that your code is correct. Contracts and proofs are written in AnTT, a proof assistant similar to Agda or Lean, and we explain its syntax as we go. This guide covers the basics, and [the reference](REFERENCE.md) has the detailed rules and edge cases.

## Setting up a crate

A crate keeps its code, specifications and proofs in separate folders. To learn what a crate promises, you only need to read its contracts, its `specs/`, the definitions that they import, and its Bazel file, since AnTT checks the proofs for you.

| Path | Contents |
|---|---|
| `src/` | The code and its contracts, in `.rt` files. Code without contracts can also use `.rs` files. |
| `specs/` | The definitions that contracts use, written in AnTT |
| `proofs/` | The proofs, also written in AnTT |
| `lemmas/` | Proofs that other crates can import |
| `BUILD.bazel` | A `rattle_library` or `rattle_binary` rule |

```
load("@rattle//bazel:rules.bzl", "rattle_binary")

rattle_binary(
    name = "program",
    deps = ["@rattle//library/std"],
)
```

The crate's name is defined in its Bazel file, and its root is `src/main.rt` or `src/lib.rt`. See [`tests/outside`](../tests/outside) for how to use Rattle from your own Bazel module. If the crate uses `thread_local!` or has a constant or static that calls into the library, like `AtomicUsize::new(0)`, add `const_eval = True` to its rule.

Building a crate also verifies it, including its [`#[test]` functions](../tests/runner/README.md), and the build fails unless every proof checks, apart from any modules that its Bazel file lists as unproved. A passing build prints nothing about its proofs except for any axioms, and `o3 = True` in a binary's rule gives you an optimized executable. A build verifies the whole crate again after each edit, so we have a few ways to iterate faster.

- **Incremental checking**: `bazel run //PACKAGE:NAME.dev` only rechecks what changed, and adding `-- --only PREFIX` narrows it to specific functions. You still need a normal build to verify the whole program.
- **Skipping proofs**: `proved = False` in a rule skips its proofs and its dependencies' proofs, and a verified crate can't depend on it. `rattle build --unproved` also skips proofs, works without Bazel, and supports `--incremental` and `--watch`. Both compile `n as u8` to keep the low 8 bits of `n`, as Rust does, where a proved build has you prove that `n` fits. Rattle makes no guarantees for these builds, even for safe code.

## Starting without proofs

The easiest way to get started is the Rust dialect, which you get from `#![dialect(Rust)]` or a `.rs` file. In this dialect, overflows and out of bounds indices panic, floats can be NaN, and every type that you declare can be dropped. For example, Rattle proves [this function](../tests/first_programs/word_frequency/src/main.rt) safe without any contracts or handwritten proofs.

```rattle
fn normalize(word: &str) -> String {
    word.chars()
        .filter(|c| c.is_alphabetic())
        .collect::<String>()
        .to_lowercase()
}
```

This only shows that the program is safe, so it may still panic, run forever or print the wrong answer. The two dialects can call each other, and [the dialect's README](../tests/dialect/README.md) describes how it differs from Rust. The rest of this guide is about plain Rattle.

## Contracts

A contract states what a function assumes and what it guarantees.

```rattle
#[total]
pub fn max(x: u8, y: u8) -> u8
    ensures { result ≡ specs.larger x y }
{
    if x < y { y } else { x }
}
```

The text within a clause's braces is an AnTT proposition, and it never runs. AnTT applies functions without parentheses, so `specs.larger x y` is like `specs::larger(x, y)`, and this clause reads "the return value equals the larger of `x` and `y`". The compiler puts the following names in scope for each clause:

- **Arguments**: Each of the function's parameters is available under its own name.
- **The return value**: An `ensures` clause calls it `result`.
- **Your specifications**: `specs` is the crate's own AnTT library, from its `specs/` folder. Clauses can't call Rattle functions, so this is where you define the vocabulary for your contracts.
- **Your types and constants**: `types` has the AnTT definitions that the compiler generates for them, such as `types.LIMIT`.
- **A prelude**: [Common definitions](../compiler/proving/statements/README.md#the-prelude) for numbers, lists and logic are always available, and [`ghost { from .. use .. };`](REFERENCE.md#imports) imports more.

Clauses work with mathematical values, so a `u8` is a natural number and a `Vec` is a list. We write `≡` for equality, `×` for "and", `⊎` for "or" and `→` for "implies". Signed integers have type `ℤ` and their own operators, as in `x <ℤ pos 100`.

Here is `larger`, from the crate's [`specs/Lib.antt`](../tests/programs/separate/a/specs/Lib.antt).

```antt
from Prim.Native.Nat use ℕ
from native.Bool use ltb
from std.Bool use cond

abbrev pub larger : ℕ → ℕ → ℕ
larger x y = cond (ltb x y) y x
```

After the imports, the first line says that `larger` takes two natural numbers (`ℕ`) and returns one, and the second defines it as `if x < y { y } else { x }`. `abbrev` lets proofs see through the name to its definition. See AnTT's `docs/primer.md` to learn more.

A function's contract is made up of the following clauses and attributes.

| Syntax | Meaning |
|---|---|
| No contract | The function has no undefined behavior and does no IO except through its arguments or a static, but it may panic or never return. |
| `requires { P }` | Each verified caller must prove `P`. Nothing checks it at run time. |
| `ensures { Q }` | `Q` holds if the function returns. |
| `#[never_panics]` | The function doesn't panic. |
| `#[total]` | The function doesn't panic, and it terminates if no thread is starved. A system call may block, so total code does no IO. |
| `#[unconfined]` | The function may exit and do any IO, such as `println!`. |

You can set a default for the whole crate with `#![total]` or `#![never_panics]`, and `#[partial]` opts a function out of `#![total]`. Crates in the Rust dialect generally default to `#[unconfined]`, so they can do IO anywhere. A `main` that uses `println!` has to be unconfined, so it can't be total or have an `ensures`.

References need a way to talk about change. For a `&`, `x.now` is the value that it points to. For a `&mut`, `x.old` is the value before the call and `x.new` is the value when the borrow ends. So this contract says that the new vector is the old one with `value` appended.

```rattle
pub fn push(&mut self, value: T)
    ensures { self.new ≡ self.old ++ [ value ] }
```

A contract never rules out running out of stack, and only [a special limit](../compiler/proving/statements/README.md#what-a-call-may-do) rules out running out of heap. A generic function's contract assumes that the trait methods it calls behave too. [The reference](REFERENCE.md#contracts) has the other limits, including for threads, `async` and IO.

Contracts can also describe [IO](../tests/programs/cat/src/main.rt), [locks](../tests/programs/counter/src/main.rt) and [cancellation](../tests/programs/cancel/src/main.rt). See [the notation table](../library/core/README.md#reading-a-contract) for how to read these, and [the contract reference](../compiler/proving/statements/README.md) for the other clauses.

### Checking what a contract leaves out

Two reviewers approve a request. Each cites either the standard rule or an
exception. Knowing that both approved isn't enough for the caller to decide
which rule to apply. If the reasons differ, the request needs another review.

| First reason (`x`) | Second reason (`y`) | Required result |
|---|---|---|
| Standard | Standard | Standard |
| Standard | Exception | Review |
| Exception | Standard | Review |
| Exception | Exception | Exception |

Suppose the only `ensures` clause says "if the reasons agree, return that
reason." A function that always returns the first reason satisfies this clause,
even though it gives the wrong answer in both middle rows. Add a guarantee that
the result is `Review` when the reasons differ.

Now try adding `requires { x ≡ y }`. Each verified caller would have to prove
agreement before the call. That excludes both middle rows, so always
returning the first reason satisfies even the stronger guarantee.

When reviewing a contract, pick a case like `(Standard, Exception)` and ask
two questions. Does `requires` admit the call? Does `ensures` rule out every
wrong result for that call?

### Invariants and models

Types can have contracts too. An invariant is a fact that verified code keeps true for every value of a type, and a model is the mathematical value that stands for it in contracts.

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

- **The invariant**: `even` is a `ghost` field, so it only exists in proofs. Code that creates or modifies an `Even` has to prove it, and any code that has an `Even` can assume it.
- **The model**: `Value` says that contracts see an `Even` as a natural number, and the next line says how to compute that number from its field (`λ n. n` is like `|n| n`). This is why `new` can simply say `result ≡ 0`.

This example leaves two goals, which the default tactic in the next section proves.

Traits can have ghost members too, as shown in [the reference](REFERENCE.md#invariants-and-models).

## Proofs

For most safe code, the compiler handles the reasoning about memory and leaves you a list of goals, which are the facts that it needs you to prove. The build prints each open goal along with what is known at that point in the code. Our `max` function has one goal, that its return value meets the `ensures`, and here is [its proof](../tests/programs/separate/a/proofs/Lib.antt).

```antt
from RattleGenerated.Prelude use ThisTarget
mod proofs ⦃this_target : ThisTarget⦄ where

use Rattle.a.crate.needs as needs
from std.Logic use inl, inr

pub max {𝓁} : needs.max-needs {𝓁}
max = record { returns = λ known. elim known.if-x-y.branch [ inl way ↦ grind_qf | inr way ↦ grind_qf ] }
```

- **The goals**: The compiler generates a record type, `needs.max-needs`, with one field for each of `max`'s goals. A proof is a value of this type, so proving a function is like filling in a struct.
- **What is known**: `λ known. ..` is a closure, and its argument holds the facts that you can use. Here, `known.if-x-y.branch` says which way the `if` went.
- **The proof**: `elim` is like `match`, with one arm for each branch of the `if`. Each arm calls `grind_qf`, a tactic that searches for a proof using equalities and arithmetic.
- **Boilerplate**: Proof files like this one start with the same first two lines, and each proof passes along `{𝓁}`. The name after `mod` is `proofs` in `Lib.antt`, and usually the file's own name elsewhere. The `a` in `Rattle.a.crate.needs` is the crate's name.

You can write `?` for any part of a proof that you haven't finished, and the build will print what it needs there. You can also set [a default tactic](../compiler/proving/derivation/README.md#answers) in `proofs/Lib.antt`, which tries every goal that you haven't proven yourself.

```antt
pub from Rattle.core.specs.Lemmas.Auto use auto as default_tactic
```

If several goals need the same fact, state it once in the function's body with `prove!`.

```rattle
let (left, right) = (a / 2, b / 2);
prove! { left + right < 256 };
left + right
```

This adds a goal named `prove`, and later goals can use it as `known.prove`. It never runs and isn't part of the function's contract.

To prove something about a loop, you give it an invariant, which is a fact that holds on every iteration. To prove that a loop or recursive function terminates, you give it a measure, which is a number that always decreases. Both go in [`proofs/Invariants.antt`](../tests/programs/vec/app/proofs/Invariants.antt), and the reference has [a full example](REFERENCE.md#a-loop).

Code that uses raw pointers needs [a handwritten proof](BY_HAND.md) in separation logic, which is much more work. For now, this is also true of [some safe code](../compiler/proving/derivation/README.md#when-you-prove-by-hand).

### Axioms

An axiom is a fact that is assumed without proof, and proofs can't use any by default. If you need classical mathematics, you can allow excluded middle and choice in the crate's Bazel file.

```
rattle_library(name = "shapes", axioms = ["Prim.Axiom.lem", "Prim.Axiom.ac"])
```

Every crate that depends on this one has to list the same axioms. Verifying a program prints each axiom's name and type, and [the threat model](THREAT_MODEL.md) describes how axioms affect what you trust. A crate can't declare its own axioms, but it can use ones from an AnTT library, as in [this example](../tests/prover/axioms/classical/BUILD.bazel).

## The language

### Operators need proofs

Rattle doesn't check for overflows or out of bounds indices at run time. Instead, each of these operators creates a proof obligation.

| You write | You prove |
|---|---|
| `a + b`, `a - b`, `a * b`, `-a` | It doesn't overflow. |
| `a / b`, `a % b` | `b` isn't zero and the quotient doesn't overflow. |
| `a << n`, `a >> n` | `n` isn't negative and is less than the number of bits in `a`. |
| `a[i]` | `i` is in bounds. |
| `&a[i..j]` | The range is in bounds and, for strings, falls on character boundaries. |
| `n as u8` | The number fits. A `usize` may have 32 bits, unless the crate has `#![targets("x86_64-linux")]`. |
| Arithmetic on `f32` or `f64` | The result isn't NaN. |

Use methods like `wrapping_add` if you want wrapping, and `std::num::MaybeNan<f64>` if you want to allow NaNs. Only the operators and `f64::sqrt` rule out NaNs, so methods like `mul_add` and `hypot` can still produce one in a verified program.

### Types are linear unless they implement `Drop`

Rattle has three kinds of types, which differ in what happens when a value goes out of scope.

- **Linear (the default)**: A value must be consumed exactly once, so letting it go out of scope is an error.
- `Drop`: These types are affine, like most Rust types, so a value may go out of scope. The compiler then drops it, which can optionally run your own destructor.
- `Copy`: A value may go out of scope too, and it can be duplicated freely with a `memcpy`. These types have no destructor.

Type parameters are also linear by default, so generic code that drops a `T` needs a `T: Drop` bound. For your own types, deriving `Drop` gives you Rust's usual behavior.

```rattle
#[derive(Drop)]
struct Pause {
    is_over: bool,
}
```

You can consume a linear value with a pattern that names all of its fields. Linearity doesn't rule out leaks, since safe code can still leave a value in a static or an `Rc` cycle.

To add a destructor, implement `fn drop(&mut self) { .. }`. The compiler drops each field after the destructor runs, so a type with a linear field can't implement `Drop`.

### Panics abort

There is no unwinding, so a panic kills the process with `SIGILL` without running any destructors. Most of the library's panics print a message to standard error, but `panic!` and `assert!` generally only do so in crates that use the Rust dialect. A stack overflow silently kills the process with `SIGTRAP`.

### Monomorphization is optional

The compiler is free to compile a generic function just once and pass in its types' sizes and methods at run time, similar to Swift. It can also specialize the function for particular types, as Rust does, so monomorphization is just an optimization. Either way, the function is only verified once for every type that satisfies its bounds.

Since generic code may lay out its types at run time, it can abort if a type is too large, contains itself or nests too deeply. The default depth limit is 128, and you can change it with `--//bazel:max_type_depth`.

### Every type has a size

`str`, `[T]` and `dyn Trait` aren't types in Rattle. Instead, pointers like `&[T]` and `Box<dyn Trait>` are two-word library structs, and a generic item only accepts these arguments if it explicitly supports them. You can add `dyn` support to [your own pointer types](../tests/programs/owner/pointer/src/lib.rt).

### Large constants and statics

A proof sees a static's value because the compiler writes that value into the proof as a term, element by element. So a string or an array in a constant or a static can hold at most 65,536 scalars, such as bytes or integers, or 10,000 other elements, such as tuples or structs. A repeat like `[0; 70_000]` is fine. The compiler can't generate the proof of a function that reads a longer one, and gives the reason as "so long a string, constant or static" ([the list of what is unsupported](../compiler/proving/proof-terms/README.md#constants-and-statics) has this limit). Data from `include_str!` and `include_bytes!` counts too, so word lists, Unicode tables and test vectors often hit this.

For now, you can split the data into several statics that each stay under the limit, and pick the right one when you read it. We haven't tried this on data this large, so its proofs may be slow. [#1358](https://github.com/openrattleorg/rattle/issues/1358) is about letting a proof know only a large static's type and length, so that bounds-checked reads of it can be proved without the whole value.

### Threads

A plain `Mutex` doesn't need any proofs, but it may deadlock. To rule this out, use a `Mutex<T, Leveled>`, which gives each lock a numeric level. You then prove that your code takes locks from the highest level to the lowest and releases every guard. Rattle only proves a program free of deadlocks if its `main` is `#[total]`, which means that it can't read or write. Unlike in Rust, `lock()` and `join()` don't need an `unwrap()`.

Dropping a `JoinHandle` detaches its thread, and `Relaxed` atomics behave like acquires or releases.

### Pinning and async

Pinning is part of the language, so futures are polled through `&pin mut` references, and a field of a pinned value is also pinned if it's marked `pin`. `Pin<&mut T>` and `Pin<Box<T>>` are aliases for `&pin mut T` and `PinBox<T>`.

`async` blocks can have [the same clauses](../tests/programs/blocks/src/main.rt) as an `async fn`. `async` closures are more limited, since they can't have clauses or lend out their captures yet. An `AsyncFn(A) -> R` bound takes one, or an `async fn`'s name.

### SIMD

`Simd<T, N>` is a vector with `N` lanes, where `N` is a power of two up to 64. Its operators don't need proofs: integer lanes wrap, float lanes may become NaN, and integer division panics on a zero divisor. Contracts see a vector as the list of its lanes, and each operation specifies [what happens in a single lane](../library/core/specs/Numbers/Simd.antt).

### Other features

- **Trait laws**: A handwritten `PartialEq` or `Ord` impl has to prove that it's lawful, for example that its order is transitive. Its specification goes in `specs/Impls.antt` and its proofs go in `proofs/Impls.antt`.
- **Named impls**: A type can implement a trait in more than one way, since any crate can add [a named impl](../tests/programs/orders/README.md) such as `impl Ord for Point as ByX`.
- **Closure contracts**: Closures have contracts too, so calling an `F: Fn(u8)` means proving its `requires`. Add an `F: Unconditional` bound to only accept closures that can always be called.
- **Unsafe code**: `unsafe` marks the places where the borrow checker isn't enough, so we prove safety in the logic instead.
- **Inline assembly**: [An `asm fn`](../logic/assembly/README.md) contains machine code that is verified against its contract.
- **Borrow checking**: [The borrow checker](../compiler/borrowck/README.md) tracks loans separately along each path, so returning a borrow in one branch doesn't block the others.

See the READMEs for [`core`](../library/core/README.md) and [`std`](../library/std/README.md) to learn about the standard library.

## What is missing

- **Language features**: There is no `asm!` or `core::arch`. We also don't have procedural macros or build scripts. `cargo rattle` packs crates into archives, but there is no full package manager with an index and dependency resolution yet.
- **A full standard library**: The library has most of the usual types, but it lacks their rarer methods and can't start a process. `os::linux` only has some system calls, and it doesn't have `mmap` or `io_uring`.
- **Library contracts**: All but a few modules of the library are proven safe, but most of it doesn't have functional contracts yet. For example, you can't prove anything that depends on what some iterators yield.
- **Verified FFI**: Calling [a foreign function](../compiler/backend/abi/ffi/README.md#with-a-verdict) takes its contract as an axiom, and no theorem covers the resulting executable. A program that foreign code calls into needs `proved = False`.
- **Complete proof generation**: The compiler can't generate proofs for [some safe code](../compiler/proving/proof-terms/README.md#what-is-unsupported), and for some valid functions it generates a proof that doesn't check. Very large functions and crates can also exceed AnTT's step limit.
- **Compile-time checks for generic types**: A type that is too large, nests too deeply or contains itself may compile and then abort at run time, even in a verified program.
- **Debug information**: Executables have function names but no line or unwind tables, and an inlined function shows up under its caller's name in profiles and debuggers.
- **Windows**: The compiler runs on Windows, and builds programs for it, only as an unproved preview that you build yourself. [Rattle on Windows](windows.md) says how, and what does not work.

[The reference](REFERENCE.md#other-rules) lists the smaller restrictions.
