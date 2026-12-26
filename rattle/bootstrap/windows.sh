#!/usr/bin/env bash
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

# Builds the compiler for Windows, as build/windows/rattle.exe, from the tree's compiler (on Linux, after bootstrap.sh).
#
#   windows.sh DLL
#
# DLL is rattle_host.dll, the compiler's Rust half, which bootstrap/image/windows/build.ps1 builds on a Windows machine
# (build/windows-host/rattle_host.dll there). The Windows machine runs rattle.exe and the DLL side by side.
#
# What it does, with the compiler that bootstrap.sh built (build/rattle, or RATTLE=...):
#   1. checks its inputs, and says what is missing
#   2. builds link_windows (compiler/cli/link_windows) for Linux: the program that links for Windows and has no proof
#   3. compiles std, and the crates below compiler/cli/rattle, for x86_64-windows (`--target`; a file NAME.windows.rt takes
#      the place of NAME.rt)
#   4. links build/windows/rattle.exe, and checks that every function it imports from rattle_host.dll is one that the DLL
#      exports
#   5. writes build/windows/SHA256SUMS: the sha256 of rattle.exe and of the DLL
#
# Nothing in here is proved: every step is `--unproved`, and the steps that prove refuse a Windows program.
# Two runs write the same bytes (rattle/tests/windows/compiler/README.md says how to check).
# Environment: RATTLE (the compiler), OUT (default build/windows). REUSE=1 keeps the objects of an earlier run in OUT (steps 2 and 3).
set -euo pipefail

usage() { echo "usage: windows.sh PATH-TO-rattle_host.dll" >&2; exit 2; }
[ $# = 1 ] || usage
dll=$1

cd "$(dirname "$0")/.."
source bootstrap/steps.sh

compiler=${RATTLE:-$PWD/build/rattle}
out=${OUT:-$PWD/build/windows}

# 1. Inputs.
missing=()
[ -x "$compiler" ] || missing+=("the compiler $compiler (run ./bootstrap.sh first, or set RATTLE)")
[ -f "$dll" ] || missing+=("the DLL $dll (build it on Windows with bootstrap/image/windows/build.ps1)")
[ -f build/compiler/cli/source-hash/src/lib.rt ] || missing+=("build/compiler/cli/source-hash/src/lib.rt (written by bootstrap.sh: generate_sources)")
[ -f build/cargo/release/antt ] || missing+=("build/cargo/release/antt (bootstrap.sh builds it)")
command -v python3 > /dev/null || missing+=("python3")
if [ ${#missing[@]} -gt 0 ]; then
  echo "windows.sh: missing:" >&2
  printf '  %s\n' "${missing[@]}" >&2
  exit 1
fi
compiler=$(realpath "$compiler")
dll=$(realpath "$dll")
mkdir -p "$out"
out=$(realpath "$out")
export ANTT_CACHE_DIR=$out/antt-cache
target=x86_64-windows
libraries=core,os,access,heap,global,alloc,std

# 2. link_windows, for Linux. Its folder holds only its own objects, since `link` takes all that it finds.
echo "link_windows"
if [ -z "${REUSE:-}" ] || [ ! -x "$out/linux/link_windows" ]; then
  rm -rf "$out/linux"
  mkdir -p "$out/linux"
  compile "$compiler" "$out/linux" compiler/cli/link_windows
  link "$compiler" "$out/linux" link_windows
fi
link_windows=$out/linux/link_windows

# 3. std and the compiler for Windows. TARGET makes each step read NAME.windows.rt, and `dependencies` list the crates
# that a crate needs on Windows only (compiler/cli/windows.deps).
echo "std and compiler crates for $target"
if [ -z "${REUSE:-}" ] || [ ! -f "$out/objects/rattle.object" ]; then
  rm -rf "$out/objects"
  mkdir -p "$out/objects"
  TARGET=$target compile "$compiler" "$out/objects" compiler/cli/rattle
fi

# 4. rattle.exe. The DLL tells the linker which functions the program may import from it (`--image`).
echo "rattle.exe"
objects=()
for object in "$out"/objects/*.object; do
  [ "$object" = "$out/objects/rattle.object" ] || objects+=("$object")
done
rm -f "$out/rattle.exe"
"$link_windows" link --unproved --target $target --library-crates "$libraries" --crate-name rattle \
  --image "$dll" --output "$out/rattle.exe" "$out/objects/rattle.object" "${objects[@]}"
[ -s "$out/rattle.exe" ] || { echo "windows.sh: no rattle.exe was written" >&2; exit 1; }

python3 - "$out/rattle.exe" "$dll" << 'PYTHON'
import struct, sys


def pe_tables(path):
    data = open(path, "rb").read()
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    if data[pe:pe + 4] != b"PE\0\0":
        sys.exit(f"windows.sh: {path} is not a PE file")
    count = struct.unpack_from("<H", data, pe + 6)[0]
    optional_size = struct.unpack_from("<H", data, pe + 20)[0]
    optional = pe + 24
    directories = optional + 112
    sections = optional + optional_size
    table = []
    for k in range(count):
        base = sections + 40 * k
        virtual, rva, raw_size, raw = struct.unpack_from("<IIII", data, base + 8)
        table.append((rva, max(virtual, raw_size), raw))

    def offset(rva):
        for start, size, raw in table:
            if start <= rva < start + size:
                return raw + rva - start
        sys.exit(f"windows.sh: {path} has a table that no section holds")

    def text(rva):
        at = offset(rva)
        return data[at:data.index(b"\0", at)].decode()

    exports, imports = [], {}
    export_rva, export_size = struct.unpack_from("<II", data, directories)
    if export_size:
        at = offset(export_rva)
        names, names_rva = struct.unpack_from("<II", data, at + 24)[0], struct.unpack_from("<I", data, at + 32)[0]
        for k in range(names):
            exports.append(text(struct.unpack_from("<I", data, offset(names_rva) + 4 * k)[0]))
    import_rva, import_size = struct.unpack_from("<II", data, directories + 8)
    if import_size:
        at = offset(import_rva)
        while True:
            lookup, _, _, name, address = struct.unpack_from("<IIIII", data, at)
            if name == 0:
                break
            functions = []
            slot = offset(lookup or address)
            while True:
                (entry,) = struct.unpack_from("<Q", data, slot)
                if entry == 0:
                    break
                functions.append(text((entry & 0x7FFFFFFF) + 2))
                slot += 8
            imports[text(name).lower()] = functions
            at += 20
    return exports, imports


_, imported = pe_tables(sys.argv[1])
exported, _ = pe_tables(sys.argv[2])
asked = imported.get("rattle_host.dll", [])
missing = sorted(set(asked) - set(exported))
if not asked:
    sys.exit("windows.sh: rattle.exe imports nothing from rattle_host.dll")
if missing:
    sys.exit(f"windows.sh: rattle.exe imports {len(missing)} functions that the DLL does not export, such as {missing[0]}")
print(f"rattle.exe imports {len(asked)} of the {len(exported)} functions that rattle_host.dll exports (the others are not reached)")
PYTHON

# 5. What the Windows machine takes: rattle.exe, the DLL beside it, the library for Windows, and the hashes.
rm -rf "$out/std"
mkdir -p "$out/std"
for crate in core os access heap global alloc std; do
  cp "$out"/objects/$crate.interface "$out"/objects/$crate.codegen-interface "$out"/objects/$crate.object "$out/std/"
done
(cd "$out" && cp "$dll" rattle_host.dll && sha256sum rattle.exe rattle_host.dll > SHA256SUMS && cat SHA256SUMS)
