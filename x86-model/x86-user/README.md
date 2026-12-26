# User programs on the x86 model

A small-step semantics for a process under Linux 6.18, in Lean (`lean/`) and antt (`antt/`, the same files and names except as `antt/README.md` lists). Linux 6.18 is the kernel behavior modeled here; it is separate from the Linux 7.0 kernel that `../x86-examples` boots and from the host running Linux 6.7 or later that `../x86-run` needs for processes.

A process is a set of threads that run the instruction trees of `../x86` on its memory system. Two things are replaced: an address space answers translations, and a specification of the kernel takes over at a system call, fault, interrupt or signal. `Machine/Step` lists every step, for any kernel. It is not the `Step` of `../x86`: no theorem here relates the two, and those of `../x86` about runs do not cover processes.

An operating system supplies an `Interface` and a `Kernel` for it. It must still set up processors as Linux does (`UserConfig`, `ThreadMode`), be entered by SYSCALL with null data segments, number its processes, and make do with the requests of `KernelReq`, whose `fork` and `exec` follow Unix.

`Linux.kernel A scope` is the kernel for an allocator `A` and the processes in `scope` (`linux` takes `Allocator.any` and `Scope.alone`), and `Loaded` is the state in which a program starts.

This is an interface. Programs are proved against it, and an operating system has to be shown separately to match it. Nothing here proves that of any system.

Build with `lake build` in `lean/` and, under `../env.sh`, `antt check X86User` in `antt/`; `Proofs/Proved` checks that each statement has a proof and, in Lean, the axioms, as in `../x86`. The Lean package is `x86-user`, imported as `X86User`. `../x86-run` runs binaries on these definitions, such as the three in `examples/`.

`examples/Steps.lean` shows how to run a file in Lean. Its header has the command. Its launch is valid, but Linux gives none like it, since `auxv` is empty.

## Reading order

Paths are under `lean/X86User/`.

| Files | Contents |
|---|---|
| Machine/: AddressSpace, UserConfig, Entry | What is mapped; how processors are set up for user code; what entering and leaving the kernel does to registers |
| Machine/: Interface, KernelProg, KernelOps, Kernel | The types that an operating system supplies, and events; kernel code as a tree of requests; single requests; the kernel as a parameter |
| Machine/: UserMachine, Pins, Step | The state of all threads; buffers that the kernel holds during a call, and races on them; every step |
| Machine/: World, Closed | The outside; a machine in a world, with its trace |
| Machine/: Modelled, Properties | The states the model covers; fairness; Defined, Partial and Total, from any state |
| Abi, Linux/: Interface, Attr, State, Choose, Monad | The numbers and flags of Linux; what it exchanges with the outside and chooses; users and groups; what it keeps; the monad it is written in, and how a call fails |
| Linux/: Kernel, Syscalls, Return | Entering the kernel, faults included; the list of system calls; finishing a call, taking signals and going back to user code |
| Linux/: Fork, Exit, WorldActions | Starting and ending threads and processes; what acts of the world do |
| Linux/External/: Signature, Checks, Rows, Replies, Marshal, FdPromises, OpenFiles, SignalRecords; Linux/Descriptors | What a row says of a call about the outside world; tests that rows share; the table of rows; how results and output hang together; how a row becomes a request and a reply; what a descriptor promises; what `dup` shares; what a `signalfd` gives; which descriptors are open |
| Linux/Mm/: PageRange, Pages, UserCopy, Stack, Placement, Allocator, Touch | Ranges of pages; changes to the space; buffers that may fault; the main thread's stack; where Linux finds room; where memory goes and when it is refused, as a parameter; first use of a page |
| The other files that Linux/Kernel needs | The remaining calls, filters, signals, faults, mapped files and the vDSO, in any order |
| Abi/Elf, Linux/Execve/ | What `execve` produces |
| Linux/: Settings, Host; Correct | The machine that runs Linux, and the hosts the claim covers; what it means for a file to be correct |
| EqUpToRest, Theorems | The theorems: valid hosts, loads, fair runs and answers exist, the interpreter is exact, and a subset suffices |
| Exec, Proofs | An interpreter, a loader and a valid host, and the proofs; not part of the definition |

A new system call needs its name and number in `Abi/Sysno`, and a row in `Linux/External/Rows` or a case in `Linux/Syscalls` or `dispatch`. Nothing checks that the calls it affects were changed. `../x86-run` lists some calls again in `X86Run/Run/Host/Outside`, and runs a newly added call on the host unless `refusedCalls` or `confine.c` refuses it.

## The world and the allocator

A process is an open system whose steps show events. The world, an I/O automaton, closes it. It hears requests and notices, replies, answers RDTSC and RDRAND, and takes steps of its own, which may act on the process: send, look at, take or steer signals, set or expire a timer, interrupt or fault a thread, order futex wakes, grow its stack, let threads end late, take descriptors or change their limit unseen, look at its mappings, or read, write or resize a mapped file.

The world says which requests it describes (`describes`), among them news that the data of a call has `changed`. It stops when the last process in the model ends, which is the moment before Linux lets go of its mappings and descriptors. The model may end the process with calls unanswered, even if their replies are due.

A world covers only runs with the acts, replies and values that it can give, so a proof says nothing of code for an error, short count or signal that the world never gives. In a fair run no thread waits for ever for a reply that the world promises (`willReply`). `../x86-demo/X86Demo/Output.lean` defines a world.

`Linux.kernel` asks the allocator `A` at the calls that map (`brk` and `mremap` included), unmap, protect, lock (but for `munlockall`), seal, advise (but for discarding, removing, freeing, guards and paging out anonymous memory) or inspect (`mincore`), probe unreached stack (`probeReadable`), or start a thread or process. New guards, names (`PR_SET_VMA`), `munlockall` and the copy for a child are only recorded (`noteChange`). `A` gives its `usual` answer or any that it `allows`, and the place named is used if it fits and no seal is in the way (`barred`). `Allocator.any`, `limited` and `grantingUpTo` choose as Linux may (`linuxAllows`), and the room below the stack depends on that. `takesHint` says when an address hint must be taken or pages grow in place (`limited` may ignore one near the heap), and `mayFind` and `mayFindHigh` where other mappings go.

- A refusal shows in the trace with the totals wanted and the allocator's error. A call that cannot fail with that error mostly returns its default error. A failure because of the size, a given place, a hole or a seal need not show.
- Errors that depend on the kind of a mapping, or on how Linux splits and counts mappings, are left to the allocator, so a refusal does not prove a lack of memory, and an allocator that refuses only for memory lets calls succeed that Linux fails.
- After a grant the world gives the thread or process its number, or refuses it. It then starts if the number is unused, the caller's process is not ending and, for a thread, no signal was due. The model sets no other limit.
- If `A` is `demandPaged`, it is also asked when the main thread's stack grows otherwise, where a refusal is SIGSEGV, and when a page is first touched, where it is SIGKILL. User code then has only the promised pages that were touched. A call touches all that it pins, and mapping a file touches its contents. `mlockall` and IRET are undefined. So is a call or handler for which the stack cannot grow, except that a probe fails. Toward a buffer that faults it may grow unasked.
- `Allocator.grantingUpTo` is not `demandPaged`. Within bounds on the pages mapped since the start, on what one call `commits` and on `mappingEnds`, it refuses no `munmap`, `shmdt`, `mprotect` of `movable` pages or of mapped ones to `PROT_READ`, unlocked `mmap` or `brk` that `hasPlace`, or probe of a stack that is whole, unlocked and sure to grow. Pages that the stack gains count as mapped. Refusing threads, processes and files is left to the world, but it may refuse `shmat`. Mappings that Linux merges, but for `joins`, and pages that a child does not inherit, still count.
  - It describes programs that seal no stack, try to read no pages without rights through a `mem` in `/proc` and map nothing where `execve` put their stack, whose System V segments keep their size, and whose fixed `mremap`, `SHM_REMAP` or fixed `mmap` that asks the world never fails.
  - `MemTotal` plus `SwapTotal`, less swap being turned off, must stay at or above the second bound, and `vm.max_map_count` two above the third plus the mappings that `execve` made. Small allocations inside Linux must succeed, `vm.overcommit_memory` must not change, and nothing outside the address space may give it `lastingAdvice`. Within the bounds, `RLIMIT_AS`, `RLIMIT_DATA` and strict overcommit must refuse nothing, and nothing may refuse the rights asked for.
- `Allocator.limited` is `demandPaged`. In each address space, it bounds the pages known to be mapped, and the private pages touched, since the start. Unmapping gives pages back, other than those that the stack gained. Stack that grows unasked is only counted. Left out are what is mapped in `Vm.bss`, and refused pages, which a process has while it ends and leaves in a space shared by `vfork`. It refuses no thread, but may refuse a mapping for want of room, or stack that is not sure to grow. That count is neither an upper nor a lower bound on the memory Linux uses.

## Statements about a file

    Correct x86Isa h allocator scope world file launch post

says: `file` can start in the world, so it is `loadable` (Linux may still refuse it, as below `Settings.lowestPage`), and however Linux loads `file` on the `Host` `h`, and whatever the allocator and the world may do, the processes stay within the model, every fair run ends, and the state of the world, the trace and the status (exited, killed or replaced) satisfy `post`.

`launch` has what the process is given, such as its path, arguments and environment. A program gets `Launch.stackBytes` of stack at the start, under 124 KiB and perhaps none, and up to `Launch.stackDepth` through faults, which its proof must follow. That Linux has the memory is assumed (L18, `pagingError`). `post` is not given the number of the process, but a world can record it in `Initial`. Only the numbers for which `Initial` holds of some state are covered. This matters for process 1, which Linux spares from most default actions of signals (`unkillable`).

`../x86-demo` proves `Correct` for the output of a compiler, which brings its own stack. The parts of `Correct` have names: `Defined` says that every state reached is `Modelled`, `Partial` adds `post` for those that have ended, and `Total` adds that fair runs end. For a program that need not end, state the same two parts, that it can `Start` and what holds from each start, with `Partial`, or `Defined` and a property of each fair `Run`.

With `isaWithin subset` in place of `x86Isa`, the process must also run only encodings in the subset. `SubsetSuffices` says that a process which is `Defined` within a subset is `Defined` under a larger set such as `x86Isa`, where each run is matched by a run within the subset, and a fair run by a fair one, through states that are alike (`EqUpToRest`). Such states have the same world, trace and status, so `Partial`, `Total` and `Correct` would carry over to `x86Isa`, which the claim is about. That last step is left to the client.

## Several processes

All processes in the model have one memory and one list of threads (`UserMachine`), which grows as threads start. The run ends with the last process, and with the status of the first.

A `Scope` says which children of `fork`, and which programs that `execve` starts, stay in the model. The others are part of the world, which hears of them: `execve` then ends the process with status `replaced`, which has the next program. So under `Scope.alone`, `Correct` says nothing of the code that a child of `fork` runs. To compare two programs, keep children in the scope or use a world that does not describe `clone`. A child of `vfork` is in the model at least until it gives the address space back.

`Linux.kernel` keeps which descriptors are open, starting with `Launch.descriptors`.

- It takes a reply with a new one only if that is the lowest free number, as far as overlapping calls let it tell, and below the known limit, so a world that owes a reply must offer an error or such a number. A world does not see the launch, so for all launches it offers an error or any number, and any limit to `getrlimit`.
- Without `Launch.lowestFds`, or after `WorldAction.forgetFds`, any unused number will do. Otherwise a call fails on a free number that its row marks as a `descriptor`, so a world for all launches offers `EBADF` as well as success.
- It also keeps the kind, access and close-on-exec mark of those it saw made, and counts those of the launch as unmarked. With `lowestFds` it keeps flags, offsets, counts and `epoll` lists while only the process holds them (`External/OpenFiles`). Apart from `Launch.refusals`, it takes no reply against that, even an error, nor, with `Launch.keepsIds`, against what calls and `Launch.auxv` have set or shown of users and groups (`Linux/Attr`).

With 0 to 2 open, and threads A and B:

- A waits in `accept`, which may hold 3. So `open` in B gives 3 or 4 (`othersHeld`). If B opens and closes 3 meanwhile, A may still get 4 (`seen`).
- A is in `pipe`, B closes 3, and A then shows 3 and 4. The close may have come after the install, so 3 is unknown (`overtaken`).
- A is closing 2, and `open` in B gives 2. The reply to A then leaves 2 open (`reused`).
- A waits on an `epoll` list that has data 7 for descriptor 4. B replaces it by 8. This wait may report 7 or 8, and A's next only 8 (`Watch.gone`).

What files hold, process numbers, process groups, signals between processes and waiting are the world's, within `isParentId`, `Linux/Children` and `Linux/Wait`. A child that the process made is there until a wait may have collected it or the action for SIGCHLD declines it (`Family`). The end of one in the model is reported after it, with its status.

## What a system must match

`docs/CLAIM.md` states the claim, `docs/COVERAGE.md` its gaps. It is tested on Linux, not proved. For a program that is not `Defined` it may end before proved code inside it starts.
