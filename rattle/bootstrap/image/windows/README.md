<!-- Copyright 2026 Open Rattle contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->

# The compiler's Rust half, as a Windows DLL

On Linux, `../main.rs` makes an executable image of antt, its facade and musl, and `rattle link --image` joins the compiler to it.
On Windows the same Rust code is a DLL, `rattle_host.dll`, and `rattle.exe` imports its functions through the PE import table. Nothing
calls back into Rattle, so the DLL exports exactly the functions of `antt.shims`, one `extern "C"` function for each import.
This is default 6 of the plan accepted on issue 294: `rattle.exe` by Rattle's own linker, the Rust half as a DLL built by cargo, no Bazel
on Windows at first. Nothing here is built by Bazel or by `bootstrap.sh`, and nothing in this folder is read by the Linux build.
On GitHub, `.github/workflows/windows-compiler.yml` does the steps below.

| File | What it is |
|---|---|
| `write-shims.sh` | On Linux: writes `antt.shims` with a Rattle compiler, in a few seconds, without a stage 2 (`write_shims_alone` in `../../steps.sh`) |
| `build.ps1` | On Windows: lays out a workspace, builds the DLL with cargo, then runs `test-host.ps1` on it |
| `test-host.ps1` | On Windows: checks the DLL's export table against `antt.shims` and `rattle.imports`, loads it and calls three functions |
| `Cargo.toml`, `host.rs`, `facade/Cargo.toml` | The DLL crate and the facade's manifest. The facade's own files are not copied into this folder: `build.ps1` takes `../../../compiler/antt-facade` |
| `Cargo.lock` | The lock of that workspace: see below |
| `.cargo/config.toml` | `+crt-static`: the C runtime is inside the DLL, which then needs only system DLLs. Its entry point starts it when the loader maps the DLL |

## Build and check

1. On Linux, with a compiler that runs there (the seed compiler or one that stage 2 made):

       bash rattle/bootstrap/image/windows/write-shims.sh COMPILER OUT      # writes OUT/antt.shims, prints how many functions

   For the shims' import check, `rattle.imports` is the file that a Linux stage 2 writes in `build/stage2/`. It is optional.
2. Copy `antt.shims` (and `rattle.imports`) to the Windows machine. There, in 64-bit Windows PowerShell, with rustup and the Visual
   Studio build tools, in a checkout where `antt/` holds real files and not symlinks (`build.ps1` refuses if it does not):

       rattle\bootstrap\image\windows\build.ps1 -Shims C:\path\antt.shims -Imports C:\path\rattle.imports

   The toolchain is the one in `antt/rust-toolchain.toml` (build.ps1 copies it beside the build; nothing else is pinned). The first run
   downloads the 16 crates of `Cargo.lock` from crates.io. Cargo's `--locked` is on: a build that would change `Cargo.lock` fails.
   The fat-LTO build of the DLL takes about 15 to 20 minutes on 16 cores. The output is `rattle\build\windows-host\rattle_host.dll`
   (about 56 MB) and ends with a line of `test-host.ps1`:

       test-host: ok (141 exports, all 141 shims found, all 141 imports of the compiler found, 3 calls made)

   (The numbers are those of the run for the pull request that added this folder: 141 shims, and the compiler built from commit
   d674e0c42 imports every one of them.)

To run only the check on a DLL that exists: `rattle\bootstrap\image\windows\test-host.ps1 -Dll X.dll -Shims antt.shims [-Imports rattle.imports]`.
It exits 1 and says what is missing if the DLL lacks a shim that `antt.shims` defines or that `rattle.imports` names.

## Cargo.lock

`Cargo.lock` here was made by `build.ps1 -Relock`: it copies antt's `Cargo.lock` into the laid-out workspace and lets cargo resolve, which keeps
every version in it and adds the two local crates (`rattle-host`, `antt-facade`); cargo drops the packages that this workspace does not use.
It adds no crate from crates.io: every package in it with a source has the same name, version and checksum in `antt/Cargo.lock`
(38 packages here: 36 from antt's 47, and the two local ones). Run `-Relock` again when a crate of antt changes, and read the diff.
