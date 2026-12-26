- Start date: 2026-12-19
- RFC PR: #190
- Tracking issue: #16

# Summary

Windows x86-64 as a Rattle target, and the toolchain as a Windows host. On the roadmap's assurance scale this is A2 as a target (ROADMAP.yaml: "calls into the OS are stated assumptions") and A0 as a host ("the toolchain (`antt`, `rattle`) runs there"). This RFC covers the pieces tracking issue #16 lists: a Windows OS model of the API functions a program uses, since syscall numbers change between builds; a PE/COFF object and executable writer with import tables; the Microsoft x64 calling convention; unwinding tables, at least enough for panics and aborts; and the host build of AnTT and `rattle` on Windows. Windows ARM64 (#17) is folded into #16, and is packaging on top of this work.

# Motivation

Rattle builds for x86-64 Linux only. `rattle/docs/REFERENCE.md` says of the `#![targets(...)]` attribute: "That is the only target so far." The README repeats it: "We currently only support x86-64 Linux with no glibc." Proved code therefore cannot reach Windows at all, and the toolchain itself is not vouched for there: `antt/README.md` says "We have only extensively tested AnTT on x86-64 Linux and can't vouch for compilation on other targets."

The roadmap places both halves of this:

- **Now**: "Windows host | AnTT builds and checks its library on Windows x86-64 and ARM64 (A0)" (#16, #33).
- **Later**: "Windows x86-64 and ARM64 as targets | A2" (#16).

And it says why Windows stops at A2: "macOS, Windows, iOS and Android have no stable system-call ABI, so their models describe library calls (`libSystem`, `ntdll`/`kernel32`). That is why they stop at A2."

The work does not wait on #1. The x86-64 processor model exists and is reused as is (issue #16: "The processor model already exists, so this does not wait on #1"; `rattle/logic/semantics/language/src/Target.antt` defines the `x86_64` target record), and ROADMAP.yaml says "Windows host work (#16) and wasm don't wait on S1 either." What #1 stage S3 gives is sharing: S3 is "Split the Linux model into a neutral core plus arch layers" (issue #1), and issue #16 says "the OS-neutral core should be shared." Host work has already started and partly landed (#83, #84, #139, and the #16 edits FORK-CHANGES.yaml records); this note says what is done and what is left, so the RFC covers both halves of the issue.

# Guide-level explanation

A crate would target Windows the way it targets x86-64 Linux today, and the build would produce a PE/COFF executable (`.exe`) instead of an ELF one. The roadmap already lists "PE/COFF" under packaging (ROADMAP.yaml, "How the platform work fits together").

| | Today (x86-64 Linux) | With this target |
|---|---|---|
| Crate attribute | `#![targets("x86_64-linux")]` | `#![targets("x86_64-windows")]` (name proposed; see Unresolved questions) |
| OS interface | Linux system calls, modeled in `x86-model/x86-user` | Windows API calls, `ntdll`/`kernel32`, each an assumption in the Windows model |
| Output | ELF executable | PE/COFF executable |
| Calling convention | System V x86-64 | Microsoft x64 |
| Threads | yes | open (see Unresolved questions) |
| Runs on | x86-64 Linux | Windows x86-64 |
| Assurance | A3: output bytes against the processor and kernel models | A2: output bytes against the processor model; API calls are stated assumptions |

As it would look once this is done, a proved program is ordinary Rattle with a Windows target listed. The target name is a proposal; the attribute syntax is the one in `rattle/docs/REFERENCE.md`.

```rattle
#![targets("x86_64-windows")]

#[total]
pub fn double(x: u32) -> u32
    ensures { result ≡ x + x }
{
    x * 2
}
```

A program that needs the OS calls the API the way it imports any foreign function today: an `unsafe extern` block (`rattle/compiler/backend/abi/ffi/README.md`), whose contract becomes an axiom that a verified build prints (`rattle/docs/THREAT_MODEL.md`, "With foreign code"). The exact spelling of a Windows API import, and whether it stays on the foreign-code path or gets one of its own, is part of this work (Unresolved questions).

Running the result: the `.exe` runs natively on Windows x86-64. The toolchain half (A0): `antt` is to build with cargo on Windows, which the experimental CI lanes try (`.github/workflows/platforms.yml`, landed in #30) and do not pass yet (see "What is left"), and `rattle` builds with Bazel once the bootstrap is ported. Today that bootstrap needs "Bash 4.4 or later, the GNU command line tools (coreutils 8.31 or later)" and "four to six hours on 12 cores with 32 GiB of memory" (`rattle/README.md`), none of which is native Windows yet.

# Reference-level explanation

## Where the pieces live

`x86-model/` shows the shape a model takes here: one folder per layer, each with a Lean version and an AnTT twin. The processor layer is reused; what is new is the OS layer and the backend's output path.

| Folder | Contents | x86-64 Linux counterpart |
|---|---|---|
| `win-model/win-user` | The Windows OS model: the API functions a program uses, each an assumption; the interface programs are proved against (`lean`, `antt`) | `x86-model/x86-user` |
| `backend/pe/`, or extensions of `object/` and `link/` | COFF object writer, PE executable writer, import tables, relocations | `object/`, `link/` (ELF) |
| `backend/abi/` and `codegen/` | The Microsoft x64 convention: register classes, shadow space, stack layout | the ABI tables and generators today |
| `backend/runtime/` (Windows form) | Startup, threads and memory over the API model | `runtime/` (vDSO, futex, pthreads: Linux) |

Folder names are proposals; the shape is what matters. The model lives in its own folder and can start now, as ROADMAP.yaml says of the other models.

## The Windows OS model

The issue states the reason the model is at the API level: "Windows system call numbers change between builds, so programs must call `ntdll` / `kernel32`. The model is of the API functions a program uses, and each one is an assumption to state in the threat model." External sources agree: syscall numbers are undocumented and change between Windows releases, which is why production toolchains call the documented Win32 API instead (see Prior art).

The shape is the one `x86-model/x86-user/README.md` states for Linux: "An operating system supplies an `Interface` and a `Kernel` for it... Programs are proved against it, and an operating system has to be shown separately to match it. Nothing here proves that of any system." The Windows model is the same kind of interface, at the API level instead of the syscall level: a program calls a documented API function, the model states what that function does, programs are proved against those statements, and a Windows release has to be shown separately to match the model. Nothing here proves that of any release.

`rattle/docs/THREAT_MODEL.md` states the machine assumptions the same way: "We assume an x86-64-v3 processor that our model covers and a kernel that behaves as Linux 6.18 intends. Nothing checks these assumptions at run time", then lists the main ones. Restated for Windows, the shape is: we assume an x86-64 processor our model covers and a Windows release that answers the modeled API functions as the model states. Nothing checks these at run time. The main ones, adapted from the Linux list:

- The API functions a program imports behave as the model says. An import may read or modify only the memory and resources its contract allows.
- Standard input, output and error are available as the model says, the analog of "File descriptors 0, 1 and 2 are open at startup".
- The OS may limit resources, and may refuse or delay a call; an API call may block or fail as the model allows.
- No debugger is attached, and no other process modifies the program's memory, registers or executable.

The exact list belongs in `THREAT_MODEL.md` when the target lands. Each import's contract is an axiom in the sense the threat model already uses for foreign code, so a verified build prints them and one false axiom voids the guarantees, visibly.

The `Target` record carries what the OS model needs to know: `rattle/logic/semantics/language/src/Target.antt` (a symlink into `rattle/third_party/minirust/`) defines `pointer_size`, `page_size`, `has_system_calls`, `has_mapping`, `has_threads` and `has_thread_locals`, and the `x86_64` record sets them. "A proof has to hold on every target that its crate supports," the file says. A Windows target sets these per what the API model provides. The record's shape names no OS, but its values are per processor (pointer size, layout, atomics), so Windows ARM64 (#17) needs its own value on the A64 model, with the same OS fields.

The first cut models what the runtime itself needs, memory, threads, console IO and process exit, plus the imports a program declares. The model pins the API subset it covers and the Windows releases it claims, the way `x86-model/README.md` says `x86/docs/COVERAGE.md` "lists what is left out" of the x86 model. Its claims get a `CLAIM.md` in the style of `x86-model/x86/docs/CLAIM.md`.

Relation to stage S3: issue #1 splits the Linux model "into a neutral core plus arch layers", and issue #16 says "the OS-neutral core should be shared". Until S3 lands, the Windows model can mirror `x86-user`'s shape for x86-64 alone; when S3 lands, the neutral core is shared and the arch layers differ.

## The calling convention: Microsoft x64

Microsoft x64 differs from System V where the generators and the ABI tables read: four register argument slots (`rcx`, `rdx`, `r8`, `r9`) plus 32 bytes of shadow space each caller reserves, a different callee-saved set, and 16-byte stack alignment at calls. Issue #16 names the piece: "Microsoft x64 (different registers and shadow space from System V)".

Where it lands:

- `backend/abi/` holds "Layouts, the tables that generic code reads, and foreign calls" (`rattle/compiler/backend/README.md`). The layout tables are mostly target-independent; the calling-convention tables are not.
- The three generators share one ABI today: "All three have one ABI, one linker and one theorem, so their code can be mixed" (`backend/README.md`). A Windows target is a second ABI; the dev-style generator (`codegen/quick/`) comes first, as for any new target.
- The FFI layer already writes "an adapter... between the two calling conventions" for each foreign function (`abi/ffi/README.md`); the same adapter machinery is the natural home for calls between the two conventions, and for Windows API imports.

The codegen work is against a fixed assumption, x86-64 instructions with the Microsoft x64 convention, the way the wasm generator can be built against a fixed wasm32 assumption (`rfcs/0076-wasm-target.md`).

## PE/COFF output

`object/`, `link/` and the runtime are "Object files, the linker, and the code that every executable has" (`backend/README.md`), and today they are ELF-shaped: the link lemmas import the model's ELF parser (`link/lemmas/Parsing.antt` says "How the model's ELF parser reads our headers", and `Loadable.antt` imports `X86User.Abi.Elf`), and the foreign-code path describes ELF startup: `.init_array` constructors, `-z nodelete`, libc's `exit` (`abi/ffi/README.md`).

What is new:

- A COFF object writer and a PE executable writer, in the shape of the Microsoft PE/COFF specification (the format LLVM's WinCOFF writer and Go's PE writer implement; see Prior art).
- An import table for the API imports a program declares (issue #16: "Object and executable writer, and import tables"). The table must carry exactly the declared imports: an undeclared import would be foreign code with an unchecked contract, and `THREAT_MODEL.md` says each foreign contract becomes an axiom that a verified build prints.
- Base relocations, as the format requires.

The driver is trusted to "write the executable" (`THREAT_MODEL.md`, "What is trusted"); the PE path extends that code. Packaging is "Mach-O, PE/COFF, Android `.so` with JNI, iOS static libraries, wasm modules" (ROADMAP.yaml), and PE/COFF serves Windows x86-64 here and, for #17, Windows ARM64.

## Unwinding

Windows x64 unwinding is table-based: `.pdata` maps each function's address range to `.xdata` unwind info, and the OS replays the prologue to walk frames (SEH; see Prior art). Issue #16 asks for "Structured exception handling tables, at least enough for panics and aborts".

Rattle's panic behavior today is explicit: "A panic ends the process, and foreign code mustn't unwind or jump past a Rattle frame" (`abi/ffi/README.md`). So the first cut emits tables enough for the OS to walk a Rattle frame, enough for abort paths and for foreign code to see where a frame ends, and does not make Rattle panics catchable. Catching would change what a contract means, and `rfcs/README.md` reserves that for its own RFC. How minimal the tables are, and what they promise about frames foreign code walks, are Unresolved questions.

## The runtime and the refinement theorem

`runtime/` is written for Linux: its specs and proofs name the vDSO, futexes, thread spawn and system calls (`runtime/specs/Vdso.antt`, `runtime/proofs/Answers/Futex.antt`, `Root/SystemCall.antt`, `Thread/Spawn.antt`), and the foreign path says "libc starts the process, and each Rattle thread is a pthread" (`abi/ffi/README.md`). A Windows target needs a runtime whose every OS interaction is a call the Windows model states.

`backend/refinement/README.md` defines `IsCompiledFrom`, which carries contracts "down to a process on our model of x86-64 and Linux". A Windows generator needs the analogous theorem against the x86-64 machine model and the Windows API model, with the API imports as assumptions, the same ask the wasm RFC makes for its target.

End-to-end runs can start with unproved builds, as on x86 today (`backend/README.md`: with `proved = False` a crate is compiled at a time and no theorem covers it), so the pipeline can be exercised before the theorem lands.

## The host: AnTT and `rattle` on Windows

Issue #16 lists the host pieces: "Build AnTT and `rattle` on Windows (paths, Bazel, the C toolchain for `mimalloc`)".

What is done, all merged and recorded in FORK-CHANGES.yaml:

- The lanes exist: `.github/workflows/platforms.yml` builds `antt` and `antt-core` and checks the standard library on `windows-latest` and `windows-11-arm`, experimental (`continue-on-error`), landed in #30.
- Checkout works: the four paths Windows could not check out were renamed (#33, closed; "Windows checks the tree out since #33", platforms.yml), and a CI check runs it (`.github/workflows/antt.yml`, "Every tracked path can be checked out on Windows", via `.github/scripts/windows_paths.py`).
- The memory calls run over `VirtualAlloc`, behind the code that Unix runs (#83, #139; FORK-CHANGES.yaml records it under #16 for `antt/crates/antt-values/src/raw.rs` and `antt/kernels/judge/src/raw.rs`), with a test in steps of 64 KiB, "the granularity that Windows documents" (issue #16 thread).
- `antt-process-sys` and `antt-meter` build (#84), and the elaborator builds: positional reads via `seek_read`, and folders that Windows cannot hold open counted instead (`antt/crates/antt-elab/`, FORK-CHANGES.yaml, #16).
- The build id no longer reads `/proc/self/exe`, which on Windows "counts as a build of its own" (issue #16 thread): the Windows build asks the linker for a hash of the program (`antt/crates/antt/build.rs`, FORK-CHANGES.yaml, #16), and the elaborator stamps the source state (`antt/crates/antt-elab/build.rs`), so the cache can tell builds apart.

What is left:

- The lanes are red. The newest completed `platforms` run on main (run 75, 2026-12-19, read with `gh run view`; runs 69 to 73 were canceled) has both Windows jobs failing while Linux arm64 passes, and platforms.yml says why it is expected: "until a build passes there (#16, #17) a red lane is known, not a broken main."
- `antt-core` does not link while the proved kernel declares `mmap`, `munmap` and `madvise` itself (`antt/kernels/proved/store/src/raw.rs`, over miri), and `antt/docs/kernel/proved.md` describes that kernel as the second behind the wire. The issue thread agrees on the first step: "A first Windows lane that builds `antt` alone is fine while the proved kernel stays Linux-only" (noler-projects). Porting the proved kernel's raw calls is the alternative.
- `rattle` has no native Windows build: the Bazel bootstrap needs Bash and GNU coreutils (`rattle/README.md`), and the C toolchain for `mimalloc` (part of ANTT's trusted base, `antt/README.md`) has to be whatever Windows provides. A native `rattle` binary on Windows is the host's end state, the analog of #1 stage S7's "native `rattle` on ARM64 Linux".
- A0 means the toolchain runs there, nothing about output (ROADMAP.yaml). Proofs are checked by AnTT wherever it runs, so a Windows-built `antt` checks the same libraries; what differs is the host artifacts the trusted base names, caches, `mimalloc`, the toolchain, which the implementing PRs must say so in `THREAT_MODEL.md`.

Windows ARM64 (#17) is folded into this issue as packaging on top: the same OS model and PE writer with A64 codegen once #1 stage S2 lands, plus "ARM64 PE details and the Windows ARM64 calling convention" and the host build on ARM64 hardware (issue #17's table). "Most of the effort lives in those two" (#17), meaning here and #1.

## Plan in reviewable steps

1. `win-model/win-user`: the API model, the runtime's needs first plus a documented import set, in Lean with an AnTT twin, in the shape above. Independent of #1; starts now.
2. The Microsoft x64 ABI layer in `abi/` and the codegen, against a fixed x86-64 assumption. Unproved builds first.
3. The PE/COFF writer: COFF objects, the PE executable, import tables, relocations, beside `object/` and `link/`.
4. Minimal SEH tables for panics and aborts.
5. The Windows runtime, and the refinement theorem against the Windows model, with the `THREAT_MODEL.md` update in the same PRs.
6. Host: the antt-only Windows lane green; then the proved-kernel decision; then the Bazel bootstrap and a native `rattle` binary.
7. ARM64 packaging (#17) on top, after #1 stage S2.

Steps 1 to 4 do not wait on #1, since the processor model exists; step 5 integrates; step 6 runs in parallel, as ROADMAP.yaml says the host work does not wait on S1.

# Soundness and the trusted base

This RFC changes no code and no proofs. AnTT's trusted base (`antt/README.md`, "Trusted base": the fast kernel, the slow kernel checked with Aeneas, the linked crates and the toolchain) is untouched.

What the implementing PRs must add to `rattle/docs/THREAT_MODEL.md`:

| Trusted | Why |
|---|---|
| The Windows API model's statements | Each API function's contract is an assumption, printed by a verified build the way foreign-code contracts are |
| The PE/COFF writer, and the driver's PE path | The driver already "writes the executable"; a PE bug could emit bytes no proof covers |
| The import table | It must carry exactly the declared imports; an undeclared import is foreign code with an unchecked contract |
| The Windows runtime | It makes the API calls; nothing proves a Windows release matches the model, exactly as `x86-model/x86-user/README.md` says of Linux |
| The `.exe` between build and run | Nothing in the proof checks it |
| The host artifacts | Caches, `mimalloc` and the toolchain that build `antt` on Windows differ from Linux's |

What stops being trusted: nothing. The x86 and Linux models stay trusted for x86 builds; a Windows build's theorem is stated against the Windows model instead, since `IsCompiledFrom` is per-target.

Why a false proof cannot pass: proofs are checked by AnTT's kernel, which is unchanged. A target adds assumptions, not proof rules. A wrong API assumption voids every guarantee the way a wrong foreign contract does today, and shows up in the printed axioms. A wrong Windows model can only make a true theorem about the wrong machine, the same risk already accepted for x86.

What the implementation PRs must answer, which this note leaves open on purpose:

- Which `ntdll`/`kernel32` functions enter the threat model, and the exact statement of each (issue #16: each is "an assumption to state in the threat model").
- That the PE writer cannot break what `object/` and `link/` guarantee, and that the refinement theorem's Windows form says at least as much as the Linux one.
- That the SEH tables do not change panic and abort semantics: a panic still ends the process (`abi/ffi/README.md`).
- That `win-model/` joins the trusted base: CODEOWNERS and the `trusted-base` check in CONTRIBUTING.yaml must cover it, as they must for any new model folder.

The A2 boundary holds: a Windows build's proof says the program does what its MIR says and asks the API only what its contracts allow. It says nothing about what Windows does with correct requests, the roadmap's A2 row, "calls into the OS are stated assumptions".

# Drawbacks

- A2 only: Windows has no stable system-call ABI, so proofs stop at the API edge (ROADMAP.yaml).
- The API surface is large, and Microsoft changes internal behavior between releases; the model pins a subset and must track drift, as `x86-model/x86/docs/COVERAGE.md` does for x86.
- A second calling convention, a second object and executable format, and a second runtime to maintain; the three generators share one ABI today (`backend/README.md`).
- SEH tables are intricate; a wrong table makes the OS mis-walk a frame.
- Host work is broad: Bazel on Windows, the C toolchain for `mimalloc`, and the proved-kernel decision; the lanes stay experimental (`platforms.yml`), and a red lane is a known state until the build passes there.
- The issue carries E-hard: deep knowledge of the area (issue #16's labels).

# Alternatives

- **Do nothing.** Rattle stays x86-64 Linux only; the Windows lanes stay red; Windows developers cannot run proved code natively, and #17 stays folded into this issue with nothing to build on.
- **WSL.** The Linux toolchain runs under WSL today, which reaches Windows developers for the host half. But there is no native `.exe`, the proved code runs under Linux semantics, and it depends on WSL being installed. A stopgap for the host, not a target.
- **Compile through an existing toolchain** (clang-cl, the MSVC linker). It reaches Windows but drops the proofs at the language boundary. Rattle programs are libc-free (README.md: "no glibc"), so a Rattle program imports only what it declares; an external toolchain is a contrast, not a model.
- **A64 Linux first.** ROADMAP.yaml leaves the order open: "Which second target comes first, wasm32 or A64, is open for an RFC." The Windows host work proceeds either way (ROADMAP.yaml: host work and wasm don't wait on S1), and the Windows model can be written in parallel, since it lives in its own folder.

# Prior art

| Project | Takeaway |
|---|---|
| Microsoft PE/COFF specification; the Microsoft x64 calling convention | The formats and the ABI the writer and codegen implement; LLVM's compiler-writer documentation links the spec. |
| LLVM (`WinCOFFObjectWriter`, `lld-link`) | A mature COFF/PE writer and the Microsoft x64 convention in a shipping compiler. It emits for an unproved pipeline: a contrast, not a model. |
| Go's `cmd/link` PE writer | Writes COFF objects, PE executables, import tables and base relocations for Go, with Windows support since 2010; shows the format's shape in a production toolchain. |
| Rust's `x86_64-pc-windows-msvc` target | The Microsoft x64 convention and table-based unwinding (`.pdata`/`.xdata`, `RtlVirtualUnwind`) in a shipping compiler. Rust and the Windows C libraries call the documented Win32 API rather than syscalls, for the same reason this model is API-level. |
| Wine and ReactOS | Reimplement the `ntdll`/`kernel32` surface faithfully; evidence that the documented API is the stable layer a model can pin, since their compatibility work depends on it. |
| CompCert | A verified C compiler whose Windows target is the Cygwin environment, a POSIX layer over Win32, not native Win32: the closest prior art, and the reason this model works at the API level instead. |

No verified compiler we found targets native Windows directly. What worked for them is the pattern this note follows: pin a spec or a stable surface, state every outside call as an assumption, and test the model against real systems. What did not carry: none of them had to model the Win32 API itself. External details were verified by web search before citing, as in the sibling RFCs.

# Unresolved questions

- **The target's name**: `x86_64-windows`? The repo's only name today is `x86_64-linux` (`rattle/docs/REFERENCE.md`).
- **The API subset first**: the runtime's needs only, or a documented import set for programs? Which functions, and which Windows releases the model pins.
- **How programs declare API imports**: the foreign-code path with a new ABI spelling (`abi/ffi/README.md`'s `extern "C"` is System V on x86-64 today), or a dedicated mechanism? A new form needs a front-end change.
- **Unwinding depth**: minimal tables for panics and aborts, or full SEH? Catching an exception from a Rattle frame would change what a contract means (`rfcs/README.md`).
- **Threads**: `has_threads` true via the Win32 thread APIs as assumptions, or single-threaded first? The wasm RFC scoped threads out for memory-model reasons; x86-64 Windows has the same memory model as x86 Linux, so that reason does not apply, and issue #16 does not scope threads out.
- **The proved kernel on Windows**: port `antt/kernels/proved/store/src/raw.rs`, or keep the first lane `antt`-only, as the issue thread agreed?
- **The host bootstrap**: Bazel on Windows for `rattle`, or a cargo-first path like AnTT's?
- **The AnTT twin**: assumed equivalent to the Lean model, as for x86 today (`THREAT_MODEL.md`), or proved?

# Revisions

- 2026-12-19: first draft.
- 2026-12-20: review follow-up: the Windows lanes try but do not pass yet; a Windows ARM64 target needs its own `Target` value; the CI run is named.
