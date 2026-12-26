#!/bin/bash
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

# Checks that `--target x86_64-windows` lets a file NAME.windows.rt stand in for NAME.rt, and that
# `--target wasm32-unknown-unknown` does the same for NAME.wasm.rt. The default target has to read what it always read,
# and a step which makes or checks a proof has to refuse the others.
set -euo pipefail

rattle=$(realpath -s "$RATTLE")
core=$(realpath -s "$(dirname "$0")/../../library/core/src/lib.rt")
mkdir -p "$1"/{plain,twin,web}
cd "$1"

# step STEP CRATE ARGUMENT...
step() {
    "$rattle" "$1" --crate-name "$2" --library-crates core --output "$2.$1" "${@:3}"
}

# refuses MESSAGE STEP ARGUMENT...
refuses() {
    ! step "$2" app "${@:3}" 2> errors && grep -qF "$1" errors || { echo "$2 should say: $1"; cat errors; exit 1; }
}

step interface core "$core"
step codegen-interface core "$core"
below=(--interface ../core.interface --codegen-interface ../core.codegen-interface)

for folder in plain twin web; do
    echo 'mod a; fn main() -> u8 { a::value() }' > $folder/app.rt
    echo 'pub fn value() -> u8 { 1 }' > $folder/a.rt
done
echo 'pub fn value() -> u8 { 2 }' > twin/a.windows.rt
echo 'pub fn value() -> u8 { 3 }' > web/a.wasm.rt

# mir FOLDER OUTPUT [OPTION...]. It runs in the folder, so that the files have the same names in each.
mir() {
    (cd "$1" && "$rattle" mir --crate-name app --library-crates core "${@:3}" "${below[@]}" --output "../$2" app.rt)
}

mir plain plain.linux
mir twin twin.linux
mir plain plain.windows --target x86_64-windows
mir twin twin.windows --target x86_64-windows
mir twin twin.explicit --target x86_64-linux

# The default target does not read a twin, so it gives what it gives with none.
cmp plain.linux twin.linux
cmp twin.linux twin.explicit
# With no twin, the Windows target reads the same files.
cmp plain.linux plain.windows
# With one, it reads the twin.
if cmp -s twin.linux twin.windows; then echo "the Windows target read the same files as Linux"; exit 1; fi

# WebAssembly has a twin of its own, which no other target reads. It reads no Windows twin.
mir web web.linux
mir web web.windows --target x86_64-windows
mir web web.wasm --target wasm32-unknown-unknown
mir twin twin.wasm --target wasm32-unknown-unknown
cmp plain.linux web.linux
cmp plain.linux web.windows
cmp plain.linux twin.wasm
if cmp -s web.linux web.wasm; then echo "the WebAssembly target read the same files as Linux"; exit 1; fi

# Only a `rattle` that runs on Windows builds for Windows (tests/windows/build), so this one refuses the target, names
# the program that links for Windows, and leaves no file.
step build app --unproved "core=$core" app=twin/app.rt,core
chmod +x app.build
status=0
./app.build || status=$?
[[ $status == 1 ]]
rm app.build
for level in "" --baseline -O3 "--incremental"; do
    refuses 'link_windows' build --unproved --target x86_64-windows $level "core=$core" app=twin/app.rt,core
    [[ ! -e app.build ]]
done

# A step that makes or checks a proof refuses it, and says why.
for proof in contracts theorem; do
    refuses 'makes or checks a proof' $proof --target x86_64-windows twin/app.rt
done
for proof in typing verdict logic; do
    refuses 'makes or checks a proof' $proof --target x86_64-windows
done
# So does a step that reads no source.
refuses 'reads no source' export --target x86_64-windows plain.linux
# `object` takes it only with a back end that makes Windows code, and says so.
refuses 'only with `--baseline` or `-O3`' object --target x86_64-windows plain.linux
# WebAssembly is refused by what makes or checks a proof, and by what writes x86-64 code.
refuses 'makes or checks a proof' theorem --target wasm32-unknown-unknown web/app.rt
refuses 'writes x86-64 code' object --baseline --target wasm32-unknown-unknown plain.linux
refuses 'writes x86-64 code' build --unproved --target wasm32-unknown-unknown "core=$core" app=web/app.rt,core
[[ ! -e app.build ]]
refuses 'unknown target `x86_64-macos`' mir --target x86_64-macos twin/app.rt
# A module has one thread, and the allocator of `std` counts on that, so no target or option gives it more.
refuses 'unknown target `wasm32-wasip1-threads`' mir --target wasm32-wasip1-threads web/app.rt
refuses 'unknown option `--target-feature`' mir --target wasm32-unknown-unknown --target-feature +atomics web/app.rt
