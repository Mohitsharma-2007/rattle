- Start date: 2026-12-19
- RFC PR: #200
- Tracking issue: #15

# Summary

macOS on Apple silicon, as a host for the full toolchain and as a target for proved code. As a host (A0 on the roadmap's assurance scale, ROADMAP.yaml: "Nothing about output for it; the toolchain (`antt`, `rattle`) runs there"), this makes the Bazel build and the bootstrap run on macOS arm64 and produce a native `rattle` binary; today only AnTT builds on a Mac (`antt/docs/building-on-macos.md`). As a target (A2: "The output bytes, against a processor or VM model; calls into the OS are stated assumptions", ROADMAP.yaml), it reuses the A64 processor model from #1 stage S2 and the weak-memory work from stage S6, and adds what is specific to Apple's platform: a Darwin OS model of the `libSystem` functions a program uses, since macOS has no stable system call ABI (#15); a Mach-O writer with ad-hoc code signing, required for every arm64 binary on macOS; and the differences between Apple's arm64 ABI and AAPCS64. Intel Macs are out of scope (#15; ROADMAP.yaml: "Current platforms only: Intel Macs, 32-bit x86 and 32-bit ARM are out of scope"). iOS (#18, folded into #15) builds on this as packaging. No code lands with this note.

# Motivation

Rattle builds for x86-64 Linux only. `rattle/docs/REFERENCE.md` says of the `#![targets(...)]` attribute: "That is the only target so far." The README repeats it: "We currently only support x86-64 Linux with no glibc." Proved code therefore cannot reach a Mac, and the toolchain itself does not run natively there.

The host half is half done. AnTT builds and checks its library on Apple silicon, measured on an Apple M5 Ultra under macOS 27.3: a release build of "8 min 21 s with `-j 6`, 652 MB in `target/`", and `antt check lib` in 0.5 s, ending "85 module(s), 2178 declaration(s) admitted, 0 not" (`antt/docs/building-on-macos.md`). The fork already carries the macOS support AnTT needs: the `LC_UUID` build id, the `/dev/full` skips and the process limits (FORK-CHANGES.yaml). What does not run is the rest. The full Rattle compiler "builds on x86-64 Linux" (README.md), the bootstrap wants "Bash 4.4 or later, the GNU command line tools (coreutils 8.31 or later)" and pins the musl target (`rattle/README.md`, `rattle/bootstrap/for-musl.sh`), and the Bazel toolchain pins cover Linux GNU only, `x86_64-unknown-linux-gnu` and `aarch64-unknown-linux-gnu`, with no Apple Darwin toolchain (`rattle/MODULE.bazel`). A Mac user today runs an x86-64 Linux VM for the compiler (README.md: "on a Mac an x86-64 Linux VM works").

The target half is why the issue carries S-needs-rfc. The roadmap places it in Later — "macOS (Apple silicon); iOS and iPadOS libraries | A2 on macOS; A1 for iOS libraries | #15" — and says why it stops at A2: "macOS, Windows, iOS and Android have no stable system-call ABI, so their models describe library calls (`libSystem`, `ntdll`/`kernel32`). That is why they stop at A2." (ROADMAP.yaml.) Issue #15 states the shape: "macOS has no stable system call ABI: programs must call `libSystem`. So the model is of the `libSystem` functions a program uses, not of raw system calls, and each one is an assumption to state in the threat model."

Most of the hard target work is not macOS-specific, and this note keeps the two apart so the shared work is not redone and the platform work is not under-scoped:

| Piece | Reused from #1 (AArch64 epic) | macOS-specific |
|---|---|---|
| Processor model | A64 integer model, stage S2 — started under #7 (`arm64-model/`, landed in #185) | none |
| Memory order | Relaxed memory model and threads proof, stage S6 | none; threads off until S6 |
| OS model | The neutral-core shape of stage S3 informs it | Darwin model of `libSystem` functions; no stable syscall ABI |
| Output | — | Mach-O writer; ad-hoc code signing |
| Calling convention | AAPCS64 FFI (stage S7) is the Linux-side baseline | Apple's deltas: variadics, stack argument packing |
| Host | — | Bazel build and bootstrap on macOS arm64 |

A sibling effort has started S2 under #7; this note references it but does not depend on it. The roadmap says the processor models "live in their own folders and can start now, in parallel with S1" (ROADMAP.yaml), and #7 notes that "an Apple silicon Mac works" as co-simulation hardware — Apple silicon Macs are therefore also where the shared model gets tested.

Who it helps: Mac developers, who get a native toolchain instead of a VM; anyone who wants proved code running on macOS, which today cannot exist; and iOS (#18, folded into #15), which needs "Darwin `libSystem` model, Mach-O writer, Apple arm64 ABI" from this issue and builds static-library packaging on top. What cannot be done today: all of it. There is no macOS target, no Mach-O writer, no libSystem model, and no native `rattle` binary.

# Guide-level explanation

A crate would target macOS the way it targets x86-64 Linux today, and the build would produce a Mach-O executable, ad-hoc code signed, instead of an ELF one. The roadmap already lists "Mach-O" under packaging (ROADMAP.yaml, "How the platform work fits together").

| | Today (x86-64 Linux) | With this target |
|---|---|---|
| Crate attribute | `#![targets("x86_64-linux")]` | `#![targets("aarch64-apple-darwin")]` (name proposed; see Unresolved questions) |
| Processor model | x86-64 (`x86-model/x86`) | A64, shared with #1 stage S2 (`arm64-model/`) |
| OS interface | Linux system calls, modeled in `x86-model/x86-user` | `libSystem` functions, each an assumption in the Darwin model |
| Output | ELF executable | Mach-O executable, ad-hoc code signed |
| Calling convention | System V x86-64 | Apple arm64, an AAPCS64 variant |
| Threads | yes | no until #1 stage S6 lands |
| Assurance | A3: "The output bytes, against a processor model and a kernel model" | A2: "The output bytes, against a processor or VM model; calls into the OS are stated assumptions" |

As it would look once this is done, a proved program is ordinary Rattle with the target listed. The target name is a proposal; the attribute syntax is the one in `rattle/docs/REFERENCE.md`.

```rattle
#![targets("aarch64-apple-darwin")]

#[total]
pub fn double(x: u32) -> u32
    ensures { result ≡ x + x }
{
    x * 2
}
```

A program that needs OS services reaches `libSystem` the way it reaches any foreign function today: an `unsafe extern` block (`rattle/compiler/backend/abi/ffi/README.md`), whose contract becomes an axiom that a verified build prints (`rattle/docs/THREAT_MODEL.md`: "Each foreign function's contract becomes an axiom, and one false axiom voids every guarantee, including memory safety"). Whether modeled libSystem calls stay on the foreign-code path or get one of their own is part of the Darwin model work (Unresolved questions).

Running the result: the executable runs natively on Apple silicon. Every arm64 binary on macOS must be code signed, ad-hoc at minimum (#15), so the build signs what it links; what that means for the output pipeline is under Soundness.

The host half (A0): on a Mac, the Bazel build and the bootstrap produce a native `rattle` binary. Today that needs a Linux VM; the pieces that do not work natively are named in Reference-level explanation.

# Reference-level explanation

## What exists today, and where the pieces land

The target seam is `rattle/logic/semantics/language/src/Target.antt` (a symlink into `rattle/third_party/minirust/`), which defines the `Target` record a proof is stated against: pointer size and alignment, the largest integer alignment, endianness, the widest atomic, `page_size`, and what the environment provides — `has_system_calls`, `has_mapping`, `has_threads`, `has_thread_locals`. The only instance today is `x86_64`. The semantics README says of the target: "The default, and the only one so far, is `x86_64-linux`" (`rattle/logic/semantics/README.md`). The build side hardcodes the same name: `for_the_build` in `rattle/compiler/proving/prover/src/target.rt` cites `RattleLanguage.Target.x86_64`. Naming a target end to end is #1 stage S1, and this note treats it the way the wasm note does (`rfcs/0076-wasm-target.md`, landed in #76).

The backend is shaped for one architecture: `rattle/compiler/backend/README.md` — "A preset chooses its passes and its code generator"; `x86/` holds "x86-64's instructions, their bytes and the assembler"; `abi/` holds "Layouts, the tables that generic code reads, and foreign calls"; and `object/`, `link/`, `runtime/` are "Object files, the linker, and the code that every executable has". Today those are ELF-shaped: the link lemmas import the model's ELF parser (`rattle/compiler/backend/link/lemmas/Loadable.antt`: "from X86User.Abi.Elf use isElf, parse"), and the runtime's platform layer is "Linux's system calls on x86-64" (`rattle/compiler/backend/runtime/src/linux.rt`).

The theorem is per-target: `rattle/compiler/backend/refinement/README.md` defines `IsCompiledFrom`, "the theorem that each backend's source proves about a verified build's executable, which carries those contracts down to a process on our model of x86-64 and Linux". A macOS generator needs the analogous theorem against the A64 model and the libSystem assumptions.

One seam is worth naming early: `Target.antt` says of `is_report`, "The system call that shows a panic's text. Every target has it, and a platform's row may do nothing." On macOS the report is a `libSystem` write, not a system call; the row is where that lands.

## Shared with #1: the A64 model and weak memory

Stage S2 is "A64 integer model in Lean with an AnTT twin, co-simulated against hardware and Sail-arm" (#1 stage table; 8–14 person-weeks). #1's rules for it: "The A64 model gets the same testing bar as x86: Sail-arm as an oracle plus runs on real chips"; "Armv8.1 LSE atomics are the baseline, because LL/SC can fail without bound"; "Use a 4 KiB page size at first, with a check at entry." The sibling effort under #7 has started it: `arm64-model/` (landed in #185) is a standalone Lean package covering ADD/SUB, MOVZ/MOVK, LDR/STR and B/BL/RET, with co-simulation still to do. This note references that work but does not depend on it.

Stage S6 is "Relaxed memory model and a new threads proof" (16–40 person-weeks). #1's rule: "No threads on ARM until S6. Reusing the TSO proof would prove ARM code against the wrong memory order." The roadmap agrees: "Threads stay off on those targets until #1 stage S6 lands" (ROADMAP.yaml). So the first macOS cut is single-threaded: `has_threads` and `has_thread_locals` are the seam, set false at first, which turns off `spawn`, `wait` and `wake` (as for wasm, `rfcs/0076-wasm-target.md`).

Apple silicon Macs double as test hardware for the shared model: #7 says "Co-simulate them on a real ARM64 machine (an Apple silicon Mac works)", and the roadmap's Tier 2 already promises "macOS arm64 (AnTT release build)" (ROADMAP.yaml). The host port below makes that hardware useful for the whole toolchain.

## The Darwin model: libSystem, not system calls

Why library calls: #15 — "macOS has no stable system call ABI: programs must call `libSystem`. So the model is of the `libSystem` functions a program uses, not of raw system calls, and each one is an assumption to state in the threat model." ROADMAP.yaml — "macOS, Windows, iOS and Android have no stable system-call ABI, so their models describe library calls (`libSystem`, `ntdll`/`kernel32`). That is why they stop at A2."

The shape is the one `x86-model/x86-user/README.md` states for Linux: "This is an interface. Programs are proved against it, and an operating system has to be shown separately to match it. Nothing here proves that of any system." The Darwin model is the same kind of interface one level up: a program calls a documented libSystem function, the model states what that function does, programs are proved against those statements, and a macOS release has to be shown separately to match the model.

Difference from the Linux model: the Linux model describes numbered system calls under a kernel that "behaves as Linux 6.18 intends" (`rattle/docs/THREAT_MODEL.md`); the Darwin model describes library functions whose behavior Apple specifies in documentation and publishes in the Darwin sources (the XNU project and Libc at opensource.apple.com). The threat model already has the pattern for stating an assumption that nothing checks — "We assume an x86-64-v3 processor that our model covers and a kernel that behaves as Linux 6.18 intends. Nothing checks these assumptions at run time" — and the macOS restatement is the same shape: we assume an A64 processor our model covers and a macOS release that answers the modeled libSystem functions as the model states.

The `Target` record carries what the OS model needs to know: the semantics README says it gives "the page size, which a backend has to check at entry" and "says whether there are system calls, mapping, threads and thread locals" (`rattle/logic/semantics/README.md`). The Darwin row sets them per what the libSystem model provides.

Coverage pinning: like `x86/docs/COVERAGE.md` "lists what is left out" of the x86 model (`x86-model/README.md`), the Darwin model pins the libSystem subset it covers and the macOS releases it claims.

## Mach-O output and code signing

`object/`, `link/` and the runtime are ELF-shaped today (citations above), and the roadmap lists "Mach-O" first under packaging (ROADMAP.yaml, "How the platform work fits together"). What is new: a Mach-O object and executable writer beside them, and a signing step. #15: "Object and executable writer, plus ad-hoc code signing (required for every arm64 binary on macOS)."

The signing step is new trust in the pipeline: the OS loads the signed file, not the bytes the backend wrote. Under Soundness.

## The Apple arm64 ABI

#15: "Apple's arm64 ABI differs from AAPCS64 in small ways (variadics, stack argument packing)." Where it lands: `backend/abi/` holds the layouts, the tables and the foreign-call adapters; the FFI layer already handles variadic C calls — "To call a variadic function, declare it once for each list of arguments, with a `link_name` and with the types that C promotes them to" (`rattle/compiler/backend/abi/ffi/README.md`). #1's S7 is "AAPCS64 FFI" for Linux ARM64; Apple's variant is a macOS-specific delta on top of that convention.

The backend's generators share one ABI today — "All three have one ABI, one linker and one theorem, so their code can be mixed" (`rattle/compiler/backend/README.md`) — so a second architecture is a second ABI, and the code generator comes after the model, the way the wasm note sequences it.

## The host: Bazel and bootstrap on macOS arm64

What works: AnTT, measured (`antt/docs/building-on-macos.md`). What does not: the full gate — "`./devloop.sh --landing` ... uses bash 4 features and GNU `sed`, and macOS ships bash 3.2" (same file); the bootstrap's stated requirements, "Bash 4.4 or later, the GNU command line tools (coreutils 8.31 or later)", and the musl pin (`rattle/README.md`; `rattle/bootstrap/for-musl.sh` pins `x86_64-unknown-linux-musl` and `-Clinker=rust-lld`); and the Bazel toolchain pins, which cover Linux GNU only (`x86_64-unknown-linux-gnu` and `aarch64-unknown-linux-gnu`) with no Apple Darwin toolchain (`rattle/MODULE.bazel`).

The work: `aarch64-apple-darwin` toolchain entries in the Bazel module, a bootstrap path that does not assume musl or GNU tools, and a landing-gate story for macOS. Tier 2 today covers only the AnTT release build on macOS arm64 (ROADMAP.yaml, Tiers), and the assurance level for the host goal is A0: "Nothing about output for it; the toolchain (`antt`, `rattle`) runs there | Any host AnTT builds on" (ROADMAP.yaml).

#15's order: "The host goal can start now and doesn't depend on #1."

## Plan in reviewable steps

1. This design note. No hardware, no code. This PR.
2. The host port: Bazel toolchains and bootstrap on macOS arm64, a native `rattle` binary (A0). Independent of #1 (#15). Needs Apple silicon hardware to develop and test on.
3. The A64 model (#1 S2, #7): shared, own folder, starts now (ROADMAP.yaml). Co-simulation on real ARM64 hardware — "an Apple silicon Mac works" (#7).
4. Stage S1 work: `aarch64-apple-darwin` listable in `#![targets(...)]` and carried end to end, pointer width included. Waits on #1 stage S1, as for wasm.
5. The Darwin libSystem model: the functions the runtime and programs use, each with a stated contract; settles which libSystem subset the first cut covers.
6. Mach-O output: object and executable writer, the signing step, and the Apple ABI tables; the code generator against the A64 model, dev-style first, run on real Apple silicon hardware and compared against the model.
7. The refinement theorem against the A64 model and the libSystem assumptions, and the `THREAT_MODEL.md` update in the same PRs.
8. Threads when #1 stage S6 lands; iOS (#18) packaging on top: static libraries, C ABI entry points, code signing via Xcode (#18).

Steps 2 and 3 do not wait on anything. Step 4 waits on S1; steps 5–7 integrate through it, though the model and the output writer can be built against the target's stated parameters.

# Soundness and the trusted base

This RFC changes no code and no proofs. AnTT's kernel and trusted base are untouched, and `rfcs/` is not in `.github/CODEOWNERS`, so nothing here joins the trusted base. The implementation PRs must answer, and `rattle/docs/THREAT_MODEL.md` must record:

| Question | Why it matters |
|---|---|
| Which libSystem functions enter the model, and the stated assumption for each | Each is an axiom in the sense the threat model already uses: "one false axiom voids every guarantee, including memory safety" (`rattle/docs/THREAT_MODEL.md`). A verified build prints them |
| What code signing implies for the output pipeline | The OS requires a signature on every arm64 binary (#15), so the file that runs is not the file the backend wrote. Either the claim is scoped to the pre-signature bytes and the signer is stated as trusted, or the theorem covers the signed image |
| What the A64 model's trust statement says | The x86 pattern: "We trust our models of x86 and Linux, whose Lean version is tested (often on an emulated processor) but not proven to match real systems" (`rattle/docs/THREAT_MODEL.md`). A wrong A64 model can make a true theorem about the wrong machine; #1's testing bar — Sail-arm as an oracle plus runs on real chips — is the mitigation |
| What the macOS host bootstrap adds to trust | The `rattle` executable is trusted anyway — "The final `rattle` executable is not verified, since it statically links AnTT (written in Rust) and `bootstrap.sh` builds it without checking proofs" (`rattle/bootstrap/README.md`) — and a macOS-built one adds the Apple toolchain for Mac-hosted builds |
| Which folders join CODEOWNERS | The A64 model folder and the Darwin model join the trusted base when they land, as the wasm note says of `wasm-model/`: "CODEOWNERS and the `trusted-base` check in CONTRIBUTING.yaml must cover it" |

What stops being trusted: nothing. The x86 and Linux models stay as they are; a target adds assumptions, it does not remove trust.

Why a false proof cannot pass: AnTT still checks every proof term against the same kernel. A target adds assumptions and new trusted code, not proof rules. The claim stays at the A2 boundary: "The output bytes, against a processor or VM model; calls into the OS are stated assumptions" (ROADMAP.yaml).

# Drawbacks

- A2 is less than x86's A3: libSystem is an assumption, so proofs stop at the program's edge; a macOS release that answers a modeled function differently breaks the claim, and nothing checks that at run time.
- The target waits on #1: S2 for the model, S6 for threads. The first proved macOS program is single-threaded.
- The host port is unglamorous, cross-cutting work: Bazel toolchains, bootstrap scripts, and the GNU-tools and musl assumptions named above; CI has no macOS Rattle leg today (Tier 2 is "macOS arm64 (AnTT release build)", ROADMAP.yaml).
- Ad-hoc signing ties the output pipeline to Apple's requirements, and signing off-macOS is awkward (Unresolved questions).
- Apple keeps revising: macOS releases change libSystem behavior, so the model pins a subset and must be re-checked per release claim.
- Intel Macs are out of scope (#15; ROADMAP.yaml: "Current platforms only: Intel Macs, 32-bit x86 and 32-bit ARM are out of scope"), so `x86_64-apple-darwin` is never covered.

# Alternatives

- Do nothing. Rattle stays x86-64 Linux only; Mac users keep the Linux-VM recipe (README.md); iOS (#18) never lands. The honest baseline.
- Host only first (A0), defer the target. #15's order allows it ("The host goal can start now"), and it is the smaller half; but the host alone does not put proved code on a Mac, and the issue tracks both.
- Wait for #1 to land before any macOS work. The issue says the host goal does not depend on #1, and the ROADMAP says the processor models "live in their own folders and can start now, in parallel with S1"; waiting would serialize work that is already parallel by design.
- Cover Intel Macs too. Out of scope by issue and ROADMAP.
- Cross-compile the target output from Linux, the way rustc cross-compiles to `aarch64-apple-darwin`. That could produce Mach-O output earlier, but the host goal still needs the native port, and the proofs still need the model and the theorem; rustc itself trusts LLVM, where this project claims output bytes against a model.

# Prior art

| Prior art | What it does | What we take from it |
|---|---|---|
| rustc's `aarch64-apple-darwin` | Tier 2 with host tools; Mach-O output; deployment target via `MACOSX_DEPLOYMENT_TARGET` (rustc platform-support docs) | A full toolchain on Apple silicon is proven feasible, and the target name. Rust trusts LLVM for output; this project's claim is different (A2, against a model) |
| Apple's public documentation and open sources | The Mach-O format, the arm64 ABI, code signing; the Darwin sources, including Libc, are published at opensource.apple.com | The specs the writers and the model are written against, as the x86 model was written against "the Intel and AMD reference manuals" (`x86-model/README.md`). #15 names the ABI differences that matter (variadics, stack argument packing) |
| Sail-arm | The A64 spec used as an oracle (#1, #7) | The testing bar for the shared A64 model |
| This repo's `x86-model/x86-user` | "This is an interface. Programs are proved against it, and an operating system has to be shown separately to match it." | The shape the Darwin model restates at the library level |
| The Windows design note (`rfcs/0190-windows-target.md`, landed in #190) | The same A2 shape for `ntdll`/`kernel32` | The sibling pattern; the two OS models should share the neutral core that #1 stage S3 splits out |

# Unresolved questions

- The target's name: `aarch64-apple-darwin`, the triple rustc and Apple tooling use, or the repo's shorter style? The only name today is `x86_64-linux` (`rattle/docs/REFERENCE.md`).
- Which libSystem functions the first model covers: the runtime's needs (startup, stack, IO for the panic report, exit) plus whatever a program imports; and whether modeled calls stay on the `unsafe extern` foreign-code path or get a dedicated form.
- Mach-O: does the backend write Mach-O directly, or emit through an external assembler/linker? The x86 path has its own assembler — "x86-64's instructions, their bytes and the assembler" (`rattle/compiler/backend/README.md`) — so direct emission is the in-house pattern.
- Code signing: ad-hoc only, or also developer-ID signing and notarization for distribution? Does the theorem cover the pre-signature bytes, the signed image, or both? Can signing happen off-macOS in CI?
- Page size: #1 picks "a 4 KiB page size at first, with a check at entry" for Linux AArch64; Apple silicon macOS uses 16 KiB pages, so the macOS row of the `Target` record and the entry check must say which the model covers.
- Threads: off until #1 S6; after S6, do pthreads arrive through libSystem, and what does the model say about them?
- iOS (#18): static-library output, C ABI entry points for Swift and Objective-C callers, and code signing via Xcode (#18) — packaging questions that sit on top of this target.
- The host gate: does the landing gate grow a macOS leg, or does Tier 2 stay AnTT-only while the target work proceeds? (`antt/docs/building-on-macos.md`: "on a Mac run `cargo test` for the crates you changed and let CI run the rest".)

# Revisions

- 2026-12-19: first draft.