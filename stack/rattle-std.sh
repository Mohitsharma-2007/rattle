#!/bin/bash
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
#
# rattle-std.sh COMPILER RATTLE PACKAGE: makes the folder PACKAGE that rattle.sh takes: the compiler, and the standard
# library that it builds. COMPILER is a Rattle compiler, and RATTLE the rattle/ folder of the commit that it was built
# from: a compiler refuses the library of another commit when the two disagree.
#
# For each of the seven crates it writes what rattle/bazel/rules.bzl ships: .rti (interface), .rtc (layouts and
# inline functions), .rtg (generic and inline bodies) and .rts (the code, at O3). Nothing is proved.
set -euo pipefail

if [ $# -ne 3 ] || [ ! -x "$1" ] || [ ! -f "$2/library/std/src/lib.rt" ]; then
  echo "usage: rattle-std.sh COMPILER RATTLE PACKAGE   (RATTLE is the rattle/ folder that COMPILER was built from)" >&2
  exit 2
fi
compiler=$1 sources=$2/library package=$3
std=$package/std
libraries=(core os access heap global alloc std)
words=$(IFS=,; echo "${libraries[*]}")
mkdir -p "$std"

# The crates directly below one, from its Bazel file. Every crate but core is above core.
dependencies() {
  [ "$1" = core ] || echo core
  sed -En 's|^ *(deps = \[)?"//library/([a-z]+)".*|\2|p' "$sources/$1/BUILD.bazel"
}

# All the crates below one, each once. The list above is in build order.
below() {
  local seen=" " crate
  walk() { local crate; for crate in $(dependencies "$1"); do seen+="$crate "; walk "$crate"; done; }
  walk "$1"
  for crate in "${libraries[@]}"; do [[ $seen != *" $crate "* ]] || echo "$crate"; done
}

for crate in "${libraries[@]}"; do
  common=(--library-crates "$words" --crate-name "$crate")
  options=() bodies=()
  for dep in $(dependencies "$crate"); do options+=(--interface "$std/$dep.rti" --codegen-interface "$std/$dep.rtc"); done
  for dep in $(below "$crate"); do bodies+=("$std/$dep.rtb"); done
  root=$sources/$crate/src/lib.rt
  # The ${a[@]+..} is for an empty list under set -u in an old bash.
  "$compiler" interface "${common[@]}" --output "$std/$crate.rti" --codegen-output "$std/$crate.rtc" ${options[@]+"${options[@]}"} "$root"
  "$compiler" bodies "${common[@]}" --output "$std/$crate.rtb" --export-output "$std/$crate.rtg" ${options[@]+"${options[@]}"} "$root"
  "$compiler" object "${common[@]}" -O3 --output "$std/$crate.rts" "$std/$crate.rtb" ${bodies[@]+"${bodies[@]}"}
  echo "  $crate"
done
install -m 755 "$compiler" "$package/rattle"
echo "rattle-std.sh: $package holds the compiler and its standard library"
