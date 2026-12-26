- Start date: 2026-12-19
- RFC PR: #74
- Tracking issue: #22

# Summary

A design note for GPU compute from Rattle: how a kernel and its launch are written, what the contract of a kernel says, and what a proof can and cannot cover. GPU compute is the most research-heavy row of the roadmap, and #22 asks every PR that touches it to say so; this note says so. Rattle works with CUDA, not as a clone of it: it emits PTX that NVIDIA's own driver loads, takes CUDA device pointers and streams, calls NVIDIA libraries (cuBLAS, cuDNN, NCCL) through FFI with stated contracts, and runs inside CUDA programs and PyTorch on CUDA (#26). It does not reimplement the CUDA API, runtime or libraries, and does not run CUDA binaries on other vendors' chips. The same goes for ROCm and HIP. No code lands with this note. It is step 1 of the issue's order; steps 2 and 3 appear here only as the reviewable path after acceptance.

# Motivation

GPUs are where much numeric and machine-learning code runs, and the bugs that matter there are the ones a proof settles: two threads writing one cell, an index one past the end, a barrier that not every thread reaches. Rattle already proves concurrent CPU code. The counter and fork-join test programs carry proofs (rattle/tests/programs/counter, rattle/tests/programs/forks), and the threat model claims a verified program "has no undefined behavior, for any input and any thread schedule" (rattle/docs/THREAT_MODEL.md).

It has nothing for a GPU. The only target is x86_64-linux (rattle/docs/REFERENCE.md), and rattle/library and rattle/compiler hold no kernel, device or launch constructs. The roadmap lists PTX, SPIR-V and AMD HIP/ROCm under Research, all at assurance level A1: "All of these are A1 at best: the GPU or accelerator compiler is trusted" (ROADMAP.yaml). This note stays at that level. It does not try to prove the vendor's compiler or driver.

Who it helps: anyone who wants proved code on a GPU, and the Python and PyTorch row (#26), which needs custom operators that run on CUDA. What cannot be done today: all of it. There is no target, no kernel syntax, and no model of a GPU memory model to prove against.

# Guide-level explanation

A kernel, as it would look once this is done. Rattle has no kernel syntax today; every name below that is not a contract clause (`requires`, `ensures`), an attribute, or an `unsafe extern` block is proposed.

```rattle
// Proposed. A kernel is an ordinary function, marked so the backend
// emits it with the device's kernel ABI. The device-memory operations
// and the launch below are proposals, not existing syntax.
#[kernel]
// A DeviceSlice carries its length, so the bounds claim is stated
// against the buffers themselves.
fn vector_add(a: DeviceSlice<f32>, b: DeviceSlice<f32>, out: DeviceSlice<f32>,
              n: u32)
    requires { n ≤ len(a) ∧ n ≤ len(b) ∧ n ≤ len(out) }
    ensures  { (i : ℕ) → i < n → out[i] ≡ a[i] + b[i] }
{
    let i = gpu::thread_index();
    if i < n { out[i] = a[i] + b[i]; }
}

// The host side is ordinary Rattle on the CPU. The launch is a library
// call over the driver API, reached through FFI with a stated contract.
fn run(stream: cuda::Stream, n: u32, a: DeviceSlice<f32>, b: DeviceSlice<f32>,
       out: DeviceSlice<f32>) {
    // Ceiling division without overflow: n + 255 can pass u32::MAX.
    let blocks = n / 256 + (if n % 256 = 0 { 0 } else { 1 });
    // Grid dimensions, block dimensions, the stream, then the arguments.
    cuda::launch(vector_add, (blocks, 1, 1), (256, 1, 1), stream,
                 (a, b, out, n));
}
```

The contract carries three claims. Every index is in bounds, for every thread in the grid. No two threads touch one cell unless a barrier or a scoped atomic orders them. The output buffer is what `ensures` says. The second claim is not a clause in Rattle today; how it is stated is open (Unresolved questions).

| CUDA idea | Rattle version |
|---|---|
| A `__global__` kernel | An ordinary `fn` with a contract, marked so the backend gives it the kernel ABI |
| `threadIdx`, `blockIdx` | A thread-index built-in, plus the grid and block dimensions from the launch |
| `cudaLaunchKernel` | A library call in a `gpu` crate, over the driver API through FFI |
| Device pointers and streams | Opaque handles passed through FFI; each call's contract is an axiom |
| cuBLAS, cuDNN, NCCL | Called through FFI with stated contracts; not reimplemented |

# Reference-level explanation

## What exists today

- Threads. `std::thread` with `join`, `spawn`, `JoinHandle` and `Scope`; `Mutex<T, Leveled>`; atomics with `Ordering` (rattle/docs/GUIDE.md, "Threads"; rattle/tests/programs/counter/src/counters.rt). These proofs are against an x86-TSO model (README.md, Acknowledgments).
- Contracts. `requires` and `ensures` clauses. Indexing and arithmetic are proof goals; nothing is checked at run time (skills/rattle/SKILL.md, "Rust habits that fail").
- FFI. `unsafe extern "C"` blocks with contracts (rattle/tests/programs/assuming/src/main.rt). Each foreign contract becomes an axiom, and one false axiom voids every guarantee (rattle/docs/THREAT_MODEL.md, "With foreign code").
- Lanes. `Simd<T, N>` contracts see the list of lanes and say what happens in one lane (rattle/docs/REFERENCE.md, "Vectors"), a precedent for lane-parallel contracts.
- Not present. No GPU target or kernel syntax exists: a search of rattle/library, rattle/compiler and the tests for gpu, cuda, ptx, spir-v, vulkan, warp and thread indices finds nothing. The only "launch" in the tree is the runtime's startup code (rattle/compiler/backend/runtime/src/launch.rt). The only target is x86_64-linux (rattle/docs/REFERENCE.md).

## Kernel and launch

A kernel is an ordinary function with a contract, marked so the backend emits it with the device's kernel ABI. This is the design rustc's nvptx64-nvidia-cuda target uses: kernels as ordinary functions, a backend from MIR (issue #22). The proof stays against MIR; the emission is trusted.

Inside a kernel: no heap, no unwinding panics, no IO. These are the restrictions Rust-CUDA works under (issue #22). Rattle's `#[total]` already rules out panics; a kernel would be total by construction. How the subset is enforced is an implementation detail.

The launch takes grid dimensions, block dimensions, a stream, the kernel, and its arguments. It is a host-side library function in a `gpu` crate that wraps the driver API through `unsafe extern "C"` with a stated contract. The stream is an opaque handle; ordering between launches follows the stream's FFI contract, which is an axiom. The exact kernel ABI (parameter layout, how thread indices reach the kernel) is settled in step 3, not here.

## What the contract says

The issue guesses data-race freedom between threads plus a functional result. Developed:

1. Bounds. Rattle has no run-time bounds checks; `[i]` and friends are proof goals (skills/rattle/SKILL.md). A kernel's contract must say that every indexed access is inside its buffer, for every thread in the grid. That is a universal statement over thread indices, not a check that runs.
2. Race freedom. No two threads access one location with at least one write, unless the access is ordered by a barrier or a scoped atomic. This is the property GPUVerify checks (Betts et al., OOPSLA 2012). It is not a Rattle clause today.
3. Functional result. An `ensures` on the output buffer, as for any function.
4. Memory model. The proof is against a model of PTX or SPIR-V, not x86-TSO. Rattle's thread results assume x86-TSO; "ARM, RISC-V and GPUs are weaker than x86" (ROADMAP.yaml), and PTX's scoped model was formalized by Lustig et al. (ASPLOS 2019). So ordering must be stated in the kernel itself, through barriers and scoped atomics, and the model must exist before race freedom can be proved.

## Host and device split

The host side is Rattle code on the CPU: allocate device memory, build launch parameters, call the driver through FFI. Each such call's contract becomes an axiom (rattle/docs/THREAT_MODEL.md), so the host proof says nothing about what the driver does beyond the contract. The device side is the kernel, proved against the ISA model. The boundary between them is the FFI axiom. Today a program that calls a foreign function takes its contract as an axiom and no theorem covers the resulting executable (rattle/docs/REFERENCE.md); the GPU host side inherits that limitation until the open FFI question (README.md) improves.

## Backends

| Backend | Output | Notes |
|---|---|---|
| NVIDIA | PTX, loaded through the CUDA driver API | PTX has a published, formalized memory model (Lustig et al., ASPLOS 2019), a good base for proofs |
| AMD | AMDGPU code objects, loaded through ROCm / HIP | The ISA is publicly documented; LLVM's AMDGPU backend is open source |
| Vulkan compute | SPIR-V | Open standard, runs on NVIDIA, AMD, Intel, Qualcomm, Arm Mali and (via MoltenVK) Apple |
| OpenCL / SYCL | SPIR-V or OpenCL C | Open standards; SYCL is the closest open counterpart to CUDA's single-source style |
| Apple | Metal (AIR) | Apple silicon Macs, iPhone and iPad |

## What a proof can cover

| Layer | Status |
|---|---|
| Kernel code against a model of the virtual ISA (PTX, SPIR-V) and its memory model | The goal |
| The vendor's compiler from PTX / SPIR-V to machine code, the driver and the firmware | Trusted, and stated as such in the threat model |
| Host side: launching kernels, copying memory | Rattle code on the CPU, calling the runtime API through FFI with stated contracts |

## Plan in reviewable steps

The issue's order, with the hardware each step needs. Steps 2 and 3 are sketched here only as the reviewable path after acceptance.

1. This design note. No hardware. This PR.
2. A PTX model in Lean with an AnTT twin, tested against real GPUs; a SPIR-V model follows it. PTX comes first because its memory model is already formalized and CUDA is where the users are. Writing and checking the model needs no GPU: Lean and AnTT run on a CPU, as the x86 model does (x86-model/; ROADMAP.yaml's A64 row plans a "Lean model with an AnTT twin"). Testing against real GPUs needs hardware no free CI runner has, since "no free runner has a GPU" (ROADMAP.yaml). Contributors with a GPU run it; CPU Vulkan (lavapipe) can exercise a SPIR-V path in CI without one.
3. One backend end to end, a proved vector add, then the others. Hardware per backend: an NVIDIA GPU for PTX, an AMD GPU for ROCm, any Vulkan device or lavapipe for SPIR-V, Apple silicon for Metal. Who can run it: whoever owns the hardware. CI covers only lavapipe today.

# Soundness and the trusted base

Nothing here changes AnTT or its kernel. The checker's trusted base is unchanged (antt/README.md, "Trusted base"). A GPU backend adds trusted code and new assumptions, and the threat model (rattle/docs/THREAT_MODEL.md) must list them in the PRs that implement this.

Becomes trusted:

- The PTX or SPIR-V emitter. At A1 the backend or host runtime is trusted (ROADMAP.yaml); the emitter is new backend code, reviewed but not proved.
- The vendor's compiler from PTX or SPIR-V to machine code, the driver, the firmware and the hardware. A GPU that violates its own memory model, or a driver that miscompiles, breaks the claim. This is stated, not fixed.
- Each FFI contract for driver and library calls. One false axiom voids every guarantee (rattle/docs/THREAT_MODEL.md, "With foreign code").
- The virtual-ISA model itself. It is a hand-written reading of a vendor document; a mistake in it can make a false statement provable. It must stay small, be reviewed like the other trusted definitions, and be tested against real hardware in step 2.

Why a false proof cannot pass: AnTT still checks every proof term against the same kernel, and the model is stated as definitions the checker sees, like the x86 model's Lean twin. The risk is a wrong model or a false FFI axiom, not a broken checker. The claim stays at "the kernel meets its contract under the model, if the trusted parts are correct."

# Drawbacks

- The most research-heavy row, with no CI hardware. Progress depends on contributors' own GPUs, or on lavapipe for SPIR-V.
- The model is a large hand-written spec of a vendor document that the vendor keeps revising across PTX versions.
- A1 only. The vendor compiler, driver and firmware are trusted, so a GPU bug or a driver miscompile breaks the claim.
- The first proved subset, a vector add, is far from the GPU code that matters: tensor cores, warp shuffles, fast math. None of that is in reach at first.
- Several vendors multiply both the trusted base and the modeling work.

# Alternatives

- Do nothing. Kernels stay in CUDA C++, HIP or SYCL and are called from proved Rattle by FFI. This works today and is the honest baseline. The kernel itself stays unproved, so races and bounds bugs stay with the user.
- SPIR-V first instead of PTX. It is vendor-neutral and testable in CI through lavapipe (ROADMAP.yaml). But CUDA is where most users and tools are, and PTX has a published, formalized memory model (Lustig et al., ASPLOS 2019), which the issue's table calls a good base for proofs. A reasonable second backend, and perhaps the first one CI can exercise.
- Emit LLVM IR and trust LLVM's NVPTX and AMDGPU backends, the way rustc does. Cheap, and it reuses a mature compiler, but it puts all of LLVM in the trusted base where a small direct emitter adds less. Not ruled out.
- Reimplement the CUDA runtime or libraries. Rejected by the stance above: it is large, always behind, and not the point.
- Prove the vendor's compiler. Closed source; not possible.

# Prior art

| Prior art | What it does | What we take from it |
|---|---|---|
| rustc's nvptx64-nvidia-cuda target | The compiler emits PTX through LLVM | Same design for us: a PTX backend from MIR, kernels as ordinary functions with a kernel ABI |
| Rust-CUDA | Compiles Rust kernels to PTX through NVVM; `cust` wraps the driver | How to restrict the language inside kernels: no heap, no panics that unwind |
| cudarc | Safe wrapper over the CUDA driver API: load PTX, allocate, launch; used by candle | The host side: what a safe launch API looks like, and which checks it makes |
| rust-gpu | Compiles Rust to SPIR-V for Vulkan | The vendor-neutral path |
| CubeCL (from Burn) | One kernel source, compiled to CUDA, ROCm and WebGPU | Writing a kernel once for every GPU backend |
| wgpu | WebGPU in Rust, on Vulkan, Metal, DirectX 12 and the browser | Portable GPU compute, including the web target (#20) |
| Lustig, Sahasrabuddhe and Giroux, "A Formal Analysis of the NVIDIA PTX Memory Consistency Model" (ASPLOS 2019) | A formal, machine-checked analysis of the PTX memory model | A published, formalized memory model to base the device model on |
| GPUVerify (Betts et al., OOPSLA 2012) | Verifies OpenCL and CUDA kernels for data races and barrier divergence | The properties a kernel contract must state: race freedom and barrier uniformity |
| VerCors (Blom, Huisman and others) | Deductive verification of OpenCL and CUDA kernels with permissions | A model for stating per-thread ownership and bounds |

# Unresolved questions

- Settled: PTX first, SPIR-V second (Plan step 2). PTX has the formalized memory model and CUDA is where the users are. Open: how soon the SPIR-V model follows, since SPIR-V is vendor-neutral and the only path CI can test through lavapipe.
- How is race freedom stated: a clause on the kernel, a separate property checked at launch, or a library discipline like leveled locks? VerCors states per-thread permissions; Rattle has ghost shares and ownership (rattle/tests/programs/counter/src/counters.rt). Which carries over?
- Kernel syntax: an attribute on an ordinary function, or a distinct declaration form? How are thread indices and grid and block dimensions exposed?
- Which PTX or SPIR-V version does the model target, and how is it kept in step with the vendor docs?
- Do barriers and warp-level primitives belong in the first proved subset, or only point-to-point accesses and atomics?
- How does a stream order launches inside the contract, given that the stream's FFI contract is an axiom?
- How is a device pointer kept type-distinct from a host pointer, so a host pointer never reaches a kernel?
- Does the proved subset reuse Simd-style lane reasoning (rattle/docs/REFERENCE.md), or are GPU threads a separate model?
- Are multi-GPU and NCCL in scope here, or a follow-up?

# Revisions

- 2026-12-19: first draft.
- 2026-12-20: length-carrying device slices in the example, overflow-safe block count, PTX chosen before SPIR-V (review notes on #74).