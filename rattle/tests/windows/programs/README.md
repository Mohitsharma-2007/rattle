# The example programs, run on Windows

`tests/programs` and `tests/library` have 455 programs that Bazel runs on Linux (`program_test`): each ends with a status and
prints an expected output. This folder builds each of them for Windows, runs it on a Windows machine and compares the status and
the output with the same ones that the test asks of it. [`../std`](../std/README.md) does the same for the 55 programs of
`library/std/tests`, and this folder uses its `run.ps1` and `compare.py`.

    # on Linux: COMPILER is a `rattle`, LINKER the program `link_windows`, RATTLE the folder rattle/ of the repository
    python3 build.py COMPILER LINKER RATTLE out
    # on Windows, with `out` copied over (only exe, inputs and manifest.json are needed, and a folder `cwd` that has one file):
    powershell -NoProfile -ExecutionPolicy Bypass -File run.ps1 out > results.txt
    # anywhere with Python 3:
    python3 ../std/compare.py out/manifest.json results.txt RATTLE differences.py

`build.py --linux` builds and runs the same programs for Linux, the way `program_test` does (`ulimit -s 8192`, the scratch folder or
the test's `arguments` as arguments, its `input` and `variables`), and writes `out/linux.results`. Compare that with
`../std/compare.py out/manifest.json out/linux.results RATTLE` (no fourth argument): every program gives what its test says, so
that a difference on Windows is not a mistake of this harness.

[`rattle-programs.yml`](../../../../.github/workflows/rattle-programs.yml) does the same in CI, with the compiler that is bootstrapped
each week and with `--folders`, which takes the programs of the other folders of `tests` too (`language`, `dialect` and so on).
On Linux it also runs the programs that are for Linux only, and sends a program its `signal`. It leaves out those that link C or
Rust code, name a `processor` or are tagged `manual`, and the run's summary counts them. Nothing is proved there, and only the
baseline generator is tried: the builds at the other levels, and MIR run by the interpreter, are Bazel's.

## How it works

- `list.py` reads the BUILD.bazel files (parsing them, not running them, and reading the list comprehensions that make some
  programs) and writes each `program_test` with its status, `output`, `input`, `arguments`, `variables`, `ulimits` and `signal`, and
  the crates that it needs: every `rattle_library` below it, with its root, `deps` and its `crate_edition`, `crate_features`,
  `crate_env` and `debug_assertions`. A program `name.v3` is the crate `name`, as in Bazel.
- `build.py` builds each crate once, in order: `std` for Windows and the others as they are, as `../build_check.sh` does for the
  standard library (`bump`, `arena` and the crates of the tests included). Then it builds each program with `--baseline`, as
  `../std/build.sh` does, 14 at a time, and links it with `link_windows link --unproved --target x86_64-windows`. A `genrule` that
  makes an `input` or `output` (`programs/quadratic/solve`) is run by its own `cmd`. The expected outputs are copied to
  `out/inputs`, so that `compare.py` needs nothing but the manifest.
- `../std/run.ps1` runs every `.exe` with a limit of 60 seconds. It reads three more fields of the manifest than for `std`:
  `arguments` (a list, instead of the scratch folder), `variables` (set in the process's environment) and `input_file`.
- `../std/compare.py` takes the fourth argument `differences.py`: `STATUS` (a panic ends with SIGILL, 132, on Linux, and with
  `STATUS_ILLEGAL_INSTRUCTION` here: 0xC000001D; an overflow, 133, is `STATUS_BREAKPOINT`), `DIFFERENT` (what a program prints
  instead) and `KNOWN` (a program that fails on Windows, with why). A program in `KNOWN` that passes is an error, so that the list
  does not outlive the gap.
- Not run: a program with `skip` in the manifest, with the reason. They are counted apart.

`ulimit -s` and `-n` have no Windows equivalent (see `../std`); two programs ask for `-s 512` or `-s 1024` and pass without it.
`ulimit -v 1000000` (`library/io/many_readers`) is a limit on committed memory, as in `../std`.

## What is not run on Windows (19 of 455)

| Programs | Why |
|---|---|
| `library/formatting/failed_impl`, `failed_print`, `forms/two_views`, `io/extensions`, `paths/long`, `paths`, `owners`, `shared`, `tree`, `listing`, `every_short_path`, `own_path`, `process/variables`, `net/unix_sockets`, `programs/linux/others`, `unclaimed` (16) | Their source says `#![targets("x86_64-linux")]`: the author made them for Linux (paths with `/`, `/dev/null`, sockets named by paths, the shared-library suffix, raw Linux system calls with Linux's numbers). `build.py` reads that line, so a program that gains a Windows target runs by itself. |
| `programs/assuming`, `assuming.o3` (2) | They link C and Rust code (`cc_deps`, `rust_deps`): this harness has no C toolchain on the build machine for Windows. |
| `programs/linux/signals` (1) | The test sends the program SIGTERM when it has printed something. Windows has no signal to send (`std::signal` on Windows is another change). |

## Result

This was measured before `list.py` read loops over a named list, so ten programs of `library/formatting` (`printing`, `panics` and the
like) are not in these numbers, and have not run on Windows yet.

On the Linux build machine and the Windows test machine (Windows Server 2025), on `main` 54f640de4 (with #1007 and #1015), with the compiler and `link_windows` binaries of the tree of #1007:

    423 of 423 programs as they should be, 0 known to fail, 0 not as they should be, 18 skipped        (Linux, build.py --linux)
    416 of 423 programs as they should be, 7 known to fail, 0 not as they should be, 18 skipped       (Windows)

## What differs on Windows

`DIFFERENT`: `library/net/options` prints a time to live of 128 where Linux prints 64: the default of the system. (The multicast part
of the same test passed in one run and failed in another on the test machine, and passed alone. If it fails again, look at the
network of the machine first.)

`KNOWN` (each line says why in `differences.py`):

| Program | Category | What |
|---|---|---|
| `programs/linux/options`, `tcp` | by design | raw `setsockopt` of options that Windows has no counterpart of: `ENOPROTOOPT` (documented in `os/windows/net/options.rt`) |
| `library/io/vectored` | by design | `read_vectored` of a pipe stops after the first buffer that gave bytes (documented in `os/windows/files/vectored.rt`) |
| `library/net/sockets` | by design | a write to an `AF_UNIX` socket whose peer is closed: Linux says `EPIPE` at once, Winsock takes the first write and says `ECONNRESET` to the next (documented in `os/windows/net/pair.rt`); the lines before it are equal once `UdpSocket::send` without a peer gives `EDESTADDRREQ` |
| `library/paths/attributes` | missing, and the test | `chown` answers EPERM (Windows has no users); a file time has steps of 100 ns on Windows, where the test sets 999,999,999 ns; a symlink has length 0 here, 5 on Linux |
| `library/paths/copies` | the test | `fs::copy` of a file onto itself: Linux cuts the file and gives 0, Windows answers `EBUSY` and changes nothing (documented in `os/windows/files/copying.rt`) |
