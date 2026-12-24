- Start date: 2026-12-22
- RFC PR: [#1309](https://github.com/openrattleorg/rattle/pull/1309)
- Tracking issue: [#126](https://github.com/openrattleorg/rattle/issues/126)
- Status: not going ahead in the runtime. See the [decision on #126](https://github.com/openrattleorg/rattle/issues/126) of 2026-12-23.

# Summary

Keep the silent `int3; ud2`. The launcher can explain a `SIGTRAP` after the program stops, without changing the runtime, the trace or the filter. If the program printed no panic message, `cargo rattle run`, `test` and `bench` can suggest a stack, heap or other runtime limit. A program's own `breakpoint()` can raise the same signal.

## Why the write can prevent the trap

Consider one thread. It overflows, ignores `SIGPIPE` successfully and issues `pwritev2` on descriptor 2. Choose `may_hang` to return true for every request and a world that never answers this write. In `Executable.antt`, `will_reply` exempts calls that size the stack, not this write. The model gives `RWF_NOWAIT` no special return rule. The same example works with flags 8 or 0.

The thread can stay at `await_reply` forever. This execution is fair under `Closed-Fair` in `Properties.antt` because a blocked thread need not take a step. It never reaches `int3`. Allowing a short or failed write does not help when the call never returns.

In `Guarantee.antt`, `apart_from_reports` adds the assumption that a report returns only for claims with `may_panic` set. Overflow is allowed even when `may_panic` is false. For example, `the_heap_need_not_be_full` in `Endings.antt` proves that such a claim permits a heap overflow. Assuming the diagnostic returns would add a condition to every termination guarantee. A new RFC can revisit the runtime if the model gains a call proved to return.

## Original proposal

The rest of this RFC records the proposal that failed the progress check. It does not describe a change to the runtime.

The proposal was a generic `fatal runtime error: overflow\n` diagnostic at the shared `Runtime::Overflow` entry, before its existing `int3; ud2` breakpoint. This RFC proposes a candidate design and proof gates. It does not implement or close the bug. VarunChopra261's proposal on [#126](https://github.com/openrattleorg/rattle/issues/126) and the discussion in [anthropics/rattle#68](https://github.com/anthropics/rattle/issues/68) motivated this draft.

# Motivation

`Runtime::Overflow` handles stack, heap, type, table, startup, and unsupported paths. Today the process dies of `SIGTRAP`, which a shell reports as exit status 133, and standard error stays empty. The user sees a program that stopped with no explanation. A generic line would say that the runtime ran out of room, which is always true at this entry. A stack-only message would mislabel other paths, so it is later work.

A diagnostic also adds observable I/O to a fatal path. The write must not replace or delay the final trap, rely on the failing stack, bypass a filter's exact syscall policy, or make an unproved claim about full pipes or terminals.

# Guide-level explanation

When an overflow reaches the shared entry, the runtime first tries to ignore `SIGPIPE` using stack-independent state. If that setup fails, it skips output. Otherwise it makes one best-effort attempt to write the fixed generic message to descriptor 2. A short or failed write is acceptable. The runtime does not retry or fall back to a blocking write, and it still reaches `int3; ud2`.

The message is exactly `fatal runtime error: overflow` followed by one `\n`, 30 bytes, so the iovec's size is 30. It does not depend on MIR requesting `report`. Panic reporting remains separate. The diagnostic identifies an overflow only; naming a particular overflow cause requires later work.

# Reference-level explanation

## What descriptor 2 does

The table gives what one `pwritev2` of the message does with flags `8` (`RWF_NOWAIT`) and with flags `0`. These come from a C probe on WSL2, Linux 6.6, with `SIGPIPE` ignored. They are observations of one kernel, not a proof of Linux 6.18.

The probe wrote exactly `fatal runtime error: overflow\n`, 30 bytes, so the table's "Writes 30" is that count.

| Descriptor 2 is | flags `8` | flags `0` |
|---|---|---|
| A pipe with room | Writes 30 | Writes 30 |
| A full pipe | `EAGAIN` | Blocks until a reader reads |
| A terminal (PTY) | `EOPNOTSUPP` | Blocks when the reader doesn't read, and the probe was killed by its own two-second alarm |
| A regular file (a CI log, `2> file`) | `EOPNOTSUPP` | Writes 30 |
| `/dev/null` | Writes 30 | Writes 30 |
| A Unix socket | Writes 30 | Writes 30 |
| A closed descriptor | `EBADF` | `EBADF` |

So the flags-8 candidate loses the message on a terminal and on a regular file, which are where most people read it, and the flags-0 form may wait forever on a full pipe. Neither form alone meets both goals. The design choice is between a message that may be lost and one that may hang, and the proof work has to say which one we accept.

## Candidate runtime behavior

`Runtime::Overflow` is installed in `rattle/compiler/backend/runtime/src/lib.rt`; `breakpoint()` emits `int3; ud2`. In contrast, `report::code()` writes one iovec stored at `rsp-16` and `rsp-8`, and the compiler includes that routine only when MIR wants `report`. The overflow candidate must not use that stack layout or depend on that routine.

The candidate uses fixed text, stack-independent storage for the text and a valid one-entry iovec, and no allocation, lock, libc call, retry, or blocking fallback. It must work before `fill_in_pointers` has run. A static iovec address and its base pointer must be proved valid in a position-independent image at that point. This RFC does not assume that a relocated read-only pointer exists before pointer filling.

Startup currently calls `fill_in_pointers` and `fills.make_tables` before ignoring `SIGPIPE` in `run_main`. An overflow can reach the shared entry earlier. The proposed path therefore installs the ignore action itself, from stack-independent state, before any output attempt. If `rt_sigaction` fails, it skips output and reaches the breakpoint. The setup's position-independent address and pre-relocation validity need proof too.

Concurrent threads can each begin an overflow attempt before the first fatal trap ends the process. Do not promise one attempt per process, a complete message, or a suffix-only report. The trap remains mandatory after any attempt.

## Filter calls and arguments

The filter the RFC means is the seccomp profile that a user installs, or that a sandbox, a container runtime, or a deployment sets around the process. The model already has a call policy for it, `IsHost.is_unfiltered` in `refinement/linux/specs/Executable.antt`, which says what such a filter must pass. No filter is written by the runtime itself.

Every filter that passes the diagnostic must allow only these exact calls and argument forms. Seccomp observes syscall registers, not the pointed-to action or iovec contents. The proof must establish those contents and their runtime provenance separately.

| Call | Syscall number | Required arguments |
|---|---:|---|
| `rt_sigaction` | 13 | `rdi=13`, which is `SIGPIPE`. `rsi` is a pointer to the static 32-byte action whose handler is `SIG_IGN`. `rdx=0`, for no old action, and `r10=8`, the `sigsetsize`. |
| `pwritev2` candidate | 328 | `rdi=2`, `rsi` is a pointer to one valid iovec, `rdx=1`, `r10=0xffffffffffffffff` (offset -1), `r8=0` (upper offset), `r9=8` (`RWF_NOWAIT`). |

The `pwritev2` arguments for descriptor and flags are narrow. Their upper register halves must be zero. The offset is the full 64-bit value -1; the upper-offset argument is zero. The filter must not grant arbitrary writes or reserve flags 8 for the runtime. An ordinary user `pwritev2` with flags 8 remains an ordinary user call, even if its register arguments and pointed-to bytes match the candidate. It must remain visible in the trace. No new assumption is needed for unused registers.

The existing report form uses the same syscall and arguments except `r9=0`. Compare that flags-0 form with the candidate. Ordinary `pwritev2` flags 8 is accepted today and must stay available to user code. `RWF_NOWAIT` is a candidate, not a universal nonblocking or PTY-compatibility guarantee.

## Trace refinement and contracts

Refinement must track each thread's runtime-overflow phases: entry, signal setup, skipped output or write attempt, and fatal trap. It must relate every reachable intermediate state in the `calls_in` trace, including setup failure, a short or failed write, an in-flight request, and a request aborted by global termination. It must preserve user events byte-for-byte and in order. It must identify the diagnostic from an actual MIR overflow witness and runtime phase, never by matching syscall arguments or diagnostic-shaped bytes alone.

Accept a bounded partial-write reply without requiring the rest of the message to be written. Do not retry to produce a suffix. Permit an in-flight diagnostic request to have no reply when global termination interrupts it. These rules do not guarantee that bytes reach a terminal or other destination.

Today overflow is a silent fatal trap in the model. This proposal changes the trusted observation boundary by adding a distinct runtime diagnostic event. The no-I/O and total contracts must state whether that trusted fatal event is included in their observations. A proof must model the choice explicitly. It must not silently erase matching events or claim the current contracts are unchanged.

## Landing gates and regression plan

Before implementation lands, prove progress in the target Linux 6.18 model and test on target hosts. Compare the full-pipe, terminal, regular-file and closed-descriptor behavior of the flags-8 candidate with the flags-0 report form, plus `SIGPIPE` and a descriptor 2 that another thread closes. The probe above covers one kernel only; the target model must justify each row it relies on. A blocking call that may never return can't be proved to reach the trap, so a form that may block needs a model argument that the claim's assumptions exclude it, or an explicit decision that the trap is not promised in that case.

The implementation and proof must also cover startup overflow before pointer filling, setup failure, short writes, requests without replies, concurrent overflowing threads, and preservation of a user call identical to the runtime call. Keep proof coverage and executable coverage separate. `runtime:runtime_test` is a `theorem_test`, which proves the runtime crate without building or running its code, so it covers proofs only. Executable regressions must build and run real binaries, as the existing configuration overflow cases do for the stack, table and spawn paths, and a new case for startup and deep types. The type-depth case in `rattle/tests/config/limits.sh` runs the interpreter, so it shows MIR behavior, not the compiled runtime. Check dialect and diagnostic-message behavior with a real binary, as `rattle/tests/dialect/panic_thread` does for panic text. Check that each filter grants exactly the calls and arguments above, not arbitrary writes.

Terminal and regular-file support remain real drawbacks and open design choices. If the target model cannot prove progress without a new assumption, return for design review. Do not weaken the model, add an unproved assumption, or claim the runtime is fixed.

# Soundness and the trusted base

This RFC changes no trusted file and establishes no soundness result. Any implementation changes the trusted runtime's observable behavior and needs a proof that preserves the fatal trap, associates diagnostic events only with real runtime overflow, and leaves user events intact. The proof must cover register arguments and the storage behind both syscall pointers. The existing Linux model and host tests must justify the write's progress claims; Linux 6.6 probes do not prove Linux 6.18 behavior. The no-I/O and total contract boundary must be updated and proved explicitly before implementation can claim those contracts.

# Drawbacks

- A fatal-path write can fail, be partial, or be interrupted by process termination.
- `RWF_NOWAIT` is refused on terminals and regular files, and is not a universal no-blocking guarantee. With flags 0, a full pipe can block forever.
- Early startup needs valid stack-independent, position-independent state before pointer relocation.
- The new event affects trace refinement and the meaning of no-I/O and total contracts.

# Alternatives

- Keep the silent trap. This avoids new I/O and proof obligations but leaves users without a generic overflow diagnostic.
- Report only stack overflow. This is out of scope because `Runtime::Overflow` is shared by other failure paths.
- Use the flags-0 report form. It writes to a regular file, but on a full pipe or a terminal it can wait forever, which loses the trap.
- Use the flags-8 `RWF_NOWAIT` form always. It did not wait in the probe, but the model does not guarantee a reply. The terminal and the regular file both lost the message.
- Poll descriptor 2 for writability with a zero timeout, then write with flags 0 only if it is ready. It keeps the message on more descriptors, but a ready descriptor may still block, since readiness says a write of some size can proceed, not that this one won't wait, and it adds a third syscall and its own proof.
- Write with flags 8, and if that fails with `EOPNOTSUPP`, write with flags 0. It reaches terminals and files, but that fallback may block, so it takes the trap's risk back.

# Prior art

The design starts from VarunChopra261's proposal on Open Rattle #126 and the upstream discussion in anthropics/rattle#68. Those discussions motivate the generic fatal message and best-effort output. They do not prove syscall progress or trace refinement.

# Questions at the time of the proposal

- Which form do we accept, given that flags 8 loses the message on a terminal and a regular file, and flags 0 may hang on a full pipe?
- Can the Linux 6.18 model prove that the chosen form reaches the trap without adding an assumption?
- Should no-I/O and total contracts include the diagnostic as a trusted runtime event, or define a new observation boundary that names it?
- How should the proof expose and relate a static iovec before pointer filling while keeping all per-thread runtime phases explicit?

# Revisions

- 2026-12-22: first draft for discussion. No runtime or test changes have been made.
- 2026-12-22: review fix. `runtime:runtime_test` is a proof-only `theorem_test`, so the plan now separates proof coverage from executable regressions.
- 2026-12-22: answered review points. Added the SIGTRAP and status 133 today, the 30-byte message, the RFC PR link, the filters meant, a per-descriptor probe, the extra alternatives, and fixed the nested backticks. The terminal and full-pipe results narrow the choice, so they moved into the open questions.
- 2026-12-22: review fix. The message is 30 bytes, not 31. The terminal row with flags 0 says the probe's own alarm ended it, not `SIGPIPE`. The argument table uses plain code marks.
- 2026-12-24: recorded the decision on #126, the fair execution that never reaches the trap and why `may_panic = false` matters.
