# x86-model

This project contains a formal model of x86 processors developed in both Lean and AnTT. The formal processor models are accompanied by a `UserMachine` model (that provides an idealized operating system interface for user-level processes), as well as a runner that executes binaries on the semantics, a set of example programs, and a small verified compiler. The runner and the compiler are only provided as Lean implementations, and the examples are scripts that use the runner.

| Folder | Contents |
|---|---|
| `x86` | The machine: decoder, encoder, instructions, memory order, paging, interrupts and virtual machines (`lean`, `antt`) |
| `x86-user` | Processes under Linux, on top of the machine's instructions and memory (`lean`, `antt`) |
| `x86-run` | Runs binaries and boots Linux on the model (`lean`) |
| `x86-examples` | Linux, Doom, compilers and other software on the model (scripts) |
| `x86-demo` | A small verified compiler for a simple expression language (`lean`) |

The `README.md` files in each sub-directory contain more information about using each component. The model implements the x86 specification as described in the Intel and AMD reference manuals (`x86/docs/COVERAGE.md` lists what is left out), and additionally has specializations for several specific chip families that were observed to deviate from the manuals.

## Building

Build using Lean, installed through [elan](https://github.com/leanprover/elan). To build and use the AnTT versions, follow the build instructions in the `antt` folder. The location of AnTT is controlled through an environment variable:

| Variable | Folder | If unset |
|---|---|---|
| `ANTT_HOME` | AnTT, with `lib` and either `bin/antt` or `target/release/antt` | `antt` comes from `PATH`, and finds its libraries only if `env.sh` has already run with `ANTT_HOME` set |

```
export ANTT_HOME=/path/to/antt-checkout
```

The `env.sh` script puts AnTT on `PATH` and links its libraries. Use `./env.sh ./build_all.sh` to build all Lean and AnTT components, or `lake build` for the Lean ones alone. `x86-run` needs x86-64 Linux and a C compiler, and Linux 6.7 or later on the host to run processes. Both builds leave it out on other systems.

## Demo

To run a binary on the executable interpretation of the semantics, use
```
x86-run/.lake/build/bin/x86-run path/to/yourbinary args...
```
To let the binary write files, name a folder with `--box`. The runner is not a security sandbox: it makes many of the binary's system calls on your machine, so run untrusted programs in a virtual machine (`x86-run/README.md`).

`x86-demo` contains a small verified compiler for a simple expression language, and has an end-to-end proof that the compiled binary, as a process under the model of Linux whose writes succeed, prints the result of the expression evaluation.
```
x86-demo/.lake/build/bin/compile 1 2 add 7 mul neg > program && chmod +x program &&
./program && x86-run/.lake/build/bin/x86-run ./program   # Both print -21.
```

`x86-examples` contains several large example programs that execute successfully on the x86 model.
```
x86-examples/nginx/run.sh         #  3 min  TLS web server
x86-examples/linux/run.sh shell   #  5 min  Boot Linux and attach a shell
x86-examples/java/run.sh          # 11 min  OpenJDK with its JITs
x86-examples/gcc/run.sh           # 14 min  Compile and run a ray tracer
x86-examples/doom/run.sh          # 15 min  Run 70 frames of Doom at 320x200
x86-examples/kvm/run.sh           # 15 min  Run Linux in a VM inside Linux
x86-examples/python/run.sh        # 17 min  CPython and NumPy
x86-examples/lean/run.sh          # 50 min  Run Lean on a proof about x86-model itself
```

## Validation

This formal model of x86 has been subjected to heavy red-teaming by Claude, as well as large amounts of fuzz testing on real hardware. That real systems behave as the model says is tested, not proved: `x86/docs/CLAIM.md` and `x86-user/docs/CLAIM.md` state the two claims and what they assume.
