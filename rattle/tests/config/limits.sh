#!/bin/bash
# Copyright 2026 Anthropic PBC
# SPDX-License-Identifier: Apache-2.0

# Builds and proves programs in each way, at type depths below and above the default. It runs the
# executables only if its last argument is `run`.
set -euo pipefail

rattle=$(realpath -s "$RATTLE")
here=$(realpath -s "$(dirname "$0")")
work=$1
logic=(--logic-hashes "$(realpath -s "$LOGIC_HASHES")")
shift
while (($# > 1)); do
  logic+=(--logic "$1=$(realpath -s "$2")")
  shift 2
done
runs=${1:-}
mkdir -p "$work"
cd "$work"

# step DEPTH STEP OUTPUT ARGUMENT...
step() {
  "$rattle" "$2" --crate-name app --threads 8 --max-type-depth "$1" --output "$3" "${@:4}"
}

# refuses MESSAGE DEPTH STEP ARGUMENT...
refuses() {
  ! step "$2" "$3" refused "${@:4}" 2> errors && grep -qF -- "$1" errors ||
    { echo "$3 at depth $2 should say: $1"; cat errors; exit 1; }
}

# exit_with STATUS PROGRAM...
exit_with() {
  [ "$runs" = run ] || return 0
  local program status
  for program in "${@:2}"; do
    status=0
    "$program" || status=$?
    [ $status = "$1" ] || { echo "$program exited with $status at depth $depth"; exit 1; }
  done
}

# A program that passes a value of this depth through generic code, and returns 7.
write_program() {
  local level
  echo 'fn pass<T>(value: T) -> T { value }'
  echo 'struct Level1 { inner: u8 }'
  for ((level = 2; level <= $1; level++)); do
    echo "struct Level$level { inner: Level$((level - 1)) }"
  done
  echo 'fn main() -> u8 { let inner = 7;'
  for ((level = 1; level <= $1; level++)); do
    echo "let inner = Level$level { inner };"
  done
  echo 'let inner = pass(inner);'
  for ((level = $1; level >= 1; level--)); do
    echo "let Level$level { inner } = inner;"
  done
  echo 'inner }'
}

for depth in 12 160; do
  write_program $depth > app.rt
  other=$((depth + 1))
  refuses 'nests too deeply' $((depth - 1)) object --baseline app.rt

  step $depth mir mir app.rt
  step $depth object object --baseline app.rt
  step $depth bodies bodies app.rt
  step $depth export export bodies
  step $depth object specialized bodies

  step $depth interpret outcome mir
  grep -qx 'returned 7' outcome
  step $depth link linked.exe --unproved object
  step $depth link specialized.exe --unproved specialized
  step $depth build baseline.exe --unproved --baseline app=app.rt
  step $depth build dev.exe --unproved app=app.rt
  cp bodies built.rtb
  step $depth build o3.exe --unproved -O3 --whole-program app=built.rti 2> notes
  if grep -E 'declined|failed a check' notes; then exit 1; fi

  step $depth contracts contracts "${logic[@]}" app.rt
  step $depth theorem theorem "${logic[@]}" --contracts contracts app.rt
  step $depth typing typing "${logic[@]}" theorem
  step $depth verdict proved-baseline.exe "${logic[@]}" --baseline typing
  step $depth verdict proved-dev.exe "${logic[@]}" --no-fallback --bodies bodies typing
  step $depth verdict proved-o3.exe "${logic[@]}" -O3 --whole-program --bodies bodies typing

  step $depth codegen-interface layouts app.rt
  step $other codegen-interface other-layouts app.rt
  cmp layouts other-layouts

  mixed="was built with \`--max-type-depth $depth\`"
  refuses "mir $mixed" $other interpret mir
  refuses "object $mixed" $other link --unproved object
  refuses "object $mixed" $other imports object
  refuses "specialized $mixed" $other link --unproved specialized
  refuses "bodies $mixed" $other export bodies
  refuses "bodies $mixed" $other object bodies
  refuses "built.rtb $mixed" $other build --unproved -O3 app=built.rti
  refuses "bodies $mixed" $other verdict "${logic[@]}" --bodies bodies typing

  exit_with 7 ./*.exe
done

# This program builds a type of depth 300 as it runs, and overflows if that is too deep.
core=$here/../../library/core/src/lib.rt
"$rattle" interface --library-crates core --crate-name core --output core.rti "$core"
while read -r depth status outcome; do
  "$rattle" mir --library-crates core --crate-name core --max-type-depth "$depth" --output core.mir "$core"
  step "$depth" mir mir --interface core.rti "$here/nested.rt"
  ended=0
  step "$depth" interpret outcome core.mir mir 2> errors || ended=$?
  [ $ended = "$status" ]
  grep -q "^$outcome" outcome
done <<< '299 1 aborted
300 0 returned 0'
