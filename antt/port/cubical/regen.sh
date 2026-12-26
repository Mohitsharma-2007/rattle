#!/usr/bin/env bash
# Copyright 2026 Anthropic PBC
# SPDX-License-Identifier: Apache-2.0

# Translate the roots in ROOTS from Agda into a tree of its own, WORKDIR/tree: splice overrides/, write the
# residue tables to WORKDIR/residue, prune the tree to the declarations antt admits, then `antt fmt` it.
# It leaves the checked-in src/ alone, which is the source: there definitions have `unfolding` lines and
# `unfoldable` marks, which the converter does not write.
# Run from anywhere on a machine with agda + cubical-0.9 (see
# tools/agda2antt/README.md):
#   port/cubical/regen.sh [WORKDIR]
# Uses $CARGO_TARGET_DIR if set, else target/ under the antt directory; takes
# the cubical library from $CUBICAL_AGDA_LIB if set. WORKDIR keeps a copy of the library under the
# name of the library's directory: give a fresh WORKDIR when that directory's contents change.
set -euo pipefail
# WORKDIR is named from where the caller stands, before the cd below; it is rm -rf'd under, so
# resolving it against the antt tree would delete there instead.
WORK=$(realpath -m "${1:-${XDG_CACHE_HOME:-$HOME/.cache}/agda2antt-work}")
cd "$(dirname "$0")/../.."
CUB=${CUBICAL_AGDA_LIB:-$(printf '%s\n' /nix/store/*-cubical-0.9/cubical.agda-lib | head -1)}
if [[ ! -f "$CUB" ]]; then
  echo "regen.sh: no cubical library at $CUB — set CUBICAL_AGDA_LIB to its cubical.agda-lib" >&2
  exit 2
fi
# Under --no-forcing Agda writes interface files beside the library (tools/agda2antt/README.md,
# "Commands") and an installed library may be read-only: work on a copy of its sources under WORKDIR,
# made under another name and moved into place, so that an interrupted copy is never taken for
# a whole one
LIB="$WORK/$(basename "$(dirname "$CUB")")"
if [[ ! -d "$LIB" ]]; then
  mkdir -p "$WORK"
  if [[ -e "$LIB.partial" ]]; then chmod -R u+w "$LIB.partial"; rm -rf "$LIB.partial"; fi
  mkdir "$LIB.partial"
  cp -r "$(dirname "$CUB")/Cubical" "$CUB" "$LIB.partial/"
  chmod -R u+w "$LIB.partial"
  mv "$LIB.partial" "$LIB"
fi
BIN=${CARGO_TARGET_DIR:-target}/release
tools/workspace/run cargo build --release -q -p antt -p agda2antt
# sorted: the order in which the dumps are read decides the order of a module's declarations
mapfile -t ROOTS < <(grep -v '^#' port/cubical/ROOTS | grep . | LC_ALL=C sort)
# the tree begins with what is written by hand
TREE="$WORK/tree"
rm -rf "$TREE"
mkdir -p "$TREE/src/Cubical"
cp -rL port/cubical/{antt-project.json,SPELLINGS.tsv,overrides} "$TREE/"
cp -rL port/cubical/src/Cubical/Core "$TREE/src/Cubical/"
NOTE="Written by port/cubical/regen.sh, to compare with port/cubical/src. Only the declarations antt admits are kept here; the rest, and why, are the residue tables that regeneration writes into its work directory (tools/agda2antt/README.md)."
"$BIN/agda2antt" port --library "$LIB/$(basename "$CUB")" --header-note "$NOTE" --work "$WORK" --out "$TREE/src" "${ROOTS[@]}"
# the residue (what antt does not admit, and why) is the repair worklist: written to the work
# directory, never committed (cleared first, so tables of modules no
# longer generated do not linger)
rm -rf "$WORK/residue"
"$BIN/agda2antt" residue --root "$TREE" --antt "$BIN/antt" --work "$WORK"
# the tree keeps only what antt admits: every module must check in full, and a module
# with nothing admitted is left out
"$BIN/agda2antt" prune --root "$TREE" --antt "$BIN/antt"
# each file begins with the notice that its twin under third_party/cubical has
NOTICE=$(head -n 1 port/cubical/src/Cubical/Foundations/Prelude.antt)
grep -rLxF --include='*.antt' -e "$NOTICE" "$TREE/src" | while IFS= read -r file; do
  { printf '%s\n\n' "$NOTICE"; cat "$file"; } > "$file.new" && mv "$file.new" "$file"
done
find "$TREE/src" -name '*.antt' -print0 | xargs -0 "$BIN/antt" fmt
echo "regen: residue tables in $WORK/residue; the admitted declarations in $TREE/src"
