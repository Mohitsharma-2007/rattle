- Start date: 2026-12-21
- RFC PR: #993
- Tracking issue: #22, #297

# Summary

This RFC specifies **step 3** of the GPU compute plan introduced in [RFC #74 (`0074-gpu-compute.md`)](0074-gpu-compute.md): compiling `#[kernel]` Rattle functions from MIR to **CUDA-compatible PTX** (not a CUDA clone), defining the language/stdlib surface, lowering rules, host-side runtime path, trusted-base additions, and the exact checklist criteria to flip `compute-nvidia` to `"Yes"` in [`FUNCTIONALITY-CHECKLIST.yaml`](../FUNCTIONALITY-CHECKLIST.yaml).

GPU compute is the **most research-heavy row** of [`ROADMAP.yaml`](../ROADMAP.yaml) (`#22`, `#297`). This design stays at assurance level **A1**: kernel MIR is verified against Rattle's logic (and, in phase 2, a scoped PTX memory/synchronization extension), while the PTX backend emitter, NVIDIA's PTX-to-SASS compiler (`ptxas` or driver JIT), the CUDA driver, GPU firmware, GPU hardware, and every host-side driver or library FFI contract are **trusted**. Rattle emits PTX that NVIDIA's own driver loads, accepts CUDA device allocations and streams, and interoperates with NVIDIA libraries (cuBLAS, cuDNN, NCCL) and PyTorch on CUDA (`#26`) through FFI contracts; it does not reimplement the CUDA runtime, driver, or libraries, and it does not target non-NVIDIA silicon with CUDA binaries.

This RFC does not ship compiler code. It builds directly on RFC #74 without contradicting its scope, architecture, or A1 stance, and incorporates concrete evidence from the five completed PTX research PRs:

| PR | Scope | Location / status relative to this tree |
|---|---|---|
| `#883` | Hand-written PTX `vector_add` kernel and Python `ctypes` CUDA Driver API hardware test | `rattle/examples/ptx/` (on PR `#883` branch; not yet merged into this base tree) |
| `#888` | Minimal Lean 4 executable model for `f32` vector-add | `ptx-model/` (on PR `#888` branch; not yet merged into this base tree) |
| `#915` | AnTT companion abstraction for the vector-add model, documenting fuel and native-`nat` limits | `ptx-model/antt/` (on PR `#915` branch; not yet merged into this base tree) |
| `#987` | Zero-dependency Rust PTX emitter (`PTX 8.0 / sm_70` default, `PTX 9.0 / sm_120` native), launch validator, and cross-platform CUDA Driver API host runner | `rattle/examples/ptx-host/` (PR `#987`) (present in this tree) |
| `#988` | 1D grid semantics, trace-based race/bounds checker, `ptx-cosim` driver, and RTX 5070 bit-exact co-simulation harness (8 cases × 2 PTX targets = 16/16 matches) | `ptx-model/PTXModel/{Grid,RaceCheck,Main}.lean` and `ptx-model/cosim/run_cosim.py` (on PR `#988` branch; not yet merged into this base tree) |

# Motivation

Today, Rattle's compiler (`rattle/compiler/backend/`) compiles only to x86-64 under [`IsBuiltFrom`](../rattle/compiler/backend/codegen/specs/Program.antt) and [`IsCompiledFrom`](../rattle/compiler/backend/refinement/README.md). There is no `#[kernel]` attribute, no device pointer or slice type, no PTX emitter inside `rattle/compiler/`, and no host CUDA crate in [`stack/`](../stack/README.md). The proof-of-concept host runner in `rattle/examples/ptx-host/` (PR `#987`) validates PTX emission, ABI layout, launch geometry, and live RTX 5070 execution, but it emits hand-coded PTX strings from Rust rather than compiling Rattle MIR.

To reach `compute-nvidia: "Yes"` honestly — and to unblock PyTorch custom CUDA operators (`#26`, [`0075-python-interop.md`](0075-python-interop.md)) — implementers need one concrete contract covering:

1. **What users write** (surface syntax, kernel subset rules, device memory types, and intrinsics).
2. **What the compiler emits** (exact mapping from Rattle's existing MIR types in [`rattle/compiler/mir/src/`](../rattle/compiler/mir/src) to PTX 8.0 / `sm_70` and PTX 9.0 / `sm_120`).
3. **How the host launches kernels and talks to CUDA libraries** without cloning CUDA or silently mixing unproved code into proved x86 executables.
4. **What remains proved vs trusted**, keeping [`rattle/docs/THREAT_MODEL.md`](../rattle/docs/THREAT_MODEL.md) accurate.
5. **What CI can and cannot verify** given Linux x86-64 compiler-build requirements and the absence of GPU CI runners.

# Guide-level explanation

Once implemented, a contributor writes a GPU kernel as an ordinary `#[kernel]` Rattle function operating on `DeviceSlice<T>` (or `DevicePtr<T>`), using intrinsics from `core::gpu` (name provisional; re-exported via `std::gpu` and `stack/gpu`):

```rattle
// Phase 1 (MVP): elementwise kernel, bounds + functional contract.
// All thread-index calls are total pure reads of PTX special registers.
#[kernel]
pub fn vector_add(
    a: DeviceSlice<f32>,
    b: DeviceSlice<f32>,
    out: DeviceSlice<f32>,
    n: u32,
)
    requires { n ≤ a.len ∧ n ≤ b.len ∧ n ≤ out.len }
    ensures  { (i : ℕ) → i < n → out[i] ≡ a[i] + b[i] }
{
    let i = gpu::block_index_x()
        .wrapping_mul(gpu::block_dim_x())
        .wrapping_add(gpu::thread_index_x());
    if i < n {
        out[i] = a[i] + b[i];
    }
}
```

`gpu::thread_index()` in RFC #74 is a convenience inline wrapper over `block_index_x()`, `block_dim_x()`, and `thread_index_x()` (using wrapping 32-bit `mad.lo.u32` semantics matching the Lean model and `ptx.rs` (PR `#987`)). A host function calls the driver API wrapper in `stack/gpu` (promoted from `rattle/examples/ptx-host/` (PR `#987`)):

```rattle
// Host side: ordinary x86-64 Rattle calling the CUDA Driver API via FFI axioms.
pub fn run_add(
    ctx: &gpu::CudaContext,
    stream: &gpu::CudaStream,
    a: &gpu::DeviceBuffer<f32>,
    b: &gpu::DeviceBuffer<f32>,
    out: &mut gpu::DeviceBuffer<f32>,
    n: u32,
) -> Result<(), gpu::CudaError> {
    let blocks = gpu::overflow_safe_blocks(n, 256)?;
    let cfg = gpu::LaunchConfig::new((blocks, 1, 1), (256, 1, 1), n)?;
    // `a`, `b`, `out` cannot be CPU `&[f32]` / `&mut [f32]` — type-distinct.
    stream.launch_vector_add(vector_add_module, cfg, a, b, out)
}
```

Compiling a crate containing `#[kernel]` functions with the proposed `--target nvptx64-rattle-ptx` (or `--ptx-target sm_70` / `sm_120`, exact CLI flag settled during implementation) produces:

- A `.ptx` text module (default: `.version 8.0`, `.target sm_70`, `.address_size 64`), emitted by the new `rattle/compiler/backend/ptx/` backend.
- An explicit compiler banner and metadata marking the output as **A1 / unproved emission** (matching the unproved-backend hygiene in [`0787-llvm-backend.md`](0787-llvm-backend.md)).
- Optional host-side linkage through `stack/gpu`, which loads PTX dynamically via `cuModuleLoadData` from `libcuda.so.1` (Linux) or `nvcuda.dll` (Windows) with zero link-time dependency on the CUDA toolkit.

Phase 2 extends kernels with CTA-local shared memory, barriers, warp shuffles, and scoped atomics:

```rattle
// Phase 2: shared memory, barrier synchronization, and scoped atomics.
#[kernel]
pub fn block_reduce_sum(
    input: DeviceSlice<f32>,
    partials: DeviceSlice<f32>,
    n: u32,
) {
    let tid = gpu::thread_index_x();
    let gid = gpu::block_index_x() * gpu::block_dim_x() + tid;
    let tile = gpu::shared_array::<f32, 256>();
    tile[tid] = if gid < n { input[gid] } else { 0.0 };
    gpu::sync_threads();
    // Reduction steps using barrier-ordered reads/writes on `tile`
    // and/or scoped atomic adds (`gpu::Scope::Device`).
}
```

Passing a host `&[f32]`, `&mut [f32]`, `*const f32`, or `*mut f32` to a `#[kernel]` parameter or `launch` helper is a compile-time type error, not a runtime check.

# Reference-level explanation

## 1. Relationship to RFC #74 and existing compiler architecture

RFC #74 ([`0074-gpu-compute.md`](0074-gpu-compute.md)) established five settled choices that this RFC keeps intact:

1. PTX comes before SPIR-V because CUDA is where users are and PTX has a published formal memory model (Lustig et al., ASPLOS 2019).
2. A kernel is an ordinary function marked so the backend emits the device kernel ABI; kernels are total by construction (no unwinding panics, no heap, no OS I/O).
3. Launch is a host-side library call over the CUDA Driver API through `unsafe extern` FFI whose contracts are axioms.
4. `DeviceSlice<T>` carries its length so bounds claims are stated against the buffer itself; ceiling division uses the overflow-safe form `n / block + (if n % block == 0 { 0 } else { 1 })` (implemented in `rattle/examples/ptx-host/src/launch.rs` (PR `#987`) as `overflow_safe_blocks`).
5. Assurance level is **A1**; the vendor compiler, driver, firmware, and hardware are trusted.

Existing compiler boundaries relevant to implementation:

- **Front end and elaboration**: [`rattle/compiler/resolve`](../rattle/compiler/resolve), [`rattle/compiler/typeck`](../rattle/compiler/typeck), [`rattle/compiler/borrowck`](../rattle/compiler/borrowck), [`rattle/compiler/elaborate/src/walk/orderings.rt`](../rattle/compiler/elaborate/src/walk/orderings.rt), and [`rattle/compiler/lower`](../rattle/compiler/lower).
- **MIR representation**: [`rattle/compiler/mir/src/body.rt`](../rattle/compiler/mir/src/body.rt) (`Statement`, `Arm`, `Body`, `AbortKind`), [`rattle/compiler/mir/src/operator.rt`](../rattle/compiler/mir/src/operator.rt) (`Mode`, `Rounding`, `UnaryOp`, `BinaryOp`, `WideOp`, `BulkOp`, `Ordering`, `Intrinsic`), [`rattle/compiler/mir/src/rvalue.rt`](../rattle/compiler/mir/src/rvalue.rt) (`Local`, `Operand`, `Projection`, `Place`, `FunctionRef`, `Rvalue`, `VectorOp`), [`rattle/compiler/mir/src/ty.rt`](../rattle/compiler/mir/src/ty.rt) (`IntTy`, `Format`, `Ty`, `Term`), and [`rattle/compiler/mir/src/item.rt`](../rattle/compiler/mir/src/item.rt) (`Function`, `Entry`, `Generics`, `Declaration`, `Static`, `ThreadLocal`, `Repr`).
- **Backend pipeline**: [`rattle/compiler/backend/build/src/config.rt`](../rattle/compiler/backend/build/src/config.rt) (`Config`, `Generator`, `Scope`), [`generate.rt`](../rattle/compiler/backend/build/src/generate.rt), [`lib.rt`](../rattle/compiler/backend/build/src/lib.rt), [`rattle/compiler/backend/bodies`](../rattle/compiler/backend/bodies), [`rattle/compiler/backend/passes/quick-specialize`](../rattle/compiler/backend/passes/quick-specialize), [`rattle/compiler/backend/passes/optimize`](../rattle/compiler/backend/passes/optimize), [`rattle/compiler/backend/fallback`](../rattle/compiler/backend/fallback), and [`rattle/compiler/backend/abi/`](../rattle/compiler/backend/abi).
- **Existing x86-64 code generators**: [`rattle/compiler/backend/codegen/baseline/README.md`](../rattle/compiler/backend/codegen/baseline/README.md), [`quick/README.md`](../rattle/compiler/backend/codegen/quick/README.md), [`optimizing/README.md`](../rattle/compiler/backend/codegen/optimizing/README.md), and [`rattle/compiler/backend/x86/`](../rattle/compiler/backend/x86). All three emit x86-64 under one ABI and one proof (`IsBuiltFrom`). PTX is **not** a fourth generator implementing `ProvedBackend` in [`generate.rt`](../rattle/compiler/backend/build/src/generate.rt); it lives in a sibling crate `rattle/compiler/backend/ptx/` and outputs `.ptx` modules that [`rattle/compiler/backend/link`](../rattle/compiler/backend/link) refuses to link as x86-64 ELF objects.
- **Core library precedent**: [`rattle/library/core/src/sync/atomic.rt`](../rattle/library/core/src/sync/atomic.rt) defines `Ordering` and `fence`, and [`rattle/library/core/src/simd/vector.rt`](../rattle/library/core/src/simd/vector.rt) models lane-parallel `Simd<T, N>` contracts.

## 2. Proposed language and stdlib surface

### 2.1 `#[kernel]` attribute and subset restrictions

`#[kernel]` marks a function whose entry point is emitted as a PTX `.visible .entry` symbol (and records a kernel flag in the function's lowered metadata alongside [`mir::Function`](../rattle/compiler/mir/src/item.rt)). The front end and MIR validator reject any `#[kernel]` function (or callee reachable from it) that violates the kernel subset:

| Restriction | Rule | Rationale / interaction with existing Rattle |
|---|---|---|
| No heap allocation | Forbid `alloc`, `global`, `Box`, `Vec`, `String`, `MapPages`, `UnmapPages`, `RemapPages` | No device heap allocator in MVP; matches Rust-CUDA and keeps memory finite |
| No unwinding panics / `#[total]` | Kernels are implicitly `#[total]` and `#[never_panics]`; reject `AbortKind::UserAbort` / unwinding / panic formatting paths | PTX has no stack unwinder; matches RFC #74 ("total by construction") |
| No OS I/O | Forbid `Intrinsic::SystemCall`, `std::fs`, `std::net`, `std::time`, `std::thread::{spawn, wait, wake}` (`Spawn`, `Wait`, `Wake`) | GPUs cannot invoke host Linux/Win32 system calls |
| No dynamic dispatch (`dyn`) | Forbid `Statement::WithWitness`, `FunctionRef::Method` on trait objects, `FunctionRef::Indirect`, `FunctionRef::IndirectC`, `TablePointer` | Avoids device vtables, `abi/tables/` allocations, and indirect jumps in MVP |
| No recursion in MVP | Require the call graph reachable from any `#[kernel]` to be a DAG (monomorphic functions inlined or emitted as `.func` helpers) | Keeps register/local-stack bounds static (`0` bytes stack frame in `ptx-host` (PR `#987`)) and simplifies phase-2 barrier uniformity |
| No coroutines or TLS | Require `Entry::Start` (reject `Entry::Resume`) and reject `Rvalue::ThreadLocalPointer` / `Declaration::ThreadLocal` | Coroutines and host TLS have no PTX kernel equivalent |
| No host statics | Reject mutable `Declaration::Static` and `Rvalue::StaticPointer` to host memory (phase-2 device constants use explicit constant address space) | Host virtual addresses are invalid on the device unless explicitly mapped |
| POD kernel arguments | Kernel parameters must be `DeviceElement` scalars (`bool`, `u8`–`u64`, `i8`–`i64`, `f32`, `f64`), `DevicePtr<T>`, `DeviceSlice<T>`, or (later) `#[repr(C)]` POD structs without padding or host references | Matches the sealed `DeviceElement` invariant in `cuda_driver.rs` (PR `#987`); prevents uninitialized padding bytes from crossing host↔device |

`#[kernel]` functions cannot be generic at the `.entry` boundary until monomorphized by the existing specializer ([`rattle/compiler/backend/passes/quick-specialize`](../rattle/compiler/backend/passes/quick-specialize) or [`passes/optimize`](../rattle/compiler/backend/passes/optimize)). The PTX emitter therefore receives only closed, monomorphic MIR bodies (no `Ty::Term`, no open `GenericArg`).

### 2.2 Type-distinct device memory types

To make passing a CPU pointer into a kernel a compile-time error (resolving RFC #74's open question on pointer distinctness):

- `DevicePtr<T: DeviceElement>` (in `core::gpu`): a non-owning, copyable, `#[repr(transparent)]` wrapper around a 64-bit PTX global virtual address (`u64`). It does **not** coerce from or to `*const T`, `*mut T`, `&T`, `&mut T`, or `NonNull<T>`, and it cannot be dereferenced in host CPU code. Converting a `DevicePtr<T>` to a raw host pointer is not provided.
- `DeviceSlice<T: DeviceElement>` (in `core::gpu`): a length-carrying view `{ ptr: DevicePtr<T>, len: u32 }` (or `len: usize` on host metadata checked to fit `u32` at launch time). Indexing `slice[i]` inside a `#[kernel]` produces a proof obligation `i < slice.len` in Rattle's logic — matching [`skills/rattle/SKILL.md`](../skills/rattle/SKILL.md) and RFC #74. `DeviceSlice<T>` also forbids implicit conversion to or from `&[T]` / `&mut [T]`.
- `DeviceBuffer<T: DeviceElement>` (host-only, in `stack/gpu`): RAII owner of a `cuMemAlloc_v2` allocation bound to a `CudaContext` (single-threaded `!Send`/`!Sync` in MVP, matching `cuda_driver.rs` (PR `#987`), with zero-length allocations skipping `cuMemAlloc_v2(0)` and `ContextMismatch` checked before launch). Borrows as `DeviceSlice<T>` (immutable or `&mut`) solely for passing to `launch*`.

Mutable aliasing rule: the host `launch` API borrows output `DeviceBuffer<T>` parameters exclusively (`&mut DeviceBuffer<T>`) and input parameters shared (`&DeviceBuffer<T>`), matching Rust/Rattle ownership so host code cannot pass the same allocation twice as both mutable output and input without an explicit in-place launch contract.

### 2.3 Kernel intrinsics

Defined in `core::gpu` and lowered to dedicated MIR intrinsics (extending `Intrinsic<'a>` in [`rattle/compiler/mir/src/operator.rt`](../rattle/compiler/mir/src/operator.rt), or recognized by `ItemId` path the way `orderings.rt` recognizes `core::sync::atomic::Ordering`):

| Intrinsic | Phase | PTX lowering | Notes |
|---|---|---|---|
| `thread_index_x() -> u32` | 1 (MVP) | `mov.u32 %r, %tid.x;` | Pure, total; `y`/`z` variants added symmetrically |
| `block_index_x() -> u32` | 1 (MVP) | `mov.u32 %r, %ctaid.x;` | Pure, total |
| `block_dim_x() -> u32` | 1 (MVP) | `mov.u32 %r, %ntid.x;` | Pure, total |
| `grid_dim_x() -> u32` | 1 (MVP) | `mov.u32 %r, %nctaid.x;` | Pure, total |
| `sync_threads()` | 2 | `bar.sync 0;` | CTA-wide barrier; requires barrier-uniform control flow |
| `shared_array<T: DeviceElement, const N: usize>() -> SharedSlice<T, N>` | 2 | `.shared .align <A> .b8 __sh_k[N * sizeof(T)];` + `cvta.to.shared.u64` | Static CTA-local storage; distinct from global `DeviceSlice<T>`; size checked against SM limit |
| `atomic_load<T>(ptr, order, scope)` | 2 | `ld.<order>.<scope>.global.<ty>` (or `.shared`) | Requires phase-2 ordering + scope extension (see note below) |
| `atomic_store<T>(ptr, val, order, scope)` | 2 | `st.<order>.<scope>.global.<ty>` | Same |
| `atomic_cas<T>(ptr, cmp, val, order, scope)` | 2 | `atom.<order>.<scope>.global.cas.<ty>` | Same |
| `atomic_fetch_{add,sub,and,or,xor,min,max}<T>(ptr, val, order, scope)` | 2 | `atom.<order>.<scope>.global.<op>.<ty>` | Same |
| `fence(order, scope)` | 2 | `membar.<scope>;` or `fence.<order>.<scope>;` (PTX 6.0+) | Explicit `cta`, `gpu`, or `sys` scope |
| `warp_shuffle_sync<T>(mask, val, src_lane, width)` | 2 | `shfl.sync.idx.b32 %d, %a, %b, %c, %mask;` | Explicit active-lane `mask: u32`; warp width 32 |

> **Critical gap for phase-2 atomics**: [`rattle/library/core/src/sync/atomic.rt`](../rattle/library/core/src/sync/atomic.rt) currently collapses `Relaxed`, `Release`, `Acquire`, and `AcqRel` because x86-TSO ensures every read acquires and every write releases, and [`rattle/compiler/mir/src/operator.rt`](../rattle/compiler/mir/src/operator.rt) exposes only `enum Ordering { AcquireRelease, SeqCst }`. On PTX's weak scoped memory model, collapsing those orderings is **unsound** (and dropping scopes loses correctness across CTAs and devices). Phase 2 must add a device ordering enum (`Relaxed`, `Acquire`, `Release`, `AcqRel`, `SeqCst`) and `gpu::Scope { Cta, Device, System }` (lowering to `.cta`, `.gpu`, `.sys`), plus update [`rattle/compiler/elaborate/src/walk/orderings.rt`](../rattle/compiler/elaborate/src/walk/orderings.rt) so invalid orderings (e.g., acquiring store) are still rejected at compile time.

## 3. MIR → PTX lowering specification

A new crate `rattle/compiler/backend/ptx/` reads monomorphic MIR bodies produced by the existing front end and specializer ([`rattle/compiler/backend/bodies`](../rattle/compiler/backend/bodies) and [`passes/quick-specialize`](../rattle/compiler/backend/passes/quick-specialize)) and writes a self-contained PTX text module. No LLVM or external C library is linked into `rattle`.

### 3.1 Target directive and version policy

| Profile | PTX header | Role |
|---|---|---|
| **Default (portable)** | `.version 8.0` / `.target sm_70` / `.address_size 64` | Driver JITs cleanly across Volta (`sm_70`) through Blackwell (`sm_120`); matches `TARGET_SM_70` in `ptx.rs` (PR `#987`) |
| **Native Blackwell** | `.version 9.0` / `.target sm_120` / `.address_size 64` | Opt-in native codegen for Blackwell (`sm_120`); matches `TARGET_SM_120` in `ptx.rs` (PR `#987`) |

Empirical validation note from `rattle/examples/ptx-host/README.md` (PR `#987`): CUDA 13.3 `ptxas` (`V13.3.33`) removed `--gpu-name sm_70` as an offline target (minimum offline target is `sm_75`), yet `.version 8.0 / .target sm_70` PTX compiles cleanly offline under both `--gpu-name sm_75` and `--gpu-name sm_120` and JIT-loads directly through `cuModuleLoadData` on RTX 5070 (`sm_120`). Future PTX versions (or intermediate arches such as `sm_80` / `sm_90`) are added by extending the `PtxTarget` table without changing MIR lowering.

### 3.2 Parameter ABI and pointer state-space conversion

PTX `.entry` functions follow the CUDA Driver API `.param` layout proven in `ptx.rs` (PR `#987`) and `cuda_driver.rs` (PR `#987`):

1. **Ordering**: Emit all **64-bit parameters first** (`DevicePtr<T>` and the pointer half of `DeviceSlice<T>`, plus `u64`/`i64`/`f64`), followed by **32-bit scalars** (`u32`, `i32`, `f32`, and length halves of `DeviceSlice<T>`), followed by narrower scalars (`u16`/`i16`, `u8`/`i8`, `bool` as `.u8` or `.u32`). Packing widest-first eliminates internal parameter-bank padding. The emitter also records a host-side `KernelAbi` descriptor so `stack/gpu`'s `cuLaunchKernel` `kernelParams` array matches the exact reordered `.param` sequence (if source order differs from ABI order, the launcher permutes the pointers — never relying on programmer memory).
2. **Types**:
   - `DevicePtr<T>` → `.param .u64 param_<name>`
   - `DeviceSlice<T>` → `.param .u64 param_<name>_ptr` (in the 64-bit group) + `.param .u32 param_<name>_len` (in the 32-bit group) when passed as a slice; elementwise kernels with a single shared `n: u32` (as in RFC #74 and `vector_add`) may elide unused per-slice length params once the emitter proves the kernel never reads them, while the host launcher still validates `n <= a.len && n <= b.len && n <= out.len`.
   - `f32` / `f64` → `.param .f32` / `.param .f64`
   - `u32` / `i32` → `.param .u32` / `.param .s32` (or `.u32` with signed opcodes)
   - `u64` / `i64` → `.param .u64` / `.param .s64`
3. **Explicit address-space conversion**: Every device pointer parameter loaded from `.param` is converted explicitly from generic to global space before pointer arithmetic and loads/stores:

   ```ptx
   ld.param.u64        %rd1, [param_a];
   cvta.to.global.u64  %rd2, %rd1;
   ```

   This matches `ptx.rs` (PR `#987`) and avoids ambiguous generic-space addressing (`ld.f32`) that hinders both `ptxas` optimization and phase-2 state-space separation in the memory model.
4. **Elementwise byte offset**: Given element index `%r_i : .u32` and constant element size `K` bytes, compute the 64-bit byte offset via `mul.wide.u32 %rd_off, %r_i, K;` followed by `add.u64 %rd_addr, %rd_base, %rd_off;`. Using `mul.wide.u32` prevents 32-bit wraparound for buffers exceeding 4 GiB.

### 3.3 Locals, registers, and types

From [`rattle/compiler/mir/src/ty.rt`](../rattle/compiler/mir/src/ty.rt) and [`rvalue.rt`](../rattle/compiler/mir/src/rvalue.rt):

- Each monomorphic MIR `Local` (`u32`, parameters starting at `0`) is assigned a fresh virtual PTX register in a per-type bank:
  - `Ty::Bool` → `.reg .pred %p<N>;` (materialized as `.u8` / `.u32` `0`/`1` only when stored to memory or passed across `.param`).
  - `Ty::Int(U8|I8|U16|I16|U32|I32)` → `.reg .u32 %r<N>;` (narrow integers masked/sign-extended on load, cast, and comparison so upper bits are canonical).
  - `Ty::Int(U64|I64)`, `Ty::Usize`, `Ty::Isize`, `DevicePtr<T>` → `.reg .u64 %rd<N>;` (always 64-bit under `.address_size 64`).
  - `Ty::Float(Format::Binary32)` / `Ty::MaybeNan(Format::Binary32)` → `.reg .f32 %f<N>;`
  - `Ty::Float(Format::Binary64)` / `Ty::MaybeNan(Format::Binary64)` → `.reg .f64 %fd<N>;`
  - `Ty::Int(U128|I128)` → deferred past MVP (lowerable as pairs of `.u64` registers).
  - `Ty::Unit` → zero registers (elided).
  - Small value structs (e.g., `DeviceSlice<T>`, pairs) → scalarized into constituent registers via `Rvalue::Construct` / `Rvalue::Extract`.
  - `Ty::Term` → rejected (must be monomorphized before PTX emission).
  - `Ty::RawPointer` / `Ty::NonNull` → rejected in MVP kernels (only `DevicePtr<T>` / `SharedSlice<T, N>` are valid device pointers).
- Virtual registers are unbounded in PTX; register allocation is performed by `ptxas` / driver JIT (all three kernels in `ptx-host` (PR `#987`) compile to 10–12 physical registers with 0 bytes stack frame and 0 spills on `sm_120`).
- `Statement::WithStorage(local, ty, body)` is permitted only for small fixed-size stack temporaries (lowered to `.local .align <A> .b8 __loc_k[<size>];` + `cvta.to.local.u64`, or scalar-promoted to registers when non-escaping).

### 3.4 Structured control flow and basic blocks

Rattle's MIR (`Statement` in [`body.rt`](../rattle/compiler/mir/src/body.rt)) is **already structured** (`Block`, `Loop`, `Exit(depth)`, `Cond`, `Switch`, `Label`, `Return`, `Abort`, `Unreachable`), so lowering requires no CFG recovery:

- Emit a linear sequence of PTX labels (`BB_<n>:`) and maintain a small compile-time stack of enclosing `Block` (exit target = label after block) and `Loop` (exit target = label at loop header) frames.
- `Statement::Cond(op, on_true, on_false)` → evaluate predicate `%p`, emit `@!%p bra BB_false;`, emit `on_true`, emit `bra BB_join;`, `BB_false:`, emit `on_false`, `BB_join:`.
- `Statement::Loop(body)` → `BB_head:`, emit `body`, `bra BB_head;` (when fallthrough is reachable).
- `Statement::Block(body)` → emit `body`, `BB_end:`.
- `Statement::Exit(depth)` → `bra <target at stack[len - 1 - depth]>;`.
- `Statement::Switch(op, arms, otherwise)` → chain of `setp.eq.<ty>` + `@%p bra BB_arm_k;` checks ending in `bra BB_otherwise;` (jump tables are unnecessary for MVP and complicate divergence analysis).
- `Statement::Return(_)` → `ret;` (for `.entry` kernels, result type must be `Ty::Unit`; helper `.func` routines write to their return `.param`).
- `Statement::Unreachable` → `exit;` or comment + unreachable fallthrough (never reachable in proved MIR).
- `Statement::Abort(kind)` → rejected inside `#[kernel]` because kernels are `#[total]`/`#[never_panics]`. If an internal defensive guard fires (see §3.6), it branches cleanly to `done: ret;` rather than trapping when a predicate proves no out-of-bounds write occurs; otherwise, unreachable trap stubs emit `trap;`.
- `Statement::Label(id)` → rejected in MVP kernels (used by coroutines).

### 3.5 Arithmetic, float, comparison, and memory instruction mapping

| MIR construct (`operator.rt` / `rvalue.rt`) | PTX instruction | Precision / corner-case rule |
|---|---|---|
| `BinaryOp::Add(Wrapping)` on `u32`/`i32` | `add.u32` (or `mad.lo.u32` when fused with `Mul`) | Exact 32-bit two's complement wrap; matches `UInt32` in `ptx-model` |
| `BinaryOp::Sub(Wrapping)` / `Mul(Wrapping)` | `sub.u32` / `mul.lo.u32` (`.u64` for 64-bit) | Exact modular wrap |
| `BinaryOp::Add(Strict)` / `Sub(Strict)` / `Mul(Strict)` | Same wrapping opcode on proved MIR | Overflow freedom is a proof obligation; no device panic/trap emitted |
| `WideOp::WideningMul` (`u32 × u32 → u64`) | `mul.wide.u32 %rd, %r_a, %r_b;` | Used directly for element-index → byte-offset scaling (`* 4` for `f32`) |
| `BinaryOp::Add(_)` on `f32` / `f64` | `add.rn.f32` / `add.rn.f64` | Explicit IEEE-754 round-to-nearest-even, **no `.ftz`** (preserves subnormals and signed zeros, verified bit-exact on RTX 5070) |
| `BinaryOp::Sub(_)` / `Mul(_)` / `Div(_)` on `f32` / `f64` | `sub.rn.f*` / `mul.rn.f*` / `div.rn.f*` | Explicit `.rn`, no `.approx`, no `.ftz` (exact IEEE-754 division, not fast reciprocal) |
| `Rvalue::MulAdd(_, f32, a, b, c)` | `fma.rn.f32 %d, %a, %b, %c;` | Single-rounding IEEE-754 FMA, matches Rust/Rattle `f32::mul_add` bit-for-bit |
| `UnaryOp::Sqrt(_)` on `f32` / `f64` | `sqrt.rn.f32` / `sqrt.rn.f64` | Explicit `.rn`, no `.ftz` |
| `UnaryOp::Neg` / `Abs(_)` / `Not` | `neg.f*` / `abs.f*` / `not.b*` | Sign-bit exact |
| `BinaryOp::BitAnd`/`BitOr`/`BitXor`/`Shl`/`Shr` | `and.b*`/`or.b*`/`xor.b*`/`shl.b*`/`shr.{u,s}*` | Shift amount masked to bitwidth per MIR semantics |
| `BinaryOp::Eq`/`Ne`/`Lt`/`Le`/`Gt`/`Ge` | `setp.{eq,ne,lt,le,gt,ge}.{u,s,f}*` | Signed vs unsigned selected from `IntTy::is_signed()`; float comparisons handle NaN per IEEE-754 |
| `Rvalue::Cast` / `TruncatingCast` / `BitCast` | `cvt.*` / `mov.b*` | Explicit `.rn` for int↔float; width widening zero/sign-extended |
| `Rvalue::Load(place)` (global) | `ld.global.<ty> %d, [%rd_addr];` | Address derived from `cvta.to.global.u64` + `mul.wide.u32` offset |
| `Statement::Store(place, val)` (global) | `st.global.<ty> [%rd_addr], %v;` | Same |
| `Rvalue::Load` / `Store` (phase-2 shared) | `ld.shared.<ty>` / `st.shared.<ty>` | Over `.shared` state-space address; never aliased with `.global` |
| `Statement::Vector` (`VectorOp`) | Rejected in phase 1 (MVP) | Phase 2+ may map narrow vectors to PTX `.v2`/`.v4` coalesced loads/stores |
| `Statement::Bulk` (`BulkOp`) | Rejected in phase 1 | Lowered as explicit element loops or deferred |

### 3.6 Bounds guards

In Rattle's MIR, indexing `a[i]` is guarded in source by `if i < n { ... }`, which lowers directly to `Statement::Cond`. For kernel bounds comparisons against a parameter `n: u32`:

```ptx
mov.u32       %r0, %ctaid.x;
mov.u32       %r1, %ntid.x;
mov.u32       %r2, %tid.x;
mad.lo.u32    %r3, %r0, %r1, %r2;
ld.param.u32  %r4, [param_n];
setp.ge.u32   %p0, %r3, %r4;
@%p0 bra      done;
```

Two rules make this safe under every launch geometry where `grid.x * block.x >= n`:

1. **Strict unsigned guard (`setp.ge.u32`)**: Excess threads in the final partial block (e.g., threads `300..511` when `n = 300` and `block = 256`) skip all global loads and stores and jump straight to `done: ret;`, leaving sentinel padding past `n` untouched.
2. **Host-side ceiling check**: Host launch helpers validate `n <= buf.len`, `block_dim.x * block_dim.y * block_dim.z <= 1024`, `grid.x <= 2^31 - 1`, `grid.{y,z} <= 65535`, and `overflow_safe_blocks(n, block_size)` (already unit-tested in `rattle/examples/ptx-host/src/launch.rs` (PR `#987`)).

Note: if a phase-2 kernel uses `sync_threads()` (`bar.sync`), an early `bra done;` **must not** skip a barrier executed by sibling threads in the same CTA! Phase 2 handles this with predicated loads/stores inside the barrier-uniform region (as shown in the `block_reduce_sum` sketch above) and enforces barrier uniformity in the checker.

### 3.7 Phase-2 synchronization: `bar.sync` and `shfl.sync`

- **`bar.sync 0;`**: Lowers `gpu::sync_threads()`. PTX 6.0+ / Volta+ independent thread scheduling requires every thread in the CTA to execute the same dynamic `bar.sync` instruction; a diverged branch around `bar.sync` deadlocks or invokes UB on hardware. Phase 2 adds a conservative static uniformity check (branch conditions dominating a `bar.sync` must be CTA-uniform — e.g., loop counters derived from constants or kernel `.param`s, not `tid.x`) and mirrors it as a proof obligation in the PTX logic extension.
- **`shfl.sync.idx.b32 %d, %a, %src, %c, %membermask;`**: Lowers `gpu::warp_shuffle_sync`. Because Volta+ requires an explicit `membermask` of participating lanes, Rattle requires callers to pass the mask explicitly (e.g., `0xffff_ffff` only inside warp-uniform control flow) rather than synthesizing deprecated maskless `shfl`.
- **Scoped atomics**: Lowered using explicit `.scope` (`.cta`, `.gpu`, `.sys`) and `.sem` (`.relaxed`, `.acquire`, `.release`, `.acq_rel`) qualifiers on PTX 7.0+ (`sm_70`+). `SeqCst` emits the corresponding fence/membar sequence matching Lustig et al. (ASPLOS 2019).

### 3.8 Integration with `rattle/compiler/backend/build/` and `cli/`

- Add `rattle/compiler/backend/ptx/` as a standalone crate reading `mir::Function` bodies from [`rattle/compiler/backend/bodies`](../rattle/compiler/backend/bodies) after monomorphization.
- Keep [`rattle/compiler/backend/build/src/config.rt`](../rattle/compiler/backend/build/src/config.rt)'s `Generator::{Baseline, Quick, Optimizing}` untouched so x86-64 proofs are unaffected.
- Add a separate driver entry point in [`rattle/compiler/cli`](../rattle/compiler/cli) / [`rattle/compiler/driver`](../rattle/compiler/driver) that emits `.ptx` files for `#[kernel]` items and records their `KernelAbi` metadata.
- Explicitly refuse any attempt to pass PTX output to [`rattle/compiler/backend/link`](../rattle/compiler/backend/link) or claim an A3 `IsBuiltFrom` verdict for a GPU kernel.

## 4. Host-side runtime and `stack/gpu` promotion plan

`rattle/examples/ptx-host/` (PR `#987`) is a standalone zero-dependency Rust crate (`std`-only, empty `[workspace]`) that validates:

- Dynamic loading of `libcuda.so.1` (Linux) and `nvcuda.dll` (Windows) with zero link-time dependency on the CUDA toolkit, returning `CudaError::DriverUnavailable` cleanly when no GPU is present.
- Context creation, device capability query, `CudaModule`, `CudaFunction`, reusable `DeviceBuffer<T>`, context-ownership checks (`ContextMismatch`), overflow-safe launch validation, synchronous and async launch helpers, and `cuCtxSynchronize`.
- Live RTX 5070 (`sm_120`, driver `616.64`, CUDA `13.3`) bit-exact execution across `count = [0, 1, 3, 256, 300, 10000]` with a 37-element `0xDEAD_BEEF` sentinel tail, subnormals, signed zeros, and bandwidth benchmarks (`531.2 GB/s` add / `544.3 GB/s` axpy at `sm_70`, `515.9 GB/s` / `524.0 GB/s` at `sm_120`, `16M × 3 × 4 = 192 MiB`).

To promote it into `stack/gpu` (following [`stack/README.md`](../stack/README.md)'s rules — Rattle's Rust dialect `.rs`, `std`-only, pure logic separated from I/O, tests matching every module claim):

1. **Split pure vs FFI crates**:
   - `stack/gpu-core` (pure, zero `unsafe`): `Dim3`, `LaunchConfig`, `LaunchError`, `DeviceSliceSpec`, `overflow_safe_blocks`, `checked_byte_len`, `PtxTarget`, `KernelAbi`, and PTX formatting helpers. Runnable and testable in every CI job without a GPU.
   - `stack/gpu` (FFI boundary): dynamic loader (`nvcuda.dll` / `libcuda.so.1`), RAII handles, and typed `unsafe extern "system"` declarations whose contracts are explicitly marked as A1 axioms.
2. **Add production CUDA Driver API primitives** (beyond `#987`'s default-stream MVP):
   - **Streams (`CUstream`)**: `CudaStream::new` (`cuStreamCreate`), `sync` (`cuStreamSynchronize`), `wait_event` (`cuStreamWaitEvent`), `destroy` (`cuStreamDestroy_v2`), replacing the hardcoded `ptr::null_mut()` stream in `cuda_driver.rs` (PR `#987`).
   - **Events (`CUevent`)**: `CudaEvent::new` (`cuEventCreate`), `record` (`cuEventRecord`), `sync` (`cuEventSynchronize`), `elapsed_ms` (`cuEventElapsedTime`) for async ordering and kernel timing without global `cuCtxSynchronize`.
   - **Pinned host memory**: `PinnedBuffer<T>` wrapping `cuMemHostAlloc` / `cuMemFreeHost` (page-locked, sealed `DeviceElement`, explicit drop order before `CudaContextInner`).
   - **Async copies**: `copy_from_pinned_async` (`cuMemcpyHtoDAsync_v2`) and `copy_to_pinned_async` (`cuMemcpyDtoHAsync_v2`) tied to a `CudaStream` and tracking lifetime so the host buffer cannot be dropped or mutated until the stream/event synchronizes.
3. **FFI contracts for NVIDIA libraries and PyTorch (`#26`) — no CUDA clone**:
   - **cuBLAS / cuDNN / NCCL**: Optional dynamically loaded wrappers (`libcublas.so`, `libcudnn.so`, `libnccl.so`) living in separate opt-in modules so users who only need PTX kernels do not expand their axiom set. Each call is a thin `unsafe extern` binding taking raw `CUdeviceptr`, element counts, dtype, and `CUstream`; its contract is printed in `NAME.verdict.axioms` (per [`rattle/docs/THREAT_MODEL.md`](../rattle/docs/THREAT_MODEL.md) and [`rattle/compiler/backend/abi/ffi/README.md`](../rattle/compiler/backend/abi/ffi/README.md)). Rattle does not reimplement GEMM, convolution, or collective communication libraries.
   - **PyTorch custom operators (`#26`, [`0075-python-interop.md`](0075-python-interop.md))**: Step 3 of `#26` exchanges CUDA tensors via **DLPack** (`kDLCUDA`, pointer, shape, stride, dtype, device ordinal, stream). `stack/gpu` exposes an unchecked-boundary constructor `DeviceSlice::from_dlpack` (requiring caller/binding verification of contiguity, alignment, device match, non-aliasing, and lifetime during the stream op) so Rattle `#[kernel]` functions run directly on PyTorch-allocated CUDA buffers without copying.

## 5. Staged delivery plan and `compute-nvidia` flip criteria

Current entry in [`FUNCTIONALITY-CHECKLIST.yaml`](../FUNCTIONALITY-CHECKLIST.yaml) (lines 1823–1828):

```yaml
  - id: compute-nvidia
    area: compute
    feature: "Run kernels on NVIDIA GPUs (CUDA-compatible PTX, not a CUDA clone)"
    rust: "rust-cuda, cudarc"
    openrattle: "No"
    issue: 297
```

Per [`FUNCTIONALITY-CHECKLIST.yaml`](../FUNCTIONALITY-CHECKLIST.yaml)'s rules, the row is append-only and flips from `"No"` to `"Yes"` only when the whole feature works and a test proves it — with `origin: fork`, `evidence`, `test_file`, `test_name`, and `achieved_at`, verified by `python3 -B .github/scripts/functionality_checklist.py --fix` and `--check`.

### Stages

| Stage | Deliverable | Hardware / host needed | Verification gate |
|---|---|---|---|
| **G0** | Merge PRs `#883`, `#888`, `#915`, `#987`, `#988` (research examples, Lean/AnTT models, `ptx-host`, RTX 5070 co-sim) and accept this RFC | None for RFC; CPU for unit/Lean tests; NVIDIA GPU for silicon re-runs | Pure host tests, `lake exe ptx-cosim --self-test`, `run_cosim.py --lean-only`, AnTT check |
| **G1** | `core::gpu` types (`DevicePtr`, `DeviceSlice`, `DeviceElement`, phase-1 intrinsics) + `#[kernel]` attribute + front-end subset rejections (heap, panic, I/O, `dyn`, recursion, TLS, host pointers) | **Linux x86-64** to build the full Rattle compiler (32 GiB RAM, Bazelisk, gcc, rustup) | Compile-fail tests rejecting each forbidden construct and CPU-pointer-to-kernel calls; positive MIR tests |
| **G2** | `rattle/compiler/backend/ptx/` lowering phase-1 MIR → PTX 8.0 / `sm_70` (default) and PTX 9.0 / `sm_120` (native), plus CLI emission flag and `rattle link` refusal | Linux x86-64 compiler build; CPU for PTX text golden checks; NVIDIA GPU / `ptxas` for assembly & silicon | Golden PTX snapshot tests in CI; `ptxas` offline check (`sm_75` / `sm_120`) and `cuModuleLoadData` + bit-exact `vector_add` / `vector_scale` / `vector_axpy` run on silicon |
| **G3** | Promote `rattle/examples/ptx-host` into `stack/gpu-core` + `stack/gpu` with `CUstream`, `CUevent`, `PinnedBuffer`, async copies, and end-to-end Rattle-compiled `#[kernel]` launched from Rattle host code | Linux x86-64 compiler + Linux NVIDIA GPU (also covers the currently untested `libcuda.so.1` path) | End-to-end test: compile `#[kernel] fn vector_add` from `.rt` → `.ptx`, load and run on GPU via `stack/gpu`, bit-exact vs CPU, sentinel tail untouched |
| **G4** (phase 2) | Extend `core::gpu` + `rattle/compiler/mir/src/operator.rt` + `orderings.rt` with 5-variant device `Ordering`, `gpu::Scope`, `shared_array`, `sync_threads` (`bar.sync`), `warp_shuffle_sync` (`shfl.sync`), and extend Lean/AnTT PTX model + logic for race freedom and barrier uniformity (plus optional cuBLAS/cuDNN/NCCL and `#26` DLPack bindings) | Linux x86-64 compiler + Lean/AnTT + NVIDIA GPU | Lean + AnTT proofs on reduction/shared-memory kernels; co-sim against real GPU; negative tests catching racy/divergent kernels |

### Exact criteria to flip `compute-nvidia` to `"Yes"`

`compute-nvidia` flips to `"Yes"` after **G3** completes (phase-1 end-to-end CUDA-compatible PTX execution from Rattle source), **not** on G0 alone:

1. A real `#[kernel]` Rattle function (`.rt` source, e.g., `vector_add` / `vector_axpy`) is compiled by `rattle` itself through `rattle/compiler/backend/ptx/` into valid PTX 8.0 / `sm_70` (and optionally PTX 9.0 / `sm_120`), not emitted from hand-written Rust template strings.
2. Forbidden constructs (CPU pointers passed to kernels, heap allocation, panics, OS I/O, `dyn`, recursion) are rejected at compile time with targeted tests.
3. `stack/gpu` loads the emitted PTX at runtime via `libcuda.so.1` / `nvcuda.dll` with streams, events, pinned buffers, and async copies, and runs the kernel end-to-end on real NVIDIA hardware with bit-exact output and untouched sentinel tails (including `count = 0` and non-multiple-of-block-size counts).
4. Both Windows (`nvcuda.dll`) and Linux (`libcuda.so.1`) compilation/runtime paths have been exercised at least once (PRs `#987`/`#988` exercised Windows + RTX 5070 only; Linux `libcuda.so.1` remains unverified).
5. [`rattle/docs/THREAT_MODEL.md`](../rattle/docs/THREAT_MODEL.md) and [`rattle/docs/THREAT_MODEL_DETAILS.md`](../rattle/docs/THREAT_MODEL_DETAILS.md) are updated in the implementing PRs to list every new trusted component below.
6. The `compute-nvidia` row explicitly records the A1 status and documents phase-2 gaps (shared memory, barriers, scoped atomics, race-freedom proofs) in `reason` — or leaves advanced proof claims tracked in a dedicated follow-up checklist row if desired.

> **Honest environment constraint**: Building the full Rattle compiler (`rattle/`) requires **x86-64 Linux** (AVX2, 32 GiB RAM, Bazelisk, gcc, rustup, multi-hour build; see [`rattle/README.md`](../rattle/README.md) and [`README.md`](../README.md)). Hosted GitHub Actions CI runners have **no NVIDIA GPUs**. Therefore, CI validates only CPU-only paths: pure `stack/gpu-core` unit tests, PTX text golden tests, `stack/gpu` driver-unavailable skip paths, Lean `ptx-model` self-tests / `--lean-only` co-sim, and AnTT checks. Contributors with physical NVIDIA GPUs execute and report the silicon verification runs (and record GPU model, compute capability, driver version, `ptxas` version, and exact command outputs, as in `rattle/examples/ptx-host/README.md` (PR `#987`)).

# Soundness and the trusted base

AnTT's kernel and proof checker ([`antt/README.md`](../antt/README.md)) and Rattle's x86-64 A3 theorems ([`IsBuiltFrom`](../rattle/compiler/backend/codegen/specs/Program.antt), [`IsCompiledFrom`](../rattle/compiler/backend/refinement/README.md)) do **not** change. Nothing in this RFC allows an unproved PTX kernel to masquerade as an A3 x86-64 binary: `rattle/compiler/backend/link` refuses PTX artifacts, and host CUDA calls go through explicit `unsafe extern` FFI blocks whose axioms are printed to `NAME.verdict.axioms` (per [`rattle/docs/THREAT_MODEL.md`](../rattle/docs/THREAT_MODEL.md), "With foreign code").

### Added to the trusted base (all must be added to `rattle/docs/THREAT_MODEL.md` in implementing PRs)

1. **The PTX backend emitter (`rattle/compiler/backend/ptx/`)**: Unproved compiler code translating monomorphic MIR into PTX text. A bug in register allocation/mapping, parameter ordering, `cvta.to.global.u64`, rounding modifiers (`.rn` vs `.ftz`), or control-flow lowering can emit a PTX kernel that disagrees with its proved MIR.
2. **The vendor PTX→SASS compiler (`ptxas` and the driver JIT)**: Closed-source translation from virtual PTX ISA to GPU machine code (SASS). A miscompilation or silent floating-point contraction breaks the kernel claim.
3. **The CUDA driver (`libcuda.so.1` / `nvcuda.dll`)**: Context management, memory allocation, module loading, stream/event ordering, copies, and launch dispatch.
4. **GPU firmware**: Command processor, scheduler, power/clock management, and memory-controller microcode.
5. **GPU hardware**: Execution units, IEEE-754 rounding/subnormal handling, caches, warp scheduler, and hardware enforcement of the PTX memory consistency model.
6. **Driver and library FFI axioms**: Every `unsafe extern` declaration in `stack/gpu` (CUDA Driver API, `dlopen`/`dlsym`/`LoadLibraryA`/`GetProcAddress`, and opt-in cuBLAS/cuDNN/NCCL/DLPack bindings). Per [`THREAT_MODEL.md`](../rattle/docs/THREAT_MODEL.md), one false FFI axiom voids every guarantee for any program that imports it.
7. **The PTX virtual-ISA model**: Hand-written Lean and AnTT specifications of PTX instructions and (in phase 2) scoped memory ordering and barrier semantics. A modeling mistake can make a false kernel theorem provable. Note also the AnTT companion limit documented in PR `#915`: its current `antt/` project enables the `nat` native extension (accepting `nat` arithmetic under native-extension trust) and uses an explicit recursion `fuel` budget, so it is not yet a standalone kernel proof of equivalence to the Lean model or real hardware.

### Removed from the trusted base

Nothing is removed from the existing trusted base.

### What remains proved

- **Phase 1 (MVP)**: For any `#[kernel]` compiled with a verdict, MIR-level **totality / panic freedom** (`#[total]`, no `Abort`), **bounds safety** (every `DeviceSlice<T>` access stays within `len` for all thread indices under the kernel's `requires`), and **type-distinctness** (host pointers cannot enter kernels). The host side retains Rust/Rattle ownership guarantees over `DeviceBuffer<T>` lifetimes and exclusive `&mut` writes, conditional on the driver FFI axioms.
- **Phase 2 (logic extension)**: Under the formal scoped PTX model (building on `ptx-model/` and Lustig et al., ASPLOS 2019), kernels additionally prove **data-race freedom** (no conflicting unordered accesses across threads/CTAs), **barrier uniformity** (all CTA threads reach each `bar.sync`), and **functional `ensures`** (output buffer contents equal the specification modulo proved floating-point rounding rules).
- **Why a false proof cannot pass AnTT**: Every kernel contract is still checked by the unchanged AnTT kernel against the explicit definitions of MIR and (in phase 2) the PTX model. The residual risk is a wrong model, a buggy PTX emitter, a vendor miscompile/hardware defect, or a false FFI axiom — explicitly stated at **A1**, matching `ROADMAP.yaml`.

# Drawbacks

- **No GPU hardware in free CI**: Every hardware regression requires a contributor with an NVIDIA GPU to run locally; CI can only catch compiler, Lean, AnTT, pure launch-logic, and driver-skip regressions.
- **Linux x86-64 compiler build bottleneck**: Testing real `rattle` → PTX compilation requires the multi-hour Linux x86-64 compiler build, slowing iteration compared with standalone `rattle/examples/ptx-host`.
- **A1 trust ceiling**: Even after phase-2 proofs land, closed-source `ptxas`, the driver, firmware, and hardware remain trusted.
- **Vendor spec drift**: NVIDIA revises PTX ISA versions and deprecates older offline `ptxas` targets (as already observed with CUDA 13.3 dropping offline `--gpu-name sm_70` while keeping JIT loading of `.target sm_70`).
- **Narrow initial expressiveness**: Phase 1 covers elementwise `f32`/`f64`/integer kernels; real ML performance requires phase-2 shared memory, warp shuffles, async copies, and later tensor-core (`mma`/`wgmma`) work.
- **Two memory models to maintain**: x86-TSO (`rattle/logic/`) and scoped weak PTX (phase 2) require distinct `Ordering`/scope surfaces so neither model silently weakens the other.

# Alternatives

1. **Emit LLVM IR and reuse LLVM's NVPTX backend** (like `rustc` and [`0787-llvm-backend.md`](0787-llvm-backend.md)):
   - *Pros*: Mature instruction selection, register allocation, and optimization; reuses potential future LLVM backend work.
   - *Cons*: Adds all of LLVM + NVVM/NVPTX (~millions of lines) to the trusted base instead of a small, auditable direct PTX emitter (a few thousand lines, mirroring the 259-line prototype in `ptx.rs` (PR `#987`)), ties Rattle to LLVM release churn, and still requires NVIDIA's `ptxas`/driver JIT downstream. For A1 kernels targeting a virtual ISA that already performs physical register allocation and optimization in `ptxas`, direct PTX emission is smaller and cleaner. Not permanently ruled out if complex tensor-core/vector codegen later demands LLVM's optimizer.
2. **SPIR-V first instead of PTX**:
   - *Pros*: Vendor-neutral (NVIDIA, AMD, Intel, Arm, MoltenVK) and testable on CPU in CI via Vulkan `lavapipe` (`ROADMAP.yaml`).
   - *Cons*: Reverses RFC #74's settled decision. PTX already has a published, machine-checked memory consistency model (Lustig et al., ASPLOS 2019), direct interoperability with CUDA/cuBLAS/cuDNN/NCCL and PyTorch on CUDA (`#26`), and working co-simulation/hardware evidence (`#883`, `#888`, `#915`, `#987`, `#988`). SPIR-V remains the planned **second** backend (`#299`).
3. **CUDA C++ FFI only (do nothing for PTX compilation)**:
   - *Pros*: Works today with zero new compiler work and covers libraries like cuBLAS/cuDNN/NCCL immediately.
   - *Cons*: Leaves custom kernels completely unproved (data races, out-of-bounds writes, and barrier divergence stay with the user) and leaves `compute-nvidia` permanently `"No"`. Rattle already uses FFI for vendor libraries; direct PTX emission is for user-written kernels that need proof coverage.
4. **Reimplement CUDA runtime/libraries or prove `ptxas`**:
   - Explicitly rejected by RFC #74 and `ROADMAP.yaml`: cloning CUDA is unbounded and always behind; `ptxas` is closed-source.

# Prior art

| Prior art | What it does | What this RFC takes / rejects |
|---|---|---|
| `rustc` `nvptx64-nvidia-cuda` target | Compiles ordinary Rust functions from MIR to PTX via LLVM | Takes ordinary `#[kernel]` functions compiled from MIR with a distinct device ABI; defers LLVM NVPTX in favor of a smaller direct PTX emitter |
| Rust-CUDA (`rustc_codegen_nvvm`, `cust`) | Compiles Rust kernels to PTX via NVVM under `no_std`/no-heap/no-unwind rules | Takes kernel subset restrictions (no heap, no unwinding, no OS I/O); avoids NVVM dependency |
| `cudarc` | Safe Rust wrapper over the CUDA Driver API (dynamic loading, `CudaSlice`, streams, events, async copies), used by `candle` | Direct blueprint for `stack/gpu`: dynamic `libcuda`/`nvcuda` loading, context affinity, typed device buffers, stream/event APIs |
| CubeCL (from Burn) | Single kernel source compiled to CUDA, ROCm, and WebGPU | Informs keeping `core::gpu` intrinsics (`thread_index_x`, `sync_threads`, `shared_array`) backend-neutral for later SPIR-V / HIP backends (`#298`, `#299`) |
| Lustig, Sahasrabuddhe, and Giroux (ASPLOS 2019), *"A Formal Analysis of the NVIDIA PTX Memory Consistency Model"* | Machine-checked formalization of PTX's scoped memory model | Basis for phase-2 device `Ordering`, `gpu::Scope` (`cta`, `gpu`, `sys`), and race-freedom semantics |
| GPUVerify (Betts et al., OOPSLA 2012) | Automated verification of CUDA/OpenCL kernels for data-race freedom and barrier divergence | Defines the two core phase-2 kernel safety obligations beyond bounds: race freedom and barrier uniformity |
| VerCors (Blom, Huisman, et al.) | Deductive separation-logic verification of CUDA/OpenCL kernels with per-thread permissions | Precedent for expressing thread-indexed buffer ownership and functional `ensures` without runtime checks |

# Unresolved questions

1. **Exact CLI flag and target triple**: `--target nvptx64-rattle-ptx --ptx-arch sm_70` vs a separate `rattle ptx` subcommand. Settled in G2 PR.
2. **How race freedom is spelled in contracts** (carried over from RFC #74): built-in clause (`race_free`), implicit obligation on every `#[kernel]`, or permission predicates reusing Rattle's existing ghost-ownership logic. Settled before G4.
3. **Device `Ordering` API**: whether `core::sync::atomic::Ordering` itself gains a target-checked distinction in MIR (changing `rattle/compiler/mir/src/operator.rt` globally) or `core::gpu::AtomicOrdering` stays separate so x86-TSO proofs are untouched. Settled before G4.
4. **AnTT ↔ Lean equivalence for `ptx-model`**: whether phase 2 keeps Lean as the primary co-simulated reference and restricts the AnTT model to trusted definitions, or removes the native-`nat` extension and `fuel` gap documented in `#915`.
5. **Cross-platform `#[kernel]` parameter structs**: exact `#[repr(C)]` kernel-struct rules (depends on `lang-repr-c`, `#229`) and whether `DeviceSlice<T>` keeps a `u32` or `u64` length field on device (a `u64` avoids 4 GiB caps at the cost of extra `.param` space).
6. **Multi-GPU and NCCL scope**: whether NCCL wrappers live inside `stack/gpu` or a separate `stack/nccl` crate (keeps single-GPU builds free of NCCL axioms).
7. **Tensor cores and fast math**: whether future opt-in `mma`/`wgmma` or `.ftz`/`.approx` intrinsics belong in a separate `core::gpu::fast` namespace with explicit error-bound specs (building on [`rattle/logic/floats`](../rattle/logic/floats)).
8. **CI hardware testing**: whether a self-hosted runner or scheduled contributor matrix is eventually added for Linux `libcuda.so.1` and non-Blackwell GPU architectures (Volta/Ampere/Ada/Hopper).
9. **Reconciling `core::gpu` vs `Simd<T, N>`**: whether warp-level lane reasoning reuses [`rattle/library/core/src/simd/vector.rt`](../rattle/library/core/src/simd/vector.rt) contracts or introduces a separate warp predicate model.

# Revisions

- 2026-12-21: first draft (step 3 design for `#22` and `#297`, building on RFC #74 and PRs `#883`, `#888`, `#915`, `#987`, `#988`).
