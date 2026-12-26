# Running binaries on the model

`x86-run` runs a Linux executable or script (the guest) as a process of `../x86-user`, with this machine as the outside world. It shows that the model is enough to run real programs. The host must run Linux 6.7 or later for processes (see "The host shim" below); the modeled kernel behavior is Linux 6.18, and `--boot` runs the kernel supplied to it (Linux 7.0 in `../x86-examples/linux`).

    lake build
    .lake/build/bin/x86-run ../x86-user/examples/hello
    .lake/build/bin/x86-run /bin/ls -l

The last takes seconds, or up to a minute with a large locale file (set `LC_ALL=C`) or Ubuntu 26.04's `ls`. Below, `x86-run` means `.lake/build/bin/x86-run`. Without arguments it lists its options. It ends as the guest does, or with status 125 and a message if it has to stop.

It runs about a quarter of a million instructions a second on a Sapphire Rapids server. It needs a Haswell, Gracemont, Zen or later processor, over 1 GB of memory, a limit of at least 16 open files, and by default 9 GiB of address space (14 to start a child), of which 5.1 GiB are System V shared memory. Each thread that `--threads` allows takes 80 MiB of that memory, twice while a child starts, and the stack of a host thread, once more in each generation of children.

The guest may write files only in the box, a folder named by `--box`. There is none by default, and never more than one. For temporary files set `TMPDIR`, or use `--box /tmp` if the guest calls `tmpfile`. The box must not hold the runner, its libraries or links to them.

`sh check.sh` builds, boots a tiny kernel and compares a few runs with native ones.

`docs/DETAILS.md` says what the runner chooses, what the guest can reach and how a run differs from a native one.

`x86-run --boot KERNEL` boots Linux on the whole machine instead. `docs/BOOT.md` describes that mode; the rest of this file is about processes. Lean files are named by their paths in `X86Run`.

## What is proved

Every state that the runner holds is reached by `Step`s of the model: the loop in `Run/Main` holds a value of type `Reached` (`Run/Engine/Turn`), a state that a process reaches from an `Origin` (`Run/Engine/NewProcess`) on the processors that `Run/Host/Processor` describes. `quickKernel_eq` proves its kernel equal to `Linux.kernel`. `Reached` does not say what the host is asked or what it answers, so output and status are not proved. One run says nothing about the correctness of the guest.

The runner stops where the model has no step, an instruction needs system memory or writes a model-specific register, or a call has a bad pointer that the model does not cover or a form that the runner lacks (`docs/DETAILS.md`), and does not look for other states that are not `Modelled`.

An origin is the `Loaded` first process, or a child or next program of a state that was reached. A copy of the runner runs each child, for which the others are part of the world. A child of `vfork` gets its copy when it gives the address space back. No theorem relates these runs to one in which the children stay in the model.

## What is trusted

- `Run/Main`, to send each request to the host once and to hand back its reply, the signals from outside and the changes to mapped files, and to start a child or program at the step that announces it. `Run/Host/Program`, to find the files that `execve` loads. `Run/Words` and `Run/Engine/Vdso`, to pass data to and from the host.
- `Turn`, `State`, `Look`, `Burst` and `Setup` in `Run/Engine`, to note each request, notice and status as it is, to pass replies on unchanged and to make up only thread IDs, their refusal at the limit on threads, whether a failed mapping may have removed pages, and the values of RDTSC and RDRAND.
- Lean's compiler and run time.
- The host shim, as below.

## The host shim

Calls about the outside world (`Signature.external` in `../x86-user`) are made on the host, but `Run/Main` answers `unshare` and refuses `clone` into a control group, `vfork` at the limit on threads and a filter for all threads if another thread has one that the caller lacks. During `execve` it refuses other threads' `close`, answers their `close_range` with zero, and drops their replies that do not fit. It gives the errors of `msync` and `EBADF` in place of an error that does not fit, and corrects a wait for a child of `vfork` whose stand-in was killed first. `Run/Host/Outside` copies a request's buffers to shared pages and turns EINTR into the row's code, `host.c` has a stand-in process make the call there, and `confine.c` limits that process. `maps.c` maps the guest's files in the stand-in, and `timers.c` keeps its timers in the runner. The host shim needs Linux 6.7 or later on the host.

- The shim is trusted to answer as Linux would, except as `docs/DETAILS.md` says. The stand-in cannot reach the runner's memory beyond the shared pages. The runner's side of `host.c`, and `timers.c`, are trusted with the model's state.
- Confinement is best effort: it guards against mistakes and promises nothing about hostile code. The guest can read any file its user can, and with `--net` send it out. Run a hostile program in a virtual machine, away from a terminal.
- Confinement trusts Landlock, the table of calls and `confine.c`: the stand-in makes any listed call that `confine.c` does not refuse. Each child gets a copy of the stand-in.
