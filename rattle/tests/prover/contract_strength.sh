#!/bin/bash
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

# `--weak-contracts` warns of an `ensures` that holds of any result, and of a `requires` that no arguments
# meet, only where antt proves it. The theorem is the same either way.
source "$(dirname "$0")/steps.sh"
library=lib

# Each function is on the line that its warning names.
cat > "$work/lib.rt" << 'END'
#[lang = "prelude"] pub mod prelude {}
pub fn any_result(x: u8, y: u8) -> u8 ensures any { result ≤ result + x } { y }
fn below_256(a: u8) -> u8 ensures { result < 256 } { a }
pub fn at_most_200(a: u8) -> u8 ensures { result ≤ 200 } { a / 2 }
pub fn at_least(x: u8) -> u8 ensures { x ≤ result } { x }
pub fn never(x: u8) -> u8 requires low { x ≤ 2 } requires high { 5 ≤ x } ensures { result ≡ 7 } { 0 }
pub fn between(x: u8) -> u8 requires low { x ≤ 5 } requires high { 2 ≤ x } ensures { result ≡ x } { x }
fn shifted(x: u8, y: u8) -> u8 requires { x ≤ y } ensures { x ≤ y + result } { 0 }
pub fn squared(x: u8) -> u8 ensures { result < result * result + 1 + x } { x }
pub fn calls() -> u8 { let _ = below_256(1); shifted(1, 2) }
END

cat > "$work/Proofs.antt" << 'END'
from RattleGenerated.Prelude use ThisTarget
mod proofs {𝓁} ⦃this_target : ThisTarget⦄ where
pub from native.List use lengths as default_tactic
END

source=(--checked-logic "$work/lib.logic" "$work/lib.rt")
step logic lib "${logic[@]}"
step contracts lib "${logic[@]}" "${source[@]}"
theorem=(lib "${logic[@]}" "${source[@]}" --contracts "$work/lib.contracts" --antt "Lib.antt=$work/Proofs.antt")
step theorem "${theorem[@]}" 2> "$work/plain"
cp "$work/lib.theorem" "$work/plain.theorem"
step theorem "${theorem[@]}" --weak-contracts 2> "$work/warnings"

if grep -q warning "$work/plain"; then
  echo "it warned without the flag:"
  cat "$work/plain"
  exit 1
fi
if ! cmp -s "$work/plain.theorem" "$work/lib.theorem"; then
  echo "the flag changed the theorem"
  exit 1
fi

# told LINE MESSAGE: the warning at that line of lib.rt.
told() {
  if ! grep -B1 -F "lib.rt:$1:" "$work/warnings" | grep -qF -- "warning: $2"; then
    echo "expected at line $1: $2"
    cat "$work/warnings"
    exit 1
  fi
}

told 2 '`any` holds of any result, so it says nothing about what the function returns'
told 3 'this `ensures` holds of any result'
told 6 'no arguments meet this `requires`, so each `ensures` of the function holds of any result'
told 8 'this `ensures` holds of any result'

# A good clause, one under a `requires` that is never met, and one that grind_qf can't settle get none.
count=$(grep -c '^warning' "$work/warnings" || true)
if [ "$count" != 4 ]; then
  echo "expected 4 warnings, not $count:"
  cat "$work/warnings"
  exit 1
fi

# refused MESSAGE COMMAND...
refused() {
  if ! fails "${@:2}" || ! grep -qF -- "$1" "$work/errors"; then
    echo "expected the refusal: $1"
    cat "$work/errors"
    exit 1
  fi
}

refused 'only the `theorem` step takes `--weak-contracts`' \
  step contracts lib "${logic[@]}" "${source[@]}" --weak-contracts
refused '`--weak-contracts` needs a whole theorem, not `--trial`' step theorem "${theorem[@]}" --weak-contracts --trial
