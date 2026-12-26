- Start date: 2026-12-19
- RFC PR: #149
- Tracking issue: #24

# Summary

A design note for ML accelerators: Google TPU and AWS Trainium and Inferentia. A tensor program is a pure Rattle function over fixed-shape tensors. Its contract says two things: the shapes, and the result as a function over the real numbers, up to a stated error. A new backend turns the tensor subset into [StableHLO](https://openxla.org/stablehlo), which the XLA compilers and the AWS Neuron compiler take as input, so one program runs on TPU, Trainium, GPUs and CPUs. Neither chip's machine instruction set is public, so proofs stop at StableHLO, and the vendor compiler, runtime and chip are listed as trusted in the threat model. This is step 1 of #24: the design. Steps 2 to 4, the StableHLO model, the backend and custom kernels, are sketched as the reviewable path after acceptance. No code is proposed yet.

# Motivation

[ROADMAP.yaml](../ROADMAP.yaml) already lists StableHLO under Research: it reaches "Google TPU and AWS Trainium and Inferentia, through their compilers", the chips' own instruction sets are not public, and the row tracks #24. The same page fixes the assurance level: an accelerator output is A1, where "the backend or host runtime is trusted", and "All of these are A1 at best: the GPU or accelerator compiler is trusted."

None of it is built. Before this note, the only mentions of StableHLO in the tree were those ROADMAP rows, and `tensor` appears only in the Mathlib translation under `antt/mathlib/`. [The RFC process](README.md) says #22, #24 and #26 each start with a design note, so this note is what #24 asks for before any code.

| Who | What they have today | What this would give them |
|---|---|---|
| Someone writing a numerical kernel or a model layer | Python, with shapes checked at run time | A shape mismatch is a compile error, and a layer can carry a contract |
| Someone who needs a result they can trust (a loss, a normalization, a quantizer) | Tests | A proof that the program computes the stated function, up to a stated error |
| The project | An accelerator row in the ROADMAP and nothing else | A target whose proofs land on free CPU runners, since XLA runs on CPU |

The honest limit, stated up front: the proof is about the StableHLO program, not about what the chip does with it. The Soundness section says exactly where it stops.

# Guide-level explanation

## How a tensor program looks today

There is no tensor type. A tensor program is an ordinary pure Rattle function over flat arrays, with the shapes as parameters and the contract in AnTT. The signature below uses today's syntax; the body is a loop, as in the [rattle skill](../skills/rattle/SKILL.md) examples.

```rattle
pub fn matmul(a: &[f32], b: &[f32], rows: usize, inner: usize, cols: usize) -> Vec<f32>
    requires { length a.now ≡ rows * inner }
    requires { length b.now ≡ inner * cols }
    ensures  { length result ≡ rows * cols }
```

The shape part is what a contract can say today. The value part is what this RFC adds: each op gets a contract over the reals, and a program's contract composes them, in the style of the [ray tracer example](../rattle/examples/ray_tracer/README.md), whose `render` proves

```rattle
ensures { result ∈ picture (3 ÷ 100_000) net scene.now }
```

that is, the result is a member of a set of acceptable values computed from an exact specification, not a float-for-float equality.

## What the repo has today for reals and floats

- IEEE 754 reasoning exists in AnTT: `f64` appears in a clause as a `Float` of `RattleIeee.Float`, comparisons and arithmetic have lemmas, and `RattleFloats` gives each value its exact rational value `val` with rounding-error lemmas (`rattle/logic/floats/`, `rattle/logic/semantics/ieee/`, and the Floats section of [skills/rattle/references/lemmas.md](../skills/rattle/references/lemmas.md)).
- Exact reals are used in a proof: the ray tracer's specification is over the reals, and its theorems connect that specification to floating-point implementations with an error budget ([README](../rattle/examples/ray_tracer/README.md)).
- Float arithmetic in Rattle already carries proof obligations, such as "the result isn't NaN" ([GUIDE.md](../rattle/docs/GUIDE.md)), and `MaybeNan` exists for values that may be NaN.

What does not exist: a tensor type or a shape story, a library of tensor ops, accuracy contracts for them, and any StableHLO model or backend. This RFC proposes the minimum stated model for that missing part, below.

## Building and running

The compiler grows a StableHLO target next to the x86 backend. The exact flags are an implementation detail; the output is a StableHLO module, as text and as a portable artifact, the serialized, versioned form StableHLO defines, with published compatibility guarantees. XLA compiles it for CPU, GPU or TPU, and the Neuron SDK's compiler takes it for Trainium and Inferentia, through the paths #24 describes. The build prints its axioms as always (`NAME.verdict.axioms`, [THREAT_MODEL.md](../rattle/docs/THREAT_MODEL.md)); for this target the trust in the vendor stack appears there, as it does for foreign code.

What a user must not expect: bit-identical results across chips. The contract says "within the stated error of the real result", and that is what survives a change of chip or compiler.

# Reference-level explanation

## The tensor subset

The backend accepts a closed set of operations, each with a StableHLO counterpart. All shapes are static; there is no control flow in the first version. Starting set:

| Group | Rattle ops | StableHLO ops |
|---|---|---|
| Elementwise | add, subtract, multiply, divide, negate, max, min, exp, log, tanh, compare, select | `add`, `subtract`, `multiply`, `divide`, `negate`, `maximum`, `minimum`, `exponential`, `log`, `tanh`, `compare`, `select` |
| Shape | reshape, transpose, broadcast, slice, concatenate | `reshape`, `transpose`, `broadcast_in_dim`, `slice`, `concatenate` |
| Contraction | matmul, general dot | `dot_general` |
| Reduction | sum, max over axes | `reduce` |
| Type conversion | between element types | `convert` |

Anything outside the set is a compile error on this target, not a silent fallback. Rattle's own `Simd<T, N>` ([GUIDE.md](../rattle/docs/GUIDE.md)) is not the tensor story: its lanes are fixed-width, while the target's vector width is the compiler's choice. Dynamic shapes, `while` and `if`, collectives and custom calls are out of the first version (Unresolved questions).

## Contracts: shapes, then values

Two layers.

1. **Shapes.** Exact, in the contract, as in the example above. Today that means parameters and `length` equations; whether shapes move into the type is an Unresolved question.
2. **Values.** Each op in the subset gets one contract over the reals, written once in the library's `specs/`, and a program's contract composes them. The proof for a user's function then reduces to arithmetic over the reals and an error budget.

The minimum stated floating point model, the weakest one that can be true on every target:

- Each elementwise op's result is within a stated relative error `u` of the exact real result. `u` is a parameter of the element type (`f32`, `bf16`, `f16`), not a claim of IEEE rounding.
- A reduction or `dot_general` over `n` terms has a bound that holds for any order of summation, worst-case form `n * u / (1 - n * u)` times the sum of absolute values. This matters because the compilers behind these chips are free to choose a summation order, and the StableHLO spec itself leaves the meaning of `dot_general`'s `precision_config` underspecified (its own issue #755), so a contract cannot rest on it.
- Accumulation precision is named in the contract, not assumed. A TPU's matrix unit is documented to take `bf16` inputs, and an accumulator may be wider than the inputs. The emitter sets `precision_config` explicitly, but since the spec underspecifies it, the bound above stays order-independent.

How the repo's existing float lemmas fit: `RattleFloats` proves per-operation IEEE rounding (`add_val`, `div_val` and the rounding lemmas, [lemmas.md](../skills/rattle/references/lemmas.md)). The tensor model is deliberately looser, because vendor compilers reassociate. Where the emitter pins behavior, the tighter lemmas apply; the tensor library states which.

Transcendental functions (`exp`, `log`, `tanh`) get a bound from the vendor's documented accuracy where one exists, and a loose bound with a note where it does not. I have not verified what XLA, the TPU or the Neuron compiler actually promise; see Unresolved questions.

## The StableHLO model: Lean, with an AnTT twin

Step 2 of #24. The shape follows [x86-model/](../x86-model/README.md): a top-level folder with its own Lake build (`lakefile.lean`, `lake-manifest.json`, `lean-toolchain`, `env.sh`, `build_all.sh`), a `lean/` tree that is the source of truth, and an `antt/` tree whose files mirror the Lean ones by name, as [x86-model/x86/antt/README.md](../x86-model/x86/antt/README.md) describes: "To change one, change the Lean file and make the same change here." [ROADMAP.yaml](../ROADMAP.yaml) already uses this vocabulary for the A64 model: "Lean model with an AnTT twin."

- A tensor is a function from an index in the shape to an element; each op in the subset is defined on it.
- The semantics of each op over the reals is the contract above. A second, floating-point semantics adds the error bound.
- The model covers only the closed set, not all of StableHLO's roughly one hundred ops. Growing the set means adding an op, its contract and its tests together.

The specification and the reference interpreter in the OpenXLA repo are the test oracle: for random small programs, the model and the interpreter must agree, up to the stated bound. The interpreter is not a proof. It shows our reading of the spec matches the OpenXLA project's, which is all tests can show; a mismatch is a bug in the model.

The claims follow the x86 model's pattern ([THREAT_MODEL.md](../rattle/docs/THREAT_MODEL.md)): the Lean version is tested, here against the interpreter, and the AnTT twin is assumed equivalent, because nothing checks that the two mean the same. `docs/COVERAGE.md` lists the modeled ops and `docs/CLAIM.md` states the claim and its evidence, as `x86-model/x86/docs/` does.

## The backend

Step 3: one Rattle program, one output, that runs on TPU and Trainium, and on GPUs and CPUs through XLA. A backend after MIR turns the tensor subset into a StableHLO module. It is separate from the x86 backend and does not use its refinement proof. What is proved is a shorter chain:

```
Rattle source -> MIR (as now) -> tensor program (subset) -> StableHLO
     proved against the contracts        emitter is trusted
```

The front end's trust is unchanged: proofs are about MIR, and lowering source to MIR is already trusted ([THREAT_MODEL.md](../rattle/docs/THREAT_MODEL.md)). The emitter is small, it maps each op to its StableHLO op and writes the types, and it starts out trusted. Later work may prove it against the Lean model, once the model has semantics to prove against. The output goes through as text and as a portable artifact, so a build is reproducible and a given module keeps loading as XLA moves on.

## Custom kernels, later

Step 4 of #24, sketch only, its own RFC: Pallas for TPU, lowered through Mosaic, and NKI (Neuron Kernel Interface) for Trainium. These give control of the chip but are tied to one vendor each, and neither has the written spec and reference interpreter that StableHLO has to prove against.

## Testing

- **Free runners.** The model against the reference interpreter, and emitted modules run through XLA's CPU backend, compared to the contract's real-number result within the bound. [ROADMAP.yaml](../ROADMAP.yaml) already notes that no free runner has a GPU, and that the StableHLO reference interpreter is one of the two things, besides CPU Vulkan, that can be tested in CI.
- **Chips.** TPU and Trainium time is paid, so real-chip runs come from contributors who have access. A PR that claims a chip run says what it ran: hardware, compiler version, program, and what it measured. #24 asks for exactly this ("say what you ran in the PR"), and the PR template's "How it was checked" section is where it goes.

## Plan in reviewable steps

1. This RFC accepted.
2. The tensor subset library: types, ops, shape contracts and the real-number contracts, no backend. Runs on x86 Linux like any crate.
3. The StableHLO model in Lean and AnTT, with interpreter-based tests, in its own top-level folder.
4. The emitter and the StableHLO target, run on CPU through XLA.
5. A first end-to-end proof: a small layer like `matmul` above, emitted, compiled, run on CPU, within the bound.
6. Runs on TPU and Trainium by contributors with access, reported in the PR.
7. Custom kernels later, in a separate RFC.

# Soundness and the trusted base

Nothing here changes AnTT or its kernel; AnTT's trusted base ([antt/README.md](../antt/README.md)) is untouched. The new trusted items, which [THREAT_MODEL.md](../rattle/docs/THREAT_MODEL.md) must list in the PR that adds the backend:

- **The emitter**, until it is proved against the Lean model.
- **Our reading of the StableHLO spec.** The Lean model is our reading, tested against the reference interpreter. A wrong reading verifies the wrong program.
- **The vendor compilers and runtimes**: XLA, the Neuron compiler, the runtime and the drivers. They may reassociate, fuse, choose precisions and have bugs.
- **The chip**, and its stated numerical behavior, such as `bf16` accumulation. The bound is only as good as the accuracy a vendor documents.
- **The host program** that loads the module and moves the data.

Why this cannot make a false proof pass: the proof is about the Rattle function against its contract, and it does not depend on the backend. The backend can only make the running program differ from the proved one, and every such difference is one of the items above. So a claim for this target must read "the StableHLO program computes the contract", never "the chip does". Timing and side channels are not covered.

Two traps, so reviewers can check them:

- A real-number contract with no error bound would be false on any chip. Every value contract must carry the bound, and the model has no exact-equality rule for floats.
- A bound that assumes a summation order is unsound here. The reduction bound above is for any order, on purpose.

This target is A1 at best, in [ROADMAP.yaml](../ROADMAP.yaml)'s terms. The implementation PRs update the threat model in the same PR that adds the backend, per the Soundness rule in [CONTRIBUTING.yaml](../CONTRIBUTING.yaml).

# Drawbacks

- A second backend, a second model to carry in both Lean and AnTT, and a looser float story are real maintenance.
- The proof stops at a layer that vendors change under us. StableHLO's compatibility guarantees cover the serialized form, not the compilers' behavior.
- Worst-case error bounds for any summation order are loose. Users who need tight accuracy claims about a model won't get them here.
- Almost none of it can be tested on a real chip in CI.
- Most ML code is Python. Without #26, users move tensors in and out themselves.

# Alternatives

- **Do nothing.** Call JAX or PyTorch/XLA from Python and prove only the Rattle side of the boundary (#26). It works today and proves nothing about the tensor code itself.
- **Target a vendor layer below StableHLO.** #24 states that neither chip's instruction set is public, so there is nothing lower to prove against for these chips.
- **Generate Pallas or NKI kernels first.** Control of the chip, but tied to one vendor each, and no written spec to prove against. They come after the shared layer.
- **Target plain MLIR or `linalg` instead.** Broader reach, but not into these two chips' compilers, which take StableHLO or HLO (#24).
- **Model floats exactly, IEEE, fixed order.** Simple to state, but false on compilers that reassociate, and the spec itself underspecifies `precision_config`.

# Prior art

| Project | Takeaway |
|---|---|
| StableHLO and the OpenXLA reference interpreter | The input format, a written spec, and a test oracle in one repo |
| XLA HLO, Mosaic, Pallas, NKI, JAX, PyTorch/XLA (#24) | How programs reach these chips today, and which layers are open |
| The ray tracer, in this repo | A real-number specification refined by float implementations with an error budget |
| Flocq, Gappa | Rounding-error analysis carried through proofs |
| CompCert | A small trusted phase first, proved against later |
| Dex, Futhark | Typed arrays with shape checking as a language feature |

# Unresolved questions

- **How tight the float model should be.** Is the any-summation-order bound too loose to be useful for real layers? Should there be an opt-in tighter model, for a fixed order, valid only when the emitter pins the order?
- **Transcendental accuracy.** What do XLA on CPU, the TPU and the Neuron compiler actually promise for `exp`, `log` and `tanh`? The spec says `tanh` on floats is IEEE-754 `tanh`, but I have not verified what the shipped compilers do. If a vendor doesn't document it, do we measure it, or leave those ops out of the first set?
- **Shape syntax.** Parameters and `length` equations as above, or shapes in the type? I found no use of const-generic type parameters in the tree, so a type-level shape story needs language design of its own.
- **Dynamic shapes and control flow.** Out of the first version. StableHLO has dynamic dimensions and `while`; do loop contracts need a separate RFC?
- **Autodiff.** Out of scope here. Separate RFC, or never?
- **Where the code lives.** Like the UI library (RFC 0058), a fork-owned top-level folder is safer than `rattle/library/`, which is upstream's and part of the trusted base. Proposed: `tensor/` for the library and `stablehlo-model/` for the model, to be confirmed in review.
- **Which StableHLO version to pin**, and how to track the compatibility window.

# Revisions

- 2026-12-19: first draft.
