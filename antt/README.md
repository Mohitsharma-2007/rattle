# AnTT

Research preview from Anthropic. Upstream does not accept contributions; this copy, in the [Open Rattle](../README.md) fork, does: see [CONTRIBUTING.yaml](../CONTRIBUTING.yaml).

Copyright 2026 Anthropic PBC

*The rest of this README is from upstream. "We" in it means the AnTT authors at Anthropic, not Open Rattle.*

AnTT[^1] is a proof assistant implementing predicative [Cartesian cubical type theory](https://www.cambridge.org/core/journals/mathematical-structures-in-computer-science/article/syntax-and-models-of-cartesian-cubical-type-theory/01B9E98DF997F0861E4BA13A34B72A7D). It is most directly inspired by (Cubical) [Agda](https://agda.readthedocs.io/en/latest/getting-started/what-is-agda.html) and [cooltt](https://github.com/RedPRL/cooltt). We use AnTT for the contract and proof layers of [Rattle](../rattle/README.md), our verified Rust-like systems programming language.

AnTT is designed for large-scale verification projects consisting primarily of agent-authored code. This is reflected, e.g., in the design of the implicit and instance solvers, where we favor more predictable algorithms at the cost that the user must sometimes provide additional annotations.[^2]

Features:
- **Expressive types**: AnTT supports indexed and higher inductive types and univalence with computational content. Classical axioms, such as LEM, can be opted into on a project-by-project basis.
- **Good properties**: By design, typing and definitional equality are stable under substitution and conversion. Tactics (such as `rw`, `simp`, or AnTT's linear arithmetic solver, `omega`) implement checking or synthesis rules in the sense of a bidirectional type checker. Tactics can depend on the expected type and the context, but, importantly, unlike in Lean, there is no mutable goal state. Opacity/reducibility is handled via [the _controlled unfolding_ of Gratzer et al.](https://doi.org/10.1017/S0960129525100327), which is more flexible than Lean's `opaque` declarations or Lean modules and not ad hoc like Lean's `@[irreducible]`, which is merely an elaborator hint.
- **Scale**: Type checking is parallel and cached at the declaration level, taking into account whether or not callees were unfolded. Definitions are opaque by default, so that they are not unexpectedly unfolded in such a way as to inhibit caching. On a cold run, AnTT checks [a translation of nearly all of Mathlib](mathlib/README.md) in about six minutes on 16 cores (preliminary).
- **A small kernel**: Unlike (Cubical) Agda, but like many other proof assistants, AnTT features a minimal kernel that rechecks each term produced by its elaborator.
- **Embedding**: AnTT is packaged as a Rust library. A host can add its own modules, syntax, or tactics as plugins or call out to AnTT components such as the parser, elaborator, or kernel. NB: hosts should build AnTT with `overflow-checks = true` so that wrapping arithmetic does not yield proofs of `⊥`.

## Example

Below we show the AnTT code for the type of unordered, finite collections of naturals[^3] and a function summing over such collections:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/example-dark.svg">
  <img src="docs/images/example-light.svg" alt="AnTT code defining the higher inductive type `Bag` and `sum : Bag → ℕ`">
</picture>

<details>
<summary>Copy as text</summary>

```
from std.Nat use add_left_comm, zero, ℕ, ◌+◌
from std.Path use refl, ◌≡◌

infixr 5 ◌∷◌
data Bag : Type 0 where
  [] : Bag
  ◌∷◌ : ℕ → Bag → Bag
  -- A path constructor establishing that `Bag` is unordered
  swap : (x y : ℕ) (xs : Bag) → x ∷ y ∷ xs ≡ y ∷ x ∷ xs

sum : Bag → ℕ
sum [] = zero
sum (x ∷ xs) = x + sum xs
-- Goal               : sum (x ∷ y ∷ xs) ≡ sum (y ∷ x ∷ xs)
-- Goal (normal form) : x + (y + sum xs) ≡ y + (x + sum xs)
-- add_left_comm      : (n m k : ℕ) → n + (m + k) ≡ m + (n + k)
sum (swap x y xs i) = add_left_comm x y (sum xs) i

total : sum [ 7, 8, 9 ] ≡ 24
-- `sum` is opaque to the normalizer unless we ask to unfold it
unfolding sum
total = refl
```

</details>

## Getting started

You will need [rustup](https://rustup.rs/), which fetches the Rust 1.99 nightly[^4] pinned in `rust-toolchain.toml`, and a C compiler, which is used to build `mimalloc`. We have only extensively tested AnTT on x86-64 Linux and can't vouch for compilation on other targets. The build takes about 15 minutes and 9 GiB of memory.

```sh
cargo build --release -p antt -p antt-core
```

Start with [the primer](docs/primer.md). See [the index](docs/README.md) for the rest of the documentation. [The standard library](lib/README.md) is in `lib/`, `editors/` has grammars for AnTT, and `antt lsp` provides a language server. Files ported from other projects are under `third_party/` and symlinked into the correct locations, so copy folders such as `lib/` with `cp -rL`.

## Building the same checker

To check someone else's proofs with the same checker that they used, build it from the same commit with [`../rattle/bootstrap/antt.sh`](../rattle/bootstrap/antt.sh). It needs x86-64 Linux, rustup and network access, but no C compiler. It builds `antt` and `antt-core` as static executables, with the toolchain, lock file and allocator that stage 0 of [Rattle's bootstrap](../rattle/README.md#bootstrapping) uses, and stops there, so it takes minutes rather than hours. It needs about 7 GiB of memory. Where the checkout, Cargo's home or the toolchain lies does not change the executables, so two people can compare their SHA-256 sums:

```sh
../rattle/bootstrap/antt.sh       # writes ../rattle/build/cargo/release/{antt,antt-core,SHA256SUMS}
export ANTT_CACHE_DIR=$(mktemp -d)
../rattle/build/cargo/release/antt check lib
../rattle/build/cargo/release/antt-core --show std.Nat.add_comm $ANTT_CACHE_DIR
```

A matching sum says where the checker came from, not that it is right:

- The [trusted base](#trusted-base) is unchanged. In particular, you still trust the Rust toolchain that rustup downloads and the crates that `Cargo.lock` names.
- These executables are not what `cargo build --release` gives. They use musl, and Rattle's allocator (`../rattle/bootstrap/image`) instead of `mimalloc`, which you then trust in its place. Two LLVM passes are turned off (`../rattle/bazel/rust.bzl`).
- Cargo still reads its configuration files, such as `~/.cargo/config.toml`. A setting there that changes the build, such as a profile, changes the sums.
- A check repeats someone else's only with a fresh cache, since antt trusts its cache.

## Trusted base

This repository contains a fast AnTT kernel and a slow AnTT kernel, the latter of which was verified via [Aeneas](https://github.com/AeneasVerif/aeneas)[^5] (an interesting project would be to bootstrap, writing the fast AnTT kernel in Rattle). `antt check` trusts the fast kernel, the serializer and other code that pass terms to it, any cache from previous runs, any enabled native extensions, the third-party crates `libc`, `num-bigint`, and `mimalloc`, and the Rust toolchain. It also trusts that the elaborator and any plugins transform your source into the intended statement. As a final check for an important theorem, you can recheck it with a fresh cache and the slow kernel. After building, put the binaries on `PATH` from the AnTT checkout (`export PATH="$PWD/target/release:$PATH"`), or invoke them by their paths in the AnTT checkout, `target/release/antt` and `target/release/antt-core`. Then, from your project (whose sources are in `src`):

```sh
export ANTT_CACHE_DIR=$(mktemp -d)
antt check src
antt-core --show NAME "$ANTT_CACHE_DIR"
```

Here `NAME` is the fully qualified name of a definition, such as `std.Nat.add_comm`. `antt-core` rechecks the core terms that `antt check` wrote, using the slow kernel by default, and prints the elaborated form of the transitive closure of `NAME`'s type, so that you can check it against the intended statement. Note that:
- `antt-core` does not read the project file, so any native extensions and axioms that the project uses must be passed to it via `--allow-native-ext` and `--allow-axioms`. See [the reference](docs/core-checker.md).
- We intentionally do not pass `--interfaces` or `--recheck-links` to `antt` above, since doing so pulls in so-called interface files (as used by Rattle's Bazel integration) that act as another sort of cache.

See [the overview](docs/overview.md) for a more detailed description of the trusted base and a comparison with other proof assistants.

[^1]: Pronounced "ant".
[^2]: That said, AnTT does support interactive editing via holes, as one would expect from Agda.
[^3]: For simplicity, `Bag` is not set-truncated here, so it is not quite the type of finite multisets one would expect.
[^4]: Stable would probably work too, since we don't use any nightly features, but we tested AnTT on nightly.
[^5]: For the slow kernel, we have proven that the axiom-free definitions that its rules accept, as translated to Lean, have a model, so that they include no proof of false. The proof does not cover the code around those rules. See [this page](docs/kernel/proved.md) for an exact statement. We have not published the proof itself.
