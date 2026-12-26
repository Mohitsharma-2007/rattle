# Examples

This folder contains several examples of real-world software successfully executing on our formal model of x86 processors. Each folder has one command, `run.sh`, which fetches what it needs, runs it and compares the result with `expected`. The estimated times are for an Intel Sapphire Rapids server. The first run also builds `../x86-run`, in a few minutes on 16 cores, and may fetch Lean. Ctrl-C goes to a process on the model, which may take minutes to handle it; `Ctrl-\` ends it at once, except Java and nginx. To start afresh, delete the example's `work`.

| Example | What runs | Steps | Minutes |
|---|---|---|---|
| `linux` | Linux 7.0 boots from reset on four processors, to a shell | 52 million | 9 |
| `kvm` | The same kernel, on one processor, boots a second Linux in a virtual machine | 48 million | 15 |
| `doom` | Doom draws 70 frames | 250 million | 15 |
| `gcc` | GCC builds a ray tracer, which then runs | 230 million | 14 |
| `java` | OpenJDK, with its JIT compilers and collector | 150 million | 11 |
| `lean` | Lean checks a proof about the model | 720 million | 50 |
| `nginx` | A web server answers over TLS 1.3 | 43 million | 3 |
| `python` | CPython with threads, SQLite and NumPy | 340 million | 17 |

## What runs on the model

- `linux` and `kvm` run on the whole machine of `../x86`: firmware, kernel and programs. The loader, the clocks and the devices are outside it. They boot Linux 7.0 (the version tested), independent of the Linux 6.18 modeled by `../x86-user`. See `../x86-run/docs/BOOT.md`.
- The others run as a process of `../x86-user`: the program, its libraries and the dynamic loader. The specification of Linux handles memory, threads and signals, and your computer answers calls about files, sockets and time. See `../x86-run/README.md`. With `NATIVE=1` they run directly on your computer and give the same output.

## What a run shows

Every state is proved reachable in the model, given what those two documents trust.

- A run shows that the model can run the program, not that the program is correct or `Defined`, or that every run ends well.
- The examples are weak tests of the model's rules. Each README says what a run uses, but the expected output depends on only part of it. We ran every example but `lean` on copies of the model with rules broken on purpose, and many runs still passed. None noticed when arithmetic never set the parity flag.
- The programs that run as processes never fork or call `execve`, and none of their writes fails.
- No example exercises memory order: processes store straight to memory, and booted processors take turns and empty their buffers before the next one runs.
- The model lets a processor fetch code early, as the manuals do (`../x86/docs/MEMORY.md`, entries 37 and 38). So it also has stuck runs of programs that write code, Java among them. `x86-run` never fetches early.
- Lean asks for `io_uring`, which `x86-run` refuses and Linux by default does not.

## What you need

An x86-64 Linux host, 6.7 or later for the processes (the `linux` and `kvm` examples boot Linux 7.0), with Lean (see `../README.md`), the GNU tools, gcc, `curl` and `zstd`. `linux` and `kvm` also need make, flex, bison, bc and the headers of libelf. On Ubuntu: `apt install build-essential curl zstd flex bison bc libelf-dev`. The processes need Haswell, Gracemont, Zen or later, Landlock and 9 GiB of address space. The build needs about 1 GiB for each thread that Lean starts, so run it without `ulimit -v`. Do not use sudo. The path of this folder must have no spaces or colons.

Apart from Lean and the kernel, the programs are unmodified files of Ubuntu 26.04, under their own licenses. The kernel is built from Ubuntu's copy of its source, and `linux/run.sh ubuntu` boots Ubuntu's own. `packages` lists them with their hashes. They go to `downloads` in this folder (390 MB for all) and are unpacked in the example's `work` (2.5 GB). Set `MIRROR` to use another Ubuntu mirror or snapshot.
