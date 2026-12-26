# User programs on Windows

What the Windows functions that a Rattle program can reach may do to the process that calls them, in Lean (`lean/`) and AnTT (`antt/`). This is step 1 of `../../rfcs/0190-windows-target.md`.

Windows changes its system call numbers between builds, so the model starts at the functions of `kernel32`, `ws2_32`, `iphlpapi`, `bcryptprimitives` and the synch API set. The list is closed: the functions that `std` may import and the ones that the runtime calls. The model covers 88 of them; `docs/check_lists.py` compares the lists and names the functions the backend lists but the model does not cover, with the reason.

This is an interface. A later proof about a program can rest on it, and each row is an assumption about Windows. Nothing here proves that a release of Windows matches it, and no proof uses it yet. `docs/CLAIM.md` says what is assumed and `docs/COVERAGE.md` what is left out.

## How it works

A call is two events, its start and its return, and events of other threads may come between them. `step` takes a state and an event and gives one of three answers:

| Answer | Meaning |
|---|---|
| `next` | The model allows the event. This is the state after it |
| `undefined` | The program did something that the model does not cover, such as using a closed handle. Nothing is claimed from here on |
| `impossible` | Windows did something that the model does not allow. If a real run shows it, the model is wrong |

The state keeps what decides whether a later call is right: which handles are open and of what kind, the mappings of `VirtualAlloc`, the threads and the call that each is in, Winsock's count, the last error, and answers that must not change. It does not keep what files, sockets and the console hold: a reply may have any bytes that fit.

## Reading order

Paths are under `lean/WinUser/`. The files in `antt/WinUser/` have the same names, and the same definitions but for helpers.

| File | Contents |
|---|---|
| Api, Bytes | The functions; numbers and lists |
| Signature | What a row says |
| Rows | The table, one row for each function |
| State | What is kept of a process |
| Check | Whether arguments and a reply fit a row |
| Step | The events |
| Sound, Lists, Proofs | The theorems below and their proofs |
| Tests | Small runs, and what the model says of each |

## What is proved

About the model, in Lean and in AnTT. These theorems say that the model keeps its own invariants: they are not facts about
Windows. The claim that a real Windows matches the model is the tested one in `docs/CLAIM.md`, on one machine and one build
(Windows 11 Pro, build 26300, x86-64, on 21 December 2026). No other release of Windows is claimed or tested.

- **`step_sound`, `reached_sound`**: in each state that a run reaches, no two open handles have the same number, no two mappings in use overlap, and no handle is closed while a call of another thread uses it.
- **`finish_writes`**: in a return that the model allows, what Windows wrote for a parameter lies in the buffer that the program gave for it, whether the call succeeded or not.
- **`closed_is_not_open`**: once `CloseHandle` has started, the handle is not open, until Windows gives its number again.

AnTT's names have a dash where Lean's have the first underscore. `Axioms` in Lean fails the build if a theorem rests on more than Lean's three axioms.

## Checks

| Command | What it does |
|---|---|
| `lake build` in `lean/` | Checks the proofs and runs the tests |
| `antt check --no-cache WinUser` in `antt/` | The same for AnTT |
| `python docs/check_lists.py` | Compares the functions with the backend's lists, and the two tables with each other |
| `python trace/record.py FOLDER` | On Windows: calls all 88 functions and writes what they did |
| `python trace/run_programs.py WIN-TRACE PROGRAMS FOLDER` | On Windows: records the Rattle programs of `trace/programs/` and follows each in the model |
| `lean/.lake/build/bin/win-trace FILE` | Follows a recorded run in the model |
| `python trace/plant.py WIN-TRACE FOLDER` | Changes the runs in `FOLDER` in 15 ways that are wrong, and checks that `win-trace` stops at each |

`record.py` works in a new temporary folder and on the loopback address. The traces hold no paths, names or addresses of the machine: texts are written as `x`. `trace/recorded/` has the files of one recording, so the last two commands also run on Linux. `trace/recorded/programs/` has those of four Rattle programs.

A new function needs its name in `Api`, a row in `Rows`, both in Lean and AnTT, a word in `Main.lean`'s list and a call in `record.py`. `record_program.py` reads the rows from `win-trace --rows`.
