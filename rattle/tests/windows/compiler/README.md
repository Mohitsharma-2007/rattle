<!-- Copyright 2026 Open Rattle contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->

# `rattle.exe` against the Linux compiler

Nothing here is proved. The test runs on a Windows machine and compares `rattle.exe` with what the Linux compiler wrote.

1. On Linux, after `bootstrap.sh`: `bootstrap/image/windows/write-shims.sh` and `build.ps1` (on Windows) make the DLL, then `bootstrap/windows.sh DLL` writes `build/windows/` (`rattle.exe`, `rattle_host.dll`, `std\`, `SHA256SUMS`), and `tests/windows/compiler/reference.sh OUT` writes the reference.
2. Copy `build/windows`, the reference and this folder to the Windows machine, and run `run.cmd -Build DIR -Reference DIR` (Windows PowerShell 5.1).

It prints one line for each of six steps: `--help`; the 21 library files equal by sha256 to the Linux compiler's; the eight first programs compiled, linked, run and compared with `expected.txt`; the three-crate proving chain; its verdict file equal by sha256; a false claim refused. The exit code is the number of the first step that failed. `-Plant byte|expected|claim` breaks one input on purpose, and the step it belongs to (2, 3, 6) must then fail.

`.github/workflows/windows-compiler.yml` does both steps on GitHub, with the three plants.
