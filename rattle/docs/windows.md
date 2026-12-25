# Rattle on Windows

This page says how to get the Rattle compiler onto a Windows machine today, how to build and run a first program with it, and what does not work yet. Every step comes from a script or test in this repository, and each one names it. Read [What is missing](#what-is-missing) before you start: **there is no download.**

Short version:

- There is no Windows installer and no prebuilt `rattle.exe` anywhere. On 21 December 2026 the repository had no release and no tag. `RELEASE_NOTES.yaml` lists an entry named `compiler-windows-preview-1`, but no archive belongs to it.
- You build `rattle.exe` yourself. That takes a Linux x86-64 machine (hours) and a Windows x86-64 machine (about 20 minutes).
- The programs it makes run on Windows. **Nothing about them is proved**: nothing models Windows yet, so the compiler refuses every proof step for it.
- It is a preview. [`FUNCTIONALITY-CHECKLIST.yaml`](../../FUNCTIONALITY-CHECKLIST.yaml) lists "The Rattle compiler runs on Windows" ([#291](https://github.com/openrattleorg/rattle/issues/291)) and "Compile programs for Windows x86-64 and ARM64" ([#294](https://github.com/openrattleorg/rattle/issues/294)) as `No`.

## What you need

| Machine | Needs | Why |
|---|---|---|
| Linux, x86-64 with AVX2 | The prerequisites of [building from source](../README.md#building-from-source): about 12 cores, 32 GiB of memory, rustup, Bash 4.4 or later, GNU coreutils, and `python3` for `windows.sh` | `bootstrap.sh` builds the compiler there, and `bootstrap/windows.sh` cross-compiles `rattle.exe` |
| Windows, x86-64 | 64-bit Windows PowerShell 5.1, rustup and the Visual Studio build tools. The tests ran on Windows Server 2025 with 16 cores | `build.ps1` builds the compiler's Rust half as a DLL |

Windows ARM64 is not covered. The compiler targets x86-64 Windows only (`x86_64-windows`).

On the Windows machine, use a checkout in which `antt/` holds real files and not symlinks. `build.ps1` stops and says so if it finds a symlink that was checked out as a small text file. Three tracked paths of this repository are refused by Git for Windows ([#33](https://github.com/openrattleorg/rattle/issues/33)); a copy made on Linux with `cp -rL` works too.

## Get `rattle.exe`

The compiler is written in Rattle, so a Windows build starts from a Linux one. The steps below are those of [`bootstrap/windows.sh`](../bootstrap/windows.sh) and [`bootstrap/image/windows`](../bootstrap/image/windows/README.md). Run the Linux steps in `rattle/`.

1. **On Linux, build the compiler.** It takes four to six hours.

       ./bootstrap.sh

   The result is `build/rattle`. [The Linux bootstrap record](bootstrap-linux.md) shows what a run looks like.

2. **On Linux, write the shims.** They are the list of functions that the DLL has to export. It takes a few seconds.

       bash bootstrap/image/windows/write-shims.sh build/rattle OUT

   It writes `OUT/antt.shims` and prints how many functions it holds. A Linux stage 2 also writes `build/stage2/rattle.imports`. It is optional, and it lets the next step check the DLL against what the compiler imports.

3. **Copy `antt.shims` (and `rattle.imports`) to the Windows machine.** On it, in 64-bit Windows PowerShell, from `rattle\`:

       bootstrap\image\windows\build.ps1 -Shims C:\path\antt.shims -Imports C:\path\rattle.imports

   The first run downloads 16 crates from crates.io, and the lock file is enforced. The fat-LTO build takes about 15 to 20 minutes on 16 cores. It writes `build\windows-host\rattle_host.dll` (about 56 MB) and ends with a line like this one, from the run of the pull request that added the script:

       test-host: ok (141 exports, all 141 shims found, all 141 imports of the compiler found, 3 calls made)

4. **Copy the DLL back to Linux, and build `rattle.exe` there.**

       bash bootstrap/windows.sh PATH/TO/rattle_host.dll

   It checks its inputs, builds the Windows linker `link_windows`, compiles `std` and the compiler for `x86_64-windows`, links `build/windows/rattle.exe`, checks that every function it imports from `rattle_host.dll` is one that the DLL exports, and writes `build/windows/SHA256SUMS`. Every step is `--unproved`. Two runs write the same bytes ([the check](../tests/windows/compiler/README.md)).

   `build/windows/` now holds `rattle.exe`, `rattle_host.dll`, `std\` (21 files: an interface, a codegen interface and an object for each of seven crates) and `SHA256SUMS`.

5. **Copy `build/windows` to the Windows machine**, and keep `rattle.exe` and `rattle_host.dll` in one folder. Windows finds the DLL beside the program. Put them in a folder that only trusted users can write to: Windows looks for the DLL beside the program first, and then in folders that others may write to ([the reference](REFERENCE.md#a-crate) says why, in its paragraph on `--image`).

6. **Check that it starts.**

       .\rattle.exe --help

To compare it with the Linux compiler, run [`tests/windows/compiler`](../tests/windows/compiler/README.md): it prints one line for each of six steps, and the exit code is the number of the first one that failed. It needs the reference that `tests/windows/compiler/reference.sh` writes on Linux.

On GitHub, [`windows-compiler.yml`](../../.github/workflows/windows-compiler.yml) goes through these steps on machines of both systems, once a week and by hand.

## Build and run a first program

`rattle.exe build` compiles and links a program in one process. It needs the standard library as built crates, so first give the files of `std\` the names that `build` looks for: `NAME.interface` becomes `NAME.rti`, `NAME.codegen-interface` becomes `NAME.rtc`, and `NAME.object` becomes `NAME.rto`. This is what [`tests/windows/build/build_check.ps1`](../tests/windows/build/README.md) does, in Windows PowerShell 5.1:

    $names = 'core', 'os', 'access', 'heap', 'global', 'alloc', 'std'
    New-Item -ItemType Directory -Force lib | Out-Null
    foreach ($n in $names) {
        Copy-Item "std\$n.interface"          "lib\$n.rti"
        Copy-Item "std\$n.codegen-interface"  "lib\$n.rtc"
        Copy-Item "std\$n.object"             "lib\$n.rto"
    }

Write a program. This one is the source that the test builds:

    Set-Content -Encoding ASCII hello.rt "#![dialect(Rust)]`nfn main() { println!(`"hello`"); }"

Build and run it:

    $libraries = $names -join ','
    $built = @($names | ForEach-Object { "$_=lib\$_.rti" })
    .\rattle.exe build --unproved --baseline --target x86_64-windows `
        --library-crates $libraries --crate-name app --output hello.exe `
        @built "app=hello.rt,$libraries"
    .\hello.exe

The build prints a note that nothing models Windows, so nothing about the program is proved. The program prints `hello`.

Larger programs to try are in [`tests/first_programs`](../tests/first_programs/README.md): `tests/windows/compiler/reference.sh` copies eight of them (`grades`, `game_of_life`, `bank`, `rpn`, `word_frequency`, `fraction_arithmetic`, `sequences`, `life`) with their `expected.txt`, and the test builds, runs and compares each one.

What each option does:

| Option | Meaning |
|---|---|
| `--unproved` | Required. No proof step runs, and no verdict is written |
| `--baseline` or `-O3` | One of them is required, since a dev build makes no code for Windows yet. `-O3` optimizes, and needs the library's bodies (below) |
| `--target x86_64-windows` | The target. The default of every `rattle` is `x86_64-linux`. In `.rs` files `cfg(windows)` and `cfg(target_os = "windows")` hold for it |
| `--library-crates`, `NAME=...rti` | The built standard library, as in [the Linux example](../README.md#building-without-proofs) |

For `-O3`, `build` reads `NAME.rtb` in place of `NAME.rto`. `std\` has no such files, so make them once from the library's sources: `tests/windows/compiler/reference.sh` writes those as `lib\`, here `reference\lib\`.

    $below = @{ core = @(); global = @('core'); os = @('core'); access = @('core', 'os'); heap = @('core', 'access', 'os')
        alloc = @('core', 'global'); std = @('core', 'access', 'alloc', 'global', 'heap', 'os') }
    foreach ($n in $names) {
        $options = @()
        foreach ($d in $below[$n]) { $options += '--interface', "std\$d.interface", '--codegen-interface', "std\$d.codegen-interface" }
        .\rattle.exe bodies --target x86_64-windows --library-crates $libraries --crate-name $n `
            --output "lib\$n.rtb" @options "reference\lib\$n\src\lib.rt"
    }
    .\rattle.exe build --unproved -O3 --whole-program --target x86_64-windows `
        --library-crates $libraries --crate-name app --output hello.exe `
        @built "app=hello.rt,$libraries"

`--whole-program` compiles only what the program reaches. Without it every crate is compiled in full, the library too, which takes longer. `-O3` reserves about 9 GB of memory for its tables before it starts. With less to reserve it uses fewer threads, and prints a note that says how many.

`build` keeps no cache, so each run compiles your sources again. `--incremental` and `--watch` are refused for Windows. [`tests/windows/build`](../tests/windows/build/README.md) says what else is checked, including a program that is still running when it is built again: Windows will not replace a running file, so the build stops and names it.

To write for Windows only, put a file `NAME.windows.rt` beside `NAME.rt`: for Windows it takes the place of `NAME.rt`. A crate may list `#![targets("x86_64-windows")]`. [The reference](REFERENCE.md#a-crate) has the rules, and what a program may call: the Windows functions that it declares in `unsafe extern "win64"` blocks are checked against a closed list. The program names only the functions of that list, but `GetProcAddress` is one of them and can reach others: what a program loads with it at run time is not checked.

## What is missing

Taken from the pages named in each row. The numbers are those of the day they were measured.

| Gap | What is true today |
|---|---|
| A download | None. You build everything, and the Linux half takes hours |
| Proofs | None for Windows. `--unproved` is required, and a step that makes or checks a proof refuses `--target x86_64-windows`, since nothing models Windows. A `rattle.exe` has no verdict. This is the roadmap's A2 level for a target: calls into the OS would be stated assumptions, and even that model is not written |
| The compiler on Windows | A preview, built by cross-compiling. [A GitHub job](../../.github/workflows/windows-compiler.yml) builds it once a week and compares what it writes with what the Linux compiler writes. The checklist says `No` |
| The standard library | Most system calls have no Windows body yet and answer `-38` (`ENOSYS`). Programs that reach one can fail to link and say which |
| Programs | Of 441 test programs, 18 are not run on Windows (they say `#![targets("x86_64-linux")]`, or link C or Rust code, or need a signal). Of the 423 that run, 416 give the expected result and 7 are known to fail: raw socket options, `read_vectored` of a pipe, `dup2` onto descriptors 1 and 2, `TcpStream::try_clone`, `UnixStream::pair` and file attributes. Measured on `main` 54f640de4. [The list with each cause](../tests/windows/programs/README.md) |
| Debugging | The code has no unwind data, so a Windows exception handler cannot walk its frames. A panic ends the process with `0xC000001D`, and a stack overflow or full heap with `0x80000003` |
| Windows ARM64 | Not built. [#17](https://github.com/openrattleorg/rattle/issues/17) is folded into [#16](https://github.com/openrattleorg/rattle/issues/16) |
| Self-rebuild | [`tests/windows/self-build`](../tests/windows/self-build/README.md) checks that the Windows compiler can rebuild itself, byte for byte. It is a test, not part of the steps above, and the same GitHub job runs it |

Other pieces that run on Windows:

- **AnTT** is being ported. Its CI lanes build it on Windows and run its tests there every day (`platforms.yml`, `windows-tests.yml`). They are experimental and not required checks. The checklist lists "AnTT runs on Windows" as `No` ([#289](https://github.com/openrattleorg/rattle/issues/289)). [How its cache tells builds apart on Windows](../../antt/docs/windows-build-id.md).
- **`cargo rattle`** is a Python script. Cargo looks for `cargo-rattle.exe` on Windows, so run it as `python path\to\cargo-rattle`. [Its README](../../stack/cargo-rattle/README.md#install) says how. Its `test` and `install` commands need Bazel and a Linux compiler.

## Where to read more

- [`rfcs/0190-windows-target.md`](../../rfcs/0190-windows-target.md): the plan, and why each default was chosen ([#16](https://github.com/openrattleorg/rattle/issues/16), [#294](https://github.com/openrattleorg/rattle/issues/294)).
- [`REFERENCE.md`](REFERENCE.md#a-crate): `--target`, `link_windows` and `--image`; [how a program ends on Windows](REFERENCE.md#a-panic-aborts).
- [`bootstrap/image/windows`](../bootstrap/image/windows/README.md): the DLL, and why its `Cargo.lock` is its own.
- [`tests/windows`](../tests/windows/): one folder for each thing that is checked on a Windows machine.
