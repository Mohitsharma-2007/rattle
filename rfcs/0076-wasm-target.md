- Start date: 2026-12-19
- RFC PR: #76
- Tracking issue: #20

# Summary

WebAssembly (wasm32, with WASI) as a Rattle target, so proved code can run in browsers and wasm runtimes. On the roadmap's assurance scale this is A2 (ROADMAP.yaml): the module's behavior is proved against a wasm model, and calls into the host are stated assumptions. This RFC covers the pieces tracking issue #20 lists: a wasm model in Lean with an AnTT twin, tested against the official spec test suite; a WASI model in which each imported function is an assumption; the 32-bit pointer work and its relation to #1 stage S1; a new code generator, because wasm has structured control flow and a stack machine rather than registers; and single-threaded programs first, with wasm threads named as out of scope.

# Motivation

Rattle builds for x86-64 Linux only. `rattle/docs/REFERENCE.md` says of the `#![targets(...)]` attribute: "That is the only target so far." The README's open questions repeat it: "We currently only support x86-64 Linux with no glibc." Proved code therefore cannot reach a browser or a wasm runtime at all.

Two things make wasm the right next target:

- **It is blocked on elsewhere.** The front-end RFC is explicit: its `ui-web` layer "Needs browser wasm (#20)" (`rfcs/0058-front-end.md`). Without this target, that layer cannot land.
- **The model work starts from a spec, not from observed hardware.** The x86 model was written against the Intel and AMD reference manuals and validated by red-teaming and fuzzing on real machines (`x86-model/README.md`). Wasm has a formal specification, mechanized versions of it (WasmCert in Isabelle and Coq, and the SpecTec spec), and an official conformance test suite. A wasm model can be tested against that suite from the first commit.

The roadmap already places it: "WebAssembly + WASI | A2. Formal spec, no weak memory single-threaded, testable on free runners" (#20), and it says the processor models "live in their own folders and can start now, in parallel with S1" (ROADMAP.yaml, "How the platform work fits together").

# Guide-level explanation

A crate would target wasm the way it targets x86-64 today, and the build would produce a `.wasm` module (the roadmap's packaging row already lists "wasm modules") instead of an ELF executable.

| | Today (x86-64 Linux) | With this target |
|---|---|---|
| Crate attribute | `#![targets("x86_64-linux")]` | `#![targets("wasm32-wasi")]` (name proposed; see Unresolved questions) |
| OS interface | Linux system calls, modeled in `x86-model/x86-user` | WASI imports, each an assumption in the WASI model |
| Output | ELF executable | `.wasm` module |
| Runs on | x86-64 Linux | wasm runtimes; browsers through an embedder |
| Threads | yes | no, single-threaded first |
| Assurance | A3: output bytes against the processor and kernel models | A2: output bytes against the wasm model; host calls are assumptions |

As it would look once this is done, a proved program is ordinary Rattle with a wasm target listed. The target name is a proposal; the attribute syntax is the one in `rattle/docs/REFERENCE.md`.

```rattle
#![targets("wasm32-wasi")]

#[total]
pub fn double(x: u32) -> u32
    ensures { result ≡ x + x }
{
    x * 2
}
```

A program that needs the host imports WASI functions the way it imports any foreign function today: an `unsafe extern` block (`rattle/compiler/backend/abi/ffi/README.md`), whose contract becomes an axiom that a verified build prints (`rattle/docs/THREAT_MODEL.md`, "With foreign code"). The exact spelling of a WASI import, and whether it stays on the foreign-code path or gets one of its own, is part of the WASI model work.

Running the result: a wasm runtime such as wasmtime runs the module directly. A browser runs the same core wasm, but a browser has no WASI; its imports are served by the embedder, which is the JS-glue layer the front-end RFC describes. That layer's trust is outside this target.

# Reference-level explanation

## Where the pieces live

`x86-model/` shows the shape a model takes here: one folder per layer, each with a Lean version and an AnTT twin of the same files and names.

| Folder | Contents | x86 counterpart |
|---|---|---|
| `wasm-model/wasm` | The machine: binary format, validation, instantiation, small-step semantics for the wasm32 subset the generator emits (`lean`, `antt`) | `x86-model/x86` |
| `wasm-model/wasi` | The imports a program makes, each an assumption; the interface programs are proved against (`lean`, `antt`) | `x86-model/x86-user` |
| `wasm-model/wasm-run` | Runs modules on the semantics; hosts the spec test suite (`lean`) | `x86-model/x86-run` |
| `wasm-model/wasm-examples` | Example programs and demos (scripts) | `x86-model/x86-examples` |

Folder names are proposals; the shape is what matters.

## The wasm model

The model covers the wasm32 subset the code generator emits: decoding, validation, instantiation and the small-step execution rules, single-threaded (no shared memory). Its address space is 32-bit, which matches the `Target` record's `address_space` at `bits32`: `rattle/logic/semantics/language/src/Target.antt` defines it as `256 ^ word_bytes`, so 2^32.

It is written in Lean with an AnTT twin, following `x86-model/`'s split. The Lean version is the executable semantics that gets tested; the AnTT version is what Rattle's proofs cite. The repo's existing posture carries over: the threat model says of x86 and Linux that "We test its Lean version and assume that the AnTT version is equivalent" (`rattle/docs/THREAT_MODEL.md`). Whether the wasm twin stays assumed-equivalent or earns a proof is an Unresolved question.

Testing is against the official spec test suite (`WebAssembly/testsuite`), which is the part of this work the x86 model never had. Only the tests for features the model covers apply: the core wasm32 subset the generator emits, single-threaded. A test that uses a proposal or feature outside that subset is listed as skipped in `COVERAGE.md` with its reason, never counted as passed. Tests that expect a module to be rejected (`assert_invalid`, `assert_malformed`) apply in full, since decoding and validation are in the model; a model that accepts such a module fails the test. Generated modules can also be run on real engines and compared against the model, the way `x86-model/` is validated against real hardware. The model's claims get a `CLAIM.md` in the style of `x86-model/x86/docs/CLAIM.md`: what the model says, and what it assumes. Gaps get a `COVERAGE.md`, as `x86-model/x86/docs/COVERAGE.md` does.

## The WASI model

The WASI model takes the place of the Linux model. `x86-model/x86-user/README.md` states the shape: the operating system "supplies an `Interface` and a `Kernel` for it", "Programs are proved against it, and an operating system has to be shown separately to match it. Nothing here proves that of any system." The WASI model is the same kind of interface: a module imports WASI functions, the model states what each import does, programs are proved against those statements, and a runtime has to be shown separately to match the model.

`rattle/docs/THREAT_MODEL.md` states the machine assumptions the same way: "We assume an x86-64-v3 processor that our model covers and a kernel that behaves as Linux 6.18 intends. Nothing checks these assumptions at run time", then lists the main ones. Restated for WASI, the shape is: we assume a wasm32 module the model covers and a host that provides the imported WASI functions as the model states. Nothing checks these at run time. The main ones, adapted from the Linux list:

- The runtime implements each imported function as the model says. An import may read or modify only the memory and resources its contract allows, and there is no host access to the instance that the model does not state.
- Standard input, output and error are available as the model says, the analog of "File descriptors 0, 1 and 2 are open at startup".
- The host may limit resources, and may refuse or delay a call; a WASI call may block or fail as the model allows.
- The host may stop the module at any time (a browser closing, a timeout), the analog of signals.

The exact list belongs in `THREAT_MODEL.md` when the target lands. Each import's contract is an axiom in the sense the threat model already uses for foreign code, so a verified build prints them and one false axiom voids the guarantees, visibly.

The first target is WASI Preview 1 (`wasi_snapshot_preview1`): a core module importing a flat C-ABI list, which has the widest runtime support and needs nothing beyond the core wasm model. Preview 2 (WASI 0.2, component-model WIT interfaces such as `wasi:cli`, `wasi:io`, `wasi:filesystem`) needs a model of the component model as well, so it is a later step (Unresolved questions).

## 32-bit pointers and stage S1

The logic layer already carries pointer width. `rattle/logic/semantics/language/src/Target.antt` defines `PointerSize` with `bits32` and `bits64`, and the `Target` record has a `pointer_size` field; `rattle/compiler/proving/statements/README.md` says "Every contract and goal takes a `ThisTarget` as an instance, so a proof can't assume which it is", and the prelude's `usize_bits` is 32 or 64 per target.

What is missing is on the build side. The only target a crate can list is `x86_64-linux` (`rattle/docs/REFERENCE.md`), and the prover hardcodes it: `for_the_build` in `rattle/compiler/proving/prover/src/target.rt` cites `RattleLanguage.Target.x86_64`, and the file notes "Every target that a crate can list so far has 64 bits, and the link checks that." So Rattle assumes 64-bit at build time today, even though the semantics is parameterized.

That build-side work is #1 stage S1, which ROADMAP.yaml states as "Name the target end to end", with the acceptance criteria "x86 output byte-identical; old theorem equals new". A wasm32 target needs S1 so a named 32-bit target can be listed, carried through the prover and the backend, and checked for 32-bit MIR types and layouts (`backend/abi/`'s tables are written for x86-64 today).

What can proceed without S1: the wasm model and the WASI model live in their own folders and start now (ROADMAP.yaml says so for the processor models generally, and issue #20 says so for wasm). The code generator can also be written against a fixed wasm32 assumption. Only the end-to-end target naming waits on S1.

Note also what does not carry: a function with a word over 32 bits, or a 64-bit atomic, "is proved only for 64-bit targets", and `core` is such a crate (`rattle/compiler/proving/derivation/README.md`). Library support on wasm32 is real work beyond the target itself.

## The backend: a new code generator, not a port

Today "A preset chooses its passes and its code generator" (`rattle/compiler/backend/README.md`): dev uses `codegen/quick/`, "which gives values registers"; O3 uses `codegen/optimizing/`, "through two more IRs"; `codegen/baseline/` compiles in one pass. `backend/x86/` holds "x86-64's instructions, their bytes and the assembler".

What carries over:

- MIR and the MIR passes (`passes/` is "The passes over MIR, with the theory that they share"), and the proving pipeline, since contracts and goals are about MIR.
- The front end: source to MIR is target-independent, and the roadmap notes "The step from source to MIR is trusted at every level" (ROADMAP.yaml). The MIR semantics already anticipates wasm: its vector table has a wasm column, and says "no backend targets these" (`rattle/logic/semantics/README.md`).

What is new:

- **A code generator for wasm.** Wasm has structured control flow (`block`, `loop`, `if`, with `br`, `br_if`, `br_table`) and an operand stack; there are no registers, no flags and no free jumps. MIR's branches and loops have to be rebuilt as structured wasm, and the generator's problem is stack discipline rather than register allocation, since wasm locals are not a fixed register set. A dev-style generator (one walk, like `codegen/quick/`) comes first; an optimizing one can follow. Whether the structured-control pass is proved or checked by a proved validator is an Unresolved question.
- **A wasm instruction and encoding layer** in the shape of `backend/x86/`: instructions, the binary format, LEB128.
- **Packaging.** A `.wasm` module replaces the ELF executable; `object/`, `link/` and the runtime's startup need a wasm form. Linear memory comes from the host and the stack lives in it, so the runtime's stack setup and its overflow behavior need restating (see Unresolved questions).
- **The refinement theorem.** `backend/refinement/README.md` defines `IsCompiledFrom`, which carries contracts "down to a process on our model of x86-64 and Linux". A wasm generator needs the analogous theorem against the wasm model, with the WASI imports as assumptions.

End-to-end runs can start with unproved builds, as on x86 today (`backend/README.md`: with `proved = False` a crate is compiled at a time and no theorem covers it), so the pipeline can be exercised before the theorem lands.

## Threads

Single-threaded first. The `Target` record already has `has_threads` and `has_thread_locals` (`rattle/logic/semantics/language/src/Target.antt`); the wasm target sets both false at first, which turns off `spawn`, `wait` and `wake`. Wasm threads, which add shared memory across instances, have their own memory model and are out of scope for this RFC; a later RFC can add them. The roadmap turns threads off on the weak-memory targets until #1 stage S6 lands; for wasm the issue gives a different reason: the memory model, not weakness.

## Plan in reviewable steps

1. `wasm-model/wasm`: the wasm32 core subset in Lean — decoding, validation, instantiation, small-step execution — run against the official spec test suite. Independent of #1; starts now.
2. The AnTT twin of the same files and names, with the x86-model split. The Lean version is the tested one.
3. `wasm-model/wasi`: the imports' contracts and the environment assumptions, in the shape above. Settles the preview 1 vs preview 2 question first.
4. Stage S1 work: a wasm32 target listable in `#![targets(...)]` and carried end to end, pointer width included. Waits on #1 stage S1.
5. The code generator: wasm encoding and structured-control-flow lowering, dev-style first. Generated modules run on real runtimes (wasmtime, a browser) and are compared against the model, the analog of how `x86-model/` is validated.
6. The refinement theorem for the wasm generator against the wasm model and the WASI assumptions, and the `THREAT_MODEL.md` update in the same PRs.
7. Examples: a proved program running in a browser and on a wasm runtime, in the style of `x86-model/x86-examples` and the `site/` demo RFC 0058 asks for.

Steps 1–3 and the design of step 5 do not wait on anything. Step 4 waits on S1; steps 5–7 integrate through it, though the generator itself can be built against a fixed wasm32 assumption.

# Soundness and the trusted base

Nothing here changes AnTT or its kernel; AnTT's trusted base (antt/README.md, "Trusted base": the fast kernel, the slow kernel checked with Aeneas, the linked crates and the toolchain) is untouched.

What becomes trusted, to be listed in `rattle/docs/THREAT_MODEL.md` in the PRs that add them:

| Trusted | Why |
|---|---|
| The wasm model, and the statement of the wasm refinement theorem | Same role as the x86 and Linux models. Tested against the spec suite and real engines, not proved against either |
| The WASI model's assumptions | Each import's contract is an axiom, printed by a verified build as foreign-code contracts are |
| The host runtime | It implements the imports. Nothing proves a runtime matches the model, exactly as `x86-model/x86-user/README.md` says of Linux |
| The embedder, in a browser | It serves the imports and calls the exports; a call that breaks a contract voids the guarantee for it |
| The `.wasm` file between build and engine | Nothing in the proof checks it |

What stops being trusted: nothing. The x86 and Linux models stay trusted for x86 builds; a wasm build's theorem is stated against the wasm model instead, since `IsCompiledFrom` is per-target.

Why a false proof cannot pass: proofs are checked by AnTT's kernel, which is unchanged. A target adds assumptions, not proof rules. A wrong WASI assumption voids every guarantee the way a wrong foreign contract does today, and shows up in the printed axioms. A wrong wasm model can only make a true theorem about the wrong machine, the same risk already accepted for x86.

The A2 boundary holds: a wasm build's proof says the module does what its MIR says and asks the host only what its contracts allow. It says nothing about what the host does with correct requests — the roadmap's A2 row, "calls into the OS are stated assumptions". Because `wasm-model/` joins the trusted base, CODEOWNERS and the `trusted-base` check in CONTRIBUTING.yaml must cover it. `THREAT_MODEL.md` is updated in the implementing PRs, as the template requires.

# Drawbacks

- A new model, code generator and packaging path to maintain, and wasm keeps moving through proposals, so the model covers a subset and must pin it, as `x86-model/x86/docs/COVERAGE.md` does for x86.
- A2 is less than x86's A3: the host is an assumption, so proofs stop at the module's edge.
- 32-bit pointers shrink the address space to 2^32, and code proved only for 64-bit targets does not carry (`core` is such a crate, per `rattle/compiler/proving/derivation/README.md`). Library support on wasm32 is work of its own.
- Single-threaded only at first.
- "Run in browsers" eventually needs a trusted embedder serving the imports (the front-end RFC's JS glue); that trust is real, though it belongs to that layer, not to this target.

# Alternatives

- **Do nothing.** Rattle stays x86-64 Linux only; `ui-web` in the front-end RFC stays blocked; proved code cannot reach browsers or wasm runtimes.
- **A64 Linux first.** ROADMAP.yaml leaves the order open: "Which second target comes first, wasm32 or A64, is open for an RFC." A64 aims at A3 through #1's stages and can reuse the Linux model. Wasm aims at A2, but starts from a formal spec with a conformance suite, reaches browsers, and is independent of #1 apart from stage S1. This RFC takes the wasm-first position for those reasons. If maintainers pick A64 first, the wasm model can still proceed in parallel, since the roadmap says the processor models can start now either way.
- **Compile through an existing toolchain** (C, LLVM, Emscripten). It reaches wasm runtimes but drops the proofs at the language boundary, and Emscripten's default path bundles musl and a JS runtime. Rattle programs are libc-free (README.md: "no glibc"), so a Rattle module imports only what it declares.

# Prior art

| Project | Takeaway |
|---|---|
| WebAssembly formal specification (`WebAssembly/spec`) | The language has formal syntax, validation and operational semantics. Conrad Watt's Isabelle/HOL mechanization, written while the spec was a draft, found bugs that were fixed before Wasm 1.0 published in 2019. The model starts from this spec. |
| WasmCert-Isabelle, WasmCert-Coq | Mechanized Wasm 1.0 semantics with type soundness proofs (FM 2021), in Isabelle/HOL and Coq. References for structure; different provers than here. |
| Wasm SpecTec | A DSL and toolchain generating the spec, a reference interpreter and prover definitions (Coq, Isabelle) from one source; the Wasm Community Group adopted it for authoring future spec editions in 2025. Worth tracking as the spec's source of truth. |
| Official spec test suite (`WebAssembly/testsuite`) | The conformance harness for the Lean model. The x86 model has no equivalent and is validated by red-teaming and fuzzing instead. |
| WASI specification | Preview 1 is a flat C-ABI import list; preview 2 (WASI 0.2) is component-model WIT interfaces (`wasi:cli`, `wasi:io`, `wasi:filesystem`, and others). The model states each import it covers. |
| Emscripten | Shows a wasm module can be built without a bundled libc or JS runtime (standalone builds). Rattle is libc-free, so it imports only what it declares; Emscripten is a contrast, not a model. |

# Unresolved questions

- **When Preview 2**: Preview 1 core-module imports come first. Preview 2 needs a model of the component model; when does that step start, and does Preview 1 stay supported after it?
- **The target's name**: `wasm32-wasi`? The repo's only name today is `x86_64-linux`.
- **Feature scope**: which proposals beyond the core (SIMD, tail calls, GC, memory64) the model and generator cover. Single-threaded means no shared memory either way. The MIR vector table's wasm column (`rattle/logic/semantics/README.md`) is the place SIMD would land.
- **WASI imports on the foreign-code path** (`unsafe extern`, contract per import as an axiom), or a dedicated import mechanism? A new form needs a front-end change.
- **Two stacks**: wasm has two. The execution stack (call frames, locals, operand values) is managed by the engine outside linear memory and is part of the model's semantic state; an engine may trap on exhausting it at any call, as the x86 theorem allows a stack overflow at any call. The shadow stack is the compiler's own, in linear memory, for values whose address is taken; overflowing it must be caught by an explicit bound check the generator emits (or the out-of-bounds trap at the memory's end), never by silently writing over other data. What the refinement theorem states for each needs settling.
- **Structured control flow**: prove the lowering pass, or check each module with a proved validator?
- **Browser serving**: core wasm runs in browsers but WASI is not there. Is the embedder that serves imports part of this target, or of the front-end RFC's `ui-web`?
- **The AnTT twin**: assumed equivalent to the Lean model, as for x86 today, or proved?

# Revisions

- 2026-12-19: first draft.
- 2026-12-20: which spec tests apply, WASI Preview 1 first, import memory access by contract, the two stacks separated (review notes on #76).
- 2026-12-24: `usize` stays 64 bits wide in memory on wasm32, so the library and its proofs keep their layouts. The emitter then has three conditions (review on #20). An access checks its effective address and its range without overflow before it narrows the address to 32 bits, so an address that doesn't fit stops the program and never wraps. An exclusive end of exactly 2^32 is valid when the memory has its greatest size. And this layout is a temporary one of the emitter's own: it is not the ABI of WASI Preview 1, whose pointers and sizes have 32 bits, so each call of a WASI function converts them.
