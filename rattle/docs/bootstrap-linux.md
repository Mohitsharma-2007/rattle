# Linux x86-64 bootstrap at 163b03906

On 20 December 2026, a full bootstrap of Open Rattle commit
`163b03906d4975a2dda42ca4547afa9171dc39f6` took **2 h 28 min 17 s**.
The two final O3 builds matched byte for byte. This records one
[roadmap S0](../../ROADMAP.yaml) run for
[#233](https://github.com/openrattleorg/rattle/issues/233) and
[#10](https://github.com/openrattleorg/rattle/issues/10).

## Build and compare

The host ran Ubuntu 26.04.1 LTS, Linux 7.0.0-48-generic, on an AMD Ryzen 9
7950X3D (16 cores, 32 threads, AVX2) with 60.7 GiB of RAM visible to Linux.
AnTT used the repository's `nightly-2026-08-15` Rust toolchain
(`rustc 1.99.0-nightly d453bdd8f`) with `x86_64-unknown-linux-musl` already
installed. See [building from source](../README.md#building-from-source)
for prerequisites.

All commands start in `rattle/`. The worktree was clean and had no `build/`
directory. The script received no seed compiler. Cargo could reuse downloads.

```bash
mkdir -p build
JOBS=5 CARGO_BUILD_JOBS=6 \
    /usr/bin/time -v -o build/bootstrap.time ./bootstrap.sh >build/bootstrap.log 2>&1
diff --recursive --brief build/stage4 build/stage5
sha256sum build/stage4/rattle build/stage5/rattle build/rattle
```

The script and the separate recursive comparison both exited 0. The comparison
printed nothing. The three SHA-256 sums were identical.

```text
682959599ae40272a77bc2010ae7ebc8ed98d13584a0aed2c50a296424c87163  build/stage4/rattle
682959599ae40272a77bc2010ae7ebc8ed98d13584a0aed2c50a296424c87163  build/stage5/rattle
682959599ae40272a77bc2010ae7ebc8ed98d13584a0aed2c50a296424c87163  build/rattle
```

Approximate stage boundaries came from the start time and the log messages
observed during the run. GNU time measured the whole script.

| Start (UTC) | Stage | Output                                       |
| ----------- | ----- | -------------------------------------------- |
| 19:51:10    | 0     | AnTT and generated sources                   |
| 20:01:33    | 1     | First compiler, built by AnTT                |
| 21:48:20    | 2     | Full compiler with the prover                |
| 22:12:44    | 3     | Development build                            |
| 22:17:10    | 4     | First O3 build                               |
| 22:18:32    | 5     | Second O3 build, comparison and installation |

The run ended at 22:19:27 UTC. Both O3 stages used the same checked-in
profile and shared the image built in stage 2. Equality shows that this
bootstrap reached a fixed point on this host. [A second
machine](#the-same-bytes-on-a-second-machine) got the same bytes.
**The compiler itself is unverified.** The
[bootstrap](../bootstrap/README.md#what-is-trusted) builds it without
checking its proofs and links AnTT and musl into it.

## The same bytes on a second machine

On 22 December 2026, the same commit was bootstrapped from source on
GitHub's free `ubuntu-24.04` runners, again with no seed compiler.
[The run](https://github.com/mitre88/rattle/actions/runs/50952266120)
is public. Stages 4 and 5 were equal, and the compiler has the SHA-256
recorded above. The hosts differ in processor and in distribution
(Ubuntu 24.04.5 here, 26.04.1 above).

A runner has 4 vCPUs of an AMD EPYC (7763 for the first job, 9V74 for
the second) and 16 GB of RAM, and no job may pass six hours. So the
statements of `bootstrap.sh` ran in two jobs, cut after stage 1, with
`JOBS=4 JOB_MEMORY=2`. The second job started from the first one's
`build/` folder, without stage 1's work folder and AnTT's cache.

| Start (UTC) | Stage | Output                                       |
| ----------- | ----- | -------------------------------------------- |
| 02:17:12    | 0     | AnTT and generated sources                   |
| 02:33:07    | 1     | First compiler, built by AnTT                |
| 06:53:40    | 2     | Full compiler with the prover                |
| 07:30:37    | 3     | Development build                            |
| 07:38:34    | 4     | First O3 build                               |
| 07:42:48    | 5     | Second O3 build, comparison and installation |

The jobs' scripts took 4 h 34 min 33 s and 51 min 48 s by GNU time. The
largest process had a resident set of 7.3 GiB in the first and 6.0 GiB
in the second. So this commit does not need the 32 GiB that the
[README](../README.md#building-from-source) asks for.

Since then the weekly workflow
[`bootstrap.yml`](../../.github/workflows/bootstrap.yml) builds each
commit twice, on runners and in folders of their own. Its last job
prints both SHA-256 sums and fails if they differ.

After a push to `main` that changes the compiler's sources, the same
workflow lets the last compiler build the next one, as in
`./bootstrap.sh build/rattle`, and caches it for the proof workflows.
The weekly run compares that one with its own two.

[`prove-crates.yml`](../../.github/workflows/prove-crates.yml) checks the
proofs of the crates you name at the commit you name, with that commit's
own compiler, and says for each crate whether they passed. If the last
compiler is too old to build that commit, let `bootstrap.yml` build it
from source first: `prove-crates.yml` takes the compiler of a passed run.

## Run two programs with proofs

Bazelisk 1.31.0 ran Bazel 9.3.1 in batch mode. Both targets used their
default proof checks. Each produced a nonempty `.verdict` file, exited 0
and printed exactly `hello` followed by a newline.

```bash
echo hello | /usr/bin/time -v -o build/cat.time \
    bazel --batch run --jobs=3 --lockfile_mode=error //tests/programs/cat \
    >build/cat.out 2>build/cat.log
cmp tests/programs/hello/output build/cat.out
/usr/bin/time -v -o build/hello.time \
    bazel --batch run --jobs=3 --lockfile_mode=error //tests/programs/hello \
    >build/hello.out 2>build/hello.log
cmp tests/programs/hello/output build/hello.out
```

The first invocation (`cat`) took 139.75 s including logic and standard
library checks. The next (`hello`) took 8.46 s with 49 Bazel action cache
hits. Both times include Bazel startup and program execution. The output
comparison tests these runs. The [existing hello](../tests/programs/hello/src/main.rt)
has no contract specifying the text it prints.

## Time a development build of hello

The two compilers read identical `main.rs` files copied from the example
above, omitting only the Rattle dialect attribute. A `.rs` file selects
[Rattle's Rust dialect](GUIDE.md#starting-without-proofs). The edit changed
`"hello\n"` to `"world\n"`. Every binary printed the expected line and exited 0.

Each cell gives the median wall time in milliseconds over 11 trials, with
the minimum and maximum in parentheses. Compiler order alternated by trial.

| Compiler                                        | Cold application build (ms) |  After the edit (ms) |
| ----------------------------------------------- | --------------------------: | -------------------: |
| Rattle, unproved development build              |       102.92 (90.06–123.39) |     1.50 (1.21–2.97) |
| rustc 1.100.1 (20ddd0171), default optimization |         77.30 (70.39–99.35) | 75.57 (64.75–427.14) |

Cold means a fresh process and empty application build directory for each
compiler. Standard libraries were prebuilt and the OS page cache was left
warm. Python's `perf_counter_ns` measured compilation and linking, excluding
source writes, program execution and output checks. Rattle ran until its
first `ok`, then rebuilt in the same process from a newline on stdin until
the next `ok`. Each rustc measurement ran the compiler directly through
process exit, reusing its on-disk incremental cache for the edit.

A second run of 11 trials using the block below gave lower medians for both
compilers. Rattle took 56.07 ms cold and 0.93 ms after the edit, while rustc
took 51.63 ms and 49.76 ms respectively. The edit times include process
startup for rustc alone. Rattle's `--unproved` mode
offers no safety guarantee. These measurements cover a single small program
on a shared host and cannot establish a general speed ratio.

To repeat the timing, run this Bash block from `rattle/`. The library
build precedes the timer. The last four lines give the median and range
in milliseconds.

```bash
set -e
bazel --batch build --jobs=3 --lockfile_mode=error --output_groups=code \
    //library/{core,os,access,heap,global,alloc,std}

python3 - <<'PY'
from pathlib import Path
from statistics import median
from subprocess import PIPE, Popen, check_output, run
from tempfile import mkdtemp
from time import perf_counter_ns

root = Path(mkdtemp(dir="build", prefix="hello-"))
source = Path("tests/programs/hello/src/main.rt").read_bytes()
source = source.replace(b"#![dialect(Rust)]\n", b"")
rustc = check_output(["rustup", "which", "rustc"], text=True).strip()
libs = "core,os,access,heap,global,alloc,std"
deps = [f"{c}=bazel-bin/library/{c}/{c}.rti" for c in libs.split(",")]
times = {"rattle": [[], []], "rustc": [[], []]}

for trial in range(11):
    for tool in (reversed(times) if trial % 2 else times):
        folder = root / str(trial) / tool
        folder.mkdir(parents=True)
        src, exe = folder / "main.rs", folder / "hello"
        if tool == "rattle":
            cmd = ["build/rattle", "build", "--unproved", "--incremental",
                   "--crate-name", "hello", "--output", str(exe),
                   "--library-crates", libs, *deps, f"hello={src},core,std"]
        else:
            cmd = [rustc, "--edition=2024", "--crate-name", "hello",
                   "-C", f"incremental={folder}/cache", "-o", str(exe), str(src)]
        for i, word in enumerate([b"hello", b"world"]):
            src.write_bytes(source.replace(b"hello\\n", word + b"\\n"))
            start = perf_counter_ns()
            if tool == "rustc":
                run(cmd, check=True)
            else:
                if i == 0:
                    proc = Popen(cmd, stdin=PIPE, stdout=PIPE)
                else:
                    proc.stdin.write(b"\n")
                    proc.stdin.flush()
                if proc.stdout.readline() != b"ok\n":
                    raise RuntimeError("Rattle build failed")
            times[tool][i].append((perf_counter_ns() - start) / 1e6)
            if check_output([str(exe)]) != word + b"\n":
                raise RuntimeError(f"Unexpected output from {exe}")
        if tool == "rattle":
            proc.stdin.close()
            if proc.wait() != 0:
                raise RuntimeError("Rattle exited with an error")

for tool, rows in times.items():
    for label, row in zip(("cold", "edited"), rows):
        print(tool, label, f"{median(row):.2f} ({min(row):.2f}–{max(row):.2f})")
PY
```
